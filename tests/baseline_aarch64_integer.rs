// SPDX-License-Identifier: BSD-3-Clause
// Original Rust test suite (see LICENSE).

//! Tests for the generalized bounded macOS ARM64 integer lowerer in
//! `jsc_rs::baseline::aarch64::integer`.
//!
//! Fixture tests assemble the expected instruction sequence with Apple clang
//! and compare byte-for-byte. A pure-Rust reference model checks semantics
//! (wrapping 32-bit arithmetic and overflow exits) without running native code.

use jsc_rs::baseline::aarch64::integer::{
    BinOp, BudgetLimit, CompareMode, Instr, IntContract, IntegerError, Operand, SiteId,
    lower_integer_ops, lower_integer_ops_with_contract, reference_eval,
};
use jsc_rs::baseline::aarch64::{AddOp, Gpr};
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use jsc_rs::baseline::aarch64::{DataSize, madd_word, mul_word, smull_word, sxtw_word};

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
                "jsc_rs_aarch64_int_fixture_{tag}_{}_{id}",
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

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn integer_arithmetic_and_compare_matches_clang() {
    let instrs = [
        Instr::Move {
            site: SiteId(0),
            dst: Gpr::X0,
            src: Operand::imm(5),
        },
        Instr::Binary {
            site: SiteId(1),
            op: BinOp::Add,
            dst: Gpr::X0,
            lhs: Operand::reg(Gpr::X0),
            rhs: Operand::imm(7),
            checked: true,
        },
        Instr::Binary {
            site: SiteId(2),
            op: BinOp::Mul,
            dst: Gpr::X1,
            lhs: Operand::reg(Gpr::X0),
            rhs: Operand::reg(Gpr::X0),
            checked: true,
        },
        Instr::Compare {
            site: SiteId(3),
            mode: CompareMode::Compare,
            lhs: Gpr::X1,
            rhs: Operand::imm(0),
        },
    ];
    let block =
        lower_integer_ops(&instrs, BudgetLimit::per_words(64)).expect("lower arithmetic block");
    assert_eq!(block.slow_exits().len(), 2);
    assert!(block.is_fully_linked());
    assert_eq!(block.slow_path_offset, block.bytes().len());

    let f = Fixture::new("arith");
    let expected = f.assemble(
        "movz w0, #5\n\
         adds w0, w0, #7\n\
         b.vs Lend\n\
         smull x16, w0, w0\n\
         sxtw x17, x16\n\
         cmp x16, x17\n\
         b.ne Lend\n\
         mov w1, w16\n\
         cmp w1, #0\n\
         Lend:\n",
    );
    assert_eq!(block.bytes(), expected);
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn integer_bitwise_shift_and_test_matches_clang() {
    let instrs = [
        Instr::Move {
            site: SiteId(0),
            dst: Gpr::X0,
            src: Operand::imm(0xff),
        },
        Instr::Binary {
            site: SiteId(1),
            op: BinOp::And,
            dst: Gpr::X1,
            lhs: Operand::reg(Gpr::X0),
            rhs: Operand::imm(0x0f),
            checked: false,
        },
        Instr::Binary {
            site: SiteId(2),
            op: BinOp::Or,
            dst: Gpr::X2,
            lhs: Operand::reg(Gpr::X1),
            rhs: Operand::imm(0x1234_5678),
            checked: false,
        },
        Instr::Binary {
            site: SiteId(3),
            op: BinOp::Xor,
            dst: Gpr::X3,
            lhs: Operand::reg(Gpr::X2),
            rhs: Operand::reg(Gpr::X1),
            checked: false,
        },
        Instr::Binary {
            site: SiteId(4),
            op: BinOp::Lsl,
            dst: Gpr::X4,
            lhs: Operand::reg(Gpr::X3),
            rhs: Operand::imm(3),
            checked: false,
        },
        Instr::Binary {
            site: SiteId(5),
            op: BinOp::Lsr,
            dst: Gpr::X5,
            lhs: Operand::reg(Gpr::X4),
            rhs: Operand::reg(Gpr::X0),
            checked: false,
        },
        Instr::Binary {
            site: SiteId(6),
            op: BinOp::Asr,
            dst: Gpr::X6,
            lhs: Operand::reg(Gpr::X5),
            rhs: Operand::imm(1),
            checked: false,
        },
        Instr::Compare {
            site: SiteId(7),
            mode: CompareMode::Test,
            lhs: Gpr::X6,
            rhs: Operand::reg(Gpr::X0),
        },
        Instr::Compare {
            site: SiteId(8),
            mode: CompareMode::Test,
            lhs: Gpr::X6,
            rhs: Operand::imm(0xff),
        },
    ];
    let block =
        lower_integer_ops(&instrs, BudgetLimit::per_words(64)).expect("lower bitwise block");
    assert!(block.slow_exits().is_empty());

    let f = Fixture::new("bitwise");
    let expected = f.assemble(
        "movz w0, #0xff\n\
         and w1, w0, #0xf\n\
         movz w16, #0x5678\n\
         movk w16, #0x1234, lsl #16\n\
         orr w2, w1, w16\n\
         eor w3, w2, w1\n\
         lsl w4, w3, #3\n\
         lsrv w5, w4, w0\n\
         asr w6, w5, #1\n\
         tst w6, w0\n\
         tst w6, #0xff\n",
    );
    assert_eq!(block.bytes(), expected);
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn integer_multiply_encodings_match_clang() {
    let f = Fixture::new("mul");
    let expected = f.assemble(
        "smull x16, w1, w2\n\
         sxtw x17, w16\n\
         mul w3, w4, w5\n\
         madd w6, w7, w8, w9\n",
    );
    let mut words = Vec::new();
    for word in [
        smull_word(Gpr::X16, Gpr::X1, Gpr::X2),
        sxtw_word(Gpr::X17, Gpr::X16).unwrap(),
        mul_word(DataSize::W, Gpr::X3, Gpr::X4, Gpr::X5),
        madd_word(DataSize::W, Gpr::X6, Gpr::X7, Gpr::X8, Gpr::X9),
    ] {
        words.extend_from_slice(&word.to_le_bytes());
    }
    assert_eq!(words, expected);
}

#[test]
fn integer_range_and_budget_errors() {
    // Immediate shift amounts are bounded to 0..=31.
    let shift = [Instr::Binary {
        site: SiteId(0),
        op: BinOp::Lsl,
        dst: Gpr::X0,
        lhs: Operand::reg(Gpr::X1),
        rhs: Operand::imm(32),
        checked: false,
    }];
    assert_eq!(
        lower_integer_ops(&shift, BudgetLimit::per_words(16)),
        Err(IntegerError::ShiftAmountOutOfRange { amount: 32 })
    );
    // Range errors are reported before budget exhaustion.
    assert_eq!(
        lower_integer_ops(&shift, BudgetLimit::per_words(0)),
        Err(IntegerError::ShiftAmountOutOfRange { amount: 32 })
    );

    // A valid instruction with no budget reports budget exhaustion.
    let mov = [Instr::Move {
        site: SiteId(0),
        dst: Gpr::X0,
        src: Operand::imm(1),
    }];
    assert!(matches!(
        lower_integer_ops(&mov, BudgetLimit::per_words(0)),
        Err(IntegerError::BudgetExceeded { .. })
    ));

    // Unsupported and malformed shapes are explicit.
    let lhs_imm = [Instr::Binary {
        site: SiteId(0),
        op: BinOp::Add,
        dst: Gpr::X0,
        lhs: Operand::imm(1),
        rhs: Operand::reg(Gpr::X1),
        checked: false,
    }];
    assert!(matches!(
        lower_integer_ops(&lhs_imm, BudgetLimit::per_words(16)),
        Err(IntegerError::Unsupported(_))
    ));
    let mul_imm = [Instr::Binary {
        site: SiteId(0),
        op: BinOp::Mul,
        dst: Gpr::X0,
        lhs: Operand::reg(Gpr::X1),
        rhs: Operand::imm(3),
        checked: true,
    }];
    assert!(matches!(
        lower_integer_ops(&mul_imm, BudgetLimit::per_words(16)),
        Err(IntegerError::Unsupported(_))
    ));
    let checked_and = [Instr::Binary {
        site: SiteId(0),
        op: BinOp::And,
        dst: Gpr::X0,
        lhs: Operand::reg(Gpr::X1),
        rhs: Operand::reg(Gpr::X2),
        checked: true,
    }];
    assert!(matches!(
        lower_integer_ops(&checked_and, BudgetLimit::per_words(16)),
        Err(IntegerError::Malformed(_))
    ));

    // Invalid contracts are rejected up front.
    let bad = IntContract {
        scratch: Gpr::X16,
        scratch2: Gpr::X16,
    };
    assert!(matches!(
        lower_integer_ops_with_contract(&mov, bad, BudgetLimit::per_words(16)),
        Err(IntegerError::InvalidContract(_))
    ));
    let sp = IntContract {
        scratch: Gpr::SP,
        scratch2: Gpr::X17,
    };
    assert!(matches!(
        lower_integer_ops_with_contract(&mov, sp, BudgetLimit::per_words(16)),
        Err(IntegerError::InvalidContract(_))
    ));
}

#[test]
fn integer_site_metadata_tracks_extents() {
    let instrs = [
        Instr::Move {
            site: SiteId(10),
            dst: Gpr::X0,
            src: Operand::imm(0xff),
        },
        Instr::Binary {
            site: SiteId(11),
            op: BinOp::Add,
            dst: Gpr::X0,
            lhs: Operand::reg(Gpr::X0),
            rhs: Operand::imm(7),
            checked: true,
        },
    ];
    let block = lower_integer_ops(&instrs, BudgetLimit::per_words(16)).unwrap();
    assert_eq!(block.sites().len(), 2);
    let first = block.sites()[0];
    assert_eq!(first.site, SiteId(10));
    assert_eq!(first.byte_start, 0);
    assert_eq!(first.byte_end, 4);
    assert_eq!(first.words, 1);
    let second = block.sites()[1];
    assert_eq!(second.site, SiteId(11));
    assert_eq!(second.byte_start, 4);
    // adds + b.vs
    assert_eq!(second.words, 2);
    assert_eq!(second.byte_end, 12);
    assert_eq!(block.budget.used_words(), 3);
    assert_eq!(block.budget.used_bytes(), 12);

    // Duplicate sites merge into one record spanning both instructions.
    let merged = [
        Instr::Move {
            site: SiteId(1),
            dst: Gpr::X0,
            src: Operand::imm(1),
        },
        Instr::Move {
            site: SiteId(1),
            dst: Gpr::X1,
            src: Operand::imm(2),
        },
    ];
    let block = lower_integer_ops(&merged, BudgetLimit::per_words(16)).unwrap();
    assert_eq!(block.sites().len(), 1);
    assert_eq!(block.sites()[0].words, 2);
    assert_eq!(block.sites()[0].byte_end, 8);
}

#[test]
fn integer_reference_model_matches_expected_values() {
    let program = [
        Instr::Move {
            site: SiteId(0),
            dst: Gpr::X0,
            src: Operand::imm(7),
        },
        Instr::Binary {
            site: SiteId(1),
            op: BinOp::Mul,
            dst: Gpr::X1,
            lhs: Operand::reg(Gpr::X0),
            rhs: Operand::reg(Gpr::X0),
            checked: true,
        },
        Instr::Binary {
            site: SiteId(2),
            op: BinOp::Add,
            dst: Gpr::X1,
            lhs: Operand::reg(Gpr::X1),
            rhs: Operand::imm(35),
            checked: true,
        },
        Instr::Binary {
            site: SiteId(3),
            op: BinOp::Xor,
            dst: Gpr::X2,
            lhs: Operand::reg(Gpr::X1),
            rhs: Operand::imm(0xff),
            checked: false,
        },
        Instr::Binary {
            site: SiteId(4),
            op: BinOp::Lsl,
            dst: Gpr::X3,
            lhs: Operand::reg(Gpr::X2),
            rhs: Operand::imm(2),
            checked: false,
        },
        Instr::Binary {
            site: SiteId(5),
            op: BinOp::Asr,
            dst: Gpr::X4,
            lhs: Operand::reg(Gpr::X3),
            rhs: Operand::imm(1),
            checked: false,
        },
        Instr::Compare {
            site: SiteId(6),
            mode: CompareMode::Compare,
            lhs: Gpr::X4,
            rhs: Operand::imm(0),
        },
    ];
    let outcome = reference_eval(&program, &[(Gpr::X0, 7)]).unwrap();
    assert!(!outcome.overflowed);
    let get = |reg: Gpr| {
        outcome
            .registers
            .iter()
            .find(|(code, _)| *code == reg.code())
            .map(|(_, value)| *value)
            .unwrap()
    };
    let expected_mul = 7i32.wrapping_mul(7) as u32;
    let expected_add = (expected_mul as i32).wrapping_add(35) as u32;
    let expected_xor = expected_add ^ 0xff;
    let expected_lsl = expected_xor.wrapping_shl(2);
    let expected_asr = ((expected_lsl as i32) >> 1) as u32;
    assert_eq!(get(Gpr::X1), expected_add);
    assert_eq!(get(Gpr::X2), expected_xor);
    assert_eq!(get(Gpr::X3), expected_lsl);
    assert_eq!(get(Gpr::X4), expected_asr);

    // Checked overflow stops the model; unchecked add wraps.
    let overflow = [
        Instr::Move {
            site: SiteId(0),
            dst: Gpr::X0,
            src: Operand::imm(i32::MAX),
        },
        Instr::Binary {
            site: SiteId(1),
            op: BinOp::Add,
            dst: Gpr::X1,
            lhs: Operand::reg(Gpr::X0),
            rhs: Operand::imm(1),
            checked: true,
        },
    ];
    assert!(reference_eval(&overflow, &[]).unwrap().overflowed);

    let wrapping = [
        Instr::Move {
            site: SiteId(0),
            dst: Gpr::X0,
            src: Operand::imm(i32::MAX),
        },
        Instr::Binary {
            site: SiteId(1),
            op: BinOp::Add,
            dst: Gpr::X1,
            lhs: Operand::reg(Gpr::X0),
            rhs: Operand::imm(1),
            checked: false,
        },
    ];
    let outcome = reference_eval(&wrapping, &[]).unwrap();
    assert!(!outcome.overflowed);
    let x1 = outcome
        .registers
        .iter()
        .find(|(code, _)| *code == Gpr::X1.code())
        .map(|(_, value)| *value)
        .unwrap();
    assert_eq!(x1, (i32::MAX).wrapping_add(1) as u32);
}

#[test]
fn integer_shift_by_register_masks_amount() {
    // Mirror AArch64 register-shift semantics: the low five bits select the amount.
    let program = [
        Instr::Move {
            site: SiteId(0),
            dst: Gpr::X0,
            src: Operand::imm(1),
        },
        Instr::Move {
            site: SiteId(1),
            dst: Gpr::X1,
            src: Operand::imm(33),
        },
        Instr::Binary {
            site: SiteId(2),
            op: BinOp::Lsl,
            dst: Gpr::X2,
            lhs: Operand::reg(Gpr::X0),
            rhs: Operand::reg(Gpr::X1),
            checked: false,
        },
    ];
    let outcome = reference_eval(&program, &[]).unwrap();
    let x2 = outcome
        .registers
        .iter()
        .find(|(code, _)| *code == Gpr::X2.code())
        .map(|(_, value)| *value)
        .unwrap();
    assert_eq!(x2, 1u32 << (33 & 31));
}

#[test]
fn integer_add_op_roundtrip_is_consistent() {
    // Sanity check the small convert helpers used by the lowering metadata.
    assert_eq!(AddOp::Add.bit(), 0);
    assert_eq!(AddOp::Sub.bit(), 1);
}

use jsc_rs::baseline::aarch64::Condition;
use jsc_rs::baseline::aarch64::integer::{LabelId, RelocError, RelocKind, checked_relocation};

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn integer_countdown_loop_matches_clang() {
    let lloop = LabelId(0);
    let instrs = [
        Instr::Move {
            site: SiteId(0),
            dst: Gpr::X0,
            src: Operand::imm(3),
        },
        Instr::Move {
            site: SiteId(1),
            dst: Gpr::X1,
            src: Operand::imm(0),
        },
        Instr::Bind {
            site: SiteId(2),
            label: lloop,
        },
        Instr::Binary {
            site: SiteId(3),
            op: BinOp::Add,
            dst: Gpr::X1,
            lhs: Operand::reg(Gpr::X1),
            rhs: Operand::reg(Gpr::X0),
            checked: false,
        },
        Instr::Binary {
            site: SiteId(4),
            op: BinOp::Sub,
            dst: Gpr::X0,
            lhs: Operand::reg(Gpr::X0),
            rhs: Operand::imm(1),
            checked: false,
        },
        Instr::Compare {
            site: SiteId(5),
            mode: CompareMode::Compare,
            lhs: Gpr::X0,
            rhs: Operand::imm(0),
        },
        Instr::CondBranch {
            site: SiteId(6),
            condition: Condition::Ne,
            target: lloop,
        },
    ];
    let block = lower_integer_ops(&instrs, BudgetLimit::per_words(64)).expect("lower loop");
    assert!(block.slow_exits().is_empty());
    assert_eq!(block.relocations().len(), 1);
    let reloc = block.relocations()[0];
    assert_eq!(reloc.kind, RelocKind::Branch19);
    assert_eq!(reloc.target_label, lloop);
    assert_eq!(reloc.site_offset, 20);
    assert_eq!(reloc.target_offset, 8);

    let f = Fixture::new("loop");
    let expected = f.assemble(
        "movz w0, #3\n\
         movz w1, #0\n\
         Lloop:\n\
         add w1, w1, w0\n\
         sub w0, w0, #1\n\
         cmp w0, #0\n\
         b.ne Lloop\n",
    );
    assert_eq!(block.bytes(), expected);
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn integer_forward_unconditional_and_conditional_branches_match_clang() {
    let skip = LabelId(0);
    let done = LabelId(1);
    let instrs = [
        Instr::Branch {
            site: SiteId(0),
            target: skip,
        },
        Instr::Move {
            site: SiteId(1),
            dst: Gpr::X0,
            src: Operand::imm(99),
        },
        Instr::Bind {
            site: SiteId(2),
            label: skip,
        },
        Instr::Compare {
            site: SiteId(3),
            mode: CompareMode::Compare,
            lhs: Gpr::X0,
            rhs: Operand::imm(0),
        },
        Instr::CondBranch {
            site: SiteId(4),
            condition: Condition::Eq,
            target: done,
        },
        Instr::Move {
            site: SiteId(5),
            dst: Gpr::X1,
            src: Operand::imm(5),
        },
        Instr::Bind {
            site: SiteId(6),
            label: done,
        },
    ];
    let block = lower_integer_ops(&instrs, BudgetLimit::per_words(64)).expect("lower branches");
    assert_eq!(block.relocations().len(), 2);
    assert_eq!(block.relocations()[0].kind, RelocKind::Branch26);
    assert_eq!(block.relocations()[0].target_offset, 8);
    assert_eq!(block.relocations()[1].kind, RelocKind::Branch19);
    assert_eq!(block.relocations()[1].target_offset, 20);

    let f = Fixture::new("branches");
    let expected = f.assemble(
        "b Lskip\n\
         movz w0, #99\n\
         Lskip:\n\
         cmp w0, #0\n\
         b.eq Ldone\n\
         movz w1, #5\n\
         Ldone:\n",
    );
    assert_eq!(block.bytes(), expected);
}

#[test]
fn integer_reference_model_runs_countdown_loop() {
    let lloop = LabelId(0);
    let instrs = [
        Instr::Move {
            site: SiteId(0),
            dst: Gpr::X0,
            src: Operand::imm(3),
        },
        Instr::Move {
            site: SiteId(1),
            dst: Gpr::X1,
            src: Operand::imm(0),
        },
        Instr::Bind {
            site: SiteId(2),
            label: lloop,
        },
        Instr::Binary {
            site: SiteId(3),
            op: BinOp::Add,
            dst: Gpr::X1,
            lhs: Operand::reg(Gpr::X1),
            rhs: Operand::reg(Gpr::X0),
            checked: false,
        },
        Instr::Binary {
            site: SiteId(4),
            op: BinOp::Sub,
            dst: Gpr::X0,
            lhs: Operand::reg(Gpr::X0),
            rhs: Operand::imm(1),
            checked: false,
        },
        Instr::Compare {
            site: SiteId(5),
            mode: CompareMode::Compare,
            lhs: Gpr::X0,
            rhs: Operand::imm(0),
        },
        Instr::CondBranch {
            site: SiteId(6),
            condition: Condition::Ne,
            target: lloop,
        },
    ];
    let outcome = reference_eval(&instrs, &[]).unwrap();
    assert!(!outcome.overflowed);
    let get = |reg: Gpr| {
        outcome
            .registers
            .iter()
            .find(|(code, _)| *code == reg.code())
            .map(|(_, value)| *value)
            .unwrap()
    };
    assert_eq!(get(Gpr::X1), 3 + 2 + 1);
    assert_eq!(get(Gpr::X0), 0);
}

#[test]
fn integer_label_errors_are_explicit() {
    let l = LabelId(7);
    let unbound = [Instr::Branch {
        site: SiteId(0),
        target: l,
    }];
    assert_eq!(
        lower_integer_ops(&unbound, BudgetLimit::per_words(16)),
        Err(IntegerError::UnboundLabel(l))
    );

    let duplicate = [
        Instr::Bind {
            site: SiteId(0),
            label: l,
        },
        Instr::Bind {
            site: SiteId(1),
            label: l,
        },
    ];
    assert_eq!(
        lower_integer_ops(&duplicate, BudgetLimit::per_words(16)),
        Err(IntegerError::DuplicateLabel(l))
    );

    // `b.al` is not a valid conditional branch.
    let al = [
        Instr::Bind {
            site: SiteId(0),
            label: l,
        },
        Instr::CondBranch {
            site: SiteId(1),
            condition: Condition::Al,
            target: l,
        },
    ];
    assert!(matches!(
        lower_integer_ops(&al, BudgetLimit::per_words(16)),
        Err(IntegerError::Encode(_))
    ));
}

#[test]
fn integer_checked_relocation_boundaries() {
    use jsc_rs::baseline::aarch64::{BRANCH_DISP_MAX, COND_BRANCH_DISP_MAX};

    assert_eq!(
        checked_relocation(RelocKind::Branch26, 0, (BRANCH_DISP_MAX as usize) * 4),
        Ok(BRANCH_DISP_MAX)
    );
    assert!(matches!(
        checked_relocation(RelocKind::Branch26, 0, ((BRANCH_DISP_MAX as usize) + 1) * 4),
        Err(RelocError::OutOfRange {
            kind: RelocKind::Branch26,
            ..
        })
    ));
    assert_eq!(
        checked_relocation(RelocKind::Branch19, 0, (COND_BRANCH_DISP_MAX as usize) * 4),
        Ok(COND_BRANCH_DISP_MAX)
    );
    assert!(matches!(
        checked_relocation(
            RelocKind::Branch19,
            0,
            ((COND_BRANCH_DISP_MAX as usize) + 1) * 4
        ),
        Err(RelocError::OutOfRange {
            kind: RelocKind::Branch19,
            ..
        })
    ));
    // A distance valid for Branch26 is out of range for Branch19.
    assert!(matches!(
        checked_relocation(RelocKind::Branch19, 0, (BRANCH_DISP_MAX as usize) * 4),
        Err(RelocError::OutOfRange { .. })
    ));
    // Alignment is checked before range.
    assert_eq!(
        checked_relocation(RelocKind::Branch26, 2, 0),
        Err(RelocError::Misaligned {
            site_offset: 2,
            target_offset: 0
        })
    );
    assert_eq!(
        checked_relocation(RelocKind::Branch26, 0, 6),
        Err(RelocError::Misaligned {
            site_offset: 0,
            target_offset: 6
        })
    );
}

use jsc_rs::baseline::aarch64::integer::{
    Aapcs64, AbiError, AbiRegClass, ParallelMoveError, SpillFrame, SpillSlot, compute_live_ranges,
    lower_integer_ops_with_frame, plan_spills, schedule_parallel_moves,
};
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use jsc_rs::baseline::aarch64::integer::{SpillKind, lower_parallel_moves};

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn integer_spill_and_reload_match_clang() {
    let frame = SpillFrame::new(16).unwrap();
    let instrs = [
        Instr::Move {
            site: SiteId(0),
            dst: Gpr::X0,
            src: Operand::imm(0x1234),
        },
        Instr::Spill {
            site: SiteId(1),
            reg: Gpr::X0,
            slot: SpillSlot::new(0),
        },
        Instr::Reload {
            site: SiteId(2),
            reg: Gpr::X1,
            slot: SpillSlot::new(0),
        },
    ];
    let block = lower_integer_ops_with_frame(
        &instrs,
        IntContract::BASELINE,
        BudgetLimit::per_words(16),
        frame,
    )
    .expect("lower spill block");
    assert_eq!(block.spills().len(), 2);
    assert_eq!(block.spills()[0].kind, SpillKind::Spill);
    assert_eq!(block.spills()[0].slot, SpillSlot::new(0));
    assert_eq!(block.spills()[0].byte_offset, 4);
    assert_eq!(block.spills()[1].kind, SpillKind::Reload);
    assert_eq!(block.spills()[1].byte_offset, 8);

    let f = Fixture::new("spill");
    let expected = f.assemble("movz w0, #0x1234\nstr x0, [sp, #0]\nldr x1, [sp, #0]\n");
    assert_eq!(block.bytes(), expected);
}

#[test]
fn integer_spill_frame_is_checked() {
    let frame = SpillFrame::new(16).unwrap();
    let out_of_frame = [Instr::Spill {
        site: SiteId(0),
        reg: Gpr::X0,
        slot: SpillSlot::new(16),
    }];
    assert_eq!(
        lower_integer_ops_with_frame(
            &out_of_frame,
            IntContract::BASELINE,
            BudgetLimit::per_words(16),
            frame
        ),
        Err(IntegerError::SpillSlotOutOfFrame {
            offset: 16,
            frame_bytes: 16
        })
    );
    let unaligned = [Instr::Reload {
        site: SiteId(0),
        reg: Gpr::X0,
        slot: SpillSlot::new(4),
    }];
    assert_eq!(
        lower_integer_ops_with_frame(
            &unaligned,
            IntContract::BASELINE,
            BudgetLimit::per_words(16),
            frame
        ),
        Err(IntegerError::SpillSlotOutOfFrame {
            offset: 4,
            frame_bytes: 16
        })
    );
    // Without a frame, spills are rejected.
    assert!(matches!(
        lower_integer_ops(&out_of_frame, BudgetLimit::per_words(16)),
        Err(IntegerError::SpillSlotOutOfFrame { .. })
    ));
    // Frame sizes must be 8-byte multiples.
    assert!(matches!(
        SpillFrame::new(12),
        Err(IntegerError::Malformed(_))
    ));
}

#[test]
fn integer_live_ranges_are_conservative() {
    let instrs = [
        Instr::Move {
            site: SiteId(0),
            dst: Gpr::X0,
            src: Operand::imm(1),
        },
        Instr::Move {
            site: SiteId(1),
            dst: Gpr::X1,
            src: Operand::imm(2),
        },
        Instr::Binary {
            site: SiteId(2),
            op: BinOp::Add,
            dst: Gpr::X2,
            lhs: Operand::reg(Gpr::X0),
            rhs: Operand::reg(Gpr::X1),
            checked: false,
        },
        Instr::Compare {
            site: SiteId(3),
            mode: CompareMode::Compare,
            lhs: Gpr::X2,
            rhs: Operand::imm(0),
        },
    ];
    let ranges = compute_live_ranges(&instrs).unwrap();
    let get = |reg: Gpr| {
        ranges
            .iter()
            .find(|range| range.reg.code() == reg.code())
            .copied()
            .unwrap()
    };
    assert_eq!(
        get(Gpr::X0),
        jsc_rs::baseline::aarch64::integer::LiveRange {
            reg: Gpr::X0,
            first: 0,
            last: 2
        }
    );
    assert_eq!(get(Gpr::X1).first, 1);
    assert_eq!(get(Gpr::X1).last, 2);
    assert_eq!(get(Gpr::X2).first, 2);
    assert_eq!(get(Gpr::X2).last, 3);
}

#[test]
fn integer_spill_planning_meets_frame_budget() {
    let instrs = [
        Instr::Move {
            site: SiteId(0),
            dst: Gpr::X0,
            src: Operand::imm(1),
        },
        Instr::Move {
            site: SiteId(1),
            dst: Gpr::X1,
            src: Operand::imm(2),
        },
        Instr::Binary {
            site: SiteId(2),
            op: BinOp::Add,
            dst: Gpr::X2,
            lhs: Operand::reg(Gpr::X0),
            rhs: Operand::reg(Gpr::X1),
            checked: false,
        },
        Instr::Compare {
            site: SiteId(3),
            mode: CompareMode::Compare,
            lhs: Gpr::X2,
            rhs: Operand::imm(0),
        },
    ];
    let ranges = compute_live_ranges(&instrs).unwrap();
    let frame = SpillFrame::new(8).unwrap();

    // Room for all three: no spills.
    let plan = plan_spills(&ranges, 4, frame).unwrap();
    assert_eq!(plan.peak_live, 3);
    assert!(plan.assignments.is_empty());

    // One register too many: spill the longest-lived (x0) into slot 0.
    let plan = plan_spills(&ranges, 2, frame).unwrap();
    assert_eq!(plan.peak_live, 3);
    assert_eq!(plan.assignments, vec![(Gpr::X0, SpillSlot::new(0))]);

    // A frame too small for the required spill is rejected.
    assert_eq!(
        plan_spills(&ranges, 2, SpillFrame::none()),
        Err(IntegerError::SpillFrameExceeded {
            needed_bytes: 8,
            frame_bytes: 0
        })
    );
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn integer_parallel_move_cycle_matches_clang() {
    let moves = [(Gpr::X1, Gpr::X2), (Gpr::X2, Gpr::X1)];
    let schedule = schedule_parallel_moves(&moves, Some(Gpr::X16)).unwrap();
    assert_eq!(
        schedule,
        vec![(Gpr::X16, Gpr::X1), (Gpr::X1, Gpr::X2), (Gpr::X2, Gpr::X16)]
    );
    let block = lower_parallel_moves(&moves, Some(Gpr::X16), BudgetLimit::per_words(8)).unwrap();
    assert_eq!(block.schedule, schedule);

    let f = Fixture::new("pmove");
    let expected = f.assemble("mov x16, x1\nmov x1, x2\nmov x2, x16\n");
    assert_eq!(block.bytes(), expected);
}

#[test]
fn integer_parallel_move_errors_and_chains() {
    // A chain schedules in dependency order.
    let chain = [(Gpr::X1, Gpr::X2), (Gpr::X2, Gpr::X3)];
    assert_eq!(
        schedule_parallel_moves(&chain, None).unwrap(),
        vec![(Gpr::X1, Gpr::X2), (Gpr::X2, Gpr::X3)]
    );
    // Identity moves are dropped.
    assert!(
        schedule_parallel_moves(&[(Gpr::X1, Gpr::X1)], None)
            .unwrap()
            .is_empty()
    );
    // Cycles need a scratch register.
    let cycle = [(Gpr::X1, Gpr::X2), (Gpr::X2, Gpr::X1)];
    assert_eq!(
        schedule_parallel_moves(&cycle, None),
        Err(ParallelMoveError::CycleWithoutScratch)
    );
    // Duplicate destinations are rejected.
    assert_eq!(
        schedule_parallel_moves(&[(Gpr::X1, Gpr::X2), (Gpr::X1, Gpr::X3)], None),
        Err(ParallelMoveError::DuplicateDestination(Gpr::X1))
    );
    // Scratch must not be an operand.
    assert_eq!(
        schedule_parallel_moves(&cycle, Some(Gpr::X1)),
        Err(ParallelMoveError::ScratchConflict(Gpr::X1))
    );
    // Reserved registers are rejected.
    assert_eq!(
        schedule_parallel_moves(&[(Gpr::X1, Gpr::SP)], None),
        Err(ParallelMoveError::ReservedRegister(Gpr::SP))
    );
}

#[test]
fn integer_abi_boundary_model() {
    assert_eq!(Aapcs64::class(Gpr::X0), AbiRegClass::Argument);
    assert_eq!(Aapcs64::class(Gpr::X7), AbiRegClass::Argument);
    assert_eq!(Aapcs64::class(Gpr::X8), AbiRegClass::CallerSaved);
    assert_eq!(Aapcs64::class(Gpr::X16), AbiRegClass::CallerSaved);
    assert_eq!(Aapcs64::class(Gpr::X18), AbiRegClass::Reserved);
    assert_eq!(Aapcs64::class(Gpr::X19), AbiRegClass::CalleeSaved);
    assert_eq!(Aapcs64::class(Gpr::X28), AbiRegClass::CalleeSaved);
    assert_eq!(Aapcs64::class(Gpr::FP), AbiRegClass::CalleeSaved);
    assert_eq!(Aapcs64::class(Gpr::LR), AbiRegClass::CalleeSaved);
    assert_eq!(Aapcs64::class(Gpr::SP), AbiRegClass::Reserved);
    assert_eq!(Aapcs64::class(Gpr::ZR), AbiRegClass::Reserved);

    assert_eq!(Aapcs64::argument_index(Gpr::X0), Some(0));
    assert_eq!(Aapcs64::argument_index(Gpr::X7), Some(7));
    assert_eq!(Aapcs64::argument_index(Gpr::X8), None);

    assert!(Aapcs64::check_call_boundary(&[Gpr::X0, Gpr::X7, Gpr::X8, Gpr::X9, Gpr::X16]).is_ok());
    assert_eq!(
        Aapcs64::check_call_boundary(&[Gpr::X19]),
        Err(AbiError::ClobbersCalleeSaved(vec![19]))
    );
    assert_eq!(
        Aapcs64::check_call_boundary(&[Gpr::X18]),
        Err(AbiError::ReservedRegister(Gpr::X18))
    );
    assert_eq!(
        Aapcs64::check_call_boundary(&[Gpr::X20, Gpr::X19, Gpr::X20]),
        Err(AbiError::ClobbersCalleeSaved(vec![19, 20]))
    );
    assert_eq!(
        Aapcs64::check_call_boundary(&[Gpr::SP]),
        Err(AbiError::ReservedRegister(Gpr::SP))
    );
}

#[test]
fn integer_reference_model_models_spill_memory() {
    let instrs = [
        Instr::Move {
            site: SiteId(0),
            dst: Gpr::X0,
            src: Operand::imm(7),
        },
        Instr::Spill {
            site: SiteId(1),
            reg: Gpr::X0,
            slot: SpillSlot::new(0),
        },
        Instr::Move {
            site: SiteId(2),
            dst: Gpr::X0,
            src: Operand::imm(9),
        },
        Instr::Reload {
            site: SiteId(3),
            reg: Gpr::X0,
            slot: SpillSlot::new(0),
        },
    ];
    let outcome = reference_eval(&instrs, &[]).unwrap();
    let x0 = outcome
        .registers
        .iter()
        .find(|(code, _)| *code == Gpr::X0.code())
        .map(|(_, value)| *value)
        .unwrap();
    assert_eq!(x0, 7);
}
