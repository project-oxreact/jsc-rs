// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/b3/B3Value.h        (Copyright (C) 2015-2023 Apple Inc.)
//   Source/JavaScriptCore/b3/B3Kind.h         (Copyright (C) 2016-2019 Apple Inc.)
//   Source/JavaScriptCore/b3/B3Opcode.h       (Copyright (C) 2015-2017 Apple Inc.)
//   Source/JavaScriptCore/b3/B3Type.h         (Copyright (C) 2015-2016 Apple Inc.)
//   Source/JavaScriptCore/b3/B3Origin.h        (Copyright (C) 2015 Apple Inc.)
//   Source/JavaScriptCore/b3/B3ArgumentRegValue.h (Copyright (C) 2015-2016 Apple Inc.)
//   Source/JavaScriptCore/b3/B3BasicBlock.h   (Copyright (C) 2015-2023 Apple Inc.)
//   Source/JavaScriptCore/b3/B3Effects.h      (Copyright (C) 2015-2017 Apple Inc.)
//   Source/JavaScriptCore/b3/B3UpsilonValue.h (Copyright (C) 2015-2016 Apple Inc.)
//   Source/JavaScriptCore/b3/B3PatchpointValue.h (Copyright (C) 2015-2016 Apple Inc.)
//   Source/JavaScriptCore/jit/Reg.h            (Copyright (C) 2014-2019 Apple Inc.)
//   Source/WTF/wtf/GraphOrdering.h             (Copyright (C) 2026 Apple Inc.)
// See src/b3/WEBKIT-LICENSES for the complete original notices.

//! Core B3 scalar SSA value representation: types, kinds, origins, registers
//! and the value payload, mirroring the pinned `b3/B3Value.h`, `B3Kind.h`,
//! `B3Opcode.h`, `B3Type.h`, `B3Origin.h`, `B3ArgumentRegValue.h` and
//! `jit/Reg.h`.
//!
//! Scope is deliberately minimal and straight-line: scalar constants,
//! argument-register values, binary integer arithmetic, `Identity` and
//! `Return`. Values live in a [`Procedure`](super::procedure::Procedure)
//! arena and carry a stable [`ValueId`] (the pinned `Value::m_index`) plus
//! a [`BlockId`] handle to their owning basic block (the pinned
//! `BasicBlock::m_index`). No control flow, no machine code.

use std::num::NonZeroU32;
use std::sync::atomic::{AtomicU32, Ordering};

/// Monotonic non-zero identity of a [`Procedure`](super::procedure::Procedure),
/// used to reject foreign handles and stale cross-procedure analyses even when
/// raw block/value indices happen to overlap.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ProcedureId(NonZeroU32);

impl ProcedureId {
    /// Allocate the next unique non-zero procedure identity.
    pub(crate) fn next() -> ProcedureId {
        static NEXT_ID: AtomicU32 = AtomicU32::new(1);
        loop {
            let raw = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            if let Some(nz) = NonZeroU32::new(raw) {
                return ProcedureId(nz);
            }
        }
    }

    pub const fn raw(self) -> u32 {
        self.0.get()
    }
}

/// Explicit work limit for iterative B3 analysis and optimization passes so
/// untrusted or pathological graphs terminate deterministically with
/// [`ValueError::BudgetExceeded`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WorkBudget {
    pub max_steps: usize,
}

impl WorkBudget {
    pub const DEFAULT: WorkBudget = WorkBudget { max_steps: 250_000 };

    pub const fn new(max_steps: usize) -> WorkBudget {
        WorkBudget { max_steps }
    }

    pub(crate) const fn tracker(self, pass: &'static str) -> BudgetTracker {
        BudgetTracker {
            pass,
            limit: self.max_steps,
            used: 0,
        }
    }
}

impl Default for WorkBudget {
    fn default() -> WorkBudget {
        WorkBudget::DEFAULT
    }
}

/// Internal step counter enforcing a [`WorkBudget`].
#[derive(Clone, Copy, Debug)]
pub(crate) struct BudgetTracker {
    pass: &'static str,
    limit: usize,
    used: usize,
}

impl BudgetTracker {
    pub(crate) fn tick(&mut self) -> Result<(), ValueError> {
        if self.used >= self.limit {
            return Err(ValueError::BudgetExceeded {
                pass: self.pass,
                limit: self.limit,
            });
        }
        self.used += 1;
        Ok(())
    }
}

/// B3 value type, from `b3/B3Type.h` (`TypeKind` with indexed `Tuple`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Type {
    Void,
    Int32,
    Int64,
    Float,
    Double,
    Tuple(u32),
}

impl Type {
    /// `Type::isInt()`.
    pub const fn is_int(self) -> bool {
        matches!(self, Type::Int32 | Type::Int64)
    }

    /// `Type::isFloat()`.
    pub const fn is_float(self) -> bool {
        matches!(self, Type::Float | Type::Double)
    }

    /// `Type::isNumeric()`: scalar integer or floating-point value.
    pub const fn is_numeric(self) -> bool {
        self.is_int() || self.is_float()
    }

    /// `Type::isTuple()`.
    pub const fn is_tuple(self) -> bool {
        matches!(self, Type::Tuple(_))
    }

    /// Tuple table index into `Procedure::tuples()`, or `None` for non-tuples.
    pub const fn tuple_index(self) -> Option<u32> {
        match self {
            Type::Tuple(idx) => Some(idx),
            _ => None,
        }
    }

    /// `pointerType()` in `B3Type.h`: pointers are Int64.
    pub const fn pointer_type() -> Type {
        Type::Int64
    }
}

/// A bytecode origin, the DFG-origin shape used by bytecode-generated B3
/// (`DFG::Node::bytecodeIndex` packed into `B3::Origin`). `None` is the
/// pinned invalid/empty origin.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Origin {
    bytecode_index: Option<u32>,
}

impl Origin {
    /// The pinned default (invalid) origin.
    pub const NONE: Origin = Origin {
        bytecode_index: None,
    };

    /// An origin pointing at a bytecode instruction index.
    pub const fn bytecode(bytecode_index: u32) -> Origin {
        Origin {
            bytecode_index: Some(bytecode_index),
        }
    }

    /// `Some(index)` for a bytecode origin, `None` for the invalid origin.
    pub const fn bytecode_index(self) -> Option<u32> {
        self.bytecode_index
    }
}

/// The scalar opcodes in scope, from `b3/B3Opcode.h`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Opcode {
    Const32,
    Const64,
    ConstDouble,
    ConstFloat,
    ArgumentReg,
    FramePointer,
    Nop,
    Identity,
    Opaque,
    Depend,
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    UDiv,
    UMod,
    MulHigh,
    UMulHigh,
    CheckAdd,
    CheckSub,
    CheckMul,
    Check,
    Shl,
    SShr,
    ZShr,
    RotR,
    RotL,
    Equal,
    NotEqual,
    LessThan,
    GreaterThan,
    LessEqual,
    GreaterEqual,
    Above,
    Below,
    AboveEqual,
    BelowEqual,
    EqualOrUnordered,
    Select,
    Trunc,
    ZExt32,
    SExt32,
    BitAnd,
    BitOr,
    BitXor,
    Clz,
    Ctz,
    Popcount,
    Neg,
    Abs,
    Sqrt,
    Ceil,
    Floor,
    FTrunc,
    FMin,
    FMax,
    FloatToDouble,
    DoubleToFloat,
    IToD,
    IToF,
    BitwiseCast,
    PurifyNaN,
    SExt8,
    SExt16,
    SExt8To64,
    SExt16To64,
    Phi,
    Upsilon,
    Get,
    Set,
    Load,
    Store,
    Fence,
    BottomTuple,
    Extract,
    Patchpoint,
    Jump,
    Branch,
    Switch,
    EntrySwitch,
    Return,
    Oops,
}

impl Opcode {
    /// `isConstant(opcode)` for the opcodes in scope.
    pub const fn is_constant(self) -> bool {
        matches!(
            self,
            Opcode::Const32 | Opcode::Const64 | Opcode::ConstDouble | Opcode::ConstFloat
        )
    }

