// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause. Algorithm adapted from WebKit
// builtins/JSIteratorPrototype.js; see src/compiler/ITERATOR-LICENSES.
//! `Iterator.prototype.windows`. Script-visible steps run as VM code.
use super::*;

impl Compiler<'_> {
    pub(super) fn windows_frame(&mut self, iter: i32, first: i32) -> Result<i32> {
        use IteratorOp::*;
        let object = self.conversion_test("op_is_object", iter)?;
        let valid = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(object)], valid)?;
        self.throw_error(
            "TypeError",
            "Iterator.prototype.windows requires that |this| be an Object.",
        )?;
        self.out.bind(valid)?;
        // A call may pass only the size. Read the second argument from a rest
        // array, and only when present, so Array.prototype is not consulted.
        let tail = self.local()?;
        self.emit("op_create_rest", &[Register(tail), Unsigned(1)])?;
        let count = self.iterator_member(tail, "length")?;
        let undersized = self.local()?;
        let undefined = self.constant(Word::UNDEFINED)?;
        self.mov(undersized, undefined)?;
        let absent = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(count)], absent)?;
        let zero = self.constant(Word::from_i32(0))?;
        let given = self.get_member((tail, zero))?;
        self.mov(undersized, given)?;
        self.out.bind(absent)?;
        let start = self.out.position();
        self.helper_op(WindowCheck, &[first, undersized])?;
        self.close_on_error(start, iter)?;
        let next = self.iterator_member(iter, "next")?;
        self.helper_op(WindowCreate, &[iter, next, first, undersized])
    }

    /// One resumption: step until a window is ready or the iterator ends.
    pub(super) fn windows_step(&mut self, owner: i32, iter: i32, finish: Label) -> Result<()> {
        use IteratorOp::*;
        let spent = self.helper_op(WindowSpent, &[owner])?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(spent)], finish)?;
        let next = self.helper_op(Next, &[owner])?;
        let regs = self.direct_iterator(iter, next)?;
        let head = self.out.new_label();
        let ended = self.out.new_label();
        let ready = self.out.new_label();
        let window = self.local()?;
        self.out.bind(head)?;
        self.iterator_next(&regs)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(regs.done)], ended)?;
        let copy = self.helper_op(WindowPush, &[owner, regs.item])?;
        self.out
            .branch(opcode("op_jundefined_or_null"), &[Register(copy)], head)?;
        self.mov(window, copy)?;
        self.out.branch(opcode("op_jmp"), &[], ready)?;
        self.out.bind(ended)?;
        let rest = self.helper_op(WindowRest, &[owner])?;
        self.out
            .branch(opcode("op_jundefined_or_null"), &[Register(rest)], finish)?;
        self.mov(window, rest)?;
        self.out.bind(ready)?;
        let result = self.helper_result(window, false)?;
        self.helper_op(Suspend, &[owner])?;
        self.emit("op_ret", &[Register(result)])?;
        Ok(())
    }
}
