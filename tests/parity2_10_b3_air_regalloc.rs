// SPDX-License-Identifier: BSD-3-Clause
//! Agent 10 task 10-3 (Target 3): Graph/native lowering expansion in B3->Air->x86-64
//! (`SExt8`, `SExt16`, `SExt8To64`, `SExt16To64`, `SExt32`, `Double Neg`, `Double Abs`)
//! and loop-weighted / frequency-coalescing Air register allocation.

use jsc_rs::air::{Bank, Block, Code, ColorError, ColorOptions, Inst, Mention, Role, Tmp, color};
use jsc_rs::b3::procedure::Procedure;
use jsc_rs::b3::value::{BlockId, Origin, Reg, Type, ValueId, WorkBudget};
use jsc_rs::b3::x86_64_adapter::{
    X86AdapterOptions, compile_b3_to_x86_64, compile_b3_to_x86_64_mixed, verify_x86_64_parity,
};
use std::collections::BTreeMap;

const GP_PALETTE: &[u32] = &[0, 1, 2, 3, 6, 7, 8, 9, 10, 11];
const FP_PALETTE: &[u32] = &[0, 1, 2, 3, 4, 5, 6, 7];

fn append_all(proc: &mut Procedure, block: BlockId, values: &[ValueId]) {
    for &id in values {
        proc.append_to_block(block, id).unwrap();
    }
}

#[test]
fn b3_x86_64_lowers_sign_extensions_and_matches_eval_oracle() {
    type ExtBuilder = fn(&mut Procedure, ValueId) -> Result<ValueId, jsc_rs::b3::value::ValueError>;
    let cases: [(&str, ExtBuilder); 5] = [
        ("sext8", |p, a| p.add_sext8(Origin::NONE, a)),
        ("sext16", |p, a| p.add_sext16(Origin::NONE, a)),
        ("sext8_to64", |p, a| p.add_sext8_to64(Origin::NONE, a)),
        ("sext16_to64", |p, a| p.add_sext16_to64(Origin::NONE, a)),
        ("sext32", |p, a| p.add_sext32(Origin::NONE, a)),
    ];
    let samples: [i64; 14] = [
        0,
        1,
        127,
        128,
        255,
        32767,
        32768,
        65535,
        -1,
        -128,
        -32768,
        i64::from(i32::MIN),
        i64::from(i32::MAX),
        0x00ff_ffff_8000_0080u64 as i64,
    ];
    let probe_vecs: Vec<[i64; 1]> = samples.iter().map(|&v| [v]).collect();
    let probes: Vec<&[i64]> = probe_vecs.iter().map(|a| a.as_slice()).collect();

    for (op_name, build_fn) in cases {
        let mut proc = Procedure::new();
        let b0 = proc.append_block();
        let arg = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
        let trunc = proc.add_trunc(Origin::NONE, arg).unwrap();
        let ext = build_fn(&mut proc, trunc).unwrap();
        let ret = proc.add_return(Origin::NONE, Some(ext)).unwrap();
        append_all(&mut proc, b0, &[arg, trunc, ext, ret]);

        let lowered = compile_b3_to_x86_64(&mut proc, GP_PALETTE, None, WorkBudget::DEFAULT)
            .unwrap_or_else(|e| panic!("{op_name}: {e:?}"));
        assert!(!lowered.encoded.bytes.is_empty(), "{op_name}");
        assert!(lowered.counters.decoded_insts > 0, "{op_name}");

        let report = verify_x86_64_parity(&proc, &lowered, &probes, 20_000)
            .unwrap_or_else(|e| panic!("{op_name}: {e:?}"));
        assert_eq!(report.probes_checked, samples.len(), "{op_name}");
        assert_eq!(report.normal_returns, samples.len(), "{op_name}");
        assert_eq!(report.decoded_checks, samples.len(), "{op_name}");
    }
}

#[test]
fn b3_x86_64_lowers_double_neg_and_abs_bit_exact_including_signed_zero_and_nan() {
    let samples: [f64; 8] = [
        0.0,
        -0.0,
        1.0,
        -42.5,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::from_bits(0x7ff8_0000_0000_0001),
        f64::from_bits(0xfff8_0000_0000_0001),
    ];
    let probe_vecs: Vec<[i64; 1]> = samples.iter().map(|&f| [f.to_bits() as i64]).collect();
    let probes: Vec<&[i64]> = probe_vecs.iter().map(|a| a.as_slice()).collect();

    for (op_name, is_neg) in [("double_neg", true), ("double_abs", false)] {
        let mut proc = Procedure::new();
        let b0 = proc.append_block();
        let arg = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
        let dbl = proc.add_bitwise_cast(Origin::NONE, arg).unwrap();
        let res = if is_neg {
            proc.add_neg(Origin::NONE, dbl).unwrap()
        } else {
            proc.add_abs(Origin::NONE, dbl).unwrap()
        };
        let back = proc.add_bitwise_cast(Origin::NONE, res).unwrap();
        let ret = proc.add_return(Origin::NONE, Some(back)).unwrap();
        append_all(&mut proc, b0, &[arg, dbl, res, back, ret]);

        let lowered = compile_b3_to_x86_64_mixed(
            &mut proc,
            GP_PALETTE,
            FP_PALETTE,
            None,
            X86AdapterOptions::default(),
            WorkBudget::DEFAULT,
        )
        .unwrap_or_else(|e| panic!("{op_name}: {e:?}"));
        assert!(!lowered.encoded.bytes.is_empty(), "{op_name}");

        let report = verify_x86_64_parity(&proc, &lowered, &probes, 20_000)
            .unwrap_or_else(|e| panic!("{op_name}: {e:?}"));
        assert_eq!(report.probes_checked, samples.len(), "{op_name}");
        assert_eq!(report.normal_returns, samples.len(), "{op_name}");
        assert_eq!(report.decoded_checks, samples.len(), "{op_name}");
    }
}