    /// `opcodeForConstant(type)`.
    pub fn for_constant_type(ty: Type) -> Option<Opcode> {
        match ty {
            Type::Int32 => Some(Opcode::Const32),
            Type::Int64 => Some(Opcode::Const64),
            Type::Float => Some(Opcode::ConstFloat),
            Type::Double => Some(Opcode::ConstDouble),
            Type::Void | Type::Tuple(_) => None,
        }
    }
}

/// `B3::Kind`: an opcode plus the chill bit. Per `B3Kind.h`, only `Div` and
/// `Mod` carry the chill bit (`Kind::hasIsChill`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Kind {
    opcode: Opcode,
    chill: bool,
}

impl Kind {
    pub const fn new(opcode: Opcode) -> Kind {
        Kind {
            opcode,
            chill: false,
        }
    }

    /// `chill(kind)`: the chill variant of Div/Mod. Panics for opcodes that
    /// cannot be chilled, mirroring `Kind::setIsChill`'s assert.
    pub fn chill(opcode: Opcode) -> Kind {
        match opcode {
            Opcode::Div | Opcode::Mod => Kind {
                opcode,
                chill: true,
            },
            _ => panic!("opcode {opcode:?} cannot be chilled"),
        }
    }

    pub const fn opcode(&self) -> Opcode {
        self.opcode
    }

    /// `Kind::hasIsChill()`.
    pub const fn has_is_chill(self) -> bool {
        matches!(self.opcode, Opcode::Div | Opcode::Mod)
    }

    /// `Kind::isChill()`.
    pub const fn is_chill(self) -> bool {
        self.chill
    }
}

/// A register, from `jit/Reg.h`. Only GPRs are in scope for scalar
/// `ArgumentReg` values (the pinned `ArgumentRegValue` types a GPR argument
/// as `pointerType()` = Int64).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Reg {
    index: u8,
}

/// Number of general-purpose registers addressable by a `Reg`.
pub const GPR_COUNT: u8 = 16;

impl Reg {
    /// `Reg::fromIndex` restricted to the GPR bank.
    pub const fn gpr(index: u8) -> Option<Reg> {
        if index < GPR_COUNT {
            Some(Reg { index })
        } else {
            None
        }
    }

    /// A block input of the WebAssembly tier. That tier reads inputs from a
    /// word array rather than from registers, so a block may have more of them
    /// than there are registers. Instruction selection refuses an index of
    /// [`GPR_COUNT`] or more.
    pub const fn slot(index: u8) -> Reg {
        Reg { index }
    }

    /// `Reg::isGPR()`: always true in this scalar-only port.
    pub const fn is_gpr(self) -> bool {
        true
    }

    /// The raw register index.
    pub const fn index(self) -> u8 {
        self.index
    }
}

/// A half-open abstract heap range (`B3::HeapRange`, from `B3HeapRange.h`).
/// `[begin, end)` is empty when `begin >= end`; `HeapRange::TOP` covers the
/// entire abstract heap.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct HeapRange {
    pub begin: u32,
    pub end: u32,
}

impl HeapRange {
    pub const EMPTY: HeapRange = HeapRange { begin: 0, end: 0 };
    pub const TOP: HeapRange = HeapRange {
        begin: 0,
        end: u32::MAX,
    };

    pub const fn new(begin: u32, end: u32) -> HeapRange {
        HeapRange { begin, end }
    }

    pub const fn is_empty(self) -> bool {
        self.begin >= self.end
    }

    pub const fn overlaps(self, other: HeapRange) -> bool {
        !self.is_empty() && !other.is_empty() && self.begin < other.end && other.begin < self.end
    }
}

/// Read mutability annotation for memory loads (`B3::Mutability`, from `B3Effects.h`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Mutability {
    #[default]
    Mutable,
    Immutable,
}

/// Side-effect summary for a B3 [`Value`], adapted from pinned
/// `Source/JavaScriptCore/b3/B3Effects.h`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Effects {
    pub terminal: bool,
    pub exits_sideways: bool,
    pub control_dependent: bool,
    pub reads_mutability: Mutability,
    pub writes_local_state: bool,
    pub reads_local_state: bool,
    pub reads_pinned: bool,
    pub writes_pinned: bool,
    pub fence: bool,
    pub reads: HeapRange,
    pub writes: HeapRange,
}

impl Effects {
    pub const fn none() -> Effects {
        Effects {
            terminal: false,
            exits_sideways: false,
            control_dependent: false,
            reads_mutability: Mutability::Mutable,
            writes_local_state: false,
            reads_local_state: false,
            reads_pinned: false,
            writes_pinned: false,
            fence: false,
            reads: HeapRange::EMPTY,
            writes: HeapRange::EMPTY,
        }
    }

    /// `Effects::forCall()`: default conservative effects for a `Patchpoint`.
    pub const fn for_call() -> Effects {
        Effects {
            terminal: false,
            exits_sideways: true,
            control_dependent: true,
            reads_mutability: Mutability::Mutable,
            writes_local_state: false,
            reads_local_state: false,
            reads_pinned: true,
            writes_pinned: true,
            fence: true,
            reads: HeapRange::TOP,
            writes: HeapRange::TOP,
        }
    }

    /// `Effects::forCheck()`: side-exit effect summary for `Check*` opcodes.
    pub const fn for_check() -> Effects {
        Effects {
            terminal: false,
            exits_sideways: true,
            control_dependent: false,
            reads_mutability: Mutability::Mutable,
            writes_local_state: false,
            reads_local_state: false,
            reads_pinned: false,
            writes_pinned: false,
            fence: false,
            reads: HeapRange::TOP,
            writes: HeapRange::EMPTY,
        }
    }

    pub const fn is_write(self) -> bool {
        self.writes_local_state || !self.writes.is_empty() || self.writes_pinned || self.fence
    }

    pub const fn is_trap_barrier(self) -> bool {
        self.exits_sideways || self.is_write()
    }

    pub const fn must_execute(self) -> bool {
        self.terminal || self.is_trap_barrier()
    }

    /// Conservative reordering interference check (`Effects::interferes`).
    pub const fn interferes(self, other: Effects) -> bool {
        if self.terminal || other.terminal {
            return true;
        }
        if self.fence && other.fence {
            return true;
        }
        if (self.exits_sideways && other.is_write())
            || (other.exits_sideways && self.is_write())
            || (self.exits_sideways && other.exits_sideways)
        {
            return true;
        }
        if (self.control_dependent && other.exits_sideways)
            || (other.control_dependent && self.exits_sideways)
        {
            return true;
        }
        if (self.writes_local_state && (other.reads_local_state || other.writes_local_state))
            || (other.writes_local_state && (self.reads_local_state || self.writes_local_state))
        {
            return true;
        }
        if (self.writes_pinned && (other.reads_pinned || other.writes_pinned))
            || (other.writes_pinned && (self.reads_pinned || self.writes_pinned))
        {
            return true;
        }
        self.writes.overlaps(other.reads)
            || other.writes.overlaps(self.reads)
            || self.writes.overlaps(other.writes)
    }
}

/// Metadata for a B3 `Patchpoint` value, adapted from pinned
/// `B3PatchpointValue.h` without host generator closures.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PatchpointMeta {
    pub tag: u32,
    pub effects: Effects,
    pub num_gp_scratch_registers: u8,
    pub num_fp_scratch_registers: u8,
}

impl PatchpointMeta {
    /// Default call-like patchpoint metadata (`Effects::for_call()`, 0 scratch regs).
    pub const fn call(tag: u32) -> PatchpointMeta {
        PatchpointMeta {
            tag,
            effects: Effects::for_call(),
            num_gp_scratch_registers: 0,
            num_fp_scratch_registers: 0,
        }
    }

    /// Custom-effect patchpoint metadata.
    pub const fn with_effects(
        tag: u32,
        effects: Effects,
        num_gp_scratch_registers: u8,
        num_fp_scratch_registers: u8,
    ) -> PatchpointMeta {
        PatchpointMeta {
            tag,
            effects,
            num_gp_scratch_registers,
            num_fp_scratch_registers,
        }
    }
}

