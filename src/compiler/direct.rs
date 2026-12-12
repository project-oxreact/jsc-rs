// SPDX-License-Identifier: BSD-3-Clause
// Function name scope ordering follows WebKit Source/JavaScriptCore/
// bytecompiler/BytecodeGenerator.cpp. See WEBKIT-LICENSES.

//! Reserve a code block before compiling its body so recursion needs no
//! runtime function object. An expression body sees the lexical environment
//! at its definition. No register from that environment is accessible.

use super::*;
use crate::parser::{Function, FunctionId};

impl Compiler<'_> {
    fn reserve_function(&mut self) -> usize {
        let slot = self.functions.len();
        self.functions.push(None);
        slot
    }

    // A declaration may run before any script statement, even when its
    // source follows a const initializer. Reserve all declaration names
    // for mutual recursion and compile with all script lexicals pending.
    pub(super) fn compile_declarations(&mut self, p: &Program, body: &[StmtId]) -> Result<()> {
        let mut declarations = Vec::new();
        for &stmt in body {
            if let StmtKind::Function(id) = p.stmt(stmt).kind {
                let function = p.function(id);
                let name = function.name.as_ref().expect("declaration has a name");
                let slot = self.reserve_function();
                if matches!(
                    name.as_str(),
                    "undefined" | "NaN" | "Infinity" | "arguments"
                ) || self.scopes[0]
                    .insert(name.clone(), Binding::Function(slot))
                    .is_some()
                {
                    return Err(Error::Binding {
                        offset: function.span.start.offset,
                        name: name.clone(),
                    });
                }
                declarations.push((slot, function));
            }
        }
        for (slot, function) in declarations {
            self.compile_function(p, function, slot, 0)?;
        }
        Ok(())
    }

    pub(super) fn direct_function(
        &mut self,
        p: &Program,
        id: FunctionId,
        binding: Option<&str>,
        depth: u16,
    ) -> Result<usize> {
        let function = p.function(id);
        let slot = self.reserve_function();
        // Evaluating a function literal cannot call its body. The const
        // binding is therefore initialized by the time the body can run.
        if let Some(name) = binding {
            self.scopes
                .last_mut()
                .unwrap()
                .insert(name.into(), Binding::Function(slot));
        }
        // A named expression has a private name outside its parameter and
        // var scopes. It is invisible even to its own call's arguments.
        if let Some(name) = &function.name {
            self.scopes
                .push(Scope::from([(name.clone(), Binding::Function(slot))]));
        }
        self.compile_function(p, function, slot, depth)?;
        if function.name.is_some() {
            self.scopes.pop();
        }
        Ok(slot)
    }

    fn compile_function(
        &mut self,
        p: &Program,
        function: &Function,
        slot: usize,
        depth: u16,
    ) -> Result<()> {
        let mut child = Compiler::new(self.scopes, self.functions, self.shell);
        child.strict = function.strict;
        child.body(p, &function.body, &function.params, depth)?;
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
            ExprKind::Identifier(name) => match self.binding(name) {
                Some(Binding::Function(index)) => Callee::Function(index),
                Some(Binding::Pending) => {
                    return Err(Error::Binding {
                        offset,
                        name: name.clone(),
                    });
                }
                Some(Binding::Captured) => {
                    return Err(Error::Unsupported {
                        offset,
                        feature: "captured variable",
                    });
                }
                // Shell execution already uses separate interpreted frames.
                // These hints cannot enable a tier or skip argument effects.
                None if self.shell
                    && matches!(
                        name.as_str(),
                        "noInline" | "neverInlineFunction" | "noDFG" | "noFTL"
                    )
                    && matches!(arguments, [arg] if matches!(
                        &p.expr(*arg).kind, ExprKind::Identifier(id)
                            if matches!(self.binding(id), Some(Binding::Function(_)))
                    )) =>
                {
                    return self.constant(Word::UNDEFINED);
                }
                None => Callee::Host(self.builtin(name).ok_or_else(unsupported)?),
                _ => return Err(unsupported()),
            },
            ExprKind::Member { object, property } => {
                let host = self.method(p, *object, property).ok_or_else(unsupported)?;
                if matches!(
                    host,
                    Host::StringMethod(_)
                        | Host::ArrayMethod(_)
                        | Host::NumberMethod(_)
                        | Host::RegExpMethod(_)
                ) {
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
            inputs.push(self.expr(p, arg, next)?)
        }
        if let Some(label) = skip_arguments {
            self.out.bind(label)?;
        }
        self.emit_call(callee, &inputs, call, construct)
    }

    // Keep call emission off the recursive path while compiling nested
    // bodies and arguments. All input expressions have been evaluated.
    fn emit_call(
        &mut self,
        callee: Callee<Host>,
        inputs: &[i32],
        call: (usize, usize),
        construct: bool,
    ) -> Result<i32> {
        let dst = self.local()?;
        // Reserve a symbolic callee in the side table. No VM pointer is embedded.
        let target = self.local()?;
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
        };
        self.calls.insert(site.offset(), (target, callee));
        Ok(dst)
    }
}
