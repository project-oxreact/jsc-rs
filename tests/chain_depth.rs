// SPDX-License-Identifier: BSD-3-Clause
#![cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]

use jsc_rs::{
    baseline::BaselineTier,
    compiler::{Script, compile},
};
use std::time::Instant;

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

// Two timed executions per mode. Give short loop sites one additional
// untimed tier run to cross their entry threshold. Compilation
// of the Script is outside the timer, native admission is inside it.
fn measure(label: &str, src: &str) {
    let code = script(src);
    let mut results = Vec::new();
    let mut vm = [0; 2];
    for elapsed in &mut vm {
        let t = Instant::now();
        let result = code.execute_value(60000).unwrap();
        *elapsed = t.elapsed().as_nanos();
        results.push(result);
    }
    for active in [false, true] {
        let code = script(src);
        let mut tier = BaselineTier::new(&code);
        tier.set_active_calls(active);
        for (i, expected) in results.iter().enumerate() {
            if i == 1 && matches!(label, "capture" | "direct" | "indirect" | "poly" | "loop") {
                assert_eq!(&tier.execute_value(60000).unwrap(), expected);
            }
            let before = tier.stats().clone();
            let exits = tier.exit_writes().exits;
            let t = Instant::now();
            let actual = tier.execute_value(60000).unwrap();
            let elapsed = t.elapsed().as_nanos();
            assert_eq!(&actual, expected);
            assert_eq!(tier.capacity_stats().resident.pins, 0);
            let stats = tier.stats();
            assert_eq!(stats.inlined_call_hits, 0);
            let fast = stats.active_returns - before.active_returns;
            let moved = stats.chain_copy_words - before.chain_copy_words;
            let deopts = stats.direct_call_chain_deopts - before.direct_call_chain_deopts;
            let restored = tier.exit_writes().exits - exits;
            let calls = stats.direct_call_chain_entries - before.direct_call_chain_entries;
            let batches = stats.active_windows - before.active_windows;
            let fresh = stats.active_capture_refreshes - before.active_capture_refreshes;
            let scans = stats.graph_scans - before.graph_scans;
            let shadows = stats.shadow_frames - before.shadow_frames;
            let storage = stats.active_storage_words;
            let sides = stats.active_side_exits - before.active_side_exits;
            let peak = stats.active_peak_live_words;
            let cleared = stats.active_initialized_words - before.active_initialized_words;
            eprintln!(
                "{label} active={active} run={i} vm={}ns tier={elapsed}ns calls={calls} fast={fast} batches={batches} args={moved} deopts={deopts} writes={restored} fresh={fresh} live={peak} init={cleared} scans={scans} shadows={shadows} storage={storage} sides={sides}",
                vm[i]
            );
            if active && i == 1 {
                assert!(stats.active_peak_depth <= 128 && stats.active_storage_words <= 4096);
                if matches!(label, "tree" | "path" | "loop") {
                    assert!(stats.graph_returns > before.graph_returns, "{label}");
                    assert!(scans <= 1, "{label} rescanned {scans}");
                    assert_eq!(fast, calls);
                    assert_eq!(restored, 0);
                }
                if label == "loop" {
                    assert!(batches <= 5 && fast >= 264);
                }
                if label == "tree" {
                    assert!(stats.active_initialized_words < stats.active_storage_words);
                }
                if label == "deep" {
                    assert_eq!(fast, 270);
                    assert_eq!(restored, 0);
                    assert!(stats.active_peak_depth >= 90);
                    assert!(stats.active_depth_exits > 0);
                    // The first full descent touches positions 65..90
                    // for the first time, leaving 91..128 uninitialized.
                    assert!(stats.active_initialized_words < storage);
                    let used = stats.active_initialized_words;
                    assert_eq!(&tier.execute_value(60000).unwrap(), expected);
                    assert_eq!(tier.stats().active_initialized_words, used);
                }
                if label == "capture" {
                    assert!(fresh > 0);
                }
            }
            if !active {
                assert_eq!(fast, 0);
            }
            if i == 1 {
                assert!(calls > 0 || label == "capture");
            }
        }
    }
}

