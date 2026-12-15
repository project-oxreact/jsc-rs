// SPDX-License-Identifier: BSD-3-Clause
//! Leaf B3 block emitter for the Linux System V x86-64 context ABI.
//! This module sits inside baseline so raw mappings and executable bytes
//! never cross the sealed platform boundary. Every cycle consumes
//! a bounded counter. No calls, stack adjustments or data-dependent addresses are emitted. All loads and
//! stores are fixed offsets into length-checked word slices.

use super::platform::{
    CTX_ARGS_PTR_OFFSET, CTX_BUDGET_OFFSET, CTX_LOCALS_PTR_OFFSET, ExecutableBuffer,
    NativeFrameContext, VerifiedCode,
};
use super::x86_64::{Gpr, Gpr::*, X86_64Encoder};
use crate::wasm_exec::Trap;
use std::cell::Cell;
#[path = "region.rs"]
mod region;
pub(crate) use region::{Arm, Bridge, LoopCode, Region, Route, Schedule};
// A value can live in a volatile register through its final use. Outputs
// are always stored as well so an exit needs no live machine registers.
#[derive(Clone, Copy, Default)]
struct Location {
    reg: Option<Gpr>,
    output: bool,
    last: usize,
}
fn locations(proc: &Procedure, ids: &[ValueId], outputs: &[ValueId]) -> Option<Vec<Location>> {
    let start = ids.first()?.index();
    let mut locations = vec![Location::default(); ids.len()];
    for (i, &id) in ids.iter().enumerate() {
        if id.index().checked_sub(start)? as usize != i {
            return None;
        }
        for &child in proc.get_value(id)?.children() {
            let j = child.index().checked_sub(start)? as usize;
            if j >= i {
                return None;
            }
            locations[j].last = i;
        }
    }
    for &value in outputs {
        let i = value.index().checked_sub(start)? as usize;
        if i >= ids.len() - 1 {
            return None;
        }
        locations[i].output = true;
    }
    let mut available = [0usize; 2];
    for (i, location) in locations.iter_mut().enumerate() {
        if location.last > i
            && let Some(index) = available.iter().position(|&end| end <= i)
        {
            location.reg = Some([R10, R11][index]);
            available[index] = location.last;
        }
    }
    Some(locations)
}

// Both failure paths return before the CPU can execute an exceptional idiv.
fn checked_div(enc: &mut X86_64Encoder, pc: u32, remainder: bool) -> Option<()> {
    // The low two bits distinguish the exit from a boolean decision.
    let origin = i32::try_from(pc.checked_mul(4)?).ok()?;
    enc.testl_rr(Rcx, Rcx);
    let nonzero = enc.jne_rel32();
    enc.movl_i32r(origin | 2, Rax);
    enc.ret();
    enc.patch_rel32(nonzero, enc.len()).ok()?;
    enc.cmpl_ir(-1, Rcx);
    let safe = enc.jne_rel32();
    if remainder {
        // MIN % -1 is zero even though the machine quotient overflows.
        // Any dividend modulo -1 gives zero.
        enc.xorl_rr(Rax, Rax);
        let done = enc.jmp_rel32();
        enc.patch_rel32(safe, enc.len()).ok()?;
        enc.cdq();
        enc.idivl_r(Rcx);
        enc.movl_rr(Rdx, Rax);
        enc.patch_rel32(done, enc.len()).ok()?;
        return Some(());
    }
    enc.cmpl_ir(i32::MIN, Rax);
    let valid = enc.jne_rel32();
    enc.movl_i32r(origin | 3, Rax);
    enc.ret();
    enc.patch_rel32(safe, enc.len()).ok()?;
    enc.patch_rel32(valid, enc.len()).ok()?;
    enc.cdq();
    enc.idivl_r(Rcx);
    Some(())
}

// As `checked_div` for i64, whose limit does not fit an immediate.
fn checked_div64(enc: &mut X86_64Encoder, pc: u32, remainder: bool) -> Option<()> {
    let origin = i32::try_from(pc.checked_mul(4)?).ok()?;
    enc.testq_rr(Rcx, Rcx);
    let nonzero = enc.jne_rel32();
    enc.movl_i32r(origin | 2, Rax);
    enc.ret();
    enc.patch_rel32(nonzero, enc.len()).ok()?;
    enc.movq_i64r(u64::MAX, Rdx);
    enc.cmpq_rr(Rdx, Rcx);
    let safe = enc.jne_rel32();
    if remainder {
        enc.xorl_rr(Rax, Rax);
    } else {
        enc.movq_i64r(1 << 63, Rdx);
        enc.cmpq_rr(Rdx, Rax);
        let valid = enc.jne_rel32();
        enc.movl_i32r(origin | 3, Rax);
        enc.ret();
        enc.patch_rel32(valid, enc.len()).ok()?;
        // MIN is excluded, so negating is the quotient by -1.
        enc.append_raw_verified_fast_path(&[0x48, 0xf7, 0xd8]); // neg rax
    }
    let done = enc.jmp_rel32();
    enc.patch_rel32(safe, enc.len()).ok()?;
    enc.append_raw_verified_fast_path(&[0x48, 0x99, 0x48, 0xf7, 0xf9]); // cqo; idiv rcx
    if remainder {
        enc.movq_rr(Rdx, Rax);
    }
    enc.patch_rel32(done, enc.len()).ok()?;
    Some(())
}

