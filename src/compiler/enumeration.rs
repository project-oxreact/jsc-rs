// SPDX-License-Identifier: LGPL-2.0-or-later AND BSD-3-Clause
// Adapted from WebKit Source/JavaScriptCore/bytecompiler/NodesCodegen.cpp
// (ForInNode and ForOfNode) and BytecodeGenerator.cpp (iterator emission).
// See WEBKIT-LICENSES and ../interpreter/COPYING.LIB.

mod async_from_sync;
mod asynchronous;

use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Keys,
    Values,
    Async,
}

pub(super) enum Consumer {
    Ordinary,
    ArrayFrom(Label),
    GroupBy(GroupByKind),
    FromEntries,
    Collection,
}

pub(super) struct IteratorRegs {
    asynchronous: Option<asynchronous::AsyncIterator>,
    // undefined calls next, false advances a cursor, true also creates
    // an array entry pair after the indexed read completes.
    pub cursor_mode: i32,
    // An observable iterator needs closing even if next was optimized.
    pub script: i32,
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
    // The script path stores the iterator and its cached next method
    // in the slots used by intrinsic iterators for state and cursor.
    pub(super) fn open_iterator(&mut self, source: i32, immediate: bool) -> Result<IteratorRegs> {
        self.open_sync_iterator(source, immediate, Consumer::Ordinary)
    }