#[test]
fn direct() {
    measure(
        "direct",
        "function f(x,i){return (x+i)%65521}function loop(x){for(var i=0;i<60;i++)x=f(x,i);return x}var x=0;for(var j=0;j<4;j++)x=loop(x);x;",
    )
}
#[test]
fn indirect() {
    measure(
        "indirect",
        "function f(x,i){return (x+i)%65521}function loop(f,x){for(var i=0;i<60;i++)x=f(x,i);return x}var x=0;for(var j=0;j<4;j++)x=loop(f,x);x;",
    )
}
#[test]
fn polymorphic() {
    measure(
        "poly",
        "function f(x,i){return (x+i)%65521}function g(x,i){return x-i}function loop(f,g,x){for(var i=0;i<60;i++){var fn=(i&1)?f:g;x=fn(x,i)}return x}var x=0;for(var j=0;j<4;j++)x=loop(f,g,x);x;",
    )
}
#[test]
fn recursive() {
    measure(
        "deep",
        "function sum(n){if(n<=0)return 0;return sum(n-1)+n}var x=0;for(var i=0;i<3;i++)x+=sum(90);x;",
    )
}
#[test]
fn captured() {
    measure(
        "capture",
        "function make(b){const k=b;return function(a,x){return (a+x+k)%65521}} function loop(f,x){for(var i=0;i<60;i++)x=f(x,i);return x}var f=make(3),x=0;for(var j=0;j<4;j++)x=loop(f,x);x;",
    )
}
#[test]
fn multiple_returns() {
    measure(
        "tree",
        "function fib(n){if(n<2)return n;return fib(n-1)+fib(n-2)} var x=0;for(var i=0;i<4;i++)x+=fib(8);x;",
    )
}
#[test]
fn short_chain() {
    measure(
        "path",
        "function leaf(x){return (x+1)%32767}function mid(a){return leaf(a)+2}function outer(x){return mid(x)+3}function run(x){for(var i=0;i<22;i++)x=outer(x);return x}var x=0;for(var j=0;j<4;j++)x=run(x);x;",
    )
}

// Exit well below the first depth threshold with a trailing argument
// and an exception-only value. The caller's handler runs in the VM.
const THROW: &str = r#"
function descend(n,a,b,c,last){
    if(n===0){if(c)throw last;return a}
    return descend(n-1,a+1,b,c,last+1)+b;
}
var x=0;
for(var j=0;j<6;j++)x+=descend(10,1,2,false,0);
try{descend(77,0,1,true,100)}catch(e){fullGC();print(e)}finally{print(x)}
print(descend(5,1,2,false,1));
"#;

#[test]
fn reconstructs_only_live_locals_and_keeps_tail() {
    use jsc_rs::baseline::deopt::Mode;
    let code = script(THROW);
    for mode in [Mode::Live, Mode::Full] {
        let mut tier = BaselineTier::new(&code);
        tier.set_recovery_mode(mode);
        for _ in 0..2 {
            let mut out = Vec::new();
            tier.execute_value_with_output(40_000, |args| out.push(args[0].to_number()))
                .unwrap();
            assert_eq!(out, [177., 186., 16.]);
            assert_eq!(tier.capacity_stats().resident.pins, 0);
        }
        let stats = tier.stats();
        assert!(stats.shadow_frames >= 32);
        assert!(stats.shadow_local_words > 0);
        assert_eq!(
            stats.shadow_written_words == stats.shadow_local_words,
            mode == Mode::Full
        );
    }
}

const SECOND: &str = r#"
function tree(n,x,fail){
    if(n<=0){if(fail)throw x;return x}
    var a=tree(n-1,x+1,false);
    return a+tree(n-1,x+3,fail);
}
var total=0;
for(var j=0;j<3;j++)total+=tree(4,1,false);
try{tree(5,1,true)}catch(e){fullGC();print(e)}finally{print(total)}
print(tree(3,1,false));
"#;

