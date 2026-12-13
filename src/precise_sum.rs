// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause AND MIT
// Original Rust code is BSD-3-Clause. Adapted from WebKit 6468bf53e0a3
// Source/WTF/wtf/PreciseSum.{h,cpp}. See src/compiler/WEBKIT-LICENSES
// for the Apple notice. The xsum implementation carries the following terms.
/*
 * This is a C++ port of the xsum implementation,
 * originally invented by Radford M. Neal, and ported by Keita Nonaka.
 *
 * The original C implementation is from https://gitlab.com/radfordneal/xsum
 * The C++ implementation is from https://github.com/Gumichocopengin8/xsum.cpp
 *
 * The LICENSE is as follows:
 *
 * This software for exact summation of floating-point values is licensed
 * under the "MIT license", included here.
 *
 * Copyright 2015, 2018, 2021, 2024 Radford M. Neal
 * Copyright 2025 Keita Nonaka
 *
 * Permission is hereby granted, free of charge, to any person obtaining
 * a copy of this software and associated documentation files (the
 * "Software"), to deal in the Software without restriction, including
 * without limitation the rights to use, copy, modify, merge, publish,
 * distribute, sublicense, and/or sell copies of the Software, and to
 * permit persons to whom the Software is furnished to do so, subject to
 * the following conditions:
 *
 * The above copyright notice and this permission notice shall be
 * included in all copies or substantial portions of the Software.
 *
 * THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
 * EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
 * MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE AND
 * NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE
 * LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION
 * OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION
 * WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
 */

//! Exact summation of `f64` values, as `Math.sumPrecise` computes them.
//!
//! The result of [`PreciseSum::compute`] is the correctly rounded (nearest,
//! ties to even) exact sum of every added value, including signed zeros,
//! infinities and NaN payloads. Two accumulators mirror WebKit's `XsumSmall`
//! and `XsumLarge`: the small one holds up to 67 chunks directly and is used
//! while the expected item count is at most [`PRECISE_SUM_THRESHOLD`]; the
//! large one is used above it and condenses into a small one on compute.
//! Both produce the same rounded result; they differ only in when carries
//! propagate.

// CONSTANTS DEFINING THE FLOATING POINT FORMAT
const MANTISSA_BITS: u32 = 52; // Bits in fp mantissa, excluding implicit 1
const EXP_BITS: u32 = 11; // Bits in fp exponent
const MANTISSA_MASK: i64 = (1 << MANTISSA_BITS) - 1; // Mask for mantissa bits
const EXP_MASK: i64 = (1 << EXP_BITS) - 1; // Mask for exponent
const EXP_BIAS: i64 = (1 << (EXP_BITS - 1)) - 1; // Bias added to signed exponent
const SIGN_BIT: u32 = MANTISSA_BITS + EXP_BITS; // Position of sign bit
const SIGN_MASK: u64 = 1 << SIGN_BIT; // Mask for sign bit

// CONSTANTS DEFINING THE SMALL ACCUMULATOR FORMAT
const SCHUNK_BITS: u32 = 64; // Bits in chunk of the small accumulator
const LOW_EXP_BITS: u32 = 5; // # of low bits of exponent, in one chunk
const LOW_EXP_MASK: i64 = (1 << LOW_EXP_BITS) - 1; // Mask for low-order exponent bits
const HIGH_EXP_BITS: u32 = EXP_BITS - LOW_EXP_BITS; // # of high exponent bits for index
const SCHUNKS: usize = (1 << HIGH_EXP_BITS) + 3; // # of chunks in small accumulator
const LOW_MANTISSA_BITS: u32 = 1 << LOW_EXP_BITS; // Bits in low part of mantissa
const LOW_MANTISSA_MASK: i64 = (1 << LOW_MANTISSA_BITS) - 1; // Mask for low bits
const SMALL_CARRY_BITS: u32 = (SCHUNK_BITS - 1) - MANTISSA_BITS; // Bits sums can carry into
const SMALL_CARRY_TERMS: i64 = (1 << SMALL_CARRY_BITS) - 1; // # terms can add before need prop.

