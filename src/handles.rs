// SPDX-License-Identifier: BSD-3-Clause
//! A Rust-owned, single-thread VM session with scoped root handles.
//!
//! [`Vm`] owns a [`Heap`] and offers the rooting vocabulary JavaScriptCore
//! gives an embedder, as safe Rust guards. It is a compact building block, not
//! a JSC replacement and not a C API: it never creates pointers and has no FFI.
//! The code is new and only follows concepts, so only the repository
//! BSD-3-Clause license applies. Concepts and where they live in the pinned
//! WebKit revision (6468bf53e0a3a1fb364fc0bd894b35dbc50af01b), under
//! `Source/JavaScriptCore/`:
//!
//! * `API/JSValueRef.cpp` (`JSValueProtect`, `JSValueUnprotect`),
//!   `runtime/Protect.h` (`gcProtect`) and `heap/Heap.cpp` (`Heap::protect`,
//!   `Heap::unprotect`): a counted set of cells. Protecting a non-cell does
//!   nothing, protecting twice needs two unprotects, and unprotecting something
//!   that is not protected reports `false` instead of underflowing.
//!   [`Vm::protect`] and [`Vm::unprotect`] keep those rules.
//! * `heap/Strong.h`, `heap/StrongSet.h`, `heap/StrongInlines.h`: each [`Strong`]
//!   owns an independent slot that can hold a cell or a scalar (only cells root
//!   anything), may be empty, and copying allocates a new slot.
//!   `Heap::protectedObjectCount` counts distinct protected cells plus every
//!   strong slot whose cell is not already protected; [`Stats`] reproduces it.
//! * `heap/Weak.h`, `heap/WeakImpl.h`: [`Weak`] holds a cell only, reads as
//!   absent once a collection finds the cell dead, and [`Weak::was`] still
//!   remembers what it pointed at.
//! * `runtime/VM.h`, `runtime/ThrowScope.h`: a pending exception is a root and
//!   callers return early while one is pending. [`Vm::call`] does that, and a
//!   [`Thrown`] token proves an exception was set.
//!
//! # Model
//!
//! * [`Value`] is either a scalar [`ValueBits`] (never a cell-shaped word) or a
//!   [`Handle`] into this VM's heap.
//! * Nothing is rooted unless a guard or protect count says so. Allocation never
//!   collects; [`Vm::collect`] is explicit, and an unrooted [`Value`] then fails
//!   with [`VmError::Stale`] instead of dangling.
//! * Guards borrow the [`Vm`], so none can outlive it, and release when dropped.
//!   If a release happens while the VM is busy (inside [`Vm::read`]), it is
//!   queued and applied by the next VM operation.
//! * Operations that need the heap while it is already in use return
//!   [`VmError::Busy`]; there are no panics for re-entrancy.
//! * The session is `!Send` and `!Sync`; there is no JS lock to model.
//! * Not modelled: weak finalizers and owners, `MarkedArgumentBuffer`, the
//!   global object, microtasks, and any exception type beyond a [`Value`].

use crate::heap::{
    Collection, Config, Handle, Heap, HeapError, RootId, Telemetry, Trace, Tracer, WeakId,
};
use crate::values::{Kind, ValueBits};
use core::fmt;
use core::marker::PhantomData;
use core::num::NonZeroUsize;
use std::cell::{Cell, RefCell, RefMut};
use std::collections::HashMap;
use std::rc::Rc;

/// Why a VM operation was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VmError {
    /// The value, guard or handle belongs to a different VM.
    WrongVm,
    /// The cell was collected, so the handle no longer names anything.
    Stale,
    /// A cell was required (for example by [`Weak`]) and a scalar was given.
    NotACell,
    /// The word is not a scalar JS value (empty, deleted, cell-shaped or malformed).
    NotAScalar,
    /// An exception is already pending.
    ExceptionPending,
    /// The VM is in use further up the stack, for example inside [`Vm::read`].
    Busy,
    /// The heap ran out of slot indices.
    Exhausted,
    /// A suspended [`ResumeLease`] was resumed out of LIFO nesting order.
    OutOfOrder,
}

impl fmt::Display for VmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::WrongVm => "value belongs to a different VM",
            Self::Stale => "cell was collected",
            Self::NotACell => "a cell is required",
            Self::NotAScalar => "word is not a scalar JS value",
            Self::ExceptionPending => "an exception is already pending",
            Self::Busy => "the VM is in use by a caller further up the stack",
            Self::Exhausted => "the heap has no free slot indices",
            Self::OutOfOrder => "resume lease must complete in LIFO nesting order",
        })
    }
}

impl core::error::Error for VmError {}

impl From<HeapError> for VmError {
    fn from(error: HeapError) -> Self {
        match error {
            HeapError::WrongHeap => Self::WrongVm,
            HeapError::Exhausted => Self::Exhausted,
            HeapError::StaleHandle | HeapError::StaleRoot | HeapError::StaleWeak => Self::Stale,
        }
    }
}

/// A JS value: a scalar immediate or a cell in some VM's heap.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Value {
    /// `undefined`, `null`, a boolean, an int32 or a double.
    Scalar(ValueBits),
    /// A heap cell. Only meaningful for the [`Vm`] that allocated it.
    Cell(Handle),
}

impl Value {
    /// `undefined`.
    pub const UNDEFINED: Self = Self::Scalar(ValueBits::UNDEFINED);
    /// `null`.
    pub const NULL: Self = Self::Scalar(ValueBits::NULL);
    /// `true`.
    pub const TRUE: Self = Self::Scalar(ValueBits::TRUE);
    /// `false`.
    pub const FALSE: Self = Self::Scalar(ValueBits::FALSE);

