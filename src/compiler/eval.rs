// SPDX-License-Identifier: BSD-3-Clause
//! Eval sites retain lexical addresses only. Values and TDZ flags are read
//! from the calling activation through the same links as closure variables.

use super::*;
use interpreter::{DynamicCode, DynamicGoal, Error as VmError, Runtime, Site};

enum Goal {
    Load,
    Eval,
    Function(parser::FunctionId),
}

struct Context {
    explicit_receiver: bool,
    scopes: Vec<Scope>,
    level: u32,
    strict: bool,
    caller: parser::Context,
    shell: bool,
    // Absolute function index shared with the enclosing constructor.
    instance_fields: Option<usize>,
    cost: usize,
}

// Other globals have their own object environment and no access to the
// main script's lexical slots. Bytecode can be shared between those globals
// because it loads the active global at execution time.
pub(super) fn shell_compiler() -> interpreter::EvalCompiler<Builtin> {
    let context = Context {
        explicit_receiver: false,
        scopes: Vec::new(),
        level: 1,
        strict: false,
        caller: parser::Context::Script,
        shell: true,
        instance_fields: None,
        cost: 1,
    };
    std::rc::Rc::new(move |source, runtime, offset, budget, base| {
        context.compile(source, runtime, offset, budget, base)
    })
}