#[test]
fn air_color_prioritizes_loop_hot_temporaries_and_highest_frequency_move_partner() {
    // 1. Positive control: two equal-degree temporaries (t0 cold, t1 loop-hot) compete for
    //    one register with t2 (also live across both). t1 must keep the register while cold t0 spills.
    let t0 = Tmp::gp(0);
    let t1 = Tmp::gp(1);
    let t2 = Tmp::gp(2);
    let code = Code::new([
        // Block 0 (entry): define cold t0, hot t1, and anchor t2.
        Block::new(
            [
                Inst::mentions([Mention::new(t0, Role::Def)]),
                Inst::mentions([Mention::new(t1, Role::Def)]),
                Inst::mentions([Mention::new(t2, Role::Def)]),
            ],
            [1],
        ),
        // Block 1 (loop header with backedge 1 -> 1): uses hot t1 and t2 repeatedly.
        Block::new(
            [
                Inst::mentions([Mention::new(t1, Role::Use)]),
                Inst::mentions([Mention::new(t2, Role::Use)]),
            ],
            [1, 2],
        ),
        // Block 2 (exit): single cold use of t0.
        Block::new([Inst::mentions([Mention::new(t0, Role::Use)])], []),
    ]);
    let colored = color(
        &code,
        &ColorOptions {
            bank: Bank::Gp,
            palette: vec![10, 11],
            ..ColorOptions::default()
        },
    )
    .expect("color loop pressure");
    assert!(
        colored.register(t1).is_some() && colored.register(t2).is_some(),
        "loop-hot temporaries t1 and t2 must win registers over cold t0: {colored:?}"
    );
    assert!(colored.spilled(t0), "cold t0 should spill: {colored:?}");

    // 2. Positive control: weighted move coalescing picks register with 3 move edges over 1
    //    across non-interfering diamond predecessor blocks (like a 4-way phi merge).
    let p_a = Tmp::gp(1);
    let p_b = Tmp::gp(2);
    let x = Tmp::gp(3);
    let mut precolored = BTreeMap::new();
    precolored.insert(p_a, 10);
    precolored.insert(p_b, 11);
    let mov = |src, dst| Inst {
        mentions: vec![Mention::new(src, Role::Use), Mention::new(dst, Role::Def)],
        early_clobbers: Vec::new(),
        late_clobbers: Vec::new(),
        coalescable_move: true,
    };
    let coal_code = Code::new([
        // Block 0: dispatch to 4 mutually exclusive predecessors
        Block::new([], [1, 2, 3, 4]),
        // Block 1: 1 move from p_a (reg 10) -> x
        Block::new(
            [Inst::mentions([Mention::new(p_a, Role::Def)]), mov(p_a, x)],
            [5],
        ),
        // Blocks 2, 3, 4: 3 moves from p_b (reg 11) -> x
        Block::new(
            [Inst::mentions([Mention::new(p_b, Role::Def)]), mov(p_b, x)],
            [5],
        ),
        Block::new(
            [Inst::mentions([Mention::new(p_b, Role::Def)]), mov(p_b, x)],
            [5],
        ),
        Block::new(
            [Inst::mentions([Mention::new(p_b, Role::Def)]), mov(p_b, x)],
            [5],
        ),
        // Block 5: merge use of x
        Block::new([Inst::mentions([Mention::new(x, Role::Use)])], []),
    ]);
    let coal = color(
        &coal_code,
        &ColorOptions {
            bank: Bank::Gp,
            palette: vec![10, 11, 12],
            precolored,
            ..ColorOptions::default()
        },
    )
    .expect("color weighted coalescing");
    assert_eq!(
        coal.register(x),
        Some(11),
        "x should coalesce with 3-move partner p_b (reg 11), not 1-move p_a: {coal:?}"
    );
}

#[test]
fn negative_controls_reject_precolored_conflict_and_unsupported_float32_unary() {
    // 1. Precolored conflict is explicitly refused by `air::color`.
    let a = Tmp::gp(0);
    let b = Tmp::gp(1);
    let conflict_code = Code::new([Block::new(
        [
            Inst::mentions([Mention::new(a, Role::Def)]),
            Inst::mentions([Mention::new(b, Role::Def)]),
            Inst::mentions([Mention::new(a, Role::Use), Mention::new(b, Role::Use)]),
        ],
        [],
    )]);
    let mut precolored = BTreeMap::new();
    precolored.insert(a, 5);
    precolored.insert(b, 5);
    let err = color(
        &conflict_code,
        &ColorOptions {
            bank: Bank::Gp,
            palette: vec![5, 6],
            precolored,
            ..ColorOptions::default()
        },
    )
    .unwrap_err();
    assert!(
        matches!(err, ColorError::PrecoloredConflict { .. }),
        "{err:?}"
    );

    // 2. Float (f32) unary lowering is explicitly refused by x86-64 scalar adapter.
    let mut proc = Procedure::new();
    let b0 = proc.append_block();
    let cf = proc.add_const_float(Origin::NONE, 1.5_f32);
    let neg = proc.add_neg(Origin::NONE, cf).unwrap();
    assert_eq!(proc.get_value(neg).unwrap().ty(), Type::Float);
    let ret = proc.add_return(Origin::NONE, Some(neg)).unwrap();
    append_all(&mut proc, b0, &[cf, neg, ret]);
    let err = compile_b3_to_x86_64_mixed(
        &mut proc,
        GP_PALETTE,
        FP_PALETTE,
        None,
        X86AdapterOptions::default(),
        WorkBudget::DEFAULT,
    );
    assert!(err.is_err(), "Float f32 unary must be explicitly declined");
}
