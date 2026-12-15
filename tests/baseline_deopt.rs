// SPDX-License-Identifier: BSD-3-Clause
#![cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]

use jsc_rs::{
    baseline::{
        BaselineTier,
        deopt::{Mode, WriteStats},
    },
    compiler::compile,
};

const GUARD: &str = r#"
    function add(a,b){var p=a+1,q=b+2;return p+q}
    for(var i=0;i<40;i++)add(i,3);
    print(add(5,"x"));
"#;
const CALL: &str = r#"
    function invoke(f,x){var a=x+2;var y=f(x);return a+y}
    function id(x){return x}
    function collect(x){fullGC();return x}
    for(var i=0;i<40;i++)invoke(id,i);
    print(invoke(collect,20));
"#;
const PROPERTY: &str = r#"
    function read(o,n){var t=n+1;return t+o.x}
    var obj={x:1};
    for(var i=0;i<40;i++)read(obj,i);
    print(read({get x(){edenGC();fullGC();return 21}},20));
"#;

fn run(source: &str, mode: Mode) -> (String, WriteStats) {
    let code = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    let mut tier = BaselineTier::new(&code);
    tier.set_recovery_mode(mode);
    let mut output = String::new();
    tier.execute_value_with_output(100_000, |args| {
        output.push_str(&args[0].try_display(64).unwrap());
        output.push('\n');
    })
    .unwrap();
    assert_eq!(tier.capacity_stats().resident.pins, 0);
    (output, tier.exit_writes())
}

#[test]
fn actual_exits_reduce_scalar_writes_without_replaying_effects() {
    for (name, source, expected) in [
        ("guard", GUARD, "6x2\n"),
        ("call", CALL, "42\n"),
        ("property", PROPERTY, "42\n"),
    ] {
        let (reference, full) = run(source, Mode::Full);
        let (actual, live) = run(source, Mode::Live);
        assert_eq!(reference, expected);
        assert_eq!(actual, reference);
        assert_eq!(live.last, full.last);
        assert_eq!(live.exits, full.exits);
        assert_eq!(full.considered(), full.written);
        assert_eq!(live.considered(), full.written);
        assert!(
            live.mapped > 0 && live.written < full.written,
            "{name} {live:?}"
        );
        println!(
            "{name} full={} live={} dead={} identical={}",
            full.written, live.written, live.dead, live.unchanged
        );
    }
}

#[test]
fn ftl_spills_preserve_boolean_branches_and_loop_carried_values() {
    use jsc_rs::ftl::FtlTier;
    let mut skipped = 0;
    for source in [
        "function f(a,b){let i=0;let s=0;while(i<a){s=s+b;i=i+1}return s}for(var k=0;k<40;k++)f(2,2);f(3,2147483647)",
        "function f(a,b){let x=a+1;let y=x+2;return y+b}for(var k=0;k<40;k++)f(k,2);f(0,2147483647)",
        "function f(a,b){let x=a+0.25;let y=b+1;return x+y}for(var k=0;k<40;k++)f(0.5,k);f(0.5,2147483647)",
        "function f(a,b){let ok=a<b;let q=a/b;if(ok)return q+1;return q}for(var k=0;k<40;k++)f(4,2);f(1,2)",
    ] {
        let execute = |mode| {
            let code = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
            let mut tier = FtlTier::new(&code);
            tier.set_recovery_mode(mode);
            let value = tier.execute_value(50000).unwrap();
            let writes = tier.exit_writes();
            assert_eq!(writes.exits, 1, "{source} {:?}", tier.stats());
            assert_eq!(
                writes.last.unwrap().pc,
                tier.stats().last_exit.unwrap().1.origin.offset
            );
            (value, writes)
        };
        let (reference, full) = execute(Mode::Full);
        let (actual, live) = execute(Mode::Live);
        assert_eq!(
            reference,
            compile(&source.encode_utf16().collect::<Vec<_>>())
                .unwrap()
                .execute_value(50000)
                .unwrap()
        );
        assert_eq!(actual, reference);
        assert_eq!(live.last, full.last);
        assert_eq!(live.mapped, 1, "{source} {live:?}");
        assert_eq!(live.considered(), full.written);
        skipped += live.dead;
        println!(
            "ftl full={} live={} dead={}",
            full.written, live.written, live.dead
        );
    }
    assert!(skipped > 0);
}

const VALUES: &str = r#"
    function hold(f,n,a,b,ok){var x=a,y=b,t=ok;var k=f(n);return inspect(k,x,y,t)}
    function inspect(k,x,y,t){return k+":"+1/x+":"+(y!==y)+":"+(t===true)}
    function id(x){return x}
    function collect(x){edenGC();fullGC();return x}
    for(var i=0;i<40;i++)hold(id,i,3,2,false);
    print(hold(collect,42,-0,NaN,true));
