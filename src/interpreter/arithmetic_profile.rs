// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit Source/JavaScriptCore/bytecode/ArithProfile.h and
// runtime/CommonSlowPaths.cpp at the revision in NOTICE.
/*
 * Copyright (C) 2011-2021 Apple Inc. All rights reserved.
 * Copyright (C) 2016-2020 Apple Inc. All rights reserved.
 *
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the following conditions
 * are met:
 * 1. Redistributions of source code must retain the above copyright
 *    notice, this list of conditions and the following disclaimer.
 * 2. Redistributions in binary form must reproduce the above copyright
 *    notice, this list of conditions and the following disclaimer in the
 *    documentation and/or other materials provided with the distribution.
 *
 * THIS SOFTWARE IS PROVIDED BY APPLE INC. ``AS IS'' AND ANY
 * EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
 * IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
 * PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL APPLE INC. OR
 * CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
 * EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
 * PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
 * PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY
 * OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
 * (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
 * OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
 */

//! Binary arithmetic feedback collected by the interpreter. Each compiled
//! block owns one slot per profiled instruction. The slot contains no JS
//! references, so an observation never extends a value's lifetime.

use super::{RuntimeValue as R, Word};
use std::cell::Cell;

/// Layout of the operand observations in the pinned BinaryArithProfile.
const RHS: u32 = 6;
const LHS: u32 = 9;
const INT: u16 = 1;
const DOUBLE: u16 = 2;
const OTHER: u16 = 4;

/// Observations accumulated by one binary arithmetic instruction. Use the
/// instruction's profileIndex in the containing block to locate this slot.
#[derive(Debug)]
pub struct BinaryArithProfile {
    offset: usize,
    bits: Cell<u16>,
}

impl BinaryArithProfile {
    pub(crate) fn new(offset: usize) -> Self {
        Self {
            offset,
            bits: Cell::new(0),
        }
    }

    /// Start of the instruction, including any width prefix.
    pub fn offset(&self) -> usize {
        self.offset
    }

    /// Snapshot of the pinned observation bits. Bits 0 through 5 record
    /// non-negative-zero doubles, negative zero, non-numeric results,
    /// Int32 overflow, Int52 overflow and heap BigInts respectively.
    /// Bits 6..9 and 9..12 record right and left operand kinds, each in
    /// the order Int32, other number, non-number. The division fast-path
    /// bit stays clear in the interpreter.
    pub fn bits(&self) -> u16 {
        self.bits.get()
    }

    /// Both operands have been seen, and each has always been an Int32.
    /// Result overflow is independent of this observation.
    pub fn only_int32_operands(&self) -> bool {
        self.bits() >> RHS & 63 == 0b001_001
    }

    fn accumulate(&self, bits: u16) {
        let old = self.bits();
        if old | bits != old {
            self.bits.set(old | bits);
        }
    }

    pub(super) fn operands(&self, a: &R, b: &R) {
        fn kind(value: &R) -> u16 {
            match value.as_scalar() {
                Some(word) if word.is_int32() => INT,
                Some(word) if word.is_number() => DOUBLE,
                _ => OTHER,
            }
        }
        self.accumulate((kind(a) << LHS) | (kind(b) << RHS));
    }

    pub(super) fn result(&self, a: &R, b: &R, result: &R) {
        let bits = match result {
            R::Scalar(word) if word.is_int32() => return,
            R::Scalar(word) if word.is_number() => {
                let value = word.as_number().unwrap();
                let mut flags = if value.to_bits() == (-0.0_f64).to_bits() {
                    2
                } else {
                    1
                };
                if a.as_scalar().is_some_and(Word::is_int32)
                    && b.as_scalar().is_some_and(Word::is_int32)
                {
                    flags |= 1 << 3;
                }
                // Int52 includes its negative endpoint. NaN and infinities overflow.
                let limit = (1_u64 << (crate::values::NUMBER_OF_INT52_BITS - 1)) as f64;
                if !(-limit..limit).contains(&value) {
                    flags |= 1 << 4;
                }
                flags
            }
            R::BigInt(_) => 1 << 5,
            _ => 1 << 2,
        };
        self.accumulate(bits);
    }
}
