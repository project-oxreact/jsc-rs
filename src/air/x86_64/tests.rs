// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//! Fixtures for the Air GPR encoder: each program is encoded and the same
//! instructions are handed to the local GNU assembler, then the two byte
//! streams must be identical. The small unit programs below also pin the
//! exact bytes and the checked label fixups.

use super::*;
use crate::air::{CPlace, CReturn, CValue, CallingConvention};
use std::path::{Path, PathBuf};

#[test]
fn encodes_air_gpr_arithmetic_and_frame_access() {
    let program = [
        GprInst::Move {
            width: GprWidth::W64,
            dst: Gpr::Rax,
            src: GprOperand::Reg(Gpr::Rbx),
        },
        GprInst::Add {
            width: GprWidth::W64,
            dst: Gpr::Rax,
            src: GprOperand::Reg(Gpr::Rcx),
        },
        GprInst::Sub {
            width: GprWidth::W64,
            dst: Gpr::Rax,
            src: GprOperand::Imm(4),
        },
        GprInst::Cmp {
            width: GprWidth::W64,
            left: Gpr::Rax,
            right: GprOperand::Reg(Gpr::Rdx),
        },
        GprInst::Load {
            width: GprWidth::W64,
            dst: Gpr::R8,
            base: Gpr::Rbp,
            disp: -8,
        },
        GprInst::Store {
            width: GprWidth::W64,
            src: Gpr::R8,
            base: Gpr::Rbp,
            disp: -8,
        },
        GprInst::Ret,
    ];
    let encoded = encode_gpr(&program).unwrap();
    println!(
        "SIGNED32 {:02x?} labels={:?}",
        encoded.bytes, encoded.labels
    );
    assert_eq!(
        encoded.bytes,
        vec![
            0x48, 0x89, 0xd8, // mov rbx, rax
            0x48, 0x01, 0xc8, // add rcx, rax
            0x48, 0x83, 0xe8, 0x04, // sub 4, rax
            0x48, 0x39, 0xd0, // cmp rdx, rax
            0x4c, 0x8b, 0x45, 0xf8, // mov rbp-8, r8
            0x4c, 0x89, 0x45, 0xf8, // mov r8, rbp-8
            0xc3,
        ]
    );
}

#[test]
fn resolves_forward_and_backward_labels() {
    let program = [
        GprInst::Label(Label(0)),
        GprInst::Add {
            width: GprWidth::W64,
            dst: Gpr::Rax,
            src: GprOperand::Imm(1),
        },
        GprInst::Cmp {
            width: GprWidth::W64,
            left: Gpr::Rax,
            right: GprOperand::Imm(3),
        },
        GprInst::Branch {
            condition: Condition::NotEqual,
            target: Label(0),
        },
        GprInst::Ret,
    ];
    let encoded = encode_gpr(&program).unwrap();
    assert_eq!(encoded.labels, vec![(Label(0), 0)]);
    let target = encoded.branch_sites[0].2;
    let disp_offset = encoded.branch_sites[0].1 + 2;
    let next_ip = disp_offset + 4;
    let rel = i32::from_le_bytes(encoded.bytes[disp_offset..next_ip].try_into().unwrap());
    assert_eq!(rel, i32::try_from(target as i64 - next_ip as i64).unwrap());
}

#[test]
fn rejects_missing_labels_and_duplicate_labels() {
    assert_eq!(
        encode_gpr(&[GprInst::Jump { target: Label(7) }]),
        Err(GprError::MissingLabel(7))
    );
    assert_eq!(
        encode_gpr(&[GprInst::Label(Label(1)), GprInst::Label(Label(1)),]),
        Err(GprError::DuplicateLabel(1))
    );
}

#[test]
fn rejects_out_of_range_immediates_and_register_indices() {
    assert_eq!(
        encode_gpr(&[GprInst::Move {
            width: GprWidth::W32,
            dst: Gpr::Rax,
            src: GprOperand::Imm(i64::from(i32::MAX) + 1),
        }]),
        Err(GprError::ImmediateOutOfRange)
    );
    assert_eq!(
        gpr_from_index(16),
        Err(GprError::Unsupported("physical GPR index"))
    );
    assert_eq!(gpr_from_index(0).unwrap(), Gpr::Rax);
    assert_eq!(gpr_from_index(7).unwrap(), Gpr::Rdi);
    assert_eq!(gpr_from_index(15).unwrap(), Gpr::R15);
}

fn att_gp(register: Gpr) -> &'static str {
    match register {
        Gpr::Rax => "%rax",
        Gpr::Rcx => "%rcx",
        Gpr::Rdx => "%rdx",
        Gpr::Rbx => "%rbx",
        Gpr::Rsp => "%rsp",
        Gpr::Rbp => "%rbp",
        Gpr::Rsi => "%rsi",
        Gpr::Rdi => "%rdi",
        Gpr::R8 => "%r8",
        Gpr::R9 => "%r9",
        Gpr::R10 => "%r10",
        Gpr::R11 => "%r11",
        Gpr::R12 => "%r12",
        Gpr::R13 => "%r13",
        Gpr::R14 => "%r14",
        Gpr::R15 => "%r15",
    }
}

fn att_gp32(register: Gpr) -> &'static str {
    match register {
        Gpr::Rax => "%eax",
        Gpr::Rcx => "%ecx",
        Gpr::Rdx => "%edx",
        Gpr::Rbx => "%ebx",
        Gpr::Rsp => "%esp",
        Gpr::Rbp => "%ebp",
        Gpr::Rsi => "%esi",
        Gpr::Rdi => "%edi",
        Gpr::R8 => "%r8d",
        Gpr::R9 => "%r9d",
        Gpr::R10 => "%r10d",
        Gpr::R11 => "%r11d",
        Gpr::R12 => "%r12d",
        Gpr::R13 => "%r13d",
        Gpr::R14 => "%r14d",
        Gpr::R15 => "%r15d",
    }
}

fn att_gp8(register: Gpr) -> &'static str {
    match register {
        Gpr::Rax => "%al",
        Gpr::Rcx => "%cl",
        Gpr::Rdx => "%dl",
        Gpr::Rbx => "%bl",
        Gpr::Rsp => "%spl",
        Gpr::Rbp => "%bpl",
        Gpr::Rsi => "%sil",
        Gpr::Rdi => "%dil",
        Gpr::R8 => "%r8b",
        Gpr::R9 => "%r9b",
        Gpr::R10 => "%r10b",
        Gpr::R11 => "%r11b",
        Gpr::R12 => "%r12b",
        Gpr::R13 => "%r13b",
        Gpr::R14 => "%r14b",
        Gpr::R15 => "%r15b",
    }
}

fn att_gp16(register: Gpr) -> &'static str {
    match register {
        Gpr::Rax => "%ax",
        Gpr::Rcx => "%cx",
        Gpr::Rdx => "%dx",
        Gpr::Rbx => "%bx",
        Gpr::Rsp => "%sp",
        Gpr::Rbp => "%bp",
        Gpr::Rsi => "%si",
        Gpr::Rdi => "%di",
        Gpr::R8 => "%r8w",
        Gpr::R9 => "%r9w",
        Gpr::R10 => "%r10w",
        Gpr::R11 => "%r11w",
        Gpr::R12 => "%r12w",
        Gpr::R13 => "%r13w",
        Gpr::R14 => "%r14w",
        Gpr::R15 => "%r15w",
    }
}

fn att_reg(register: Gpr, width: GprWidth) -> &'static str {
    match width {
        GprWidth::W8 => att_gp8(register),
        GprWidth::W16 => att_gp16(register),
        GprWidth::W32 => att_gp32(register),
        GprWidth::W64 => att_gp(register),
    }
}

fn att_operand(operand: GprOperand, width: GprWidth) -> String {
    match operand {
        GprOperand::Reg(register) => att_reg(register, width).to_string(),
        GprOperand::Imm(imm) => format!("${imm}"),
    }
}

fn att_mnemonic(width: GprWidth) -> &'static str {
    match width {
        GprWidth::W8 => "b",
        GprWidth::W16 => "w",
        GprWidth::W32 => "l",
        GprWidth::W64 => "q",
    }
}

fn att_xmm(register: Xmm) -> String {
    format!("%xmm{}", register.code())
}

fn att_fp_operand(operand: FpOperand) -> String {
    match operand {
        FpOperand::Reg(register) => att_xmm(register),
        FpOperand::Memory { base, disp } => format!("{}({})", disp, att_gp(base)),
    }
}

fn att_mem_operand(disp: i32, base: Gpr) -> String {
    format!("{}({})", disp, att_gp(base))
}

fn att_mem_disp(disp: i32) -> String {
    if disp == 0 {
        String::new()
    } else {
        disp.to_string()
    }
}

fn att_shift(kind: ShiftKind, count: ShiftCount, width: GprWidth, dst: Gpr) -> String {
    let mnemonic = match kind {
        ShiftKind::Left => "shl",
        ShiftKind::RightLogical => "shr",
        ShiftKind::RightArithmetic => "sar",
    };
    let count = match count {
        ShiftCount::Imm(count) => format!("${count}"),
        ShiftCount::Cl => "%cl".to_string(),
    };
    format!(
        "{mnemonic}{} {count}, {}",
        att_mnemonic(width),
        att_reg(dst, width)
    )
}

fn att_instruction(inst: GprInst) -> Option<String> {
    let line = match inst {
        GprInst::Label(label) => format!(".L{}:", label.0),
        GprInst::Move { width, dst, src } => {
            let mnemonic = match (width, src) {
                (GprWidth::W64, GprOperand::Imm(_)) => "movabsq",
                (GprWidth::W64, GprOperand::Reg(_)) => "movq",
                (GprWidth::W32, _) => "movl",
                (GprWidth::W16, _) => "movw",
                (GprWidth::W8, _) => "movb",
            };
            format!(
                "{mnemonic} {}, {}",
                att_operand(src, width),
                att_reg(dst, width)
            )
        }
        GprInst::Add { width, dst, src } => format!(
            "add{} {}, {}",
            att_mnemonic(width),
            att_operand(src, width),
            att_reg(dst, width)
        ),
        GprInst::Sub { width, dst, src } => format!(
            "sub{} {}, {}",
            att_mnemonic(width),
            att_operand(src, width),
            att_reg(dst, width)
        ),
        GprInst::Mul { width, dst, src } => match (width, src) {
            (_, GprOperand::Imm(imm)) => format!(
                "imul{} ${imm}, {}, {}",
                att_mnemonic(width),
                att_reg(dst, width),
                att_reg(dst, width)
            ),
            (_, GprOperand::Reg(src)) => format!(
                "imul{} {}, {}",
                att_mnemonic(width),
                att_reg(src, width),
                att_reg(dst, width)
            ),
        },
        GprInst::And { width, dst, src } => format!(
            "and{} {}, {}",
            att_mnemonic(width),
            att_operand(src, width),
            att_reg(dst, width)
        ),
        GprInst::Or { width, dst, src } => format!(
            "or{} {}, {}",
            att_mnemonic(width),
            att_operand(src, width),
            att_reg(dst, width)
        ),
        GprInst::Xor { width, dst, src } => format!(
            "xor{} {}, {}",
            att_mnemonic(width),
            att_operand(src, width),
            att_reg(dst, width)
        ),
        GprInst::Neg { width, dst } => {
            format!("neg{} {}", att_mnemonic(width), att_reg(dst, width))
        }
        GprInst::Not { width, dst } => {
            format!("not{} {}", att_mnemonic(width), att_reg(dst, width))
        }
        GprInst::Shift {
            width,
            kind,
            count,
            dst,
        } => att_shift(kind, count, width, dst),
        GprInst::VecMove { dst, src, aligned } => {
            let mnemonic = if aligned { "movdqa" } else { "movdqu" };
            match src {
                VecOperand::Reg(src) => {
                    format!("{mnemonic} {}, {}", att_xmm(src), att_xmm(dst))
                }
                VecOperand::Memory { base, disp } => {
                    format!("{mnemonic} {}({}), {}", disp, att_gp(base), att_xmm(dst))
                }
            }
        }
        GprInst::VecStore {
            src,
            base,
            disp,
            aligned,
        } => {
            let mnemonic = if aligned { "movdqa" } else { "movdqu" };
            format!("{mnemonic} {}, {}({})", att_xmm(src), disp, att_gp(base))
        }
        GprInst::VecMoveIndexed {
            dst,
            base,
            index,
            scale,
            disp,
        } => format!(
            "movdqu {}({},{},{}), {}",
            att_mem_disp(disp),
            att_gp(base),
            att_gp(index),
            scale,
            att_xmm(dst)
        ),
        GprInst::VecStoreIndexed {
            src,
            base,
            index,
            scale,
            disp,
        } => format!(
            "movdqu {}, {}({},{},{})",
            att_xmm(src),
            att_mem_disp(disp),
            att_gp(base),
            att_gp(index),
            scale
        ),
        GprInst::UnalignedMove { dst, src } => match src {
            VecOperand::Reg(src) => format!("movups {}, {}", att_xmm(src), att_xmm(dst)),
            VecOperand::Memory { base, disp } => {
                format!("movups {}, {}", att_mem_operand(disp, base), att_xmm(dst))
            }
        },
        GprInst::UnalignedStore { src, base, disp } => {
            format!("movups {}, {}", att_xmm(src), att_mem_operand(disp, base))
        }
        GprInst::VecLaneArith {
            op,
            width,
            dst,
            src,
        } => {
            let mnemonic = match (width, op) {
                (LaneWidth::L8, LaneOp::Add) => "paddb",
                (LaneWidth::L8, LaneOp::Sub) => "psubb",
                (LaneWidth::L16, LaneOp::Add) => "paddw",
                (LaneWidth::L16, LaneOp::Sub) => "psubw",
                (LaneWidth::L32, LaneOp::Add) => "paddd",
                (LaneWidth::L32, LaneOp::Sub) => "psubd",
                (LaneWidth::L64, LaneOp::Add) => "paddq",
                (LaneWidth::L64, LaneOp::Sub) => "psubq",
            };
            format!("{mnemonic} {}, {}", att_xmm(src), att_xmm(dst))
        }
        GprInst::VecShift {
            width,
            kind,
            count,
            dst,
        } => {
            let mnemonic = match (width, kind) {
                (LaneWidth::L16, VecShiftKind::Left) => "psllw",
                (LaneWidth::L16, VecShiftKind::RightLogical) => "psrlw",
                (LaneWidth::L16, VecShiftKind::RightArithmetic) => "psraw",
                (LaneWidth::L32, VecShiftKind::Left) => "pslld",
                (LaneWidth::L32, VecShiftKind::RightLogical) => "psrld",
                (LaneWidth::L32, VecShiftKind::RightArithmetic) => "psrad",
                (LaneWidth::L64, VecShiftKind::Left) => "psllq",
                (LaneWidth::L64, VecShiftKind::RightLogical) => "psrlq",
                (LaneWidth::L64, VecShiftKind::RightArithmetic) => return None,
                (LaneWidth::L8, _) => return None,
            };
            let count = match count {
                VecShiftCount::Imm(count) => format!("${count}"),
                VecShiftCount::Xmm(src) => att_xmm(src),
            };
            format!("{mnemonic} {count}, {}", att_xmm(dst))
        }
        GprInst::VecLogical { op, dst, src } => {
            let mnemonic = match op {
                VecLogicalOp::Xor => "pxor",
                VecLogicalOp::And => "pand",
                VecLogicalOp::Or => "por",
            };
            format!("{mnemonic} {}, {}", att_xmm(src), att_xmm(dst))
        }
        GprInst::VecArith { op, dst, src } => {
            let mnemonic = match op {
                VecArithOp::AddQ => "paddq",
                VecArithOp::SubQ => "psubq",
            };
            format!("{mnemonic} {}, {}", att_xmm(src), att_xmm(dst))
        }
        GprInst::VecShuffle { selector, dst, src } => {
            format!("pshufd ${selector}, {}, {}", att_xmm(src), att_xmm(dst))
        }
        GprInst::VecCompare {
            width,
            kind,
            dst,
            src,
        } => {
            let mnemonic = match (width, kind) {
                (LaneWidth::L8, VecCompareKind::Eq) => "pcmpeqb",
                (LaneWidth::L16, VecCompareKind::Eq) => "pcmpeqw",
                (LaneWidth::L32, VecCompareKind::Eq) => "pcmpeqd",
                (LaneWidth::L8, VecCompareKind::Gt) => "pcmpgtb",
                (LaneWidth::L16, VecCompareKind::Gt) => "pcmpgtw",
                (LaneWidth::L32, VecCompareKind::Gt) => "pcmpgtd",
                (LaneWidth::L64, _) => return None,
            };
            format!("{mnemonic} {}, {}", att_xmm(src), att_xmm(dst))
        }
        GprInst::Cmpsd {
            predicate,
            dst,
            src,
        } => {
            let mnemonic = match predicate {
                CmpsdPredicate::Eq => "cmpeqsd",
                CmpsdPredicate::Lt => "cmpltsd",
                CmpsdPredicate::Le => "cmplesd",
                CmpsdPredicate::Unordered => "cmpunordsd",
                CmpsdPredicate::NotEqual => "cmpneqsd",
                CmpsdPredicate::NotLess => "cmpnltsd",
                CmpsdPredicate::NotLessEqual => "cmpnlesd",
                CmpsdPredicate::Ordered => "cmpordsd",
            };
            format!("{mnemonic} {}, {}", att_fp_operand(src), att_xmm(dst))
        }
        GprInst::FpMove { dst, src } => {
            format!("movsd {}, {}", att_fp_operand(src), att_xmm(dst))
        }
        GprInst::FpStore { src, base, disp } => {
            format!("movsd {}, {}({})", att_xmm(src), disp, att_gp(base))
        }
        GprInst::FpAdd { dst, src } => format!("addsd {}, {}", att_xmm(src), att_xmm(dst)),
        GprInst::FpSub { dst, src } => format!("subsd {}, {}", att_xmm(src), att_xmm(dst)),
        GprInst::FpMul { dst, src } => format!("mulsd {}, {}", att_xmm(src), att_xmm(dst)),
        GprInst::FpDiv { dst, src } => format!("divsd {}, {}", att_xmm(src), att_xmm(dst)),
        GprInst::FpCompare { left, right } => {
            format!("ucomisd {}, {}", att_fp_operand(right), att_xmm(left))
        }
        GprInst::Cmp { width, left, right } => format!(
            "cmp{} {}, {}",
            att_mnemonic(width),
            att_operand(right, width),
            att_reg(left, width)
        ),
        GprInst::Test { width, left, right } => format!(
            "test{} {}, {}",
            att_mnemonic(width),
            att_reg(right, width),
            att_reg(left, width)
        ),
        GprInst::LoadExtend {
            from,
            to,
            sign,
            dst,
            base,
            disp,
        } => {
            let mnemonic = match (from, to, sign) {
                (GprWidth::W8, GprWidth::W32, true) => "movsbl",
                (GprWidth::W16, GprWidth::W32, true) => "movswl",
                (GprWidth::W32, GprWidth::W64, true) => "movslq",
                (GprWidth::W8, GprWidth::W64, true) => "movsbq",
                (GprWidth::W16, GprWidth::W64, true) => "movswq",
                (GprWidth::W8, GprWidth::W32, false) => "movzbl",
                (GprWidth::W16, GprWidth::W32, false) => "movzwl",
                (GprWidth::W8, GprWidth::W64, false) => "movzbq",
                (GprWidth::W16, GprWidth::W64, false) => "movzwq",
                _ => return None,
            };
            format!(
                "{mnemonic} {}({}), {}",
                disp,
                att_gp(base),
                att_reg(dst, to)
            )
        }
        GprInst::Load {
            width,
            dst,
            base,
            disp,
        } => match width {
            GprWidth::W8 => format!("movzbl {}({}), {}", disp, att_gp(base), att_gp32(dst)),
            GprWidth::W16 => format!("movzwl {}({}), {}", disp, att_gp(base), att_gp32(dst)),
            GprWidth::W32 | GprWidth::W64 => format!(
                "mov{} {}({}), {}",
                att_mnemonic(width),
                disp,
                att_gp(base),
                att_reg(dst, width)
            ),
        },
        GprInst::Store {
            width,
            src,
            base,
            disp,
        } => format!(
            "mov{} {}, {}({})",
            att_mnemonic(width),
            att_reg(src, width),
            disp,
            att_gp(base)
        ),
        GprInst::LoadIndexed {
            width,
            dst,
            base,
            index,
            scale,
            disp,
        } => {
            let mnemonic = match width {
                GprWidth::W8 => "movzbl",
                GprWidth::W16 => "movzwl",
                GprWidth::W32 => "movl",
                GprWidth::W64 => "movq",
            };
            let dst = match width {
                GprWidth::W8 | GprWidth::W16 => att_gp32(dst),
                _ => att_reg(dst, width),
            };
            format!(
                "{mnemonic} {}({},{},{}), {dst}",
                att_mem_disp(disp),
                att_gp(base),
                att_gp(index),
                scale
            )
        }
        GprInst::StoreIndexed {
            width,
            src,
            base,
            index,
            scale,
            disp,
        } => format!(
            "mov{} {}, {}({},{},{})",
            att_mnemonic(width),
            att_reg(src, width),
            att_mem_disp(disp),
            att_gp(base),
            att_gp(index),
            scale
        ),
        GprInst::FrameEnter { frame_size } => {
            format!("pushq %rbp\nmovq %rsp, %rbp\nsubq ${frame_size}, %rsp")
        }
        GprInst::FrameLeave => "movq %rbp, %rsp\npopq %rbp".to_string(),
        GprInst::Call(target) => match target {
            CallTarget::Reg(register) => format!("call *{}", att_gp(register)),
            CallTarget::Addr { base, disp } => {
                format!("call *{}({})", att_mem_disp(disp), att_gp(base))
            }
            CallTarget::Index {
                base,
                index,
                scale,
                disp,
            } => format!(
                "call *{}({},{},{})",
                att_mem_disp(disp),
                att_gp(base),
                att_gp(index),
                scale
            ),
        },
        // The Air contract is a `rel32` branch, while the assembler picks the
        // shortest form for a nearby local label. Spell out the long opcode
        // and let the assembler compute the displacement, so the fixture still
        // checks the fixup target that was chosen.
        GprInst::Branch { condition, target } => {
            let second = 0x80 | (condition as u8);
            format!(".byte 0x0f, {second:#04x}\n.long .L{} - . - 4", target.0)
        }
        GprInst::Jump { target } => format!(".byte 0xe9\n.long .L{} - . - 4", target.0),
        GprInst::Ret => "ret".to_string(),
        // A slow exit targets a host path, not a program label, so the generic
        // fixture listing does not name it.
        GprInst::RawDivide {
            width,
            signed,
            divisor,
        } => format!(
            "{}{} {}",
            if signed { "idiv" } else { "div" },
            att_mnemonic(width),
            att_reg(divisor, width)
        ),
        GprInst::SignExtendRax { width } => match width {
            GprWidth::W32 => "cdq".to_string(),
            GprWidth::W64 => "cqo".to_string(),
            GprWidth::W8 | GprWidth::W16 => return None,
        },
        GprInst::Push(register) => format!("pushq {}", att_gp(register)),
        GprInst::Pop(register) => format!("popq {}", att_gp(register)),
        GprInst::SlowExit(_) => return None,
        // A divide expands to several instructions plus a synthetic local
        // label; its byte contract is pinned by a dedicated test instead.
        GprInst::Divide { .. } => return None,
    };
    Some(line)
}

