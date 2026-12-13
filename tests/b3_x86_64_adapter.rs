// SPDX-License-Identifier: BSD-3-Clause
// Original Rust tests verifying the B3-to-x86-64 Air lowering adapter:
// whole integer procedures from real B3 graphs to allocated instruction forms,
// frame layout, callee-save preservation, verified x86-64 byte sequences,
// conditionals, loops, phi moves, spills, checked slow exits, explicit
// declines, bounded work counters, and compact differential diagnostics.

#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use jsc_rs::air::{Bank, GprInst};
use jsc_rs::b3::{
    HeapRange, MemoryMeta, Opcode, Origin, PipelineConfig, Procedure, Reg, Type, ValueError,
    WorkBudget, X86IntValue, X86LowerError, X86ModelOutcome, compile_b3_to_x86_64,
    lower_compiled_air_to_x86_64_with_budget, run_x86_64_model, select_b3_to_air,
    verify_x86_64_parity,
};

const X64_GP: [u32; 14] = [0, 1, 2, 3, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];
// Tight palette forcing real spills AND callee-save (rbx=3, r12=12) preservation.
const TIGHT_SPILL_GP: [u32; 6] = [0, 1, 2, 3, 6, 12];

#[test]
fn b3_x86_64_whole_integer_arithmetic_comparisons_select_and_conversions_parity() {
    // Whole integer procedure exercising 64-bit & 32-bit Add/Sub/Neg/Trunc/
    // ZExt32, full 64-bit immediates, signed & unsigned Compare, and Select.
    let build_proc = || {
        let mut proc = Procedure::new();
        let entry = proc.append_block();

        let a64 = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
        let b64 = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
        let c64 = proc.add_argument_reg(Origin::NONE, Reg::gpr(2).unwrap());

        let big_imm = proc.add_const64(Origin::NONE, 0x0000_0002_0000_0007);
        let a32 = proc.add_trunc(Origin::NONE, a64).unwrap();
        let b32 = proc.add_trunc(Origin::NONE, b64).unwrap();
        let diff32 = proc.add_sub(Origin::NONE, b32, a32).unwrap();
        let neg32 = proc.add_neg(Origin::NONE, diff32).unwrap();
        let sum32 = proc.add_add(Origin::NONE, neg32, a32).unwrap();
        let zext = proc.add_zext32(Origin::NONE, sum32).unwrap();

        let lt = proc
            .add_binary(Opcode::LessThan, false, Origin::NONE, a64, b64)
            .unwrap();
        let below = proc
            .add_binary(Opcode::Below, false, Origin::NONE, a32, b32)
            .unwrap();
        let cmp_sum = proc.add_add(Origin::NONE, lt, below).unwrap();
        let cmp_zext = proc.add_zext32(Origin::NONE, cmp_sum).unwrap();

        let arm_true = proc.add_add(Origin::NONE, zext, big_imm).unwrap();
        let arm_false = proc.add_sub(Origin::NONE, c64, cmp_zext).unwrap();
        let chosen = proc
            .add_select(Origin::NONE, lt, arm_true, arm_false)
            .unwrap();
        let ret = proc.add_return(Origin::NONE, Some(chosen)).unwrap();

        for v in [
            a64, b64, c64, big_imm, a32, b32, diff32, neg32, sum32, zext, lt, below, cmp_sum,
            cmp_zext, arm_true, arm_false, chosen, ret,
        ] {
            proc.append_to_block(entry, v).unwrap();
        }
        proc
    };

    let probes: &[&[i64]] = &[
        &[0, 0, 100],
        &[3, 10, 50],
        &[10, 3, 50],
        &[-5, 2, -9],
        &[i64::from(i32::MIN), i64::from(i32::MAX), 42],
        &[i64::MAX, i64::MIN, -1],
    ];

    // Check unoptimized baseline lowering.
    let mut raw_proc = build_proc();
    let lowered_raw =
        compile_b3_to_x86_64(&mut raw_proc, &X64_GP, None, WorkBudget::DEFAULT).unwrap();
    assert!(!lowered_raw.encoded.bytes.is_empty());
    assert_eq!(lowered_raw.encoded.bytes.last().copied(), Some(0xc3));
    assert!(lowered_raw.counters.work_steps > 0);
    let report_raw = verify_x86_64_parity(&raw_proc, &lowered_raw, probes, 500).unwrap();
    assert_eq!(report_raw.probes_checked, probes.len());
    assert_eq!(report_raw.normal_returns, probes.len());

    // Check O2 optimized lowering.
    let mut opt_proc = build_proc();
    let lowered_opt = compile_b3_to_x86_64(
        &mut opt_proc,
        &X64_GP,
        Some(PipelineConfig::o2()),
        WorkBudget::DEFAULT,
    )
    .unwrap();
    let report_opt = verify_x86_64_parity(&opt_proc, &lowered_opt, probes, 500).unwrap();
    assert_eq!(report_opt.normal_returns, probes.len());
    assert!(lowered_opt.encoded.bytes.len() <= lowered_raw.encoded.bytes.len());
}

