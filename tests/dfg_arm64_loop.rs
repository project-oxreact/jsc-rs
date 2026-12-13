// SPDX-License-Identifier: BSD-3-Clause
//! Loop compilation, phi edge shuffles, backedge reentries and exit recovery.

use jsc_rs::compiler::{Script, compile};
use jsc_rs::dfg::arm64_numeric::adapter::ExitValue;
use jsc_rs::dfg::arm64_numeric::encode::{decode, decode_word};
use jsc_rs::dfg::arm64_numeric::exit::{BytecodeState, Op};
use jsc_rs::dfg::arm64_numeric::loop_plan::{
    LoopPlan, block_labels, counted_loop_matches, counted_loop_program, counted_loop_reference,
};
use jsc_rs::dfg::arm64_numeric::{BailoutKind, RunOutcome};

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

fn set_const32(program: &mut jsc_rs::dfg::arm64_numeric::exit::Program, dst: u32, value: u32) {
    for block in &mut program.blocks {
        for op in &mut block.instructions {
            if let Op::Const32 { dst: d, value: v } = op
                && *d == dst
            {
                *v = value;
            }
        }
    }
}

fn set_const64(program: &mut jsc_rs::dfg::arm64_numeric::exit::Program, dst: u32, value: u64) {
    for block in &mut program.blocks {
        for op in &mut block.instructions {
            if let Op::Const64 { dst: d, value: v } = op
                && *d == dst
            {
                *v = value;
            }
        }
    }
}

#[test]
fn counted_loop_reenters_and_matches_reference() {
    let plan = LoopPlan::compile(counted_loop_program(10)).unwrap();
    let run = plan.run().unwrap();
    assert_eq!(run.outcome, RunOutcome::Completed);
    assert!(counted_loop_matches(&run, counted_loop_reference(10)));
    assert_eq!(run.values.get(&6), Some(&ExitValue::Int32(10)));
    assert_eq!(run.values.get(&7), Some(&ExitValue::Int32(45)));
    assert_eq!(run.values.get(&8), Some(&ExitValue::Double(5.0)));
    assert_eq!(
        run.values.get(&13),
        Some(&ExitValue::Int52(10 * (1_i64 << 32)))
    );
    let labels = block_labels(&plan.code);
    assert!(labels.contains(&1));
    assert!(labels.contains(&2));
}

#[test]
fn loop_plan_encodes_and_decodes_every_word() {
    let plan = LoopPlan::compile(counted_loop_program(5)).unwrap();
    let encoded = plan.encode().unwrap();
    assert!(encoded.words.len() > 20);
    assert!(encoded.bailout_offsets.contains_key(&BailoutKind::Overflow));
    assert!(
        encoded
            .bailout_offsets
            .contains_key(&BailoutKind::Int52Overflow)
    );
    let decoded = decode(&encoded.words).unwrap();
    assert_eq!(decoded.len(), encoded.words.len());
    for word in &encoded.words {
        assert_eq!(decode_word(*word).unwrap().word(), *word);
    }
    assert!(
        plan.apple_assembly()
            .iter()
            .any(|line| line.starts_with("add w"))
    );
}

#[test]
fn loop_overflow_exit_rebuilds_bytecode_state() {
    let mut program = counted_loop_program(2);
    set_const32(&mut program, 0, 1);
    set_const32(&mut program, 1, i32::MAX as u32);
    let plan = LoopPlan::compile(program).unwrap();
    let run = plan.run().unwrap();
    assert_eq!(run.outcome, RunOutcome::Bailed(BailoutKind::Overflow));
    let exit = run.exit.expect("overflow exit");
    assert_eq!(exit.kind, BailoutKind::Overflow);
    let state = run.state.expect("rebuilt state");
    assert_eq!(state.values.get(&6), Some(&ExitValue::Int32(1)));
    assert_eq!(state.values.get(&7), Some(&ExitValue::Int32(i32::MAX)));
    assert_eq!(state.values.get(&8), Some(&ExitValue::Double(0.0)));
    assert_eq!(state.values.get(&13), Some(&ExitValue::Int52(0)));
}

