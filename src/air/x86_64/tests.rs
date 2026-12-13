// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//! Fixtures for the Air GPR encoder: each program is encoded and the same
//! instructions are handed to the local GNU assembler, then the two byte
//! streams must be identical. The small unit programs below also pin the
//! exact bytes and the checked label fixups.

use super::*;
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
