// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::{
    interpreter::{Error, RuntimeValue},
    modules::{self, Evaluation, HostValue, PendingEvaluation, TurnError},
};
use std::collections::HashMap;

fn session(files: &[(&str, &str)], instructions: usize, jobs: usize) -> PendingEvaluation {
    let files: HashMap<_, _> = files.iter().copied().collect();
    modules::link("main", &files)
        .unwrap()
        .compile_async()
        .unwrap()
        .into_evaluation(instructions, jobs)
        .unwrap()
}

fn export(state: Evaluation, name: &str) -> RuntimeValue {
    let Evaluation::Fulfilled(RuntimeValue::Object(ns)) = state else {
        panic!("{state:?}")
    };
    ns.get(&name.encode_utf16().collect::<Vec<_>>()).unwrap()
}

#[test]
fn checkpoints_preserve_frames_and_never_replay_work() {
    let vm = session(
        &[
            (
                "main",
                "import {x} from './dep'; print('main'); export const value=await x()",
            ),
            (
                "dep",
                "let n=40; print('dep'); await 0; fullGC(); print('resume'); export function x(){return ++n}",
            ),
        ],
        100_000,
        64,
    );
    let mut out = Vec::new();
    let mut turn = vm
        .resume_with_output(0, |args| out.push(args[0].to_string()))
        .unwrap();
    assert_eq!(out, ["dep"]);
    assert!(turn.runnable && matches!(turn.evaluation, Evaluation::Pending));
    assert_eq!(turn.jobs, 0);
    let mut count = 0;
    while turn.runnable && count < 32 {
        let old = turn;
        turn = vm
            .resume_with_output(1, |args| out.push(args[0].to_string()))
            .unwrap();
        assert_eq!(turn.jobs, 1);
        assert_eq!(old.remaining_jobs, turn.remaining_jobs + 1);
        assert!(turn.remaining_instructions < old.remaining_instructions);
        count += 1;
    }
    assert!(count >= 2 && !turn.runnable);
    assert_eq!(export(turn.evaluation, "value").to_string(), "41");
    assert_eq!(out, ["dep", "resume", "main"]);
    assert!(matches!(vm.resume(1), Err(TurnError::Closed)));
}

#[test]
fn cancellation_and_same_handle_reentry() {
    let vm = session(&[("main", "print(1);await 0;print(2)")], 100_000, 64);
    let mut called = false;
    let turn = vm
        .resume_with_output(0, |_| {
            assert!(!called);
            called = true;
            assert!(matches!(vm.resume(1), Err(TurnError::Busy)));
            assert!(matches!(vm.cancel(), Err(TurnError::Busy)));
        })
        .unwrap();
    assert!(called && turn.runnable);
    assert!(vm.cancel().unwrap());
    assert!(!vm.cancel().unwrap());
    assert!(matches!(vm.resume(1), Err(TurnError::Closed)));
}

#[test]
fn lifetime_limits_and_callback_failures_close_the_session() {
    let files = [("main", "await 0; await 0; await 0")];
    let vm = session(&files, 100_000, 1);
    assert!(matches!(vm.resume(3), Err(TurnError::JobLimit)));
    assert!(matches!(vm.resume(1), Err(TurnError::Closed)));
    let vm = session(&files, 1, 10);
    assert!(matches!(
        vm.resume(1),
        Err(TurnError::Engine(Error::BudgetExceeded(_)))
    ));
    let vm = session(&[("main", "print(1);await 0")], 1000, 64);
    assert!(matches!(
        vm.resume_with_output_result(1, |_| Err(Error::Quit)),
        Err(TurnError::Engine(Error::Quit))
    ));
    assert!(matches!(vm.resume(1), Err(TurnError::Closed)));
}

