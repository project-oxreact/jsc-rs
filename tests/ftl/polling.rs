// SPDX-License-Identifier: BSD-3-Clause
use super::*;

#[test]
fn nested_loops_share_one_countdown() {
    let code = function(
        "let s=0;let i=0;let j=0;while(i<a){j=0;while(j<b){if(j<i){s=s+1}else{s=s-1}j=j+1}i=i+1}return s",
        &[I, I],
    );
    let args = [int(9), int(8)];
    let exact = code.run_with_poll(&args, 10000, || false).unwrap();
    let fast = code.run(&args, 10000, &ACTIVE).unwrap();
    assert_eq!(fast.completion, Completion::Return(Scalar::Int32(0)));
    assert_eq!((fast.steps, fast.remaining), (exact.steps, exact.remaining));
    assert_eq!((fast.backedges, exact.backedges), (81, 81));
    assert_eq!((fast.entries, exact.entries), (2, 82));
    let mut polls = 0;
    let cancel = code
        .run_batched(&args, 10000, || {
            polls += 1;
            polls == 2
        })
        .unwrap();
    assert_eq!(cancel.completion, Completion::Cancelled);
    assert_eq!((cancel.entries, cancel.backedges), (1, ftl::POLL_INTERVAL));
    for fuel in [
        0,
        1,
        15,
        41,
        cancel.steps - 1,
        cancel.steps,
        cancel.steps + 1,
        fast.steps - 1,
        fast.steps,
    ] {
        let x = code.run_with_poll(&args, fuel, || false).unwrap();
        let y = code.run(&args, fuel, &ACTIVE).unwrap();
        assert_eq!(
            (x.completion, x.steps, x.backedges),
            (y.completion, y.steps, y.backedges),
            "fuel {fuel}"
        );
    }
}
#[test]
fn overflow_after_poll_recovers_current_iteration() {
    let code = function("let i=0;let s=0;while(i<a){s=s+b;i=i+1}return s", &[I, I]);
    let args = [int(80), int(30_000_000)];
    let native = code.run(&args, 5000, &ACTIVE).unwrap();
    let Completion::Exit(snapshot) = native.completion else {
        panic!()
    };
    assert_eq!(native.entries, 2);
    assert_eq!(native.backedges, 71);
    assert!(snapshot.frame().locals.contains(&Some(Scalar::Int32(71))));
    assert!(
        snapshot
            .frame()
            .locals
            .contains(&Some(Scalar::Int32(2_130_000_000)))
    );
    assert_eq!(
        code.lowered().capture_b3(&[80, 30_000_000], 10000).unwrap(),
        Execution::Exit(snapshot)
    );
}

#[test]
fn poll_reentry_keeps_scratch_private() {
    let code = function("let i=0;let s=0;while(i<a){s=s+b;i=i+1}return s", &[I, I]);
    let mut calls = 0;
    let outer = code
        .run_batched(&[int(65), int(3)], usize::MAX, || {
            calls += 1;
            if calls == 2 {
                let inner = code.run(&[int(2), int(8)], 100, &ACTIVE).unwrap();
                assert_eq!(inner.completion, Completion::Return(Scalar::Int32(16)));
            }
            false
        })
        .unwrap();
    assert_eq!(outer.completion, Completion::Return(Scalar::Int32(195)));
    assert_eq!((calls, outer.entries), (2, 2));
    assert_eq!(outer.remaining, usize::MAX - outer.steps);
}

#[test]
fn cache_tracks_signatures_and_refusals_independently() {
    let (result, stats) =
        hot("function f(x){return !x}for(var i=0;i<48;i++)f(2);f(true);f(false);f(0)");
    assert_eq!(result, boolean(true));
    assert_eq!((stats.compiled, stats.guards, stats.refused), (2, 0, 0));
    let (result, stats) =
        hot("function f(x){return x+1}for(var i=0;i<48;i++)f(true);f(3);f(false);f(4)");
    assert_eq!(result, int(5));
    assert_eq!(
        (stats.compiled, stats.refused, stats.native_returns),
        (1, 1, 2)
    );
}