/// A fresh directory that removes its small assembly inputs on drop.
struct AssembleDir {
    path: PathBuf,
}

impl AssembleDir {
    fn create() -> Self {
        let parent = std::env::temp_dir();
        for attempt in 0..8u32 {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or(0);
            let path = parent.join(format!(
                "jsc-rs-air-gpr-{}-{nanos}-{attempt}",
                std::process::id()
            ));
            match std::fs::create_dir(&path) {
                Ok(()) => return Self { path },
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => panic!("a temporary directory is required: {error}"),
            }
        }
        panic!("a fresh temporary directory was not created");
    }

    fn join(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }
}

impl Drop for AssembleDir {
    fn drop(&mut self) {
        for name in ["gpr.s", "gpr.o", "gpr.bin"] {
            let path = self.path.join(name);
            if let Err(error) = std::fs::remove_file(&path)
                && error.kind() != std::io::ErrorKind::NotFound
                && !std::thread::panicking()
            {
                panic!("could not remove test file {name}: {error}");
            }
        }
        if let Err(error) = std::fs::remove_dir(&self.path)
            && error.kind() != std::io::ErrorKind::NotFound
            && !std::thread::panicking()
        {
            panic!("could not remove the test directory: {error}");
        }
    }
}

fn assemble(lines: &[String]) -> Vec<u8> {
    let dir = AssembleDir::create();
    let source = dir.join("gpr.s");
    let object = dir.join("gpr.o");
    let binary = dir.join("gpr.bin");
    let mut text = String::from(".text\n");
    for line in lines {
        text.push_str(line);
        text.push('\n');
    }
    std::fs::write(&source, text).expect("the fixture listing must be written");
    let assembled = std::process::Command::new("as")
        .arg("--64")
        .arg("-o")
        .arg(&object)
        .arg(&source)
        .output()
        .expect("as --64 is required to check the Air GPR encodings");
    assert!(
        assembled.status.success(),
        "as --64 failed: {}",
        String::from_utf8_lossy(&assembled.stderr)
            .chars()
            .take(400)
            .collect::<String>()
    );
    let copied = std::process::Command::new("objcopy")
        .args(["-O", "binary", "-j", ".text"])
        .arg(&object)
        .arg(&binary)
        .output()
        .expect("objcopy is required to check the Air GPR encodings");
    assert!(
        copied.status.success(),
        "objcopy failed: {}",
        String::from_utf8_lossy(&copied.stderr)
            .chars()
            .take(400)
            .collect::<String>()
    );
    std::fs::read(&binary).expect("objcopy output must be readable")
}

fn fixture_program() -> Vec<GprInst> {
    vec![
        GprInst::Move {
            width: GprWidth::W64,
            dst: Gpr::Rax,
            src: GprOperand::Reg(Gpr::Rbx),
        },
        GprInst::Move {
            width: GprWidth::W64,
            dst: Gpr::R10,
            src: GprOperand::Imm(7),
        },
        GprInst::Move {
            width: GprWidth::W32,
            dst: Gpr::Rdx,
            src: GprOperand::Reg(Gpr::Rcx),
        },
        GprInst::Add {
            width: GprWidth::W64,
            dst: Gpr::Rax,
            src: GprOperand::Reg(Gpr::Rcx),
        },
        GprInst::Add {
            width: GprWidth::W32,
            dst: Gpr::Rdx,
            src: GprOperand::Imm(9),
        },
        GprInst::Sub {
            width: GprWidth::W64,
            dst: Gpr::Rax,
            src: GprOperand::Imm(4),
        },
        GprInst::Sub {
            width: GprWidth::W32,
            dst: Gpr::Rdx,
            src: GprOperand::Reg(Gpr::Rbx),
        },
        GprInst::Cmp {
            width: GprWidth::W64,
            left: Gpr::Rax,
            right: GprOperand::Reg(Gpr::Rdx),
        },
        GprInst::Cmp {
            width: GprWidth::W32,
            left: Gpr::Rdx,
            right: GprOperand::Imm(3),
        },
        GprInst::Test {
            width: GprWidth::W64,
            left: Gpr::Rbx,
            right: Gpr::Rcx,
        },
        GprInst::Test {
            width: GprWidth::W32,
            left: Gpr::Rdx,
            right: Gpr::R8,
        },
        GprInst::Mul {
            width: GprWidth::W64,
            dst: Gpr::Rax,
            src: GprOperand::Reg(Gpr::Rbx),
        },
        GprInst::Mul {
            width: GprWidth::W32,
            dst: Gpr::Rdx,
            src: GprOperand::Imm(3),
        },
        GprInst::And {
            width: GprWidth::W64,
            dst: Gpr::Rax,
            src: GprOperand::Reg(Gpr::Rcx),
        },
        GprInst::And {
            width: GprWidth::W32,
            dst: Gpr::Rdx,
            src: GprOperand::Imm(0x0f),
        },
        GprInst::Or {
            width: GprWidth::W64,
            dst: Gpr::Rax,
            src: GprOperand::Imm(-2),
        },
        GprInst::Or {
            width: GprWidth::W32,
            dst: Gpr::Rdx,
            src: GprOperand::Reg(Gpr::Rbx),
        },
        GprInst::Xor {
            width: GprWidth::W64,
            dst: Gpr::Rax,
            src: GprOperand::Imm(5),
        },
        GprInst::Xor {
            width: GprWidth::W32,
            dst: Gpr::Rdx,
            src: GprOperand::Reg(Gpr::Rcx),
        },
        GprInst::Neg {
            width: GprWidth::W64,
            dst: Gpr::R9,
        },
        GprInst::Neg {
            width: GprWidth::W32,
            dst: Gpr::R10,
        },
        GprInst::Not {
            width: GprWidth::W64,
            dst: Gpr::R11,
        },
        GprInst::Not {
            width: GprWidth::W32,
            dst: Gpr::R12,
        },
        GprInst::Shift {
            width: GprWidth::W64,
            kind: ShiftKind::Left,
            count: ShiftCount::Imm(3),
            dst: Gpr::Rax,
        },
        GprInst::Shift {
            width: GprWidth::W64,
            kind: ShiftKind::RightLogical,
            count: ShiftCount::Cl,
            dst: Gpr::Rbx,
        },
        GprInst::Shift {
            width: GprWidth::W64,
            kind: ShiftKind::RightArithmetic,
            count: ShiftCount::Imm(1),
            dst: Gpr::Rcx,
        },
        GprInst::Shift {
            width: GprWidth::W32,
            kind: ShiftKind::Left,
            count: ShiftCount::Imm(31),
            dst: Gpr::Rdx,
        },
        GprInst::Shift {
            width: GprWidth::W32,
            kind: ShiftKind::RightLogical,
            count: ShiftCount::Cl,
            dst: Gpr::Rsi,
        },
        GprInst::Shift {
            width: GprWidth::W32,
            kind: ShiftKind::RightArithmetic,
            count: ShiftCount::Imm(2),
            dst: Gpr::Rdi,
        },
        GprInst::Load {
            width: GprWidth::W64,
            dst: Gpr::R8,
            base: Gpr::Rbp,
            disp: -8,
        },
        GprInst::Store {
            width: GprWidth::W64,
            src: Gpr::R8,
            base: Gpr::Rbp,
            disp: -16,
        },
        GprInst::Load {
            width: GprWidth::W32,
            dst: Gpr::R9,
            base: Gpr::Rbp,
            disp: -24,
        },
        GprInst::Store {
            width: GprWidth::W32,
            src: Gpr::R9,
            base: Gpr::Rbp,
            disp: -28,
        },
        GprInst::Load {
            width: GprWidth::W8,
            dst: Gpr::R15,
            base: Gpr::R13,
            disp: -3,
        },
        GprInst::Store {
            width: GprWidth::W8,
            src: Gpr::R9,
            base: Gpr::Rbp,
            disp: -5,
        },
        GprInst::Load {
            width: GprWidth::W16,
            dst: Gpr::R10,
            base: Gpr::R12,
            disp: 4,
        },
        GprInst::Store {
            width: GprWidth::W16,
            src: Gpr::R11,
            base: Gpr::Rsp,
            disp: 8,
        },
        GprInst::LoadIndexed {
            width: GprWidth::W64,
            dst: Gpr::R8,
            base: Gpr::Rax,
            index: Gpr::Rcx,
            scale: 8,
            disp: 16,
        },
        GprInst::StoreIndexed {
            width: GprWidth::W32,
            src: Gpr::R9,
            base: Gpr::R13,
            index: Gpr::R14,
            scale: 2,
            disp: -4,
        },
        GprInst::LoadIndexed {
            width: GprWidth::W8,
            dst: Gpr::R10,
            base: Gpr::Rbp,
            index: Gpr::R15,
            scale: 4,
            disp: 0,
        },
        GprInst::LoadIndexed {
            width: GprWidth::W16,
            dst: Gpr::R11,
            base: Gpr::R12,
            index: Gpr::Rbx,
            scale: 1,
            disp: 2,
        },
        GprInst::FpMove {
            dst: Xmm::Xmm0,
            src: FpOperand::Reg(Xmm::Xmm1),
        },
        GprInst::FpMove {
            dst: Xmm::Xmm2,
            src: FpOperand::Memory {
                base: Gpr::Rbp,
                disp: -8,
            },
        },
        GprInst::FpStore {
            src: Xmm::Xmm2,
            base: Gpr::Rbp,
            disp: -16,
        },
        GprInst::FpAdd {
            dst: Xmm::Xmm0,
            src: Xmm::Xmm2,
        },
        GprInst::FpSub {
            dst: Xmm::Xmm9,
            src: Xmm::Xmm10,
        },
        GprInst::FpMul {
            dst: Xmm::Xmm11,
            src: Xmm::Xmm12,
        },
        GprInst::FpDiv {
            dst: Xmm::Xmm13,
            src: Xmm::Xmm14,
        },
        GprInst::FpCompare {
            left: Xmm::Xmm0,
            right: FpOperand::Reg(Xmm::Xmm1),
        },
        GprInst::FpCompare {
            left: Xmm::Xmm9,
            right: FpOperand::Memory {
                base: Gpr::Rbp,
                disp: -24,
            },
        },
        GprInst::VecMove {
            dst: Xmm::Xmm0,
            src: VecOperand::Reg(Xmm::Xmm1),
            aligned: true,
        },
        GprInst::VecMove {
            dst: Xmm::Xmm9,
            src: VecOperand::Memory {
                base: Gpr::Rbp,
                disp: -32,
            },
            aligned: false,
        },
        GprInst::VecStore {
            src: Xmm::Xmm10,
            base: Gpr::Rbp,
            disp: -48,
            aligned: true,
        },
        GprInst::VecLogical {
            op: VecLogicalOp::Xor,
            dst: Xmm::Xmm2,
            src: Xmm::Xmm3,
        },
        GprInst::VecLogical {
            op: VecLogicalOp::And,
            dst: Xmm::Xmm11,
            src: Xmm::Xmm12,
        },
        GprInst::VecLogical {
            op: VecLogicalOp::Or,
            dst: Xmm::Xmm13,
            src: Xmm::Xmm14,
        },
        GprInst::VecArith {
            op: VecArithOp::AddQ,
            dst: Xmm::Xmm4,
            src: Xmm::Xmm5,
        },
        GprInst::VecArith {
            op: VecArithOp::SubQ,
            dst: Xmm::Xmm6,
            src: Xmm::Xmm7,
        },
        GprInst::LoadExtend {
            from: GprWidth::W8,
            to: GprWidth::W32,
            sign: true,
            dst: Gpr::R8,
            base: Gpr::Rbp,
            disp: -1,
        },
        GprInst::LoadExtend {
            from: GprWidth::W16,
            to: GprWidth::W64,
            sign: true,
            dst: Gpr::R9,
            base: Gpr::Rbp,
            disp: -2,
        },
        GprInst::LoadExtend {
            from: GprWidth::W32,
            to: GprWidth::W64,
            sign: true,
            dst: Gpr::R10,
            base: Gpr::Rbp,
            disp: -4,
        },
        GprInst::LoadExtend {
            from: GprWidth::W8,
            to: GprWidth::W64,
            sign: false,
            dst: Gpr::R11,
            base: Gpr::Rbp,
            disp: -3,
        },
        GprInst::LoadExtend {
            from: GprWidth::W16,
            to: GprWidth::W32,
            sign: false,
            dst: Gpr::R12,
            base: Gpr::Rbp,
            disp: -6,
        },
        GprInst::LoadExtend {
            from: GprWidth::W8,
            to: GprWidth::W64,
            sign: true,
            dst: Gpr::R13,
            base: Gpr::Rbp,
            disp: -5,
        },
        GprInst::VecMoveIndexed {
            dst: Xmm::Xmm1,
            base: Gpr::Rax,
            index: Gpr::Rcx,
            scale: 8,
            disp: 16,
        },
        GprInst::VecStoreIndexed {
            src: Xmm::Xmm2,
            base: Gpr::R13,
            index: Gpr::R14,
            scale: 4,
            disp: -16,
        },
        GprInst::UnalignedMove {
            dst: Xmm::Xmm3,
            src: VecOperand::Reg(Xmm::Xmm4),
        },
        GprInst::UnalignedMove {
            dst: Xmm::Xmm5,
            src: VecOperand::Memory {
                base: Gpr::Rbp,
                disp: -64,
            },
        },
        GprInst::UnalignedStore {
            src: Xmm::Xmm6,
            base: Gpr::Rbp,
            disp: -80,
        },
        GprInst::VecLaneArith {
            op: LaneOp::Add,
            width: LaneWidth::L8,
            dst: Xmm::Xmm7,
            src: Xmm::Xmm8,
        },
        GprInst::VecLaneArith {
            op: LaneOp::Sub,
            width: LaneWidth::L16,
            dst: Xmm::Xmm9,
            src: Xmm::Xmm10,
        },
        GprInst::VecLaneArith {
            op: LaneOp::Add,
            width: LaneWidth::L32,
            dst: Xmm::Xmm11,
            src: Xmm::Xmm12,
        },
        GprInst::VecLaneArith {
            op: LaneOp::Sub,
            width: LaneWidth::L64,
            dst: Xmm::Xmm13,
            src: Xmm::Xmm14,
        },
        GprInst::VecShift {
            width: LaneWidth::L16,
            kind: VecShiftKind::Left,
            count: VecShiftCount::Imm(3),
            dst: Xmm::Xmm0,
        },
        GprInst::VecShift {
            width: LaneWidth::L32,
            kind: VecShiftKind::RightLogical,
            count: VecShiftCount::Imm(4),
            dst: Xmm::Xmm1,
        },
        GprInst::VecShift {
            width: LaneWidth::L32,
            kind: VecShiftKind::RightArithmetic,
            count: VecShiftCount::Xmm(Xmm::Xmm2),
            dst: Xmm::Xmm3,
        },
        GprInst::VecShift {
            width: LaneWidth::L64,
            kind: VecShiftKind::Left,
            count: VecShiftCount::Xmm(Xmm::Xmm4),
            dst: Xmm::Xmm5,
        },
        GprInst::VecShuffle {
            selector: 0x1b,
            dst: Xmm::Xmm0,
            src: Xmm::Xmm1,
        },
        GprInst::VecCompare {
            width: LaneWidth::L8,
            kind: VecCompareKind::Eq,
            dst: Xmm::Xmm2,
            src: Xmm::Xmm3,
        },
        GprInst::VecCompare {
            width: LaneWidth::L16,
            kind: VecCompareKind::Gt,
            dst: Xmm::Xmm4,
            src: Xmm::Xmm5,
        },
        GprInst::VecCompare {
            width: LaneWidth::L32,
            kind: VecCompareKind::Eq,
            dst: Xmm::Xmm6,
            src: Xmm::Xmm7,
        },
        GprInst::Cmpsd {
            predicate: CmpsdPredicate::Eq,
            dst: Xmm::Xmm8,
            src: FpOperand::Reg(Xmm::Xmm9),
        },
        GprInst::Cmpsd {
            predicate: CmpsdPredicate::Unordered,
            dst: Xmm::Xmm10,
            src: FpOperand::Memory {
                base: Gpr::Rbp,
                disp: -96,
            },
        },
        GprInst::FrameEnter { frame_size: 32 },
        GprInst::FrameLeave,
        GprInst::Call(CallTarget::Reg(Gpr::R11)),
        GprInst::Call(CallTarget::Addr {
            base: Gpr::Rax,
            disp: 8,
        }),
        GprInst::Call(CallTarget::Addr {
            base: Gpr::R12,
            disp: 0,
        }),
        GprInst::Call(CallTarget::Addr {
            base: Gpr::Rbp,
            disp: 0,
        }),
        GprInst::Call(CallTarget::Index {
            base: Gpr::Rax,
            index: Gpr::Rcx,
            scale: 4,
            disp: 4,
        }),
        GprInst::Call(CallTarget::Index {
            base: Gpr::R13,
            index: Gpr::R14,
            scale: 8,
            disp: -8,
        }),
        GprInst::Label(Label(0)),
        GprInst::Add {
            width: GprWidth::W64,
            dst: Gpr::Rax,
            src: GprOperand::Imm(1),
        },
        GprInst::Cmp {
            width: GprWidth::W64,
            left: Gpr::Rax,
            right: GprOperand::Imm(3),
        },
        GprInst::Branch {
            condition: Condition::NotEqual,
            target: Label(0),
        },
        GprInst::Jump { target: Label(1) },
        GprInst::Label(Label(1)),
        GprInst::Ret,
    ]
}