#[test]
fn host_thenables_resume_with_the_original_lexical_frames() {
    let vm = session(
        &[(
            "main",
            r#"
        const gate = globalThis.ready; delete globalThis.ready;
        function capture(n) {
            return {get then(){ print("get"); return function(ok, bad) {
                fullGC(); print("call"); ok(++n); bad("late"); throw 0
            }}}
        }
        globalThis.input = capture(40);
        const n = await gate;
        print(n);
        export const value = n + await globalThis.more;
    "#,
        )],
        200_000,
        64,
    );
    for name in ["ready", "more"] {
        vm.install_promise(name).unwrap();
    }
    for name in ["", "ready", "Object"] {
        assert!(matches!(
            vm.install_promise(name),
            Err(TurnError::InvalidInput)
        ));
    }
    let mut out = vec![];
    let mut run = |limit| {
        vm.resume_with_output(limit, |a| out.push(a[0].to_string()))
            .unwrap()
    };
    let turn = run(10);
    assert_eq!(turn.pending_host, 2);
    assert!(!turn.runnable);
    assert!(matches!(
        vm.install_promise("late"),
        Err(TurnError::InvalidInput)
    ));
    vm.collect_garbage().unwrap();
    vm.resolve("ready", HostValue::GlobalData("input")).unwrap();
    assert!(matches!(
        vm.reject("ready", HostValue::Null),
        Err(TurnError::InvalidInput)
    ));
    vm.collect_garbage().unwrap();
    let first = run(1);
    assert_eq!(first.jobs, 1);
    assert!(first.runnable);
    vm.collect_garbage().unwrap();
    let second = run(3);
    assert!(!second.runnable);
    assert_eq!(second.pending_host, 1);
    vm.resolve("more", HostValue::Number(1.)).unwrap();
    vm.collect_garbage().unwrap();
    assert_eq!(export(run(10).evaluation, "value").to_string(), "42");
    assert_eq!(out, ["get", "call", "41"]);
}

#[test]
fn host_rejection_does_not_assimilate_and_preserves_identity() {
    let vm = session(
        &[(
            "main",
            r#"
        Object.defineProperty(globalThis,"bad",{get(){throw 1}});
        const original = globalThis.err = {get then(){throw 2}};
        try { await globalThis.stop } catch (e) {
            await 0;
            if(e!==original) throw 3;
            throw e
        } finally { print("finally") }
    "#,
        )],
        200_000,
        32,
    );
    vm.install_promise("stop").unwrap();
    assert!(matches!(
        vm.resume(10).unwrap().evaluation,
        Evaluation::Pending
    ));
    assert!(matches!(
        vm.reject("stop", HostValue::GlobalData("bad")),
        Err(TurnError::InvalidInput)
    ));
    vm.reject("stop", HostValue::GlobalData("err")).unwrap();
    assert!(vm.resume(2).unwrap().runnable);
    vm.collect_garbage().unwrap();
    let mut out = vec![];
    let turn = vm
        .resume_with_output(10, |a| out.push(a[0].to_string()))
        .unwrap();
    assert!(matches!(
        turn.evaluation,
        Evaluation::Rejected(RuntimeValue::Object(_))
    ));
    assert_eq!(out, ["finally"]);
}

#[test]
fn detached_work_survives_entry_fulfillment_and_retains_the_job_limit() {
    let vm = session(
        &[(
            "main",
            "globalThis.later.then(x=>print(x));export const value=5",
        )],
        100_000,
        2,
    );
    vm.install_promise("later").unwrap();
    let early = vm.resume(5).unwrap();
    assert_eq!(early.pending_host, 1);
    let Evaluation::Fulfilled(first) = early.evaluation else {
        panic!()
    };
    vm.resolve("later", HostValue::Text("done")).unwrap();
    vm.collect_garbage().unwrap();
    let mut out = vec![];
    let turn = vm
        .resume_with_output(10, |a| out.push(a[0].to_string()))
        .unwrap();
    let Evaluation::Fulfilled(last) = turn.evaluation else {
        panic!()
    };
    assert_eq!(first, last);
    assert_eq!(out, ["done"]);
    assert_eq!(turn.remaining_jobs, 0);
}

#[test]
fn classify_only_proven_module_wait_cycles() {
    use modules::Waiting;
    for (files, expected) in [
        (
            vec![("main", "await import('./main')")],
            Waiting::DependencyCycle,
        ),
        (
            vec![("main", "import './b'"), ("b", "await import('./main')")],
            Waiting::DependencyCycle,
        ),
        (
            vec![
                ("main", "await import('./b')"),
                ("b", "await import('./main')"),
            ],
            Waiting::DependencyCycle,
        ),
        (
            vec![("main", "await new Promise(()=>{})")],
            Waiting::Quiescent,
        ),
        (
            vec![
                ("main", "import './b'; await 1"),
                ("b", "import './main'; await new Promise(()=>{})"),
            ],
            Waiting::Quiescent,
        ),
    ] {
        let vm = session(&files, 100_000, 32);
        let first = vm.resume(32).unwrap();
        assert_eq!(first.waiting, Some(expected), "{files:?}");
        vm.collect_garbage().unwrap();
        assert_eq!(vm.resume(0).unwrap().waiting, Some(expected));
        assert!(vm.cancel().unwrap());
    }
    let vm = session(
        &[
            ("main", "import './b'; export const value=42"),
            ("b", "import './main'; await globalThis.go"),
        ],
        100_000,
        32,
    );
    vm.install_promise("go").unwrap();
    assert_eq!(vm.resume(32).unwrap().waiting, Some(Waiting::Host));
    vm.resolve("go", HostValue::Undefined).unwrap();
    assert_eq!(
        export(vm.resume(32).unwrap().evaluation, "value").to_string(),
        "42"
    );
}

