// SPDX-License-Identifier: BSD-3-Clause
#![cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]

use jsc_rs::baseline::{BaselineStats, BaselineTier, RootStats};
use jsc_rs::compiler::compile;
use jsc_rs::interpreter::RuntimeValue;

const NESTED: &str = r#"
    function invoke(f,x){return f(x)}
    function outer(holder,f,call) {
        let x=holder.value;
        let y=call(f,x);
        return x.n+y.n;
    }
    function id(x){return x}
    function gc(x){edenGC(); fullGC(); return x}
    const obj={value:{n:21}};
    for(var i=0;i<40;++i) outer(obj,id,invoke);
    print(outer(obj,gc,invoke));
"#;

const LOOP: &str = r#"
    function run(o,convert) {
        var x=o.value;
        var sum=0;
        for(var i=0;i<510;++i) sum=sum+1;
        var n=sum+convert;
        return x.n+n;
    }
    print(run({value:{n:2}}, {valueOf(){fullGC();return 1}}));
"#;

fn print(output: &mut String, args: &[RuntimeValue]) {
    let line = args
        .iter()
        .map(|v| v.try_display(128).unwrap())
        .collect::<Vec<_>>()
        .join(" ");
    output.push_str(&line);
    output.push('\n');
}

fn compare(source: &str, expected: &str) -> (BaselineStats, RootStats) {
    let script = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    let mut reference = String::new();
    script
        .execute_interpreted_with_output_result(200_000, |args| {
            print(&mut reference, args);
            Ok(())
        })
        .unwrap();
    assert_eq!(reference, expected);
    let fresh = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    let mut tier = BaselineTier::new(&fresh);
    let mut actual = String::new();
    tier.execute_value_with_output(200_000, |args| print(&mut actual, args))
        .unwrap();
    assert_eq!(actual, reference);
    (tier.stats().clone(), *tier.root_stats())
}

#[test]
fn nested_collections_preserve_materialized_caller_slots() {
    let (native, roots) = compare(NESTED, "42\n");
    assert!(
        native.native_call_handoffs >= 2 && native.native_call_resumes >= 2,
        "{native:?}"
    );
    assert!(
        roots.mapped_handoffs > 0 && roots.mapped_resumes > 0,
        "{roots:?}"
    );
    assert!(
        roots.live_cell_slots > 0 && roots.cleared_cell_slots > 0,
        "{roots:?}"
    );
    assert!(roots.cleared_argument_cells > 0, "{roots:?}");
    assert_eq!(roots.conservative_frames, 0);
}

#[test]
fn osr_recovers_the_pre_guard_frame_before_collecting_conversion() {
    let (native, roots) = compare(LOOP, "513\n");
    assert!(
        native.native_osr_entries > 0 && native.slow_exits > 0,
        "{native:?}"
    );
    assert!(
        roots.mapped_osr > 0 && roots.mapped_guard_exits > 0,
        "{roots:?}"
    );
    assert!(roots.live_cell_slots > 0, "{roots:?}");
    assert_eq!(roots.conservative_frames, 0);
}

const REVOKE: &str = r#"
    function read(o,f){var n=o.x;return f(n)}
    function id(n){return n}
    function collect(n){fullGC();return n}
    function warm(){
        var p={x:7}, a=Object.create(p);
        var n=0;
        for(var i=0;i<40;i++)n=read(a,id);
        return n;
    }
    print(warm());
    print(read({x:41},collect));
    print(read({x:42},id));
"#;

#[test]
fn collection_revokes_a_dead_prototype_guard_during_a_native_continuation() {
    let script = compile(&REVOKE.encode_utf16().collect::<Vec<_>>()).unwrap();
    let mut tier = BaselineTier::new(&script);
    for run in 1..=2 {
        let mut actual = String::new();
        tier.execute_value_with_output(200_000, |args| print(&mut actual, args))
            .unwrap();
        assert_eq!(actual, "7\n41\n42\n");
        let stats = tier.root_stats();
        assert!(stats.invalidated_blocks >= run, "{stats:?}");
        assert!(stats.revoked_entries >= 2 * run, "{stats:?}");
        assert!(tier.compiled_block(Some(0)).is_none());
    }
}