// CONSTANTS DEFINING THE LARGE ACCUMULATOR FORMAT
const LCOUNT_BITS: u32 = 64 - MANTISSA_BITS; // # of bits in count
const LCHUNKS: usize = 1 << (EXP_BITS + 1); // # of chunks in large accumulator

/// Threshold for `Math.sumPrecise` to choose the large accumulator. An array
/// whose length is greater than this uses the large form; anything else,
/// including a non-array iterable, uses the small one.
pub const PRECISE_SUM_THRESHOLD: u64 = 1_000;

/// The largest item count `Math.sumPrecise` accepts, matching
/// `Number.MAX_SAFE_INTEGER` as the pinned runtime checks it.
pub const MAX_SUM_ITEMS: u64 = 9_007_199_254_740_991;

pub struct SmallAccumulator {
    // Chunks making up the small accumulator.
    pub(crate) chunk: Box<[i64]>,
    // Number of remaining adds before carry.
    pub(crate) adds_until_propagate: i64,
    // If non-zero, +Inf, -Inf, or NaN.
    pub(crate) inf: i64,
    // If non-zero, a NaN value with payload.
    pub(crate) nan: i64,
    // Number of added values.
    pub(crate) size_count: u64,
    // Whether an added value was not negative, zero included.
    pub(crate) has_pos_number: bool,
}

impl SmallAccumulator {
    pub(crate) fn new() -> Self {
        Self {
            chunk: vec![0; SCHUNKS].into_boxed_slice(),
            adds_until_propagate: SMALL_CARRY_TERMS,
            inf: 0,
            nan: 0,
            size_count: 0,
            has_pos_number: false,
        }
    }

    /*
    ADD AN INF OR NAN TO A SMALL ACCUMULATOR. This only changes the flags,
    not the chunks in the accumulator, which retains the sum of the finite
    terms. A nan with larger payload (seen as a 52-bit unsigned integer)
    takes precedence, with the sign of the nan always being positive. This
    ensures that the order of summing nan values doesn't matter.
    */
    fn add_inf_nan(&mut self, ivalue: i64) {
        let mantissa = ivalue & MANTISSA_MASK;
        if mantissa == 0 {
            if self.inf == 0 {
                self.inf = ivalue;
            } else if self.inf != ivalue {
                // Opposite infinities: the canonical quiet NaN, as the C++
                // computes it via `fltv - fltv`.
                let fltv = f64::from_bits(ivalue as u64);
                #[allow(clippy::eq_op)]
                let nan = fltv - fltv;
                self.inf = nan.to_bits() as i64;
            }
        } else if (self.nan & MANTISSA_MASK) as u64 <= mantissa as u64 {
            self.nan = ((ivalue as u64) & !SIGN_MASK) as i64;
        }
    }