#[test]
fn concurrent_imports_keep_the_same_module_and_failure_across_turns() {
    let vm = session(
        &[
            (
                "main",
                r#"
        const a=import("./dep"), b=import("./dep");
        const x=await a, y=await b;
        if (a===b || x!==y || x!==await import("./dep")) throw 1;
        const fail=()=>import("./bad").catch(e=>e);
        const p=fail(), q=fail();
        const e=await p;
        if (e!==await q || e!==await fail() || e!==x.token) throw 2;
        export const value=x.f()
    "#,
            ),
            (
                "dep",
                "print('dep');let n=await globalThis.start;export const token={}; export function f(){return ++n}",
            ),
            (
                "bad",
                "import {token} from './dep';print('bad');await globalThis.finish;throw token",
            ),
        ],
        300_000,
        128,
    );
    for name in ["start", "finish"] {
        vm.install_promise(name).unwrap();
    }
    let mut out = Vec::new();
    let mut drain = || {
        for _ in 0..64 {
            let t = vm
                .resume_with_output(1, |a| out.push(a[0].to_string()))
                .unwrap();
            if !t.runnable {
                return t.evaluation;
            }
            vm.collect_garbage().unwrap();
        }
        panic!("did not reach checkpoint")
    };
    assert!(matches!(drain(), Evaluation::Pending));
    vm.resolve("start", HostValue::Number(41.)).unwrap();
    assert!(matches!(drain(), Evaluation::Pending));
    vm.resolve("finish", HostValue::Null).unwrap();
    assert_eq!(export(drain(), "value").to_string(), "42");
    assert_eq!(out, ["dep", "bad"]);
}

#[test]
fn rejection_notifications_follow_queue_exhaustion_not_quota() {
    use jsc_rs::jobs::RejectionOperation::{Handle, Reject};
    use modules::RejectionKind::{Tracker, Unhandled};
    let vm = session(
        &[(
            "main",
            r#"
        const early=Promise.reject("early");
        const late=Promise.reject({code:42});
        Promise.resolve().then(()=>early.catch(()=>{}));
        await globalThis.gate;
        late.catch(e=>print(e.code));
        late.catch(()=>{});
    "#,
        )],
        100_000,
        64,
    );
    vm.install_promise("gate").unwrap();
    let start = vm.resume(0).unwrap();
    let kinds = |t: &modules::Turn| t.rejections.iter().map(|e| e.kind).collect::<Vec<_>>();
    assert_eq!(kinds(&start), [Tracker(Reject), Tracker(Reject)]);
    vm.collect_garbage().unwrap();
    let early = vm.resume(1).unwrap();
    assert_eq!(kinds(&early), [Tracker(Handle)]);
    assert_eq!(early.rejections[0].promise, start.rejections[0].promise);
    let end = vm.resume(12).unwrap();
    assert_eq!(kinds(&end), [Unhandled]);
    assert_eq!(end.rejections[0].promise, start.rejections[1].promise);
    assert!(vm.resume(0).unwrap().rejections.is_empty());
    vm.resolve("gate", HostValue::Undefined).unwrap();
    vm.collect_garbage().unwrap();
    let mut out = vec![];
    let last = vm
        .resume_with_output(12, |a| out.push(a[0].to_string()))
        .unwrap();
    assert_eq!(kinds(&last), [Tracker(Handle)]);
    assert_eq!(last.rejections[0].reason, start.rejections[1].reason);
    assert_eq!(out, ["42"]);
}

