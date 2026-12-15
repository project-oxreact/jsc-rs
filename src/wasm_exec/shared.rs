// SPDX-License-Identifier: BSD-3-Clause
//! Memories, tables and globals that an instance shares with its host, or with
//! other instances.
//!
//! A [`Memory`], a [`Table`] or a [`Global`] is a handle: cloning it makes another name
//! for the same object, as `WebAssembly.Memory`, `WebAssembly.Table` and
//! `WebAssembly.Global`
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
//!
//! The bytes of a *shared* memory are the one exception to "VM-local": they
//! live in a [`SharedStore`], behind a mutex, that any number of agents hold
//! through a [`SharedMemory`] handle. No pointer into the bytes leaves the
//! lock: every access takes it for its own duration, as the access of a
//! `SharedArrayBuffer` does, and the thread that holds it is recorded so that
//! a second guard in the same thread fails the way a second `RefCell` borrow
//! does, instead of waiting on itself.

use std::cell::{Cell, OnceCell, Ref, RefCell, RefMut};
use std::fmt;
use std::ops::{Deref, DerefMut, Range};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::wasm_module::{RefType, ValueType};

use super::interp::{MAX_PAGES, PAGE_SIZE};
use super::{NULL_REF, Trap, Value};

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

/// The thread of the caller, as a nonzero number, to tell a guard held by this
/// thread from one held by another.
fn thread_token() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    thread_local! {
        static TOKEN: u64 = NEXT.fetch_add(1, Ordering::Relaxed);
    }
    TOKEN.with(|token| *token)
}

/// The bytes of a shared memory, and the queue of the agents waiting on them.
#[derive(Debug)]
pub(crate) struct SharedStore {
    data: Mutex<MemoryData>,
    /// The token of the thread that holds `data`, or 0.
    holder: AtomicU64,
    waiters: Arc<crate::buffers::WaitList>,
}

/// A handle on a shared memory that can cross to another agent. It holds no
/// VM state: the other agent makes a [`Memory`] of its own from it (see
/// [`Memory::from_shared`]), which sees the same bytes, the same size and the
/// same waiters.
#[derive(Clone, Debug)]
pub struct SharedMemory {
    store: Arc<SharedStore>,
    is_64: bool,
    reflected_maximum: Option<u64>,
}

impl SharedMemory {
    /// The most pages the memory can have.
    #[must_use]
    pub fn maximum(&self) -> Option<u32> {
        self.store
            .lock_shared()
            .ok()
            .and_then(|data| data.guard.maximum)
    }
}

impl SharedStore {
    /// The guard of the bytes, or `Inconsistent` if this thread holds one
    /// already.
    fn lock_shared(&self) -> Result<SharedGuard<'_>, Trap> {
        let token = thread_token();
        if self.holder.load(Ordering::Acquire) == token {
            return Err(Trap::Inconsistent);
        }
        let guard = self.data.lock().unwrap_or_else(|e| e.into_inner());
        self.holder.store(token, Ordering::Release);
        Ok(SharedGuard {
            guard,
            holder: &self.holder,
        })
    }
}

/// The lock of a shared memory's bytes, held by this thread.
pub(super) struct SharedGuard<'a> {
    guard: MutexGuard<'a, MemoryData>,
    holder: &'a AtomicU64,
}

impl Drop for SharedGuard<'_> {
    fn drop(&mut self) {
        // Before the mutex is released, which is when `guard` drops.
        self.holder.store(0, Ordering::Release);
    }
}

/// The bytes of a memory, for writing.
pub(super) enum MemoryGuard<'a> {
    Local(RefMut<'a, MemoryData>),
    Shared(SharedGuard<'a>),
}

impl Deref for MemoryGuard<'_> {
    type Target = MemoryData;

    #[inline]
    fn deref(&self) -> &MemoryData {
        match self {
            MemoryGuard::Local(data) => data,
            MemoryGuard::Shared(data) => &data.guard,
        }
    }
}

impl DerefMut for MemoryGuard<'_> {
    #[inline]
    fn deref_mut(&mut self) -> &mut MemoryData {
        match self {
            MemoryGuard::Local(data) => data,
            MemoryGuard::Shared(data) => &mut data.guard,
        }
    }
}

