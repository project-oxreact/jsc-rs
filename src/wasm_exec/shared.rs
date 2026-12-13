// SPDX-License-Identifier: BSD-3-Clause
//! Memories and globals that an instance shares with its host, or with other
//! instances.
//!
//! A [`Memory`] or a [`Global`] is a handle: cloning it makes another name
//! for the same object, as `WebAssembly.Memory` and `WebAssembly.Global`
//! objects are in the JavaScript API. Handing one to
//! [`Imports`](super::Imports) makes a module use it as its own, so the module
//! and the holder of the handle see each other's changes at once, including
//! the changes of a call that is still running (a host function sees what the
//! wasm code before it wrote) and the changes of a failed instantiation (the
//! segments written before the failing one stay written).
//!
//! The sharing is `Rc` and `RefCell`, without `unsafe`. Every access, inside
//! the executor and in the methods here, borrows for its own duration only and
//! never panics: if a borrow cannot be had (only possible when a host function
//! holds the guard of [`Caller::memory`](super::Caller::memory) while it
//! calls into an instance), the handle's methods report failure and the
//! executor traps with [`Trap::Inconsistent`].

use std::cell::{Cell, Ref, RefCell, RefMut};
use std::fmt;
use std::rc::Rc;

use crate::wasm_module::ValueType;

use super::interp::{MAX_PAGES, PAGE_SIZE};
use super::{Trap, Value};

/// Why a [`Memory`] could not be made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryError {
    /// More pages than a 32-bit memory can have, or a maximum below the
    /// initial size.
    InvalidLimits,
    /// The allocation failed.
    Allocation,
}

impl fmt::Display for MemoryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MemoryError::InvalidLimits => f.write_str("invalid memory limits"),
            MemoryError::Allocation => f.write_str("memory allocation failed"),
        }
    }
}

impl std::error::Error for MemoryError {}

#[derive(Debug)]
pub(super) struct MemoryData {
    pub bytes: Vec<u8>,
    /// The most pages this memory itself allows; `None` is the engine's
    /// largest.
    pub maximum: Option<u32>,
    /// How many times the memory has grown, by the host or by an instance.
    /// A growth by zero pages counts: the engine detaches the old
    /// `ArrayBuffer` of a memory then too.
    pub generation: u64,
}

impl MemoryData {
    pub(super) fn pages(&self) -> usize {
        self.bytes.len() / PAGE_SIZE
    }

    /// Grows by `delta` pages if the result is within `cap` pages and the
    /// memory's own maximum and the allocation succeeds. Returns the old size
    /// in pages.
    pub(super) fn grow(&mut self, delta: usize, cap: usize) -> Option<u32> {
        let pages = self.pages();
        let own = self.maximum.map_or(MAX_PAGES, |maximum| maximum as usize);
        let new_pages = pages.checked_add(delta)?;
        if new_pages > cap.min(own).min(MAX_PAGES) {
            return None;
        }
        let new_len = new_pages.checked_mul(PAGE_SIZE)?;
        self.bytes
            .try_reserve_exact(new_len - self.bytes.len())
            .ok()?;
        self.bytes.resize(new_len, 0);
        self.generation += 1;
        u32::try_from(pages).ok()
    }
}

/// A linear memory.
#[derive(Clone, Debug)]
pub struct Memory {
    cell: Rc<RefCell<MemoryData>>,
}

impl Memory {
    /// A zeroed memory of `initial` pages (of 64 KiB) that can grow to
    /// `maximum` pages, or to the most a 32-bit memory has when there is no
    /// maximum.
    pub fn new(initial: u32, maximum: Option<u32>) -> Result<Memory, MemoryError> {
        if initial as usize > MAX_PAGES
            || maximum.is_some_and(|m| m < initial || m as usize > MAX_PAGES)
        {
            return Err(MemoryError::InvalidLimits);
        }
        let size = initial as usize * PAGE_SIZE;
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(size)
            .map_err(|_| MemoryError::Allocation)?;
        bytes.resize(size, 0);
        Ok(Memory::from_data(MemoryData {
            bytes,
            maximum,
            generation: 0,
        }))
    }

    pub(super) fn from_data(data: MemoryData) -> Memory {
        Memory {
            cell: Rc::new(RefCell::new(data)),
        }
    }

    /// The memory of a module that has none.
    pub(super) fn none() -> Memory {
        Memory::from_data(MemoryData {
            bytes: Vec::new(),
            maximum: Some(0),
            generation: 0,
        })
    }