#[test]
fn encoded_program_matches_the_local_assembler() {
    let program = fixture_program();
    let encoded = encode_gpr(&program).unwrap();
    let lines: Vec<String> = program
        .iter()
        .map(|inst| att_instruction(*inst).expect("every fixture instruction has a listing"))
        .collect();
    let assembled = assemble(&lines);
    assert_eq!(
        encoded.bytes, assembled,
        "encoded {:02x?}\nassembled {:02x?}",
        encoded.bytes, assembled
    );
    assert!(
        encoded
            .branch_sites
            .iter()
            .all(|(label, _, target)| encoded.labels.contains(&(*label, *target)))
    );
}

#[test]
fn fixture_directory_is_outside_the_source_tree() {
    let dir = AssembleDir::create();
    assert!(!Path::new(&dir.path).starts_with(env!("CARGO_MANIFEST_DIR")));
}

#[test]
fn frame_enter_and_leave_encode_the_expected_bytes() {
    let program = [
        frame_enter(32).unwrap(),
        GprInst::Ret,
        frame_leave(),
        GprInst::Ret,
    ];
    let encoded = encode_gpr(&program).unwrap();
    println!(
        "SIGNED32 {:02x?} labels={:?}",
        encoded.bytes, encoded.labels
    );
    assert_eq!(
        encoded.bytes,
        vec![
            0x55, // push rbp
            0x48, 0x89, 0xe5, // mov rbp, rsp
            0x48, 0x83, 0xec, 0x20, // sub 32, rsp
            0xc3, // ret
            0x48, 0x89, 0xec, // mov rsp, rbp
            0x5d, // pop rbp
            0xc3,
        ]
    );
    assert_eq!(
        frame_enter(0).unwrap(),
        GprInst::FrameEnter { frame_size: 0 }
    );
    assert_eq!(frame_enter(8), Err(GprError::UnalignedFrame(8)));
    let too_large = u32::MAX - 15;
    assert_eq!(
        frame_enter(too_large),
        Err(GprError::FrameOutOfRange(too_large))
    );
    assert_eq!(frame_leave(), GprInst::FrameLeave);
}

#[test]
fn frame_plan_accesses_become_spill_loads_and_reloads() {
    use crate::air::{
        AllocateOptions, Block, Code, StackAccess, allocate, layout_frame, plan_callee_saves,
        rewrite_spills,
    };
    let code = Code::new([Block::new([], [])]);
    let options = AllocateOptions::default();
    let allocation = allocate(&code, &options).unwrap();
    let rewrite = rewrite_spills(&code, &options, &allocation).unwrap();
    let callee = plan_callee_saves(&code, &allocation, &rewrite).unwrap();
    let plan = layout_frame(
        &allocation,
        &callee,
        &[StackAccess::call_arg(0, 8), StackAccess::call_arg(8, 4)],
        false,
    )
    .unwrap();
    let (enter, leave) = frame_code(&plan).unwrap();
    assert_eq!(enter, GprInst::FrameEnter { frame_size: 16 });
    assert_eq!(leave, GprInst::FrameLeave);
    let first = stack_address(&plan, 0).unwrap();
    let second = stack_address(&plan, 1).unwrap();
    assert_eq!(first.offset_from_fp, -16);
    assert_eq!(second.offset_from_fp, -8);
    assert_eq!(
        stack_load(GprWidth::W64, Gpr::Rax, first),
        GprInst::Load {
            width: GprWidth::W64,
            dst: Gpr::Rax,
            base: Gpr::Rbp,
            disp: -16,
        }
    );
    assert_eq!(
        stack_store(GprWidth::W32, Gpr::Rcx, second),
        GprInst::Store {
            width: GprWidth::W32,
            src: Gpr::Rcx,
            base: Gpr::Rbp,
            disp: -8,
        }
    );
    assert_eq!(stack_address(&plan, 2), Err(GprError::MissingAccess(2)));
}

#[test]
fn call_targets_encode_register_memory_and_index_forms() {
    let program = [
        GprInst::Call(CallTarget::Reg(Gpr::R11)),
        GprInst::Call(CallTarget::Addr {
            base: Gpr::Rax,
            disp: 8,
        }),
        GprInst::Call(CallTarget::Addr {
            base: Gpr::R12,
            disp: 0,
        }),
        GprInst::Call(CallTarget::Addr {
            base: Gpr::Rbp,
            disp: 0,
        }),
        GprInst::Call(CallTarget::Index {
            base: Gpr::Rax,
            index: Gpr::Rcx,
            scale: 4,
            disp: 4,
        }),
        GprInst::Call(CallTarget::Index {
            base: Gpr::R13,
            index: Gpr::R14,
            scale: 8,
            disp: -8,
        }),
    ];
    let encoded = encode_gpr(&program).unwrap();
    println!(
        "SIGNED32 {:02x?} labels={:?}",
        encoded.bytes, encoded.labels
    );
    assert_eq!(
        encoded.bytes,
        vec![
            0x41, 0xff, 0xd3, // call r11
            0xff, 0x50, 0x08, // call [rax+8]
            0x41, 0xff, 0x14, 0x24, // call [r12]
            0xff, 0x55, 0x00, // call [rbp]
            0xff, 0x54, 0x88, 0x04, // call [rax+rcx*4+4]
            0x43, 0xff, 0x54, 0xf5, 0xf8, // call [r13+r14*8-8]
        ]
    );
    assert_eq!(
        encode_gpr(&[GprInst::Call(CallTarget::Index {
            base: Gpr::Rax,
            index: Gpr::Rsp,
            scale: 1,
            disp: 0,
        })]),
        Err(GprError::Address(AddressError::IndexRegister))
    );
    assert_eq!(
        encode_gpr(&[GprInst::Call(CallTarget::Index {
            base: Gpr::Rax,
            index: Gpr::Rcx,
            scale: 3,
            disp: 0,
        })]),
        Err(GprError::Address(AddressError::Scale { scale: 3 }))
    );
}

#[test]
fn placed_callees_become_call_instructions_or_explicit_refusals() {
    use crate::air::{CCallee, Tmp};
    let register = CCallee::Tmp {
        tmp: Tmp::gp(11),
        width: 8,
    };
    assert_eq!(
        call_inst(register),
        Ok(GprInst::Call(CallTarget::Reg(Gpr::R11)))
    );
    assert_eq!(
        call_inst(CCallee::Addr {
            base: Tmp::gp(7),
            offset: -16,
        }),
        Ok(GprInst::Call(CallTarget::Addr {
            base: Gpr::Rdi,
            disp: -16,
        }))
    );
    assert_eq!(
        call_inst(CCallee::Index {
            base: Tmp::gp(8),
            index: Tmp::gp(9),
            scale: 4,
            offset: 8,
        }),
        Ok(GprInst::Call(CallTarget::Index {
            base: Gpr::R8,
            index: Gpr::R9,
            scale: 4,
            disp: 8,
        }))
    );
    assert_eq!(
        call_inst(CCallee::BigImm { value: 1 }),
        Err(GprError::Unsupported("callee form"))
    );
    assert_eq!(
        call_inst(CCallee::Tmp {
            tmp: Tmp::fp(0),
            width: 8,
        }),
        Err(GprError::Unsupported("callee bank"))
    );
    assert_eq!(
        call_inst(CCallee::Tmp {
            tmp: Tmp::gp(0),
            width: 4,
        }),
        Err(GprError::Unsupported("callee width"))
    );
    assert_eq!(
        call_inst(CCallee::Index {
            base: Tmp::gp(0),
            index: Tmp::gp(4),
            scale: 1,
            offset: 0,
        }),
        Err(GprError::Address(AddressError::IndexRegister))
    );
    assert_eq!(
        call_inst(CCallee::Index {
            base: Tmp::gp(0),
            index: Tmp::gp(1),
            scale: 3,
            offset: 0,
        }),
        Err(GprError::Address(AddressError::Scale { scale: 3 }))
    );
    assert_eq!(
        call_inst(CCallee::Addr {
            base: Tmp::gp(0),
            offset: i64::from(i32::MAX) + 1,
        }),
        Err(GprError::ImmediateOutOfRange)
    );
}

#[test]
fn lowered_loop_result_matches_the_bounded_model_and_label_offsets() {
    let program = [
        GprInst::Move {
            width: GprWidth::W64,
            dst: Gpr::Rax,
            src: GprOperand::Imm(0),
        },
        GprInst::Move {
            width: GprWidth::W64,
            dst: Gpr::Rcx,
            src: GprOperand::Imm(1),
        },
        GprInst::Label(Label(0)),
        GprInst::Add {
            width: GprWidth::W64,
            dst: Gpr::Rax,
            src: GprOperand::Reg(Gpr::Rcx),
        },
        GprInst::Add {
            width: GprWidth::W64,
            dst: Gpr::Rcx,
            src: GprOperand::Imm(1),
        },
        GprInst::Cmp {
            width: GprWidth::W64,
            left: Gpr::Rcx,
            right: GprOperand::Imm(5),
        },
        GprInst::Branch {
            condition: Condition::NotEqual,
            target: Label(0),
        },
        GprInst::Ret,
    ];
    let mut machine = Machine::default();
    machine.execute(&program).unwrap();
    assert!(machine.returned);
    assert_eq!(machine.register(Gpr::Rax), 10);
    assert_eq!(machine.register(Gpr::Rcx), 5);

    let encoded = encode_gpr(&program).unwrap();
    let label_offset = encoded
        .labels
        .iter()
        .find(|(label, _)| *label == Label(0))
        .map(|(_, offset)| *offset)
        .unwrap();
    let prefix = encode_gpr(&program[..2]).unwrap();
    assert_eq!(label_offset, prefix.bytes.len());
    let (_, branch_offset, target) = encoded.branch_sites[0];
    assert_eq!(target, label_offset);
    let next_ip = branch_offset + 6;
    let rel = i32::from_le_bytes(
        encoded.bytes[branch_offset + 2..next_ip]
            .try_into()
            .unwrap(),
    );
    assert_eq!(i64::from(rel), label_offset as i64 - next_ip as i64);
}

