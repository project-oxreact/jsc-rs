// SPDX-License-Identifier: BSD-3-Clause
//! The instruction loop and the machine state it runs on.
//!
//! Calls do not recurse on the host stack: the callee's frame is pushed onto
//! an explicit frame list and the loop carries on, so wasm recursion depth is
//! bounded by [`Limits`](super::Limits) alone. The operand stack is one
//! `Vec<u64>` holding, for each frame, its parameters, its locals and then its
//! operands.

mod atomics;
mod gc_ops;

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;

use super::compile::{Bound, Branch, Func, Op};
use super::gc;
use super::host::{Caller, HostError, HostFunction, Linked};
use super::shared::{Memory, Table};
use super::{Trap, Value, numeric, simd};
use crate::wasm_module::GcHeap;
use crate::wasm_module::types::{self, Heap};

// Test-only counts of dispatcher visits and physical stack slides.
// They exclude native scratch traffic, reported by the compiler separately.
#[cfg(all(
    test,
    feature = "baseline-jit",
    target_os = "linux",
    target_arch = "x86_64"
))]
thread_local! {pub(super) static WORK: Cell<(u64,u64)> = const {Cell::new((0,0))};}
pub(crate) struct Caught {
    pub by_ref: bool,
    pub slot: Option<usize>,
    pub tag: Option<u32>,
}

enum BulkSource {
    Table(u32),
    Element(u32),
}

pub(crate) enum RefAccess {
    Global(Option<Value>),
    Bulk {
        source: Option<u32>,
        external: bool,
        start: u32,
        items: Vec<u64>,
    },
    Call {
        index: u32,
        ty: u32,
    },
    Get(u32),
    Set {
        index: u32,
        value: Value,
    },
    Grow {
        delta: u32,
        value: Value,
    },
    Fill {
        index: u32,
        count: u32,
        value: Value,
    },
    /// Makes a struct or array of these slots. The function references at the
    /// positions of `functions` are still indices of this instance.
    Allocate {
        layout: Rc<gc::Layout>,
        slots: Vec<u64>,
        functions: Vec<usize>,
    },
    /// Turns a stored function reference into one of this instance.
    Load(u64),
    /// Stores function references of this instance into an object.
    Write {
        object: Rc<gc::Object>,
        start: usize,
        items: Vec<u64>,
    },
    Notify {
        memory: u32,
        address: usize,
        count: u32,
    },
    Wait {
        memory: u32,
        address: usize,
        expected: u64,
        wide: bool,
        timeout: i64,
    },
}

pub(crate) enum Raise {
    Reference(u32),
    Tag(u32, Vec<u64>),
    Rethrow(usize),
}

impl Request {
    fn access(slot: u32, access: RefAccess) -> Self {
        use crate::wasm_module::{RefType, ValueType};
        let results = match access {
            RefAccess::Global(None) | RefAccess::Get(_) | RefAccess::Load(_) => {
                vec![ValueType::Ref(RefType::FuncRef)]
            }
            RefAccess::Allocate { .. } => vec![ValueType::Ref(RefType::ExternRef)],
            RefAccess::Grow { .. } | RefAccess::Notify { .. } | RefAccess::Wait { .. } => {
                vec![ValueType::I32]
            }
            _ => Vec::new(),
        };
        Self {
            access: Some(access),
            native: None,
            raise: None,
            args: vec![],
            slot,
            results,
        }
    }
    fn raise(event: Raise) -> Self {
        Self {
            native: None,
            raise: Some(event),
            access: None,
            args: vec![],
            slot: 0,
            results: vec![],
        }
    }
}

/// The call arguments have already been removed and charged against fuel.
pub(crate) struct Request {
    // Consumed outside dispatch, never exposed in a suspended VM request.
    native: Option<Box<(HostFunction, Nested)>>,
    pub raise: Option<Raise>,
    pub access: Option<RefAccess>,
    pub slot: u32,
    pub args: Vec<Value>,
    pub results: Vec<crate::wasm_module::ValueType>,
}

/// Whether the reference in `bits` is a value of the reference type to `heap`,
/// whose concrete index is a type identity.
fn matches_heap(
    funcs: &[Func],
    linked: &Linked,
    state: &State,
    bits: u64,
    heap: Heap,
    nullable: bool,
) -> Result<bool, Trap> {
    let Some(index) = bits.checked_sub(1) else {
        return Ok(nullable);
    };
    Ok(match heap {
        Heap::Func => true,
        Heap::FuncType(id) => types::is_subtype_id(signature(funcs, linked, index as usize)?, id),
        Heap::Gc(GcHeap::NoFunc) => false,
        other => state.reference_is(bits, other)?,
    })
}

/// Why execution stopped before the function returned.
#[derive(Debug)]
pub(super) enum Stop {
    Trap(Trap),
    Host(HostError),
}

impl From<Trap> for Stop {
    fn from(trap: Trap) -> Stop {
        Stop::Trap(trap)
    }
}

/// The most host function calls that are running at once on the native
/// stack, over all instances: a host function that runs another instance
/// (which may call back into the first) recurses on the native stack, where
/// wasm calls do not, so this is what keeps mutual recursion between
/// instances from overflowing it. The call that would pass it is a
/// [`Trap::StackOverflow`], the engine's `RangeError`.
pub const MAX_HOST_DEPTH: usize = 32;

thread_local! {
    static HOST_DEPTH: Cell<usize> = const { Cell::new(0) };
}

/// A host function call that is running.
struct Nested;

impl Nested {
    fn enter() -> Result<Nested, Trap> {
        HOST_DEPTH.with(|depth| {
            if depth.get() >= MAX_HOST_DEPTH {
                return Err(Trap::StackOverflow);
            }
            depth.set(depth.get() + 1);
            Ok(Nested)
        })
    }
}

impl Drop for Nested {
    fn drop(&mut self) {
        HOST_DEPTH.with(|depth| depth.set(depth.get().saturating_sub(1)));
    }
}

/// The size of a WebAssembly page.
pub(super) const PAGE_SIZE: usize = 65536;

/// The largest memory a 32-bit memory can have, in pages.
pub(super) const MAX_PAGES: usize = 65536;

/// A suspended caller.
#[derive(Clone, Copy)]
struct Frame {
    tier: Option<u64>,
    roots: Option<crate::wasm_compiler::Roots>,
    func: usize,
    pc: usize,
    base: usize,
    sp0: usize,
}

/// Everything an instance can change.
pub(super) struct State {
    pub(super) stack: Vec<u64>,
    frames: Vec<Frame>,
    running: usize,
    site: usize,
    /// The functions that were running when the last trap happened, innermost
    /// first.
    pub(super) unwound: Vec<usize>,
    /// The linear memory, shared with whoever else holds the handle. An
    /// instruction on another memory swaps it in here while it runs.
    pub memory: Memory,
    /// Memories 1 and up.
    pub others: Vec<Memory>,
    /// The index of the memory swapped into `memory`.
    selected: u32,
    /// The most pages this instance will grow the memory to, whatever the
    /// memory itself allows: the configured limit.
    pub page_limit: usize,
    /// Every global, imported ones first; a handle may be shared.
    pub globals: Vec<Rc<Cell<u64>>>,
    /// The high halves of the `v128` globals, in step with `globals`.
    pub global_highs: Vec<Option<Rc<Cell<u64>>>>,
    /// Every table, imported ones first; a handle may be shared. The entries
    /// are reference slots (see [`NULL_REF`](super::NULL_REF)).
    pub tables: Vec<Table>,
    /// Element segments by index as reference slots; an active, declarative
    /// or dropped one is empty. Shared by every activation of the instance.
    pub elems: Rc<RefCell<Vec<Vec<u64>>>>,
    /// Data segments by index; an active or dropped one is empty. Shared by
    /// every activation of the instance.
    pub data: Rc<RefCell<Vec<Vec<u8>>>>,
    /// The structs and arrays of the realm, by handle.
    pub gc: gc::Heap,
    /// The layout of each struct and array type index.
    pub layouts: Rc<Vec<Option<Rc<gc::Layout>>>>,
    /// The most slots one new array may have.
    pub max_object_slots: usize,
    /// Remaining budget of calls and backward branches.
    pub fuel: u64,
    pub max_depth: usize,
    pub max_slots: usize,
}

