// SPDX-License-Identifier: BSD-3-Clause
// Original Rust integration tests for the expanded Stage 8 B3-to-allocated-Air
// x86-64 bridge: integer bitwise/shifts/multiply/checked & chilled divide,
// scalar Double arithmetic/comparisons/NaN semantics, mixed-bank GP+FP spills,
// preserved slow-exit & origin maps, checked bounded fixed-offset heap loads
// and stores, independent decode_program verification, and GNU assembler byte
// parity.

#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use jsc_rs::air::{
    FpOperand, Gpr, GprInst, GprOperand, GprWidth, ShiftCount, ShiftKind, SlowExit, Xmm,
};
use jsc_rs::b3::{
    HeapRange, MemoryMeta, Opcode, Origin, PipelineConfig, Procedure, Reg, Type, WorkBudget,
    X86AdapterOptions, X86HeapConfig, X86IntValue, X86LowerError, X86ModelOutcome,
    compile_b3_to_x86_64, compile_b3_to_x86_64_mixed, run_x86_64_model, verify_x86_64_parity,
    verify_x86_64_parity_with_memory,
};

const X64_GP: [u32; 14] = [0, 1, 2, 3, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];
const X64_FP: [u32; 8] = [0, 1, 2, 3, 4, 5, 6, 7];

#[test]
fn b3_x86_64_bitwise_shifts_multiply_and_decoded_machine_parity() {
    // Whole procedure exercising 32-bit & 64-bit BitAnd, BitOr, BitXor, Mul,
    // immediate shifts, and variable-count shifts (with live rcx preserved).
    let mut proc = Procedure::new();
    let entry = proc.append_block();

    let a64 = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let b64 = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let sh64 = proc.add_argument_reg(Origin::NONE, Reg::gpr(2).unwrap());

    let mask64 = proc.add_const64(Origin::NONE, 0x0f0f_55aa);
    let c3_32 = proc.add_const32(Origin::NONE, 3);
    let sh32 = proc.add_trunc(Origin::NONE, sh64).unwrap();

    let and64 = proc
        .add_binary(Opcode::BitAnd, false, Origin::NONE, a64, mask64)
        .unwrap();
    let or64 = proc
        .add_binary(Opcode::BitOr, false, Origin::NONE, and64, b64)
        .unwrap();
    let xor64 = proc
        .add_binary(Opcode::BitXor, false, Origin::NONE, or64, a64)
        .unwrap();
    let mul64 = proc.add_mul(Origin::NONE, xor64, b64).unwrap();

    let imm_shl = proc
        .add_binary(Opcode::Shl, false, Origin::NONE, mul64, c3_32)
        .unwrap();
    let var_sshr = proc
        .add_binary(Opcode::SShr, false, Origin::NONE, imm_shl, sh32)
        .unwrap();
    let var_zshr = proc
        .add_binary(Opcode::ZShr, false, Origin::NONE, var_sshr, sh32)
        .unwrap();

    // Also exercise 32-bit multiply, bitwise, and variable shift while b64 (rcx) stays live!
    let a32 = proc.add_trunc(Origin::NONE, a64).unwrap();
    let b32 = proc.add_trunc(Origin::NONE, b64).unwrap();
    let mul32 = proc.add_mul(Origin::NONE, a32, b32).unwrap();
    let shl32 = proc
        .add_binary(Opcode::Shl, false, Origin::NONE, mul32, sh32)
        .unwrap();
    let s32 = proc
        .add_binary(Opcode::SShr, false, Origin::NONE, shl32, c3_32)
        .unwrap();
    let zext = proc.add_zext32(Origin::NONE, s32).unwrap();
    let combined = proc.add_add(Origin::NONE, var_zshr, zext).unwrap();
    // Re-use b64 (arg1 = rcx) at the end to verify variable shift preserved rcx!
    let final_val = proc.add_add(Origin::NONE, combined, b64).unwrap();
    let ret = proc.add_return(Origin::NONE, Some(final_val)).unwrap();

    for v in [
        a64, b64, sh64, mask64, c3_32, sh32, and64, or64, xor64, mul64, imm_shl, var_sshr,
        var_zshr, a32, b32, mul32, shl32, s32, zext, combined, final_val, ret,
    ] {
        proc.append_to_block(entry, v).unwrap();
    }

    let lowered = compile_b3_to_x86_64(
        &mut proc,
        &X64_GP,
        Some(PipelineConfig::o2()),
        WorkBudget::DEFAULT,
    )
    .unwrap();
    assert!(lowered.counters.decoded_insts > 0);
    assert!(lowered.encoded.slow_exits.is_empty());

    let probes: &[&[i64]] = &[
        &[0, 0, 0],
        &[17, -5, 1],
        &[-1, 3, 7],
        &[0x1234_5678_9abc_def0, 0x0000_0000_7fff_fff1, 31],
        &[i64::MIN, -3, 63],
        &[i64::MAX, 11, 65], // shift count masked mod 32 / 64
    ];
    let report = verify_x86_64_parity(&proc, &lowered, probes, 1_000).unwrap();
    assert_eq!(report.normal_returns, probes.len());
    assert_eq!(report.decoded_checks, probes.len());
}