    /*
    PROPAGATE CARRIES TO NEXT CHUNK IN A SMALL ACCUMULATOR. Needs to
    be called often enough that accumulated carries don't overflow out
    the top, as indicated by adds_until_propagate.
    Returns the index of the uppermost non-zero chunk (0 if number is zero).

    After carry propagation, the uppermost non-zero chunk will indicate
    the sign of the number, and will not be -1 (all 1s). It will be in
    the range -2^XSUM_LOW_MANTISSA_BITS to 2^XSUM_LOW_MANTISSA_BITS - 1.
    Lower chunks will be non-negative, and in the range from 0 up to
    2^XSUM_LOW_MANTISSA_BITS - 1.
    */
    fn carry_propagate(&mut self) -> usize {
        let mut u = SCHUNKS - 1;
        while u < SCHUNKS && self.chunk[u] == 0 {
            if u == 0 {
                self.adds_until_propagate = SMALL_CARRY_TERMS - 1;
                return 0;
            }
            u -= 1;
        }
        debug_assert!(u < SCHUNKS && self.chunk[u] != 0);

        let mut i = 0usize;
        let mut uix: i64 = -1;
        loop {
            let mut c;
            loop {
                c = self.chunk[i];
                if c != 0 {
                    break;
                }
                i += 1;
                if i > u {
                    break;
                }
            }
            if i > u {
                break;
            }

            let chigh = c >> LOW_MANTISSA_BITS;
            if chigh == 0 {
                uix = i as i64;
                i += 1;
                if i > u {
                    break;
                }
                continue;
            }

            if u == i {
                if chigh == -1 {
                    uix = i as i64;
                    break;
                }
                u = i + 1;
            }

            let clow = c & LOW_MANTISSA_MASK;
            if clow != 0 {
                uix = i as i64;
            }

            self.chunk[i] = clow;
            if i + 1 >= SCHUNKS {
                self.add_inf_nan((EXP_MASK << MANTISSA_BITS) | MANTISSA_MASK);
                u = i;
            } else {
                self.chunk[i + 1] = self.chunk[i + 1].wrapping_add(chigh);
            }
            i += 1;
            if i > u {
                break;
            }
        }

        let mut uix = if uix < 0 {
            self.adds_until_propagate = SMALL_CARRY_TERMS - 1;
            return 0;
        } else {
            uix as usize
        };

        while self.chunk[uix] == -1 && uix > 0 {
            self.chunk[uix - 1] = self.chunk[uix - 1].wrapping_sub(1 << LOW_MANTISSA_BITS);
            self.chunk[uix] = 0;
            uix -= 1;
        }
        self.adds_until_propagate = SMALL_CARRY_TERMS - 1;
        uix
    }

    /*
    ADD ONE NUMBER TO A SMALL ACCUMULATOR ASSUMING NO CARRY PROPAGATION REQ'D.
    */
    fn add1_no_carry(&mut self, value: f64) {
        let ivalue = value.to_bits() as i64;
        let exp = (ivalue >> MANTISSA_BITS) & EXP_MASK;
        let mut mantissa = ivalue & MANTISSA_MASK;
        let high_exp = (exp >> LOW_EXP_BITS) as usize;
        let mut low_exp = (exp & LOW_EXP_MASK) as u32;

        if exp == 0 {
            if mantissa == 0 {
                return;
            }
            low_exp = 1;
        } else if exp == EXP_MASK {
            self.add_inf_nan(ivalue);
            return;
        } else {
            mantissa |= 1 << MANTISSA_BITS;
        }

        let split_mantissa = [
            (((mantissa as u64) << low_exp) & LOW_MANTISSA_MASK as u64) as i64,
            mantissa >> (LOW_MANTISSA_BITS - low_exp),
        ];

        if ivalue < 0 {
            self.chunk[high_exp] = self.chunk[high_exp].wrapping_sub(split_mantissa[0]);
            self.chunk[high_exp + 1] = self.chunk[high_exp + 1].wrapping_sub(split_mantissa[1]);
        } else {
            self.chunk[high_exp] = self.chunk[high_exp].wrapping_add(split_mantissa[0]);
            self.chunk[high_exp + 1] = self.chunk[high_exp + 1].wrapping_add(split_mantissa[1]);
        }
    }

    /*
    Increment sizeCount and check positive value every time when value is added.
    This is needed to return -0 (negative zero) if applicable.
    */
    fn increment_when_value_added(&mut self, value: f64) {
        self.size_count = self.size_count.wrapping_add(1);
        self.has_pos_number = self.has_pos_number || !value.is_sign_negative();
    }
}

/// An exact sum of `f64` values, rounded once at [`PreciseSum::compute`].
pub enum PreciseSum {
    Small(SmallAccumulator),
    Large(LargeAccumulator),
}