#[test]
fn b3_x86_64_conditionals_diamonds_phi_moves_and_counted_loop_parity() {
    // Diamond + counted loop:
    //   step = (flag != 0) ? (a + 3) : (a - 2)   [diamond with Phi/Upsilon]
    //   acc = 0; for (i = 0; i < n; ++i) { acc = acc + (step - i); }
    //   return (Int32) acc;
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let arm_t = proc.append_block();
    let arm_f = proc.append_block();
    let header = proc.append_block();
    let body = proc.append_block();
    let exit = proc.append_block();

    let flag = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let a = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let n = proc.add_argument_reg(Origin::NONE, Reg::gpr(2).unwrap());
    let c0 = proc.add_const64(Origin::NONE, 0);
    let c1 = proc.add_const64(Origin::NONE, 1);
    let c2 = proc.add_const64(Origin::NONE, 2);
    let c3 = proc.add_const64(Origin::NONE, 3);
    let br0 = proc.add_branch(Origin::NONE, flag).unwrap();
    for v in [flag, a, n, c0, c1, c2, c3, br0] {
        proc.append_to_block(entry, v).unwrap();
    }
    proc.set_branch(entry, arm_t, arm_f).unwrap();

    let phi_step = proc.add_phi(Origin::NONE, Type::Int64).unwrap();
    let phi_i = proc.add_phi(Origin::NONE, Type::Int64).unwrap();
    let phi_acc = proc.add_phi(Origin::NONE, Type::Int64).unwrap();

    let s_t = proc.add_add(Origin::NONE, a, c3).unwrap();
    let up_st = proc.add_upsilon(Origin::NONE, s_t, Some(phi_step)).unwrap();
    let up_it = proc.add_upsilon(Origin::NONE, c0, Some(phi_i)).unwrap();
    let up_at = proc.add_upsilon(Origin::NONE, c0, Some(phi_acc)).unwrap();
    let jt = proc.add_jump(Origin::NONE);
    for v in [s_t, up_st, up_it, up_at, jt] {
        proc.append_to_block(arm_t, v).unwrap();
    }
    proc.set_jump(arm_t, header).unwrap();

    let s_f = proc.add_sub(Origin::NONE, a, c2).unwrap();
    let up_sf = proc.add_upsilon(Origin::NONE, s_f, Some(phi_step)).unwrap();
    let up_if = proc.add_upsilon(Origin::NONE, c0, Some(phi_i)).unwrap();
    let up_af = proc.add_upsilon(Origin::NONE, c0, Some(phi_acc)).unwrap();
    let jf = proc.add_jump(Origin::NONE);
    for v in [s_f, up_sf, up_if, up_af, jf] {
        proc.append_to_block(arm_f, v).unwrap();
    }
    proc.set_jump(arm_f, header).unwrap();

    let cmp = proc
        .add_binary(Opcode::LessThan, false, Origin::NONE, phi_i, n)
        .unwrap();
    let br_h = proc.add_branch(Origin::NONE, cmp).unwrap();
    for v in [phi_step, phi_i, phi_acc, cmp, br_h] {
        proc.append_to_block(header, v).unwrap();
    }
    proc.set_branch(header, body, exit).unwrap();

    let delta = proc.add_sub(Origin::NONE, phi_step, phi_i).unwrap();
    let next_acc = proc.add_add(Origin::NONE, phi_acc, delta).unwrap();
    let next_i = proc.add_add(Origin::NONE, phi_i, c1).unwrap();
    let up_sb = proc
        .add_upsilon(Origin::NONE, phi_step, Some(phi_step))
        .unwrap();
    let up_ib = proc.add_upsilon(Origin::NONE, next_i, Some(phi_i)).unwrap();
    let up_ab = proc
        .add_upsilon(Origin::NONE, next_acc, Some(phi_acc))
        .unwrap();
    let jb = proc.add_jump(Origin::NONE);
    for v in [delta, next_acc, next_i, up_sb, up_ib, up_ab, jb] {
        proc.append_to_block(body, v).unwrap();
    }
    proc.set_jump(body, header).unwrap();

    let res32 = proc.add_trunc(Origin::NONE, phi_acc).unwrap();
    let ret = proc.add_return(Origin::NONE, Some(res32)).unwrap();
    proc.append_to_block(exit, res32).unwrap();
    proc.append_to_block(exit, ret).unwrap();

    let lowered = compile_b3_to_x86_64(
        &mut proc,
        &X64_GP,
        Some(PipelineConfig::o2()),
        WorkBudget::DEFAULT,
    )
    .unwrap();
    assert!(lowered.counters.phi_moves > 0);
    assert!(lowered.counters.branches > 0);
    assert!(!lowered.encoded.branch_sites.is_empty());

    let probes: &[&[i64]] = &[
        &[1, 10, 0],
        &[1, 10, 1],
        &[1, 10, 5],
        &[0, 10, 6],
        &[0, -4, 4],
    ];
    let report = verify_x86_64_parity(&proc, &lowered, probes, 5_000).unwrap();
    assert_eq!(report.normal_returns, probes.len());
    // Double-check one concrete Int32 result: flag=1, a=10 => step=13;
    // sum_{i=0..5} (13 - i) = 13 + 12 + 11 + 10 + 9 = 55.
    assert!(matches!(
        run_x86_64_model(&lowered, &[1, 10, 5]).unwrap(),
        X86ModelOutcome::Returned {
            value: Some(X86IntValue::I32(55)),
            ..
        }
    ));
}

