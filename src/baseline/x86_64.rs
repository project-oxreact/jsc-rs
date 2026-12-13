// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/assembler/{X86Assembler.h,MacroAssemblerX86_64.h,X86_64Registers.h}
//   Source/JavaScriptCore/jit/{GPRInfo.h,AssemblyHelpers.h,JITArithmetic.cpp,
//     JITAddGenerator.cpp,JITSubGenerator.cpp,JITBitAndGenerator.cpp,
//     JITBitOrGenerator.cpp,JITBitXorGenerator.cpp,JITLeftShiftGenerator.cpp,
//     JITRightShiftGenerator.cpp}
// See src/baseline/WEBKIT-LICENSES for complete original notices and terms.

//! Safe Rust Linux x86-64 machine-code encoder for Baseline `JSVALUE64` guarded
//! Int32 `op_add` and `op_sub` fast paths.
//!
//! This module translates an existing [`BinaryArithPlan`] into raw x86-64 bytes
//! plus explicit slow-exit labels and `rel32` branch fixups. It emits pure data
//! buffers (`Vec<u8>`) with zero `unsafe` code, zero executable/RWX mappings,
//! and no runtime dependency on an external assembler.
//!
//! # Linux x86-64 System V / JSC `JSVALUE64` Register Contract
//!
//! Default register assignments ([`RegisterContract::SYSTEM_V_JSC`]) match
//! pinned `jit/GPRInfo.h`, `assembler/X86_64Registers.h`, and
//! `jit/JITArithmetic.cpp` (`JIT::emitMathICFast`):
//!
//! | Register | System V Role | JSC Role | Fast-Path Contract |
//! | --- | --- | --- | --- |
//! | `rdi` | Arg 0 (caller-saved) | `argumentGPR0` / `globalObjectGPR` | Preserved untouched for slow-path C calls |
//! | `rsi` | Arg 1 (caller-saved) | `argumentGPR1` / `leftGPR` | Boxed `JSVALUE64` `lhs` on entry (unless `FastOperandLoads::OnlyRhs`); preserved on every slow exit |
//! | `rdx` | Arg 2 (caller-saved) | `argumentGPR2` / `rightGPR` | Boxed `JSVALUE64` `rhs` on entry (unless `FastOperandLoads::OnlyLhs`); preserved on every slow exit |
//! | `rax` | Return (caller-saved) | `returnValueGPR` / `resultGPR` | Receives boxed `JSVALUE64` Int32 result on fallthrough |
//! | `r10` | Scratch (caller-saved) | `regT5` / `scratchGPR` | Scratch register for `op_sub` and aliasing `op_add` (`noOverlap(left, right, result, scratch)`) |
//! | `r14` | Callee-saved | `numberTagRegister` | Must hold `JSValue::NumberTag` (`0xfffe_0000_0000_0000`) on entry; preserved read-only |
//! | `rbx`, `rbp`, `r12`, `r13`, `r15`, `rsp` | Callee-saved / SP | JSC frame & tag state | Strictly preserved (never written) |
//!
//! # Tag Check & Boxing Semantics (`JSVALUE64`)
//!
//! Under `JSVALUE64`, boxed Int32 values occupy `0xfffe_0000_0000_0000..=0xfffe_0000_ffff_ffff`
//! while all other well-formed JSValues (doubles including `-0.0`, cells/strings/objects,
//! booleans, `null`, `undefined`) are strictly less than `NUMBER_TAG` (`0xfffe_0000_0000_0000`)
//! under unsigned 64-bit comparison (`jit/AssemblyHelpers.h`, `branchIfNotInt32`):
//!
//! - Int32 guard: `cmp reg, r14` (`4c 39 ...`) followed by `jb rel32` (`0f 82 <rel32>`).
//! - Checked 32-bit arithmetic: `addl` / `subl` writes the 32-bit target register, which
//!   architecturally zero-extends bits 32..63 on x86-64, followed by `jo rel32` (`0f 80 <rel32>`).
//! - Boxing (`AssemblyHelpers::boxInt32`): `orq r14, result` (`4c 09 ...`), with a preceding
//!   `movq scratch, result` when `scratch != result`.
//! - Direct slow plans (`plan.fast_path.is_none()`): unconditional `jmp rel32` (`e9 <rel32>`).

use super::{
    AddInput, BinaryArithOp, BinaryArithPlan, BytecodeIndex, DirectSlowReason, FastOperandLoads,
    FastPathStep, OperandSide, SlowCaseKind, SlowCaseSite, SlowPathEntry, SlowPathPlan,
};
use crate::values::ValueBits;
use std::fmt;

/// `JSValue::NumberTag` on `JSVALUE64` (`0xfffe_0000_0000_0000`).
pub const NUMBER_TAG: u64 = 0xfffe_0000_0000_0000;

const _: () = {
    assert!(ValueBits::from_i32(0).raw() == NUMBER_TAG);
    assert!(ValueBits::from_i32(-1).raw() == (NUMBER_TAG | 0xffff_ffff));
};

// Opcode constants matching `assembler/X86Assembler.h`.
const OP_ADD_EV_GV: u8 = 0x01;
const OP_ADD_EAX_IV: u8 = 0x05;
const OP_OR_EV_GV: u8 = 0x09;
const OP_OR_EAX_IV: u8 = 0x0d;
const OP_2BYTE_ESCAPE: u8 = 0x0f;
const OP_AND_EV_GV: u8 = 0x21;
const OP_AND_EAX_IV: u8 = 0x25;
const OP_SUB_EV_GV: u8 = 0x29;
const OP_SUB_EAX_IV: u8 = 0x2d;
const OP_XOR_EV_GV: u8 = 0x31;
const OP_XOR_EAX_IV: u8 = 0x35;
const OP_CMP_EV_GV: u8 = 0x39;
const OP_CMP_EAX_IV: u8 = 0x3d;
const PRE_REX: u8 = 0x40;
const OP_PUSH_EAX: u8 = 0x50;
const OP_POP_EAX: u8 = 0x58;
const OP_MOVSXD: u8 = 0x63;
const OP_IMUL_GV_EV_IZ: u8 = 0x69;
const OP_IMUL_GV_EV_IB: u8 = 0x6b;
const OP_GROUP1_EV_IZ: u8 = 0x81;
const OP_GROUP1_EV_IB: u8 = 0x83;
const OP_TEST_EV_GV: u8 = 0x85;
const OP_MOV_EV_GV: u8 = 0x89;
const OP_MOV_EV_GV8: u8 = 0x88;
const OP_MOV_GV_EV: u8 = 0x8b;
const OP_CDQ: u8 = 0x99;
const OP_MOV_EAX_IV: u8 = 0xb8;
const OP_GROUP2_EV_IB: u8 = 0xc1;
const OP_RET: u8 = 0xc3;
const OP_GROUP11_EV_IZ: u8 = 0xc7;
const OP_GROUP2_EV_1: u8 = 0xd1;
const OP_GROUP2_EV_CL: u8 = 0xd3;
const OP_JMP_REL32: u8 = 0xe9;
const OP_GROUP3_EV: u8 = 0xf7;
const OP_GROUP5_EV: u8 = 0xff;
const GROUP5_OP_CALLN: u8 = 2;

const OP2_CVTSI2SD_VSD_ED: u8 = 0x2a;
const OP2_CVTTSD2SI_GD_WSD: u8 = 0x2c;
const OP2_UCOMISD_VSD_WSD: u8 = 0x2e;
const OP2_3BYTE_ESCAPE_3A: u8 = 0x3a;
const OP2_CMOVCC: u8 = 0x40;
const OP2_XORPD_VPD_WPD: u8 = 0x57;
const OP2_SQRTSD_VSD_WSD: u8 = 0x51;
const OP2_ANDPD_VPD_WPD: u8 = 0x54;
const OP2_ORPD_VPD_WPD: u8 = 0x56;
const OP2_ADDSD_VSD_WSD: u8 = 0x58;
const OP2_MULSD_VSD_WSD: u8 = 0x59;
const OP2_CVTSD2SS_VSS_WSD: u8 = 0x5a;
const OP2_SUBSD_VSD_WSD: u8 = 0x5c;
const OP2_DIVSD_VSD_WSD: u8 = 0x5e;
const OP2_MOVDQU_VD_WSD: u8 = 0x6f;
const OP2_MOVDQU_WSD_VD: u8 = 0x7f;
const OP2_MOVDQA_VD_WSD: u8 = 0x6f;
const OP2_MOVDQA_WSD_VD: u8 = 0x7f;
const OP2_PAND_VPD_WPD: u8 = 0xdb;
const OP2_MOVUPS_VD_WSD: u8 = 0x10;
const OP2_MOVUPS_WSD_VD: u8 = 0x11;
const OP2_PADDB_VPD_WPD: u8 = 0xfc;
const OP2_PADDW_VPD_WPD: u8 = 0xfd;
const OP2_PADDD_VPD_WPD: u8 = 0xfe;
const OP2_PSUBB_VPD_WPD: u8 = 0xf8;
const OP2_PSUBW_VPD_WPD: u8 = 0xf9;
const OP2_PSUBD_VPD_WPD: u8 = 0xfa;
const OP2_PSLLW_VPD_WPD: u8 = 0xf1;
const OP2_PSLLD_VPD_WPD: u8 = 0xf2;
const OP2_PSLLQ_VPD_WPD: u8 = 0xf3;
const OP2_PSRLW_VPD_WPD: u8 = 0xd1;
const OP2_PSRLD_VPD_WPD: u8 = 0xd2;
const OP2_PSRLQ_VPD_WPD: u8 = 0xd3;
const OP2_PSRAW_VPD_WPD: u8 = 0xe1;
const OP2_PSRAD_VPD_WPD: u8 = 0xe2;
const OP2_PSHUFD_VPD_WPD: u8 = 0x70;
const OP2_PCMPEQB_VPD_WPD: u8 = 0x74;
const OP2_PCMPEQW_VPD_WPD: u8 = 0x75;
const OP2_PCMPEQD_VPD_WPD: u8 = 0x76;
const OP2_PCMPGTB_VPD_WPD: u8 = 0x64;
const OP2_PCMPGTW_VPD_WPD: u8 = 0x65;
const OP2_PCMPGTD_VPD_WPD: u8 = 0x66;
const OP2_CMPSD_VSD_WSD: u8 = 0xc2;
const OP2_GROUP14_EV_IB: u8 = 0x71;
const OP2_GROUP13_EV_IB: u8 = 0x72;
const OP2_GROUP12_EV_IB: u8 = 0x73;
const OP2_PADDQ_VPD_WPD: u8 = 0xd4;
const OP2_POR_VPD_WPD: u8 = 0xeb;
const OP2_PXOR_VPD_WPD: u8 = 0xef;
const OP2_PSUBQ_VPD_WPD: u8 = 0xfb;
const OP2_MOVSD_VD_WSD: u8 = 0x10;
const OP2_MOVSD_WSD_VD: u8 = 0x11;
const OP2_MOVD_VD_ED: u8 = 0x6e;
const OP2_MOVD_ED_VD: u8 = 0x7e;
const OP2_JCC_REL32: u8 = 0x80;
const OP2_SETCC: u8 = 0x90;
const OP2_IMUL_GV_EV: u8 = 0xaf;
const OP2_MOVZX_GV_EB: u8 = 0xb6;
const OP2_BSR_GV_EV: u8 = 0xbd;

const OP3_ROUNDSD_VSD_WSD_IB: u8 = 0x0b;
const OP2_MOVZX_GV_EW: u8 = 0xb7;
const OP2_MOVSX_GV_EB: u8 = 0xbe;
const OP2_MOVSX_GV_EW: u8 = 0xbf;
const OP_MOVSXD_GV_EV: u8 = 0x63;

const PRE_SSE_66: u8 = 0x66;
const PRE_SSE_F3: u8 = 0xf3;
const PRE_SSE_F2: u8 = 0xf2;

const GROUP1_OP_ADD: u8 = 0;
const GROUP1_OP_OR: u8 = 1;
const GROUP1_OP_AND: u8 = 4;
const GROUP1_OP_SUB: u8 = 5;
const GROUP1_OP_XOR: u8 = 6;
const GROUP1_OP_CMP: u8 = 7;
const GROUP2_OP_SHL: u8 = 4;
const GROUP2_OP_SHR: u8 = 5;
const GROUP2_OP_SAR: u8 = 7;
const GROUP3_OP_NOT: u8 = 2;
const GROUP3_OP_NEG: u8 = 3;
const GROUP3_OP_DIV: u8 = 6;
const GROUP3_OP_IDIV: u8 = 7;
const GROUP5_OP_DEC: u8 = 1;
const GROUP5_OP_INC: u8 = 0;
const GROUP11_MOV: u8 = 0;

const MOD_RM_MEMORY_NO_DISP: u8 = 0b00 << 6;
const MOD_RM_MEMORY_DISP8: u8 = 0b01 << 6;
const MOD_RM_MEMORY_DISP32: u8 = 0b10 << 6;
const MOD_RM_REGISTER: u8 = 0b11 << 6;
const SIB_NO_INDEX_BASE_ESP: u8 = 0x24;

const CONDITION_OVERFLOW: u8 = 0x0; // X86Assembler::ConditionO
const CONDITION_BELOW: u8 = 0x2; // X86Assembler::ConditionB

/// x86-64 condition codes (`assembler/X86Assembler.h`, `X86Assembler::Condition`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Condition {
    Overflow = 0x0,
    Below = 0x2,
    AboveOrEqual = 0x3,
    Equal = 0x4,
    NotEqual = 0x5,
    BelowOrEqual = 0x6,
    Above = 0x7,
    Signed = 0x8,
    NotSigned = 0x9,
    Parity = 0xa,
    NotParity = 0xb,
    Less = 0xc,
    GreaterOrEqual = 0xd,
    LessOrEqual = 0xe,
    Greater = 0xf,
}

/// x86-64 general-purpose register identifier (`assembler/X86_64Registers.h`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Gpr {
    Rax = 0,
    Rcx = 1,
    Rdx = 2,
    Rbx = 3,
    Rsp = 4,
    Rbp = 5,
    Rsi = 6,
    Rdi = 7,
    R8 = 8,
    R9 = 9,
    R10 = 10,
    R11 = 11,
    R12 = 12,
    R13 = 13,
    R14 = 14,
    R15 = 15,
}

impl Gpr {
    /// All 16 architectural x86-64 general-purpose registers in hardware encoding order.
    pub const ALL: [Self; 16] = [
        Self::Rax,
        Self::Rcx,
        Self::Rdx,
        Self::Rbx,
        Self::Rsp,
        Self::Rbp,
        Self::Rsi,
        Self::Rdi,
        Self::R8,
        Self::R9,
        Self::R10,
        Self::R11,
        Self::R12,
        Self::R13,
        Self::R14,
        Self::R15,
    ];

    /// Hardware register encoding (`0..=15`).
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// Low 3 bits encoded into ModR/M `reg` or `r/m`.
    #[must_use]
    pub const fn low3(self) -> u8 {
        self.code() & 0b111
    }

    /// High bit (`r8..=r15`) encoded into `REX.R` or `REX.B`.
    #[must_use]
    pub const fn rex_bit(self) -> u8 {
        self.code() >> 3
    }

    /// Whether referencing this register in a 32-bit instruction requires a `REX` prefix.
    #[must_use]
    pub const fn requires_rex(self) -> bool {
        self.code() >= 8
    }

    /// Whether this register is callee-saved under the Linux x86-64 System V AMD64 ABI.
    #[must_use]
    pub const fn is_callee_saved_sysv(self) -> bool {
        matches!(
            self,
            Self::Rbx | Self::Rbp | Self::R12 | Self::R13 | Self::R14 | Self::R15
        )
    }

    /// Intel/AT&T 64-bit register name without prefix.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Rax => "rax",
            Self::Rcx => "rcx",
            Self::Rdx => "rdx",
            Self::Rbx => "rbx",
            Self::Rsp => "rsp",
            Self::Rbp => "rbp",
            Self::Rsi => "rsi",
            Self::Rdi => "rdi",
            Self::R8 => "r8",
            Self::R9 => "r9",
            Self::R10 => "r10",
            Self::R11 => "r11",
            Self::R12 => "r12",
            Self::R13 => "r13",
            Self::R14 => "r14",
            Self::R15 => "r15",
        }
    }
}

