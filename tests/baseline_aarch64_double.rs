// SPDX-License-Identifier: BSD-3-Clause
// Original Rust test suite (see LICENSE).

//! Tests for the bounded macOS ARM64 scalar-double lowerer in
//! `jsc_rs::baseline::aarch64::double`.
//!
//! Apple clang fixtures check emitted bytes; a bounded software reference model
//! checks IEEE semantics, signed zero and NaN behaviour without native execution.

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use jsc_rs::baseline::aarch64::MemOp;
use jsc_rs::baseline::aarch64::double::{
    DoubleContract, DoubleError, DoubleInstr, DoubleOp, DoubleOperand, DoublePredicate, Fpr,
    lower_double_ops, lower_double_ops_with_contract, reference_eval,
};
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use jsc_rs::baseline::aarch64::double::{
    decode_double_bits, encode_double_bits, fabs_word, fadd_word, fcmp_word, fcmp_zero_word,
    fcmpe_word, fcvtzs_w_word, fcvtzs_x_word, fcvtzu_w_word, fdiv_word, fmov_from_gpr_word,
    fmov_imm_word, fmov_reg_word, fmov_to_gpr_word, fmul_word, fneg_word,
    fp_load_store_unsigned_word, fsub_word, scvtf_w_word,
};
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use jsc_rs::baseline::aarch64::integer::RelocKind;
use jsc_rs::baseline::aarch64::integer::{BudgetLimit, LabelId};
use jsc_rs::baseline::aarch64::{Condition, Gpr};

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
                "jsc_rs_aarch64_double_fixture_{tag}_{}_{id}",
                std::process::id()
            ));
            fs::create_dir_all(&dir).expect("create fixture scratch dir under TMPDIR");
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
fn double_arithmetic_and_moves_match_clang() {
    let instrs = [
        DoubleInstr::Move {
            site: jsc_rs::baseline::aarch64::integer::SiteId(0),
            dst: Fpr::D0,
            src: DoubleOperand::reg(Fpr::D1),
        },
        DoubleInstr::Binary {
            site: jsc_rs::baseline::aarch64::integer::SiteId(1),
            op: DoubleOp::Add,
            dst: Fpr::D2,
            lhs: DoubleOperand::reg(Fpr::D0),
            rhs: DoubleOperand::reg(Fpr::D1),
        },
        DoubleInstr::Binary {
            site: jsc_rs::baseline::aarch64::integer::SiteId(2),
            op: DoubleOp::Sub,
            dst: Fpr::D3,
            lhs: DoubleOperand::reg(Fpr::D2),
            rhs: DoubleOperand::reg(Fpr::D0),
        },
        DoubleInstr::Binary {
            site: jsc_rs::baseline::aarch64::integer::SiteId(3),
            op: DoubleOp::Mul,
            dst: Fpr::D4,
            lhs: DoubleOperand::reg(Fpr::D3),
            rhs: DoubleOperand::reg(Fpr::D2),
        },
        DoubleInstr::Binary {
            site: jsc_rs::baseline::aarch64::integer::SiteId(4),
            op: DoubleOp::Div,
            dst: Fpr::D5,
            lhs: DoubleOperand::reg(Fpr::D4),
            rhs: DoubleOperand::reg(Fpr::D3),
        },
        DoubleInstr::Neg {
            site: jsc_rs::baseline::aarch64::integer::SiteId(5),
            dst: Fpr::D6,
            src: DoubleOperand::reg(Fpr::D5),
        },
        DoubleInstr::Abs {
            site: jsc_rs::baseline::aarch64::integer::SiteId(6),
            dst: Fpr::D7,
            src: DoubleOperand::reg(Fpr::D6),
        },
    ];
    let block = lower_double_ops(&instrs, BudgetLimit::per_words(64)).unwrap();
    let f = Fixture::new("arith");
    let expected = f.assemble(
        "fmov d0, d1\n\
         fadd d2, d0, d1\n\
         fsub d3, d2, d0\n\
         fmul d4, d3, d2\n\
         fdiv d5, d4, d3\n\
         fneg d6, d5\n\
         fabs d7, d6\n",
    );
    assert_eq!(block.bytes(), expected);
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn double_constants_preserve_bits_and_signed_zero() {
    let instrs = [
        DoubleInstr::Move {
            site: jsc_rs::baseline::aarch64::integer::SiteId(0),
            dst: Fpr::D0,
            src: DoubleOperand::constant(-0.0),
        },
        DoubleInstr::Move {
            site: jsc_rs::baseline::aarch64::integer::SiteId(1),
            dst: Fpr::D1,
            src: DoubleOperand::constant(1.0),
        },
        DoubleInstr::Neg {
            site: jsc_rs::baseline::aarch64::integer::SiteId(2),
            dst: Fpr::D2,
            src: DoubleOperand::reg(Fpr::D0),
        },
    ];
    let block = lower_double_ops(&instrs, BudgetLimit::per_words(32)).unwrap();
    let f = Fixture::new("consts");
    let expected = f.assemble(
        "movz x16, #0x8000, lsl #48\n\
         fmov d0, x16\n\
         movz x16, #0x3ff0, lsl #48\n\
         fmov d1, x16\n\
         fneg d2, d0\n",
    );
    assert_eq!(block.bytes(), expected);

    // JSVALUE64 double encoding round-trips signed zero and ordinary values.
    let neg_zero = encode_double_bits(-0.0);
    assert_eq!(neg_zero, 0x8002_0000_0000_0000);
    assert!(decode_double_bits(neg_zero).is_sign_negative());
    assert_eq!(decode_double_bits(neg_zero), -0.0);
    let one = encode_double_bits(1.0);
    assert_eq!(one, 0x3ff2_0000_0000_0000);
    assert_eq!(decode_double_bits(one), 1.0);
    assert!(decode_double_bits(encode_double_bits(0.0)).is_sign_positive());
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn double_fp_encodings_match_clang() {
    let f = Fixture::new("encodings");
    let expected = f.assemble(
        "fmov d0, d1\n\
         fmov d0, x1\n\
         fmov x2, d0\n\
         fadd d3, d4, d5\n\
         fsub d6, d7, d8\n\
         fmul d9, d10, d11\n\
         fdiv d12, d13, d14\n\
         fneg d15, d16\n\
         fabs d17, d18\n\
         fcmp d19, d20\n\
         fcmp d21, #0.0\n\
         fcmpe d22, d23\n\
         fcvtzs w24, d25\n\
         fcvtzu w26, d27\n\
         fcvtzs x28, d29\n\
         scvtf d0, w1\n\
         scvtf d2, x3\n\
         str d6, [sp, #0]\n\
         ldr d7, [sp, #8]\n\
         fmov d8, #1.0\n",
    );
    let mut words = Vec::new();
    for word in [
        fmov_reg_word(Fpr::D0, Fpr::D1),
        fmov_from_gpr_word(Fpr::D0, Gpr::X1),
        fmov_to_gpr_word(Gpr::X2, Fpr::D0),
        fadd_word(Fpr::D3, Fpr::D4, Fpr::D5),
        fsub_word(Fpr::D6, Fpr::D7, Fpr::D8),
        fmul_word(Fpr::D9, Fpr::D10, Fpr::D11),
        fdiv_word(Fpr::D12, Fpr::D13, Fpr::D14),
        fneg_word(Fpr::D15, Fpr::D16),
        fabs_word(Fpr::D17, Fpr::D18),
        fcmp_word(Fpr::D19, Fpr::D20),
        fcmp_zero_word(Fpr::D21),
        fcmpe_word(Fpr::D22, Fpr::D23),
        fcvtzs_w_word(Gpr::X24, Fpr::D25),
        fcvtzu_w_word(Gpr::X26, Fpr::D27),
        fcvtzs_x_word(Gpr::X28, Fpr::D29),
        scvtf_w_word(Fpr::D0, Gpr::X1),
        jsc_rs::baseline::aarch64::double::scvtf_x_word(Fpr::D2, Gpr::X3),
        fp_load_store_unsigned_word(MemOp::Store, Fpr::D6, Gpr::SP, 0).unwrap(),
        fp_load_store_unsigned_word(MemOp::Load, Fpr::D7, Gpr::SP, 8).unwrap(),
        fmov_imm_word(0x70, Fpr::D8),
    ] {
        words.extend_from_slice(&word.to_le_bytes());
    }
    assert_eq!(words, expected);
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn double_compare_and_conditional_edges_match_clang() {
    let less = LabelId(0);
    let end = LabelId(1);
    let instrs = [
        DoubleInstr::Move {
            site: jsc_rs::baseline::aarch64::integer::SiteId(0),
            dst: Fpr::D0,
            src: DoubleOperand::constant(1.0),
        },
        DoubleInstr::Move {
            site: jsc_rs::baseline::aarch64::integer::SiteId(1),
            dst: Fpr::D1,
            src: DoubleOperand::constant(2.0),
        },
        DoubleInstr::Compare {
            site: jsc_rs::baseline::aarch64::integer::SiteId(2),
            lhs: DoubleOperand::reg(Fpr::D0),
            rhs: DoubleOperand::reg(Fpr::D1),
            signaling: false,
        },
        DoubleInstr::CondBranch {
            site: jsc_rs::baseline::aarch64::integer::SiteId(3),
            condition: Condition::Mi,
            target: less,
        },
        DoubleInstr::Branch {
            site: jsc_rs::baseline::aarch64::integer::SiteId(4),
            target: end,
        },
        DoubleInstr::Bind {
            site: jsc_rs::baseline::aarch64::integer::SiteId(5),
            label: less,
        },
        DoubleInstr::BranchIf {
            site: jsc_rs::baseline::aarch64::integer::SiteId(6),
            predicate: DoublePredicate::Le,
            lhs: DoubleOperand::reg(Fpr::D0),
            rhs: DoubleOperand::reg(Fpr::D1),
            target: end,
        },
        DoubleInstr::Bind {
            site: jsc_rs::baseline::aarch64::integer::SiteId(7),
            label: end,
        },
    ];
    let block = lower_double_ops(&instrs, BudgetLimit::per_words(64)).unwrap();
    assert_eq!(block.relocations().len(), 3);
    assert_eq!(block.relocations()[0].kind, RelocKind::Branch19);
    assert_eq!(block.relocations()[1].kind, RelocKind::Branch26);
    assert_eq!(block.relocations()[2].kind, RelocKind::Branch19);

    let f = Fixture::new("branches");
    let expected = f.assemble(
        "movz x16, #0x3ff0, lsl #48\n\
         fmov d0, x16\n\
         movz x16, #0x4000, lsl #48\n\
         fmov d1, x16\n\
         fcmp d0, d1\n\
         b.mi Lless\n\
         b Lend\n\
         Lless:\n\
         fcmp d0, d1\n\
         b.ls Lend\n\
         Lend:\n",
    );
    assert_eq!(block.bytes(), expected);
}

#[test]
fn double_predicate_condition_mapping() {
    assert_eq!(DoublePredicate::Eq.condition(), Condition::Eq);
    assert_eq!(DoublePredicate::Ne.condition(), Condition::Ne);
    assert_eq!(DoublePredicate::Lt.condition(), Condition::Mi);
    assert_eq!(DoublePredicate::Le.condition(), Condition::Ls);
    assert_eq!(DoublePredicate::Gt.condition(), Condition::Gt);
    assert_eq!(DoublePredicate::Ge.condition(), Condition::Ge);
}

#[test]
fn double_reference_model_arithmetic_and_signed_zero() {
    let instrs = [
        DoubleInstr::Move {
            site: jsc_rs::baseline::aarch64::integer::SiteId(0),
            dst: Fpr::D3,
            src: DoubleOperand::reg(Fpr::D0),
        },
        DoubleInstr::Binary {
            site: jsc_rs::baseline::aarch64::integer::SiteId(1),
            op: DoubleOp::Add,
            dst: Fpr::D3,
            lhs: DoubleOperand::reg(Fpr::D3),
            rhs: DoubleOperand::reg(Fpr::D1),
        },
        DoubleInstr::Binary {
            site: jsc_rs::baseline::aarch64::integer::SiteId(2),
            op: DoubleOp::Mul,
            dst: Fpr::D3,
            lhs: DoubleOperand::reg(Fpr::D3),
            rhs: DoubleOperand::reg(Fpr::D2),
        },
    ];
    let outcome = reference_eval(
        &instrs,
        &[
            (Fpr::D0, 1.5f64.to_bits()),
            (Fpr::D1, 2.5f64.to_bits()),
            (Fpr::D2, 2.0f64.to_bits()),
        ],
    )
    .unwrap();
    let d3 = outcome
        .doubles
        .iter()
        .find(|(code, _)| *code == Fpr::D3.code())
        .map(|(_, bits)| f64::from_bits(*bits))
        .unwrap();
    assert_eq!(d3, 8.0);

    // -0.0 + -0.0 = -0.0; -0.0 + +0.0 = +0.0.
    let add = [
        DoubleInstr::Binary {
            site: jsc_rs::baseline::aarch64::integer::SiteId(0),
            op: DoubleOp::Add,
            dst: Fpr::D2,
            lhs: DoubleOperand::reg(Fpr::D0),
            rhs: DoubleOperand::reg(Fpr::D1),
        },
        DoubleInstr::Binary {
            site: jsc_rs::baseline::aarch64::integer::SiteId(1),
            op: DoubleOp::Add,
            dst: Fpr::D3,
            lhs: DoubleOperand::reg(Fpr::D0),
            rhs: DoubleOperand::constant(0.0),
        },
    ];
    let outcome = reference_eval(
        &add,
        &[
            (Fpr::D0, (-0.0f64).to_bits()),
            (Fpr::D1, (-0.0f64).to_bits()),
        ],
    )
    .unwrap();
    let get = |reg: Fpr| {
        outcome
            .doubles
            .iter()
            .find(|(code, _)| *code == reg.code())
            .map(|(_, bits)| f64::from_bits(*bits))
            .unwrap()
    };
    assert!(get(Fpr::D2).is_sign_negative());
    assert!(get(Fpr::D3).is_sign_positive());
}

#[test]
fn double_reference_model_nan_and_unordered_branches() {
    let skip = LabelId(0);
    let instrs = [
        DoubleInstr::BranchIf {
            site: jsc_rs::baseline::aarch64::integer::SiteId(0),
            predicate: DoublePredicate::Lt,
            lhs: DoubleOperand::reg(Fpr::D0),
            rhs: DoubleOperand::constant(1.0),
            target: skip,
        },
        DoubleInstr::Move {
            site: jsc_rs::baseline::aarch64::integer::SiteId(1),
            dst: Fpr::D1,
            src: DoubleOperand::constant(2.0),
        },
        DoubleInstr::Bind {
            site: jsc_rs::baseline::aarch64::integer::SiteId(2),
            label: skip,
        },
    ];
    let outcome = reference_eval(&instrs, &[(Fpr::D0, f64::NAN.to_bits())]).unwrap();
    let d1 = outcome
        .doubles
        .iter()
        .find(|(code, _)| *code == Fpr::D1.code())
        .map(|(_, bits)| f64::from_bits(*bits))
        .unwrap();
    // NaN < 1.0 is false, so the move runs.
    assert_eq!(d1, 2.0);

    // NaN != 1.0 is true, so a guarded move is skipped.
    let skip_ne = LabelId(1);
    let ne = [
        DoubleInstr::BranchIf {
            site: jsc_rs::baseline::aarch64::integer::SiteId(0),
            predicate: DoublePredicate::Ne,
            lhs: DoubleOperand::reg(Fpr::D0),
            rhs: DoubleOperand::constant(1.0),
            target: skip_ne,
        },
        DoubleInstr::Move {
            site: jsc_rs::baseline::aarch64::integer::SiteId(1),
            dst: Fpr::D1,
            src: DoubleOperand::constant(2.0),
        },
        DoubleInstr::Bind {
            site: jsc_rs::baseline::aarch64::integer::SiteId(2),
            label: skip_ne,
        },
    ];
    let outcome = reference_eval(&ne, &[(Fpr::D0, f64::NAN.to_bits())]).unwrap();
    assert!(
        outcome
            .doubles
            .iter()
            .all(|(code, _)| *code != Fpr::D1.code())
    );
}

#[test]
fn double_unsupported_and_budget_errors() {
    use jsc_rs::baseline::aarch64::integer::SiteId;

    let nan_const = [DoubleInstr::Move {
        site: SiteId(0),
        dst: Fpr::D0,
        src: DoubleOperand::constant(f64::NAN),
    }];
    assert!(matches!(
        lower_double_ops(&nan_const, BudgetLimit::per_words(16)),
        Err(DoubleError::Unsupported(_))
    ));

    let mov = [DoubleInstr::Move {
        site: SiteId(0),
        dst: Fpr::D0,
        src: DoubleOperand::constant(1.0),
    }];
    assert!(matches!(
        lower_double_ops(&mov, BudgetLimit::per_words(0)),
        Err(DoubleError::BudgetExceeded { .. })
    ));

    let bad = DoubleContract {
        scratch: Fpr::D30,
        scratch2: Fpr::D30,
        gpr_scratch: Gpr::X16,
    };
    assert!(matches!(
        lower_double_ops_with_contract(&mov, bad, BudgetLimit::per_words(16)),
        Err(DoubleError::InvalidContract(_))
    ));
    let callee = DoubleContract {
        scratch: Fpr::D8,
        scratch2: Fpr::D31,
        gpr_scratch: Gpr::X16,
    };
    assert!(matches!(
        lower_double_ops_with_contract(&mov, callee, BudgetLimit::per_words(16)),
        Err(DoubleError::InvalidContract(_))
    ));

    let l = LabelId(9);
    let unbound = [DoubleInstr::Branch {
        site: SiteId(0),
        target: l,
    }];
    assert_eq!(
        lower_double_ops(&unbound, BudgetLimit::per_words(16)),
        Err(DoubleError::UnboundLabel(l))
    );
    let duplicate = [
        DoubleInstr::Bind {
            site: SiteId(0),
            label: l,
        },
        DoubleInstr::Bind {
            site: SiteId(1),
            label: l,
        },
    ];
    assert_eq!(
        lower_double_ops(&duplicate, BudgetLimit::per_words(16)),
        Err(DoubleError::DuplicateLabel(l))
    );
}

#[test]
fn double_site_and_budget_metadata() {
    use jsc_rs::baseline::aarch64::integer::SiteId;

    let instrs = [
        DoubleInstr::Move {
            site: SiteId(10),
            dst: Fpr::D0,
            src: DoubleOperand::constant(1.0),
        },
        DoubleInstr::Binary {
            site: SiteId(11),
            op: DoubleOp::Add,
            dst: Fpr::D0,
            lhs: DoubleOperand::reg(Fpr::D0),
            rhs: DoubleOperand::reg(Fpr::D0),
        },
    ];
    let block = lower_double_ops(&instrs, BudgetLimit::per_words(16)).unwrap();
    assert_eq!(block.sites().len(), 2);
    assert_eq!(block.sites()[0].site, SiteId(10));
    assert_eq!(block.sites()[0].byte_start, 0);
    // movz + fmov
    assert_eq!(block.sites()[0].words, 2);
    assert_eq!(block.sites()[1].site, SiteId(11));
    assert_eq!(block.sites()[1].words, 1);
    assert_eq!(block.budget.used_words(), 3);
    assert_eq!(block.budget.used_bytes(), 12);
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn double_checked_to_int32_matches_clang() {
    use jsc_rs::baseline::aarch64::integer::SiteId;

    let instrs = [
        DoubleInstr::Move {
            site: SiteId(0),
            dst: Fpr::D0,
            src: DoubleOperand::constant(1.5),
        },
        DoubleInstr::ToInt32 {
            site: SiteId(1),
            dst: Gpr::X1,
            src: Fpr::D0,
            checked: true,
        },
    ];
    let block = lower_double_ops(&instrs, BudgetLimit::per_words(64)).unwrap();
    assert_eq!(block.slow_exits().len(), 4);
    assert!(block.is_fully_linked());
    assert_eq!(block.slow_path_offset, block.bytes().len());
    assert_eq!(
        block
            .slow_exits()
            .iter()
            .map(|e| e.kind)
            .collect::<Vec<_>>(),
        vec![
            jsc_rs::baseline::aarch64::double::DoubleExitKind::Nan,
            jsc_rs::baseline::aarch64::double::DoubleExitKind::OutOfRange,
            jsc_rs::baseline::aarch64::double::DoubleExitKind::OutOfRange,
            jsc_rs::baseline::aarch64::double::DoubleExitKind::NonIntegral,
        ]
    );

    let f = Fixture::new("toint");
    let expected = f.assemble(
        "movz x16, #0x3ff8, lsl #48\n\
         fmov d0, x16\n\
         fcmp d0, d0\n\
         b.vs Lnan\n\
         movz x16, #0x41e0, lsl #48\n\
         fmov d30, x16\n\
         fcmp d0, d30\n\
         b.ge Lhigh\n\
         movz x16, #0xc1e0, lsl #48\n\
         fmov d30, x16\n\
         fcmp d0, d30\n\
         b.lt Llow\n\
         fcvtzs w1, d0\n\
         scvtf d30, w1\n\
         fcmp d0, d30\n\
         b.ne Linexact\n\
         Lnan:\n\
         Lhigh:\n\
         Llow:\n\
         Linexact:\n",
    );
    assert_eq!(block.bytes(), expected);
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn double_unchecked_and_from_int32_match_clang() {
    use jsc_rs::baseline::aarch64::integer::SiteId;

    let instrs = [
        DoubleInstr::Move {
            site: SiteId(0),
            dst: Fpr::D0,
            src: DoubleOperand::reg(Fpr::D1),
        },
        DoubleInstr::ToInt32 {
            site: SiteId(1),
            dst: Gpr::X1,
            src: Fpr::D0,
            checked: false,
        },
        DoubleInstr::FromInt32 {
            site: SiteId(2),
            dst: Fpr::D2,
            src: Gpr::X1,
        },
    ];
    let block = lower_double_ops(&instrs, BudgetLimit::per_words(16)).unwrap();
    assert!(block.slow_exits().is_empty());
    let f = Fixture::new("conv");
    let expected = f.assemble("fmov d0, d1\nfcvtzs w1, d0\nscvtf d2, w1\n");
    assert_eq!(block.bytes(), expected);
}

#[test]
fn double_reference_model_conversions() {
    use jsc_rs::baseline::aarch64::double::DoubleExitKind;
    use jsc_rs::baseline::aarch64::integer::SiteId;

    let convert = |value: f64| {
        let instrs = [DoubleInstr::ToInt32 {
            site: SiteId(0),
            dst: Gpr::X1,
            src: Fpr::D0,
            checked: true,
        }];
        reference_eval(&instrs, &[(Fpr::D0, value.to_bits())]).unwrap()
    };
    let int_of = |outcome: &jsc_rs::baseline::aarch64::double::DoubleReferenceOutcome| {
        outcome
            .ints
            .iter()
            .find(|(code, _)| *code == Gpr::X1.code())
            .map(|(_, value)| *value)
    };

    assert_eq!(convert(1.5).exited, Some(DoubleExitKind::NonIntegral));
    assert_eq!(convert(f64::NAN).exited, Some(DoubleExitKind::Nan));
    assert_eq!(
        convert(2_147_483_648.0).exited,
        Some(DoubleExitKind::OutOfRange)
    );
    assert_eq!(
        convert(-2_147_483_649.0).exited,
        Some(DoubleExitKind::OutOfRange)
    );
    assert_eq!(int_of(&convert(-2_147_483_648.0)), Some(0x8000_0000));
    assert_eq!(int_of(&convert(2_147_483_647.0)), Some(0x7fff_ffff));
    assert_eq!(int_of(&convert(-0.0)), Some(0));
    assert_eq!(convert(5.0).exited, None);

    // Unchecked conversion saturates like `fcvtzs`.
    let unchecked = |value: f64| {
        let instrs = [DoubleInstr::ToInt32 {
            site: SiteId(0),
            dst: Gpr::X1,
            src: Fpr::D0,
            checked: false,
        }];
        let outcome = reference_eval(&instrs, &[(Fpr::D0, value.to_bits())]).unwrap();
        int_of(&outcome)
    };
    assert_eq!(unchecked(1.5), Some(1));
    assert_eq!(unchecked(2_147_483_648.0), Some(0x7fff_ffff));
    assert_eq!(unchecked(f64::NAN), Some(0));

    // int32 -> double is exact, including i32::MIN produced by the round trip.
    let seed = [
        DoubleInstr::ToInt32 {
            site: SiteId(0),
            dst: Gpr::X0,
            src: Fpr::D0,
            checked: true,
        },
        DoubleInstr::FromInt32 {
            site: SiteId(1),
            dst: Fpr::D2,
            src: Gpr::X0,
        },
    ];
    let outcome = reference_eval(&seed, &[(Fpr::D0, (-2_147_483_648.0f64).to_bits())]).unwrap();
    let d2 = outcome
        .doubles
        .iter()
        .find(|(code, _)| *code == Fpr::D2.code())
        .map(|(_, bits)| f64::from_bits(*bits))
        .unwrap();
    assert_eq!(d2, -2_147_483_648.0);
}

#[test]
fn double_conversion_budget_is_checked_before_partial_emit() {
    use jsc_rs::baseline::aarch64::integer::SiteId;

    let instrs = [DoubleInstr::ToInt32 {
        site: SiteId(0),
        dst: Gpr::X1,
        src: Fpr::D0,
        checked: true,
    }];
    assert!(matches!(
        lower_double_ops(&instrs, BudgetLimit::per_words(0)),
        Err(DoubleError::BudgetExceeded { .. })
    ));
}

use jsc_rs::baseline::aarch64::double::lower_double_ops_with_frame;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use jsc_rs::baseline::aarch64::integer::SpillKind;
use jsc_rs::baseline::aarch64::integer::{SpillFrame, SpillSlot};

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn double_spill_and_reload_match_clang() {
    use jsc_rs::baseline::aarch64::integer::SiteId;

    let instrs = [
        DoubleInstr::Move {
            site: SiteId(0),
            dst: Fpr::D0,
            src: DoubleOperand::constant(1.0),
        },
        DoubleInstr::Spill {
            site: SiteId(1),
            reg: Fpr::D0,
            slot: SpillSlot::new(0),
        },
        DoubleInstr::Reload {
            site: SiteId(2),
            reg: Fpr::D1,
            slot: SpillSlot::new(0),
        },
    ];
    let frame = SpillFrame::new(16).unwrap();
    let block = lower_double_ops_with_frame(
        &instrs,
        DoubleContract::BASELINE,
        BudgetLimit::per_words(16),
        frame,
    )
    .unwrap();
    assert_eq!(block.spills().len(), 2);
    assert_eq!(block.spills()[0].kind, SpillKind::Spill);
    assert_eq!(block.spills()[0].byte_offset, 8);
    assert_eq!(block.spills()[1].kind, SpillKind::Reload);
    assert_eq!(block.spills()[1].byte_offset, 12);

    let f = Fixture::new("spill");
    let expected = f.assemble(
        "movz x16, #0x3ff0, lsl #48\n\
         fmov d0, x16\n\
         str d0, [sp, #0]\n\
         ldr d1, [sp, #0]\n",
    );
    assert_eq!(block.bytes(), expected);
}

#[test]
fn double_spill_frame_is_checked() {
    use jsc_rs::baseline::aarch64::integer::SiteId;

    let frame = SpillFrame::new(16).unwrap();
    let out_of_frame = [DoubleInstr::Spill {
        site: SiteId(0),
        reg: Fpr::D0,
        slot: SpillSlot::new(16),
    }];
    assert_eq!(
        lower_double_ops_with_frame(
            &out_of_frame,
            DoubleContract::BASELINE,
            BudgetLimit::per_words(16),
            frame
        ),
        Err(DoubleError::SpillSlotOutOfFrame {
            offset: 16,
            frame_bytes: 16
        })
    );
    let unaligned = [DoubleInstr::Reload {
        site: SiteId(0),
        reg: Fpr::D0,
        slot: SpillSlot::new(4),
    }];
    assert_eq!(
        lower_double_ops_with_frame(
            &unaligned,
            DoubleContract::BASELINE,
            BudgetLimit::per_words(16),
            frame
        ),
        Err(DoubleError::SpillSlotOutOfFrame {
            offset: 4,
            frame_bytes: 16
        })
    );
    // Without a frame, FP spills are rejected.
    assert!(matches!(
        lower_double_ops(&out_of_frame, BudgetLimit::per_words(16)),
        Err(DoubleError::SpillSlotOutOfFrame { .. })
    ));
    assert!(SpillFrame::new(12).is_err());
}

#[test]
fn double_reference_model_models_spill_memory() {
    use jsc_rs::baseline::aarch64::integer::SiteId;

    let instrs = [
        DoubleInstr::Move {
            site: SiteId(0),
            dst: Fpr::D0,
            src: DoubleOperand::constant(7.5),
        },
        DoubleInstr::Spill {
            site: SiteId(1),
            reg: Fpr::D0,
            slot: SpillSlot::new(0),
        },
        DoubleInstr::Move {
            site: SiteId(2),
            dst: Fpr::D0,
            src: DoubleOperand::constant(9.5),
        },
        DoubleInstr::Reload {
            site: SiteId(3),
            reg: Fpr::D0,
            slot: SpillSlot::new(0),
        },
    ];
    let outcome = reference_eval(&instrs, &[]).unwrap();
    let d0 = outcome
        .doubles
        .iter()
        .find(|(code, _)| *code == Fpr::D0.code())
        .map(|(_, bits)| *bits)
        .unwrap();
    assert_eq!(d0, 7.5f64.to_bits());
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn double_compare_zero_loop_matches_clang() {
    use jsc_rs::baseline::aarch64::integer::{RelocKind, SiteId};

    let lloop = LabelId(0);
    let instrs = [
        DoubleInstr::Move {
            site: SiteId(0),
            dst: Fpr::D0,
            src: DoubleOperand::constant(3.0),
        },
        DoubleInstr::Bind {
            site: SiteId(1),
            label: lloop,
        },
        DoubleInstr::Binary {
            site: SiteId(2),
            op: DoubleOp::Sub,
            dst: Fpr::D0,
            lhs: DoubleOperand::reg(Fpr::D0),
            rhs: DoubleOperand::constant(1.0),
        },
        DoubleInstr::Compare {
            site: SiteId(3),
            lhs: DoubleOperand::reg(Fpr::D0),
            rhs: DoubleOperand::constant(0.0),
            signaling: false,
        },
        DoubleInstr::CondBranch {
            site: SiteId(4),
            condition: Condition::Gt,
            target: lloop,
        },
    ];
    let block = lower_double_ops(&instrs, BudgetLimit::per_words(32)).unwrap();
    assert_eq!(block.relocations().len(), 1);
    assert_eq!(block.relocations()[0].kind, RelocKind::Branch19);
    assert_eq!(block.relocations()[0].target_offset, 8);

    let f = Fixture::new("loop");
    let expected = f.assemble(
        "movz x16, #0x4008, lsl #48\n\
         fmov d0, x16\n\
         Lloop:\n\
         movz x16, #0x3ff0, lsl #48\n\
         fmov d30, x16\n\
         fsub d0, d0, d30\n\
         fcmp d0, #0.0\n\
         b.gt Lloop\n",
    );
    assert_eq!(block.bytes(), expected);

    // Reference model reaches +0.0 after three decrements.
    let outcome = reference_eval(&instrs, &[]).unwrap();
    let d0 = outcome
        .doubles
        .iter()
        .find(|(code, _)| *code == Fpr::D0.code())
        .map(|(_, bits)| f64::from_bits(*bits))
        .unwrap();
    assert_eq!(d0, 0.0);
    assert!(d0.is_sign_positive());
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn double_signaling_compare_matches_clang() {
    use jsc_rs::baseline::aarch64::integer::SiteId;

    let unordered = LabelId(0);
    let instrs = [
        DoubleInstr::Move {
            site: SiteId(0),
            dst: Fpr::D0,
            src: DoubleOperand::reg(Fpr::D1),
        },
        DoubleInstr::Compare {
            site: SiteId(1),
            lhs: DoubleOperand::reg(Fpr::D0),
            rhs: DoubleOperand::reg(Fpr::D1),
            signaling: true,
        },
        DoubleInstr::CondBranch {
            site: SiteId(2),
            condition: Condition::Vs,
            target: unordered,
        },
        DoubleInstr::Bind {
            site: SiteId(3),
            label: unordered,
        },
    ];
    let block = lower_double_ops(&instrs, BudgetLimit::per_words(16)).unwrap();
    let f = Fixture::new("fcmpe");
    let expected = f.assemble("fmov d0, d1\nfcmpe d0, d1\nb.vs Lunordered\nLunordered:\n");
    assert_eq!(block.bytes(), expected);
}

#[test]
fn double_reference_model_unordered_edges() {
    use jsc_rs::baseline::aarch64::integer::SiteId;

    let unordered = LabelId(0);
    let end = LabelId(1);
    let instrs = [
        DoubleInstr::Compare {
            site: SiteId(0),
            lhs: DoubleOperand::reg(Fpr::D0),
            rhs: DoubleOperand::constant(1.0),
            signaling: false,
        },
        DoubleInstr::CondBranch {
            site: SiteId(1),
            condition: Condition::Vs,
            target: unordered,
        },
        DoubleInstr::Move {
            site: SiteId(2),
            dst: Fpr::D1,
            src: DoubleOperand::constant(2.0),
        },
        DoubleInstr::Branch {
            site: SiteId(3),
            target: end,
        },
        DoubleInstr::Bind {
            site: SiteId(4),
            label: unordered,
        },
        DoubleInstr::Move {
            site: SiteId(5),
            dst: Fpr::D1,
            src: DoubleOperand::constant(3.0),
        },
        DoubleInstr::Bind {
            site: SiteId(6),
            label: end,
        },
    ];
    let get = |bits: u64| {
        let outcome = reference_eval(&instrs, &[(Fpr::D0, bits)]).unwrap();
        outcome
            .doubles
            .iter()
            .find(|(code, _)| *code == Fpr::D1.code())
            .map(|(_, bits)| f64::from_bits(*bits))
            .unwrap()
    };
    // NaN sets V, so the unordered edge is taken.
    assert_eq!(get(f64::NAN.to_bits()), 3.0);
    // An ordered value does not set V.
    assert_eq!(get(1.0f64.to_bits()), 2.0);
}