"#;
const ROOTS: &str = r#"
    function hold(f,o,k){var x=o,y=o,t=k;var z=f();return check(x,y,t,z)}
    function check(x,y,t,z){return x===y && x[t]===z}
    function id(){return 42}
    function collect(){edenGC();fullGC();return 42}
    var a=Symbol(),obj={};obj[a]=42;
    for(var i=0;i<40;i++)hold(id,obj,a);
    function test(){var k=Symbol(),o={};o[k]=42;return hold(collect,o,k)}
    print(hold(id,obj,a)+":"+test());
"#;
const HANDLER: &str = r#"
    var effects=0;
    function call(f,v){var t=v+1;return f(t)}
    function outer(f,n,o){var saved=n+2,alias=o;try{return call(f,n)}
        catch(e){return (alias===e)+":"+saved+":"+alias.n}
        finally{effects++}}
    function id(x){return x}
    var thrown={n:42};
    function fail(x){edenGC();fullGC();throw thrown}
    for(var i=0;i<40;i++)outer(id,i,thrown);
    print(outer(fail,40,thrown)+":"+effects);
"#;

#[test]
fn live_aliases_survive_nested_collection_and_abrupt_resume() {
    for (source, expected) in [
        (VALUES, "42:-Infinity:true:true\n"),
        (ROOTS, "true:true\n"),
        (HANDLER, "true:42:42:41\n"),
    ] {
        let (reference, full) = run(source, Mode::Full);
        let (actual, live) = run(source, Mode::Live);
        assert_eq!(reference, expected);
        assert_eq!(actual, reference);
        assert_eq!(live.last, full.last);
        assert_eq!(live.considered(), full.written);
        assert!(live.mapped > 0, "{live:?} {source}");
    }
}

#[test]
fn stack_overflow_unwinds_suspended_callers_and_allows_reentry() {
    // Finite even on hosts with a larger call limit. Only run against
    // this VM, where the JS activation budget is 256.
    let source = r#"
        function down(n){if(n===0)return 1;return down(n-1)+1}
        var x=0;for(var i=0;i<36;i++)x=down(2);
        try{down(270)}catch(e){if(e.name==="RangeError")x=40}
        fullGC(); x+down(1);
    "#;
    let build = || compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    let expected = build().execute_interpreted_value(50_000).unwrap();
    assert_eq!(expected.to_number(), 42.);
    for mode in [Mode::Live, Mode::Full] {
        let code = build();
        let mut tier = BaselineTier::new(&code);
        tier.set_recovery_mode(mode);
        assert_eq!(tier.execute_value(50_000).unwrap(), expected);
        assert!(tier.exit_writes().exits > 200, "{:?}", tier.exit_writes());
        assert_eq!(tier.capacity_stats().resident.pins, 0);
    }
}

#[test]
fn exit_budget_matches_interpreter_at_each_boundary() {
    let source = "function f(a,b){var p=a+1;return p+b}for(var i=0;i<40;i++)f(i,1);f(41,'x')";
    let build = || compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    let reference = build();
    let mut hi = 4096;
    let mut lo = 0;
    for _ in 0..12 {
        let mid = (lo + hi) / 2;
        match reference.execute_interpreted_value(mid) {
            Err(jsc_rs::interpreter::Error::BudgetExceeded(_)) => lo = mid,
            Ok(_) => hi = mid,
            result => panic!("unexpected {result:?}"),
        }
    }
    assert!(hi > 8 && hi < 4096);
    for mode in [Mode::Full, Mode::Live] {
        let code = build();
        let mut tier = BaselineTier::new(&code);
        tier.set_recovery_mode(mode);
        for budget in hi - 8..=hi {
            assert_eq!(
                tier.execute_value(budget),
                reference.execute_interpreted_value(budget),
                "budget={budget}"
            );
            assert_eq!(tier.capacity_stats().resident.pins, 0);
        }
        assert!(tier.exit_writes().exits > 0);
    }
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_exit_transcripts() {
    let shell = std::env::var_os("NATIVE_JSC").expect("set bounded NATIVE_JSC");
    for source in [GUARD, CALL, PROPERTY, VALUES, ROOTS, HANDLER] {
        let result = std::process::Command::new(&shell)
            .args(["-e", source])
            .output()
            .unwrap();
        assert!(
            result.status.success() && result.stderr.is_empty(),
            "{result:?}"
        );
        for mode in [Mode::Full, Mode::Live] {
            assert_eq!(run(source, mode).0.as_bytes(), result.stdout);
        }
    }
}

#[test]
fn compiled_handler_retains_even_exception_only_locals() {
    let source = r#"
        function f(callback,n){var saved=n+1;try{return callback(n)}catch(e){return saved+e}}
        function fail(){fullGC();throw 1}
        f(fail,40);
    "#;
    let code = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    let mut tier = BaselineTier::new(&code);
    tier.compile_requested(Some(0)).unwrap().unwrap();
    let actual = tier.execute_value(5_000).unwrap();
    assert_eq!(actual.to_number(), 42.);
    let counts = tier.exit_writes();
    assert!(counts.written > 0);
    assert_eq!(counts.mapped, 0);
    assert_eq!(counts.last.unwrap().function, Some(0));
}