#[test]
fn allocated_procedure_resolves_colors_and_spills_through_the_frame() {
    use crate::air::{
        AllocateOptions, BankBudget, Block, Code, FramePlan, Inst, Mention, Role, allocate,
    };
    let a = crate::air::Tmp::gp(10);
    let b = crate::air::Tmp::gp(11);
    let code = Code::new([Block::new(
        [
            Inst::mentions([Mention::new(a, Role::Def)]),
            Inst::mentions([Mention::new(b, Role::Def)]),
            Inst::mentions([Mention::new(a, Role::Use)]),
            Inst::mentions([Mention::new(b, Role::Use)]),
        ],
        [],
    )]);
    let options = AllocateOptions {
        gp: BankBudget {
            palette: vec![0],
            widths: [(a, 8), (b, 8)].into(),
            ..BankBudget::default()
        },
        ..AllocateOptions::default()
    };
    let allocation = allocate(&code, &options).unwrap();
    let a_place = resolve_tmp(a, &allocation).unwrap();
    let b_place = resolve_tmp(b, &allocation).unwrap();
    let (reg_place, stack_place) = match (a_place, b_place) {
        (reg @ Place::Reg(_), stack @ Place::Stack { .. })
        | (stack @ Place::Stack { .. }, reg @ Place::Reg(_)) => (reg, stack),
        _ => panic!("one of two interfering temporaries must spill"),
    };
    let Place::Reg(register) = reg_place else {
        unreachable!()
    };
    let Place::Stack { disp, byte_size } = stack_place else {
        unreachable!()
    };
    assert_eq!(byte_size, 8);
    assert!(disp < 0);

    let frame = FramePlan {
        local_frame_size: 16,
        call_arg_area: 0,
        frame_size: 16,
        uses_simd: false,
        regions: Vec::new(),
        accesses: Vec::new(),
    };
    let insts = [
        AllocatedInst::Move {
            width: GprWidth::W64,
            dst: reg_place,
            src: Place::Imm(7),
        },
        AllocatedInst::Move {
            width: GprWidth::W64,
            dst: stack_place,
            src: reg_place,
        },
        AllocatedInst::Move {
            width: GprWidth::W64,
            dst: reg_place,
            src: Place::Imm(0),
        },
        AllocatedInst::Move {
            width: GprWidth::W64,
            dst: reg_place,
            src: stack_place,
        },
        AllocatedInst::Return,
    ];
    let lowered = lower_procedure(&insts, Some(&frame)).unwrap();
    assert!(matches!(lowered.first(), Some(GprInst::FrameEnter { .. })));
    assert!(matches!(
        lowered.as_slice(),
        [.., GprInst::FrameLeave, GprInst::Ret]
    ));
    let mut machine = Machine::default();
    machine.execute(&lowered).unwrap();
    assert_eq!(machine.register(register), 7);
    let mut partial = Machine::default();
    partial.execute(&lowered[..lowered.len() - 2]).unwrap();
    let address = partial.regs[Gpr::Rbp.code() as usize] as i64 + i64::from(disp);
    assert_eq!(partial.memory.get(&address), Some(&7));
    let encoded = encode_gpr(&lowered).unwrap();
    assert!(!encoded.bytes.is_empty());
    assert!(encoded.labels.is_empty());
}

#[test]
fn allocated_procedure_refuses_forms_the_hardware_cannot_encode() {
    let stack = Place::Stack {
        disp: -8,
        byte_size: 8,
    };
    assert_eq!(
        lower_procedure(
            &[AllocatedInst::Move {
                width: GprWidth::W64,
                dst: Place::Imm(1),
                src: Place::Imm(2),
            }],
            None,
        ),
        Err(ProcedureError::ImmediateDestination)
    );
    assert_eq!(
        lower_procedure(
            &[AllocatedInst::Move {
                width: GprWidth::W64,
                dst: stack,
                src: stack,
            }],
            None,
        ),
        Err(ProcedureError::MemoryToMemory)
    );
    assert_eq!(
        lower_procedure(
            &[AllocatedInst::Move {
                width: GprWidth::W64,
                dst: stack,
                src: Place::Imm(1),
            }],
            None,
        ),
        Err(ProcedureError::ImmediateStore)
    );
    assert_eq!(
        lower_procedure(
            &[AllocatedInst::Add {
                width: GprWidth::W64,
                dst: stack,
                src: Place::Imm(1),
            }],
            None,
        ),
        Err(ProcedureError::MemoryOperand)
    );
    assert_eq!(
        lower_procedure(
            &[AllocatedInst::Add {
                width: GprWidth::W64,
                dst: Place::Reg(Gpr::Rax),
                src: stack,
            }],
            None,
        ),
        Err(ProcedureError::MemoryOperand)
    );
    assert_eq!(
        lower_procedure(
            &[AllocatedInst::Move {
                width: GprWidth::W64,
                dst: Place::Reg(Gpr::Rax),
                src: Place::Stack {
                    disp: -8,
                    byte_size: 4,
                },
            }],
            None,
        ),
        Err(ProcedureError::SlotTooSmall {
            width: 8,
            byte_size: 4,
        })
    );
}

#[test]
fn slow_exits_stay_unlinked_until_the_host_links_them() {
    let program = [GprInst::SlowExit(SlowExit::Int32Overflow), GprInst::Ret];
    let mut encoded = encode_gpr(&program).unwrap();
    assert_eq!(encoded.bytes[..5], [0xe9, 0, 0, 0, 0]);
    assert!(!encoded.is_fully_linked());
    let assembled = assemble(&[".byte 0xe9\n.long 5 - . - 4".to_string(), "ret".to_string()]);
    encoded.link_slow_exits(5).unwrap();
    assert_eq!(encoded.bytes, assembled);
    assert!(encoded.is_fully_linked());

    let mut unlinked = encode_gpr(&program).unwrap();
    let before = unlinked.bytes.clone();
    assert_eq!(
        unlinked.link_slow_exits(usize::MAX),
        Err(GprError::BranchOutOfRange)
    );
    assert_eq!(unlinked.bytes, before);
    assert!(!unlinked.is_fully_linked());

    let mut machine = Machine::default();
    assert_eq!(
        machine.execute(&program),
        Err(ModelError::Unsupported("a slow exit"))
    );
}

#[test]
fn allocated_procedure_passes_slow_exits_through() {
    let lowered = lower_procedure(
        &[
            AllocatedInst::SlowExit(SlowExit::Host("checked division")),
            AllocatedInst::Return,
        ],
        None,
    )
    .unwrap();
    assert_eq!(
        lowered,
        vec![
            GprInst::SlowExit(SlowExit::Host("checked division")),
            GprInst::Ret,
        ]
    );
    let encoded = encode_gpr(&lowered).unwrap();
    assert_eq!(encoded.slow_exits.len(), 1);
    assert_eq!(
        encoded.slow_exits[0].reason,
        SlowExit::Host("checked division")
    );
}

#[test]
fn allocated_integer_ops_lower_and_stay_register_only() {
    let lowered = lower_procedure(
        &[
            AllocatedInst::Mul {
                width: GprWidth::W64,
                dst: Place::Reg(Gpr::Rax),
                src: Place::Reg(Gpr::Rbx),
            },
            AllocatedInst::And {
                width: GprWidth::W64,
                dst: Place::Reg(Gpr::Rax),
                src: Place::Imm(0xff),
            },
            AllocatedInst::Or {
                width: GprWidth::W32,
                dst: Place::Reg(Gpr::Rcx),
                src: Place::Imm(1),
            },
            AllocatedInst::Xor {
                width: GprWidth::W32,
                dst: Place::Reg(Gpr::Rcx),
                src: Place::Reg(Gpr::Rdx),
            },
            AllocatedInst::Neg {
                width: GprWidth::W64,
                dst: Place::Reg(Gpr::Rbx),
            },
            AllocatedInst::Not {
                width: GprWidth::W32,
                dst: Place::Reg(Gpr::Rbx),
            },
            AllocatedInst::Shift {
                width: GprWidth::W64,
                kind: ShiftKind::RightArithmetic,
                count: ShiftCount::Cl,
                dst: Place::Reg(Gpr::Rbx),
            },
            AllocatedInst::Return,
        ],
        None,
    )
    .unwrap();
    assert_eq!(
        lowered,
        vec![
            GprInst::Mul {
                width: GprWidth::W64,
                dst: Gpr::Rax,
                src: GprOperand::Reg(Gpr::Rbx),
            },
            GprInst::And {
                width: GprWidth::W64,
                dst: Gpr::Rax,
                src: GprOperand::Imm(0xff),
            },
            GprInst::Or {
                width: GprWidth::W32,
                dst: Gpr::Rcx,
                src: GprOperand::Imm(1),
            },
            GprInst::Xor {
                width: GprWidth::W32,
                dst: Gpr::Rcx,
                src: GprOperand::Reg(Gpr::Rdx),
            },
            GprInst::Neg {
                width: GprWidth::W64,
                dst: Gpr::Rbx,
            },
            GprInst::Not {
                width: GprWidth::W32,
                dst: Gpr::Rbx,
            },
            GprInst::Shift {
                width: GprWidth::W64,
                kind: ShiftKind::RightArithmetic,
                count: ShiftCount::Cl,
                dst: Gpr::Rbx,
            },
            GprInst::Ret,
        ]
    );
    assert_eq!(
        lower_procedure(
            &[AllocatedInst::Mul {
                width: GprWidth::W64,
                dst: Place::Reg(Gpr::Rax),
                src: Place::Stack {
                    disp: -8,
                    byte_size: 8,
                },
            }],
            None,
        ),
        Err(ProcedureError::MemoryOperand)
    );
}

#[test]
fn signed_divide_checks_zero_and_minimum_before_idiv() {
    let program = [
        GprInst::Label(Label(0)),
        GprInst::Divide {
            width: GprWidth::W32,
            kind: DivideKind::Signed,
            divisor: Gpr::Rcx,
            scratch: None,
            slow: Label(0),
        },
        GprInst::Ret,
    ];
    let encoded = encode_gpr(&program).unwrap();
    println!(
        "SIGNED32 {:02x?} labels={:?}",
        encoded.bytes, encoded.labels
    );
    assert_eq!(
        encoded.bytes,
        vec![
            0x85, 0xc9, // test ecx, ecx
            0x0f, 0x84, 0xf8, 0xff, 0xff, 0xff, // je slow (backwards)
            0x83, 0xf9, 0xff, // cmp -1, ecx
            0x0f, 0x85, 0x0b, 0x00, 0x00, 0x00, // jne after the minimum check
            0x3d, 0x00, 0x00, 0x00, 0x80, // cmp INT32_MIN, eax
            0x0f, 0x84, 0xe4, 0xff, 0xff, 0xff, // je slow
            0x99, // cdq
            0xf7, 0xf9, // idiv ecx
            0xc3,
        ]
    );
    assert_eq!(encoded.labels, vec![(Label(0), 0), (Label(1), 28)]);
    assert!(encoded.slow_exits.is_empty());
}

#[test]
fn wide_signed_divide_needs_a_scratch_and_unsigned_divide_clears_rdx() {
    let program = [
        GprInst::Label(Label(0)),
        GprInst::Divide {
            width: GprWidth::W64,
            kind: DivideKind::Signed,
            divisor: Gpr::Rcx,
            scratch: Some(Gpr::R8),
            slow: Label(0),
        },
        GprInst::Ret,
    ];
    let encoded = encode_gpr(&program).unwrap();
    assert_eq!(&encoded.bytes[..3], &[0x48, 0x85, 0xc9]);
    assert_eq!(&encoded.bytes[9..13], &[0x48, 0x83, 0xf9, 0xff]);
    assert_eq!(
        &encoded.bytes[19..29],
        &[0x49, 0xb8, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80]
    );
    assert_eq!(&encoded.bytes[29..32], &[0x4c, 0x39, 0xc0]);
    assert_eq!(&encoded.bytes[38..40], &[0x48, 0x99]);
    assert_eq!(&encoded.bytes[40..43], &[0x48, 0xf7, 0xf9]);

    let unsigned32 = encode_gpr(&[
        GprInst::Label(Label(0)),
        GprInst::Divide {
            width: GprWidth::W32,
            kind: DivideKind::Unsigned,
            divisor: Gpr::Rcx,
            scratch: None,
            slow: Label(0),
        },
    ])
    .unwrap();
    assert_eq!(
        &unsigned32.bytes[8..12],
        &[0x31, 0xd2, 0xf7, 0xf1] // xor edx, edx; div ecx
    );

    let unsigned64 = encode_gpr(&[
        GprInst::Label(Label(0)),
        GprInst::Divide {
            width: GprWidth::W64,
            kind: DivideKind::Unsigned,
            divisor: Gpr::Rcx,
            scratch: None,
            slow: Label(0),
        },
    ])
    .unwrap();
    assert_eq!(
        &unsigned64.bytes[9..15],
        &[0x48, 0x31, 0xd2, 0x48, 0xf7, 0xf1]
    );
}

#[test]
fn divide_rejects_fixed_register_conflicts() {
    assert_eq!(
        encode_gpr(&[GprInst::Divide {
            width: GprWidth::W32,
            kind: DivideKind::Unsigned,
            divisor: Gpr::Rax,
            scratch: None,
            slow: Label(0),
        }]),
        Err(GprError::Unsupported(
            "divide divisor conflicts with rax or rdx"
        ))
    );
    assert_eq!(
        encode_gpr(&[GprInst::Divide {
            width: GprWidth::W64,
            kind: DivideKind::Signed,
            divisor: Gpr::Rcx,
            scratch: None,
            slow: Label(0),
        }]),
        Err(GprError::Unsupported(
            "64-bit signed divide needs a scratch register"
        ))
    );
    assert_eq!(
        encode_gpr(&[GprInst::Divide {
            width: GprWidth::W64,
            kind: DivideKind::Signed,
            divisor: Gpr::Rcx,
            scratch: Some(Gpr::Rdx),
            slow: Label(0),
        }]),
        Err(GprError::Unsupported(
            "64-bit signed divide scratch conflicts"
        ))
    );
    assert_eq!(
        encode_gpr(&[GprInst::Divide {
            width: GprWidth::W64,
            kind: DivideKind::Signed,
            divisor: Gpr::Rcx,
            scratch: Some(Gpr::Rcx),
            slow: Label(0),
        }]),
        Err(GprError::Unsupported(
            "64-bit signed divide scratch conflicts"
        ))
    );
}

#[test]
fn allocated_divide_lowers_and_requires_a_register_divisor() {
    let lowered = lower_procedure(
        &[
            AllocatedInst::Divide {
                width: GprWidth::W32,
                kind: DivideKind::Unsigned,
                divisor: Place::Reg(Gpr::Rcx),
                scratch: None,
                slow: Label(0),
            },
            AllocatedInst::Return,
        ],
        None,
    )
    .unwrap();
    assert_eq!(
        lowered,
        vec![
            GprInst::Divide {
                width: GprWidth::W32,
                kind: DivideKind::Unsigned,
                divisor: Gpr::Rcx,
                scratch: None,
                slow: Label(0),
            },
            GprInst::Ret,
        ]
    );
    assert_eq!(
        lower_procedure(
            &[AllocatedInst::Divide {
                width: GprWidth::W64,
                kind: DivideKind::Signed,
                divisor: Place::Stack {
                    disp: -8,
                    byte_size: 8,
                },
                scratch: Some(Place::Reg(Gpr::R8)),
                slow: Label(0),
            }],
            None,
        ),
        Err(ProcedureError::MemoryOperand)
    );
}

#[test]
fn narrow_and_indexed_addresses_follow_x86_encoding_rules() {
    let encoded = encode_gpr(&[
        GprInst::Load {
            width: GprWidth::W8,
            dst: Gpr::R15,
            base: Gpr::R13,
            disp: -3,
        },
        GprInst::Store {
            width: GprWidth::W8,
            src: Gpr::Rbp,
            base: Gpr::Rbp,
            disp: -5,
        },
        GprInst::Load {
            width: GprWidth::W16,
            dst: Gpr::R10,
            base: Gpr::R12,
            disp: 4,
        },
        GprInst::Store {
            width: GprWidth::W16,
            src: Gpr::R11,
            base: Gpr::Rsp,
            disp: 8,
        },
        GprInst::LoadIndexed {
            width: GprWidth::W8,
            dst: Gpr::R10,
            base: Gpr::Rbp,
            index: Gpr::R15,
            scale: 4,
            disp: 0,
        },
    ])
    .unwrap();
    assert_eq!(&encoded.bytes[..6], &[0x45, 0x0f, 0xb6, 0x7d, 0xfd, 0x40]);
    assert_eq!(&encoded.bytes[5..9], &[0x40, 0x88, 0x6d, 0xfb]);
    assert_eq!(&encoded.bytes[9..15], &[0x45, 0x0f, 0xb7, 0x54, 0x24, 0x04]);
    assert_eq!(
        &encoded.bytes[15..21],
        &[0x66, 0x44, 0x89, 0x5c, 0x24, 0x08]
    );
    assert_eq!(
        &encoded.bytes[21..27],
        &[0x46, 0x0f, 0xb6, 0x54, 0xbd, 0x00]
    );
    assert_eq!(
        encode_gpr(&[GprInst::LoadIndexed {
            width: GprWidth::W32,
            dst: Gpr::Rax,
            base: Gpr::Rax,
            index: Gpr::Rsp,
            scale: 1,
            disp: 0,
        }]),
        Err(GprError::Address(AddressError::IndexRegister))
    );
    assert_eq!(
        encode_gpr(&[GprInst::StoreIndexed {
            width: GprWidth::W8,
            src: Gpr::Rax,
            base: Gpr::Rax,
            index: Gpr::Rcx,
            scale: 1,
            disp: 0,
        }]),
        Err(GprError::Unsupported(
            "a narrow indexed store is not emitted"
        ))
    );
    assert_eq!(
        encode_gpr(&[GprInst::Add {
            width: GprWidth::W8,
            dst: Gpr::Rax,
            src: GprOperand::Reg(Gpr::Rcx),
        }]),
        Err(GprError::Unsupported("8- and 16-bit arithmetic"))
    );
}