impl State {
    pub(super) fn new(max_depth: usize, max_slots: usize) -> State {
        State {
            stack: Vec::new(),
            frames: Vec::new(),
            running: 0,
            site: 0,
            unwound: Vec::new(),
            memory: Memory::none(),
            others: Vec::new(),
            selected: 0,
            page_limit: 0,
            globals: Vec::new(),
            global_highs: Vec::new(),
            tables: Vec::new(),
            elems: Rc::new(RefCell::new(Vec::new())),
            data: Rc::new(RefCell::new(Vec::new())),
            gc: gc::Heap::default(),
            layouts: Rc::default(),
            max_object_slots: 0,
            fuel: u64::MAX,
            max_depth,
            max_slots,
        }
    }

    /// A new activation of the same instance, with its own stack and the
    /// given fuel and everything else the instance's own, shared: what one
    /// activation does to the memory, the tables, the globals and the
    /// segments the others see, including one that is suspended in a host
    /// function that runs this instance again.
    pub(super) fn activation(&self, fuel: u64) -> State {
        State {
            stack: Vec::new(),
            frames: Vec::new(),
            running: 0,
            site: 0,
            unwound: Vec::new(),
            memory: self.memory.clone(),
            others: self.others.clone(),
            selected: 0,
            page_limit: self.page_limit,
            globals: self.globals.clone(),
            global_highs: self.global_highs.clone(),
            tables: self.tables.clone(),
            elems: Rc::clone(&self.elems),
            data: Rc::clone(&self.data),
            gc: self.gc.clone(),
            layouts: Rc::clone(&self.layouts),
            max_object_slots: self.max_object_slots,
            fuel,
            max_depth: self.max_depth,
            max_slots: self.max_slots,
        }
    }

    /// Memory `index`, which is not swapped out.
    pub(super) fn memory_at(&self, index: u32) -> Option<&Memory> {
        match index.checked_sub(1) {
            None => Some(&self.memory),
            Some(i) => self.others.get(i as usize),
        }
    }

    fn select_memory(&mut self, index: u32) -> Result<(), Trap> {
        let other = index
            .checked_sub(1)
            .and_then(|i| self.others.get_mut(i as usize))
            .ok_or(Trap::Inconsistent)?;
        std::mem::swap(&mut self.memory, other);
        self.selected ^= index;
        Ok(())
    }

    pub(super) fn deselect(&mut self) -> Result<(), Trap> {
        match self.selected {
            0 => Ok(()),
            index => self.select_memory(index),
        }
    }

    pub(super) fn selected(&self) -> u32 {
        self.selected
    }

    fn narrow(&mut self, depth: u8, bound: Bound, offset: u64) -> Result<(), Trap> {
        let slot = self
            .stack
            .len()
            .checked_sub(1 + usize::from(depth))
            .and_then(|i| self.stack.get_mut(i))
            .ok_or(Trap::Inconsistent)?;
        let wide = slot
            .checked_add(offset)
            .filter(|&v| v <= u64::from(u32::MAX));
        *slot = match (wide, bound) {
            (Some(narrow), _) => narrow,
            (None, Bound::Grow) => u64::from(u32::MAX),
            (None, Bound::Memory) => return Err(Trap::OutOfBoundsMemory),
            (None, Bound::Table) => return Err(Trap::OutOfBoundsTable),
            (None, Bound::CallIndirect) => return Err(Trap::OutOfBoundsCallIndirect),
        };
        Ok(())
    }

    fn memory_copy_between(&mut self, destination: u32, source: u32) -> Result<(), Trap> {
        let count = self.pop()? as u32;
        let from = self.pop()? as u32;
        let to = self.pop()? as u32;
        let destination = self.memory_at(destination).ok_or(Trap::Inconsistent)?;
        let source = self.memory_at(source).ok_or(Trap::Inconsistent)?;
        // One memory imported twice is borrowed once.
        if destination.same(source) {
            let mut memory = destination.lock()?;
            let from = Self::bulk(memory.bytes.len(), from, count)?;
            let to = Self::bulk(memory.bytes.len(), to, count)?;
            memory.bytes.copy_within(from, to.start);
            return Ok(());
        }
        // Two shared memories are never locked together: another agent may be
        // copying the other way. The source is read out first. Both bounds are
        // checked before anything is written, source first.
        if source.is_shared() && destination.is_shared() {
            let bytes = {
                let source = source.lock()?;
                let from = Self::bulk(source.bytes.len(), from, count)?;
                source.bytes.get(from).ok_or(Trap::Inconsistent)?.to_vec()
            };
            let mut destination = destination.lock()?;
            let to = Self::bulk(destination.bytes.len(), to, count)?;
            return match destination.bytes.get_mut(to) {
                Some(to) if to.len() == bytes.len() => {
                    to.copy_from_slice(&bytes);
                    Ok(())
                }
                _ => Err(Trap::Inconsistent),
            };
        }
        let source = source.lock()?;
        let mut destination = destination.lock()?;
        let from = Self::bulk(source.bytes.len(), from, count)?;
        let to = Self::bulk(destination.bytes.len(), to, count)?;
        match (source.bytes.get(from), destination.bytes.get_mut(to)) {
            (Some(from), Some(to)) if from.len() == to.len() => {
                to.copy_from_slice(from);
                Ok(())
            }
            _ => Err(Trap::Inconsistent),
        }
    }

    fn pop(&mut self) -> Result<u64, Trap> {
        self.stack.pop().ok_or(Trap::Inconsistent)
    }

    fn push(&mut self, value: u64) {
        self.stack.push(value);
    }

    pub(super) fn roots(&self) -> impl Iterator<Item = &u64> {
        // Zero-argument calls may share a base. The innermost frame
        // describes the slot. Unmapped ranges stay conservative.
        let mut frames = self.frames.iter().peekable();
        let mut active: Option<&Frame> = None;
        self.stack.iter().enumerate().filter_map(move |(i, bits)| {
            while frames.peek().is_some_and(|frame| frame.base <= i) {
                active = frames.next();
            }
            let trace = active
                .is_none_or(|frame| frame.roots.is_none_or(|roots| roots.trace(i - frame.base)));
            trace.then_some(bits)
        })
    }

    pub(super) fn depth(&self) -> usize {
        self.frames.len()
    }

