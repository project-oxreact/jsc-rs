// SPDX-License-Identifier: BSD-3-Clause
//! The `0xfe` instructions. Every access of a memory takes the lock of its
//! bytes, which is what makes a read-modify-write one step to the agents that
//! share the memory; `wait` and `notify` of a shared memory use the queue that
//! `Atomics.wait` and `Atomics.notify` use on its buffer. The order of the
//! checks, and the truncation of `expected` to the access width, follow
//! WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.

use crate::wasm::atomics::{Atomic, Kind, Rmw};
use crate::wasm_exec::Trap;

use super::{RefAccess, Request, State};

impl State {
    /// The address of an access of `bytes` at the operand on top: alignment
    /// is checked before the bounds.
    fn atomic_address(&mut self, offset: u32, bytes: usize) -> Result<usize, Trap> {
        let base = self.pop()? as u32;
        let address = u64::from(base) + u64::from(offset);
        if address % bytes as u64 != 0 {
            return Err(Trap::UnalignedMemory);
        }
        if address + bytes as u64 > self.memory.len() as u64 {
            return Err(Trap::OutOfBoundsMemory);
        }
        usize::try_from(address).map_err(|_| Trap::OutOfBoundsMemory)
    }

    fn atomic_load(&self, address: usize, bytes: usize) -> Result<u64, Trap> {
        let data = self.memory.bytes().ok_or(Trap::Inconsistent)?;
        let part = data
            .get(address..address + bytes)
            .ok_or(Trap::OutOfBoundsMemory)?;
        let mut word = [0; 8];
        word[..bytes].copy_from_slice(part);
        Ok(u64::from_le_bytes(word))
    }

    fn atomic_store(&self, address: usize, bytes: usize, value: u64) -> Result<(), Trap> {
        if self.memory.write(address, &value.to_le_bytes()[..bytes]) {
            Ok(())
        } else {
            Err(Trap::OutOfBoundsMemory)
        }
    }

    /// The bytes at `address`, changed by `change` in one hold of the memory's
    /// lock: the value they had.
    fn read_modify_write(
        &self,
        address: usize,
        bytes: usize,
        change: impl FnOnce(u64) -> Option<u64>,
    ) -> Result<u64, Trap> {
        self.memory
            .read_modify_write(address, bytes, change)?
            .ok_or(Trap::OutOfBoundsMemory)
    }

    /// Performs `atomic`, or returns what the embedding has to do for it.
    pub(super) fn atomic_op(
        &mut self,
        atomic: Atomic,
        offset: u32,
    ) -> Result<Option<Request>, Trap> {
        let bytes = 1usize << atomic.log2;
        // The narrow forms of an `i32` or `i64` instruction zero extend.
        let mask = u64::MAX >> (64 - 8 * bytes as u32);
        match atomic.kind {
            Kind::Load => {
                let address = self.atomic_address(offset, bytes)?;
                let value = self.atomic_load(address, bytes)?;
                self.stack.push(value);
            }
            Kind::Store => {
                let value = self.pop()?;
                let address = self.atomic_address(offset, bytes)?;
                self.atomic_store(address, bytes, value)?;
            }
            Kind::Rmw(op) => {
                let value = self.pop()?;
                let address = self.atomic_address(offset, bytes)?;
                let old = self.read_modify_write(address, bytes, |old| {
                    Some(match op {
                        Rmw::Add => old.wrapping_add(value),
                        Rmw::Sub => old.wrapping_sub(value),
                        Rmw::And => old & value,
                        Rmw::Or => old | value,
                        Rmw::Xor => old ^ value,
                        Rmw::Exchange => value,
                    })
                })?;
                self.stack.push(old);
            }
            Kind::CompareExchange => {
                let replacement = self.pop()?;
                let expected = self.pop()? & mask;
                let address = self.atomic_address(offset, bytes)?;
                let old = self.read_modify_write(address, bytes, |old| {
                    (old == expected).then_some(replacement)
                })?;
                self.stack.push(old);
            }
            Kind::Notify => {
                let count = self.pop()? as u32;
                // A misaligned address is out of bounds here.
                let address = self
                    .atomic_address(offset, bytes)
                    .map_err(|_| Trap::OutOfBoundsMemory)?;
                if !self.memory.is_shared() {
                    self.stack.push(0);
                    return Ok(None);
                }
                return Ok(Some(Request::access(
                    0,
                    RefAccess::Notify {
                        memory: self.selected(),
                        address,
                        count,
                    },
                )));
            }
            Kind::Wait => {
                let timeout = self.pop()? as i64;
                let expected = self.pop()? & mask;
                let address = self
                    .atomic_address(offset, bytes)
                    .map_err(|_| Trap::OutOfBoundsMemory)?;
                if !self.memory.is_shared() {
                    return Err(Trap::OutOfBoundsMemory);
                }
                return Ok(Some(Request::access(
                    0,
                    RefAccess::Wait {
                        memory: self.selected(),
                        address,
                        expected,
                        wide: atomic.wide,
                        timeout,
                    },
                )));
            }
            Kind::Fence => {}
        }
        Ok(None)
    }
}
