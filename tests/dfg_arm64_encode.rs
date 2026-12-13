// SPDX-License-Identifier: BSD-3-Clause
//! Exact ARM64 word fixtures for the numeric sequences.
//!
//! The expected words are Apple `as` output for the same Apple-syntax
//! instructions; the test does not run native code or the assembler.

use jsc_rs::dfg::arm64_numeric::encode::{decode_word, encode};
use jsc_rs::dfg::arm64_numeric::{Condition, Fpr, Gpr, Instruction};

fn assert_word(instruction: Instruction, word: u32) {
    let program = encode(std::slice::from_ref(&instruction)).expect("encode");
    assert_eq!(program.words, vec![word], "{instruction:?}");
    let decoded = decode_word(word).expect("decode");
    assert_eq!(decoded.word(), word, "roundtrip {instruction:?}");
}

#[test]
fn every_supported_instruction_matches_apple_words() {
    let d = |n| Fpr(n);
    let w = |n| Gpr(n);

    assert_word(
        Instruction::Fadd {
            dst: d(0),
            lhs: d(1),
            rhs: d(2),
        },
        0x1e62_2820,
    );
    assert_word(
        Instruction::Fsub {
            dst: d(0),
            lhs: d(1),
            rhs: d(2),
        },
        0x1e62_3820,
    );
    assert_word(
        Instruction::Fmul {
            dst: d(0),
            lhs: d(1),
            rhs: d(2),
        },
        0x1e62_0820,
    );
    assert_word(
        Instruction::Fdiv {
            dst: d(0),
            lhs: d(1),
            rhs: d(2),
        },
        0x1e62_1820,
    );
    assert_word(
        Instruction::Fmin {
            dst: d(0),
            lhs: d(1),
            rhs: d(2),
        },
        0x1e62_5820,
    );
    assert_word(
        Instruction::Fmax {
            dst: d(0),
            lhs: d(1),
            rhs: d(2),
        },
        0x1e62_4820,
    );
    assert_word(
        Instruction::Fabs {
            dst: d(0),
            src: d(1),
        },
        0x1e60_c020,
    );
    assert_word(
        Instruction::Fneg {
            dst: d(0),
            src: d(1),
        },
        0x1e61_4020,
    );
    assert_word(
        Instruction::Fsqrt {
            dst: d(0),
            src: d(1),
        },
        0x1e61_c020,
    );
    assert_word(
        Instruction::Frintn {
            dst: d(0),
            src: d(1),
        },
        0x1e64_4020,
    );
    assert_word(
        Instruction::Frintp {
            dst: d(0),
            src: d(1),
        },
        0x1e64_c020,
    );
    assert_word(
        Instruction::Frintm {
            dst: d(0),
            src: d(1),
        },
        0x1e65_4020,
    );
    assert_word(
        Instruction::Frintz {
            dst: d(0),
            src: d(1),
        },
        0x1e65_c020,
    );
    assert_word(
        Instruction::Fcmp {
            lhs: d(1),
            rhs: d(2),
        },
        0x1e62_2020,
    );
    assert_word(Instruction::FcmpZero { src: d(1) }, 0x1e60_2028);
    assert_word(
        Instruction::Cset {
            dst: w(0),
            condition: Condition::Eq,
        },
        0x1a9f_17e0,
    );
    assert_word(
        Instruction::Csel {
            dst: w(0),
            then: w(1),
            otherwise: w(2),
            condition: Condition::Eq,
        },
        0x1a82_0020,
    );
    assert_word(
        Instruction::MovImm32 {
            dst: w(0),
            value: 0,
        },
        0x5280_0000,
    );
    assert_word(
        Instruction::MovImm64 {
            dst: w(0),
            value: 0,
        },
        0xd280_0000,
    );
    assert_word(Instruction::FmovZero { dst: d(0) }, 0x9e67_03e0);
    assert_word(
        Instruction::FmovFromGpr {
            dst: d(0),
            src: w(0),
        },
        0x9e67_0000,
    );
    assert_word(
        Instruction::FmovToGpr {
            dst: w(0),
            src: d(0),
        },
        0x9e66_0000,
    );
    assert_word(
        Instruction::Lsr64 {
            dst: w(0),
            src: w(0),
            shift: 63,
        },
        0xd37f_fc00,
    );
    assert_word(
        Instruction::Scvtf32 {
            dst: d(0),
            src: w(0),
        },
        0x1e62_0000,
    );
    assert_word(
        Instruction::Ucvtf32 {
            dst: d(0),
            src: w(0),
        },
        0x1e63_0000,
    );
    assert_word(
        Instruction::Scvtf64 {
            dst: d(0),
            src: w(0),
        },
        0x9e62_0000,
    );
    assert_word(
        Instruction::Ucvtf64 {
            dst: d(0),
            src: w(0),
        },
        0x9e63_0000,
    );
    assert_word(
        Instruction::Fcvtzs32 {
            dst: w(0),
            src: d(0),
        },
        0x1e78_0000,
    );
    assert_word(
        Instruction::Fcvtzs64 {
            dst: w(0),
            src: d(0),
        },
        0x9e78_0000,
    );
    assert_word(
        Instruction::Fcvtzu32 {
            dst: w(0),
            src: d(0),
        },
        0x1e79_0000,
    );
    assert_word(
        Instruction::Fcvtzu64 {
            dst: w(0),
            src: d(0),
        },
        0x9e79_0000,
    );
    assert_word(
        Instruction::Fjcvtzs {
            dst: w(0),
            src: d(0),
        },
        0x1e7e_0000,
    );
    assert_word(
        Instruction::Mov32 {
            dst: w(0),
            src: w(1),
        },
        0x2a01_03e0,
    );
    assert_word(
        Instruction::Mov64 {
            dst: w(0),
            src: w(1),
        },
        0xaa01_03e0,
    );
    assert_word(
        Instruction::FmovFpr {
            dst: d(0),
            src: d(1),
        },
        0x1e60_4020,
    );
    assert_word(
        Instruction::Sxtw {
            dst: w(0),
            src: w(0),
        },
        0x9340_7c00,
    );
    assert_word(
        Instruction::Add32 {
            dst: w(0),
            lhs: w(1),
            rhs: w(2),
        },
        0x0b02_0020,
    );
    assert_word(
        Instruction::Sub32 {
            dst: w(0),
            lhs: w(1),
            rhs: w(2),
        },
        0x4b02_0020,
    );
    assert_word(
        Instruction::Mul32 {
            dst: w(0),
            lhs: w(1),
            rhs: w(2),
        },
        0x1b02_7c20,
    );
    assert_word(
        Instruction::Neg32 {
            dst: w(0),
            src: w(1),
        },
        0x4b01_03e0,
    );
    assert_word(
        Instruction::And32 {
            dst: w(0),
            lhs: w(1),
            rhs: w(2),
        },
        0x0a02_0020,
    );
    assert_word(
        Instruction::Eor32 {
            dst: w(0),
            lhs: w(1),
            rhs: w(2),
        },
        0x4a02_0020,
    );
    assert_word(
        Instruction::Tst32 {
            lhs: w(1),
            rhs: w(1),
        },
        0x6a01_003f,
    );
    assert_word(
        Instruction::Lsl32 {
            dst: w(0),
            src: w(1),
            shift: 3,
        },
        0x531d_7020,
    );
    assert_word(
        Instruction::Asr32 {
            dst: w(0),
            src: w(1),
            shift: 3,
        },
        0x1303_7c20,
    );
    assert_word(
        Instruction::Add64 {
            dst: w(0),
            lhs: w(1),
            rhs: w(2),
        },
        0x8b02_0020,
    );
    assert_word(
        Instruction::Sub64 {
            dst: w(0),
            lhs: w(1),
            rhs: w(2),
        },
        0xcb02_0020,
    );
    assert_word(
        Instruction::Cmp32 {
            lhs: w(0),
            rhs: w(1),
        },
        0x6b01_001f,
    );
    assert_word(
        Instruction::Cmp64 {
            lhs: w(0),
            rhs: w(1),
        },
        0xeb01_001f,
    );
}