    pub(super) fn lock(&self) -> Result<RefMut<'_, MemoryData>, Trap> {
        self.cell.try_borrow_mut().map_err(|_| Trap::Inconsistent)
    }

    pub(super) fn bytes(&self) -> Option<Ref<'_, [u8]>> {
        self.cell
            .try_borrow()
            .ok()
            .map(|data| Ref::map(data, |data| data.bytes.as_slice()))
    }

    /// How many times the memory has grown. A host that hands out a view of
    /// the memory (the JavaScript `buffer`) compares this with the value it
    /// saw when it made the view: a different number means the view is stale.
    pub fn generation(&self) -> u64 {
        self.cell.try_borrow().map_or(0, |data| data.generation)
    }

    /// Borrows the bytes for reading, or `None` if the memory is being
    /// written. The guard must be dropped before anything else touches the
    /// memory; a call into an instance while it is held traps.
    pub fn borrow_bytes(&self) -> Option<Ref<'_, [u8]>> {
        self.bytes()
    }

    /// Borrows the bytes for writing, or `None` if the memory is borrowed.
    /// The same rule as [`Memory::borrow_bytes`] applies.
    pub fn borrow_bytes_mut(&self) -> Option<RefMut<'_, [u8]>> {
        self.cell
            .try_borrow_mut()
            .ok()
            .map(|data| RefMut::map(data, |data| data.bytes.as_mut_slice()))
    }

    /// Whether both handles are the same memory.
    pub fn same(&self, other: &Memory) -> bool {
        Rc::ptr_eq(&self.cell, &other.cell)
    }

    /// The current size in bytes.
    pub fn len(&self) -> usize {
        self.cell.try_borrow().map_or(0, |data| data.bytes.len())
    }

    /// Whether the memory has no bytes.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The current size in pages.
    pub fn pages(&self) -> u32 {
        self.cell
            .try_borrow()
            .map_or(0, |data| u32::try_from(data.pages()).unwrap_or(u32::MAX))
    }

    /// The most pages the memory can have, if it declares one.
    pub fn maximum(&self) -> Option<u32> {
        self.cell.try_borrow().ok().and_then(|data| data.maximum)
    }

    /// Grows by `delta` pages, returning the old size in pages, or `None` if
    /// that would pass the maximum or the allocation fails.
    pub fn grow(&self, delta: u32) -> Option<u32> {
        self.cell
            .try_borrow_mut()
            .ok()?
            .grow(delta as usize, MAX_PAGES)
    }

    /// Copies `length` bytes from `offset`, or `None` if they are not all
    /// inside the memory.
    pub fn read(&self, offset: usize, length: usize) -> Option<Vec<u8>> {
        let data = self.cell.try_borrow().ok()?;
        let end = offset.checked_add(length)?;
        data.bytes.get(offset..end).map(<[u8]>::to_vec)
    }

    /// Writes `bytes` at `offset`; `false` (and nothing written) if they do
    /// not all fit inside the memory.
    pub fn write(&self, offset: usize, bytes: &[u8]) -> bool {
        let Ok(mut data) = self.cell.try_borrow_mut() else {
            return false;
        };
        let Some(end) = offset.checked_add(bytes.len()) else {
            return false;
        };
        match data.bytes.get_mut(offset..end) {
            Some(target) => {
                target.copy_from_slice(bytes);
                true
            }
            None => false,
        }
    }
}

/// Why a [`Global`] could not be changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlobalError {
    /// The global is immutable.
    Immutable,
    /// The value is not of the global's type.
    Type,
}

impl fmt::Display for GlobalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GlobalError::Immutable => f.write_str("the global is immutable"),
            GlobalError::Type => f.write_str("the value is not of the global's type"),
        }
    }
}

impl std::error::Error for GlobalError {}

/// A global variable of a numeric type.
#[derive(Clone, Debug)]
pub struct Global {
    ty: ValueType,
    mutable: bool,
    cell: Rc<Cell<u64>>,
}

impl Global {
    /// A global holding `value`, of the value's type.
    pub fn new(value: Value, mutable: bool) -> Global {
        Global {
            ty: value.ty(),
            mutable,
            cell: Rc::new(Cell::new(value.bits())),
        }
    }

    pub(super) fn from_cell(ty: ValueType, mutable: bool, cell: Rc<Cell<u64>>) -> Global {
        Global { ty, mutable, cell }
    }

    pub(super) fn cell(&self) -> &Rc<Cell<u64>> {
        &self.cell
    }

    /// The global's type.
    pub fn ty(&self) -> ValueType {
        self.ty
    }

    /// Whether the global can be changed.
    pub fn is_mutable(&self) -> bool {
        self.mutable
    }

    /// Whether both handles are the same global.
    pub fn same(&self, other: &Global) -> bool {
        Rc::ptr_eq(&self.cell, &other.cell)
    }

    /// The current value.
    pub fn get(&self) -> Value {
        Value::from_bits(self.ty, self.cell.get()).unwrap_or(Value::I32(0))
    }

    /// Changes the value, which must be of the global's type.
    pub fn set(&self, value: Value) -> Result<(), GlobalError> {
        if !self.mutable {
            return Err(GlobalError::Immutable);
        }
        if value.ty() != self.ty {
            return Err(GlobalError::Type);
        }
        self.cell.set(value.bits());
        Ok(())
    }
}