/// The bytes of a memory, for reading. An ordinary memory can be read by any
/// number of guards at once; a shared one is read under its lock.
pub(super) enum ReadGuard<'a> {
    Local(Ref<'a, MemoryData>),
    Shared(SharedGuard<'a>),
}

impl Deref for ReadGuard<'_> {
    type Target = MemoryData;

    #[inline]
    fn deref(&self) -> &MemoryData {
        match self {
            ReadGuard::Local(data) => data,
            ReadGuard::Shared(data) => &data.guard,
        }
    }
}

/// A run of the bytes of a memory, read.
pub struct MemoryBytes<'a> {
    guard: ReadGuard<'a>,
    range: Option<Range<usize>>,
}

impl MemoryBytes<'_> {
    /// The bytes in `range` of these, if they are all there.
    #[must_use]
    pub fn narrow(mut self, range: Range<usize>) -> Option<Self> {
        let whole = self.guard.bytes.len();
        let base = self.range.take().unwrap_or(0..whole);
        let start = base.start.checked_add(range.start)?;
        let end = base.start.checked_add(range.end)?;
        (range.start <= range.end && end <= base.end).then(|| {
            self.range = Some(start..end);
            self
        })
    }
}

impl Deref for MemoryBytes<'_> {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        match &self.range {
            Some(range) => &self.guard.bytes[range.clone()],
            None => &self.guard.bytes,
        }
    }
}

/// A run of the bytes of a memory, written.
pub struct MemoryBytesMut<'a> {
    guard: MemoryGuard<'a>,
    range: Option<Range<usize>>,
}

impl MemoryBytesMut<'_> {
    /// The bytes in `range` of these, if they are all there.
    #[must_use]
    pub fn narrow(mut self, range: Range<usize>) -> Option<Self> {
        let whole = self.guard.bytes.len();
        let base = self.range.take().unwrap_or(0..whole);
        let start = base.start.checked_add(range.start)?;
        let end = base.start.checked_add(range.end)?;
        (range.start <= range.end && end <= base.end).then(|| {
            self.range = Some(start..end);
            self
        })
    }
}

impl Deref for MemoryBytesMut<'_> {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        match &self.range {
            Some(range) => &self.guard.bytes[range.clone()],
            None => &self.guard.bytes,
        }
    }
}

impl DerefMut for MemoryBytesMut<'_> {
    fn deref_mut(&mut self) -> &mut [u8] {
        match &self.range {
            Some(range) => &mut self.guard.bytes[range.clone()],
            None => &mut self.guard.bytes,
        }
    }
}

/// Growth is charged once per backing, including through imported aliases
/// and resizable buffers. The owner already accounts for the initial pages.
#[derive(Debug)]
struct GrowthBudget {
    used: Rc<Cell<usize>>,
    limit: usize,
    max_pages: usize,
    charged: Cell<usize>,
}

impl Drop for GrowthBudget {
    fn drop(&mut self) {
        self.used
            .set(self.used.get().saturating_sub(self.charged.get()));
    }
}

#[derive(Debug)]
struct LocalMemory {
    data: RefCell<MemoryData>,
    budget: OnceCell<GrowthBudget>,
}

#[derive(Clone, Debug)]
enum Store {
    Local(Rc<LocalMemory>),
    Shared(Arc<SharedStore>),
}

/// A linear memory.
#[derive(Clone, Debug)]
pub struct Memory {
    // All wrappers of a shared memory observe the same waiter addresses,
    // even across growth.
    pub(crate) waiters: Option<Arc<crate::buffers::WaitList>>,
    /// Whether the memory's addresses are 64-bit.
    pub(crate) is_64: bool,
    /// The JS declaration may be wider than the executor's storage limit.
    pub(crate) reflected_maximum: Option<u64>,
    cell: Store,
}

