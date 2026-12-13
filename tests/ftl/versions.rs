// SPDX-License-Identifier: BSD-3-Clause
use super::*;

#[test]
fn repeated_integer_exits_retire_once_and_widen_the_failing_site() {
    for (body, inputs, expected) in [
        (
            "let x=0;for(var i=0;i<a;i++)x=x+b;return x",
            "3,2147483647",
            6442450941.,
        ),
        ("return a/b", "1,2", 0.5),
        ("return -a", "0,1", -0.),
        ("return a*b", "-1,0", -0.),
    ] {
        let source =
            format!("function f(a,b){{{body}}}for(var k=0;k<54;k++)f({inputs});f({inputs})");
        let (value, stats) = hot(&source);
        assert_eq!(
            value.to_number().to_bits(),
            f64::to_bits(expected),
            "{body}"
        );
        let loops = usize::from(body.contains("for("));
        assert_eq!(stats.loop_versions, loops);
        assert_eq!(
            (stats.retired, stats.widened, stats.compiled),
            (1, 1, 2 + loops),
            "{stats:?}"
        );
        assert_eq!(stats.exits, 8);
        assert!(stats.resident_bytes < stats.code_bytes && stats.native_returns > 0);
    }
}

#[test]
fn signatures_are_bounded_and_structural_refusals_shared() {
    let (value, stats) = hot("function f(x,y){return !x}for(var i=0;i<40;i++)f(1,1);
        for(var j=0;j<4;j++){
            f(1.5,1);f(1,true);f(true,1);f(false,true);f(1.5,1.5);f(true,0.5);f(1,2.5);f(1,1)
        }f(false,true)");
    assert_eq!(value, boolean(true));
    assert_eq!(stats.compiled, 8);
    assert_eq!(stats.retired, 4);
    assert!(stats.version_limit > 0 && stats.cache_hits > 0);
    let (value, stats) = hot("function f(x){return x**2}for(var i=0;i<45;i++)f(i);f(true);f(1.5)");
    assert_eq!(value.to_number(), 2.25);
    assert_eq!((stats.compiled, stats.refused), (0, 1));
}

#[test]
fn scratch_lifetimes_include_exits_and_parallel_edges() {
    let f = function(
        "var x=a;var y=b;var i=0;while(i<5){var t=x;x=y;y=t;i++}return x*y+x-y",
        &[I, I],
    );
    assert!(f.scratch_slots() < f.lowered().procedure().len());
    assert!(f.instruction_count() > 0 && f.instruction_count() < f.code_size());
    for args in [
        [3, 7],
        [i32::MIN, -1],
        [i32::MAX, 1],
        [1, i32::MIN],
        [0, -1],
    ] {
        compare(&f, args);
    }
}

#[test]
fn cold_effect_in_reachable_suffix_is_cached_and_stays_in_vm() {
    let s = script(
        "function f(n,b){
        var x=0;for(var i=0;i<n;i++){if(i===530)print(i);x+=b}return x
    }f(520,1);f(2,0.5);f(3,1);f(532,2)",
    );
    let mut tier = ftl::FtlTier::new(&s);
    let mut out = Vec::new();
    let v = tier
        .execute_with_output(40000, |args| out.push(args[0].to_number()))
        .unwrap();
    assert_eq!(v, int(1064));
    assert_eq!(out, [530.]);
    let st = tier.stats();
    assert_eq!(
        (st.refused, st.loop_refusals, st.machine_entries),
        (1, 1, 0),
        "{st:?}"
    );
    assert!(st.osr_rejected >= 2);
}

#[test]
fn mixed_scratch_survives_recursive_poll_and_cancel() {
    let f = function(
        "var s=b;for(var i=0;i<a;i++)s=s+0.5;return s",
        &[I, Rep::Double],
    );
    let args = |n, x| {
        [
            int(n),
            RuntimeValue::Scalar(ValueBits::encode_double(x).unwrap()),
        ]
    };
    let outer = args(138, -0.);
    let mut polls = 0;
    let result = f
        .run_batched(&outer, 4000, || {
            polls += 1;
            if polls == 2 {
                let mut inner_polls = 0;
                let inner = f
                    .run_batched(&args(128, 1.25), 4000, || {
                        inner_polls += 1;
                        if inner_polls == 2 {
                            let zero = f.run(&args(0, -0.), 100, &ACTIVE).unwrap();
                            assert_eq!(zero.completion, Completion::Return(Scalar::double(-0.)));
                            return true;
                        }
                        false
                    })
                    .unwrap();
                assert_eq!(inner.completion, Completion::Cancelled);
                assert_eq!((inner.backedges, inner.entries), (ftl::POLL_INTERVAL, 1));
            }
            false
        })
        .unwrap();
    assert_eq!(result.completion, Completion::Return(Scalar::double(69.)));
    assert_eq!(polls, 3);
    assert_eq!(result, f.run(&outer, 4000, &ACTIVE).unwrap());
}
