// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause. Algorithm and diagnostics adapted from
// WebKit builtins/JSIteratorConstructor.js; see src/compiler/ITERATOR-LICENSES.
//! `Iterator.concat`. Every argument is checked and its open method read
//! before the helper exists. Iterables open one at a time afterwards.
use super::*;

const NOT_ITERABLE: &str = "Iterator.concat expects all arguments to be iterable";

impl Compiler<'_> {
    pub(super) fn iterator_concat_frame(&mut self) -> Result<i32> {
        let arguments = self.local()?;
        self.emit("op_create_rest", &[Register(arguments), Unsigned(0)])?;
        let count = self.iterator_member(arguments, "length")?;
        let methods = self.zip_array()?;
        let index = self.zip_counter(0)?;
        let head = self.out.new_label();
        let checked = self.out.new_label();
        self.out.bind(head)?;
        self.out.branch(
            opcode("op_jnless"),
            &[Register(index), Register(count)],
            checked,
        )?;
        let iterable = self.get_member((arguments, index))?;
        self.zip_require_object(
            iterable,
            false,
            "Iterator.concat expects all arguments to be objects",
        )?;
        let method = self.iterator_method(iterable, (0, 0))?;
        let callable = self.conversion_test("op_is_callable", method)?;
        let ready = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(callable)], ready)?;
        self.iterator_error(NOT_ITERABLE, (0, 0))?;
        self.out.bind(ready)?;
        self.set_member((methods, index), method, true)?;
        self.zip_increment(index)?;
        self.zip_jump(head)?;
        self.out.bind(checked)?;
        self.helper_op(IteratorOp::ConcatCreate, &[methods, arguments])
    }

    /// One resumption. Errors from an inner step do not close that iterator.
    pub(super) fn concat_step(&mut self, owner: i32, finish: Label) -> Result<()> {
        use IteratorOp::*;
        let open = self.out.new_label();
        let pull = self.out.new_label();
        let active = self.helper_op(Inner, &[owner])?;
        self.out
            .branch(opcode("op_jnundefined_or_null"), &[Register(active)], pull)?;
        self.out.bind(open)?;
        let method = self.helper_op(ConcatMethod, &[owner])?;
        self.out
            .branch(opcode("op_jundefined_or_null"), &[Register(method)], finish)?;
        let iterable = self.helper_op(ConcatIterable, &[owner])?;
        let iterator = self.raw_step(iterable, method)?;
        self.zip_require_object(iterator, false, NOT_ITERABLE)?;
        let next = self.iterator_member(iterator, "next")?;
        self.helper_op(SetInner, &[owner, iterator, next])?;
        self.out.bind(pull)?;
        let inner = self.helper_op(Inner, &[owner])?;
        let next = self.helper_op(InnerNext, &[owner])?;
        let regs = self.direct_iterator(inner, next)?;
        self.iterator_next(&regs)?;
        let exhausted = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(regs.done)], exhausted)?;
        let result = self.helper_result(regs.item, false)?;
        self.helper_op(Suspend, &[owner])?;
        self.emit("op_ret", &[Register(result)])?;
        self.out.bind(exhausted)?;
        self.helper_op(ClearInner, &[owner])?;
        self.zip_jump(open)
    }
}