#[test]
fn multiword_immediates_match_apple_words() {
    let program = encode(&[Instruction::MovImm32 {
        dst: Gpr(0),
        value: 0x1234_5678,
    }])
    .unwrap();
    assert_eq!(program.words, vec![0x528a_cf00, 0x72a2_4680]);

    let program = encode(&[Instruction::MovImm64 {
        dst: Gpr(0),
        value: 0x1234_5678_9abc_def0,
    }])
    .unwrap();
    assert_eq!(
        program.words,
        vec![0xd29b_de00, 0xf2b3_5780, 0xf2ca_cf00, 0xf2e2_4680]
    );

    let program = encode(&[Instruction::MovImm64 {
        dst: Gpr(0),
        value: 1u64 << 40,
    }])
    .unwrap();
    assert_eq!(program.words, vec![0xd2c0_2000]);

    let program = encode(&[Instruction::FmovBits {
        dst: Fpr(0),
        bits: 1.0_f64.to_bits(),
    }])
    .unwrap();
    assert_eq!(program.words, vec![0xd2e7_fe10, 0x9e67_0200]);
}

#[test]
fn branch_relocation_is_bounded_and_signed() {
    let code = vec![
        Instruction::Label(0),
        Instruction::Fadd {
            dst: Fpr(0),
            lhs: Fpr(1),
            rhs: Fpr(2),
        },
        Instruction::Bcond {
            condition: Condition::Ne,
            target: 1,
        },
        Instruction::MovImm32 {
            dst: Gpr(0),
            value: 0,
        },
        Instruction::Label(1),
        Instruction::B { target: 0 },
    ];
    let program = encode(&code).expect("encode");
    assert_eq!(program.words.len(), 4);
    assert_eq!(program.words[1], 0x5400_0041);
    assert_eq!(program.words[3], 0x17ff_fffd);
    assert_eq!(program.relocations[0].offset, 2);
    assert_eq!(program.relocations[1].offset, -3);
    assert_eq!(program.labels[&1], 3);
}

#[test]
fn bailout_stubs_are_one_per_kind() {
    use jsc_rs::dfg::arm64_numeric::{BailoutKind, BailoutPlan};
    let code = vec![
        Instruction::Add32 {
            dst: Gpr(0),
            lhs: Gpr(1),
            rhs: Gpr(2),
        },
        Instruction::BailoutIf(BailoutPlan {
            kind: BailoutKind::Overflow,
            condition: Condition::Vs,
            recovery: jsc_rs::dfg::arm64_numeric::Recovery::None,
        }),
        Instruction::Add64 {
            dst: Gpr(3),
            lhs: Gpr(4),
            rhs: Gpr(5),
        },
        Instruction::BailoutIf(BailoutPlan {
            kind: BailoutKind::Int52Overflow,
            condition: Condition::Vs,
            recovery: jsc_rs::dfg::arm64_numeric::Recovery::None,
        }),
    ];
    let program = encode(&code).expect("encode");
    assert_eq!(program.bailout_offsets.len(), 2);
    for offset in program.bailout_offsets.values() {
        assert_eq!(program.words[*offset], 0xd65f_03c0);
    }
    let overflow = program.bailout_offsets[&BailoutKind::Overflow];
    assert_eq!(program.relocations[0].offset, overflow as i32 - 1);
}