impl fmt::Display for Gpr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// x86-64 SSE2 scalar floating-point register (`assembler/X86_64Registers.h`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Xmm {
    Xmm0 = 0,
    Xmm1 = 1,
    Xmm2 = 2,
    Xmm3 = 3,
    Xmm4 = 4,
    Xmm5 = 5,
    Xmm6 = 6,
    Xmm7 = 7,
    Xmm8 = 8,
    Xmm9 = 9,
    Xmm10 = 10,
    Xmm11 = 11,
    Xmm12 = 12,
    Xmm13 = 13,
    Xmm14 = 14,
    Xmm15 = 15,
}

impl Xmm {
    /// Hardware XMM register encoding (`0..=15`).
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// Low 3 bits encoded into ModR/M `reg` or `r/m`.
    #[must_use]
    pub const fn low3(self) -> u8 {
        self.code() & 0b111
    }

    /// High bit (`xmm8..=xmm15`) encoded into `REX.R` or `REX.B`.
    #[must_use]
    pub const fn rex_bit(self) -> u8 {
        self.code() >> 3
    }

    /// Whether using this XMM register requires a REX prefix.
    #[must_use]
    pub const fn requires_rex(self) -> bool {
        self.code() >= 8
    }

    /// Canonical Intel-syntax register name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Xmm0 => "xmm0",
            Self::Xmm1 => "xmm1",
            Self::Xmm2 => "xmm2",
            Self::Xmm3 => "xmm3",
            Self::Xmm4 => "xmm4",
            Self::Xmm5 => "xmm5",
            Self::Xmm6 => "xmm6",
            Self::Xmm7 => "xmm7",
            Self::Xmm8 => "xmm8",
            Self::Xmm9 => "xmm9",
            Self::Xmm10 => "xmm10",
            Self::Xmm11 => "xmm11",
            Self::Xmm12 => "xmm12",
            Self::Xmm13 => "xmm13",
            Self::Xmm14 => "xmm14",
            Self::Xmm15 => "xmm15",
        }
    }
}

/// Register assignment contract for emitted Linux x86-64 Baseline arithmetic snippets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegisterContract {
    /// System V argument 0 (`globalObjectGPR`), preserved untouched for slow-path C calls.
    pub global_object: Gpr,
    /// Boxed `JSVALUE64` `lhs` input register (`argumentGPR1`).
    pub left: Gpr,
    /// Boxed `JSVALUE64` `rhs` input register (`argumentGPR2`).
    pub right: Gpr,
    /// Boxed `JSVALUE64` output register (`returnValueGPR`).
    pub result: Gpr,
    /// Caller-saved scratch register (`regT5`); never overlaps `left`, `right`, or `result`.
    pub scratch: Gpr,
    /// Callee-saved register pinned to `NUMBER_TAG` (`0xfffe_0000_0000_0000`).
    pub number_tag: Gpr,
}

impl RegisterContract {
    /// Pinned JSC Linux x86-64 System V contract (`jit/GPRInfo.h`, `jit/JITArithmetic.cpp:996-1003`).
    pub const SYSTEM_V_JSC: Self = Self {
        global_object: Gpr::Rdi,
        left: Gpr::Rsi,
        right: Gpr::Rdx,
        result: Gpr::Rax,
        scratch: Gpr::R10,
        number_tag: Gpr::R14,
    };

    /// Validate all non-aliasing and ABI safety invariants required by code emission.
    ///
    /// Note that `result` may alias `left` or `right` (supported by `JITAddGenerator`
    /// and `JITSubGenerator` via `scratch`), whereas `left` and `right` must be distinct,
    /// `scratch` must be disjoint from all other roles, `number_tag` must remain read-only,
    /// and `rsp` may never be used as an operand or output register.
    pub const fn validate(&self) -> Result<(), EncodeError> {
        if matches!(self.global_object, Gpr::Rsp)
            || matches!(self.left, Gpr::Rsp)
            || matches!(self.right, Gpr::Rsp)
            || matches!(self.result, Gpr::Rsp)
            || matches!(self.scratch, Gpr::Rsp)
            || matches!(self.number_tag, Gpr::Rsp)
        {
            return Err(EncodeError::InvalidContract(
                "stack pointer rsp cannot be used in arithmetic register contract",
            ));
        }
        if self.left as u8 == self.right as u8 {
            return Err(EncodeError::InvalidContract(
                "left and right operand registers must be distinct",
            ));
        }
        if self.scratch as u8 == self.left as u8
            || self.scratch as u8 == self.right as u8
            || self.scratch as u8 == self.result as u8
            || self.scratch as u8 == self.number_tag as u8
            || self.scratch as u8 == self.global_object as u8
        {
            return Err(EncodeError::InvalidContract(
                "scratch register must not alias left, right, result, number_tag, or global_object",
            ));
        }
        if self.number_tag as u8 == self.left as u8
            || self.number_tag as u8 == self.right as u8
            || self.number_tag as u8 == self.result as u8
            || self.number_tag as u8 == self.global_object as u8
        {
            return Err(EncodeError::InvalidContract(
                "number_tag register must not alias left, right, result, or global_object",
            ));
        }
        if self.global_object as u8 == self.left as u8
            || self.global_object as u8 == self.right as u8
            || self.global_object as u8 == self.result as u8
        {
            return Err(EncodeError::InvalidContract(
                "global_object register must not alias left, right, or result",
            ));
        }
        Ok(())
    }

    #[must_use]
    const fn operand_gpr(&self, side: OperandSide) -> Gpr {
        match side {
            OperandSide::Lhs => self.left,
            OperandSide::Rhs => self.right,
        }
    }
}

impl Default for RegisterContract {
    fn default() -> Self {
        Self::SYSTEM_V_JSC
    }
}

/// Branch instruction form emitted for a slow-path exit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BranchKind {
    /// `0F 82 <rel32>` (`jb rel32`): unsigned `< NumberTag` tag-check failure.
    JbRel32,
    /// `0F 80 <rel32>` (`jo rel32`): signed 32-bit arithmetic overflow.
    JoRel32,
    /// `E9 <rel32>` (`jmp rel32`): unconditional direct slow-path jump.
    JmpRel32,
    /// `0F 8x <rel32>` (`jCC rel32`): general conditional near branch.
    JccRel32(Condition),
}

impl BranchKind {
    /// Byte length of the encoded branch instruction.
    #[must_use]
    pub const fn instruction_len(self) -> usize {
        match self {
            Self::JbRel32 | Self::JoRel32 | Self::JccRel32(_) => 6,
            Self::JmpRel32 => 5,
        }
    }

    /// Offset of the 4-byte little-endian `rel32` field relative to the branch start.
    #[must_use]
    pub const fn disp32_relative_offset(self) -> usize {
        match self {
            Self::JbRel32 | Self::JoRel32 | Self::JccRel32(_) => 2,
            Self::JmpRel32 => 1,
        }
    }
}

/// Explicit logical slow-exit label attached to a branch fixup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlowExitLabel {
    /// Left operand failed `JSVALUE64` Int32 tag check (`lhs < NUMBER_TAG`).
    LhsNotInt32,
    /// Right operand failed `JSVALUE64` Int32 tag check (`rhs < NUMBER_TAG`).
    RhsNotInt32,
    /// Checked 32-bit add or sub overflowed signed `i32` range (`OF = 1`).
    Int32Overflow,
    /// Plan bypassed the Int32 fast path and jumps directly to the slow path.
    DirectSlowCall(DirectSlowReason),
}

/// Recorded `rel32` branch site targeting a slow-path exit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlowExitFixup {
    /// Zero-based index into [`EncodedFastPath::slow_exits`].
    pub index: usize,
    /// Explicit slow-exit label describing why control leaves the fast path.
    pub label: SlowExitLabel,
    /// Corresponding plan [`SlowCaseSite`] (`None` for [`SlowExitLabel::DirectSlowCall`]).
    pub slow_case: Option<SlowCaseSite>,
    /// Encoded x86-64 branch instruction form.
    pub branch: BranchKind,
    /// Byte offset of the first opcode byte of this branch in [`EncodedFastPath::bytes`].
    pub branch_offset: usize,
    /// Byte offset of the 4-byte little-endian `rel32` displacement in [`EncodedFastPath::bytes`].
    pub disp32_offset: usize,
    /// Byte offset immediately following this branch (`RIP` base for `rel32 = target - next_ip`).
    pub next_ip_offset: usize,
    /// Linked byte target offset, or `None` while still carrying the placeholder `0` displacement.
    pub target_offset: Option<usize>,
}

/// Errors returned while validating a [`BinaryArithPlan`] or [`RegisterContract`] for x86-64 emission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EncodeError {
    InvalidContract(&'static str),
    MalformedPlan(&'static str),
}

impl fmt::Display for EncodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::InvalidContract(reason) => {
                write!(f, "invalid x86-64 register contract: {reason}")
            }
            Self::MalformedPlan(reason) => {
                write!(f, "malformed baseline arithmetic plan for x86-64: {reason}")
            }
        }
    }
}

impl std::error::Error for EncodeError {}

/// Why a base-index address cannot be encoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddressError {
    /// x86 SIB scales are 1, 2, 4, and 8.
    Scale { scale: u8 },
    /// The SIB index field would mean "no index" for rsp.
    IndexRegister,
}

impl fmt::Display for AddressError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Scale { scale } => {
                write!(f, "SIB scale {scale} is not 1, 2, 4, or 8")
            }
            Self::IndexRegister => write!(f, "rsp cannot be a SIB index register"),
        }
    }
}

impl std::error::Error for AddressError {}

/// Errors returned while patching a `rel32` slow-exit displacement in an [`EncodedFastPath`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkError {
    InvalidFixupIndex {
        index: usize,
        len: usize,
    },
    CorruptFixupOffset {
        disp32_offset: usize,
        code_len: usize,
    },
    DisplacementOutOfRange {
        next_ip_offset: usize,
        target_offset: usize,
    },
    LabelNotFound(SlowExitLabel),
}

impl fmt::Display for LinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::InvalidFixupIndex { index, len } => {
                write!(
                    f,
                    "slow-exit fixup index {index} out of bounds for {len} fixups"
                )
            }
            Self::CorruptFixupOffset {
                disp32_offset,
                code_len,
            } => write!(
                f,
                "rel32 fixup at offset {disp32_offset} exceeds code buffer length {code_len}"
            ),
            Self::DisplacementOutOfRange {
                next_ip_offset,
                target_offset,
            } => write!(
                f,
                "branch displacement from {next_ip_offset:#x} to {target_offset:#x} exceeds signed 32-bit range"
            ),
            Self::LabelNotFound(label) => {
                write!(f, "no slow-exit fixup with label {label:?}")
            }
        }
    }
}

impl std::error::Error for LinkError {}

/// Encoded x86-64 machine code plus register contract and slow-exit fixups for one
/// [`BinaryArithPlan`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodedFastPath {
    pub op: BinaryArithOp,
    pub bytecode_index: BytecodeIndex,
    pub resume_offset: usize,
    pub contract: RegisterContract,
    pub fast_loads: FastOperandLoads,
    pub bytes: Vec<u8>,
    /// Fallthrough offset on fast-path completion (`Some(bytes.len())`), or `None` when
    /// control unconditionally branches via [`SlowExitLabel::DirectSlowCall`].
    pub fast_path_end: Option<usize>,
    pub slow_exits: Vec<SlowExitFixup>,
    pub slow_path: SlowPathPlan,
}

impl EncodedFastPath {
    /// Raw encoded x86-64 instruction bytes.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Recorded slow-exit branch fixups in emission order.
    #[must_use]
    pub fn slow_exits(&self) -> &[SlowExitFixup] {
        &self.slow_exits
    }

    /// Whether this encoding bypasses the Int32 fast path via an unconditional direct slow jump.
    #[must_use]
    pub const fn is_direct_slow(&self) -> bool {
        self.fast_path_end.is_none()
    }

    /// Whether every recorded slow-exit branch has been linked to a target offset.
    #[must_use]
    pub fn is_fully_linked(&self) -> bool {
        self.slow_exits
            .iter()
            .all(|fixup| fixup.target_offset.is_some())
    }

    /// Patch one `rel32` slow-exit branch to jump to `target_offset` (byte offset relative to
    /// byte `0` of `self.bytes`), returning the signed 32-bit displacement written.
    pub fn link_slow_exit(
        &mut self,
        fixup_index: usize,
        target_offset: usize,
    ) -> Result<i32, LinkError> {
        let len = self.slow_exits.len();
        let fixup = self
            .slow_exits
            .get_mut(fixup_index)
            .ok_or(LinkError::InvalidFixupIndex {
                index: fixup_index,
                len,
            })?;
        let rel32 = patch_rel32(
            &mut self.bytes,
            fixup.disp32_offset,
            fixup.next_ip_offset,
            target_offset,
        )?;
        fixup.target_offset = Some(target_offset);
        Ok(rel32)
    }

    /// Patch every slow-exit branch in this snippet to jump to a single unified slow-path
    /// entry at `target_offset` (mirroring `JIT::linkAllSlowCases`).
    pub fn link_all_slow_exits(&mut self, target_offset: usize) -> Result<(), LinkError> {
        for index in 0..self.slow_exits.len() {
            self.link_slow_exit(index, target_offset)?;
        }
        Ok(())
    }

    /// Patch every slow-exit branch matching `label` to jump to `target_offset`,
    /// returning the number of branches patched.
    pub fn link_slow_exit_label(
        &mut self,
        label: SlowExitLabel,
        target_offset: usize,
    ) -> Result<usize, LinkError> {
        let mut linked = 0usize;
        for index in 0..self.slow_exits.len() {
            if self.slow_exits[index].label == label {
                self.link_slow_exit(index, target_offset)?;
                linked += 1;
            }
        }
        if linked == 0 {
            return Err(LinkError::LabelNotFound(label));
        }
        Ok(linked)
    }
}

/// Branch site offsets returned by low-level [`X86_64Encoder`] branch emitters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BranchSite {
    pub branch: BranchKind,
    pub branch_offset: usize,
    pub disp32_offset: usize,
    pub next_ip_offset: usize,
}

/// Minimal safe x86-64 instruction encoder following pinned `assembler/X86Assembler.h`
/// and `assembler/MacroAssemblerX86_64.h`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct X86_64Encoder {
    bytes: Vec<u8>,
}

