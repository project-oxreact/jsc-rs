// SPDX-License-Identifier: BSD-3-Clause
//! Differential tests for the pure ARM64 DFG numeric sequences.

use jsc_rs::dfg::arm64_numeric::compare::{
    DoubleCompare, branch_compare, compare_sequence, reference_compare,
};
use jsc_rs::dfg::arm64_numeric::convert::{
    double_to_int32_checked, double_to_int32_javascript, int32_to_double, int64_to_double,
    reference_double_to_int32_checked, reference_double_to_int32_javascript, uint32_to_double,
    uint64_to_double,
};
use jsc_rs::dfg::arm64_numeric::double::{
    DoubleIntrinsic, DoubleOp, double_sequence, intrinsic_sequence, reference_double,
    reference_intrinsic,
};
use jsc_rs::dfg::arm64_numeric::hot_loop::{
    double_accumulation_loop, reference_double_accumulation,
};
use jsc_rs::dfg::arm64_numeric::int32::{
    Int32Op, int32_abs, int32_mul_sequence, int32_negate, int32_sequence, reference_abs,
    reference_add, reference_mul, reference_negate, reference_sub,
};
use jsc_rs::dfg::arm64_numeric::int52::{
    Int52Op, double_to_int52_checked, int52_sequence, reference_add as reference_int52_add,
    reference_double_to_int52_checked as reference_double_to_int52,
    reference_sub as reference_int52_sub,
};
use jsc_rs::dfg::arm64_numeric::{
    BailoutKind, Fpr, Gpr, Instruction, Machine, Recovery, RunOutcome, apple_assembly,
};

fn same_f64(left: f64, right: f64) -> bool {
    if left.is_nan() || right.is_nan() {
        left.is_nan() && right.is_nan()
    } else {
        left.to_bits() == right.to_bits()
    }
}

fn corpus() -> Vec<f64> {
    let mut values = vec![
        0.0,
        -0.0,
        1.0,
        -1.0,
        0.5,
        -0.5,
        2.5,
        -2.5,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NAN,
        f64::MIN_POSITIVE,
        f64::MAX,
        9.007_199_254_740_992e15,
        -9.007_199_254_740_992e15,
    ];
    let mut state = 0x243f_6a88_85a3_08d3_u64;
    for _ in 0..96 {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        values.push(f64::from_bits(state));
    }
    values
}

#[test]
fn double_arithmetic_matches_the_reference() {
    let values = corpus();
    for op in [DoubleOp::Add, DoubleOp::Sub, DoubleOp::Mul, DoubleOp::Div] {
        for &lhs in &values {
            for &rhs in values.iter().take(24) {
                let code = double_sequence(op, Fpr(0), Fpr(1), Fpr(2));
                let mut machine = Machine::new();
                machine.set_f64(Fpr(1), lhs);
                machine.set_f64(Fpr(2), rhs);
                assert_eq!(machine.run(&code).unwrap(), RunOutcome::Completed);
                let expected = reference_double(op, lhs, rhs);
                assert!(
                    same_f64(machine.f64(Fpr(0)), expected),
                    "{op:?} {lhs:?} {rhs:?}"
                );
            }
        }
    }
}

#[test]
fn double_comparisons_match_the_reference() {
    let kinds = [
        DoubleCompare::EqualOrdered,
        DoubleCompare::NotEqualOrdered,
        DoubleCompare::LessOrdered,
        DoubleCompare::LessEqOrdered,
        DoubleCompare::GreaterOrdered,
        DoubleCompare::GreaterEqOrdered,
        DoubleCompare::EqualOrUnordered,
        DoubleCompare::NotEqualOrUnordered,
        DoubleCompare::LessOrUnordered,
        DoubleCompare::LessEqOrUnordered,
        DoubleCompare::GreaterOrUnordered,
        DoubleCompare::GreaterEqOrUnordered,
    ];
    let values = corpus();
    for kind in kinds {
        for &lhs in values.iter().take(40) {
            for &rhs in values.iter().take(40) {
                let code = compare_sequence(kind, Gpr(0), Fpr(1), Fpr(2));
                let mut machine = Machine::new();
                machine.set_f64(Fpr(1), lhs);
                machine.set_f64(Fpr(2), rhs);
                assert_eq!(machine.run(&code).unwrap(), RunOutcome::Completed);
                assert_eq!(
                    machine.u64(Gpr(0)) != 0,
                    reference_compare(kind, lhs, rhs),
                    "{kind:?} {lhs:?} {rhs:?}"
                );
            }
        }
    }
}