    /// An int32.
    #[must_use]
    pub const fn int32(value: i32) -> Self {
        Self::Scalar(ValueBits::from_i32(value))
    }

    /// A number, as an int32 when exact and otherwise a double. NaNs are purified.
    #[must_use]
    pub const fn number(value: f64) -> Self {
        Self::Scalar(ValueBits::from_number_purified(value))
    }

    /// Wraps a scalar word, refusing the empty and deleted sentinels, cell-shaped
    /// words, native callees and malformed patterns.
    pub const fn from_bits(bits: ValueBits) -> Result<Self, VmError> {
        match bits.kind() {
            Kind::Null
            | Kind::Undefined
            | Kind::False
            | Kind::True
            | Kind::Int32
            | Kind::Double
                if bits.is_well_formed() =>
            {
                Ok(Self::Scalar(bits))
            }
            _ => Err(VmError::NotAScalar),
        }
    }

    /// Whether this is a heap reference.
    #[must_use]
    pub const fn is_cell(self) -> bool {
        matches!(self, Self::Cell(_))
    }

    /// The cell handle, if any.
    #[must_use]
    pub const fn handle(self) -> Option<Handle> {
        match self {
            Self::Cell(handle) => Some(handle),
            Self::Scalar(_) => None,
        }
    }

    /// The scalar word, if any.
    #[must_use]
    pub const fn bits(self) -> Option<ValueBits> {
        match self {
            Self::Scalar(bits) => Some(bits),
            Self::Cell(_) => None,
        }
    }

    /// Reports this value as a strong edge from [`Trace::trace`]. Scalars have no edge.
    pub fn trace<T>(self, tracer: &mut Tracer<'_, T>) {
        if let Self::Cell(handle) = self {
            tracer.visit(handle);
        }
    }
}

/// Proof that an exception was set on the VM. Return it with `Err` to unwind.
#[derive(Debug, PartialEq, Eq)]
#[must_use = "a thrown token must be propagated or passed to Vm::catch"]
pub struct Thrown(());

/// An owned, generation-checked strong root token issued by [`Vm::acquire_lease`].
///
/// Unlike [`Strong`] and [`Scope`], a lease does not borrow `&Vm`, so a
/// worker-local embedding table can root protected handles, pending arguments,
/// receivers, exceptions and return values without making every issued token an
/// immortal root. Releasing a lease invalidates its generation immediately; a
/// second release or lookup with a stale or foreign lease returns [`VmError`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RootLease(RootId);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LeaseSlot {
    Scalar(ValueBits),
    Cell(RootLease),
}

/// An owned, LIFO-checked frame root lease issued by [`Vm::begin_resume`].
///
/// Gives embedders (such as live typed-view hosts) and compiled tiers (such as
/// safepoint / OSR exits) an atomic root-and-resume contract that does not
/// borrow `&Vm`:
/// - All cell values in the frame are rooted atomically; scalars are preserved
///   verbatim without consuming heap root slots.
/// - [`Vm::complete_resume`] enforces LIFO nesting order, roots a returned cell
///   before releasing the frame's input leases (preventing any GC window), and
///   releases all input leases cleanly when unwinding a [`Thrown`] exception.
/// - [`Vm::abort_resume`] releases all held leases on cancellation or fatal
///   error without leaking roots.
#[derive(Debug, PartialEq, Eq)]
#[must_use = "a resume lease must be passed to Vm::complete_resume or Vm::abort_resume"]
pub struct ResumeLease {
    vm_id: u32,
    id: u64,
    site: u64,
    entry_depth: usize,
    had_exception: bool,
    consumed: bool,
    slots: Vec<LeaseSlot>,
}

impl ResumeLease {
    /// Monotonic identifier within the issuing VM.
    #[must_use]
    pub const fn id(&self) -> u64 {
        self.id
    }

    /// Caller-supplied safepoint, bytecode offset, or host call site tag.
    #[must_use]
    pub const fn site(&self) -> u64 {
        self.site
    }

    /// [`Vm::depth`] observed when this resume lease was opened.
    #[must_use]
    pub const fn entry_depth(&self) -> usize {
        self.entry_depth
    }

    /// Whether an exception was already pending when this lease was opened.
    #[must_use]
    pub const fn had_exception(&self) -> bool {
        self.had_exception
    }

    /// Whether this lease has already been completed or aborted.
    #[must_use]
    pub const fn is_consumed(&self) -> bool {
        self.consumed
    }

    /// Total number of slots (cells plus scalars) captured in this frame.
    #[must_use]
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    /// Whether no slots were captured in this frame.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// Number of heap cells rooted by this frame lease.
    #[must_use]
    pub fn cell_count(&self) -> usize {
        self.slots
            .iter()
            .filter(|slot| matches!(slot, LeaseSlot::Cell(_)))
            .count()
    }
}

/// Counters for the VM's reference bookkeeping.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Nested [`Vm::call`] depth.
    pub depth: usize,
    /// Live [`Scope`]s.
    pub scopes: usize,
    /// Live strong slots, including empty ones.
    pub strong_slots: usize,
    /// Strong slots holding a cell.
    pub strong_cells: usize,
    /// Strong slots holding a scalar. These root nothing.
    pub strong_scalars: usize,
    /// Cells rooted by live scopes.
    pub scoped_cells: usize,
    /// Scalars held by live scopes. These root nothing.
    pub scoped_scalars: usize,
    /// Distinct cells with a protect count.
    pub protected_cells: usize,
    /// Sum of protect counts.
    pub protected_refs: usize,
    /// `Heap::protectedObjectCount`: protected cells plus strong slots whose cell is not protected.
    pub protected_object_count: usize,
    /// Registered weak handles, live or dead.
    pub weaks: usize,
    /// Active owned [`RootLease`] tokens (including slots held by [`ResumeLease`]s).
    pub leased_cells: usize,
    /// Active suspended [`ResumeLease`] frames.
    pub active_resumes: usize,
    /// Whether an exception is pending.
    pub exception_pending: bool,
    /// Live cells in the heap.
    pub heap_cells: usize,
    /// Roots registered with the heap by all of the above.
    pub heap_roots: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Owner {
    Strong,
    Scoped,
}

