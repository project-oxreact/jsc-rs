// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/runtime/{Butterfly.h,IndexingHeader.h,JSArrayBufferView.h}
//   Source/JavaScriptCore/jit/JITPropertyAccess.cpp
// See src/baseline/WEBKIT-LICENSES for complete original notices and terms.

//! Bounded, pointer-free descriptors and ARM64 plans for indexed access.
//!
//! The plan is a compile-time snapshot supplied by the VM: shape and prototype
//! identifiers, array length and element kind, or typed-view kind, length,
//! byte offset, buffer identifier and detachability. No pointer, reference or
//! borrowed VM memory is stored. At run time the caller provides the storage
//! base, current shape/prototype/length/status and the tagged numeric key in
//! fixed registers; the emitted guards branch to a local slow label when any
//! snapshot assumption no longer holds.
//!
//! The plan ABI is deliberately separate from the script frame ABI:
//!
//! - `x0` data base, `x1` tagged key, `x2` shape id, `x3` prototype id,
//!   `x4` status bits (bit 0 detached), `x5` runtime length,
//!   `x6` tagged store value.
//! - `x0` holds the tagged loaded value on success.
//!
//! Typed views cover signed and unsigned 8/16/32-bit elements, clamped Uint8
//! and Float32/Float64. The model stores memory byte-addressed so overlapping
//! aliases see each other; integer stores wrap, clamped stores clamp, floats
//! preserve signed zero and decline NaN through the guard path.
//!
//! [`PlanMode::StableShape`] omits shape, prototype and length guards after a
//! [`StableGuard`] has been checked at a loop entry; [`StableDescriptorCache`]
//! reuses those plans and drops them at call or collector exits;
//! [`AccessCounters`] records validated loads/stores and declined paths. [`AccessPlan::execute`] is a
//! bounded software model of the emitted words.
//! It is not native execution; it exists to prove guard, bounds, hole,
//! detachment, key and invalidation behaviour without publishing code.

use std::collections::BTreeMap;

use crate::bytecode::{DecodeError, Value, instructions};
use crate::compiler::BlockView;
use crate::values::{DOUBLE_ENCODE_OFFSET, NUMBER_TAG, ValueBits};

use super::double::{
    Fpr, fcmp_word, fcvt_d_to_s_word, fcvt_s_to_d_word, fmov_from_gpr_word, fmov_to_gpr_word,
    scvtf_w_word, ucvtf_w_word,
};
use super::{
    AArch64Encoder, AddOp, Condition, DataSize, EncodeError, Gpr, LabelError, LogicalOp, MemOp,
    MemSize, MoveWideOp, Shift, add_sub_imm_word, add_sub_reg_word, compare_imm_word,
    compare_reg_word, fp_load_store_unsigned_word_32, load_signed_unsigned_word,
    load_store_unsigned_word, logical_shifted_reg_word, move_wide_word, ret_word,
};

/// Largest accepted dense-array or typed-view element count.
pub const MAX_LENGTH: u32 = 1 << 20;
/// Largest accepted typed-view byte offset plus payload.
pub const MAX_BUFFER_BYTES: u64 = 1 << 24;
/// Upper bound on instructions the software model will run for one plan.
pub const MODEL_STEP_LIMIT: usize = 256;

const BASE: Gpr = Gpr::X0;
const KEY: Gpr = Gpr::X1;
const SHAPE: Gpr = Gpr::X2;
const PROTOTYPE: Gpr = Gpr::X3;
const STATUS: Gpr = Gpr::X4;
const LENGTH: Gpr = Gpr::X5;
const STORE_VALUE: Gpr = Gpr::X6;
const SCRATCH: Gpr = Gpr::X7;
const SCRATCH2: Gpr = Gpr::X8;
const TAG: Gpr = Gpr::X9;
const FAILURE: Gpr = Gpr::X10;
const INDEX: Gpr = Gpr::X11;
const ADDRESS: Gpr = Gpr::X12;

/// Errors from descriptor construction, lowering or real-bytecode scanning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccessError {
    TooLarge {
        length: u32,
        limit: u32,
    },
    MisalignedByteOffset {
        offset: u32,
        element_size: u8,
    },
    BadElementSize {
        expected: u8,
        actual: u8,
    },
    OutOfBuffer {
        byte_offset: u64,
        length: u32,
        element_size: u8,
    },
    HoleSentinelMissing,
    StoreNeedsBarrier {
        kind: DenseKind,
    },
    CacheFull {
        limit: usize,
    },
    Decode(DecodeError),
    Encode(EncodeError),
    Label(LabelError),
}

/// A dense indexed element representation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DenseKind {
    /// A raw 32-bit signed integer slot; loads are boxed as Int32.
    Int32,
    /// A raw IEEE-754 double slot; loads are encoded with the JSValue offset.
    Float64,
    /// An already tagged 64-bit JSValue slot.
    Value,
}

impl DenseKind {
    #[must_use]
    pub fn element_size(self) -> u8 {
        match self {
            Self::Int32 => 4,
            Self::Float64 | Self::Value => 8,
        }
    }

    fn shift(self) -> u8 {
        match self {
            Self::Int32 => 2,
            Self::Float64 | Self::Value => 3,
        }
    }
}

/// A typed-view element representation supported by the word lowerer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypedKind {
    Int8,
    Uint8,
    Uint8Clamped,
    Int16,
    Uint16,
    Int32,
    Uint32,
    Float32,
    Float64,
}

impl TypedKind {
    #[must_use]
    pub fn element_size(self) -> u8 {
        match self {
            Self::Int8 | Self::Uint8 | Self::Uint8Clamped => 1,
            Self::Int16 | Self::Uint16 => 2,
            Self::Int32 | Self::Uint32 | Self::Float32 => 4,
            Self::Float64 => 8,
        }
    }

    pub fn shift(self) -> u8 {
        match self.element_size() {
            1 => 0,
            2 => 1,
            4 => 2,
            _ => 3,
        }
    }

    #[must_use]
    pub fn is_float(self) -> bool {
        matches!(self, Self::Float32 | Self::Float64)
    }

    #[must_use]
    pub fn is_signed(self) -> bool {
        matches!(
            self,
            Self::Int8 | Self::Int16 | Self::Int32 | Self::Float32 | Self::Float64
        )
    }

    #[must_use]
    pub fn is_unsigned_integer(self) -> bool {
        matches!(
            self,
            Self::Uint8 | Self::Uint8Clamped | Self::Uint16 | Self::Uint32
        )
    }
}

/// A pointer-free dense-array snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DenseArrayDescriptor {
    pub structure_id: u32,
    pub prototype_id: u32,
    pub length: u32,
    pub kind: DenseKind,
    pub may_have_holes: bool,
    pub hole_sentinel: u64,
}

impl DenseArrayDescriptor {
    pub fn new(
        structure_id: u32,
        prototype_id: u32,
        length: u32,
        kind: DenseKind,
        may_have_holes: bool,
        hole_sentinel: u64,
    ) -> Result<Self, AccessError> {
        if length > MAX_LENGTH {
            return Err(AccessError::TooLarge {
                length,
                limit: MAX_LENGTH,
            });
        }
        if may_have_holes && hole_sentinel == 0 {
            return Err(AccessError::HoleSentinelMissing);
        }
        Ok(Self {
            structure_id,
            prototype_id,
            length,
            kind,
            may_have_holes,
            hole_sentinel,
        })
    }
}

/// A pointer-free typed-view snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TypedViewDescriptor {
    pub structure_id: u32,
    pub prototype_id: u32,
    pub kind: TypedKind,
    pub length: u32,
    pub byte_offset: u32,
    pub buffer_id: u32,
    pub detachable: bool,
    /// A resizable view whose logical length follows its backing buffer.
    pub length_tracking: bool,
}

impl TypedViewDescriptor {
    pub fn new(
        structure_id: u32,
        prototype_id: u32,
        kind: TypedKind,
        length: u32,
        byte_offset: u32,
        buffer_id: u32,
        detachable: bool,
    ) -> Result<Self, AccessError> {
        if length > MAX_LENGTH {
            return Err(AccessError::TooLarge {
                length,
                limit: MAX_LENGTH,
            });
        }
        let element_size = kind.element_size();
        if !byte_offset.is_multiple_of(u32::from(element_size)) {
            return Err(AccessError::MisalignedByteOffset {
                offset: byte_offset,
                element_size,
            });
        }
        let end = u64::from(byte_offset)
            .checked_add(u64::from(length) * u64::from(element_size))
            .ok_or(AccessError::OutOfBuffer {
                byte_offset: u64::from(byte_offset),
                length,
                element_size,
            })?;
        if end > MAX_BUFFER_BYTES {
            return Err(AccessError::OutOfBuffer {
                byte_offset: u64::from(byte_offset),
                length,
                element_size,
            });
        }
        Ok(Self {
            structure_id,
            prototype_id,
            kind,
            length,
            byte_offset,
            buffer_id,
            detachable,
            length_tracking: false,
        })
    }

