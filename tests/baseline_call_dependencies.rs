// SPDX-License-Identifier: BSD-3-Clause
#![cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
use jsc_rs::{
    baseline::BaselineTier,
    compiler::{Script, compile},
    interpreter::Error,
};

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

const NESTED: &str = r#"
    function leaf(o){return o.x}
    function parent(o){return leaf(o)+1}
    function outer(o){return parent(o)+1}
    var a={x:3},hits=0;
    for(var i=0;i<40;i++)outer(a);
    var box={get x(){hits++;edenGC();print("pause");fullGC();return 40}};
    print(outer(box)+":"+hits);
"#;

#[test]
fn target_revoked_during_getter_deopts_only_the_dependent_resume() {
    let code = script(NESTED);
    let mut tier = BaselineTier::new(&code);
    tier.execute_value(50000).unwrap();
    let leaf = tier.code_watchpoint(Some(0)).unwrap();
    let owner = tier.code_watchpoint(Some(1)).unwrap();
    let root = tier.code_watchpoint(Some(2)).unwrap();
    let before = *tier.root_stats();
    let mut output = Vec::new();
    tier.execute_value_with_output(50000, |args| {
        let s = args[0].try_display(48).unwrap();
        if s == "pause" {
            assert!(leaf.invalidate());
            let nested = script("fullGC();42");
            assert_eq!(
                BaselineTier::new(&nested)
                    .execute_value(1000)
                    .unwrap()
                    .to_number(),
                42.
            );
            assert!(leaf.version().is_some() && owner.is_valid() && root.is_valid());
        }
        output.push(s);
    })
    .unwrap();
    assert_eq!(output, ["pause", "42:1"]);
    let after = tier.root_stats();
    assert!(after.guarded_calls > before.guarded_calls);
    assert_eq!(
        after.stale_call_dependencies - before.stale_call_dependencies,
        1
    );
    assert!(owner.is_valid() && root.is_valid());
    assert_eq!(leaf.version(), None);
    assert_eq!(tier.capacity_stats().resident.pins, 0);
    tier.execute_value(50000).unwrap();
    let new = tier.code_watchpoint(Some(0)).unwrap();
    assert!(!leaf.invalidate());
    assert!(new.is_valid());
}

#[test]
fn abort_between_nested_calls_releases_both_ends() {
    let code = script(NESTED);
    let mut tier = BaselineTier::new(&code);
    tier.execute_value(50_000).unwrap();
    let parent = tier.code_watchpoint(Some(1)).unwrap();
    let result = tier.execute_value_with_output_result(50_000, |_| {
        assert!(parent.invalidate());
        Err(Error::BudgetExceeded(19))
    });
    assert_eq!(result, Err(Error::BudgetExceeded(19)));
    assert_eq!(tier.capacity_stats().resident.pins, 0);
    assert_eq!(parent.version(), None);
    assert_eq!(tier.root_stats().stale_call_dependencies, 0);
    let mut output = Vec::new();
    tier.execute_value_with_output(50_000, |args| output.push(args[0].try_display(48).unwrap()))
        .unwrap();
    assert_eq!(output, ["pause", "42:1"]);
}

const DYNAMIC: &str = r#"
    function a(o){return o.n}
    function b(o){return o.n+10}
    function invoke(f,o){return f(o)+1}
    var plain={n:1},hits=0;
    for(var i=0;i<40;i++){invoke(a,plain);invoke(b,plain)}
    var box={get n(){hits++;fullGC();print("pause");return 31}};
    print(invoke(b,box)+":"+hits);
"#;

#[test]
fn dynamic_site_tracks_only_the_resolved_callee() {
    for (victim, stale) in [(0, 0), (1, 1)] {
        let code = script(DYNAMIC);
        let mut tier = BaselineTier::new(&code);
        tier.execute_value(50_000).unwrap();
        let before = *tier.root_stats();
        let target = tier.code_watchpoint(Some(victim)).unwrap();
        let caller = tier.code_watchpoint(Some(2)).unwrap();
        let mut output = Vec::new();
        tier.execute_value_with_output(50_000, |args| {
            let text = args[0].try_display(48).unwrap();
            if text == "pause" {
                assert!(target.invalidate());
            }
            output.push(text);
        })
        .unwrap();
        assert_eq!(output, ["pause", "42:1"]);
        assert_eq!(tier.root_stats().guarded_calls - before.guarded_calls, 81);
        assert_eq!(
            tier.root_stats().stale_call_dependencies - before.stale_call_dependencies,
            stale
        );
        assert!(caller.is_valid());
        assert_eq!(tier.capacity_stats().resident.pins, 0);
    }
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_call_dependency_transcripts() {
    let shell = std::env::var_os("NATIVE_JSC").expect("set bounded NATIVE_JSC");
    for source in [NESTED, DYNAMIC] {
        let result = std::process::Command::new(&shell)
            .args(["-e", source])
            .output()
            .unwrap();
        assert!(result.status.success() && result.stderr.is_empty());
        let code = script(source);
        let mut tier = BaselineTier::new(&code);
        let mut out = String::new();
        tier.execute_value_with_output(50_000, |args| {
            out.push_str(&args[0].try_display(48).unwrap());
            out.push('\n');
        })
        .unwrap();
        assert_eq!(out.as_bytes(), result.stdout);
    }
}