#[test]
fn narrow_memory_and_indexed_addressing_match_the_model() {
    let program = [
        GprInst::Move {
            width: GprWidth::W64,
            dst: Gpr::Rdx,
            src: GprOperand::Imm(0x1234_5678_9abc_def0_u64 as i64),
        },
        GprInst::Store {
            width: GprWidth::W8,
            src: Gpr::Rdx,
            base: Gpr::Rax,
            disp: 0,
        },
        GprInst::Load {
            width: GprWidth::W8,
            dst: Gpr::Rcx,
            base: Gpr::Rax,
            disp: 0,
        },
        GprInst::Move {
            width: GprWidth::W64,
            dst: Gpr::Rdx,
            src: GprOperand::Imm(0x1122_3344_5566_7788),
        },
        GprInst::Store {
            width: GprWidth::W16,
            src: Gpr::Rdx,
            base: Gpr::Rax,
            disp: 2,
        },
        GprInst::Move {
            width: GprWidth::W64,
            dst: Gpr::R11,
            src: GprOperand::Imm(4),
        },
        GprInst::LoadIndexed {
            width: GprWidth::W16,
            dst: Gpr::R9,
            base: Gpr::Rax,
            index: Gpr::R11,
            scale: 1,
            disp: -2,
        },
        GprInst::StoreIndexed {
            width: GprWidth::W32,
            src: Gpr::Rdx,
            base: Gpr::Rax,
            index: Gpr::R11,
            scale: 2,
            disp: 0,
        },
        GprInst::LoadIndexed {
            width: GprWidth::W32,
            dst: Gpr::R10,
            base: Gpr::Rax,
            index: Gpr::R11,
            scale: 2,
            disp: 0,
        },
        GprInst::Ret,
    ];
    let mut machine = Machine::default();
    machine.execute(&program).unwrap();
    assert_eq!(machine.register(Gpr::Rcx), 0xf0);
    assert_eq!(machine.register(Gpr::R9), 0x7788);
    assert_eq!(machine.register(Gpr::R10), 0x5566_7788);
    assert_eq!(machine.memory.get(&8), Some(&0x5566_7788));
}

#[test]
fn narrow_spill_slots_reload_and_store_through_the_frame() {
    let lowered = lower_procedure(
        &[
            AllocatedInst::Move {
                width: GprWidth::W8,
                dst: Place::Reg(Gpr::Rax),
                src: Place::Stack {
                    disp: -4,
                    byte_size: 4,
                },
            },
            AllocatedInst::Move {
                width: GprWidth::W16,
                dst: Place::Stack {
                    disp: -4,
                    byte_size: 4,
                },
                src: Place::Reg(Gpr::Rcx),
            },
            AllocatedInst::Return,
        ],
        None,
    )
    .unwrap();
    assert_eq!(
        lowered,
        vec![
            GprInst::Load {
                width: GprWidth::W8,
                dst: Gpr::Rax,
                base: Gpr::Rbp,
                disp: -4,
            },
            GprInst::Store {
                width: GprWidth::W16,
                src: Gpr::Rcx,
                base: Gpr::Rbp,
                disp: -4,
            },
            GprInst::Ret,
        ]
    );
    assert_eq!(
        lower_procedure(
            &[AllocatedInst::Move {
                width: GprWidth::W8,
                dst: Place::Reg(Gpr::Rax),
                src: Place::Imm(1),
            }],
            None,
        ),
        Err(ProcedureError::Gpr(GprError::Unsupported(
            "8- and 16-bit register moves"
        )))
    );
}

#[test]
fn floating_temporaries_resolve_to_xmm_or_a_spill() {
    use crate::air::{
        AllocateOptions, BankBudget, Block, Code, Inst, Mention, Role, allocate, resolve_tmp,
    };
    let a = crate::air::Tmp::fp(10);
    let b = crate::air::Tmp::fp(11);
    let code = Code::new([Block::new(
        [
            Inst::mentions([Mention::new(a, Role::Def)]),
            Inst::mentions([Mention::new(b, Role::Def)]),
            Inst::mentions([Mention::new(a, Role::Use)]),
            Inst::mentions([Mention::new(b, Role::Use)]),
        ],
        [],
    )]);
    let options = AllocateOptions {
        fp: BankBudget {
            palette: vec![0],
            widths: [(a, 8), (b, 8)].into(),
            ..BankBudget::default()
        },
        ..AllocateOptions::default()
    };
    let allocation = allocate(&code, &options).unwrap();
    let a_place = resolve_tmp(a, &allocation).unwrap();
    let b_place = resolve_tmp(b, &allocation).unwrap();
    let (register_place, stack_place) = match (a_place, b_place) {
        (reg @ Place::Xmm(_), stack @ Place::Stack { .. })
        | (stack @ Place::Stack { .. }, reg @ Place::Xmm(_)) => (reg, stack),
        _ => panic!("one floating temporary must spill"),
    };
    let Place::Xmm(register) = register_place else {
        unreachable!()
    };
    let lowered = lower_procedure(
        &[
            AllocatedInst::FpMove {
                dst: stack_place,
                src: register_place,
            },
            AllocatedInst::FpMove {
                dst: register_place,
                src: stack_place,
            },
            AllocatedInst::FpCompare {
                left: register_place,
                right: stack_place,
            },
            AllocatedInst::Return,
        ],
        None,
    )
    .unwrap();
    assert!(matches!(lowered[0], GprInst::FpStore { .. }));
    assert!(matches!(
        lowered[1],
        GprInst::FpMove {
            src: FpOperand::Memory { .. },
            ..
        }
    ));
    assert!(matches!(
        lowered[2],
        GprInst::FpCompare {
            right: FpOperand::Memory { .. },
            ..
        }
    ));
    assert_eq!(lowered[0].clone(), {
        let GprInst::FpStore { src, .. } = lowered[0] else {
            unreachable!()
        };
        assert_eq!(src, register);
        lowered[0]
    });
    assert!(!encode_gpr(&lowered).unwrap().bytes.is_empty());
    assert_eq!(
        lower_procedure(
            &[AllocatedInst::FpMove {
                dst: Place::Reg(Gpr::Rax),
                src: Place::Xmm(Xmm::Xmm0),
            }],
            None,
        ),
        Err(ProcedureError::Gpr(GprError::Unsupported(
            "this floating-point move form"
        )))
    );
}

fn assert_round_trip(program: &[GprInst], seed: impl Fn(&mut Machine)) {
    let encoded = encode_gpr(program).unwrap();
    let decoded = decode_program(&encoded.bytes).unwrap();
    let mut expected = Machine::default();
    seed(&mut expected);
    expected.execute(program).unwrap();
    let mut actual = Machine::default();
    seed(&mut actual);
    actual.execute(&decoded).unwrap();
    assert_eq!(expected.regs, actual.regs, "registers");
    assert_eq!(expected.fregs, actual.fregs, "xmm registers");
    assert_eq!(expected.memory, actual.memory, "memory");
    assert_eq!(expected.returned, actual.returned);
}

#[test]
fn decoded_words_execute_like_the_checked_instruction_list() {
    let integer_loop = [
        GprInst::Move {
            width: GprWidth::W64,
            dst: Gpr::Rax,
            src: GprOperand::Imm(0),
        },
        GprInst::Move {
            width: GprWidth::W64,
            dst: Gpr::Rcx,
            src: GprOperand::Imm(1),
        },
        GprInst::Label(Label(0)),
        GprInst::Add {
            width: GprWidth::W64,
            dst: Gpr::Rax,
            src: GprOperand::Reg(Gpr::Rcx),
        },
        GprInst::Shift {
            width: GprWidth::W64,
            kind: ShiftKind::Left,
            count: ShiftCount::Imm(1),
            dst: Gpr::Rdx,
        },
        GprInst::Mul {
            width: GprWidth::W64,
            dst: Gpr::Rdx,
            src: GprOperand::Reg(Gpr::Rcx),
        },
        GprInst::And {
            width: GprWidth::W64,
            dst: Gpr::Rdx,
            src: GprOperand::Imm(0x3f),
        },
        GprInst::Or {
            width: GprWidth::W64,
            dst: Gpr::Rdx,
            src: GprOperand::Imm(1),
        },
        GprInst::Xor {
            width: GprWidth::W64,
            dst: Gpr::Rdx,
            src: GprOperand::Imm(3),
        },
        GprInst::Not {
            width: GprWidth::W64,
            dst: Gpr::Rsi,
        },
        GprInst::Neg {
            width: GprWidth::W64,
            dst: Gpr::Rsi,
        },
        GprInst::Add {
            width: GprWidth::W64,
            dst: Gpr::Rcx,
            src: GprOperand::Imm(1),
        },
        GprInst::Cmp {
            width: GprWidth::W64,
            left: Gpr::Rcx,
            right: GprOperand::Imm(5),
        },
        GprInst::Branch {
            condition: Condition::NotEqual,
            target: Label(0),
        },
        GprInst::Ret,
    ];
    assert_round_trip(&integer_loop, |_| {});

    let narrow = [
        GprInst::Move {
            width: GprWidth::W64,
            dst: Gpr::Rdx,
            src: GprOperand::Imm(0x1122_3344_5566_7788),
        },
        GprInst::Store {
            width: GprWidth::W8,
            src: Gpr::Rdx,
            base: Gpr::Rax,
            disp: 0,
        },
        GprInst::Store {
            width: GprWidth::W16,
            src: Gpr::Rdx,
            base: Gpr::Rax,
            disp: 2,
        },
        GprInst::Load {
            width: GprWidth::W8,
            dst: Gpr::Rcx,
            base: Gpr::Rax,
            disp: 0,
        },
        GprInst::Load {
            width: GprWidth::W16,
            dst: Gpr::R9,
            base: Gpr::Rax,
            disp: 2,
        },
        GprInst::Move {
            width: GprWidth::W64,
            dst: Gpr::R11,
            src: GprOperand::Imm(4),
        },
        GprInst::StoreIndexed {
            width: GprWidth::W32,
            src: Gpr::Rdx,
            base: Gpr::Rax,
            index: Gpr::R11,
            scale: 2,
            disp: 0,
        },
        GprInst::LoadIndexed {
            width: GprWidth::W32,
            dst: Gpr::R10,
            base: Gpr::Rax,
            index: Gpr::R11,
            scale: 2,
            disp: 0,
        },
        GprInst::Ret,
    ];
    assert_round_trip(&narrow, |_| {});

    let frame = [
        GprInst::FrameEnter { frame_size: 16 },
        GprInst::Move {
            width: GprWidth::W64,
            dst: Gpr::Rax,
            src: GprOperand::Imm(7),
        },
        GprInst::Store {
            width: GprWidth::W64,
            src: Gpr::Rax,
            base: Gpr::Rbp,
            disp: -16,
        },
        GprInst::Load {
            width: GprWidth::W64,
            dst: Gpr::Rbx,
            base: Gpr::Rbp,
            disp: -16,
        },
        GprInst::FrameLeave,
        GprInst::Ret,
    ];
    assert_round_trip(&frame, |_| {});

    let divide = [
        GprInst::Move {
            width: GprWidth::W64,
            dst: Gpr::Rax,
            src: GprOperand::Imm(100),
        },
        GprInst::Move {
            width: GprWidth::W64,
            dst: Gpr::Rcx,
            src: GprOperand::Imm(7),
        },
        GprInst::Divide {
            width: GprWidth::W64,
            kind: DivideKind::Signed,
            divisor: Gpr::Rcx,
            scratch: Some(Gpr::R8),
            slow: Label(1),
        },
        GprInst::Ret,
        GprInst::Label(Label(1)),
        GprInst::Move {
            width: GprWidth::W64,
            dst: Gpr::Rdx,
            src: GprOperand::Imm(-1),
        },
        GprInst::Ret,
    ];
    assert_round_trip(&divide, |_| {});

    let divide_trap = [
        GprInst::Move {
            width: GprWidth::W64,
            dst: Gpr::Rcx,
            src: GprOperand::Imm(0),
        },
        GprInst::Divide {
            width: GprWidth::W64,
            kind: DivideKind::Unsigned,
            divisor: Gpr::Rcx,
            scratch: None,
            slow: Label(1),
        },
        GprInst::Ret,
        GprInst::Label(Label(1)),
        GprInst::Move {
            width: GprWidth::W64,
            dst: Gpr::Rdx,
            src: GprOperand::Imm(9),
        },
        GprInst::Ret,
    ];
    assert_round_trip(&divide_trap, |_| {});

    let floating = [
        GprInst::FpAdd {
            dst: Xmm::Xmm0,
            src: Xmm::Xmm1,
        },
        GprInst::FpSub {
            dst: Xmm::Xmm0,
            src: Xmm::Xmm2,
        },
        GprInst::FpMul {
            dst: Xmm::Xmm0,
            src: Xmm::Xmm3,
        },
        GprInst::FpDiv {
            dst: Xmm::Xmm0,
            src: Xmm::Xmm4,
        },
        GprInst::FpCompare {
            left: Xmm::Xmm0,
            right: FpOperand::Reg(Xmm::Xmm5),
        },
        GprInst::Branch {
            condition: Condition::Above,
            target: Label(0),
        },
        GprInst::Ret,
        GprInst::Label(Label(0)),
        GprInst::FpStore {
            src: Xmm::Xmm0,
            base: Gpr::Rbp,
            disp: -8,
        },
        GprInst::Ret,
    ];
    assert_round_trip(&floating, |machine| {
        machine.fregs[Xmm::Xmm0.code() as usize] = 1.5f64.to_bits();
        machine.fregs[Xmm::Xmm1.code() as usize] = 2.0f64.to_bits();
        machine.fregs[Xmm::Xmm2.code() as usize] = 0.5f64.to_bits();
        machine.fregs[Xmm::Xmm3.code() as usize] = 4.0f64.to_bits();
        machine.fregs[Xmm::Xmm4.code() as usize] = 2.0f64.to_bits();
        machine.fregs[Xmm::Xmm5.code() as usize] = 5.0f64.to_bits();
    });
}

#[test]
fn decoded_vector_and_extension_words_match_the_model() {
    let vector = [
        GprInst::VecMove {
            dst: Xmm::Xmm0,
            src: VecOperand::Reg(Xmm::Xmm1),
            aligned: true,
        },
        GprInst::VecLogical {
            op: VecLogicalOp::Xor,
            dst: Xmm::Xmm0,
            src: Xmm::Xmm2,
        },
        GprInst::VecArith {
            op: VecArithOp::AddQ,
            dst: Xmm::Xmm0,
            src: Xmm::Xmm3,
        },
        GprInst::VecStore {
            src: Xmm::Xmm0,
            base: Gpr::Rbp,
            disp: -32,
            aligned: false,
        },
        GprInst::VecMove {
            dst: Xmm::Xmm4,
            src: VecOperand::Memory {
                base: Gpr::Rbp,
                disp: -32,
            },
            aligned: true,
        },
        GprInst::VecArith {
            op: VecArithOp::SubQ,
            dst: Xmm::Xmm4,
            src: Xmm::Xmm5,
        },
        GprInst::Ret,
    ];
    assert_round_trip(&vector, |machine| {
        machine.vregs[Xmm::Xmm1.code() as usize] = u128::from(1_u64) | (u128::from(2_u64) << 64);
        machine.vregs[Xmm::Xmm2.code() as usize] = u128::MAX;
        machine.vregs[Xmm::Xmm3.code() as usize] = u128::from(3_u64) | (u128::from(4_u64) << 64);
        machine.vregs[Xmm::Xmm5.code() as usize] = u128::from(1_u64);
    });

    let extend = [
        GprInst::Store {
            width: GprWidth::W64,
            src: Gpr::Rax,
            base: Gpr::Rcx,
            disp: 0,
        },
        GprInst::LoadExtend {
            from: GprWidth::W8,
            to: GprWidth::W64,
            sign: true,
            dst: Gpr::Rdx,
            base: Gpr::Rcx,
            disp: 0,
        },
        GprInst::LoadExtend {
            from: GprWidth::W16,
            to: GprWidth::W32,
            sign: true,
            dst: Gpr::Rbx,
            base: Gpr::Rcx,
            disp: 0,
        },
        GprInst::LoadExtend {
            from: GprWidth::W32,
            to: GprWidth::W64,
            sign: true,
            dst: Gpr::Rsi,
            base: Gpr::Rcx,
            disp: 0,
        },
        GprInst::LoadExtend {
            from: GprWidth::W8,
            to: GprWidth::W64,
            sign: false,
            dst: Gpr::Rdi,
            base: Gpr::Rcx,
            disp: 0,
        },
        GprInst::Ret,
    ];
    assert_round_trip(&extend, |machine| {
        machine.set_gp(Gpr::Rax, 0xffff_ffff_ffff_ff80);
        machine.set_gp(Gpr::Rcx, 0);
    });
}

#[test]
fn decoder_rejects_malformed_vector_and_extension_words() {
    assert_eq!(
        decode_program(&[0x0f, 0x6f, 0xc1]),
        Err(DecodeError::Unsupported("a non-vector SSE move"))
    );
    assert_eq!(
        decode_program(&[0x63, 0xc0]),
        Err(DecodeError::Unsupported("a non-64-bit movslq"))
    );
    assert_eq!(
        decode_program(&[0x0f, 0xbe, 0xc0]),
        Err(DecodeError::Unsupported("a register movsx"))
    );
    assert_eq!(
        decode_program(&[0x66, 0x0f, 0xef, 0x04, 0x24]),
        Err(DecodeError::Unsupported("a memory vector operand"))
    );
}