    /// Mark this view as following its backing buffer's live length.
    #[must_use]
    pub fn with_length_tracking(mut self, tracking: bool) -> Self {
        self.length_tracking = tracking;
        self
    }
}

/// A descriptor snapshot for one indexed access plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessDescriptor {
    Dense(DenseArrayDescriptor),
    TypedView(TypedViewDescriptor),
}

impl AccessDescriptor {
    #[must_use]
    pub fn shape(&self) -> u32 {
        match self {
            Self::Dense(descriptor) => descriptor.structure_id,
            Self::TypedView(descriptor) => descriptor.structure_id,
        }
    }

    #[must_use]
    pub fn prototype(&self) -> u32 {
        match self {
            Self::Dense(descriptor) => descriptor.prototype_id,
            Self::TypedView(descriptor) => descriptor.prototype_id,
        }
    }

    #[must_use]
    pub fn length(&self) -> u32 {
        match self {
            Self::Dense(descriptor) => descriptor.length,
            Self::TypedView(descriptor) => descriptor.length,
        }
    }

    #[must_use]
    pub fn tracks_length(&self) -> bool {
        match self {
            Self::Dense(_) => false,
            Self::TypedView(descriptor) => descriptor.length_tracking,
        }
    }

    #[must_use]
    pub fn element_size(&self) -> u8 {
        match self {
            Self::Dense(descriptor) => descriptor.kind.element_size(),
            Self::TypedView(descriptor) => descriptor.kind.element_size(),
        }
    }

    /// Offset and length of one element in the backing store.
    #[must_use]
    pub fn accessed_range(&self, key: u32) -> Option<(u64, u8)> {
        let element_size = self.element_size();
        match self {
            Self::Dense(_) => Some((
                u64::from(key).checked_mul(u64::from(element_size))?,
                element_size,
            )),
            Self::TypedView(descriptor) => Some((
                u64::from(descriptor.byte_offset)
                    .checked_add(u64::from(key).checked_mul(u64::from(element_size))?)?,
                element_size,
            )),
        }
    }
}

/// Whether a plan loads or stores one indexed element.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessKind {
    Load,
    Store,
}

/// A guard that can reject a plan and force interpreter fallback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessGuard {
    Shape { expected: u32 },
    Prototype { expected: u32 },
    Length { expected: u32 },
    Detached,
    NumericKey,
    InBounds { length: u32 },
    Hole { sentinel: u64 },
    StoreValueKind,
    NaN,
    Unknown,
}

/// Guard selection for a plan. `StableShape` omits the shape, prototype and
/// length guards; the caller must check [`StableGuard`] once at a loop entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanMode {
    Full,
    StableShape,
}

/// The guard that authorizes a reduced [`PlanMode::StableShape`] plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StableGuard {
    pub epoch: u64,
    pub shape: u32,
    pub prototype: u32,
    pub length: u32,
    pub length_tracking: bool,
}

impl StableGuard {
    #[must_use]
    pub fn new(descriptor: AccessDescriptor, epoch: u64) -> Self {
        Self {
            epoch,
            shape: descriptor.shape(),
            prototype: descriptor.prototype(),
            length: descriptor.length(),
            length_tracking: descriptor.tracks_length(),
        }
    }

    #[must_use]
    pub fn check(&self, context: &AccessContext) -> bool {
        context.epoch == self.epoch
            && context.shape_id == self.shape
            && context.prototype_id == self.prototype
            && (self.length_tracking || context.length == self.length)
    }
}

/// Largest number of plans a [`StableDescriptorCache`] may retain.
pub const MAX_CACHED_PLANS: usize = 32;

/// A bounded, reusable cache for one stable descriptor shape.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StableDescriptorCache {
    descriptor: AccessDescriptor,
    epoch: u64,
    entries: BTreeMap<(usize, u8), AccessPlan>,
    max_entries: usize,
    invalidations: usize,
}

impl StableDescriptorCache {
    pub fn new(
        descriptor: AccessDescriptor,
        epoch: u64,
        max_entries: usize,
    ) -> Result<Self, AccessError> {
        if max_entries == 0 || max_entries > MAX_CACHED_PLANS {
            return Err(AccessError::CacheFull {
                limit: MAX_CACHED_PLANS,
            });
        }
        Ok(Self {
            descriptor,
            epoch,
            entries: BTreeMap::new(),
            max_entries,
            invalidations: 0,
        })
    }

    #[must_use]
    pub fn guard(&self) -> StableGuard {
        StableGuard::new(self.descriptor, self.epoch)
    }

    #[must_use]
    pub fn cached_plans(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn invalidations(&self) -> usize {
        self.invalidations
    }

    /// Invalidate every cached plan after a call or collector exit.
    pub fn invalidate(&mut self) {
        self.epoch = self.epoch.saturating_add(1);
        self.entries.clear();
        self.invalidations = self.invalidations.saturating_add(1);
    }

    /// Install a refreshed descriptor and drop stale plans.
    pub fn refresh(&mut self, descriptor: AccessDescriptor) {
        self.descriptor = descriptor;
        self.epoch = self.epoch.saturating_add(1);
        self.entries.clear();
        self.invalidations = self.invalidations.saturating_add(1);
    }

    /// Compile or reuse a reduced plan for a stable descriptor.
    pub fn plan(&mut self, kind: AccessKind, pc: usize) -> Result<AccessPlan, AccessError> {
        let key = (pc, kind as u8);
        if let Some(plan) = self.entries.get(&key) {
            return Ok(plan.clone());
        }
        if self.entries.len() >= self.max_entries {
            return Err(AccessError::CacheFull {
                limit: self.max_entries,
            });
        }
        let plan =
            compile_plan_with_mode(self.descriptor, kind, pc, self.epoch, PlanMode::StableShape)?;
        self.entries.insert(key, plan.clone());
        Ok(plan)
    }

    /// Execute a cached plan after checking the loop-entry stable guard.
    pub fn execute(
        &mut self,
        kind: AccessKind,
        pc: usize,
        context: &AccessContext,
        budget: usize,
    ) -> AccessOutcome {
        if !self.guard().check(context) {
            return AccessOutcome::Fallback {
                pc,
                budget_before: budget,
                budget_after: budget,
            };
        }
        match self.plan(kind, pc) {
            Ok(plan) => plan.execute(context, budget),
            Err(_) => AccessOutcome::Fallback {
                pc,
                budget_before: budget,
                budget_after: budget,
            },
        }
    }
}

/// A lowered, non-executable indexed access plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessPlan {
    pub bytecode_pc: usize,
    pub kind: AccessKind,
    pub descriptor: AccessDescriptor,
    pub words: Vec<u32>,
    pub guards: Vec<AccessGuard>,
    /// Branch word offset to the guard it enforces.
    pub guard_branches: Vec<(usize, AccessGuard)>,
    pub slow_offset: usize,
    pub epoch: u64,
}

impl AccessPlan {
    #[must_use]
    pub fn instruction_count(&self) -> usize {
        self.words.len()
    }

    /// The exact interpreter PC to resume at when this plan falls back.
    #[must_use]
    pub fn fallback_pc(&self) -> usize {
        self.bytecode_pc
    }

    #[must_use]
    pub fn is_valid(&self, epoch: u64) -> bool {
        self.epoch == epoch
    }
}

/// One indexed access site in real decoded bytecode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndexedAccessSite {
    pub pc: usize,
    pub resume_pc: usize,
    pub kind: AccessKind,
    pub dst: Option<i32>,
    pub base: i32,
    pub property: i32,
    pub value: Option<i32>,
}

/// Find `op_get_by_val`/`op_put_by_val` sites with their exact bytecode PCs.
pub fn indexed_access_sites(block: BlockView<'_>) -> Result<Vec<IndexedAccessSite>, AccessError> {
    fn register(operands: &[Value], index: usize) -> Option<i32> {
        match operands.get(index)? {
            Value::Register(register) => Some(*register),
            _ => None,
        }
    }

    let mut sites = Vec::new();
    for instruction in instructions(&block.bytecode().bytes) {
        let instruction = instruction.map_err(AccessError::Decode)?;
        let operands: Vec<Value> = instruction
            .operands()
            .map(|operand| operand.value)
            .collect();
        let (kind, dst, base, property, value) = match instruction.opcode().id {
            39 => (
                AccessKind::Load,
                register(&operands, 0),
                register(&operands, 1),
                register(&operands, 2),
                None,
            ),
            40 | 41 => (
                AccessKind::Store,
                None,
                register(&operands, 0),
                register(&operands, 1),
                register(&operands, 2),
            ),
            _ => continue,
        };
        let Some(base) = base else { continue };
        let Some(property) = property else {
            continue;
        };
        sites.push(IndexedAccessSite {
            pc: instruction.offset(),
            resume_pc: instruction.offset() + instruction.size(),
            kind,
            dst,
            base,
            property,
            value,
        });
    }
    Ok(sites)
}

