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

fn att_mem_disp(disp: i32) -> String {
    if disp == 0 {
        String::new()
    } else {
        disp.to_string()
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
        GprInst::Load {
            width,
            dst,
            base,
            disp,
        } => format!(
            "mov{} {}({}), {}",
            att_mnemonic(width),
            disp,
            att_gp(base),
            att_reg(dst, width)
        ),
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
        GprInst::SlowExit(_) => return None,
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
        Err(GprError::CallAddress(AddressError::IndexRegister))
    );
    assert_eq!(
        encode_gpr(&[GprInst::Call(CallTarget::Index {
            base: Gpr::Rax,
            index: Gpr::Rcx,
            scale: 3,
            disp: 0,
        })]),
        Err(GprError::CallAddress(AddressError::Scale { scale: 3 }))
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
        Err(GprError::CallAddress(AddressError::IndexRegister))
    );
    assert_eq!(
        call_inst(CCallee::Index {
            base: Tmp::gp(0),
            index: Tmp::gp(1),
            scale: 3,
            offset: 0,
        }),
        Err(GprError::CallAddress(AddressError::Scale { scale: 3 }))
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