#[test]
fn integer_to_double_conversions_match_rust() {
    let integers = [
        0_i32,
        1,
        -1,
        2_147_483_647,
        -2_147_483_648,
        255,
        -255,
        123_456_789,
    ];
    for &value in &integers {
        let mut machine = Machine::new();
        machine.set_u64(Gpr(1), u64::from(value as u32));
        assert_eq!(
            machine.run(&int32_to_double(Fpr(0), Gpr(1))).unwrap(),
            RunOutcome::Completed
        );
        assert_eq!(machine.f64(Fpr(0)).to_bits(), f64::from(value).to_bits());

        let mut machine = Machine::new();
        machine.set_u64(Gpr(1), u64::from(value as u32));
        assert_eq!(
            machine.run(&uint32_to_double(Fpr(0), Gpr(1))).unwrap(),
            RunOutcome::Completed
        );
        assert_eq!(
            machine.f64(Fpr(0)).to_bits(),
            f64::from(value as u32).to_bits()
        );

        let mut machine = Machine::new();
        machine.set_u64(Gpr(1), value as i64 as u64);
        assert_eq!(
            machine.run(&int64_to_double(Fpr(0), Gpr(1))).unwrap(),
            RunOutcome::Completed
        );
        assert_eq!(
            machine.f64(Fpr(0)).to_bits(),
            (value as i64 as f64).to_bits()
        );

        let mut machine = Machine::new();
        machine.set_u64(Gpr(1), value as u64);
        assert_eq!(
            machine.run(&uint64_to_double(Fpr(0), Gpr(1))).unwrap(),
            RunOutcome::Completed
        );
        assert_eq!(
            machine.f64(Fpr(0)).to_bits(),
            (value as u64 as f64).to_bits()
        );
    }
}

#[test]
fn double_to_int32_checked_bailout_is_exact() {
    for value in [
        0.0,
        -0.0,
        0.9,
        -0.9,
        2_147_483_647.0,
        -2_147_483_648.0,
        2_147_483_648.0,
        -2_147_483_649.0,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NAN,
        1e30,
    ] {
        let code = double_to_int32_checked(Gpr(0), Fpr(1), Gpr(2), Gpr(3));
        let mut machine = Machine::new();
        machine.set_f64(Fpr(1), value);
        let outcome = machine.run(&code).unwrap();
        match reference_double_to_int32_checked(value) {
            Some(expected) => {
                assert_eq!(outcome, RunOutcome::Completed, "{value:?}");
                assert_eq!(machine.u64(Gpr(0)) as u32 as i32, expected, "{value:?}");
            }
            None => {
                let kind = if value.is_nan() {
                    BailoutKind::Nan
                } else {
                    BailoutKind::Truncation
                };
                assert_eq!(outcome, RunOutcome::Bailed(kind), "{value:?}");
            }
        }

        let mut machine = Machine::new();
        machine.set_f64(Fpr(1), value);
        assert_eq!(
            machine
                .run(&double_to_int32_javascript(Gpr(0), Fpr(1)))
                .unwrap(),
            RunOutcome::Completed
        );
        assert_eq!(
            machine.u64(Gpr(0)) as u32 as i32,
            reference_double_to_int32_javascript(value),
            "{value:?}"
        );
    }
}

