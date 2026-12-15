// SPDX-License-Identifier: BSD-3-Clause
#![cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[path = "ftl/doubles.rs"]
mod doubles;
#[path = "ftl/host.rs"]
mod host;
#[path = "ftl/live.rs"]
mod live;
#[path = "ftl/osr.rs"]
mod osr;
#[path = "ftl/polling.rs"]
mod polling;
#[path = "ftl/versions.rs"]
mod versions;
use jsc_rs::{
    compiler::{Script, compile},
    ftl::{
        self, Completion, Execution, NativeError, NativeFunction, Outcome,
        Rep::{self, Boolean as B, Int32 as I},
        Scalar,
    },
    interpreter::RuntimeValue,
    values::ValueBits,
};
use std::sync::atomic::AtomicBool;
static ACTIVE: AtomicBool = AtomicBool::new(false);
fn script(s: &str) -> Script {
    compile(&s.encode_utf16().collect::<Vec<_>>()).unwrap()
}
fn int(x: i32) -> RuntimeValue {
    RuntimeValue::Scalar(ValueBits::from_i32(x))
}
fn boolean(x: bool) -> RuntimeValue {
    RuntimeValue::Scalar(ValueBits::from_bool(x))
}
fn function(body: &str, reps: &[Rep]) -> NativeFunction {
    let s = script(&format!("function f(a,b){{{body}}}"));
    let code = ftl::compile_function(&s, 0, reps, &ACTIVE).unwrap();
    assert!(code.code_size() > 0);
    assert_eq!(code.index(), 0);
    code
}
fn compare(code: &NativeFunction, args: [i32; 2]) -> ftl::NativeRun {
    let ir = code.lowered();
    let source = ir.eval_dfg(&args, 2048).unwrap();
    let evaluated = ir.eval_b3(&args, 4096).unwrap();
    assert_eq!(source, evaluated);
    let args: Vec<_> = args
        .into_iter()
        .zip(ir.signature())
        .map(|(x, rep)| if *rep == I { int(x) } else { boolean(x != 0) })
        .collect();
    let model = ir
        .enter(&args, &mut ftl::Budget::new(4096, &ACTIVE))
        .unwrap();
    let native = code.run(&args, 512, &ACTIVE).unwrap();
    assert!(native.entries > 0);
    assert_eq!(native.steps + native.remaining, 512);
    match (&native.completion, model, source) {
        (Completion::Return(x), Execution::Return(y), Outcome::Return(z)) => {
            assert_eq!(*x, y);
            assert_eq!(*x, z)
        }
        (Completion::Exit(x), Execution::Exit(y), Outcome::Exit { frame, .. }) => {
            assert_eq!(*x, y);
            assert_eq!(x.frame(), frame)
        }
        other => panic!("{other:?}"),
    }
    native
}
#[test]
fn native_integer_values_and_checks() {
    for op in [
        "+", "-", "*", "/", "%", "<<", ">>", ">>>", "|", "&", "^", "<", "<=", ">", ">=", "===",
        "!==", "==", "!=",
    ] {
        let code = function(&format!("return a{op}b"), &[I, I]);
        for pair in [
            [17, 3],
            [0, -3],
            [-7, 0],
            [i32::MIN, -1],
            [i32::MAX, 1],
            [0, 0],
            [-5, 33],
            [12, -2],
        ] {
            compare(&code, pair);
        }
    }
    for op in ["-", "!", "~"] {
        let code = function(&format!("return {op}a"), &[I, I]);
        for x in [0, 1, -2, i32::MIN] {
            compare(&code, [x, 0]);
        }
    }
}
#[test]
fn native_entry_guards_and_boxing() {
    let code = function("return a!==b", &[B, B]);
    for pair in [[1, 0], [1, 1], [0, 0]] {
        compare(&code, pair);
    }
    let run = code.run(&[int(1), boolean(true)], 100, &ACTIVE).unwrap();
    assert_eq!(
        (run.entries, run.steps, run.completion),
        (1, 0, Completion::Guard(0))
    );
    let code = function("return a+b", &[I, I]);
    for bad in [
        boolean(false),
        RuntimeValue::String(vec![49].into()),
        RuntimeValue::Scalar(ValueBits::from_number(-0.0).unwrap()),
        RuntimeValue::Scalar(ValueBits::from_raw(u64::MAX)),
    ] {
        let run = code.run(&[int(4), bad], 100, &ACTIVE).unwrap();
        assert_eq!(
            (run.entries, run.remaining, run.completion),
            (1, 100, Completion::Guard(1))
        );
    }
    assert!(matches!(
        code.run(&[int(4)], 1, &ACTIVE),
        Err(NativeError::Arity)
    ));
}
#[test]
fn native_precise_budget_and_boxed_exit() {
    let s = script("function f(a,b){let c=a<b;let d=a+1;return d*b}");
    let code = ftl::compile_function(&s, 0, &[I, I], &ACTIVE).unwrap();
    // Only the first return is reachable. Do not charge the implicit
    // return emitted after the explicit one.
    let cfg = jsc_rs::dfg::build_cfg(&s.function_block(0).unwrap()).unwrap();
    assert_eq!(cfg.blocks[0].terminator, "op_ret");
    let pcs = &cfg.blocks[0].instruction_offsets;
    for (fuel, &pc) in pcs.iter().enumerate() {
        let run = code.run(&[int(1), int(4)], fuel, &ACTIVE).unwrap();
        assert_eq!(
            (run.steps, run.remaining, run.completion),
            (fuel, 0, Completion::Budget { pc })
        );
    }
    let ok = compare(&code, [1, 4]);
    assert_eq!(ok.steps, pcs.len());
    assert_eq!(ok.completion, Completion::Return(Scalar::Int32(8)));
    let run = compare(&code, [1, i32::MAX]);
    let Completion::Exit(snapshot) = run.completion else {
        panic!()
    };
    assert_eq!(snapshot.site().origin.offset, pcs[run.steps]);
    assert!(
        snapshot
            .frame()
            .locals
            .contains(&Some(Scalar::Boolean(true)))
    );
    assert_eq!(
        snapshot.register(jsc_rs::baseline::VirtualRegister::Argument(7)),
        Some(ValueBits::from_i32(i32::MAX))
    );
    let cancelled = code
        .run(&[int(1), int(2)], 100, &AtomicBool::new(true))
        .unwrap();
    assert_eq!(
        (cancelled.entries, cancelled.remaining, cancelled.completion),
        (0, 100, Completion::Cancelled)
    );
}
#[test]
fn refuse_effectful_functions_at_compile_time() {
    for source in [
        "function f(a){return a.x}",
        "function f(a){print(a);return 2}",
        "function f(a){return eval('a')}",
        "function f(a){try{return a}catch(e){return 1}}",
        "async function f(a){return a}",
        "function f(a){return null}",
    ] {
        let s = script(source);
        assert!(
            ftl::compile_function(&s, 0, &[I], &ACTIVE).is_err(),
            "{source}"
        );
    }
}

