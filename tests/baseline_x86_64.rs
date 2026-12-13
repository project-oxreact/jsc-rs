// SPDX-License-Identifier: BSD-3-Clause
// Original Rust test suite (see LICENSE).

use jsc_rs::baseline::x86_64::{
    BranchKind, EncodeError, EncodedFastPath, Gpr, LinkError, NUMBER_TAG, RegisterContract,
    SlowExitLabel, X86_64Encoder, Xmm, encode_arith, encode_arith_with_contract, patch_rel32,
};
use jsc_rs::baseline::{
    AddInput, AddStepOutcome, BinaryArithOp, BinaryArithPlan, BinaryArithProfile, DirectSlowReason,
    FallbackReason, FastOperandLoads, FastPathStep, LoweringContext, OP_ADD, OperandReload,
    OperandSide, ResultType, SlowPathEntry, VirtualRegister, lower_block_arith,
    lower_function_arith, lower_op_add_at, lower_script_adds, lower_script_arith,
    lower_script_subs,
};
use jsc_rs::bytecode::{Value, Width};
use jsc_rs::compiler::compile;
use jsc_rs::emitter::Emitter;
use jsc_rs::interpreter::RuntimeValue;
use jsc_rs::values::ValueBits;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempFile {
    path: PathBuf,
}