/// Metadata for a B3 `Load` or `Store` memory operation, adapted from pinned
/// `Source/JavaScriptCore/b3/B3MemoryValue.h`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MemoryMeta {
    pub access_type: Type,
    pub offset: i32,
    pub range: HeapRange,
    pub fence_range: HeapRange,
    pub mutability: Mutability,
    pub control_dependent: bool,
    pub traps: bool,
}

impl MemoryMeta {
    /// Default load metadata (`control_dependent = true`, `Mutable`, non-fenced, non-trapping).
    pub const fn load(access_type: Type, offset: i32, range: HeapRange) -> MemoryMeta {
        MemoryMeta {
            access_type,
            offset,
            range,
            fence_range: HeapRange::EMPTY,
            mutability: Mutability::Mutable,
            control_dependent: true,
            traps: false,
        }
    }

    /// Default store metadata (`control_dependent = true`, non-fenced, non-trapping).
    pub const fn store(access_type: Type, offset: i32, range: HeapRange) -> MemoryMeta {
        MemoryMeta {
            access_type,
            offset,
            range,
            fence_range: HeapRange::EMPTY,
            mutability: Mutability::Mutable,
            control_dependent: true,
            traps: false,
        }
    }

    pub const fn with_fence_range(mut self, fence_range: HeapRange) -> MemoryMeta {
        self.fence_range = fence_range;
        self
    }

    pub const fn with_mutability(mut self, mutability: Mutability) -> MemoryMeta {
        self.mutability = mutability;
        self
    }

    pub const fn with_control_dependent(mut self, control_dependent: bool) -> MemoryMeta {
        self.control_dependent = control_dependent;
        self
    }

    pub const fn with_traps(mut self, traps: bool) -> MemoryMeta {
        self.traps = traps;
        self
    }

    pub const fn has_fence(self) -> bool {
        !self.fence_range.is_empty()
    }

    pub const fn access_byte_size(self) -> usize {
        match self.access_type {
            Type::Int32 | Type::Float => 4,
            Type::Int64 | Type::Double => 8,
            Type::Void | Type::Tuple(_) => 0,
        }
    }
}

/// The per-value payload, the data behind `Value::dumpMeta` and the
/// `Const*Value`/`ArgumentRegValue`/`UpsilonValue`/`MemoryValue`/`FenceValue`/
/// `ExtractValue`/`SwitchValue`/`PatchpointValue` members.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Payload {
    None,
    Const32(i32),
    Const64(i64),
    ConstDouble(f64),
    ConstFloat(f32),
    ArgumentReg(Reg),
    Phi(Type),
    Upsilon(Option<ValueId>),
    Variable { id: VariableId, ty: Type },
    Memory(MemoryMeta),
    Fence { read: HeapRange, write: HeapRange },
    BottomTuple(Type),
    Extract { index: u32, ty: Type },
    Switch(u32),
    Patchpoint { ty: Type, meta: PatchpointMeta },
}

/// One SSA value in the procedure arena. Mirrors the accessors of
/// `B3::Value`: `index()`, `kind()`, `origin()`, `type()`, `numChildren()`,
/// `child(i)`.
#[derive(Clone, Debug)]
pub struct Value {
    index: u32,
    kind: Kind,
    ty: Type,
    origin: Origin,
    children: Vec<ValueId>,
    payload: Payload,
}

impl Value {
    pub(crate) const fn new(
        index: u32,
        kind: Kind,
        ty: Type,
        origin: Origin,
        children: Vec<ValueId>,
        payload: Payload,
    ) -> Value {
        Value {
            index,
            kind,
            ty,
            origin,
            children,
            payload,
        }
    }

    /// `Value::index()`: the stable arena index, assigned once at insertion.
    pub const fn index(&self) -> u32 {
        self.index
    }

    /// `Value::kind()`.
    pub const fn kind(&self) -> Kind {
        self.kind
    }

    /// `Value::isFree()`: side-effect-free values that may be eliminated or
    /// reordered freely. The pinned set includes Nop (and the constants,
    /// Identity, Opaque); FramePointer is not free-listed upstream but is
    /// pure — it reads no B3 state — so this port reports it as pure via
    /// `is_pure` below while keeping `is_free` pinned-faithful.
    pub const fn is_free(&self) -> bool {
        matches!(
            self.kind.opcode(),
            Opcode::Const32
                | Opcode::Const64
                | Opcode::ConstDouble
                | Opcode::ConstFloat
                | Opcode::Identity
                | Opcode::Opaque
                | Opcode::Nop
        )
    }

    /// Pure (no reads of B3 state, no writes, no exits): FramePointer and Nop
    /// are pure in the pinned effects model — neither appears in any effect
    /// set, and `Effects` treats values with no reads/writes as pure.
    pub const fn is_pure(&self) -> bool {
        matches!(
            self.kind.opcode(),
            Opcode::FramePointer | Opcode::Nop | Opcode::Const32
        ) || self.is_free()
    }

    /// Full side-effect summary of this value, adapted from pinned
    /// `B3::Value::effects()` (`B3Value.cpp:constantEffectsForOpcode` +
    /// `effectsSlow()` for `Patchpoint`).
    pub const fn effects(&self) -> Effects {
        match self.kind.opcode() {
            Opcode::Div | Opcode::UDiv | Opcode::Mod | Opcode::UMod => {
                let mut e = Effects::none();
                e.control_dependent = true;
                e
            }
            Opcode::Check | Opcode::CheckAdd | Opcode::CheckSub | Opcode::CheckMul => {
                Effects::for_check()
            }
            Opcode::Upsilon | Opcode::Set => {
                let mut e = Effects::none();
                e.writes_local_state = true;
                e
            }
            Opcode::Phi | Opcode::Get => {
                let mut e = Effects::none();
                e.reads_local_state = true;
                e
            }
            Opcode::Load => match self.payload {
                Payload::Memory(meta) => {
                    let mut e = Effects::none();
                    e.reads = meta.range;
                    e.reads_mutability = meta.mutability;
                    e.control_dependent = meta.control_dependent;
                    if meta.has_fence() {
                        e.writes = meta.fence_range;
                        e.fence = true;
                    }
                    if meta.traps {
                        e.exits_sideways = true;
                        e.reads = HeapRange::TOP;
                    }
                    e
                }
                _ => Effects::for_call(),
            },
            Opcode::Store => match self.payload {
                Payload::Memory(meta) => {
                    let mut e = Effects::none();
                    e.writes = meta.range;
                    e.control_dependent = meta.control_dependent;
                    if meta.has_fence() {
                        e.reads = meta.fence_range;
                        e.fence = true;
                    }
                    if meta.traps {
                        e.exits_sideways = true;
                        e.reads = HeapRange::TOP;
                    }
                    e
                }
                _ => Effects::for_call(),
            },
            Opcode::Fence => match self.payload {
                Payload::Fence { read, write } => {
                    let mut e = Effects::none();
                    e.reads = read;
                    e.writes = write;
                    e.fence = true;
                    e
                }
                _ => Effects::for_call(),
            },
            Opcode::Jump
            | Opcode::Branch
            | Opcode::Switch
            | Opcode::EntrySwitch
            | Opcode::Return
            | Opcode::Oops => {
                let mut e = Effects::none();
                e.terminal = true;
                e
            }
            Opcode::Patchpoint => match self.payload {
                Payload::Patchpoint { meta, .. } => meta.effects,
                _ => Effects::for_call(),
            },
            _ => Effects::none(),
        }
    }

    /// `Value::mustExecute()`: whether this value cannot be eliminated even
    /// if its SSA result has zero uses.
    pub const fn must_execute(&self) -> bool {
        self.effects().must_execute()
    }

    /// Whether this value exits sideways (`Effects::exits_sideways`).
    pub const fn exits_sideways(&self) -> bool {
        self.effects().exits_sideways
    }

    /// Whether this value reads the whole heap after exiting (`exits_sideways`
    /// with non-empty `reads`).
    pub const fn reads_top_on_exit(&self) -> bool {
        let e = self.effects();
        e.exits_sideways && !e.reads.is_empty()
    }