#[test]
fn b3_x86_64_checked_and_chilled_divide_remainder_with_slow_exit_origin_maps() {
    // Part A: Trapping 64-bit Div/Mod + CheckAdd/CheckMul with distinct bytecode Origins.
    let mut trap_proc = Procedure::new();
    let tb = trap_proc.append_block();

    let a = trap_proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let b = trap_proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let c = trap_proc.add_argument_reg(Origin::NONE, Reg::gpr(2).unwrap());

    let q = trap_proc
        .add_binary(Opcode::Div, false, Origin::bytecode(101), a, b)
        .unwrap();
    let r = trap_proc
        .add_binary(Opcode::Mod, false, Origin::bytecode(102), a, b)
        .unwrap();
    let sum = trap_proc
        .add_checked(Opcode::CheckAdd, Origin::bytecode(103), q, r)
        .unwrap();
    let a32 = trap_proc.add_trunc(Origin::NONE, sum).unwrap();
    let c32 = trap_proc.add_trunc(Origin::NONE, c).unwrap();
    let prod32 = trap_proc
        .add_checked(Opcode::CheckMul, Origin::bytecode(104), a32, c32)
        .unwrap();
    let ret = trap_proc.add_return(Origin::NONE, Some(prod32)).unwrap();

    for v in [a, b, c, q, r, sum, a32, c32, prod32, ret] {
        trap_proc.append_to_block(tb, v).unwrap();
    }

    let mut lowered_trap = compile_b3_to_x86_64(
        &mut trap_proc,
        &X64_GP,
        Some(PipelineConfig::o2()),
        WorkBudget::DEFAULT,
    )
    .unwrap();

    assert_eq!(lowered_trap.slow_exit_map.len(), 4);
    assert_eq!(lowered_trap.encoded.slow_exits.len(), 4);
    let origins: Vec<Origin> = lowered_trap
        .slow_exit_map
        .iter()
        .map(|s| s.origin)
        .collect();
    assert_eq!(
        origins,
        vec![
            Origin::bytecode(101),
            Origin::bytecode(102),
            Origin::bytecode(103),
            Origin::bytecode(104),
        ]
    );
    assert_eq!(
        lowered_trap.slow_exit_map[0].reason,
        SlowExit::Host("b3_int_div_trap")
    );
    assert_eq!(
        lowered_trap.slow_exit_map[2].reason,
        SlowExit::Host("int64_overflow")
    );
    assert_eq!(
        lowered_trap.slow_exit_map[3].reason,
        SlowExit::Int32Overflow
    );
    assert!(lowered_trap.slow_exit_map[2].stackmap_index.is_some());
    assert!(lowered_trap.slow_exit_map[3].stackmap_index.is_some());

    let trap_probes: &[&[i64]] = &[
        &[25, 4, 3],            // q=6, r=1, sum=7, prod=21
        &[-25, 4, -2],          // q=-6, r=-1, sum=-7, prod=14
        &[10, 0, 1],            // Div by zero -> SlowExit
        &[i64::MIN, -1, 1],     // Signed INT64_MIN / -1 -> SlowExit
        &[100_000, 1, 100_000], // CheckMul Int32 overflow -> SlowExit
    ];
    let report = verify_x86_64_parity(&trap_proc, &lowered_trap, trap_probes, 1_000).unwrap();
    assert_eq!(report.normal_returns, 2);
    assert_eq!(report.slow_exits, 3);
    assert_eq!(report.decoded_checks, 2);

    // Link all slow exits cleanly.
    let stub = lowered_trap.encoded.bytes.len();
    lowered_trap.encoded.link_slow_exits(stub).unwrap();
    assert!(lowered_trap.encoded.is_fully_linked());

    // Part B: Chilled 32-bit & 64-bit signed Div/Mod parity.
    let mut chill_proc = Procedure::new();
    let cb = chill_proc.append_block();

    let ca = chill_proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let cd = chill_proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let cq64 = chill_proc
        .add_binary(Opcode::Div, true, Origin::NONE, ca, cd)
        .unwrap();
    let cr64 = chill_proc
        .add_binary(Opcode::Mod, true, Origin::NONE, ca, cd)
        .unwrap();
    let ca32 = chill_proc.add_trunc(Origin::NONE, ca).unwrap();
    let cd32 = chill_proc.add_trunc(Origin::NONE, cd).unwrap();
    let cq32 = chill_proc
        .add_binary(Opcode::Div, true, Origin::NONE, ca32, cd32)
        .unwrap();
    let cr32 = chill_proc
        .add_binary(Opcode::Mod, true, Origin::NONE, ca32, cd32)
        .unwrap();
    let sum32 = chill_proc.add_add(Origin::NONE, cq32, cr32).unwrap();
    let zext32 = chill_proc.add_zext32(Origin::NONE, sum32).unwrap();
    let csum1 = chill_proc.add_add(Origin::NONE, cq64, cr64).unwrap();
    let csum2 = chill_proc.add_add(Origin::NONE, csum1, zext32).unwrap();
    let cret = chill_proc.add_return(Origin::NONE, Some(csum2)).unwrap();
    for v in [
        ca, cd, cq64, cr64, ca32, cd32, cq32, cr32, sum32, zext32, csum1, csum2, cret,
    ] {
        chill_proc.append_to_block(cb, v).unwrap();
    }

    let lowered_chill =
        compile_b3_to_x86_64(&mut chill_proc, &X64_GP, None, WorkBudget::DEFAULT).unwrap();
    assert!(lowered_chill.encoded.slow_exits.is_empty());

    let chill_probes: &[&[i64]] = &[
        &[100, 7],
        &[100, 0],                  // chill div/mod by 0 -> 0
        &[i64::MIN, -1],            // chill INT64_MIN / -1 -> INT64_MIN, mod -> 0
        &[i64::from(i32::MIN), -1], // chill INT32_MIN / -1 -> INT32_MIN, mod -> 0
        &[-37, 5],
    ];
    let crep = verify_x86_64_parity(&chill_proc, &lowered_chill, chill_probes, 1_000).unwrap();
    assert_eq!(crep.normal_returns, chill_probes.len());
    assert_eq!(crep.decoded_checks, chill_probes.len());
}

