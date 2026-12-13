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