#[test]
fn native_diamonds_and_parallel_transfers() {
    let d = function("let x=a;if(b){x=!a}return x", &[B, B]);
    for pair in [[0, 1], [0, 0], [1, 0], [1, 1]] {
        let r = compare(&d, pair);
        assert_eq!(
            r.completion,
            Completion::Return(Scalar::Boolean(pair[0] != pair[1]))
        );
        assert_eq!(r.backedges, 0);
    }
    let swap = function(
        "let x=1;let y=b;let t=0;let i=0;while(i<a){t=x;x=y;y=t;i=i+1}return x-y",
        &[I, I],
    );
    for (i, n) in [(0, -5), (1, 5), (2, -5), (5, 5)] {
        let r = compare(&swap, [i, 6]);
        assert_eq!(r.completion, Completion::Return(Scalar::Int32(n)));
        assert_eq!((r.entries, r.backedges), (1, i as usize));
    }
    let nested = function(
        "let i=0;let s=0;while(i<a){if(i<b){s=s+i}else{s=s-1}i=i+1}return s",
        &[I, I],
    );
    for pair in [[0, 1], [4, 4], [3, 0], [6, 3]] {
        compare(&nested, pair);
    }
}
#[test]
fn native_loop_exit_and_interrupt() {
    let code = function("let s=0;let i=0;while(i<a){s=s+b;i=i+1}return s", &[I, I]);
    let ok = compare(&code, [4, 5]);
    assert_eq!(ok.completion, Completion::Return(Scalar::Int32(20)));
    assert_eq!(ok.backedges, 4);
    let run = compare(&code, [3, i32::MAX]);
    let Completion::Exit(snapshot) = run.completion else {
        panic!()
    };
    assert_eq!(run.backedges, 1);
    assert!(
        snapshot
            .frame()
            .locals
            .contains(&Some(Scalar::Int32(i32::MAX)))
    );
    assert!(snapshot.frame().locals.contains(&Some(Scalar::Int32(1))));
    let mut polls = 0;
    let interrupted = code
        .run_with_poll(&[int(5), int(1)], 200, || {
            polls += 1;
            polls == 3
        })
        .unwrap();
    assert_eq!(
        (
            interrupted.entries,
            interrupted.backedges,
            interrupted.completion
        ),
        (2, 2, Completion::Cancelled)
    );
    assert!(interrupted.remaining < 200 && interrupted.remaining > 0);
    let limited = code
        .run(&[int(5), int(1)], interrupted.steps, &ACTIVE)
        .unwrap();
    assert!(matches!(limited.completion, Completion::Budget { .. }));
    assert_eq!((limited.backedges, limited.remaining), (2, 0));
    let forever = function("let x=0;while(a){x=x+b}return x", &[B, I]);
    let r = forever.run(&[boolean(true), int(1)], 60, &ACTIVE).unwrap();
    assert!(matches!(r.completion, Completion::Budget { .. }));
    assert_eq!(r.steps, 60);
    assert!(r.backedges > 1);
}