#[test]
fn b3_x86_64_double_arithmetic_comparisons_nan_mixed_bank_spills_and_decoded_parity() {
    // Part A: Scalar Double arithmetic, BitwiseCast, all 7 IEEE-754 comparisons
    // (Equal, NotEqual, LessThan, GreaterThan, LessEqual, GreaterEqual,
    // EqualOrUnordered), and Double Select with NaN & signed-zero probes.
    let mut proc = Procedure::new();
    let entry = proc.append_block();

    let a_bits = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let b_bits = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let a = proc.add_bitwise_cast(Origin::NONE, a_bits).unwrap();
    let b = proc.add_bitwise_cast(Origin::NONE, b_bits).unwrap();

    let two = proc.add_const_double(Origin::NONE, 2.0);
    let sum = proc.add_add(Origin::NONE, a, b).unwrap();
    let diff = proc.add_sub(Origin::NONE, a, b).unwrap();
    let prod = proc.add_mul(Origin::NONE, sum, two).unwrap();
    let quot = proc
        .add_binary(Opcode::Div, false, Origin::NONE, prod, two)
        .unwrap();

    let c_eq = proc
        .add_binary(Opcode::Equal, false, Origin::NONE, a, b)
        .unwrap();
    let c_ne = proc
        .add_binary(Opcode::NotEqual, false, Origin::NONE, a, b)
        .unwrap();
    let c_lt = proc
        .add_binary(Opcode::LessThan, false, Origin::NONE, a, b)
        .unwrap();
    let c_gt = proc
        .add_binary(Opcode::GreaterThan, false, Origin::NONE, a, b)
        .unwrap();
    let c_le = proc
        .add_binary(Opcode::LessEqual, false, Origin::NONE, a, b)
        .unwrap();
    let c_ge = proc
        .add_binary(Opcode::GreaterEqual, false, Origin::NONE, a, b)
        .unwrap();
    let c_eu = proc
        .add_binary(Opcode::EqualOrUnordered, false, Origin::NONE, a, b)
        .unwrap();

    // Pack all 7 boolean comparison bits into a 7-bit integer mask!
    let s1 = proc.add_const32(Origin::NONE, 1);
    let s2 = proc.add_const32(Origin::NONE, 2);
    let s3 = proc.add_const32(Origin::NONE, 3);
    let s4 = proc.add_const32(Origin::NONE, 4);
    let s5 = proc.add_const32(Origin::NONE, 5);
    let s6 = proc.add_const32(Origin::NONE, 6);
    let b1 = proc
        .add_binary(Opcode::Shl, false, Origin::NONE, c_ne, s1)
        .unwrap();
    let b2 = proc
        .add_binary(Opcode::Shl, false, Origin::NONE, c_lt, s2)
        .unwrap();
    let b3 = proc
        .add_binary(Opcode::Shl, false, Origin::NONE, c_gt, s3)
        .unwrap();
    let b4 = proc
        .add_binary(Opcode::Shl, false, Origin::NONE, c_le, s4)
        .unwrap();
    let b5 = proc
        .add_binary(Opcode::Shl, false, Origin::NONE, c_ge, s5)
        .unwrap();
    let b6 = proc
        .add_binary(Opcode::Shl, false, Origin::NONE, c_eu, s6)
        .unwrap();
    let m01 = proc
        .add_binary(Opcode::BitOr, false, Origin::NONE, c_eq, b1)
        .unwrap();
    let m2 = proc
        .add_binary(Opcode::BitOr, false, Origin::NONE, m01, b2)
        .unwrap();
    let m3 = proc
        .add_binary(Opcode::BitOr, false, Origin::NONE, m2, b3)
        .unwrap();
    let m4 = proc
        .add_binary(Opcode::BitOr, false, Origin::NONE, m3, b4)
        .unwrap();
    let m5 = proc
        .add_binary(Opcode::BitOr, false, Origin::NONE, m4, b5)
        .unwrap();
    let mask32 = proc
        .add_binary(Opcode::BitOr, false, Origin::NONE, m5, b6)
        .unwrap();
    let mask64 = proc.add_zext32(Origin::NONE, mask32).unwrap();

    // Select between `quot` and `diff` using `c_lt`, bitcast to Int64, XOR with mask64.
    let chosen_fp = proc.add_select(Origin::NONE, c_lt, quot, diff).unwrap();
    let chosen_bits = proc.add_bitwise_cast(Origin::NONE, chosen_fp).unwrap();
    let out = proc
        .add_binary(Opcode::BitXor, false, Origin::NONE, chosen_bits, mask64)
        .unwrap();
    let ret = proc.add_return(Origin::NONE, Some(out)).unwrap();

    for v in [
        a_bits,
        b_bits,
        a,
        b,
        two,
        sum,
        diff,
        prod,
        quot,
        c_eq,
        c_ne,
        c_lt,
        c_gt,
        c_le,
        c_ge,
        c_eu,
        s1,
        s2,
        s3,
        s4,
        s5,
        s6,
        b1,
        b2,
        b3,
        b4,
        b5,
        b6,
        m01,
        m2,
        m3,
        m4,
        m5,
        mask32,
        mask64,
        chosen_fp,
        chosen_bits,
        out,
        ret,
    ] {
        proc.append_to_block(entry, v).unwrap();
    }

    let lowered = compile_b3_to_x86_64_mixed(
        &mut proc,
        &X64_GP,
        &X64_FP,
        Some(PipelineConfig::o2()),
        X86AdapterOptions::default(),
        WorkBudget::DEFAULT,
    )
    .unwrap();

    let p_ord_lt = [1.5f64.to_bits() as i64, 3.25f64.to_bits() as i64];
    let p_ord_gt = [5.0f64.to_bits() as i64, (-2.5f64).to_bits() as i64];
    let p_signed_zero = [0.0f64.to_bits() as i64, (-0.0f64).to_bits() as i64];
    let p_nan_l = [f64::NAN.to_bits() as i64, 1.0f64.to_bits() as i64];
    let p_nan_r = [1.0f64.to_bits() as i64, f64::NAN.to_bits() as i64];
    let p_inf = [
        f64::INFINITY.to_bits() as i64,
        f64::NEG_INFINITY.to_bits() as i64,
    ];
    let probes: &[&[i64]] = &[
        &p_ord_lt,
        &p_ord_gt,
        &p_signed_zero,
        &p_nan_l,
        &p_nan_r,
        &p_inf,
    ];
    let report = verify_x86_64_parity(&proc, &lowered, probes, 1_000).unwrap();
    assert_eq!(report.normal_returns, probes.len());
    assert_eq!(report.decoded_checks, probes.len());

    // Part B: Genuine mixed-bank GP + FP spills in the same procedure on tight
    // 4-GP `[0, 1, 2, 3]` and 4-XMM `[0, 1, 2, 3]` palettes, returning scalar
    // Double directly in xmm0!
    // Each bank builds a 5-clique where the long-lived single-use value (`gs`
    // in GP, `fs` in FP) spills cleanly with >=1 free scratch at both def & use.
    let mut fp_spill = Procedure::new();
    let fb = fp_spill.append_block();
    let x0_bits = fp_spill.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let x1_bits = fp_spill.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let c3 = fp_spill.add_const64(Origin::NONE, 3);
    let c5 = fp_spill.add_const64(Origin::NONE, 5);
    let gs = fp_spill
        .add_binary(Opcode::BitXor, false, Origin::NONE, x0_bits, x1_bits)
        .unwrap();
    let g1 = fp_spill.add_add(Origin::NONE, x0_bits, c3).unwrap();
    let g2 = fp_spill.add_add(Origin::NONE, x1_bits, c5).unwrap();
    let fa = fp_spill.add_bitwise_cast(Origin::NONE, x0_bits).unwrap();
    let fb_v = fp_spill.add_bitwise_cast(Origin::NONE, x1_bits).unwrap();
    let g3a = fp_spill.add_add(Origin::NONE, g1, g2).unwrap();
    let g3b = fp_spill
        .add_binary(Opcode::BitXor, false, Origin::NONE, g1, g2)
        .unwrap();
    let g3 = fp_spill.add_add(Origin::NONE, g3a, g3b).unwrap();
    let g_acc = fp_spill.add_add(Origin::NONE, g3, gs).unwrap();
    let c1_64 = fp_spill.add_const64(Origin::NONE, 1);
    let c0_64 = fp_spill.add_const64(Origin::NONE, 0);
    let g_bit = fp_spill
        .add_binary(Opcode::BitAnd, false, Origin::NONE, g_acc, c1_64)
        .unwrap();
    let g_even = fp_spill
        .add_binary(Opcode::Equal, false, Origin::NONE, g_bit, c0_64)
        .unwrap();
    // FP spill graph on 4 XMM regs `[0, 1, 2, 3]`:
    // `f_early` + `f_early2` boost `deg(fa), deg(fb_v)` to 6; `fc, fd` have deg 6;
    // `f_spill` has strictly lower deg 5 (`{fa, fb_v, fc, fd, f_tail}`) so `color`
    // colors `fa, fb_v, fc, fd` first and spills `f_spill` with >=1 free XMM scratch
    // at both its def and its use!
    let f_early = fp_spill.add_sub(Origin::NONE, fa, fb_v).unwrap();
    let f_early2 = fp_spill.add_add(Origin::NONE, f_early, fa).unwrap();
    let f_spill = fp_spill.add_add(Origin::NONE, f_early2, fb_v).unwrap();
    let fc = fp_spill.add_mul(Origin::NONE, fa, fb_v).unwrap();
    let fd = fp_spill
        .add_binary(Opcode::Div, false, Origin::NONE, fa, fb_v)
        .unwrap();
    let f_tail = fp_spill.add_add(Origin::NONE, fa, fb_v).unwrap();
    let ft1 = fp_spill.add_add(Origin::NONE, f_spill, f_tail).unwrap();
    let ft_extra = fp_spill.add_add(Origin::NONE, fc, fd).unwrap();
    let ft2 = fp_spill.add_add(Origin::NONE, ft1, fc).unwrap();
    let ft3 = fp_spill.add_add(Origin::NONE, ft2, ft_extra).unwrap();
    let one_d = fp_spill.add_const_double(Origin::NONE, 1.0);
    let ft3_alt = fp_spill.add_add(Origin::NONE, ft3, one_d).unwrap();
    let fout = fp_spill
        .add_select(Origin::NONE, g_even, ft3, ft3_alt)
        .unwrap();
    let fret = fp_spill.add_return(Origin::NONE, Some(fout)).unwrap();
    for v in [
        x0_bits, x1_bits, c3, c5, gs, g1, g2, fa, fb_v, g3a, g3b, g3, g_acc, c1_64, c0_64, g_bit,
        g_even, f_early, f_early2, f_spill, fc, fd, f_tail, ft1, ft_extra, ft2, ft3, one_d,
        ft3_alt, fout, fret,
    ] {
        fp_spill.append_to_block(fb, v).unwrap();
    }

    let lowered_fp_spill = compile_b3_to_x86_64_mixed(
        &mut fp_spill,
        &[0, 1, 2, 3],
        &[0, 1, 2, 3],
        None,
        X86AdapterOptions::default(),
        WorkBudget::DEFAULT,
    )
    .unwrap();
    assert!(lowered_fp_spill.framed);
    assert!(lowered_fp_spill.compiled.metrics.gp_spills > 0);
    assert!(lowered_fp_spill.compiled.metrics.fp_spills > 0);
    assert!(lowered_fp_spill.counters.spill_fills_emitted > 0);
    assert!(lowered_fp_spill.counters.spill_stores_emitted > 0);
    assert!(lowered_fp_spill.counters.fp_spill_fills_emitted > 0);
    assert!(lowered_fp_spill.counters.fp_spill_stores_emitted > 0);

    let fp_p1 = [2.5f64.to_bits() as i64, 4.0f64.to_bits() as i64];
    let fp_p2 = [(-1.25f64).to_bits() as i64, 3.5f64.to_bits() as i64];
    let fp_probes: &[&[i64]] = &[&fp_p1, &fp_p2];
    let fp_rep = verify_x86_64_parity(&fp_spill, &lowered_fp_spill, fp_probes, 1_000).unwrap();
    assert_eq!(fp_rep.normal_returns, 2);
    assert_eq!(fp_rep.decoded_checks, 2);
    // Double return in xmm0: a=2.5, b=4.0 =>
    // f_early=-1.5, f_early2=1.0, f_spill=5.0, fc=10.0, fd=0.625, f_tail=6.5,
    // ft1=11.5, ft_extra=10.625, ft2=21.5, ft3=32.125.
    assert!(matches!(
        run_x86_64_model(&lowered_fp_spill, &fp_p1).unwrap(),
        X86ModelOutcome::Returned {
            value: Some(X86IntValue::F64(bits)),
            ..
        } if bits == 32.125f64.to_bits()
    ));
}

