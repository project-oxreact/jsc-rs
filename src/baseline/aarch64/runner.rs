// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/runtime/{Butterfly.h,IndexingHeader.h,JSArrayBufferView.h}
//   Source/JavaScriptCore/jit/JITPropertyAccess.cpp
// See src/baseline/WEBKIT-LICENSES for complete original notices and terms.

//! Opt-in, bounded, safe runner for compiled real function bytecode.
//!
//! The runner consumes the decoded frontend instructions, the validated
//! register/home map and indexed-access handoff sites produced by
//! [`super::script::compile_block`]. It owns bounded runtime arrays, views and
//! shared buffers, services each indexed access with a checked
//! [`super::access::AccessPlan`] or the reference access semantics, and never
//! publishes code or uses unsafe. Object descriptors are pointer-free; the
//! runner's live buffer bytes live in its own byte-addressed model.
//!
//! This is not native execution and is not wired into the shared dispatcher.

use std::collections::BTreeMap;

use crate::bytecode::{DecodeError, Value, instructions};
use crate::compiler::BlockView;
use crate::interpreter::RuntimeValue;
use crate::values::ValueBits;

use super::access::{
    AccessContext, AccessDescriptor, AccessError, AccessGuard, AccessKind, AccessOutcome,
    DenseArrayDescriptor, DenseKind, StableDescriptorCache, TypedKind, TypedViewDescriptor,
    reference_load, reference_store,
};
use super::script::{
    AccessHandoffSite, BlockClass, CompiledScriptBlock, ScriptError, TypedStackValue, compile_block,
};

const RUNNER_BASE: u64 = 0x10_0000;
const HOLE_SENTINEL: u64 = 0x7fff;

/// Identifier of one runtime object owned by [`RuntimeObjects`].
pub type ObjectId = u32;

/// Bounds and policy for one runner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunnerConfig {
    pub max_instructions: usize,
    pub max_steps: usize,
    pub max_registers: usize,
    pub max_objects: usize,
    pub max_buffer_bytes: usize,
    pub max_scratch_bytes: usize,
    pub max_plans: usize,
    pub max_slow_events: usize,
    pub force_fallback: bool,
    pub safepoint_interval: Option<usize>,
}

impl Default for RunnerConfig {
    fn default() -> Self {
        Self {
            max_instructions: 4096,
            max_steps: 100_000,
            max_registers: 4096,
            max_objects: 64,
            max_buffer_bytes: 1 << 20,
            max_scratch_bytes: 4096,
            max_plans: 32,
            max_slow_events: 16,
            force_fallback: false,
            safepoint_interval: None,
        }
    }
}

/// Failure from compiling, validating or executing a runner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunnerError {
    Compile(ScriptError),
    Decode(DecodeError),
    Limit {
        what: &'static str,
        limit: usize,
        actual: usize,
    },
    UnsupportedOpcode {
        pc: usize,
        opcode: &'static str,
    },
    UnsupportedCall {
        pc: usize,
    },
    InvalidObject {
        raw: u64,
    },
    InvalidAccess {
        pc: usize,
    },
    InvalidRegister {
        register: i32,
    },
    Access(AccessError),
    StoreDeclined {
        pc: usize,
    },
    StepLimit {
        limit: usize,
    },
    Runtime {
        pc: usize,
        reason: &'static str,
    },
}

impl From<ScriptError> for RunnerError {
    fn from(error: ScriptError) -> Self {
        Self::Compile(error)
    }
}

impl From<AccessError> for RunnerError {
    fn from(error: AccessError) -> Self {
        Self::Access(error)
    }
}

/// One runner argument: a tagged number or a runtime object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunnerArg {
    Number(u64),
    Object(ObjectId),
}

/// Deterministic hot/slow counters for one run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RunnerCounters {
    pub steps: usize,
    pub calls: usize,
    pub hot_loads: usize,
    pub hot_stores: usize,
    pub slow_loads: usize,
    pub slow_stores: usize,
    pub guard_failures: usize,
    pub refreshes: usize,
    pub safepoints: usize,
    pub collections: usize,
    pub plans_compiled: usize,
}

/// Exact pre-operation state captured at an access fallback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunnerSlowEvent {
    pub pc: usize,
    pub resume_pc: usize,
    pub key: u64,
    pub value: Option<u64>,
    pub reason: AccessGuard,
    pub live: Vec<TypedStackValue>,
}