fn materialize(enc: &mut AArch64Encoder, value: u64, dst: Gpr) -> Result<(), EncodeError> {
    let chunks: [u16; 4] = [
        value as u16,
        (value >> 16) as u16,
        (value >> 32) as u16,
        (value >> 48) as u16,
    ];
    let Some(first) = chunks.iter().position(|&chunk| chunk != 0) else {
        enc.emit_instruction_word(move_wide_word(DataSize::X, MoveWideOp::Movz, 0, 0, dst)?);
        return Ok(());
    };
    enc.emit_instruction_word(move_wide_word(
        DataSize::X,
        MoveWideOp::Movz,
        first as u32,
        chunks[first],
        dst,
    )?);
    for (index, &chunk) in chunks.iter().enumerate().skip(first + 1) {
        if chunk != 0 {
            enc.emit_instruction_word(move_wide_word(
                DataSize::X,
                MoveWideOp::Movk,
                index as u32,
                chunk,
                dst,
            )?);
        }
    }
    Ok(())
}

fn compare_constant(enc: &mut AArch64Encoder, reg: Gpr, value: u64) -> Result<(), EncodeError> {
    if value <= 0xfff {
        enc.emit_instruction_word(compare_imm_word(
            DataSize::X,
            AddOp::Sub,
            reg,
            value as u32,
            0,
        )?);
    } else {
        materialize(enc, value, SCRATCH2)?;
        enc.emit_instruction_word(compare_reg_word(
            DataSize::X,
            AddOp::Sub,
            reg,
            SCRATCH2,
            Shift::Lsl,
            0,
        )?);
    }
    Ok(())
}

struct Lowering<'a> {
    enc: &'a mut AArch64Encoder,
    slow: super::Label,
    guards: Vec<AccessGuard>,
    branches: Vec<(usize, AccessGuard)>,
}