/// Script-goal code for a long-lived embedding realm. It has the global
/// environment as its only scope and none of the shell's globals.
pub(super) fn session_compiler(explicit_receiver: bool) -> interpreter::EvalCompiler<Builtin> {
    let context = Context {
        explicit_receiver,
        scopes: Vec::new(),
        level: 1,
        strict: false,
        caller: parser::Context::Script,
        shell: false,
        instance_fields: None,
        cost: 1,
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
        let (callee, receiver) = self.identifier_call("eval", call.0)?;
        if spread::contains(p, arguments) {
            let args = self.spread_arguments(p, arguments, depth)?;
            let receiver = match receiver {
                Some(r) => r,
                None => self.constant(Word::UNDEFINED)?,
            };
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
        let this = self.argument_window(&inputs, receiver)?;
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
            explicit_receiver: false,
            scopes: self.eval_scopes(),
            level: self.level + 1,
            strict,
            caller: self.eval_context,
            shell: self.shell,
            instance_fields: self.instance_fields,
            cost,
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
        let source = &input.text;
        let (tree, goal) = match &input.goal {
            DynamicGoal::Function(end) => parser::parse_dynamic_function(source, *end)
                .map(|(tree, id)| (tree, Goal::Function(id))),
            DynamicGoal::Load(_) | DynamicGoal::Script => {
                parser::parse(source).map(|tree| (tree, Goal::Load))
            }
            DynamicGoal::Eval => {
                // Only expose spellings to the parser. Lowering resolves each
                // use to the nearest captured field, method or accessor slot.
                let private_names = self
                    .scopes
                    .iter()
                    .flat_map(|scope| scope.keys())
                    .filter(|name| name.starts_with('#'))
                    .map(String::as_str)
                    .collect();
                parser::parse_script(source, self.strict, self.caller, private_names)
                    .map(|tree| (tree, Goal::Eval))
            }
        }
        .map_err(|err| {
            if parser::unsupported_dynamic_syntax(source, &err) {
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
            let line = (!matches!(input.goal, DynamicGoal::Eval)).then_some(err.span.start.line);
            let file = match &input.goal {
                DynamicGoal::Load(file) => Some(file.as_ref()),
                _ => None,
            };
            runtime.throw_dynamic_syntax(&message, line, file, offset)
        })?;
        if !self.scopes.is_empty()
            && (matches!(goal, Goal::Load) || !tree.strict && matches!(goal, Goal::Eval))
        {
            let scope = eval_bindings::var_scope(&self.scopes).ok_or(VmError::Unsupported {
                offset,
                opcode: "eval variable environment",
            })?;
            for name in eval_bindings::declarations(&tree, &tree.body) {
                if self.scopes[scope..]
                    .iter()
                    .any(|s| s.get(name).is_some_and(|entry| entry.lexical))
                {
                    let message = if matches!(goal, Goal::Load) {
                        format!("Can't create duplicate variable: '{name}'")
                    } else {
                        format!("Can't create duplicate variable in eval: '{name}'")
                    };
                    return Err(runtime.throw_error(
                        "SyntaxError",
                        &message,
                        Site {
                            offset,
                            text: source,
                        },
                    ));
                }
            }
        }
        let unit = self
            .lower(&tree, base, goal, runtime.script_loader_enabled())
            .map_err(|error| match error {
                // An early error found while lowering, such as a literal
                // the matcher rejects.
                Error::Parse(error) => {
                    let site = Site {
                        offset,
                        text: source,
                    };
                    runtime.throw_error("SyntaxError", &error.message, site)
                }
                error => VmError::Unsupported {
                    offset,
                    opcode: match error {
                        Error::Unsupported { feature, .. } => feature,
                        Error::Limit => "eval compiler limit",
                        _ => "eval binding",
                    },
                },
            })?;
        *budget = budget
            .checked_sub(unit.cost)
            .ok_or(VmError::BudgetExceeded(offset))?;
        Ok(unit)
    }

    fn lower(
        &self,
        tree: &Program,
        base: usize,
        goal: Goal,
        loadable: bool,
    ) -> Result<DynamicCode<Builtin>> {
        let mut scopes = self.scopes.clone();
        if scopes.is_empty() {
            scopes.push(Scope::new());
        }
        let simple_var_script = matches!(goal, Goal::Load)
            && eval_bindings::simple_constant_var_script(tree, &tree.body);
        let mut functions = FunctionTable {
            base: Some(base),
            loadable: loadable && !simple_var_script,
            ..Default::default()
        };
        let references = arguments::references(tree);
        let names = block_functions::block_names(tree);
        let mut eval = Compiler::new(&mut scopes, &mut functions, self.shell, &references, &names);
        eval.level = self.level;
        eval.strict = tree.strict;
        // A direct super call binds the captured receiver and runs the
        // same initializer as a call compiled in the constructor body.
        eval.instance_fields = self.instance_fields;
        eval.eval_context = self.caller;
        eval.eval = true;
        eval.loaded = matches!(goal, Goal::Load);
        eval.emit("op_enter", &[])?;
        if self.scopes.is_empty() {
            // The global variable environment is independent of an explicit
            // API receiver. Bind this lexically so arrows and direct eval see it.
            if self.explicit_receiver {
                // Script evaluation boxes primitive receivers even for strict code.
                let receiver = eval.sloppy_receiver(FIRST_ARGUMENT as i32 - 1)?;
                eval.scopes[0].insert("this".into(), Entry::local(eval.level, receiver, false));
            }
            let global = eval.static_identifier("globalThis", 0)?;
            eval.scopes[0].insert(
                eval_bindings::VAR_OBJECT.into(),
                Entry::local(eval.level, global, false),
            );
        }
        match goal {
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
                // The VM only supplies a distinct new.target here. Read
                // its prototype through normal getter/proxy dispatch, once
                // the parameter and body parse has succeeded.
                let target = interpreter::NEW_TARGET as i32;
                let done = eval.out.new_label();
                eval.out
                    .branch(opcode("op_jundefined_or_null"), &[Register(target)], done)?;
                let key = eval.constant(RuntimeValue::text("prototype"))?;
                let prototype = eval.get_member((target, key))?;
                let kind = tree.function(id);
                eval.emit_call(
                    Callee::Host(Host::DynamicPrototype {
                        asynchronous: kind.is_async,
                        generator: kind.is_generator,
                    }),
                    &[function, target, prototype],
                    (0, 0),
                    false,
                )?;
                eval.out.bind(done)?;
                eval.emit("op_ret", &[Register(function)])?;
            }
            Goal::Load | Goal::Eval => eval.body(tree, &tree.body, None, 0)?,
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