// `f32.min` and its kin, bit for bit as the interpreter: a NaN operand is
// quieted by an addition, and of two zeros the negative one is the smaller.
fn min_max(enc: &mut X86_64Encoder, double: bool, max: bool) -> Option<()> {
    use super::x86_64::Condition as C;
    use super::x86_64::Xmm::{Xmm0, Xmm1};
    enc.movq_gpr_xmm(Rax, Xmm0);
    enc.movq_gpr_xmm(Rcx, Xmm1);
    ucomis(enc, double);
    let unordered = enc.jcc_rel32_cond(C::Parity);
    let ordered = enc.jne_rel32();
    // Equal: or the sign bits for the minimum, and them for the maximum.
    enc.append_raw_verified_fast_path(&[0x0f, if max { 0x54 } else { 0x56 }, 0xc1]);
    let equal = enc.jmp_rel32();
    enc.patch_rel32(unordered, enc.len()).ok()?;
    let prefix = if double { 0xf2 } else { 0xf3 };
    enc.append_raw_verified_fast_path(&[prefix, 0x0f, 0x58, 0xc1]); // adds
    let nan = enc.jmp_rel32();
    enc.patch_rel32(ordered, enc.len()).ok()?;
    enc.append_raw_verified_fast_path(&[prefix, 0x0f, if max { 0x5f } else { 0x5d }, 0xc1]);
    enc.patch_rel32(equal, enc.len()).ok()?;
    enc.patch_rel32(nan, enc.len()).ok()?;
    enc.movq_xmm_gpr(Xmm0, Rax);
    if !double {
        enc.movl_rr(Rax, Rax);
    }
    Some(())
}

// Sets the flags as `xmm0 - xmm1` would; all of ZF, PF and CF if either is NaN.
fn ucomis(enc: &mut X86_64Encoder, double: bool) {
    if double {
        enc.append_raw_verified_fast_path(&[0x66]);
    }
    enc.append_raw_verified_fast_path(&[0x0f, 0x2e, 0xc1]);
}

use crate::b3::{BlockId, Opcode::*, Procedure, Type, ValueId};

// The outer dispatcher handles the next transfer when the allowance
// expires. A zero budget still permits the current, already charged body.
const MAX_REPEATS: u64 = 63;

fn repeat_edge(
    enc: &mut X86_64Encoder,
    header: usize,
    start: u32,
    slots: usize,
    outputs: &[ValueId],
) -> Option<()> {
    // RAX holds the ordinary branch decision. Both early returns preserve
    // it, so a zero allowance never suppresses a required fuel trap.
    enc.testl_rr(Rax, Rax);
    let done = enc.je_rel32();
    enc.movq_mr(CTX_BUDGET_OFFSET, Rdi, Rcx);
    enc.testq_rr(Rcx, Rcx);
    let yield_to_vm = enc.je_rel32();
    enc.decq_r(Rcx);
    enc.movq_rm(Rcx, CTX_BUDGET_OFFSET, Rdi);
    // SSA outputs and the next input frame occupy disjoint scratch ranges.
    // Parallel copies also cover swaps and duplicated operands.
    for (dst, value) in outputs.iter().enumerate() {
        let src = value.index().checked_sub(start)? as usize;
        if src >= slots {
            return None;
        }
        enc.movq_mr((src * 8) as i32, R9, Rax);
        enc.movq_rm(Rax, ((slots + dst) * 8) as i32, R9);
    }
    enc.movq_rr(R9, R8);
    enc.addq_ir((slots * 8) as i32, R8);
    let jump = enc.jmp_rel32();
    enc.patch_rel32(jump, header).ok()?;
    enc.patch_rel32(done, enc.len()).ok()?;
    enc.patch_rel32(yield_to_vm, enc.len()).ok()?;
    Some(())
}

pub(crate) struct Leaf {
    pub(crate) repeats: Cell<u64>,
    buffer: ExecutableBuffer,
    inputs: usize,
    words: usize,
    pub(crate) reuses: usize,
    pub(crate) branches: Cell<u64>,
    pub(crate) traps: Cell<u64>,
    branch: bool,
    word: Option<WordAccess>,
    pub(crate) memory_entries: Cell<u64>,
    pub(crate) narrow_entries: Cell<u64>,
    pub(crate) relocations: Cell<u64>,
    pub(crate) entries: std::cell::Cell<u64>,
}

// Private to adjacent bodies within one sealed mapping. No register
// value is live across a dispatch, import, trap or loop backedge.
#[derive(Default)]
struct Handoff<'a> {
    sources: &'a [Option<usize>],
    take_rax: bool,
    leave_rax: bool,
}
struct Body {
    traps: bool,
    enc: X86_64Encoder,
    slots: usize,
    reuses: usize,
    branch: bool,
}

