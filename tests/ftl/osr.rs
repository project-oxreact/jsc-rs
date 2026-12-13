// SPDX-License-Identifier: BSD-3-Clause
use super::*;

#[test]
fn sealed_loop_entry_guards_and_recovers() {
    let s = script("function f(a,b){let i=0;while(i<a){i=i+b}return i}");
    let f = ftl::compile_function(&s, 0, &[I, I], &ACTIVE).unwrap();
    let view = s.function_block(0).unwrap();
    let hint = jsc_rs::bytecode::instructions(&view.bytecode().bytes)
        .map(Result::unwrap)
        .find(|ins| ins.opcode().name == "op_loop_hint")
        .unwrap();
    let pc = hint.offset();
    let code = f.lowered();
    let point = code
        .procedure()
        .blocks()
        .find_map(|block| code.block_entry(block).filter(|p| p.origin.offset == pc))
        .unwrap();
    let mut locals = vec![RuntimeValue::Scalar(ValueBits::UNDEFINED); view.locals()];
    // Parameters are copied to mutable locals in the function prologue.
    let indices: Vec<_> = point
        .locals
        .iter()
        .enumerate()
        .filter_map(|(i, def)| def.map(|_| i))
        .collect();
    let [a, b, live]: [usize; 3] = indices.try_into().unwrap();
    locals[a] = int(10);
    locals[b] = int(1);
    let args = [int(10), int(1)];
    locals[live] = boolean(false);
    assert!(
        matches!(f.run_osr(pc,&locals,&args,100,&ACTIVE),Err(NativeError::OsrLocal(i)) if i==live)
    );
    locals[live] = int(7);
    assert!(matches!(
        f.run_osr(pc + 1, &locals, &args, 100, &ACTIVE),
        Err(NativeError::MissingOsr(_))
    ));
    let run = f.run_osr(pc, &locals, &args, 100, &ACTIVE).unwrap();
    assert_eq!(run.completion, Completion::Return(Scalar::Int32(10)));
    assert_eq!(run.backedges, 3);
    assert_eq!(
        f.run_osr(pc, &locals, &args, 0, &ACTIVE)
            .unwrap()
            .completion,
        Completion::Budget {
            pc: hint.next_offset()
        }
    );
    let bad = f
        .run_osr(pc, &locals, &[int(10), boolean(true)], 100, &ACTIVE)
        .unwrap();
    assert_eq!(bad.completion, Completion::Guard(1));
    assert_eq!(bad.steps, 0);
    locals[b] = int(i32::MAX);
    let exit = f
        .run_osr(pc, &locals, &[int(10), int(i32::MAX)], 100, &ACTIVE)
        .unwrap();
    let Completion::Exit(snapshot) = exit.completion else {
        panic!("{exit:?}")
    };
    assert_eq!(snapshot.argument(1), Some(Scalar::Int32(i32::MAX)));
    assert!(
        snapshot
            .saved()
            .iter()
            .flatten()
            .any(|(_, x)| *x == Scalar::Int32(7))
    );
}

// Always use fresh Script instances. Reusing the warm-up counter
// would turn the next measurement into a function-entry test.
fn compare_osr(source: &str, fuel: usize) -> ftl::Stats {
    use jsc_rs::interpreter::Error;
    let expected = script(source).execute_value(fuel);
    let s = script(source);
    let mut tier = ftl::FtlTier::new(&s);
    match (expected, tier.execute_value(fuel)) {
        (Ok(x), Ok(y)) => assert_eq!(x, y),
        (Err(Error::BudgetExceeded(x)), Err(Error::BudgetExceeded(y))) => {
            assert_eq!(x, y, "fuel {fuel}")
        }
        other => panic!("fuel {fuel} {other:?}"),
    }
    assert_eq!(tier.stats().errors, 0);
    tier.stats().clone()
}

const SUM: &str = "function f(n,b){let i=0;let s=0;while(i<n){s=s+b;i=i+1}return s}f(570,2)";