impl TempFile {
    fn new(prefix: &str, ext: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"));
        fs::create_dir_all(dir).expect("create cargo target tmp dir");
        let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let path = dir.join(format!("{prefix}_{pid}_{id}.{ext}"));
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DisasmInsn {
    offset: usize,
    bytes: Vec<u8>,
    text: String,
}

fn disassemble_x86_64(bytes: &[u8]) -> Vec<DisasmInsn> {
    let bin = TempFile::new("baseline_x86_64_disasm", "bin");
    fs::write(bin.path(), bytes).expect("write raw x86-64 bytes for objdump");

    let output = Command::new("objdump")
        .args(["-D", "-b", "binary", "-m", "i386:x86-64", "-M", "intel"])
        .arg(bin.path())
        .output()
        .expect("invoke system objdump for independent x86-64 verification");
    assert!(
        output.status.success(),
        "objdump failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let stdout = String::from_utf8(output.stdout).expect("objdump utf-8 output");
    let mut insns: Vec<DisasmInsn> = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        let Some((addr_part, rest)) = trimmed.split_once(":\t") else {
            continue;
        };
        let Ok(offset) = usize::from_str_radix(addr_part.trim(), 16) else {
            continue;
        };
        let mut parts = rest.split('\t');
        let hex_part = parts.next().unwrap_or("").trim();
        let insn_part = parts.next().unwrap_or("").trim();
        let parsed_bytes: Vec<u8> = hex_part
            .split_whitespace()
            .map(|tok| u8::from_str_radix(tok, 16).expect("valid objdump hex byte"))
            .collect();
        if insn_part.is_empty() {
            if let Some(prev) = insns.last_mut() {
                prev.bytes.extend_from_slice(&parsed_bytes);
            }
            continue;
        }
        let normalized = insn_part.split_whitespace().collect::<Vec<_>>().join(" ");
        insns.push(DisasmInsn {
            offset,
            bytes: parsed_bytes,
            text: normalized,
        });
    }

    let total_decoded: usize = insns.iter().map(|i| i.bytes.len()).sum();
    assert_eq!(
        total_decoded,
        bytes.len(),
        "objdump decoded {total_decoded} bytes out of {}:\n{stdout}",
        bytes.len()
    );
    insns
}

fn assemble_x86_64_intel(asm: &str) -> Vec<u8> {
    let src = TempFile::new("baseline_x86_64_asm", "s");
    let obj = TempFile::new("baseline_x86_64_asm", "o");
    let bin = TempFile::new("baseline_x86_64_asm", "bin");

    let full_src = format!(".intel_syntax noprefix\n.text\n{asm}\n");
    fs::write(src.path(), full_src).expect("write reference assembly");

    let as_out = Command::new("as")
        .arg("--64")
        .arg(src.path())
        .arg("-o")
        .arg(obj.path())
        .output()
        .expect("invoke system GNU as for independent x86-64 verification");
    assert!(
        as_out.status.success(),
        "as failed for:\n{asm}\nstderr: {}",
        String::from_utf8_lossy(&as_out.stderr)
    );

    let objcopy_out = Command::new("objcopy")
        .args(["-O", "binary", "-j", ".text"])
        .arg(obj.path())
        .arg(bin.path())
        .output()
        .expect("invoke system objcopy to extract .text bytes");
    assert!(
        objcopy_out.status.success(),
        "objcopy failed: {}",
        String::from_utf8_lossy(&objcopy_out.stderr)
    );

    fs::read(bin.path()).expect("read assembled binary")
}

fn compile_source(source: &str) -> jsc_rs::compiler::Script {
    let utf16: Vec<u16> = source.encode_utf16().collect();
    compile(&utf16).expect("compile test script")
}

fn insn_texts(insns: &[DisasmInsn]) -> Vec<&str> {
    insns.iter().map(|i| i.text.as_str()).collect()
}

fn gpr_name_32(reg: Gpr) -> &'static str {
    match reg {
        Gpr::Rax => "eax",
        Gpr::Rcx => "ecx",
        Gpr::Rdx => "edx",
        Gpr::Rbx => "ebx",
        Gpr::Rsp => "esp",
        Gpr::Rbp => "ebp",
        Gpr::Rsi => "esi",
        Gpr::Rdi => "edi",
        Gpr::R8 => "r8d",
        Gpr::R9 => "r9d",
        Gpr::R10 => "r10d",
        Gpr::R11 => "r11d",
        Gpr::R12 => "r12d",
        Gpr::R13 => "r13d",
        Gpr::R14 => "r14d",
        Gpr::R15 => "r15d",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SimOutcome {
    FastPath(u64),
    SlowExit(SlowExitLabel),
}

/// Pure-Rust software checker over the emitted `objdump`-disassembled instructions.
/// Executes no native machine code; verifies that the decoded x86-64 sequence
/// enforces the exact `JSVALUE64` Int32 tag check, 32-bit zero-extension, overflow,
/// boxing, and slow-exit register-preservation invariants.
fn simulate_disassembled(
    encoded: &EncodedFastPath,
    lhs_bits: u64,
    rhs_bits: u64,
) -> (SimOutcome, [u64; 16]) {
    let insns = disassemble_x86_64(encoded.bytes());
    let mut regs = [0u64; 16];
    let sentinel_global = 0x1122_3344_5566_7788u64;
    regs[encoded.contract.global_object.code() as usize] = sentinel_global;
    regs[encoded.contract.left.code() as usize] = lhs_bits;
    regs[encoded.contract.right.code() as usize] = rhs_bits;
    regs[encoded.contract.number_tag.code() as usize] = NUMBER_TAG;

    let mut cf = false;
    let mut of = false;

    for insn in &insns {
        let mut parts = insn.text.splitn(2, ' ');
        let mnemonic = parts.next().expect("mnemonic");
        let operands = parts.next().unwrap_or("").trim();

        match mnemonic {
            "cmp" => {
                let (dst, src) = operands.split_once(',').expect("cmp operands");
                let dst_val = regs[parse_gpr64(dst).code() as usize];
                let src_val = regs[parse_gpr64(src).code() as usize];
                cf = dst_val < src_val;
                of = false;
            }
            "jb" => {
                let fixup = encoded
                    .slow_exits()
                    .iter()
                    .find(|f| f.branch_offset == insn.offset)
                    .expect("jb must match recorded slow-exit fixup");
                assert_eq!(fixup.branch, BranchKind::JbRel32);
                if cf {
                    assert_eq!(
                        regs[encoded.contract.global_object.code() as usize],
                        sentinel_global
                    );
                    assert_eq!(regs[encoded.contract.left.code() as usize], lhs_bits);
                    assert_eq!(regs[encoded.contract.right.code() as usize], rhs_bits);
                    assert_eq!(
                        regs[encoded.contract.number_tag.code() as usize],
                        NUMBER_TAG
                    );
                    return (SimOutcome::SlowExit(fixup.label), regs);
                }
            }
            "jo" => {
                let fixup = encoded
                    .slow_exits()
                    .iter()
                    .find(|f| f.branch_offset == insn.offset)
                    .expect("jo must match recorded slow-exit fixup");
                assert_eq!(fixup.branch, BranchKind::JoRel32);
                if of {
                    assert_eq!(
                        regs[encoded.contract.global_object.code() as usize],
                        sentinel_global
                    );
                    assert_eq!(regs[encoded.contract.left.code() as usize], lhs_bits);
                    assert_eq!(regs[encoded.contract.right.code() as usize], rhs_bits);
                    assert_eq!(
                        regs[encoded.contract.number_tag.code() as usize],
                        NUMBER_TAG
                    );
                    return (SimOutcome::SlowExit(fixup.label), regs);
                }
            }
            "jmp" => {
                let fixup = encoded
                    .slow_exits()
                    .iter()
                    .find(|f| f.branch_offset == insn.offset)
                    .expect("jmp must match recorded slow-exit fixup");
                assert_eq!(fixup.branch, BranchKind::JmpRel32);
                assert_eq!(
                    regs[encoded.contract.global_object.code() as usize],
                    sentinel_global
                );
                assert_eq!(regs[encoded.contract.left.code() as usize], lhs_bits);
                assert_eq!(regs[encoded.contract.right.code() as usize], rhs_bits);
                assert_eq!(
                    regs[encoded.contract.number_tag.code() as usize],
                    NUMBER_TAG
                );
                return (SimOutcome::SlowExit(fixup.label), regs);
            }
            "mov" => {
                let (dst, src) = operands.split_once(',').expect("mov operands");
                if let Some(dst_r) = try_parse_gpr32(dst) {
                    let src_r = try_parse_gpr32(src).expect("32-bit mov src");
                    // 32-bit mov zero-extends into 64-bit register on x86-64.
                    regs[dst_r.code() as usize] = u64::from(regs[src_r.code() as usize] as u32);
                } else {
                    let dst_r = parse_gpr64(dst);
                    let src_r = parse_gpr64(src);
                    regs[dst_r.code() as usize] = regs[src_r.code() as usize];
                }
            }
            "add" => {
                let (dst, src) = operands.split_once(',').expect("add operands");
                let dst_r = try_parse_gpr32(dst).expect("32-bit add dst");
                let lhs = regs[dst_r.code() as usize] as i32;
                let rhs = if let Some(src_r) = try_parse_gpr32(src) {
                    regs[src_r.code() as usize] as i32
                } else {
                    parse_objdump_imm32(src)
                };
                let (sum, overflowed) = lhs.overflowing_add(rhs);
                of = overflowed;
                cf = (lhs as u32).overflowing_add(rhs as u32).1;
                regs[dst_r.code() as usize] = u64::from(sum as u32);
            }
            "sub" => {
                let (dst, src) = operands.split_once(',').expect("sub operands");
                let dst_r = try_parse_gpr32(dst).expect("32-bit sub dst");
                let src_r = try_parse_gpr32(src).expect("32-bit sub src");
                let lhs = regs[dst_r.code() as usize] as i32;
                let rhs = regs[src_r.code() as usize] as i32;
                let (diff, overflowed) = lhs.overflowing_sub(rhs);
                of = overflowed;
                cf = (lhs as u32) < (rhs as u32);
                regs[dst_r.code() as usize] = u64::from(diff as u32);
            }
            "or" => {
                let (dst, src) = operands.split_once(',').expect("or operands");
                let dst_r = parse_gpr64(dst);
                let src_r = parse_gpr64(src);
                regs[dst_r.code() as usize] |= regs[src_r.code() as usize];
                cf = false;
                of = false;
            }
            other => panic!(
                "unexpected instruction in fast path: {other} ({})",
                insn.text
            ),
        }
    }

    assert_eq!(
        regs[encoded.contract.global_object.code() as usize],
        sentinel_global
    );
    assert_eq!(
        regs[encoded.contract.number_tag.code() as usize],
        NUMBER_TAG
    );
    (
        SimOutcome::FastPath(regs[encoded.contract.result.code() as usize]),
        regs,
    )
}

fn parse_gpr64(name: &str) -> Gpr {
    let trimmed = name.trim();
    Gpr::ALL
        .into_iter()
        .find(|reg| reg.name() == trimmed)
        .unwrap_or_else(|| panic!("unknown 64-bit gpr: {trimmed}"))
}

fn try_parse_gpr32(name: &str) -> Option<Gpr> {
    let trimmed = name.trim();
    Gpr::ALL
        .into_iter()
        .find(|&reg| gpr_name_32(reg) == trimmed)
}

fn parse_objdump_imm32(token: &str) -> i32 {
    let trimmed = token.trim();
    if let Some(hex) = trimmed.strip_prefix("-0x") {
        let mag = u32::from_str_radix(hex, 16).expect("valid negative hex imm32");
        (0u32.wrapping_sub(mag)) as i32
    } else if let Some(hex) = trimmed.strip_prefix("0x") {
        u32::from_str_radix(hex, 16).expect("valid hex imm32") as i32
    } else {
        trimmed.parse::<i32>().expect("valid decimal imm32")
    }
}

#[test]
fn low_level_encoder_matches_gnu_as_across_all_16_gprs_and_immediate_forms() {
    let pairs = [
        (Gpr::Rax, Gpr::Rsi),
        (Gpr::Rsi, Gpr::Rax),
        (Gpr::Rdx, Gpr::Rax),
        (Gpr::R14, Gpr::Rsi),
        (Gpr::R14, Gpr::Rdx),
        (Gpr::R14, Gpr::R8),
        (Gpr::R14, Gpr::R15),
        (Gpr::Rsi, Gpr::R10),
        (Gpr::Rdx, Gpr::R10),
        (Gpr::R10, Gpr::Rax),
        (Gpr::R8, Gpr::R9),
        (Gpr::R12, Gpr::R13),
        (Gpr::Rbx, Gpr::Rbp),
        (Gpr::Rcx, Gpr::Rdi),
        (Gpr::R11, Gpr::R15),
    ];

    let mut enc = X86_64Encoder::new();
    let mut asm = String::new();

    for (src, dst) in pairs {
        enc.cmpq_rr(src, dst);
        asm.push_str(&format!("cmp {}, {}\n", dst.name(), src.name()));

        enc.movl_rr(src, dst);
        asm.push_str(&format!("mov {}, {}\n", gpr_name_32(dst), gpr_name_32(src)));

        enc.movq_rr(src, dst);
        asm.push_str(&format!("mov {}, {}\n", dst.name(), src.name()));

        enc.addl_rr(src, dst);
        asm.push_str(&format!("add {}, {}\n", gpr_name_32(dst), gpr_name_32(src)));

        enc.subl_rr(src, dst);
        asm.push_str(&format!("sub {}, {}\n", gpr_name_32(dst), gpr_name_32(src)));

        enc.orq_rr(src, dst);
        asm.push_str(&format!("or {}, {}\n", dst.name(), src.name()));
    }

    let immediates = [
        i32::MIN,
        -1000,
        -129,
        -128,
        -1,
        0,
        1,
        127,
        128,
        1000,
        i32::MAX,
    ];
    for dst in [Gpr::Rax, Gpr::Rcx, Gpr::Rsi, Gpr::R8, Gpr::R10, Gpr::R15] {
        for imm in immediates {
            enc.addl_ir(imm, dst);
            asm.push_str(&format!("add {}, {imm}\n", gpr_name_32(dst)));
        }
    }

    let reference = assemble_x86_64_intel(&asm);
    assert_eq!(
        enc.bytes(),
        reference.as_slice(),
        "X86_64Encoder bytes must match GNU as --64 byte-for-byte"
    );

    // Also verify objdump decodes every single instruction cleanly.
    let decoded = disassemble_x86_64(enc.bytes());
    assert_eq!(decoded.len(), pairs.len() * 6 + 6 * immediates.len());
}

#[test]
fn op_add_var_plus_var_encoding_and_branch_linking_match_objdump() {
    let script = compile_source("function add2(a, b) { return a + b; }");
    let plans = lower_function_arith(&script, 0).expect("lower add2");
    assert_eq!(plans.len(), 1);
    let plan = &plans[0];
    assert_eq!(plan.op, BinaryArithOp::Add);
    assert_eq!(plan.fast_loads, FastOperandLoads::Both);

    let mut encoded = encode_arith(plan).expect("encode add2");
    assert!(!encoded.is_direct_slow());
    assert!(!encoded.is_fully_linked());
    assert_eq!(encoded.fast_path_end, Some(encoded.bytes().len()));
    assert_eq!(encoded.contract, RegisterContract::SYSTEM_V_JSC);
    assert_eq!(encoded.slow_exits().len(), 3);

    assert_eq!(encoded.slow_exits()[0].label, SlowExitLabel::LhsNotInt32);
    assert_eq!(encoded.slow_exits()[0].branch, BranchKind::JbRel32);
    assert_eq!(encoded.slow_exits()[1].label, SlowExitLabel::RhsNotInt32);
    assert_eq!(encoded.slow_exits()[1].branch, BranchKind::JbRel32);
    assert_eq!(encoded.slow_exits()[2].label, SlowExitLabel::Int32Overflow);
    assert_eq!(encoded.slow_exits()[2].branch, BranchKind::JoRel32);

    // Unlinked disassembly has placeholder rel32 = 0 (targets next_ip).
    let unlinked = disassemble_x86_64(encoded.bytes());
    assert_eq!(
        insn_texts(&unlinked),
        vec![
            "cmp rsi,r14",
            "jb 0x9",
            "cmp rdx,r14",
            "jb 0x12",
            "mov eax,esi",
            "add eax,edx",
            "jo 0x1c",
            "or rax,r14",
        ]
    );

    // Link all slow exits to a unified slowPathStart immediately after the fast path.
    let slow_start = encoded.fast_path_end.unwrap();
    encoded
        .link_all_slow_exits(slow_start)
        .expect("link unified slowPathStart");
    assert!(encoded.is_fully_linked());
    let unified = disassemble_x86_64(encoded.bytes());
    let slow_hex = format!("{slow_start:#x}");
    assert_eq!(
        insn_texts(&unified),
        vec![
            "cmp rsi,r14",
            &format!("jb {slow_hex}"),
            "cmp rdx,r14",
            &format!("jb {slow_hex}"),
            "mov eax,esi",
            "add eax,edx",
            &format!("jo {slow_hex}"),
            "or rax,r14",
        ]
    );

    // Link each explicit slow-exit label to distinct target addresses and verify objdump decodes them.
    assert_eq!(
        encoded
            .link_slow_exit_label(SlowExitLabel::LhsNotInt32, 0x40)
            .unwrap(),
        1
    );
    assert_eq!(
        encoded
            .link_slow_exit_label(SlowExitLabel::RhsNotInt32, 0x50)
            .unwrap(),
        1
    );
    assert_eq!(
        encoded
            .link_slow_exit_label(SlowExitLabel::Int32Overflow, 0x60)
            .unwrap(),
        1
    );
    let distinct = disassemble_x86_64(encoded.bytes());
    assert_eq!(
        insn_texts(&distinct),
        vec![
            "cmp rsi,r14",
            "jb 0x40",
            "cmp rdx,r14",
            "jb 0x50",
            "mov eax,esi",
            "add eax,edx",
            "jo 0x60",
            "or rax,r14",
        ]
    );

    // Cross-check decoded machine-code semantics against BinaryArithPlan::evaluate.
    let cases: &[(RuntimeValue, RuntimeValue)] = &[
        (
            RuntimeValue::Scalar(ValueBits::from_i32(19)),
            RuntimeValue::Scalar(ValueBits::from_i32(23)),
        ),
        (
            RuntimeValue::Scalar(ValueBits::from_i32(-10)),
            RuntimeValue::Scalar(ValueBits::from_i32(-25)),
        ),
        (
            RuntimeValue::Scalar(ValueBits::from_i32(0)),
            RuntimeValue::Scalar(ValueBits::from_i32(0)),
        ),
        (
            RuntimeValue::Scalar(ValueBits::from_i32(i32::MAX)),
            RuntimeValue::Scalar(ValueBits::from_i32(1)),
        ),
        (
            RuntimeValue::Scalar(ValueBits::from_i32(i32::MIN)),
            RuntimeValue::Scalar(ValueBits::from_i32(-1)),
        ),
        (
            RuntimeValue::Scalar(ValueBits::from_number_purified(-0.0)),
            RuntimeValue::Scalar(ValueBits::from_i32(1)),
        ),
        (
            RuntimeValue::Scalar(ValueBits::from_i32(1)),
            RuntimeValue::Scalar(ValueBits::from_number_purified(-0.0)),
        ),
        (
            RuntimeValue::Scalar(ValueBits::from_number_purified(1.5)),
            RuntimeValue::Scalar(ValueBits::from_i32(2)),
        ),
        (
            RuntimeValue::Scalar(ValueBits::UNDEFINED),
            RuntimeValue::Scalar(ValueBits::from_i32(2)),
        ),
        (
            RuntimeValue::Scalar(ValueBits::from_i32(2)),
            RuntimeValue::Scalar(ValueBits::NULL),
        ),
        (
            RuntimeValue::Scalar(ValueBits::from_bool(true)),
            RuntimeValue::Scalar(ValueBits::from_i32(1)),
        ),
    ];
    for (lhs, rhs) in cases {
        let RuntimeValue::Scalar(lhs_bits) = *lhs else {
            unreachable!()
        };
        let RuntimeValue::Scalar(rhs_bits) = *rhs else {
            unreachable!()
        };
        let (sim, _) = simulate_disassembled(&encoded, lhs_bits.raw(), rhs_bits.raw());
        match plan.evaluate(lhs, rhs).expect("evaluate plan") {
            AddStepOutcome::FastPath(res) => {
                assert_eq!(sim, SimOutcome::FastPath(res.value.raw()));
            }
            AddStepOutcome::Fallback(meta) => {
                let expected_label = match meta.reason {
                    FallbackReason::LhsNotInt32(_) => SlowExitLabel::LhsNotInt32,
                    FallbackReason::RhsNotInt32(_) => SlowExitLabel::RhsNotInt32,
                    FallbackReason::Int32Overflow { .. } => SlowExitLabel::Int32Overflow,
                    FallbackReason::DirectSlowCall(r) => SlowExitLabel::DirectSlowCall(r),
                };
                assert_eq!(sim, SimOutcome::SlowExit(expected_label));
            }
        }
    }
}

#[test]
fn op_add_constant_specializations_cover_positive_imm8_imm32_zero_negative_and_lhs_const() {
    // 1. var + positive imm8 (elides rhs load, 1 guard on rsi, reload rhs = 7)
    let s1 = compile_source("function f(a) { return a + 7; }");
    let p1 = &lower_function_arith(&s1, 0).unwrap()[0];
    let mut e1 = encode_arith(p1).unwrap();
    assert_eq!(
        e1.fast_loads,
        FastOperandLoads::OnlyLhs {
            elided_rhs_const: 7
        }
    );
    assert_eq!(
        e1.slow_path.reload,
        Some(OperandReload {
            side: OperandSide::Rhs,
            register: p1.rhs,
            constant_int32: 7,
        })
    );
    assert_eq!(e1.slow_exits().len(), 2);
    assert_eq!(e1.slow_exits()[0].label, SlowExitLabel::LhsNotInt32);
    assert_eq!(e1.slow_exits()[1].label, SlowExitLabel::Int32Overflow);
    e1.link_all_slow_exits(0x80).unwrap();
    assert_eq!(
        insn_texts(&disassemble_x86_64(e1.bytes())),
        vec![
            "cmp rsi,r14",
            "jb 0x80",
            "mov eax,esi",
            "add eax,0x7",
            "jo 0x80",
            "or rax,r14",
        ]
    );
    // Notice rdx can hold garbage because rhs was elided!
    let (sim, _) = simulate_disassembled(&e1, ValueBits::from_i32(35).raw(), 0xdead_beef);
    assert_eq!(sim, SimOutcome::FastPath(ValueBits::from_i32(42).raw()));

    // 2. positive imm8 + var (elides lhs load, 1 guard on rdx, reload lhs = 5)
    let s2 = compile_source("function f(b) { return 5 + b; }");
    let p2 = &lower_function_arith(&s2, 0).unwrap()[0];
    let mut e2 = encode_arith(p2).unwrap();
    assert_eq!(
        e2.fast_loads,
        FastOperandLoads::OnlyRhs {
            elided_lhs_const: 5
        }
    );
    assert_eq!(
        e2.slow_path.reload,
        Some(OperandReload {
            side: OperandSide::Lhs,
            register: p2.lhs,
            constant_int32: 5,
        })
    );
    assert_eq!(e2.slow_exits().len(), 2);
    assert_eq!(e2.slow_exits()[0].label, SlowExitLabel::RhsNotInt32);
    assert_eq!(e2.slow_exits()[1].label, SlowExitLabel::Int32Overflow);
    e2.link_all_slow_exits(0x90).unwrap();
    assert_eq!(
        insn_texts(&disassemble_x86_64(e2.bytes())),
        vec![
            "cmp rdx,r14",
            "jb 0x90",
            "mov eax,edx",
            "add eax,0x5",
            "jo 0x90",
            "or rax,r14",
        ]
    );
    let (sim, _) = simulate_disassembled(&e2, 0xdead_beef, ValueBits::from_i32(37).raw());
    assert_eq!(sim, SimOutcome::FastPath(ValueBits::from_i32(42).raw()));

    // 3. var + positive imm32 (> 127, uses 0x05 eax imm32 encoding)
    let s3 = compile_source("function f(a) { return a + 1000; }");
    let p3 = &lower_function_arith(&s3, 0).unwrap()[0];
    let mut e3 = encode_arith(p3).unwrap();
    assert_eq!(
        e3.fast_loads,
        FastOperandLoads::OnlyLhs {
            elided_rhs_const: 1000
        }
    );
    assert!(e3.slow_path.reload.is_some());
    e3.link_all_slow_exits(0xa0).unwrap();
    let d3 = disassemble_x86_64(e3.bytes());
    assert_eq!(
        insn_texts(&d3),
        vec![
            "cmp rsi,r14",
            "jb 0xa0",
            "mov eax,esi",
            "add eax,0x3e8",
            "jo 0xa0",
            "or rax,r14",
        ]
    );
    assert_eq!(d3[3].bytes, vec![0x05, 0xe8, 0x03, 0x00, 0x00]);

    // 4. var + 0 (not positive -> loads both, no reload, still 1 guard + imm8 add 0)
    let s4 = compile_source("function f(a) { return a + 0; }");
    let p4 = &lower_function_arith(&s4, 0).unwrap()[0];
    let mut e4 = encode_arith(p4).unwrap();
    assert_eq!(e4.fast_loads, FastOperandLoads::Both);
    assert_eq!(e4.slow_path.reload, None);
    assert_eq!(e4.slow_exits().len(), 2);
    e4.link_all_slow_exits(0xb0).unwrap();
    assert_eq!(
        insn_texts(&disassemble_x86_64(e4.bytes())),
        vec![
            "cmp rsi,r14",
            "jb 0xb0",
            "mov eax,esi",
            "add eax,0x0",
            "jo 0xb0",
            "or rax,r14",
        ]
    );

    // 5. var + negative imm8 (-5) and var + negative imm32 (-1000) from constant pool
    //    (not positive -> FastOperandLoads::Both, no reload, 1 guard, imm8 / imm32 add).
    let emit_add =
        |dst: VirtualRegister, lhs: VirtualRegister, rhs: VirtualRegister, types: Value| {
            let mut e = Emitter::new();
            e.emit_with_min_width(
                OP_ADD,
                &[
                    Value::Register(dst.offset()),
                    Value::Register(lhs.offset()),
                    Value::Register(rhs.offset()),
                    Value::Unsigned(0),
                    types,
                ],
                Width::Narrow,
            )
            .expect("emit op_add");
            e.finish().expect("finish stream").bytes
        };
    let unknown_types = Value::OperandTypes {
        first: ResultType::unknown().bits(),
        second: ResultType::unknown().bits(),
    };
    let neg_constants = [
        RuntimeValue::Scalar(ValueBits::from_i32(-5)),
        RuntimeValue::Scalar(ValueBits::from_i32(-1000)),
    ];
    let neg_ctx = LoweringContext::new(&neg_constants).with_num_locals(2);

    let stream_neg8 = emit_add(
        VirtualRegister::Local(0),
        VirtualRegister::Local(1),
        VirtualRegister::Constant(0),
        unknown_types,
    );
    let p5 = lower_op_add_at(&stream_neg8, 0, &neg_ctx).expect("lower neg imm8 op_add");
    let mut e5 = encode_arith(&p5).unwrap();
    assert_eq!(e5.fast_loads, FastOperandLoads::Both);
    assert_eq!(e5.slow_path.reload, None);
    assert_eq!(e5.slow_exits().len(), 2);
    e5.link_all_slow_exits(0xc0).unwrap();
    let d5 = disassemble_x86_64(e5.bytes());
    assert_eq!(
        insn_texts(&d5),
        vec![
            "cmp rsi,r14",
            "jb 0xc0",
            "mov eax,esi",
            "add eax,0xfffffffb",
            "jo 0xc0",
            "or rax,r14",
        ]
    );
    assert_eq!(d5[3].bytes, vec![0x83, 0xc0, 0xfb]);
    let (sim, _) = simulate_disassembled(
        &e5,
        ValueBits::from_i32(i32::MIN).raw(),
        ValueBits::from_i32(-5).raw(),
    );
    assert_eq!(sim, SimOutcome::SlowExit(SlowExitLabel::Int32Overflow));
    let (sim, _) = simulate_disassembled(
        &e5,
        ValueBits::from_i32(47).raw(),
        ValueBits::from_i32(-5).raw(),
    );
    assert_eq!(sim, SimOutcome::FastPath(ValueBits::from_i32(42).raw()));

    let stream_neg32 = emit_add(
        VirtualRegister::Local(0),
        VirtualRegister::Local(1),
        VirtualRegister::Constant(1),
        unknown_types,
    );
    let p5b = lower_op_add_at(&stream_neg32, 0, &neg_ctx).expect("lower neg imm32 op_add");
    let mut e5b = encode_arith(&p5b).unwrap();
    assert_eq!(e5b.fast_loads, FastOperandLoads::Both);
    assert_eq!(e5b.slow_path.reload, None);
    e5b.link_all_slow_exits(0xc8).unwrap();
    let d5b = disassemble_x86_64(e5b.bytes());
    assert_eq!(
        insn_texts(&d5b),
        vec![
            "cmp rsi,r14",
            "jb 0xc8",
            "mov eax,esi",
            "add eax,0xfffffc18",
            "jo 0xc8",
            "or rax,r14",
        ]
    );
    assert_eq!(d5b[3].bytes, vec![0x05, 0x18, 0xfc, 0xff, 0xff]);

    // 6. Both operands Int32 constants from real compiled script: lhs takes const specialization.
    let s6 = compile_source("12 + 30;");
    let both_const_plan = &lower_script_adds(&s6).expect("lower 12 + 30")[0];
    let mut e6 = encode_arith(both_const_plan).unwrap();
    assert_eq!(
        e6.fast_loads,
        FastOperandLoads::OnlyRhs {
            elided_lhs_const: 12
        }
    );
    assert_eq!(e6.slow_exits().len(), 2);
    assert_eq!(e6.slow_exits()[0].label, SlowExitLabel::RhsNotInt32);
    e6.link_all_slow_exits(0xd0).unwrap();
    assert_eq!(
        insn_texts(&disassemble_x86_64(e6.bytes())),
        vec![
            "cmp rdx,r14",
            "jb 0xd0",
            "mov eax,edx",
            "add eax,0xc",
            "jo 0xd0",
            "or rax,r14",
        ]
    );
}

#[test]
fn op_sub_var_and_constant_plans_use_scratch_r10_and_guard_both_operands() {
    let script = compile_source("function subOps(a, b) { let x = a - b; return x - 5; }");
    let plans = lower_function_arith(&script, 0).expect("lower subOps");
    assert_eq!(plans.len(), 2);

    for plan in &plans {
        assert_eq!(plan.op, BinaryArithOp::Sub);
        assert_eq!(plan.fast_loads, FastOperandLoads::Both);
        assert_eq!(plan.slow_path.reload, None);

        let mut encoded = encode_arith(plan).expect("encode op_sub");
        assert!(!encoded.is_direct_slow());
        assert_eq!(encoded.slow_exits().len(), 3);
        assert_eq!(encoded.slow_exits()[0].label, SlowExitLabel::LhsNotInt32);
        assert_eq!(encoded.slow_exits()[1].label, SlowExitLabel::RhsNotInt32);
        assert_eq!(encoded.slow_exits()[2].label, SlowExitLabel::Int32Overflow);

        encoded
            .link_slow_exit_label(SlowExitLabel::LhsNotInt32, 0x100)
            .unwrap();
        encoded
            .link_slow_exit_label(SlowExitLabel::RhsNotInt32, 0x110)
            .unwrap();
        encoded
            .link_slow_exit_label(SlowExitLabel::Int32Overflow, 0x120)
            .unwrap();

        let disasm = disassemble_x86_64(encoded.bytes());
        assert_eq!(
            insn_texts(&disasm),
            vec![
                "cmp rsi,r14",
                "jb 0x100",
                "cmp rdx,r14",
                "jb 0x110",
                "mov r10,rsi",
                "sub r10d,edx",
                "jo 0x120",
                "mov rax,r10",
                "or rax,r14",
            ]
        );
    }

    // Verify op_sub semantics on overflow, negative zero, and negative Int32 results.
    let sub_enc = encode_arith(&plans[0]).unwrap();
    let cases = [
        (
            ValueBits::from_i32(10),
            ValueBits::from_i32(25),
            SimOutcome::FastPath(ValueBits::from_i32(-15).raw()),
        ),
        (
            ValueBits::from_i32(0),
            ValueBits::from_i32(0),
            SimOutcome::FastPath(ValueBits::from_i32(0).raw()),
        ),
        (
            ValueBits::from_i32(i32::MIN),
            ValueBits::from_i32(1),
            SimOutcome::SlowExit(SlowExitLabel::Int32Overflow),
        ),
        (
            ValueBits::from_i32(i32::MAX),
            ValueBits::from_i32(-1),
            SimOutcome::SlowExit(SlowExitLabel::Int32Overflow),
        ),
        (
            ValueBits::from_number_purified(-0.0),
            ValueBits::from_i32(0),
            SimOutcome::SlowExit(SlowExitLabel::LhsNotInt32),
        ),
        (
            ValueBits::from_i32(0),
            ValueBits::from_number_purified(-0.0),
            SimOutcome::SlowExit(SlowExitLabel::RhsNotInt32),
        ),
        (
            ValueBits::from_i32(0),
            ValueBits::from_number_purified(f64::NAN),
            SimOutcome::SlowExit(SlowExitLabel::RhsNotInt32),
        ),
    ];
    for (lhs, rhs, expected) in cases {
        let (sim, _) = simulate_disassembled(&sub_enc, lhs.raw(), rhs.raw());
        assert_eq!(sim, expected);
    }
}

#[test]
fn direct_slow_call_decisions_emit_unconditional_jmp_rel32() {
    // 1. ObservedNonNumberProfile on warmed op_add and op_sub via real interpreter run.
    let script_non_num = compile_source(
        "function addS(a, b) { return a + b; }
         function subS(a, b) { return a - b; }
         addS('x', 'y');
         subS('10', '3');",
    );
    script_non_num
        .execute_value(10_000)
        .expect("warm non-number profiles");

    for fn_idx in [0usize, 1usize] {
        let plans = lower_function_arith(&script_non_num, fn_idx).expect("lower warmed fn");
        assert_eq!(plans.len(), 1);
        assert_eq!(
            plans[0].slow_path.entry,
            SlowPathEntry::DirectSlowCall(DirectSlowReason::ObservedNonNumberProfile)
        );
        let mut enc = encode_arith(&plans[0]).expect("encode direct slow");
        assert!(enc.is_direct_slow());
        assert_eq!(enc.fast_path_end, None);
        assert_eq!(enc.bytes().len(), 5);
        assert_eq!(enc.slow_exits().len(), 1);
        assert_eq!(
            enc.slow_exits()[0].label,
            SlowExitLabel::DirectSlowCall(DirectSlowReason::ObservedNonNumberProfile)
        );
        assert_eq!(enc.slow_exits()[0].branch, BranchKind::JmpRel32);
        assert_eq!(enc.slow_exits()[0].slow_case, None);

        enc.link_all_slow_exits(0x28).unwrap();
        assert_eq!(
            insn_texts(&disassemble_x86_64(enc.bytes())),
            vec!["jmp 0x28"]
        );
        let (sim, _) = simulate_disassembled(
            &enc,
            ValueBits::from_i32(1).raw(),
            ValueBits::from_i32(2).raw(),
        );
        assert_eq!(
            sim,
            SimOutcome::SlowExit(SlowExitLabel::DirectSlowCall(
                DirectSlowReason::ObservedNonNumberProfile
            ))
        );
    }

    // 2. DeferredDoubleProfile on warmed op_add and op_sub (including -0.0).
    let script_double = compile_source(
        "function addD(a, b) { return a + b; }
         function subD(a, b) { return a - b; }
         addD(1.5, 2.5);
         subD(-0.0, 2.5);",
    );
    script_double
        .execute_value(10_000)
        .expect("warm double profiles");

    for fn_idx in [0usize, 1usize] {
        let plans = lower_function_arith(&script_double, fn_idx).expect("lower double fn");
        assert_eq!(plans.len(), 1);
        assert_eq!(
            plans[0].slow_path.entry,
            SlowPathEntry::DirectSlowCall(DirectSlowReason::DeferredDoubleProfile)
        );
        let mut enc = encode_arith(&plans[0]).expect("encode deferred double");
        assert!(enc.is_direct_slow());
        assert_eq!(
            enc.slow_exits()[0].label,
            SlowExitLabel::DirectSlowCall(DirectSlowReason::DeferredDoubleProfile)
        );
        enc.link_all_slow_exits(0x34).unwrap();
        assert_eq!(
            insn_texts(&disassemble_x86_64(enc.bytes())),
            vec!["jmp 0x34"]
        );
    }

    // 3. StaticNonNumberOperand for op_add with static string ResultType and empty/mixed profile.
    let mut emitter = Emitter::new();
    emitter
        .emit_with_min_width(
            OP_ADD,
            &[
                Value::Register(VirtualRegister::Local(0).offset()),
                Value::Register(VirtualRegister::Local(1).offset()),
                Value::Register(VirtualRegister::Local(2).offset()),
                Value::Unsigned(0),
                Value::OperandTypes {
                    first: ResultType::unknown().bits(),
                    second: ResultType::string().bits(),
                },
            ],
            Width::Narrow,
        )
        .expect("emit static-string op_add");
    let static_stream = emitter.finish().expect("finish static stream").bytes;
    let empty_profiles = [BinaryArithProfile::new()];
    let static_ctx = LoweringContext::new(&[])
        .with_num_locals(3)
        .with_profiles(&empty_profiles);
    let static_plan =
        lower_op_add_at(&static_stream, 0, &static_ctx).expect("lower static string op_add");
    assert_eq!(
        static_plan.slow_path.entry,
        SlowPathEntry::DirectSlowCall(DirectSlowReason::StaticNonNumberOperand)
    );
    let mut enc = encode_arith(&static_plan).expect("encode static non-number add");
    assert!(enc.is_direct_slow());
    assert_eq!(
        enc.slow_exits()[0].label,
        SlowExitLabel::DirectSlowCall(DirectSlowReason::StaticNonNumberOperand)
    );
    enc.link_all_slow_exits(0x18).unwrap();
    assert_eq!(
        insn_texts(&disassemble_x86_64(enc.bytes())),
        vec!["jmp 0x18"]
    );

    // 4. Warmed mixed Int32 + Double profile selects GenerateFullSnippet (non-repatching)
    //    and still emits the guarded Int32 fast path for both op_add and op_sub.
    let script_mixed = compile_source(
        "function addM(a, b) { return a + b; }
         function subM(a, b) { return a - b; }
         addM(1, 2.5);
         subM(1, 2.5);",
    );
    script_mixed
        .execute_value(10_000)
        .expect("warm mixed int32/double profiles");
    for fn_idx in [0usize, 1usize] {
        let plans = lower_function_arith(&script_mixed, fn_idx).expect("lower mixed fn");
        assert_eq!(plans.len(), 1);
        assert_eq!(plans[0].slow_path.entry, SlowPathEntry::FromSlowCases);
        assert!(!plans[0].slow_path.should_repatch);
        let mut enc = encode_arith(&plans[0]).expect("encode mixed fast path");
        assert!(!enc.is_direct_slow());
        assert_eq!(enc.slow_exits().len(), 3);
        enc.link_all_slow_exits(0x50).unwrap();
        let disasm = disassemble_x86_64(enc.bytes());
        assert_eq!(disasm[0].text, "cmp rsi,r14");
        assert_eq!(disasm[1].text, "jb 0x50");
        assert_eq!(disasm[2].text, "cmp rdx,r14");
        assert_eq!(disasm[3].text, "jb 0x50");
    }
}

#[test]
fn custom_aliasing_register_contract_preserves_operands_via_scratch_on_add() {
    let aliasing_contract = RegisterContract {
        global_object: Gpr::Rdi,
        left: Gpr::Rsi,
        right: Gpr::Rdx,
        result: Gpr::Rsi, // aliases left!
        scratch: Gpr::R10,
        number_tag: Gpr::R14,
    };

    // var + var with result == left must compute into scratch r10 and box into rsi only after jo.
    let s1 = compile_source("function f(a, b) { return a + b; }");
    let p1 = &lower_function_arith(&s1, 0).unwrap()[0];
    let mut e1 = encode_arith_with_contract(p1, aliasing_contract).unwrap();
    e1.link_all_slow_exits(0x70).unwrap();
    assert_eq!(
        insn_texts(&disassemble_x86_64(e1.bytes())),
        vec![
            "cmp rsi,r14",
            "jb 0x70",
            "cmp rdx,r14",
            "jb 0x70",
            "mov r10d,esi",
            "add r10d,edx",
            "jo 0x70",
            "mov rsi,r10",
            "or rsi,r14",
        ]
    );
    // Overflow must leave rsi intact!
    let (sim, regs) = simulate_disassembled(
        &e1,
        ValueBits::from_i32(i32::MAX).raw(),
        ValueBits::from_i32(1).raw(),
    );
    assert_eq!(sim, SimOutcome::SlowExit(SlowExitLabel::Int32Overflow));
    assert_eq!(
        regs[Gpr::Rsi.code() as usize],
        ValueBits::from_i32(i32::MAX).raw()
    );

    // var + large imm32 with result == left must emit 0x81 /0 into r10d (REX 0x41).
    let s2 = compile_source("function f(a) { return a + 1000; }");
    let p2 = &lower_function_arith(&s2, 0).unwrap()[0];
    let mut e2 = encode_arith_with_contract(p2, aliasing_contract).unwrap();
    e2.link_all_slow_exits(0x80).unwrap();
    let d2 = disassemble_x86_64(e2.bytes());
    assert_eq!(
        insn_texts(&d2),
        vec![
            "cmp rsi,r14",
            "jb 0x80",
            "mov r10d,esi",
            "add r10d,0x3e8",
            "jo 0x80",
            "mov rsi,r10",
            "or rsi,r14",
        ]
    );
    assert_eq!(d2[3].bytes, vec![0x41, 0x81, 0xc2, 0xe8, 0x03, 0x00, 0x00]);

    // Non-positive constant on LHS (-5 + b) has FastOperandLoads::Both (no slow reload),
    // so when result == left (rsi), we must still use scratch r10 to preserve rsi on overflow!
    let mut e = Emitter::new();
    e.emit_with_min_width(
        OP_ADD,
        &[
            Value::Register(VirtualRegister::Local(0).offset()),
            Value::Register(VirtualRegister::Constant(0).offset()),
            Value::Register(VirtualRegister::Local(1).offset()),
            Value::Unsigned(0),
            Value::OperandTypes {
                first: ResultType::unknown().bits(),
                second: ResultType::unknown().bits(),
            },
        ],
        Width::Narrow,
    )
    .expect("emit neg lhs const op_add");
    let neg_lhs_stream = e.finish().expect("finish neg lhs stream").bytes;
    let neg_lhs_consts = [RuntimeValue::Scalar(ValueBits::from_i32(-5))];
    let neg_lhs_ctx = LoweringContext::new(&neg_lhs_consts).with_num_locals(2);
    let p3 = lower_op_add_at(&neg_lhs_stream, 0, &neg_lhs_ctx).unwrap();
    assert_eq!(p3.fast_loads, FastOperandLoads::Both);
    let mut e3 = encode_arith_with_contract(&p3, aliasing_contract).unwrap();
    e3.link_all_slow_exits(0x90).unwrap();
    assert_eq!(
        insn_texts(&disassemble_x86_64(e3.bytes())),
        vec![
            "cmp rdx,r14",
            "jb 0x90",
            "mov r10d,edx",
            "add r10d,0xfffffffb",
            "jo 0x90",
            "mov rsi,r10",
            "or rsi,r14",
        ]
    );
    let (sim, regs) = simulate_disassembled(
        &e3,
        ValueBits::from_i32(-5).raw(),
        ValueBits::from_i32(i32::MIN).raw(),
    );
    assert_eq!(sim, SimOutcome::SlowExit(SlowExitLabel::Int32Overflow));
    assert_eq!(
        regs[Gpr::Rsi.code() as usize],
        ValueBits::from_i32(-5).raw()
    );
    assert_eq!(
        regs[Gpr::Rdx.code() as usize],
        ValueBits::from_i32(i32::MIN).raw()
    );

    // op_sub with result == right (rdx) still preserves both rsi and rdx via r10 on overflow.
    let sub_alias = RegisterContract {
        result: Gpr::Rdx,
        ..RegisterContract::SYSTEM_V_JSC
    };
    let s4 = compile_source("function f(a, b) { return a - b; }");
    let p4 = &lower_function_arith(&s4, 0).unwrap()[0];
    let mut e4 = encode_arith_with_contract(p4, sub_alias).unwrap();
    e4.link_all_slow_exits(0xa0).unwrap();
    assert_eq!(
        insn_texts(&disassemble_x86_64(e4.bytes())),
        vec![
            "cmp rsi,r14",
            "jb 0xa0",
            "cmp rdx,r14",
            "jb 0xa0",
            "mov r10,rsi",
            "sub r10d,edx",
            "jo 0xa0",
            "mov rdx,r10",
            "or rdx,r14",
        ]
    );
    let (sim, regs) = simulate_disassembled(
        &e4,
        ValueBits::from_i32(i32::MIN).raw(),
        ValueBits::from_i32(1).raw(),
    );
    assert_eq!(sim, SimOutcome::SlowExit(SlowExitLabel::Int32Overflow));
    assert_eq!(regs[Gpr::Rdx.code() as usize], ValueBits::from_i32(1).raw());
}

#[test]
fn entry_and_nested_mixed_arith_stream_encodes_cleanly() {
    let script = compile_source(
        "let x = 10;
         let y = x + 3;
         let z = y - x;
         function inner(p, q) { return (p + q) - 1; }",
    );

    let entry_plans = lower_script_arith(&script).expect("lower entry arith");
    assert_eq!(entry_plans.len(), 2);
    assert_eq!(lower_script_adds(&script).unwrap().len(), 1);
    assert_eq!(lower_script_subs(&script).unwrap().len(), 1);

    let block_plans = lower_block_arith(script.entry_block()).expect("lower entry block");
    assert_eq!(entry_plans, block_plans);

    let fn_plans = lower_function_arith(&script, 0).expect("lower inner");
    assert_eq!(fn_plans.len(), 2);

    for plan in entry_plans.iter().chain(fn_plans.iter()) {
        let mut enc = encode_arith(plan).expect("encode mixed arith plan");
        let slow_target = enc.bytes().len() + 16;
        enc.link_all_slow_exits(slow_target).unwrap();
        let disasm = disassemble_x86_64(enc.bytes());
        assert!(!disasm.is_empty());
        assert!(enc.is_fully_linked());
    }
}

#[test]
fn contract_plan_and_link_error_handling_is_strict() {
    let script = compile_source("function f(a, b) { return a + b; }");
    let valid_plan = lower_function_arith(&script, 0).unwrap().pop().unwrap();

    // Invalid register contracts.
    let bad_contracts = [
        RegisterContract {
            left: Gpr::Rsi,
            right: Gpr::Rsi,
            ..RegisterContract::SYSTEM_V_JSC
        },
        RegisterContract {
            scratch: Gpr::Rsi,
            ..RegisterContract::SYSTEM_V_JSC
        },
        RegisterContract {
            scratch: Gpr::Rax,
            ..RegisterContract::SYSTEM_V_JSC
        },
        RegisterContract {
            number_tag: Gpr::Rax,
            ..RegisterContract::SYSTEM_V_JSC
        },
        RegisterContract {
            global_object: Gpr::Rdx,
            ..RegisterContract::SYSTEM_V_JSC
        },
        RegisterContract {
            result: Gpr::Rsp,
            ..RegisterContract::SYSTEM_V_JSC
        },
    ];
    for bad in bad_contracts {
        assert!(matches!(
            encode_arith_with_contract(&valid_plan, bad),
            Err(EncodeError::InvalidContract(_))
        ));
    }

    // Malformed plan: fast_path None while slow_path.entry is FromSlowCases.
    let mut bad_plan: BinaryArithPlan = valid_plan.clone();
    bad_plan.fast_path = None;
    assert!(matches!(
        encode_arith(&bad_plan),
        Err(EncodeError::MalformedPlan(_))
    ));

    // Malformed plan: missing guard before CheckedAddInt32.
    let mut bad_plan = valid_plan.clone();
    bad_plan.fast_path.as_mut().unwrap().steps.retain(|s| {
        !matches!(
            s,
            FastPathStep::GuardInt32 {
                side: OperandSide::Lhs,
                ..
            }
        )
    });
    assert!(matches!(
        encode_arith(&bad_plan),
        Err(EncodeError::MalformedPlan(_))
    ));

    // Malformed plan: CheckedAddInt32 with both operands ConstInt32.
    let mut bad_plan = valid_plan.clone();
    for step in &mut bad_plan.fast_path.as_mut().unwrap().steps {
        if let FastPathStep::CheckedAddInt32 { lhs, rhs, .. } = step {
            *lhs = AddInput::ConstInt32(1);
            *rhs = AddInput::ConstInt32(2);
        }
    }
    assert!(matches!(
        encode_arith(&bad_plan),
        Err(EncodeError::MalformedPlan(_))
    ));

    // Malformed plan: CheckedSubInt32 inside an op_add plan.
    let mut bad_plan = valid_plan.clone();
    for step in &mut bad_plan.fast_path.as_mut().unwrap().steps {
        if let FastPathStep::CheckedAddInt32 {
            lhs,
            rhs,
            uses_scratch,
            slow_case_index,
        } = *step
        {
            *step = FastPathStep::CheckedSubInt32 {
                lhs,
                rhs,
                uses_scratch,
                slow_case_index,
            };
        }
    }
    assert!(matches!(
        encode_arith(&bad_plan),
        Err(EncodeError::MalformedPlan(_))
    ));

    // Malformed plan: missing BoxAndStoreInt32.
    let mut bad_plan = valid_plan.clone();
    bad_plan
        .fast_path
        .as_mut()
        .unwrap()
        .steps
        .retain(|s| !matches!(s, FastPathStep::BoxAndStoreInt32 { .. }));
    assert!(matches!(
        encode_arith(&bad_plan),
        Err(EncodeError::MalformedPlan(_))
    ));

    // Linking errors and backward displacement verification.
    let mut enc = encode_arith(&valid_plan).unwrap();
    assert_eq!(
        enc.link_slow_exit(99, 0x10),
        Err(LinkError::InvalidFixupIndex { index: 99, len: 3 })
    );
    assert_eq!(
        enc.link_slow_exit_label(
            SlowExitLabel::DirectSlowCall(DirectSlowReason::StaticNonNumberOperand),
            0x10
        ),
        Err(LinkError::LabelNotFound(SlowExitLabel::DirectSlowCall(
            DirectSlowReason::StaticNonNumberOperand
        )))
    );
    assert!(matches!(
        enc.link_slow_exit(0, usize::MAX),
        Err(LinkError::DisplacementOutOfRange { .. })
    ));

    // Backward link to offset 0 produces negative rel32 and objdump decodes target 0x0!
    let rel = enc.link_slow_exit(2, 0).expect("link backward to 0");
    assert!(rel < 0);
    let disasm = disassemble_x86_64(enc.bytes());
    assert_eq!(disasm[6].text, "jo 0x0");

    // Direct patch_rel32 rejects corrupt offset.
    let mut tiny = [0u8; 3];
    assert_eq!(
        patch_rel32(&mut tiny, 0, 4, 8),
        Err(LinkError::CorruptFixupOffset {
            disp32_offset: 0,
            code_len: 3,
        })
    );
}

#[test]
fn bitwise_and_shift_encodings_match_gnu_as() {
    let mut enc = X86_64Encoder::new();
    let mut asm = String::new();

    for (src, dst) in [
        (Gpr::Rdx, Gpr::Rax),
        (Gpr::Rsi, Gpr::Rcx),
        (Gpr::R10, Gpr::Rax),
        (Gpr::Rdx, Gpr::R11),
        (Gpr::R14, Gpr::R15),
    ] {
        enc.andl_rr(src, dst);
        asm.push_str(&format!("and {}, {}\n", gpr_name_32(dst), gpr_name_32(src)));
        enc.orl_rr(src, dst);
        asm.push_str(&format!("or {}, {}\n", gpr_name_32(dst), gpr_name_32(src)));
        enc.xorl_rr(src, dst);
        asm.push_str(&format!("xor {}, {}\n", gpr_name_32(dst), gpr_name_32(src)));
    }

    for dst in [Gpr::Rax, Gpr::Rcx, Gpr::R10, Gpr::R15] {
        for imm in [0i32, 1, 127, -128, 128, -129, 0x1234_5678, i32::MIN] {
            enc.andl_ir(imm, dst);
            asm.push_str(&format!("and {}, {imm}\n", gpr_name_32(dst)));
            enc.orl_ir(imm, dst);
            asm.push_str(&format!("or {}, {imm}\n", gpr_name_32(dst)));
            enc.xorl_ir(imm, dst);
            asm.push_str(&format!("xor {}, {imm}\n", gpr_name_32(dst)));
        }
        enc.notl_r(dst);
        asm.push_str(&format!("not {}\n", gpr_name_32(dst)));
        enc.negl_r(dst);
        asm.push_str(&format!("neg {}\n", gpr_name_32(dst)));
        for shift in [0u8, 1, 2, 7, 31, 32, 33] {
            let masked = shift & 31;
            enc.shll_i8r(shift, dst);
            asm.push_str(&format!("shl {}, {masked}\n", gpr_name_32(dst)));
            enc.sarl_i8r(shift, dst);
            asm.push_str(&format!("sar {}, {masked}\n", gpr_name_32(dst)));
            enc.shrl_i8r(shift, dst);
            asm.push_str(&format!("shr {}, {masked}\n", gpr_name_32(dst)));
        }
        enc.shll_cl_r(dst);
        asm.push_str(&format!("shl {}, cl\n", gpr_name_32(dst)));
        enc.sarl_cl_r(dst);
        asm.push_str(&format!("sar {}, cl\n", gpr_name_32(dst)));
        enc.shrl_cl_r(dst);
        asm.push_str(&format!("shr {}, cl\n", gpr_name_32(dst)));
    }

    let expected = assemble_x86_64_intel(&asm);
    assert_eq!(enc.bytes(), expected.as_slice());

    let mut branch_enc = X86_64Encoder::new();
    let js_site = branch_enc.js_rel32();
    let target = branch_enc.len();
    branch_enc
        .patch_rel32(js_site, target)
        .expect("patch js rel32");
    let disasm = disassemble_x86_64(branch_enc.bytes());
    assert_eq!(disasm.len(), 1);
    assert_eq!(disasm[0].text, "js 0x6");
}

#[test]
fn mul_div_mod_encodings_match_gnu_as() {
    let mut enc = X86_64Encoder::new();
    let mut asm = String::new();

    for (src, dst) in [
        (Gpr::Rdx, Gpr::Rax),
        (Gpr::Rsi, Gpr::Rcx),
        (Gpr::R10, Gpr::Rax),
        (Gpr::Rdx, Gpr::R11),
        (Gpr::R14, Gpr::R15),
    ] {
        enc.imull_rr(src, dst);
        asm.push_str(&format!(
            "imul {}, {}\n",
            gpr_name_32(dst),
            gpr_name_32(src)
        ));
        for imm in [-128i32, -1, 0, 2, 127, 128, -129, 0x1234_5678, i32::MIN] {
            enc.imull_i32r(src, imm, dst);
            asm.push_str(&format!(
                "imul {}, {}, {imm}\n",
                gpr_name_32(dst),
                gpr_name_32(src)
            ));
        }
    }

    enc.cdq();
    asm.push_str("cdq\n");

    for reg in [Gpr::Rax, Gpr::Rcx, Gpr::Rsi, Gpr::R10, Gpr::R15] {
        enc.idivl_r(reg);
        asm.push_str(&format!("idiv {}\n", gpr_name_32(reg)));
        for imm in [-128i32, -1, 0, 127, 128, -129, i32::MIN, i32::MAX] {
            enc.cmpl_ir(imm, reg);
            asm.push_str(&format!("cmp {}, {imm}\n", gpr_name_32(reg)));
            enc.andq_ir(imm, reg);
            asm.push_str(&format!("and {}, {imm}\n", reg.name()));
        }
    }

    let expected = assemble_x86_64_intel(&asm);
    assert_eq!(enc.bytes(), expected.as_slice());

    let mut branch_enc = X86_64Encoder::new();
    let jns_site = branch_enc.jns_rel32();
    let jbe_site = branch_enc.jbe_rel32();
    let target = branch_enc.len();
    branch_enc
        .patch_rel32(jns_site, target)
        .expect("patch jns rel32");
    branch_enc
        .patch_rel32(jbe_site, target)
        .expect("patch jbe rel32");
    let disasm = disassemble_x86_64(branch_enc.bytes());
    assert_eq!(disasm.len(), 2);
    assert_eq!(disasm[0].text, "jns 0xc");
    assert_eq!(disasm[1].text, "jbe 0xc");
}

#[test]
fn sse2_number_extraction_and_purified_boxing_encodings_match_gnu_as() {
    let mut enc = X86_64Encoder::new();
    let mut asm = String::new();

    for (src, dst) in [
        (Gpr::R14, Gpr::Rax),
        (Gpr::Rdx, Gpr::Rcx),
        (Gpr::R10, Gpr::R15),
    ] {
        enc.addq_rr(src, dst);
        asm.push_str(&format!("add {}, {}\n", dst.name(), src.name()));
        enc.subq_rr(src, dst);
        asm.push_str(&format!("sub {}, {}\n", dst.name(), src.name()));
        enc.xorq_rr(src, dst);
        asm.push_str(&format!("xor {}, {}\n", dst.name(), src.name()));
    }

    for gpr in [Gpr::Rax, Gpr::Rsi, Gpr::R10, Gpr::R15] {
        for xmm in [Xmm::Xmm0, Xmm::Xmm1, Xmm::Xmm8, Xmm::Xmm15] {
            enc.movq_gpr_xmm(gpr, xmm);
            asm.push_str(&format!("movq {}, {}\n", xmm.name(), gpr.name()));
            enc.movq_xmm_gpr(xmm, gpr);
            asm.push_str(&format!("movq {}, {}\n", gpr.name(), xmm.name()));
            enc.cvtsi2sd_rr(gpr, xmm);
            asm.push_str(&format!("cvtsi2sd {}, {}\n", xmm.name(), gpr_name_32(gpr)));
            enc.cvttsd2si_rr(xmm, gpr);
            asm.push_str(&format!("cvttsd2si {}, {}\n", gpr_name_32(gpr), xmm.name()));
        }
    }

    for (src, dst) in [
        (Xmm::Xmm1, Xmm::Xmm0),
        (Xmm::Xmm8, Xmm::Xmm0),
        (Xmm::Xmm1, Xmm::Xmm9),
        (Xmm::Xmm15, Xmm::Xmm14),
    ] {
        enc.addsd_rr(src, dst);
        asm.push_str(&format!("addsd {}, {}\n", dst.name(), src.name()));
        enc.subsd_rr(src, dst);
        asm.push_str(&format!("subsd {}, {}\n", dst.name(), src.name()));
        enc.mulsd_rr(src, dst);
        asm.push_str(&format!("mulsd {}, {}\n", dst.name(), src.name()));
        enc.divsd_rr(src, dst);
        asm.push_str(&format!("divsd {}, {}\n", dst.name(), src.name()));
        enc.sqrtsd_rr(src, dst);
        asm.push_str(&format!("sqrtsd {}, {}\n", dst.name(), src.name()));
        enc.ucomisd_rr(src, dst);
        asm.push_str(&format!("ucomisd {}, {}\n", dst.name(), src.name()));
        enc.xorpd_rr(src, dst);
        asm.push_str(&format!("xorpd {}, {}\n", dst.name(), src.name()));
    }

    for (cond, mnem) in [
        (jsc_rs::baseline::x86_64::Condition::Above, "seta"),
        (jsc_rs::baseline::x86_64::Condition::AboveOrEqual, "setae"),
        (jsc_rs::baseline::x86_64::Condition::Parity, "setp"),
        (jsc_rs::baseline::x86_64::Condition::NotParity, "setnp"),
    ] {
        for (gpr, name8) in [
            (Gpr::Rax, "al"),
            (Gpr::Rcx, "cl"),
            (Gpr::Rsi, "sil"),
            (Gpr::R10, "r10b"),
        ] {
            enc.setcc_r(cond, gpr);
            asm.push_str(&format!("{mnem} {name8}\n"));
        }
    }

    let expected = assemble_x86_64_intel(&asm);
    assert_eq!(enc.bytes(), expected.as_slice());

    let mut branch_enc = X86_64Encoder::new();
    let ja = branch_enc.ja_rel32();
    let jae = branch_enc.jae_rel32();
    let jp = branch_enc.jp_rel32();
    let jnp = branch_enc.jnp_rel32();
    let end_branches = branch_enc.len();
    for site in [ja, jae, jp, jnp] {
        branch_enc.patch_rel32(site, end_branches).expect("patch");
    }
    let branch_disasm = disassemble_x86_64(branch_enc.bytes());
    let branch_texts: Vec<&str> = branch_disasm.iter().map(|i| i.text.as_str()).collect();
    assert_eq!(branch_texts, ["ja 0x18", "jae 0x18", "jp 0x18", "jnp 0x18"]);

    // Verify macro helpers (`extract_number_to_xmm` + `box_number_purified`) disassemble cleanly
    // with `jp` NaN purification and `testq` number-tag guard.
    let mut helper_enc = X86_64Encoder::new();
    let not_num = helper_enc
        .extract_number_to_xmm(Gpr::Rsi, Gpr::Rcx, Xmm::Xmm0, Gpr::R14)
        .expect("encode extract_number_to_xmm");
    helper_enc
        .box_number_purified(Xmm::Xmm0, Xmm::Xmm1, Gpr::Rax, Gpr::Rcx, Gpr::R14)
        .expect("encode box_number_purified");
    let end = helper_enc.len();
    helper_enc
        .patch_rel32(not_num, end)
        .expect("patch not_number branch");

    let disasm = disassemble_x86_64(helper_enc.bytes());
    let texts: Vec<&str> = disasm.iter().map(|i| i.text.as_str()).collect();
    assert!(
        texts.iter().any(|t| t.starts_with("test rsi,r14")),
        "missing branchIfNotNumber guard: {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t.starts_with("cvtsi2sd xmm0,esi")),
        "missing int32->double conversion: {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t.starts_with("ucomisd xmm0,xmm0")),
        "missing NaN check: {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t.starts_with("jp ")),
        "missing NaN jp branch: {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t.contains("0x7ffa000000000000")),
        "missing purified NaN constant: {texts:?}"
    );
}