    /// The defined functions of the frames, innermost first.
    pub(super) fn defined_functions(&self) -> impl Iterator<Item = usize> + '_ {
        self.frames.iter().rev().map(|frame| frame.func)
    }

    /// Find the innermost protected call/throw instruction. Stack heights in
    /// the validated metadata are relative to the function's operand base.
    pub(super) fn catch(
        &mut self,
        funcs: &[Func],
        matches: impl Fn(u32) -> bool,
    ) -> Result<Option<Caught>, Trap> {
        for depth in (0..self.frames.len()).rev() {
            let frame = &mut self.frames[depth];
            let func = funcs.get(frame.func).ok_or(Trap::Inconsistent)?;
            let pc = frame.pc.checked_sub(1).ok_or(Trap::Inconsistent)?;
            let mut ceiling = usize::MAX;
            for handler in &func.handlers {
                if handler.scope > ceiling || !handler.range.contains(&pc) {
                    continue;
                }
                if let Some(target) = handler.delegate {
                    ceiling = target;
                    continue;
                }
                if !handler.tag.is_none_or(&matches) {
                    continue;
                }
                let top = frame.sp0.saturating_add(handler.height as usize);
                if top > self.stack.len() {
                    return Err(Trap::Inconsistent);
                }
                self.stack.truncate(top);
                frame.pc = handler.target;
                // No block starts at a handler, so the frame goes on in the
                // interpreter until a loop enters compiled code again.
                frame.tier = None;
                frame.roots = None;
                self.frames.truncate(depth + 1);
                return Ok(Some(Caught {
                    by_ref: handler.by_ref,
                    slot: handler.rethrow.then_some(handler.scope),
                    tag: handler.tag,
                }));
            }
        }
        Ok(None)
    }

    fn tick(&mut self) -> Result<(), Trap> {
        match self.fuel.checked_sub(1) {
            Some(fuel) => {
                self.fuel = fuel;
                Ok(())
            }
            None => Err(Trap::OutOfFuel),
        }
    }

    /// Opens the frame of `callee`, whose arguments are on top of the stack.
    /// Returns its base and the base of its operands.
    fn enter(&mut self, callee: &Func) -> Result<(usize, usize), Trap> {
        let params = callee.params as usize;
        let base = self
            .stack
            .len()
            .checked_sub(params)
            .ok_or(Trap::Inconsistent)?;
        let sp0 = base
            .saturating_add(params)
            .saturating_add(callee.locals as usize);
        if sp0.saturating_add(callee.max_height as usize) > self.max_slots {
            return Err(Trap::StackOverflow);
        }
        self.tick()?;
        self.stack.resize(sp0, 0);
        Ok((base, sp0))
    }

    /// Moves the top `keep` values down to operand height `height` and drops
    /// what was between.
    fn unwind(&mut self, sp0: usize, branch: Branch) -> Result<(), Trap> {
        self.slide(
            sp0.saturating_add(branch.height as usize),
            branch.keep as usize,
        )
    }

    fn slide(&mut self, to: usize, keep: usize) -> Result<(), Trap> {
        let len = self.stack.len();
        let from = len.checked_sub(keep).ok_or(Trap::Inconsistent)?;
        if from < to {
            return Err(Trap::Inconsistent);
        }
        if from != to {
            #[cfg(all(
                test,
                feature = "baseline-jit",
                target_os = "linux",
                target_arch = "x86_64"
            ))]
            WORK.with(|w| {
                let (n, c) = w.get();
                w.set((n, c.saturating_add(keep as u64)));
            });
            self.stack.copy_within(from..len, to);
            self.stack.truncate(to + keep);
        }
        Ok(())
    }

    /// Stage the host call behind an import, preserving its module slot.
    fn call_host(&mut self, linked: &Linked, import: usize) -> Result<Option<Request>, Stop> {
        let slot = *linked.slots.get(import).ok_or(Trap::Inconsistent)?;
        let host = linked.hosts.get(slot).ok_or(Trap::Inconsistent)?;
        let mut request = self.call_function(host)?;
        if let Some(call) = &mut request
            && host.origin.is_some()
        {
            call.slot = u32::try_from(import).map_err(|_| Trap::Inconsistent)?;
        }
        Ok(request)
    }

    /// Stage the arguments before leaving dispatch. A host function can
    /// run Wasm code, which calls host functions
    /// again, on the native stack: the nesting is bounded by
    /// [`MAX_HOST_DEPTH`].
    fn call_function(&mut self, host: &HostFunction) -> Result<Option<Request>, Stop> {
        let (nested, args) = self.stage_args(&host.params)?;
        let slot = host.vm_slot();
        Ok(Some(Request {
            native: if slot.is_none() {
                Some(Box::new((host.clone(), nested)))
            } else {
                None
            },
            raise: None,
            access: None,
            slot: slot.unwrap_or(0),
            args,
            results: host.results.clone(),
        }))
    }

    fn stage_args(
        &mut self,
        params: &[crate::wasm_module::ValueType],
    ) -> Result<(Nested, Vec<Value>), Stop> {
        let nested = Nested::enter()?;
        self.tick()?;
        let base = self
            .stack
            .len()
            .checked_sub(params.len())
            .ok_or(Trap::Inconsistent)?;
        let mut args = Vec::with_capacity(params.len());
        for (&bits, &ty) in self
            .stack
            .get(base..)
            .ok_or(Trap::Inconsistent)?
            .iter()
            .zip(params)
        {
            args.push(Value::from_bits(ty, bits).ok_or(Trap::Inconsistent)?);
        }
        self.stack.truncate(base);

        Ok((nested, args))
    }
    #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
    fn stage_vm(&mut self, recipe: super::transition::Recipe) -> Result<Option<Request>, Stop> {
        let (_nested, args) = self.stage_args(recipe.params())?;
        Ok(Some(Request {
            native: None,
            raise: None,
            access: None,
            slot: recipe.slot,
            args,
            results: recipe.results().to_vec(),
        }))
    }

    // A native host can reenter the engine. Run it only after the large
    // instruction dispatch frame is gone, keeping the original nesting limit.
    fn deliver(&mut self, mut request: Request) -> Result<Option<Request>, Stop> {
        let Some(native) = request.native.take() else {
            return Ok(Some(request));
        };
        let mut caller = Caller {
            memory: &self.memory,
            fuel: &mut self.fuel,
        };
        let values = native
            .0
            .invoke(&mut caller, &request.args)
            .map_err(|error| match error.trap() {
                Some(trap) => Stop::Trap(trap),
                None => Stop::Host(error),
            })?;
        self.accept(&values, &request.results)?;
        Ok(None)
    }

    pub(super) fn accept(
        &mut self,
        results: &[Value],
        expected: &[crate::wasm_module::ValueType],
    ) -> Result<(), Stop> {
        let matches = results.len() == expected.len()
            && results
                .iter()
                .zip(expected)
                .all(|(value, &ty)| value.ty() == ty);
        if !matches {
            return Err(Stop::Host(HostError::bad_results(format!(
                "the host function returned {} values where {} of the declared types were expected",
                results.len(),
                expected.len()
            ))));
        }
        if self.stack.len().saturating_add(results.len()) > self.max_slots {
            return Err(Trap::StackOverflow.into());
        }
        self.stack.extend(results.iter().map(|value| value.bits()));
        Ok(())
    }

    fn pop_vector(&mut self) -> Result<u128, Trap> {
        let high = self.pop()?;
        let low = self.pop()?;
        Ok(u128::from(high) << 64 | u128::from(low))
    }

    fn push_vector(&mut self, value: u128) {
        self.push(value as u64);
        self.push((value >> 64) as u64);
    }

    /// A lane instruction without immediates.
    fn simd_op(&mut self, op: u16) -> Result<(), Trap> {
        use crate::wasm::simd::{Shape, shape};
        let shape = shape(u32::from(op)).ok_or(Trap::Inconsistent)?;
        let result = match shape {
            Shape::Splat(_) => {
                let value = self.pop()?;
                simd::splat(op, value)
            }
            Shape::Shuffle => {
                let lanes = self.pop_vector()?;
                let b = self.pop_vector()?;
                let a = self.pop_vector()?;
                Some(simd::shuffle(a, b, lanes))
            }
            Shape::Unary => simd::unary(op, self.pop_vector()?),
            Shape::Binary => {
                let b = self.pop_vector()?;
                simd::binary(op, self.pop_vector()?, b)
            }
            Shape::Ternary => {
                let c = self.pop_vector()?;
                let b = self.pop_vector()?;
                simd::ternary(op, self.pop_vector()?, b, c)
            }
            Shape::Shift => {
                let count = self.pop()? as u32;
                simd::shift(op, self.pop_vector()?, count)
            }
            Shape::Test => {
                let value = self.pop_vector()?;
                let bits = simd::test(op, value).ok_or(Trap::Inconsistent)?;
                self.push(u64::from(bits));
                return Ok(());
            }
            _ => None,
        };
        self.push_vector(result.ok_or(Trap::Inconsistent)?);
        Ok(())
    }

    fn simd_lane(&mut self, op: u16, lane: u8) -> Result<(), Trap> {
        use crate::wasm::simd::{Shape, shape};
        match shape(u32::from(op)).ok_or(Trap::Inconsistent)? {
            Shape::Extract { .. } => {
                let value = self.pop_vector()?;
                let scalar = simd::extract(op, value, lane).ok_or(Trap::Inconsistent)?;
                self.push(scalar);
            }
            Shape::Replace { lanes, .. } => {
                let scalar = self.pop()?;
                let vector = self.pop_vector()?;
                let result = simd::replace(16 / usize::from(lanes), vector, scalar, lane)
                    .ok_or(Trap::Inconsistent)?;
                self.push_vector(result);
            }
            _ => return Err(Trap::Inconsistent),
        }
        Ok(())
    }

    /// The first `size` bytes at the address, zero-extended.
    fn load_bytes(&self, base: u32, offset: u32, size: usize) -> Result<u128, Trap> {
        Ok(match size {
            1 => u128::from(self.load::<1>(base, offset)?[0]),
            2 => u128::from(u16::from_le_bytes(self.load::<2>(base, offset)?)),
            4 => u128::from(u32::from_le_bytes(self.load::<4>(base, offset)?)),
            8 => u128::from(u64::from_le_bytes(self.load::<8>(base, offset)?)),
            16 => u128::from_le_bytes(self.load::<16>(base, offset)?),
            _ => return Err(Trap::Inconsistent),
        })
    }

    fn simd_load(&mut self, op: u16, offset: u32) -> Result<(), Trap> {
        let size = match op {
            0x00 => 16,
            0x07 => 1,
            0x08 => 2,
            0x09 | 0x5c => 4,
            _ => 8,
        };
        let base = self.pop()? as u32;
        let raw = self.load_bytes(base, offset, size)?;
        self.push_vector(simd::load(op, raw)?);
        Ok(())
    }

    fn simd_store(&mut self, offset: u32) -> Result<(), Trap> {
        let value = self.pop_vector()?;
        let base = self.pop()? as u32;
        self.store(base, offset, value.to_le_bytes())
    }

    fn simd_access_lane(
        &mut self,
        store: bool,
        log2: u8,
        lane: u8,
        offset: u32,
    ) -> Result<(), Trap> {
        let size = 1usize << log2;
        let vector = self.pop_vector()?;
        let base = self.pop()? as u32;
        if store {
            let shifted = vector >> (8 * size * usize::from(lane));
            return match log2 {
                0 => self.store(base, offset, (shifted as u8).to_le_bytes()),
                1 => self.store(base, offset, (shifted as u16).to_le_bytes()),
                2 => self.store(base, offset, (shifted as u32).to_le_bytes()),
                _ => self.store(base, offset, (shifted as u64).to_le_bytes()),
            };
        }
        let raw = self.load_bytes(base, offset, size)? as u64;
        self.push_vector(simd::replace(size, vector, raw, lane).ok_or(Trap::Inconsistent)?);
        Ok(())
    }

    // ----- memory -----

    #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
    fn access(len: usize, base: u32, offset: u32, size: usize) -> Result<Range<usize>, Trap> {
        let start = u64::from(base) + u64::from(offset);
        let start = usize::try_from(start).map_err(|_| Trap::OutOfBoundsMemory)?;
        let end = start.checked_add(size).ok_or(Trap::OutOfBoundsMemory)?;
        if end > len {
            return Err(Trap::OutOfBoundsMemory);
        }
        Ok(start..end)
    }

    #[inline(always)]
    fn load<const N: usize>(&self, base: u32, offset: u32) -> Result<[u8; N], Trap> {
        self.memory.with_data_ref(|data| {
            let start = usize::try_from(u64::from(base) + u64::from(offset))
                .map_err(|_| Trap::OutOfBoundsMemory)?;
            data.bytes
                .get(start..)
                .and_then(|bytes| bytes.first_chunk::<N>())
                .copied()
                .ok_or(Trap::OutOfBoundsMemory)
        })
    }

    #[inline(always)]
    fn store<const N: usize>(
        &mut self,
        base: u32,
        offset: u32,
        bytes: [u8; N],
    ) -> Result<(), Trap> {
        self.memory.with_data(|data| {
            let start = usize::try_from(u64::from(base) + u64::from(offset))
                .map_err(|_| Trap::OutOfBoundsMemory)?;
            *data
                .bytes
                .get_mut(start..)
                .and_then(|bytes| bytes.first_chunk_mut::<N>())
                .ok_or(Trap::OutOfBoundsMemory)? = bytes;
            Ok(())
        })
    }

    // The runtime owns address arithmetic and the memory borrow. A miss
    // occurs before the word is touched and executes only this effect in
    // the existing checked path, never the scalar prefix a second time.
    #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
    fn native_word(
        &mut self,
        leaf: &crate::baseline::wasm_native::Leaf,
        op: Op,
    ) -> Result<bool, Trap> {
        // A native word touches only the checked window below. On a shared
        // backing its mutex stays held through the synchronous leaf and no
        // address survives the call. Regions spanning multiple effects still
        // use the dispatcher for shared memory.
        let Some(width) = leaf.access_width() else {
            return Ok(false);
        };
        let (offset, value) = match op {
            Op::Load { offset, .. } => (offset, None),
            Op::Store { offset, .. } => {
                (offset, Some(*self.stack.last().ok_or(Trap::Inconsistent)?))
            }
            _ => return Err(Trap::Inconsistent),
        };
        let index = self
            .stack
            .len()
            .checked_sub(1 + usize::from(value.is_some()))
            .ok_or(Trap::Inconsistent)?;
        let base = self.stack[index] as u32;
        let mut data = self.memory.lock()?;
        let range = Self::access(data.bytes.len(), base, offset, width)?;
        let generation = data.generation;
        // Keep the sealed ABI's one full word borrow. At a valid narrow
        // address in the last seven bytes the runtime does the access.
        let Some(window) = data.bytes[range.start..].first_chunk_mut::<8>() else {
            return Ok(false);
        };
        let Some(result) = leaf.access(window, generation, value)? else {
            return Ok(false);
        };
        if value.is_some() {
            self.stack.truncate(index);
        } else {
            self.stack[index] = result;
        }
        Ok(true)
    }

    fn load_op(&mut self, op: u8, offset: u32) -> Result<(), Trap> {
        let base = *self.stack.last().ok_or(Trap::Inconsistent)? as u32;
        let value = match op {
            0x28 | 0x2a | 0x34 | 0x35 => {
                let word = u32::from_le_bytes(self.load::<4>(base, offset)?);
                match op {
                    0x34 => i64::from(word as i32) as u64,
                    _ => u64::from(word),
                }
            }
            0x29 | 0x2b => u64::from_le_bytes(self.load::<8>(base, offset)?),
            0x2c => {
                i64::from(i8::from_le_bytes(self.load::<1>(base, offset)?)) as u64 & 0xffff_ffff
            }
            0x2d | 0x31 => u64::from(u8::from_le_bytes(self.load::<1>(base, offset)?)),
            0x2e => {
                i64::from(i16::from_le_bytes(self.load::<2>(base, offset)?)) as u64 & 0xffff_ffff
            }
            0x2f | 0x33 => u64::from(u16::from_le_bytes(self.load::<2>(base, offset)?)),
            0x30 => i64::from(i8::from_le_bytes(self.load::<1>(base, offset)?)) as u64,
            0x32 => i64::from(i16::from_le_bytes(self.load::<2>(base, offset)?)) as u64,
            _ => return Err(Trap::Inconsistent),
        };
        *self.stack.last_mut().ok_or(Trap::Inconsistent)? = value;
        Ok(())
    }

    fn store_op(&mut self, op: u8, offset: u32) -> Result<(), Trap> {
        let value = self.pop()?;
        let base = self.pop()? as u32;
        match op {
            0x36 | 0x38 | 0x3e => self.store(base, offset, (value as u32).to_le_bytes()),
            0x37 | 0x39 => self.store(base, offset, value.to_le_bytes()),
            0x3a | 0x3c => self.store(base, offset, (value as u8).to_le_bytes()),
            0x3b | 0x3d => self.store(base, offset, (value as u16).to_le_bytes()),
            _ => Err(Trap::Inconsistent),
        }
    }

    fn bulk(len: usize, start: u32, count: u32) -> Result<Range<usize>, Trap> {
        let end = u64::from(start) + u64::from(count);
        if end > len as u64 {
            return Err(Trap::OutOfBoundsMemory);
        }
        Ok(start as usize..end as usize)
    }

    fn memory_grow(&mut self) -> Result<(), Trap> {
        let delta = self.pop()? as u32 as usize;
        let result = self
            .memory
            .grow_capped(delta, self.page_limit)?
            .unwrap_or(u32::MAX);
        self.push(u64::from(result));
        Ok(())
    }

    fn memory_size(&mut self) -> Result<(), Trap> {
        let pages = self.memory.lock()?.pages();
        self.push(pages as u64);
        Ok(())
    }

    fn memory_init(&mut self, segment: u32) -> Result<(), Trap> {
        let count = self.pop()? as u32;
        let source = self.pop()? as u32;
        let target = self.pop()? as u32;
        let segments = self.data.try_borrow().map_err(|_| Trap::Inconsistent)?;
        let data = segments.get(segment as usize).ok_or(Trap::Inconsistent)?;
        let mut memory = self.memory.lock()?;
        let from = Self::bulk(data.len(), source, count)?;
        let to = Self::bulk(memory.bytes.len(), target, count)?;
        match (data.get(from), memory.bytes.get_mut(to)) {
            (Some(from), Some(to)) if from.len() == to.len() => {
                to.copy_from_slice(from);
                Ok(())
            }
            _ => Err(Trap::Inconsistent),
        }
    }

    fn memory_copy(&mut self) -> Result<(), Trap> {
        let count = self.pop()? as u32;
        let source = self.pop()? as u32;
        let target = self.pop()? as u32;
        let mut memory = self.memory.lock()?;
        let from = Self::bulk(memory.bytes.len(), source, count)?;
        let to = Self::bulk(memory.bytes.len(), target, count)?;
        memory.bytes.copy_within(from, to.start);
        Ok(())
    }

    fn table_range(len: usize, start: u32, count: u32) -> Result<Range<usize>, Trap> {
        let end = u64::from(start) + u64::from(count);
        if end > len as u64 {
            return Err(Trap::OutOfBoundsTable);
        }
        Ok(start as usize..end as usize)
    }

    fn table(&self, table: u32) -> Result<&Table, Trap> {
        self.tables.get(table as usize).ok_or(Trap::Inconsistent)
    }

    fn pop_function(&mut self) -> Result<Value, Trap> {
        use crate::wasm_module::{RefType, ValueType};
        Value::from_bits(ValueType::Ref(RefType::FuncRef), self.pop()?).ok_or(Trap::Inconsistent)
    }

    fn table_get(&mut self, table: u32) -> Result<(), Trap> {
        let index = self.pop()? as u32;
        let entry = *self
            .table(table)?
            .lock()?
            .entries
            .get(index as usize)
            .ok_or(Trap::OutOfBoundsTable)?;
        self.push(entry);
        Ok(())
    }

    fn table_set(&mut self, table: u32) -> Result<(), Trap> {
        let value = self.pop()?;
        let index = self.pop()? as u32;
        let mut data = self.table(table)?.lock()?;
        *data
            .entries
            .get_mut(index as usize)
            .ok_or(Trap::OutOfBoundsTable)? = value;
        data.changed(index as usize, 1);
        Ok(())
    }

    fn table_size(&mut self, table: u32) -> Result<(), Trap> {
        let size = self.table(table)?.lock()?.entries.len();
        self.push(size as u64);
        Ok(())
    }

    fn table_grow(&mut self, table: u32) -> Result<(), Trap> {
        let delta = self.pop()? as u32;
        let fill = self.pop()?;
        let result = self
            .table(table)?
            .lock()?
            .grow(delta, fill)
            .unwrap_or(u32::MAX);
        self.push(u64::from(result));
        Ok(())
    }

    fn table_fill(&mut self, table: u32) -> Result<(), Trap> {
        let count = self.pop()? as u32;
        let value = self.pop()?;
        let start = self.pop()? as u32;
        let mut data = self.table(table)?.lock()?;
        let range = Self::table_range(data.entries.len(), start, count)?;
        if let Some(slots) = data.entries.get_mut(range) {
            slots.fill(value);
            data.changed(start as usize, count as usize);
        }
        Ok(())
    }

    /// Check both ranges and snapshot the source before converting
    /// between index spaces. Publication follows all conversions.
    fn vm_bulk(
        &mut self,
        linked: &Linked,
        destination: u32,
        source: BulkSource,
    ) -> Result<Option<Request>, Stop> {
        let count = self.pop()? as u32;
        let from = self.pop()? as u32;
        let start = self.pop()? as u32;
        Self::table_range(self.table(destination)?.len() as usize, start, count)?;
        let snapshot = |items: &[u64]| -> Result<Vec<u64>, Trap> {
            let range = Self::table_range(items.len(), from, count)?;
            Ok(items[range].to_vec())
        };
        let (source, items) = match source {
            BulkSource::Table(table) => (
                linked.vm_table(table).then_some(table),
                snapshot(&self.table(table)?.lock()?.entries)?,
            ),
            BulkSource::Element(element) => {
                let segments = self.elems.try_borrow().map_err(|_| Trap::Inconsistent)?;
                (
                    None,
                    snapshot(segments.get(element as usize).ok_or(Trap::Inconsistent)?)?,
                )
            }
        };
        Ok(Some(Request::access(
            destination,
            RefAccess::Bulk {
                source,
                external: linked.vm_table(destination),
                start,
                items,
            },
        )))
    }

    fn table_copy(&mut self, destination: u32, source: u32) -> Result<(), Trap> {
        let count = self.pop()? as u32;
        let from = self.pop()? as u32;
        let to = self.pop()? as u32;
        let (destination, source) = (self.table(destination)?, self.table(source)?);
        if destination.same(source) {
            let mut data = destination.lock()?;
            let from = Self::table_range(data.entries.len(), from, count)?;
            let to = Self::table_range(data.entries.len(), to, count)?;
            data.entries.copy_within(from, to.start);
            data.changed(to.start, count as usize);
            return Ok(());
        }
        let source = source.lock()?;
        let mut destination = destination.lock()?;
        let from = Self::table_range(source.entries.len(), from, count)?;
        let to = Self::table_range(destination.entries.len(), to, count)?;
        destination
            .entries
            .get_mut(to.clone())
            .ok_or(Trap::Inconsistent)?
            .copy_from_slice(source.entries.get(from).ok_or(Trap::Inconsistent)?);
        destination.changed(to.start, count as usize);
        Ok(())
    }

    fn table_init(&mut self, element: u32, table: u32) -> Result<(), Trap> {
        let count = self.pop()? as u32;
        let from = self.pop()? as u32;
        let to = self.pop()? as u32;
        let segments = self.elems.try_borrow().map_err(|_| Trap::Inconsistent)?;
        let segment = segments.get(element as usize).ok_or(Trap::Inconsistent)?;
        let mut data = self.table(table)?.lock()?;
        let to = Self::table_range(data.entries.len(), to, count)?;
        let from = Self::table_range(segment.len(), from, count)?;
        data.entries
            .get_mut(to.clone())
            .ok_or(Trap::Inconsistent)?
            .copy_from_slice(segment.get(from).ok_or(Trap::Inconsistent)?);
        data.changed(to.start, count as usize);
        Ok(())
    }

    fn memory_fill(&mut self) -> Result<(), Trap> {
        let count = self.pop()? as u32;
        let value = self.pop()? as u8;
        let target = self.pop()? as u32;
        let mut memory = self.memory.lock()?;
        let range = Self::bulk(memory.bytes.len(), target, count)?;
        if let Some(bytes) = memory.bytes.get_mut(range) {
            bytes.fill(value);
        }
        Ok(())
    }
}

