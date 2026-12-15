// SPDX-License-Identifier: BSD-3-Clause
//! Per-execution dynamic code ownership. Only the VM chooses the lexical
//! parent and installs a new frame. The compiler cannot run JavaScript.
use super::*;

pub(crate) struct DynamicCode<B> {
    pub main: Block<B>,
    pub functions: Vec<Block<B>>,
    pub cost: usize,
}

pub(crate) type EvalCompiler<B> = Rc<
    dyn Fn(&DynamicSource, Runtime<'_>, usize, &mut usize, usize) -> Result<DynamicCode<B>, Error>,
>;

// A direct site may have different lexical slots from another site with
// identical text. Keep the plan alive to avoid pointer reuse. This stores
// no activation, receiver, function identity or evaluated completion.
struct Cached<B> {
    compiler: EvalCompiler<B>,
    goal: DynamicGoal,
    block: OwnedBlock<B>,
}

pub(super) struct Dynamic<B> {
    recent: std::collections::VecDeque<Cached<B>>,
    remaining_loads: usize,
    remaining_bytes: usize,
    remaining_functions: usize,
    remaining_code: usize,
}

fn range_bytes<B>(main: &Block<B>, functions: &[Block<B>]) -> usize {
    std::iter::once(main)
        .chain(functions)
        .map(|block| std::mem::size_of_val(block.ranges.as_slice()))
        .sum()
}

pub(crate) const MAX_SOURCE: usize = 16 * 1024;

impl<B> Dynamic<B> {
    pub(super) fn new() -> Self {
        // Escaping callbacks keep absolute indices until execution ends.
        // Bound both block count and retained source, bytecode and scope plans.
        Self {
            recent: Default::default(),
            remaining_loads: 128,
            remaining_bytes: 2 * 1024 * 1024,
            remaining_functions: 8192,
            remaining_code: 4 * 1024 * 1024,
        }
    }

    pub(super) fn compile<'a>(
        &mut self,
        compiler: Option<&EvalCompiler<B>>,
        request: (Input<'_>, Option<Rc<str>>),
        functions: &mut Vec<Code<'a, B>>,
        runtime: Runtime<'_>,
        offset: usize,
        budget: &mut usize,
    ) -> Result<Code<'a, B>, Error> {
        let compile = compiler.ok_or(Error::Unsupported {
            offset,
            opcode: "unplanned global compilation",
        })?;
        let (input, inherited) = request;
        let mut origin = match &input {
            Input::Load(file, _) => Origin {
                file: Some(file.clone()),
                label: true,
                entry: false,
                ..Origin::default()
            },
            Input::Session(text, Some(source)) => Origin {
                jsonp: super::jsonp::shaped(text),
                file: source.url.as_deref().map(Into::into),
                label: source.url.is_some(),
                line_offset: source.first_line.max(1).unsigned_abs() - 1,
                ..Origin::default()
            },
            _ => Origin {
                file: inherited,
                ..Origin::default()
            },
        };
        let input = input.prepare(&runtime, offset, budget)?;
        if let Some(hit) = self.recent.iter().find(|entry| {
            Rc::ptr_eq(compile, &entry.compiler)
                && entry.block.2.file == origin.file
                && entry.goal == input.goal
                && entry.block.1.as_ref() == input.text
        }) {
            return Ok(Code::Eval(hit.block.clone()));
        }
        let unit = compile(&input, runtime, offset, budget, functions.len())?;
        // A new evaluation owns fresh sites even in nested closures.
        // Reusing the executable would leak their identities into it.
        let cacheable = !matches!(input.goal, DynamicGoal::Load(_) | DynamicGoal::Script)
            && unit.main.templates.is_empty()
            && unit
                .functions
                .iter()
                .all(|block| block.templates.is_empty());
        let len = input.text.len();
        // Range metadata stays alive alongside escaping function code.
        // Charge retained space separately from the instruction budget.
        let retained = unit.cost + len + range_bytes(&unit.main, &unit.functions);
        let source: Rc<[u16]> = input.text.into();
        if !unit.functions.is_empty() {
            let limit = Error::Unsupported {
                offset,
                opcode: "dynamic function limit",
            };
            self.remaining_functions = self
                .remaining_functions
                .checked_sub(unit.functions.len())
                .ok_or_else(|| limit.clone())?;
            self.remaining_code = self.remaining_code.checked_sub(retained).ok_or(limit)?;
            functions.extend(
                unit.functions
                    .into_iter()
                    .map(|b| Code::Eval(Rc::new((b, source.clone(), origin.clone())))),
            );
        }
        // A loaded file, not a labeled session request, counts as a load.
        origin.entry = origin.label && matches!(input.goal, DynamicGoal::Load(_));
        origin.script = matches!(input.goal, DynamicGoal::Script);
        let block = Rc::new((unit.main, source, origin));
        if cacheable && retained <= 64 * 1024 {
            if self.recent.len() == 8 {
                self.recent.pop_front();
            }
            self.recent.push_back(Cached {
                compiler: compile.clone(),
                goal: input.goal,
                block: block.clone(),
            });
        }
        Ok(Code::Eval(block))
    }
}

