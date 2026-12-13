// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::{
    interpreter::{Error, RuntimeValue},
    modules::{self, Evaluation, PendingEvaluation, TurnError},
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