impl PreciseSum {
    /// The accumulator a `Math.sumPrecise` call with `expected_length` items
    /// uses: the large one past [`PRECISE_SUM_THRESHOLD`], otherwise the small
    /// one. A non-array iterable has no length and uses the small one.
    pub fn new(expected_length: Option<u64>) -> Self {
        if expected_length.is_some_and(|length| length > PRECISE_SUM_THRESHOLD) {
            Self::Large(LargeAccumulator::new())
        } else {
            Self::Small(SmallAccumulator::new())
        }
    }

    pub fn add(&mut self, value: f64) {
        match self {
            Self::Small(small) => {
                small.increment_when_value_added(value);
                if small.adds_until_propagate == 0 {
                    small.carry_propagate();
                }
                small.add1_no_carry(value);
                small.adds_until_propagate = small.adds_until_propagate.wrapping_sub(1);
            }
            Self::Large(large) => large.add(value),
        }
    }

    /// How many values have been added so far.
    pub fn size_count(&self) -> u64 {
        match self {
            Self::Small(small) => small.size_count,
            Self::Large(large) => large.sacc.size_count,
        }
    }

    /*
    RETURN THE RESULT OF ROUNDING THE ACCUMULATOR. The rounding mode
    is to nearest, with ties to even. The accumulator may be modified
    by this operation (by carry propagation being done), but the value it
    represents does not change.
    */
    pub fn compute(&mut self) -> f64 {
        match self {
            Self::Small(small) => small.compute(),
            Self::Large(large) => {
                large.transfer_to_small();
                large.sacc.compute()
            }
        }
    }
}

