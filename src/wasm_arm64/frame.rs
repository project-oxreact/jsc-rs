// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b,
// Source/JavaScriptCore/assembler/ARM64Assembler.h and the AAPCS64 frame
// conventions used by MacroAssemblerARM64.h. Complete upstream notices are in
// `src/wasm_arm64/encoder.rs` and `src/wasm_arm64/WEBKIT-LICENSES`.
// Original jsc-rs contributions are BSD-3-Clause (see LICENSE).

//! Frame layout and prologue/epilogue for the Wasm ARM64 backend.
//!
//! The entry contract is: `x0` is the linear-memory base, `x1` is its length
//! in bytes, up to six integer Wasm parameters follow in `x2`..`x7`, and up to
//! eight floating parameters follow in `d0`..`d7`. Integer results are left in
//! `x0`.. in declaration order and floating results in `d0`.. in declaration
//! order. `x27` holds the memory base, `x26` the memory length and `x24` the
//! per-instance scalar-global state base. `x27` is callee-saved with `x19`..`x25`; `x26` is
//! intentionally caller-saved so a callee that grows memory leaves the new
//! length visible to its caller.
//!
//! `x29` points at the bottom of the frame (the saved frame pointer), and
//! locals and operand-stack spill slots sit at positive, 8-byte aligned
//! offsets from it. The frame is rounded up to the 16-byte stack alignment.
//! Nothing here allocates executable memory or runs code.

use super::encoder::{AArch64Encoder, DataSize, EncodeError, Gpr, MemOp, MemSize, Shift};

/// Base of linear memory during a function body.
pub const MEMORY_BASE: Gpr = Gpr::X27;
/// Length of linear memory in bytes during a function body. This register is
/// intentionally caller-saved so a callee that grows memory leaves the new
/// length visible to its caller.
pub const MEMORY_LEN: Gpr = Gpr::X26;
/// Return-value register.
pub const RETURN: Gpr = Gpr::X0;
/// First scratch register.
pub const SCRATCH0: Gpr = Gpr::X16;
/// Second scratch register.
pub const SCRATCH1: Gpr = Gpr::X17;
/// Per-instance scalar-global state base.
pub const STATE: Gpr = Gpr::X24;

/// Registers the allocator may assign to Wasm values. `x19`..`x25` are
/// callee-saved and saved by the prologue; `x2`..`x15` are caller-saved and
/// this backend does not make calls, so they need no save.
pub const ALLOCATABLE: [Gpr; 20] = [
    Gpr::X2,
    Gpr::X3,
    Gpr::X4,
    Gpr::X5,
    Gpr::X6,
    Gpr::X7,
    Gpr::X8,
    Gpr::X9,
    Gpr::X10,
    Gpr::X11,
    Gpr::X12,
    Gpr::X13,
    Gpr::X14,
    Gpr::X15,
    Gpr::X19,
    Gpr::X20,
    Gpr::X21,
    Gpr::X22,
    Gpr::X23,
    Gpr::X25,
];

/// Registers the prologue saves: `fp`, `lr`, `x19`..`x25` and the memory
/// base register. The memory length is deliberately not saved so growth is
/// visible across calls.
pub const SAVED: [Gpr; 10] = [
    Gpr::FP,
    Gpr::LR,
    Gpr::X19,
    Gpr::X20,
    Gpr::X21,
    Gpr::X22,
    Gpr::X23,
    Gpr::X24,
    Gpr::X25,
    MEMORY_BASE,
];

/// Bytes occupied by the saved registers at the bottom of the frame.
pub const SAVED_BYTES: u32 = SAVED.len() as u32 * 8;

/// A function's frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameLayout {
    /// Number of locals, parameters included.
    pub locals: u32,
    /// Number of 8-byte operand-stack spill slots.
    pub stack_slots: u32,
    /// Number of 8-byte branch-join slots.
    pub join_slots: u32,
    /// Total frame size, 16-byte aligned.
    pub bytes: u32,
}