impl Lowering<'_> {
    fn branch(&mut self, condition: Condition, guard: AccessGuard) -> Result<(), AccessError> {
        let offset = self
            .enc
            .b_cond_label(condition, self.slow)
            .map_err(AccessError::Label)?;
        self.guards.push(guard);
        self.branches.push((offset, guard));
        Ok(())
    }

    fn guard_compare(
        &mut self,
        reg: Gpr,
        expected: u64,
        guard: AccessGuard,
    ) -> Result<(), AccessError> {
        compare_constant(self.enc, reg, expected).map_err(AccessError::Encode)?;
        self.branch(Condition::Ne, guard)
    }

    fn require_number(&mut self) -> Result<(), AccessError> {
        // TAG is materialized once. (value & NUMBER_TAG) == NUMBER_TAG means Int32.
        let word = logical_shifted_reg_word(
            DataSize::X,
            LogicalOp::And,
            SCRATCH,
            KEY,
            TAG,
            Shift::Lsl,
            0,
            false,
        )
        .map_err(AccessError::Encode)?;
        self.enc.emit_instruction_word(word);
        let word = compare_reg_word(DataSize::X, AddOp::Sub, SCRATCH, TAG, Shift::Lsl, 0)
            .map_err(AccessError::Encode)?;
        self.enc.emit_instruction_word(word);
        self.branch(Condition::Ne, AccessGuard::NumericKey)?;

        // Unbox the low 32 bits and reject negative indices.
        self.enc
            .emit_instruction_word(super::mov_reg_word(DataSize::W, INDEX, KEY));
        let word =
            compare_imm_word(DataSize::W, AddOp::Sub, INDEX, 0, 0).map_err(AccessError::Encode)?;
        self.enc.emit_instruction_word(word);
        self.branch(Condition::Mi, AccessGuard::NumericKey)?;

        compare_constant(self.enc, INDEX, u64::from(MAX_LENGTH)).map_err(AccessError::Encode)?;
        self.branch(Condition::Hs, AccessGuard::NumericKey)
    }

    fn bounds(&mut self, length: u32) -> Result<(), AccessError> {
        let word = compare_reg_word(DataSize::X, AddOp::Sub, INDEX, LENGTH, Shift::Lsl, 0)
            .map_err(AccessError::Encode)?;
        self.enc.emit_instruction_word(word);
        self.branch(Condition::Hs, AccessGuard::InBounds { length })
    }

    fn address(&mut self, byte_offset: u32, shift: u8) -> Result<(), AccessError> {
        if byte_offset == 0 {
            let word = add_sub_reg_word(
                DataSize::X,
                AddOp::Add,
                ADDRESS,
                BASE,
                INDEX,
                Shift::Lsl,
                shift,
            )
            .map_err(AccessError::Encode)?;
            self.enc.emit_instruction_word(word);
            return Ok(());
        }
        if byte_offset <= 0xfff {
            let word = add_sub_imm_word(DataSize::X, AddOp::Add, ADDRESS, BASE, byte_offset, 0)
                .map_err(AccessError::Encode)?;
            self.enc.emit_instruction_word(word);
        } else {
            materialize(self.enc, u64::from(byte_offset), SCRATCH2).map_err(AccessError::Encode)?;
            let word = add_sub_reg_word(
                DataSize::X,
                AddOp::Add,
                ADDRESS,
                BASE,
                SCRATCH2,
                Shift::Lsl,
                0,
            )
            .map_err(AccessError::Encode)?;
            self.enc.emit_instruction_word(word);
        }
        let word = add_sub_reg_word(
            DataSize::X,
            AddOp::Add,
            ADDRESS,
            ADDRESS,
            INDEX,
            Shift::Lsl,
            shift,
        )
        .map_err(AccessError::Encode)?;
        self.enc.emit_instruction_word(word);
        Ok(())
    }

    fn load(&mut self, size: MemSize, kind: DenseKind) -> Result<(), AccessError> {
        let word = load_store_unsigned_word(size, MemOp::Load, BASE, ADDRESS, 0)
            .map_err(AccessError::Encode)?;
        self.enc.emit_instruction_word(word);
        match kind {
            DenseKind::Int32 => {
                let word = logical_shifted_reg_word(
                    DataSize::X,
                    LogicalOp::Orr,
                    BASE,
                    BASE,
                    TAG,
                    Shift::Lsl,
                    0,
                    false,
                )
                .map_err(AccessError::Encode)?;
                self.enc.emit_instruction_word(word);
            }
            DenseKind::Float64 => {
                materialize(self.enc, DOUBLE_ENCODE_OFFSET, SCRATCH2)
                    .map_err(AccessError::Encode)?;
                let word =
                    add_sub_reg_word(DataSize::X, AddOp::Add, BASE, BASE, SCRATCH2, Shift::Lsl, 0)
                        .map_err(AccessError::Encode)?;
                self.enc.emit_instruction_word(word);
            }
            DenseKind::Value => {}
        }
        Ok(())
    }

    fn tag_int32(&mut self) -> Result<(), AccessError> {
        let word = logical_shifted_reg_word(
            DataSize::X,
            LogicalOp::Orr,
            BASE,
            BASE,
            TAG,
            Shift::Lsl,
            0,
            false,
        )
        .map_err(AccessError::Encode)?;
        self.enc.emit_instruction_word(word);
        Ok(())
    }

    fn encode_double_from_fpr(&mut self, fpr: Fpr) -> Result<(), AccessError> {
        self.enc.emit_instruction_word(fmov_to_gpr_word(BASE, fpr));
        materialize(self.enc, DOUBLE_ENCODE_OFFSET, SCRATCH2).map_err(AccessError::Encode)?;
        let word = add_sub_reg_word(DataSize::X, AddOp::Add, BASE, BASE, SCRATCH2, Shift::Lsl, 0)
            .map_err(AccessError::Encode)?;
        self.enc.emit_instruction_word(word);
        Ok(())
    }

    fn typed_load(&mut self, kind: TypedKind) -> Result<(), AccessError> {
        match kind {
            TypedKind::Int8 => {
                let word = load_signed_unsigned_word(MemSize::B, BASE, ADDRESS, 0)
                    .map_err(AccessError::Encode)?;
                self.enc.emit_instruction_word(word);
                self.tag_int32()
            }
            TypedKind::Uint8 | TypedKind::Uint8Clamped => {
                let word = load_store_unsigned_word(MemSize::B, MemOp::Load, BASE, ADDRESS, 0)
                    .map_err(AccessError::Encode)?;
                self.enc.emit_instruction_word(word);
                self.tag_int32()
            }
            TypedKind::Int16 => {
                let word = load_signed_unsigned_word(MemSize::H, BASE, ADDRESS, 0)
                    .map_err(AccessError::Encode)?;
                self.enc.emit_instruction_word(word);
                self.tag_int32()
            }
            TypedKind::Uint16 => {
                let word = load_store_unsigned_word(MemSize::H, MemOp::Load, BASE, ADDRESS, 0)
                    .map_err(AccessError::Encode)?;
                self.enc.emit_instruction_word(word);
                self.tag_int32()
            }
            TypedKind::Int32 => {
                let word = load_store_unsigned_word(MemSize::W, MemOp::Load, BASE, ADDRESS, 0)
                    .map_err(AccessError::Encode)?;
                self.enc.emit_instruction_word(word);
                self.tag_int32()
            }
            TypedKind::Uint32 => {
                let word = load_store_unsigned_word(MemSize::W, MemOp::Load, BASE, ADDRESS, 0)
                    .map_err(AccessError::Encode)?;
                self.enc.emit_instruction_word(word);
                let double_path = self.enc.new_label();
                let done = self.enc.new_label();
                let word = compare_imm_word(DataSize::W, AddOp::Sub, BASE, 0, 0)
                    .map_err(AccessError::Encode)?;
                self.enc.emit_instruction_word(word);
                self.enc
                    .b_cond_label(Condition::Mi, double_path)
                    .map_err(AccessError::Label)?;
                self.tag_int32()?;
                self.enc.b_label(done).map_err(AccessError::Label)?;
                self.enc
                    .bind_label(double_path)
                    .map_err(AccessError::Label)?;
                self.enc.emit_instruction_word(ucvtf_w_word(Fpr::D16, BASE));
                self.encode_double_from_fpr(Fpr::D16)?;
                self.enc.bind_label(done).map_err(AccessError::Label)?;
                Ok(())
            }
            TypedKind::Float32 => {
                let word = fp_load_store_unsigned_word_32(MemOp::Load, Fpr::D16, ADDRESS, 0)
                    .map_err(AccessError::Encode)?;
                self.enc.emit_instruction_word(word);
                self.enc
                    .emit_instruction_word(fcvt_s_to_d_word(Fpr::D16, Fpr::D16));
                self.enc
                    .emit_instruction_word(fcmp_word(Fpr::D16, Fpr::D16));
                self.branch(Condition::Vs, AccessGuard::NaN)?;
                self.encode_double_from_fpr(Fpr::D16)
            }
            TypedKind::Float64 => {
                let word = load_store_unsigned_word(MemSize::X, MemOp::Load, BASE, ADDRESS, 0)
                    .map_err(AccessError::Encode)?;
                self.enc.emit_instruction_word(word);
                self.enc
                    .emit_instruction_word(fmov_from_gpr_word(Fpr::D16, BASE));
                self.enc
                    .emit_instruction_word(fcmp_word(Fpr::D16, Fpr::D16));
                self.branch(Condition::Vs, AccessGuard::NaN)?;
                materialize(self.enc, DOUBLE_ENCODE_OFFSET, SCRATCH2)
                    .map_err(AccessError::Encode)?;
                let word =
                    add_sub_reg_word(DataSize::X, AddOp::Add, BASE, BASE, SCRATCH2, Shift::Lsl, 0)
                        .map_err(AccessError::Encode)?;
                self.enc.emit_instruction_word(word);
                Ok(())
            }
        }
    }

    fn typed_store(&mut self, kind: TypedKind) -> Result<(), AccessError> {
        if kind.is_float() {
            let int_path = self.enc.new_label();
            let converted = self.enc.new_label();
            let word = logical_shifted_reg_word(
                DataSize::X,
                LogicalOp::And,
                SCRATCH,
                STORE_VALUE,
                TAG,
                Shift::Lsl,
                0,
                false,
            )
            .map_err(AccessError::Encode)?;
            self.enc.emit_instruction_word(word);
            let word = compare_reg_word(DataSize::X, AddOp::Sub, SCRATCH, TAG, Shift::Lsl, 0)
                .map_err(AccessError::Encode)?;
            self.enc.emit_instruction_word(word);
            self.enc
                .b_cond_label(Condition::Eq, int_path)
                .map_err(AccessError::Label)?;
            // Not Int32: require a Number.
            let word = logical_shifted_reg_word(
                DataSize::X,
                LogicalOp::Ands,
                Gpr::ZR,
                STORE_VALUE,
                TAG,
                Shift::Lsl,
                0,
                false,
            )
            .map_err(AccessError::Encode)?;
            self.enc.emit_instruction_word(word);
            self.branch(Condition::Eq, AccessGuard::StoreValueKind)?;
            // Double path: decode the tagged double.
            materialize(self.enc, DOUBLE_ENCODE_OFFSET, SCRATCH2).map_err(AccessError::Encode)?;
            let word = add_sub_reg_word(
                DataSize::X,
                AddOp::Sub,
                STORE_VALUE,
                STORE_VALUE,
                SCRATCH2,
                Shift::Lsl,
                0,
            )
            .map_err(AccessError::Encode)?;
            self.enc.emit_instruction_word(word);
            self.enc
                .emit_instruction_word(fmov_from_gpr_word(Fpr::D16, STORE_VALUE));
            self.enc.b_label(converted).map_err(AccessError::Label)?;
            self.enc.bind_label(int_path).map_err(AccessError::Label)?;
            self.enc
                .emit_instruction_word(scvtf_w_word(Fpr::D16, STORE_VALUE));
            self.enc.bind_label(converted).map_err(AccessError::Label)?;
            self.enc
                .emit_instruction_word(fcmp_word(Fpr::D16, Fpr::D16));
            self.branch(Condition::Vs, AccessGuard::NaN)?;
            if kind == TypedKind::Float32 {
                self.enc
                    .emit_instruction_word(fcvt_d_to_s_word(Fpr::D16, Fpr::D16));
                let word = fp_load_store_unsigned_word_32(MemOp::Store, Fpr::D16, ADDRESS, 0)
                    .map_err(AccessError::Encode)?;
                self.enc.emit_instruction_word(word);
            } else {
                self.enc
                    .emit_instruction_word(fmov_to_gpr_word(STORE_VALUE, Fpr::D16));
                let word =
                    load_store_unsigned_word(MemSize::X, MemOp::Store, STORE_VALUE, ADDRESS, 0)
                        .map_err(AccessError::Encode)?;
                self.enc.emit_instruction_word(word);
            }
            return Ok(());
        }

        // Integer views accept a tagged Int32 store value; doubles decline.
        let word = logical_shifted_reg_word(
            DataSize::X,
            LogicalOp::And,
            SCRATCH,
            STORE_VALUE,
            TAG,
            Shift::Lsl,
            0,
            false,
        )
        .map_err(AccessError::Encode)?;
        self.enc.emit_instruction_word(word);
        let word = compare_reg_word(DataSize::X, AddOp::Sub, SCRATCH, TAG, Shift::Lsl, 0)
            .map_err(AccessError::Encode)?;
        self.enc.emit_instruction_word(word);
        self.branch(Condition::Ne, AccessGuard::StoreValueKind)?;

        if kind == TypedKind::Uint8Clamped {
            let low_ok = self.enc.new_label();
            let high_ok = self.enc.new_label();
            let word = compare_imm_word(DataSize::W, AddOp::Sub, STORE_VALUE, 0, 0)
                .map_err(AccessError::Encode)?;
            self.enc.emit_instruction_word(word);
            self.enc
                .b_cond_label(Condition::Ge, low_ok)
                .map_err(AccessError::Label)?;
            self.enc.emit_instruction_word(
                move_wide_word(DataSize::W, MoveWideOp::Movz, 0, 0, STORE_VALUE)
                    .map_err(AccessError::Encode)?,
            );
            self.enc.bind_label(low_ok).map_err(AccessError::Label)?;
            let word = compare_imm_word(DataSize::W, AddOp::Sub, STORE_VALUE, 255, 0)
                .map_err(AccessError::Encode)?;
            self.enc.emit_instruction_word(word);
            self.enc
                .b_cond_label(Condition::Le, high_ok)
                .map_err(AccessError::Label)?;
            self.enc.emit_instruction_word(
                move_wide_word(DataSize::W, MoveWideOp::Movz, 0, 255, STORE_VALUE)
                    .map_err(AccessError::Encode)?,
            );
            self.enc.bind_label(high_ok).map_err(AccessError::Label)?;
        }

        let size = match kind.element_size() {
            1 => MemSize::B,
            2 => MemSize::H,
            _ => MemSize::W,
        };
        let word = load_store_unsigned_word(size, MemOp::Store, STORE_VALUE, ADDRESS, 0)
            .map_err(AccessError::Encode)?;
        self.enc.emit_instruction_word(word);
        Ok(())
    }

    fn store(&mut self, size: MemSize, kind: DenseKind) -> Result<(), AccessError> {
        match kind {
            DenseKind::Int32 => {
                let word = load_store_unsigned_word(size, MemOp::Store, STORE_VALUE, ADDRESS, 0)
                    .map_err(AccessError::Encode)?;
                self.enc.emit_instruction_word(word);
            }
            DenseKind::Float64 => {
                materialize(self.enc, DOUBLE_ENCODE_OFFSET, SCRATCH2)
                    .map_err(AccessError::Encode)?;
                let word = add_sub_reg_word(
                    DataSize::X,
                    AddOp::Sub,
                    STORE_VALUE,
                    STORE_VALUE,
                    SCRATCH2,
                    Shift::Lsl,
                    0,
                )
                .map_err(AccessError::Encode)?;
                self.enc.emit_instruction_word(word);
                let word = load_store_unsigned_word(size, MemOp::Store, STORE_VALUE, ADDRESS, 0)
                    .map_err(AccessError::Encode)?;
                self.enc.emit_instruction_word(word);
            }
            DenseKind::Value => {
                return Err(AccessError::StoreNeedsBarrier {
                    kind: DenseKind::Value,
                });
            }
        }
        Ok(())
    }
}