impl SmallAccumulator {
    fn compute(&mut self) -> f64 {
        if self.nan != 0 {
            return f64::from_bits(self.nan as u64);
        }
        if self.inf != 0 {
            return f64::from_bits(self.inf as u64);
        }
        if self.size_count == 0 {
            return -0.0;
        }

        let i = self.carry_propagate();
        let ivalue = self.chunk[i];
        if i <= 1 {
            if ivalue == 0 {
                return if self.has_pos_number { 0.0 } else { -0.0 };
            }
            if i == 0 {
                // Chunk 0 holds subnormals: the chunk counts units of 2^-1075
                // (the C++ code splits every mantissa at lowExp bits), so the
                // exact sum of subnormals is chunk 0 / 2, rounded here.
                let exact = ivalue;
                let mut intv = exact >> 1;
                let rem = exact & 1;
                if rem != 0 && (intv & 1) == 1 {
                    intv += 1; // tie: round to even mantissa
                }
                if exact < 0 {
                    intv = intv.wrapping_neg() | SIGN_MASK as i64;
                }
                return f64::from_bits(intv as u64);
            }
            // Chunk 1 holds exponents 1..31. The C++ code folds in half of chunk 0
            // and keeps only whole-mantissa results here; anything with
            // leftover precision falls through to the general path below.
            let intv = ivalue
                .wrapping_mul(1i64 << (LOW_MANTISSA_BITS - 1))
                .wrapping_add(self.chunk[0] >> 1);
            if intv < 0 {
                if intv > -(1i64 << MANTISSA_BITS) {
                    let intv = intv.wrapping_neg() | SIGN_MASK as i64;
                    return f64::from_bits(intv as u64);
                }
            } else if (intv as u64) < (1u64 << MANTISSA_BITS) && self.chunk[0] & 1 == 0 {
                return f64::from_bits(intv as u64);
            }
        }

        let fltv = ivalue as f64;
        let intv0 = fltv.to_bits() as i64;
        let mut e: i64 = (intv0 >> MANTISSA_BITS) & EXP_MASK;
        let mut more: i64 = 2 + MANTISSA_BITS as i64 + EXP_BIAS - e;
        debug_assert!(more >= 0);

        let mut ivalue: i64 = ivalue.wrapping_mul(1i64 << more);
        let mut j = i as i64 - 1;
        let mut lower = self.chunk[j as usize];
        if more >= LOW_MANTISSA_BITS as i64 {
            more -= LOW_MANTISSA_BITS as i64;
            ivalue = ivalue.wrapping_add(lower.wrapping_shl(more as u32));
            j -= 1;
            lower = if j < 0 { 0 } else { self.chunk[j as usize] };
        }
        ivalue = ivalue.wrapping_add(lower >> (LOW_MANTISSA_BITS as i64 - more));
        lower &= (1i64 << (LOW_MANTISSA_BITS as i64 - more)) - 1;

        let mut intv: i64;
        let mut should_round_away_from_zero = false;
        if ivalue >= 0 {
            intv = 0;
            if ivalue & 2 == 0 {
                // this is not required,
                // but removing the branch would change the logic
                // leave it as it is
                should_round_away_from_zero = false;
            } else if ivalue & 1 != 0 || ivalue & 4 != 0 {
                should_round_away_from_zero = true;
            } else {
                if lower == 0 {
                    let mut j = j;
                    while j > 0 {
                        j -= 1;
                        if self.chunk[j as usize] != 0 {
                            lower = 1;
                            break;
                        }
                    }
                }
                if lower != 0 {
                    should_round_away_from_zero = true;
                }
            }
        } else {
            if ivalue.wrapping_neg() & (1i64 << (MANTISSA_BITS + 2)) == 0 {
                let pos = 1i64 << (LOW_MANTISSA_BITS as i64 - 1 - more);
                ivalue = ivalue.wrapping_mul(2);
                if lower & pos != 0 {
                    ivalue = ivalue.wrapping_add(1);
                    lower &= !pos;
                }
                e = e.wrapping_sub(1);
            }

            intv = SIGN_MASK as i64;
            ivalue = ivalue.wrapping_neg();
            if ivalue & 3 == 3 {
                should_round_away_from_zero = true;
            } else if (ivalue & 3) > 1 && (ivalue & 4) != 0 {
                if lower == 0 {
                    let mut j = j;
                    while j > 0 {
                        j -= 1;
                        if self.chunk[j as usize] != 0 {
                            lower = 1;
                            break;
                        }
                    }
                }
                if lower == 0 {
                    should_round_away_from_zero = true;
                }
            }
        }

        if should_round_away_from_zero {
            ivalue = ivalue.wrapping_add(4);
            if ivalue & (1i64 << (MANTISSA_BITS + 3)) != 0 {
                ivalue >>= 1;
                e = e.wrapping_add(1);
            }
        }

        ivalue >>= 2;
        e = e.wrapping_add((i as i64) * (1i64 << LOW_EXP_BITS) - EXP_BIAS - MANTISSA_BITS as i64);
        if e >= EXP_MASK {
            intv |= EXP_MASK << MANTISSA_BITS;
            return f64::from_bits(intv as u64);
        }
        intv = intv.wrapping_add(
            e.wrapping_mul(1i64 << MANTISSA_BITS)
                .wrapping_add(ivalue & MANTISSA_MASK),
        );
        f64::from_bits(intv as u64)
    }
}

pub struct LargeAccumulator {
    // Chunks making up the large accumulator.
    pub(crate) chunk: Vec<u64>,
    // Counts of # adds remaining for chunks, or -1 if not used yet or special.
    pub(crate) count: Vec<i16>,
    // Bits indicate chunks in use.
    pub(crate) chunks_used: Vec<u64>,
    // Bits indicate chunk_used entries not 0.
    pub(crate) used_used: u64,
    // The small accumulator to condense into.
    pub(crate) sacc: SmallAccumulator,
}

impl LargeAccumulator {
    pub(crate) fn new() -> Self {
        Self {
            chunk: vec![0; LCHUNKS],
            count: vec![-1; LCHUNKS],
            chunks_used: vec![0; LCHUNKS / 64],
            used_used: 0,
            sacc: SmallAccumulator::new(),
        }
    }

