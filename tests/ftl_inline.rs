// SPDX-License-Identifier: BSD-3-Clause
#![cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
use jsc_rs::{
    bytecode, compiler,
    ftl::{
        self,
        Rep::{Double as D, Int32 as I},
        Scalar,
        inline::{self, Outcome},
    },
    interpreter::RuntimeValue,
    values::ValueBits,
};
use std::sync::atomic::AtomicBool;
static ACTIVE: AtomicBool = AtomicBool::new(false);
fn script(src: &str) -> compiler::Script {
    compiler::compile(&src.encode_utf16().collect::<Vec<_>>()).unwrap()
}
fn int(n: i32) -> RuntimeValue {
    RuntimeValue::Scalar(ValueBits::from_i32(n))
}
fn number(x: f64) -> RuntimeValue {
    RuntimeValue::Scalar(ValueBits::encode_double(x).unwrap())
}
const SIMPLE: &str = "function inc(x){return x+1}function g(y){return inc(y)*2}";
#[test]
fn compiled_call_and_frame_metadata() {
    let s = script(SIMPLE);
    let f = inline::compile(&s, 1, &[I], &ACTIVE).unwrap();
    assert_eq!(f.sites(), 1);
    let r = f.run(&[int(8)], 100, &ACTIVE).unwrap();
    assert_eq!(r.entries, 1);
    assert!(matches!(r.outcome, Outcome::Return(Scalar::Int32(18))));
    let mut expected = Vec::new();
    // Traverse the caller up to and including the call, the full callee,
    // then the remainder of the caller. Local copies may be elided.
    let call_end = bytecode::instructions(&s.function_block(1).unwrap().bytecode().bytes)
        .position(|ins| ins.unwrap().opcode().name == "op_call")
        .unwrap()
        + 1;
    for (i, skip, n) in [
        (1, 0, call_end),
        (0, 0, usize::MAX),
        (1, call_end, usize::MAX),
    ] {
        for ins in bytecode::instructions(&s.function_block(i).unwrap().bytecode().bytes)
            .skip(skip)
            .take(n)
        {
            let ins = ins.unwrap();
            expected.push(inline::Location {
                function: i,
                pc: ins.offset(),
            });
            if ins.opcode().name == "op_ret" {
                break;
            }
        }
    }
    assert_eq!(r.steps, expected.len());
    for (fuel, loc) in expected.into_iter().enumerate() {
        let run = f.run(&[int(8)], fuel, &ACTIVE).unwrap();
        assert!(
            matches!(run.outcome,Outcome::Budget(at) if at==loc),
            "{fuel} {run:?}"
        );
    }
    let exit = f.run(&[int(i32::MAX)], 100, &ACTIVE).unwrap();
    let Outcome::Exit { reason, frames } = exit.outcome else {
        panic!()
    };
    assert_eq!(reason, ftl::Reason::Overflow);
    assert_eq!(frames.len(), 2);
    for (frame, op) in frames.iter().zip(["op_call", "op_add"]) {
        let at = frame.location;
        let code = s.function_block(at.function).unwrap();
        assert_eq!(
            bytecode::decode_at(&code.bytecode().bytes, at.pc)
                .unwrap()
                .opcode()
                .name,
            op
        );
        assert_eq!(frame.arguments, [Scalar::Int32(i32::MAX)]);
        assert_eq!(frame.locals.len(), code.locals());
    }
    let before_add = bytecode::instructions(&s.function_block(0).unwrap().bytecode().bytes)
        .position(|ins| ins.unwrap().opcode().name == "op_add")
        .unwrap();
    assert_eq!(exit.steps, call_end + before_add);
    let d = inline::compile(&s, 1, &[D], &ACTIVE).unwrap();
    assert!(
        matches!(d.run(&[number(0.25)],100,&ACTIVE).unwrap().outcome,Outcome::Return(x) if x==Scalar::double(2.5))
    );
}
#[test]
fn refuse_unproven_bindings_and_effects() {
    for (src, idx) in [
        ("function f(h,x){return h(x)}", 0),
        (
            "function inc(x){print(x);return x+1}function g(x){return inc(x)}",
            1,
        ),
        ("function f(x){return f(x)}", 0),
        ("function f(x,y){return x+y}function g(x){return f(x)}", 1),
        (
            "let a=4;function f(x){return x+a}function g(x){return f(x)}",
            1,
        ),
        (
            "function f(x){return this.x+x}function g(x){return f(x)}",
            1,
        ),
    ] {
        let s = script(src);
        let sig = vec![I; s.function_block(idx).unwrap().parameters()];
        assert!(inline::compile(&s, idx, &sig, &ACTIVE).is_err(), "{src}");
    }
}