impl X86_64Encoder {
    #[must_use]
    pub const fn new() -> Self {
        Self { bytes: Vec::new() }
    }

    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            bytes: Vec::with_capacity(capacity),
        }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    #[must_use]
    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }

    /// Emit `cmpq src, dst` (`OP_CMP_EvGv = 0x39`), computing `dst - src` (`X86Assembler::cmpq_rr`).
    pub fn cmpq_rr(&mut self, src: Gpr, dst: Gpr) {
        self.one_byte_op64_rr(OP_CMP_EV_GV, src.code(), dst);
    }

    /// Emit `movl src, dst` (`OP_MOV_EvGv = 0x89`), zero-extending bits 32..63 (`X86Assembler::movl_rr`).
    pub fn movl_rr(&mut self, src: Gpr, dst: Gpr) {
        self.one_byte_op32_rr(OP_MOV_EV_GV, src.code(), dst);
    }

    /// Emit `movq src, dst` (`OP_MOV_EvGv = 0x89`, 64-bit) (`X86Assembler::movq_rr`).
    pub fn movq_rr(&mut self, src: Gpr, dst: Gpr) {
        self.one_byte_op64_rr(OP_MOV_EV_GV, src.code(), dst);
    }

    /// Emit `addl src, dst` (`OP_ADD_EvGv = 0x01`), zero-extending bits 32..63 (`X86Assembler::addl_rr`).
    pub fn addl_rr(&mut self, src: Gpr, dst: Gpr) {
        self.one_byte_op32_rr(OP_ADD_EV_GV, src.code(), dst);
    }

    /// Emit `addq src, dst` (`OP_ADD_EvGv = 0x01`, 64-bit, `X86Assembler::addq_rr`).
    pub fn addq_rr(&mut self, src: Gpr, dst: Gpr) {
        self.one_byte_op64_rr(OP_ADD_EV_GV, src.code(), dst);
    }

    /// Emit `subq src, dst` (`OP_SUB_EvGv = 0x29`, 64-bit, `X86Assembler::subq_rr`).
    pub fn subq_rr(&mut self, src: Gpr, dst: Gpr) {
        self.one_byte_op64_rr(OP_SUB_EV_GV, src.code(), dst);
    }

    /// Emit `xorq src, dst` (`OP_XOR_EvGv = 0x31`, 64-bit, `X86Assembler::xorq_rr`).
    pub fn xorq_rr(&mut self, src: Gpr, dst: Gpr) {
        self.one_byte_op64_rr(OP_XOR_EV_GV, src.code(), dst);
    }

    /// Emit `addl imm32, dst` (`X86Assembler::addl_ir`).
    ///
    /// Uses sign-extended `imm8` (`0x83 /0 ib`) when `imm` fits in `i8`, the short `eax`
    /// form (`0x05 id`) when `dst == Rax`, and `0x81 /0 id` otherwise.
    pub fn addl_ir(&mut self, imm: i32, dst: Gpr) {
        if let Ok(imm8) = i8::try_from(imm) {
            self.one_byte_op32_rr(OP_GROUP1_EV_IB, GROUP1_OP_ADD, dst);
            self.bytes.push(imm8 as u8);
        } else {
            if dst == Gpr::Rax {
                self.bytes.push(OP_ADD_EAX_IV);
            } else {
                self.one_byte_op32_rr(OP_GROUP1_EV_IZ, GROUP1_OP_ADD, dst);
            }
            self.bytes.extend_from_slice(&imm.to_le_bytes());
        }
    }

    /// Emit `subl src, dst` (`OP_SUB_EvGv = 0x29`), computing `dst = dst - src` and
    /// zero-extending bits 32..63 (`X86Assembler::subl_rr`).
    pub fn subl_rr(&mut self, src: Gpr, dst: Gpr) {
        self.one_byte_op32_rr(OP_SUB_EV_GV, src.code(), dst);
    }

    /// Emit `orq src, dst` (`OP_OR_EvGv = 0x09`, 64-bit) (`X86Assembler::orq_rr`).
    pub fn orq_rr(&mut self, src: Gpr, dst: Gpr) {
        self.one_byte_op64_rr(OP_OR_EV_GV, src.code(), dst);
    }

    /// Emit `pushq reg` (`OP_PUSH_EAX + low3`, `X86Assembler::push_r`).
    pub fn push_r(&mut self, reg: Gpr) {
        if reg.requires_rex() {
            self.emit_rex(false, 0, reg);
        }
        self.bytes.push(OP_PUSH_EAX + reg.low3());
    }

    /// Emit `popq reg` (`OP_POP_EAX + low3`, `X86Assembler::pop_r`).
    pub fn pop_r(&mut self, reg: Gpr) {
        if reg.requires_rex() {
            self.emit_rex(false, 0, reg);
        }
        self.bytes.push(OP_POP_EAX + reg.low3());
    }

    /// Emit `ret` (`OP_RET = 0xC3`, `X86Assembler::ret`).
    pub fn ret(&mut self) {
        self.bytes.push(OP_RET);
    }

    /// Emit `movq [base + disp], dst` (`OP_MOV_GvEv = 0x8B`, `X86Assembler::movq_mr`).
    pub fn movq_mr(&mut self, disp: i32, base: Gpr, dst: Gpr) {
        self.one_byte_op64_mr(OP_MOV_GV_EV, dst.code(), base, disp);
    }

    /// Emit `movq src, [base + disp]` (`OP_MOV_EvGv = 0x89`, `X86Assembler::movq_rm`).
    pub fn movq_rm(&mut self, src: Gpr, disp: i32, base: Gpr) {
        self.one_byte_op64_mr(OP_MOV_EV_GV, src.code(), base, disp);
    }

    /// Emit `call dst` (`OP_GROUP5_Ev /2`, `X86Assembler::call_r`). REX.W is
    /// not set; only r8..r15 need a REX prefix.
    pub fn call_r(&mut self, dst: Gpr) {
        if dst.code() >= 8 {
            self.emit_rex(false, 0, dst);
        }
        self.bytes.push(OP_GROUP5_EV);
        self.bytes
            .push(MOD_RM_REGISTER | (GROUP5_OP_CALLN << 3) | dst.low3());
    }

    /// Emit `call [base + disp]` (`OP_GROUP5_Ev /2`, `X86Assembler::call_m`).
    pub fn call_m(&mut self, disp: i32, base: Gpr) {
        if base.code() >= 8 {
            self.emit_rex(false, 0, base);
        }
        self.bytes.push(OP_GROUP5_EV);
        self.memory_mod_rm(GROUP5_OP_CALLN, base, disp);
    }

    /// Emit `call [base + index * scale + disp]` (`OP_GROUP5_Ev /2`). `scale`
    /// is the multiplier 1, 2, 4, or 8. The index cannot be rsp, where the SIB
    /// index field would mean "no index".
    pub fn call_m_index(
        &mut self,
        disp: i32,
        base: Gpr,
        index: Gpr,
        scale: u8,
    ) -> Result<(), AddressError> {
        let scale = match scale {
            1 => 0,
            2 => 1,
            4 => 2,
            8 => 3,
            _ => return Err(AddressError::Scale { scale }),
        };
        if index == Gpr::Rsp {
            return Err(AddressError::IndexRegister);
        }
        if base.code() >= 8 || index.code() >= 8 {
            let rex = PRE_REX | ((index.rex_bit()) << 1) | base.rex_bit();
            self.bytes.push(rex);
        }
        self.bytes.push(OP_GROUP5_EV);
        self.memory_mod_rm_index(GROUP5_OP_CALLN, base, disp);
        self.bytes
            .push((scale << 6) | (index.low3() << 3) | base.low3());
        self.memory_disp(disp, base);
        Ok(())
    }

    pub fn movl_mr(&mut self, disp: i32, base: Gpr, dst: Gpr) {
        self.one_byte_op32_mr(OP_MOV_GV_EV, dst.code(), base, disp);
    }

    /// Emit `movl src, [base + disp]` (`OP_MOV_EvGv = 0x89`,
    /// `X86Assembler::movl_rm`).
    pub fn movl_rm(&mut self, src: Gpr, disp: i32, base: Gpr) {
        self.one_byte_op32_mr(OP_MOV_EV_GV, src.code(), base, disp);
    }

    /// Emit `movb src_low8, [base + disp]` (`OP_MOV_EvGv = 0x88`). A REX
    /// prefix is required for r8..r15 and for the low-byte spl/bpl/sil/dil
    /// encodings of rsp/rbp/rsi/rdi.
    pub fn movb_rm(&mut self, src: Gpr, disp: i32, base: Gpr) {
        if src.code() >= 4 || base.code() >= 8 {
            let rex = PRE_REX | ((src.code() >> 3) << 2) | base.rex_bit();
            self.bytes.push(rex);
        }
        self.bytes.push(OP_MOV_EV_GV8);
        self.memory_mod_rm(src.code(), base, disp);
    }

    /// Emit `movw src_low16, [base + disp]` (`66 89 /r`).
    pub fn movw_rm(&mut self, src: Gpr, disp: i32, base: Gpr) {
        self.bytes.push(PRE_SSE_66);
        if src.code() >= 8 || base.code() >= 8 {
            let rex = PRE_REX | ((src.code() >> 3) << 2) | base.rex_bit();
            self.bytes.push(rex);
        }
        self.bytes.push(OP_MOV_EV_GV);
        self.memory_mod_rm(src.code(), base, disp);
    }

    /// Emit `movsbl [base + disp], dst32` (`0F BE /r`).
    pub fn movsbl_mr(&mut self, disp: i32, base: Gpr, dst: Gpr) {
        self.two_byte_mr(false, OP2_MOVSX_GV_EB, dst.code(), base, disp);
    }

    /// Emit `movswl [base + disp], dst32` (`0F BF /r`).
    pub fn movswl_mr(&mut self, disp: i32, base: Gpr, dst: Gpr) {
        self.two_byte_mr(false, OP2_MOVSX_GV_EW, dst.code(), base, disp);
    }

    /// Emit `movsbq [base + disp], dst64` (`REX.W 0F BE /r`).
    pub fn movsbq_mr(&mut self, disp: i32, base: Gpr, dst: Gpr) {
        self.two_byte_mr(true, OP2_MOVSX_GV_EB, dst.code(), base, disp);
    }

    /// Emit `movswq [base + disp], dst64` (`REX.W 0F BF /r`).
    pub fn movswq_mr(&mut self, disp: i32, base: Gpr, dst: Gpr) {
        self.two_byte_mr(true, OP2_MOVSX_GV_EW, dst.code(), base, disp);
    }

    /// Emit `movzbq [base + disp], dst64` (`REX.W 0F B6 /r`).
    pub fn movzbq_mr(&mut self, disp: i32, base: Gpr, dst: Gpr) {
        self.two_byte_mr(true, OP2_MOVZX_GV_EB, dst.code(), base, disp);
    }

    /// Emit `movzwq [base + disp], dst64` (`REX.W 0F B7 /r`).
    pub fn movzwq_mr(&mut self, disp: i32, base: Gpr, dst: Gpr) {
        self.two_byte_mr(true, OP2_MOVZX_GV_EW, dst.code(), base, disp);
    }

    /// Emit `movslq [base + disp], dst64` (`REX.W 63 /r`).
    pub fn movslq_mr(&mut self, disp: i32, base: Gpr, dst: Gpr) {
        self.one_byte_op64_mr(OP_MOVSXD_GV_EV, dst.code(), base, disp);
    }

    /// Emit `movzbl [base + disp], dst32` (`0F B6 /r`, zero-extends a byte).
    pub fn movzbl_mr(&mut self, disp: i32, base: Gpr, dst: Gpr) {
        if dst.code() >= 8 || base.code() >= 8 {
            let rex = PRE_REX | ((dst.code() >> 3) << 2) | base.rex_bit();
            self.bytes.push(rex);
        }
        self.bytes.push(OP_2BYTE_ESCAPE);
        self.bytes.push(OP2_MOVZX_GV_EB);
        self.memory_mod_rm(dst.code(), base, disp);
    }

    /// Emit `movzwl [base + disp], dst32` (`0F B7 /r`, zero-extends a word).
    pub fn movzwl_mr(&mut self, disp: i32, base: Gpr, dst: Gpr) {
        if dst.code() >= 8 || base.code() >= 8 {
            let rex = PRE_REX | ((dst.code() >> 3) << 2) | base.rex_bit();
            self.bytes.push(rex);
        }
        self.bytes.push(OP_2BYTE_ESCAPE);
        self.bytes.push(OP2_MOVZX_GV_EW);
        self.memory_mod_rm(dst.code(), base, disp);
    }

    /// Emit a 64-bit load from `[base + index * scale + disp]`.
    pub fn movq_mr_index(
        &mut self,
        disp: i32,
        base: Gpr,
        index: Gpr,
        scale: u8,
        dst: Gpr,
    ) -> Result<(), AddressError> {
        self.mem_index(
            None,
            true,
            OP_MOV_GV_EV,
            dst.code(),
            base,
            index,
            scale,
            disp,
        )
    }

    /// Emit a 64-bit store to `[base + index * scale + disp]`.
    pub fn movq_rm_index(
        &mut self,
        src: Gpr,
        disp: i32,
        base: Gpr,
        index: Gpr,
        scale: u8,
    ) -> Result<(), AddressError> {
        self.mem_index(
            None,
            true,
            OP_MOV_EV_GV,
            src.code(),
            base,
            index,
            scale,
            disp,
        )
    }

    /// Emit a 32-bit load from `[base + index * scale + disp]`.
    pub fn movl_mr_index(
        &mut self,
        disp: i32,
        base: Gpr,
        index: Gpr,
        scale: u8,
        dst: Gpr,
    ) -> Result<(), AddressError> {
        self.mem_index(
            None,
            false,
            OP_MOV_GV_EV,
            dst.code(),
            base,
            index,
            scale,
            disp,
        )
    }

    /// Emit a 32-bit store to `[base + index * scale + disp]`.
    pub fn movl_rm_index(
        &mut self,
        src: Gpr,
        disp: i32,
        base: Gpr,
        index: Gpr,
        scale: u8,
    ) -> Result<(), AddressError> {
        self.mem_index(
            None,
            false,
            OP_MOV_EV_GV,
            src.code(),
            base,
            index,
            scale,
            disp,
        )
    }

    /// Emit `movzbl [base + index * scale + disp], dst32`.
    pub fn movzbl_mr_index(
        &mut self,
        disp: i32,
        base: Gpr,
        index: Gpr,
        scale: u8,
        dst: Gpr,
    ) -> Result<(), AddressError> {
        self.mem_index(
            Some(OP_2BYTE_ESCAPE),
            false,
            OP2_MOVZX_GV_EB,
            dst.code(),
            base,
            index,
            scale,
            disp,
        )
    }

    /// Emit `movzwl [base + index * scale + disp], dst32`.
    pub fn movzwl_mr_index(
        &mut self,
        disp: i32,
        base: Gpr,
        index: Gpr,
        scale: u8,
        dst: Gpr,
    ) -> Result<(), AddressError> {
        self.mem_index(
            Some(OP_2BYTE_ESCAPE),
            false,
            OP2_MOVZX_GV_EW,
            dst.code(),
            base,
            index,
            scale,
            disp,
        )
    }

    /// Emit `movq imm32, [base + disp]` (sign-extended `i32` store, `X86Assembler::movq_i32m`).
    pub fn movq_i32m(&mut self, imm: i32, disp: i32, base: Gpr) {
        self.one_byte_op64_mr(OP_GROUP11_EV_IZ, GROUP11_MOV, base, disp);
        self.bytes.extend_from_slice(&imm.to_le_bytes());
    }

    /// Emit `movl imm32, dst` (zero-extends bits 32..63, `X86Assembler::movl_i32r`).
    pub fn movl_i32r(&mut self, imm: i32, dst: Gpr) {
        if dst.requires_rex() {
            self.emit_rex(false, 0, dst);
        }
        self.bytes.push(OP_MOV_EAX_IV + dst.low3());
        self.bytes.extend_from_slice(&imm.to_le_bytes());
    }

    /// Emit `movabs imm64, dst` (`X86Assembler::movq_i64r`).
    pub fn movq_i64r(&mut self, imm: u64, dst: Gpr) {
        self.emit_rex(true, 0, dst);
        self.bytes.push(OP_MOV_EAX_IV + dst.low3());
        self.bytes.extend_from_slice(&imm.to_le_bytes());
    }

    /// Emit `xorl src, dst` (`OP_XOR_EvGv = 0x31`, `X86Assembler::xorl_rr`).
    pub fn xorl_rr(&mut self, src: Gpr, dst: Gpr) {
        self.one_byte_op32_rr(OP_XOR_EV_GV, src.code(), dst);
    }

    /// Emit `andl src, dst` (`OP_AND_EvGv = 0x21`, zero-extends bits 32..63, `X86Assembler::andl_rr`).
    pub fn andl_rr(&mut self, src: Gpr, dst: Gpr) {
        self.one_byte_op32_rr(OP_AND_EV_GV, src.code(), dst);
    }

    /// Emit `andl imm32, dst` (zero-extends bits 32..63, `X86Assembler::andl_ir`).
    pub fn andl_ir(&mut self, imm: i32, dst: Gpr) {
        if let Ok(imm8) = i8::try_from(imm) {
            self.one_byte_op32_rr(OP_GROUP1_EV_IB, GROUP1_OP_AND, dst);
            self.bytes.push(imm8 as u8);
        } else {
            if dst == Gpr::Rax {
                self.bytes.push(OP_AND_EAX_IV);
            } else {
                self.one_byte_op32_rr(OP_GROUP1_EV_IZ, GROUP1_OP_AND, dst);
            }
            self.bytes.extend_from_slice(&imm.to_le_bytes());
        }
    }

    /// Emit `andq imm32, dst` (sign-extended 32-bit immediate AND on 64-bit `dst`, `X86Assembler::andq_ir`).
    pub fn andq_ir(&mut self, imm: i32, dst: Gpr) {
        if let Ok(imm8) = i8::try_from(imm) {
            self.one_byte_op64_rr(OP_GROUP1_EV_IB, GROUP1_OP_AND, dst);
            self.bytes.push(imm8 as u8);
        } else {
            if dst == Gpr::Rax {
                self.emit_rex(true, 0, Gpr::Rax);
                self.bytes.push(OP_AND_EAX_IV);
            } else {
                self.one_byte_op64_rr(OP_GROUP1_EV_IZ, GROUP1_OP_AND, dst);
            }
            self.bytes.extend_from_slice(&imm.to_le_bytes());
        }
    }

    /// Emit `andq src, dst` (`OP_AND_EvGv = 0x21`, 64-bit, `X86Assembler::andq_rr`).
    pub fn andq_rr(&mut self, src: Gpr, dst: Gpr) {
        self.one_byte_op64_rr(OP_AND_EV_GV, src.code(), dst);
    }

    /// Emit `orl src, dst` (`OP_OR_EvGv = 0x09`, zero-extends bits 32..63, `X86Assembler::orl_rr`).
    pub fn orl_rr(&mut self, src: Gpr, dst: Gpr) {
        self.one_byte_op32_rr(OP_OR_EV_GV, src.code(), dst);
    }

    /// Emit `orl imm32, dst` (zero-extends bits 32..63, `X86Assembler::orl_ir`).
    pub fn orl_ir(&mut self, imm: i32, dst: Gpr) {
        if let Ok(imm8) = i8::try_from(imm) {
            self.one_byte_op32_rr(OP_GROUP1_EV_IB, GROUP1_OP_OR, dst);
            self.bytes.push(imm8 as u8);
        } else {
            if dst == Gpr::Rax {
                self.bytes.push(OP_OR_EAX_IV);
            } else {
                self.one_byte_op32_rr(OP_GROUP1_EV_IZ, GROUP1_OP_OR, dst);
            }
            self.bytes.extend_from_slice(&imm.to_le_bytes());
        }
    }

    /// Emit `orq imm32, dst` (sign-extended 32-bit immediate OR on 64-bit `dst`,
    /// `X86Assembler::orq_ir`).
    pub fn orq_ir(&mut self, imm: i32, dst: Gpr) {
        if let Ok(imm8) = i8::try_from(imm) {
            self.one_byte_op64_rr(OP_GROUP1_EV_IB, GROUP1_OP_OR, dst);
            self.bytes.push(imm8 as u8);
        } else {
            if dst == Gpr::Rax {
                self.emit_rex(true, 0, Gpr::Rax);
                self.bytes.push(OP_OR_EAX_IV);
            } else {
                self.one_byte_op64_rr(OP_GROUP1_EV_IZ, GROUP1_OP_OR, dst);
            }
            self.bytes.extend_from_slice(&imm.to_le_bytes());
        }
    }

    /// Emit `xorl imm32, dst` (zero-extends bits 32..63, `X86Assembler::xorl_ir`).
    pub fn xorl_ir(&mut self, imm: i32, dst: Gpr) {
        if let Ok(imm8) = i8::try_from(imm) {
            self.one_byte_op32_rr(OP_GROUP1_EV_IB, GROUP1_OP_XOR, dst);
            self.bytes.push(imm8 as u8);
        } else {
            if dst == Gpr::Rax {
                self.bytes.push(OP_XOR_EAX_IV);
            } else {
                self.one_byte_op32_rr(OP_GROUP1_EV_IZ, GROUP1_OP_XOR, dst);
            }
            self.bytes.extend_from_slice(&imm.to_le_bytes());
        }
    }

    /// Emit `xorq imm32, dst` (sign-extended 32-bit immediate XOR on 64-bit `dst`,
    /// `X86Assembler::xorq_ir`).
    pub fn xorq_ir(&mut self, imm: i32, dst: Gpr) {
        if let Ok(imm8) = i8::try_from(imm) {
            self.one_byte_op64_rr(OP_GROUP1_EV_IB, GROUP1_OP_XOR, dst);
            self.bytes.push(imm8 as u8);
        } else {
            if dst == Gpr::Rax {
                self.emit_rex(true, 0, Gpr::Rax);
                self.bytes.push(OP_XOR_EAX_IV);
            } else {
                self.one_byte_op64_rr(OP_GROUP1_EV_IZ, GROUP1_OP_XOR, dst);
            }
            self.bytes.extend_from_slice(&imm.to_le_bytes());
        }
    }

    /// Emit `notl dst` (`OP_GROUP3_Ev /2`, zero-extends bits 32..63, `X86Assembler::notl_r`).
    pub fn notl_r(&mut self, dst: Gpr) {
        self.one_byte_op32_rr(OP_GROUP3_EV, GROUP3_OP_NOT, dst);
    }

    /// Emit `negl dst` (`OP_GROUP3_Ev /3`, zero-extends bits 32..63, sets OF on `i32::MIN`, `X86Assembler::negl_r`).
    pub fn negl_r(&mut self, dst: Gpr) {
        self.one_byte_op32_rr(OP_GROUP3_EV, GROUP3_OP_NEG, dst);
    }

    /// Emit `notq dst` (`OP_GROUP3_Ev /2`, 64-bit, `X86Assembler::notq_r`).
    pub fn notq_r(&mut self, dst: Gpr) {
        self.one_byte_op64_rr(OP_GROUP3_EV, GROUP3_OP_NOT, dst);
    }

    /// Emit `negq dst` (`OP_GROUP3_Ev /3`, 64-bit, `X86Assembler::negq_r`).
    pub fn negq_r(&mut self, dst: Gpr) {
        self.one_byte_op64_rr(OP_GROUP3_EV, GROUP3_OP_NEG, dst);
    }

    /// Emit `imull src, dst` (`0F AF /r`, `dst = dst * src`, zero-extends bits 32..63, sets OF on
    /// signed 32-bit overflow, `X86Assembler::imull_rr`).
    pub fn imull_rr(&mut self, src: Gpr, dst: Gpr) {
        let needs_rex = dst.requires_rex() || src.requires_rex();
        if needs_rex {
            self.emit_rex(false, dst.code(), src);
        }
        self.bytes.push(OP_2BYTE_ESCAPE);
        self.bytes.push(OP2_IMUL_GV_EV);
        self.bytes
            .push(MOD_RM_REGISTER | (dst.low3() << 3) | src.low3());
    }

    /// Emit `movsxd dst64, src32` (`REX.W 63 /r`, sign-extend 32-bit `src` into 64-bit `dst`).
    pub fn movslq_rr(&mut self, src: Gpr, dst: Gpr) {
        self.emit_rex(true, dst.code(), src);
        self.bytes.push(OP_MOVSXD);
        self.bytes
            .push(MOD_RM_REGISTER | (dst.low3() << 3) | src.low3());
    }

    /// Emit `imull imm32, src, dst` (`dst = src * imm`, zero-extends bits 32..63, sets OF on
    /// signed 32-bit overflow, `X86Assembler::imull_i32r`). Uses `0x6B` for `imm8` and `0x69` otherwise.
    pub fn imull_i32r(&mut self, src: Gpr, imm: i32, dst: Gpr) {
        if let Ok(imm8) = i8::try_from(imm) {
            self.one_byte_op32_rr(OP_IMUL_GV_EV_IB, dst.code(), src);
            self.bytes.push(imm8 as u8);
        } else {
            self.one_byte_op32_rr(OP_IMUL_GV_EV_IZ, dst.code(), src);
            self.bytes.extend_from_slice(&imm.to_le_bytes());
        }
    }

    /// Emit `imulq src, dst` (`REX.W 0F AF /r`, `dst = dst * src`, sets OF on signed
    /// 64-bit overflow, `X86Assembler::imulq_rr`).
    pub fn imulq_rr(&mut self, src: Gpr, dst: Gpr) {
        self.emit_rex(true, dst.code(), src);
        self.bytes.push(OP_2BYTE_ESCAPE);
        self.bytes.push(OP2_IMUL_GV_EV);
        self.bytes
            .push(MOD_RM_REGISTER | (dst.low3() << 3) | src.low3());
    }

    /// Emit `imulq imm32, src, dst` (`REX.W 69/6B /r`), `X86Assembler::imulq_i32r`.
    pub fn imulq_i32r(&mut self, src: Gpr, imm: i32, dst: Gpr) {
        if let Ok(imm8) = i8::try_from(imm) {
            self.one_byte_op64_rr(OP_IMUL_GV_EV_IB, dst.code(), src);
            self.bytes.push(imm8 as u8);
        } else {
            self.one_byte_op64_rr(OP_IMUL_GV_EV_IZ, dst.code(), src);
            self.bytes.extend_from_slice(&imm.to_le_bytes());
        }
    }

    /// Emit `cdq` (`0x99`, sign-extends `eax` into `edx:eax`, `X86Assembler::cdq`).
    pub fn cdq(&mut self) {
        self.bytes.push(OP_CDQ);
    }

    /// Emit `idivl divisor` (`OP_GROUP3_Ev /7`, signed divide `edx:eax / divisor` -> quotient in
    /// `eax`, remainder in `edx`, `X86Assembler::idivl_r`).
    pub fn idivl_r(&mut self, divisor: Gpr) {
        self.one_byte_op32_rr(OP_GROUP3_EV, GROUP3_OP_IDIV, divisor);
    }

    /// Emit `cqo` (`REX.W 99`, sign-extends `rax` into `rdx:rax`,
    /// `X86Assembler::cqo`).
    pub fn cqo(&mut self) {
        self.emit_rex(true, 0, Gpr::Rax);
        self.bytes.push(OP_CDQ);
    }

    /// Emit `divl divisor` (`OP_GROUP3_Ev /6`, unsigned `edx:eax / divisor`).
    pub fn divl_r(&mut self, divisor: Gpr) {
        self.one_byte_op32_rr(OP_GROUP3_EV, GROUP3_OP_DIV, divisor);
    }

    /// Emit `divq divisor` (`REX.W F7 /6`, unsigned `rdx:rax / divisor`).
    pub fn divq_r(&mut self, divisor: Gpr) {
        self.one_byte_op64_rr(OP_GROUP3_EV, GROUP3_OP_DIV, divisor);
    }

    /// Emit `idivq divisor` (`REX.W F7 /7`, signed `rdx:rax / divisor`).
    pub fn idivq_r(&mut self, divisor: Gpr) {
        self.one_byte_op64_rr(OP_GROUP3_EV, GROUP3_OP_IDIV, divisor);
    }

    /// Emit `shll imm8, dst` with count masked to `0..32` (`X86Assembler::shll_i8r`).
    pub fn shll_i8r(&mut self, imm: u8, dst: Gpr) {
        self.shift32_i8r(GROUP2_OP_SHL, imm, dst);
    }

    /// Emit `shll cl, dst` (`OP_GROUP2_EvCL /4`, `X86Assembler::shll_CLr`).
    pub fn shll_cl_r(&mut self, dst: Gpr) {
        self.one_byte_op32_rr(OP_GROUP2_EV_CL, GROUP2_OP_SHL, dst);
    }

    /// Emit `bsrl dst, src` (`[REX] 0F BD /r`), placing the index of the highest set bit of `src` in `dst`.
    pub fn bsrl_rr(&mut self, src: Gpr, dst: Gpr) {
        if dst.requires_rex() || src.requires_rex() {
            self.emit_rex(false, dst.code(), src);
        }
        self.bytes.push(OP_2BYTE_ESCAPE);
        self.bytes.push(OP2_BSR_GV_EV);
        self.bytes
            .push(MOD_RM_REGISTER | (dst.low3() << 3) | src.low3());
    }

    /// Emit `cmovcc dst, src` (`[REX] 0F 40+cc /r`, 32-bit conditional move into `dst`).
    pub fn cmovcc32_rr(&mut self, cond: Condition, src: Gpr, dst: Gpr) {
        if dst.requires_rex() || src.requires_rex() {
            self.emit_rex(false, dst.code(), src);
        }
        self.bytes.push(OP_2BYTE_ESCAPE);
        self.bytes.push(OP2_CMOVCC | (cond as u8));
        self.bytes
            .push(MOD_RM_REGISTER | (dst.low3() << 3) | src.low3());
    }

    /// Emit `sarl imm8, dst` with count masked to `0..32` (`X86Assembler::sarl_i8r`).
    pub fn sarl_i8r(&mut self, imm: u8, dst: Gpr) {
        self.shift32_i8r(GROUP2_OP_SAR, imm, dst);
    }

    /// Emit `sarl cl, dst` (`OP_GROUP2_EvCL /7`, `X86Assembler::sarl_CLr`).
    pub fn sarl_cl_r(&mut self, dst: Gpr) {
        self.one_byte_op32_rr(OP_GROUP2_EV_CL, GROUP2_OP_SAR, dst);
    }

    /// Emit `shrl imm8, dst` with count masked to `0..32` (`X86Assembler::shrl_i8r`).
    pub fn shrl_i8r(&mut self, imm: u8, dst: Gpr) {
        self.shift32_i8r(GROUP2_OP_SHR, imm, dst);
    }

    /// Emit `shrl cl, dst` (`OP_GROUP2_EvCL /5`, `X86Assembler::shrl_CLr`).
    pub fn shrl_cl_r(&mut self, dst: Gpr) {
        self.one_byte_op32_rr(OP_GROUP2_EV_CL, GROUP2_OP_SHR, dst);
    }

    /// Emit `shlq imm8, dst` with the count masked to `0..64`.
    pub fn shlq_i8r(&mut self, imm: u8, dst: Gpr) {
        self.shift64_i8r(GROUP2_OP_SHL, imm, dst);
    }

    /// Emit `shlq cl, dst` (`REX.W D3 /4`).
    pub fn shlq_cl_r(&mut self, dst: Gpr) {
        self.one_byte_op64_rr(OP_GROUP2_EV_CL, GROUP2_OP_SHL, dst);
    }

    /// Emit `sarq imm8, dst` with the count masked to `0..64`.
    pub fn sarq_i8r(&mut self, imm: u8, dst: Gpr) {
        self.shift64_i8r(GROUP2_OP_SAR, imm, dst);
    }

    /// Emit `sarq cl, dst` (`REX.W D3 /7`).
    pub fn sarq_cl_r(&mut self, dst: Gpr) {
        self.one_byte_op64_rr(OP_GROUP2_EV_CL, GROUP2_OP_SAR, dst);
    }

    /// Emit `shrq imm8, dst` with the count masked to `0..64`.
    pub fn shrq_i8r(&mut self, imm: u8, dst: Gpr) {
        self.shift64_i8r(GROUP2_OP_SHR, imm, dst);
    }

    /// Emit `shrq cl, dst` (`REX.W D3 /5`).
    pub fn shrq_cl_r(&mut self, dst: Gpr) {
        self.one_byte_op64_rr(OP_GROUP2_EV_CL, GROUP2_OP_SHR, dst);
    }

    fn shift64_i8r(&mut self, group_op: u8, imm: u8, dst: Gpr) {
        let count = imm & 63;
        if count == 1 {
            self.one_byte_op64_rr(OP_GROUP2_EV_1, group_op, dst);
        } else {
            self.one_byte_op64_rr(OP_GROUP2_EV_IB, group_op, dst);
            self.bytes.push(count);
        }
    }

    fn shift32_i8r(&mut self, group_op: u8, imm: u8, dst: Gpr) {
        let count = imm & 31;
        if count == 1 {
            self.one_byte_op32_rr(OP_GROUP2_EV_1, group_op, dst);
        } else {
            self.one_byte_op32_rr(OP_GROUP2_EV_IB, group_op, dst);
            self.bytes.push(count);
        }
    }

    /// Emit `subl imm32, dst` (`X86Assembler::subl_ir`).
    pub fn subl_ir(&mut self, imm: i32, dst: Gpr) {
        if let Ok(imm8) = i8::try_from(imm) {
            self.one_byte_op32_rr(OP_GROUP1_EV_IB, GROUP1_OP_SUB, dst);
            self.bytes.push(imm8 as u8);
        } else {
            if dst == Gpr::Rax {
                self.bytes.push(OP_SUB_EAX_IV);
            } else {
                self.one_byte_op32_rr(OP_GROUP1_EV_IZ, GROUP1_OP_SUB, dst);
            }
            self.bytes.extend_from_slice(&imm.to_le_bytes());
        }
    }

    /// Emit `addq imm32, dst` (`X86Assembler::addq_ir`).
    pub fn addq_ir(&mut self, imm: i32, dst: Gpr) {
        if let Ok(imm8) = i8::try_from(imm) {
            self.one_byte_op64_rr(OP_GROUP1_EV_IB, GROUP1_OP_ADD, dst);
            self.bytes.push(imm8 as u8);
        } else {
            if dst == Gpr::Rax {
                self.emit_rex(true, 0, Gpr::Rax);
                self.bytes.push(OP_ADD_EAX_IV);
            } else {
                self.one_byte_op64_rr(OP_GROUP1_EV_IZ, GROUP1_OP_ADD, dst);
            }
            self.bytes.extend_from_slice(&imm.to_le_bytes());
        }
    }

    /// Emit `subq imm32, dst` (`X86Assembler::subq_ir`).
    pub fn subq_ir(&mut self, imm: i32, dst: Gpr) {
        if let Ok(imm8) = i8::try_from(imm) {
            self.one_byte_op64_rr(OP_GROUP1_EV_IB, GROUP1_OP_SUB, dst);
            self.bytes.push(imm8 as u8);
        } else {
            if dst == Gpr::Rax {
                self.emit_rex(true, 0, Gpr::Rax);
                self.bytes.push(OP_SUB_EAX_IV);
            } else {
                self.one_byte_op64_rr(OP_GROUP1_EV_IZ, GROUP1_OP_SUB, dst);
            }
            self.bytes.extend_from_slice(&imm.to_le_bytes());
        }
    }

    /// Emit `decq dst` (`OP_GROUP5_Ev /1`, `X86Assembler::decq_r`).
    pub fn decq_r(&mut self, dst: Gpr) {
        self.one_byte_op64_rr(OP_GROUP5_EV, GROUP5_OP_DEC, dst);
    }

    /// Emit `incq [base + disp]` (`OP_GROUP5_Ev /0`, `X86Assembler::incq_m`).
    pub fn incq_m(&mut self, disp: i32, base: Gpr) {
        self.one_byte_op64_mr(OP_GROUP5_EV, GROUP5_OP_INC, base, disp);
    }

    /// Emit `cmpl src, dst` (`OP_CMP_EvGv = 0x39`, computing `dst - src`, `X86Assembler::cmpl_rr`).
    pub fn cmpl_rr(&mut self, src: Gpr, dst: Gpr) {
        self.one_byte_op32_rr(OP_CMP_EV_GV, src.code(), dst);
    }

    /// Emit `cmpl imm32, dst` (computing `dst - imm`, `X86Assembler::cmpl_ir`).
    pub fn cmpl_ir(&mut self, imm: i32, dst: Gpr) {
        if let Ok(imm8) = i8::try_from(imm) {
            self.one_byte_op32_rr(OP_GROUP1_EV_IB, GROUP1_OP_CMP, dst);
            self.bytes.push(imm8 as u8);
        } else {
            if dst == Gpr::Rax {
                self.bytes.push(OP_CMP_EAX_IV);
            } else {
                self.one_byte_op32_rr(OP_GROUP1_EV_IZ, GROUP1_OP_CMP, dst);
            }
            self.bytes.extend_from_slice(&imm.to_le_bytes());
        }
    }

    /// Emit `cmpq imm32, dst` (`X86Assembler::cmpq_ir`).
    pub fn cmpq_ir(&mut self, imm: i32, dst: Gpr) {
        if let Ok(imm8) = i8::try_from(imm) {
            self.one_byte_op64_rr(OP_GROUP1_EV_IB, GROUP1_OP_CMP, dst);
            self.bytes.push(imm8 as u8);
        } else {
            if dst == Gpr::Rax {
                self.emit_rex(true, 0, Gpr::Rax);
                self.bytes.push(OP_CMP_EAX_IV);
            } else {
                self.one_byte_op64_rr(OP_GROUP1_EV_IZ, GROUP1_OP_CMP, dst);
            }
            self.bytes.extend_from_slice(&imm.to_le_bytes());
        }
    }

    /// Emit `testl src, dst` (`OP_TEST_EvGv = 0x85`, `X86Assembler::testl_rr`).
    pub fn testl_rr(&mut self, src: Gpr, dst: Gpr) {
        self.one_byte_op32_rr(OP_TEST_EV_GV, src.code(), dst);
    }

    /// Emit `testq src, dst` (`OP_TEST_EvGv = 0x85`, 64-bit, `X86Assembler::testq_rr`).
    pub fn testq_rr(&mut self, src: Gpr, dst: Gpr) {
        self.one_byte_op64_rr(OP_TEST_EV_GV, src.code(), dst);
    }

    /// Emit `setCC dst_low8` (`X86Assembler::setCC_r`).
    pub fn setcc_r(&mut self, cond: Condition, dst: Gpr) {
        if dst.code() >= 4 {
            self.emit_rex(false, 0, dst);
        }
        self.bytes.push(OP_2BYTE_ESCAPE);
        self.bytes.push(OP2_SETCC | (cond as u8));
        self.bytes.push(MOD_RM_REGISTER | dst.low3());
    }

    /// Emit `movzbl src_low8, dst32` (`X86Assembler::movzbl_rr`).
    pub fn movzbl_rr(&mut self, src: Gpr, dst: Gpr) {
        if src.code() >= 4 || dst.code() >= 4 {
            self.emit_rex(false, dst.code(), src);
        }
        self.bytes.push(OP_2BYTE_ESCAPE);
        self.bytes.push(OP2_MOVZX_GV_EB);
        self.bytes
            .push(MOD_RM_REGISTER | (dst.low3() << 3) | src.low3());
    }

    /// Emit `jCC rel32` (`0F 8x 00 00 00 00`) with placeholder displacement `0`.
    pub fn jcc_rel32_cond(&mut self, cond: Condition) -> BranchSite {
        let kind = match cond {
            Condition::Overflow => BranchKind::JoRel32,
            Condition::Below => BranchKind::JbRel32,
            other => BranchKind::JccRel32(other),
        };
        self.jcc_rel32(cond as u8, kind)
    }

    /// Emit `je rel32` (`0F 84 00 00 00 00`).
    pub fn je_rel32(&mut self) -> BranchSite {
        self.jcc_rel32_cond(Condition::Equal)
    }

    /// Emit `jne rel32` (`0F 85 00 00 00 00`).
    pub fn jne_rel32(&mut self) -> BranchSite {
        self.jcc_rel32_cond(Condition::NotEqual)
    }

    /// Emit `js rel32` (`0F 88 00 00 00 00`).
    pub fn js_rel32(&mut self) -> BranchSite {
        self.jcc_rel32_cond(Condition::Signed)
    }

    /// Emit `jns rel32` (`0F 89 00 00 00 00`).
    pub fn jns_rel32(&mut self) -> BranchSite {
        self.jcc_rel32_cond(Condition::NotSigned)
    }

    /// Emit `jb rel32` (`0F 82 00 00 00 00`) with placeholder displacement `0` (`X86Assembler::jb`).
    pub fn jb_rel32(&mut self) -> BranchSite {
        self.jcc_rel32(CONDITION_BELOW, BranchKind::JbRel32)
    }

    /// Emit `jbe rel32` (`0F 86 00 00 00 00`).
    pub fn jbe_rel32(&mut self) -> BranchSite {
        self.jcc_rel32_cond(Condition::BelowOrEqual)
    }

    /// Emit `ja rel32` (`0F 87 00 00 00 00`, unsigned above / ordered greater, `X86Assembler::ja`).
    pub fn ja_rel32(&mut self) -> BranchSite {
        self.jcc_rel32_cond(Condition::Above)
    }

    /// Emit `jae rel32` (`0F 83 00 00 00 00`, unsigned above-or-equal / ordered >=, `X86Assembler::jae`).
    pub fn jae_rel32(&mut self) -> BranchSite {
        self.jcc_rel32_cond(Condition::AboveOrEqual)
    }

    /// Emit `jo rel32` (`0F 80 00 00 00 00`) with placeholder displacement `0` (`X86Assembler::jo`).
    pub fn jo_rel32(&mut self) -> BranchSite {
        self.jcc_rel32(CONDITION_OVERFLOW, BranchKind::JoRel32)
    }

    /// Emit `jp rel32` (`0F 8A 00 00 00 00`, parity / unordered NaN branch, `X86Assembler::jp`).
    pub fn jp_rel32(&mut self) -> BranchSite {
        self.jcc_rel32_cond(Condition::Parity)
    }

    /// Emit `jnp rel32` (`0F 8B 00 00 00 00`, not-parity / ordered branch, `X86Assembler::jnp`).
    pub fn jnp_rel32(&mut self) -> BranchSite {
        self.jcc_rel32_cond(Condition::NotParity)
    }

    /// Emit `xorpd dst, src` (`66 0F 57 /r`, `X86Assembler::xorpd_rr`).
    pub fn xorpd_rr(&mut self, src: Xmm, dst: Xmm) {
        self.sse_two_byte_rr(PRE_SSE_66, false, OP2_XORPD_VPD_WPD, dst.code(), src.code());
    }

    /// Emit `movq dst_xmm, src_gpr` (`66 REX.W 0F 6E /r`, `X86Assembler::movq_rr(RegisterID, XMMRegisterID)`).
    pub fn movq_gpr_xmm(&mut self, src: Gpr, dst: Xmm) {
        self.sse_two_byte_rr(PRE_SSE_66, true, OP2_MOVD_VD_ED, dst.code(), src.code());
    }

    /// Emit `movq dst_gpr, src_xmm` (`66 REX.W 0F 7E /r`, `X86Assembler::movq_rr(XMMRegisterID, RegisterID)`).
    pub fn movq_xmm_gpr(&mut self, src: Xmm, dst: Gpr) {
        self.sse_two_byte_rr(PRE_SSE_66, true, OP2_MOVD_ED_VD, src.code(), dst.code());
    }

    /// Emit `movdqu [base + disp], dst` (`F3 0F 6F /r`).
    pub fn movdqu_mr(&mut self, disp: i32, base: Gpr, dst: Xmm) {
        self.sse_two_byte_mr(Some(PRE_SSE_F3), OP2_MOVDQU_VD_WSD, dst.code(), base, disp);
    }

    /// Emit `movdqu src, [base + disp]` (`F3 0F 7F /r`).
    pub fn movdqu_rm(&mut self, src: Xmm, disp: i32, base: Gpr) {
        self.sse_two_byte_mr(Some(PRE_SSE_F3), OP2_MOVDQU_WSD_VD, src.code(), base, disp);
    }

    /// Emit `movdqu src, dst` (`F3 0F 6F /r`).
    pub fn movdqu_rr(&mut self, src: Xmm, dst: Xmm) {
        self.sse_two_byte_rr(PRE_SSE_F3, false, OP2_MOVDQU_VD_WSD, dst.code(), src.code());
    }

    /// Emit `movdqa src, dst` (`66 0F 6F /r`).
    pub fn movdqa_rr(&mut self, src: Xmm, dst: Xmm) {
        self.sse_two_byte_rr(PRE_SSE_66, false, OP2_MOVDQA_VD_WSD, dst.code(), src.code());
    }

    /// Emit `movdqa [base + disp], dst` (`66 0F 6F /r`).
    pub fn movdqa_mr(&mut self, disp: i32, base: Gpr, dst: Xmm) {
        self.sse_two_byte_mr(Some(PRE_SSE_66), OP2_MOVDQA_VD_WSD, dst.code(), base, disp);
    }

    /// Emit `movdqa src, [base + disp]` (`66 0F 7F /r`).
    pub fn movdqa_rm(&mut self, src: Xmm, disp: i32, base: Gpr) {
        self.sse_two_byte_mr(Some(PRE_SSE_66), OP2_MOVDQA_WSD_VD, src.code(), base, disp);
    }

    /// Emit `pxor src, dst` (`66 0F EF /r`).
    pub fn pxor_rr(&mut self, src: Xmm, dst: Xmm) {
        self.sse_two_byte_rr(PRE_SSE_66, false, OP2_PXOR_VPD_WPD, dst.code(), src.code());
    }

    /// Emit `pand src, dst` (`66 0F DB /r`).
    pub fn pand_rr(&mut self, src: Xmm, dst: Xmm) {
        self.sse_two_byte_rr(PRE_SSE_66, false, OP2_PAND_VPD_WPD, dst.code(), src.code());
    }

    /// Emit `por src, dst` (`66 0F EB /r`).
    pub fn por_rr(&mut self, src: Xmm, dst: Xmm) {
        self.sse_two_byte_rr(PRE_SSE_66, false, OP2_POR_VPD_WPD, dst.code(), src.code());
    }

    /// Emit `paddq src, dst` (`66 0F D4 /r`, two wrapping 64-bit lanes).
    pub fn paddq_rr(&mut self, src: Xmm, dst: Xmm) {
        self.sse_two_byte_rr(PRE_SSE_66, false, OP2_PADDQ_VPD_WPD, dst.code(), src.code());
    }

    /// Emit `psubq src, dst` (`66 0F FB /r`, two wrapping 64-bit lanes).
    pub fn psubq_rr(&mut self, src: Xmm, dst: Xmm) {
        self.sse_two_byte_rr(PRE_SSE_66, false, OP2_PSUBQ_VPD_WPD, dst.code(), src.code());
    }

    /// Emit `movdqu [base + index * scale + disp], dst`.
    pub fn movdqu_mr_index(
        &mut self,
        disp: i32,
        base: Gpr,
        index: Gpr,
        scale: u8,
        dst: Xmm,
    ) -> Result<(), AddressError> {
        self.sse_index(
            PRE_SSE_F3,
            OP2_MOVDQU_VD_WSD,
            dst.code(),
            base,
            index,
            scale,
            disp,
        )
    }

    /// Emit `movdqu src, [base + index * scale + disp]`.
    pub fn movdqu_rm_index(
        &mut self,
        src: Xmm,
        disp: i32,
        base: Gpr,
        index: Gpr,
        scale: u8,
    ) -> Result<(), AddressError> {
        self.sse_index(
            PRE_SSE_F3,
            OP2_MOVDQU_WSD_VD,
            src.code(),
            base,
            index,
            scale,
            disp,
        )
    }

    /// Emit `movups src, dst` (`0F 10 /r`, unaligned 128-bit register move).
    pub fn movups_rr(&mut self, src: Xmm, dst: Xmm) {
        self.sse_two_byte_rr_optional(None, false, OP2_MOVUPS_VD_WSD, dst.code(), src.code());
    }

    /// Emit `movups [base + disp], dst` (`0F 10 /r`, unaligned 128-bit load).
    pub fn movups_mr(&mut self, disp: i32, base: Gpr, dst: Xmm) {
        self.sse_two_byte_mr(None, OP2_MOVUPS_VD_WSD, dst.code(), base, disp);
    }

    /// Emit `movups src, [base + disp]` (`0F 11 /r`, unaligned 128-bit store).
    pub fn movups_rm(&mut self, src: Xmm, disp: i32, base: Gpr) {
        self.sse_two_byte_mr(None, OP2_MOVUPS_WSD_VD, src.code(), base, disp);
    }

    /// Emit `movupd [base + disp], dst` (`66 0F 10 /r`, unaligned 128-bit load).
    pub fn movupd_mr(&mut self, disp: i32, base: Gpr, dst: Xmm) {
        self.sse_two_byte_mr(Some(PRE_SSE_66), OP2_MOVUPS_VD_WSD, dst.code(), base, disp);
    }

    /// Emit `movupd src, [base + disp]` (`66 0F 11 /r`, unaligned 128-bit store).
    pub fn movupd_rm(&mut self, src: Xmm, disp: i32, base: Gpr) {
        self.sse_two_byte_mr(Some(PRE_SSE_66), OP2_MOVUPS_WSD_VD, src.code(), base, disp);
    }

    /// Emit `paddb src, dst`.
    pub fn paddb_rr(&mut self, src: Xmm, dst: Xmm) {
        self.sse_two_byte_rr(PRE_SSE_66, false, OP2_PADDB_VPD_WPD, dst.code(), src.code());
    }

    /// Emit `paddw src, dst`.
    pub fn paddw_rr(&mut self, src: Xmm, dst: Xmm) {
        self.sse_two_byte_rr(PRE_SSE_66, false, OP2_PADDW_VPD_WPD, dst.code(), src.code());
    }

    /// Emit `paddd src, dst`.
    pub fn paddd_rr(&mut self, src: Xmm, dst: Xmm) {
        self.sse_two_byte_rr(PRE_SSE_66, false, OP2_PADDD_VPD_WPD, dst.code(), src.code());
    }

    /// Emit `psubb src, dst`.
    pub fn psubb_rr(&mut self, src: Xmm, dst: Xmm) {
        self.sse_two_byte_rr(PRE_SSE_66, false, OP2_PSUBB_VPD_WPD, dst.code(), src.code());
    }

    /// Emit `psubw src, dst`.
    pub fn psubw_rr(&mut self, src: Xmm, dst: Xmm) {
        self.sse_two_byte_rr(PRE_SSE_66, false, OP2_PSUBW_VPD_WPD, dst.code(), src.code());
    }

    /// Emit `psubd src, dst`.
    pub fn psubd_rr(&mut self, src: Xmm, dst: Xmm) {
        self.sse_two_byte_rr(PRE_SSE_66, false, OP2_PSUBD_VPD_WPD, dst.code(), src.code());
    }

    /// Emit `psllw imm8, dst`.
    pub fn psllw_i8r(&mut self, imm: u8, dst: Xmm) {
        self.sse_group_imm(OP2_GROUP14_EV_IB, 6, imm, dst);
    }

    /// Emit `pslld imm8, dst`.
    pub fn pslld_i8r(&mut self, imm: u8, dst: Xmm) {
        self.sse_group_imm(OP2_GROUP13_EV_IB, 6, imm, dst);
    }

    /// Emit `psllq imm8, dst`.
    pub fn psllq_i8r(&mut self, imm: u8, dst: Xmm) {
        self.sse_group_imm(OP2_GROUP12_EV_IB, 6, imm, dst);
    }

    /// Emit `psrlw imm8, dst`.
    pub fn psrlw_i8r(&mut self, imm: u8, dst: Xmm) {
        self.sse_group_imm(OP2_GROUP14_EV_IB, 2, imm, dst);
    }

    /// Emit `psrld imm8, dst`.
    pub fn psrld_i8r(&mut self, imm: u8, dst: Xmm) {
        self.sse_group_imm(OP2_GROUP13_EV_IB, 2, imm, dst);
    }

    /// Emit `psrlq imm8, dst`.
    pub fn psrlq_i8r(&mut self, imm: u8, dst: Xmm) {
        self.sse_group_imm(OP2_GROUP12_EV_IB, 2, imm, dst);
    }

    /// Emit `psraw imm8, dst`.
    pub fn psraw_i8r(&mut self, imm: u8, dst: Xmm) {
        self.sse_group_imm(OP2_GROUP14_EV_IB, 4, imm, dst);
    }

    /// Emit `psrad imm8, dst`.
    pub fn psrad_i8r(&mut self, imm: u8, dst: Xmm) {
        self.sse_group_imm(OP2_GROUP13_EV_IB, 4, imm, dst);
    }

    /// Emit `psllw src, dst`.
    pub fn psllw_rr(&mut self, src: Xmm, dst: Xmm) {
        self.sse_two_byte_rr(PRE_SSE_66, false, OP2_PSLLW_VPD_WPD, dst.code(), src.code());
    }

    /// Emit `pslld src, dst`.
    pub fn pslld_rr(&mut self, src: Xmm, dst: Xmm) {
        self.sse_two_byte_rr(PRE_SSE_66, false, OP2_PSLLD_VPD_WPD, dst.code(), src.code());
    }

    /// Emit `psllq src, dst`.
    pub fn psllq_rr(&mut self, src: Xmm, dst: Xmm) {
        self.sse_two_byte_rr(PRE_SSE_66, false, OP2_PSLLQ_VPD_WPD, dst.code(), src.code());
    }

    /// Emit `psrlw src, dst`.
    pub fn psrlw_rr(&mut self, src: Xmm, dst: Xmm) {
        self.sse_two_byte_rr(PRE_SSE_66, false, OP2_PSRLW_VPD_WPD, dst.code(), src.code());
    }

    /// Emit `psrld src, dst`.
    pub fn psrld_rr(&mut self, src: Xmm, dst: Xmm) {
        self.sse_two_byte_rr(PRE_SSE_66, false, OP2_PSRLD_VPD_WPD, dst.code(), src.code());
    }

    /// Emit `psrlq src, dst`.
    pub fn psrlq_rr(&mut self, src: Xmm, dst: Xmm) {
        self.sse_two_byte_rr(PRE_SSE_66, false, OP2_PSRLQ_VPD_WPD, dst.code(), src.code());
    }

    /// Emit `psraw src, dst`.
    pub fn psraw_rr(&mut self, src: Xmm, dst: Xmm) {
        self.sse_two_byte_rr(PRE_SSE_66, false, OP2_PSRAW_VPD_WPD, dst.code(), src.code());
    }

    /// Emit `psrad src, dst`.
    pub fn psrad_rr(&mut self, src: Xmm, dst: Xmm) {
        self.sse_two_byte_rr(PRE_SSE_66, false, OP2_PSRAD_VPD_WPD, dst.code(), src.code());
    }

    /// Emit `pshufd imm8, src, dst` (`66 0F 70 /r ib`).
    pub fn pshufd_i8rr(&mut self, selector: u8, src: Xmm, dst: Xmm) {
        self.sse_two_byte_rr_imm(
            PRE_SSE_66,
            OP2_PSHUFD_VPD_WPD,
            dst.code(),
            src.code(),
            selector,
        );
    }

    /// Emit `pcmpeqb src, dst`.
    pub fn pcmpeqb_rr(&mut self, src: Xmm, dst: Xmm) {
        self.sse_two_byte_rr(
            PRE_SSE_66,
            false,
            OP2_PCMPEQB_VPD_WPD,
            dst.code(),
            src.code(),
        );
    }

    /// Emit `pcmpeqw src, dst`.
    pub fn pcmpeqw_rr(&mut self, src: Xmm, dst: Xmm) {
        self.sse_two_byte_rr(
            PRE_SSE_66,
            false,
            OP2_PCMPEQW_VPD_WPD,
            dst.code(),
            src.code(),
        );
    }

    /// Emit `pcmpeqd src, dst`.
    pub fn pcmpeqd_rr(&mut self, src: Xmm, dst: Xmm) {
        self.sse_two_byte_rr(
            PRE_SSE_66,
            false,
            OP2_PCMPEQD_VPD_WPD,
            dst.code(),
            src.code(),
        );
    }

    /// Emit `pcmpgtb src, dst` (signed byte lanes).
    pub fn pcmpgtb_rr(&mut self, src: Xmm, dst: Xmm) {
        self.sse_two_byte_rr(
            PRE_SSE_66,
            false,
            OP2_PCMPGTB_VPD_WPD,
            dst.code(),
            src.code(),
        );
    }

    /// Emit `pcmpgtw src, dst` (signed word lanes).
    pub fn pcmpgtw_rr(&mut self, src: Xmm, dst: Xmm) {
        self.sse_two_byte_rr(
            PRE_SSE_66,
            false,
            OP2_PCMPGTW_VPD_WPD,
            dst.code(),
            src.code(),
        );
    }

    /// Emit `pcmpgtd src, dst` (signed dword lanes).
    pub fn pcmpgtd_rr(&mut self, src: Xmm, dst: Xmm) {
        self.sse_two_byte_rr(
            PRE_SSE_66,
            false,
            OP2_PCMPGTD_VPD_WPD,
            dst.code(),
            src.code(),
        );
    }

    /// Emit `cmpsd imm8, src, dst` (`F2 0F C2 /r ib`, scalar double compare).
    pub fn cmpsd_i8rr(&mut self, predicate: u8, src: Xmm, dst: Xmm) {
        self.sse_two_byte_rr_imm(
            PRE_SSE_F2,
            OP2_CMPSD_VSD_WSD,
            dst.code(),
            src.code(),
            predicate & 7,
        );
    }

    /// Emit `cmpsd imm8, [base + disp], dst` (`F2 0F C2 /r ib`).
    pub fn cmpsd_i8mr(&mut self, predicate: u8, disp: i32, base: Gpr, dst: Xmm) {
        self.sse_two_byte_mr(Some(PRE_SSE_F2), OP2_CMPSD_VSD_WSD, dst.code(), base, disp);
        self.bytes.push(predicate & 7);
    }

    /// Emit `movsd src, dst` (`F2 0F 10 /r`, scalar double register copy).
    pub fn movsd_rr(&mut self, src: Xmm, dst: Xmm) {
        self.sse_two_byte_rr(PRE_SSE_F2, false, OP2_MOVSD_VD_WSD, dst.code(), src.code());
    }

    /// Emit `movsd [base + disp], dst` (`F2 0F 10 /r`).
    pub fn movsd_mr(&mut self, disp: i32, base: Gpr, dst: Xmm) {
        self.sse_two_byte_mr(Some(PRE_SSE_F2), OP2_MOVSD_VD_WSD, dst.code(), base, disp);
    }

    /// Emit `movsd src, [base + disp]` (`F2 0F 11 /r`).
    pub fn movsd_rm(&mut self, src: Xmm, disp: i32, base: Gpr) {
        self.sse_two_byte_mr(Some(PRE_SSE_F2), OP2_MOVSD_WSD_VD, src.code(), base, disp);
    }

    /// Emit `ucomisd [base + disp], dst` (`66 0F 2E /r`).
    pub fn ucomisd_mr(&mut self, disp: i32, base: Gpr, dst: Xmm) {
        self.sse_two_byte_mr(
            Some(PRE_SSE_66),
            OP2_UCOMISD_VSD_WSD,
            dst.code(),
            base,
            disp,
        );
    }

    /// Emit `cvtsi2sd dst_xmm, src_gpr32` (`F2 0F 2A /r`, `X86Assembler::cvtsi2sd_rr`).
    pub fn cvtsi2sd_rr(&mut self, src: Gpr, dst: Xmm) {
        self.sse_two_byte_rr(
            PRE_SSE_F2,
            false,
            OP2_CVTSI2SD_VSD_ED,
            dst.code(),
            src.code(),
        );
    }

    /// Emit `cvttsd2si dst_gpr32, src_xmm` (`F2 0F 2C /r`, `X86Assembler::cvttsd2si_rr`).
    pub fn cvttsd2si_rr(&mut self, src: Xmm, dst: Gpr) {
        self.sse_two_byte_rr(
            PRE_SSE_F2,
            false,
            OP2_CVTTSD2SI_GD_WSD,
            dst.code(),
            src.code(),
        );
    }

    /// Emit `addsd dst, src` (`F2 0F 58 /r`, `dst = dst + src`, `X86Assembler::addsd_rr`).
    pub fn addsd_rr(&mut self, src: Xmm, dst: Xmm) {
        self.sse_two_byte_rr(PRE_SSE_F2, false, OP2_ADDSD_VSD_WSD, dst.code(), src.code());
    }

    /// Emit `subsd dst, src` (`F2 0F 5C /r`, `dst = dst - src`, `X86Assembler::subsd_rr`).
    pub fn subsd_rr(&mut self, src: Xmm, dst: Xmm) {
        self.sse_two_byte_rr(PRE_SSE_F2, false, OP2_SUBSD_VSD_WSD, dst.code(), src.code());
    }

    /// Emit `sqrtsd dst, src` (`F2 0F 51 /r`, `dst = sqrt(src)`, `X86Assembler::sqrtsd_rr`).
    pub fn sqrtsd_rr(&mut self, src: Xmm, dst: Xmm) {
        self.sse_two_byte_rr(
            PRE_SSE_F2,
            false,
            OP2_SQRTSD_VSD_WSD,
            dst.code(),
            src.code(),
        );
    }

    /// Emit `mulsd dst, src` (`F2 0F 59 /r`, `dst = dst * src`, `X86Assembler::mulsd_rr`).
    pub fn mulsd_rr(&mut self, src: Xmm, dst: Xmm) {
        self.sse_two_byte_rr(PRE_SSE_F2, false, OP2_MULSD_VSD_WSD, dst.code(), src.code());
    }

    /// Emit `divsd dst, src` (`F2 0F 5E /r`, `dst = dst / src`, `X86Assembler::divsd_rr`).
    pub fn divsd_rr(&mut self, src: Xmm, dst: Xmm) {
        self.sse_two_byte_rr(PRE_SSE_F2, false, OP2_DIVSD_VSD_WSD, dst.code(), src.code());
    }

    /// Emit `andpd dst, src` (`66 0F 54 /r`, bitwise AND of packed doubles).
    pub fn andpd_rr(&mut self, src: Xmm, dst: Xmm) {
        self.sse_two_byte_rr(PRE_SSE_66, false, OP2_ANDPD_VPD_WPD, dst.code(), src.code());
    }

    /// Emit `orpd dst, src` (`66 0F 56 /r`, bitwise OR of packed doubles).
    pub fn orpd_rr(&mut self, src: Xmm, dst: Xmm) {
        self.sse_two_byte_rr(PRE_SSE_66, false, OP2_ORPD_VPD_WPD, dst.code(), src.code());
    }

    /// Emit SSE4.1 `roundsd dst, src, imm8` (`66 [REX] 0F 3A 0B /r ib`).
    pub fn roundsd_rri(&mut self, src: Xmm, dst: Xmm, mode: u8) {
        self.bytes.push(PRE_SSE_66);
        let reg_field = dst.code();
        let rm_code = src.code();
        if reg_field >= 8 || rm_code >= 8 {
            let rex = PRE_REX | ((reg_field >> 3) << 2) | (rm_code >> 3);
            self.bytes.push(rex);
        }
        self.bytes.push(OP_2BYTE_ESCAPE);
        self.bytes.push(OP2_3BYTE_ESCAPE_3A);
        self.bytes.push(OP3_ROUNDSD_VSD_WSD_IB);
        self.bytes
            .push(MOD_RM_REGISTER | ((reg_field & 0b111) << 3) | (rm_code & 0b111));
        self.bytes.push(mode);
    }

    /// Emit `cvtsd2ss dst, src` (`F2 0F 5A /r`), rounding the double to f32.
    pub fn cvtsd2ss_rr(&mut self, src: Xmm, dst: Xmm) {
        self.sse_two_byte_rr(
            PRE_SSE_F2,
            false,
            OP2_CVTSD2SS_VSS_WSD,
            dst.code(),
            src.code(),
        );
    }

    /// Emit `cvtss2sd dst, src` (`F3 0F 5A /r`), widening the low f32 exactly.
    pub fn cvtss2sd_rr(&mut self, src: Xmm, dst: Xmm) {
        self.sse_two_byte_rr(
            PRE_SSE_F3,
            false,
            OP2_CVTSD2SS_VSS_WSD,
            dst.code(),
            src.code(),
        );
    }

    /// Emit `cvtsi2sd dst_xmm, src_gpr64` (`F2 REX.W 0F 2A /r`).
    pub fn cvtsi2sd_rr64(&mut self, src: Gpr, dst: Xmm) {
        self.sse_two_byte_rr(
            PRE_SSE_F2,
            true,
            OP2_CVTSI2SD_VSD_ED,
            dst.code(),
            src.code(),
        );
    }

    /// Emit `cvttsd2si dst_gpr64, src_xmm` (`F2 REX.W 0F 2C /r`), truncating
    /// toward zero.
    pub fn cvttsd2si_rr64(&mut self, src: Xmm, dst: Gpr) {
        self.sse_two_byte_rr(
            PRE_SSE_F2,
            true,
            OP2_CVTTSD2SI_GD_WSD,
            dst.code(),
            src.code(),
        );
    }

    /// Emit `ucomisd dst, src` (`66 0F 2E /r`, unordered compare `dst` vs `src`, `X86Assembler::ucomisd_rr`).
    pub fn ucomisd_rr(&mut self, src: Xmm, dst: Xmm) {
        self.sse_two_byte_rr(
            PRE_SSE_66,
            false,
            OP2_UCOMISD_VSD_WSD,
            dst.code(),
            src.code(),
        );
    }

    /// Patch a `rel32` displacement inside this encoder's own buffer.
    pub fn patch_rel32(
        &mut self,
        site: BranchSite,
        target_offset: usize,
    ) -> Result<i32, LinkError> {
        patch_rel32(
            &mut self.bytes,
            site.disp32_offset,
            site.next_ip_offset,
            target_offset,
        )
    }

    /// Append bytes already produced by [`encode_arith`] inside `src/baseline`.
    #[cfg(feature = "baseline-jit")]
    pub(super) fn append_raw_verified_fast_path(&mut self, bytes: &[u8]) {
        self.bytes.extend_from_slice(bytes);
    }

    /// Emit `jmp rel32` (`E9 00 00 00 00`) with placeholder displacement `0` (`X86Assembler::jmp`).
    pub fn jmp_rel32(&mut self) -> BranchSite {
        let branch_offset = self.bytes.len();
        self.bytes.push(OP_JMP_REL32);
        let disp32_offset = self.bytes.len();
        self.bytes.extend_from_slice(&0i32.to_le_bytes());
        let next_ip_offset = self.bytes.len();
        BranchSite {
            branch: BranchKind::JmpRel32,
            branch_offset,
            disp32_offset,
            next_ip_offset,
        }
    }

    /// Macro-assembler helper: `move32IfNeeded(src, dst)` (`MacroAssemblerX86_64.h:4922`).
    pub fn move32_if_needed(&mut self, src: Gpr, dst: Gpr) {
        if src != dst {
            self.movl_rr(src, dst);
        }
    }

    /// Macro-assembler helper: `move(src, dst)` (`MacroAssemblerX86_64.h:2709`).
    pub fn move64_if_needed(&mut self, src: Gpr, dst: Gpr) {
        if src != dst {
            self.movq_rr(src, dst);
        }
    }

    /// Macro-assembler helper: `AssemblyHelpers::branchIfNotInt32(gpr)` using `number_tag`
    /// (`jit/AssemblyHelpers.h:533-538`, `MacroAssemblerX86_64.h:6729-6733`).
    pub fn branch_if_not_int32(&mut self, gpr: Gpr, number_tag: Gpr) -> BranchSite {
        self.cmpq_rr(number_tag, gpr);
        self.jb_rel32()
    }

    /// Macro-assembler helper: `AssemblyHelpers::branchIfNotNumber(gpr)` using `number_tag`
    /// (`jit/AssemblyHelpers.h:595-605`). Under `JSVALUE64`, a word is a Number (Int32 or
    /// boxed IEEE-754 double) iff `(word & NUMBER_TAG) != 0`.
    pub fn branch_if_not_number(&mut self, gpr: Gpr, number_tag: Gpr) -> BranchSite {
        self.testq_rr(number_tag, gpr);
        self.je_rel32()
    }

    /// Macro-assembler helper: `AssemblyHelpers::unboxDouble(src, scratch, dst)` using `number_tag`
    /// (`NUMBER_TAG == (-DOUBLE_ENCODE_OFFSET) mod 2^64`). Preserves `src` when `src != scratch`.
    pub fn unbox_double(&mut self, src: Gpr, scratch: Gpr, dst: Xmm, number_tag: Gpr) {
        debug_assert!(scratch != number_tag);
        self.move64_if_needed(src, scratch);
        self.addq_rr(number_tag, scratch);
        self.movq_gpr_xmm(scratch, dst);
    }

    /// Guard that `src` holds a boxed `JSVALUE64` Number (Int32 or Double) and extract its exact
    /// IEEE-754 `f64` value into `dst`, returning the slow-exit branch site taken when `src` is not
    /// a Number. Preserves `src` when `src != scratch`.
    pub fn extract_number_to_xmm(
        &mut self,
        src: Gpr,
        scratch: Gpr,
        dst: Xmm,
        number_tag: Gpr,
    ) -> Result<BranchSite, LinkError> {
        debug_assert!(scratch != number_tag && src != number_tag);
        let not_number = self.branch_if_not_number(src, number_tag);
        let is_double = self.branch_if_not_int32(src, number_tag);
        self.cvtsi2sd_rr(src, dst);
        let done = self.jmp_rel32();

        let double_path = self.len();
        self.patch_rel32(is_double, double_path)?;
        self.unbox_double(src, scratch, dst, number_tag);

        let after = self.len();
        self.patch_rel32(done, after)?;
        Ok(not_number)
    }

    /// Box an IEEE-754 `f64` in `src` to canonical, NaN-safe `JSVALUE64` bits in `dst`, matching
    /// [`ValueBits::from_number_purified`]:
    /// - Any NaN is purified to canonical [`ValueBits::nan()`] (`PNAN_BITS + DOUBLE_ENCODE_OFFSET`).
    /// - Exact signed 32-bit integers (excluding `-0.0`) are boxed as Int32 (`orq number_tag, dst`).
    /// - All other finite/infinite values and `-0.0` are boxed as Double (`subq number_tag, dst`).
    pub fn box_number_purified(
        &mut self,
        src: Xmm,
        scratch_xmm: Xmm,
        dst: Gpr,
        scratch_gpr: Gpr,
        number_tag: Gpr,
    ) -> Result<(), LinkError> {
        debug_assert!(src != scratch_xmm);
        debug_assert!(dst != scratch_gpr && dst != number_tag && scratch_gpr != number_tag);

        // 1. NaN check: `ucomisd src, src` sets PF=1 iff `src` is NaN.
        self.ucomisd_rr(src, src);
        let is_nan = self.jp_rel32();

        // 2. Round-trip strict Int32 check (`try_convert_to_strict_int32`).
        self.cvttsd2si_rr(src, dst);
        self.cvtsi2sd_rr(dst, scratch_xmm);
        self.ucomisd_rr(src, scratch_xmm);
        let not_int32 = self.jne_rel32();

        // 3. Reject `-0.0` from Int32 boxing by checking IEEE sign bit when `dst == 0`.
        self.testl_rr(dst, dst);
        let non_zero_int = self.jne_rel32();
        self.movq_xmm_gpr(src, scratch_gpr);
        self.testq_rr(scratch_gpr, scratch_gpr);
        let neg_zero = self.js_rel32();

        // Box canonical Int32 (upper 32 bits of `dst` already zeroed by `cvttsd2si`).
        let box_int_label = self.len();
        self.patch_rel32(non_zero_int, box_int_label)?;
        self.orq_rr(number_tag, dst);
        let done_from_int = self.jmp_rel32();

        // Box canonical Double (`ieee_bits + DOUBLE_ENCODE_OFFSET == ieee_bits - NUMBER_TAG`).
        let box_double_label = self.len();
        self.patch_rel32(not_int32, box_double_label)?;
        self.patch_rel32(neg_zero, box_double_label)?;
        self.movq_xmm_gpr(src, dst);
        self.subq_rr(number_tag, dst);
        let done_from_double = self.jmp_rel32();

        // Box canonical purified NaN.
        let nan_label = self.len();
        self.patch_rel32(is_nan, nan_label)?;
        self.movq_i64r(ValueBits::nan().raw(), dst);

        let after = self.len();
        self.patch_rel32(done_from_int, after)?;
        self.patch_rel32(done_from_double, after)?;
        Ok(())
    }

    /// Macro-assembler helper: `AssemblyHelpers::boxInt32(int_gpr, boxed_gpr)` using `number_tag`
    /// (`jit/AssemblyHelpers.h:1174-1180`, `MacroAssemblerX86_64.h:5820-5830`).
    ///
    /// Precondition: the upper 32 bits of `int_gpr` are already zeroed by a preceding 32-bit
    /// ALU instruction (`addl` / `subl`).
    pub fn box_int32(&mut self, int_gpr: Gpr, boxed_gpr: Gpr, number_tag: Gpr) {
        debug_assert!(number_tag != int_gpr && number_tag != boxed_gpr);
        self.move64_if_needed(int_gpr, boxed_gpr);
        self.orq_rr(number_tag, boxed_gpr);
    }

    fn jcc_rel32(&mut self, condition: u8, branch: BranchKind) -> BranchSite {
        let branch_offset = self.bytes.len();
        self.bytes.push(OP_2BYTE_ESCAPE);
        self.bytes.push(OP2_JCC_REL32 | condition);
        let disp32_offset = self.bytes.len();
        self.bytes.extend_from_slice(&0i32.to_le_bytes());
        let next_ip_offset = self.bytes.len();
        BranchSite {
            branch,
            branch_offset,
            disp32_offset,
            next_ip_offset,
        }
    }

    fn emit_rex(&mut self, w: bool, reg_field: u8, rm: Gpr) {
        let rex = PRE_REX | (u8::from(w) << 3) | ((reg_field >> 3) << 2) | rm.rex_bit();
        self.bytes.push(rex);
    }

    fn two_byte_mr(&mut self, w: bool, op2: u8, reg_field: u8, base: Gpr, disp: i32) {
        if w || reg_field >= 8 || base.code() >= 8 {
            self.emit_rex(w, reg_field, base);
        }
        self.bytes.push(OP_2BYTE_ESCAPE);
        self.bytes.push(op2);
        self.memory_mod_rm(reg_field, base, disp);
    }

    #[allow(clippy::too_many_arguments)]
    fn sse_index(
        &mut self,
        prefix: u8,
        op2: u8,
        reg_field: u8,
        base: Gpr,
        index: Gpr,
        scale: u8,
        disp: i32,
    ) -> Result<(), AddressError> {
        let scale = match scale {
            1 => 0,
            2 => 1,
            4 => 2,
            8 => 3,
            _ => return Err(AddressError::Scale { scale }),
        };
        if index == Gpr::Rsp {
            return Err(AddressError::IndexRegister);
        }
        self.bytes.push(prefix);
        if reg_field >= 8 || index.code() >= 8 || base.code() >= 8 {
            let rex = PRE_REX | ((reg_field >> 3) << 2) | (index.rex_bit() << 1) | base.rex_bit();
            self.bytes.push(rex);
        }
        self.bytes.push(OP_2BYTE_ESCAPE);
        self.bytes.push(op2);
        self.memory_mod_rm_index(reg_field, base, disp);
        self.bytes
            .push((scale << 6) | (index.low3() << 3) | base.low3());
        self.memory_disp(disp, base);
        Ok(())
    }

    fn sse_group_imm(&mut self, op2: u8, group: u8, imm: u8, dst: Xmm) {
        self.bytes.push(PRE_SSE_66);
        if dst.code() >= 8 {
            self.bytes.push(PRE_REX | ((dst.code() >> 3) << 2));
        }
        self.bytes.push(OP_2BYTE_ESCAPE);
        self.bytes.push(op2);
        self.bytes
            .push(MOD_RM_REGISTER | ((group & 7) << 3) | dst.low3());
        self.bytes.push(imm);
    }

    fn sse_two_byte_mr(
        &mut self,
        prefix: Option<u8>,
        op2: u8,
        reg_field: u8,
        base: Gpr,
        disp: i32,
    ) {
        if let Some(prefix) = prefix {
            self.bytes.push(prefix);
        }
        if reg_field >= 8 || base.code() >= 8 {
            let rex = PRE_REX | ((reg_field >> 3) << 2) | base.rex_bit();
            self.bytes.push(rex);
        }
        self.bytes.push(OP_2BYTE_ESCAPE);
        self.bytes.push(op2);
        self.memory_mod_rm(reg_field, base, disp);
    }

    fn sse_two_byte_rr(&mut self, prefix: u8, w: bool, op2: u8, reg_field: u8, rm_code: u8) {
        self.sse_two_byte_rr_optional(Some(prefix), w, op2, reg_field, rm_code);
    }

    fn sse_two_byte_rr_imm(&mut self, prefix: u8, op2: u8, reg_field: u8, rm_code: u8, imm: u8) {
        self.sse_two_byte_rr(prefix, false, op2, reg_field, rm_code);
        self.bytes.push(imm);
    }

    fn sse_two_byte_rr_optional(
        &mut self,
        prefix: Option<u8>,
        w: bool,
        op2: u8,
        reg_field: u8,
        rm_code: u8,
    ) {
        if let Some(prefix) = prefix {
            self.bytes.push(prefix);
        }
        if w || reg_field >= 8 || rm_code >= 8 {
            let rex = PRE_REX | (u8::from(w) << 3) | ((reg_field >> 3) << 2) | (rm_code >> 3);
            self.bytes.push(rex);
        }
        self.bytes.push(OP_2BYTE_ESCAPE);
        self.bytes.push(op2);
        self.bytes
            .push(MOD_RM_REGISTER | ((reg_field & 0b111) << 3) | (rm_code & 0b111));
    }

    fn one_byte_op32_rr(&mut self, opcode: u8, reg_field: u8, rm: Gpr) {
        if reg_field >= 8 || rm.requires_rex() {
            self.emit_rex(false, reg_field, rm);
        }
        self.bytes.push(opcode);
        self.bytes
            .push(MOD_RM_REGISTER | ((reg_field & 0b111) << 3) | rm.low3());
    }

    fn one_byte_op64_rr(&mut self, opcode: u8, reg_field: u8, rm: Gpr) {
        self.emit_rex(true, reg_field, rm);
        self.bytes.push(opcode);
        self.bytes
            .push(MOD_RM_REGISTER | ((reg_field & 0b111) << 3) | rm.low3());
    }

    fn one_byte_op64_mr(&mut self, opcode: u8, reg_field: u8, base: Gpr, disp: i32) {
        self.emit_rex(true, reg_field, base);
        self.bytes.push(opcode);
        self.memory_mod_rm(reg_field, base, disp);
    }

    fn one_byte_op32_mr(&mut self, opcode: u8, reg_field: u8, base: Gpr, disp: i32) {
        if reg_field >= 8 || base.code() >= 8 {
            self.emit_rex(false, reg_field, base);
        }
        self.bytes.push(opcode);
        self.memory_mod_rm(reg_field, base, disp);
    }

    #[allow(clippy::too_many_arguments)]
    fn mem_index(
        &mut self,
        two_byte: Option<u8>,
        rex_w: bool,
        opcode: u8,
        reg_field: u8,
        base: Gpr,
        index: Gpr,
        scale: u8,
        disp: i32,
    ) -> Result<(), AddressError> {
        let scale = match scale {
            1 => 0,
            2 => 1,
            4 => 2,
            8 => 3,
            _ => return Err(AddressError::Scale { scale }),
        };
        if index == Gpr::Rsp {
            return Err(AddressError::IndexRegister);
        }
        if rex_w || reg_field >= 8 || index.code() >= 8 || base.code() >= 8 {
            let rex = PRE_REX
                | (u8::from(rex_w) << 3)
                | ((reg_field >> 3) << 2)
                | (index.rex_bit() << 1)
                | base.rex_bit();
            self.bytes.push(rex);
        }
        if let Some(opcode) = two_byte {
            self.bytes.push(opcode);
        }
        self.bytes.push(opcode);
        self.memory_mod_rm_index(reg_field, base, disp);
        self.bytes
            .push((scale << 6) | (index.low3() << 3) | base.low3());
        self.memory_disp(disp, base);
        Ok(())
    }

    fn memory_mod_rm_index(&mut self, reg_field: u8, base: Gpr, disp: i32) {
        let mod_bits = if disp == 0 && !matches!(base, Gpr::Rbp | Gpr::R13) {
            MOD_RM_MEMORY_NO_DISP
        } else if i8::try_from(disp).is_ok() {
            MOD_RM_MEMORY_DISP8
        } else {
            MOD_RM_MEMORY_DISP32
        };
        self.bytes
            .push(mod_bits | ((reg_field & 0b111) << 3) | 0b100);
    }

    fn memory_disp(&mut self, disp: i32, base: Gpr) {
        if disp == 0 {
            if matches!(base, Gpr::Rbp | Gpr::R13) {
                self.bytes.push(0);
            }
        } else if let Ok(d8) = i8::try_from(disp) {
            self.bytes.push(d8 as u8);
        } else {
            self.bytes.extend_from_slice(&disp.to_le_bytes());
        }
    }

    fn memory_mod_rm(&mut self, reg_field: u8, base: Gpr, disp: i32) {
        // Mirror `X86Assembler::X86InstructionFormatter::memoryModRM` (`X86Assembler.h:6893-6917`).
        let reg_bits = (reg_field & 0b111) << 3;
        let has_sib = matches!(base, Gpr::Rsp | Gpr::R12);
        let no_base = matches!(base, Gpr::Rbp | Gpr::R13);
        if has_sib {
            if disp == 0 {
                self.bytes.push(MOD_RM_MEMORY_NO_DISP | reg_bits | 4);
                self.bytes.push(SIB_NO_INDEX_BASE_ESP);
            } else if let Ok(d8) = i8::try_from(disp) {
                self.bytes.push(MOD_RM_MEMORY_DISP8 | reg_bits | 4);
                self.bytes.push(SIB_NO_INDEX_BASE_ESP);
                self.bytes.push(d8 as u8);
            } else {
                self.bytes.push(MOD_RM_MEMORY_DISP32 | reg_bits | 4);
                self.bytes.push(SIB_NO_INDEX_BASE_ESP);
                self.bytes.extend_from_slice(&disp.to_le_bytes());
            }
        } else if disp == 0 && !no_base {
            self.bytes
                .push(MOD_RM_MEMORY_NO_DISP | reg_bits | base.low3());
        } else if let Ok(d8) = i8::try_from(disp) {
            self.bytes
                .push(MOD_RM_MEMORY_DISP8 | reg_bits | base.low3());
            self.bytes.push(d8 as u8);
        } else {
            self.bytes
                .push(MOD_RM_MEMORY_DISP32 | reg_bits | base.low3());
            self.bytes.extend_from_slice(&disp.to_le_bytes());
        }
    }
}