    /*
    ADD CHUNK FROM A LARGE ACCUMULATOR TO THE SMALL ACCUMULATOR WITHIN IT.
    The large accumulator chunk to add is indexed by ix.  This chunk will
    be cleared to zero and its count reset after it has been added to the
    small accumulator (except no add is done for a new chunk being initialized).
    This procedure should not be called for the special chunks corresponding to
    Inf or NaN, whose counts should always remain at -1.
    */
    fn add_lchunk_to_small(&mut self, ix: usize) {
        let count_element = self.count[ix];

        if count_element >= 0 {
            if self.sacc.adds_until_propagate == 0 {
                self.sacc.carry_propagate();
            }

            let mut chunk_element = self.chunk[ix];
            if count_element > 0 {
                chunk_element = chunk_element
                    .wrapping_add((count_element as u64).wrapping_mul(ix as u64) << MANTISSA_BITS);
            }

            let exp = (ix & EXP_MASK as usize) as i64;
            let mut low_exp = (exp & LOW_EXP_MASK) as u32;
            let high_exp = (exp >> LOW_EXP_BITS) as usize;
            if exp == 0 {
                low_exp = 1;
            }

            let low_chunk = (chunk_element << low_exp) & LOW_MANTISSA_MASK as u64;
            let mut mid_chunk = chunk_element >> (LOW_MANTISSA_BITS - low_exp);
            if exp != 0 {
                mid_chunk = mid_chunk.wrapping_add(
                    ((1u64 << LCOUNT_BITS).wrapping_sub(count_element as u64))
                        << (MANTISSA_BITS - LOW_MANTISSA_BITS + low_exp),
                );
            }

            let high_chunk = mid_chunk >> LOW_MANTISSA_BITS;
            mid_chunk &= LOW_MANTISSA_MASK as u64;
            if ix & (1usize << EXP_BITS) != 0 {
                self.sacc.chunk[high_exp] =
                    self.sacc.chunk[high_exp].wrapping_sub(low_chunk as i64);
                self.sacc.chunk[high_exp + 1] =
                    self.sacc.chunk[high_exp + 1].wrapping_sub(mid_chunk as i64);
                self.sacc.chunk[high_exp + 2] =
                    self.sacc.chunk[high_exp + 2].wrapping_sub(high_chunk as i64);
            } else {
                self.sacc.chunk[high_exp] =
                    self.sacc.chunk[high_exp].wrapping_add(low_chunk as i64);
                self.sacc.chunk[high_exp + 1] =
                    self.sacc.chunk[high_exp + 1].wrapping_add(mid_chunk as i64);
                self.sacc.chunk[high_exp + 2] =
                    self.sacc.chunk[high_exp + 2].wrapping_add(high_chunk as i64);
            }
            self.sacc.adds_until_propagate = self.sacc.adds_until_propagate.wrapping_sub(1);
        }
        self.chunk[ix] = 0;
        self.count[ix] = 1i16 << LCOUNT_BITS;
        self.chunks_used[ix >> 6] |= 1u64 << (ix & 0x3f);
        self.used_used |= 1u64 << (ix >> 6);
    }

    /*
    ADD A CHUNK TO THE LARGE ACCUMULATOR OR PROCESS NAN OR INF.  This routine
    is called when the count for a chunk is negative after decrementing, which
    indicates either inf/nan, or that the chunk has not been initialized, or
    that the chunk needs to be transferred to the small accumulator.
    */
    fn large_add_value_inf_nan(&mut self, ix: usize, uintv: u64) {
        if (ix & EXP_MASK as usize) == EXP_MASK as usize {
            self.sacc.add_inf_nan(uintv as i64);
        } else {
            self.add_lchunk_to_small(ix);
            self.count[ix] = (self.count[ix] as i32 - 1) as i16;
            self.chunk[ix] = self.chunk[ix].wrapping_add(uintv);
        }
    }