#[test]
fn warm_dispatch_restores_exact_callee() {
    let text = format!("{SIMPLE} for(var j=0;j<42;j++)g(j);g(2147483647)");
    let s = script(&text);
    let mut tier = ftl::FtlTier::new(&s);
    assert_eq!(tier.execute_value(4000).unwrap().to_number(), 4294967296.);
    let st = tier.stats();
    assert!(
        st.inline_entries > 1 && st.inlined_sites == 1 && st.recovered_frames == 1,
        "{st:?}"
    );
    let (reason, chain) = st.last_inline_exit.as_ref().unwrap();
    assert_eq!(*reason, ftl::Reason::Overflow);
    assert_eq!(chain.iter().map(|l| l.function).collect::<Vec<_>>(), [1, 0]);
}
#[test]
fn warm_nested_fuel_matches_interpreter() {
    use jsc_rs::interpreter::Error;
    let straight = ["17", "2147483647", "1073741823"].map(|x| (format!("{SIMPLE} g({x})"), 38));
    let child_loop = "function sum(n,b){var s=0;for(var i=0;i<n;i++)s+=b;return s}function f(x,y){return sum(x,y)+7}f(4,715827883)";
    let loops = [
        (child_loop.to_owned(), 115),
        (format!("{CALL_LOOP}sum(4,715827883)"), 115),
    ];
    for (source, limit) in straight.into_iter().chain(loops) {
        let s = script(&source);
        let reference = script(&source);
        for _ in 0..36 {
            s.execute_value(256).unwrap();
        }
        let mut tier = ftl::FtlTier::new(&s);
        for fuel in 0..limit {
            match (
                tier.execute_value(fuel),
                reference.execute_interpreted_value(fuel),
            ) {
                (Ok(x), Ok(y)) => assert_eq!(x, y),
                (Err(Error::BudgetExceeded(a)), Err(Error::BudgetExceeded(b))) => {
                    assert_eq!(a, b, "fuel {fuel}")
                }
                pair => panic!("fuel {fuel} {pair:?}"),
            }
        }
        assert!(
            tier.stats().inline_entries > 0 && tier.stats().budget_exits > 0,
            "{:?}",
            tier.stats()
        );
    }
}

#[test]
fn stack_limit_and_coercion_stay_observable() {
    let source = format!(
        "{SIMPLE}
        function go(n){{if(n>0)return go(n-1);return g(2)}}
        for(var j=0;j<40;j++)g(j);
        var hits=0;
        var x={{valueOf(){{hits++;throw 47}}}};
        var tag=0;try{{g(x)}}catch(e){{tag=e}}
        try{{go(254)}}catch(e){{if(e instanceof RangeError)tag+=100}}
        tag+hits"
    );
    let reference = script(&source).execute_interpreted_value(15000).unwrap();
    let s = script(&source);
    let mut tier = ftl::FtlTier::new(&s);
    assert_eq!(tier.execute_value(15000).unwrap(), reference);
    assert_eq!(reference, int(148));
    assert!(tier.stats().inline_stack_refusals > 0, "{:?}", tier.stats());
}

const CALL_LOOP: &str = "function add(x,y){return x+y}function sum(n,b){var s=0;for(var i=0;i<n;i++)s=add(s,b);return s}";
#[test]
fn caller_loop_osr_overflow_restores_iteration_and_callee() {
    for (args, expected, exits) in [
        ("534,2", 1068., 0),
        ("520,4250000", 2210000000., 1),
        ("539,0.5", 269.5, 0),
    ] {
        let s = script(&format!("{CALL_LOOP}sum({args})"));
        let mut tier = ftl::FtlTier::new(&s);
        let result = tier.execute_value(20000).unwrap();
        assert_eq!(result.to_number(), expected);
        let st = tier.stats();
        assert_eq!(
            (st.inline_osr, st.recovered_frames, st.errors),
            (1, exits, 0),
            "{st:?}"
        );
        if exits == 1 {
            assert_eq!(st.last_inline_exit.as_ref().unwrap().1[1].function, 0);
        }
    }
}
#[test]
fn callee_loop_budget_cancel_and_frame_recovery() {
    let text = "function sum(n,b){var s=0;for(var i=0;i<n;i++)s+=b;return s}function f(x,y){return sum(x,y)+7}";
    let s = script(text);
    let f = inline::compile(&s, 1, &[I, I], &ACTIVE).unwrap();
    let args = [int(80), int(30000000)];
    let run = f.run(&args, 5000, &ACTIVE).unwrap();
    let Outcome::Exit { frames, .. } = run.outcome else {
        panic!()
    };
    assert_eq!(
        frames[1].arguments,
        [Scalar::Int32(80), Scalar::Int32(30000000)]
    );
    assert!(frames[1].locals.contains(&Some(Scalar::Int32(71))));
    assert_eq!(run.backedges, 71);
    let mut polls = 0;
    let cancel = f
        .run_batched(&args, 5000, || {
            polls += 1;
            polls == 2
        })
        .unwrap();
    assert!(matches!(cancel.outcome, Outcome::Cancelled));
    assert_eq!(cancel.backedges, ftl::POLL_INTERVAL);
    let text = format!("{text} for(var i=0;i<40;i++)f(1,2); f(80,30000000)");
    let s = script(&text);
    let mut tier = ftl::FtlTier::new(&s);
    assert_eq!(tier.execute_value(5000).unwrap().to_number(), 2400000007.);
    assert_eq!(tier.stats().recovered_frames, 1, "{:?}", tier.stats());
}

