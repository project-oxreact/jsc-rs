// SPDX-License-Identifier: BSD-3-Clause
#![cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]

use jsc_rs::{
    baseline::{BaselineTier, capacity::Limits},
    compiler::{Script, compile},
    interpreter::Error,
};
fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}
const DRIFT: &str = r#"
function make(b){const step=b;return function(x){return (x+step)%65521}}
function loop(f,g,n){for(var i=0;i<48;i++){var which=i===38?g:f;n=which(n)}return n}
var f=make(2),g=make(7);
for(var j=0;j<4;j++)loop(f,f,j);
fullGC();print(loop(f,g,0));edenGC();print(loop(g,f,0));
"#;
const EXIT: &str = r#"
function make(b){const step=b;return function(x,i){if(i<0)throw x+step;return (x+step)%65521}}
function loop(f,k){var x=0;for(var i=0;i<52;i++)x=f(x,k===i?-1:i);return x}
var f=make(3);
for(var j=0;j<4;j++)loop(f,-1);
try{loop(f,40)}catch(e){fullGC();print(e)}finally{print("finally")}
print(loop(f,-1));
"#;
const PAIR: &str = r#"
const bias=2;
function ping(n,x,fail){if(n<=0){if(fail)throw x;return x}return pong(fail,n-1,x+bias,true)+1}
function pong(fail,n,x,tail){if(n<=0)return x;return ping(n-1,x+bias,fail)+2}
for(var j=0;j<7;j++)ping(10,j,false);
try{ping(42,0,true)}catch(e){edenGC();print(e)}finally{print("end")}
print(ping(12,0,false));
"#;
const MUTABLE: &str = r#"
function make(x){let step=x;return function(n){step++;return (n+step)%65521}}
function loop(f){var x=0;for(var i=0;i<48;i++)x=f(x);return x}
var f=make(0);for(var i=0;i<4;i++)loop(f);print(loop(f));
"#;
const OBJECT: &str = r#"
function make(x){const step=x;return function(n){return (n+step)%65521}}
function loop(f){var x=0;for(var i=0;i<36;i++)x=f(x);return x}
var count=0;var f=make({valueOf(){count++;if(count===92){fullGC();throw count}return 1}});
try{for(var i=0;i<4;i++)loop(f)}catch(e){print(e)}print(count);
"#;
const TDZ: &str = r#"
function read(x){return (x+step)%65521}
function loop(){var x=0;for(var i=0;i<40;i++)x=read(x);return x}
try{loop()}catch(e){print(e.name)}
const step=7;for(var j=0;j<4;j++)loop();print(loop());
"#;
fn output(tier: &mut BaselineTier<'_>) -> String {
    let mut text = String::new();
    tier.execute_value_with_output(50000, |args| {
        text.push_str(&args[0].try_display(32).unwrap());
        text.push('\n');
    })
    .unwrap();
    assert_eq!(tier.capacity_stats().resident.pins, 0);
    text
}
const BITS: &str = r#"
function make(v){const k=v;return function(n){if(n<0)return n;return k}}
function loop(fn){var x=0;for(var i=0;i<40;i++)x=fn(i);return x}
var a=make(-0),b=make(0),c=make(NaN);
for(var j=0;j<4;j++)loop(a);
fullGC();print(1/loop(a));print(1/loop(b));print(loop(c));
"#;
const EXIT_TEXT: &str = "123\nfinally\n156\n";
const PAIR_TEXT: &str = "84\nend\n42\n";
const CASES: [(&str, &str); 7] = [
    (BITS, "-Infinity\nInfinity\nNaN\n"),
    (DRIFT, "101\n331\n"),
    (EXIT, EXIT_TEXT),
    (PAIR, PAIR_TEXT),
    (MUTABLE, "10392\n"),
    (OBJECT, "92\n92\n"),
    (TDZ, "ReferenceError\n280\n"),
];
#[test]
fn identity_tdz_and_effects() {
    for (source, expected) in CASES {
        let code = script(source);
        for active in [false, true] {
            let mut tier = BaselineTier::new(&code);
            tier.set_active_calls(active);
            assert_eq!(output(&mut tier), expected, "{source}");
            if active && [DRIFT, EXIT, PAIR, BITS].contains(&source) {
                assert!(
                    tier.stats().active_scope_reads > 0,
                    "{source} {:?}",
                    (0..3)
                        .map(|i| (
                            tier.refusal(Some(i)),
                            tier.code_watchpoint(Some(i)).is_some()
                        ))
                        .collect::<Vec<_>>()
                );
                if source == EXIT || source == PAIR {
                    assert!(tier.stats().active_side_exits > 0, "{source}")
                }
            }
            if [MUTABLE, OBJECT].contains(&source) {
                assert_eq!(tier.stats().active_scope_reads, 0)
            }
        }
    }
}

