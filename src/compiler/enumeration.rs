// SPDX-License-Identifier: LGPL-2.0-or-later AND BSD-3-Clause
// Adapted from WebKit Source/JavaScriptCore/bytecompiler/NodesCodegen.cpp
// (ForInNode and ForOfNode) and BytecodeGenerator.cpp (iterator emission).
// See WEBKIT-LICENSES and ../interpreter/COPYING.LIB.

use super::*;

pub(super) struct IteratorRegs {
    source: i32,
    cursor: i32,
    pub state: i32,
    pub item: i32,
    pub done: i32,
}

pub(super) struct KeyRegs {
    source: i32,
    cursor: i32,
    mode: i32,
    pub state: i32,
    pub key: i32,
}

impl Compiler<'_> {
    // Intrinsic iterators have no user return hook or separate call frame.
    pub(super) fn open_iterator(&mut self, source: i32, immediate: bool) -> Result<IteratorRegs> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let regs = IteratorRegs {
            source,
            state: self.local()?,
            cursor: self.local()?,
            item: self.local()?,
            done: self.local()?,
        };
        self.emit(
            "op_iterator_open",
            &[
                Register(regs.state),
                Register(regs.cursor),
                Register(undefined),
                Register(source),
                Unsigned(0),
                Unsigned(0),
                Unsigned(0),
                Unsigned(0),
                Value::Bool(immediate),
            ],
        )?;
        Ok(regs)
    }

    pub(super) fn iterator_next(&mut self, regs: &IteratorRegs) -> Result<()> {
        self.emit(
            "op_iterator_next",
            &[
                Register(regs.done),
                Register(regs.item),
                Register(regs.source),
                Register(regs.cursor),
                Register(regs.state),
                Unsigned(0),
                Unsigned(0),
                Unsigned(0),
                Unsigned(0),
            ],
        )
    }

    pub(super) fn open_keys(&mut self, source: i32) -> Result<KeyRegs> {
        let zero = self.constant(Word::from_i32(0))?;
        let regs = KeyRegs {
            source,
            state: self.local()?,
            cursor: self.snapshot(zero)?,
            key: self.local()?,
            mode: self.snapshot(zero)?,
        };
        self.emit(
            "op_get_property_enumerator",
            &[Register(regs.state), Register(source)],
        )?;
        Ok(regs)
    }

    pub(super) fn next_key(&mut self, regs: &KeyRegs, stop: Label) -> Result<()> {
        self.emit(
            "op_enumerator_next",
            &[
                Register(regs.key),
                Register(regs.mode),
                Register(regs.cursor),
                Register(regs.source),
                Register(regs.state),
            ],
        )?;
        // Undefined is distinct from every string key, including "".
        self.out
            .branch(opcode("op_jundefined_or_null"), &[Register(regs.key)], stop)?;
        Ok(())
    }

    pub(super) fn is_own_key(&mut self, regs: &KeyRegs) -> Result<i32> {
        let dst = self.local()?;
        self.emit(
            "op_enumerator_has_own_property",
            &[
                Register(dst),
                Register(regs.source),
                Register(regs.mode),
                Register(regs.key),
                Register(regs.cursor),
                Register(regs.state),
            ],
        )?;
        Ok(dst)
    }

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
        let lexical = Self::lexical_header(left).is_some();
        if lexical && !self.controls.is_empty() {
            self.fresh_environment()?;
        }
        match left {
            // Sloppy for-in permits an initializer for a simple var only.
            ForInit::Declaration(decl) if decl.kind == DeclKind::Var => {
                self.declaration(p, decl, depth)?
            }
            ForInit::Declaration(decl) => self.reserve(p, decl)?,
            ForInit::PatternDeclaration(pattern) => {
                self.reserve(p, &destructuring::declarations(pattern))?
            }
            ForInit::Expression(_) => {}
        }
        let source = self.expr(p, right, depth)?;
        let undefined = self.constant(Word::UNDEFINED)?;
        if self.is_script() {
            self.mov(self.completion, undefined)?;
        }
        let step = self.out.new_label();
        let stop = self.out.new_label();
        let (state, item) = if of {
            let regs = self.open_iterator(source, true)?;
            self.out.bind(step)?;
            self.iterator_next(&regs)?;
            self.out
                .branch(opcode("op_jtrue"), &[Register(regs.done)], stop)?;
            (regs.state, regs.item)
        } else {
            let regs = self.open_keys(source)?;
            self.out.bind(step)?;
            self.next_key(&regs, stop)?;
            (regs.state, regs.key)
        };
        if lexical {
            self.fresh_environment()?;
        }
        self.emit("op_loop_hint", &[])?;
        self.bind_item(p, left, item, depth)?;
        self.controls.push(Control::Loop { stop, step });
        self.statement(p, body, depth)?;
        self.controls.pop();
        self.out.branch(opcode("op_jmp"), &[], step)?;
        self.out.bind(stop)?;
        self.mov(state, undefined)?;
        self.leave_scope();
        Ok(())
    }
}

impl Compiler<'_> {
    pub(super) fn iterator_member(&mut self, object: i32, name: &str) -> Result<i32> {
        let key = self.constant(RuntimeValue::text(name))?;
        self.get_member((object, key))
    }

    pub(super) fn iterator_error(
        &mut self,
        message: &'static str,
        call: (usize, usize),
    ) -> Result<()> {
        self.emit_call(Callee::Host(Host::IteratorError(message)), &[], call, false)?;
        Ok(())
    }

    pub(super) fn iterator_call(
        &mut self,
        receiver: i32,
        method: i32,
        args: &[i32],
        call: (usize, usize),
    ) -> Result<i32> {
        let result = self.emit_call_with_receiver(
            Callee::Register(method),
            args,
            call,
            false,
            Some(receiver),
        )?;
        let valid = self.out.new_label();
        let check = self.local()?;
        self.emit("op_is_object", &[Register(check), Register(result)])?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(check)], valid)?;
        self.iterator_error("Iterator result interface is not an object.", call)?;
        self.out.bind(valid)?;
        Ok(result)
    }

    // Cache next exactly once. Return and throw are looked up on each
    // abrupt resumption, even if the iterator has changed its prototype.
    pub(super) fn script_iterator(
        &mut self,
        source: i32,
        call: (usize, usize),
    ) -> Result<(i32, i32)> {
        let key = self.emit_call(
            Callee::Host(Host::WellKnownSymbol(interpreter::WellKnown::Iterator)),
            &[],
            call,
            false,
        )?;
        let method = self.get_member((source, key))?;
        let iterator = self.iterator_call(source, method, &[], call)?;
        let next = self.iterator_member(iterator, "next")?;
        Ok((iterator, next))
    }

    pub(super) fn close_iterator(&mut self, iterator: i32, call: (usize, usize)) -> Result<()> {
        let close = self.iterator_member(iterator, "return")?;
        let missing = self.out.new_label();
        self.out
            .branch(opcode("op_jundefined_or_null"), &[Register(close)], missing)?;
        self.iterator_call(iterator, close, &[], call)?;
        self.out.bind(missing)?;
        Ok(())
    }
}
