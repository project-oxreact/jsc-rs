// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
// Original Rust code is BSD-3-Clause. Adapted from WebKit 6468bf53e0a3
// runtime/MathObject.cpp. See src/compiler/WEBKIT-LICENSES for its terms.

//! Lower `Math.sumPrecise(iterable)` into ordinary bytecode so the iteration
//! runs in the enclosing VM's call stack, exception handlers and instruction
//! budget, exactly as the pinned `mathProtoFuncSumPrecise` walks the iterable
//! with `forEachInIterable`. Validation and the exact accumulator are host
//! calls; see `interpreter/object/sum_precise.rs` for the adapted WebKit
//! notices.
//!
//! # Limits
//!
//! Only sources the intrinsic iterator loop already supports are accepted:
//! arrays, arguments, strings, numeric typed arrays, `Map`, `Set` and their
//! iterators. A custom `Symbol.iterator`, a script `next` or a `return` hook
//! is refused as unsupported rather than run differently. The item count is
//! bounded by `Number.MAX_SAFE_INTEGER`, as the pinned runtime throws a
//! `RangeError` past it.

use super::*;

impl Compiler<'_> {
    pub(super) fn sum_precise(&mut self, inputs: &[i32], call: (usize, usize)) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let items = inputs.first().copied().unwrap_or(undefined);
        // Validate the argument and choose the accumulator form before
        // opening the iterator, as the native builtin does.
        let sum = self.emit_call(Callee::Host(Host::SumPrecisePrepare), &[items], call, false)?;
        let iterator = self.open_iterator(items, true)?;
        let done = self.out.new_label();
        let step = self.out.new_label();
        self.out.bind(step)?;
        self.iterator_next(&iterator)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(iterator.done)], done)?;
        // Each yielded value is checked and added in one host call, so the
        // non-number TypeError and the iteration-count RangeError unwind
        // from this instruction like any other thrown value.
        self.emit_call(
            Callee::Host(Host::SumPreciseAdd),
            &[sum, iterator.item],
            call,
            false,
        )?;
        self.out.branch(opcode("op_jmp"), &[], step)?;
        self.out.bind(done)?;
        self.emit_call(Callee::Host(Host::SumPreciseCompute), &[sum], call, false)
    }
}
