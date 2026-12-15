// SPDX-License-Identifier: BSD-3-Clause
//! End-to-end lowering of a real bytecode loop through the DFG CFG/SSA plan.

use std::collections::BTreeMap;

use jsc_rs::compiler::{Script, compile};
use jsc_rs::dfg::arm64_numeric::adapter::ExitValue;
use jsc_rs::dfg::arm64_numeric::bytecode_loop::{live_in_header, loop_header, lower_bytecode_loop};
use jsc_rs::dfg::arm64_numeric::encode::{decode, decode_word};
use jsc_rs::dfg::arm64_numeric::loop_plan::LoopPlan;
use jsc_rs::dfg::arm64_numeric::{BailoutKind, RunOutcome};

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

#[test]
fn real_bytecode_loop_lowers_control_phis_and_live_in() {
    let program = script("function f(n){ var s=0; for(var i=0;i<n;i++) s+=i; return s } f(10)");
    let block = program.function_block(0).unwrap();
    let lowered = lower_bytecode_loop(&block).unwrap();

    // Real CFG: preheader, header, body, return, plus one unreachable return.
    assert_eq!(lowered.cfg.blocks.len(), 5);
    assert_eq!(lowered.program.blocks.len(), 4);
    assert!(lowered.block_map[4].is_none());
    assert_eq!(loop_header(&lowered), Some(1));
    let (header, live_in) = live_in_header(&lowered).unwrap();
    assert_eq!(header, 1);
    assert_eq!(live_in, [1u32, 2, 3].into_iter().collect());

    // The header owns phis for i (local 2) and s (local 3).
    assert!(lowered.phi_values.contains_key(&(1, 2)));
    assert!(lowered.phi_values.contains_key(&(1, 3)));
    let phi_i = lowered.phi_values[&(1, 2)];
    let phi_s = lowered.phi_values[&(1, 3)];

    // SSA live-in at the header is the argument n, not the phi-defined i/s.
    let liveness = lowered.program.liveness().unwrap();
    let n = lowered.argument_values[&0];
    assert!(liveness.live_in[1].contains(&n));
    assert!(!liveness.live_in[1].contains(&phi_i));
    assert!(!liveness.live_in[1].contains(&phi_s));

    let plan = LoopPlan::compile(lowered.program).unwrap();
    let mut inputs = BTreeMap::new();
    inputs.insert(n, ExitValue::Int32(10));
    let run = plan.run_with_inputs(&inputs).unwrap();
    assert_eq!(run.outcome, RunOutcome::Completed);
    let result = plan.program.result_values[0];
    assert_eq!(run.values.get(&result), Some(&ExitValue::Int32(45)));

    let interpreter = script("function f(n){ var s=0; for(var i=0;i<n;i++) s+=i; return s } f(10)");
    let expected = interpreter.execute_interpreted_value(10_000).unwrap();
    assert_eq!(expected.as_scalar().unwrap().as_i32(), Some(45));

    let encoded = plan.encode().unwrap();
    let decoded = decode(&encoded.words).unwrap();
    assert_eq!(decoded.len(), encoded.words.len());
    for word in &encoded.words {
        assert_eq!(decode_word(*word).unwrap().word(), *word);
    }
}

#[test]
fn real_bytecode_loop_overflow_exit_recovers_live_values() {
    let program =
        script("function f(n){ var s=2147483647; for(var i=1;i<n;i++) s+=i; return s } f(2)");
    let block = program.function_block(0).unwrap();
    let lowered = lower_bytecode_loop(&block).unwrap();
    let phi_i = lowered.phi_values[&(1, 2)];
    let phi_s = lowered.phi_values[&(1, 3)];
    let n = lowered.argument_values[&0];

    let plan = LoopPlan::compile(lowered.program).unwrap();
    let mut inputs = BTreeMap::new();
    inputs.insert(n, ExitValue::Int32(2));
    let run = plan.run_with_inputs(&inputs).unwrap();
    assert_eq!(run.outcome, RunOutcome::Bailed(BailoutKind::Overflow));
    let state = run.state.expect("rebuilt state");
    assert_eq!(state.values.get(&phi_i), Some(&ExitValue::Int32(1)));
    assert_eq!(state.values.get(&phi_s), Some(&ExitValue::Int32(i32::MAX)));

    let interpreter =
        script("function f(n){ var s=2147483647; for(var i=1;i<n;i++) s+=i; return s } f(2)");
    let slow = interpreter.execute_interpreted_value(10_000).unwrap();
    assert_eq!(slow.as_scalar().unwrap().as_number(), Some(2_147_483_648.0));
}

#[test]
fn real_bytecode_loop_negative_zero_exit_recovers_live_values() {
    let program = script("function f(n){ var s=-1; for(var i=0;i<n;i++) s*=2; return s } f(1)");
    let block = program.function_block(0).unwrap();
    let lowered = lower_bytecode_loop(&block).unwrap();
    let phi_i = lowered.phi_values[&(1, 2)];
    let phi_s = lowered.phi_values[&(1, 3)];
    let n = lowered.argument_values[&0];
    let plan = LoopPlan::compile(lowered.program).unwrap();
    let mut inputs = BTreeMap::new();
    inputs.insert(n, ExitValue::Int32(1));
    let run = plan.run_with_inputs(&inputs).unwrap();
    assert_eq!(run.outcome, RunOutcome::Bailed(BailoutKind::NegativeZero));
    let state = run.state.expect("rebuilt state");
    assert_eq!(state.values.get(&phi_i), Some(&ExitValue::Int32(0)));
    assert_eq!(state.values.get(&phi_s), Some(&ExitValue::Int32(-1)));

    let interpreter = script("function f(n){ var s=-1; for(var i=0;i<n;i++) s*=2; return s } f(1)");
    let slow = interpreter.execute_interpreted_value(10_000).unwrap();
    assert_eq!(slow.as_scalar().unwrap().as_number(), Some(-2.0));
}

#[test]
fn real_bytecode_loop_rejects_unsupported_control() {
    let program = script("function f(n){ while(n>0){ n=n-1 } return n } f(3)");
    let block = program.function_block(0).unwrap();
    assert!(lower_bytecode_loop(&block).is_err());
}

#[test]
#[ignore = "timing only; run with --ignored --nocapture"]
fn bytecode_loop_timing() {
    use std::hint::black_box;
    use std::time::Instant;

    let program = script("function f(n){ var s=0; for(var i=0;i<n;i++) s+=i; return s } f(10)");
    let block = program.function_block(0).unwrap();
    const ROUNDS: usize = 500;
    let start = Instant::now();
    for _ in 0..ROUNDS {
        black_box(lower_bytecode_loop(&block).unwrap());
    }
    eprintln!(
        "arm64 bytecode loop lower ns/op: {:.1}",
        start.elapsed().as_nanos() as f64 / ROUNDS as f64
    );
}