#[test]
fn decoded_unordered_compare_follows_parity() {
    let program = [
        GprInst::FpCompare {
            left: Xmm::Xmm0,
            right: FpOperand::Reg(Xmm::Xmm1),
        },
        GprInst::Branch {
            condition: Condition::Parity,
            target: Label(0),
        },
        GprInst::Ret,
        GprInst::Label(Label(0)),
        GprInst::Move {
            width: GprWidth::W64,
            dst: Gpr::Rax,
            src: GprOperand::Imm(1),
        },
        GprInst::Ret,
    ];
    assert_round_trip(&program, |machine| {
        machine.fregs[Xmm::Xmm0.code() as usize] = f64::NAN.to_bits();
        machine.fregs[Xmm::Xmm1.code() as usize] = 1.0f64.to_bits();
    });
}

#[test]
fn decoded_calls_are_visible_and_cannot_run_without_a_callee() {
    let program = [
        GprInst::Move {
            width: GprWidth::W64,
            dst: Gpr::R10,
            src: GprOperand::Imm(1),
        },
        GprInst::FpAdd {
            dst: Xmm::Xmm0,
            src: Xmm::Xmm1,
        },
        GprInst::Call(CallTarget::Reg(Gpr::R11)),
        GprInst::FpSub {
            dst: Xmm::Xmm0,
            src: Xmm::Xmm1,
        },
        GprInst::Ret,
    ];
    let encoded = encode_gpr(&program).unwrap();
    let decoded = decode_program(&encoded.bytes).unwrap();
    assert!(
        decoded
            .iter()
            .any(|inst| matches!(inst, GprInst::Call(CallTarget::Reg(Gpr::R11))))
    );
    assert!(
        decoded
            .iter()
            .any(|inst| matches!(inst, GprInst::FpAdd { .. }))
    );
    assert!(
        decoded
            .iter()
            .any(|inst| matches!(inst, GprInst::FpSub { .. }))
    );
    assert_eq!(
        Machine::default().execute(&decoded),
        Err(ModelError::Unsupported("a call"))
    );
}

#[test]
fn decoder_rejects_malformed_and_out_of_contract_words() {
    assert_eq!(decode_program(&[0xb8]), Err(DecodeError::Truncated));
    assert_eq!(
        decode_program(&[0x06]),
        Err(DecodeError::UnsupportedOpcode(0x06))
    );
    assert_eq!(
        decode_program(&[0x8b, 0x05, 0, 0, 0, 0]),
        Err(DecodeError::RipRelative)
    );
    assert_eq!(
        decode_program(&[0xe9, 0xfc, 0xff, 0xff, 0xff]),
        Err(DecodeError::BranchTarget(1))
    );
    assert_eq!(
        decode_program(&[0xc1, 0xd8, 0x01]),
        Err(DecodeError::Unsupported("a shift group opcode"))
    );
    assert_eq!(
        decode_program(&vec![0u8; MAX_DECODED_BYTES + 1]),
        Err(DecodeError::TooLarge(MAX_DECODED_BYTES + 1))
    );
    assert!(decode_program(&[]).unwrap().is_empty());
    assert_eq!(
        decode_program(&[0x8a, 0xc0]),
        Err(DecodeError::Unsupported("a non-extending narrow load"))
    );
    assert_eq!(
        decode_program(&[0x66, 0x8b, 0xc0]),
        Err(DecodeError::Unsupported("a non-extending narrow load"))
    );
}

#[test]
fn mixed_gp_fp_stack_call_stages_arguments_and_preserves_callers() {
    let gp_sources = [
        Gpr::R10,
        Gpr::R11,
        Gpr::R14,
        Gpr::R15,
        Gpr::Rbx,
        Gpr::Rdi,
        Gpr::Rsi,
    ];
    let gp_values = [100u64, 101, 102, 103, 104, 105, 106];
    let fp_sources = [
        Xmm::Xmm0,
        Xmm::Xmm1,
        Xmm::Xmm2,
        Xmm::Xmm3,
        Xmm::Xmm4,
        Xmm::Xmm5,
        Xmm::Xmm6,
        Xmm::Xmm7,
        Xmm::Xmm8,
    ];
    let fp_values = [1.5f64, 2.5, 3.5, 4.5, 5.5, 6.5, 7.5, 8.5, 9.5];
    let fp_bits: Vec<u64> = fp_values.iter().map(|value| value.to_bits()).collect();
    let mut arguments = Vec::new();
    for (index, source) in gp_sources.iter().enumerate() {
        arguments.push(CallArgument {
            value: CValue::Int64,
            source: CallSource::Gp(*source),
        });
        let _ = index;
    }
    for source in fp_sources {
        arguments.push(CallArgument {
            value: CValue::Double,
            source: CallSource::Xmm(source),
        });
    }
    let arg_slots: Vec<i32> = (0..arguments.len())
        .map(|index| -64 - 8 * index as i32)
        .collect();
    let preserved_gp = [(Gpr::R12, -8), (Gpr::R13, -16)];
    let preserved_fp = [(Xmm::Xmm9, -24), (Xmm::Xmm10, -32)];
    let sequence = plan_call(
        CallingConvention::LinuxX64SysV,
        CallTarget::Reg(Gpr::Rax),
        &arguments,
        CReturn::Value(CValue::Int64),
        &arg_slots,
        &preserved_gp,
        &preserved_fp,
        Gpr::R11,
        Xmm::Xmm11,
    )
    .unwrap();
    assert_eq!(sequence.plan.args.len(), arguments.len());
    assert_eq!(
        sequence
            .plan
            .args
            .iter()
            .filter(|place| matches!(place, CPlace::Stack { .. }))
            .count(),
        2
    );
    assert!(!sequence.setup.is_empty());
    assert!(!sequence.restore.is_empty());

    let mut machine = Machine::default();
    for (index, source) in gp_sources.iter().enumerate() {
        machine.set_gp(*source, gp_values[index]);
    }
    for (index, source) in fp_sources.iter().enumerate() {
        machine.set_xmm(*source, fp_bits[index]);
    }
    machine.set_gp(Gpr::R12, 0xdead);
    machine.set_gp(Gpr::R13, 0xbeef);
    machine.set_xmm(Xmm::Xmm9, 0x1234);
    machine.set_xmm(Xmm::Xmm10, 0x5678);

    let record = CallbackRecord {
        gp_args: gp_values[..6].to_vec(),
        fp_args: fp_bits[..8].to_vec(),
        stack_args: vec![106, fp_bits[8]],
        gp_return: vec![0xaaaa, 0xbbbb],
        fp_return: vec![42.0f64.to_bits()],
        gp_clobbers: vec![(Gpr::R12, 0x7777), (Gpr::R13, 0x8888)],
        fp_clobbers: vec![(Xmm::Xmm9, 0x1111), (Xmm::Xmm10, 0x2222)],
        ..CallbackRecord::default()
    };
    let observation = simulate_call(&sequence, &mut machine, &record).unwrap();
    assert_eq!(observation.gp_args, gp_values[..6]);
    assert_eq!(observation.fp_args, fp_bits[..8]);
    assert_eq!(observation.stack_args, vec![106, fp_bits[8]]);
    assert_eq!(observation.deopt.regs[Gpr::R12 as usize], 0xdead);
    assert_eq!(machine.regs[Gpr::R12 as usize], 0xdead);
    assert_eq!(machine.regs[Gpr::R13 as usize], 0xbeef);
    assert_eq!(machine.fregs[Xmm::Xmm9.code() as usize], 0x1234);
    assert_eq!(machine.fregs[Xmm::Xmm10.code() as usize], 0x5678);
    assert_eq!(machine.regs[Gpr::Rax as usize], 0xaaaa);
    assert_eq!(machine.regs[Gpr::Rdx as usize], 0xbbbb);
    assert_eq!(
        f64::from_bits(machine.fregs[Xmm::Xmm0.code() as usize]),
        42.0
    );

    let instructions = sequence.instructions();
    let encoded = encode_gpr(&instructions).unwrap();
    let lines: Vec<String> = instructions
        .iter()
        .map(|inst| att_instruction(*inst).expect("call fixture instruction"))
        .collect();
    assert_eq!(encoded.bytes, assemble(&lines));
}

#[test]
fn call_argument_cycles_are_broken_by_staging() {
    let arguments = [
        CallArgument {
            value: CValue::Int64,
            source: CallSource::Gp(Gpr::Rdi),
        },
        CallArgument {
            value: CValue::Int64,
            source: CallSource::Gp(Gpr::Rsi),
        },
    ];
    let sequence = plan_call(
        CallingConvention::LinuxX64SysV,
        CallTarget::Reg(Gpr::Rax),
        &arguments,
        CReturn::Value(CValue::Int64),
        &[-8, -16],
        &[],
        &[],
        Gpr::R11,
        Xmm::Xmm15,
    )
    .unwrap();
    let mut machine = Machine::default();
    machine.set_gp(Gpr::Rdi, 11);
    machine.set_gp(Gpr::Rsi, 22);
    let record = CallbackRecord {
        gp_args: vec![11, 22],
        ..CallbackRecord::default()
    };
    let observation = simulate_call(&sequence, &mut machine, &record).unwrap();
    assert_eq!(observation.gp_args, vec![11, 22]);
}

fn nested_record(depth: usize) -> CallbackRecord {
    let mut record = CallbackRecord::default();
    if depth > 0 {
        record.children.push(nested_record(depth - 1));
    }
    record
}

#[test]
fn nested_callback_records_are_depth_and_count_bounded() {
    let arguments = [CallArgument {
        value: CValue::Int64,
        source: CallSource::Gp(Gpr::R10),
    }];
    let sequence = plan_call(
        CallingConvention::LinuxX64SysV,
        CallTarget::Reg(Gpr::Rax),
        &arguments,
        CReturn::Value(CValue::Int64),
        &[-8],
        &[],
        &[],
        Gpr::R11,
        Xmm::Xmm15,
    )
    .unwrap();
    let mut machine = Machine::default();
    machine.set_gp(Gpr::R10, 5);
    let record = nested_record(MAX_CALL_DEPTH);
    let observation = simulate_call(
        &sequence,
        &mut machine,
        &CallbackRecord {
            gp_args: vec![5],
            ..record
        },
    )
    .unwrap();
    assert_eq!(observation.records, MAX_CALL_DEPTH + 1);

    let mut machine = Machine::default();
    machine.set_gp(Gpr::R10, 5);
    let too_deep = CallbackRecord {
        gp_args: vec![5],
        ..nested_record(MAX_CALL_DEPTH + 1)
    };
    assert_eq!(
        simulate_call(&sequence, &mut machine, &too_deep),
        Err(CallError::Depth)
    );

    let mut machine = Machine::default();
    machine.set_gp(Gpr::R10, 5);
    let mut many = CallbackRecord {
        gp_args: vec![5],
        ..CallbackRecord::default()
    };
    for _ in 0..MAX_CALLBACK_RECORDS {
        many.children.push(CallbackRecord::default());
    }
    assert_eq!(
        simulate_call(&sequence, &mut machine, &many),
        Err(CallError::Records)
    );
}

#[test]
fn call_planning_rejects_slot_and_scratch_conflicts() {
    let arguments = [CallArgument {
        value: CValue::Int64,
        source: CallSource::Gp(Gpr::R10),
    }];
    assert_eq!(
        plan_call(
            CallingConvention::LinuxX64SysV,
            CallTarget::Reg(Gpr::Rax),
            &arguments,
            CReturn::Value(CValue::Int64),
            &[8],
            &[],
            &[],
            Gpr::R11,
            Xmm::Xmm15,
        ),
        Err(CallError::Slot(8))
    );
    assert_eq!(
        plan_call(
            CallingConvention::LinuxX64SysV,
            CallTarget::Reg(Gpr::Rax),
            &arguments,
            CReturn::Value(CValue::Int64),
            &[-8],
            &[(Gpr::R12, -8)],
            &[],
            Gpr::R11,
            Xmm::Xmm15,
        ),
        Err(CallError::SlotOverlap(-8))
    );
    assert_eq!(
        plan_call(
            CallingConvention::LinuxX64SysV,
            CallTarget::Reg(Gpr::Rax),
            &arguments,
            CReturn::Value(CValue::Int64),
            &[-8],
            &[],
            &[],
            Gpr::Rdi,
            Xmm::Xmm15,
        ),
        Err(CallError::ScratchConflict(Gpr::Rdi))
    );
    assert_eq!(
        plan_call(
            CallingConvention::LinuxX64SysV,
            CallTarget::Reg(Gpr::Rax),
            &arguments,
            CReturn::Value(CValue::Int64),
            &[-4],
            &[],
            &[],
            Gpr::R11,
            Xmm::Xmm15,
        ),
        Err(CallError::Slot(-4))
    );
    assert_eq!(
        plan_call(
            CallingConvention::LinuxX64SysV,
            CallTarget::Reg(Gpr::Rax),
            &arguments,
            CReturn::Value(CValue::Int64),
            &[-16],
            &[(Gpr::R12, -12)],
            &[],
            Gpr::R11,
            Xmm::Xmm15,
        ),
        Err(CallError::SlotOverlap(-12))
    );
    assert_eq!(
        plan_call(
            CallingConvention::LinuxX64SysV,
            CallTarget::Reg(Gpr::Rax),
            &arguments,
            CReturn::Value(CValue::Int64),
            &[-8],
            &[(Gpr::Rbp, -16)],
            &[],
            Gpr::R11,
            Xmm::Xmm15,
        ),
        Err(CallError::Unsupported("preserving a stack pointer"))
    );
}

#[test]
fn vector_moves_logical_and_arithmetic_match_the_model() {
    let program = [
        GprInst::VecMove {
            dst: Xmm::Xmm0,
            src: VecOperand::Reg(Xmm::Xmm1),
            aligned: true,
        },
        GprInst::VecLogical {
            op: VecLogicalOp::Xor,
            dst: Xmm::Xmm0,
            src: Xmm::Xmm2,
        },
        GprInst::VecLogical {
            op: VecLogicalOp::And,
            dst: Xmm::Xmm0,
            src: Xmm::Xmm3,
        },
        GprInst::VecLogical {
            op: VecLogicalOp::Or,
            dst: Xmm::Xmm0,
            src: Xmm::Xmm4,
        },
        GprInst::VecArith {
            op: VecArithOp::AddQ,
            dst: Xmm::Xmm0,
            src: Xmm::Xmm5,
        },
        GprInst::VecArith {
            op: VecArithOp::SubQ,
            dst: Xmm::Xmm0,
            src: Xmm::Xmm6,
        },
        GprInst::VecStore {
            src: Xmm::Xmm0,
            base: Gpr::Rax,
            disp: 0,
            aligned: false,
        },
        GprInst::Ret,
    ];
    let mut machine = Machine::default();
    machine.vregs[Xmm::Xmm1.code() as usize] =
        u128::from(0x1111_2222_3333_4444_u64) | (u128::from(0xaaaa_bbbb_cccc_dddd_u64) << 64);
    machine.vregs[Xmm::Xmm2.code() as usize] = u128::MAX;
    machine.vregs[Xmm::Xmm3.code() as usize] = u128::from(u64::MAX);
    machine.vregs[Xmm::Xmm4.code() as usize] = u128::from(1_u64);
    machine.vregs[Xmm::Xmm5.code() as usize] = u128::from(2_u64) | (u128::from(3_u64) << 64);
    machine.vregs[Xmm::Xmm6.code() as usize] = u128::from(1_u64);
    machine.execute(&program).unwrap();
    let expected_low = ((!0x1111_2222_3333_4444_u64) | 1)
        .wrapping_add(2)
        .wrapping_sub(1);
    assert_eq!(machine.memory.get(&0), Some(&expected_low));
    assert_eq!(machine.memory.get(&8), Some(&3));
}

#[test]
fn vector_memory_moves_round_trip_through_the_frame() {
    let program = [
        GprInst::VecStore {
            src: Xmm::Xmm0,
            base: Gpr::Rbp,
            disp: -32,
            aligned: false,
        },
        GprInst::VecMove {
            dst: Xmm::Xmm0,
            src: VecOperand::Memory {
                base: Gpr::Rbp,
                disp: -32,
            },
            aligned: false,
        },
        GprInst::VecStore {
            src: Xmm::Xmm0,
            base: Gpr::Rbp,
            disp: -48,
            aligned: true,
        },
        GprInst::Ret,
    ];
    let mut machine = Machine::default();
    machine.vregs[0] = 0x0123_4567_89ab_cdef_fedc_ba98_7654_3210;
    machine.execute(&program).unwrap();
    assert_eq!(machine.memory.get(&-48), Some(&0xfedc_ba98_7654_3210));
    assert_eq!(machine.memory.get(&-40), Some(&0x0123_4567_89ab_cdef));
}

