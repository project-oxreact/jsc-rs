// SPDX-License-Identifier: BSD-3-Clause
//! Count static instructions, including slow paths and OSR stubs. Keep
//! emission private so a new opcode must also specify how it is counted.
use super::super::x86_64::{BranchSite, Condition, Gpr, X86_64Encoder, Xmm};

pub(super) struct Asm {
    pub(super) encoder: X86_64Encoder,
    pub(super) instructions: usize,
}

macro_rules! one {
    (($($arg:ident:$ty:ty),*) -> $out:ty; $($name:ident),+) => {
        one!(@methods ($($arg:$ty),*) $out; $($name),+);
    };
    (@methods $args:tt $out:ty; $($name:ident),+) => {
        $(one!(@emit $args $out; $name);)+
    };
    (@emit ($($arg:ident:$ty:ty),*) $out:ty; $name:ident) => {
        pub(super) fn $name(&mut self, $($arg:$ty),*) -> $out {
            self.instructions+=1;
            self.encoder.$name($($arg),*)
        }
    };
}

impl Asm {
    pub(super) fn new() -> Self {
        Self {
            encoder: X86_64Encoder::new(),
            instructions: 0,
        }
    }
    pub(super) fn len(&self) -> usize {
        self.encoder.len()
    }
    pub(super) fn box_int32(&mut self, src: Gpr, dst: Gpr, tag: Gpr) {
        self.instructions += 1 + usize::from(src != dst);
        self.encoder.box_int32(src, dst, tag);
    }
    one!(() -> (); cdq,ret);
    one!((c:Condition) -> BranchSite; jcc_rel32_cond);
    one!(() -> BranchSite; ja_rel32,jae_rel32,jb_rel32,je_rel32,jmp_rel32,jne_rel32,jnp_rel32,jns_rel32,jo_rel32);
    one!((r:Gpr) -> (); decq_r,idivl_r,negl_r,sarl_cl_r,shll_cl_r,shrl_cl_r);
    one!((imm:i32,r:Gpr) -> (); addl_ir,addq_ir,andl_ir,cmpl_ir,movl_i32r,subq_ir);
    one!((x:Gpr,y:Gpr) -> (); addl_rr,addq_rr,andl_rr,cmpl_rr,cmpq_rr,imull_rr,movl_rr,movq_rr,movzbl_rr,orl_rr,orq_rr,subl_rr,subq_rr,testl_rr,testq_rr,xorl_rr,xorq_rr);
    one!((imm:u64,r:Gpr) -> (); movq_i64r);
    one!((imm:i32,disp:i32,base:Gpr) -> (); movq_i32m);
    one!((disp:i32,base:Gpr,dst:Gpr) -> (); movq_mr);
    one!((src:Gpr,disp:i32,base:Gpr) -> (); movq_rm);
    one!((c:Condition,r:Gpr) -> (); setcc_r);
    one!((src:Gpr,dst:Xmm) -> (); cvtsi2sd_rr,movq_gpr_xmm);
    one!((src:Xmm,dst:Gpr) -> (); movq_xmm_gpr);
    one!((x:Xmm,y:Xmm) -> (); addsd_rr,divsd_rr,mulsd_rr,subsd_rr,ucomisd_rr);
}