impl Leaf {
    pub(crate) fn compile(
        proc: &Procedure,
        block: BlockId,
        inputs: usize,
        outputs: &[ValueId],
        exit: crate::wasm_exec::compile::Op,
        self_edge: bool,
    ) -> Option<Self> {
        let ids = proc.get_block_values(block)?;
        if ids.len() < 2 || ids.len() > 512 {
            return None;
        }
        let Body {
            traps,
            enc: body,
            slots: slot,
            reuses,
            branch,
        } = Self::body(proc, ids, inputs, outputs)?;
        let start = ids.first()?.index();
        let mut enc = X86_64Encoder::new();
        enc.movq_mr(CTX_ARGS_PTR_OFFSET, Rdi, R8);
        enc.movq_mr(CTX_LOCALS_PTR_OFFSET, Rdi, R9);
        let header = enc.len();
        enc.append_raw_verified_fast_path(body.bytes());
        // Trapping arithmetic must return at its own origin. Restrict
        // repetition to infallible straight-line bodies with no effects.
        let repeat = self_edge && outputs.len() == inputs && !traps;
        if repeat && branch {
            repeat_edge(&mut enc, header, start, slot, outputs)?;
        }
        enc.ret();
        let word = WordAccess::emit(&mut enc, exit);
        let mut entries = vec![0];
        if let Some(w) = &word {
            entries.push(w.entry);
        }
        let code = VerifiedCode::from_compiler(enc.into_bytes(), entries);
        Some(Self {
            buffer: ExecutableBuffer::map(&code).ok()?,
            inputs,
            words: slot + if repeat { inputs } else { 0 },
            repeats: Cell::new(0),
            branch,
            reuses,
            word,
            memory_entries: Cell::new(0),
            narrow_entries: Cell::new(0),
            relocations: Cell::new(0),
            branches: Cell::new(0),
            traps: Cell::new(0),
            entries: std::cell::Cell::new(0),
        })
    }

    /// Names what keeps a block out of machine code.
    pub(crate) fn refusal(
        proc: &Procedure,
        block: BlockId,
        inputs: usize,
        outputs: &[ValueId],
    ) -> String {
        let Some(ids) = proc.get_block_values(block) else {
            return "block".to_string();
        };
        if ids.len() < 2 {
            return "empty".to_string();
        }
        if ids.len() > 512 {
            return "block-size".to_string();
        }
        let mut last = None;
        match Self::body_forwarded(proc, ids, inputs, outputs, Handoff::default(), &mut last) {
            Some(_) => "mapping".to_string(),
            None => match last {
                Some((opcode, ty)) => format!("{opcode:?}:{ty:?}"),
                None => "block".to_string(),
            },
        }
    }