/// Lower a descriptor and access kind into bounded ARM64 words.
pub fn compile_plan(
    descriptor: AccessDescriptor,
    kind: AccessKind,
    bytecode_pc: usize,
    epoch: u64,
) -> Result<AccessPlan, AccessError> {
    compile_plan_with_mode(descriptor, kind, bytecode_pc, epoch, PlanMode::Full)
}

pub fn compile_plan_with_mode(
    descriptor: AccessDescriptor,
    kind: AccessKind,
    bytecode_pc: usize,
    epoch: u64,
    mode: PlanMode,
) -> Result<AccessPlan, AccessError> {
    let mut enc = AArch64Encoder::with_capacity(64);
    let slow = enc.new_label();
    let done = enc.new_label();
    materialize(&mut enc, NUMBER_TAG, TAG).map_err(AccessError::Encode)?;
    materialize(&mut enc, 0, FAILURE).map_err(AccessError::Encode)?;
    let mut lowering = Lowering {
        enc: &mut enc,
        slow,
        guards: Vec::new(),
        branches: Vec::new(),
    };

    if mode == PlanMode::Full {
        lowering.guard_compare(
            SHAPE,
            u64::from(descriptor.shape()),
            AccessGuard::Shape {
                expected: descriptor.shape(),
            },
        )?;
        lowering.guard_compare(
            PROTOTYPE,
            u64::from(descriptor.prototype()),
            AccessGuard::Prototype {
                expected: descriptor.prototype(),
            },
        )?;
        lowering.guard_compare(
            LENGTH,
            u64::from(descriptor.length()),
            AccessGuard::Length {
                expected: descriptor.length(),
            },
        )?;
    }

    match descriptor {
        AccessDescriptor::Dense(descriptor) => {
            lowering.require_number()?;
            lowering.bounds(descriptor.length)?;
            lowering.address(0, descriptor.kind.shift())?;
            match kind {
                AccessKind::Load => {
                    lowering.load(
                        if descriptor.kind == DenseKind::Int32 {
                            MemSize::W
                        } else {
                            MemSize::X
                        },
                        descriptor.kind,
                    )?;
                    if descriptor.may_have_holes {
                        materialize(lowering.enc, descriptor.hole_sentinel, SCRATCH2)
                            .map_err(AccessError::Encode)?;
                        let word = compare_reg_word(
                            DataSize::X,
                            AddOp::Sub,
                            BASE,
                            SCRATCH2,
                            Shift::Lsl,
                            0,
                        )
                        .map_err(AccessError::Encode)?;
                        lowering.enc.emit_instruction_word(word);
                        lowering.branch(
                            Condition::Eq,
                            AccessGuard::Hole {
                                sentinel: descriptor.hole_sentinel,
                            },
                        )?;
                    }
                }
                AccessKind::Store => {
                    if descriptor.kind == DenseKind::Value {
                        return Err(AccessError::StoreNeedsBarrier {
                            kind: DenseKind::Value,
                        });
                    }
                    let word = logical_shifted_reg_word(
                        DataSize::X,
                        LogicalOp::And,
                        SCRATCH,
                        STORE_VALUE,
                        TAG,
                        Shift::Lsl,
                        0,
                        false,
                    )
                    .map_err(AccessError::Encode)?;
                    lowering.enc.emit_instruction_word(word);
                    if descriptor.kind == DenseKind::Int32 {
                        let word =
                            compare_reg_word(DataSize::X, AddOp::Sub, SCRATCH, TAG, Shift::Lsl, 0)
                                .map_err(AccessError::Encode)?;
                        lowering.enc.emit_instruction_word(word);
                        lowering.branch(Condition::Ne, AccessGuard::StoreValueKind)?;
                    } else {
                        let word =
                            compare_reg_word(DataSize::X, AddOp::Sub, SCRATCH, TAG, Shift::Lsl, 0)
                                .map_err(AccessError::Encode)?;
                        lowering.enc.emit_instruction_word(word);
                        lowering.branch(Condition::Eq, AccessGuard::StoreValueKind)?;
                    }
                    lowering.store(
                        if descriptor.kind == DenseKind::Int32 {
                            MemSize::W
                        } else {
                            MemSize::X
                        },
                        descriptor.kind,
                    )?;
                }
            }
        }
        AccessDescriptor::TypedView(descriptor) => {
            lowering.require_number()?;
            lowering.bounds(descriptor.length)?;
            if descriptor.detachable {
                materialize(lowering.enc, 1, SCRATCH2).map_err(AccessError::Encode)?;
                let word = logical_shifted_reg_word(
                    DataSize::X,
                    LogicalOp::Ands,
                    Gpr::ZR,
                    STATUS,
                    SCRATCH2,
                    Shift::Lsl,
                    0,
                    false,
                )
                .map_err(AccessError::Encode)?;
                lowering.enc.emit_instruction_word(word);
                lowering.branch(Condition::Ne, AccessGuard::Detached)?;
            }
            lowering.address(descriptor.byte_offset, descriptor.kind.shift())?;
            match kind {
                AccessKind::Load => lowering.typed_load(descriptor.kind)?,
                AccessKind::Store => lowering.typed_store(descriptor.kind)?,
            }
        }
    }

    let guards = std::mem::take(&mut lowering.guards);
    let guard_branches = std::mem::take(&mut lowering.branches);
    drop(lowering);
    enc.b_label(done).map_err(AccessError::Label)?;
    let slow_offset = enc.bind_label(slow).map_err(AccessError::Label)?;
    materialize(&mut enc, 1, FAILURE).map_err(AccessError::Encode)?;
    enc.bind_label(done).map_err(AccessError::Label)?;
    enc.emit_instruction_word(ret_word(Gpr::LR));
    enc.resolve_labels().map_err(AccessError::Label)?;
    let words = enc
        .bytes()
        .as_chunks::<4>()
        .0
        .iter()
        .copied()
        .map(u32::from_le_bytes)
        .collect();
    Ok(AccessPlan {
        bytecode_pc,
        kind,
        descriptor,
        words,
        guards,
        guard_branches,
        slow_offset,
        epoch,
    })
}

/// Runtime facts and bounded memory for the software model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessContext {
    pub base: u64,
    pub memory_len: u64,
    pub shape_id: u32,
    pub prototype_id: u32,
    pub length: u32,
    pub status: u32,
    pub epoch: u64,
    pub key: u64,
    pub store_value: u64,
    pub memory: BTreeMap<u64, u64>,
}

impl AccessContext {
    pub fn new(
        base: u64,
        memory_len: u64,
        shape_id: u32,
        prototype_id: u32,
        length: u32,
        key: u64,
    ) -> Self {
        Self {
            base,
            memory_len,
            shape_id,
            prototype_id,
            length,
            status: 0,
            epoch: 0,
            key,
            store_value: 0,
            memory: BTreeMap::new(),
        }
    }

    fn address_in_range(&self, address: u64, width: u64) -> bool {
        let Some(end) = address.checked_add(width) else {
            return false;
        };
        let Some(limit) = self.base.checked_add(self.memory_len) else {
            return false;
        };
        address >= self.base && end <= limit
    }
}