    /// Whether this value carries the `controlDependent` effect: it must not
    /// be moved across control flow without proving guaranteed execution and
    /// trap safety.
    pub const fn control_dependent(&self) -> bool {
        self.effects().control_dependent
    }

    /// Whether this value is a terminal (`Effects::terminal`): control never
    /// falls through past it. Covers `Jump`, `Branch`, `Switch`, `EntrySwitch`,
    /// `Return`, and `Oops`.
    pub const fn is_terminal(&self) -> bool {
        matches!(
            self.kind.opcode(),
            Opcode::Jump
                | Opcode::Branch
                | Opcode::Switch
                | Opcode::EntrySwitch
                | Opcode::Return
                | Opcode::Oops
        )
    }

    /// `Value::returnsBool()`: comparison opcodes always return bool
    /// (Int32 0/1) in the pinned `Value::returnsBool`.
    pub const fn returns_bool(&self) -> bool {
        matches!(
            self.kind.opcode(),
            Opcode::Equal
                | Opcode::NotEqual
                | Opcode::LessThan
                | Opcode::GreaterThan
                | Opcode::LessEqual
                | Opcode::GreaterEqual
                | Opcode::Above
                | Opcode::Below
                | Opcode::AboveEqual
                | Opcode::BelowEqual
                | Opcode::EqualOrUnordered
        )
    }

    /// `Value::opcode()`.
    pub const fn opcode(&self) -> Opcode {
        self.kind.opcode()
    }

    /// `Value::type()`.
    pub const fn ty(&self) -> Type {
        self.ty
    }

    /// `Value::origin()`.
    pub const fn origin(&self) -> Origin {
        self.origin
    }

    /// Whether this value is opaque to folding: `Opaque` returns true and no
    /// constant fold may look through it (its child is never inspected by
    /// `fold_binary`). Mirrors `Value::returnsBool`'s role as a structural
    /// query in the pinned source, and the CSE rule that Opaque values have
    /// a non-empty ValueKey of their own but their child is not examined.
    pub const fn is_opaque(&self) -> bool {
        matches!(self.kind.opcode(), Opcode::Opaque)
    }

    /// `Value::numChildren()`.
    pub const fn num_children(&self) -> usize {
        self.children.len()
    }

    /// `Value::child(i)`.
    pub fn child(&self, i: usize) -> ValueId {
        self.children[i]
    }

    /// All children, in order.
    pub fn children(&self) -> &[ValueId] {
        &self.children
    }

    /// The payload (`m_value` / `m_reg`), or `None` for child-only values.
    pub const fn payload(&self) -> Payload {
        self.payload
    }

    pub fn as_const32(&self) -> Option<i32> {
        match self.payload {
            Payload::Const32(v) => Some(v),
            _ => None,
        }
    }

    pub fn as_const64(&self) -> Option<i64> {
        match self.payload {
            Payload::Const64(v) => Some(v),
            _ => None,
        }
    }

    pub fn as_const_double(&self) -> Option<f64> {
        match self.payload {
            Payload::ConstDouble(v) => Some(v),
            _ => None,
        }
    }

    pub fn as_const_float(&self) -> Option<f32> {
        match self.payload {
            Payload::ConstFloat(v) => Some(v),
            _ => None,
        }
    }

    pub fn as_argument_reg(&self) -> Option<Reg> {
        match self.payload {
            Payload::ArgumentReg(r) => Some(r),
            _ => None,
        }
    }

    /// Target `Phi` of an `Upsilon` value (`UpsilonValue::phi()`).
    pub fn as_upsilon_phi(&self) -> Option<ValueId> {
        match self.payload {
            Payload::Upsilon(phi) => phi,
            _ => None,
        }
    }

    /// Memory metadata of a `Load` or `Store` value (`MemoryValue`).
    pub fn as_memory(&self) -> Option<MemoryMeta> {
        match self.payload {
            Payload::Memory(meta) => Some(meta),
            _ => None,
        }
    }

    /// Fence `(read, write)` heap ranges of a `Fence` value (`FenceValue`).
    pub fn as_fence(&self) -> Option<(HeapRange, HeapRange)> {
        match self.payload {
            Payload::Fence { read, write } => Some((read, write)),
            _ => None,
        }
    }

    /// Element index of an `Extract` value (`ExtractValue::index()`).
    pub fn as_extract_index(&self) -> Option<u32> {
        match self.payload {
            Payload::Extract { index, .. } => Some(index),
            _ => None,
        }
    }

    /// Table index of a `Switch` value's case list in `Procedure`.
    pub fn as_switch_id(&self) -> Option<u32> {
        match self.payload {
            Payload::Switch(id) => Some(id),
            _ => None,
        }
    }

    /// Target `VariableId` of a `Get` or `Set` value (`VariableValue::variable()`).
    pub fn as_variable(&self) -> Option<VariableId> {
        match self.payload {
            Payload::Variable { id, .. } => Some(id),
            _ => None,
        }
    }

    /// Metadata of a `Patchpoint` value.
    pub fn as_patchpoint(&self) -> Option<PatchpointMeta> {
        match self.payload {
            Payload::Patchpoint { meta, .. } => Some(meta),
            _ => None,
        }
    }

    pub(crate) fn set_upsilon_phi(&mut self, phi: ValueId) {
        debug_assert_eq!(self.kind.opcode(), Opcode::Upsilon);
        self.payload = Payload::Upsilon(Some(phi));
    }

    pub(crate) fn replace_with_identity(&mut self, target: ValueId) {
        self.kind = Kind::new(Opcode::Identity);
        self.children.clear();
        self.children.push(target);
        self.payload = Payload::None;
    }

    pub(crate) fn replace_with_nop(&mut self) {
        self.kind = Kind::new(Opcode::Nop);
        self.ty = Type::Void;
        self.children.clear();
        self.payload = Payload::None;
    }

    pub(crate) fn replace_with_constant_payload(&mut self, opcode: Opcode, payload: Payload) {
        self.kind = Kind::new(opcode);
        self.children.clear();
        self.payload = payload;
    }

    pub(crate) fn replace_child(&mut self, index: usize, new_child: ValueId) {
        self.children[index] = new_child;
    }

    pub(crate) fn replace_kind_and_children(&mut self, kind: Kind, children: Vec<ValueId>) {
        self.kind = kind;
        self.children = children;
        self.payload = Payload::None;
    }

    pub(crate) fn set_memory_offset(&mut self, new_offset: i32) {
        if let Payload::Memory(meta) = &mut self.payload {
            meta.offset = new_offset;
        }
    }
}

/// A stable handle to a value in a [`Procedure`](super::procedure::Procedure),
/// the pinned `Value::m_index` surfaced as a pointer in C++. Minted handles
/// carry their owning [`ProcedureId`] so foreign same-index handles are
/// rejected; raw handles from [`ValueId::new`] remain bounds-checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ValueId {
    index: u32,
    proc_id: u32,
}

impl ValueId {
    /// Low-level construction from a raw index, like holding the C++
    /// `Value*`. Prefer the `Procedure::add_*` constructors; an
    /// out-of-range id is rejected when used, never dereferenced.
    pub const fn new(index: u32) -> ValueId {
        ValueId { index, proc_id: 0 }
    }

    pub(crate) const fn with_proc(index: u32, proc_id: ProcedureId) -> ValueId {
        ValueId {
            index,
            proc_id: proc_id.raw(),
        }
    }

    /// The arena index of the value.
    pub const fn index(&self) -> u32 {
        self.index
    }

    /// Owning procedure identity if minted by a [`Procedure`](super::procedure::Procedure).
    pub const fn proc_id(&self) -> Option<ProcedureId> {
        match NonZeroU32::new(self.proc_id) {
            Some(nz) => Some(ProcedureId(nz)),
            None => None,
        }
    }

    pub(crate) const fn belongs_to(self, proc_id: ProcedureId) -> bool {
        self.proc_id == 0 || self.proc_id == proc_id.raw()
    }
}

/// `WTF::GraphOrder` from `Source/WTF/wtf/GraphOrdering.h`: traversal
/// order for the iterative graph walks over procedure blocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GraphOrder {
    PreOrder,
    PostOrder,
}