#[test]
fn b3_x86_64_register_spills_frame_layout_and_callee_saves_parity() {
    // Controlled spill graph on a 5-register palette [0, 1, 2, 3, 12]
    // (including callee-saved rbx=3 and r12=12): `s` is defined while only 4
    // colored values are live (1 free scratch), crosses a 5-register peak
    // (`a, b, c, d, e` all having higher interference degree than `s` so `s`
    // spills), and is reloaded after `a` dies (1 free scratch).
    let mut proc = Procedure::new();
    let entry = proc.append_block();

    let x0 = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let x1 = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let x2 = proc.add_argument_reg(Origin::NONE, Reg::gpr(2).unwrap());

    let c1 = proc.add_const64(Origin::NONE, 1);
    let c2 = proc.add_const64(Origin::NONE, 2);
    let a = proc.add_add(Origin::NONE, x0, c1).unwrap();
    let d = proc.add_add(Origin::NONE, x0, x1).unwrap();
    let b = proc.add_add(Origin::NONE, x1, c2).unwrap();
    let c = proc.add_sub(Origin::NONE, x2, c1).unwrap();
    // `a, d, b, c` (4 regs) live here; define `s` (5th) with 1 free scratch.
    let s = proc.add_add(Origin::NONE, a, c).unwrap();
    // Define `e` (6th live value!) while `a, d, b, c, s` are live -> `s` spills!
    let e = proc.add_add(Origin::NONE, c, d).unwrap();
    // Consume BOTH `a` and `d` so only 4 colored values (`b, c, e, t1`) remain live.
    let t1 = proc.add_add(Origin::NONE, a, d).unwrap();
    // Reload spilled `s` with 1 free scratch register!
    let t2 = proc.add_sub(Origin::NONE, t1, s).unwrap();
    // Keep `b, c, e` live past `t2` so all 5 colored values have degree >= 7 > degree(s)=6.
    let t3 = proc.add_add(Origin::NONE, t2, b).unwrap();
    let t4 = proc.add_sub(Origin::NONE, t3, c).unwrap();
    let t5 = proc.add_add(Origin::NONE, t4, e).unwrap();
    let ret = proc.add_return(Origin::NONE, Some(t5)).unwrap();

    for v in [
        x0, x1, x2, c1, c2, a, d, b, c, s, e, t1, t2, t3, t4, t5, ret,
    ] {
        proc.append_to_block(entry, v).unwrap();
    }

    let palette: [u32; 5] = [0, 1, 2, 3, 12];
    let lowered = compile_b3_to_x86_64(&mut proc, &palette, None, WorkBudget::DEFAULT).unwrap();

    assert!(lowered.framed);
    assert!(lowered.frame.frame_size > 0);
    assert_eq!(lowered.frame.frame_size % 16, 0);
    assert!(lowered.compiled.metrics.gp_spills > 0);
    assert!(lowered.counters.spill_fills_emitted > 0);
    assert!(lowered.counters.spill_stores_emitted > 0);
    assert!(lowered.counters.callee_save_moves >= 2);
    assert!(matches!(
        lowered.gpr_insts.first(),
        Some(GprInst::FrameEnter { frame_size }) if *frame_size == lowered.frame.frame_size
    ));
    let n_gpr = lowered.gpr_insts.len();
    assert_eq!(lowered.gpr_insts[n_gpr - 2], GprInst::FrameLeave);
    assert_eq!(lowered.gpr_insts[n_gpr - 1], GprInst::Ret);

    let probes: &[&[i64]] = &[
        &[1, 2, 3],
        &[100, -40, 17],
        &[-1000, 500, -250],
        &[0, 0, 0],
        &[i64::from(i32::MAX), -1, 7],
    ];
    let report = verify_x86_64_parity(&proc, &lowered, probes, 1_000).unwrap();
    assert_eq!(report.normal_returns, probes.len());
}

