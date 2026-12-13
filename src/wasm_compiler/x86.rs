// SPDX-License-Identifier: BSD-3-Clause
//! Leaf B3 block emitter for the Linux System V x86-64 context ABI.
//! This module sits inside baseline so raw mappings and executable bytes
//! never cross the sealed platform boundary. No jumps, calls, stack
//! adjustments or data-dependent addresses are emitted. All loads and
//! stores are fixed offsets into length-checked word slices.

use super::platform::{
    CTX_ARGS_PTR_OFFSET, CTX_LOCALS_PTR_OFFSET, ExecutableBuffer, NativeFrameContext, VerifiedCode,
};
use super::x86_64::{Gpr::*, X86_64Encoder};
use crate::b3::{BlockId, Opcode::*, Procedure, Type, ValueId};

pub(crate) struct Leaf {
    buffer: ExecutableBuffer,
    inputs: usize,
    words: usize,
    pub(crate) entries: std::cell::Cell<u64>,
}

impl Leaf {
    pub(crate) fn compile(proc: &Procedure, block: BlockId, inputs: usize) -> Option<Self> {
        let ids = proc.get_block_values(block)?;
        if ids.len() < 2 || ids.len() > 512 {
            return None;
        }
        let start = ids.first()?.index();
        let mut enc = X86_64Encoder::new();
        enc.movq_mr(CTX_ARGS_PTR_OFFSET, Rdi, R8);
        enc.movq_mr(CTX_LOCALS_PTR_OFFSET, Rdi, R9);
        for (slot, &id) in ids.iter().enumerate() {
            if id.index().checked_sub(start)? as usize != slot {
                return None;
            }
            let v = proc.get_value(id)?;
            let offset = |child: ValueId| {
                let index = child.index().checked_sub(start)? as usize;
                (index < slot).then_some((index * 8) as i32)
            };
            let left = || offset(*v.children().first()?);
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
                    enc.movq_mr(left()?, R9, Rax);
                    if matches!(v.opcode(), Trunc | ZExt32) {
                        enc.movl_rr(Rax, Rax);
                    }
                }
                Equal | NotEqual | Above | AboveEqual | Below | BelowEqual | GreaterThan
                | GreaterEqual | LessThan | LessEqual => {
                    use super::x86_64::Condition as C;
                    enc.movq_mr(left()?, R9, Rax);
                    enc.movq_mr(offset(*v.children().get(1)?)?, R9, Rcx);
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
                Add | Sub | Mul | Div | BitAnd | BitOr | BitXor | Shl | SShr | ZShr => {
                    enc.movq_mr(left()?, R9, Rax);
                    enc.movq_mr(offset(*v.children().get(1)?)?, R9, Rcx);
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
                    enc.ret();
                    let code = VerifiedCode::from_compiler(enc.into_bytes(), vec![0]);
                    return Some(Self {
                        buffer: ExecutableBuffer::map(&code).ok()?,
                        inputs,
                        words: slot,
                        entries: std::cell::Cell::new(0),
                    });
                }
                _ => return None,
            }
            enc.movq_rm(Rax, (slot * 8) as i32, R9);
        }
        None
    }

    pub(crate) fn execute(&self, args: &[u64], words: &mut Vec<u64>) -> Option<()> {
        if args.len() != self.inputs {
            return None;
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
        };
        self.buffer.call(0, &mut frame).ok()?;
        self.entries.set(self.entries.get().saturating_add(1));
        Some(())
    }

    pub(crate) fn bytes(&self) -> usize {
        self.buffer.code_len()
    }
}
