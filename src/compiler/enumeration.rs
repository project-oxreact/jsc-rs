// SPDX-License-Identifier: LGPL-2.0-or-later AND BSD-3-Clause
// Adapted from WebKit Source/JavaScriptCore/bytecompiler/NodesCodegen.cpp
// (ForInNode and ForOfNode) and BytecodeGenerator.cpp (iterator emission).
// See WEBKIT-LICENSES and ../interpreter/COPYING.LIB.

mod async_from_sync;
mod asynchronous;

use super::*;
use crate::interpreter::ReflectMethod;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Keys,
    Values,
    Async,
}

pub(super) enum Consumer {
    Ordinary,
    ArrayFrom { indexed: Label, result: i32 },
    Typed { indexed: Label },
    GroupBy(GroupByKind),
    FromEntries,
    Collection,
    SumPrecise,
}

pub(super) struct IteratorRegs {
    asynchronous: Option<asynchronous::AsyncIterator>,
    // undefined calls next, false advances a cursor, true also creates
    // an array entry pair after the indexed read completes. An object
    // is the target of a borrowed array iterator with observable length.
    pub cursor_mode: i32,
    // An observable iterator needs closing even if next was optimized.
    pub script: i32,
    source: i32,
    pub cursor: i32,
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
    slow: i32,
    keys: i32,
    slow_index: i32,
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
        let method = self.snapshot(undefined)?;
        let yes = self.constant(Word::TRUE)?;
        let regs = IteratorRegs {
            cursor_mode: self.local()?,
            asynchronous: None,
            script: self.snapshot(yes)?,
            source,
            state: self.local()?,
            cursor: self.local()?,
            item: self.local()?,
            done: self.local()?,
        };
        let open = self.out.new_label();
        // Use the cursor's existing null/undefined diagnostics without
        // looking up a property on a nullish receiver.
        self.out
            .branch(opcode("op_jundefined_or_null"), &[Register(source)], open)?;
        let resolved = self.iterator_method(source, (0, 0))?;
        self.mov(method, resolved)?;
        if let Consumer::ArrayFrom { indexed, .. } | Consumer::Typed { indexed } = consumer {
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
            Consumer::ArrayFrom { .. } => Host::ArrayFromIteratorError,
            Consumer::GroupBy(kind) => Host::GroupByIteratorError(kind),
            Consumer::Collection | Consumer::SumPrecise => Host::IteratorError("Type error"),
            Consumer::Ordinary if spread => Host::IteratorError(
                "Spread syntax requires ...iterable[Symbol.iterator] to be a function",
            ),
            Consumer::Ordinary | Consumer::FromEntries | Consumer::Typed { .. } => {
                Host::NotIterable
            }
        };
        self.emit_call(Callee::Host(failure), &[source], (0, 0), false)?;
        self.out.bind(valid)?;
        self.out.bind(open)?;
        if let Consumer::ArrayFrom { result, .. } = consumer {
            self.array_static_result(result, None)?;
        }
        if let Some(site) = self.spread_sites.last_mut()
            && *site == begin
        {
            *site = self.out.position();
        }
        // The opcode can create an array iterator for the resolved
        // intrinsic values function. Other callables enter a VM frame.
        self.open_cursor(regs.state, regs.cursor, source, method, immediate)?;
        let opened = self.out.new_label();
        self.out.branch(
            opcode("op_jnundefined_or_null"),
            &[Register(regs.state)],
            opened,
        )?;
        let iterator = self.iterator_call(source, method, &[], (0, 0))?;
        self.mov(regs.state, iterator)?;
        self.out.bind(opened)?;
        let next = self.iterator_member(regs.state, "next")?;
        self.mov(regs.cursor, next)?;
        self.classify_iterator(regs)
    }

    // Helpers use GetIteratorDirect, with no Symbol.iterator lookup.
    pub(super) fn direct_iterator(&mut self, state: i32, next: i32) -> Result<IteratorRegs> {
        let regs = IteratorRegs {
            asynchronous: None,
            cursor_mode: self.local()?,
            script: self.constant(Word::TRUE)?,
            source: state,
            cursor: self.snapshot(next)?,
            state,
            item: self.local()?,
            done: self.local()?,
        };
        self.classify_iterator(regs)
    }

    fn classify_iterator(&mut self, regs: IteratorRegs) -> Result<IteratorRegs> {
        let ready = self.out.new_label();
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
        method: i32,
        immediate: bool,
    ) -> Result<()> {
        self.emit(
            "op_iterator_open",
            &[
                Register(state),
                Register(cursor),
                Register(method),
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
        self.iterator_step(regs, None)
    }

    // A skipped result still observes done. Intrinsic cursors obtain
    // their value during next itself, before this decision is made.
    pub(super) fn iterator_step(&mut self, regs: &IteratorRegs, skip: Option<i32>) -> Result<()> {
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
        if let Some(skip) = skip {
            self.out
                .branch(opcode("op_jtrue"), &[Register(skip)], ready)?;
        }
        let item = self.iterator_member(result, "value")?;
        self.mov(regs.item, item)?;
        self.out.branch(opcode("op_jmp"), &[], ready)?;
        self.out.bind(intrinsic)?;
        let direct = self.out.new_label();
        let pair_ready = self.out.new_label();
        let yes = self.constant(Word::TRUE)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(regs.cursor_mode)], direct)?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(regs.cursor_mode), Register(yes)],
            direct,
        )?;
        self.borrowed_array_step(regs, ready, pair_ready)?;
        self.out.bind(direct)?;
        self.advance_cursor(regs.done, regs.item, regs.source, regs.cursor, regs.state)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(regs.cursor_mode)], ready)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(regs.done)], ready)?;
        self.out.bind(pair_ready)?;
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

    fn borrowed_array_step(
        &mut self,
        regs: &IteratorRegs,
        ready: Label,
        pair: Label,
    ) -> Result<()> {
        let index = self.emit_call(
            Callee::Host(Host::ArrayCursorIndex),
            &[regs.state],
            (0, 0),
            false,
        )?;
        self.emit(
            "op_is_undefined_or_null",
            &[Register(regs.done), Register(index)],
        )?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(regs.done)], ready)?;
        let length = self.iterator_member(regs.cursor_mode, "length")?;
        let length = self.primitive(length, (0, 0), conversion::Hint::Number)?;
        let kind = self.emit_call(
            Callee::Host(Host::AdvanceBorrowedArray),
            &[regs.state, index, length],
            (0, 0),
            false,
        )?;
        self.emit(
            "op_is_undefined_or_null",
            &[Register(regs.done), Register(kind)],
        )?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(regs.done)], ready)?;
        let keys = self.constant(Word::from_i32(0))?;
        self.mov(regs.item, index)?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(kind), Register(keys)],
            ready,
        )?;
        let value = self.get_member((regs.cursor_mode, index))?;
        self.mov(regs.item, value)?;
        self.mov(regs.cursor, index)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(kind)], pair)?;
        self.out.branch(opcode("op_jmp"), &[], ready)?;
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
            slow: self.local()?,
            keys: self.local()?,
            slow_index: self.snapshot(zero)?,
        };
        let slow = self.emit_call(Callee::Host(Host::ForInHasProxy), &[source], (0, 0), false)?;
        self.mov(regs.slow, slow)?;
        let fast = self.out.new_label();
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(regs.slow)], fast)?;
        // Proxy-aware snapshot: own string keys of the source and each
        // prototype, in chain order, through the suspendable Reflect calls.
        let raw = self.local()?;
        self.emit("op_new_array_with_size", &[Register(raw), Register(zero)])?;
        let current = self.snapshot(source)?;
        let chain_step = self.out.new_label();
        let chain_done = self.out.new_label();
        self.out.bind(chain_step)?;
        self.out.branch(
            opcode("op_jundefined_or_null"),
            &[Register(current)],
            chain_done,
        )?;
        let own = self.emit_call(
            Callee::Host(Host::Reflect(ReflectMethod::OwnKeys)),
            &[current],
            (0, 0),
            false,
        )?;
        let own = self.emit_call(
            Callee::Host(Host::ClassKeyOrder),
            &[current, own],
            (0, 0),
            false,
        )?;
        let appended = self.emit_call(
            Callee::Host(Host::ForInAppendKeys),
            &[raw, own, current],
            (0, 0),
            false,
        )?;
        self.mov(raw, appended)?;
        let prototype = self.emit_call(
            Callee::Host(Host::Reflect(ReflectMethod::GetPrototypeOf)),
            &[current],
            (0, 0),
            false,
        )?;
        self.mov(current, prototype)?;
        self.out.branch(opcode("op_jmp"), &[], chain_step)?;
        self.out.bind(chain_done)?;
        let unique = self.emit_call(Callee::Host(Host::ForInUniqueKeys), &[raw], (0, 0), false)?;
        self.mov(regs.keys, unique)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(fast)?;
        self.emit(
            "op_get_property_enumerator",
            &[Register(regs.state), Register(source)],
        )?;
        self.out.bind(done)?;
        Ok(regs)
    }

    pub(super) fn next_key(&mut self, regs: &KeyRegs, stop: Label) -> Result<()> {
        let fast = self.out.new_label();
        let done = self.out.new_label();
        let recheck = self.out.new_label();
        let missing = self.out.new_label();
        let rejected = self.out.new_label();
        let have = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(regs.slow)], fast)?;
        // Find the next snapshot key that remains enumerable on the source.
        let slow_step = self.out.new_label();
        let enumerable = self.constant(RuntimeValue::text("enumerable"))?;
        let undefined = self.constant(Word::UNDEFINED)?;
        self.out.bind(slow_step)?;
        let length_key = self.constant(RuntimeValue::text("length"))?;
        let length = self.get_member((regs.keys, length_key))?;
        let more = self.binary(BinaryOp::Lt, regs.slow_index, length, 0)?;
        let exhausted = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(more)], exhausted)?;
        let key = self.get_member((regs.keys, regs.slow_index))?;
        self.mov(regs.key, key)?;
        self.emit("op_inc", &[Register(regs.slow_index), Unsigned(0)])?;
        let object = self.snapshot(regs.source)?;
        self.out.bind(recheck)?;
        self.out.branch(
            opcode("op_jundefined_or_null"),
            &[Register(object)],
            rejected,
        )?;
        // A C class lists names which it need only have, not enumerate.
        let ordinary = self.out.new_label();
        let forwarded = self.constant(Word::from_bool(true))?;
        let listed = self.emit_call(
            Callee::Host(Host::ClassListedKey),
            &[object, regs.key, forwarded],
            (0, 0),
            false,
        )?;
        self.out.branch(
            opcode("op_jundefined_or_null"),
            &[Register(listed)],
            rejected,
        )?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(listed)], ordinary)?;
        let present = self.emit_call(
            Callee::Host(Host::Reflect(ReflectMethod::Has)),
            &[object, regs.key],
            (0, 0),
            false,
        )?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(present)], have)?;
        self.out.branch(opcode("op_jmp"), &[], rejected)?;
        self.out.bind(ordinary)?;
        let descriptor = self.emit_call(
            Callee::Host(Host::Reflect(ReflectMethod::GetOwnPropertyDescriptor)),
            &[object, key],
            (0, 0),
            false,
        )?;
        self.out.branch(
            opcode("op_jundefined_or_null"),
            &[Register(descriptor)],
            missing,
        )?;
        let present = self.get_member((descriptor, enumerable))?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(present)], have)?;
        self.out.branch(opcode("op_jmp"), &[], rejected)?;
        self.out.bind(missing)?;
        let prototype = self.emit_call(
            Callee::Host(Host::Reflect(ReflectMethod::GetPrototypeOf)),
            &[object],
            (0, 0),
            false,
        )?;
        self.mov(object, prototype)?;
        self.out.branch(opcode("op_jmp"), &[], recheck)?;
        self.out.bind(rejected)?;
        self.out.branch(opcode("op_jmp"), &[], slow_step)?;
        self.out.bind(exhausted)?;
        self.mov(regs.key, undefined)?;
        self.out.branch(opcode("op_jmp"), &[], stop)?;
        self.out.bind(have)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(fast)?;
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
        self.out.bind(done)?;
        self.out
            .branch(opcode("op_jundefined_or_null"), &[Register(regs.key)], stop)?;
        Ok(())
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
        // JSC's ForInNode and ForOfNode reject a call target before even
        // evaluating the source, including for empty or throwing iterables.
        if let ForInit::Expression(id) = left
            && matches!(p.expr(*id).kind, ExprKind::Call { .. })
        {
            let message = if kind == Kind::Keys {
                "Left side of for-in statement is not a reference."
            } else {
                "Left side of for-of statement is not a reference."
            };
            self.call_target_error(p, *id, depth, message)?;
            return Ok(());
        }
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
            if regs.asynchronous.is_some() {
                self.async_iterator_step(&regs)?;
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
        // Per-iteration resources close even on a local continue, before
        // the iterator guard decides whether the iterator must close.
        let resources = self.resources.len();
        self.bind_item(p, left, item, depth)?;
        self.statement(p, body, depth)?;
        self.dispose_to(resources)?;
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

    pub(super) fn iterator_method(&mut self, source: i32, call: (usize, usize)) -> Result<i32> {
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
