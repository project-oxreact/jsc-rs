// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause. Algorithm and diagnostics adapted from
// WebKit builtins/JSIteratorConstructor.js; see src/compiler/ITERATOR-LICENSES.
//! `Iterator.zipKeyed`: opening one iterator per enumerable own property.
//! Stepping and closing are shared with `zip`.
use super::*;
use crate::interpreter::ReflectMethod;

impl Compiler<'_> {
    fn zip_reflect(&mut self, method: ReflectMethod, args: &[i32]) -> Result<i32> {
        self.emit_call(Callee::Host(Host::Reflect(method)), args, (0, 0), false)
    }

    // A failure while opening closes what is open and keeps its own error.
    fn zip_close_listed_on_error(&mut self, start: usize, count: i32, list: i32) -> Result<()> {
        self.helper_catch(start, |c, error| {
            c.zip_close_listed(count, list)?;
            c.emit("op_throw", &[Register(error)])
        })
    }

    pub(super) fn zip_keyed_frame(&mut self, iterables: i32) -> Result<i32> {
        self.zip_require_object(
            iterables,
            false,
            "Iterator.zipKeyed expects its first argument to be an object",
        )?;
        let (mode, padding_option) = self.zip_options()?;
        let iterators = self.zip_array()?;
        let nexts = self.zip_array()?;
        let padding = self.zip_array()?;
        let keys = self.zip_array()?;
        let count = self.zip_counter(0)?;
        let all = self.zip_reflect(ReflectMethod::OwnKeys, &[iterables])?;
        let total = self.iterator_member(all, "length")?;
        let undefined = self.constant(Word::UNDEFINED)?;
        let position = self.zip_counter(0)?;
        let head = self.out.new_label();
        let skip = self.out.new_label();
        let opened = self.out.new_label();
        self.out.bind(head)?;
        self.out.branch(
            opcode("op_jnless"),
            &[Register(position), Register(total)],
            opened,
        )?;
        let key = self.get_member((all, position))?;
        let start = self.out.position();
        let descriptor =
            self.zip_reflect(ReflectMethod::GetOwnPropertyDescriptor, &[iterables, key])?;
        self.zip_close_listed_on_error(start, count, iterators)?;
        self.out.branch(
            opcode("op_jundefined_or_null"),
            &[Register(descriptor)],
            skip,
        )?;
        let enumerable = self.iterator_member(descriptor, "enumerable")?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(enumerable)], skip)?;
        let start = self.out.position();
        let value = self.get_member((iterables, key))?;
        self.zip_close_listed_on_error(start, count, iterators)?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(value), Register(undefined)],
            skip,
        )?;
        self.set_member((keys, count), key, true)?;
        let start = self.out.position();
        let (iterator, next) = self.flattenable(value, true)?;
        self.zip_close_listed_on_error(start, count, iterators)?;
        self.set_member((iterators, count), iterator, true)?;
        self.set_member((nexts, count), next, true)?;
        self.zip_increment(count)?;
        self.out.bind(skip)?;
        self.zip_increment(position)?;
        self.zip_jump(head)?;
        self.out.bind(opened)?;
        self.zip_keyed_padding(mode, padding_option, padding, keys, count, iterators)?;
        self.helper_op(
            IteratorOp::ZipCreate,
            &[iterators, nexts, padding, mode, keys],
        )
    }

    // Only longest mode reads the padding, and only for keys that opened.
    fn zip_keyed_padding(
        &mut self,
        mode: i32,
        option: i32,
        padding: i32,
        keys: i32,
        count: i32,
        iterators: i32,
    ) -> Result<()> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let index = self.zip_counter(0)?;
        let head = self.out.new_label();
        let done = self.out.new_label();
        self.out.bind(head)?;
        self.out.branch(
            opcode("op_jnless"),
            &[Register(index), Register(count)],
            done,
        )?;
        let value = self.snapshot(undefined)?;
        self.mov(value, undefined)?;
        let store = self.out.new_label();
        let longest = self.zip_number(1)?;
        self.out.branch(
            opcode("op_jnstricteq"),
            &[Register(mode), Register(longest)],
            store,
        )?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(option), Register(undefined)],
            store,
        )?;
        let start = self.out.position();
        let key = self.get_member((keys, index))?;
        let read = self.get_member((option, key))?;
        self.mov(value, read)?;
        self.zip_close_listed_on_error(start, count, iterators)?;
        self.out.bind(store)?;
        self.set_member((padding, index), value, true)?;
        self.zip_increment(index)?;
        self.zip_jump(head)?;
        self.out.bind(done)?;
        Ok(())
    }
}
