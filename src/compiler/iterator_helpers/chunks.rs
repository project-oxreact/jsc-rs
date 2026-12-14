// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause. Semantics and diagnostics adapted from
// WebKit builtins/JSIteratorPrototype.js; see src/compiler/ITERATOR-LICENSES.
//! `Iterator.prototype.chunks`. It shares the buffered step of `windows`.
use super::*;

impl Compiler<'_> {
    pub(super) fn chunks_frame(&mut self, iter: i32, size: i32) -> Result<i32> {
        use IteratorOp::*;
        self.consumer_receiver(
            iter,
            "Iterator.prototype.chunks requires that |this| be an Object.",
        )?;
        let start = self.out.position();
        self.helper_op(ChunkCheck, &[size])?;
        self.close_on_error(start, iter)?;
        let next = self.iterator_member(iter, "next")?;
        let chunked = self.constant(Word::TRUE)?;
        self.helper_op(WindowCreate, &[iter, next, size, chunked])
    }
}
