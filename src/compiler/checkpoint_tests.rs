// SPDX-License-Identifier: BSD-3-Clause
//! Persistent embeddings choose the boundary between script and jobs.
use super::Word;
use super::{
    Persistent, PersistentOutcome as Outcome, PersistentStep as Step, RuntimeValue,
    interpreter::Error,
};

const BUDGET: usize = 100_000;
fn units(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}
fn session() -> Persistent {
    let mut s = Persistent::new().unwrap();
    s.set_manual_microtasks(true).unwrap();
    s
}
fn eval(s: &mut Persistent, src: &str) -> RuntimeValue {
    match s.evaluate(&units(src), BUDGET).unwrap() {
        Outcome::Value(v) => v,
        other => panic!("{other:?}"),
    }
}
fn log(s: &mut Persistent) -> String {
    let RuntimeValue::String(v) = eval(s, "log") else {
        panic!()
    };
    String::from_utf16_lossy(&v)
}
fn drain(s: &mut Persistent, jobs: usize) -> usize {
    match s.microtask_checkpoint(jobs, BUDGET).unwrap() {
        Step::Done(Outcome::Value(value)) => assert!(value.as_scalar().unwrap().is_undefined()),
        other => panic!("{other:?}"),
    }
    s.checkpoint_jobs()
}
#[test]
fn manual_scripts_calls_and_throws_share_one_fifo() {
    let mut s = session();
    let f = eval(
        &mut s,
        "var log='';Promise.resolve().then(()=>{log+='a';Promise.resolve().then(()=>log+='c')});(function(){log+='s';Promise.resolve().then(()=>log+='b')})",
    );
    assert!(matches!(
        s.call(f, Word::UNDEFINED.into(), &[], BUDGET),
        Ok(Step::Done(Outcome::Value(_)))
    ));
    assert!(matches!(
        s.evaluate(
            &units("Promise.resolve().then(()=>log+='!');throw 42"),
            BUDGET
        ),
        Ok(Outcome::Thrown(_))
    ));
    assert_eq!(log(&mut s), "s");
    assert_eq!(s.pending_microtasks(), 3);
    assert_eq!(drain(&mut s, 0), 0);
    assert_eq!(s.remaining_instructions(), BUDGET);
    assert_eq!(drain(&mut s, 2), 2);
    assert_eq!(s.pending_microtasks(), 2);
    assert_eq!(log(&mut s), "sab");
    assert_eq!(drain(&mut s, 8), 2);
    assert_eq!(log(&mut s), "sab!c");
    assert_eq!(s.pending_microtasks(), 0);
    assert_eq!(drain(&mut s, 1), 0);
}
#[test]
fn thenable_and_await_are_jobs_but_executor_and_getter_are_synchronous() {
    let mut s = session();
    eval(
        &mut s,
        "var log=''; async function run(){log+='s';let x=await new Promise(r=>{log+='e';r({get then(){log+='g';return f=>{log+='t';f('a')}}})}); log+=x} run()",
    );
    assert_eq!(log(&mut s), "seg");
    assert_eq!(drain(&mut s, 1), 1);
    assert_eq!(log(&mut s), "segt");
    assert_eq!(drain(&mut s, 1), 1);
    assert_eq!(log(&mut s), "segta");
    assert_eq!(s.pending_microtasks(), 0);
}
#[test]
fn instruction_abort_keeps_later_jobs_but_never_replays_a_started_job() {
    let mut s = session();
    eval(
        &mut s,
        "var log='';Promise.resolve().then(()=>{log+='a';for(let i=0;i<200;i++)log+='x'});Promise.resolve().then(()=>log+='b')",
    );
    assert!(matches!(
        s.microtask_checkpoint(2, 0),
        Err(Error::BudgetExceeded(_))
    ));
    assert_eq!(s.checkpoint_jobs(), 0);
    assert_eq!(s.pending_microtasks(), 2);
    assert!(matches!(
        s.microtask_checkpoint(2, 90),
        Err(Error::BudgetExceeded(_))
    ));
    assert_eq!(s.checkpoint_jobs(), 1);
    assert_eq!(s.pending_microtasks(), 1);
    let prefix = log(&mut s);
    assert!(prefix.starts_with('a') && prefix.len() < 201);
    assert_eq!(drain(&mut s, 2), 1);
    assert_eq!(log(&mut s), prefix + "b");
    eval(&mut s, "Promise.resolve('c').then(x=>log+=x)");
    assert_eq!(drain(&mut s, 1), 1);
    assert!(log(&mut s).ends_with("bc"));
}
#[test]
fn manual_policy_is_local_and_restoring_automatic_does_not_run_js() {
    let mut manual = session();
    let mut auto = Persistent::new().unwrap();
    for s in [&mut manual, &mut auto] {
        eval(s, "var log='';Promise.resolve().then(()=>log+='a')");
    }
    assert_eq!(log(&mut auto), "a");
    assert_eq!(log(&mut manual), "");
    assert!(matches!(
        auto.microtask_checkpoint(1, 100),
        Err(Error::Unsupported { .. })
    ));
    manual.set_manual_microtasks(false).unwrap();
    assert_eq!(manual.pending_microtasks(), 1);
    assert_eq!(log(&mut manual), "");
    assert_eq!(log(&mut manual), "a");
}

