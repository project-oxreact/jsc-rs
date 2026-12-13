// SPDX-License-Identifier: BSD-3-Clause
//! Eval sites retain lexical addresses only. Values and TDZ flags are read
//! from the calling activation through the same links as closure variables.

use super::*;
use interpreter::{DynamicCode, DynamicGoal, Error as VmError, Runtime, Site};

enum Goal {
    Eval,
    Function(parser::FunctionId),
    Convert,
}

struct Context {
    scopes: Vec<Scope>,
    level: u32,
    strict: bool,
    shell: bool,
    cost: usize,
    in_default: bool,
}

// Other globals have their own object environment and no access to the
// main script's lexical slots. Bytecode can be shared between those globals
// because it loads the active global at execution time.
pub(super) fn shell_compiler() -> interpreter::EvalCompiler<Builtin> {
    let context = Context {
        scopes: Vec::new(),
        level: 1,
        strict: false,
        shell: true,
        cost: 1,
        in_default: false,
    };
    std::rc::Rc::new(move |source, runtime, offset, budget, base| {
        context.compile(source, runtime, offset, budget, base)
    })
}

impl Compiler<'_> {
    pub(super) fn direct_eval(
        &mut self,
        p: &Program,
        arguments: &[ExprId],
        call: (usize, usize),
        depth: u16,
    ) -> Result<i32> {
        // Resolve before argument evaluation. Only the original intrinsic
        // receives the direct scope. A shadow or replacement is a normal call.
        let callee = self.identifier("eval", call.0)?;
        if spread::contains(p, arguments) {
            let args = self.spread_arguments(p, arguments, depth)?;
            let receiver = self.constant(Word::UNDEFINED)?;
            let (offset, dst) = self.varargs_site(
                Callee::Register(callee),
                receiver,
                args,
                call,
                CallKind::Call,
            )?;
            let compiler = self.eval_compiler(self.strict)?;
            self.eval_sites.insert(offset, compiler);
            return Ok(dst);
        }
        let mut inputs = Vec::with_capacity(arguments.len());
        for &arg in arguments {
            inputs.push(self.expr(p, arg, depth)?);
        }
        let this = self.argument_window(&inputs, None)?;
        let dst = self.local()?;
        // The site describes the scope and lexical this, so an uninitialized
        // derived receiver is checked only when eval actually reads it.
        let site = self.out.emit(
            opcode("op_call_direct_eval"),
            &[
                Register(dst),
                Register(callee),
                Unsigned(inputs.len() as u32 + 1),
                Unsigned(this.unsigned_abs() + FIRST_ARGUMENT as u32 - 1),
                Register(this),
                Register(0),
                Unsigned(u32::from(self.strict)),
                Unsigned(0),
            ],
        )?;
        self.expression_spans.insert(site.offset(), call);
        self.calls
            .insert(site.offset(), (callee, Callee::Register(callee)));
        let compiler = self.eval_compiler(self.strict)?;
        self.eval_sites.insert(site.offset(), compiler);
        Ok(dst)
    }

    pub(super) fn eval_compiler(
        &mut self,
        strict: bool,
    ) -> Result<interpreter::EvalCompiler<Builtin>> {
        let cost = self.scopes.len()
            + self
                .scopes
                .iter()
                .flat_map(|s| s.keys())
                .map(|name| name.len() + 1)
                .sum::<usize>();
        self.functions.scope_cost += cost;
        if cost > 16 * 1024 || self.functions.scope_cost > 128 * 1024 {
            return Err(Error::Limit);
        }
        let context = Context {
            scopes: self.eval_scopes(),
            level: self.level + 1,
            strict,
            shell: self.shell,
            cost,
            in_default: self.hidden_body_names.is_some(),
        };
        Ok(std::rc::Rc::new(
            move |source, runtime, offset, budget, base| {
                context.compile(source, runtime, offset, budget, base)
            },
        ))
    }
}

