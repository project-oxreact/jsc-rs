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
        GprInst::Load64 {
            dst: Gpr::R8,
            base: Gpr::Rbp,
            disp: -8,
        },
        GprInst::Store64 {
            src: Gpr::R8,
            base: Gpr::Rbp,
            disp: -8,
        },
        GprInst::Ret,
    ];
    let encoded = encode_gpr(&program).unwrap();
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

fn att_reg(register: Gpr, width: GprWidth) -> &'static str {
    match width {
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
        GprWidth::W32 => "l",
        GprWidth::W64 => "q",
    }
}

fn att_instruction(inst: GprInst) -> Option<String> {
    let line = match inst {
        GprInst::Label(label) => format!(".L{}:", label.0),
        GprInst::Move { width, dst, src } => {
            let mnemonic = match (width, src) {
                (GprWidth::W64, GprOperand::Imm(_)) => "movabsq",
                (GprWidth::W64, GprOperand::Reg(_)) => "movq",
                (GprWidth::W32, _) => "movl",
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
        GprInst::Load64 { dst, base, disp } => {
            format!("movq {}({}), {}", disp, att_gp(base), att_gp(dst))
        }
        GprInst::Store64 { src, base, disp } => {
            format!("movq {}, {}({})", att_gp(src), disp, att_gp(base))
        }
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
        GprInst::Load64 {
            dst: Gpr::R8,
            base: Gpr::Rbp,
            disp: -8,
        },
        GprInst::Store64 {
            src: Gpr::R8,
            base: Gpr::Rbp,
            disp: -16,
        },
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