const NESTED: &str = "function inc(x){return x+1}function twice(y){return inc(y)*2}function run(z){return twice(z)-7}";
#[test]
fn nested_exits_restore_only_active_frames() {
    for (arg, expected, chain) in [
        (2147483647, 4294967289., &[2, 1, 0][..]),
        (1073741823, 2147483641., &[2, 1][..]),
        (-1073741825, -2147483655., &[2][..]),
    ] {
        let source = format!("{NESTED}for(var j=0;j<40;j++)run(j); run({arg})");
        let s = script(&source);
        let mut tier = ftl::FtlTier::new(&s);
        let result = tier.execute_value(4000).unwrap();
        assert_eq!(
            result,
            script(&source).execute_interpreted_value(4000).unwrap()
        );
        assert_eq!(result.to_number(), expected);
        let st = tier.stats();
        assert!(st.inlined_sites >= 2 && st.inline_entries > 0, "{st:?}");
        assert_eq!(st.recovered_frames, chain.len() - 1, "{st:?}");
        assert_eq!(
            st.last_inline_exit
                .as_ref()
                .unwrap()
                .1
                .iter()
                .map(|at| at.function)
                .collect::<Vec<_>>(),
            chain
        );
    }
}
#[test]
fn deep_loop_keeps_all_original_arguments_live() {
    let text = "function sum(n,b){var s=0;for(var i=0;i<n;i++)s+=b;return s}function f(x,y){return sum(x-1,y*2)+7}function g(x){return f(x+1,15000000)*2}";
    let s = script(text);
    let code = inline::compile(&s, 2, &[I], &ACTIVE).unwrap();
    assert_eq!(code.sites(), 2);
    let r = code.run(&[int(80)], 3000, &ACTIVE).unwrap();
    let Outcome::Exit { frames, .. } = r.outcome else {
        panic!()
    };
    assert_eq!(frames[0].arguments, [Scalar::Int32(80)]);
    assert_eq!(
        frames[1].arguments,
        [Scalar::Int32(81), Scalar::Int32(15000000)]
    );
    assert_eq!(
        frames[2].arguments,
        [Scalar::Int32(80), Scalar::Int32(30000000)]
    );
    let s = script(&format!("{text}for(var i=0;i<40;i++)g(1);g(80)"));
    let mut tier = ftl::FtlTier::new(&s);
    assert_eq!(tier.execute_value(10000).unwrap().to_number(), 4800000014.);
    assert!(tier.stats().recovered_frames >= 2);
}

#[test]
fn recursive_and_oversized_trees_never_partially_expand() {
    for (src,idx) in [
        (format!("{NESTED}function deep(x){{return run(x)}}"),3),
        ("function inc(x){return x+1}function wide(x){return inc(x)+inc(x)+inc(x)+inc(x)+inc(x)+inc(x)+inc(x)}".into(),1),
    ] {
        assert!(matches!(inline::compile(&script(&src),idx,&[I],&ACTIVE),Err(inline::Error::Limit)));
    }
    let s = script("function f(x){return g(x)}function g(x){return f(x)}");
    assert!(inline::compile(&s, 1, &[I], &ACTIVE).is_err());
}

const CALLBACK: &str =
    "function plus(x){return x+1}function minus(x){return x-1}function apply(h,x){return h(x)*2}";
#[test]
fn changing_callback_selects_the_second_variant() {
    let s = script(&format!(
        "{CALLBACK}
        var a=0;
        for(var i=0;i<46;i++)a+=apply(plus,i);
        for(var j=0;j<8;j++)a+=apply(minus,j);
        a+apply(minus,-2147483648)"
    ));
    let mut tier = ftl::FtlTier::new(&s);
    assert_eq!(tier.execute_value(6000).unwrap().to_number(), -4294965096.);
    let st = tier.stats();
    assert!(
        st.guarded_entries > 5
            && st.inline_replacements == 1
            && st.inline_retired == 0
            && st.polymorphic_entries > 0
            && st.recovered_frames == 1,
        "{st:?}"
    );
}

#[test]
fn guarded_loop_restores_identity_across_nested_exit() {
    let source = "function plus(x){return x+1}
    function next(x){return plus(x)}
    function apply(h,n,b){var x=b;for(var j=0;j<n;j++)x=h(x);return x}
    for(var i=0;i<45;i++)apply(next,2,0);
    apply(next,100,2147483570)";
    let s = script(source);
    let mut tier = ftl::FtlTier::new(&s);
    assert_eq!(tier.execute_value(12000).unwrap().to_number(), 2147483670.);
    let st = tier.stats();
    assert!(st.guarded_entries > 0 && st.recovered_frames == 2, "{st:?}");
}

#[test]
fn mutable_or_observable_callback_binding_is_never_elided() {
    for body in ["h=minus;return h(x)", "return h(h)", "return h(x)+h(x)"] {
        let source = format!(
            "function plus(x){{return x+1}}function minus(x){{return x-1}}function apply(h,x){{{body}}}var a=0;for(var j=0;j<45;j++)a=apply(plus,j);a"
        );
        let s = script(&source);
        let mut tier = ftl::FtlTier::new(&s);
        assert_eq!(
            tier.execute_value(7000).unwrap(),
            script(&source).execute_interpreted_value(7000).unwrap()
        );
        assert_eq!(tier.stats().guarded_entries, 0);
    }
}

#[test]
fn repeated_overflow_retires_only_failing_signature() {
    let s = script(&format!(
        "{SIMPLE}
    for(var i=0;i<42;i++)g(i);
    for(var j=0;j<20;j++)g(2147483647);
    g(2.25)"
    ));
    let mut tier = ftl::FtlTier::new(&s);
    assert_eq!(tier.execute_value(8000).unwrap().to_number(), 6.5);
    let st = tier.stats();
    assert_eq!(
        (st.inline_retired, st.recovered_frames, st.inlined_sites),
        (1, 8, 2),
        "{st:?}"
    );
    assert!(st.resident_bytes < st.code_bytes);
}