/// A stable handle to a basic block in a [`Procedure`](super::procedure::Procedure),
/// the pinned `BasicBlock::m_index` surfaced as a pointer in C++. Minted
/// handles carry their owning [`ProcedureId`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BlockId {
    index: u32,
    proc_id: u32,
}

impl BlockId {
    /// Low-level construction from a raw index, like holding the C++
    /// `BasicBlock*`. Prefer [`Procedure::append_block`](super::procedure::Procedure::append_block);
    /// an out-of-range id is rejected when used as a block target.
    pub const fn new(index: u32) -> BlockId {
        BlockId { index, proc_id: 0 }
    }

    pub(crate) const fn with_proc(index: u32, proc_id: ProcedureId) -> BlockId {
        BlockId {
            index,
            proc_id: proc_id.raw(),
        }
    }

    /// The block's position in the procedure's block list.
    pub const fn index(&self) -> u32 {
        self.index
    }

    /// Owning procedure identity if minted by a [`Procedure`](super::procedure::Procedure).
    pub const fn proc_id(&self) -> Option<ProcedureId> {
        match NonZeroU32::new(self.proc_id) {
            Some(nz) => Some(ProcedureId(nz)),
            None => None,
        }
    }

    pub(crate) const fn belongs_to(self, proc_id: ProcedureId) -> bool {
        self.proc_id == 0 || self.proc_id == proc_id.raw()
    }
}

/// A stable handle to a B3 [`Variable`](super::procedure::Procedure::add_variable),
/// used by `Get` and `Set` before [`super::ssa::fix_ssa`] repairs them into
/// `Phi`/`Upsilon` SSA form.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct VariableId {
    index: u32,
    proc_id: u32,
}

impl VariableId {
    pub const fn new(index: u32) -> VariableId {
        VariableId { index, proc_id: 0 }
    }

    pub(crate) const fn with_proc(index: u32, proc_id: ProcedureId) -> VariableId {
        VariableId {
            index,
            proc_id: proc_id.raw(),
        }
    }

    pub const fn index(&self) -> u32 {
        self.index
    }

    pub const fn proc_id(&self) -> Option<ProcedureId> {
        match NonZeroU32::new(self.proc_id) {
            Some(nz) => Some(ProcedureId(nz)),
            None => None,
        }
    }

    pub(crate) const fn belongs_to(self, proc_id: ProcedureId) -> bool {
        self.proc_id == 0 || self.proc_id == proc_id.raw()
    }
}

/// Validation failure when constructing a value, the pinned
/// `Value::badKind` / constructor `RELEASE_ASSERT`s made explicit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ValueError {
    /// `numChildrenForKind` mismatch (`badKind`).
    BadChildCount { opcode: Opcode, num_args: usize },
    /// Type rule from `Value::typeFor` violated (e.g. mismatched binary
    /// operand types, chill on a non-Div/Mod opcode).
    BadType {
        opcode: Opcode,
        detail: &'static str,
    },
    /// Payload does not match the opcode (e.g. `Const32` value carrying a
    /// Const64 payload).
    BadPayload { opcode: Opcode },
    /// A value was appended to a block it does not belong to, or to two
    /// blocks (`BasicBlock::append` sets `value->owner`; duplicate
    /// ownership is rejected).
    DuplicateOwner { value: ValueId },
    /// Membership check failed: the value is not in the requested block.
    NotInBlock { value: ValueId, block: BlockId },
    /// A handle is out of bounds for this procedure: the block id is past
    /// `block_len()` or the value id is past `len()`. Bounds-only check —
    /// a same-index numeric id minted in another arena cannot be
    /// distinguished (the C++ `BasicBlock*`/`Value*` pointers are compared
    /// by identity, not by index).
    OutOfRange { id: HandleId },
    /// Terminal placement rule from B3Validate: a block's last value must
    /// have the terminal effect, and no earlier value may.
    BadTerminalPlacement {
        block: BlockId,
        detail: &'static str,
    },
    /// A control-flow edge names a block that is not in this procedure, or
    /// the terminal that should carry the edge is missing/misplaced
    /// (B3Validate: every successor must be in the procedure, and the
    /// terminal value's successors are the block's successors).
    BadEdge {
        block: BlockId,
        detail: &'static str,
    },
    /// A cached or snapshotted CFG analysis was computed against an earlier
    /// CFG epoch and is stale after a block, terminal, or edge mutation.
    StaleAnalysis {
        expected_epoch: u64,
        actual_epoch: u64,
    },
    /// Full B3 IR validation failure (SSA dominance of uses, Phi/Upsilon
    /// dominance or typing, Void child, effect boundaries, or orphan use).
    Validation {
        block: Option<BlockId>,
        value: Option<ValueId>,
        detail: &'static str,
    },
    /// An iterative analysis or optimization pass hit its explicit [`WorkBudget`].
    BudgetExceeded { pass: &'static str, limit: usize },
    /// An operation or lowering boundary encountered an explicitly unsupported
    /// opcode or unlowered IR construct.
    UnsupportedOpcode {
        opcode: Opcode,
        detail: &'static str,
    },
}

/// Which handle was out of bounds or foreign for a [`Procedure`](super::procedure::Procedure),
/// so an invalid id is reported instead of dereferenced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandleId {
    Value(ValueId),
    Block(BlockId),
    Variable(VariableId),
}

impl core::fmt::Display for ValueError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            ValueError::BadChildCount { opcode, num_args } => {
                write!(f, "bad kind {opcode:?} with {num_args} args")
            }
            ValueError::BadType { opcode, detail } => {
                write!(f, "bad type for {opcode:?}: {detail}")
            }
            ValueError::BadPayload { opcode } => {
                write!(f, "payload does not match opcode {opcode:?}")
            }
            ValueError::DuplicateOwner { value } => {
                write!(f, "value {value:?} already owned by another block")
            }
            ValueError::NotInBlock { value, block } => {
                write!(f, "value {value:?} is not a member of block {block:?}")
            }
            ValueError::OutOfRange { id } => match id {
                HandleId::Value(value) => write!(f, "value id {value:?} is not in this procedure"),
                HandleId::Block(block) => write!(f, "block id {block:?} is not in this procedure"),
                HandleId::Variable(var) => {
                    write!(f, "variable id {var:?} is not in this procedure")
                }
            },
            ValueError::BadTerminalPlacement { block, detail } => {
                write!(f, "bad terminal placement in block {block:?}: {detail}")
            }
            ValueError::BadEdge { block, detail } => {
                write!(f, "bad control-flow edge in block {block:?}: {detail}")
            }
            ValueError::StaleAnalysis {
                expected_epoch,
                actual_epoch,
            } => {
                write!(
                    f,
                    "stale CFG analysis: computed at epoch {expected_epoch}, procedure is at epoch {actual_epoch}"
                )
            }
            ValueError::Validation {
                block,
                value,
                detail,
            } => {
                write!(
                    f,
                    "B3 validation failed (block={block:?}, value={value:?}): {detail}"
                )
            }
            ValueError::BudgetExceeded { pass, limit } => {
                write!(f, "B3 pass {pass} exceeded work budget ({limit} steps)")
            }
            ValueError::UnsupportedOpcode { opcode, detail } => {
                write!(f, "unsupported B3 opcode {opcode:?}: {detail}")
            }
        }
    }
}

impl std::error::Error for ValueError {}

