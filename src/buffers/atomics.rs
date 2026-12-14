// SPDX-License-Identifier: BSD-3-Clause
//! A read-modify-write holds one exclusive storage guard across both
//! operations. All script hooks run before acquiring that guard.
//! No pointer escapes and no result conversion can call back into the VM.

use super::*;

#[derive(Clone, Copy)]
pub(crate) enum AtomicAction {
    Load,
    Exchange(u64),
    CompareExchange(u64, u64),
    Add(u64),
    Sub(u64),
    And(u64),
    Or(u64),
    Xor(u64),
}

pub(crate) struct AtomicAccess {
    pub(crate) previous: Value,
    /// A load or a failed compare-exchange only observed the location.
    pub(crate) wrote: bool,
}

impl TypedArray {
    pub(crate) fn atomic_access(&self, index: usize, action: AtomicAction) -> Option<AtomicAccess> {
        use AtomicAction::*;
        if self.element.is_float() || self.element == ElementType::Uint8Clamped {
            return None;
        }
        let mut inner = self.buffer.borrow_mut();
        if index >= self.view_length(&inner) {
            return None;
        }
        let width = self.element.size();
        let start = self.byte_offset.checked_add(index.checked_mul(width)?)?;
        let mut bytes = inner.data.get_mut(start..start.checked_add(width)?)?;
        let old = decode_value(self.element, &bytes, NATIVE_LITTLE_ENDIAN);
        // Arithmetic is modulo the element width. Reinterpret the bits
        // independently of the signedness used to return the old value.
        let mask = u64::MAX >> (64 - width * 8);
        let bits = match old {
            Value::BigInt64(v) => v as u64,
            Value::BigUint64(v) => v,
            Value::Number(n) => n as i64 as u64,
        } & mask;
        let observed = AtomicAccess {
            previous: old,
            wrote: false,
        };
        let next = match action {
            Load => return Some(observed),
            Exchange(v) => v,
            CompareExchange(expected, _) if expected & mask != bits => return Some(observed),
            CompareExchange(_, v) => v,
            Add(v) => bits.wrapping_add(v),
            Sub(v) => bits.wrapping_sub(v),
            And(v) => bits & v,
            Or(v) => bits | v,
            Xor(v) => bits ^ v,
        } & mask;
        let word = if width == 8 {
            Value::BigUint64(next)
        } else {
            Value::Number(next as f64)
        };
        bytes.copy_from_slice(&word.to_native_bytes(self.element).ok()?[..width]);
        Some(AtomicAccess {
            wrote: true,
            ..observed
        })
    }
}