#[test]
fn b3_x86_64_checked_bounded_fixed_offset_heap_loads_stores_and_oob_guards() {
    // Mixed Int32 + Int64 + Double fixed-offset heap read-modify-write within
    // a checked 64-byte heap window `[0, 64)`.
    let mut proc = Procedure::new();
    let entry = proc.append_block();

    let base = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let delta64 = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let delta32 = proc.add_trunc(Origin::NONE, delta64).unwrap();
    let d_inc = proc.add_const_double(Origin::NONE, 1.25);

    let ld32 = proc
        .add_load(
            Origin::bytecode(201),
            base,
            MemoryMeta::load(Type::Int32, 0, HeapRange::new(0, 4)),
        )
        .unwrap();
    let ld64 = proc
        .add_load(
            Origin::bytecode(202),
            base,
            MemoryMeta::load(Type::Int64, 8, HeapRange::new(8, 16)),
        )
        .unwrap();
    let ld_d = proc
        .add_load(
            Origin::bytecode(203),
            base,
            MemoryMeta::load(Type::Double, 16, HeapRange::new(16, 24)),
        )
        .unwrap();

    let new32 = proc.add_add(Origin::NONE, ld32, delta32).unwrap();
    let new64 = proc.add_add(Origin::NONE, ld64, delta64).unwrap();
    let new_d = proc.add_add(Origin::NONE, ld_d, d_inc).unwrap();

    let st32 = proc
        .add_store(
            Origin::bytecode(204),
            new32,
            base,
            MemoryMeta::store(Type::Int32, 0, HeapRange::new(0, 4)),
        )
        .unwrap();
    let st64 = proc
        .add_store(
            Origin::bytecode(205),
            new64,
            base,
            MemoryMeta::store(Type::Int64, 8, HeapRange::new(8, 16)),
        )
        .unwrap();
    let st_d = proc
        .add_store(
            Origin::bytecode(206),
            new_d,
            base,
            MemoryMeta::store(Type::Double, 16, HeapRange::new(16, 24)),
        )
        .unwrap();

    let z32 = proc.add_zext32(Origin::NONE, new32).unwrap();
    let out = proc.add_add(Origin::NONE, new64, z32).unwrap();
    let ret = proc.add_return(Origin::NONE, Some(out)).unwrap();

    for v in [
        base, delta64, delta32, d_inc, ld32, ld64, ld_d, new32, new64, new_d, st32, st64, st_d,
        z32, out, ret,
    ] {
        proc.append_to_block(entry, v).unwrap();
    }

    let opts = X86AdapterOptions {
        heap: Some(X86HeapConfig::new(64)),
        verify_decode: true,
    };
    let lowered = compile_b3_to_x86_64_mixed(
        &mut proc,
        &X64_GP,
        &X64_FP,
        Some(PipelineConfig::o2()),
        opts,
        WorkBudget::DEFAULT,
    )
    .unwrap();

    assert_eq!(lowered.counters.heap_loads_lowered, 3);
    assert_eq!(lowered.counters.heap_stores_lowered, 3);
    assert_eq!(lowered.slow_exit_map.len(), 6);
    assert!(
        lowered
            .slow_exit_map
            .iter()
            .all(|s| s.reason == SlowExit::Host("b3_heap_oob"))
    );
    assert_eq!(lowered.slow_exit_map[0].origin, Origin::bytecode(201));
    assert_eq!(lowered.slow_exit_map[5].origin, Origin::bytecode(206));

    let mut mem = vec![0u8; 64];
    mem[0..4].copy_from_slice(&10i32.to_le_bytes());
    mem[8..16].copy_from_slice(&1000i64.to_le_bytes());
    mem[16..24].copy_from_slice(&3.5f64.to_le_bytes());
    mem[32..36].copy_from_slice(&20i32.to_le_bytes());
    mem[40..48].copy_from_slice(&2000i64.to_le_bytes());
    mem[48..56].copy_from_slice(&7.0f64.to_le_bytes());

    let probes: &[&[i64]] = &[
        &[0, 5],   // in-bounds at base=0
        &[32, -3], // in-bounds at base=32
        &[-8, 1],  // negative base -> OOB slow exit (never touches negative stack!)
        &[48, 1],  // base + 24 = 72 > 64 -> OOB slow exit
    ];
    let report = verify_x86_64_parity_with_memory(&proc, &lowered, probes, &mem, 1_000).unwrap();
    assert_eq!(report.normal_returns, 2);
    assert_eq!(report.slow_exits, 2);
    assert_eq!(report.decoded_checks, 2);

    // Negative test: bound_bytes too small (16 < max_end_offset 24) explicitly declined!
    let small_opts = X86AdapterOptions {
        heap: Some(X86HeapConfig::new(16)),
        verify_decode: true,
    };
    assert!(matches!(
        compile_b3_to_x86_64_mixed(
            &mut proc,
            &X64_GP,
            &X64_FP,
            None,
            small_opts,
            WorkBudget::DEFAULT
        ),
        Err(X86LowerError::UnsupportedHeapAccess(_))
    ));
}

