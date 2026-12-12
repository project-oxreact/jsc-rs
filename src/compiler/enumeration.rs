// SPDX-License-Identifier: LGPL-2.0-or-later AND BSD-3-Clause
// Adapted from WebKit Source/JavaScriptCore/bytecompiler/NodesCodegen.cpp
// (ForInNode and ForOfNode) and BytecodeGenerator.cpp (iterator emission).
// See WEBKIT-LICENSES and ../interpreter/COPYING.LIB.

use super::*;

impl Compiler<'_> {
    pub(super) fn enumeration(
        &mut self,
        p: &Program,
        left: &ForInit,
        right: ExprId,
        body: StmtId,
        of: bool,
        depth: u16,
    ) -> Result<()> {
        self.scopes.push(Scope::new());
        if let ForInit::Declaration(decl) = left {
            // Sloppy for-in permits a var initializer, evaluated even when
            // there are no keys. Lexical names shadow the RHS while pending.
            if decl.kind == DeclKind::Var {
                self.declaration(p, decl, depth)?;
            } else {
                self.reserve(decl);
            }
        }
        let source = self.expr(p, right, depth)?;
        let undefined = self.constant(Word::UNDEFINED)?;
        if self.is_script() {
            self.mov(self.completion, undefined)?;
        }
        let step = self.out.new_label();
        let stop = self.out.new_label();
        let state = self.local()?;
        let cursor = self.local()?;
        let item = self.local()?;
        if of {
            // Our VM only opens intrinsic array/string iterators. There is
            // no user call frame, symbol lookup or return hook on this path.
            self.emit(
                "op_iterator_open",
                &[
                    Register(state),
                    Register(cursor),
                    Register(undefined),
                    Register(source),
                    Unsigned(0),
                    Unsigned(0),
                    Unsigned(0),
                    Unsigned(0),
                    Value::Bool(true),
                ],
            )?;
            let done = self.local()?;
            self.out.bind(step)?;
            self.emit(
                "op_iterator_next",
                &[
                    Register(done),
                    Register(item),
                    Register(source),
                    Register(cursor),
                    Register(state),
                    Unsigned(0),
                    Unsigned(0),
                    Unsigned(0),
                    Unsigned(0),
                ],
            )?;
            self.out
                .branch(opcode("op_jtrue"), &[Register(done)], stop)?;
        } else {
            let zero = self.constant(Word::from_i32(0))?;
            let mode = self.snapshot(zero)?;
            self.mov(cursor, zero)?;
            self.emit(
                "op_get_property_enumerator",
                &[Register(state), Register(source)],
            )?;
            self.out.bind(step)?;
            self.emit(
                "op_enumerator_next",
                &[
                    Register(item),
                    Register(mode),
                    Register(cursor),
                    Register(source),
                    Register(state),
                ],
            )?;
            // Undefined is distinct from every string key, including "".
            self.out
                .branch(opcode("op_jundefined_or_null"), &[Register(item)], stop)?;
        }
        self.bind_item(p, left, item, depth)?;
        self.loops.push((stop, step));
        self.statement(p, body, depth)?;
        self.loops.pop();
        self.out.branch(opcode("op_jmp"), &[], step)?;
        self.out.bind(stop)?;
        self.mov(state, undefined)?;
        self.scopes.pop();
        Ok(())
    }

    // The reference is evaluated after a successful step, once per item.
    // A single lexical register suffices while captured bindings are rejected.
    fn bind_item(&mut self, p: &Program, left: &ForInit, item: i32, depth: u16) -> Result<()> {
        let dst = match left {
            ForInit::Declaration(decl) => {
                let binding = &decl.bindings[0];
                if decl.kind != DeclKind::Var {
                    self.scopes.last_mut().unwrap().insert(
                        binding.name.clone(),
                        Binding::Local {
                            reg: item,
                            mutable: decl.kind == DeclKind::Let,
                        },
                    );
                    return Ok(());
                }
                let Some(Binding::Local { reg, mutable: true }) = self.binding(&binding.name)
                else {
                    return Err(Error::Binding {
                        offset: binding.span.start.offset,
                        name: binding.name.clone(),
                    });
                };
                reg
            }
            ForInit::Expression(id) => {
                if let ExprKind::Member { object, property } = &p.expr(*id).kind {
                    let pair = self.member(p, *object, property, depth)?;
                    return self.set_member(pair, item, false);
                }
                self.target(p, *id)?
            }
        };
        self.mov(dst, item)
    }
}