    // An optional array-like fallback applies only to a nullish method.
    // Keep the receiver stable even when an accessor reassigns the binding.
    pub(super) fn open_sync_iterator(
        &mut self,
        source: i32,
        immediate: bool,
        consumer: Consumer,
    ) -> Result<IteratorRegs> {
        let begin = self.out.position();
        let spread = self.spread_sites.last() == Some(&begin);
        let source = self.snapshot(source)?;
        let undefined = self.constant(Word::UNDEFINED)?;
        let cursor_only = self.emit_call(
            Callee::Host(Host::NeedsIteratorCursor),
            &[source],
            (0, 0),
            false,
        )?;
        let no = self.constant(Word::FALSE)?;
        let regs = IteratorRegs {
            cursor_mode: self.snapshot(no)?,
            asynchronous: None,
            script: self.conversion_test("op_not", cursor_only)?,
            source,
            state: self.local()?,
            cursor: self.local()?,
            item: self.local()?,
            done: self.local()?,
        };
        let intrinsic = self.out.new_label();
        let ready = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(regs.script)], intrinsic)?;
        // Use the cursor's existing null/undefined diagnostics without
        // looking up a property on a nullish receiver.
        self.out.branch(
            opcode("op_jundefined_or_null"),
            &[Register(source)],
            intrinsic,
        )?;
        let method = self.iterator_method(source, (0, 0))?;
        if let Consumer::ArrayFrom(indexed) = consumer {
            self.out.branch(
                opcode("op_jundefined_or_null"),
                &[Register(method)],
                indexed,
            )?;
        }
        let callable = self.conversion_test("op_is_callable", method)?;
        let valid = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(callable)], valid)?;
        let failure = match consumer {
            Consumer::ArrayFrom(_) => Host::ArrayFromIteratorError,
            Consumer::GroupBy(kind) => Host::GroupByIteratorError(kind),
            Consumer::FromEntries => Host::FromEntriesIteratorError,
            Consumer::Collection => Host::IteratorError("Type error"),
            Consumer::Ordinary if spread => Host::IteratorError(
                "Spread syntax requires ...iterable[Symbol.iterator] to be a function",
            ),
            Consumer::Ordinary => Host::IteratorError("Value is not iterable"),
        };
        self.emit_call(Callee::Host(failure), &[source], (0, 0), false)?;
        self.out.bind(valid)?;
        let (iterator, next) = self.call_iterator_method(source, method, (0, 0))?;
        self.mov(regs.state, iterator)?;
        self.mov(regs.cursor, next)?;
        let classify = self.out.new_label();
        self.out.branch(opcode("op_jmp"), &[], classify)?;
        self.out.bind(intrinsic)?;
        if let Some(site) = self.spread_sites.last_mut()
            && *site == begin
        {
            *site = self.out.position();
        }
        self.open_cursor(regs.state, regs.cursor, source, undefined, immediate)?;
        // The implicit typed-array method creates a real array iterator.
        // Its next and return properties remain observable.
        let object = self.conversion_test("op_is_object", regs.state)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(object)], ready)?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(regs.state), Register(source)],
            ready,
        )?;
        let yes = self.constant(Word::TRUE)?;
        self.mov(regs.script, yes)?;
        let next = self.iterator_member(regs.state, "next")?;
        self.mov(regs.cursor, next)?;
        self.out.bind(classify)?;
        let mode = self.emit_call(
            Callee::Host(Host::IteratorCursorMode),
            &[regs.state, regs.cursor],
            (0, 0),
            false,
        )?;
        self.mov(regs.cursor_mode, mode)?;
        self.out
            .branch(opcode("op_jundefined_or_null"), &[Register(mode)], ready)?;
        let zero = self.constant(Word::from_i32(0))?;
        self.mov(regs.cursor, zero)?;
        self.out.bind(ready)?;
        Ok(regs)
    }

    fn open_cursor(
        &mut self,
        state: i32,
        cursor: i32,
        source: i32,
        undefined: i32,
        immediate: bool,
    ) -> Result<()> {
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
                Value::Bool(immediate),
            ],
        )
    }

    pub(super) fn iterator_next(&mut self, regs: &IteratorRegs) -> Result<()> {
        let intrinsic = self.out.new_label();
        let ready = self.out.new_label();
        self.out.branch(
            opcode("op_jnundefined_or_null"),
            &[Register(regs.cursor_mode)],
            intrinsic,
        )?;
        let result = self.iterator_call(regs.state, regs.cursor, &[], (0, 0))?;
        let done = self.iterator_member(result, "done")?;
        self.mov(regs.done, done)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(done)], ready)?;
        let item = self.iterator_member(result, "value")?;
        self.mov(regs.item, item)?;
        self.out.branch(opcode("op_jmp"), &[], ready)?;
        self.out.bind(intrinsic)?;
        self.advance_cursor(regs.done, regs.item, regs.source, regs.cursor, regs.state)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(regs.cursor_mode)], ready)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(regs.done)], ready)?;
        let pair = self.local()?;
        let zero = self.constant(Word::from_i32(0))?;
        let one = self.constant(Word::from_i32(1))?;
        self.emit("op_new_array_with_size", &[Register(pair), Register(zero)])?;
        self.set_member((pair, zero), regs.cursor, true)?;
        self.set_member((pair, one), regs.item, true)?;
        self.mov(regs.item, pair)?;
        self.out.bind(ready)?;
        Ok(())
    }

    pub(super) fn advance_cursor(
        &mut self,
        done: i32,
        item: i32,
        source: i32,
        cursor: i32,
        state: i32,
    ) -> Result<()> {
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
        kind: Kind,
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
        let (state, item, iterator) = if kind != Kind::Keys {
            let regs = if kind == Kind::Async {
                let span = p.expr(right).span;
                self.open_async_iterator(source, (span.start.offset, span.end.offset))?
            } else {
                self.open_iterator(source, true)?
            };
            self.out.bind(step)?;
            if let Some(protocol) = regs.asynchronous {
                self.async_iterator_step(&regs, protocol)?;
            } else {
                self.iterator_next(&regs)?;
            }
            self.out
                .branch(opcode("op_jtrue"), &[Register(regs.done)], stop)?;
            (regs.state, regs.item, Some(regs))
        } else {
            let regs = self.open_keys(source)?;
            self.out.bind(step)?;
            self.next_key(&regs, stop)?;
            (regs.state, regs.key, None)
        };
        if lexical {
            self.fresh_environment()?;
        }
        self.emit("op_loop_hint", &[])?;
        self.controls.push(Control::Loop { stop, step });
        let guard = iterator
            .as_ref()
            .map(|_| self.protect_iterator(Some(step)))
            .transpose()?;
        self.bind_item(p, left, item, depth)?;
        self.statement(p, body, depth)?;
        self.controls.pop();
        if let Some((guard, iter)) = guard.zip(iterator) {
            self.finish_iterator(guard, &iter, step)?;
        } else {
            self.out.branch(opcode("op_jmp"), &[], step)?;
        }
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
        self.require_iterator_result(result, call)?;
        Ok(result)
    }

    fn require_iterator_result(&mut self, result: i32, call: (usize, usize)) -> Result<()> {
        let valid = self.out.new_label();
        let check = self.local()?;
        self.emit("op_is_object", &[Register(check), Register(result)])?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(check)], valid)?;
        self.iterator_error("Iterator result interface is not an object.", call)?;
        self.out.bind(valid)?;
        Ok(())
    }

    pub(super) fn close_loop_iterator(&mut self, regs: &IteratorRegs) -> Result<()> {
        match regs.asynchronous {
            Some(protocol) => self.close_async_iterator(regs, protocol),
            None => self.close_iterator(regs.state, (0, 0)),
        }
    }

    // Cache next exactly once. Return and throw are looked up on each
    // abrupt resumption, even if the iterator has changed its prototype.
    pub(super) fn script_iterator(
        &mut self,
        source: i32,
        call: (usize, usize),
    ) -> Result<(i32, i32)> {
        let method = self.iterator_method(source, call)?;
        self.call_iterator_method(source, method, call)
    }

    fn iterator_method(&mut self, source: i32, call: (usize, usize)) -> Result<i32> {
        let key = self.emit_call(
            Callee::Host(Host::WellKnownSymbol(interpreter::WellKnown::Iterator)),
            &[],
            call,
            false,
        )?;
        self.get_member((source, key))
    }

    fn call_iterator_method(
        &mut self,
        source: i32,
        method: i32,
        call: (usize, usize),
    ) -> Result<(i32, i32)> {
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