/// Measured plan outcomes for a loop or dispatch batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AccessCounters {
    pub validated_loads: usize,
    pub validated_stores: usize,
    pub guard_failures: usize,
    pub fallbacks: usize,
    pub budget_exceeded: usize,
    pub model_errors: usize,
}

impl AccessCounters {
    pub fn record(&mut self, outcome: &AccessOutcome) {
        match outcome {
            AccessOutcome::Loaded { .. } => self.validated_loads += 1,
            AccessOutcome::Stored { .. } => self.validated_stores += 1,
            AccessOutcome::GuardFailed { .. } => self.guard_failures += 1,
            AccessOutcome::Fallback { .. } => self.fallbacks += 1,
            AccessOutcome::BudgetExceeded { .. } => self.budget_exceeded += 1,
            AccessOutcome::ModelError { .. } => self.model_errors += 1,
        }
    }

    #[must_use]
    pub fn declined(&self) -> usize {
        self.guard_failures + self.fallbacks + self.budget_exceeded + self.model_errors
    }
}

/// Result of bounded plan execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccessOutcome {
    Loaded {
        value: u64,
        steps: usize,
    },
    Stored {
        steps: usize,
        memory: BTreeMap<u64, u64>,
    },
    GuardFailed {
        reason: AccessGuard,
        pc: usize,
        steps: usize,
        budget_after: usize,
    },
    Fallback {
        pc: usize,
        budget_before: usize,
        budget_after: usize,
    },
    BudgetExceeded {
        pc: usize,
        steps: usize,
    },
    ModelError {
        pc: usize,
        reason: &'static str,
    },
}

impl AccessOutcome {
    #[must_use]
    pub fn pc(&self) -> Option<usize> {
        match self {
            Self::GuardFailed { pc, .. }
            | Self::Fallback { pc, .. }
            | Self::BudgetExceeded { pc, .. }
            | Self::ModelError { pc, .. } => Some(*pc),
            Self::Loaded { .. } | Self::Stored { .. } => None,
        }
    }
}

fn sign_extend(value: u32, bits: u32) -> i64 {
    (((value << (32 - bits)) as i32) >> (32 - bits)) as i64
}

fn eval_cond(condition: u32, flags: (bool, bool, bool, bool)) -> bool {
    let (n, z, c, v) = flags;
    match condition {
        0x0 => z,
        0x1 => !z,
        0x2 => c,
        0x3 => !c,
        0x4 => n,
        0x5 => !n,
        0x6 => v,
        0x7 => !v,
        0x8 => c && !z,
        0x9 => !c || z,
        0xa => n == v,
        0xb => n != v,
        0xc => !z && n == v,
        0xd => z || n != v,
        _ => false,
    }
}

fn sub_flags(left: u64, right: u64, width: u32) -> (u64, (bool, bool, bool, bool)) {
    if width == 32 {
        let a = left as u32;
        let b = right as u32;
        let result = a.wrapping_sub(b);
        (
            u64::from(result),
            (
                (result as i32) < 0,
                result == 0,
                a >= b,
                (a as i32).checked_sub(b as i32).is_none(),
            ),
        )
    } else {
        let result = left.wrapping_sub(right);
        (
            result,
            (
                (result as i64) < 0,
                result == 0,
                left >= right,
                (left as i64).checked_sub(right as i64).is_none(),
            ),
        )
    }
}

fn add_flags(left: u64, right: u64, width: u32) -> (u64, (bool, bool, bool, bool)) {
    if width == 32 {
        let a = left as u32;
        let b = right as u32;
        let result = a.wrapping_add(b);
        (
            u64::from(result),
            (
                (result as i32) < 0,
                result == 0,
                result < a,
                (a as i32).checked_add(b as i32).is_none(),
            ),
        )
    } else {
        let result = left.wrapping_add(right);
        (
            result,
            (
                (result as i64) < 0,
                result == 0,
                result < left,
                (left as i64).checked_add(right as i64).is_none(),
            ),
        )
    }
}

fn fp_flags(left: f64, right: f64) -> (bool, bool, bool, bool) {
    match left.partial_cmp(&right) {
        None => (false, false, true, true),
        Some(std::cmp::Ordering::Less) => (true, false, false, false),
        Some(std::cmp::Ordering::Equal) => (false, true, true, false),
        Some(std::cmp::Ordering::Greater) => (false, false, true, false),
    }
}

impl AccessPlan {
    /// Execute the emitted words in a bounded software model.
    pub fn execute(&self, context: &AccessContext, budget: usize) -> AccessOutcome {
        self.execute_inner(context, budget, &mut Vec::new())
    }

    /// Execute the emitted words and return the exact plan-word PC trace.
    pub fn execute_with_trace(
        &self,
        context: &AccessContext,
        budget: usize,
    ) -> (AccessOutcome, Vec<usize>) {
        let mut trace = Vec::new();
        let outcome = self.execute_inner(context, budget, &mut trace);
        (outcome, trace)
    }