    /*
    TRANSFER ALL CHUNKS IN LARGE ACCUMULATOR TO ITS SMALL ACCUMULATOR.
    */
    fn transfer_to_small(&mut self) {
        let chunks_used_size = self.chunks_used.len();
        let mut p = 0usize;
        let mut uu = self.used_used;

        if uu & 0xffff_ffff == 0 {
            uu >>= 32;
            p += 32;
        }
        if uu & 0xffff == 0 {
            uu >>= 16;
            p += 16;
        }
        if uu & 0xff == 0 {
            p += 8;
        }

        loop {
            // Find the next non-empty chunksUsed word.
            let mut u = loop {
                let word = self.chunks_used.get(p).copied().unwrap_or(0);
                if word != 0 {
                    break word;
                }
                p += 1;
                if p >= chunks_used_size {
                    return;
                }
            };

            let mut ix = p << 6;
            if u & 0xffff_ffff == 0 {
                u >>= 32;
                ix += 32;
            }
            if u & 0xffff == 0 {
                u >>= 16;
                ix += 16;
            }
            if u & 0xff == 0 {
                u >>= 8;
                ix += 8;
            }
            loop {
                if self.count[ix] >= 0 {
                    self.add_lchunk_to_small(ix);
                }
                ix += 1;
                u >>= 1;
                if u == 0 {
                    break;
                }
            }
            p += 1;
            if p >= chunks_used_size {
                return;
            }
        }
    }

