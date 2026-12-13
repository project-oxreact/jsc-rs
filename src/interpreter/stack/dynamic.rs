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
    remaining_functions: usize,
    remaining_code: usize,
}

pub(super) const MAX_SOURCE: usize = 16 * 1024;

impl<B> Dynamic<B> {
    pub(super) fn new() -> Self {
        // Escaping callbacks keep absolute indices until execution ends.
        // Bound both block count and retained source, bytecode and scope plans.
        Self {
            recent: Default::default(),
            remaining_functions: 8192,
            remaining_code: 4 * 1024 * 1024,
        }
    }

    pub(super) fn compile<'a>(
        &mut self,
        compiler: Option<&EvalCompiler<B>>,
        input: Input<'_>,
        functions: &mut Vec<Code<'a, B>>,
        runtime: Runtime<'_>,
        offset: usize,
        budget: &mut usize,
    ) -> Result<Code<'a, B>, Error> {
        let compile = compiler.ok_or(Error::Unsupported {
            offset,
            opcode: "unplanned global compilation",
        })?;
        let input = input.prepare(&runtime, offset, budget)?;
        if let Some(hit) = self.recent.iter().find(|entry| {
            Rc::ptr_eq(compile, &entry.compiler)
                && entry.goal == input.goal
                && entry.block.1.as_ref() == input.text
        }) {
            return Ok(Code::Eval(hit.block.clone()));
        }
        let unit = compile(&input, runtime, offset, budget, functions.len())?;
        // A new evaluation owns fresh sites even in nested closures.
        // Reusing the executable would leak their identities into it.
        let cacheable = unit.main.templates.is_empty()
            && unit
                .functions
                .iter()
                .all(|block| block.templates.is_empty());
        let len = input.text.len();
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
            self.remaining_code = self
                .remaining_code
                .checked_sub(unit.cost + len)
                .ok_or(limit)?;
            functions.extend(
                unit.functions
                    .into_iter()
                    .map(|b| Code::Eval(Rc::new((b, source.clone())))),
            );
        }
        let block = Rc::new((unit.main, source));
        if cacheable && unit.cost + len <= 64 * 1024 {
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

pub(crate) struct DynamicSource {
    pub text: Vec<u16>,
    pub goal: DynamicGoal,
}

#[derive(PartialEq, Eq)]
pub(crate) enum DynamicGoal {
    Eval,
    Function(usize),
}

pub(super) enum Input<'a> {
    Eval(&'a RuntimeValue),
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
            Self::Eval(value) => {
                append(value, &mut text)?;
                DynamicGoal::Eval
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
        self.remaining_code = self.remaining_code.checked_sub(cost).ok_or(limit)?;
        let source = unit.source;
        functions.extend(
            unit.functions
                .into_iter()
                .map(|b| Code::Eval(Rc::new((b, source.clone())))),
        );
        Ok(Code::Eval(Rc::new((unit.main, source))))
    }
}
