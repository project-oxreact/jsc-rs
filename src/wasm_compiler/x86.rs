// SPDX-License-Identifier: BSD-3-Clause
//! Leaf B3 block emitter for the Linux System V x86-64 context ABI.
//! This module sits inside baseline so raw mappings and executable bytes
//! never cross the sealed platform boundary. No backward jumps, calls, stack
//! adjustments or data-dependent addresses are emitted. All loads and
//! stores are fixed offsets into length-checked word slices.

use super::platform::{
    CTX_ARGS_PTR_OFFSET, CTX_LOCALS_PTR_OFFSET, ExecutableBuffer, NativeFrameContext, VerifiedCode,
};
use super::x86_64::{Gpr, Gpr::*, X86_64Encoder};
use crate::wasm_exec::Trap;
use std::cell::Cell;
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

// Only local forward transfers are permitted. Both failure paths
// return before the CPU can execute an exceptional idiv.
fn checked_div(enc: &mut X86_64Encoder, pc: u32) -> Option<()> {
    // The low two bits distinguish the exit from a boolean decision.
    let origin = i32::try_from(pc.checked_mul(4)?).ok()?;
    enc.testl_rr(Rcx, Rcx);
    let nonzero = enc.jne_rel32();
    enc.movl_i32r(origin | 2, Rax);
    enc.ret();
    enc.patch_rel32(nonzero, enc.len()).ok()?;
    enc.cmpl_ir(-1, Rcx);
    let safe = enc.jne_rel32();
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

use crate::b3::{BlockId, Opcode::*, Procedure, Type, ValueId};

pub(crate) struct Leaf {
    buffer: ExecutableBuffer,
    inputs: usize,
    words: usize,
    pub(crate) reuses: usize,
    pub(crate) branches: Cell<u64>,
    pub(crate) traps: Cell<u64>,
    branch: bool,
    word: Option<WordAccess>,
    pub(crate) memory_entries: Cell<u64>,
    pub(crate) relocations: Cell<u64>,
    pub(crate) entries: std::cell::Cell<u64>,
}

impl Leaf {
    pub(crate) fn compile(
        proc: &Procedure,
        block: BlockId,
        inputs: usize,
        outputs: &[ValueId],
        exit: crate::wasm_exec::compile::Op,
    ) -> Option<Self> {
        let ids = proc.get_block_values(block)?;
        if ids.len() < 2 || ids.len() > 512 {
            return None;
        }
        let places = locations(proc, ids, outputs)?;
        let mut reuses = 0;
        let start = ids.first()?.index();
        let mut enc = X86_64Encoder::new();
        enc.movq_mr(CTX_ARGS_PTR_OFFSET, Rdi, R8);
        enc.movq_mr(CTX_LOCALS_PTR_OFFSET, Rdi, R9);
        for (slot, &id) in ids.iter().enumerate() {
            let v = proc.get_value(id)?;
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
                    enc.movq_mr((reg * 8) as i32, R8, Rax);
                }
                Const32 => enc.movl_i32r(v.as_const32()?, Rax),
                Const64 => enc.movq_i64r(v.as_const64()? as u64, Rax),
                ConstDouble => enc.movq_i64r(v.as_const_double()?.to_bits(), Rax),
                ConstFloat => enc.movl_i32r(v.as_const_float()?.to_bits() as i32, Rax),
                BitwiseCast | ZExt32 | Trunc => {
                    load(&mut enc, 0, Rax)?;
                    if matches!(v.opcode(), Trunc | ZExt32) {
                        enc.movl_rr(Rax, Rax);
                    }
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
                Add | Sub | Mul | Div | BitAnd | BitOr | BitXor | Shl | SShr | ZShr => {
                    load(&mut enc, 0, Rax)?;
                    load(&mut enc, 1, Rcx)?;
                    match (v.ty(), v.opcode()) {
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
                        (Type::Int32, Div) => checked_div(&mut enc, v.origin().bytecode_index()?)?,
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
                    } else {
                        enc.movl_i32r(0, Rax);
                    }
                    enc.ret();
                    let word = WordAccess::emit(&mut enc, exit);
                    let mut entries = vec![0];
                    if let Some(w) = &word {
                        entries.push(w.entry);
                    }
                    let code = VerifiedCode::from_compiler(enc.into_bytes(), entries);
                    return Some(Self {
                        buffer: ExecutableBuffer::map(&code).ok()?,
                        inputs,
                        words: slot,
                        branch,
                        reuses,
                        word,
                        memory_entries: Cell::new(0),
                        relocations: Cell::new(0),
                        branches: Cell::new(0),
                        traps: Cell::new(0),
                        entries: std::cell::Cell::new(0),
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
    ) -> Result<Option<bool>, Trap> {
        if args.len() != self.inputs {
            return Err(Trap::Inconsistent);
        }
        // The emitter verifies that every scratch read follows a write
        // in this same leaf. No value from another block is observed.
        words.resize(self.words, 0);
        let mut frame = NativeFrameContext {
            locals_ptr: words.as_mut_ptr(),
            locals_len: words.len(),
            args_ptr: args.as_ptr(),
            args_len: args.len(),
            constants_ptr: std::ptr::null(),
            constants_len: 0,
            remaining_budget: 0,
            exit_kind: 0,
            exit_pc: 0,
            exit_reason: 0,
            typed_ptr: std::ptr::null_mut(),
        };
        let status = self
            .buffer
            .call(0, &mut frame)
            .map_err(|_| Trap::Inconsistent)?;
        self.entries.set(self.entries.get().saturating_add(1));
        match status {
            0 | 1 if self.branch => {
                self.branches.set(self.branches.get().saturating_add(1));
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
    generation: Cell<Option<u64>>,
}
impl WordAccess {
    fn emit(enc: &mut X86_64Encoder, exit: crate::wasm_exec::compile::Op) -> Option<Self> {
        use crate::wasm_exec::compile::Op;
        let store = match exit {
            Op::Load {
                op: 0x29 | 0x2b, ..
            } => false,
            Op::Store {
                op: 0x37 | 0x39, ..
            } => true,
            _ => return None,
        };
        let entry = enc.len();
        enc.movq_mr(CTX_LOCALS_PTR_OFFSET, Rdi, R9);
        if store {
            enc.movq_mr(CTX_ARGS_PTR_OFFSET, Rdi, R8);
            enc.movq_mr(0, R8, Rax);
            enc.movq_rm(Rax, 0, R9);
        } else {
            enc.movq_mr(0, R9, Rax);
        }
        enc.ret();
        Some(Self {
            entry,
            store,
            generation: Cell::new(None),
        })
    }
}
impl Leaf {
    pub(crate) fn has_word_access(&self) -> bool {
        self.word.is_some()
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
            remaining_budget: 0,
            exit_kind: 0,
            exit_pc: 0,
            exit_reason: 0,
            typed_ptr: std::ptr::null_mut(),
        };
        let bits = self
            .buffer
            .call(word.entry, &mut frame)
            .map_err(|_| Trap::Inconsistent)?;
        self.memory_entries
            .set(self.memory_entries.get().saturating_add(1));
        Ok(Some(bits))
    }
}