    fn execute_inner(
        &self,
        context: &AccessContext,
        budget: usize,
        trace: &mut Vec<usize>,
    ) -> AccessOutcome {
        if !self.is_valid(context.epoch) {
            return AccessOutcome::Fallback {
                pc: self.bytecode_pc,
                budget_before: budget,
                budget_after: budget,
            };
        }
        let mut x = [0u64; 32];
        let mut fpr = [0.0f64; 32];
        x[BASE.code() as usize] = context.base;
        x[KEY.code() as usize] = context.key;
        x[SHAPE.code() as usize] = u64::from(context.shape_id);
        x[PROTOTYPE.code() as usize] = u64::from(context.prototype_id);
        x[STATUS.code() as usize] = u64::from(context.status);
        x[LENGTH.code() as usize] = u64::from(context.length);
        x[STORE_VALUE.code() as usize] = context.store_value;
        let mut memory = context.memory.clone();
        let mut flags = (false, false, false, false);
        let mut pc = 0usize;
        let mut steps = 0usize;
        let limit = budget.min(MODEL_STEP_LIMIT);

        while pc < self.words.len() * 4 {
            if steps >= limit {
                return AccessOutcome::BudgetExceeded {
                    pc: self.bytecode_pc,
                    steps,
                };
            }
            if pc == self.slow_offset {
                return AccessOutcome::GuardFailed {
                    reason: AccessGuard::Unknown,
                    pc: self.bytecode_pc,
                    steps,
                    budget_after: budget.saturating_sub(steps),
                };
            }
            steps += 1;
            trace.push(pc);
            let word = self.words[pc / 4];
            let next = pc + 4;
            if word == ret_word(Gpr::LR) {
                if x[FAILURE.code() as usize] != 0 {
                    return AccessOutcome::GuardFailed {
                        reason: AccessGuard::Unknown,
                        pc: self.bytecode_pc,
                        steps,
                        budget_after: budget.saturating_sub(steps),
                    };
                }
                return match self.kind {
                    AccessKind::Load => AccessOutcome::Loaded {
                        value: x[BASE.code() as usize],
                        steps,
                    },
                    AccessKind::Store => AccessOutcome::Stored { steps, memory },
                };
            }
            if word & 0xFC00_0000 == 0x1400_0000 {
                let target = (pc as i64 + sign_extend(word & 0x03ff_ffff, 26) * 4) as usize;
                pc = target;
                continue;
            }
            if word & 0xFF00_0010 == 0x5400_0000 {
                let condition = word & 0xf;
                let target = (pc as i64 + sign_extend((word >> 5) & 0x7ffff, 19) * 4) as usize;
                if eval_cond(condition, flags) {
                    if target == self.slow_offset {
                        let reason = self
                            .guard_branches
                            .iter()
                            .find(|(offset, _)| *offset == pc)
                            .map(|(_, guard)| *guard)
                            .unwrap_or(AccessGuard::Unknown);
                        return AccessOutcome::GuardFailed {
                            reason,
                            pc: self.bytecode_pc,
                            steps,
                            budget_after: budget.saturating_sub(steps),
                        };
                    }
                    pc = target;
                } else {
                    pc = next;
                }
                continue;
            }
            if word & 0x1F00_0000 == 0x1200_0000 {
                let opc = (word >> 29) & 3;
                let hw = (word >> 21) & 3;
                let imm16 = u64::from((word >> 5) & 0xffff);
                let rd = (word & 0x1f) as usize;
                let shift = hw * 16;
                let mask = 0xffffu64 << shift;
                match opc {
                    0 => x[rd] = !(imm16 << shift),
                    2 => x[rd] = imm16 << shift,
                    3 => x[rd] = (x[rd] & !mask) | (imm16 << shift),
                    _ => {
                        return AccessOutcome::ModelError {
                            pc: self.bytecode_pc,
                            reason: "unexpected move-wide",
                        };
                    }
                }
                pc = next;
                continue;
            }
            if word & 0x1F00_0000 == 0x1100_0000 {
                let sf = (word >> 31) & 1;
                let op = (word >> 30) & 1;
                let set_flags = (word >> 29) & 1;
                let shift = (word >> 22) & 1;
                let imm12 = u64::from((word >> 10) & 0xfff) << (shift * 12);
                let rn = (word >> 5) & 0x1f;
                let rd = (word & 0x1f) as usize;
                let width = if sf == 1 { 64 } else { 32 };
                let left = if rn == 31 { 0 } else { x[rn as usize] };
                let (result, new_flags) = if op == 0 {
                    add_flags(left, imm12, width)
                } else {
                    sub_flags(left, imm12, width)
                };
                if set_flags == 1 {
                    flags = new_flags;
                } else if rd != 31 {
                    x[rd] = result;
                }
                pc = next;
                continue;
            }
            if word & 0x1F00_0000 == 0x0B00_0000 {
                let sf = (word >> 31) & 1;
                let op = (word >> 30) & 1;
                let set_flags = (word >> 29) & 1;
                let shift = (word >> 22) & 3;
                let amount = (word >> 10) & 0x3f;
                let rm = (word >> 16) & 0x1f;
                let rn = (word >> 5) & 0x1f;
                let rd = (word & 0x1f) as usize;
                let width = if sf == 1 { 64 } else { 32 };
                let right = match shift {
                    0 => x[rm as usize] << amount,
                    1 => x[rm as usize] >> amount,
                    2 => ((x[rm as usize] as i64) >> amount) as u64,
                    _ => {
                        return AccessOutcome::ModelError {
                            pc: self.bytecode_pc,
                            reason: "unexpected shift",
                        };
                    }
                };
                let left = if rn == 31 { 0 } else { x[rn as usize] };
                let (result, new_flags) = if op == 0 {
                    add_flags(left, right, width)
                } else {
                    sub_flags(left, right, width)
                };
                if set_flags == 1 {
                    flags = new_flags;
                } else if rd != 31 {
                    x[rd] = result;
                }
                pc = next;
                continue;
            }
            if word & 0x1F00_0000 == 0x0A00_0000 {
                let sf = (word >> 31) & 1;
                let opc = (word >> 29) & 3;
                let negate = (word >> 21) & 1;
                let rm = (word >> 16) & 0x1f;
                let rn = (word >> 5) & 0x1f;
                let rd = (word & 0x1f) as usize;
                let left = if rn == 31 { 0 } else { x[rn as usize] };
                let right = if negate == 1 {
                    !x[rm as usize]
                } else {
                    x[rm as usize]
                };
                let full = match opc {
                    0 | 3 => left & right,
                    1 => left | right,
                    2 => left ^ right,
                    _ => unreachable!(),
                };
                let result = if sf == 1 { full } else { full & 0xffff_ffff };
                if opc == 3 {
                    let negative = if sf == 1 {
                        (result as i64) < 0
                    } else {
                        (result as u32 as i32) < 0
                    };
                    flags = (negative, result == 0, false, false);
                } else if rd != 31 {
                    x[rd] = result;
                }
                pc = next;
                continue;
            }
            let memory_class = word & 0xFFC0_0000;
            if matches!(
                memory_class,
                0xF940_0000
                    | 0xF900_0000
                    | 0xB940_0000
                    | 0xB900_0000
                    | 0x3940_0000
                    | 0x7940_0000
                    | 0x39C0_0000
                    | 0x79C0_0000
                    | 0xB980_0000
                    | 0x3900_0000
                    | 0x7900_0000
            ) {
                let (load, width, signed) = match memory_class {
                    0xB940_0000 | 0xB900_0000 => (memory_class == 0xB940_0000, 4u64, false),
                    0xF940_0000 | 0xF900_0000 => (memory_class == 0xF940_0000, 8u64, false),
                    0x3940_0000 => (true, 1, false),
                    0x7940_0000 => (true, 2, false),
                    0x39C0_0000 => (true, 1, true),
                    0x79C0_0000 => (true, 2, true),
                    0xB980_0000 => (true, 4, true),
                    0x3900_0000 => (false, 1, false),
                    0x7900_0000 => (false, 2, false),
                    _ => unreachable!(),
                };
                let imm12 = u64::from((word >> 10) & 0xfff) * width;
                let rn = (word >> 5) & 0x1f;
                let rt = (word & 0x1f) as usize;
                let address = x[rn as usize].wrapping_add(imm12);
                if !context.address_in_range(address, width) {
                    return AccessOutcome::ModelError {
                        pc: self.bytecode_pc,
                        reason: "memory access outside the bounded region",
                    };
                }
                if load {
                    let value = load_bytes(&memory, address, width as u8);
                    x[rt] = if signed {
                        match width {
                            1 => (value as u8 as i8 as i32) as u32 as u64,
                            2 => (value as u16 as i16 as i32) as u32 as u64,
                            4 => (value as u32 as i32 as i64) as u64,
                            _ => value,
                        }
                    } else if width == 8 {
                        value
                    } else {
                        value & ((1u64 << (width * 8)) - 1)
                    };
                } else {
                    store_bytes(&mut memory, address, width as u8, x[rt]);
                }
                pc = next;
                continue;
            }
            if matches!(
                memory_class,
                0xBD40_0000 | 0xBD00_0000 | 0xFD40_0000 | 0xFD00_0000
            ) {
                let single = matches!(memory_class, 0xBD40_0000 | 0xBD00_0000);
                let load = matches!(memory_class, 0xBD40_0000 | 0xFD40_0000);
                let width = if single { 4u64 } else { 8u64 };
                let imm12 = u64::from((word >> 10) & 0xfff) * width;
                let rn = (word >> 5) & 0x1f;
                let rt = (word & 0x1f) as usize;
                let address = x[rn as usize].wrapping_add(imm12);
                if !context.address_in_range(address, width) {
                    return AccessOutcome::ModelError {
                        pc: self.bytecode_pc,
                        reason: "fp access outside the bounded region",
                    };
                }
                if load {
                    let bits = load_bytes(&memory, address, width as u8);
                    fpr[rt] = if single {
                        f64::from(f32::from_bits(bits as u32))
                    } else {
                        f64::from_bits(bits)
                    };
                } else {
                    let bits = if single {
                        u64::from((fpr[rt] as f32).to_bits())
                    } else {
                        fpr[rt].to_bits()
                    };
                    store_bytes(&mut memory, address, width as u8, bits);
                }
                pc = next;
                continue;
            }
            if word & 0xFFFF_FC00 == 0x1E22_C000 {
                let rn = (word >> 5) & 0x1f;
                let rd = (word & 0x1f) as usize;
                fpr[rd] = f64::from(fpr[rn as usize] as f32);
                pc = next;
                continue;
            }
            if word & 0xFFFF_FC00 == 0x1E62_4000 {
                let rn = (word >> 5) & 0x1f;
                let rd = (word & 0x1f) as usize;
                fpr[rd] = f64::from(fpr[rn as usize] as f32);
                pc = next;
                continue;
            }
            if word & 0xFFFF_FC00 == 0x1E62_0000 || word & 0xFFFF_FC00 == 0x1E63_0000 {
                let unsigned = word & 0xFFFF_FC00 == 0x1E63_0000;
                let rn = (word >> 5) & 0x1f;
                let rd = (word & 0x1f) as usize;
                fpr[rd] = if unsigned {
                    (x[rn as usize] as u32) as f64
                } else {
                    (x[rn as usize] as u32 as i32) as f64
                };
                pc = next;
                continue;
            }
            if word & 0xFFFF_FC00 == 0x1E78_0000 || word & 0xFFFF_FC00 == 0x1E79_0000 {
                let unsigned = word & 0xFFFF_FC00 == 0x1E79_0000;
                let rn = (word >> 5) & 0x1f;
                let rd = (word & 0x1f) as usize;
                x[rd] = if unsigned {
                    u64::from(fpr[rn as usize] as u32)
                } else {
                    (fpr[rn as usize] as i32) as u32 as u64
                };
                pc = next;
                continue;
            }
            if word & 0xFFE0_0C00 == 0x1E60_0000 {
                let opcode2 = word & 0xf;
                let rn = (word >> 5) & 0x1f;
                let rm = (word >> 16) & 0x1f;
                flags = if opcode2 == 8 {
                    fp_flags(fpr[rn as usize], 0.0)
                } else {
                    fp_flags(fpr[rn as usize], fpr[rm as usize])
                };
                pc = next;
                continue;
            }
            if word & 0xFFFF_FC00 == 0x9E67_0000 {
                let rn = (word >> 5) & 0x1f;
                let rd = (word & 0x1f) as usize;
                fpr[rd] = f64::from_bits(x[rn as usize]);
                pc = next;
                continue;
            }
            if word & 0xFFFF_FC00 == 0x9E66_0000 {
                let rn = (word >> 5) & 0x1f;
                let rd = (word & 0x1f) as usize;
                x[rd] = fpr[rn as usize].to_bits();
                pc = next;
                continue;
            }
            return AccessOutcome::ModelError {
                pc: self.bytecode_pc,
                reason: "unexpected instruction word",
            };
        }
        AccessOutcome::ModelError {
            pc: self.bytecode_pc,
            reason: "plan fell off the end",
        }
    }
}

