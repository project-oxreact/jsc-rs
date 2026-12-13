// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::{
    bytecode::decode_at,
    compiler::compile,
    tiering::{Event, ExecutionCounter, Tier},
};

#[test]
fn checkpoints_retain_overshoot_and_recheck_pressure() {
    let mut baseline = ExecutionCounter::new(Tier::Baseline, 2400);
    assert_eq!(baseline.count(), 0.0);
    assert!(!baseline.advance(999));
    assert!(baseline.advance(6));
    assert!(!baseline.check(1.0));
    assert_eq!(baseline.count(), 1005.0);
    assert!(baseline.advance(1000));
    assert!(!baseline.check(1.5));
    assert_eq!(baseline.count(), 2005.0);
    assert!(baseline.advance(1000));
    assert!(baseline.check(1.4));

    let mut upper = ExecutionCounter::new(Tier::Upper, 2400);
    assert!(!upper.advance(2399));
    assert!(upper.advance(1));
    assert!(upper.check(1.0));
    let mut deferred = ExecutionCounter::new(Tier::Upper, i32::MAX);
    assert!(!deferred.advance(i32::MAX as u32));
    assert!(deferred.advance(1));
    assert!(!deferred.check(1.0));
}

#[test]
fn entry_and_return_are_distinct_checkpoints() {
    let s = compile(&"42".encode_utf16().collect::<Vec<_>>()).unwrap();
    for _ in 0..33 {
        s.execute_value(100).unwrap();
    }
    assert_eq!(s.warm_up().points(), 495.0);
    assert!(s.warm_up().opportunity().is_none());
    s.execute_value(100).unwrap();
    let site = s.warm_up().opportunity().unwrap();
    assert_eq!(site.event, Event::Entry);
    let entry = s.baseline_candidates().next().unwrap();
    assert_eq!(entry.function_index(), None);
    assert_eq!(entry.loop_live_in(), Ok(None));
    assert_eq!(site.offset, 0);
    assert_eq!(s.warm_up().points(), 500.0);

    let s = compile(
        &"for(let i=0;i<490;i++){}"
            .encode_utf16()
            .collect::<Vec<_>>(),
    )
    .unwrap();
    s.execute_value(20_000).unwrap();
    let site = s.warm_up().opportunity().unwrap();
    assert_eq!(site.event, Event::Return);
    assert_eq!(
        s.baseline_candidates().next().unwrap().loop_live_in(),
        Ok(None)
    );
    assert_eq!(
        decode_at(&s.bytecode().bytes, site.offset)
            .unwrap()
            .opcode()
            .name,
        "op_ret"
    );
    assert_eq!(s.warm_up().points(), 505.0);
}

#[test]
fn a_hot_loop_does_not_heat_its_caller_or_an_uninvoked_sibling() {
    let s = compile(
        &"function hot(){let i=0;while(i<600)i++;return i} function cold(){} hot()"
            .encode_utf16()
            .collect::<Vec<_>>(),
    )
    .unwrap();
    assert_eq!(s.execute_value(50_000).unwrap().to_string(), "600");
    assert_eq!(s.warm_up().points(), 15.0);
    let functions: Vec<_> = s.function_warm_up().collect();
    assert_eq!(functions.len(), 2);
    assert!(functions.iter().any(|f| f.points() == 0.0));
    let (index, site) = functions
        .iter()
        .enumerate()
        .find_map(|(i, f)| f.opportunity().map(|s| (i, s)))
        .unwrap();
    let (code, _) = s.function_arithmetic_profiles().nth(index).unwrap();
    assert_eq!(site.event, Event::Loop);
    assert_eq!(
        decode_at(&code.bytes, site.offset).unwrap().opcode().name,
        "op_loop_hint"
    );
}

#[test]
fn only_entered_iterations_and_normal_returns_contribute() {
    for (source, expected) in [
        ("while(false){}", 15.0),
        ("do {break} while(true)", 16.0),
        ("for (let key in {a:1,b:2}) {}", 17.0),
        ("for (let v of [1,2,3]) {continue}", 18.0),
    ] {
        let script = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
        script.execute_value(1000).unwrap();
        assert_eq!(script.warm_up().points(), expected, "{source}");
    }
    let script = compile(&"throw 1".encode_utf16().collect::<Vec<_>>()).unwrap();
    assert!(script.execute_value(100).is_err());
    assert_eq!(script.warm_up().points(), 5.0);
}

#[test]
fn profiling_hints_do_not_change_the_executable_instruction_budget() {
    let s = compile(&"do {} while(false)".encode_utf16().collect::<Vec<_>>()).unwrap();
    let stream = &s.bytecode().bytes;
    let (mut at, mut instructions, mut hints) = (0, 0, 0);
    while at < stream.len() {
        let inst = decode_at(stream, at).unwrap();
        if inst.opcode().name == "op_loop_hint" {
            hints += 1;
        } else {
            instructions += 1;
        }
        at = inst.next_offset();
    }
    assert_eq!(hints, 1);
    assert!(s.execute_value(instructions).is_ok());
    assert!(matches!(
        s.execute_value(instructions - 1),
        Err(jsc_rs::interpreter::Error::BudgetExceeded(_))
    ));
    let infinite = compile(&"for (;;) {}".encode_utf16().collect::<Vec<_>>()).unwrap();
    assert!(matches!(
        infinite.execute_value(500),
        Err(jsc_rs::interpreter::Error::BudgetExceeded(_))
    ));
}

#[test]
fn hot_function_retains_loop_inputs_and_lowers_its_own_sites() {
    use jsc_rs::baseline::{BinaryArithOp, lower_block_arith};
    let script = compile(&"function cold(){return 2+2} function hot(){let n=600,x=0;while(n>0){x=x+n;n=n-1}return x} hot()".encode_utf16().collect::<Vec<_>>()).unwrap();
    assert_eq!(script.baseline_candidates().count(), 0);
    assert_eq!(script.execute_value(50000).unwrap().to_string(), "180300");
    let candidates: Vec<_> = script.baseline_candidates().collect();
    assert_eq!(candidates.len(), 1);
    let hot = candidates[0];
    let index = hot.function_index().unwrap();
    assert!(std::ptr::eq(
        hot.block().bytecode(),
        script.function_block(index).unwrap().bytecode()
    ));
    assert_eq!(hot.opportunity().event, Event::Loop);
    let live = hot.loop_live_in().unwrap().unwrap();
    assert_eq!(live.len(), 2, "{live:?}");
    let plans = lower_block_arith(hot.block()).unwrap();
    assert_eq!(
        plans.iter().map(|p| p.op).collect::<Vec<_>>(),
        [BinaryArithOp::Add, BinaryArithOp::Sub]
    );
}

#[test]
fn loop_entries_refuse_incomplete_control_flow() {
    use jsc_rs::compiler::LoopLivenessError;
    let script = compile(
        &"let i=0;try{while(i<600)i++}catch(e){i=-1} i"
            .encode_utf16()
            .collect::<Vec<_>>(),
    )
    .unwrap();
    assert_eq!(script.execute_value(50000).unwrap().to_string(), "600");
    let entry = script.baseline_candidates().next().unwrap();
    assert_eq!(entry.function_index(), None);
    assert_eq!(
        entry.loop_live_in(),
        Err(LoopLivenessError::ExceptionHandlers)
    );
}