/// Runs function `function` of the function index space (the imported
/// functions first, then `funcs`) on `args` and returns its results.
pub(super) fn run(
    funcs: &[Func],
    linked: &Linked,
    state: &mut State,
    function: usize,
    args: &[u64],
) -> Result<Option<Request>, Stop> {
    let imported = linked.slots.len();
    state.stack.clear();
    state.frames.clear();
    state.stack.extend_from_slice(args);
    if function < imported {
        let request = state
            .call_host(linked, function)?
            .ok_or(Trap::Inconsistent)?;
        return state.deliver(request);
    }
    let func = function - imported;
    let callee = funcs.get(func).ok_or(Trap::Inconsistent)?;
    let (base, sp0) = state
        .enter(callee)
        .inspect_err(|&trap| callee.trap(trap, None, state.fuel))?;
    state.frames.push(Frame {
        func,
        roots: None,
        tier: funcs[func].tier(None, None),
        pc: 0,
        base,
        sp0,
    });
    drive(funcs, linked, state)
}

// Function references are indices in this activation's own function space.
// Foreign targets carry the canonical signature assigned on insertion.
fn signature(funcs: &[Func], linked: &Linked, callee: usize) -> Result<u32, Trap> {
    let Some(index) = callee.checked_sub(linked.slots.len()) else {
        return linked
            .type_ids
            .get(callee)
            .copied()
            .ok_or(Trap::Inconsistent);
    };
    if let Some(func) = funcs.get(index) {
        return Ok(func.type_id);
    }
    linked
        .foreign
        .try_borrow()
        .map_err(|_| Trap::Inconsistent)?
        .entries
        .get(index - funcs.len())
        .map(|(_, id)| *id)
        .ok_or(Trap::Inconsistent)
}