#[test]
fn callback_replacement_before_loop_osr_rechecks_live_formal() {
    let text = "function plus(x){return x+1}function minus(x){return x-1}
    function apply(h,n,b){var x=b;for(var j=0;j<n;j++)x=h(x);return x}
    apply(plus,510,0);apply(minus,100,-2147483600)";
    let s = script(text);
    let mut tier = ftl::FtlTier::new(&s);
    assert_eq!(tier.execute_value(20000).unwrap().to_number(), -2147483700.);
    let st = tier.stats();
    assert!(
        st.inline_osr > 0 && st.guarded_entries > 0 && st.recovered_frames == 1,
        "{st:?}"
    );
}

#[test]
fn replacement_closures_throw_once_and_do_not_pin_feedback() {
    let text = format!(
        "{CALLBACK}
    var hits=0;
    function make(k){{return function(x){{hits++;throw k+x}}}}
    for(var i=0;i<43;i++)apply(plus,i);
    var a=make(7),b=make(20),s=0;
    gc();
    for(var j=0;j<5;j++){{try{{apply(a,1)}}catch(e){{s+=e}}}}
    for(var k=0;k<5;k++){{try{{apply(b,2)}}catch(e){{s+=e}}}}
    s+hits"
    );
    let s = script(&text);
    let mut tier = ftl::FtlTier::new(&s);
    assert_eq!(tier.execute_value(10000).unwrap(), int(160));
    let st = tier.stats();
    assert!(
        st.guarded_entries > 0
            && st.inline_retired == 0
            && st.inline_replacements == 2
            && st.inline_refusals == 2,
        "{st:?}"
    );
}
#[test]
fn distinct_objects_with_the_same_code_exhaust_replacement_limit() {
    let source = format!(
        "{CALLBACK}
    function make(){{return function(x){{return x+1}}}}
    for(var i=0;i<45;i++)apply(plus,i);
    var result=0;
    for(var j=0;j<10;j++)result+=apply(make(),j);result"
    );
    let s = script(&source);
    let mut tier = ftl::FtlTier::new(&s);
    assert_eq!(tier.execute_value(10000).unwrap(), int(110));
    let st = tier.stats();
    assert_eq!(
        (st.inline_retired, st.inline_replacements, st.inlined_sites),
        (1, 3, 1),
        "{st:?}"
    );
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and RUST_SHELL"]
fn bounded_inline_comparison() {
    let text = format!(
        "{CALL_LOOP}{NESTED}{CALLBACK}
    print(sum(520,4250000));
    for(var i=0;i<45;i++){{run(i);apply(plus,i)}}
    print(run(2147483647));print(run(1.25));
    print(apply(plus,3));
    for(var k=0;k<8;k++)apply(minus,k);
    print(apply(minus,-2147483648));
    print(apply(inc,0));print(apply(twice,2));
    var hits=0;
    try{{run({{valueOf(){{hits++;throw 13}}}})}}catch(e){{print(e,hits)}}
    function mul(x){{return x*0}}function zero(x){{return mul(x)}}
    for(var j=0;j<42;j++)zero(j);
    print(1/zero(-1));print(zero(Infinity));
    function fold(a,b,n,x){{var f=a;for(var m=0;m<n;m++){{if(m%2===0)f=a;else f=b;x=f(x)}}return x}}
    function repeated(x){{var y=plus(x);return y+plus(x)}}
    for(var t=0;t<45;t++){{fold(plus,minus,2,0);repeated(t)}}
    print(fold(plus,minus,131,8));
    print(fold(plus,minus,12,2147483647));
    print(fold(minus,plus,3,7));gc();
    print(fold(minus,plus,9,-2147483647));
    print(repeated(2147483647))"
    );
    let stats = bounded_compare(&text);
    let count = |key: &str| stat(&stats, key);
    assert_eq!(count("errors="), 0, "{stats}");
    assert!(
        count("inlined_sites=") >= 6
            && count("inline_entries=") >= 15
            && count("guarded_entries=") > 0,
        "{stats}"
    );
    assert!(
        count("inline_osr=") > 0 && count("inline_retired=") > 0 && count("recovered_frames=") >= 5,
        "{stats}"
    );
    for key in [
        "polymorphic_entries=",
        "selector_entries=",
        "handbacks=",
        "megamorphic=",
        "inline_bytes=",
        "inline_instructions=",
        "avoided_moves=",
        "avoided_checks=",
    ] {
        assert!(count(key) > 0, "{key} {stats}");
    }
    eprintln!("{stats}");
}

// Direct eval anywhere in a script changes the compiler's global
// binding proof. Exercise the dynamic path independently.
#[test]
#[ignore = "requires bounded NATIVE_JSC and RUST_SHELL"]
fn bounded_foreign_selector() {
    let source = format!(
        "{SELECT}
        var foreign=createGlobalObject().eval('(function(x){{return x+100}})');
        var total=0;
        for(var j=0;j<48;j++)total+=fold(plus,foreign,3,j);
        gc(); print(total);print(fold(foreign,minus,3,7))"
    );
    let stats = bounded_compare(&source);
    assert_eq!(stat(&stats, "errors="), 0);
    assert_eq!(stat(&stats, "selector_entries="), 0);
    assert!(stat(&stats, "handbacks=") > 0, "{stats}");
}

fn stat(stats: &str, key: &str) -> usize {
    stats
        .split_whitespace()
        .find_map(|s| s.strip_prefix(key))
        .unwrap()
        .parse()
        .unwrap()
}
fn bounded_compare(text: &str) -> String {
    use std::process::Command;
    let reference = Command::new("timeout")
        .arg("15s")
        .arg(std::env::var_os("NATIVE_JSC").unwrap())
        .args(["-e", text])
        .output()
        .unwrap();
    assert!(reference.status.success(), "{:?}", reference.status);
    for flags in [&[][..], &["--ftl-jit", "--ftl-jit-stats"][..]] {
        let output = Command::new(std::env::var_os("RUST_SHELL").unwrap())
            .arg(env!("CARGO_BIN_EXE_jsc"))
            .args(flags)
            .args(["-e", text])
            .output()
            .unwrap();
        let stats = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{stats}");
        assert_eq!(output.stdout, reference.stdout, "{stats}");
        if !flags.is_empty() {
            return stats.into_owned();
        }
    }
    unreachable!()
}

// One cold execution (including any promotion) followed by two executions
// of the same Script. Each bounded process executes 1800 iterations total.
fn measure(name: &str) {
    use std::time::Instant;
    let s = script(
        "function inc(x){return x+1}function next(x){return inc(x)+1}function sum(n){var s=0;for(var i=0;i<n;i++)s=next(s);return s}sum(600)",
    );
    let mut tier = match name {
        "vm" => None,
        "leaf" => Some(ftl::FtlTier::without_inlining(&s)),
        "inline" => Some(ftl::FtlTier::new(&s)),
        _ => unreachable!(),
    };
    let times = [(); 3].map(|_| {
        let start = Instant::now();
        let value = if let Some(t) = tier.as_mut() {
            t.execute_value(30000)
        } else {
            s.execute_value(30000)
        };
        let elapsed = start.elapsed().as_nanos();
        assert_eq!(value.unwrap(), int(1200));
        elapsed
    });
    let st = tier.map(|t| t.stats().clone()).unwrap_or_default();
    assert_eq!(st.errors, 0);
    if name == "inline" {
        assert_eq!(st.inline_osr, 1);
        assert!(st.inline_entries >= 3 && st.inlined_sites >= 2);
    } else {
        assert_eq!(st.inline_entries, 0);
        if name == "leaf" {
            assert!(st.native_calls > 0);
        }
    }
    eprintln!(
        "{name} ns={times:?} sites={} inline={} calls={} osr={} bytes={}",
        st.inlined_sites, st.inline_entries, st.native_calls, st.inline_osr, st.code_bytes
    );
}
#[test]
#[ignore = "bounded release comparison"]
fn measure_interpreter() {
    measure("vm")
}
#[test]
#[ignore = "bounded release comparison"]
fn measure_uninlined() {
    measure("leaf")
}
#[test]
#[ignore = "bounded release comparison"]
fn measure_inlined() {
    measure("inline")
}

#[test]
fn osr_fuel_stops_at_nested_arithmetic_before_overflow() {
    use jsc_rs::interpreter::Error;
    // Compute the exact charge up to the first overflowing add (after
    // OSR), then give both full scripts precisely that much fuel.
    let source = format!("{CALL_LOOP}sum(520,4250000)");
    let s = script(&source);
    let code = inline::compile(&s, 1, &[I, I], &ACTIVE).unwrap();
    let run = code.run(&[int(520), int(4250000)], 20000, &ACTIVE).unwrap();
    let Outcome::Exit { frames, .. } = run.outcome else {
        panic!()
    };
    let leaf = frames.last().unwrap().location;
    assert_eq!(leaf.function, 0);
    let mut fuel = run.steps;
    for inst in bytecode::instructions(&s.entry_block().bytecode().bytes) {
        fuel += 1;
        if inst.unwrap().opcode().name == "op_call" {
            break;
        }
    }
    let mut tier = ftl::FtlTier::new(&s);
    for result in [
        script(&source).execute_interpreted_value(fuel),
        tier.execute_value(fuel),
    ] {
        assert!(
            matches!(result,Err(Error::BudgetExceeded(pc)) if pc==leaf.pc),
            "{result:?}"
        );
    }
    let st = tier.stats();
    assert_eq!(st.inline_osr, 1, "{st:?}");
    assert_eq!(st.last_inline_budget, Some(leaf));
    assert_eq!(st.recovered_frames, 0);
}

#[test]
fn replaced_declaration_and_proxy_remain_observable() {
    let source = format!(
        "{CALLBACK}
        function caller(x){{return plus(x)}}
        var hits=0;
        for(var i=0;i<42;i++){{caller(i);apply(minus,i)}}
        plus=function(x){{hits++;return x-2}};
        var p=new Proxy(minus,{{apply(t,h,a){{hits++;throw a[0]}}}});
        var result=caller(10);
        try{{apply(p,27)}}catch(e){{result+=e}}
        result+hits"
    );
    let s = script(&source);
    let mut tier = ftl::FtlTier::new(&s);
    assert_eq!(tier.execute_value(9000).unwrap(), int(37));
    let st = tier.stats();
    assert!(st.guarded_entries > 0 && st.inline_retired == 1, "{st:?}");
}

#[test]
fn alternating_callbacks_reuse_without_churn() {
    let source = format!(
        "{CALLBACK}
        function twice(x){{return x*2}}
        var total=0;
        for(var i=0;i<120;i++){{
          var fn=i%3===0?plus:i%3===1?minus:twice;
          total+=apply(fn,i)
        }}total"
    );
    let s = script(&source);
    let mut tier = ftl::FtlTier::new(&s);
    assert_eq!(
        tier.execute_value(18000).unwrap(),
        script(&source).execute_interpreted_value(18000).unwrap()
    );
    let st = tier.stats();
    assert!(st.polymorphic_entries > 70, "{st:?}");
    assert_eq!(
        (
            st.inlined_sites,
            st.inline_replacements,
            st.inline_retired,
            st.inline_handbacks
        ),
        (3, 2, 0, 3),
        "{st:?}"
    );
}
#[test]
fn megamorphic_backoff_requires_stability() {
    let source = format!(
        "{CALLBACK}
        function a(x){{return x*2}} function b(x){{return x*3}}
        for(var i=0;i<50;i++)apply(plus,i);
        apply(minus,1);apply(a,1);apply(b,1);
        for(var j=0;j<60;j++)apply(j%2?a:b,j);
        var total=0;
        for(var k=0;k<19;k++)total+=apply(plus,k);total"
    );
    let s = script(&source);
    let mut tier = ftl::FtlTier::new(&s);
    assert_eq!(tier.execute_value(20000).unwrap(), int(380));
    let st = tier.stats();
    assert_eq!(
        (
            st.megamorphic_sites,
            st.inline_retries,
            st.inline_retired,
            st.inlined_sites
        ),
        (1, 1, 1, 2),
        "{st:?}"
    );
}
#[test]
fn recursive_callback_cannot_seed_a_variant() {
    let s = script(&format!(
        "{CALLBACK}for(var i=0;i<40;i++)apply(plus,i);
        var caught=0;try{{apply(apply,3)}}catch(e){{if(e instanceof TypeError)caught++}}
        caught+apply(plus,1)"
    ));
    let mut tier = ftl::FtlTier::new(&s);
    assert_eq!(tier.execute_value(6000).unwrap(), int(5));
    assert_eq!(tier.stats().recursive_refusals, 1);
    assert_eq!(tier.stats().inlined_sites, 1);
}

#[test]
fn nested_retries_drop_dead_prefix_operands() {
    let source = "function leaf(x){var dead=x-3;return x*2}
        function middle(x){var keep=x-1;return leaf(x)+keep}
        function root(x){var unused=x-7;return middle(x)-1}";
    let s = script(source);
    let f = inline::compile(&s, 2, &[I], &ACTIVE).unwrap();
    let r = f.run(&[int(1500000000)], 200, &ACTIVE).unwrap();
    let Outcome::Exit { frames, .. } = r.outcome else {
        panic!()
    };
    assert_eq!(frames.len(), 3);
    assert_eq!(
        frames
            .iter()
            .map(|f| f.locals.iter().flatten().count())
            .collect::<Vec<_>>(),
        [1, 2, 1],
        "{frames:?}"
    );
    let s = script(&format!(
        "{source}for(var i=0;i<41;i++)root(i);root(1500000000)"
    ));
    let mut tier = ftl::FtlTier::new(&s);
    assert_eq!(tier.execute_value(5000).unwrap().to_number(), 4499999998.);
    assert_eq!(tier.stats().recovered_operands, 4);
}

const SELECT: &str = "function plus(x){return x+1}function minus(x){return x-3}
    function fold(a,b,n,x){var f=a;for(var i=0;i<n;i++){if(i%2===0)f=a;else f=b;x=f(x)}return x}";
#[test]
fn selector_changes_inside_a_native_loop() {
    let text = format!("{SELECT}for(var i=0;i<45;i++)fold(plus,minus,2,0);fold(plus,minus,131,11)");
    let s = script(&text);
    let mut tier = ftl::FtlTier::new(&s);
    let expected = script(&text).execute_interpreted_value(30000).unwrap();
    assert_eq!(tier.execute_value(30000).unwrap(), expected);
    let st = tier.stats();
    assert!(st.selector_entries > 0 && st.backedges >= 131, "{st:?}");
}

#[test]
fn selector_restores_either_target_and_resumes_without_replay() {
    for (arg, child) in [("2147483647", 0), ("-2147483647", 1)] {
        let text = format!(
            "{SELECT}for(var i=0;i<43;i++)fold(plus,minus,2,0);
        fold(plus,minus,85,{arg})"
        );
        let s = script(&text);
        let mut tier = ftl::FtlTier::new(&s);
        assert_eq!(
            tier.execute_value(18000).unwrap(),
            script(&text).execute_interpreted_value(18000).unwrap()
        );
        let st = tier.stats();
        assert!(
            st.selector_entries > 0 && st.recovered_frames == 1,
            "{st:?}"
        );
        assert_eq!(st.last_inline_exit.as_ref().unwrap().1[1].function, child);
    }
}

#[test]
fn selector_osr_rechecks_both_functions() {
    let text = format!("{SELECT}fold(plus,minus,510,0);fold(minus,plus,39,-2147483647)");
    let s = script(&text);
    let mut tier = ftl::FtlTier::new(&s);
    assert_eq!(
        tier.execute_value(30000).unwrap(),
        script(&text).execute_interpreted_value(30000).unwrap()
    );
    let st = tier.stats();
    assert!(
        st.inline_osr > 0 && st.selector_entries > 0 && st.recovered_frames == 1,
        "{st:?}"
    );
}

#[test]
fn selector_nested_call_preserves_parent() {
    let text = format!(
        "{SELECT}
        function step(x){{return plus(x)}}
        for(var k=0;k<44;k++)fold(step,minus,2,0);
        gc();
        fold(step,minus,91,2147483647)"
    );
    let s = script(&text);
    let mut tier = ftl::FtlTier::new(&s);
    assert_eq!(
        tier.execute_value(18000).unwrap(),
        script(&text).execute_interpreted_value(18000).unwrap()
    );
    let st = tier.stats();
    assert!(
        st.selector_entries > 0 && st.recovered_frames == 2,
        "{st:?}"
    );
    assert_eq!(
        st.last_inline_exit
            .as_ref()
            .unwrap()
            .1
            .iter()
            .map(|at| at.function)
            .collect::<Vec<_>>(),
        [2, 3, 0]
    );
}

#[test]
fn selector_refuses_object_reads_and_mixed_definitions() {
    for body in [
        "var f=a;if(x>0)f=b;if(x>10)f=7;return f(x)",
        "var f=a;if(x>0)f=b;return f===a?f(x):x",
        "var f=a;if(x>0)f=b;return f(f)",
        "var f=a;if(x>0)f=b;return f(x)+b.length",
    ] {
        let source = format!(
            "function plus(x){{return x+1}}function minus(x){{return x-1}}
        function run(a,b,x){{{body}}}var v;
        for(var i=0;i<44;i++)v=run(plus,minus,i%3);v"
        );
        let s = script(&source);
        let mut tier = ftl::FtlTier::new(&s);
        assert_eq!(
            tier.execute_value(9500).unwrap(),
            script(&source).execute_interpreted_value(9500).unwrap()
        );
        assert_eq!(tier.stats().selector_entries, 0, "{body}");
    }
}
#[test]
fn selected_callback_survives_exit_before_call() {
    let source = "function add(x){return x+3}function sub(x){return x-1}
        function fold(a,b,n,x){var f=a;for(var i=0;i<n;i++){if(i===2)f=b;x=x+10;x=f(x)}return x}
        for(var j=0;j<45;j++)fold(add,sub,1,3);
        fold(add,sub,9,2147483618)";
    let s = script(source);
    let mut tier = ftl::FtlTier::new(&s);
    assert_eq!(
        tier.execute_value(10000).unwrap(),
        script(source).execute_interpreted_value(10000).unwrap()
    );
    let st = tier.stats();
    assert!(
        st.selector_entries > 0 && st.last_inline_exit.as_ref().unwrap().1.len() == 1,
        "{st:?}"
    );
}

#[test]
fn selector_both_paths_charge_original_pcs() {
    use jsc_rs::interpreter::Error;
    // Warm the script's headers once. Each new realm then has to
    // observe its own pair before native entry on the second call.
    let source = format!("{SELECT}fold(plus,minus,0,1);fold(plus,minus,2,7)");
    let s = script(&source);
    let reference = script(&source);
    for _ in 0..36 {
        s.execute_value(500).unwrap();
    }
    let mut reached = false;
    let mut charged = false;
    for fuel in 0..125 {
        let mut tier = ftl::FtlTier::new(&s);
        match (
            tier.execute_value(fuel),
            reference.execute_interpreted_value(fuel),
        ) {
            (Ok(a), Ok(b)) => {
                assert_eq!(a, b);
                reached = true;
            }
            (Err(Error::BudgetExceeded(a)), Err(Error::BudgetExceeded(b))) => {
                assert_eq!(a, b, "fuel {fuel}")
            }
            pair => panic!("fuel {fuel} {pair:?}"),
        }
        charged |= tier.stats().last_inline_budget.is_some();
    }
    assert!(reached && charged);
}

#[test]
fn inline_args_and_return_payloads_use_guarded_registers() {
    for rep in [I, D] {
        let s = script(NESTED);
        let fast = inline::compile(&s, 2, &[rep], &ACTIVE).unwrap();
        let control = inline::compile_control(&s, 2, &[rep], &ACTIVE).unwrap();
        let (inputs, stores) = fast.avoided_moves();
        assert!(inputs > 0 && stores > 0, "{rep:?} {inputs} {stores}");
        assert!(fast.instruction_count() < control.instruction_count());
        assert!(fast.code_size() < control.code_size());
        for x in [
            int(0),
            int(2147483647),
            int(-1073741825),
            number(-0.),
            number(f64::NAN),
            number(f64::INFINITY),
            number(2.5),
        ] {
            for fuel in [0, 1, 8, 11, 15, 24, 80] {
                let a = fast.run(std::slice::from_ref(&x), fuel, &ACTIVE).unwrap();
                let b = control
                    .run(std::slice::from_ref(&x), fuel, &ACTIVE)
                    .unwrap();
                assert_eq!(a, b);
            }
        }
    }
}

#[test]
fn repeated_checked_operations_keep_the_first_retry() {
    for (op, value) in [("+", 1), ("-", 1), ("*", 2)] {
        let text = format!(
            "function step(x){{return x{op}{value}}}function run(x){{var t=step(x);return t+step(x)}}"
        );
        let s = script(&text);
        let fast = inline::compile(&s, 1, &[I], &ACTIVE).unwrap();
        let control = inline::compile_control(&s, 1, &[I], &ACTIVE).unwrap();
        assert_eq!(fast.avoided_checks(), 1, "{text}");
        assert!(fast.code_size() < control.code_size());
        for x in [i32::MIN, i32::MAX, -1073741825, -1, 0, 17, 1073741824] {
            for fuel in 0..29 {
                let a = fast.run(&[int(x)], fuel, &ACTIVE).unwrap();
                let b = control.run(&[int(x)], fuel, &ACTIVE).unwrap();
                assert_eq!(a, b, "{text} {x} {fuel}");
            }
        }
    }
}

#[test]
fn neutral_checks_do_not_erase_negative_zero_or_redefinitions() {
    for body in [
        "return (x+0)*1",
        "return x-0",
        "return x*(-1)",
        "return -x",
        "return x*x",
    ] {
        let text = format!(
            "function step(x){{{body}}}function run(x){{var y=step(x);x=x+1;return y+step(x)}}"
        );
        let s = script(&text);
        for rep in [I, D] {
            let fast = inline::compile(&s, 1, &[rep], &ACTIVE).unwrap();
            let control = inline::compile_control(&s, 1, &[rep], &ACTIVE).unwrap();
            if rep == D {
                // The negative literal is itself an Int32 subtraction
                // in each expansion, even for a Double multiplicand.
                assert_eq!(
                    fast.avoided_checks(),
                    usize::from(body == "return x*(-1)"),
                    "{body}"
                );
            } else if body.contains('0') {
                assert!(fast.avoided_checks() >= 2);
            }
            for x in [
                int(0),
                int(-1),
                int(i32::MIN),
                int(i32::MAX),
                int(55),
                number(-0.),
                number(f64::NAN),
                number(f64::INFINITY),
            ] {
                let args = [x];
                assert_eq!(
                    fast.run(&args, 100, &ACTIVE).unwrap(),
                    control.run(&args, 100, &ACTIVE).unwrap(),
                    "{text}"
                );
            }
        }
    }
}

#[test]
fn checked_reuse_respects_zero_trip_loops_and_branch_dominance() {
    let source = "function step(x){return x+1}
        function run(n,x){for(var i=0;i<n;i++)x=step(x)+step(x);return x}
        function choose(n,x){var s=0;if(n<0)s=step(x);else s=step(x);return s}";
    let s = script(source);
    for index in [1, 2] {
        let fast = inline::compile(&s, index, &[I, I], &ACTIVE).unwrap();
        let control = inline::compile_control(&s, index, &[I, I], &ACTIVE).unwrap();
        assert_eq!(fast.avoided_checks(), usize::from(index == 1));
        for (n, x) in [(0, i32::MAX), (1, i32::MAX), (2, 1), (37, 0), (-1, 3)] {
            for fuel in [9, 43, 81, 153, 2000] {
                let args = [int(n), int(x)];
                assert_eq!(
                    fast.run(&args, fuel, &ACTIVE).unwrap(),
                    control.run(&args, fuel, &ACTIVE).unwrap()
                );
            }
        }
    }
}

#[test]
fn realm_epochs_retire_guards_without_cross_run_megamorphism() {
    let source = format!("{CALLBACK}var t=0;for(var i=0;i<50;i++)t+=apply(i%2?plus:minus,i);t");
    let s = script(&source);
    let mut tier = ftl::FtlTier::new(&s);
    for run in 0..4 {
        assert_eq!(tier.execute_value(8000).unwrap(), int(2450));
        let st = tier.stats();
        assert_eq!(st.inline_retired, 2 * run);
        assert_eq!(st.megamorphic_sites, 0);
        assert_eq!(st.inline_handbacks, 2 * (run + 1));
        assert_eq!(
            st.guarded_attempts,
            st.guarded_entries + st.inline_handbacks
        );
        assert_eq!(
            st.code_bytes - st.resident_bytes,
            st.inline_bytes / (run + 1) * run
        );
    }
}

#[test]
fn invalid_targets_cannot_rearm_churning_code() {
    let source = format!(
        "{CALLBACK}
        var p=new Proxy(plus,{{}});
        for(var i=0;i<44;i++)apply(plus,i);
        for(var j=0;j<18;j++){{apply(p,j);apply(plus,j);apply(plus,j)}}
        apply(plus,10)"
    );
    let s = script(&source);
    let mut tier = ftl::FtlTier::new(&s);
    assert_eq!(tier.execute_value(9000).unwrap(), int(22));
    let st = tier.stats();
    assert_eq!(
        (st.inlined_sites, st.inline_retired, st.inline_retries),
        (1, 1, 0),
        "{st:?}"
    );
}

#[test]
fn cross_call_code_size_control() {
    let s = script("function step(x){return x+1}function run(x){var t=step(x);return t+step(x)}");
    let a = inline::compile_control(&s, 1, &[I], &ACTIVE).unwrap();
    let b = inline::compile(&s, 1, &[I], &ACTIVE).unwrap();
    assert!(b.code_size() < a.code_size());
    assert!(b.instruction_count() < a.instruction_count());
    assert_eq!(b.avoided_checks(), 1);
    eprintln!(
        "cross-call bytes {} -> {}, instructions {} -> {}, avoided input copies/stores {:?}, checks {}",
        a.code_size(),
        b.code_size(),
        a.instruction_count(),
        b.instruction_count(),
        b.avoided_moves(),
        b.avoided_checks()
    );
}
