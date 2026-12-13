// SPDX-License-Identifier: BSD-3-Clause
// Original Rust test suite (see LICENSE).

//! Tests for the bounded macOS ARM64 Baseline integer lowering path in
//! `jsc_rs::baseline::aarch64::lower`.
//!
//! Fixture tests assemble the expected instruction sequence with Apple clang
//! and compare it byte-for-byte with the lowered block. No test allocates
//! executable memory or runs native machine code.

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use jsc_rs::baseline::aarch64::lower::SlowExitKind;
use jsc_rs::baseline::aarch64::lower::{
    LowerError, RegisterContract, lower_integer_block, lower_integer_block_with_contract,
};
use jsc_rs::baseline::aarch64::{AddOp, Condition, DataSize, Gpr, logical_shifted_reg_word};
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use jsc_rs::baseline::{
    BinaryArithProfile, DirectSlowReason, FastOperandLoads, LoweringContext, OP_ADD, ResultType,
    SlowPathEntry, VirtualRegister, lower_op_add_at, lower_script_subs,
};
use jsc_rs::baseline::{SlowCaseKind, lower_script_adds};
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use jsc_rs::bytecode::{Value, Width};
use jsc_rs::compiler::{Script, compile};
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use jsc_rs::emitter::Emitter;

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod fixture {
    use std::fs;
    use std::path::PathBuf;
    use std::process::Command;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    pub struct Fixture {
        dir: PathBuf,
    }

    impl Fixture {
        pub fn new(tag: &str) -> Self {
            let base = std::env::var_os("TMPDIR")
                .map(PathBuf::from)
                .unwrap_or_else(std::env::temp_dir);
            let id = COUNTER.fetch_add(1, Ordering::Relaxed);
            let dir = base.join(format!(
                "jsc_rs_aarch64_lower_fixture_{tag}_{}_{id}",
                std::process::id()
            ));
            fs::create_dir(&dir).expect("create fixture scratch dir under TMPDIR");
            Self { dir }
        }

        pub fn assemble(&self, body: &str) -> Vec<u8> {
            let src = self.dir.join("fixture.s");
            let obj = self.dir.join("fixture.o");
            let full = format!(".text\n.globl _fixture\n_fixture:\n{body}\n");
            fs::write(&src, full).expect("write fixture assembly");

            let as_out = Command::new("clang")
                .args(["-arch", "arm64", "-c"])
                .arg(&src)
                .arg("-o")
                .arg(&obj)
                .output()
                .expect("invoke Apple clang for independent ARM64 verification");
            assert!(
                as_out.status.success(),
                "clang failed for:\n{body}\nstderr: {}",
                String::from_utf8_lossy(&as_out.stderr)
            );

            let ot_out = Command::new("otool")
                .arg("-t")
                .arg(&obj)
                .output()
                .expect("invoke otool to read assembled __text bytes");
            assert!(ot_out.status.success(), "otool failed");
            let text = String::from_utf8(ot_out.stdout).expect("otool utf-8 output");

            let mut bytes = Vec::new();
            let mut in_text = false;
            for line in text.lines() {
                if line.contains("(__TEXT,__text) section") {
                    in_text = true;
                    continue;
                }
                if !in_text {
                    continue;
                }
                for token in line.split_whitespace() {
                    if token.len() == 8 && token.bytes().all(|b| b.is_ascii_hexdigit()) {
                        let word = u32::from_str_radix(token, 16).expect("valid word");
                        bytes.extend_from_slice(&word.to_le_bytes());
                    }
                }
            }
            assert!(!bytes.is_empty(), "no __text bytes:\n{text}");
            bytes
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use fixture::Fixture;

fn compile_source(source: &str) -> Script {
    let utf16: Vec<u16> = source.encode_utf16().collect();
    compile(&utf16).expect("compile test script")
}

fn first_add(script: &Script) -> jsc_rs::baseline::BinaryArithPlan {
    lower_script_adds(script)
        .expect("lower adds")
        .into_iter()
        .next()
        .expect("one add plan")
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn first_sub(script: &Script) -> jsc_rs::baseline::BinaryArithPlan {
    lower_script_subs(script)
        .expect("lower subs")
        .into_iter()
        .next()
        .expect("one sub plan")
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn lower_add_with_const_matches_clang() {
    let plan = first_add(&compile_source("let a = 19; a + 23;"));
    assert_eq!(plan.op, jsc_rs::baseline::BinaryArithOp::Add);
    assert_eq!(
        plan.fast_loads,
        FastOperandLoads::OnlyLhs {
            elided_rhs_const: 23
        }
    );

    let block = lower_integer_block(&plan).expect("lower add constant");
    assert_eq!(block.slow_exits().len(), 2);
    assert_eq!(block.slow_exits()[0].kind, SlowExitKind::LhsNotInt32);
    assert_eq!(block.slow_exits()[1].kind, SlowExitKind::Int32Overflow);
    assert_eq!(block.fast_path_end, Some(block.bytes().len()));
    assert_eq!(block.slow_path_offset, block.bytes().len());
    assert!(block.is_fully_linked());

    let f = Fixture::new("add_const");
    let expected = f.assemble(
        "cmp x1, x27\n\
         b.lo Lslow\n\
         adds w0, w1, #23\n\
         b.vs Lslow\n\
         orr x0, x0, x27\n\
         Lslow:\n",
    );
    assert_eq!(block.bytes(), expected);
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn lower_add_two_registers_matches_clang() {
    let plan = first_add(&compile_source("let a = 1; let b = 2; a + b;"));
    assert_eq!(plan.fast_loads, FastOperandLoads::Both);

    let block = lower_integer_block(&plan).expect("lower add registers");
    assert_eq!(block.slow_exits().len(), 3);
    assert_eq!(block.slow_exits()[0].kind, SlowExitKind::LhsNotInt32);
    assert_eq!(block.slow_exits()[1].kind, SlowExitKind::RhsNotInt32);
    assert_eq!(block.slow_exits()[2].kind, SlowExitKind::Int32Overflow);
    assert!(block.is_fully_linked());

    let f = Fixture::new("add_regs");
    let expected = f.assemble(
        "cmp x1, x27\n\
         b.lo Lslow\n\
         cmp x2, x27\n\
         b.lo Lslow\n\
         adds w0, w1, w2\n\
         b.vs Lslow\n\
         orr x0, x0, x27\n\
         Lslow:\n",
    );
    assert_eq!(block.bytes(), expected);
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn lower_sub_two_registers_matches_clang() {
    let plan = first_sub(&compile_source("let a = 9; let b = 4; a - b;"));
    assert_eq!(plan.op, jsc_rs::baseline::BinaryArithOp::Sub);
    assert_eq!(plan.fast_loads, FastOperandLoads::Both);

    let block = lower_integer_block(&plan).expect("lower sub registers");
    assert_eq!(block.slow_exits().len(), 3);
    assert_eq!(block.slow_exits()[2].kind, SlowExitKind::Int32Overflow);
    assert_eq!(
        block.slow_exits()[2].slow_case.unwrap().kind,
        SlowCaseKind::Int32Overflow
    );

    let f = Fixture::new("sub_regs");
    let expected = f.assemble(
        "cmp x1, x27\n\
         b.lo Lslow\n\
         cmp x2, x27\n\
         b.lo Lslow\n\
         subs w0, w1, w2\n\
         b.vs Lslow\n\
         orr x0, x0, x27\n\
         Lslow:\n",
    );
    assert_eq!(block.bytes(), expected);
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn lower_add_materialized_const_matches_clang() {
    let plan = first_add(&compile_source("let a = 1; a + 305419896;"));
    assert_eq!(
        plan.fast_loads,
        FastOperandLoads::OnlyLhs {
            elided_rhs_const: 305_419_896
        }
    );

    let block = lower_integer_block(&plan).expect("lower materialized add constant");
    let f = Fixture::new("add_materialized");
    let expected = f.assemble(
        "cmp x1, x27\n\
         b.lo Lslow\n\
         movz w5, #0x5678\n\
         movk w5, #0x1234, lsl #16\n\
         adds w0, w1, w5\n\
         b.vs Lslow\n\
         orr x0, x0, x27\n\
         Lslow:\n",
    );
    assert_eq!(block.bytes(), expected);
    assert_eq!(block.fast_path_end, Some(28));
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn lower_direct_slow_matches_clang() {
    // Static string ResultType forces DirectSlowCall without running any JS.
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
        .expect("emit static string op_add");
    let stream = emitter.finish().expect("finish static stream").bytes;
    let profiles = [BinaryArithProfile::new()];
    let ctx = LoweringContext::new(&[])
        .with_num_locals(3)
        .with_profiles(&profiles);
    let plan = lower_op_add_at(&stream, 0, &ctx).expect("lower static string op_add");
    assert_eq!(
        plan.slow_path.entry,
        SlowPathEntry::DirectSlowCall(DirectSlowReason::StaticNonNumberOperand)
    );

    let block = lower_integer_block(&plan).expect("lower direct slow");
    assert_eq!(block.fast_path_end, None);
    assert_eq!(block.fast_loads, plan.fast_loads);
    assert_eq!(block.slow_path_offset, 4);
    assert!(block.slow_exits().is_empty());
    assert!(block.is_fully_linked());

    let f = Fixture::new("direct_slow");
    let expected = f.assemble("b .+4\n");
    assert_eq!(block.bytes(), expected);
}

#[test]
fn lower_preserves_plan_metadata() {
    let plan = first_add(&compile_source("let a = 1; let b = 2; a + b;"));
    let block = lower_integer_block(&plan).expect("lower add registers");
    assert_eq!(block.op, plan.op);
    assert_eq!(block.bytecode_index, plan.bytecode_index);
    assert_eq!(block.resume_offset, plan.resume_offset);
    assert_eq!(block.fast_loads, plan.fast_loads);
    assert_eq!(block.slow_path, plan.slow_path);
    assert_eq!(block.contract, RegisterContract::BASELINE_JSVALUE64);

    let last = block.slow_exits().last().unwrap();
    assert_eq!(last.target_offset, block.slow_path_offset);
    assert_eq!(last.site_offset % 4, 0);
    assert!(matches!(
        last.form,
        jsc_rs::baseline::aarch64::BranchForm::Conditional(Condition::Vs)
    ));
}

#[test]
fn lower_rejects_invalid_contracts() {
    let plan = first_add(&compile_source("let a = 1; let b = 2; a + b;"));

    let with_sp = RegisterContract {
        left: Gpr::SP,
        ..RegisterContract::BASELINE_JSVALUE64
    };
    assert!(matches!(
        lower_integer_block_with_contract(&plan, with_sp),
        Err(LowerError::InvalidContract(_))
    ));

    let duplicated = RegisterContract {
        result: Gpr::X1, // same as left
        ..RegisterContract::BASELINE_JSVALUE64
    };
    assert!(matches!(
        lower_integer_block_with_contract(&plan, duplicated),
        Err(LowerError::InvalidContract(_))
    ));

    let clobber_lr = RegisterContract {
        scratch: Gpr::LR,
        ..RegisterContract::BASELINE_JSVALUE64
    };
    assert!(matches!(
        lower_integer_block_with_contract(&plan, clobber_lr),
        Err(LowerError::InvalidContract(_))
    ));
}

#[test]
fn lower_rejects_malformed_plans() {
    // Dropping the boxing terminator is detected.
    let mut plan = first_add(&compile_source("let a = 1; let b = 2; a + b;"));
    {
        let fast = plan.fast_path.as_mut().expect("fast path");
        fast.steps.pop();
    }
    assert!(matches!(
        lower_integer_block(&plan),
        Err(LowerError::MalformedPlan(_))
    ));

    // A slow-case kind mismatch is detected.
    let mut plan = first_add(&compile_source("let a = 1; let b = 2; a + b;"));
    {
        let fast = plan.fast_path.as_mut().expect("fast path");
        fast.slow_cases[0].kind = SlowCaseKind::Int32Overflow;
    }
    assert!(matches!(
        lower_integer_block(&plan),
        Err(LowerError::MalformedPlan(_))
    ));
}

#[test]
fn lower_fast_path_words_use_contract_registers() {
    // Structural check of the emitted fast path independent of clang.
    let plan = first_add(&compile_source("let a = 1; let b = 2; a + b;"));
    let block = lower_integer_block(&plan).expect("lower add registers");
    let words: Vec<u32> = block
        .bytes()
        .as_chunks::<4>()
        .0
        .iter()
        .copied()
        .map(u32::from_le_bytes)
        .collect();

    // cmp x1, x27
    assert_eq!(
        words[0],
        jsc_rs::baseline::aarch64::compare_reg_word(
            DataSize::X,
            AddOp::Sub,
            Gpr::X1,
            Gpr::X27,
            jsc_rs::baseline::aarch64::Shift::Lsl,
            0
        )
        .unwrap()
    );
    // adds w0, w1, w2 (the checked form sets S, bit 29).
    assert_eq!(
        words[4],
        jsc_rs::baseline::aarch64::add_sub_reg_word(
            DataSize::W,
            AddOp::Add,
            Gpr::X0,
            Gpr::X1,
            Gpr::X2,
            jsc_rs::baseline::aarch64::Shift::Lsl,
            0
        )
        .unwrap()
            | (1 << 29)
    );
    // orr x0, x0, x27
    assert_eq!(
        words[6],
        logical_shifted_reg_word(
            DataSize::X,
            jsc_rs::baseline::aarch64::LogicalOp::Orr,
            Gpr::X0,
            Gpr::X0,
            Gpr::X27,
            jsc_rs::baseline::aarch64::Shift::Lsl,
            0,
            false
        )
        .unwrap()
    );
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn lower_add_const_on_left_matches_clang() {
    let plan = first_add(&compile_source("let a = 7; 23 + a;"));
    assert_eq!(
        plan.fast_loads,
        FastOperandLoads::OnlyRhs {
            elided_lhs_const: 23
        }
    );

    let block = lower_integer_block(&plan).expect("lower const-on-left add");
    assert_eq!(block.slow_exits()[0].kind, SlowExitKind::RhsNotInt32);

    let f = Fixture::new("add_const_left");
    let expected = f.assemble(
        "cmp x2, x27\n\
         b.lo Lslow\n\
         adds w0, w2, #23\n\
         b.vs Lslow\n\
         orr x0, x0, x27\n\
         Lslow:\n",
    );
    assert_eq!(block.bytes(), expected);
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn lower_add_negative_const_uses_two_registers() {
    // Only positive Int32 constants are elided from the fast path, so a negative
    // literal stays a live operand and the generic two-register add is emitted.
    let plan = first_add(&compile_source("let a = 7; a + (-8);"));
    assert_eq!(plan.fast_loads, FastOperandLoads::Both);

    let block = lower_integer_block(&plan).expect("lower negative-constant add");
    assert_eq!(block.slow_exits().len(), 3);

    let f = Fixture::new("add_negative_const");
    let expected = f.assemble(
        "cmp x1, x27\n\
         b.lo Lslow\n\
         cmp x2, x27\n\
         b.lo Lslow\n\
         adds w0, w1, w2\n\
         b.vs Lslow\n\
         orr x0, x0, x27\n\
         Lslow:\n",
    );
    assert_eq!(block.bytes(), expected);
}
