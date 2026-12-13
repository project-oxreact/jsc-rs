// SPDX-License-Identifier: BSD-3-Clause
//! The set-like-key path of `Set.prototype.isSupersetOf`.
//!
//! Real Set/Map arguments keep the internal storage fast path. Any other
//! object follows GetSetRecord and uses the generic keys iterator, closing it
//! when a missing key ends the operation early.

use super::conversion::Hint;
use super::*;

impl Compiler<'_> {
    pub(super) fn set_is_superset_of(&mut self, call: (usize, usize)) -> Result<(i32, usize)> {
        let first = FIRST_ARGUMENT as i32;
        let receiver = first - 1;
        let this_size = self.emit_call(
            Callee::Host(Host::SetInternalSize),
            &[receiver],
            call,
            false,
        )?;
        let fast = self.emit_call(
            Callee::Host(Host::SetSupersetReal),
            &[receiver, first],
            call,
            false,
        )?;
        let generic = self.out.new_label();
        let done = self.out.new_label();
        let result = self.local()?;
        self.out
            .branch(opcode("op_jundefined_or_null"), &[Register(fast)], generic)?;
        self.mov(result, fast)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(generic)?;

        self.emit_call(Callee::Host(Host::SetLikeObject), &[first], call, false)?;
        let size_key = self.constant(RuntimeValue::text("size"))?;
        let raw_size = self.get_member((first, size_key))?;
        let size_number = self.primitive(raw_size, call, Hint::Number)?;
        let other_size =
            self.emit_call(Callee::Host(Host::SetLikeSize), &[size_number], call, false)?;

        let has_key = self.constant(RuntimeValue::text("has"))?;
        let has = self.get_member((first, has_key))?;
        self.require_callable(
            has,
            "Set.prototype.isSupersetOf expects other.has to be callable",
        )?;
        let keys_key = self.constant(RuntimeValue::text("keys"))?;
        let keys = self.get_member((first, keys_key))?;
        self.require_callable(
            keys,
            "Set.prototype.isSupersetOf expects other.keys to be callable",
        )?;

        let iterate = self.out.new_label();
        let less = self.binary(BinaryOp::Lt, this_size, other_size, call.0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(less)], iterate)?;
        let false_value = self.constant(Word::FALSE)?;
        self.mov(result, false_value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(iterate)?;

        let keys_result = self.iterator_call(first, keys, &[], call)?;
        let next = self.iterator_member(keys_result, "next")?;
        self.require_callable(
            next,
            "Set.prototype.isSupersetOf expects other.keys().next to be callable",
        )?;
        let iter = self.direct_iterator(keys_result, next)?;
        let step = self.out.new_label();
        let yes = self.out.new_label();
        self.out.bind(step)?;
        self.iterator_next(&iter)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(iter.done)], yes)?;
        let has_value = self.emit_call(
            Callee::Host(Host::SetHasValue),
            &[receiver, iter.item],
            call,
            false,
        )?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(has_value)], step)?;

        // A missing key returns false after closing the iterator.
        let close = self.iterator_member(iter.state, "return")?;
        let missing = self.out.new_label();
        self.out
            .branch(opcode("op_jundefined_or_null"), &[Register(close)], missing)?;
        self.iterator_call(iter.state, close, &[], call)?;
        self.out.bind(missing)?;
        let false_value = self.constant(Word::FALSE)?;
        self.mov(result, false_value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        self.out.bind(yes)?;
        let true_value = self.constant(Word::TRUE)?;
        self.mov(result, true_value)?;
        self.out.bind(done)?;
        Ok((result, 1))
    }

    fn require_callable(&mut self, value: i32, message: &str) -> Result<()> {
        let callable = self.emit_call(Callee::Host(Host::IsCallable), &[value], (0, 0), false)?;
        let ok = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(callable)], ok)?;
        self.throw_error("TypeError", message)?;
        self.out.bind(ok)?;
        Ok(())
    }
}