/// Safely compute and write a little-endian `rel32` displacement (`target_offset - next_ip_offset`)
/// at `bytes[disp32_offset..disp32_offset + 4]` (`X86Assembler::setRel32`).
pub fn patch_rel32(
    bytes: &mut [u8],
    disp32_offset: usize,
    next_ip_offset: usize,
    target_offset: usize,
) -> Result<i32, LinkError> {
    let end = disp32_offset
        .checked_add(4)
        .filter(|&end| end <= bytes.len())
        .ok_or(LinkError::CorruptFixupOffset {
            disp32_offset,
            code_len: bytes.len(),
        })?;
    let target = i128::try_from(target_offset).map_err(|_| LinkError::DisplacementOutOfRange {
        next_ip_offset,
        target_offset,
    })?;
    let next_ip =
        i128::try_from(next_ip_offset).map_err(|_| LinkError::DisplacementOutOfRange {
            next_ip_offset,
            target_offset,
        })?;
    let rel32 = i32::try_from(target - next_ip).map_err(|_| LinkError::DisplacementOutOfRange {
        next_ip_offset,
        target_offset,
    })?;
    bytes[disp32_offset..end].copy_from_slice(&rel32.to_le_bytes());
    Ok(rel32)
}

/// Encode a lowered [`BinaryArithPlan`] (`op_add` or `op_sub`) into Linux x86-64 machine code
/// using the pinned System V / JSC register contract ([`RegisterContract::SYSTEM_V_JSC`]).
///
/// ```
/// use jsc_rs::baseline::lower_script_adds;
/// use jsc_rs::baseline::x86_64::{SlowExitLabel, encode_arith};
/// use jsc_rs::compiler::compile;
///
/// let source: Vec<u16> = "let a = 19; a + 23;".encode_utf16().collect();
/// let script = compile(&source).unwrap();
/// let plans = lower_script_adds(&script).unwrap();
/// let mut encoded = encode_arith(&plans[0]).unwrap();
/// assert_eq!(encoded.slow_exits().len(), 2);
/// assert_eq!(encoded.slow_exits()[0].label, SlowExitLabel::LhsNotInt32);
/// assert_eq!(encoded.slow_exits()[1].label, SlowExitLabel::Int32Overflow);
/// let slow_start = encoded.fast_path_end.unwrap();
/// encoded.link_all_slow_exits(slow_start).unwrap();
/// assert!(encoded.is_fully_linked());
/// ```
pub fn encode_arith(plan: &BinaryArithPlan) -> Result<EncodedFastPath, EncodeError> {
    encode_arith_with_contract(plan, RegisterContract::SYSTEM_V_JSC)
}