#[test]
fn checked_int32_arithmetic_matches_reference() {
    let values = [
        0_i32,
        1,
        -1,
        2,
        -2,
        i32::MAX,
        i32::MIN,
        255,
        -255,
        1_000_000,
    ];
    for &lhs in &values {
        for &rhs in &values {
            for (op, reference) in [
                (Int32Op::Add, reference_add(lhs, rhs)),
                (Int32Op::Sub, reference_sub(lhs, rhs)),
                (Int32Op::Mul, reference_mul(lhs, rhs)),
            ] {
                let code =
                    int32_sequence(op, Gpr(0), Gpr(1), Gpr(2), true, Recovery::SpeculativeAdd);
                let mut machine = Machine::new();
                machine.set_u64(Gpr(1), lhs as u32 as u64);
                machine.set_u64(Gpr(2), rhs as u32 as u64);
                let outcome = machine.run(&code).unwrap();
                if reference.1 {
                    assert_eq!(outcome, RunOutcome::Bailed(BailoutKind::Overflow), "{op:?}");
                } else {
                    assert_eq!(outcome, RunOutcome::Completed, "{op:?}");
                    assert_eq!(machine.u64(Gpr(0)) as u32 as i32, reference.0, "{op:?}");
                }
            }
        }
        let (expected, overflow, negative_zero) = reference_negate(lhs);
        let mut machine = Machine::new();
        machine.set_u64(Gpr(1), lhs as u32 as u64);
        let outcome = machine
            .run(&int32_negate(Gpr(0), Gpr(1), true, true))
            .unwrap();
        if overflow {
            assert_eq!(outcome, RunOutcome::Bailed(BailoutKind::Overflow));
        } else if negative_zero {
            assert_eq!(outcome, RunOutcome::Bailed(BailoutKind::NegativeZero));
        } else {
            assert_eq!(outcome, RunOutcome::Completed);
            assert_eq!(machine.u64(Gpr(0)) as u32 as i32, expected);
        }

        let (expected, overflow) = reference_abs(lhs);
        let mut machine = Machine::new();
        machine.set_u64(Gpr(1), lhs as u32 as u64);
        let outcome = machine
            .run(&int32_abs(Gpr(0), Gpr(1), Gpr(2), true))
            .unwrap();
        if overflow {
            assert_eq!(outcome, RunOutcome::Bailed(BailoutKind::Overflow));
        } else {
            assert_eq!(outcome, RunOutcome::Completed);
            assert_eq!(machine.u64(Gpr(0)) as u32 as i32, expected);
        }
    }
}

#[test]
fn int32_mul_negative_zero_checks_match_pinned_mul() {
    let code = int32_mul_sequence(Gpr(0), Gpr(1), Gpr(2), true, true, Recovery::None);
    for (lhs, rhs) in [(-1_i32, 2_i32), (2, -1), (-1, -1)] {
        let mut machine = Machine::new();
        machine.set_u64(Gpr(1), lhs as u32 as u64);
        machine.set_u64(Gpr(2), rhs as u32 as u64);
        assert_eq!(
            machine.run(&code).unwrap(),
            RunOutcome::Bailed(BailoutKind::NegativeZero),
            "{lhs} * {rhs}"
        );
    }
    let mut machine = Machine::new();
    machine.set_u64(Gpr(1), 3);
    machine.set_u64(Gpr(2), 2);
    assert_eq!(machine.run(&code).unwrap(), RunOutcome::Completed);
    assert_eq!(machine.u64(Gpr(0)) as u32 as i32, 6);
    assert_eq!(
        apple_assembly(&code),
        vec![
            "mul w0, w1, w2",
            "b.vs Lbailout // Overflow None",
            "tst w1, w1",
            "b.mi Lbailout // NegativeZero None",
            "tst w2, w2",
            "b.mi Lbailout // NegativeZero None",
        ]
    );
}

#[test]
fn numeric_intrinsics_match_the_reference() {
    let intrinsics = [
        DoubleIntrinsic::Abs,
        DoubleIntrinsic::Negate,
        DoubleIntrinsic::Sqrt,
        DoubleIntrinsic::Min,
        DoubleIntrinsic::Max,
        DoubleIntrinsic::RoundNearest,
        DoubleIntrinsic::RoundUp,
        DoubleIntrinsic::RoundDown,
        DoubleIntrinsic::RoundTowardZero,
    ];
    for intrinsic in intrinsics {
        for &lhs in corpus().iter().take(32) {
            for &rhs in corpus().iter().take(8) {
                let code = intrinsic_sequence(intrinsic, Fpr(0), Fpr(1), Fpr(2));
                let mut machine = Machine::new();
                machine.set_f64(Fpr(1), lhs);
                machine.set_f64(Fpr(2), rhs);
                assert_eq!(machine.run(&code).unwrap(), RunOutcome::Completed);
                let expected = reference_intrinsic(intrinsic, lhs, rhs);
                assert!(
                    same_f64(machine.f64(Fpr(0)), expected),
                    "{intrinsic:?} {lhs:?} {rhs:?}"
                );
            }
        }
    }
}