impl Context {
    fn compile(
        &self,
        input: &interpreter::DynamicSource,
        runtime: Runtime<'_>,
        offset: usize,
        budget: &mut usize,
        base: usize,
    ) -> std::result::Result<DynamicCode<Builtin>, VmError> {
        *budget = budget
            .checked_sub(self.cost)
            .ok_or(VmError::BudgetExceeded(offset))?;
        let new_target = self.scopes.iter().any(|s| s.contains_key("new.target"));
        let source = &input.text;
        let (tree, goal) = match &input.goal {
            DynamicGoal::Function(range) => parser::parse_dynamic_function(source, range.clone())
                .map(|(tree, id)| (tree, Goal::Function(id))),
            DynamicGoal::Convert => Ok((Program::default(), Goal::Convert)),
            DynamicGoal::Eval => {
                // Arrows inherit the nearest ordinary function's super
                // binding. An ordinary nested function hides that of its
                // enclosing method, even in its direct eval.
                let super_property = self
                    .scopes
                    .iter()
                    .rev()
                    .find(|scope| {
                        scope.contains_key("super.home") || scope.contains_key("new.target")
                    })
                    .is_some_and(|scope| scope.contains_key("super.home"));
                parser::parse_script(source, self.strict, new_target, super_property)
                    .map(|tree| (tree, Goal::Eval))
            }
        }
        .map_err(|err| {
            let class_scope = self
                .scopes
                .iter()
                .any(|scope| scope.contains_key("class.prototype"));
            if parser::unsupported_dynamic_syntax(source, &err)
                || (class_scope
                    && (err.message.starts_with("private name ")
                        || err.message.starts_with("super ")))
            {
                return VmError::Unsupported {
                    offset,
                    opcode: "eval syntax",
                };
            }
            // Only a genuine parse error reaches this branch. Preserve
            // unsupported grammar as a VM refusal above.
            let message = match err.message.as_str() {
                "line break after throw" => "Cannot have a newline after 'throw'.".into(),
                "expected an expression" if err.span.start.offset == source.len() => {
                    "Unexpected end of script".into()
                }
                "expected a supported expression"
                    if let Some(token) = source.get(err.span.range())
                        && token.len() == 1
                        && token[0] <= 127
                        && (token[0] as u8).is_ascii_punctuation() =>
                {
                    format!("Unexpected token '{}'", token[0] as u8 as char)
                }
                _ => err.message,
            };
            let line =
                matches!(input.goal, DynamicGoal::Function(_)).then_some(err.span.start.line);
            runtime.throw_dynamic_syntax(&message, line, offset)
        })?;
        if !self.scopes.is_empty() && !tree.strict && matches!(goal, Goal::Eval) {
            let scope = eval_bindings::var_scope(&self.scopes).ok_or(VmError::Unsupported {
                offset,
                opcode: "eval variable environment",
            })?;
            for name in eval_bindings::declarations(&tree, &tree.body) {
                if self.in_default {
                    return Err(VmError::Unsupported {
                        offset,
                        opcode: "eval declaration in parameter scope",
                    });
                }
                if self.scopes[scope..]
                    .iter()
                    .any(|s| s.get(name).is_some_and(|entry| entry.lexical))
                {
                    let message = format!(
                        "Cannot declare a var variable that shadows a let/const/class variable: '{name}'."
                    );
                    return Err(runtime.throw_error(
                        "SyntaxError",
                        &message,
                        Site {
                            offset,
                            text: source,
                        },
                    ));
                }
                if self.scopes[scope + 1..]
                    .iter()
                    .any(|s| s.contains_key(name))
                {
                    return Err(VmError::Unsupported {
                        offset,
                        opcode: "eval intervening binding",
                    });
                }
            }
        }
        let unit = self
            .lower(&tree, base, goal)
            .map_err(|error| VmError::Unsupported {
                offset,
                opcode: match error {
                    Error::Unsupported { feature, .. } => feature,
                    Error::Limit => "eval compiler limit",
                    _ => "eval binding",
                },
            })?;
        *budget = budget
            .checked_sub(unit.cost)
            .ok_or(VmError::BudgetExceeded(offset))?;
        Ok(unit)
    }

    fn lower(&self, tree: &Program, base: usize, goal: Goal) -> Result<DynamicCode<Builtin>> {
        let mut scopes = self.scopes.clone();
        if scopes.is_empty() {
            scopes.push(Scope::new());
        }
        let mut functions = FunctionTable {
            base: Some(base),
            ..Default::default()
        };
        let references = arguments::references(tree);
        let names = block_functions::block_names(tree);
        let mut eval = Compiler::new(&mut scopes, &mut functions, self.shell, &references, &names);
        eval.level = self.level;
        eval.strict = tree.strict;
        eval.eval = true;
        eval.emit("op_enter", &[])?;
        if self.scopes.is_empty() {
            let global = eval.static_identifier("globalThis", 0)?;
            eval.scopes[0].insert(
                eval_bindings::VAR_OBJECT.into(),
                Entry::local(eval.level, global, false),
            );
        }
        match goal {
            Goal::Convert => eval.function_arguments()?,
            Goal::Function(id) => {
                // The public name does not create an "anonymous" binding.
                let slot = eval.direct_function(tree, id, None, 0)?;
                // A generated function has a display name but no lexical
                // binding for it. Keep this on its own code block so nested
                // functions and cached eval programs keep their own names.
                if let Some(info) = eval.functions[slot]
                    .as_mut()
                    .and_then(|b| b.function_info.as_mut())
                {
                    info.name = Some("anonymous".into());
                }
                let name = eval.constant(RuntimeValue::text("anonymous"))?;
                let function = eval.named_function(tree, Some(id), slot, name)?;
                eval.emit("op_ret", &[Register(function)])?;
            }
            Goal::Eval => eval.body(tree, &tree.body, None, 0)?,
        }
        let main = eval.finish(0, FunctionKind::Callable)?;
        let scope_cost = functions.scope_cost;
        let functions = functions.finish();
        let cost = scope_cost
            + functions
                .iter()
                .chain([&main])
                .map(|b| b.code.bytes.len())
                .sum::<usize>();
        Ok(DynamicCode {
            main,
            functions,
            cost,
        })
    }
}