/// Result of one bounded run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunnerOutcome {
    pub value: u64,
    pub counters: RunnerCounters,
    pub slow_events: Vec<RunnerSlowEvent>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DenseArray {
    shape: u32,
    prototype: u32,
    elements: Vec<Option<u64>>,
    epoch: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Buffer {
    bytes: Vec<u8>,
    epoch: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TypedView {
    shape: u32,
    prototype: u32,
    kind: TypedKind,
    length: u32,
    byte_offset: u32,
    buffer: usize,
    detached: bool,
    length_tracking: bool,
    epoch: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Object {
    Dense(DenseArray),
    View(TypedView),
}

/// Owned, bounded runtime arrays, buffers and views.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeObjects {
    objects: Vec<Object>,
    buffers: Vec<Buffer>,
    max_objects: usize,
    max_buffer_bytes: usize,
    safepoints: usize,
}

impl RuntimeObjects {
    #[must_use]
    pub fn new(config: RunnerConfig) -> Self {
        Self {
            objects: Vec::new(),
            buffers: Vec::new(),
            max_objects: config.max_objects,
            max_buffer_bytes: config.max_buffer_bytes,
            safepoints: 0,
        }
    }

    /// Synthetic cell-like raw value for an object argument.
    #[must_use]
    pub fn handle(id: ObjectId) -> u64 {
        0x1000 | u64::from(id)
    }

    pub(crate) fn object_id(raw: u64) -> Option<ObjectId> {
        if raw & 0xffff_ffff_ffff_f000 == 0x1000 {
            Some((raw & 0xfff) as ObjectId)
        } else {
            None
        }
    }

    pub fn add_dense(
        &mut self,
        elements: Vec<Option<u64>>,
        shape: u32,
        prototype: u32,
    ) -> Result<ObjectId, RunnerError> {
        self.check_object_count()?;
        self.check_buffer(elements.len().saturating_mul(4))?;
        let id = self.objects.len() as ObjectId;
        self.objects.push(Object::Dense(DenseArray {
            shape,
            prototype,
            elements,
            epoch: 1,
        }));
        Ok(id)
    }

    pub fn add_buffer(&mut self, bytes: Vec<u8>) -> Result<ObjectId, RunnerError> {
        self.check_buffer(bytes.len())?;
        let id = self.buffers.len() as ObjectId;
        self.buffers.push(Buffer { bytes, epoch: 1 });
        Ok(id)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_view(
        &mut self,
        shape: u32,
        prototype: u32,
        kind: TypedKind,
        buffer: ObjectId,
        length: u32,
        byte_offset: u32,
        detachable: bool,
    ) -> Result<ObjectId, RunnerError> {
        self.check_object_count()?;
        if self.buffers.get(buffer as usize).is_none() {
            return Err(RunnerError::InvalidObject {
                raw: u64::from(buffer),
            });
        }
        TypedViewDescriptor::new(
            shape,
            prototype,
            kind,
            length,
            byte_offset,
            buffer,
            detachable,
        )?;
        let id = self.objects.len() as ObjectId;
        self.objects.push(Object::View(TypedView {
            shape,
            prototype,
            kind,
            length,
            byte_offset,
            buffer: buffer as usize,
            detached: false,
            length_tracking: false,
            epoch: 1,
        }));
        Ok(id)
    }

    /// Add a resizable view whose length follows its backing buffer.
    pub fn add_tracking_view(
        &mut self,
        shape: u32,
        prototype: u32,
        kind: TypedKind,
        buffer: ObjectId,
        byte_offset: u32,
        detachable: bool,
    ) -> Result<ObjectId, RunnerError> {
        self.check_object_count()?;
        let Some(backing) = self.buffers.get(buffer as usize) else {
            return Err(RunnerError::InvalidObject {
                raw: u64::from(buffer),
            });
        };
        let element_size = u64::from(kind.element_size());
        let available = (backing.bytes.len() as u64).saturating_sub(u64::from(byte_offset));
        let length = (available / element_size) as u32;
        TypedViewDescriptor::new(
            shape,
            prototype,
            kind,
            length,
            byte_offset,
            buffer,
            detachable,
        )?;
        let id = self.objects.len() as ObjectId;
        self.objects.push(Object::View(TypedView {
            shape,
            prototype,
            kind,
            length,
            byte_offset,
            buffer: buffer as usize,
            detached: false,
            length_tracking: true,
            epoch: 1,
        }));
        Ok(id)
    }

    fn check_object_count(&self) -> Result<(), RunnerError> {
        if self.objects.len() >= self.max_objects {
            return Err(RunnerError::Limit {
                what: "objects",
                limit: self.max_objects,
                actual: self.objects.len() + 1,
            });
        }
        Ok(())
    }

    fn check_buffer(&self, bytes: usize) -> Result<(), RunnerError> {
        if bytes > self.max_buffer_bytes {
            return Err(RunnerError::Limit {
                what: "buffer-bytes",
                limit: self.max_buffer_bytes,
                actual: bytes,
            });
        }
        Ok(())
    }

    fn object(&self, id: ObjectId) -> Result<&Object, RunnerError> {
        self.objects
            .get(id as usize)
            .ok_or(RunnerError::InvalidObject { raw: u64::from(id) })
    }

    fn object_mut(&mut self, id: ObjectId) -> Result<&mut Object, RunnerError> {
        self.objects
            .get_mut(id as usize)
            .ok_or(RunnerError::InvalidObject { raw: u64::from(id) })
    }

    pub(crate) fn descriptor(&self, id: ObjectId) -> Result<AccessDescriptor, RunnerError> {
        match self.object(id)? {
            Object::Dense(array) => Ok(AccessDescriptor::Dense(DenseArrayDescriptor::new(
                array.shape,
                array.prototype,
                array.elements.len() as u32,
                DenseKind::Int32,
                array.elements.iter().any(Option::is_none),
                ValueBits::from_i32(HOLE_SENTINEL as i32).raw(),
            )?)),
            Object::View(view) => Ok(AccessDescriptor::TypedView(
                TypedViewDescriptor::new(
                    view.shape,
                    view.prototype,
                    view.kind,
                    view.length,
                    view.byte_offset,
                    view.buffer as u32,
                    true,
                )?
                .with_length_tracking(view.length_tracking),
            )),
        }
    }

    pub(crate) fn epoch(&self, id: ObjectId) -> Result<u64, RunnerError> {
        match self.object(id)? {
            Object::Dense(array) => Ok(array.epoch),
            Object::View(view) => Ok(view.epoch ^ self.buffers[view.buffer].epoch),
        }
    }

    pub(crate) fn context(
        &self,
        id: ObjectId,
        key: u64,
        store_value: u64,
    ) -> Result<AccessContext, RunnerError> {
        let descriptor = self.descriptor(id)?;
        let epoch = self.epoch(id)?;
        let mut context = AccessContext::new(
            RUNNER_BASE,
            self.memory_len(id)?,
            descriptor.shape(),
            descriptor.prototype(),
            descriptor.length(),
            key,
        );
        context.epoch = epoch;
        context.store_value = store_value;
        match self.object(id)? {
            Object::Dense(array) => {
                for (index, element) in array.elements.iter().enumerate() {
                    let value = match element {
                        Some(value) => *value as u32,
                        None => HOLE_SENTINEL as u32,
                    };
                    for byte in 0..4u64 {
                        context.memory.insert(
                            RUNNER_BASE + index as u64 * 4 + byte,
                            u64::from(((value >> (byte * 8)) & 0xff) as u8),
                        );
                    }
                }
            }
            Object::View(view) => {
                let buffer = &self.buffers[view.buffer];
                for (index, byte) in buffer.bytes.iter().enumerate() {
                    context
                        .memory
                        .insert(RUNNER_BASE + index as u64, u64::from(*byte));
                }
                context.status = u32::from(view.detached);
            }
        }
        Ok(context)
    }

    pub(crate) fn memory_len(&self, id: ObjectId) -> Result<u64, RunnerError> {
        match self.object(id)? {
            Object::Dense(array) => Ok(array.elements.len() as u64 * 4),
            Object::View(view) => Ok(self.buffers[view.buffer].bytes.len() as u64),
        }
    }

    pub(crate) fn apply_store(
        &mut self,
        id: ObjectId,
        memory: &BTreeMap<u64, u64>,
        descriptor: AccessDescriptor,
    ) -> Result<(), RunnerError> {
        match descriptor {
            AccessDescriptor::Dense(_) => {
                let Object::Dense(array) = self.object_mut(id)? else {
                    return Err(RunnerError::Runtime {
                        pc: 0,
                        reason: "object/descriptor mismatch",
                    });
                };
                for (index, element) in array.elements.iter_mut().enumerate() {
                    let address = RUNNER_BASE + index as u64 * 4;
                    let mut raw = 0u64;
                    for byte in 0..4u64 {
                        raw |= (memory.get(&(address + byte)).copied().unwrap_or(0) & 0xff)
                            << (byte * 8);
                    }
                    *element = Some(ValueBits::from_i32(raw as u32 as i32).raw());
                }
            }
            AccessDescriptor::TypedView(descriptor) => {
                let buffer_index = match self.object(id)? {
                    Object::View(view) => view.buffer,
                    _ => {
                        return Err(RunnerError::Runtime {
                            pc: 0,
                            reason: "object/descriptor mismatch",
                        });
                    }
                };
                let start = descriptor.byte_offset as usize;
                let end =
                    start + descriptor.length as usize * descriptor.kind.element_size() as usize;
                let buffer = &mut self.buffers[buffer_index];
                for (index, byte) in buffer.bytes.iter_mut().enumerate().take(end).skip(start) {
                    *byte = memory
                        .get(&(RUNNER_BASE + index as u64))
                        .copied()
                        .unwrap_or(0) as u8;
                }
            }
        }
        Ok(())
    }

    /// Reference load used by the slow path.
    pub fn load(&self, id: ObjectId, key: u64) -> Result<u64, RunnerError> {
        let Some(index) = ValueBits::from_raw(key).is_int32().then_some(key as u32) else {
            return Ok(ValueBits::UNDEFINED.raw());
        };
        match self.object(id)? {
            Object::Dense(array) => {
                if index as usize >= array.elements.len() {
                    return Ok(ValueBits::UNDEFINED.raw());
                }
                Ok(array.elements[index as usize].unwrap_or(ValueBits::UNDEFINED.raw()))
            }
            Object::View(view) => {
                if view.detached || index >= view.length {
                    return Ok(ValueBits::UNDEFINED.raw());
                }
                let descriptor = self.descriptor(id)?;
                let context = self.context(id, key, 0)?;
                Ok(
                    reference_load(descriptor, index, &context.memory, RUNNER_BASE)
                        .unwrap_or(ValueBits::UNDEFINED.raw()),
                )
            }
        }
    }

    /// Reference store used by the slow path.
    pub fn store(&mut self, id: ObjectId, key: u64, value: u64) -> Result<(), RunnerError> {
        let Some(index) = ValueBits::from_raw(key).is_int32().then_some(key as u32) else {
            return Ok(());
        };
        match self.object(id)? {
            Object::Dense(array) => {
                if index as usize >= array.elements.len() {
                    return Ok(());
                }
                if !ValueBits::from_raw(value).is_int32() {
                    return Err(RunnerError::StoreDeclined { pc: index as usize });
                }
                if let Object::Dense(array) = self.object_mut(id)? {
                    array.elements[index as usize] = Some(value);
                }
                Ok(())
            }
            Object::View(view) => {
                if view.detached || index >= view.length {
                    return Ok(());
                }
                let descriptor = self.descriptor(id)?;
                let mut context = self.context(id, key, value)?;
                if reference_store(descriptor, index, value, &mut context.memory, RUNNER_BASE)
                    .is_none()
                {
                    return Err(RunnerError::StoreDeclined { pc: 0 });
                }
                self.apply_store(id, &context.memory, descriptor)?;
                Ok(())
            }
        }
    }

    pub fn mutate_dense(
        &mut self,
        id: ObjectId,
        index: usize,
        value: Option<u64>,
    ) -> Result<(), RunnerError> {
        match self.object_mut(id)? {
            Object::Dense(array) => {
                if index >= array.elements.len() {
                    return Err(RunnerError::InvalidObject { raw: u64::from(id) });
                }
                array.elements[index] = value;
                array.epoch = array.epoch.saturating_add(1);
            }
            _ => return Err(RunnerError::InvalidObject { raw: u64::from(id) }),
        }
        Ok(())
    }

    pub fn resize_view(&mut self, id: ObjectId, length: u32) -> Result<(), RunnerError> {
        let buffer = match self.object(id)? {
            Object::View(view) => view.buffer,
            _ => return Err(RunnerError::InvalidObject { raw: u64::from(id) }),
        };
        let capacity = self.buffers[buffer].bytes.len() as u32;
        match self.object_mut(id)? {
            Object::View(view) => {
                let element_size = u32::from(view.kind.element_size());
                let limit = (capacity.saturating_sub(view.byte_offset)) / element_size;
                if length > view.length && (!view.length_tracking || length > limit) {
                    return Err(RunnerError::Runtime {
                        pc: 0,
                        reason: "view length cannot grow",
                    });
                }
                if length > limit {
                    return Err(RunnerError::Runtime {
                        pc: 0,
                        reason: "view exceeds its backing buffer",
                    });
                }
                view.length = length;
                view.epoch = view.epoch.saturating_add(1);
            }
            _ => return Err(RunnerError::InvalidObject { raw: u64::from(id) }),
        }
        Ok(())
    }

    /// Bump a buffer generation so dependent view plans are invalidated.
    pub fn mutate_buffer(
        &mut self,
        id: ObjectId,
        index: usize,
        byte: u8,
    ) -> Result<(), RunnerError> {
        let Some(buffer) = self.buffers.get_mut(id as usize) else {
            return Err(RunnerError::InvalidObject { raw: u64::from(id) });
        };
        if index >= buffer.bytes.len() {
            return Err(RunnerError::InvalidObject { raw: u64::from(id) });
        }
        buffer.bytes[index] = byte;
        buffer.epoch = buffer.epoch.saturating_add(1);
        Ok(())
    }

    pub fn detach_view(&mut self, id: ObjectId) -> Result<(), RunnerError> {
        match self.object_mut(id)? {
            Object::View(view) => {
                view.detached = true;
                view.epoch = view.epoch.saturating_add(1);
            }
            _ => return Err(RunnerError::InvalidObject { raw: u64::from(id) }),
        }
        Ok(())
    }

    /// Model a collector safepoint by invalidating every descriptor epoch.
    pub fn collector_safepoint(&mut self) {
        self.safepoints += 1;
        for object in &mut self.objects {
            match object {
                Object::Dense(array) => array.epoch = array.epoch.saturating_add(1),
                Object::View(view) => view.epoch = view.epoch.saturating_add(1),
            }
        }
        for buffer in &mut self.buffers {
            buffer.epoch = buffer.epoch.saturating_add(1);
        }
    }

    #[must_use]
    pub fn safepoints(&self) -> usize {
        self.safepoints
    }

    #[must_use]
    pub fn buffer_bytes(&self, id: ObjectId) -> Option<&[u8]> {
        self.buffers
            .get(id as usize)
            .map(|buffer| buffer.bytes.as_slice())
    }
}

#[derive(Debug, Clone)]
struct RunnerOp {
    offset: usize,
    size: usize,
    opcode: u8,
    name: &'static str,
    operands: Vec<Value>,
    branch_target: Option<usize>,
}

pub(crate) fn descriptor_tag(descriptor: AccessDescriptor) -> u64 {
    match descriptor {
        AccessDescriptor::Dense(_) => 0,
        AccessDescriptor::TypedView(view) => {
            let kind = match view.kind {
                TypedKind::Int8 => 1,
                TypedKind::Uint8 => 2,
                TypedKind::Uint8Clamped => 3,
                TypedKind::Int16 => 4,
                TypedKind::Uint16 => 5,
                TypedKind::Int32 => 6,
                TypedKind::Uint32 => 7,
                TypedKind::Float32 => 8,
                TypedKind::Float64 => 9,
            };
            kind + (u64::from(view.byte_offset) << 8)
        }
    }
}

/// An opt-in safe decoded-bytecode runner for one compiled function block.
pub struct ScriptRunner<'a> {
    compiled: CompiledScriptBlock,
    ops: Vec<RunnerOp>,
    index_of: BTreeMap<usize, usize>,
    constants: Vec<RuntimeValue>,
    config: RunnerConfig,
    caches: BTreeMap<(usize, u64), StableDescriptorCache>,
    counters: RunnerCounters,
    slow_events: Vec<RunnerSlowEvent>,
    _block: BlockView<'a>,
}

fn register(operands: &[Value], index: usize) -> Option<i32> {
    match operands.get(index)? {
        Value::Register(register) => Some(*register),
        _ => None,
    }
}

const FIRST_CONSTANT_REGISTER: i32 = 0x4000_0000;

fn constant_index(register: i32) -> Option<u32> {
    (register >= FIRST_CONSTANT_REGISTER).then(|| (register - FIRST_CONSTANT_REGISTER) as u32)
}

fn int(bits: u64) -> Option<i32> {
    ValueBits::from_raw(bits)
        .is_int32()
        .then_some(bits as u32 as i32)
}

fn number(bits: u64) -> Option<f64> {
    if let Some(value) = int(bits) {
        Some(f64::from(value))
    } else {
        ValueBits::from_raw(bits).as_double()
    }
}

fn encoded_number(value: f64) -> u64 {
    let value = crate::values::purify_nan(value);
    ValueBits::encode_double(value)
        .map(|bits| bits.raw())
        .unwrap_or_else(|_| ValueBits::from_number_purified(value).raw())
}

fn binary(opcode: u8, left: u64, right: u64) -> Option<u64> {
    const OP_ADD: u8 = 161;
    const OP_SUB: u8 = 164;
    const OP_MUL: u8 = 162;
    const OP_DIV: u8 = 163;
    if opcode == OP_DIV {
        return Some(encoded_number(number(left)? / number(right)?));
    }
    if let (Some(left), Some(right)) = (int(left), int(right)) {
        let result = match opcode {
            OP_ADD => left.checked_add(right),
            OP_SUB => left.checked_sub(right),
            // Multiplying integer zero by a negative operand produces -0.
            OP_MUL if (left == 0 && right < 0) || (right == 0 && left < 0) => None,
            OP_MUL => left.checked_mul(right),
            _ => None,
        };
        if let Some(result) = result {
            return Some(ValueBits::from_i32(result).raw());
        }
    }
    let value = match opcode {
        OP_ADD => number(left)? + number(right)?,
        OP_SUB => number(left)? - number(right)?,
        OP_MUL => number(left)? * number(right)?,
        _ => return None,
    };
    Some(encoded_number(value))
}

fn compare(opcode: u8, left: u64, right: u64) -> Option<bool> {
    const OP_LESS: u8 = 152;
    const OP_LESSEQ: u8 = 153;
    const OP_GREATER: u8 = 154;
    const OP_GREATEREQ: u8 = 155;
    const OP_EQ: u8 = 148;
    const OP_NEQ: u8 = 149;
    const OP_STRICTEQ: u8 = 150;
    const OP_NSTRICTEQ: u8 = 151;
    if let (Some(left), Some(right)) = (int(left), int(right)) {
        return Some(match opcode {
            OP_LESS => left < right,
            OP_LESSEQ => left <= right,
            OP_GREATER => left > right,
            OP_GREATEREQ => left >= right,
            OP_EQ | OP_STRICTEQ => left == right,
            OP_NEQ | OP_NSTRICTEQ => left != right,
            _ => return None,
        });
    }
    let left = number(left)?;
    let right = number(right)?;
    Some(match opcode {
        OP_LESS => left < right,
        OP_LESSEQ => left <= right,
        OP_GREATER => left > right,
        OP_GREATEREQ => left >= right,
        OP_EQ | OP_STRICTEQ => left == right,
        OP_NEQ | OP_NSTRICTEQ => left != right,
        _ => return None,
    })
}

impl<'a> ScriptRunner<'a> {
    pub fn new(
        block: BlockView<'a>,
        class: BlockClass,
        config: RunnerConfig,
    ) -> Result<Self, RunnerError> {
        let compiled = compile_block(block, class)?;
        let words = compiled.linked.code_size / 4;
        if words > config.max_instructions {
            return Err(RunnerError::Limit {
                what: "instructions",
                limit: config.max_instructions,
                actual: words,
            });
        }
        let mut ops = Vec::new();
        for instruction in instructions(&block.bytecode().bytes) {
            let instruction = instruction.map_err(RunnerError::Decode)?;
            let branch_target = instruction
                .branch_target(|offset| block.bytecode().out_of_line.get(&offset).copied())
                .map_err(RunnerError::Decode)?;
            ops.push(RunnerOp {
                offset: instruction.offset(),
                size: instruction.size(),
                opcode: instruction.opcode().id,
                name: instruction.opcode().name,
                operands: instruction
                    .operands()
                    .map(|operand| operand.value)
                    .collect(),
                branch_target,
            });
        }
        if ops.len() > config.max_instructions {
            return Err(RunnerError::Limit {
                what: "instructions",
                limit: config.max_instructions,
                actual: ops.len(),
            });
        }
        if compiled.linked.frame.spill_bytes as usize > config.max_scratch_bytes {
            return Err(RunnerError::Limit {
                what: "scratch-bytes",
                limit: config.max_scratch_bytes,
                actual: compiled.linked.frame.spill_bytes as usize,
            });
        }
        if compiled.analysis.kinds.len() > config.max_registers {
            return Err(RunnerError::Limit {
                what: "registers",
                limit: config.max_registers,
                actual: compiled.analysis.kinds.len(),
            });
        }
        for register in compiled.analysis.kinds.keys() {
            if *register >= FIRST_CONSTANT_REGISTER || *register == 5 {
                continue;
            }
            if !compiled.homes.contains_key(register) {
                return Err(RunnerError::InvalidRegister {
                    register: *register,
                });
            }
        }
        for site in &compiled.access_handoffs {
            if site.dst.is_some() && site.dst_home.is_none() {
                return Err(RunnerError::InvalidAccess { pc: site.pc });
            }
        }
        let mut index_of = BTreeMap::new();
        for (index, op) in ops.iter().enumerate() {
            index_of.insert(op.offset, index);
        }
        Ok(Self {
            compiled,
            ops,
            index_of,
            constants: block.constants().to_vec(),
            config,
            caches: BTreeMap::new(),
            counters: RunnerCounters::default(),
            slow_events: Vec::new(),
            _block: block,
        })
    }

    fn raw(&self, value: Value, registers: &BTreeMap<i32, u64>) -> Result<u64, RunnerError> {
        match value {
            Value::Register(register) => {
                if let Some(index) = constant_index(register) {
                    match self.constants.get(index as usize) {
                        Some(RuntimeValue::Scalar(bits)) => Ok(bits.raw()),
                        Some(_) => Err(RunnerError::Runtime {
                            pc: 0,
                            reason: "non-scalar constant",
                        }),
                        None => Err(RunnerError::Runtime {
                            pc: 0,
                            reason: "constant index out of bounds",
                        }),
                    }
                } else {
                    Ok(*registers.get(&register).unwrap_or(&0))
                }
            }
            Value::Int(value) => Ok(ValueBits::from_i32(value).raw()),
            _ => Err(RunnerError::Runtime {
                pc: 0,
                reason: "unsupported operand",
            }),
        }
    }

    pub fn access_sites(&self) -> impl Iterator<Item = &AccessHandoffSite> {
        self.compiled.access_handoffs.iter()
    }

    fn access_site(&self, pc: usize) -> Result<&AccessHandoffSite, RunnerError> {
        self.compiled
            .access_handoffs
            .iter()
            .find(|site| site.pc == pc)
            .ok_or(RunnerError::InvalidAccess { pc })
    }

    fn service_access(
        &mut self,
        site: AccessHandoffSite,
        registers: &mut BTreeMap<i32, u64>,
        objects: &mut RuntimeObjects,
    ) -> Result<(), RunnerError> {
        let base = self.raw(Value::Register(site.base), registers)?;
        let Some(object_id) = RuntimeObjects::object_id(base) else {
            return Err(RunnerError::InvalidObject { raw: base });
        };
        let key = self.raw(Value::Register(site.property), registers)?;
        let value = site
            .value
            .map(|register| self.raw(Value::Register(register), registers))
            .transpose()?;
        let descriptor = objects.descriptor(object_id)?;
        let context = objects.context(object_id, key, value.unwrap_or(0))?;
        let cache_key = (site.pc, descriptor_tag(descriptor));
        if !self.config.force_fallback {
            if !self.caches.contains_key(&cache_key) {
                let cache =
                    StableDescriptorCache::new(descriptor, context.epoch, self.config.max_plans)?;
                self.caches.insert(cache_key, cache);
                self.counters.plans_compiled += 1;
            }
            let cache = self.caches.get_mut(&cache_key).expect("cache entry");
            if !cache.guard().check(&context) {
                cache.refresh(descriptor);
                self.counters.refreshes += 1;
            }
            let outcome = cache.execute(site.kind, site.pc, &context, 64);
            match outcome {
                AccessOutcome::Loaded { value, .. } => {
                    self.counters.hot_loads += 1;
                    if let Some(destination) = site.dst {
                        registers.insert(destination, value);
                    }
                    return Ok(());
                }
                AccessOutcome::Stored { memory, .. } => {
                    self.counters.hot_stores += 1;
                    objects.apply_store(object_id, &memory, descriptor)?;
                    return Ok(());
                }
                other => {
                    let reason = match other {
                        AccessOutcome::GuardFailed { reason, .. } => reason,
                        _ => AccessGuard::Unknown,
                    };
                    self.record_slow(site, key, value, reason);
                    self.counters.guard_failures += 1;
                }
            }
        } else {
            self.record_slow(site, key, value, AccessGuard::Unknown);
        }
        match site.kind {
            AccessKind::Load => {
                let loaded = objects.load(object_id, key)?;
                self.counters.slow_loads += 1;
                if let Some(destination) = site.dst {
                    registers.insert(destination, loaded);
                }
            }
            AccessKind::Store => {
                if let Some(value) = value {
                    objects.store(object_id, key, value)?;
                }
                self.counters.slow_stores += 1;
            }
        }
        Ok(())
    }

    fn record_slow(
        &mut self,
        site: AccessHandoffSite,
        key: u64,
        value: Option<u64>,
        reason: AccessGuard,
    ) {
        if self.slow_events.len() >= self.config.max_slow_events {
            return;
        }
        let live = self
            .compiled
            .access_resume(&site)
            .map(|resume| resume.live)
            .unwrap_or_default();
        self.slow_events.push(RunnerSlowEvent {
            pc: site.pc,
            resume_pc: site.resume_pc,
            key,
            value,
            reason,
            live,
        });
    }

    pub fn run(
        &mut self,
        arguments: &[RunnerArg],
        objects: &mut RuntimeObjects,
    ) -> Result<RunnerOutcome, RunnerError> {
        self.run_with_hook(arguments, objects, &mut |_| {})
    }

    pub fn run_with_hook<F>(
        &mut self,
        arguments: &[RunnerArg],
        objects: &mut RuntimeObjects,
        hook: &mut F,
    ) -> Result<RunnerOutcome, RunnerError>
    where
        F: FnMut(&mut RuntimeObjects),
    {
        let mut registers = BTreeMap::new();
        for (index, argument) in arguments.iter().enumerate() {
            let register = 6 + index as i32;
            let value = match argument {
                RunnerArg::Number(value) => *value,
                RunnerArg::Object(id) => RuntimeObjects::handle(*id),
            };
            registers.insert(register, value);
        }
        self.run_from_with_hook(0, registers, objects, hook)
    }

    pub fn run_from(
        &mut self,
        pc: usize,
        registers: BTreeMap<i32, u64>,
        objects: &mut RuntimeObjects,
    ) -> Result<RunnerOutcome, RunnerError> {
        self.run_from_with_hook(pc, registers, objects, &mut |_| {})
    }

    pub fn run_from_with_hook<F>(
        &mut self,
        start_pc: usize,
        registers: BTreeMap<i32, u64>,
        objects: &mut RuntimeObjects,
        hook: &mut F,
    ) -> Result<RunnerOutcome, RunnerError>
    where
        F: FnMut(&mut RuntimeObjects),
    {
        self.counters = RunnerCounters::default();
        self.slow_events.clear();
        let mut registers = registers;
        let mut pc = start_pc;
        let mut steps = 0usize;
        loop {
            if steps >= self.config.max_steps {
                return Err(RunnerError::StepLimit {
                    limit: self.config.max_steps,
                });
            }
            if let Some(interval) = self.config.safepoint_interval
                && interval > 0
                && steps > 0
                && steps.is_multiple_of(interval)
            {
                objects.collector_safepoint();
                hook(objects);
                self.caches.clear();
                self.counters.safepoints += 1;
                self.counters.collections += 1;
            }
            let Some(op) = self
                .index_of
                .get(&pc)
                .and_then(|index| self.ops.get(*index))
            else {
                return Err(RunnerError::Runtime {
                    pc,
                    reason: "pc is not an instruction boundary",
                });
            };
            let opcode = op.opcode;
            let operands = op.operands.clone();
            let next = pc + op.size;
            steps += 1;
            self.counters.steps += 1;
            match opcode {
                135 | 94 => pc = next,
                147 => {
                    if let Some(dst) = register(&operands, 0) {
                        let value = self.raw(operands[1], &registers)?;
                        registers.insert(dst, value);
                    }
                    pc = next;
                }
                52 => {
                    let dst = register(&operands, 0).ok_or(RunnerError::Runtime {
                        pc,
                        reason: "missing argument destination",
                    })?;
                    let index = match operands.get(1) {
                        Some(Value::Int(value)) if *value >= 0 => *value,
                        _ => {
                            return Err(RunnerError::Runtime {
                                pc,
                                reason: "invalid argument index",
                            });
                        }
                    };
                    registers.insert(dst, *registers.get(&(6 + index)).unwrap_or(&0));
                    pc = next;
                }
                161..=164 => {
                    let dst = register(&operands, 0).ok_or(RunnerError::Runtime {
                        pc,
                        reason: "missing arithmetic destination",
                    })?;
                    let left = self.raw(operands[1], &registers)?;
                    let right = self.raw(operands[2], &registers)?;
                    let value = binary(opcode, left, right).ok_or(RunnerError::Runtime {
                        pc,
                        reason: "non-numeric arithmetic",
                    })?;
                    registers.insert(dst, value);
                    pc = next;
                }
                148..=155 => {
                    let dst = register(&operands, 0).ok_or(RunnerError::Runtime {
                        pc,
                        reason: "missing comparison destination",
                    })?;
                    let left = self.raw(operands[1], &registers)?;
                    let right = self.raw(operands[2], &registers)?;
                    let result = compare(opcode, left, right).ok_or(RunnerError::Runtime {
                        pc,
                        reason: "non-numeric comparison",
                    })?;
                    registers.insert(
                        dst,
                        if result {
                            ValueBits::TRUE.raw()
                        } else {
                            ValueBits::FALSE.raw()
                        },
                    );
                    pc = next;
                }
                72 => {
                    pc = op.branch_target.ok_or(RunnerError::Runtime {
                        pc,
                        reason: "missing jump target",
                    })?;
                }
                73 | 74 => {
                    let value = self.raw(operands[0], &registers)?;
                    let truthy = match int(value) {
                        Some(value) => value != 0,
                        None => {
                            if value == ValueBits::TRUE.raw() {
                                true
                            } else if value == ValueBits::FALSE.raw()
                                || value == ValueBits::NULL.raw()
                                || value == ValueBits::UNDEFINED.raw()
                            {
                                false
                            } else {
                                number(value)
                                    .map(|value| !value.is_nan() && value != 0.0)
                                    .unwrap_or(false)
                            }
                        }
                    };
                    let take = truthy == (opcode == 73);
                    pc = if take {
                        op.branch_target.ok_or(RunnerError::Runtime {
                            pc,
                            reason: "missing branch target",
                        })?
                    } else {
                        next
                    };
                }
                80..=83 => {
                    let left = self.raw(operands[0], &registers)?;
                    let right = self.raw(operands[1], &registers)?;
                    let equal = compare(148, left, right).ok_or(RunnerError::Runtime {
                        pc,
                        reason: "non-numeric equality",
                    })?;
                    let take = equal == (opcode == 80 || opcode == 81);
                    pc = if take {
                        op.branch_target.ok_or(RunnerError::Runtime {
                            pc,
                            reason: "missing branch target",
                        })?
                    } else {
                        next
                    };
                }
                84..=91 => {
                    // `jless`..`jgreatereq` jump when the comparison holds and
                    // `jnless`..`jngreatereq` when it does not, a NaN included.
                    let left = self.raw(operands[0], &registers)?;
                    let right = self.raw(operands[1], &registers)?;
                    let held = compare(152 + (opcode - 84) % 4, left, right).ok_or(
                        RunnerError::Runtime {
                            pc,
                            reason: "non-numeric comparison",
                        },
                    )?;
                    pc = if held == (opcode < 88) {
                        op.branch_target.ok_or(RunnerError::Runtime {
                            pc,
                            reason: "missing branch target",
                        })?
                    } else {
                        next
                    };
                }
                77 => {
                    let value = self.raw(operands[0], &registers)?;
                    let take =
                        value == ValueBits::UNDEFINED.raw() || value == ValueBits::NULL.raw();
                    pc = if take {
                        op.branch_target.ok_or(RunnerError::Runtime {
                            pc,
                            reason: "missing branch target",
                        })?
                    } else {
                        next
                    };
                }
                180 | 181 => {
                    let dst = register(&operands, 0).ok_or(RunnerError::Runtime {
                        pc,
                        reason: "missing object check destination",
                    })?;
                    let value = self.raw(operands[1], &registers)?;
                    let is_object = opcode == 180 && ValueBits::from_raw(value).is_cell();
                    registers.insert(
                        dst,
                        if is_object {
                            ValueBits::TRUE.raw()
                        } else {
                            ValueBits::FALSE.raw()
                        },
                    );
                    pc = next;
                }
                110 | 111 => {
                    let dst = register(&operands, 0).ok_or(RunnerError::Runtime {
                        pc,
                        reason: "missing property key destination",
                    })?;
                    let value = self.raw(operands[1], &registers)?;
                    if number(value).is_none() {
                        return Err(RunnerError::Runtime {
                            pc,
                            reason: "non-numeric property key",
                        });
                    }
                    registers.insert(dst, value);
                    pc = next;
                }
                117 => {
                    return Err(RunnerError::Runtime {
                        pc,
                        reason: "throw_static_error",
                    });
                }
                27 | 28 => {
                    return Err(RunnerError::UnsupportedCall { pc });
                }
                39..=41 => {
                    let site = *self.access_site(pc)?;
                    self.service_access(site, &mut registers, objects)?;
                    pc = next;
                }
                107 => {
                    let value = self.raw(operands[0], &registers)?;
                    return Ok(RunnerOutcome {
                        value,
                        counters: self.counters,
                        slow_events: self.slow_events.clone(),
                    });
                }
                _ => {
                    return Err(RunnerError::UnsupportedOpcode {
                        pc,
                        opcode: op.name,
                    });
                }
            }
        }
    }
}