    fn body(proc: &Procedure, ids: &[ValueId], inputs: usize, outputs: &[ValueId]) -> Option<Body> {
        Self::body_forwarded(proc, ids, inputs, outputs, Handoff::default(), &mut None)
    }
    fn body_forwarded(
        proc: &Procedure,
        ids: &[ValueId],
        inputs: usize,
        outputs: &[ValueId],
        handoff: Handoff<'_>,
        last: &mut Option<(crate::b3::Opcode, Type)>,
    ) -> Option<Body> {
        if handoff.take_rax && proc.get_value(*ids.first()?)?.as_argument_reg()?.index() != 0 {
            return None;
        }
        // A register-only return discards this callee's entire frame.
        // The sole result must be the very last instruction before return.
        let places = locations(proc, ids, if handoff.leave_rax { &[] } else { outputs })?;
        let mut reuses = 0;
        let mut traps = false;
        let start = ids.first()?.index();
        let mut enc = X86_64Encoder::new();
        for (slot, &id) in ids.iter().enumerate() {
            let v = proc.get_value(id)?;
            // For `refusal`: the value the emitter was on when it gave up.
            *last = Some((
                v.opcode(),
                v.children()
                    .first()
                    .and_then(|&child| proc.get_value(child))
                    .map_or(v.ty(), |child| child.ty()),
            ));
            let mut load = |enc: &mut X86_64Encoder, index: usize, dst: Gpr| -> Option<()> {
                let child = v.children().get(index)?.index().checked_sub(start)? as usize;
                if let Some(reg) = places.get(child)?.reg {
                    enc.movq_rr(reg, dst);
                    reuses += 1;
                } else {
                    enc.movq_mr((child * 8) as i32, R9, dst);
                }
                Some(())
            };
            match v.opcode() {
                ArgumentReg => {
                    let reg = v.as_argument_reg()?.index() as usize;
                    if reg >= inputs {
                        return None;
                    }
                    if handoff.take_rax && reg == 0 {
                        if slot != 0 {
                            return None;
                        }
                        reuses += 1;
                    } else if let Some(&Some(src)) = handoff.sources.get(reg) {
                        // Stores for prior SSA nodes touch only smaller
                        // slots. Equality is safe: load precedes definition.
                        if src < slot || src >= 512 {
                            return None;
                        }
                        enc.movq_mr((src * 8) as i32, R9, Rax);
                    } else {
                        enc.movq_mr((reg * 8) as i32, R8, Rax);
                    }
                }
                Const32 => enc.movl_i32r(v.as_const32()?, Rax),
                Const64 => enc.movq_i64r(v.as_const64()? as u64, Rax),
                ConstDouble => enc.movq_i64r(v.as_const_double()?.to_bits(), Rax),
                ConstFloat => enc.movl_i32r(v.as_const_float()?.to_bits() as i32, Rax),
                SExt8 | SExt16 | SExt8To64 | SExt16To64 | SExt32 => {
                    load(&mut enc, 0, Rax)?;
                    // Fixed register-only movsx forms. Narrow i32 results
                    // clear the high half of the canonical slot.
                    enc.append_raw_verified_fast_path(match v.opcode() {
                        SExt8 => &[0x0f, 0xbe, 0xc0],
                        SExt16 => &[0x0f, 0xbf, 0xc0],
                        SExt8To64 => &[0x48, 0x0f, 0xbe, 0xc0],
                        SExt16To64 => &[0x48, 0x0f, 0xbf, 0xc0],
                        SExt32 => &[0x48, 0x63, 0xc0],
                        _ => return None,
                    });
                }
                BitwiseCast | ZExt32 | Trunc => {
                    load(&mut enc, 0, Rax)?;
                    if matches!(v.opcode(), Trunc | ZExt32) {
                        enc.movl_rr(Rax, Rax);
                    }
                }
                Equal | NotEqual | GreaterThan | GreaterEqual | LessThan | LessEqual
                    if matches!(proc.get_value(v.child(0))?.ty(), Type::Float | Type::Double) =>
                {
                    use super::x86_64::Condition as C;
                    use super::x86_64::Xmm::{Xmm0, Xmm1};
                    let double = proc.get_value(v.child(0))?.ty() == Type::Double;
                    // "Above" is false for unordered operands, so the lesser
                    // comparisons are the greater ones with operands swapped.
                    let swap = matches!(v.opcode(), LessThan | LessEqual);
                    load(&mut enc, usize::from(swap), Rax)?;
                    load(&mut enc, usize::from(!swap), Rcx)?;
                    enc.movq_gpr_xmm(Rax, Xmm0);
                    enc.movq_gpr_xmm(Rcx, Xmm1);
                    ucomis(&mut enc, double);
                    match v.opcode() {
                        Equal => {
                            enc.setcc_r(C::Equal, Rax);
                            enc.setcc_r(C::NotParity, Rcx);
                            enc.andl_rr(Rcx, Rax);
                        }
                        NotEqual => {
                            enc.setcc_r(C::NotEqual, Rax);
                            enc.setcc_r(C::Parity, Rcx);
                            enc.orl_rr(Rcx, Rax);
                        }
                        GreaterThan | LessThan => enc.setcc_r(C::Above, Rax),
                        _ => enc.setcc_r(C::AboveOrEqual, Rax),
                    }
                    enc.movzbl_rr(Rax, Rax);
                }
                FMin | FMax => {
                    load(&mut enc, 0, Rax)?;
                    load(&mut enc, 1, Rcx)?;
                    min_max(&mut enc, v.ty() == Type::Double, v.opcode() == FMax)?;
                }
                Clz | Ctz => {
                    load(&mut enc, 0, Rax)?;
                    let wide = v.ty() == Type::Int64;
                    let bits = if wide { 64 } else { 32 };
                    if wide {
                        enc.testq_rr(Rax, Rax);
                    } else {
                        enc.testl_rr(Rax, Rax);
                    }
                    let zero = enc.je_rel32();
                    if wide {
                        enc.append_raw_verified_fast_path(&[0x48]);
                    }
                    // bsr or bsf rax, rax
                    let scan = if v.opcode() == Clz { 0xbd } else { 0xbc };
                    enc.append_raw_verified_fast_path(&[0x0f, scan, 0xc0]);
                    if v.opcode() == Clz {
                        enc.xorl_ir(bits - 1, Rax);
                    }
                    let done = enc.jmp_rel32();
                    enc.patch_rel32(zero, enc.len()).ok()?;
                    enc.movl_i32r(bits, Rax);
                    enc.patch_rel32(done, enc.len()).ok()?;
                }
                Popcount => {
                    if !std::arch::is_x86_feature_detected!("popcnt") {
                        return None;
                    }
                    load(&mut enc, 0, Rax)?;
                    enc.append_raw_verified_fast_path(match v.ty() {
                        Type::Int32 => &[0xf3, 0x0f, 0xb8, 0xc0],
                        Type::Int64 => &[0xf3, 0x48, 0x0f, 0xb8, 0xc0],
                        _ => return None,
                    });
                }
                Equal | NotEqual | Above | AboveEqual | Below | BelowEqual | GreaterThan
                | GreaterEqual | LessThan | LessEqual => {
                    use super::x86_64::Condition as C;
                    load(&mut enc, 0, Rax)?;
                    load(&mut enc, 1, Rcx)?;
                    match proc.get_value(v.child(0))?.ty() {
                        Type::Int32 => enc.cmpl_rr(Rcx, Rax),
                        Type::Int64 => enc.cmpq_rr(Rcx, Rax),
                        _ => return None,
                    }
                    let condition = match v.opcode() {
                        Equal => C::Equal,
                        NotEqual => C::NotEqual,
                        Above => C::Above,
                        AboveEqual => C::AboveOrEqual,
                        Below => C::Below,
                        BelowEqual => C::BelowOrEqual,
                        GreaterThan => C::Greater,
                        GreaterEqual => C::GreaterOrEqual,
                        LessThan => C::Less,
                        LessEqual => C::LessOrEqual,
                        _ => return None,
                    };
                    enc.setcc_r(condition, Rax);
                    enc.movzbl_rr(Rax, Rax);
                }
                IToD | IToF | DoubleToFloat | FloatToDouble => {
                    use super::x86_64::Xmm::Xmm0;
                    load(&mut enc, 0, Rax)?;
                    let input = proc.get_value(v.child(0))?.ty();
                    // Fixed SSE2 register forms. Use a direct conversion
                    // from i64 to f32 to avoid an intermediate rounding.
                    match (v.opcode(), input) {
                        (IToD, Type::Int32) => enc.cvtsi2sd_rr(Rax, Xmm0),
                        (IToD, Type::Int64) => {
                            enc.append_raw_verified_fast_path(&[0xf2, 0x48, 0x0f, 0x2a, 0xc0])
                        }
                        (IToF, Type::Int32) => {
                            enc.append_raw_verified_fast_path(&[0xf3, 0x0f, 0x2a, 0xc0])
                        }
                        (IToF, Type::Int64) => {
                            enc.append_raw_verified_fast_path(&[0xf3, 0x48, 0x0f, 0x2a, 0xc0])
                        }
                        (DoubleToFloat, Type::Double) => {
                            enc.movq_gpr_xmm(Rax, Xmm0);
                            enc.append_raw_verified_fast_path(&[0xf2, 0x0f, 0x5a, 0xc0]);
                        }
                        (FloatToDouble, Type::Float) => {
                            enc.movq_gpr_xmm(Rax, Xmm0);
                            enc.append_raw_verified_fast_path(&[0xf3, 0x0f, 0x5a, 0xc0]);
                        }
                        _ => return None,
                    }
                    enc.movq_xmm_gpr(Xmm0, Rax);
                    if v.ty() == Type::Float {
                        enc.movl_rr(Rax, Rax);
                    }
                }
                Abs | Neg => {
                    load(&mut enc, 0, Rax)?;
                    match (v.ty(), v.opcode()) {
                        (Type::Float, Abs) => enc.andl_ir(i32::MAX, Rax),
                        (Type::Float, Neg) => enc.xorl_ir(i32::MIN, Rax),
                        (Type::Double, Abs) => {
                            enc.movq_i64r(i64::MAX as u64, Rcx);
                            enc.append_raw_verified_fast_path(&[0x48, 0x21, 0xc8]); // and rax, rcx
                        }
                        (Type::Double, Neg) => {
                            enc.movq_i64r(1 << 63, Rcx);
                            enc.xorq_rr(Rcx, Rax);
                        }
                        _ => return None,
                    }
                }
                Sqrt => {
                    use super::x86_64::Xmm::Xmm0;
                    load(&mut enc, 0, Rax)?;
                    enc.movq_gpr_xmm(Rax, Xmm0);
                    match v.ty() {
                        Type::Float => {
                            // sqrtss xmm0, xmm0 (SSE baseline on all x86-64).
                            enc.append_raw_verified_fast_path(&[0xf3, 0x0f, 0x51, 0xc0]);
                        }
                        Type::Double => enc.sqrtsd_rr(Xmm0, Xmm0),
                        _ => return None,
                    }
                    enc.movq_xmm_gpr(Xmm0, Rax);
                    if v.ty() == Type::Float {
                        enc.movl_rr(Rax, Rax);
                    }
                }
                Ceil | Floor | FTrunc => {
                    if !std::arch::is_x86_feature_detected!("sse4.1") {
                        return None;
                    }
                    use super::x86_64::Xmm::Xmm0;
                    // SSE4.1 imm8 rounding modes with precision-exception suppression (bit 3):
                    // 0x09 = floor (-Inf), 0x0a = ceil (+Inf), 0x0b = trunc (toward zero).
                    let mode: u8 = match v.opcode() {
                        Floor => 0x09,
                        Ceil => 0x0a,
                        FTrunc => 0x0b,
                        _ => return None,
                    };
                    load(&mut enc, 0, Rax)?;
                    enc.movq_gpr_xmm(Rax, Xmm0);
                    match v.ty() {
                        Type::Float => {
                            // roundss xmm0, xmm0, imm8 (SSE4.1, gated above).
                            enc.append_raw_verified_fast_path(&[
                                0x66, 0x0f, 0x3a, 0x0a, 0xc0, mode,
                            ]);
                        }
                        Type::Double => enc.roundsd_rri(Xmm0, Xmm0, mode),
                        _ => return None,
                    }
                    enc.movq_xmm_gpr(Xmm0, Rax);
                    if v.ty() == Type::Float {
                        enc.movl_rr(Rax, Rax);
                    }
                }
                Select => {
                    load(&mut enc, 0, Rax)?;
                    enc.testl_rr(Rax, Rax);
                    let otherwise = enc.je_rel32();
                    load(&mut enc, 1, Rax)?;
                    let join = enc.jmp_rel32();
                    enc.patch_rel32(otherwise, enc.len()).ok()?;
                    load(&mut enc, 2, Rax)?;
                    enc.patch_rel32(join, enc.len()).ok()?;
                }
                Add | Sub | Mul | Div | Mod | UDiv | UMod | BitAnd | BitOr | BitXor | Shl
                | SShr | ZShr | RotL | RotR => {
                    load(&mut enc, 0, Rax)?;
                    load(&mut enc, 1, Rcx)?;
                    match (v.ty(), v.opcode()) {
                        (Type::Float, op @ (Add | Sub | Mul | Div)) => {
                            use super::x86_64::Xmm::{Xmm0, Xmm1};
                            enc.movq_gpr_xmm(Rax, Xmm0);
                            enc.movq_gpr_xmm(Rcx, Xmm1);
                            // addss/subss/mulss/divss xmm0, xmm1.
                            enc.append_raw_verified_fast_path(match op {
                                Add => &[0xf3, 0x0f, 0x58, 0xc1],
                                Sub => &[0xf3, 0x0f, 0x5c, 0xc1],
                                Mul => &[0xf3, 0x0f, 0x59, 0xc1],
                                Div => &[0xf3, 0x0f, 0x5e, 0xc1],
                                _ => return None,
                            });
                            enc.movq_xmm_gpr(Xmm0, Rax);
                            enc.movl_rr(Rax, Rax);
                        }
                        (Type::Int64, Mul) => {
                            enc.append_raw_verified_fast_path(&[0x48, 0x0f, 0xaf, 0xc1])
                        } // imul rax, rcx
                        (Type::Int64, BitAnd) => {
                            enc.append_raw_verified_fast_path(&[0x48, 0x21, 0xc8])
                        }
                        (Type::Double, op @ (Add | Sub | Mul | Div)) => {
                            use super::x86_64::Xmm::{Xmm0, Xmm1};
                            enc.movq_gpr_xmm(Rax, Xmm0);
                            enc.movq_gpr_xmm(Rcx, Xmm1);
                            match op {
                                Add => enc.addsd_rr(Xmm1, Xmm0),
                                Sub => enc.subsd_rr(Xmm1, Xmm0),
                                Mul => enc.mulsd_rr(Xmm1, Xmm0),
                                Div => enc.divsd_rr(Xmm1, Xmm0),
                                _ => return None,
                            }
                            enc.movq_xmm_gpr(Xmm0, Rax);
                        }
                        (Type::Int32, op @ (Div | Mod)) => {
                            traps = true;
                            checked_div(&mut enc, v.origin().bytecode_index()?, op == Mod)?
                        }
                        (Type::Int64, op @ (Div | Mod)) => {
                            traps = true;
                            checked_div64(&mut enc, v.origin().bytecode_index()?, op == Mod)?
                        }
                        (width @ (Type::Int32 | Type::Int64), op @ (UDiv | UMod)) => {
                            traps = true;
                            let pc = v.origin().bytecode_index()?;
                            let fault = i32::try_from(pc.checked_mul(4)?).ok()? | 2;
                            if width == Type::Int64 {
                                enc.testq_rr(Rcx, Rcx);
                            } else {
                                enc.testl_rr(Rcx, Rcx);
                            }
                            let ok = enc.jne_rel32();
                            enc.movl_i32r(fault, Rax);
                            enc.ret();
                            enc.patch_rel32(ok, enc.len()).ok()?;
                            enc.xorl_rr(Rdx, Rdx);
                            // With a zero high half, a nonzero divisor
                            // guarantees a representable unsigned quotient.
                            if width == Type::Int64 {
                                enc.append_raw_verified_fast_path(&[0x48, 0xf7, 0xf1]); // div rcx
                            } else {
                                enc.append_raw_verified_fast_path(&[0xf7, 0xf1]); // div ecx
                            }
                            if op == UMod {
                                enc.movq_rr(Rdx, Rax);
                            }
                        }
                        // CL masks the count to the Wasm width.
                        (Type::Int32, RotL) => enc.append_raw_verified_fast_path(&[0xd3, 0xc0]),
                        (Type::Int32, RotR) => enc.append_raw_verified_fast_path(&[0xd3, 0xc8]),
                        (Type::Int64, RotL) => {
                            enc.append_raw_verified_fast_path(&[0x48, 0xd3, 0xc0])
                        }
                        (Type::Int64, RotR) => {
                            enc.append_raw_verified_fast_path(&[0x48, 0xd3, 0xc8])
                        }
                        (Type::Int64, Shl) => {
                            enc.append_raw_verified_fast_path(&[0x48, 0xd3, 0xe0])
                        }
                        (Type::Int64, SShr) => {
                            enc.append_raw_verified_fast_path(&[0x48, 0xd3, 0xf8])
                        }
                        (Type::Int64, ZShr) => {
                            enc.append_raw_verified_fast_path(&[0x48, 0xd3, 0xe8])
                        }
                        (Type::Int32, Shl) => enc.shll_cl_r(Rax),
                        (Type::Int32, SShr) => enc.sarl_cl_r(Rax),
                        (Type::Int32, ZShr) => enc.shrl_cl_r(Rax),
                        (Type::Int32, Add) => enc.addl_rr(Rcx, Rax),
                        (Type::Int32, Sub) => enc.subl_rr(Rcx, Rax),
                        (Type::Int32, Mul) => enc.imull_rr(Rcx, Rax),
                        (Type::Int32, BitAnd) => enc.andl_rr(Rcx, Rax),
                        (Type::Int32, BitOr) => enc.orl_rr(Rcx, Rax),
                        (Type::Int32, BitXor) => enc.xorl_rr(Rcx, Rax),
                        (Type::Int64, Add) => enc.addq_rr(Rcx, Rax),
                        (Type::Int64, Sub) => enc.subq_rr(Rcx, Rax),
                        (Type::Int64, BitOr) => enc.orq_rr(Rcx, Rax),
                        (Type::Int64, BitXor) => enc.xorq_rr(Rcx, Rax),
                        _ => return None,
                    }
                }
                Branch | Return | Jump | Oops if slot + 1 == ids.len() => {
                    let branch = v.opcode() == Branch;
                    if branch {
                        load(&mut enc, 0, Rax)?;
                        enc.testl_rr(Rax, Rax);
                        enc.setcc_r(super::x86_64::Condition::NotEqual, Rax);
                        enc.movzbl_rr(Rax, Rax);
                    } else if handoff.leave_rax {
                        let last = ids.get(slot.checked_sub(1)?)?;
                        if v.opcode() != Return
                            || v.children() != [*last]
                            || outputs.last() != Some(last)
                        {
                            return None;
                        }
                    } else {
                        enc.movl_i32r(0, Rax);
                    }
                    return Some(Body {
                        traps,
                        enc,
                        slots: slot,
                        reuses,
                        branch,
                    });
                }
                _ => return None,
            }
            let location = places[slot];
            if let Some(reg) = location.reg {
                enc.movq_rr(Rax, reg);
            }
            if location.output || (location.reg.is_none() && location.last > slot) {
                enc.movq_rm(Rax, (slot * 8) as i32, R9);
            }
        }
        None
    }