#[test]
fn first_invocation_switches_inside_loop() {
    let stats = compare_osr(SUM, 12000);
    assert_eq!(
        (stats.osr_entries, stats.native_returns, stats.native_calls),
        (1, 1, 1),
        "{stats:?}"
    );
    assert!((65..100).contains(&stats.backedges));
    assert_eq!(stats.machine_entries, 2);
    for source in [
        "function f(n,b){let i=0;let x=b;while(i<n){x=!x;i=i+1}return x}f(565,true)",
        "function f(n,b){let i=0;let s=0;let j=0;while(i<n){j=0;while(j<b){s=s+i;j=j+1}i=i+1}return s}f(12,50)",
        "function f(n,b){let i=0;let s=0;while(i<n){if(i<510)s=s+b;else s=s-b;i=i+1}return s}f(565,2)",
    ] {
        let stats = compare_osr(source, 18000);
        assert_eq!(
            (stats.osr_entries, stats.native_returns),
            (1, 1),
            "{source}: {stats:?}"
        );
    }
}
#[test]
fn speculative_exit_or_refusal_keeps_current_activation() {
    let overflow = compare_osr(&SUM.replace("570,2", "520,4250000"), 12000);
    assert_eq!(
        (overflow.osr_entries, overflow.exits),
        (1, 1),
        "{overflow:?}"
    );
    assert_eq!(overflow.last_exit.unwrap().1.reason, ftl::Reason::Overflow);
    let fractional = compare_osr(&SUM.replace("s=0", "s=3/2"), 12000);
    assert_eq!(
        (
            fractional.osr_rejected,
            fractional.compiled,
            fractional.machine_entries
        ),
        (1, 1, 0),
        "{fractional:?}"
    );
}

#[test]
fn interpreter_and_osr_exhaust_at_same_bytecode() {
    let mut exits = 0;
    for fuel in (6000..6014).chain([5900, 6200, 6500, 6800, 6840, 6850, 6860, 6870, 6900, 7000]) {
        exits += compare_osr(SUM, fuel).budget_exits;
    }
    assert!(exits >= 12, "only {exits} OSR budget exits");
}

#[test]
fn nested_block_lexical_scope_falls_back_before_entry() {
    let source = "function f(n,b){let i=0;let s=0;while(i<n){let j=0;while(j<b){s=s+i;j=j+1}i=i+1}return s}f(12,50)";
    let s = script(source);
    let mut tier = ftl::FtlTier::new(&s);
    assert_eq!(tier.execute_value(18000).unwrap(), int(3300));
    // The VM tries each distinct loop hint once. The second attempt hits
    // the same cached signature refusal and must never enter native code.
    let stats = tier.stats();
    assert_eq!((stats.osr_attempts, stats.osr_rejected), (2, 2));
    assert_eq!((stats.refused, stats.machine_entries), (1, 0));
    assert!(
        matches!(tier.refusal(0), Some(NativeError::Lowering(ftl::Error::Cfg(
        jsc_rs::dfg::CfgError::Analysis(jsc_rs::liveness::Error::Unsupported{opcode,..})
    ))) if opcode.name=="op_create_lexical_environment")
    );
}

#[test]
fn fuel_after_osr_overflow_matches_interpreter() {
    let source = SUM.replace("570,2", "520,4250000");
    let mut retries = 0;
    for fuel in [
        6050, 6070, 6080, 6090, 6100, 6101, 6120, 6160, 6210, 6250, 6300,
    ] {
        retries += compare_osr(&source, fuel).exits;
    }
    assert!(retries >= 4);
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn bounded_osr_comparison() {
    let source = "function f(n,b){let i=0;let s=0;while(i<n){s=s+b;i=i+1}return s}
                  print(f(520,4250000)); print(f(565,-2))";
    let native = std::process::Command::new("timeout")
        .arg("15s")
        .arg(std::env::var_os("NATIVE_JSC").unwrap())
        .args(["-e", source])
        .output()
        .unwrap();
    assert!(native.status.success(), "{:?}", native.status);
    let s = script(source);
    let mut tier = ftl::FtlTier::new(&s);
    let mut values = String::new();
    tier.execute_with_output(20000, |args| {
        values.push_str(&format!("{}\n", args[0].to_number()))
    })
    .unwrap();
    assert_eq!(values.as_bytes(), native.stdout);
    assert_eq!(
        (
            tier.stats().osr_entries,
            tier.stats().exits,
            tier.stats().native_returns
        ),
        (1, 1, 1)
    );
}
