// SPDX-License-Identifier: BSD-3-Clause
//! The instruction loop and the machine state it runs on.
//!
//! Calls do not recurse on the host stack: the callee's frame is pushed onto
//! an explicit frame list and the loop carries on, so wasm recursion depth is
//! bounded by [`Limits`](super::Limits) alone. The operand stack is one
//! `Vec<u64>` holding, for each frame, its parameters, its locals and then its
//! operands.

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use super::compile::{Branch, Func, Op};
use super::host::{Caller, HostError, Linked};
use super::shared::Memory;
use super::{Trap, Value, numeric};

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

/// The size of a WebAssembly page.
pub(super) const PAGE_SIZE: usize = 65536;

/// The largest memory a 32-bit memory can have, in pages.
pub(super) const MAX_PAGES: usize = 65536;

/// A suspended caller.
#[derive(Clone, Copy)]
struct Frame {
    func: usize,
    pc: usize,
    base: usize,
    sp0: usize,
}

/// Everything an instance can change.
pub(super) struct State {
    stack: Vec<u64>,
    frames: Vec<Frame>,
    /// The linear memory, shared with whoever else holds the handle.
    pub memory: Memory,
    /// The most pages this instance will grow the memory to, whatever the
    /// memory itself allows: the configured limit.
    pub page_limit: usize,
    /// Every global, imported ones first; a handle may be shared.
    pub globals: Vec<Rc<Cell<u64>>>,
    /// The entries of each table, as reference slots (see
    /// [`NULL_REF`](super::NULL_REF)).
    pub tables: Vec<Vec<u64>>,
    /// The most entries each table may reach.
    pub table_max: Vec<usize>,
    /// Element segments by index as reference slots; an active, declarative
    /// or dropped one is empty.
    pub elems: Vec<Vec<u64>>,
    /// Data segments by index; an active or dropped one is empty.
    pub data: Vec<Vec<u8>>,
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
            memory: Memory::none(),
            page_limit: 0,
            globals: Vec::new(),
            tables: Vec::new(),
            table_max: Vec::new(),
            elems: Vec::new(),
            data: Vec::new(),
            fuel: u64::MAX,
            max_depth,
            max_slots,
        }
    }

    fn pop(&mut self) -> Result<u64, Trap> {
        self.stack.pop().ok_or(Trap::Inconsistent)
    }

    fn push(&mut self, value: u64) {
        self.stack.push(value);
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
        let len = self.stack.len();
        let keep = branch.keep as usize;
        let to = sp0.saturating_add(branch.height as usize);
        let from = len.checked_sub(keep).ok_or(Trap::Inconsistent)?;
        if from < to {
            return Err(Trap::Inconsistent);
        }
        if from != to {
            self.stack.copy_within(from..len, to);
            self.stack.truncate(to + keep);
        }
        Ok(())
    }

    /// Calls the host function behind import `import` with the arguments on
    /// top of the stack, and pushes its results.
    fn call_host(&mut self, linked: &mut Linked, import: usize) -> Result<(), Stop> {
        let slot = *linked.slots.get(import).ok_or(Trap::Inconsistent)?;
        let host = linked.hosts.get_mut(slot).ok_or(Trap::Inconsistent)?;
        self.tick()?;
        let base = self
            .stack
            .len()
            .checked_sub(host.params.len())
            .ok_or(Trap::Inconsistent)?;
        let mut args = Vec::with_capacity(host.params.len());
        for (&bits, &ty) in self
            .stack
            .get(base..)
            .ok_or(Trap::Inconsistent)?
            .iter()
            .zip(&host.params)
        {
            args.push(Value::from_bits(ty, bits).ok_or(Trap::Inconsistent)?);
        }
        self.stack.truncate(base);
        let results = {
            let mut caller = Caller {
                memory: &self.memory,
            };
            (host.call)(&mut caller, &args).map_err(Stop::Host)?
        };
        let matches = results.len() == host.results.len()
            && results
                .iter()
                .zip(&host.results)
                .all(|(value, &ty)| value.ty() == ty);
        if !matches {
            return Err(Stop::Host(HostError::bad_results(format!(
                "the host function returned {} values where {} of the declared types were expected",
                results.len(),
                host.results.len()
            ))));
        }
        self.stack.extend(results.iter().map(|value| value.bits()));
        Ok(())
    }

    // ----- memory -----

    fn access(len: usize, base: u32, offset: u32, size: usize) -> Result<Range<usize>, Trap> {
        let start = u64::from(base) + u64::from(offset);
        let start = usize::try_from(start).map_err(|_| Trap::OutOfBoundsMemory)?;
        let end = start.checked_add(size).ok_or(Trap::OutOfBoundsMemory)?;
        if end > len {
            return Err(Trap::OutOfBoundsMemory);
        }
        Ok(start..end)
    }

    fn load<const N: usize>(&self, base: u32, offset: u32) -> Result<[u8; N], Trap> {
        let data = self.memory.lock()?;
        let range = Self::access(data.bytes.len(), base, offset, N)?;
        data.bytes
            .get(range)
            .and_then(|bytes| <[u8; N]>::try_from(bytes).ok())
            .ok_or(Trap::Inconsistent)
    }

    fn store<const N: usize>(
        &mut self,
        base: u32,
        offset: u32,
        bytes: [u8; N],
    ) -> Result<(), Trap> {
        let mut data = self.memory.lock()?;
        let range = Self::access(data.bytes.len(), base, offset, N)?;
        match data.bytes.get_mut(range) {
            Some(target) if target.len() == N => {
                target.copy_from_slice(&bytes);
                Ok(())
            }
            _ => Err(Trap::Inconsistent),
        }
    }

    fn load_op(&mut self, op: u8, offset: u32) -> Result<(), Trap> {
        let base = self.pop()? as u32;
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
        self.push(value);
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
            .lock()?
            .grow(delta, self.page_limit)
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
        let data = self.data.get(segment as usize).ok_or(Trap::Inconsistent)?;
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

    fn table(&self, table: u32) -> Result<&Vec<u64>, Trap> {
        self.tables.get(table as usize).ok_or(Trap::Inconsistent)
    }

    fn table_mut(&mut self, table: u32) -> Result<&mut Vec<u64>, Trap> {
        self.tables
            .get_mut(table as usize)
            .ok_or(Trap::Inconsistent)
    }

    fn table_get(&mut self, table: u32) -> Result<(), Trap> {
        let index = self.pop()? as u32;
        let entry = *self
            .table(table)?
            .get(index as usize)
            .ok_or(Trap::OutOfBoundsTable)?;
        self.push(entry);
        Ok(())
    }

    fn table_set(&mut self, table: u32) -> Result<(), Trap> {
        let value = self.pop()?;
        let index = self.pop()? as u32;
        *self
            .table_mut(table)?
            .get_mut(index as usize)
            .ok_or(Trap::OutOfBoundsTable)? = value;
        Ok(())
    }

    fn table_size(&mut self, table: u32) -> Result<(), Trap> {
        let size = self.table(table)?.len();
        self.push(size as u64);
        Ok(())
    }

    fn table_grow(&mut self, table: u32) -> Result<(), Trap> {
        let delta = self.pop()? as u32;
        let fill = self.pop()?;
        let max = *self
            .table_max
            .get(table as usize)
            .ok_or(Trap::Inconsistent)?;
        let entries = self.table_mut(table)?;
        let old = entries.len();
        let new = old.saturating_add(delta as usize);
        let result = if delta > i32::MAX as u32
            || new > max
            || entries.try_reserve_exact(new - old).is_err()
        {
            u32::MAX
        } else {
            entries.resize(new, fill);
            old as u32
        };
        self.push(u64::from(result));
        Ok(())
    }

    fn table_fill(&mut self, table: u32) -> Result<(), Trap> {
        let count = self.pop()? as u32;
        let value = self.pop()?;
        let start = self.pop()? as u32;
        let entries = self.table_mut(table)?;
        let range = Self::table_range(entries.len(), start, count)?;
        if let Some(slots) = entries.get_mut(range) {
            slots.fill(value);
        }
        Ok(())
    }

    fn table_copy(&mut self, destination: u32, source: u32) -> Result<(), Trap> {
        let count = self.pop()? as u32;
        let from = self.pop()? as u32;
        let to = self.pop()? as u32;
        let from = Self::table_range(self.table(source)?.len(), from, count)?;
        let to = Self::table_range(self.table(destination)?.len(), to, count)?;
        if destination == source {
            self.table_mut(destination)?.copy_within(from, to.start);
        } else {
            let slots = self
                .table(source)?
                .get(from)
                .ok_or(Trap::Inconsistent)?
                .to_vec();
            self.table_mut(destination)?
                .get_mut(to)
                .ok_or(Trap::Inconsistent)?
                .copy_from_slice(&slots);
        }
        Ok(())
    }

    fn table_init(&mut self, element: u32, table: u32) -> Result<(), Trap> {
        let count = self.pop()? as u32;
        let from = self.pop()? as u32;
        let to = self.pop()? as u32;
        let segment = self.elems.get(element as usize).ok_or(Trap::Inconsistent)?;
        let to = Self::table_range(self.table(table)?.len(), to, count)?;
        let from = Self::table_range(segment.len(), from, count)?;
        let slots = segment.get(from).ok_or(Trap::Inconsistent)?.to_vec();
        self.table_mut(table)?
            .get_mut(to)
            .ok_or(Trap::Inconsistent)?
            .copy_from_slice(&slots);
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
    linked: &mut Linked,
    state: &mut State,
    function: usize,
    args: &[u64],
) -> Result<Vec<u64>, Stop> {
    let imported = linked.slots.len();
    state.stack.clear();
    state.frames.clear();
    state.stack.extend_from_slice(args);
    if function < imported {
        state.call_host(linked, function)?;
        return Ok(std::mem::take(&mut state.stack));
    }
    let function = function - imported;
    let mut func_index = function;
    let mut func = funcs.get(function).ok_or(Trap::Inconsistent)?;
    let (mut base, mut sp0) = state.enter(func)?;
    let mut pc = 0usize;

    // Opens a call to `$callee`, saving the current frame.
    macro_rules! call {
        ($callee:expr) => {{
            let callee: usize = $callee;
            let next = funcs.get(callee).ok_or(Trap::Inconsistent)?;
            if state.frames.len() + 1 >= state.max_depth {
                return Err(Trap::StackOverflow.into());
            }
            state.frames.push(Frame {
                func: func_index,
                pc,
                base,
                sp0,
            });
            (base, sp0) = state.enter(next)?;
            func = next;
            func_index = callee;
            pc = 0;
        }};
    }

    // Takes `$branch`, spending fuel when it goes backwards.
    macro_rules! branch {
        ($branch:expr) => {{
            let branch: Branch = $branch;
            if (branch.target as usize) < pc {
                state.tick()?;
            }
            state.unwind(sp0, branch)?;
            pc = branch.target as usize;
        }};
    }

    loop {
        let op = *func.code.get(pc).ok_or(Trap::Inconsistent)?;
        pc += 1;
        match op {
            Op::Unreachable => return Err(Trap::Unreachable.into()),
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
                let results = func.results as usize;
                let len = state.stack.len();
                let from = len.checked_sub(results).ok_or(Trap::Inconsistent)?;
                if from < base {
                    return Err(Trap::Inconsistent.into());
                }
                state.stack.copy_within(from..len, base);
                state.stack.truncate(base + results);
                match state.frames.pop() {
                    None => return Ok(std::mem::take(&mut state.stack)),
                    Some(frame) => {
                        func_index = frame.func;
                        func = funcs.get(func_index).ok_or(Trap::Inconsistent)?;
                        pc = frame.pc;
                        base = frame.base;
                        sp0 = frame.sp0;
                    }
                }
            }
            Op::Call(callee) => call!(callee as usize),
            Op::CallHost(import) => state.call_host(linked, import as usize)?,
            Op::CallIndirect { ty, table } => {
                let index = state.pop()? as u32;
                let entry = state
                    .tables
                    .get(table as usize)
                    .and_then(|entries| entries.get(index as usize))
                    .copied()
                    .ok_or(Trap::OutOfBoundsCallIndirect)?;
                let callee = match entry {
                    super::NULL_REF => return Err(Trap::BadSignature.into()),
                    slot => (slot - 1) as usize,
                };
                if callee < imported {
                    if linked.type_ids.get(callee) != Some(&ty) {
                        return Err(Trap::BadSignature.into());
                    }
                    state.call_host(linked, callee)?;
                } else {
                    if funcs.get(callee - imported).map(|f| f.type_id) != Some(ty) {
                        return Err(Trap::BadSignature.into());
                    }
                    call!(callee - imported);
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
            Op::GlobalGet(index) => {
                let value = state
                    .globals
                    .get(index as usize)
                    .ok_or(Trap::Inconsistent)?
                    .get();
                state.push(value);
            }
            Op::GlobalSet(index) => {
                let value = state.pop()?;
                state
                    .globals
                    .get(index as usize)
                    .ok_or(Trap::Inconsistent)?
                    .set(value);
            }
            Op::Load { op, offset } => state.load_op(op, offset)?,
            Op::Store { op, offset } => state.store_op(op, offset)?,
            Op::MemorySize => state.memory_size()?,
            Op::MemoryGrow => state.memory_grow()?,
            Op::MemoryInit(segment) => state.memory_init(segment)?,
            Op::DataDrop(segment) => {
                let data = state
                    .data
                    .get_mut(segment as usize)
                    .ok_or(Trap::Inconsistent)?;
                *data = Vec::new();
            }
            Op::MemoryCopy => state.memory_copy()?,
            Op::MemoryFill => state.memory_fill()?,
            Op::TableGet(table) => state.table_get(table)?,
            Op::TableSet(table) => state.table_set(table)?,
            Op::TableSize(table) => state.table_size(table)?,
            Op::TableGrow(table) => state.table_grow(table)?,
            Op::TableFill(table) => state.table_fill(table)?,
            Op::TableCopy {
                destination,
                source,
            } => state.table_copy(destination, source)?,
            Op::TableInit { element, table } => state.table_init(element, table)?,
            Op::ElemDrop(element) => {
                *state
                    .elems
                    .get_mut(element as usize)
                    .ok_or(Trap::Inconsistent)? = Vec::new();
            }
            Op::RefIsNull => {
                let value = state.pop()?;
                state.push(u64::from(value == super::NULL_REF));
            }
            Op::Const(value) => state.push(value),
            Op::Numeric(op) => numeric::execute(op, &mut state.stack)?,
            Op::TruncSat(op) => numeric::truncate_saturating(op, &mut state.stack)?,
        }
    }
}
