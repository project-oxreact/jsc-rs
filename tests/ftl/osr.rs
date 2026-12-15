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
            fractional.osr_entries,
            fractional.loop_versions,
            fractional.native_returns
        ),
        (1, 1, 1),
        "{fractional:?}"
    );
}

#[test]
fn interpreter_and_osr_exhaust_at_same_bytecode() {
    let mut exits = 0;
    // Exercise consecutive offsets inside the shorter loop as well as
    // the original completion range.
    for fuel in (3600..3614)
        .chain(6000..6014)
        .chain([5900, 6200, 6500, 6800, 6840, 6850, 6860, 6870, 6900, 7000])
    {
        exits += compare_osr(SUM, fuel).budget_exits;
    }
    assert!(exits >= 12, "only {exits} OSR budget exits");
}

#[test]
fn nested_block_lexical_scope_without_a_closure_enters_natively() {
    // No closure reads `j`, so the block needs no environment and the loop
    // enters native code once, as a function without a block scope does.
    let source = "function f(n,b){let i=0;let s=0;while(i<n){let j=0;while(j<b){s=s+i;j=j+1}i=i+1}return s}f(12,50)";
    let s = script(source);
    let mut tier = ftl::FtlTier::new(&s);
    assert_eq!(tier.execute_value(18000).unwrap(), int(3300));
    let stats = tier.stats();
    assert_eq!((stats.osr_attempts, stats.osr_entries), (1, 1));
    assert_eq!((stats.refused, stats.osr_rejected), (0, 0));
    assert!(tier.refusal(0).is_none());
}

