// SPDX-License-Identifier: BSD-3-Clause
//! Bounded native property snapshots for the Baseline fast path.
//!
//! The table holds only marshalled `JSVALUE64` words and per-site proofs. It
//! is rebuilt for every native entry from the validated property site cache,
//! so no JavaScript heap pointer, object handle or stale value survives a
//! call, collection or abrupt exit.

use super::VirtualRegister;
use crate::inline_cache::MonoReceiverHit;
use crate::interpreter::RuntimeValue;
use crate::property::PropertyKey;

/// Hard bound on distinct native property sites in one compiled block.
pub(crate) const MAX_FAST_PROPERTY_SITES: usize = 64;

/// Hard bound on ordered scalar stores replayed from one native entry.
pub(crate) const MAX_FAST_STORE_LOG: usize = 64;

/// Header words placed at `property_log_end`: `[cell_gets, cell_stores]`.
pub(crate) const PROPERTY_CELL_HEADER_WORDS: usize = 2;
pub(crate) const PROPERTY_CELL_GETS_BYTE_OFFSET: i32 = 0;
pub(crate) const PROPERTY_CELL_STORES_BYTE_OFFSET: i32 = 8;
/// Stride (in 64-bit words) of one coherent mutable property cell.
pub(crate) const PROPERTY_CELL_WORDS: usize = 4;
/// Cell word offsets (in 64-bit words): base handle (0), live value (1), flags (2), reserved (3).
pub(crate) const PROPERTY_CELL_VALUE: usize = 1;
pub(crate) const PROPERTY_CELL_FLAGS: usize = 2;
/// Byte offsets into one mutable property cell for native codegen.
pub(crate) const PROPERTY_CELL_VALUE_BYTE_OFFSET: i32 = (PROPERTY_CELL_VALUE * 8) as i32;
pub(crate) const PROPERTY_CELL_FLAGS_BYTE_OFFSET: i32 = (PROPERTY_CELL_FLAGS * 8) as i32;
/// Cell flag bits: writable own-data property and dirty scalar writeback.
pub(crate) const PROPERTY_CELL_FLAG_WRITABLE: u64 = 1;
pub(crate) const PROPERTY_CELL_FLAG_DIRTY: u64 = 2;

/// One inlinable own-data getter or provable scalar store.
#[derive(Clone, Debug)]
pub(crate) struct FastPropertySite {
    pub(crate) index: usize,
    pub(crate) pc: usize,
    pub(crate) base: VirtualRegister,
    /// `base` followed by transitive `op_mov` source registers (nearest first),
    /// so entry publication can read a parameter or local before the block's
    /// leading `op_mov` copies it into `base`.
    pub(crate) base_sources: Vec<VirtualRegister>,
    pub(crate) dst_local: u32,
    pub(crate) key: PropertyKey,
    /// `Some` for a store site; the value register.
    pub(crate) store: Option<FastStoreSite>,
    /// `Some(key_id)` when this site belongs to a coherent read/write mutable cell
    /// shared across all aliased reads and stores of the same `(object, key_id)`.
    pub(crate) mutable_key_id: Option<u32>,
}

impl FastPropertySite {
    /// Expands `base_sources` with transitive `op_mov` sources in nearest-first order.
    pub(crate) fn close_base_sources(&mut self, moves: &[(VirtualRegister, VirtualRegister)]) {
        let mut next = 0;
        while next < self.base_sources.len() {
            let reg = self.base_sources[next];
            next += 1;
            for &(dst, src) in moves {
                if dst == reg
                    && !matches!(src, VirtualRegister::Constant(_))
                    && !self.base_sources.contains(&src)
                {
                    self.base_sources.push(src);
                }
            }
        }
    }
}

/// Compile-time metadata for a store that appends to the ordered log.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FastStoreSite {
    pub(crate) value: VirtualRegister,
}

/// One validated value published before a native entry.
#[derive(Clone, Debug)]
pub(crate) struct FastPropertyPublication {
    pub(crate) index: usize,
    pub(crate) base: VirtualRegister,
    pub(crate) value: RuntimeValue,
    /// `Some` only for a store whose receiver and writable slot were proved.
    pub(crate) store: Option<FastStoreProof>,
    /// `Some(key_id)` when this publication feeds a coherent mutable cell.
    pub(crate) mutable_key_id: Option<u32>,
}

/// Host-side proof replayed after the native block before any exit.
#[derive(Clone, Debug)]
pub(crate) struct FastStoreProof {
    pub(crate) base: RuntimeValue,
    pub(crate) hit: MonoReceiverHit,
}
