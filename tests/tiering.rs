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
