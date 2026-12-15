// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//! The order in which the reference lists a class's static members.
//!
//! JavaScriptCore keeps each static table in a `WTF::HashMap` keyed by name and
//! lists it in slot order, so `Object.keys` follows the names' hashes and not
//! the definition. The hash is WTF's use of rapidhash, ported below from
//! `Source/WTF/wtf/text/RapidHash.h`, whose notice follows. The table rules
//! (first size 8, triangular probing, growth at three quarters full) are those
//! of `Source/WTF/wtf/HashTable.h`.
//!
//! rapidhash - Very fast, high quality, platform-independent hashing algorithm.
//! Copyright (C) 2024 Nicolas De Carli
//!
//! Based on 'wyhash', by Wang Yi <godspeed_china@yeah.net>
//!
//! BSD 2-Clause License (https://www.opensource.org/licenses/bsd-license.php)
//!
//! Redistribution and use in source and binary forms, with or without
//! modification, are permitted provided that the following conditions are
//! met:
//!
//!    * Redistributions of source code must retain the above copyright
//!      notice, this list of conditions and the following disclaimer.
//!    * Redistributions in binary form must reproduce the above
//!      copyright notice, this list of conditions and the following disclaimer
//!      in the documentation and/or other materials provided with the
//!      distribution.
//!
//! THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
//! "AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
//! LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
//! A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
//! OWNER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
//! SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
//! LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
//! DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
//! THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
//! (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
//! OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
//!
//! You can contact the author at:
//!   - rapidhash source repository: https://github.com/Nicoshev/rapidhash

const SECRET: [u64; 3] = [
    0x2d35_8dcc_aa6c_78a5,
    0x8bb8_4b93_962e_acc9,
    0x4b33_a62e_d433_d4a3,
];
const FIRST_SIZE: usize = 8;
/// WTF keeps the top eight bits of a string's hash for flags.
const HASH_MASK: u32 = (1 << 24) - 1;

fn multiply(a: u64, b: u64) -> (u64, u64) {
    let product = u128::from(a) * u128::from(b);
    (product as u64, (product >> 64) as u64)
}

fn mix(a: u64, b: u64) -> u64 {
    let (low, high) = multiply(a, b);
    low ^ high
}

fn rapidhash(bytes: &[u8]) -> u64 {
    let length = bytes.len();
    let eight = |at: usize| {
        bytes[at..at + 8]
            .iter()
            .rev()
            .fold(0, |word, &byte| word << 8 | u64::from(byte))
    };
    let four = |at: usize| {
        bytes[at..at + 4]
            .iter()
            .rev()
            .fold(0, |word, &byte| word << 8 | u64::from(byte))
    };
    let mut seed = mix(SECRET[0], SECRET[1]) ^ length as u64;
    let (mut a, mut b) = if (4..=16).contains(&length) {
        let delta = if length >= 8 { 4 } else { 0 };
        (
            four(0) << 32 | four(length - 4),
            four(delta) << 32 | four(length - 4 - delta),
        )
    } else if length > 16 {
        let (mut left, mut at) = (length, 0);
        if left > 48 {
            let (mut second, mut third) = (seed, seed);
            while {
                seed = mix(eight(at) ^ SECRET[0], eight(at + 8) ^ seed);
                second = mix(eight(at + 16) ^ SECRET[1], eight(at + 24) ^ second);
                third = mix(eight(at + 32) ^ SECRET[2], eight(at + 40) ^ third);
                at += 48;
                left -= 48;
                left >= 48
            } {}
            seed ^= second ^ third;
        }
        if left > 16 {
            seed = mix(eight(at) ^ SECRET[2], eight(at + 8) ^ seed ^ SECRET[1]);
            if left > 32 {
                seed = mix(eight(at + 16) ^ SECRET[2], eight(at + 24) ^ seed);
            }
        }
        (eight(at + left - 16), eight(at + left - 8))
    } else if length > 0 {
        let byte = |at: usize| u64::from(bytes[at]);
        (
            byte(0) << 56 | byte(length >> 1) << 32 | byte(length - 1),
            0,
        )
    } else {
        (0, 0)
    };
    a ^= SECRET[1];
    b ^= seed;
    let (low, high) = multiply(a, b);
    mix(low ^ SECRET[0] ^ length as u64, high ^ SECRET[1])
}

/// `StringImpl::hash`: one byte per character for a Latin-1 name.
fn hash(name: &[u16]) -> u32 {
    let bytes: Vec<u8> = if name.iter().all(|&unit| unit <= 0xff) {
        name.iter().map(|&unit| unit as u8).collect()
    } else {
        name.iter().flat_map(|unit| unit.to_le_bytes()).collect()
    };
    match rapidhash(&bytes) as u32 & HASH_MASK {
        0 => 0x80_0000,
        hash => hash,
    }
}

/// The first free slot for `hash`, or None if `taken` finds the name.
fn probe(table: &[Option<usize>], hash: u32, taken: impl Fn(usize) -> bool) -> Option<usize> {
    let mask = table.len() - 1;
    let mut slot = hash as usize & mask;
    let mut step = 0;
    while let Some(held) = table[slot] {
        if taken(held) {
            return None;
        }
        step += 1;
        slot = (slot + step) & mask;
    }
    Some(slot)
}

/// The slot order of a table into which `members` are added in turn. A name
/// which is already there is left out.
fn slot_order(hashes: &[u32], names: &[&[u16]], members: &[usize]) -> Vec<usize> {
    let mut table: Vec<Option<usize>> = vec![None; FIRST_SIZE];
    let mut count = 0;
    for &member in members {
        let found = probe(&table, hashes[member], |held| names[held] == names[member]);
        let Some(slot) = found else {
            continue;
        };
        table[slot] = Some(member);
        count += 1;
        let full = if table.len() <= 1024 {
            count * 4 >= table.len() * 3
        } else {
            count * 2 >= table.len()
        };
        if full {
            let mut grown = vec![None; table.len() * 2];
            for held in table.into_iter().flatten() {
                if let Some(slot) = probe(&grown, hashes[held], |_| false) {
                    grown[slot] = Some(held);
                }
            }
            table = grown;
        }
    }
    table.into_iter().flatten().collect()
}

/// `members` as the reference lists them: without repeated names, in the order
/// of the per-context copy which it makes of the class's own table.
pub(super) fn as_listed<T>(members: Vec<T>, name: impl Fn(&T) -> &[u16]) -> Vec<T> {
    let names: Vec<&[u16]> = members.iter().map(&name).collect();
    let hashes: Vec<u32> = names.iter().map(|name| hash(name)).collect();
    let all: Vec<usize> = (0..names.len()).collect();
    let order = slot_order(&hashes, &names, &slot_order(&hashes, &names, &all));
    let mut members: Vec<Option<T>> = members.into_iter().map(Some).collect();
    order
        .into_iter()
        .filter_map(|index| members[index].take())
        .collect()
}