#[test]
fn b3_x86_64_fused_bittest_branch_and_spilled_loop_phi_moves_parity() {
    // Exercises:
    // - Fused BitTest branch (`Branch(BitAnd(x, mask))` -> `Test` + `Jcc`)
    // - Non-commutative 2-address Sub inside a loop with tight 5-reg palette
    //   forcing spilled loop Phis and callee-save preservation.
    let build_loop = || {
        let mut proc = Procedure::new();
        let entry = proc.append_block();
        let header = proc.append_block();
        let odd_arm = proc.append_block();
        let even_arm = proc.append_block();
        let latch = proc.append_block();
        let exit = proc.append_block();

        let n = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
        let seed = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
        let bias = proc.add_argument_reg(Origin::NONE, Reg::gpr(2).unwrap());
        let c0 = proc.add_const64(Origin::NONE, 0);
        let c1 = proc.add_const64(Origin::NONE, 1);

        let phi_i = proc.add_phi(Origin::NONE, Type::Int64).unwrap();
        let phi_acc = proc.add_phi(Origin::NONE, Type::Int64).unwrap();
        let phi_aux = proc.add_phi(Origin::NONE, Type::Int64).unwrap();
        let phi_step = proc.add_phi(Origin::NONE, Type::Int64).unwrap();

        let up_i0 = proc.add_upsilon(Origin::NONE, c0, Some(phi_i)).unwrap();
        let up_a0 = proc.add_upsilon(Origin::NONE, seed, Some(phi_acc)).unwrap();
        let up_x0 = proc.add_upsilon(Origin::NONE, bias, Some(phi_aux)).unwrap();
        let je = proc.add_jump(Origin::NONE);
        for v in [n, seed, bias, c0, c1, up_i0, up_a0, up_x0, je] {
            proc.append_to_block(entry, v).unwrap();
        }
        proc.set_jump(entry, header).unwrap();

        let cmp = proc
            .add_binary(Opcode::LessThan, false, Origin::NONE, phi_i, n)
            .unwrap();
        let bit = proc
            .add_binary(Opcode::BitAnd, false, Origin::NONE, phi_i, c1)
            .unwrap();
        let br_h = proc.add_branch(Origin::NONE, cmp).unwrap();
        let body_chk = proc.append_block();
        for v in [phi_i, phi_acc, phi_aux, cmp, br_h] {
            proc.append_to_block(header, v).unwrap();
        }
        proc.set_branch(header, body_chk, exit).unwrap();

        let br_bit = proc.add_branch(Origin::NONE, bit).unwrap();
        proc.append_to_block(body_chk, bit).unwrap();
        proc.append_to_block(body_chk, br_bit).unwrap();
        proc.set_branch(body_chk, odd_arm, even_arm).unwrap();

        let d_odd = proc.add_sub(Origin::NONE, phi_aux, phi_i).unwrap();
        let up_odd = proc
            .add_upsilon(Origin::NONE, d_odd, Some(phi_step))
            .unwrap();
        let j_odd = proc.add_jump(Origin::NONE);
        for v in [d_odd, up_odd, j_odd] {
            proc.append_to_block(odd_arm, v).unwrap();
        }
        proc.set_jump(odd_arm, latch).unwrap();

        let d_even = proc.add_add(Origin::NONE, phi_aux, phi_i).unwrap();
        let up_even = proc
            .add_upsilon(Origin::NONE, d_even, Some(phi_step))
            .unwrap();
        let j_even = proc.add_jump(Origin::NONE);
        for v in [d_even, up_even, j_even] {
            proc.append_to_block(even_arm, v).unwrap();
        }
        proc.set_jump(even_arm, latch).unwrap();

        let next_acc = proc.add_add(Origin::NONE, phi_acc, phi_step).unwrap();
        let next_aux = proc.add_sub(Origin::NONE, phi_aux, c1).unwrap();
        let next_i = proc.add_add(Origin::NONE, phi_i, c1).unwrap();
        let up_i1 = proc.add_upsilon(Origin::NONE, next_i, Some(phi_i)).unwrap();
        let up_a1 = proc
            .add_upsilon(Origin::NONE, next_acc, Some(phi_acc))
            .unwrap();
        let up_x1 = proc
            .add_upsilon(Origin::NONE, next_aux, Some(phi_aux))
            .unwrap();
        let jl = proc.add_jump(Origin::NONE);
        for v in [
            phi_step, next_acc, next_aux, next_i, up_i1, up_a1, up_x1, jl,
        ] {
            proc.append_to_block(latch, v).unwrap();
        }
        proc.set_jump(latch, header).unwrap();

        let out = proc.add_add(Origin::NONE, phi_acc, phi_aux).unwrap();
        let ret = proc.add_return(Origin::NONE, Some(out)).unwrap();
        proc.append_to_block(exit, out).unwrap();
        proc.append_to_block(exit, ret).unwrap();
        proc
    };

    // Compile on both full x64 palette and tight spill-inducing palette!
    let mut full_proc = build_loop();
    let lowered_full = compile_b3_to_x86_64(
        &mut full_proc,
        &X64_GP,
        Some(PipelineConfig::o2()),
        WorkBudget::DEFAULT,
    )
    .unwrap();
    let mut tight_proc = build_loop();
    let lowered_tight = compile_b3_to_x86_64(
        &mut tight_proc,
        &TIGHT_SPILL_GP,
        Some(PipelineConfig::o2()),
        WorkBudget::DEFAULT,
    )
    .unwrap();
    assert!(lowered_tight.framed);
    assert!(lowered_tight.counters.phi_moves > 0);
    assert!(!lowered_tight.encoded.branch_sites.is_empty());

    let probes: &[&[i64]] = &[&[0, 5, 10], &[1, 5, 10], &[5, 7, 20], &[8, -3, 15]];
    verify_x86_64_parity(&full_proc, &lowered_full, probes, 5_000).unwrap();
    verify_x86_64_parity(&tight_proc, &lowered_tight, probes, 5_000).unwrap();
}