/// `Value::numChildrenForKind` for the opcodes in scope.
pub(crate) fn num_children_for_kind(kind: Kind, num_args: usize) -> Result<usize, ValueError> {
    let opcode = kind.opcode();
    // Return accepts zero or one child (pinned `case Return: return numArgs ?
    // One : Zero`); everything else in scope has a fixed count.
    let ok = match opcode {
        Opcode::Const32
        | Opcode::Const64
        | Opcode::ConstDouble
        | Opcode::ConstFloat
        | Opcode::ArgumentReg
        | Opcode::FramePointer
        | Opcode::Nop => num_args == 0,
        Opcode::Identity | Opcode::Opaque | Opcode::Depend => num_args == 1,
        Opcode::Add
        | Opcode::Sub
        | Opcode::Mul
        | Opcode::Div
        | Opcode::Mod
        | Opcode::UDiv
        | Opcode::UMod
        | Opcode::MulHigh
        | Opcode::UMulHigh => num_args == 2,
        // CheckValue(Kind, Origin, left, right): two children, like the
        // arithmetic ops it guards.
        Opcode::CheckAdd | Opcode::CheckSub | Opcode::CheckMul => num_args == 2,
        // Check(Kind, Origin, predicate): at least one child (the pinned
        // B3Validate requires numChildren >= 1); this scalar port takes
        // exactly the predicate.
        Opcode::Check => num_args >= 1,
        // Shifts and rotates are binary: value and (Int32) count.
        Opcode::Shl | Opcode::SShr | Opcode::ZShr | Opcode::RotR | Opcode::RotL => num_args == 2,
        // Comparisons are binary and always return Int32 (bool) per
        // Value::typeFor.
        Opcode::Equal
        | Opcode::NotEqual
        | Opcode::LessThan
        | Opcode::GreaterThan
        | Opcode::LessEqual
        | Opcode::GreaterEqual
        | Opcode::Above
        | Opcode::Below
        | Opcode::AboveEqual
        | Opcode::BelowEqual
        | Opcode::EqualOrUnordered => num_args == 2,
        // FMin/FMax are binary (pinned `return Two`).
        Opcode::FMin | Opcode::FMax => num_args == 2,
        // Select takes three children (pinned `case Select: return Three`).
        Opcode::Select => num_args == 3,
        // Conversions take exactly one child (pinned `case Trunc: ... return One`).
        Opcode::Trunc
        | Opcode::ZExt32
        | Opcode::SExt32
        | Opcode::SExt8To64
        | Opcode::SExt16To64 => num_args == 1,
        // Bitwise ops are binary like arithmetic (pinned `return Two`).
        Opcode::BitAnd | Opcode::BitOr | Opcode::BitXor => num_args == 2,
        // Clz (pinned), plus the local Ctz/Popcount extensions, and Neg, Abs,
        // Sqrt, Ceil, Floor, FTrunc, FloatToDouble, DoubleToFloat are unary
        // (pinned `return One`).
        Opcode::Clz
        | Opcode::Ctz
        | Opcode::Popcount
        | Opcode::Neg
        | Opcode::Abs
        | Opcode::Sqrt
        | Opcode::Ceil
        | Opcode::Floor
        | Opcode::FTrunc
        | Opcode::FloatToDouble
        | Opcode::DoubleToFloat
        | Opcode::IToD
        | Opcode::IToF
        | Opcode::BitwiseCast
        | Opcode::PurifyNaN
        | Opcode::SExt8
        | Opcode::SExt16 => num_args == 1,
        // Phi, Get, Fence, and BottomTuple are childless; Upsilon, Set, Load,
        // and Extract take 1 child; Store takes 2 children; Patchpoint is varargs.
        Opcode::Phi | Opcode::Get | Opcode::Fence | Opcode::BottomTuple => num_args == 0,
        Opcode::Upsilon | Opcode::Set | Opcode::Load | Opcode::Extract => num_args == 1,
        Opcode::Store => num_args == 2,
        Opcode::Patchpoint => true,
        Opcode::Return => num_args <= 1,
        // Jump, EntrySwitch, and Oops are childless; Branch and Switch take 1 Int child.
        Opcode::Jump | Opcode::EntrySwitch | Opcode::Oops => num_args == 0,
        Opcode::Branch | Opcode::Switch => num_args == 1,
    };
    if ok {
        Ok(num_args)
    } else {
        Err(ValueError::BadChildCount { opcode, num_args })
    }
}