fn hot(source: &str) -> (RuntimeValue, ftl::Stats) {
    let expected = script(source).execute_interpreted_value(50000).unwrap();
    let s = script(source);
    let mut tier = ftl::FtlTier::new(&s);
    let value = tier.execute_value(50000).unwrap();
    assert_eq!(value, expected);
    let stats = tier.stats();
    assert_eq!(stats.errors, 0);
    assert_eq!(stats.native_calls, stats.machine_entries);
    assert_eq!(
        stats.native_calls,
        stats.native_returns + stats.guards + stats.exits
    );
    (value, stats.clone())
}
#[test]
fn dispatch_hot_functions_only() {
    let (_, cold) = hot("function f(a){return a+1}f(5)");
    assert_eq!(cold, ftl::Stats::default());
    let (result, stats) = hot(
        "function f(n,b){let i=0;let s=0;while(i<n){s=s+b;i=i+1}return s}let total=0;for(var i=0;i<64;i++)total=total+f(3,2);total",
    );
    assert_eq!(result, int(384));
    assert_eq!(stats.compiled, 1);
    assert!(stats.native_returns > 0 && stats.code_bytes > 0 && stats.native_steps > 0);
    assert_eq!(stats.backedges, stats.native_returns * 3);
    let (result, stats) = hot(
        "function f(a,b){if(a)return b;return b-1}let n=0;for(var i=0;i<64;i++)n=n+f(i<30,3);n",
    );
    assert_eq!(result, int(158));
    assert!(stats.native_returns > 0);
}
#[test]
fn deopt_and_type_change_resume_the_interpreter() {
    let (result, stats) = hot(
        "function f(a,b){let i=0;let s=0;while(i<a){s=s+b;i=i+1}return s}for(var k=0;k<64;k++)f(2,2);f(3,2147483647)",
    );
    assert_eq!(result.to_number(), 6442450941.0);
    assert_eq!(stats.exits, 1);
    assert_eq!(stats.last_exit.unwrap().1.reason, ftl::Reason::Overflow);
    let (result, stats) = hot(
        "function f(a,b){return a+b}for(var i=0;i<64;i++)f(1,2);let count=0;let o={valueOf(){count=count+1;return 8}};f(o,2)+count",
    );
    assert_eq!(result, int(11));
    assert_eq!(stats.guards, 1);
    let (result, stats) = hot("function f(a,b){return a/b}for(var i=0;i<64;i++)f(6,2);f(1,2)");
    assert_eq!(result.to_number(), 0.5);
    assert_eq!(stats.last_exit.unwrap().1.reason, ftl::Reason::Inexact);
}
#[test]
fn refuse_whole_function_before_effects() {
    let s = script("function f(a){print(a);return a+1}for(var i=0;i<64;i++)f(i);0");
    let mut tier = ftl::FtlTier::new(&s);
    let mut prints = Vec::new();
    tier.execute_with_output(50000, |args| prints.push(args[0].clone()))
        .unwrap();
    assert_eq!(prints, (0..64).map(int).collect::<Vec<_>>());
    assert_eq!(tier.stats().machine_entries, 0);
    assert_eq!(tier.stats().refused, 1);
    assert!(tier.refusal(0).is_some());
}