fn host(s: &Persistent, id: u32, name: &str) -> RuntimeValue {
    let f = s.embedded_function(id, &units(name), 1., false).unwrap();
    s.define_global(&units(name), &f).unwrap();
    f
}
fn done(step: Step) {
    assert!(matches!(step, Step::Done(Outcome::Value(_))), "{step:?}");
}

#[test]
fn host_binding_queues_in_promise_order_and_reports_a_throw_once() {
    let mut s = session();
    host(&s, 1, "queueMicrotask");
    let Step::Host(call)=s.begin(&units("var log='',token={};Promise.resolve().then(()=>log+='a');queueMicrotask(function(){'use strict';if(this===undefined&&arguments.length===0)log+='b';Promise.resolve().then(()=>log+='d');throw token});Promise.resolve().then(()=>log+='c')"),BUDGET).unwrap() else{panic!()};
    s.enqueue_microtask(call.args[0].clone()).unwrap();
    done(s.resume(Ok(Word::UNDEFINED.into())).unwrap());
    let token = eval(&mut s, "token");
    assert_eq!(log(&mut s), "");
    let Step::Done(Outcome::Thrown(e)) = s.microtask_checkpoint(10, BUDGET).unwrap() else {
        panic!()
    };
    assert_eq!(e, token);
    assert_eq!(s.checkpoint_jobs(), 2);
    assert_eq!(s.pending_microtasks(), 2);
    assert_eq!(log(&mut s), "ab");
    assert_eq!(drain(&mut s, 8), 2);
    assert_eq!(log(&mut s), "abcd");
}
#[test]
fn suspended_checkpoint_shares_budgets_and_rejects_recursive_drains() {
    let mut s = session();
    let f = host(&s, 7, "callback");
    eval(
        &mut s,
        "var log='';Promise.resolve().then(callback).then(x=>log+=x)",
    );
    let Step::Host(call) = s.microtask_checkpoint(1, BUDGET).unwrap() else {
        panic!()
    };
    assert_eq!(call.id, 7);
    assert_eq!(s.checkpoint_jobs(), 1);
    let remaining = s.remaining_instructions();
    assert!(matches!(
        s.microtask_checkpoint(10, BUDGET),
        Err(Error::Unsupported { .. })
    ));
    assert!(matches!(
        s.set_manual_microtasks(false),
        Err(Error::Unsupported { .. })
    ));
    assert_eq!(s.remaining_instructions(), remaining);
    done(
        s.begin(&units("log+='n';Promise.resolve().then(()=>log+='a')"), 0)
            .unwrap(),
    );
    assert!(s.remaining_instructions() < remaining);
    s.enqueue_microtask(f).unwrap();
    done(s.resume(Ok(RuntimeValue::text("b"))).unwrap());
    assert_eq!(s.checkpoint_jobs(), 1);
    assert_eq!(s.pending_microtasks(), 3);
    assert_eq!(log(&mut s), "n");
    let Step::Host(call) = s.microtask_checkpoint(3, BUDGET).unwrap() else {
        panic!()
    };
    assert_eq!(call.id, 7);
    assert!(call.args.is_empty());
    assert_eq!(s.checkpoint_jobs(), 2);
    let token = eval(&mut s, "({})");
    let Step::Done(Outcome::Thrown(reason)) = s.resume(Err(token.clone())).unwrap() else {
        panic!()
    };
    assert_eq!(reason, token);
    assert_eq!(drain(&mut s, 8), 1);
    assert_eq!(log(&mut s), "nab");
}
#[test]
fn invalid_callbacks_never_enter_the_queue_and_proxy_calls_use_the_vm() {
    let mut s = session();
    let mut other = session();
    for value in [
        eval(&mut s, "({})"),
        eval(&mut other, "(()=>42)"),
        Word::NULL.into(),
    ] {
        let Err(Error::Thrown { value, .. }) = s.enqueue_microtask(value) else {
            panic!()
        };
        s.define_global(&units("bad"), &value).unwrap();
        let RuntimeValue::String(name) = eval(&mut s, "bad.name") else {
            panic!()
        };
        assert_eq!(String::from_utf16_lossy(&name), "TypeError");
    }
    assert_eq!(s.pending_microtasks(), 0);
    let proxy = eval(
        &mut s,
        "var log='';new Proxy(()=>log+='bad',{apply(){log+='proxy'}})",
    );
    s.enqueue_microtask(proxy).unwrap();
    assert_eq!(drain(&mut s, 1), 1);
    assert_eq!(log(&mut s), "proxy");
}