#[test]
fn b3_x86_64_unsigned_and_narrow_divide_remainder_traps_and_chills() {
    // Part A: trapping 64-bit UDiv/UMod plus 32-bit Div/Mod, each with its own
    // bytecode Origin and a separate divisor for the narrow remainder so every
    // slow-exit site is reachable.
    let mut proc = Procedure::new();
    let entry = proc.append_block();

    let a = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let b = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let c = proc.add_argument_reg(Origin::NONE, Reg::gpr(2).unwrap());

    let uq64 = proc
        .add_binary(Opcode::UDiv, false, Origin::bytecode(301), a, b)
        .unwrap();
    let ur64 = proc
        .add_binary(Opcode::UMod, false, Origin::bytecode(302), a, b)
        .unwrap();
    let a32 = proc.add_trunc(Origin::NONE, a).unwrap();
    let b32 = proc.add_trunc(Origin::NONE, b).unwrap();
    let c32 = proc.add_trunc(Origin::NONE, c).unwrap();
    let q32 = proc
        .add_binary(Opcode::Div, false, Origin::bytecode(303), a32, b32)
        .unwrap();
    let r32 = proc
        .add_binary(Opcode::Mod, false, Origin::bytecode(304), a32, c32)
        .unwrap();
    let zq32 = proc.add_zext32(Origin::NONE, q32).unwrap();
    let zr32 = proc.add_zext32(Origin::NONE, r32).unwrap();
    let s1 = proc.add_add(Origin::NONE, uq64, ur64).unwrap();
    let s2 = proc.add_add(Origin::NONE, zq32, zr32).unwrap();
    let out = proc.add_add(Origin::NONE, s1, s2).unwrap();
    let ret = proc.add_return(Origin::NONE, Some(out)).unwrap();

    for v in [
        a, b, c, uq64, ur64, a32, b32, c32, q32, r32, zq32, zr32, s1, s2, out, ret,
    ] {
        proc.append_to_block(entry, v).unwrap();
    }

    let lowered = compile_b3_to_x86_64(
        &mut proc,
        &X64_GP,
        Some(PipelineConfig::o2()),
        WorkBudget::DEFAULT,
    )
    .unwrap();
    assert_eq!(lowered.slow_exit_map.len(), 4);
    assert_eq!(
        lowered
            .slow_exit_map
            .iter()
            .map(|s| s.origin)
            .collect::<Vec<_>>(),
        vec![
            Origin::bytecode(301),
            Origin::bytecode(302),
            Origin::bytecode(303),
            Origin::bytecode(304),
        ]
    );
    assert!(
        lowered
            .slow_exit_map
            .iter()
            .all(|s| s.reason == SlowExit::Host("b3_int_div_trap"))
    );

    let probes: &[&[i64]] = &[
        &[100, 7, 3],                  // all normal: 14 + 2 + 14 + 1 = 31
        &[-1, 1, 3],                   // unsigned max / 1, then -1 / 1 and -1 % 3
        &[10, 0, 1],                   // UDiv by zero -> slow exit 301
        &[10, 1 << 32, 1],             // narrow divisor zero -> slow exit 303
        &[10, -1, 0],                  // narrow remainder divisor zero -> slow exit 304
        &[i64::from(i32::MIN), 1, -1], // i32::MIN % -1 (narrow overflow) -> slow exit 304
    ];
    let report = verify_x86_64_parity(&proc, &lowered, probes, 1_000).unwrap();
    assert_eq!(report.normal_returns, 2);
    assert_eq!(report.slow_exits, 4);
    assert_eq!(report.decoded_checks, 2);

    // Part B: chilled narrow divide/remainder with independent divisors: a
    // zero divisor yields zero, and INT_MIN / -1 keeps INT_MIN while
    // INT_MIN % -1 yields zero instead of trapping.
    let mut chill_proc = Procedure::new();
    let cb = chill_proc.append_block();
    let ca = chill_proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let cd = chill_proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let ce = chill_proc.add_argument_reg(Origin::NONE, Reg::gpr(2).unwrap());
    let ca32 = chill_proc.add_trunc(Origin::NONE, ca).unwrap();
    let cd32 = chill_proc.add_trunc(Origin::NONE, cd).unwrap();
    let ce32 = chill_proc.add_trunc(Origin::NONE, ce).unwrap();
    let cq32 = chill_proc
        .add_binary(Opcode::Div, true, Origin::NONE, ca32, cd32)
        .unwrap();
    let cr32 = chill_proc
        .add_binary(Opcode::Mod, true, Origin::NONE, ca32, ce32)
        .unwrap();
    let czq32 = chill_proc.add_zext32(Origin::NONE, cq32).unwrap();
    let czr32 = chill_proc.add_zext32(Origin::NONE, cr32).unwrap();
    let csum = chill_proc.add_add(Origin::NONE, czq32, czr32).unwrap();
    let cret = chill_proc.add_return(Origin::NONE, Some(csum)).unwrap();
    for v in [
        ca, cd, ce, ca32, cd32, ce32, cq32, cr32, czq32, czr32, csum, cret,
    ] {
        chill_proc.append_to_block(cb, v).unwrap();
    }

    let lowered_chill =
        compile_b3_to_x86_64(&mut chill_proc, &X64_GP, None, WorkBudget::DEFAULT).unwrap();
    assert!(lowered_chill.encoded.slow_exits.is_empty());
    let chill_probes: &[&[i64]] = &[
        &[100, 7, 3],
        &[100, 0, 3],
        &[100, 1, 0],
        &[i64::from(i32::MIN), -1, 3],
        &[i64::from(i32::MIN), 1, -1],
    ];
    let crep = verify_x86_64_parity(&chill_proc, &lowered_chill, chill_probes, 1_000).unwrap();
    assert_eq!(crep.normal_returns, chill_probes.len());
    assert_eq!(crep.decoded_checks, chill_probes.len());
}