#[test]
fn rebuilt_exit_state_matches_reference_state() {
    let mut program = counted_loop_program(2);
    set_const32(&mut program, 0, 1);
    set_const32(&mut program, 1, i32::MAX as u32);
    let plan = LoopPlan::compile(program).unwrap();
    let run = plan.run().unwrap();
    let state = run.state.expect("rebuilt state");
    let mut values = state.values.clone();
    values.insert(6, ExitValue::Int32(1));
    values.insert(7, ExitValue::Int32(i32::MAX));
    values.insert(8, ExitValue::Double(0.0));
    values.insert(13, ExitValue::Int52(0));
    let reference = BytecodeState {
        block: state.block,
        bytecode_offset: state.bytecode_offset,
        values,
    };
    assert!(state.same_bits(&reference));
    assert_eq!(state.values.get(&6), Some(&ExitValue::Int32(1)));
    assert_eq!(state.values.get(&7), Some(&ExitValue::Int32(i32::MAX)));
}

#[test]
fn loop_int52_overflow_exit_rebuilds_bytecode_state() {
    let mut program = counted_loop_program(1);
    set_const64(&mut program, 12, i64::MAX as u64);
    let plan = LoopPlan::compile(program).unwrap();
    let run = plan.run().unwrap();
    assert_eq!(run.outcome, RunOutcome::Bailed(BailoutKind::Int52Overflow));
    let state = run.state.expect("rebuilt state");
    assert_eq!(state.values.get(&13), Some(&ExitValue::Int52(i64::MAX)));
    assert_eq!(state.values.get(&6), Some(&ExitValue::Int32(0)));
    assert_eq!(state.values.get(&7), Some(&ExitValue::Int32(0)));
}

#[test]
fn interpreter_results_match_loop_plan_results() {
    let int_script = script("function f(n){ var s=0; for(var i=0;i<n;i++) s+=i; return s } f(10)");
    let int_result = int_script.execute_value(10_000).unwrap();
    assert_eq!(
        int_result.as_scalar().unwrap().as_i32(),
        Some(45),
        "interpreter int loop"
    );
    let plan = LoopPlan::compile(counted_loop_program(10)).unwrap();
    let run = plan.run().unwrap();
    assert_eq!(run.values.get(&7), Some(&ExitValue::Int32(45)));

    let double_script =
        script("function f(n){ let s=0; for(let i=0;i<n;i++) s+=0.5; return s } f(10)");
    let double_result = double_script.execute_value(10_000).unwrap();
    assert_eq!(
        double_result.as_scalar().unwrap().as_number(),
        Some(5.0),
        "interpreter double loop"
    );
    assert_eq!(run.values.get(&8), Some(&ExitValue::Double(5.0)));
}

#[test]
fn real_bytecode_loop_cfg_matches_fixture_shape() {
    use jsc_rs::dfg::arm64_numeric::exit::Terminator;
    let program = script("function f(n){ var s=0; for(var i=0;i<n;i++) s+=i; return s } f(10)");
    let block = program.function_block(0).unwrap();
    let cfg = jsc_rs::dfg::build_cfg(&block).unwrap();
    let dom = jsc_rs::dfg::Dominators::new(&cfg).unwrap();
    let loops = jsc_rs::dfg::NaturalLoops::new(&cfg, &dom);
    assert!(loops.loops().iter().any(|natural| natural.size() >= 2));
    assert!(
        cfg.blocks
            .iter()
            .any(|block| block.successors.iter().any(|target| *target <= block.index))
    );

    let plan = LoopPlan::compile(counted_loop_program(10)).unwrap();
    assert_eq!(plan.program.blocks[2].terminator, Terminator::Jump(1));
    assert!(plan.program.blocks[1].successors().contains(&2));
    assert!(plan.program.blocks[1].successors().contains(&3));
}

#[test]
fn malformed_loop_graphs_are_rejected() {
    let mut program = counted_loop_program(3);
    program.blocks[1].phis[0].inputs.pop();
    assert!(LoopPlan::compile(program).is_err());

    let mut program = counted_loop_program(3);
    program.blocks[2].exits[0].after = 99;
    assert!(LoopPlan::compile(program).is_err());
}

#[test]
#[ignore = "timing only; run with --ignored --nocapture"]
fn loop_plan_timing() {
    use std::hint::black_box;
    use std::time::Instant;

    let plan = LoopPlan::compile(counted_loop_program(32)).unwrap();
    const ROUNDS: usize = 1_000;
    let start = Instant::now();
    for _ in 0..ROUNDS {
        black_box(plan.run().unwrap());
    }
    eprintln!(
        "arm64 loop plan run ns/op: {:.1}",
        start.elapsed().as_nanos() as f64 / ROUNDS as f64
    );
    let start = Instant::now();
    for _ in 0..ROUNDS {
        black_box(plan.encode().unwrap());
    }
    eprintln!(
        "arm64 loop plan encode ns/op: {:.1}",
        start.elapsed().as_nanos() as f64 / ROUNDS as f64
    );
}