#[test]
fn narrow_extension_loads_sign_and_zero_extend_to_the_destination() {
    let program = [
        GprInst::Store {
            width: GprWidth::W64,
            src: Gpr::Rax,
            base: Gpr::Rcx,
            disp: 0,
        },
        GprInst::LoadExtend {
            from: GprWidth::W8,
            to: GprWidth::W32,
            sign: true,
            dst: Gpr::Rdx,
            base: Gpr::Rcx,
            disp: 0,
        },
        GprInst::LoadExtend {
            from: GprWidth::W8,
            to: GprWidth::W64,
            sign: true,
            dst: Gpr::Rbx,
            base: Gpr::Rcx,
            disp: 0,
        },
        GprInst::LoadExtend {
            from: GprWidth::W16,
            to: GprWidth::W64,
            sign: true,
            dst: Gpr::Rsi,
            base: Gpr::Rcx,
            disp: 0,
        },
        GprInst::LoadExtend {
            from: GprWidth::W32,
            to: GprWidth::W64,
            sign: true,
            dst: Gpr::Rdi,
            base: Gpr::Rcx,
            disp: 0,
        },
        GprInst::LoadExtend {
            from: GprWidth::W8,
            to: GprWidth::W64,
            sign: false,
            dst: Gpr::R8,
            base: Gpr::Rcx,
            disp: 0,
        },
        GprInst::Ret,
    ];
    let mut machine = Machine::default();
    machine.set_gp(Gpr::Rax, 0xffff_ffff_ffff_ff80);
    machine.set_gp(Gpr::Rcx, 0);
    machine.execute(&program).unwrap();
    assert_eq!(machine.register(Gpr::Rdx), 0xffff_ff80);
    assert_eq!(machine.register(Gpr::Rbx), 0xffff_ffff_ffff_ff80);
    assert_eq!(machine.register(Gpr::Rsi), 0xffff_ffff_ffff_ff80);
    assert_eq!(machine.register(Gpr::Rdi), 0xffff_ffff_ffff_ff80);
    assert_eq!(machine.register(Gpr::R8), 0x80);
    assert_eq!(
        encode_gpr(&[GprInst::LoadExtend {
            from: GprWidth::W32,
            to: GprWidth::W32,
            sign: false,
            dst: Gpr::Rax,
            base: Gpr::Rcx,
            disp: 0,
        }]),
        Err(GprError::Unsupported("this extension form"))
    );
}

#[test]
fn allocated_call_sources_feed_the_callback_simulation_and_assembler() {
    use crate::air::{
        AllocateOptions, BankBudget, Block, Code, Inst, Mention, Role, allocate, resolve_tmp,
    };
    let a = crate::air::Tmp::gp(10);
    let b = crate::air::Tmp::gp(11);
    let c = crate::air::Tmp::fp(10);
    let d = crate::air::Tmp::fp(11);
    let code = Code::new([Block::new(
        [
            Inst::mentions([Mention::new(a, Role::Def)]),
            Inst::mentions([Mention::new(b, Role::Def)]),
            Inst::mentions([Mention::new(c, Role::Def)]),
            Inst::mentions([Mention::new(d, Role::Def)]),
            Inst::mentions([Mention::new(a, Role::Use)]),
            Inst::mentions([Mention::new(b, Role::Use)]),
            Inst::mentions([Mention::new(c, Role::Use)]),
            Inst::mentions([Mention::new(d, Role::Use)]),
        ],
        [],
    )]);
    let options = AllocateOptions {
        gp: BankBudget {
            palette: vec![0, 1],
            widths: [(a, 8), (b, 8)].into(),
            ..BankBudget::default()
        },
        fp: BankBudget {
            palette: vec![0, 1],
            widths: [(c, 8), (d, 8)].into(),
            ..BankBudget::default()
        },
        ..AllocateOptions::default()
    };
    let allocation = allocate(&code, &options).unwrap();
    let a_place = resolve_tmp(a, &allocation).unwrap();
    let b_place = resolve_tmp(b, &allocation).unwrap();
    let c_place = resolve_tmp(c, &allocation).unwrap();
    let d_place = resolve_tmp(d, &allocation).unwrap();
    let (Place::Reg(a_reg), Place::Reg(b_reg), Place::Xmm(c_xmm), Place::Xmm(d_xmm)) =
        (a_place, b_place, c_place, d_place)
    else {
        panic!("the allocated sources must be registers");
    };
    let arguments = [
        CallArgument {
            value: CValue::Int64,
            source: CallSource::Gp(a_reg),
        },
        CallArgument {
            value: CValue::Double,
            source: CallSource::Xmm(c_xmm),
        },
        CallArgument {
            value: CValue::Int64,
            source: CallSource::Gp(b_reg),
        },
        CallArgument {
            value: CValue::Double,
            source: CallSource::Xmm(d_xmm),
        },
    ];
    let sequence = plan_call(
        CallingConvention::LinuxX64SysV,
        CallTarget::Reg(Gpr::Rax),
        &arguments,
        CReturn::Value(CValue::Void),
        &[-8, -16, -24, -32],
        &[],
        &[],
        Gpr::R11,
        Xmm::Xmm15,
    )
    .unwrap();
    let mut machine = Machine::default();
    machine.set_gp(a_reg, 0x100);
    machine.set_gp(b_reg, 0x200);
    machine.set_xmm(c_xmm, 1.5f64.to_bits());
    machine.set_xmm(d_xmm, 2.5f64.to_bits());
    let record = CallbackRecord {
        gp_args: vec![0x100, 0x200],
        fp_args: vec![1.5f64.to_bits(), 2.5f64.to_bits()],
        ..CallbackRecord::default()
    };
    let observation = simulate_call(&sequence, &mut machine, &record).unwrap();
    assert_eq!(observation.gp_args, vec![0x100, 0x200]);
    assert_eq!(
        observation.fp_args,
        vec![1.5f64.to_bits(), 2.5f64.to_bits()]
    );
    let instructions = sequence.instructions();
    let encoded = encode_gpr(&instructions).unwrap();
    let lines: Vec<String> = instructions
        .iter()
        .map(|inst| att_instruction(*inst).expect("allocated call instruction"))
        .collect();
    assert_eq!(encoded.bytes, assemble(&lines));
}

#[test]
fn allocated_vector_temporaries_lower_to_xmm_or_sixteen_byte_spills() {
    use crate::air::{
        AllocateOptions, BankBudget, Block, Code, Inst, Mention, Role, allocate, resolve_tmp,
    };
    let a = crate::air::Tmp::fp(12);
    let b = crate::air::Tmp::fp(13);
    let code = Code::new([Block::new(
        [
            Inst::mentions([Mention::new(a, Role::Def)]),
            Inst::mentions([Mention::new(b, Role::Def)]),
            Inst::mentions([Mention::new(a, Role::Use)]),
            Inst::mentions([Mention::new(b, Role::Use)]),
        ],
        [],
    )]);
    let options = AllocateOptions {
        fp: BankBudget {
            palette: vec![0],
            widths: [(a, 16), (b, 16)].into(),
            ..BankBudget::default()
        },
        ..AllocateOptions::default()
    };
    let allocation = allocate(&code, &options).unwrap();
    let a_place = resolve_tmp(a, &allocation).unwrap();
    let b_place = resolve_tmp(b, &allocation).unwrap();
    let (register_place, stack_place) = match (a_place, b_place) {
        (reg @ Place::Xmm(_), stack @ Place::Stack { .. })
        | (stack @ Place::Stack { .. }, reg @ Place::Xmm(_)) => (reg, stack),
        _ => panic!("one vector temporary must spill"),
    };
    let Place::Xmm(_) = register_place else {
        unreachable!()
    };
    let lowered = lower_procedure(
        &[
            AllocatedInst::VecMove {
                dst: stack_place,
                src: register_place,
                aligned: false,
            },
            AllocatedInst::VecMove {
                dst: register_place,
                src: stack_place,
                aligned: true,
            },
            AllocatedInst::VecLogical {
                op: VecLogicalOp::Xor,
                dst: register_place,
                src: register_place,
            },
            AllocatedInst::VecArith {
                op: VecArithOp::AddQ,
                dst: register_place,
                src: register_place,
            },
            AllocatedInst::Return,
        ],
        None,
    )
    .unwrap();
    assert!(matches!(
        lowered[0],
        GprInst::VecStore { src: Xmm::Xmm0, .. }
    ));
    assert!(matches!(
        lowered[1],
        GprInst::VecMove {
            src: VecOperand::Memory { .. },
            ..
        }
    ));
    assert!(matches!(lowered[2], GprInst::VecLogical { .. }));
    assert!(matches!(lowered[3], GprInst::VecArith { .. }));
    assert_eq!(
        lower_procedure(
            &[AllocatedInst::VecMove {
                dst: Place::Reg(Gpr::Rax),
                src: Place::Xmm(Xmm::Xmm0),
                aligned: false,
            }],
            None,
        ),
        Err(ProcedureError::Gpr(GprError::Unsupported(
            "this vector move form"
        )))
    );
}

#[test]
fn float_vector_and_composite_call_arguments_are_placed_and_observed() {
    let gp_sources = [Gpr::R10, Gpr::R11];
    let float_sources = [Xmm::Xmm0, Xmm::Xmm1, Xmm::Xmm2];
    let double_sources = [Xmm::Xmm3, Xmm::Xmm4, Xmm::Xmm5];
    let vec_sources = [Xmm::Xmm6, Xmm::Xmm7, Xmm::Xmm8];
    let float_bits = [1.5f32.to_bits(), 2.5f32.to_bits(), 3.5f32.to_bits()];
    let double_bits = [1.5f64.to_bits(), 2.5f64.to_bits(), 3.5f64.to_bits()];
    let vec_values = [
        0x0123_4567_89ab_cdef_fedc_ba98_7654_3210_u128,
        0x1111_2222_3333_4444_aaaa_bbbb_cccc_dddd_u128,
        0x9999_8888_7777_6666_5555_4444_3333_2222_u128,
    ];
    let mut arguments = Vec::new();
    for source in gp_sources {
        arguments.push(CallArgument {
            value: CValue::Int64,
            source: CallSource::Gp(source),
        });
    }
    for source in float_sources {
        arguments.push(CallArgument {
            value: CValue::Float,
            source: CallSource::Xmm(source),
        });
    }
    for source in double_sources {
        arguments.push(CallArgument {
            value: CValue::Double,
            source: CallSource::Xmm(source),
        });
    }
    for source in vec_sources {
        arguments.push(CallArgument {
            value: CValue::V128,
            source: CallSource::Xmm(source),
        });
    }
    let arg_slots = [-8, -16, -24, -32, -40, -48, -56, -64, -128, -144, -160];
    let sequence = plan_call(
        CallingConvention::LinuxX64SysV,
        CallTarget::Reg(Gpr::Rax),
        &arguments,
        CReturn::Pair(CValue::Double, CValue::Double),
        &arg_slots,
        &[(Gpr::R12, -72)],
        &[(Xmm::Xmm9, -80)],
        Gpr::R11,
        Xmm::Xmm15,
    )
    .unwrap();
    assert!(sequence.plan.args.iter().any(|place| matches!(
        place,
        CPlace::Stack {
            bank: Bank::Fp,
            width: 16,
            ..
        }
    )));
    assert_eq!(
        sequence
            .plan
            .args
            .iter()
            .filter(|place| matches!(place, CPlace::Stack { .. }))
            .count(),
        1
    );

    let mut machine = Machine::default();
    machine.set_gp(Gpr::R10, 0x100);
    machine.set_gp(Gpr::R11, 0x200);
    for (index, source) in float_sources.iter().enumerate() {
        machine.set_xmm(*source, u64::from(float_bits[index]));
    }
    for (index, source) in double_sources.iter().enumerate() {
        machine.set_xmm(*source, double_bits[index]);
    }
    for (index, source) in vec_sources.iter().enumerate() {
        machine.set_vector(*source, vec_values[index]);
    }
    machine.set_gp(Gpr::R12, 0xdead);
    machine.set_xmm(Xmm::Xmm9, 0xbeef);

    let record = CallbackRecord {
        gp_args: vec![0x100, 0x200],
        float_args: float_bits.iter().map(|bits| u64::from(*bits)).collect(),
        fp_args: double_bits.to_vec(),
        vec_args: vec_values.to_vec(),
        fp_return: vec![4.5f64.to_bits(), 5.5f64.to_bits()],
        gp_clobbers: vec![(Gpr::R12, 0)],
        fp_clobbers: vec![(Xmm::Xmm9, 0)],
        ..CallbackRecord::default()
    };
    let observation = simulate_call(&sequence, &mut machine, &record).unwrap();
    assert_eq!(observation.gp_args, vec![0x100, 0x200]);
    assert_eq!(
        observation.float_args,
        float_bits
            .iter()
            .map(|bits| u64::from(*bits))
            .collect::<Vec<_>>()
    );
    assert_eq!(observation.fp_args, double_bits.to_vec());
    assert_eq!(observation.vec_args, vec_values.to_vec());
    assert_eq!(machine.regs[Gpr::R12 as usize], 0xdead);
    assert_eq!(machine.fregs[Xmm::Xmm9.code() as usize], 0xbeef);
    assert_eq!(f64::from_bits(machine.fregs[0]), 4.5);
    assert_eq!(f64::from_bits(machine.fregs[1]), 5.5);

    let instructions = sequence.instructions();
    let encoded = encode_gpr(&instructions).unwrap();
    let lines: Vec<String> = instructions
        .iter()
        .map(|inst| att_instruction(*inst).expect("mixed ABI instruction"))
        .collect();
    assert_eq!(encoded.bytes, assemble(&lines));
}

#[test]
fn vector_call_results_and_alignment_refusals_are_checked() {
    let arguments = [CallArgument {
        value: CValue::V128,
        source: CallSource::Xmm(Xmm::Xmm0),
    }];
    let sequence = plan_call(
        CallingConvention::LinuxX64SysV,
        CallTarget::Reg(Gpr::Rax),
        &arguments,
        CReturn::Value(CValue::V128),
        &[-16],
        &[],
        &[],
        Gpr::R11,
        Xmm::Xmm15,
    )
    .unwrap();
    assert_eq!(sequence.plan.results.len(), 1);
    assert_eq!(sequence.plan.results[0].width(), 16);
    let mut machine = Machine::default();
    machine.set_vector(Xmm::Xmm0, 0x1234_5678_9abc_def0_1122_3344_5566_7788);
    let record = CallbackRecord {
        vec_args: vec![0x1234_5678_9abc_def0_1122_3344_5566_7788],
        vec_return: vec![0xaaaa_bbbb_cccc_dddd_eeee_ffff_0000_1111],
        ..CallbackRecord::default()
    };
    simulate_call(&sequence, &mut machine, &record).unwrap();
    assert_eq!(
        machine.vector(Xmm::Xmm0),
        0xaaaa_bbbb_cccc_dddd_eeee_ffff_0000_1111
    );

    let mut nine = Vec::new();
    for _ in 0..9 {
        nine.push(CallArgument {
            value: CValue::V128,
            source: CallSource::Xmm(Xmm::Xmm0),
        });
    }
    let slots: Vec<i32> = (0..9).map(|index| -16 - 16 * index).collect();
    let nine = plan_call(
        CallingConvention::LinuxX64SysV,
        CallTarget::Reg(Gpr::Rax),
        &nine,
        CReturn::Value(CValue::Void),
        &slots,
        &[],
        &[],
        Gpr::R11,
        Xmm::Xmm15,
    )
    .unwrap();
    let mut misaligned = Machine::default();
    misaligned.set_gp(Gpr::Rsp, 8);
    let record = CallbackRecord::default();
    assert_eq!(
        simulate_call(&nine, &mut misaligned, &record),
        Err(CallError::StackAlignment(8))
    );

    assert_eq!(
        plan_call(
            CallingConvention::LinuxX64SysV,
            CallTarget::Reg(Gpr::Rax),
            &[CallArgument {
                value: CValue::V128,
                source: CallSource::Xmm(Xmm::Xmm0),
            }],
            CReturn::Value(CValue::Void),
            &[-8],
            &[],
            &[],
            Gpr::R11,
            Xmm::Xmm15,
        ),
        Err(CallError::Alignment(-8))
    );
}

#[test]
fn composite_return_places_follow_ss_e_classification() {
    let argument = [CallArgument {
        value: CValue::Int64,
        source: CallSource::Gp(Gpr::R10),
    }];
    let mixed = plan_call(
        CallingConvention::LinuxX64SysV,
        CallTarget::Reg(Gpr::Rax),
        &argument,
        CReturn::Pair(CValue::Int64, CValue::Double),
        &[-8],
        &[],
        &[],
        Gpr::R11,
        Xmm::Xmm15,
    )
    .unwrap();
    assert_eq!(mixed.plan.results.len(), 2);
    assert_eq!(mixed.plan.results[0].bank(), Bank::Gp);
    assert_eq!(mixed.plan.results[1].bank(), Bank::Fp);
    let mut machine = Machine::default();
    machine.set_gp(Gpr::R10, 1);
    let record = CallbackRecord {
        gp_args: vec![1],
        gp_return: vec![0x55],
        fp_return: vec![6.5f64.to_bits()],
        ..CallbackRecord::default()
    };
    simulate_call(&mixed, &mut machine, &record).unwrap();
    assert_eq!(machine.register(Gpr::Rax), 0x55);
    assert_eq!(f64::from_bits(machine.fregs[0]), 6.5);

    assert_eq!(
        plan_call(
            CallingConvention::LinuxX64SysV,
            CallTarget::Reg(Gpr::Rax),
            &argument,
            CReturn::Pair(CValue::V128, CValue::Double),
            &[-8],
            &[],
            &[],
            Gpr::R11,
            Xmm::Xmm15,
        ),
        Err(CallError::Unsupported("this composite return"))
    );
    assert_eq!(
        plan_call(
            CallingConvention::LinuxX64SysV,
            CallTarget::Reg(Gpr::Rax),
            &argument,
            CReturn::Value(CValue::Tuple),
            &[-8],
            &[],
            &[],
            Gpr::R11,
            Xmm::Xmm15,
        ),
        Err(CallError::Unsupported("a composite return"))
    );
}