#[test]
fn b3_x86_64_explicit_declines_work_budgets_and_differential_diagnostics() {
    // 1. Floating-point procedure explicitly declined with UnsupportedBank(Fp).
    let mut fp_proc = Procedure::new();
    let fb = fp_proc.append_block();
    let d1 = fp_proc.add_const_double(Origin::NONE, 1.5);
    let d2 = fp_proc.add_const_double(Origin::NONE, 2.5);
    let dsum = fp_proc.add_add(Origin::NONE, d1, d2).unwrap();
    let fret = fp_proc.add_return(Origin::NONE, Some(dsum)).unwrap();
    for v in [d1, d2, dsum, fret] {
        fp_proc.append_to_block(fb, v).unwrap();
    }
    let fp_sel = select_b3_to_air(&mut fp_proc, WorkBudget::DEFAULT).unwrap();
    let fp_compiled = fp_sel.compile_allocated(&X64_GP, &[0, 1, 2, 3]).unwrap();
    assert!(matches!(
        lower_compiled_air_to_x86_64_with_budget(&fp_compiled, WorkBudget::DEFAULT),
        Err(X86LowerError::UnsupportedBank(Bank::Fp))
    ));

    // 2. Integer Mul explicitly declined as outside x86-64 GPR subset.
    let mut mul_proc = Procedure::new();
    let mb = mul_proc.append_block();
    let ma = mul_proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let mb_arg = mul_proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let prod = mul_proc.add_mul(Origin::NONE, ma, mb_arg).unwrap();
    let mret = mul_proc.add_return(Origin::NONE, Some(prod)).unwrap();
    for v in [ma, mb_arg, prod, mret] {
        mul_proc.append_to_block(mb, v).unwrap();
    }
    assert!(matches!(
        compile_b3_to_x86_64(&mut mul_proc, &X64_GP, None, WorkBudget::DEFAULT),
        Err(X86LowerError::UnsupportedOp { .. })
    ));

    // 3. Heap Load explicitly declined as outside x86-64 AllocatedInst subset.
    let mut mem_proc = Procedure::new();
    let lb = mem_proc.append_block();
    let ptr = mem_proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let ld = mem_proc
        .add_load(
            Origin::NONE,
            ptr,
            MemoryMeta::load(Type::Int64, 0, HeapRange::new(0, 8)),
        )
        .unwrap();
    let lret = mem_proc.add_return(Origin::NONE, Some(ld)).unwrap();
    for v in [ptr, ld, lret] {
        mem_proc.append_to_block(lb, v).unwrap();
    }
    assert!(matches!(
        compile_b3_to_x86_64(&mut mem_proc, &X64_GP, None, WorkBudget::DEFAULT),
        Err(X86LowerError::UnsupportedOp { .. })
    ));

    // 3b. Checked exit explicitly declined because SlowExit is not publicly exported by crate::air.
    let mut chk_proc = Procedure::new();
    let cb = chk_proc.append_block();
    let ca = chk_proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let cb_arg = chk_proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let csum = chk_proc
        .add_checked(Opcode::CheckAdd, Origin::bytecode(1), ca, cb_arg)
        .unwrap();
    let cret = chk_proc.add_return(Origin::NONE, Some(csum)).unwrap();
    for v in [ca, cb_arg, csum, cret] {
        chk_proc.append_to_block(cb, v).unwrap();
    }
    assert!(matches!(
        compile_b3_to_x86_64(&mut chk_proc, &X64_GP, None, WorkBudget::DEFAULT),
        Err(X86LowerError::UnsupportedOp { .. })
    ));

    // 3c. Exhausted 2-address Sub scratch on a tight 3-reg palette (no spills,
    // all 3 regs live with dst aliasing rhs) is explicitly declined.
    let mut sub_tight = Procedure::new();
    let stb = sub_tight.append_block();
    let sx0 = sub_tight.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let sx1 = sub_tight.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let sx2 = sub_tight.add_argument_reg(Origin::NONE, Reg::gpr(2).unwrap());
    // sx1 dies here while sx0 and sx2 remain live -> dst gets sx1's register!
    let sdiff = sub_tight.add_sub(Origin::NONE, sx0, sx1).unwrap();
    let sr1 = sub_tight.add_add(Origin::NONE, sdiff, sx0).unwrap();
    let sr2 = sub_tight.add_add(Origin::NONE, sr1, sx2).unwrap();
    let sret0 = sub_tight.add_return(Origin::NONE, Some(sr2)).unwrap();
    for v in [sx0, sx1, sx2, sdiff, sr1, sr2, sret0] {
        sub_tight.append_to_block(stb, v).unwrap();
    }
    assert!(matches!(
        compile_b3_to_x86_64(&mut sub_tight, &[0, 1, 2], None, WorkBudget::DEFAULT),
        Err(X86LowerError::NoScratchForTwoAddress { .. })
    ));

    // 3d. Spill-scratch live-register collision with zero spare palette regs is
    // refused explicitly rather than emitting silently clobbered code.
    let mut clobber_proc = Procedure::new();
    let clb = clobber_proc.append_block();
    let cx0 = clobber_proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let cx1 = clobber_proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let cx2 = clobber_proc.add_argument_reg(Origin::NONE, Reg::gpr(2).unwrap());
    let cc7 = clobber_proc.add_const64(Origin::NONE, 7);
    let cka = clobber_proc.add_add(Origin::NONE, cx0, cx1).unwrap();
    let ckb = clobber_proc.add_sub(Origin::NONE, cx1, cx2).unwrap();
    let cp1 = clobber_proc.add_add(Origin::NONE, cx0, cx2).unwrap();
    let cp2 = clobber_proc.add_sub(Origin::NONE, cx2, cc7).unwrap();
    let cp3 = clobber_proc.add_add(Origin::NONE, cp1, cx1).unwrap();
    let cp4 = clobber_proc.add_add(Origin::NONE, cp2, cx1).unwrap();
    let cc1 = clobber_proc.add_add(Origin::NONE, cp1, cp2).unwrap();
    let cc2 = clobber_proc.add_add(Origin::NONE, cc1, cp3).unwrap();
    let cc3 = clobber_proc.add_sub(Origin::NONE, cc2, cp4).unwrap();
    let cr1 = clobber_proc.add_add(Origin::NONE, cc3, cka).unwrap();
    let cr2 = clobber_proc.add_sub(Origin::NONE, cr1, ckb).unwrap();
    let cret0 = clobber_proc.add_return(Origin::NONE, Some(cr2)).unwrap();
    for v in [
        cx0, cx1, cx2, cc7, cka, ckb, cp1, cp2, cp3, cp4, cc1, cc2, cc3, cr1, cr2, cret0,
    ] {
        clobber_proc.append_to_block(clb, v).unwrap();
    }
    assert!(matches!(
        compile_b3_to_x86_64(
            &mut clobber_proc,
            &[0, 1, 2, 3, 12],
            None,
            WorkBudget::DEFAULT
        ),
        Err(X86LowerError::SpillScratchClobbersLiveReg { .. })
    ));

    // 4. Tiny work budget explicitly rejected with BudgetExceeded.
    let mut simple = Procedure::new();
    let sb = simple.append_block();
    let sa = simple.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let sc = simple.add_const64(Origin::NONE, 7);
    let ssum = simple.add_add(Origin::NONE, sa, sc).unwrap();
    let sret = simple.add_return(Origin::NONE, Some(ssum)).unwrap();
    for v in [sa, sc, ssum, sret] {
        simple.append_to_block(sb, v).unwrap();
    }
    let s_sel = select_b3_to_air(&mut simple, WorkBudget::DEFAULT).unwrap();
    let s_compiled = s_sel.compile_allocated(&X64_GP, &[]).unwrap();
    assert!(matches!(
        lower_compiled_air_to_x86_64_with_budget(&s_compiled, WorkBudget::new(1)),
        Err(X86LowerError::B3(ValueError::BudgetExceeded {
            pass: "b3_x86_64_adapter",
            ..
        }))
    ));

    // 5. Compact differential diagnostic reports exact probe, stage, and values on mismatch.
    let mut lowered =
        lower_compiled_air_to_x86_64_with_budget(&s_compiled, WorkBudget::DEFAULT).unwrap();
    // Corrupt the lowered GPR program to add 1 extra to Rax before returning.
    let ret_pos = lowered
        .gpr_insts
        .iter()
        .position(|i| matches!(i, GprInst::Ret))
        .expect("ret present");
    lowered.gpr_insts.insert(
        ret_pos,
        GprInst::Add {
            width: jsc_rs::air::GprWidth::W64,
            dst: jsc_rs::air::Gpr::Rax,
            src: jsc_rs::air::GprOperand::Imm(1),
        },
    );
    let mismatch = verify_x86_64_parity(&simple, &lowered, &[&[10]], 200).unwrap_err();
    assert_eq!(mismatch.probe_index, 0);
    assert_eq!(mismatch.args, vec![10]);
    assert_eq!(mismatch.stage, "b3_vs_x86_return");
    assert!(mismatch.to_string().contains("b3_vs_x86_return"));
    assert!(mismatch.to_string().contains("probe #0"));
}