/// Reference value for a load from a dense array or typed view descriptor.
#[must_use]
fn load_bytes(storage: &BTreeMap<u64, u64>, address: u64, width: u8) -> u64 {
    let mut value = 0u64;
    for index in 0..width {
        let byte = storage
            .get(&(address + u64::from(index)))
            .copied()
            .unwrap_or(0)
            & 0xff;
        value |= byte << (u64::from(index) * 8);
    }
    value
}

fn store_bytes(storage: &mut BTreeMap<u64, u64>, address: u64, width: u8, value: u64) {
    for index in 0..width {
        storage.insert(
            address + u64::from(index),
            (value >> (u64::from(index) * 8)) & 0xff,
        );
    }
}

fn value_number(value: u64) -> Option<f64> {
    let bits = ValueBits::from_raw(value);
    if bits.is_int32() {
        Some((value as u32 as i32) as f64)
    } else {
        bits.as_double()
    }
}

fn to_int32(value: f64) -> i32 {
    if !value.is_finite() {
        return 0;
    }
    let modulo = value.trunc().rem_euclid(4_294_967_296.0);
    (modulo as u32) as i32
}

fn to_uint32(value: f64) -> u32 {
    if !value.is_finite() {
        return 0;
    }
    value.trunc().rem_euclid(4_294_967_296.0) as u32
}

fn clamp_u8(value: f64) -> u8 {
    if value.is_nan() || value <= 0.0 {
        return 0;
    }
    if value >= 255.0 {
        return 255;
    }
    let floor = value.floor();
    let fraction = value - floor;
    if fraction < 0.5 {
        floor as u8
    } else if fraction > 0.5 {
        (floor + 1.0) as u8
    } else if (floor as u64).is_multiple_of(2) {
        floor as u8
    } else {
        (floor + 1.0) as u8
    }
}

/// Apply the JavaScript typed-array store semantics to a descriptor.
pub fn reference_store(
    descriptor: AccessDescriptor,
    key: u32,
    value: u64,
    storage: &mut BTreeMap<u64, u64>,
    base: u64,
) -> Option<()> {
    let (offset, size) = descriptor.accessed_range(key)?;
    let address = base.checked_add(offset)?;
    match descriptor {
        AccessDescriptor::Dense(descriptor) => match descriptor.kind {
            DenseKind::Int32 => {
                if !ValueBits::from_raw(value).is_int32() {
                    return None;
                }
                store_bytes(storage, address, 4, value);
            }
            DenseKind::Float64 => {
                let number = value_number(value)?;
                store_bytes(
                    storage,
                    address,
                    8,
                    crate::values::purify_nan(number).to_bits(),
                );
            }
            DenseKind::Value => store_bytes(storage, address, 8, value),
        },
        AccessDescriptor::TypedView(descriptor) => match descriptor.kind {
            TypedKind::Int8 => {
                let number = value_number(value)?;
                let integer = if ValueBits::from_raw(value).is_int32() {
                    value as u32 as i32
                } else {
                    to_int32(number)
                };
                store_bytes(storage, address, 1, u64::from(integer as i8 as u8));
            }
            TypedKind::Uint8 => {
                let integer = if ValueBits::from_raw(value).is_int32() {
                    value as u32
                } else {
                    to_uint32(value_number(value)?)
                };
                store_bytes(storage, address, 1, u64::from(integer as u8));
            }
            TypedKind::Uint8Clamped => {
                let integer = if ValueBits::from_raw(value).is_int32() {
                    (value as u32 as i32).clamp(0, 255) as u8
                } else {
                    clamp_u8(value_number(value)?)
                };
                store_bytes(storage, address, 1, u64::from(integer));
            }
            TypedKind::Int16 => {
                let integer = if ValueBits::from_raw(value).is_int32() {
                    value as u32 as i32
                } else {
                    to_int32(value_number(value)?)
                };
                store_bytes(storage, address, 2, u64::from(integer as i16 as u16));
            }
            TypedKind::Uint16 => {
                let integer = if ValueBits::from_raw(value).is_int32() {
                    value as u32
                } else {
                    to_uint32(value_number(value)?)
                };
                store_bytes(storage, address, 2, u64::from(integer as u16));
            }
            TypedKind::Int32 => {
                let integer = if ValueBits::from_raw(value).is_int32() {
                    value as u32 as i32
                } else {
                    to_int32(value_number(value)?)
                };
                store_bytes(storage, address, 4, u64::from(integer as u32));
            }
            TypedKind::Uint32 => {
                let integer = if ValueBits::from_raw(value).is_int32() {
                    value as u32
                } else {
                    to_uint32(value_number(value)?)
                };
                store_bytes(storage, address, 4, u64::from(integer));
            }
            TypedKind::Float32 => {
                let number = value_number(value)?;
                let float = number as f32;
                let bits = if float.is_nan() {
                    0x7fc0_0000
                } else {
                    float.to_bits()
                };
                store_bytes(storage, address, 4, u64::from(bits));
            }
            TypedKind::Float64 => {
                let number = value_number(value)?;
                store_bytes(
                    storage,
                    address,
                    8,
                    crate::values::purify_nan(number).to_bits(),
                );
            }
        },
    }
    let _ = size;
    Some(())
}

fn encoded_double(value: f64) -> u64 {
    let value = crate::values::purify_nan(value);
    ValueBits::encode_double(value)
        .map(|bits| bits.raw())
        .unwrap_or_else(|_| ValueBits::from_number_purified(value).raw())
}

pub fn reference_load(
    descriptor: AccessDescriptor,
    key: u32,
    storage: &BTreeMap<u64, u64>,
    base: u64,
) -> Option<u64> {
    let (offset, size) = descriptor.accessed_range(key)?;
    let address = base.checked_add(offset)?;
    let raw = load_bytes(storage, address, size);
    match descriptor {
        AccessDescriptor::Dense(descriptor) => match descriptor.kind {
            DenseKind::Int32 => Some(ValueBits::from_i32(raw as u32 as i32).raw()),
            DenseKind::Float64 => Some(encoded_double(f64::from_bits(raw))),
            DenseKind::Value => Some(raw),
        },
        AccessDescriptor::TypedView(descriptor) => match descriptor.kind {
            TypedKind::Int8 => Some(ValueBits::from_i32(i32::from(raw as u8 as i8)).raw()),
            TypedKind::Uint8 | TypedKind::Uint8Clamped => {
                Some(ValueBits::from_i32((raw & 0xff) as i32).raw())
            }
            TypedKind::Int16 => Some(ValueBits::from_i32(i32::from(raw as u16 as i16)).raw()),
            TypedKind::Uint16 => Some(ValueBits::from_i32((raw & 0xffff) as i32).raw()),
            TypedKind::Int32 => Some(ValueBits::from_i32(raw as u32 as i32).raw()),
            TypedKind::Uint32 => {
                let value = raw as u32;
                if value <= i32::MAX as u32 {
                    Some(ValueBits::from_i32(value as i32).raw())
                } else {
                    Some(encoded_double(f64::from(value)))
                }
            }
            TypedKind::Float32 => {
                let value = f32::from_bits(raw as u32);
                Some(encoded_double(f64::from(value)))
            }
            TypedKind::Float64 => Some(encoded_double(f64::from_bits(raw))),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptor_limits_are_checked() {
        assert!(
            DenseArrayDescriptor::new(1, 2, MAX_LENGTH + 1, DenseKind::Int32, false, 0).is_err()
        );
        assert!(DenseArrayDescriptor::new(1, 2, 4, DenseKind::Int32, true, 0).is_err());
        assert!(TypedViewDescriptor::new(1, 2, TypedKind::Float64, 4, 4, 1, false).is_err());
    }

    #[test]
    fn plan_word_count_is_bounded() {
        let descriptor = AccessDescriptor::Dense(
            DenseArrayDescriptor::new(1, 2, 4, DenseKind::Int32, false, 0).unwrap(),
        );
        let plan = compile_plan(descriptor, AccessKind::Load, 7, 1).unwrap();
        assert!(plan.instruction_count() < 64);
        assert_eq!(plan.fallback_pc(), 7);
    }
}