#[test]
fn returning_through_revoked_versions_does_not_replay() {
    let code = script(EXIT);
    code.execute_value_with_output(50000, |_| {}).unwrap();
    let mut tier = BaselineTier::new(&code);
    assert_eq!(output(&mut tier), EXIT_TEXT);
    assert!(tier.stats().active_side_exits > 0);
    let guards = [1, 2].map(|i| {
        tier.code_watchpoint(Some(i))
            .unwrap_or_else(|| panic!("block {i} {:?}", tier.refusal(Some(i))))
    });
    let result = tier.execute_value_with_output_result(50000, |args| {
        assert_eq!(args[0].to_number(), 123.);
        for guard in &guards {
            assert!(guard.invalidate())
        }
        Err(Error::BudgetExceeded(91))
    });
    assert_eq!(result, Err(Error::BudgetExceeded(91)));
    assert_eq!(tier.capacity_stats().resident.pins, 0);
    assert_eq!(output(&mut tier), EXIT_TEXT);
}

#[test]
fn asymmetric_budget_and_version_pressure() {
    let code = script(PAIR);
    for entries in [1, 2] {
        let mut tier = BaselineTier::with_limits(
            &code,
            Limits {
                entries,
                ..Default::default()
            },
        );
        for _ in 0..2 {
            assert_eq!(output(&mut tier), PAIR_TEXT)
        }
        assert!(tier.capacity_stats().peak.entries <= entries);
        if entries == 1 {
            assert_eq!(tier.stats().active_returns, 0)
        }
    }
}
#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_captured_calls() {
    let shell = std::env::var_os("NATIVE_JSC").expect("bounded native shell");
    for (source, expected) in CASES {
        let native = std::process::Command::new(&shell)
            .args(["-e", source])
            .output()
            .unwrap();
        assert!(native.status.success() && native.stderr.is_empty());
        assert_eq!(native.stdout, expected.as_bytes());
        let code = script(source);
        assert_eq!(output(&mut BaselineTier::new(&code)), expected);
    }
}

#[test]
fn alternating_budget_matches_vm_through_deep_recovery() {
    let code = script(
        r#"
    const bias=3;
    function left(n,x){if(n<=0)return x;return right(x+bias,n-1,true)+1}
    function right(x,n,tail){if(n<=0)return x;return left(n-1,x+bias)+2}
    left(43,0);
    "#,
    );
    let mut tier = BaselineTier::new(&code);
    for _ in 0..2 {
        assert_eq!(tier.execute_value(6000), code.execute_value(6000));
    }
    let before = tier.stats().active_side_exits;
    for budget in (250..258).chain([47, 90, 360, 415, 486, 514, 590, 678, 790, 940]) {
        assert_eq!(
            tier.execute_value(budget),
            code.execute_value(budget),
            "budget {budget}"
        );
        assert_eq!(tier.capacity_stats().resident.pins, 0);
    }
    assert!(tier.stats().active_scope_reads > 0);
    assert!(tier.stats().active_side_exits > before);
    assert_eq!(tier.execute_value(6000), code.execute_value(6000));
}

#[test]
fn overflow_recovers_all_alternating_frames() {
    let code = script(
        r#"
    const bias=3;
    function left(n,x){if(n<=0)return x;return right(x+bias,n-1,true)+1}
    function right(x,n,tail){if(n<=0)return x;return left(n-1,x+bias)+2}
    for(var i=0;i<6;i++)left(8,0);
    try{left(268,0)}catch(e){print(e.name)}
    fullGC();print(left(2,0));
    "#,
    );
    let mut tier = BaselineTier::new(&code);
    for _ in 0..2 {
        assert_eq!(output(&mut tier), "RangeError\n9\n");
    }
    assert!(tier.stats().active_scope_reads > 0);
}