#[test]
fn callback_exceptions_and_cancellation_restore_preserved_state() {
    let arguments = [CallArgument {
        value: CValue::Int64,
        source: CallSource::Gp(Gpr::R10),
    }];
    let sequence = plan_call(
        CallingConvention::LinuxX64SysV,
        CallTarget::Reg(Gpr::Rax),
        &arguments,
        CReturn::Value(CValue::Void),
        &[-8],
        &[(Gpr::R12, -16)],
        &[(Xmm::Xmm9, -24)],
        Gpr::R11,
        Xmm::Xmm15,
    )
    .unwrap();
    for (record, expected) in [
        (
            CallbackRecord {
                gp_args: vec![5],
                exception: Some(0xdead),
                gp_clobbers: vec![(Gpr::R12, 0)],
                fp_clobbers: vec![(Xmm::Xmm9, 0)],
                ..CallbackRecord::default()
            },
            CallError::CallbackException(0xdead),
        ),
        (
            CallbackRecord {
                gp_args: vec![5],
                cancel: true,
                gp_clobbers: vec![(Gpr::R12, 0)],
                fp_clobbers: vec![(Xmm::Xmm9, 0)],
                ..CallbackRecord::default()
            },
            CallError::Cancelled,
        ),
    ] {
        let mut machine = Machine::default();
        machine.set_gp(Gpr::R10, 5);
        machine.set_gp(Gpr::R12, 0x1234);
        machine.set_xmm(Xmm::Xmm9, 0x5678);
        assert_eq!(
            simulate_call(&sequence, &mut machine, &record),
            Err(expected)
        );
        assert_eq!(machine.regs[Gpr::R12 as usize], 0x1234);
        assert_eq!(machine.fregs[Xmm::Xmm9.code() as usize], 0x5678);
    }
}

fn nested_chain(depth: usize, sequence: &CallSequence) -> CallbackRecord {
    let mut record = CallbackRecord::default();
    if depth > 0 {
        record
            .nested_calls
            .push((sequence.clone(), nested_chain(depth - 1, sequence)));
    }
    record
}

#[test]
fn nested_marshaling_is_depth_bounded_and_restores_the_outer_caller() {
    let nested = plan_call(
        CallingConvention::LinuxX64SysV,
        CallTarget::Reg(Gpr::Rax),
        &[],
        CReturn::Value(CValue::Void),
        &[],
        &[],
        &[],
        Gpr::R11,
        Xmm::Xmm15,
    )
    .unwrap();
    let outer = plan_call(
        CallingConvention::LinuxX64SysV,
        CallTarget::Reg(Gpr::Rax),
        &[],
        CReturn::Value(CValue::Void),
        &[],
        &[(Gpr::R12, -8)],
        &[],
        Gpr::R11,
        Xmm::Xmm15,
    )
    .unwrap();
    let mut machine = Machine::default();
    machine.set_gp(Gpr::R12, 0xabcd);
    let record = nested_chain(MAX_CALL_DEPTH, &nested);
    let observation = simulate_call(&outer, &mut machine, &record).unwrap();
    assert_eq!(observation.records, MAX_CALL_DEPTH + 1);
    assert_eq!(machine.regs[Gpr::R12 as usize], 0xabcd);

    let mut machine = Machine::default();
    machine.set_gp(Gpr::R12, 0xabcd);
    let too_deep = nested_chain(MAX_CALL_DEPTH + 1, &nested);
    assert_eq!(
        simulate_call(&outer, &mut machine, &too_deep),
        Err(CallError::Depth)
    );
    assert_eq!(machine.regs[Gpr::R12 as usize], 0xabcd);
}

#[test]
fn lane_arithmetic_and_shifts_stay_within_each_lane() {
    let program = [
        GprInst::VecLaneArith {
            op: LaneOp::Add,
            width: LaneWidth::L8,
            dst: Xmm::Xmm0,
            src: Xmm::Xmm1,
        },
        GprInst::VecLaneArith {
            op: LaneOp::Sub,
            width: LaneWidth::L16,
            dst: Xmm::Xmm0,
            src: Xmm::Xmm2,
        },
        GprInst::VecLaneArith {
            op: LaneOp::Add,
            width: LaneWidth::L32,
            dst: Xmm::Xmm3,
            src: Xmm::Xmm4,
        },
        GprInst::VecShift {
            width: LaneWidth::L16,
            kind: VecShiftKind::Left,
            count: VecShiftCount::Imm(4),
            dst: Xmm::Xmm5,
        },
        GprInst::VecShift {
            width: LaneWidth::L32,
            kind: VecShiftKind::RightLogical,
            count: VecShiftCount::Imm(1),
            dst: Xmm::Xmm6,
        },
        GprInst::VecShift {
            width: LaneWidth::L32,
            kind: VecShiftKind::RightArithmetic,
            count: VecShiftCount::Xmm(Xmm::Xmm7),
            dst: Xmm::Xmm8,
        },
        GprInst::VecShift {
            width: LaneWidth::L64,
            kind: VecShiftKind::Left,
            count: VecShiftCount::Xmm(Xmm::Xmm7),
            dst: Xmm::Xmm9,
        },
        GprInst::Ret,
    ];
    let mut machine = Machine::default();
    machine.set_vector(
        Xmm::Xmm0,
        u128::from(0xffff_ffff_ffff_ffff_u64) | (u128::from(0xffff_ffff_ffff_ffff_u64) << 64),
    );
    machine.set_vector(
        Xmm::Xmm1,
        u128::from(0x0101_0101_0101_0101_u64) | (u128::from(0x0101_0101_0101_0101_u64) << 64),
    );
    machine.set_vector(
        Xmm::Xmm2,
        u128::from(0x0001_0001_0001_0001_u64) | (u128::from(0x0001_0001_0001_0001_u64) << 64),
    );
    machine.set_vector(Xmm::Xmm3, u128::from(0xffff_ffff_u64));
    machine.set_vector(Xmm::Xmm4, u128::from(1_u64));
    machine.set_vector(Xmm::Xmm5, u128::from(0x8001_8001_8001_8001_u64));
    machine.set_vector(Xmm::Xmm6, u128::from(0x8000_0000_u64));
    machine.set_vector(Xmm::Xmm7, u128::from(1_u64));
    machine.set_vector(Xmm::Xmm8, u128::from(0xffff_fffe_u64));
    machine.set_vector(Xmm::Xmm9, u128::from(0x8000_0000_0000_0001_u64));
    machine.execute(&program).unwrap();
    assert_eq!(
        machine.vector(Xmm::Xmm0),
        u128::from(0xffff_ffff_ffff_ffff_u64) | (u128::from(0xffff_ffff_ffff_ffff_u64) << 64)
    );
    assert_eq!(machine.vector(Xmm::Xmm3), 0);
    assert_eq!(
        machine.vector(Xmm::Xmm5),
        u128::from(0x0010_0010_0010_0010_u64)
    );
    assert_eq!(machine.vector(Xmm::Xmm6), u128::from(0x4000_0000_u64));
    assert_eq!(machine.vector(Xmm::Xmm8), u128::from(0xffff_ffff_u64));
    assert_eq!(
        machine.vector(Xmm::Xmm9),
        u128::from(0x0000_0000_0000_0002_u64)
    );
}

#[test]
fn decoded_indexed_unaligned_and_lane_forms_match_the_model() {
    let program = [
        GprInst::UnalignedStore {
            src: Xmm::Xmm0,
            base: Gpr::Rbp,
            disp: -32,
        },
        GprInst::VecMoveIndexed {
            dst: Xmm::Xmm1,
            base: Gpr::Rax,
            index: Gpr::Rcx,
            scale: 8,
            disp: 0,
        },
        GprInst::VecLaneArith {
            op: LaneOp::Add,
            width: LaneWidth::L8,
            dst: Xmm::Xmm1,
            src: Xmm::Xmm2,
        },
        GprInst::VecShift {
            width: LaneWidth::L16,
            kind: VecShiftKind::Left,
            count: VecShiftCount::Imm(2),
            dst: Xmm::Xmm1,
        },
        GprInst::VecStoreIndexed {
            src: Xmm::Xmm1,
            base: Gpr::Rax,
            index: Gpr::Rcx,
            scale: 8,
            disp: 0,
        },
        GprInst::UnalignedMove {
            dst: Xmm::Xmm3,
            src: VecOperand::Memory {
                base: Gpr::Rbp,
                disp: -32,
            },
        },
        GprInst::Ret,
    ];
    assert_round_trip(&program, |machine| {
        machine.vregs[0] = 0x0123_4567_89ab_cdef_fedc_ba98_7654_3210;
        machine.vregs[1] = 0x1111_2222_3333_4444_5555_6666_7777_8888;
        machine.vregs[2] = 0x0101_0101_0101_0101_0101_0101_0101_0101;
        machine.set_gp(Gpr::Rax, 0);
        machine.set_gp(Gpr::Rcx, 1);
        machine.memory.insert(8, 0xaaaa_bbbb_cccc_dddd);
        machine.memory.insert(16, 0xeeee_ffff_0000_1111);
    });
}

#[test]
fn shuffle_compare_and_cmpsd_cover_nan_and_signed_zero() {
    let program = [
        GprInst::VecShuffle {
            selector: 0x1b,
            dst: Xmm::Xmm0,
            src: Xmm::Xmm1,
        },
        GprInst::VecCompare {
            width: LaneWidth::L32,
            kind: VecCompareKind::Eq,
            dst: Xmm::Xmm2,
            src: Xmm::Xmm3,
        },
        GprInst::VecCompare {
            width: LaneWidth::L32,
            kind: VecCompareKind::Gt,
            dst: Xmm::Xmm4,
            src: Xmm::Xmm5,
        },
        GprInst::Cmpsd {
            predicate: CmpsdPredicate::Eq,
            dst: Xmm::Xmm6,
            src: FpOperand::Reg(Xmm::Xmm7),
        },
        GprInst::Cmpsd {
            predicate: CmpsdPredicate::Lt,
            dst: Xmm::Xmm8,
            src: FpOperand::Reg(Xmm::Xmm9),
        },
        GprInst::Cmpsd {
            predicate: CmpsdPredicate::Unordered,
            dst: Xmm::Xmm10,
            src: FpOperand::Reg(Xmm::Xmm11),
        },
        GprInst::Cmpsd {
            predicate: CmpsdPredicate::Ordered,
            dst: Xmm::Xmm12,
            src: FpOperand::Reg(Xmm::Xmm13),
        },
        GprInst::Cmpsd {
            predicate: CmpsdPredicate::NotEqual,
            dst: Xmm::Xmm14,
            src: FpOperand::Reg(Xmm::Xmm15),
        },
        GprInst::Ret,
    ];
    let seed = |machine: &mut Machine| {
        machine.vregs[Xmm::Xmm1.code() as usize] = u128::from(0x1111_1111_u64)
            | (u128::from(0x2222_2222_u64) << 32)
            | (u128::from(0x3333_3333_u64) << 64)
            | (u128::from(0x4444_4444_u64) << 96);
        machine.vregs[Xmm::Xmm2.code() as usize] =
            u128::from(0x1_u64) | (u128::from(0x2_u64) << 32);
        machine.vregs[Xmm::Xmm3.code() as usize] =
            u128::from(0x1_u64) | (u128::from(0x3_u64) << 32);
        machine.vregs[Xmm::Xmm4.code() as usize] = u128::from(0xffff_ffff_u64);
        machine.vregs[Xmm::Xmm5.code() as usize] = u128::from(0xffff_fffe_u64);
        machine.vregs[Xmm::Xmm6.code() as usize] = 0x5555_5555_5555_5555_0000_0000_0000_0000;
        machine.set_xmm(Xmm::Xmm6, 0.0f64.to_bits());
        machine.set_xmm(Xmm::Xmm7, (-0.0f64).to_bits());
        machine.set_xmm(Xmm::Xmm8, (-1.0f64).to_bits());
        machine.set_xmm(Xmm::Xmm9, 0.0f64.to_bits());
        machine.set_xmm(Xmm::Xmm10, f64::NAN.to_bits());
        machine.set_xmm(Xmm::Xmm11, 1.0f64.to_bits());
        machine.set_xmm(Xmm::Xmm12, f64::NAN.to_bits());
        machine.set_xmm(Xmm::Xmm13, 1.0f64.to_bits());
        machine.set_xmm(Xmm::Xmm14, f64::NAN.to_bits());
        machine.set_xmm(Xmm::Xmm15, f64::NAN.to_bits());
    };
    let mut machine = Machine::default();
    seed(&mut machine);
    machine.execute(&program).unwrap();
    assert_eq!(
        machine.vector(Xmm::Xmm0),
        u128::from(0x4444_4444_u64)
            | (u128::from(0x3333_3333_u64) << 32)
            | (u128::from(0x2222_2222_u64) << 64)
            | (u128::from(0x1111_1111_u64) << 96)
    );
    assert_eq!(
        machine.vector(Xmm::Xmm2),
        0xffff_ffff_ffff_ffff_0000_0000_ffff_ffff_u128
    );
    assert_eq!(machine.vector(Xmm::Xmm4), u128::from(0xffff_ffff_u64));
    assert_eq!(machine.xmm(Xmm::Xmm6), u64::MAX);
    assert_eq!(
        machine.vector(Xmm::Xmm6) >> 64,
        u128::from(0x5555_5555_5555_5555_u64)
    );
    assert_eq!(machine.xmm(Xmm::Xmm8), u64::MAX);
    assert_eq!(machine.xmm(Xmm::Xmm10), u64::MAX);
    assert_eq!(machine.xmm(Xmm::Xmm12), 0);
    assert_eq!(machine.xmm(Xmm::Xmm14), u64::MAX);
    assert_round_trip(&program, seed);
}

#[test]
fn allocated_lane_shuffle_and_compare_forms_lower() {
    let lowered = lower_procedure(
        &[
            AllocatedInst::VecLaneArith {
                op: LaneOp::Add,
                width: LaneWidth::L8,
                dst: Place::Xmm(Xmm::Xmm0),
                src: Place::Xmm(Xmm::Xmm1),
            },
            AllocatedInst::VecShift {
                width: LaneWidth::L16,
                kind: VecShiftKind::Left,
                count: VecShiftCount::Imm(2),
                dst: Place::Xmm(Xmm::Xmm0),
            },
            AllocatedInst::VecShuffle {
                selector: 0x1b,
                dst: Place::Xmm(Xmm::Xmm0),
                src: Place::Xmm(Xmm::Xmm1),
            },
            AllocatedInst::VecCompare {
                width: LaneWidth::L32,
                kind: VecCompareKind::Eq,
                dst: Place::Xmm(Xmm::Xmm0),
                src: Place::Xmm(Xmm::Xmm1),
            },
            AllocatedInst::Cmpsd {
                predicate: CmpsdPredicate::Eq,
                dst: Place::Xmm(Xmm::Xmm0),
                src: Place::Xmm(Xmm::Xmm1),
            },
            AllocatedInst::Return,
        ],
        None,
    )
    .unwrap();
    assert!(matches!(lowered[0], GprInst::VecLaneArith { .. }));
    assert!(matches!(lowered[1], GprInst::VecShift { .. }));
    assert!(matches!(lowered[2], GprInst::VecShuffle { .. }));
    assert!(matches!(lowered[3], GprInst::VecCompare { .. }));
    assert!(matches!(lowered[4], GprInst::Cmpsd { .. }));
    assert!(!encode_gpr(&lowered).unwrap().bytes.is_empty());
    assert_eq!(
        lower_procedure(
            &[AllocatedInst::VecLaneArith {
                op: LaneOp::Add,
                width: LaneWidth::L8,
                dst: Place::Reg(Gpr::Rax),
                src: Place::Xmm(Xmm::Xmm0),
            }],
            None,
        ),
        Err(ProcedureError::MemoryOperand)
    );
}

#[test]
fn float_stack_overflow_keeps_the_low_32_bit_value() {
    let values: Vec<u64> = (1..=9)
        .map(|value| u64::from((value as f32).to_bits()))
        .collect();
    let arguments: Vec<CallArgument> = (0..9)
        .map(|index| CallArgument {
            value: CValue::Float,
            source: CallSource::Xmm(xmm_from_index(index).unwrap()),
        })
        .collect();
    let slots: Vec<i32> = (0..9).map(|index| -8 - 8 * index).collect();
    let sequence = plan_call(
        CallingConvention::LinuxX64SysV,
        CallTarget::Reg(Gpr::Rax),
        &arguments,
        CReturn::Value(CValue::Void),
        &slots,
        &[],
        &[],
        Gpr::R11,
        Xmm::Xmm15,
    )
    .unwrap();
    assert_eq!(
        sequence
            .plan
            .args
            .iter()
            .filter(|place| matches!(place, CPlace::Stack { width: 4, .. }))
            .count(),
        1
    );
    let mut machine = Machine::default();
    for (index, value) in values.iter().copied().enumerate() {
        machine.set_xmm(xmm_from_index(index as u32).unwrap(), value);
    }
    let record = CallbackRecord {
        float_args: values[..8].to_vec(),
        stack_args: vec![values[8]],
        ..CallbackRecord::default()
    };
    let observation = simulate_call(&sequence, &mut machine, &record).unwrap();
    assert_eq!(observation.float_args, values[..8]);
    assert_eq!(observation.stack_args, vec![values[8]]);
}