#[derive(Clone, Copy)]
struct Reg {
    value: Option<Value>,
    root: Option<RootId>,
}

enum Deferred {
    Reg(Owner, Reg),
    ScopeEnd,
    Weak(WeakId),
}

struct Protected {
    generation: u32,
    count: NonZeroUsize,
    root: RootId,
}

struct State<T: Trace> {
    heap: Heap<T>,
    protected: Vec<Option<Protected>>,
    protected_cells: usize,
    protected_refs: usize,
    strong_by_cell: HashMap<Handle, usize>,
    strong_slots: usize,
    strong_scalars: usize,
    scopes: usize,
    scoped_cells: usize,
    scoped_scalars: usize,
    leased_cells: usize,
    next_resume_id: u64,
    active_resumes: Vec<u64>,
    exception: Option<Reg>,
}

impl<T: Trace> State<T> {
    fn acquire(&mut self, kind: Owner, value: Option<Value>) -> Result<Reg, VmError> {
        let root = match value {
            Some(Value::Cell(handle)) => {
                let root = self.heap.add_root(handle)?;
                match kind {
                    Owner::Strong => *self.strong_by_cell.entry(handle).or_default() += 1,
                    Owner::Scoped => self.scoped_cells += 1,
                }
                Some(root)
            }
            Some(Value::Scalar(_)) => {
                match kind {
                    Owner::Strong => self.strong_scalars += 1,
                    Owner::Scoped => self.scoped_scalars += 1,
                }
                None
            }
            None => None,
        };
        if kind == Owner::Strong {
            self.strong_slots += 1;
        }
        Ok(reg(value, root))
    }

    fn release(&mut self, kind: Owner, reg: Reg) {
        if let Some(root) = reg.root {
            // A root this VM issued can only be missing if the heap was corrupted.
            let released = self.heap.remove_root(root);
            debug_assert!(released.is_ok());
        }
        match (kind, reg.value) {
            (Owner::Strong, Some(Value::Cell(handle))) => {
                if let Some(count) = self.strong_by_cell.get_mut(&handle) {
                    *count -= 1;
                    if *count == 0 {
                        self.strong_by_cell.remove(&handle);
                    }
                }
            }
            (Owner::Strong, Some(Value::Scalar(_))) => self.strong_scalars -= 1,
            (Owner::Scoped, Some(Value::Cell(_))) => self.scoped_cells -= 1,
            (Owner::Scoped, Some(Value::Scalar(_))) => self.scoped_scalars -= 1,
            (_, None) => {}
        }
        if kind == Owner::Strong {
            self.strong_slots -= 1;
        }
    }

    fn apply(&mut self, deferred: Deferred) {
        match deferred {
            Deferred::Reg(kind, reg) => self.release(kind, reg),
            Deferred::ScopeEnd => self.scopes -= 1,
            Deferred::Weak(weak) => {
                let released = self.heap.release_weak(weak);
                debug_assert!(released.is_ok());
            }
        }
    }

    fn check(&self, value: Value) -> Result<(), VmError> {
        match value {
            Value::Scalar(_) => Ok(()),
            Value::Cell(handle) => self.heap.get(handle).map(|_| ()).map_err(VmError::from),
        }
    }

    fn protected_entry(&self, handle: Handle) -> Option<&Protected> {
        self.protected
            .get(handle.index() as usize)
            .and_then(Option::as_ref)
            .filter(|entry| entry.generation == handle.generation())
    }

    // Amortize sparse high-index table reclamation at GC boundaries instead of
    // trimming on every `unprotect`, avoiding O(gap) resize thrashing during
    // repeated protect/unprotect churn on a high-index cell.
    fn compact_protected(&mut self) {
        while self.protected.last().is_some_and(Option::is_none) {
            self.protected.pop();
        }
        if self.protected.is_empty() {
            self.protected.shrink_to_fit();
        } else if self.protected.capacity() > 1024
            && self.protected.len().saturating_mul(4) < self.protected.capacity()
        {
            let target = self.protected.len().saturating_mul(2);
            self.protected.shrink_to(target);
        }
    }
}

const fn reg(value: Option<Value>, root: Option<RootId>) -> Reg {
    Reg { value, root }
}

/// A single-thread VM session owning a heap of `T` cells.
pub struct Vm<T: Trace> {
    state: RefCell<State<T>>,
    deferred: RefCell<Vec<Deferred>>,
    has_deferred: Cell<bool>,
    depth: Cell<usize>,
    _single_thread: PhantomData<Rc<()>>,
}

impl<T: Trace> Default for Vm<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Trace> Vm<T> {
    /// A VM with an empty heap and the default allocation budget.
    #[must_use]
    pub fn new() -> Self {
        Self::with_config(Config::default())
    }

    /// A VM whose heap uses the given allocation budget.
    #[must_use]
    pub fn with_config(config: Config) -> Self {
        Self {
            state: RefCell::new(State {
                heap: Heap::with_config(config),
                protected: Vec::new(),
                protected_cells: 0,
                protected_refs: 0,
                strong_by_cell: HashMap::new(),
                strong_slots: 0,
                strong_scalars: 0,
                scopes: 0,
                scoped_cells: 0,
                scoped_scalars: 0,
                leased_cells: 0,
                next_resume_id: 1,
                active_resumes: Vec::new(),
                exception: None,
            }),
            deferred: RefCell::new(Vec::new()),
            has_deferred: Cell::new(false),
            depth: Cell::new(0),
            _single_thread: PhantomData,
        }
    }