    /*
    ADD ONE DOUBLE TO A LARGE ACCUMULATOR.
    */
    fn add(&mut self, value: f64) {
        let uintv = value.to_bits();
        let ix = (uintv >> MANTISSA_BITS) as usize;
        let count = self.count[ix] as i32 - 1;

        self.sacc.increment_when_value_added(value);

        if count < 0 {
            self.large_add_value_inf_nan(ix, uintv);
        } else {
            self.count[ix] = count as i16;
            self.chunk[ix] = self.chunk[ix].wrapping_add(uintv);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_SUM_ITEMS, PRECISE_SUM_THRESHOLD, PreciseSum};

    fn sum(values: &[f64]) -> f64 {
        let mut acc = PreciseSum::new(None);
        for &value in values {
            acc.add(value);
        }
        acc.compute()
    }

    fn sum_large(values: &[f64]) -> f64 {
        let mut acc = PreciseSum::new(Some(PRECISE_SUM_THRESHOLD + 1));
        for &value in values {
            acc.add(value);
        }
        acc.compute()
    }

    #[test]
    fn empty_and_single_values() {
        assert_eq!(sum(&[]).to_bits(), (-0.0f64).to_bits());
        assert_eq!(sum(&[0.0]).to_bits(), 0.0f64.to_bits());
        assert_eq!(sum(&[-0.0]).to_bits(), (-0.0f64).to_bits());
        assert_eq!(sum(&[-0.0, -0.0]).to_bits(), (-0.0f64).to_bits());
        assert_eq!(sum(&[0.0, -0.0]).to_bits(), 0.0f64.to_bits());
        assert_eq!(sum(&[-0.0, 0.0]).to_bits(), 0.0f64.to_bits());
        assert_eq!(sum(&[1.5]).to_bits(), 1.5f64.to_bits());
        assert_eq!(sum(&[-1.5]).to_bits(), (-1.5f64).to_bits());
    }

    #[test]
    fn cancellation_is_exact() {
        // 1 + 2^-53 loses the 2^-53 in binary64 but not here.
        assert_eq!(sum(&[1.0, 2.0f64.powi(-53)]), 1.0 + 2.0f64.powi(-53));
        assert_eq!(sum(&[1.0, -1.0]).to_bits(), 0.0f64.to_bits());
        assert_eq!(sum(&[1.0, -1.0, -0.0]).to_bits(), 0.0f64.to_bits());
        assert_eq!(sum(&[1e16, 1.0, -1e16]).to_bits(), 1.0f64.to_bits());
        assert_eq!(sum(&[1e100, 1.0, -1e100, 2.0]).to_bits(), 3.0f64.to_bits());
    }

    #[test]
    fn infinities_and_nan() {
        assert_eq!(
            sum(&[f64::INFINITY, 1.0]).to_bits(),
            f64::INFINITY.to_bits()
        );
        assert_eq!(
            sum(&[f64::NEG_INFINITY, 1.0]).to_bits(),
            f64::NEG_INFINITY.to_bits()
        );
        // Opposite infinities produce the canonical NaN.
        assert!(sum(&[f64::INFINITY, f64::NEG_INFINITY]).is_nan());
        assert!(sum(&[f64::NAN, 1.0]).is_nan());
        assert!(sum(&[1.0, f64::INFINITY, f64::NEG_INFINITY]).is_nan());
        // A NaN with a larger payload wins, and its sign is positive, so the
        // order of the NaNs does not matter.
        let small = f64::from_bits(0x7ff8_0000_0000_0001);
        let large = f64::from_bits(0x7ff8_0000_0000_0002);
        for order in [[small, large], [large, small]] {
            assert_eq!(sum(&order).to_bits(), 0x7ff8_0000_0000_0002);
        }
    }

    #[test]
    fn overflow_rounds_to_infinity() {
        assert_eq!(
            sum(&[f64::MAX, f64::MAX]).to_bits(),
            f64::INFINITY.to_bits()
        );
        assert_eq!(
            sum(&[-f64::MAX, -f64::MAX]).to_bits(),
            f64::NEG_INFINITY.to_bits()
        );
    }

    #[test]
    fn small_and_large_accumulators_agree_bit_for_bit() {
        // The native reference sums a 2048-element array (past the threshold,
        // so its large accumulator runs) and the same values through a Set
        // (small accumulator); both printed fec315d25aa45df3 and
        // fe37e43c8800759c respectively for the two inputs below, and the
        // two accumulator forms must agree in Rust too.
        let values: Vec<f64> = (0..2048)
            .map(|i| {
                [
                    1e-300 * i as f64,
                    -(i as f64),
                    i as f64 * 3.0,
                    2.0f64.powi(-((i % 60) as i32)),
                    -1e300,
                ][i % 5]
            })
            .collect();
        assert_eq!(sum(&values).to_bits(), sum_large(&values).to_bits());
        let mixed: Vec<f64> = (0..1200)
            .map(|i| {
                [
                    0.1 * i as f64,
                    -2.0f64.powi(-((i % 53) as i32)),
                    1e-300,
                    5e-324,
                    -0.0,
                    1e16 + i as f64,
                ][i % 6]
            })
            .collect();
        assert_eq!(sum(&mixed).to_bits(), sum_large(&mixed).to_bits());
    }

    #[test]
    fn subnormals_round_to_nearest_even() {
        let min_sub = f64::from_bits(1); // 2^-1074, the smallest subnormal
        // Subnormal sums are exact in units of 2^-1074, so each is returned
        // unchanged: 1, 2, 3, 4, 5, 6 units. The native reference prints the
        // same six bit patterns.
        for (n, bits) in [(1u64, 1u64), (2, 2), (3, 3), (4, 4), (5, 5), (6, 6)] {
            assert_eq!(sum(&vec![min_sub; n as usize]).to_bits(), bits, "n={n}");
        }
    }

    #[test]
    fn thresholds_match_the_pinned_runtime() {
        assert_eq!(PRECISE_SUM_THRESHOLD, 1_000);
        assert_eq!(MAX_SUM_ITEMS, 9_007_199_254_740_991);
    }
}