pub(super) fn drive(
    funcs: &[Func],
    linked: &Linked,
    state: &mut State,
) -> Result<Option<Request>, Stop> {
    loop {
        // The running function has no frame while it is being dispatched.
        let (outcome, running) = match dispatch(funcs, linked, state) {
            Ok(None) => return Ok(None),
            Ok(Some(request)) => (state.deliver(request), None),
            Err(error) => (Err(error), Some(state.running)),
        };
        match outcome {
            Ok(None) => continue,
            Err(Stop::Trap(trap)) => {
                if let Some(f) = funcs.get(state.running) {
                    f.trap(trap, Some(state.site), state.fuel);
                }
                for frame in &state.frames {
                    if frame.func != state.running
                        && let Some(h) = funcs[frame.func].hot.as_ref()
                    {
                        h.cool();
                    }
                }
                let waiting = state.frames.iter().rev().map(|frame| frame.func);
                state.unwound = running.into_iter().chain(waiting).collect();
                return Err(Stop::Trap(trap));
            }
            other => return other,
        }
    }
}

fn dispatch(funcs: &[Func], linked: &Linked, state: &mut State) -> Result<Option<Request>, Stop> {
    // An imported function called as the entry point has no caller.
    let Some(Frame {
        roots: _,
        tier: saved,
        func: mut func_index,
        mut pc,
        mut base,
        mut sp0,
    }) = state.frames.pop()
    else {
        return Ok(None);
    };
    let imported = linked.slots.len();
    let mut scratch = crate::wasm_compiler::Scratch::default();
    let mut func = funcs.get(func_index).ok_or(Trap::Inconsistent)?;
    state.running = func_index;
    let mut tier = func.recover(saved);
    macro_rules! save_frame {
        () => {
            state.frames.push(Frame {
                tier,
                roots: tier
                    .and_then(|_| func.plan.borrow().as_ref().and_then(|plan| plan.roots(pc))),
                func: func_index,
                pc,
                base,
                sp0,
            })
        };
    }

    macro_rules! restore {
        () => {{
            let Some(frame) = state.frames.pop() else {
                return Ok(None);
            };
            func_index = frame.func;
            func = funcs.get(func_index).ok_or(Trap::Inconsistent)?;
            state.running = func_index;
            tier = func.recover(frame.tier);
            pc = frame.pc;
            base = frame.base;
            sp0 = frame.sp0;
        }};
    }

    macro_rules! host {
        ($call:expr) => {
            host!($call, false)
        };
        ($call:expr,$tail:expr) => {{
            if let Some(request) = $call? {
                if let Some(h) = &func.hot {
                    h.handoff(request.native.is_none());
                }
                // A tail transfer leaves no return PC or catch site behind.
                if !$tail {
                    save_frame!();
                }
                return Ok(Some(request));
            }
            if $tail {
                restore!();
            }
        }};
    }

    macro_rules! call {
        ($callee:expr,$tail:expr) => {{
            let callee: usize = $callee;
            let next = funcs.get(callee).ok_or(Trap::Inconsistent)?;
            if !$tail {
                if state.frames.len() + 1 >= state.max_depth {
                    return Err(Trap::StackOverflow.into());
                }
                save_frame!();
            }
            (base, sp0) = state.enter(next)?;
            func = next;
            func_index = callee;
            state.running = callee;
            tier = func.tier(None, None);
            pc = 0;
        }};
    }

    let mut native;
    // Takes `$branch`, spending fuel when it goes backwards.
    macro_rules! branch {
        ($branch:expr) => {{
            let branch: Branch = $branch;
            let backward = (branch.target as usize) < pc;
            if backward {
                state.tick()?;
            }
            state.unwind(sp0, branch)?;
            pc = branch.target as usize;
            if backward {
                tier = func.tier(
                    Some((pc, state.stack.len() - base, state.fuel, native)),
                    tier,
                );
            }
        }};
    }

    loop {
        native = false;
        #[cfg(all(
            test,
            feature = "baseline-jit",
            target_os = "linux",
            target_arch = "x86_64"
        ))]
        WORK.with(|w| {
            let (n, c) = w.get();
            w.set((n.saturating_add(1), c));
        });
        state.site = pc;
        let op = if tier.is_some() {
            let published = func.plan.borrow();
            let plan = published.as_ref().ok_or(Trap::Inconsistent)?;
            // No replay. A compiled block publishes its frame before the
            // shared runtime performs the terminal operation exactly once.
            native = plan.is_native(pc);
            let fuel = state.fuel;
            #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
            let specialized = if fuel > 0 && state.frames.len() + 1 < state.max_depth {
                plan.direct(
                    pc,
                    funcs,
                    func,
                    super::transition::Space(linked, &state.globals),
                    (
                        state
                            .max_slots
                            .checked_sub(base)
                            .ok_or(Trap::Inconsistent)?,
                        state.max_depth - state.frames.len() - 1,
                    ),
                )
                .map(|guard| {
                    guard
                        .run(
                            pc,
                            base,
                            &mut state.stack,
                            &mut scratch,
                            &mut state.site,
                            &mut state.fuel,
                        )
                        .inspect_err(|_| {
                            if let Some(index) = scratch.fault_function.take() {
                                state.running = index;
                                if let Some(h) = &func.hot {
                                    h.cool();
                                }
                            }
                        })
                })
                .transpose()?
            } else {
                None
            };
            #[cfg(not(all(
                feature = "baseline-jit",
                target_os = "linux",
                target_arch = "x86_64"
            )))]
            let specialized: Option<(usize, Op, u64)> = None;
            let (next, op, repeats) = if let Some(result) = specialized {
                native = true;
                result
            } else {
                let (next, op) = plan
                    .execute_bound(
                        pc,
                        base,
                        &mut state.stack,
                        (&mut scratch, &state.globals),
                        &mut state.site,
                        &mut state.fuel,
                    )
                    .inspect_err(|_| {
                        if state.fuel < fuel
                            && let Some(h) = &func.hot
                        {
                            h.repeated(fuel - state.fuel);
                        }
                    })?;
                (next, op, fuel - state.fuel)
            };
            if repeats != 0
                && let Some(h) = &func.hot
            {
                h.repeated(repeats);
            }
            state.site = next.saturating_sub(1);
            #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
            if matches!(op, Op::Load { .. } | Op::Store { .. })
                && let Some(leaf) = plan.leaf(pc)
                && state.native_word(leaf, op)?
            {
                pc = next;
                continue;
            }
            pc = next;
            op
        } else {
            let op = *func.code.get(pc).ok_or(Trap::Inconsistent)?;
            pc += 1;
            op
        };
        match op {
            Op::Unreachable => return Err(Trap::Unreachable.into()),
            Op::Throw { tag, count } => {
                state.tick()?;
                let base = state
                    .stack
                    .len()
                    .checked_sub(count as usize)
                    .ok_or(Trap::Inconsistent)?;
                let bits = state.stack.split_off(base);
                host!(Ok::<_, Stop>(Some(Request::raise(Raise::Tag(tag, bits)))));
            }
            Op::ThrowRef => {
                state.tick()?;
                let bits = state.pop()?.checked_sub(1).ok_or(Trap::NullException)?;
                let handle = u32::try_from(bits).map_err(|_| Trap::Inconsistent)?;
                host!(Ok::<_, Stop>(Some(Request::raise(Raise::Reference(
                    handle
                )))));
            }
            Op::Rethrow(target) => {
                state.tick()?;
                host!(Ok::<_, Stop>(Some(Request::raise(Raise::Rethrow(target)))));
            }
            Op::Jump(target) => pc = target as usize,
            Op::IfFalse(target) => {
                if state.pop()? as u32 == 0 {
                    pc = target as usize;
                }
            }
            Op::Br(target) => branch!(target),
            Op::BrIf(target) => {
                if state.pop()? as u32 != 0 {
                    branch!(target);
                }
            }
            Op::BrTable { start, count } => {
                let selector = (state.pop()? as u32).min(count);
                let index = (start as usize).saturating_add(selector as usize);
                let target = *func.targets.get(index).ok_or(Trap::Inconsistent)?;
                branch!(target);
            }
            Op::Return => {
                state.slide(base, func.results as usize)?;
                restore!();
            }
            Op::Call {
                function,
                tail,
                params,
            } => {
                let index = function as usize;
                if tail {
                    state.slide(base, params as usize)?;
                }
                if index < imported {
                    host!(state.call_host(linked, index), tail);
                } else {
                    call!(index - imported, tail);
                }
            }
            Op::CallIndirect {
                ty,
                table: Some(table),
                tail,
                params,
            } if linked.vm_table(table) => {
                let index = state.pop()? as u32;
                state.tick()?;
                if tail {
                    state.slide(base, params as usize)?;
                }
                host!(
                    Ok::<_, Stop>(Some(Request::access(table, RefAccess::Call { index, ty }))),
                    tail
                );
            }
            Op::CallIndirect {
                ty,
                table,
                tail,
                params,
            } => {
                let operand = state.pop()?;
                // This native prefix already verified the table publication,
                // exact signature and live foreign ordinal. Still perform normal
                // admission, argument publication and the full VM handoff.
                #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
                if let Some(recipe) = scratch.handoff.take() {
                    host!(state.stage_vm(recipe));
                    continue;
                }
                let entry = match table {
                    Some(table) => state
                        .tables
                        .get(table as usize)
                        .and_then(|table| {
                            table
                                .lock()
                                .ok()?
                                .entries
                                .get(operand as u32 as usize)
                                .copied()
                        })
                        .ok_or(Trap::OutOfBoundsCallIndirect)?,
                    None if operand == super::NULL_REF => return Err(Trap::NullFunction.into()),
                    None => operand,
                };
                let callee = entry.checked_sub(1).ok_or(Trap::BadSignature)? as usize;
                let actual = signature(funcs, linked, callee)?;
                if actual != ty && !types::is_subtype_id(actual, ty) {
                    return Err(Trap::BadSignature.into());
                }
                if tail {
                    state.slide(base, params as usize)?;
                }
                if callee < imported {
                    host!(state.call_host(linked, callee), tail);
                } else if callee - imported < funcs.len() {
                    call!(callee - imported, tail);
                } else {
                    // A function of another instance that a table holds. The
                    // list is not borrowed while it runs.
                    let held = {
                        let foreign = linked
                            .foreign
                            .try_borrow()
                            .map_err(|_| Trap::Inconsistent)?;
                        foreign
                            .entries
                            .get(callee - imported - funcs.len())
                            .ok_or(Trap::Inconsistent)?
                            .0
                            .clone()
                    };
                    let mut request = state.call_function(&held)?;
                    if let Some(call) = &mut request {
                        call.slot = u32::try_from(callee).map_err(|_| Trap::Inconsistent)?;
                    }
                    host!(Ok::<_, Stop>(request), tail);
                }
            }
            Op::Drop => {
                state.pop()?;
            }
            Op::Select => {
                let condition = state.pop()? as u32;
                let second = state.pop()?;
                let first = state.pop()?;
                state.push(if condition != 0 { first } else { second });
            }
            Op::VectorHalf(bits) => state.push(bits),
            Op::Simd(op) => state.simd_op(op)?,
            Op::SimdLane { op, lane } => state.simd_lane(op, lane)?,
            Op::SimdLoad { op, offset } => state.simd_load(op, offset)?,
            Op::SimdStore { offset } => state.simd_store(offset)?,
            Op::SimdAccessLane {
                store,
                log2,
                lane,
                offset,
            } => state.simd_access_lane(store, log2, lane, offset)?,
            Op::VectorSelect => {
                let condition = state.pop()? as u32;
                let second = [state.pop()?, state.pop()?];
                let first = [state.pop()?, state.pop()?];
                let [high, low] = if condition != 0 { first } else { second };
                state.push(low);
                state.push(high);
            }
            Op::LocalGet(index) => {
                let value = *state
                    .stack
                    .get(base + index as usize)
                    .ok_or(Trap::Inconsistent)?;
                state.push(value);
            }
            Op::LocalSet(index) => {
                let value = state.pop()?;
                *state
                    .stack
                    .get_mut(base + index as usize)
                    .ok_or(Trap::Inconsistent)? = value;
            }
            Op::LocalTee(index) => {
                let value = *state.stack.last().ok_or(Trap::Inconsistent)?;
                *state
                    .stack
                    .get_mut(base + index as usize)
                    .ok_or(Trap::Inconsistent)? = value;
            }
            Op::ImportedFunctionGlobal { index, write } => {
                let value = write.then(|| state.pop_function()).transpose()?;
                host!(Ok::<_, Stop>(Some(Request::access(
                    index,
                    RefAccess::Global(value)
                ))));
            }
            Op::GlobalGet(index, _) => {
                let value = state
                    .globals
                    .get(index as usize)
                    .ok_or(Trap::Inconsistent)?
                    .get();
                state.push(value);
            }
            Op::VectorGlobalGet(index) => {
                let index = index as usize;
                let low = state.globals.get(index).ok_or(Trap::Inconsistent)?.get();
                let high = state.global_highs.get(index).and_then(Option::as_ref);
                let high = high.ok_or(Trap::Inconsistent)?.get();
                state.push(low);
                state.push(high);
            }
            Op::VectorGlobalSet(index) => {
                let index = index as usize;
                let high = state.pop()?;
                let low = state.pop()?;
                let cell = state.global_highs.get(index).and_then(Option::as_ref);
                cell.ok_or(Trap::Inconsistent)?.set(high);
                state.globals.get(index).ok_or(Trap::Inconsistent)?.set(low);
            }
            Op::GlobalSet(index, _) => {
                let value = state.pop()?;
                state
                    .globals
                    .get(index as usize)
                    .ok_or(Trap::Inconsistent)?
                    .set(value);
            }
            Op::Load { op, offset } => state.load_op(op, offset)?,
            Op::Store { op, offset } => state.store_op(op, offset)?,
            Op::MemorySize { .. } => state.memory_size()?,
            Op::MemoryGrow => state.memory_grow()?,
            Op::MemoryInit(segment) => state.memory_init(segment)?,
            Op::DataDrop(segment) => {
                let mut segments = state
                    .data
                    .try_borrow_mut()
                    .map_err(|_| Trap::Inconsistent)?;
                *segments
                    .get_mut(segment as usize)
                    .ok_or(Trap::Inconsistent)? = Vec::new();
            }
            Op::MemoryCopy => state.memory_copy()?,
            Op::MemoryFill => state.memory_fill()?,
            Op::TableGet(table) if linked.vm_table(table) => {
                let index = state.pop()? as u32;
                host!(Ok::<_, Stop>(Some(Request::access(
                    table,
                    RefAccess::Get(index)
                ))));
            }
            Op::TableSet(table) if linked.vm_table(table) => {
                let value = state.pop_function()?;
                let index = state.pop()? as u32;
                host!(Ok::<_, Stop>(Some(Request::access(
                    table,
                    RefAccess::Set { index, value }
                ))));
            }
            Op::TableGrow(table) if linked.vm_table(table) => {
                let delta = state.pop()? as u32;
                let value = state.pop_function()?;
                host!(Ok::<_, Stop>(Some(Request::access(
                    table,
                    RefAccess::Grow { delta, value }
                ))));
            }
            Op::TableFill(table) if linked.vm_table(table) => {
                let count = state.pop()? as u32;
                let value = state.pop_function()?;
                let index = state.pop()? as u32;
                host!(Ok::<_, Stop>(Some(Request::access(
                    table,
                    RefAccess::Fill {
                        index,
                        count,
                        value
                    }
                ))));
            }
            Op::TableGet(table) => state.table_get(table)?,
            Op::TableSet(table) => state.table_set(table)?,
            Op::TableSize { table, .. } => state.table_size(table)?,
            Op::TableGrow(table) => state.table_grow(table)?,
            Op::TableFill(table) => state.table_fill(table)?,
            Op::TableCopy {
                destination,
                source,
            } if destination != source
                && (linked.vm_table(destination) || linked.vm_table(source)) =>
            {
                host!(state.vm_bulk(linked, destination, BulkSource::Table(source)));
            }
            Op::TableInit { element, table } if linked.vm_table(table) => {
                host!(state.vm_bulk(linked, table, BulkSource::Element(element)));
            }
            Op::TableCopy {
                destination,
                source,
            } => state.table_copy(destination, source)?,
            Op::TableInit { element, table } => state.table_init(element, table)?,
            Op::ElemDrop(element) => {
                let mut segments = state
                    .elems
                    .try_borrow_mut()
                    .map_err(|_| Trap::Inconsistent)?;
                *segments
                    .get_mut(element as usize)
                    .ok_or(Trap::Inconsistent)? = Vec::new();
            }
            Op::BrOnNull { branch, non_null } => {
                let value = state.pop()?;
                let present = value != super::NULL_REF;
                if present {
                    state.push(value);
                }
                if present == non_null {
                    branch!(branch);
                }
            }
            Op::RefNonNull => {
                if *state.stack.last().ok_or(Trap::Inconsistent)? == super::NULL_REF {
                    return Err(Trap::NullAssertion.into());
                }
            }
            Op::TypeCheck {
                heap,
                nullable,
                cast,
            } => {
                let value = state.pop()?;
                let matches = matches_heap(funcs, linked, state, value, heap, nullable)?;
                if !cast {
                    state.push(u64::from(matches));
                } else if matches {
                    state.push(value);
                } else if value == super::NULL_REF
                    && matches!(
                        heap,
                        Heap::FuncType(_) | Heap::Gc(GcHeap::StructType(_) | GcHeap::ArrayType(_))
                    )
                {
                    // The engine words a null cast to a defined type as an access.
                    return Err(Trap::NullCast.into());
                } else {
                    return Err(Trap::CastFailure.into());
                }
            }
            Op::BrOnCast {
                branch,
                heap,
                nullable,
                fail,
            } => {
                let value = *state.stack.last().ok_or(Trap::Inconsistent)?;
                if matches_heap(funcs, linked, state, value, heap, nullable)? != fail {
                    branch!(branch);
                }
            }
            Op::RefEq => {
                let (second, first) = (state.pop()?, state.pop()?);
                state.push(u64::from(first == second));
            }
            Op::RefI31 => {
                let value = state.pop()? as u32;
                state.push(gc::i31_slot(value));
            }
            Op::I31Get { signed } => {
                let bits = state.pop()?;
                let handle = gc::handle(bits).ok_or(Trap::NullI31Get)?;
                let value = handle & (gc::I31 - 1);
                state.push(u64::from(if signed {
                    ((value << 1) as i32 >> 1) as u32
                } else {
                    value
                }));
            }
            Op::Gc(op) if op.needs_embedding() => {
                state.tick()?;
                host!(state.gc_request(op).map_err(Stop::from));
            }
            Op::Gc(op) => state.gc_op(op)?,
            Op::Atomic { atomic, offset } => {
                host!(state.atomic_op(atomic, offset).map_err(Stop::from));
            }
            Op::RefIsNull => {
                let value = state.pop()?;
                state.push(u64::from(value == super::NULL_REF));
            }
            // Address calculations frequently alternate constants with an
            // add, mask or shift. Neither instruction ticks fuel or can
            // suspend. Preserve the original PCs for branches and tier-up.
            Op::Number(value, crate::wasm_module::ValueType::I32) if tier.is_none() => {
                if let Some(Op::Numeric(op)) = func.code.get(pc)
                    && let Some(lhs) = state.stack.last_mut()
                    && let Some(result) = numeric::i32_arithmetic(*op, *lhs as u32, value as u32)
                {
                    *lhs = result;
                    pc += 1;
                } else {
                    state.push(value);
                }
            }
            Op::Const(value) | Op::Number(value, _) => state.push(value),
            Op::Numeric(op) => numeric::execute(op, &mut state.stack)?,
            Op::TruncSat(op) => numeric::truncate_saturating(op, &mut state.stack)?,
            Op::Wide(op) => numeric::wide(op, &mut state.stack)?,
            Op::SelectMemory(index) => state.select_memory(index)?,
            Op::MemoryCopyBetween {
                destination,
                source,
            } => state.memory_copy_between(destination, source)?,
            Op::Narrow {
                depth,
                bound,
                offset,
            } => state.narrow(depth, bound, offset)?,
            Op::Widen => {
                let top = state.pop()?;
                state.push(i64::from(top as u32 as i32) as u64);
            }
        }
    }
}