pub(super) struct Request<'a> {
    pub loader: &'a dyn crate::compiler::ScriptLoader,
    pub caller: &'a str,
    pub args: &'a [RuntimeValue],
    pub depth: usize,
}

impl<B> Dynamic<B> {
    pub(super) fn read(
        &mut self,
        request: Request<'_>,
        runtime: Runtime<'_>,
        offset: usize,
        budget: &mut usize,
    ) -> Result<(Rc<str>, Vec<u16>), Error> {
        let limit = Error::Unsupported {
            offset,
            opcode: "shell load limit",
        };
        if request.depth >= 16 || self.remaining_bytes == 0 {
            return Err(limit);
        }
        self.remaining_loads = self
            .remaining_loads
            .checked_sub(1)
            .ok_or_else(|| limit.clone())?;
        let failed =
            || runtime.throw_error("Error", "Could not open file.", Site { offset, text: &[] });
        let name = request.args.first().ok_or(Error::Heap)?;
        let len = name.string_len().ok_or(Error::Heap)?;
        if len > 4096 {
            return Err(failed());
        }
        *budget = budget
            .checked_sub(len + 1)
            .ok_or(Error::BudgetExceeded(offset))?;
        let name = String::from_utf16(&name.try_string_units(4096)?).map_err(|_| failed())?;
        let relative = request.args.get(1) == Some(&RuntimeValue::text("caller relative"));
        if relative
            && let Some((scheme, _)) = name.split_once(':')
            && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'.' | b'-'))
            && !scheme.eq_ignore_ascii_case("file")
        {
            return Err(runtime.throw_error(
                "URIError",
                &format!("caller relative URL path is not a local file: {name}"),
                Site { offset, text: &[] },
            ));
        }
        let max = self.remaining_bytes.min(256 * 1024);
        let (file, mut source) = request
            .loader
            .load(request.caller, &name, relative, max)
            .ok_or_else(failed)?;
        if source.len() > max || file.len() > 4096 {
            return Err(limit);
        }
        self.remaining_bytes -= source.len();
        *budget = budget
            .checked_sub(source.len())
            .ok_or(Error::BudgetExceeded(offset))?;
        // jsc's file reader masks the hashbang without shifting offsets.
        if source.starts_with("#!") {
            source.replace_range(..2, "//");
        }
        Ok((file.into(), source.encode_utf16().collect()))
    }
}

pub(crate) struct DynamicSource {
    pub text: Vec<u16>,
    pub goal: DynamicGoal,
}

#[derive(PartialEq, Eq)]
pub(crate) enum DynamicGoal {
    Load(Rc<str>),
    Script,
    Eval,
    Function(usize),
}