    pub(crate) fn execute(
        &self,
        args: &[u64],
        words: &mut Vec<u64>,
        site: &mut usize,
        fuel: &mut u64,
    ) -> Result<Option<bool>, Trap> {
        if args.len() != self.inputs {
            return Err(Trap::Inconsistent);
        }
        // The emitter verifies that every scratch read follows a write
        // in this same leaf. No value from another block is observed.
        words.resize(self.words, 0);
        let allowance = (*fuel).min(MAX_REPEATS);
        let mut frame = NativeFrameContext {
            locals_ptr: words.as_mut_ptr(),
            locals_len: words.len(),
            args_ptr: args.as_ptr(),
            args_len: args.len(),
            constants_ptr: std::ptr::null(),
            constants_len: 0,
            property_bases_ptr: std::ptr::null(),
            property_values_ptr: std::ptr::null(),
            property_hits: 0,
            property_log_cursor: std::ptr::null_mut(),
            property_log_end: std::ptr::null_mut(),
            remaining_budget: allowance,
            exit_kind: 0,
            exit_pc: 0,
            exit_reason: 0,
            typed_ptr: std::ptr::null_mut(),
            inlined_calls: 0,
            cells_ptr: std::ptr::null(),
            cells_len: 0,
            cell_data_ptr: std::ptr::null(),
            rope_nodes_ptr: std::ptr::null(),
            utf16_cache_ptr: std::ptr::null(),
            ascii_base: 0,
            empty_string_word: 0,
            string_methods_ptr: std::ptr::null(),
            global_this_word: 0,
            math_obj_word: 0,
            math_methods_ptr: std::ptr::null(),
            global_scope_mask: 0,
            math_intrinsic_hits: 0,
            math_lookup_hits: 0,
            math_scope_hits: 0,
            math_scope_fallbacks: 0,
        };
        let status = self
            .buffer
            .call(0, &mut frame)
            .map_err(|_| Trap::Inconsistent)?;
        self.entries.set(self.entries.get().saturating_add(1));
        let repeats = allowance
            .checked_sub(frame.remaining_budget)
            .ok_or(Trap::Inconsistent)?;
        *fuel -= repeats;
        self.repeats.set(self.repeats.get().saturating_add(repeats));
        match status {
            0 | 1 if self.branch => {
                self.branches
                    .set(self.branches.get().saturating_add(1 + repeats));
                Ok(Some(status == 1))
            }
            0 => Ok(None),
            _ if status & 2 != 0 => {
                *site = (status >> 2) as usize;
                self.traps.set(self.traps.get().saturating_add(1));
                Err(if status & 3 == 2 {
                    Trap::DivisionByZero
                } else {
                    Trap::IntegerOverflow
                })
            }
            _ => Err(Trap::Inconsistent),
        }
    }