fn att_gpr(g: Gpr, width: GprWidth) -> &'static str {
    match (g, width) {
        (Gpr::Rax, GprWidth::W64) => "%rax",
        (Gpr::Rcx, GprWidth::W64) => "%rcx",
        (Gpr::Rdx, GprWidth::W64) => "%rdx",
        (Gpr::Rbx, GprWidth::W64) => "%rbx",
        (Gpr::Rsp, GprWidth::W64) => "%rsp",
        (Gpr::Rbp, GprWidth::W64) => "%rbp",
        (Gpr::Rsi, GprWidth::W64) => "%rsi",
        (Gpr::Rdi, GprWidth::W64) => "%rdi",
        (Gpr::R8, GprWidth::W64) => "%r8",
        (Gpr::R9, GprWidth::W64) => "%r9",
        (Gpr::R10, GprWidth::W64) => "%r10",
        (Gpr::R11, GprWidth::W64) => "%r11",
        (Gpr::R12, GprWidth::W64) => "%r12",
        (Gpr::R13, GprWidth::W64) => "%r13",
        (Gpr::R14, GprWidth::W64) => "%r14",
        (Gpr::R15, GprWidth::W64) => "%r15",
        (Gpr::Rax, GprWidth::W32) => "%eax",
        (Gpr::Rcx, GprWidth::W32) => "%ecx",
        (Gpr::Rdx, GprWidth::W32) => "%edx",
        (Gpr::Rbx, GprWidth::W32) => "%ebx",
        (Gpr::Rsp, GprWidth::W32) => "%esp",
        (Gpr::Rbp, GprWidth::W32) => "%ebp",
        (Gpr::Rsi, GprWidth::W32) => "%esi",
        (Gpr::Rdi, GprWidth::W32) => "%edi",
        (Gpr::R8, GprWidth::W32) => "%r8d",
        (Gpr::R9, GprWidth::W32) => "%r9d",
        (Gpr::R10, GprWidth::W32) => "%r10d",
        (Gpr::R11, GprWidth::W32) => "%r11d",
        (Gpr::R12, GprWidth::W32) => "%r12d",
        (Gpr::R13, GprWidth::W32) => "%r13d",
        (Gpr::R14, GprWidth::W32) => "%r14d",
        (Gpr::R15, GprWidth::W32) => "%r15d",
        _ => unreachable!(),
    }
}