    // Borrows the state, first applying releases that were queued while it was busy.
    #[inline]
    fn st(&self) -> Result<RefMut<'_, State<T>>, VmError> {
        let mut state = self.state.try_borrow_mut().map_err(|_| VmError::Busy)?;
        if self.has_deferred.get() {
            self.has_deferred.set(false);
            let queued = core::mem::take(&mut *self.deferred.borrow_mut());
            for item in queued {
                state.apply(item);
            }
        }
        Ok(state)
    }

    fn release(&self, deferred: Deferred) {
        match self.state.try_borrow_mut() {
            Ok(mut state) => {
                if self.has_deferred.get() {
                    self.has_deferred.set(false);
                    let queued = core::mem::take(&mut *self.deferred.borrow_mut());
                    for item in queued {
                        state.apply(item);
                    }
                }
                state.apply(deferred);
            }
            Err(_) => {
                self.deferred.borrow_mut().push(deferred);
                self.has_deferred.set(true);
            }
        }
    }

    /// Allocates a cell. The result is unrooted: root it with a guard or
    /// [`Vm::protect`] before the next [`Vm::collect`].
    pub fn alloc(&self, payload: T) -> Result<Value, VmError> {
        Ok(Value::Cell(self.st()?.heap.alloc(payload)?))
    }

    /// Allocates a cell and immediately protects it (`protect_count == 1`) in a
    /// single VM borrow.
    pub(crate) fn alloc_protected(&self, payload: T) -> Result<Value, VmError> {
        let mut state = self.st()?;
        let handle = state.heap.alloc(payload)?;
        let root = state.heap.add_root(handle)?;
        let index = handle.index() as usize;
        if index >= state.protected.len() {
            state.protected.resize_with(index + 1, || None);
        }
        state.protected[index] = Some(Protected {
            generation: handle.generation(),
            count: NonZeroUsize::MIN,
            root,
        });
        state.protected_cells += 1;
        state.protected_refs += 1;
        Ok(Value::Cell(handle))
    }

    /// Runs `f` on a live cell's payload. The VM is busy while `f` runs, so VM
    /// calls inside it return [`VmError::Busy`].
    pub fn read<R>(&self, cell: Value, f: impl FnOnce(&T) -> R) -> Result<R, VmError> {
        let state = self.st()?;
        let handle = cell.handle().ok_or(VmError::NotACell)?;
        Ok(f(state.heap.get(handle)?))
    }

    /// Like [`Vm::read`] with mutable access.
    pub fn write<R>(&self, cell: Value, f: impl FnOnce(&mut T) -> R) -> Result<R, VmError> {
        let mut state = self.st()?;
        let handle = cell.handle().ok_or(VmError::NotACell)?;
        Ok(state.heap.write(handle, f)?)
    }

    /// Whether `value` is a scalar or a live cell of this VM.
    pub fn is_live(&self, value: Value) -> Result<bool, VmError> {
        match self.st()?.check(value) {
            Ok(()) => Ok(true),
            Err(VmError::Stale) => Ok(false),
            Err(other) => Err(other),
        }
    }

    /// `JSValueProtect`: adds one to a cell's protect count. Scalars are ignored.
    pub fn protect(&self, value: Value) -> Result<(), VmError> {
        let mut state = self.st()?;
        state.check(value)?;
        let Value::Cell(handle) = value else {
            return Ok(());
        };
        let index = handle.index() as usize;
        if let Some(Some(entry)) = state.protected.get_mut(index)
            && entry.generation == handle.generation()
        {
            entry.count = entry.count.checked_add(1).ok_or(VmError::Exhausted)?;
            state.protected_refs += 1;
            return Ok(());
        }
        let root = state.heap.add_root(handle)?;
        if index >= state.protected.len() {
            state.protected.resize_with(index + 1, || None);
        }
        state.protected[index] = Some(Protected {
            generation: handle.generation(),
            count: NonZeroUsize::MIN,
            root,
        });
        state.protected_cells += 1;
        state.protected_refs += 1;
        Ok(())
    }

    /// `JSValueUnprotect`: subtracts one from the protect count. Returns `true`
    /// only when the count reached zero and the cell stopped being protected.
    /// Scalars and cells that are not protected return `false`; the count never
    /// goes negative.
    pub fn unprotect(&self, value: Value) -> Result<bool, VmError> {
        let mut state = self.st()?;
        state.check(value)?;
        let Value::Cell(handle) = value else {
            return Ok(false);
        };
        let index = handle.index() as usize;
        let Some(slot) = state.protected.get_mut(index) else {
            return Ok(false);
        };
        let Some(entry) = slot
            .as_mut()
            .filter(|e| e.generation == handle.generation())
        else {
            return Ok(false);
        };
        if let Some(next) = NonZeroUsize::new(entry.count.get() - 1) {
            entry.count = next;
            state.protected_refs -= 1;
            return Ok(false);
        }
        let root = entry.root;
        *slot = None;
        state.protected_cells -= 1;
        state.protected_refs -= 1;
        state.heap.remove_root(root)?;
        Ok(true)
    }

    /// The protect count of `value`, zero for scalars.
    pub fn protect_count(&self, value: Value) -> Result<usize, VmError> {
        let state = self.st()?;
        state.check(value)?;
        let count = value
            .handle()
            .and_then(|handle| state.protected_entry(handle))
            .map_or(0, |entry| entry.count.get());
        Ok(count)
    }

    /// Records an old-to-young write barrier on `owner` so a subsequent Eden
    /// collection rescans `owner` for newly stored young edges.
    pub fn write_barrier(&self, owner: Value) -> Result<(), VmError> {
        let handle = owner.handle().ok_or(VmError::NotACell)?;
        self.st()?.heap.write_barrier(handle).map_err(VmError::from)
    }

    /// Acquires an owned, generation-checked [`RootLease`] for a live cell.
    /// Each call produces an independent lease that must be released with
    /// [`Vm::release_lease`]. Scalars are refused with [`VmError::NotACell`].
    pub fn acquire_lease(&self, value: Value) -> Result<RootLease, VmError> {
        let handle = value.handle().ok_or(VmError::NotACell)?;
        let mut state = self.st()?;
        let root = state.heap.add_root(handle)?;
        state.leased_cells += 1;
        Ok(RootLease(root))
    }

    /// Atomically acquires leases for every cell in `values`, returning `None`
    /// in scalar positions. If any cell is stale or belongs to another VM, no
    /// roots are retained.
    pub fn acquire_leases(&self, values: &[Value]) -> Result<Vec<Option<RootLease>>, VmError> {
        let mut state = self.st()?;
        for &value in values {
            state.check(value)?;
        }
        let mut acquired = Vec::with_capacity(values.len());
        for &value in values {
            match value {
                Value::Scalar(_) => acquired.push(None),
                Value::Cell(handle) => match state.heap.add_root(handle) {
                    Ok(root) => {
                        state.leased_cells += 1;
                        acquired.push(Some(RootLease(root)));
                    }
                    Err(error) => {
                        for lease in acquired.into_iter().flatten() {
                            let released = state.heap.remove_root(lease.0);
                            debug_assert!(released.is_ok());
                            state.leased_cells -= 1;
                        }
                        return Err(error.into());
                    }
                },
            }
        }
        Ok(acquired)
    }

    /// Atomically validates and releases every lease in `leases`, returning
    /// how many cell leases were released. If any lease is stale or belongs to
    /// another VM, no leases are released.
    pub fn release_leases(&self, leases: &[Option<RootLease>]) -> Result<usize, VmError> {
        let mut state = self.st()?;
        let mut seen = std::collections::HashSet::new();
        for lease in leases.iter().flatten() {
            state.heap.root_target(lease.0)?;
            if !seen.insert(*lease) {
                return Err(VmError::Stale);
            }
        }
        let mut released = 0;
        for lease in leases.iter().flatten() {
            state.heap.remove_root(lease.0)?;
            state.leased_cells -= 1;
            released += 1;
        }
        Ok(released)
    }

    /// Opens an owned, LIFO-checked [`ResumeLease`] rooting every cell in
    /// `values` atomically while preserving scalar positions.
    pub fn begin_resume(&self, site: u64, values: &[Value]) -> Result<ResumeLease, VmError> {
        let mut state = self.st()?;
        let next_id = state
            .next_resume_id
            .checked_add(1)
            .ok_or(VmError::Exhausted)?;
        for &value in values {
            state.check(value)?;
        }
        let mut slots = Vec::with_capacity(values.len());
        for &value in values {
            match value {
                Value::Scalar(bits) => slots.push(LeaseSlot::Scalar(bits)),
                Value::Cell(handle) => match state.heap.add_root(handle) {
                    Ok(root) => {
                        state.leased_cells += 1;
                        slots.push(LeaseSlot::Cell(RootLease(root)));
                    }
                    Err(error) => {
                        for slot in slots {
                            if let LeaseSlot::Cell(lease) = slot {
                                let released = state.heap.remove_root(lease.0);
                                debug_assert!(released.is_ok());
                                state.leased_cells -= 1;
                            }
                        }
                        return Err(error.into());
                    }
                },
            }
        }
        let id = state.next_resume_id;
        state.next_resume_id = next_id;
        state.active_resumes.push(id);
        Ok(ResumeLease {
            vm_id: state.heap.id(),
            id,
            site,
            entry_depth: self.depth.get(),
            had_exception: state.exception.is_some(),
            consumed: false,
            slots,
        })
    }

    /// Validates `lease` and returns the live values it protects in slot order.
    pub fn inspect_resume(&self, lease: &ResumeLease) -> Result<Vec<Value>, VmError> {
        let state = self.st()?;
        if lease.vm_id != state.heap.id() {
            return Err(VmError::WrongVm);
        }
        if lease.consumed || !state.active_resumes.contains(&lease.id) {
            return Err(VmError::Stale);
        }
        let mut values = Vec::with_capacity(lease.slots.len());
        for &slot in &lease.slots {
            match slot {
                LeaseSlot::Scalar(bits) => values.push(Value::Scalar(bits)),
                LeaseSlot::Cell(root) => values.push(Value::Cell(state.heap.root_target(root.0)?)),
            }
        }
        Ok(values)
    }

    /// Completes the innermost active [`ResumeLease`] in strict LIFO order.
    ///
    /// On `Ok(value)`, if `value` is a cell it is leased *before* the frame's
    /// input roots are released so no collection can fall between release and
    /// return, and the new [`RootLease`] is returned. On `Err(Thrown)`, all
    /// input roots are released while the pending exception stays rooted.
    ///
    /// If validation fails (for example [`VmError::OutOfOrder`], [`VmError::WrongVm`],
    /// or a stale return value), `lease` remains active and untouched.
    pub fn complete_resume(
        &self,
        lease: &mut ResumeLease,
        outcome: Result<Value, Thrown>,
    ) -> Result<Option<RootLease>, VmError> {
        let mut state = self.st()?;
        if lease.vm_id != state.heap.id() {
            return Err(VmError::WrongVm);
        }
        if lease.consumed {
            return Err(VmError::Stale);
        }
        match state.active_resumes.last().copied() {
            Some(top) if top == lease.id => {}
            Some(_) if state.active_resumes.contains(&lease.id) => return Err(VmError::OutOfOrder),
            _ => return Err(VmError::Stale),
        }
        for &slot in &lease.slots {
            if let LeaseSlot::Cell(root) = slot {
                state.heap.root_target(root.0)?;
            }
        }
        let return_lease = match outcome {
            Ok(value) => {
                state.check(value)?;
                match value {
                    Value::Scalar(_) => None,
                    Value::Cell(handle) => {
                        let root = state.heap.add_root(handle)?;
                        state.leased_cells += 1;
                        Some(RootLease(root))
                    }
                }
            }
            Err(Thrown(())) => None,
        };
        state.active_resumes.pop();
        for slot in lease.slots.drain(..) {
            if let LeaseSlot::Cell(root) = slot {
                state.heap.remove_root(root.0)?;
                state.leased_cells -= 1;
            }
        }
        lease.consumed = true;
        Ok(return_lease)
    }

    /// Aborts a suspended [`ResumeLease`] (including out-of-order teardown on
    /// cancellation or fatal error), releasing all its cell roots and returning
    /// the count released.
    pub fn abort_resume(&self, lease: &mut ResumeLease) -> Result<usize, VmError> {
        let mut state = self.st()?;
        if lease.vm_id != state.heap.id() {
            return Err(VmError::WrongVm);
        }
        if lease.consumed {
            return Err(VmError::Stale);
        }
        let Some(pos) = state.active_resumes.iter().rposition(|&id| id == lease.id) else {
            return Err(VmError::Stale);
        };
        for &slot in &lease.slots {
            if let LeaseSlot::Cell(root) = slot {
                state.heap.root_target(root.0)?;
            }
        }
        state.active_resumes.remove(pos);
        let mut released = 0;
        for slot in lease.slots.drain(..) {
            if let LeaseSlot::Cell(root) = slot {
                state.heap.remove_root(root.0)?;
                state.leased_cells -= 1;
                released += 1;
            }
        }
        lease.consumed = true;
        Ok(released)
    }

    /// Returns the cell protected by `lease`, or fails if `lease` is stale or
    /// belongs to another VM.
    pub fn lease_value(&self, lease: RootLease) -> Result<Value, VmError> {
        let state = self.st()?;
        Ok(Value::Cell(state.heap.root_target(lease.0)?))
    }

    /// Releases a [`RootLease`] once and returns the cell it protected.
    /// Releasing the same lease twice or releasing a foreign lease fails.
    pub fn release_lease(&self, lease: RootLease) -> Result<Value, VmError> {
        let mut state = self.st()?;
        let handle = state.heap.root_target(lease.0)?;
        state.heap.remove_root(lease.0)?;
        state.leased_cells -= 1;
        Ok(Value::Cell(handle))
    }

    /// Managed live counts and cumulative reclamation telemetry for this VM's heap.
    pub fn telemetry(&self) -> Result<Telemetry, VmError> {
        Ok(self.st()?.heap.telemetry())
    }

    /// Sets the pending exception, rooting it until it is cleared or caught.
    /// Fails if one is already pending or `value` is not usable here.
    pub fn throw(&self, value: Value) -> Result<Thrown, VmError> {
        let mut state = self.st()?;
        if state.exception.is_some() {
            return Err(VmError::ExceptionPending);
        }
        state.check(value)?;
        let root = match value {
            Value::Cell(handle) => Some(state.heap.add_root(handle)?),
            Value::Scalar(_) => None,
        };
        state.exception = Some(reg(Some(value), root));
        Ok(Thrown(()))
    }

    /// The pending exception, which stays rooted. It is not protected once cleared.
    pub fn exception(&self) -> Result<Option<Value>, VmError> {
        Ok(self.st()?.exception.and_then(|pending| pending.value))
    }

    /// Whether an exception is pending.
    pub fn has_exception(&self) -> Result<bool, VmError> {
        Ok(self.st()?.exception.is_some())
    }

    /// Drops the pending exception, if any, and unroots it.
    pub fn clear_exception(&self) -> Result<(), VmError> {
        let mut state = self.st()?;
        if let Some(pending) = state.exception.take()
            && let Some(root) = pending.root
        {
            state.heap.remove_root(root)?;
        }
        Ok(())
    }

    /// Consumes a [`Thrown`] token and moves the pending exception into a
    /// [`Strong`], so no collection can fall between catching and rooting. The
    /// result is empty if the exception was already cleared.
    pub fn catch(&self, thrown: Thrown) -> Result<Strong<'_, T>, VmError> {
        let Thrown(()) = thrown;
        let value = self.exception()?;
        let strong = Strong::new(self, value)?;
        self.clear_exception()?;
        Ok(strong)
    }

    /// A nested owned call. If an exception is already pending, `f` is not run
    /// and the call returns early with a token, the way JSC code returns after a
    /// pending exception. Otherwise [`Vm::depth`] is one higher while `f` runs.
    pub fn call<R>(&self, f: impl FnOnce(&Self) -> Result<R, Thrown>) -> Result<R, Thrown> {
        if self.has_exception().unwrap_or(false) {
            return Err(Thrown(()));
        }
        struct Depth<'a>(&'a Cell<usize>);
        impl Drop for Depth<'_> {
            fn drop(&mut self) {
                self.0.set(self.0.get() - 1);
            }
        }
        self.depth.set(self.depth.get() + 1);
        let _depth = Depth(&self.depth);
        f(self)
    }

    /// Current [`Vm::call`] nesting.
    #[must_use]
    pub fn depth(&self) -> usize {
        self.depth.get()
    }

    /// Runs a full collection. Allowed at any depth; everything not rooted by a
    /// guard, a protect count or the pending exception may be freed.
    pub fn collect(&self) -> Result<Collection, VmError> {
        self.collect_scope(crate::heap::CollectionScope::Full)
    }

    /// Collects cells in the requested generation using the same VM roots.
    pub fn collect_scope(
        &self,
        scope: crate::heap::CollectionScope,
    ) -> Result<Collection, VmError> {
        let mut state = self.st()?;
        let report = state.heap.collect_scope(scope);
        state.compact_protected();
        Ok(report)
    }

    pub(crate) fn eden_deaths(&self) -> Result<(Collection, Option<Vec<Handle>>), VmError> {
        let mut state = self.st()?;
        let report = state.heap.eden_deaths();
        state.compact_protected();
        Ok(report)
    }

    /// Live bytes from the most recent collection, or zero before the first.
    pub fn reported_heap_size(&self) -> Result<usize, VmError> {
        Ok(self.st()?.heap.reported_bytes())
    }

    /// Complete logical collection now, deferring destruction of dead
    /// payloads. No scope or guard is held open by the pending queue.
    pub fn begin_collection(
        &self,
        scope: crate::heap::CollectionScope,
    ) -> Result<Collection, VmError> {
        let mut state = self.st()?;
        let report = state.heap.begin_collection(scope);
        state.compact_protected();
        Ok(report)
    }

    /// Destroy at most limit payloads under the ordinary VM borrow.
    /// Reentrant operations fail with Busy, including during allocation assists.
    pub fn sweep_step(&self, limit: usize) -> Result<crate::heap::SweepReport, VmError> {
        Ok(self.st()?.heap.sweep_step(limit))
    }

    /// Return pending destruction and slot reuse counters.
    pub fn sweep_stats(&self) -> Result<crate::heap::SweepStats, VmError> {
        Ok(self.st()?.heap.sweep_stats())
    }

    /// Finish pending destruction without starting another trace.
    pub fn finish_sweep(&self) -> Result<crate::heap::SweepReport, VmError> {
        self.sweep_step(usize::MAX)
    }

    /// Collects only if the allocation budget is spent.
    pub fn collect_if_needed(&self) -> Result<Option<Collection>, VmError> {
        let mut state = self.st()?;
        let report = state.heap.collect_if_needed();
        if report.is_some() {
            state.compact_protected();
        }
        Ok(report)
    }

    /// A new rooting scope.
    pub fn scope(&self) -> Result<Scope<'_, T>, VmError> {
        self.st()?.scopes += 1;
        Ok(Scope {
            vm: self,
            regs: RefCell::new(Vec::new()),
        })
    }

    /// Reference counters. See [`Stats`].
    pub fn stats(&self) -> Result<Stats, VmError> {
        let state = self.st()?;
        let strong_unprotected: usize = state
            .strong_by_cell
            .iter()
            .filter(|(handle, _)| state.protected_entry(**handle).is_none())
            .map(|(_, &count)| count)
            .sum();
        Ok(Stats {
            depth: self.depth.get(),
            scopes: state.scopes,
            strong_slots: state.strong_slots,
            strong_cells: state.strong_by_cell.values().sum(),
            strong_scalars: state.strong_scalars,
            scoped_cells: state.scoped_cells,
            scoped_scalars: state.scoped_scalars,
            protected_cells: state.protected_cells,
            protected_refs: state.protected_refs,
            protected_object_count: state.protected_cells + strong_unprotected,
            weaks: state.heap.weak_count(),
            leased_cells: state.leased_cells,
            active_resumes: state.active_resumes.len(),
            exception_pending: state.exception.is_some(),
            heap_cells: state.heap.len(),
            heap_roots: state.heap.root_count(),
        })
    }

    /// Checks the heap invariants and that every heap root is accounted for by
    /// exactly one protect entry, strong slot, scope entry or pending exception.
    pub fn verify(&self) -> Result<(), &'static str> {
        let state = self.st().map_err(|_| "the VM is busy")?;
        state.heap.verify()?;
        let mut actual_protected_cells = 0usize;
        let mut actual_protected_refs = 0usize;
        for (index, slot) in state.protected.iter().enumerate() {
            if let Some(entry) = slot {
                let target = state
                    .heap
                    .root_target(entry.root)
                    .map_err(|_| "protected slot references a stale root")?;
                if target.index() as usize != index || target.generation() != entry.generation {
                    return Err("protected slot disagrees with root target");
                }
                actual_protected_cells += 1;
                actual_protected_refs += entry.count.get();
            }
        }
        if actual_protected_cells != state.protected_cells
            || actual_protected_refs != state.protected_refs
        {
            return Err("protected table counters disagree with protected slots");
        }
        let strong_cells: usize = state.strong_by_cell.values().sum();
        let pending = usize::from(state.exception.is_some_and(|e| e.root.is_some()));
        let expected = state.protected_cells
            + strong_cells
            + state.scoped_cells
            + state.leased_cells
            + pending;
        if expected != state.heap.root_count() {
            return Err("heap roots do not match the guards that own them");
        }
        Ok(())
    }
}

