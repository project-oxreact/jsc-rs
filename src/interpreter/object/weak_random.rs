// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit Source/WTF/wtf/WeakRandom.h at the revision in NOTICE.
/*
 * Copyright (C) 2009, 2015 Apple Inc. All rights reserved.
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
 *
 * Vigna, Sebastiano (2014). "Further scramblings of Marsaglia's xorshift
 * generators". arXiv:1404.0390 (http://arxiv.org/abs/1404.0390)
 *
 * See also https://en.wikipedia.org/wiki/Xorshift.
 */

//! Per-realm xorshift128+ state for JavaScript Math.random.
//! Like the pinned engine, this is unsuitable for cryptography.

use super::Runtime;
use std::hash::{BuildHasher, RandomState};

#[derive(Clone, Copy)]
pub(super) struct WeakRandom {
    seed: u32,
    low: u64,
    high: u64,
}

impl WeakRandom {
    fn seeded(seed: u32) -> Self {
        let word = u64::from(seed.max(1));
        let mut rng = Self {
            seed,
            low: word,
            high: word,
        };
        rng.advance();
        rng
    }

    pub(super) const fn seed(self) -> u32 {
        self.seed
    }

    fn advance(&mut self) -> u64 {
        let mut x = self.low;
        let y = self.high;
        self.low = y;
        x ^= x << 23;
        x ^= x >> 17;
        self.high = x ^ y ^ (y >> 26);
        self.high.wrapping_add(y)
    }

    fn sample(&mut self) -> f64 {
        const SCALE: u64 = 1 << 53;
        (self.advance() & (SCALE - 1)) as f64 / SCALE as f64
    }
}

impl Runtime<'_> {
    /// The current realm's seed, initializing the stream like `weakRandom()`.
    pub(crate) fn random_seed(&self) -> u32 {
        let state = &self.realm().weak_random;
        let rng = state
            .get()
            .unwrap_or_else(|| WeakRandom::seeded(RandomState::new().hash_one(0_u32) as u32));
        let seed = rng.seed();
        state.set(Some(rng));
        seed
    }

    pub(crate) fn set_random_seed(&self, seed: u32) {
        self.realm().weak_random.set(Some(WeakRandom::seeded(seed)));
    }

    pub(crate) fn random(&self) -> f64 {
        let state = &self.realm().weak_random;
        // Draw a fresh 32-bit seed from a randomly keyed standard-library
        // hasher on first use. Only this realm advances the resulting stream.
        let mut rng = state
            .get()
            .unwrap_or_else(|| WeakRandom::seeded(RandomState::new().hash_one(0_u32) as u32));
        let result = rng.sample();
        state.set(Some(rng));
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinned_seed_sequences() {
        // JSC --forceWeakRandomSeed=true --forcedWeakRandomSeed=N,
        // printing six draws multiplied by 2**53.
        for (seed, sequence) in [
            (
                1,
                [
                    8388673_u64,
                    70368752570370,
                    140737497800769,
                    140771849408641,
                    79199264309834,
                    87995449480212,
                ],
            ),
            (
                42,
                [
                    352324271,
                    2955487607955550,
                    5910974865689588,
                    5912417633220208,
                    2974525380103914,
                    2992120097319017,
                ],
            ),
            (
                u32::MAX,
                [
                    9006928143290304,
                    8919512673918855,
                    4328189405929358,
                    8989879129083839,
                    147636227149809,
                    3516272684969464,
                ],
            ),
        ] {
            let mut rng = WeakRandom::seeded(seed);
            for expected in sequence {
                assert_eq!(rng.sample() * (1_u64 << 53) as f64, expected as f64);
            }
        }
        assert_eq!(
            WeakRandom::seeded(0).sample(),
            WeakRandom::seeded(1).sample()
        );
    }
}