impl Memory {
    /// A memory whose bytes any agent that holds its [`SharedMemory`] sees,
    /// and whose size and growth they see too.
    pub fn new_shared(initial: u32, maximum: u32) -> Result<Self, MemoryError> {
        let memory = Self::new(initial, Some(maximum))?;
        let Store::Local(cell) = memory.cell else {
            return Err(MemoryError::Allocation);
        };
        let data = Rc::try_unwrap(cell)
            .map_err(|_| MemoryError::Allocation)?
            .data
            .into_inner();
        let waiters = Arc::<crate::buffers::WaitList>::default();
        Ok(Memory {
            waiters: Some(Arc::clone(&waiters)),
            is_64: false,
            reflected_maximum: None,
            cell: Store::Shared(Arc::new(SharedStore {
                data: Mutex::new(data),
                holder: AtomicU64::new(0),
                waiters,
            })),
        })
    }

    /// The handle another agent makes its own memory of, if this one is
    /// shared.
    #[must_use]
    pub fn shared_handle(&self) -> Option<SharedMemory> {
        match &self.cell {
            Store::Shared(store) => Some(SharedMemory {
                store: Arc::clone(store),
                is_64: self.is_64,
                reflected_maximum: self.reflected_maximum,
            }),
            Store::Local(_) => None,
        }
    }

    /// A memory of this agent over the bytes of `handle`.
    #[must_use]
    pub fn from_shared(handle: &SharedMemory) -> Memory {
        Memory {
            waiters: Some(Arc::clone(&handle.store.waiters)),
            is_64: handle.is_64,
            reflected_maximum: handle.reflected_maximum,
            cell: Store::Shared(Arc::clone(&handle.store)),
        }
    }

    #[must_use]
    pub fn is_shared(&self) -> bool {
        self.waiters.is_some()
    }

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
            waiters: None,
            is_64: false,
            reflected_maximum: None,
            cell: Store::Local(Rc::new(LocalMemory {
                data: RefCell::new(data),
                budget: OnceCell::new(),
            })),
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