    pub(crate) fn bytes(&self) -> usize {
        self.buffer.code_len()
    }
}

// A second verified entry point takes one checked, exclusively borrowed
// word. No Wasm-computed displacement, memory base or length is embedded
// in generated code. The window cannot escape this synchronous call.
struct WordAccess {
    entry: usize,
    store: bool,
    width: usize,
    generation: Cell<Option<u64>>,
}
impl WordAccess {
    fn template(exit: crate::wasm_exec::compile::Op) -> Option<(bool, usize, &'static [u8])> {
        use crate::wasm_exec::compile::Op;
        // Closed set of fixed forms missing from the shared encoder.
        // All memory operands are [r9+0], with AL/AX/EAX/RAX as the
        // only source or destination. The opcode selects a template,
        // never a register, displacement or literal byte of machine code.
        let (store, width, encoding): (bool, usize, &[u8]) = match exit {
            Op::Load { op, .. } => match op {
                0x29 | 0x2b => (false, 8, &[]),
                0x28 | 0x2a | 0x35 => (false, 4, &[0x41, 0x8b, 0x01]), // mov eax
                0x2c => (false, 1, &[0x41, 0x0f, 0xbe, 0x01]),         // movsx eax, byte
                0x2d | 0x31 => (false, 1, &[0x41, 0x0f, 0xb6, 0x01]),  // movzx eax, byte
                0x2e => (false, 2, &[0x41, 0x0f, 0xbf, 0x01]),         // movsx eax, word
                0x2f | 0x33 => (false, 2, &[0x41, 0x0f, 0xb7, 0x01]),  // movzx eax, word
                0x30 => (false, 1, &[0x49, 0x0f, 0xbe, 0x01]),         // movsx rax, byte
                0x32 => (false, 2, &[0x49, 0x0f, 0xbf, 0x01]),         // movsx rax, word
                0x34 => (false, 4, &[0x49, 0x63, 0x01]),               // movsxd rax, dword
                _ => return None,
            },
            Op::Store { op, .. } => match op {
                0x37 | 0x39 => (true, 8, &[]),
                0x36 | 0x38 | 0x3e => (true, 4, &[0x41, 0x89, 0x01]), // mov dword, eax
                0x3a | 0x3c => (true, 1, &[0x41, 0x88, 0x01]),        // mov byte, al
                0x3b | 0x3d => (true, 2, &[0x66, 0x41, 0x89, 0x01]),  // mov word, ax
                _ => return None,
            },
            _ => return None,
        };
        Some((store, width, encoding))
    }
    fn emit(enc: &mut X86_64Encoder, exit: crate::wasm_exec::compile::Op) -> Option<Self> {
        let (store, width, encoding) = Self::template(exit)?;
        let entry = enc.len();
        enc.movq_mr(CTX_LOCALS_PTR_OFFSET, Rdi, R9);
        if store {
            enc.movq_mr(CTX_ARGS_PTR_OFFSET, Rdi, R8);
            enc.movq_mr(0, R8, Rax);
        }
        if width < 8 {
            enc.append_raw_verified_fast_path(encoding);
        } else if store {
            enc.movq_rm(Rax, 0, R9);
        } else {
            enc.movq_mr(0, R9, Rax);
        }
        enc.ret();
        Some(Self {
            entry,
            store,
            width,
            generation: Cell::new(None),
        })
    }
}
impl Leaf {
    pub(crate) fn access_width(&self) -> Option<usize> {
        self.word.as_ref().map(|word| word.width)
    }