/// `Value::typeFor` for the opcodes in scope, given the already-built
/// children. Arithmetic requires both operands to have the same non-Void
/// type, which is the pinned type rule (`Add` et al. return
/// `firstChild->type()`).
pub(crate) fn type_for(
    kind: Kind,
    children: &[Value],
    payload: Payload,
) -> Result<Type, ValueError> {
    let opcode = kind.opcode();
    if kind.is_chill() && !kind.has_is_chill() {
        return Err(ValueError::BadType {
            opcode,
            detail: "chill bit on a non-Div/Mod opcode",
        });
    }
    let ty = match opcode {
        Opcode::Const32 => {
            if !matches!(payload, Payload::Const32(_)) {
                return Err(ValueError::BadPayload { opcode });
            }
            Type::Int32
        }
        Opcode::Const64 => {
            if !matches!(payload, Payload::Const64(_)) {
                return Err(ValueError::BadPayload { opcode });
            }
            Type::Int64
        }
        Opcode::ConstDouble => {
            if !matches!(payload, Payload::ConstDouble(_)) {
                return Err(ValueError::BadPayload { opcode });
            }
            Type::Double
        }
        Opcode::ConstFloat => {
            if !matches!(payload, Payload::ConstFloat(_)) {
                return Err(ValueError::BadPayload { opcode });
            }
            Type::Float
        }
        Opcode::ArgumentReg => {
            match payload {
                Payload::ArgumentReg(reg) if reg.is_gpr() => {}
                _ => return Err(ValueError::BadPayload { opcode }),
            }
            // ArgumentRegValue(Origin, Reg) types a GPR as pointerType().
            Type::pointer_type()
        }
        // Identity and Opaque both take the child's type (pinned typeFor);
        // Opaque additionally requires a non-Void result (B3Validate).
        Opcode::Identity | Opcode::Opaque => {
            let child = children[0].ty;
            if child == Type::Void && opcode == Opcode::Opaque {
                return Err(ValueError::BadType {
                    opcode,
                    detail: "Opaque requires a non-Void child",
                });
            }
            child
        }
        // Depend: result type equals the phantom child's type, and the
        // pinned B3Validate additionally requires an Int result.
        Opcode::Depend => {
            let child = children[0].ty;
            if !child.is_int() {
                return Err(ValueError::BadType {
                    opcode,
                    detail: "Depend requires an Int phantom child",
                });
            }
            child
        }
        Opcode::Add
        | Opcode::Sub
        | Opcode::Mul
        | Opcode::Div
        | Opcode::Mod
        | Opcode::UDiv
        | Opcode::UMod
        | Opcode::MulHigh
        | Opcode::UMulHigh => {
            let first = children[0].ty;
            let second = children[1].ty;
            // UDiv/UMod/MulHigh/UMulHigh are the integer-only views; they
            // share the arithmetic shape but require Int operands and never
            // carry the chill bit (B3Validate: no extra bits).
            let int_only = matches!(
                opcode,
                Opcode::UDiv | Opcode::UMod | Opcode::MulHigh | Opcode::UMulHigh
            );
            if !first.is_numeric() || first != second || (int_only && !first.is_int()) {
                return Err(ValueError::BadType {
                    opcode,
                    detail: if int_only {
                        "UDiv/UMod/MulHigh/UMulHigh require two same-typed Int operands"
                    } else {
                        "binary arithmetic requires two operands of the same numeric type"
                    },
                });
            }
            first
        }
        // CheckValue: `ASSERT(type().isInt()); ASSERT(left->type() ==
        // right->type())`. The result type is the operand type (`typeFor`
        // returns firstChild->type() for CheckAdd/CheckSub/CheckMul).
        Opcode::CheckAdd | Opcode::CheckSub | Opcode::CheckMul => {
            let first = children[0].ty;
            let second = children[1].ty;
            if !first.is_int() || first != second {
                return Err(ValueError::BadType {
                    opcode,
                    detail: "CheckAdd/CheckSub/CheckMul require two Int operands of the same type",
                });
            }
            first
        }
        // Check: the side-exit predicate. B3Validate requires an Int
        // child(0); the pinned typeFor returns Void (Check is grouped with
        // Nop/Jump/Branch/... in the Void-returning tail).
        Opcode::Check => {
            let child = children[0].ty;
            if !child.is_int() {
                return Err(ValueError::BadType {
                    opcode,
                    detail: "Check requires an Int predicate child",
                });
            }
            Type::Void
        }
        // Shifts/rotates: `typeFor` returns firstChild->type(); the pinned
        // semantics require the value to be Int and the count to be Int32
        // (the count is masked with 31/63 at fold/lower time per
        // maskConstantShiftAmount).
        Opcode::Shl | Opcode::SShr | Opcode::ZShr | Opcode::RotR | Opcode::RotL => {
            let first = children[0].ty;
            let second = children[1].ty;
            if !first.is_int() || second != Type::Int32 {
                return Err(ValueError::BadType {
                    opcode,
                    detail: "shifts/rotates require an Int value and an Int32 count",
                });
            }
            first
        }
        // Comparisons: `typeFor` returns Int32 for every comparison opcode.
        // Per pinned `B3Validate.cpp`, Equal/NotEqual/LessThan/GreaterThan/
        // LessEqual/GreaterEqual accept two same-typed numeric (Int or Float)
        // operands, while unsigned Above/Below/AboveEqual/BelowEqual require
        // two same-typed Int operands.
        Opcode::Equal
        | Opcode::NotEqual
        | Opcode::LessThan
        | Opcode::GreaterThan
        | Opcode::LessEqual
        | Opcode::GreaterEqual => {
            let first = children[0].ty;
            let second = children[1].ty;
            if !first.is_numeric() || first != second {
                return Err(ValueError::BadType {
                    opcode,
                    detail: "ordered comparisons require two numeric operands of the same type",
                });
            }
            Type::Int32
        }
        Opcode::Above | Opcode::Below | Opcode::AboveEqual | Opcode::BelowEqual => {
            let first = children[0].ty;
            let second = children[1].ty;
            if !first.is_int() || first != second {
                return Err(ValueError::BadType {
                    opcode,
                    detail: "unsigned integer comparisons require two Int operands of the same type",
                });
            }
            Type::Int32
        }
        // EqualOrUnordered: floating point only (B3Validate requires both
        // children to share a float type); result is Int32 bool like every
        // comparison (pinned typeFor).
        Opcode::EqualOrUnordered => {
            let first = children[0].ty;
            let second = children[1].ty;
            if !first.is_float() || first != second {
                return Err(ValueError::BadType {
                    opcode,
                    detail: "EqualOrUnordered requires two same-typed Float/Double operands",
                });
            }
            Type::Int32
        }
        // Select: `typeFor` returns secondChild->type() (the "true" arm); the
        // pinned constructor asserts the condition is Int32 and both arms
        // share a non-Void type.
        Opcode::Select => {
            let cond = children[0].ty;
            let first = children[1].ty;
            let second = children[2].ty;
            if cond != Type::Int32 || first == Type::Void || first != second {
                return Err(ValueError::BadType {
                    opcode,
                    detail: "Select requires an Int32 condition and two same-typed non-Void arms",
                });
            }
            second
        }
        // Conversions per pinned typeFor: Trunc(Int64) -> Int32 (Trunc(Float)
        // -> Float is out of scope here); ZExt32/SExt32(Int32) -> Int64.
        Opcode::Trunc => {
            let child = children[0].ty;
            match child {
                Type::Int64 => Type::Int32,
                _other => {
                    return Err(ValueError::BadType {
                        opcode,
                        detail: "Trunc requires an Int64 child in this integer-only port",
                    });
                }
            }
        }
        Opcode::ZExt32 | Opcode::SExt32 | Opcode::SExt8To64 | Opcode::SExt16To64 => {
            let child = children[0].ty;
            if child != Type::Int32 {
                return Err(ValueError::BadType {
                    opcode,
                    detail: "ZExt32/SExt32/SExt8To64/SExt16To64 require an Int32 child",
                });
            }
            // B3Validate pins child Int32 and result Int64 for the To64
            // conversions (grouped with ZExt32/SExt32).
            Type::Int64
        }
        // Bitwise ops: integer-only in this port, same-type operands, result
        // is the operand type (pinned typeFor returns firstChild->type()).
        Opcode::BitAnd | Opcode::BitOr | Opcode::BitXor => {
            let first = children[0].ty;
            let second = children[1].ty;
            if !first.is_int() || first != second {
                return Err(ValueError::BadType {
                    opcode,
                    detail: "BitAnd/BitOr/BitXor require two Int operands of the same type",
                });
            }
            first
        }
        // Clz is the only bit-count opcode in the pinned B3Opcode.h; Ctz and
        // Popcount are local extensions sharing its shape (unary, Int child,
        // Int result per B3Validate's Clz case, typeFor returns the child
        // type).
        Opcode::Clz | Opcode::Ctz | Opcode::Popcount => {
            let child = children[0].ty;
            if !child.is_int() {
                return Err(ValueError::BadType {
                    opcode,
                    detail: "bit-count operations require an Int child",
                });
            }
            child
        }
        // Neg: pinned typeFor returns firstChild->type(); B3Validate requires
        // a numeric child whose type equals the result.
        Opcode::Neg => {
            let child = children[0].ty;
            if !child.is_numeric() {
                return Err(ValueError::BadType {
                    opcode,
                    detail: "Neg requires a numeric child",
                });
            }
            child
        }
        // Abs: pinned typeFor returns firstChild->type(); B3Validate requires
        // a Float (Float/Double) child — integer Abs is a separate opcode
        // (not ported here).
        Opcode::Abs => {
            let child = children[0].ty;
            if child != Type::Float && child != Type::Double {
                return Err(ValueError::BadType {
                    opcode,
                    detail: "Abs requires a Float or Double child",
                });
            }
            child
        }
        // Sqrt: same float-only rule as Abs (B3Validate: child and result
        // must be float types).
        Opcode::Sqrt => {
            let child = children[0].ty;
            if child != Type::Float && child != Type::Double {
                return Err(ValueError::BadType {
                    opcode,
                    detail: "Sqrt requires a Float or Double child",
                });
            }
            child
        }
        // Ceil/Floor/FTrunc: same float-only rule as Abs/Sqrt (B3Validate:
        // child and result must be float types).
        Opcode::Ceil | Opcode::Floor | Opcode::FTrunc => {
            let child = children[0].ty;
            if child != Type::Float && child != Type::Double {
                return Err(ValueError::BadType {
                    opcode,
                    detail: "Ceil/Floor/FTrunc require a Float or Double child",
                });
            }
            child
        }
        // FMin/FMax: pinned typeFor returns firstChild->type(); B3Validate
        // requires both children and the result to be Float or Double.
        Opcode::FMin | Opcode::FMax => {
            let first = children[0].ty;
            let second = children[1].ty;
            if (first != Type::Float && first != Type::Double) || first != second {
                return Err(ValueError::BadType {
                    opcode,
                    detail: "FMin/FMax require two same-typed Float/Double operands",
                });
            }
            first
        }
        // FloatToDouble: Float -> Double (B3Validate pins the exact pair).
        Opcode::FloatToDouble => {
            if children[0].ty != Type::Float {
                return Err(ValueError::BadType {
                    opcode,
                    detail: "FloatToDouble requires a Float child",
                });
            }
            Type::Double
        }
        // DoubleToFloat: Double -> Float.
        Opcode::DoubleToFloat => {
            if children[0].ty != Type::Double {
                return Err(ValueError::BadType {
                    opcode,
                    detail: "DoubleToFloat requires a Double child",
                });
            }
            Type::Float
        }
        // IToD: Int (Int32/Int64) -> Double; IToF: Int -> Float (pinned
        // typeFor; B3Validate pins Int child and the exact result type).
        Opcode::IToD => {
            if !children[0].ty.is_int() {
                return Err(ValueError::BadType {
                    opcode,
                    detail: "IToD requires an Int32 or Int64 child",
                });
            }
            Type::Double
        }
        Opcode::IToF => {
            if !children[0].ty.is_int() {
                return Err(ValueError::BadType {
                    opcode,
                    detail: "IToF requires an Int32 or Int64 child",
                });
            }
            Type::Float
        }
        // BitwiseCast: pinned typeFor maps Int64<->Double and Int32<->Float by
        // bit reinterpretation; B3Validate pins exactly those four shapes and
        // requires the result type to differ from the child type.
        Opcode::BitwiseCast => {
            let child = children[0].ty;
            let result = match child {
                Type::Int64 => Some(Type::Double),
                Type::Double => Some(Type::Int64),
                Type::Int32 => Some(Type::Float),
                Type::Float => Some(Type::Int32),
                Type::Void | Type::Tuple(_) => None,
            };
            match result {
                Some(ty) => ty,
                None => {
                    return Err(ValueError::BadType {
                        opcode,
                        detail: "BitwiseCast supports only Int64<->Double and Int32<->Float",
                    });
                }
            }
        }
        // PurifyNaN: pinned typeFor returns firstChild->type(); B3Validate
        // requires a float (Float/Double) child whose type equals the result.
        Opcode::PurifyNaN => {
            let child = children[0].ty;
            if child != Type::Float && child != Type::Double {
                return Err(ValueError::BadType {
                    opcode,
                    detail: "PurifyNaN requires a Float or Double child",
                });
            }
            child
        }
        // SExt8/SExt16: Int32 -> Int32 (B3Validate pins child and result both
        // Int32; typeFor returns firstChild->type()).
        Opcode::SExt8 | Opcode::SExt16 => {
            if children[0].ty != Type::Int32 {
                return Err(ValueError::BadType {
                    opcode,
                    detail: "SExt8/SExt16 require an Int32 child and produce Int32",
                });
            }
            Type::Int32
        }
        // Phi: childless, non-Void result type carried in payload (B3Validate).
        Opcode::Phi => match payload {
            Payload::Phi(ty) if ty != Type::Void => ty,
            Payload::Phi(_) => {
                return Err(ValueError::BadType {
                    opcode,
                    detail: "Phi requires a non-Void type",
                });
            }
            _ => return Err(ValueError::BadPayload { opcode }),
        },
        // Upsilon: one non-Void child, Void result, optional target Phi in payload.
        Opcode::Upsilon => {
            if !matches!(payload, Payload::Upsilon(_)) {
                return Err(ValueError::BadPayload { opcode });
            }
            if children[0].ty == Type::Void {
                return Err(ValueError::BadType {
                    opcode,
                    detail: "Upsilon requires a non-Void child",
                });
            }
            Type::Void
        }
        // Get: childless variable read, non-Void variable type carried in payload.
        Opcode::Get => match payload {
            Payload::Variable { ty, .. } if ty != Type::Void => ty,
            Payload::Variable { .. } => {
                return Err(ValueError::BadType {
                    opcode,
                    detail: "Get requires a non-Void variable type",
                });
            }
            _ => return Err(ValueError::BadPayload { opcode }),
        },
        // Set: 1 non-Void child matching variable type, Void result.
        Opcode::Set => match payload {
            Payload::Variable { ty, .. } if ty != Type::Void => {
                if children[0].ty != ty {
                    return Err(ValueError::BadType {
                        opcode,
                        detail: "Set child type must match variable type",
                    });
                }
                Type::Void
            }
            Payload::Variable { .. } => {
                return Err(ValueError::BadType {
                    opcode,
                    detail: "Set requires a non-Void variable type",
                });
            }
            _ => return Err(ValueError::BadPayload { opcode }),
        },
        // Load: 1 Int64 pointer child, numeric result type carried in MemoryMeta.
        Opcode::Load => match payload {
            Payload::Memory(meta) if meta.access_type.is_numeric() => {
                if children[0].ty != Type::pointer_type() {
                    return Err(ValueError::BadType {
                        opcode,
                        detail: "Load pointer child must be Int64 (pointerType)",
                    });
                }
                meta.access_type
            }
            Payload::Memory(_) => {
                return Err(ValueError::BadType {
                    opcode,
                    detail: "Load requires a numeric scalar access type",
                });
            }
            _ => return Err(ValueError::BadPayload { opcode }),
        },
        // Store: 2 children (numeric value matching access_type, Int64 pointer), Void result.
        Opcode::Store => match payload {
            Payload::Memory(meta) if meta.access_type.is_numeric() => {
                if children[0].ty != meta.access_type {
                    return Err(ValueError::BadType {
                        opcode,
                        detail: "Store value child type must match MemoryMeta access_type",
                    });
                }
                if children[1].ty != Type::pointer_type() {
                    return Err(ValueError::BadType {
                        opcode,
                        detail: "Store pointer child must be Int64 (pointerType)",
                    });
                }
                Type::Void
            }
            Payload::Memory(_) => {
                return Err(ValueError::BadType {
                    opcode,
                    detail: "Store requires a numeric scalar access type",
                });
            }
            _ => return Err(ValueError::BadPayload { opcode }),
        },
        // Fence: childless memory ordering barrier, Void result.
        Opcode::Fence => match payload {
            Payload::Fence { .. } => Type::Void,
            _ => return Err(ValueError::BadPayload { opcode }),
        },
        // BottomTuple: childless zero tuple of declared Tuple type.
        Opcode::BottomTuple => match payload {
            Payload::BottomTuple(ty) if ty.is_tuple() => ty,
            Payload::BottomTuple(_) => {
                return Err(ValueError::BadType {
                    opcode,
                    detail: "BottomTuple requires a Tuple type",
                });
            }
            _ => return Err(ValueError::BadPayload { opcode }),
        },
        // Extract: 1 Tuple child, scalar numeric result type carried in payload.
        Opcode::Extract => match payload {
            Payload::Extract { ty, .. } if ty.is_numeric() => {
                if !children[0].ty.is_tuple() {
                    return Err(ValueError::BadType {
                        opcode,
                        detail: "Extract child must have a Tuple type",
                    });
                }
                ty
            }
            Payload::Extract { .. } => {
                return Err(ValueError::BadType {
                    opcode,
                    detail: "Extract result type must be numeric",
                });
            }
            _ => return Err(ValueError::BadPayload { opcode }),
        },
        // Switch: 1 Int child, Void result, switch case table id in payload.
        Opcode::Switch => {
            if !matches!(payload, Payload::Switch(_)) {
                return Err(ValueError::BadPayload { opcode });
            }
            if !children[0].ty.is_int() {
                return Err(ValueError::BadType {
                    opcode,
                    detail: "Switch requires an Int32 or Int64 discriminant child",
                });
            }
            Type::Void
        }
        // EntrySwitch: childless multi-entrypoint dispatch terminal, Void result.
        Opcode::EntrySwitch => Type::Void,
        // Patchpoint: varargs non-Void children, declared result type (may be Void).
        Opcode::Patchpoint => match payload {
            Payload::Patchpoint { ty, .. } => {
                for child in children {
                    if child.ty == Type::Void {
                        return Err(ValueError::BadType {
                            opcode,
                            detail: "Patchpoint children must be non-Void",
                        });
                    }
                }
                ty
            }
            _ => return Err(ValueError::BadPayload { opcode }),
        },
        // Branch: Int predicate child, Void result (pinned B3Validate).
        Opcode::Branch => {
            if !children[0].ty.is_int() {
                return Err(ValueError::BadType {
                    opcode,
                    detail: "Branch requires an Int predicate child",
                });
            }
            Type::Void
        }
        // Return: 0 or 1 non-Void child, Void result.
        Opcode::Return => {
            if let Some(child) = children.first()
                && child.ty == Type::Void
            {
                return Err(ValueError::BadType {
                    opcode,
                    detail: "Return child must be non-Void",
                });
            }
            Type::Void
        }
        // FramePointer: no children, result is pointerType() == Int64
        // (pinned typeFor / B3Validate). The value is a symbolic frame
        // pointer; no host address is ever materialized.
        Opcode::FramePointer => Type::pointer_type(),
        // Nop/Jump/Oops: no children, result Void (pinned typeFor / B3Validate).
        Opcode::Nop | Opcode::Jump | Opcode::Oops => Type::Void,
    };
    Ok(ty)
}

/// All comparison opcodes in scope (signed and unsigned).
pub const COMPARE_OPCODES: [Opcode; 11] = [
    Opcode::Equal,
    Opcode::NotEqual,
    Opcode::LessThan,
    Opcode::GreaterThan,
    Opcode::LessEqual,
    Opcode::GreaterEqual,
    Opcode::Above,
    Opcode::Below,
    Opcode::AboveEqual,
    Opcode::BelowEqual,
    Opcode::EqualOrUnordered,
];