#[test]
fn graph_capability_is_observed_even_on_rejection() {
    let vm = session(&[("main", "await globalThis.gate")], 100_000, 32);
    vm.install_promise("gate").unwrap();
    vm.resume(5).unwrap();
    vm.reject("gate", HostValue::Text("stop")).unwrap();
    let t = vm.resume(10).unwrap();
    assert!(matches!(t.evaluation, Evaluation::Rejected(_)));
    assert!(t.rejections.is_empty(), "{:?}", t.rejections);
}

#[test]
fn synchronous_producers_cannot_overfill_a_bounded_session() {
    let vm = session(
        &[(
            "main",
            "Promise.resolve().then(()=>1);Promise.resolve().then(()=>2);print('late')",
        )],
        100_000,
        1,
    );
    assert!(matches!(
        vm.resume_with_output(0, |_| panic!("past limit")),
        Err(TurnError::JobLimit)
    ));
    assert!(matches!(vm.resume(1), Err(TurnError::Closed)));
    let vm = session(
        &[(
            "main",
            "await 0; Promise.resolve().then(()=>1);drainMicrotasks()",
        )],
        100_000,
        16,
    );
    assert!(matches!(
        vm.resume(1),
        Err(TurnError::Engine(Error::Unsupported {
            opcode: "nested module checkpoint",
            ..
        }))
    ));
}

#[test]
fn collect_between_turns_keeps_cleanup_behind_the_job_boundary() {
    let vm = session(
        &[(
            "main",
            r#"
        globalThis.registry=new FinalizationRegistry(v=>{
            print(v);Promise.resolve().then(()=>print("reaction"))
        });
        function add(){ globalThis.registry.register({}, "cleanup") }
        add(); await globalThis.ready; print("resumed")
    "#,
        )],
        200_000,
        32,
    );
    vm.install_promise("ready").unwrap();
    assert!(!vm.resume(1).unwrap().runnable);
    vm.collect_garbage().unwrap();
    let zero = vm
        .resume_with_output(0, |_| panic!("early cleanup"))
        .unwrap();
    assert!(zero.runnable);
    let mut out = Vec::new();
    let a = vm
        .resume_with_output(1, |args| out.push(args[0].to_string()))
        .unwrap();
    assert_eq!(a.jobs, 1);
    assert_eq!(out, ["cleanup"]);
    vm.resolve("ready", HostValue::Bool(true)).unwrap();
    let b = vm
        .resume_with_output(10, |args| out.push(args[0].to_string()))
        .unwrap();
    assert!(matches!(b.evaluation, Evaluation::Fulfilled(_)));
    assert_eq!(out, ["cleanup", "reaction", "resumed"]);
}

const CLOSING: &str = r#"
    const iterable = {
        [Symbol.asyncIterator]() { return this },
        next() { print("next"); return {done:false, value:7} },
        return() { print("close"); return globalThis.gate }
    };
    try {
        for await (const n of iterable) { print(n); break }
    } catch(e) { print(e) } finally { print("finally") }
    print("end")
"#;

const ABRUPT: &str = r#"
    const iterable = {
        [Symbol.asyncIterator]() { return this },
        next() { return {done:false, value:1} },
        return() { print("close"); return globalThis.gate }
    };
    try {
        for await (const n of iterable) { throw "body" }
    } catch(e) { print(e) } finally { print("finally") }
"#;

const REALM: &str = r#"
    const other = createGlobalObject();
    other.gate = globalThis.gate;
    const pending = other.eval("(async function snapshot(){ const err=new Error('old'); const trace=err.stack; await globalThis.gate; return [err,trace,globalThis] })()");
    const result = await pending;
    print(result[0] instanceof other.Error);
    print(result[0].stack === result[1]);
    print(result[1].includes("snapshot"));
    print(result[2] === other);
    print(globalThis !== other)
"#;

const ADOPTION: &str = r#"
    globalThis.item = {get then(){
        print("getter");
        return (ok,bad)=>{print("adopt");ok(42);bad(2);throw 3}
    }};
    const p=globalThis.gate;
    p.then(x=>print(x));
    print(await p);
    print("done")
"#;

const LIVE: &[(&str, &str, &str)] = &[
    (
        CLOSING,
        "reject('close error')",
        "next\n7\nclose\nclose error\nfinally\nend\n",
    ),
    (ABRUPT, "reject('close error')", "close\nbody\nfinally\n"),
    (
        ADOPTION,
        "resolve(globalThis.item)",
        "getter\nadopt\n42\n42\ndone\n",
    ),
    (REALM, "resolve(1)", "true\ntrue\ntrue\ntrue\ntrue\n"),
];