/// A strong slot, like `JSC::Strong<Unknown>`: keeps its cell alive until it is
/// cleared, reassigned or dropped. A scalar value is stored but roots nothing.
pub struct Strong<'vm, T: Trace> {
    vm: &'vm Vm<T>,
    slot: Option<Reg>,
}

impl<'vm, T: Trace> Strong<'vm, T> {
    /// Allocates a slot holding `value`, or an empty slot for `None`.
    pub fn new(vm: &'vm Vm<T>, value: Option<Value>) -> Result<Self, VmError> {
        let mut state = vm.st()?;
        if let Some(value) = value {
            state.check(value)?;
        }
        let slot = state.acquire(Owner::Strong, value)?;
        Ok(Self {
            vm,
            slot: Some(slot),
        })
    }

    /// The held value, or `None` if the slot is empty or cleared.
    #[must_use]
    pub fn get(&self) -> Option<Value> {
        self.slot.and_then(|slot| slot.value)
    }

    /// `operator bool`: whether the slot holds a value.
    #[must_use]
    pub fn is_set(&self) -> bool {
        self.get().is_some()
    }

    /// Replaces the value, allocating a slot if the strong was cleared. On error
    /// the old value is kept.
    pub fn set(&mut self, value: Value) -> Result<(), VmError> {
        let mut state = self.vm.st()?;
        state.check(value)?;
        let fresh = state.acquire(Owner::Strong, Some(value))?;
        if let Some(old) = self.slot.replace(fresh) {
            state.release(Owner::Strong, old);
        }
        Ok(())
    }