    /// The bytes, for writing; `Inconsistent` if they are borrowed already by
    /// this thread.
    #[inline]
    pub(super) fn lock(&self) -> Result<MemoryGuard<'_>, Trap> {
        match &self.cell {
            Store::Local(cell) => cell
                .data
                .try_borrow_mut()
                .map(MemoryGuard::Local)
                .map_err(|_| Trap::Inconsistent),
            Store::Shared(store) => store.lock_shared().map(MemoryGuard::Shared),
        }
    }

    /// Runs `access` on the bytes, for writing, in one hold of them. The
    /// executor's loads and stores come through here, where an ordinary
    /// memory is borrowed as it always was.
    #[inline(always)]
    pub(super) fn with_data<T>(
        &self,
        access: impl FnOnce(&mut MemoryData) -> Result<T, Trap>,
    ) -> Result<T, Trap> {
        match &self.cell {
            Store::Local(cell) => {
                let mut data = cell.data.try_borrow_mut().map_err(|_| Trap::Inconsistent)?;
                access(&mut data)
            }
            Store::Shared(store) => {
                let mut data = store.lock_shared()?;
                access(&mut data.guard)
            }
        }
    }

    /// Runs `access` on the bytes, for reading.
    #[inline(always)]
    pub(super) fn with_data_ref<T>(
        &self,
        access: impl FnOnce(&MemoryData) -> Result<T, Trap>,
    ) -> Result<T, Trap> {
        match &self.cell {
            Store::Local(cell) => {
                let data = cell.data.try_borrow().map_err(|_| Trap::Inconsistent)?;
                access(&data)
            }
            Store::Shared(store) => {
                let data = store.lock_shared()?;
                access(&data.guard)
            }
        }
    }

    fn read_lock(&self) -> Option<ReadGuard<'_>> {
        match &self.cell {
            Store::Local(cell) => cell.data.try_borrow().ok().map(ReadGuard::Local),
            Store::Shared(store) => store.lock_shared().ok().map(ReadGuard::Shared),
        }
    }

    // The guard lives only for the synchronous compiled segment. No
    // borrowed bytes or backing address can be retained by a suspended call.
    // A shared memory is never lent to compiled code: its bytes are for the
    // lock alone.
    #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
    pub(crate) fn checked_region<T>(
        &self,
        range: std::ops::Range<usize>,
        run: impl FnOnce(&mut [u8], u64) -> T,
    ) -> Option<T> {
        if self.is_shared() {
            return None;
        }
        let mut data = self.lock().ok()?;
        let generation = data.generation;
        Some(run(data.bytes.get_mut(range)?, generation))
    }

    pub(super) fn bytes(&self) -> Option<MemoryBytes<'_>> {
        self.read_lock()
            .map(|guard| MemoryBytes { guard, range: None })
    }

    /// How many times the memory has grown. A host that hands out a view of
    /// the memory (the JavaScript `buffer`) compares this with the value it
    /// saw when it made the view: a different number means the view is stale.
    pub fn generation(&self) -> u64 {
        self.read_lock().map_or(0, |data| data.generation)
    }

    /// Borrows the bytes for reading, or `None` if the memory is being
    /// written. The guard must be dropped before anything else touches the
    /// memory; a call into an instance while it is held traps.
    pub fn borrow_bytes(&self) -> Option<MemoryBytes<'_>> {
        self.bytes()
    }

    /// Borrows the bytes for writing, or `None` if the memory is borrowed.
    /// The same rule as [`Memory::borrow_bytes`] applies.
    pub fn borrow_bytes_mut(&self) -> Option<MemoryBytesMut<'_>> {
        self.lock()
            .ok()
            .map(|guard| MemoryBytesMut { guard, range: None })
    }

    /// Whether both handles are the same memory.
    pub fn same(&self, other: &Memory) -> bool {
        match (&self.cell, &other.cell) {
            (Store::Local(a), Store::Local(b)) => Rc::ptr_eq(a, b),
            (Store::Shared(a), Store::Shared(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }

    /// The current size in bytes.
    pub fn len(&self) -> usize {
        self.read_lock().map_or(0, |data| data.bytes.len())
    }

    /// Whether the memory has no bytes.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The current size in pages.
    pub fn pages(&self) -> u32 {
        self.read_lock()
            .map_or(0, |data| u32::try_from(data.pages()).unwrap_or(u32::MAX))
    }

    /// The most pages the memory can have, if it declares one.
    pub fn maximum(&self) -> Option<u32> {
        self.read_lock().and_then(|data| data.maximum)
    }

    /// Grows by `delta` pages, returning the old size in pages, or `None` if
    /// that would pass the maximum or the allocation fails.
    pub fn grow(&self, delta: u32) -> Option<u32> {
        self.grow_capped(delta as usize, MAX_PAGES).ok()?
    }

    pub(crate) fn track_growth(&self, used: &Rc<Cell<usize>>, limit: usize, max_pages: u32) {
        if let Store::Local(local) = &self.cell {
            local.budget.get_or_init(|| GrowthBudget {
                used: Rc::clone(used),
                limit,
                max_pages: max_pages as usize,
                charged: Cell::new(0),
            });
        }
    }

    pub(super) fn grow_capped(&self, delta: usize, cap: usize) -> Result<Option<u32>, Trap> {
        let mut data = self.lock()?;
        if let Store::Local(local) = &self.cell
            && let Some(budget) = local.budget.get()
        {
            let used = budget.used.get();
            if delta > budget.limit.saturating_sub(used) / PAGE_SIZE {
                return Ok(None);
            }
            // No callbacks occur between checking the budget and charging it.
            let result = data.grow(delta, cap.min(budget.max_pages));
            if result.is_some() {
                let bytes = delta * PAGE_SIZE;
                budget.used.set(used + bytes);
                budget.charged.set(budget.charged.get() + bytes);
            }
            return Ok(result);
        }
        Ok(data.grow(delta, cap))
    }

    /// Copies `length` bytes from `offset`, or `None` if they are not all
    /// inside the memory.
    pub fn read(&self, offset: usize, length: usize) -> Option<Vec<u8>> {
        let data = self.read_lock()?;
        let end = offset.checked_add(length)?;
        data.bytes.get(offset..end).map(<[u8]>::to_vec)
    }

    /// Writes `bytes` at `offset`; `false` (and nothing written) if they do
    /// not all fit inside the memory.
    pub fn write(&self, offset: usize, bytes: &[u8]) -> bool {
        let Ok(mut data) = self.lock() else {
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

    /// Reads the `width` bytes at `address` (at most 8, little endian), has
    /// `change` make the bytes to store from them, and writes those, all in
    /// one hold of the lock: no other agent sees or makes a change between.
    /// Returns what was read, or `None` if the bytes are not all inside the
    /// memory.
    pub(super) fn read_modify_write(
        &self,
        address: usize,
        width: usize,
        change: impl FnOnce(u64) -> Option<u64>,
    ) -> Result<Option<u64>, Trap> {
        let mut data = self.lock()?;
        let end = address.checked_add(width).ok_or(Trap::OutOfBoundsMemory)?;
        let part = data
            .bytes
            .get_mut(address..end)
            .ok_or(Trap::OutOfBoundsMemory)?;
        let mut word = [0; 8];
        word[..width].copy_from_slice(part);
        let old = u64::from_le_bytes(word);
        if let Some(new) = change(old) {
            part.copy_from_slice(&new.to_le_bytes()[..width]);
        }
        Ok(Some(old))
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

/// A global variable.
///
/// A global of a numeric type, or of `externref`, can be shared by the host
/// and any number of instances: the cell is the value, or the handle the host
/// made up for an `externref` (see [`Value::ExternRef`]). A `funcref` cell of
/// an instance holds an index into that instance's functions, which means
/// nothing to another: so a `funcref` global the host makes ([`Global::new`])
/// holds the host's own numbers, as a host table does (see [`Table`]), and
/// the global an instance exports is the instance's own, whose number is one
/// of its functions.
#[derive(Clone, Debug)]
pub struct Global {
    ty: ValueType,
    mutable: bool,
    /// Whether the host made the global, so that a reference in it is the
    /// host's handle whatever the type.
    host: bool,
    cell: Rc<Cell<u64>>,
    /// The declared type, with type identities, of a reference whose slot type
    /// does not say it all.
    exact: Option<crate::wasm_module::ValType>,
    /// The high half of a `v128` global; `cell` is the low one. No [`Value`]
    /// holds a vector.
    high: Option<Rc<Cell<u64>>>,
}

impl Global {
    /// A global holding `value`, of the value's type, which the host made:
    /// a reference in it is the host's own handle.
    pub fn new(value: Value, mutable: bool) -> Global {
        Global {
            ty: value.ty(),
            mutable,
            host: true,
            cell: Rc::new(Cell::new(value.bits())),
            exact: None,
            high: None,
        }
    }

    pub(super) fn from_cell(ty: ValueType, mutable: bool, cell: Rc<Cell<u64>>) -> Global {
        Global {
            ty,
            mutable,
            host: false,
            cell,
            exact: None,
            high: None,
        }
    }

    /// The same global as a `v128` one, whose high half `high` holds.
    pub(super) fn with_high(mut self, high: Option<Rc<Cell<u64>>>) -> Global {
        self.high = high;
        self
    }

    pub(super) fn high(&self) -> Option<&Rc<Cell<u64>>> {
        self.high.as_ref()
    }

    /// Whether the global holds a `v128`, which [`Global::get`] cannot give.
    pub fn is_vector(&self) -> bool {
        self.high.is_some()
    }

    pub(crate) fn with_exact(mut self, exact: Option<crate::wasm_module::ValType>) -> Global {
        self.exact = exact;
        self
    }

    pub(crate) fn exact(&self) -> Option<crate::wasm_module::ValType> {
        self.exact
    }

    /// Calls `visit` with the handle the global holds, if it is a non-null
    /// one of the host's: an `externref`, or any reference of a global the
    /// host made. A host that keeps the values behind its handles uses this
    /// to find the ones still in use. Nothing is visited for the `funcref`
    /// global of an instance, whose number is a function index.
    pub fn visit_handle(&self, visit: &mut dyn FnMut(u32)) {
        if self.ty != ValueType::Ref(RefType::ExternRef) && !self.host {
            return;
        }
        let bits = self.cell.get();
        if matches!(self.ty, ValueType::Ref(_))
            && bits != NULL_REF
            && let Ok(handle) = u32::try_from(bits - 1)
        {
            visit(handle);
        }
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
        if value.ty() != self.ty || self.is_vector() {
            return Err(GlobalError::Type);
        }
        self.cell.set(value.bits());
        Ok(())
    }
}

/// Why a [`Table`] could not be made or changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableError {
    /// An initial size above the most entries the table may hold, or a
    /// maximum below the initial size.
    InvalidLimits,
    /// The allocation failed.
    Allocation,
    /// The value is not a reference of the table's element type.
    Type,
    /// The index is not inside the table.
    OutOfBounds,
    /// The table cannot grow that far: past its maximum, past the most
    /// entries it may hold, or the allocation failed.
    Full,
}

impl fmt::Display for TableError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TableError::InvalidLimits => f.write_str("invalid table limits"),
            TableError::Allocation => f.write_str("table allocation failed"),
            TableError::Type => f.write_str("the value is not of the table's element type"),
            TableError::OutOfBounds => f.write_str("the index is outside the table"),
            TableError::Full => f.write_str("the table cannot grow that far"),
        }
    }
}

impl std::error::Error for TableError {}

#[derive(Debug)]
pub(super) struct TableData {
    pub(super) version: u64,
    #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
    watched: std::collections::BTreeMap<usize, u64>,
    pub entries: Vec<u64>,
    /// The most entries this table itself allows, if it declares a maximum.
    pub maximum: Option<u32>,
    /// The most entries the table may ever hold, whatever it declares: what
    /// the host reserved room for.
    pub limit: usize,
}

impl TableData {
    // Version the storage, not individual wrappers. A saturated version
    // permanently disables caching instead of reviving an old stamp.
    pub(super) fn changed(&mut self, _start: usize, count: usize) {
        if count != 0 {
            self.version = self.version.saturating_add(1);
            #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
            for (_, version) in self.watched.range_mut(_start.._start.saturating_add(count)) {
                *version = self.version;
            }
        }
    }
    /// The most entries `table.grow` can reach: the declared maximum, the
    /// `2^31 - 1` that a table operand allows and the limit.
    fn ceiling(&self) -> usize {
        self.maximum
            .map_or(i32::MAX as usize, |maximum| maximum as usize)
            .min(i32::MAX as usize)
            .min(self.limit)
    }

    /// Grows by `delta` entries of `fill`. Returns the old size, or `None`
    /// (and changes nothing) if that passes the ceiling or the allocation
    /// fails.
    pub(super) fn grow(&mut self, delta: u32, fill: u64) -> Option<u32> {
        let old = self.entries.len();
        let new = old.checked_add(delta as usize)?;
        if delta > i32::MAX as u32 || new > self.ceiling() {
            return None;
        }
        self.entries.try_reserve_exact(new - old).ok()?;
        self.entries.resize(new, fill);
        // A grow may replace the backing vector. Revalidate all live slots.
        if old != new {
            self.changed(0, new);
        }
        u32::try_from(old).ok()
    }
}

/// A table of references.
///
/// Only `externref` tables can be shared between instances and a host: a
/// `funcref` slot of an instance's own table is an index into the function
/// index space of that instance and means nothing to another. The index space
/// of an instance reaches past its own functions to the functions of other
/// instances its host gave it ([`Instance::add_function`](super::Instance::add_function)),
/// which its tables can hold and `call_indirect` can call. An entry the
/// host reads or writes is an [`Value::ExternRef`] whose handle the host made
/// up.
///
/// A table the host makes ([`Table::new`]) holds the host's handles in either
/// kind: for a `funcref` table too, [`Value::FuncRef`] carries a number the
/// host chose, and no instance can import it (an instance's own `funcref`
/// slots are function indices, which such a number would not be), so a
/// `funcref` table made here is the host's store.
#[derive(Clone, Debug)]
pub struct Table {
    element: RefType,
    nullable: bool,
    contract: Option<super::Signature>,
    /// Whether the host made the table, so that its entries are the host's
    /// handles whatever the element type.
    host: bool,
    cell: Rc<RefCell<TableData>>,
    /// Whether the table's indices are 64-bit.
    pub(crate) is_64: bool,
    /// The JS declaration may be wider than the executor's storage limit.
    pub(crate) reflected_maximum: Option<u64>,
    /// The declared element type, with type identities, where the slot type
    /// does not say it all.
    exact: Option<crate::wasm_module::ValType>,
}

/// `ty` where a slot type and nullability do not already say it.
fn exact_element(ty: crate::wasm_module::ValType) -> Option<crate::wasm_module::ValType> {
    use crate::wasm_module::ValType;
    match ty {
        ValType::FuncRef
        | ValType::ExternRef
        | ValType::NonNullExternRef
        | ValType::NonNullAbstractFuncRef
        | ValType::NullableFuncRef(_)
        | ValType::NonNullFuncRef(_) => None,
        other => Some(other),
    }
}

impl Table {
    /// A table of `initial` entries, all `init`, that can grow to `maximum`
    /// entries (if declared) and never past `limit` entries. `init` must be
    /// a reference of the element type, and the entries stay the host's own
    /// handles (see [`Table`]).
    pub fn new(
        element: RefType,
        initial: u32,
        maximum: Option<u32>,
        limit: u32,
        init: Value,
    ) -> Result<Table, TableError> {
        if init.ty() != ValueType::Ref(element) {
            return Err(TableError::Type);
        }
        Table::with_fill(element, initial, maximum, limit, init.bits(), true)
    }

    /// Validate the fill once, before making the table visible.
    pub(super) fn declared(
        ty: &crate::wasm_module::TableType,
        contract: Option<super::Signature>,
        limit: u32,
        fill: u64,
    ) -> Result<Self, TableError> {
        let nullable = ty.element_type.is_nullable();
        if !nullable && fill == NULL_REF {
            return Err(TableError::Type);
        }
        let mut table = Table::with_fill(
            ty.element,
            ty.limits.initial,
            ty.limits.maximum,
            limit,
            fill,
            false,
        )?;
        table.contract = contract;
        table.nullable = nullable;
        table.exact = None;
        table.is_64 = ty.limits.is_64;
        Ok(table)
    }

    pub(crate) fn set_exact(&mut self, ty: crate::wasm_module::ValType) {
        self.exact = exact_element(ty);
    }

    pub(crate) fn exact(&self) -> Option<crate::wasm_module::ValType> {
        self.exact
    }

    pub(crate) fn nullable(&self) -> bool {
        self.nullable
    }

    pub(crate) fn contract(&self) -> Option<&super::Signature> {
        self.contract.as_ref()
    }

    // Tables are mutable. Both element types must agree, including nullability.
    pub(crate) fn matches_element(
        &self,
        ty: crate::wasm_module::ValType,
        types: &super::Signatures,
    ) -> bool {
        use crate::wasm_module::ValType;
        if ty.is_nullable() != self.nullable {
            return false;
        }
        match (&self.contract, ty) {
            (Some(actual), ValType::NullableFuncRef(i) | ValType::NonNullFuncRef(i)) => types
                .get(i)
                .is_some_and(|expected| expected.matches(actual)),
            (None, ty) => {
                let expected = crate::wasm_module::types::rename(ty, |i| types.id(i));
                ty.coarse() == Some(ValueType::Ref(self.element))
                    && !matches!(ty, ValType::NullableFuncRef(_) | ValType::NonNullFuncRef(_))
                    && exact_element(expected) == self.exact
            }
            _ => false,
        }
    }

    fn with_fill(
        element: RefType,
        initial: u32,
        maximum: Option<u32>,
        limit: u32,
        fill: u64,
        host: bool,
    ) -> Result<Table, TableError> {
        if initial > limit || maximum.is_some_and(|maximum| maximum < initial) {
            return Err(TableError::InvalidLimits);
        }
        let mut entries = Vec::new();
        entries
            .try_reserve_exact(initial as usize)
            .map_err(|_| TableError::Allocation)?;
        entries.resize(initial as usize, fill);
        Ok(Table {
            nullable: true,
            contract: None,
            element,
            host,
            is_64: false,
            reflected_maximum: None,
            exact: None,
            cell: Rc::new(RefCell::new(TableData {
                version: 0,
                #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
                watched: Default::default(),
                entries,
                maximum,
                limit: limit as usize,
            })),
        })
    }

    pub(super) fn lock(&self) -> Result<RefMut<'_, TableData>, Trap> {
        self.cell.try_borrow_mut().map_err(|_| Trap::Inconsistent)
    }

    // The index is meaningful only in this instance's own function
    // space. VM-backed tables and unsupported versions always dispatch.
    #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
    pub(crate) fn observe_call(&self, index: u32) -> Option<(u64, Option<usize>)> {
        if self.host || self.element != RefType::FuncRef {
            return None;
        }
        let mut data = self.lock().ok()?;
        if data.version == u64::MAX {
            return None;
        }
        let target = data
            .entries
            .get(index as usize)
            .and_then(|bits| bits.checked_sub(1))
            .and_then(|v| usize::try_from(v).ok());
        // Track only observed live indices. Bound memory even for a hostile
        // stream of distinct selectors. Saturated tables continue on the slow path.
        let key = index as usize;
        if key >= data.entries.len() {
            return None;
        }
        let version = data.version;
        if data.watched.len() >= 128 && !data.watched.contains_key(&key) {
            return None;
        }
        let stamp = *data.watched.entry(key).or_insert(version);
        Some((stamp, target))
    }

    /// The type of the entries.
    pub fn element(&self) -> RefType {
        self.element
    }

    /// Whether both handles are the same table.
    pub fn same(&self, other: &Table) -> bool {
        Rc::ptr_eq(&self.cell, &other.cell)
    }

    /// The current number of entries.
    pub fn len(&self) -> u32 {
        self.cell.try_borrow().map_or(0, |data| {
            u32::try_from(data.entries.len()).unwrap_or(u32::MAX)
        })
    }

    /// Whether the table has no entries.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The most entries the table itself allows, if it declares a maximum.
    pub fn maximum(&self) -> Option<u32> {
        self.cell.try_borrow().ok().and_then(|data| data.maximum)
    }

    /// The most entries the table may ever hold, whatever it declares.
    pub fn limit(&self) -> u32 {
        self.cell
            .try_borrow()
            .map_or(0, |data| u32::try_from(data.limit).unwrap_or(u32::MAX))
    }

    /// The entry at `index`, or `None` if it is outside the table.
    pub fn get(&self, index: u32) -> Option<Value> {
        let data = self.cell.try_borrow().ok()?;
        let bits = *data.entries.get(index as usize)?;
        Value::from_bits(ValueType::Ref(self.element), bits)
    }

    /// Changes the entry at `index` to `value`, a reference of the element
    /// type.
    pub fn set(&self, index: u32, value: Value) -> Result<(), TableError> {
        if value.ty() != ValueType::Ref(self.element) {
            return Err(TableError::Type);
        }
        let mut data = self
            .cell
            .try_borrow_mut()
            .map_err(|_| TableError::OutOfBounds)?;
        let entry = data
            .entries
            .get_mut(index as usize)
            .ok_or(TableError::OutOfBounds)?;
        *entry = value.bits();
        data.changed(index as usize, 1);
        Ok(())
    }

    /// Grows by `delta` entries of `fill`, returning the old size. A table
    /// cannot grow past its maximum, past [`Table::limit`] or past the
    /// `2^31 - 1` entries a table operand can address.
    pub fn grow(&self, delta: u32, fill: Value) -> Result<u32, TableError> {
        if fill.ty() != ValueType::Ref(self.element) {
            return Err(TableError::Type);
        }
        self.cell
            .try_borrow_mut()
            .map_err(|_| TableError::Full)?
            .grow(delta, fill.bits())
            .ok_or(TableError::Full)
    }

    /// Calls `visit` with the handle of every non-null entry that is one of
    /// the host's: all of an `externref` table, and of a table the host made.
    /// A host that keeps the values behind its handles uses this to find the
    /// ones still in use. Does nothing for the `funcref` table of an
    /// instance, whose entries are function indices, or when the table is
    /// being changed.
    pub fn visit_handles(&self, visit: &mut dyn FnMut(u32)) {
        if self.element != RefType::ExternRef && !self.host {
            return;
        }
        let Ok(data) = self.cell.try_borrow() else {
            return;
        };
        for &bits in &data.entries {
            if bits != NULL_REF
                && let Ok(handle) = u32::try_from(bits - 1)
            {
                visit(handle);
            }
        }
    }
}