pub(super) enum Input<'a> {
    Load(Rc<str>, Vec<u16>),
    Eval(&'a RuntimeValue),
    /// A source string already converted by `$.evalScript`, evaluated with
    /// script rather than eval goal.
    Script(&'a RuntimeValue),
    /// The source of one top-level request of an embedding session. Its size is
    /// bounded by the session, not by the eval limit.
    Session(Vec<u16>, Option<SourceOrigin>),
    Function {
        args: &'a [RuntimeValue],
        prefix: &'static str,
    },
}

impl Input<'_> {
    fn prepare(
        self,
        runtime: &Runtime<'_>,
        offset: usize,
        budget: &mut usize,
    ) -> Result<DynamicSource, Error> {
        let limit = Error::Unsupported {
            offset,
            opcode: "eval source limit",
        };
        let mut text = Vec::new();
        let mut charged_units = 0;
        let mut append = |value: &RuntimeValue, text: &mut Vec<u16>| -> Result<(), Error> {
            let string = match value {
                RuntimeValue::Symbol(_) => {
                    return Err(runtime.throw_type_error(
                        "Cannot convert a symbol to a string",
                        Site { offset, text: &[] },
                    ));
                }
                RuntimeValue::Object(_) => {
                    return Err(Error::Unsupported {
                        offset,
                        opcode: "Function object argument",
                    });
                }
                _ => value.to_js_string(),
            };
            let len = string.string_len().ok_or(Error::Heap)?;
            if text.len() > MAX_SOURCE || len > MAX_SOURCE - text.len() {
                return Err(limit.clone());
            }
            // Charge before flattening ropes or entering the parser.
            *budget = budget
                .checked_sub(len)
                .ok_or(Error::BudgetExceeded(offset))?;
            charged_units += len;
            text.extend_from_slice(&string.try_string_units(MAX_SOURCE)?);
            Ok(())
        };
        let goal = match self {
            Self::Session(text, _) => {
                // Charged like any other dynamic source, before the parser.
                *budget = budget
                    .checked_sub(text.len())
                    .ok_or(Error::BudgetExceeded(offset))?;
                return Ok(DynamicSource {
                    text,
                    goal: DynamicGoal::Script,
                });
            }
            Self::Load(file, text) => {
                return Ok(DynamicSource {
                    text,
                    goal: DynamicGoal::Load(file),
                });
            }
            Self::Eval(value) => {
                append(value, &mut text)?;
                DynamicGoal::Eval
            }
            Self::Script(value) => {
                append(value, &mut text)?;
                DynamicGoal::Script
            }
            Self::Function { args, prefix } => {
                if args.len() > MAX_SOURCE {
                    return Err(limit);
                }
                let (body, params) = args
                    .split_last()
                    .map_or((None, &[][..]), |(last, params)| (Some(last), params));
                text.extend(prefix.encode_utf16());
                text.extend(" anonymous".encode_utf16());
                text.push(b'(' as u16);
                for (i, param) in params.iter().enumerate() {
                    if i != 0 {
                        text.push(b',' as u16);
                    }
                    append(param, &mut text)?;
                }
                text.extend("\n)".encode_utf16());
                let end = text.len();
                text.extend(" {\n".encode_utf16());
                if let Some(body) = body {
                    append(body, &mut text)?;
                }
                text.extend("\n}".encode_utf16());
                if text.len() > MAX_SOURCE {
                    return Err(limit);
                }
                // The fragments were charged before flattening. Account
                // for separators and the entire generated wrapper exactly
                // once, including on a bytecode cache hit.
                *budget = budget
                    .checked_sub(text.len() - charged_units)
                    .ok_or(Error::BudgetExceeded(offset))?;
                DynamicGoal::Function(end)
            }
        };
        Ok(DynamicSource { text, goal })
    }
}

impl<B> Dynamic<B> {
    pub(super) fn install_import<'a>(
        &mut self,
        unit: crate::modules::LoadedCode<B>,
        functions: &mut Vec<Code<'a, B>>,
        budget: &mut usize,
    ) -> Result<Code<'a, B>, Error> {
        let cost = unit.source.len()
            + unit
                .functions
                .iter()
                .chain([&unit.main])
                .map(|block| block.code.bytes.len())
                .sum::<usize>();
        *budget = budget.checked_sub(cost).ok_or(Error::BudgetExceeded(0))?;
        let limit = Error::Unsupported {
            offset: 0,
            opcode: "dynamic module code limit",
        };
        self.remaining_functions = self
            .remaining_functions
            .checked_sub(unit.functions.len())
            .ok_or_else(|| limit.clone())?;
        self.remaining_code = self
            .remaining_code
            .checked_sub(cost + range_bytes(&unit.main, &unit.functions))
            .ok_or(limit)?;
        let source = unit.source;
        functions.extend(
            unit.functions
                .into_iter()
                .map(|b| Code::Eval(Rc::new((b, source.clone(), Origin::default())))),
        );
        Ok(Code::Eval(Rc::new((unit.main, source, Origin::default()))))
    }
}

/// Shell syntax check. There is no compilation, resolution or evaluation
/// capability here. Use the same bounded source conversion as script entry.
pub(super) fn check_source_syntax(
    goal: crate::parser::ParseGoal,
    input: &RuntimeValue,
    runtime: Runtime<'_>,
    offset: usize,
    budget: &mut usize,
) -> Result<RuntimeValue, Error> {
    let source = Input::Script(input).prepare(&runtime, offset, budget)?.text;
    let start = std::time::Instant::now();
    match goal.check(&source) {
        Ok(_) => Ok(Word::from_number_purified(start.elapsed().as_secs_f64() * 1000.0).into()),
        Err(error)
            if error.message == "nesting limit exceeded"
                || error.message.ends_with("are unsupported") =>
        {
            Err(Error::Unsupported {
                offset,
                opcode: goal.shell_name(),
            })
        }
        Err(error) => Err(Error::Thrown {
            offset,
            value: RuntimeValue::text(&error.syntax_diagnostic(&source)),
        }),
    }
}