fn att_xmm(x: Xmm) -> String {
    format!("%xmm{}", x.code())
}

fn render_att_program(insts: &[GprInst]) -> Vec<String> {
    let mut lines = Vec::new();
    for &inst in insts {
        match inst {
            GprInst::Label(l) => lines.push(format!(".L{}:", l.0)),
            GprInst::Move { width, dst, src } => {
                let suf = if width == GprWidth::W64 { "q" } else { "l" };
                match src {
                    GprOperand::Reg(s) => lines.push(format!(
                        "mov{suf} {}, {}",
                        att_gpr(s, width),
                        att_gpr(dst, width)
                    )),
                    GprOperand::Imm(imm) => {
                        if width == GprWidth::W64 {
                            lines.push(format!("movabsq ${imm}, {}", att_gpr(dst, width)));
                        } else {
                            lines.push(format!("movl ${imm}, {}", att_gpr(dst, width)));
                        }
                    }
                }
            }
            GprInst::Add { width, dst, src } => {
                let suf = if width == GprWidth::W64 { "q" } else { "l" };
                match src {
                    GprOperand::Reg(s) => lines.push(format!(
                        "add{suf} {}, {}",
                        att_gpr(s, width),
                        att_gpr(dst, width)
                    )),
                    GprOperand::Imm(imm) => {
                        lines.push(format!("add{suf} ${imm}, {}", att_gpr(dst, width)))
                    }
                }
            }
            GprInst::Sub { width, dst, src } => {
                let suf = if width == GprWidth::W64 { "q" } else { "l" };
                match src {
                    GprOperand::Reg(s) => lines.push(format!(
                        "sub{suf} {}, {}",
                        att_gpr(s, width),
                        att_gpr(dst, width)
                    )),
                    GprOperand::Imm(imm) => {
                        lines.push(format!("sub{suf} ${imm}, {}", att_gpr(dst, width)))
                    }
                }
            }
            GprInst::Mul { width, dst, src } => {
                let suf = if width == GprWidth::W64 { "q" } else { "l" };
                match src {
                    GprOperand::Reg(s) => lines.push(format!(
                        "imul{suf} {}, {}",
                        att_gpr(s, width),
                        att_gpr(dst, width)
                    )),
                    GprOperand::Imm(imm) => lines.push(format!(
                        "imul{suf} ${imm}, {}, {}",
                        att_gpr(dst, width),
                        att_gpr(dst, width)
                    )),
                }
            }
            GprInst::And { width, dst, src } => {
                let suf = if width == GprWidth::W64 { "q" } else { "l" };
                match src {
                    GprOperand::Reg(s) => lines.push(format!(
                        "and{suf} {}, {}",
                        att_gpr(s, width),
                        att_gpr(dst, width)
                    )),
                    GprOperand::Imm(imm) => {
                        lines.push(format!("and{suf} ${imm}, {}", att_gpr(dst, width)))
                    }
                }
            }
            GprInst::Or { width, dst, src } => {
                let suf = if width == GprWidth::W64 { "q" } else { "l" };
                match src {
                    GprOperand::Reg(s) => lines.push(format!(
                        "or{suf} {}, {}",
                        att_gpr(s, width),
                        att_gpr(dst, width)
                    )),
                    GprOperand::Imm(imm) => {
                        lines.push(format!("or{suf} ${imm}, {}", att_gpr(dst, width)))
                    }
                }
            }
            GprInst::Xor { width, dst, src } => {
                let suf = if width == GprWidth::W64 { "q" } else { "l" };
                match src {
                    GprOperand::Reg(s) => lines.push(format!(
                        "xor{suf} {}, {}",
                        att_gpr(s, width),
                        att_gpr(dst, width)
                    )),
                    GprOperand::Imm(imm) => {
                        lines.push(format!("xor{suf} ${imm}, {}", att_gpr(dst, width)))
                    }
                }
            }
            GprInst::Shift {
                width,
                kind,
                count,
                dst,
            } => {
                let mn = match kind {
                    ShiftKind::Left => "shl",
                    ShiftKind::RightLogical => "shr",
                    ShiftKind::RightArithmetic => "sar",
                };
                let suf = if width == GprWidth::W64 { "q" } else { "l" };
                match count {
                    ShiftCount::Imm(c) => {
                        lines.push(format!("{mn}{suf} ${c}, {}", att_gpr(dst, width)))
                    }
                    ShiftCount::Cl => lines.push(format!("{mn}{suf} %cl, {}", att_gpr(dst, width))),
                }
            }
            GprInst::Push(r) => lines.push(format!("pushq {}", att_gpr(r, GprWidth::W64))),
            GprInst::Pop(r) => lines.push(format!("popq {}", att_gpr(r, GprWidth::W64))),
            GprInst::FpMove { dst, src } => match src {
                FpOperand::Reg(s) => lines.push(format!("movsd {}, {}", att_xmm(s), att_xmm(dst))),
                FpOperand::Memory { base, disp } => lines.push(format!(
                    "movsd {disp}({}), {}",
                    att_gpr(base, GprWidth::W64),
                    att_xmm(dst)
                )),
            },
            GprInst::FpStore { src, base, disp } => lines.push(format!(
                "movsd {}, {disp}({})",
                att_xmm(src),
                att_gpr(base, GprWidth::W64)
            )),
            GprInst::FpAdd { dst, src } => {
                lines.push(format!("addsd {}, {}", att_xmm(src), att_xmm(dst)))
            }
            GprInst::FpMul { dst, src } => {
                lines.push(format!("mulsd {}, {}", att_xmm(src), att_xmm(dst)))
            }
            GprInst::Cmp { width, left, right } => {
                let suf = if width == GprWidth::W64 { "q" } else { "l" };
                match right {
                    GprOperand::Reg(r) => lines.push(format!(
                        "cmp{suf} {}, {}",
                        att_gpr(r, width),
                        att_gpr(left, width)
                    )),
                    GprOperand::Imm(imm) => {
                        lines.push(format!("cmp{suf} ${imm}, {}", att_gpr(left, width)))
                    }
                }
            }
            GprInst::Branch { condition, target } => {
                let op2 = 0x80u8 + condition as u8;
                lines.push(format!(".byte 0x0f, {op2:#04x}"));
                lines.push(format!(".long .L{} - (. + 4)", target.0));
            }
            GprInst::Jump { target } => {
                lines.push(".byte 0xe9".to_string());
                lines.push(format!(".long .L{} - (. + 4)", target.0));
            }
            GprInst::Ret => lines.push("ret".to_string()),
            other => panic!("unexpected instruction in assembler fixture: {other:?}"),
        }
    }
    lines
}