    /// Deallocates the slot.
    pub fn clear(&mut self) {
        if let Some(slot) = self.slot.take() {
            self.vm.release(Deferred::Reg(Owner::Strong, slot));
        }
    }

    /// Exchanges the contents of two strongs of the same VM.
    pub fn swap(&mut self, other: &mut Self) -> Result<(), VmError> {
        if !core::ptr::eq(self.vm, other.vm) {
            return Err(VmError::WrongVm);
        }
        core::mem::swap(&mut self.slot, &mut other.slot);
        Ok(())
    }

    /// The copy constructor: a new, independent slot holding the same value.
    /// A cleared strong copies to a cleared strong.
    pub fn try_clone(&self) -> Result<Self, VmError> {
        let Some(slot) = self.slot else {
            return Ok(Self {
                vm: self.vm,
                slot: None,
            });
        };
        let mut state = self.vm.st()?;
        let copy = state.acquire(Owner::Strong, slot.value)?;
        Ok(Self {
            vm: self.vm,
            slot: Some(copy),
        })
    }
}

impl<T: Trace> Drop for Strong<'_, T> {
    fn drop(&mut self) {
        self.clear();
    }
}

/// A weak handle, like `JSC::Weak<JSCell>`: never keeps its cell alive.
pub struct Weak<'vm, T: Trace> {
    vm: &'vm Vm<T>,
    target: Option<(Handle, WeakId)>,
}