const RETAIN: &str = r#"
    function read(o){return o.x}
    var p={x:7}, a=Object.create(p);
    for(var i=0;i<40;i++)read(a);
    edenGC();fullGC();
    p.x=42;print(read(a));
"#;

#[test]
fn live_prototype_survives_eden_full_and_repeated_realm_execution() {
    let script = compile(&RETAIN.encode_utf16().collect::<Vec<_>>()).unwrap();
    let mut tier = BaselineTier::new(&script);
    for _ in 0..2 {
        let mut actual = String::new();
        tier.execute_value_with_output(200_000, |args| print(&mut actual, args))
            .unwrap();
        assert_eq!(actual, "42\n");
        assert!(tier.compiled_block(Some(0)).is_some());
        assert_eq!(tier.root_stats().invalidated_blocks, 0);
        assert!(tier.stats().property_cache_hits > 0);
    }
    assert!(tier.stats().property_cache_invalidations > 0);
    assert_eq!(
        tier.stats().property_cache_invalidations,
        tier.block_stats(Some(0))
            .unwrap()
            .property_cache_invalidations
    );
}

const UNWIND: &str = r#"
    function send(o,f) { var keep=o.key; var value=o.value; return f(value,keep) }
    function identity(x){return x}
    function fail(x,key){edenGC(); fullGC();throw x[key]}
    var key=Symbol("key"), cell={n:42}, value={};
    value[key]=cell;
    for(var i=0;i<40;i++)send({key:key,value:value},identity);
    var count=0;
    var arg={key:key, get value(){ count++;fullGC();return value }};
    try { send(arg,fail) } catch(e) { print(e===cell,e.n,count) }
    print(send(arg,identity)===value,count);
"#;

#[test]
fn collecting_getter_and_exception_preserve_symbols_and_skip_failed_resume() {
    let (native, roots) = compare(UNWIND, "true 42 1\ntrue 2\n");
    assert!(
        native.native_property_handoffs > 0 && native.native_call_resumes > 0,
        "{native:?}"
    );
    assert_eq!(native.native_call_handoffs - native.native_call_resumes, 1);
    assert!(
        roots.live_cell_slots > 0 && roots.mapped_handoffs > 0,
        "{roots:?}"
    );
    assert_eq!(roots.conservative_frames, 0);
}

#[test]
fn guard_exit_budget_and_reentry_match_interpreted_execution() {
    let units = LOOP.encode_utf16().collect::<Vec<_>>();
    let script = compile(&units).unwrap();
    let native = compile(&units).unwrap();
    let mut tier = BaselineTier::new(&native);
    let mut low = 0;
    let mut high = 200_000;
    // Bound both the search and every individual execution.
    for _ in 0..18 {
        if high - low <= 1 {
            break;
        }
        let mid = (low + high) / 2;
        match script.execute_value(mid) {
            Ok(_) => high = mid,
            Err(jsc_rs::interpreter::Error::BudgetExceeded(_)) => low = mid,
            Err(e) => panic!("{e:?}"),
        }
    }
    assert_eq!(high - low, 1);
    for budget in [high, low, low - 3, high] {
        match (script.execute_value(budget), tier.execute_value(budget)) {
            (Ok(a), Ok(b)) => assert_eq!(a, b),
            (
                Err(jsc_rs::interpreter::Error::BudgetExceeded(a)),
                Err(jsc_rs::interpreter::Error::BudgetExceeded(b)),
            ) => assert_eq!(a, b),
            other => panic!("{other:?}"),
        }
    }
    assert!(tier.root_stats().mapped_guard_exits > 0);
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_gc_transcripts() {
    let shell = std::env::var_os("NATIVE_JSC").expect("set bounded NATIVE_JSC");
    for source in [NESTED, LOOP, REVOKE, RETAIN, UNWIND] {
        let result = std::process::Command::new(&shell)
            .args(["-e", source])
            .output()
            .unwrap();
        assert!(
            result.status.success() && result.stderr.is_empty(),
            "{result:?}"
        );
        let expected = std::str::from_utf8(&result.stdout).unwrap();
        compare(source, expected);
    }
}