#[test]
fn unhandled_rejections_wait_for_exhaustion_and_retain_exact_identity() {
    use crate::jobs::RejectionOperation::{Handle, Reject};
    use crate::modules::RejectionKind::{Tracker, Unhandled};
    let mut s = session();
    s.set_rejection_tracking(true).unwrap();
    let late = eval(
        &mut s,
        "var log='',reason={},early=Promise.reject('early'),late=Promise.reject(reason);Promise.resolve().then(()=>{early.catch(e=>log+=e)});late",
    );
    let reason = eval(&mut s, "reason");
    assert_eq!(drain(&mut s, 0), 0);
    let start = s.take_rejection_events();
    assert_eq!(
        start.iter().map(|e| e.kind).collect::<Vec<_>>(),
        [Tracker(Reject), Tracker(Reject)]
    );
    assert_eq!(start[1].promise, late);
    assert_eq!(start[1].reason, reason);
    s.collect(&[]).unwrap();
    assert_eq!(drain(&mut s, 1), 1);
    let handled = s.take_rejection_events();
    assert_eq!(handled.len(), 1);
    assert_eq!(handled[0].kind, Tracker(Handle));
    assert_eq!(handled[0].promise, start[0].promise);
    assert_eq!(drain(&mut s, 1), 1);
    assert_eq!(log(&mut s), "early");
    s.collect(&[]).unwrap();
    let reports = s.take_rejection_events();
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].kind, Unhandled);
    assert_eq!(reports[0].promise, late);
    assert_eq!(reports[0].reason, reason);
    assert_eq!(drain(&mut s, 0), 0);
    assert!(s.take_rejection_events().is_empty());
    eval(
        &mut s,
        "late.catch(e=>log+=(e===reason));late.catch(()=>{})",
    );
    assert_eq!(drain(&mut s, 2), 2);
    let handled = s.take_rejection_events();
    assert_eq!(handled.len(), 1);
    assert_eq!(handled[0].kind, Tracker(Handle));
    assert_eq!(handled[0].promise, late);
    assert_eq!(handled[0].reason, reason);
    assert_eq!(log(&mut s), "earlytrue");
}
#[test]
fn tracking_is_opt_in_and_immediate_rejections_wait_for_an_explicit_boundary() {
    use crate::modules::RejectionKind::Unhandled;
    let mut s = session();
    eval(&mut s, "Promise.reject(1)");
    assert_eq!(drain(&mut s, 0), 0);
    assert!(s.take_rejection_events().is_empty());
    s.set_rejection_tracking(true).unwrap();
    eval(&mut s, "var p=Promise.reject(2)");
    s.set_rejection_tracking(true).unwrap();
    assert_eq!(s.take_rejection_events().len(), 1);
    eval(&mut s, "p.catch(()=>{})");
    assert_eq!(drain(&mut s, 1), 1);
    assert!(
        s.take_rejection_events()
            .iter()
            .all(|e| e.kind != Unhandled)
    );
    eval(&mut s, "Promise.reject(3)");
    let _ = s.take_rejection_events();
    assert_eq!(drain(&mut s, 0), 0);
    assert_eq!(s.take_rejection_events()[0].kind, Unhandled);
    s.set_rejection_tracking(false).unwrap();
    eval(&mut s, "Promise.reject(4)");
    assert_eq!(drain(&mut s, 0), 0);
    assert!(s.take_rejection_events().is_empty());
}
#[test]
fn gc_keeps_queued_lexical_environments_await_and_host_resume_alive() {
    let mut s = session();
    host(&s, 1, "pause");
    let callback = eval(
        &mut s,
        "var log=''; (function(x){return ()=>{log+=x;pause();log+=x}})('c')",
    );
    s.collect(std::slice::from_ref(&callback)).unwrap();
    s.enqueue_microtask(callback).unwrap();
    eval(
        &mut s,
        "(async function(x){await 0;log+=x})('a');(function(x){Promise.resolve().then(()=>log+=x)})('p')",
    );
    s.collect(&[]).unwrap();
    let Step::Host(call) = s.microtask_checkpoint(2, BUDGET).unwrap() else {
        panic!()
    };
    assert_eq!(call.id, 1);
    s.collect(&[]).unwrap();
    assert_eq!(log(&mut s), "c");
    done(s.resume(Ok(Word::UNDEFINED.into())).unwrap());
    assert_eq!(log(&mut s), "cca");
    s.collect(&[]).unwrap();
    assert_eq!(drain(&mut s, 8), 1);
    assert_eq!(log(&mut s), "ccap");
}
#[test]
fn a_rejected_reaction_keeps_an_anonymous_reason_callable_through_gc() {
    use crate::modules::RejectionKind::Unhandled;
    let mut s = session();
    s.set_rejection_tracking(true).unwrap();
    eval(
        &mut s,
        "var log=''; Promise.resolve().then(()=>{let x='reason';throw ()=>log+=x});0",
    );
    assert_eq!(drain(&mut s, 1), 1);
    s.collect(&[]).unwrap();
    let event = s
        .take_rejection_events()
        .into_iter()
        .find(|e| e.kind == Unhandled)
        .unwrap();
    s.enqueue_microtask(event.reason).unwrap();
    s.collect(&[]).unwrap();
    assert_eq!(drain(&mut s, 1), 1);
    assert_eq!(log(&mut s), "reason");
}