#[test]
fn hot_double_loop_matches_reference() {
    let addends: [f64; 6] = [0.5, 1.5, -0.25, 0.1, 1.0, -0.0];
    for &addend in &addends {
        for iterations in [0, 1, 2, 7, 32] {
            let plan = double_accumulation_loop(addend.to_bits(), iterations);
            let (outcome, result) = plan.run().unwrap();
            assert_eq!(outcome, RunOutcome::Completed);
            let expected = reference_double_accumulation(addend, iterations);
            assert!(same_f64(result, expected), "{addend} {iterations}");
        }
    }
}

#[test]
fn checked_int52_arithmetic_and_range_conversion() {
    let values = [
        0_i64,
        1,
        -1,
        i64::MAX,
        i64::MIN,
        1_i64 << 52,
        -(1_i64 << 52),
        123_456_789,
    ];
    for &lhs in &values {
        for &rhs in &values {
            for (op, reference) in [
                (Int52Op::Add, reference_int52_add(lhs, rhs)),
                (Int52Op::Sub, reference_int52_sub(lhs, rhs)),
            ] {
                let code = int52_sequence(op, Gpr(0), Gpr(1), Gpr(2), true);
                let mut machine = Machine::new();
                machine.set_u64(Gpr(1), lhs as u64);
                machine.set_u64(Gpr(2), rhs as u64);
                let outcome = machine.run(&code).unwrap();
                if reference.1 {
                    assert_eq!(
                        outcome,
                        RunOutcome::Bailed(BailoutKind::Int52Overflow),
                        "{op:?}"
                    );
                } else {
                    assert_eq!(outcome, RunOutcome::Completed, "{op:?}");
                    assert_eq!(machine.u64(Gpr(0)) as i64, reference.0, "{op:?}");
                }
            }
        }
    }

    const LIMIT: f64 = 4_503_599_627_370_496.0;
    for value in [
        0.0,
        -0.0,
        0.9,
        -0.9,
        LIMIT - 1.0,
        -LIMIT,
        LIMIT,
        -LIMIT - 1.0,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NAN,
    ] {
        let code = double_to_int52_checked(Gpr(0), Fpr(1), Fpr(2), Fpr(3));
        let mut machine = Machine::new();
        machine.set_f64(Fpr(1), value);
        machine.set_f64(Fpr(2), -LIMIT);
        machine.set_f64(Fpr(3), LIMIT - 1.0);
        let outcome = machine.run(&code).unwrap();
        match reference_double_to_int52(value) {
            Some(expected) => {
                assert_eq!(outcome, RunOutcome::Completed, "{value:?}");
                assert_eq!(machine.u64(Gpr(0)) as i64, expected, "{value:?}");
            }
            None => {
                let kind = if value.is_nan() {
                    BailoutKind::Nan
                } else {
                    BailoutKind::Int52Overflow
                };
                assert_eq!(outcome, RunOutcome::Bailed(kind), "{value:?}");
            }
        }
    }
}

#[test]
fn branch_compare_matches_the_reference() {
    let kinds = [
        DoubleCompare::LessOrdered,
        DoubleCompare::GreaterEqOrdered,
        DoubleCompare::NotEqualOrdered,
        DoubleCompare::EqualOrUnordered,
        DoubleCompare::LessOrUnordered,
        DoubleCompare::GreaterEqOrUnordered,
    ];
    let values = [0.0, 1.0, -1.0, f64::NAN, f64::INFINITY, -0.0];
    for kind in kinds {
        for &lhs in &values {
            for &rhs in &values {
                let mut code = branch_compare(kind, Fpr(1), Fpr(2), 0, 3);
                code.extend([
                    Instruction::MovImm32 {
                        dst: Gpr(0),
                        value: 0,
                    },
                    Instruction::B { target: 2 },
                    Instruction::Label(0),
                    Instruction::MovImm32 {
                        dst: Gpr(0),
                        value: 1,
                    },
                    Instruction::Label(2),
                ]);
                let mut machine = Machine::new();
                machine.set_f64(Fpr(1), lhs);
                machine.set_f64(Fpr(2), rhs);
                assert_eq!(machine.run(&code).unwrap(), RunOutcome::Completed);
                assert_eq!(
                    machine.u64(Gpr(0)) != 0,
                    reference_compare(kind, lhs, rhs),
                    "{kind:?} {lhs:?} {rhs:?}"
                );
            }
        }
    }
}