const ACYCLIC: &str = r#"
function leaf(a,b,c,d){if(d<0)throw b+c;return a+b+c+d}
function middle(a,d){return leaf(a,2,a+4,d,19)+a}
function top(n){return middle(n,n)+7}
var total=0;
for(var j=0;j<40;j++)total+=top(1);
try{top(-2)}catch(e){edenGC();print(e)}finally{print(total)}
print(top(4));
"#;

fn transcript(tier: &mut BaselineTier<'_>) -> String {
    let mut out = String::new();
    tier.execute_value_with_output(60_000, |args| {
        out.push_str(&args[0].try_display(40).unwrap());
        out.push('\n');
    })
    .unwrap();
    assert_eq!(tier.capacity_stats().resident.pins, 0);
    out
}

#[test]
fn second_site_and_unequal_arities_survive_throw_gc_and_invalidation() {
    use jsc_rs::{baseline::deopt::Mode, interpreter::Error};
    for (source, expected) in [(SECOND, "16\n432\n56\n"), (ACYCLIC, "4\n680\n29\n")] {
        let code = script(source);
        for mode in [Mode::Live, Mode::Full] {
            let mut tier = BaselineTier::new(&code);
            tier.set_recovery_mode(mode);
            assert_eq!(transcript(&mut tier), expected);
            let before = tier.stats().clone();
            assert_eq!(transcript(&mut tier), expected);
            assert!(tier.stats().graph_returns > before.graph_returns);
            assert!(tier.stats().shadow_frames > before.shadow_frames);
            let stale = tier.code_watchpoint(Some(0)).unwrap();
            let mut count = 0;
            let result = tier.execute_value_with_output_result(60_000, |_| {
                count += 1;
                assert!(stale.invalidate());
                Err(Error::BudgetExceeded(73))
            });
            assert_eq!(result, Err(Error::BudgetExceeded(73)));
            assert_eq!(count, 1);
            assert_eq!(tier.capacity_stats().resident.pins, 0);
            assert_eq!(transcript(&mut tier), expected);
        }
    }
}

#[test]
fn quota_exit_reuses_first_child_result() {
    let code = script("function fib(n){if(n<2)return n;return fib(n-1)+fib(n-2)} fib(11);");
    let expected = code.execute_value(20_000).unwrap();
    let mut tier = BaselineTier::new(&code);
    for _ in 0..2 {
        assert_eq!(tier.execute_value(20_000).unwrap(), expected);
    }
    let s = tier.stats();
    assert!(s.graph_returns >= 256 && s.active_quota_exits > 0 && s.shadow_frames > 0);
    assert_eq!(tier.capacity_stats().resident.pins, 0);
}

#[test]
fn refuses_unproven_effects_and_evicted_edges() {
    use jsc_rs::baseline::capacity::Limits;
    let effect = script(
        "var hits=0;var o={get x(){hits++;if(hits===27)fullGC();return 7}}; function leaf(n){return n+o.x}function middle(n){return leaf(n)+1}function outer(n){return middle(n)+2}var total=0;for(var j=0;j<40;j++)total+=outer(j);print(hits);print(total);",
    );
    let mut tier = BaselineTier::new(&effect);
    for _ in 0..2 {
        assert_eq!(transcript(&mut tier), "40\n1180\n");
    }
    assert_eq!(tier.stats().graph_returns, 0);
    let code = script(ACYCLIC);
    for entries in [1, 2] {
        let mut tier = BaselineTier::with_limits(
            &code,
            Limits {
                entries,
                ..Default::default()
            },
        );
        assert_eq!(transcript(&mut tier), "4\n680\n29\n");
        assert_eq!(tier.stats().graph_returns, 0);
        assert!(tier.capacity_stats().peak.entries <= entries);
    }
}