#[test]
fn slicing_preserves_pinned_fifo_order_and_exact_instruction_cost() {
    // The pinned shell prints s before drainMicrotasks and sabcdef after.
    const SOURCE: &str = r#"var log='';
var p=Promise.resolve('a');
p.then(x=>{log+=x;Promise.resolve().then(()=>log+='d')});
(async()=>{await 0;log+='b'})();
Promise.resolve({then(resolve){log+='c';resolve('e')}}).then(x=>log+=x);
p.then(()=>{throw 'f'}).catch(x=>log+=x);log+='s';"#;
    let start = || {
        let mut s = session();
        eval(&mut s, SOURCE);
        assert_eq!(log(&mut s), "s");
        s
    };
    let mut full = start();
    let jobs = drain(&mut full, 20);
    let cost = BUDGET - full.remaining_instructions();
    assert_eq!(log(&mut full), "sabcdef");
    assert_eq!(jobs, 7);
    let mut sliced = start();
    let mut paid = 0;
    for _ in 0..jobs {
        assert_eq!(drain(&mut sliced, 1), 1);
        paid += BUDGET - sliced.remaining_instructions();
        sliced.collect(&[]).unwrap();
    }
    assert_eq!(paid, cost);
    assert_eq!(log(&mut sliced), "sabcdef");
    let mut exact = start();
    done(exact.microtask_checkpoint(jobs, cost).unwrap());
    assert_eq!(exact.remaining_instructions(), 0);
    assert_eq!(log(&mut exact), "sabcdef");
    let mut short = start();
    assert!(matches!(
        short.microtask_checkpoint(jobs, cost - 1),
        Err(Error::BudgetExceeded(_))
    ));
    assert_eq!(short.pending_microtasks(), 0);
    eval(&mut short, "Promise.resolve().then(()=>log+='!')");
    assert_eq!(drain(&mut short, 1), 1);
    assert!(log(&mut short).ends_with('!'));
}
#[test]
fn returning_a_throw_to_a_reaction_rejects_its_promise() {
    let mut s = session();
    host(&s, 1, "pause");
    s.set_rejection_tracking(true).unwrap();
    let token = eval(
        &mut s,
        "var token={},log='';Promise.resolve().then(pause).catch(e=>log+=e===token);token",
    );
    assert!(matches!(
        s.microtask_checkpoint(1, BUDGET),
        Ok(Step::Host(_))
    ));
    done(s.resume(Err(token)).unwrap());
    assert_eq!(s.checkpoint_jobs(), 1);
    assert_eq!(log(&mut s), "");
    assert_eq!(drain(&mut s, 1), 1);
    assert_eq!(log(&mut s), "true");
    assert!(s.take_rejection_events().is_empty());
}
#[test]
fn nested_budget_failure_cancels_only_the_active_callback() {
    let mut s = session();
    host(&s, 1, "pause");
    let callback = eval(
        &mut s,
        "var log='';function job(){log+='s';pause();log+='x'}job",
    );
    s.enqueue_microtask(callback).unwrap();
    eval(&mut s, "Promise.resolve().then(()=>log+='t')");
    assert!(matches!(s.microtask_checkpoint(2, 400), Ok(Step::Host(_))));
    assert!(matches!(
        s.begin(&units("for(let i=0;i<200;i++)log+='a'"), BUDGET),
        Err(Error::BudgetExceeded(_))
    ));
    assert!(matches!(
        s.resume(Ok(Word::UNDEFINED.into())),
        Err(Error::BudgetExceeded(_))
    ));
    assert!(!s.is_suspended());
    assert_eq!(s.checkpoint_jobs(), 1);
    assert_eq!(s.pending_microtasks(), 1);
    let prefix = log(&mut s);
    assert!(prefix.starts_with('s') && !prefix.contains('x'));
    assert_eq!(drain(&mut s, 1), 1);
    assert_eq!(log(&mut s), prefix + "t");
}
#[test]
fn manual_checkpoints_leave_deferred_host_work_for_a_separate_turn() {
    let mut s = session();
    eval(
        &mut s,
        "var log='';WebAssembly.compile(new Uint8Array([0,97,115,109,1,0,0,0])).then(()=>log+='w');Promise.resolve().then(()=>log+='p')",
    );
    assert_eq!(drain(&mut s, 8), 1);
    assert_eq!(log(&mut s), "p");
    s.collect(&[]).unwrap();
    assert_eq!(drain(&mut s, 8), 0);
    s.set_manual_microtasks(false).unwrap();
    eval(&mut s, "0");
    assert_eq!(log(&mut s), "pw");
}