#[test]
fn apple_assembler_fixtures_are_stable() {
    assert_eq!(
        apple_assembly(&double_sequence(DoubleOp::Add, Fpr(0), Fpr(1), Fpr(2))),
        vec!["fadd d0, d1, d2"]
    );
    assert_eq!(
        apple_assembly(&compare_sequence(
            DoubleCompare::NotEqualOrdered,
            Gpr(0),
            Fpr(1),
            Fpr(2)
        )),
        vec!["mov w0, #0", "fcmp d1, d2", "b.vs L1", "cset w0, ne", "L1:",]
    );
    assert_eq!(
        apple_assembly(&int32_sequence(
            Int32Op::Add,
            Gpr(0),
            Gpr(1),
            Gpr(2),
            true,
            Recovery::SpeculativeAdd
        )),
        vec!["add w0, w1, w2", "b.vs Lbailout // Overflow SpeculativeAdd",]
    );
    assert_eq!(
        apple_assembly(&double_to_int32_checked(Gpr(0), Fpr(1), Gpr(2), Gpr(3))),
        vec![
            "fcmp d1, d1",
            "b.vs Lbailout // Nan None",
            "fcvtzs x2, d1",
            "mov w0, w2",
            "sxtw x3, w0",
            "cmp x2, x3",
            "b.ne Lbailout // Truncation None",
        ]
    );
    assert_eq!(
        apple_assembly(&int52_sequence(Int52Op::Add, Gpr(0), Gpr(1), Gpr(2), true)),
        vec!["add x0, x1, x2", "b.vs Lbailout // Int52Overflow None",]
    );
    assert_eq!(
        apple_assembly(&branch_compare(
            DoubleCompare::NotEqualOrdered,
            Fpr(1),
            Fpr(2),
            0,
            3
        )),
        vec!["fcmp d1, d2", "b.vs L3", "b.ne L0", "L3:"]
    );
    assert_eq!(
        apple_assembly(&double_to_int52_checked(Gpr(0), Fpr(1), Fpr(2), Fpr(3))),
        vec![
            "fcmp d1, d1",
            "b.vs Lbailout // Nan None",
            "fcmp d1, d3",
            "b.gt Lbailout // Int52Overflow None",
            "fcmp d1, d2",
            "b.lt Lbailout // Int52Overflow None",
            "fcvtzs x0, d1",
        ]
    );
    let loop_asm = apple_assembly(&double_accumulation_loop(0x3ff0_0000_0000_0000, 3).code);
    assert_eq!(loop_asm.first().map(String::as_str), Some("fmov d0, #0.0"));
    assert!(loop_asm.iter().any(|line| line == "fadd d0, d0, d2"));
    assert!(loop_asm.iter().any(|line| line == "b L0"));
}

#[test]
#[ignore = "timing only; run with --ignored --nocapture"]
fn numeric_model_timing() {
    use std::hint::black_box;
    use std::time::Instant;

    let code = double_accumulation_loop(0x3ff0_0000_0000_0000, 32).code;
    let mut machine = Machine::new();
    const ROUNDS: usize = 2_000;
    let start = Instant::now();
    for _ in 0..ROUNDS {
        black_box(machine.run(&code).unwrap());
    }
    eprintln!(
        "arm64 numeric model ns/op: {:.1}",
        start.elapsed().as_nanos() as f64 / ROUNDS as f64
    );
}

#[test]
fn instruction_rendering_uses_apple_names() {
    let instructions = [
        Instruction::Fsqrt {
            dst: Fpr(0),
            src: Fpr(1),
        },
        Instruction::Scvtf64 {
            dst: Fpr(0),
            src: Gpr(1),
        },
        Instruction::Fjcvtzs {
            dst: Gpr(0),
            src: Fpr(1),
        },
        Instruction::Frintn {
            dst: Fpr(0),
            src: Fpr(1),
        },
    ];
    let rendered = apple_assembly(&instructions);
    assert_eq!(
        rendered,
        vec![
            "fsqrt d0, d1",
            "scvtf d0, x1",
            "fjcvtzs w0, d1",
            "frintn d0, d1",
        ]
    );
}