fn transcript(source: &str, settlement: &str) -> String {
    let vm = session(&[("main", source)], 500_000, 96);
    vm.install_promise("gate").unwrap();
    let mut log = String::new();
    let mut drain = || {
        for _ in 0..48 {
            let turn = vm
                .resume_with_output(1, |args| {
                    log.push_str(&args[0].to_string());
                    log.push('\n');
                })
                .unwrap();
            if !turn.runnable {
                return turn.evaluation;
            }
            vm.collect_garbage().unwrap();
        }
        panic!("checkpoint did not finish")
    };
    let initial = drain();
    assert!(matches!(initial, Evaluation::Pending), "{initial:?}");
    vm.collect_garbage().unwrap();
    match settlement {
        "reject('close error')" => vm.reject("gate", HostValue::Text("close error")),
        "resolve(globalThis.item)" => vm.resolve("gate", HostValue::GlobalData("item")),
        "resolve(1)" => vm.resolve("gate", HostValue::Number(1.)),
        _ => unreachable!(),
    }
    .unwrap();
    let result = drain();
    assert!(matches!(result, Evaluation::Fulfilled(_)), "{result:?}");
    log
}

#[test]
fn resumes_preserve_iterator_close_exceptions_realms_and_error_snapshots() {
    for &(source, settlement, expected) in LIVE {
        assert_eq!(transcript(source, settlement), expected, "{source}");
    }
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_module_turns() {
    let native = std::env::var_os("NATIVE_JSC").expect("set bounded NATIVE_JSC");
    for &(source, settlement, expected) in LIVE {
        let input = format!(
            "const control=Promise.withResolvers(); globalThis.gate=control.promise; setTimeout(()=>control.{settlement},0);\n{source}"
        );
        let output = std::process::Command::new(&native)
            .args(["-m", "-e", &input])
            .output()
            .unwrap();
        assert!(
            output.status.success() && output.stderr.is_empty(),
            "{output:?}"
        );
        assert_eq!(output.stdout, expected.as_bytes(), "{source}");
        assert_eq!(
            output.stdout,
            transcript(source, settlement).as_bytes(),
            "{source}"
        );
    }
}

#[test]
fn failed_link_and_parse_are_cached_across_host_settlement() {
    let vm = session(
        &[
            (
                "main",
                r#"
            const take=name=>import(name).catch(e=>e);
            const one=await take("./syntax"), two=await take("./link");
            await globalThis.ready;
            if (one!==await take("./syntax") || two!==await take("./link")) throw 1;
            if (one!==await take("./broken")) throw 2;
            export const value=one.name+" "+two.name
        "#,
            ),
            ("syntax", "import './broken'"),
            ("broken", "export const bad = ;"),
            ("link", "import {absent} from './ok'"),
            ("ok", "export const x=42"),
        ],
        200_000,
        96,
    );
    vm.install_promise("ready").unwrap();
    assert_eq!(vm.resume(64).unwrap().waiting, Some(modules::Waiting::Host));
    vm.collect_garbage().unwrap();
    vm.resolve("ready", HostValue::Null).unwrap();
    assert_eq!(
        export(vm.resume(64).unwrap().evaluation, "value").to_string(),
        "SyntaxError SyntaxError"
    );
}

#[test]
fn quota_partition_does_not_change_timer_order_or_total_cost() {
    fn cost(limit: usize) -> (Vec<String>, usize, usize) {
        let vm = session(
            &[(
                "main",
                r#"
            setTimeout(()=>{print("timer"); Promise.resolve().then(()=>print("reaction"))},0);
            setTimeout(()=>print("second"),0);
            print("sync"); await 0; print("async")
        "#,
            )],
            100_000,
            32,
        );
        let mut out = Vec::new();
        for _ in 0..32 {
            let t = vm
                .resume_with_output(limit, |a| out.push(a[0].to_string()))
                .unwrap();
            if !t.runnable {
                assert!(matches!(t.evaluation, Evaluation::Fulfilled(_)));
                return (out, t.remaining_instructions, t.remaining_jobs);
            }
        }
        panic!("timers did not drain")
    }
    let all = cost(32);
    assert_eq!(all.0, ["sync", "async", "timer", "reaction", "second"]);
    assert_eq!(cost(1), all);
    assert_eq!(cost(2), all);
}