/// Encode a lowered [`BinaryArithPlan`] (`op_add` or `op_sub`) into Linux x86-64 machine code
/// using an explicit [`RegisterContract`].
pub fn encode_arith_with_contract(
    plan: &BinaryArithPlan,
    contract: RegisterContract,
) -> Result<EncodedFastPath, EncodeError> {
    contract.validate()?;

    match (&plan.fast_path, plan.slow_path.entry) {
        (None, SlowPathEntry::DirectSlowCall(reason)) => {
            let mut enc = X86_64Encoder::with_capacity(5);
            let site = enc.jmp_rel32();
            let fixup = SlowExitFixup {
                index: 0,
                label: SlowExitLabel::DirectSlowCall(reason),
                slow_case: None,
                branch: site.branch,
                branch_offset: site.branch_offset,
                disp32_offset: site.disp32_offset,
                next_ip_offset: site.next_ip_offset,
                target_offset: None,
            };
            Ok(EncodedFastPath {
                op: plan.op,
                bytecode_index: plan.bytecode_index,
                resume_offset: plan.resume_offset,
                contract,
                fast_loads: plan.fast_loads,
                bytes: enc.into_bytes(),
                fast_path_end: None,
                slow_exits: vec![fixup],
                slow_path: plan.slow_path.clone(),
            })
        }
        (None, SlowPathEntry::FromSlowCases) | (Some(_), SlowPathEntry::DirectSlowCall(_)) => Err(
            EncodeError::MalformedPlan("fast_path presence disagrees with slow_path.entry"),
        ),
        (Some(fast), SlowPathEntry::FromSlowCases) => {
            let mut enc = X86_64Encoder::with_capacity(40);
            let mut slow_exits = Vec::with_capacity(fast.slow_cases.len());

            let mut guarded_lhs = false;
            let mut guarded_rhs = false;
            let mut arith_result_gpr: Option<Gpr> = None;
            let mut boxed = false;

            for &step in &fast.steps {
                match step {
                    FastPathStep::LoadOperand { .. } => {
                        if guarded_lhs || guarded_rhs || arith_result_gpr.is_some() || boxed {
                            return Err(EncodeError::MalformedPlan(
                                "LoadOperand appeared after guards or arithmetic",
                            ));
                        }
                    }
                    FastPathStep::GuardInt32 {
                        side,
                        slow_case_index,
                        ..
                    } => {
                        if arith_result_gpr.is_some() || boxed {
                            return Err(EncodeError::MalformedPlan(
                                "GuardInt32 appeared after arithmetic step",
                            ));
                        }
                        let (expected_kind, label) = match side {
                            OperandSide::Lhs => {
                                if guarded_lhs {
                                    return Err(EncodeError::MalformedPlan(
                                        "duplicate Lhs Int32 guard",
                                    ));
                                }
                                guarded_lhs = true;
                                (SlowCaseKind::LhsNotInt32, SlowExitLabel::LhsNotInt32)
                            }
                            OperandSide::Rhs => {
                                if guarded_rhs {
                                    return Err(EncodeError::MalformedPlan(
                                        "duplicate Rhs Int32 guard",
                                    ));
                                }
                                guarded_rhs = true;
                                (SlowCaseKind::RhsNotInt32, SlowExitLabel::RhsNotInt32)
                            }
                        };
                        let slow_case =
                            expect_slow_case(&fast.slow_cases, slow_case_index, expected_kind)?;
                        let site = enc
                            .branch_if_not_int32(contract.operand_gpr(side), contract.number_tag);
                        slow_exits.push(SlowExitFixup {
                            index: slow_exits.len(),
                            label,
                            slow_case: Some(slow_case),
                            branch: site.branch,
                            branch_offset: site.branch_offset,
                            disp32_offset: site.disp32_offset,
                            next_ip_offset: site.next_ip_offset,
                            target_offset: None,
                        });
                    }
                    FastPathStep::CheckedAddInt32 {
                        lhs,
                        rhs,
                        slow_case_index,
                        ..
                    } => {
                        if plan.op != BinaryArithOp::Add {
                            return Err(EncodeError::MalformedPlan(
                                "CheckedAddInt32 appeared in non-op_add plan",
                            ));
                        }
                        if arith_result_gpr.is_some() || boxed {
                            return Err(EncodeError::MalformedPlan(
                                "duplicate or misordered CheckedAddInt32 step",
                            ));
                        }
                        let slow_case = expect_slow_case(
                            &fast.slow_cases,
                            slow_case_index,
                            SlowCaseKind::Int32Overflow,
                        )?;

                        // Mirror `JITAddGenerator::generateInline` (`jit/JITAddGenerator.cpp:66-78`)
                        // and `MacroAssemblerX86_64::branchAdd32` (`MacroAssemblerX86_64.h:3430-3489`).
                        let (dest_gpr, site) = match (lhs, rhs) {
                            (AddInput::Operand(side), AddInput::ConstInt32(imm))
                            | (AddInput::ConstInt32(imm), AddInput::Operand(side)) => {
                                if !operand_was_guarded(side, guarded_lhs, guarded_rhs) {
                                    return Err(EncodeError::MalformedPlan(
                                        "variable operand in CheckedAddInt32 was not Int32-guarded",
                                    ));
                                }
                                let var = contract.operand_gpr(side);
                                // Avoid clobbering any operand register that remains live on slow
                                // exit (when `fast_loads == Both`, the non-positive constant input
                                // is not reloaded on slow entry and must survive overflow).
                                let aliases_live_input = match plan.fast_loads {
                                    FastOperandLoads::OnlyLhs { .. } => {
                                        contract.result == contract.left
                                    }
                                    FastOperandLoads::OnlyRhs { .. } => {
                                        contract.result == contract.right
                                    }
                                    FastOperandLoads::Both => {
                                        contract.result == contract.left
                                            || contract.result == contract.right
                                    }
                                };
                                let scratch = if !aliases_live_input && var != contract.result {
                                    contract.result
                                } else {
                                    contract.scratch
                                };
                                enc.move32_if_needed(var, scratch);
                                enc.addl_ir(imm, scratch);
                                (scratch, enc.jo_rel32())
                            }
                            (
                                AddInput::Operand(OperandSide::Lhs),
                                AddInput::Operand(OperandSide::Rhs),
                            ) => {
                                if !guarded_lhs || !guarded_rhs {
                                    return Err(EncodeError::MalformedPlan(
                                        "both variable operands in CheckedAddInt32 must be Int32-guarded",
                                    ));
                                }
                                let scratch = if contract.left != contract.result
                                    && contract.right != contract.result
                                {
                                    contract.result
                                } else {
                                    contract.scratch
                                };
                                // `branchAdd32(Overflow, m_right, m_left, scratch)`:
                                // `move32IfNeeded(m_left, scratch); addl(m_right, scratch); jo`
                                enc.move32_if_needed(contract.left, scratch);
                                enc.addl_rr(contract.right, scratch);
                                (scratch, enc.jo_rel32())
                            }
                            (AddInput::ConstInt32(_), AddInput::ConstInt32(_)) => {
                                return Err(EncodeError::MalformedPlan(
                                    "CheckedAddInt32 cannot specialize both operands as ConstInt32",
                                ));
                            }
                            (AddInput::Operand(_), AddInput::Operand(_)) => {
                                return Err(EncodeError::MalformedPlan(
                                    "CheckedAddInt32 operands must be ordered (Lhs, Rhs)",
                                ));
                            }
                        };

                        slow_exits.push(SlowExitFixup {
                            index: slow_exits.len(),
                            label: SlowExitLabel::Int32Overflow,
                            slow_case: Some(slow_case),
                            branch: site.branch,
                            branch_offset: site.branch_offset,
                            disp32_offset: site.disp32_offset,
                            next_ip_offset: site.next_ip_offset,
                            target_offset: None,
                        });
                        arith_result_gpr = Some(dest_gpr);
                    }
                    FastPathStep::CheckedSubInt32 {
                        lhs,
                        rhs,
                        slow_case_index,
                        ..
                    } => {
                        if plan.op != BinaryArithOp::Sub {
                            return Err(EncodeError::MalformedPlan(
                                "CheckedSubInt32 appeared in non-op_sub plan",
                            ));
                        }
                        if arith_result_gpr.is_some() || boxed {
                            return Err(EncodeError::MalformedPlan(
                                "duplicate or misordered CheckedSubInt32 step",
                            ));
                        }
                        if lhs != AddInput::Operand(OperandSide::Lhs)
                            || rhs != AddInput::Operand(OperandSide::Rhs)
                        {
                            return Err(EncodeError::MalformedPlan(
                                "CheckedSubInt32 requires register operands (Lhs, Rhs)",
                            ));
                        }
                        if !guarded_lhs || !guarded_rhs {
                            return Err(EncodeError::MalformedPlan(
                                "both operands in CheckedSubInt32 must be Int32-guarded",
                            ));
                        }
                        let slow_case = expect_slow_case(
                            &fast.slow_cases,
                            slow_case_index,
                            SlowCaseKind::Int32Overflow,
                        )?;

                        // Mirror `JITSubGenerator::generateInline` on x86-64
                        // (`jit/JITSubGenerator.cpp:64-67`):
                        // `jit.move(m_left, m_scratchGPR);`
                        // `branchSub32(Overflow, m_right, m_scratchGPR);`
                        enc.move64_if_needed(contract.left, contract.scratch);
                        enc.subl_rr(contract.right, contract.scratch);
                        let site = enc.jo_rel32();

                        slow_exits.push(SlowExitFixup {
                            index: slow_exits.len(),
                            label: SlowExitLabel::Int32Overflow,
                            slow_case: Some(slow_case),
                            branch: site.branch,
                            branch_offset: site.branch_offset,
                            disp32_offset: site.disp32_offset,
                            next_ip_offset: site.next_ip_offset,
                            target_offset: None,
                        });
                        arith_result_gpr = Some(contract.scratch);
                    }
                    FastPathStep::BoxAndStoreInt32 { .. } => {
                        let Some(unboxed_gpr) = arith_result_gpr else {
                            return Err(EncodeError::MalformedPlan(
                                "BoxAndStoreInt32 appeared without preceding arithmetic step",
                            ));
                        };
                        if boxed {
                            return Err(EncodeError::MalformedPlan(
                                "duplicate BoxAndStoreInt32 step",
                            ));
                        }
                        enc.box_int32(unboxed_gpr, contract.result, contract.number_tag);
                        boxed = true;
                    }
                }
            }

            if !boxed {
                return Err(EncodeError::MalformedPlan(
                    "fast path missing BoxAndStoreInt32 terminator",
                ));
            }
            if slow_exits.len() != fast.slow_cases.len() {
                return Err(EncodeError::MalformedPlan(
                    "emitted slow-exit count does not match plan slow_cases",
                ));
            }

            let bytes = enc.into_bytes();
            let fast_path_end = Some(bytes.len());
            Ok(EncodedFastPath {
                op: plan.op,
                bytecode_index: plan.bytecode_index,
                resume_offset: plan.resume_offset,
                contract,
                fast_loads: plan.fast_loads,
                bytes,
                fast_path_end,
                slow_exits,
                slow_path: plan.slow_path.clone(),
            })
        }
    }
}

fn operand_was_guarded(side: OperandSide, guarded_lhs: bool, guarded_rhs: bool) -> bool {
    match side {
        OperandSide::Lhs => guarded_lhs,
        OperandSide::Rhs => guarded_rhs,
    }
}

fn expect_slow_case(
    slow_cases: &[SlowCaseSite],
    index: usize,
    expected_kind: SlowCaseKind,
) -> Result<SlowCaseSite, EncodeError> {
    let site = *slow_cases
        .get(index)
        .ok_or(EncodeError::MalformedPlan("slow_case_index out of bounds"))?;
    if site.index != index || site.kind != expected_kind {
        return Err(EncodeError::MalformedPlan(
            "slow_case_index or kind does not match fast-path step",
        ));
    }
    Ok(site)
}