impl FrameLayout {
    /// Lays out `locals` and `stack_slots` after the saved registers.
    #[must_use]
    pub fn new(locals: u32, stack_slots: u32) -> Self {
        Self::with_joins(locals, stack_slots, 0)
    }

    /// Lays out `locals`, operand spill slots and branch-join slots.
    #[must_use]
    pub fn with_joins(locals: u32, stack_slots: u32, join_slots: u32) -> Self {
        let used = SAVED_BYTES
            .saturating_add(locals.saturating_mul(8))
            .saturating_add(stack_slots.saturating_mul(8))
            .saturating_add(join_slots.saturating_mul(8));
        Self {
            locals,
            stack_slots,
            join_slots,
            bytes: used.saturating_add(15) & !15,
        }
    }

    /// Offset of a local slot from `x29`.
    #[must_use]
    pub const fn local_offset(&self, index: u32) -> u32 {
        SAVED_BYTES + index * 8
    }

    /// Offset of an operand-stack spill slot from `x29`.
    #[must_use]
    pub const fn stack_offset(&self, index: u32) -> u32 {
        SAVED_BYTES + self.locals * 8 + index * 8
    }

    /// Offset of a branch-join slot from `x29`.
    #[must_use]
    pub const fn join_offset(&self, index: u32) -> u32 {
        SAVED_BYTES + self.locals * 8 + self.stack_slots * 8 + index * 8
    }
}

/// Emits `sub sp, sp, #bytes` in chunks that fit the unsigned 12-bit
/// immediate, without naming `sp` in a shifted-register form.
fn emit_sub_sp(enc: &mut AArch64Encoder, mut bytes: u32) -> Result<(), EncodeError> {
    while bytes > 0xfff {
        enc.sub_imm(DataSize::X, Gpr::SP, Gpr::SP, 0xfff, 0)?;
        bytes -= 0xfff;
    }
    if bytes > 0 {
        enc.sub_imm(DataSize::X, Gpr::SP, Gpr::SP, bytes, 0)?;
    }
    Ok(())
}

/// Emits `add sp, sp, #bytes` in chunks that fit the immediate.
fn emit_add_sp(enc: &mut AArch64Encoder, mut bytes: u32) -> Result<(), EncodeError> {
    while bytes > 0xfff {
        enc.add_imm(DataSize::X, Gpr::SP, Gpr::SP, 0xfff, 0)?;
        bytes -= 0xfff;
    }
    if bytes > 0 {
        enc.add_imm(DataSize::X, Gpr::SP, Gpr::SP, bytes, 0)?;
    }
    Ok(())
}

/// Stores `value` at `[base, #offset]`, materializing the address in
/// `SCRATCH0` when the unsigned scaled offset does not fit.
fn store_at(
    enc: &mut AArch64Encoder,
    base: Gpr,
    offset: u32,
    value: Gpr,
) -> Result<(), EncodeError> {
    if offset.is_multiple_of(8) && offset / 8 <= 0xfff {
        enc.load_store_unsigned(MemSize::X, MemOp::Store, value, base, i64::from(offset))?;
        return Ok(());
    }
    enc.materialize_u32(offset, SCRATCH0);
    enc.add_reg(DataSize::X, SCRATCH0, base, SCRATCH0, Shift::Lsl, 0)?;
    enc.load_store_unsigned(MemSize::X, MemOp::Store, value, SCRATCH0, 0)?;
    Ok(())
}

/// Loads `[base, #offset]` into `value`, materializing the address when the
/// unsigned scaled offset does not fit.
fn load_at(
    enc: &mut AArch64Encoder,
    base: Gpr,
    offset: u32,
    value: Gpr,
) -> Result<(), EncodeError> {
    if offset.is_multiple_of(8) && offset / 8 <= 0xfff {
        enc.load_store_unsigned(MemSize::X, MemOp::Load, value, base, i64::from(offset))?;
        return Ok(());
    }
    enc.materialize_u32(offset, SCRATCH0);
    enc.add_reg(DataSize::X, SCRATCH0, base, SCRATCH0, Shift::Lsl, 0)?;
    enc.load_store_unsigned(MemSize::X, MemOp::Load, value, SCRATCH0, 0)?;
    Ok(())
}