    pub(crate) fn access(
        &self,
        window: &mut [u8; 8],
        generation: u64,
        store: Option<u64>,
    ) -> Result<Option<u64>, Trap> {
        let word = self.word.as_ref().ok_or(Trap::Inconsistent)?;
        if word.store != store.is_some() {
            return Err(Trap::Inconsistent);
        }
        if word
            .generation
            .replace(Some(generation))
            .is_some_and(|prior| prior != generation)
        {
            self.relocations
                .set(self.relocations.get().saturating_add(1));
            return Ok(None);
        }
        let args = store.as_slice();
        let mut frame = NativeFrameContext {
            // movq permits unaligned access. Rust never dereferences this
            // pointer as a u64 and only the one verified word is exposed.
            locals_ptr: window.as_mut_ptr().cast(),
            locals_len: 1,
            args_ptr: args.as_ptr(),
            args_len: args.len(),
            constants_ptr: std::ptr::null(),
            constants_len: 0,
            property_bases_ptr: std::ptr::null(),
            property_values_ptr: std::ptr::null(),
            property_hits: 0,
            property_log_cursor: std::ptr::null_mut(),
            property_log_end: std::ptr::null_mut(),
            remaining_budget: 0,
            exit_kind: 0,
            exit_pc: 0,
            exit_reason: 0,
            typed_ptr: std::ptr::null_mut(),
            inlined_calls: 0,
            cells_ptr: std::ptr::null(),
            cells_len: 0,
            cell_data_ptr: std::ptr::null(),
            rope_nodes_ptr: std::ptr::null(),
            utf16_cache_ptr: std::ptr::null(),
            ascii_base: 0,
            empty_string_word: 0,
            string_methods_ptr: std::ptr::null(),
            global_this_word: 0,
            math_obj_word: 0,
            math_methods_ptr: std::ptr::null(),
            global_scope_mask: 0,
            math_intrinsic_hits: 0,
            math_lookup_hits: 0,
            math_scope_hits: 0,
            math_scope_fallbacks: 0,
        };
        let bits = self
            .buffer
            .call(word.entry, &mut frame)
            .map_err(|_| Trap::Inconsistent)?;
        if word.width < 8 {
            self.narrow_entries
                .set(self.narrow_entries.get().saturating_add(1));
        }
        self.memory_entries
            .set(self.memory_entries.get().saturating_add(1));
        Ok(Some(bits))
    }
}
