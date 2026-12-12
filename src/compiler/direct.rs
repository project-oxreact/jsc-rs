// SPDX-License-Identifier: BSD-3-Clause
// Function name scope ordering follows WebKit Source/JavaScriptCore/
// bytecompiler/BytecodeGenerator.cpp. See WEBKIT-LICENSES.

//! Reserve a code block before compiling its body so recursion needs no
//! runtime function object. An expression body sees the lexical environment
//! at its definition, even when invoked by a sibling or recursive caller.

use super::*;
use crate::parser::FunctionId;

impl Compiler<'_> {
    pub(super) fn reserve_function(&mut self) -> usize {
        let slot = self.functions.len();
        self.functions.push(None);
        slot
    }

    // A declaration may run before any script statement, even when its
    // source follows a const initializer. Reserve all declaration names
    // for mutual recursion and compile with all script lexicals pending.
    pub(super) fn compile_declarations(
        &mut self,
        p: &Program,
        body: &[StmtId],
        depth: u16,
    ) -> Result<()> {
        let mut declarations = Vec::new();
        for &stmt in body {
            if let StmtKind::Function(id) = p.stmt(stmt).kind {
                let function = p.function(id);
                let name = function.name.as_ref().expect("declaration has a name");
                let slot = self.reserve_function();
                if matches!(
                    name.as_str(),
                    "undefined" | "NaN" | "Infinity" | "arguments"
                ) || self.scopes[self.base]
                    .insert(name.clone(), Entry::function(slot))
                    .is_some()
                {
                    return Err(Error::Binding {
                        offset: function.span.start.offset,
                        name: name.clone(),
                    });
                }
                declarations.push((slot, id));
            }
        }
        for (slot, id) in declarations {
            self.compile_function(p, id, slot, depth + 1)?;
        }
        Ok(())
    }

    pub(super) fn direct_function(
        &mut self,
        p: &Program,
        id: FunctionId,
        reserved: Option<usize>,
        depth: u16,
    ) -> Result<usize> {
        let function = p.function(id);
        let slot = reserved.unwrap_or_else(|| self.reserve_function());
        // A named expression has a private name outside its parameter and
        // var scopes. It is invisible even to its own call's arguments.
        if let Some(name) = &function.name {
            self.scopes
                .push(Scope::from([(name.clone(), Entry::function(slot))]));
        }
        self.compile_function(p, id, slot, depth)?;
        if function.name.is_some() {
            self.scopes.pop();
        }
        Ok(slot)
    }

    fn compile_function(
        &mut self,
        p: &Program,
        id: FunctionId,
        slot: usize,
        depth: u16,
    ) -> Result<()> {
        let function = p.function(id);
        let mut child = Compiler::new(
            self.scopes,
            self.functions,
            self.shell,
            self.argument_references,
        );
        child.level = self.level + 1;
        child.strict = function.strict;
        child.emit("op_enter", &[])?;
        child.parameters(&function.params, self.argument_references[id.0])?;
        child.body(p, &function.body, depth)?;
        self.functions[slot] = Some(child.finish(function.params.len())?);
        Ok(())
    }

    pub(super) fn call(
        &mut self,
        p: &Program,
        callee: ExprId,
        arguments: &[ExprId],
        call: (usize, usize),
        next: u16,
        construct: bool,
    ) -> Result<i32> {
        let offset = call.0;
        let unsupported = || Error::Unsupported {
            offset,
            feature: "call target",
        };
        let mut inputs = Vec::new();
        let mut skip_arguments = None;
        let callee = match &p.expr(callee).kind {
            ExprKind::Function(id) | ExprKind::Arrow { function: id, .. } => {
                Callee::Function(self.direct_function(p, *id, None, next)?)
            }
            ExprKind::Identifier(name) => match self.resolve(name)? {
                Some(Binding::Function(index)) => Callee::Function(index),
                Some(Binding::Local { slot, .. }) if self.is_parameter(name) => {
                    // Evaluate the callee before any argument can reassign it.
                    Callee::Parameter(self.load(slot)?)
                }
                // Shell execution already uses separate interpreted frames.
                // These hints cannot enable a tier or skip argument effects.
                None if self.shell
                    && matches!(
                        name.as_str(),
                        "noInline" | "neverInlineFunction" | "noDFG" | "noFTL"
                    )
                    && let [arg] = arguments
                    && let ExprKind::Identifier(id) = &p.expr(*arg).kind
                    && matches!(self.resolve(id)?, Some(Binding::Function(_))) =>
                {
                    return self.constant(Word::UNDEFINED);
                }
                None => Callee::Host(self.builtin(name).ok_or_else(unsupported)?),
                _ => return Err(unsupported()),
            },
            ExprKind::Member { object, property } => {
                let host = self.method(p, *object, property).ok_or_else(unsupported)?;
                if host.takes_receiver() {
                    // The host ABI omits `this`. Pass the evaluated receiver
                    // as a hidden first argument, before any argument effects.
                    let receiver = self.expr(p, *object, next)?;
                    inputs.push(receiver);
                    if !arguments.is_empty() {
                        // Nullish member access fails before evaluating arguments.
                        let failure = self.out.new_label();
                        self.out.branch(
                            opcode("op_jundefined_or_null"),
                            &[Register(receiver)],
                            failure,
                        )?;
                        skip_arguments = Some(failure);
                    }
                }
                Callee::Host(host)
            }
            _ => return Err(unsupported()),
        };
        for &arg in arguments {
            let input = match &p.expr(arg).kind {
                ExprKind::Function(id) | ExprKind::Arrow { function: id, .. }
                    if !matches!(callee, Callee::Host(_)) =>
                {
                    let index = self.direct_function(p, *id, None, next)?;
                    let dst = self.local()?;
                    // The owning activation provides the lexical scope. The
                    // scope register is reserved for the bytecode layout.
                    self.emit(
                        "op_new_func_exp",
                        &[
                            Register(dst),
                            Register(self.completion),
                            Unsigned(u32::try_from(index).map_err(|_| Error::Limit)?),
                        ],
                    )?;
                    dst
                }
                _ => self.expr(p, arg, next)?,
            };
            inputs.push(input);
        }
        if let Some(label) = skip_arguments {
            self.out.bind(label)?;
        }
        self.emit_call(callee, &inputs, call, construct)
    }

    // Keep call emission off the recursive path while compiling nested
    // bodies and arguments. All input expressions have been evaluated.
    pub(super) fn emit_call(
        &mut self,
        callee: Callee<Host>,
        inputs: &[i32],
        call: (usize, usize),
        construct: bool,
    ) -> Result<i32> {
        let dst = self.local()?;
        // Reserve a symbolic callee in the side table. No VM pointer is embedded.
        let target = match callee {
            Callee::Parameter(reg) => reg,
            _ => self.local()?,
        };
        for src in inputs.iter().rev() {
            let arg = self.local()?;
            self.mov(arg, *src)?;
        }
        let this = self.local()?;
        let argc = inputs.len() as u32 + 1;
        let site = self.out.emit(
            opcode("op_call"),
            &[
                Register(dst),
                Register(target),
                Unsigned(argc),
                Unsigned(this.unsigned_abs() + FIRST_ARGUMENT as u32 - 1),
                Unsigned(0),
            ],
        )?;
        let callee = match callee {
            Callee::Host(host) => Callee::Host(Builtin {
                host,
                offset: site.offset(),
                call,
                construct,
            }),
            Callee::Function(index) => Callee::Function(index),
            Callee::Parameter(reg) => Callee::Parameter(reg),
        };
        self.calls.insert(site.offset(), (target, callee));
        Ok(dst)
    }
}