#[test]
fn nested_block_lexical_scope_with_a_closure_stays_in_bytecode() {
    // A closure over `j` needs an environment per iteration, which native
    // code does not build: the function never enters it.
    let source = "function f(n,b){let i=0;let s=0;while(i<n){let j=0;let k=()=>j;while(j<b){s=s+i;j=j+1}i=i+1}return s}f(12,50)";
    let s = script(source);
    let mut tier = ftl::FtlTier::new(&s);
    assert_eq!(tier.execute_value(18000).unwrap(), int(3300));
    let stats = tier.stats();
    assert_eq!(
        (stats.compiled, stats.machine_entries, stats.osr_entries),
        (0, 0, 0)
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
                  print(f(520,4250000)); print(f(565,-2));
                  function updates(a){var n=540;while(n>0){a++;--n}return a}
                  print(updates(2147483137))";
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
    tier.execute_with_output(32000, |args| {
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
        (2, 2, 1)
    );
}

#[test]
fn checked_local_updates_and_postfix_values() {
    for body in [
        "let x=a++;return x+a",
        "return ++a",
        "return --b",
        "let x=b--;return x+b",
    ] {
        let f = function(body, &[I, I]);
        compare(&f, [7, 11]);
        let exit = compare(&f, [i32::MAX, i32::MIN]);
        assert!(matches!(exit.completion, Completion::Exit(_)), "{body}");
    }
    let stats = compare_osr(
        "function sum(n){var s=0;for(var i=0;i<n;i++)s=s+i;return s}sum(550)",
        15000,
    );
    assert_eq!(
        (stats.osr_entries, stats.native_returns),
        (1, 1),
        "{stats:?}"
    );
    let overflow = "function f(a){let n=540;while(n>0){a++;--n}return a}f(2147483137)";
    let stats = compare_osr(overflow, 16000);
    assert_eq!((stats.osr_entries, stats.exits), (1, 1), "{stats:?}");
    let offset = stats.last_exit.unwrap().1.origin.offset;
    let s = script(overflow);
    let bytes = &s.function_block(0).unwrap().bytecode().bytes;
    assert_eq!(
        jsc_rs::bytecode::decode_at(bytes, offset)
            .unwrap()
            .opcode()
            .name,
        "op_inc"
    );
}

#[test]
fn observable_updates_do_not_enter_unchecked() {
    let source = "
        function inc(x){return ++x}
        for (var i=0;i<40;i++) inc(i);
        var calls=0;
        var object={valueOf(){calls++;return 41}};
        inc(object)+calls";
    let (value, stats) = hot(source);
    assert_eq!(value, int(43));
    assert_eq!(stats.guards, 1);
    let s = script("function f(x){return x++}");
    assert!(matches!(
        ftl::compile_function(&s, 0, &[B], &ACTIVE),
        Err(NativeError::Lowering(_))
    ));
}

#[test]
fn update_retry_fuel_charges_the_original_opcodes_once() {
    use jsc_rs::interpreter::Error;
    let source = "function f(a){let old=a++;return old+a}f(2147483647)";
    let s = script(source);
    for _ in 0..36 {
        s.execute_value(128).unwrap();
    }
    let mut tier = ftl::FtlTier::new(&s);
    let reference = script(source);
    for fuel in 1..=40 {
        match (
            tier.execute_value(fuel),
            reference.execute_interpreted_value(fuel),
        ) {
            (Ok(x), Ok(y)) => assert_eq!(x, y),
            (Err(Error::BudgetExceeded(x)), Err(Error::BudgetExceeded(y))) => {
                assert_eq!(x, y, "fuel {fuel}")
            }
            other => panic!("fuel {fuel} {other:?}"),
        }
    }
    assert!(tier.stats().budget_exits > 0 && tier.stats().exits > 0);
}

#[test]
fn widened_osr_fuel_and_reentry() {
    let body = "var x=0;for(var i=0;i<a;i++)x=x+b;return x";
    let f = function(body, &[I, Rep::Double]);
    let args = [
        int(580),
        RuntimeValue::Scalar(ValueBits::from_number_purified(0.25)),
    ];
    let expected = f.run(&args, 16000, &ACTIVE).unwrap();
    let mut polls = 0;
    let outer = f
        .run_batched(&args, 16000, || {
            polls += 1;
            if polls == 2 {
                let inner = f
                    .run(
                        &[
                            int(3),
                            RuntimeValue::Scalar(ValueBits::from_number_purified(-1.5)),
                        ],
                        1000,
                        &ACTIVE,
                    )
                    .unwrap();
                assert_eq!(inner.completion, Completion::Return(Scalar::double(-4.5)));
            }
            false
        })
        .unwrap();
    assert_eq!(outer, expected);
    assert!(polls > 2);
    let source = format!("function f(a,b){{{body}}} f(580,0.25)");
    let mut exits = 0;
    for delta in [0, 1, 2, 5, 10, 12, 18, 50, 126, 255] {
        exits += compare_osr(&source, expected.steps - delta).budget_exits;
    }
    assert!(exits >= 8);
}

const EFFECTS: &str = "
    function f(n,b){
        var k=0;while(k<2){print(k);k++}
        var x=0;for(var i=0;i<n;i++)x=x+b;return x
    }";

#[test]
fn loop_family_after_observable_prefix() {
    let source = format!(
        "{EFFECTS}
        print(f(520,4250000));print(f(7,0.5));print(f(8,2));
        var calls=0;var o={{valueOf(){{calls++;return 3}}}};
        print(f(2,o));print(calls);print(f(3,0.25))"
    );
    let s = script(&source);
    let mut tier = ftl::FtlTier::new(&s);
    let mut values = Vec::new();
    tier.execute_with_output(20000, |args| values.push(args[0].to_number()))
        .unwrap();
    assert_eq!(
        values,
        [
            0.,
            1.,
            2210000000.,
            0.,
            1.,
            3.5,
            0.,
            1.,
            16.,
            0.,
            1.,
            6.,
            2.,
            0.,
            1.,
            0.75
        ]
    );
    let st = tier.stats();
    assert_eq!(
        (st.loop_versions, st.loop_entries, st.exits, st.errors),
        (2, 4, 1, 0),
        "{st:?}"
    );
    // Each warm activation may attempt both hints. Four observable
    // prefixes and the object-valued second loop stay in bytecode.
    assert_eq!((st.osr_rejected, st.osr_attempts), (5, 9));
    let pc = st.last_exit.unwrap().1.origin.offset;
    assert_eq!(
        jsc_rs::bytecode::decode_at(&s.function_block(0).unwrap().bytecode().bytes, pc)
            .unwrap()
            .opcode()
            .name,
        "op_add"
    );
}

#[test]
fn region_budget_crosses_overflow_without_replaying_the_prefix() {
    let source = format!("{EFFECTS} f(520,4250000)");
    let mut budgets = 0;
    let mut exits = 0;
    // The shortened loop enters OSR near 3440 and overflows near 3530.
    for fuel in (3400..3610).step_by(6).chain((6300..6800).step_by(12)) {
        let st = compare_osr(&source, fuel);
        budgets += st.budget_exits;
        exits += st.exits;
    }
    assert!(budgets > 3 && exits > 3, "{budgets} {exits}");
}

#[test]
fn shared_guards_route_to_the_observed_loop() {
    let body = "function f(a,b){var x=0;while(x<a){x++}var i=0;while(i<b){i++}return i+x}";
    for args in ["520,3", "5,530"] {
        let source = format!("{body} f({args})");
        let st = compare_osr(&source, 16000);
        assert_eq!(
            (st.compiled, st.osr_entries, st.native_returns),
            (1, 1, 1),
            "{st:?}"
        );
        assert!(st.backedges > 0 && st.backedges < 100, "{st:?}");
    }
}

#[test]
fn same_formals_change_live_types_and_retire_only_the_overflowing_loop() {
    let source = "
        function f(n,flag){
            var step=0;
            for(var k=0;k<2;k++){print(k);step=flag?2147483647:0.5}
            var x=0;for(var i=0;i<n;i++){x=x+step}
            return x
        }
        print(f(520,false));
        for(var r=0;r<11;r++)print(f(3,true));
        print(f(4,false));print(f(3,true))";
    let s = script(source);
    let mut tier = ftl::FtlTier::new(&s);
    let mut out = Vec::new();
    tier.execute_with_output(30000, |args| out.push(args[0].to_number()))
        .unwrap();
    let mut expected = vec![0., 1., 260.];
    for _ in 0..11 {
        expected.extend([0., 1., 6442450941.]);
    }
    expected.extend([0., 1., 2., 0., 1., 6442450941.]);
    assert_eq!(out, expected);
    let st = tier.stats();
    assert_eq!(
        (st.loop_entries, st.exits, st.retired, st.widened),
        (14, 8, 1, 1),
        "{st:?}"
    );
    assert_eq!(st.loop_versions, 3, "{st:?}");
    assert_eq!(st.native_returns, 6);
}