/// Stores a 64-bit value in a local or stack slot.
pub fn store_slot(
    enc: &mut AArch64Encoder,
    layout: &FrameLayout,
    offset: u32,
    value: Gpr,
) -> Result<(), EncodeError> {
    debug_assert!(offset < layout.bytes);
    store_at(enc, Gpr::FP, offset, value)
}

/// Loads a 64-bit value from a local or stack slot.
pub fn load_slot(
    enc: &mut AArch64Encoder,
    layout: &FrameLayout,
    offset: u32,
    value: Gpr,
) -> Result<(), EncodeError> {
    debug_assert!(offset < layout.bytes);
    load_at(enc, Gpr::FP, offset, value)
}

/// Stores a 64-bit value in the per-instance state region.
pub fn store_state_slot(
    enc: &mut AArch64Encoder,
    offset: u32,
    value: Gpr,
) -> Result<(), EncodeError> {
    store_at(enc, STATE, offset, value)
}

/// Loads a 64-bit value from the per-instance state region.
pub fn load_state_slot(
    enc: &mut AArch64Encoder,
    offset: u32,
    value: Gpr,
) -> Result<(), EncodeError> {
    load_at(enc, STATE, offset, value)
}

/// Emits the prologue: allocate the frame, save the callee-saved registers,
/// set `x29`, and move the memory base/length into their reserved registers.
pub fn emit_prologue(enc: &mut AArch64Encoder, layout: &FrameLayout) -> Result<(), EncodeError> {
    emit_sub_sp(enc, layout.bytes)?;
    for (index, &reg) in SAVED.iter().enumerate() {
        // `sp` is still the frame base here, so the saved slots are addressed
        // from it directly.
        let offset = index as u32 * 8;
        if offset.is_multiple_of(8) && offset / 8 <= 0xfff {
            enc.load_store_unsigned(MemSize::X, MemOp::Store, reg, Gpr::SP, i64::from(offset))?;
        } else {
            enc.materialize_u32(offset, SCRATCH0);
            enc.add_reg(DataSize::X, SCRATCH0, Gpr::SP, SCRATCH0, Shift::Lsl, 0)?;
            enc.load_store_unsigned(MemSize::X, MemOp::Store, reg, SCRATCH0, 0)?;
        }
    }
    enc.mov_reg(DataSize::X, Gpr::FP, Gpr::SP);
    enc.mov_reg(DataSize::X, MEMORY_BASE, Gpr::X0);
    enc.mov_reg(DataSize::X, MEMORY_LEN, Gpr::X1);
    Ok(())
}

/// Emits the epilogue: restore the saved registers and return through `lr`.
pub fn emit_epilogue(enc: &mut AArch64Encoder, layout: &FrameLayout) -> Result<(), EncodeError> {
    for (index, &reg) in SAVED.iter().enumerate() {
        let offset = index as u32 * 8;
        if offset.is_multiple_of(8) && offset / 8 <= 0xfff {
            enc.load_store_unsigned(MemSize::X, MemOp::Load, reg, Gpr::FP, i64::from(offset))?;
        } else {
            enc.materialize_u32(offset, SCRATCH0);
            enc.add_reg(DataSize::X, SCRATCH0, Gpr::FP, SCRATCH0, Shift::Lsl, 0)?;
            enc.load_store_unsigned(MemSize::X, MemOp::Load, reg, SCRATCH0, 0)?;
        }
    }
    emit_add_sp(enc, layout.bytes)?;
    enc.ret(Gpr::LR);
    Ok(())
}