impl<'vm, T: Trace> Weak<'vm, T> {
    /// An empty weak.
    #[must_use]
    pub const fn empty(vm: &'vm Vm<T>) -> Self {
        Self { vm, target: None }
    }

    /// Weakly refers to a live cell. Scalars are refused with [`VmError::NotACell`].
    pub fn new(vm: &'vm Vm<T>, value: Value) -> Result<Self, VmError> {
        let mut weak = Self::empty(vm);
        weak.set(value)?;
        Ok(weak)
    }

    /// The cell if it is still alive. After a collection that found it dead this
    /// is `None` for good, even if the slot was reused.
    pub fn get(&self) -> Result<Option<Value>, VmError> {
        let Some((_, id)) = self.target else {
            return Ok(None);
        };
        let state = self.vm.st()?;
        Ok(state.heap.weak_get(id)?.map(Value::Cell))
    }

    /// Whether this weak was last set to `value`, alive or not (`Weak::was`).
    #[must_use]
    pub fn was(&self, value: Value) -> bool {
        self.target
            .is_some_and(|(handle, _)| value == Value::Cell(handle))
    }

    /// Points at a different live cell. On error the old target is kept.
    pub fn set(&mut self, value: Value) -> Result<(), VmError> {
        let handle = value.handle().ok_or(VmError::NotACell)?;
        let mut state = self.vm.st()?;
        let id = state.heap.new_weak(handle)?;
        if let Some((_, old)) = self.target.replace((handle, id)) {
            state.apply(Deferred::Weak(old));
        }
        Ok(())
    }

