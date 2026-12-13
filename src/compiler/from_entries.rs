// SPDX-License-Identifier: BSD-3-Clause
//! Lower `Object.fromEntries` into ordinary bytecode so source mutations and
//! entry getters use the enclosing VM frame. The validation and direct
//! property insertion are host calls; see `interpreter/object/from_entries.rs`
//! for the adapted WebKit notices.

use super::*;

impl Compiler<'_> {
    // Coercion belongs inside the consumer's close guard. The existing
    // host conversion handles intrinsic keys, including virtual toString.
    pub(super) fn iterator_property_key(&mut self, key: i32, call: (usize, usize)) -> Result<i32> {
        self.iterator_property_key_with(key, call, conversion::Hint::String)
    }

    /// Group keys use the ordinary object tag where `ToPropertyKey` would,
    /// while `Object.fromEntries` keeps the plain string hint.
    pub(super) fn group_iterator_property_key(
        &mut self,
        key: i32,
        call: (usize, usize),
    ) -> Result<i32> {
        self.iterator_property_key_with(key, call, conversion::Hint::GroupKey)
    }

    fn iterator_property_key_with(
        &mut self,
        key: i32,
        call: (usize, usize),
        hint: conversion::Hint,
    ) -> Result<i32> {
        let result = self.snapshot(key)?;
        let hooks = self.emit_call(Callee::Host(Host::IteratorKeyHooks), &[key], call, false)?;
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(hooks)], done)?;
        let converted = self.primitive(key, call, hint)?;
        self.mov(result, converted)?;
        self.out.bind(done)?;
        Ok(result)
    }

    pub(super) fn object_from_entries(
        &mut self,
        inputs: &[i32],
        call: (usize, usize),
    ) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let items = inputs.first().copied().unwrap_or(undefined);
        let result = self.emit_call(
            Callee::Host(Host::ObjectFromEntriesPrepare),
            &[items],
            call,
            false,
        )?;
        let iterator = self.open_sync_iterator(items, true, enumeration::Consumer::FromEntries)?;
        let zero = self.constant(Word::from_i32(0))?;
        let one = self.constant(Word::from_i32(1))?;
        let step = self.out.new_label();
        let done = self.out.new_label();
        self.out.bind(step)?;
        self.iterator_next(&iterator)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(iterator.done)], done)?;
        let guard = self.protect_iterator(None)?;
        let entry = self.emit_call(
            Callee::Host(Host::ObjectFromEntriesEntry),
            &[iterator.item],
            call,
            false,
        )?;
        let key = self.get_member((entry, zero))?;
        let value = self.get_member((entry, one))?;
        let key = self.iterator_property_key(key, call)?;
        self.emit_call(
            Callee::Host(Host::ObjectFromEntriesAdd),
            &[result, key, value],
            call,
            false,
        )?;
        self.finish_iterator(guard, &iterator, step)?;
        self.out.bind(done)?;
        Ok(result)
    }
}