#[test]
fn b3_x86_64_emitted_bytes_match_gnu_assembler_oracle() {
    // Compile a real mixed integer + double B3 procedure (bitwise, shift,
    // multiply, double add/mul, bitcast, conditional branch) and verify
    // byte-for-byte agreement with GNU `as --64` + `objcopy -O binary`.
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let take_t = proc.append_block();
    let take_f = proc.append_block();

    let a = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let b = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let c2 = proc.add_const32(Origin::NONE, 2);
    let xor_ab = proc
        .add_binary(Opcode::BitXor, false, Origin::NONE, a, b)
        .unwrap();
    let mul_ab = proc.add_mul(Origin::NONE, xor_ab, b).unwrap();
    let sh_ab = proc
        .add_binary(Opcode::Shl, false, Origin::NONE, mul_ab, c2)
        .unwrap();
    let cmp = proc
        .add_binary(Opcode::LessThan, false, Origin::NONE, a, b)
        .unwrap();
    let br = proc.add_branch(Origin::NONE, cmp).unwrap();
    for v in [a, b, c2, xor_ab, mul_ab, sh_ab, cmp, br] {
        proc.append_to_block(entry, v).unwrap();
    }
    proc.set_branch(entry, take_t, take_f).unwrap();

    // True arm: bitcast to Double, add + mul, bitcast back to Int64.
    let da = proc.add_bitwise_cast(Origin::NONE, a).unwrap();
    let db = proc.add_bitwise_cast(Origin::NONE, b).unwrap();
    let dsum = proc.add_add(Origin::NONE, da, db).unwrap();
    let dprod = proc.add_mul(Origin::NONE, dsum, db).unwrap();
    let bits = proc.add_bitwise_cast(Origin::NONE, dprod).unwrap();
    let rt = proc.add_return(Origin::NONE, Some(bits)).unwrap();
    for v in [da, db, dsum, dprod, bits, rt] {
        proc.append_to_block(take_t, v).unwrap();
    }

    let rf = proc.add_return(Origin::NONE, Some(sh_ab)).unwrap();
    proc.append_to_block(take_f, rf).unwrap();

    let lowered = compile_b3_to_x86_64_mixed(
        &mut proc,
        &[0, 1, 2, 6, 7, 8, 9, 10, 11], // caller-saved palette -> no frame needed
        &X64_FP,
        Some(PipelineConfig::o2()),
        X86AdapterOptions::default(),
        WorkBudget::DEFAULT,
    )
    .unwrap();

    // Verify B3 == Air == lowered == decoded parity first.
    let probes: &[&[i64]] = &[
        &[1.0f64.to_bits() as i64, 2.0f64.to_bits() as i64],
        &[10, 3],
    ];
    verify_x86_64_parity(&proc, &lowered, probes, 1_000).unwrap();

    // Assemble lowered GprInsts with GNU `as --64` + `objcopy` in `/tmp` and
    // verify byte-for-byte equality with `lowered.encoded.bytes`!
    let dir = std::env::temp_dir().join(format!(
        "jsc_rs_b3_x86_as_{}_{}",
        std::process::id(),
        lowered.encoded.bytes.len()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("prog.s");
    let obj = dir.join("prog.o");
    let bin = dir.join("prog.bin");
    let mut text = String::from(".text\n");
    for line in render_att_program(&lowered.gpr_insts) {
        text.push_str(&line);
        text.push('\n');
    }
    std::fs::write(&src, &text).unwrap();

    let as_out = std::process::Command::new("as")
        .args(["--64", "-o"])
        .arg(&obj)
        .arg(&src)
        .output()
        .expect("as --64 must be available");
    assert!(
        as_out.status.success(),
        "as failed on:\n{text}\nstderr: {}",
        String::from_utf8_lossy(&as_out.stderr)
    );
    let obj_out = std::process::Command::new("objcopy")
        .args(["-O", "binary", "-j", ".text"])
        .arg(&obj)
        .arg(&bin)
        .output()
        .expect("objcopy must be available");
    assert!(obj_out.status.success());

    let assembled = std::fs::read(&bin).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        lowered.encoded.bytes, assembled,
        "encoded bytes must match GNU assembler byte-for-byte:\n{text}"
    );
}