    /// Releases the handle.
    pub fn clear(&mut self) {
        if let Some((_, id)) = self.target.take() {
            self.vm.release(Deferred::Weak(id));
        }
    }
}

impl<T: Trace> Drop for Weak<'_, T> {
    fn drop(&mut self) {
        self.clear();
    }
}

/// A value rooted by a [`Scope`], valid for the scope's lifetime.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Local<'scope>(Value, PhantomData<&'scope ()>);

impl Local<'_> {
    /// The value. Copy it out only if something else will keep it alive.
    #[must_use]
    pub const fn value(self) -> Value {
        self.0
    }
}

/// A lexical rooting scope: everything rooted through it is released when it drops.
pub struct Scope<'vm, T: Trace> {
    vm: &'vm Vm<T>,
    regs: RefCell<Vec<Reg>>,
}

impl<T: Trace> Scope<'_, T> {
    /// Roots `value` until the scope ends. Scalars are accepted and root nothing.
    pub fn root(&self, value: Value) -> Result<Local<'_>, VmError> {
        let mut state = self.vm.st()?;
        state.check(value)?;
        let entry = state.acquire(Owner::Scoped, Some(value))?;
        self.regs.borrow_mut().push(entry);
        Ok(Local(value, PhantomData))
    }

    /// Allocates a cell and roots it in one step.
    pub fn alloc(&self, payload: T) -> Result<Local<'_>, VmError> {
        let value = self.vm.alloc(payload)?;
        self.root(value)
    }

    /// Entries rooted so far.
    #[must_use]
    pub fn len(&self) -> usize {
        self.regs.borrow().len()
    }

    /// Whether nothing has been rooted yet.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl<T: Trace> Drop for Scope<'_, T> {
    fn drop(&mut self) {
        for entry in self.regs.get_mut().drain(..).rev() {
            self.vm.release(Deferred::Reg(Owner::Scoped, entry));
        }
        self.vm.release(Deferred::ScopeEnd);
    }
}

#[cfg(test)]
mod tests;