#[test]
fn budget_and_stack_limits_survive_multiple_returns() {
    use jsc_rs::interpreter::Error;
    let code = script("function f(n){if(n<2)return n;return f(n-1)+f(n-2)} f(6);");
    let mut tier = BaselineTier::new(&code);
    for _ in 0..2 {
        assert_eq!(tier.execute_value(5000), code.execute_value(5000));
    }
    for budget in (28..450).step_by(17) {
        assert_eq!(
            tier.execute_value(budget),
            code.execute_value(budget),
            "{budget}"
        );
        assert_eq!(tier.capacity_stats().resident.pins, 0);
    }
    assert!(tier.stats().budget_exits > 0 && tier.stats().graph_returns > 0);
    let code = script(
        "function f(n){if(n<=0)return n;if(n&1)return f(n-1)+1;return f(n-1)+2} f(20);f(270);",
    );
    let mut tier = BaselineTier::new(&code);
    assert_eq!(code.execute_value(20_000), Err(Error::StackOverflow));
    for _ in 0..2 {
        assert_eq!(tier.execute_value(20_000), Err(Error::StackOverflow));
        assert_eq!(tier.capacity_stats().resident.pins, 0);
    }
    assert!(tier.stats().shadow_frames >= 32);
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_shadow_transcripts() {
    let shell = std::env::var_os("NATIVE_JSC").expect("set bounded NATIVE_JSC");
    for source in [THROW, SECOND, ACYCLIC] {
        let result = std::process::Command::new(&shell)
            .args(["-e", source])
            .output()
            .unwrap();
        assert!(result.status.success() && result.stderr.is_empty());
        let code = script(source);
        let mut tier = BaselineTier::new(&code);
        for _ in 0..2 {
            assert_eq!(transcript(&mut tier).as_bytes(), result.stdout);
        }
    }
}
#[test]
fn hot_acyclic_loop() {
    measure(
        "loop",
        "function leaf(x){return (x+1)%32767}function mid(a){return leaf(a)+2}function outer(x){return mid(x)+3}function run(x){for(var i=0;i<60;i++)x=outer(x);return x}var x=0;for(var j=0;j<4;j++)x=run(x);x;",
    )
}

// Forward diamonds share a leaf at different call sites. Its second
// invocation omits a formal that the first invocation supplied.
#[test]
fn shared_leaf_uses_disjoint_banks_and_restores_missing_formals() {
    let source = r#"
function leaf(a,b){if(b===undefined)return a;return a+b}
function left(x){return leaf(x,4)+x}
function right(x){return leaf(x+2)+1}
function outer(x){return left(x)+right(x)}
var total=0;for(var i=0;i<54;i++)total+=outer(i); total;
"#;
    // One variant has an inlining dependency in left. The other
    // uses scalar modulo so that both arms take real call edges.
    for (source, inline) in [
        (source.to_owned(), true),
        (source.replace("return a+b}", "return (a+b)%65521}"), false),
    ] {
        let code = script(&source);
        let result = code.execute_value(20000).unwrap();
        let mut tier = BaselineTier::new(&code);
        // A two-level inline in outer can otherwise remove both calls
        // before left gets its own compilation request.
        tier.compile_requested(Some(1)).unwrap().unwrap();
        for _ in 0..2 {
            assert_eq!(tier.execute_value(20000).unwrap(), result);
            assert_eq!(tier.capacity_stats().resident.pins, 0);
        }
        let s = tier.stats();
        assert_eq!(
            tier.compiled_block(Some(1))
                .unwrap()
                .inlined_callees()
                .contains(&0),
            inline
        );
        if inline {
            assert_eq!(s.graph_returns, 0);
        } else {
            assert!(s.graph_returns >= 4 * 54);
            assert_eq!(s.active_peak_depth, 2);
            assert!(s.active_storage_words <= 2 * (64 + 3));
        }
    }
}
