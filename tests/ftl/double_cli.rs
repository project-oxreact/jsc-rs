// SPDX-License-Identifier: BSD-3-Clause
use super::shell;

fn differential(source: &str) -> String {
    let output = std::process::Command::new("timeout")
        .arg("15s")
        .arg(std::env::var_os("NATIVE_JSC").expect("bounded NATIVE_JSC"))
        .args(["-e", source])
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output.status);
    let (ok, expected, message) = shell(&["-e", source]);
    assert!(ok, "{message}");
    assert_eq!(expected.as_bytes(), output.stdout);
    let (ok, result, stats) = shell(&["--ftl-jit", "--ftl-jit-stats", "-e", source]);
    assert!(ok, "{stats}");
    assert_eq!(result, expected);
    assert!(stats.contains("errors=0"), "{stats}");
    stats
}
fn count(stats: &str, key: &str) -> usize {
    stats
        .split_whitespace()
        .find_map(|word| {
            let (name, n) = word.split_once('=')?;
            (name == key).then(|| n.parse().unwrap())
        })
        .unwrap()
}

#[test]
#[ignore = "requires bounded RUST_SHELL and NATIVE_JSC"]
fn mixed_numbers_and_unordered_predicates() {
    let stats = differential(
        "
        function scale(x,y){return x*2.5+y}
        function div(x,y){return x/y}
        function le(x,y){return x<=y}
        function ne(x,y){return x!==y}
        for(var i=0;i<40;i++){scale(i,0.5);div(1.5,i);le(0.5,i);ne(0.5,i)}
        print(scale(-10,0.5),scale(0.25,2));
        print(div(1.5,0),div(-1.5,0),div(-0,0),1/div(-0,2));
        print(le(NaN,1),le(-0,0),ne(NaN,1),ne(-0,0));
        let calls=0;
        print(scale({valueOf(){calls++;return 3}},0.5),calls);
    ",
    );
    assert_eq!(count(&stats, "compiled"), 5, "{stats}");
    assert!(count(&stats, "returns") >= 12, "{stats}");
    assert_eq!(count(&stats, "guards"), 1, "{stats}");
}

#[test]
#[ignore = "requires bounded RUST_SHELL and NATIVE_JSC"]
fn widened_osr_and_overflow() {
    let stats = differential(
        "
        function sum(n,b){var x=0;for(var i=0;i<n;i++)x=x+b;return x}
        function overflow(n,b){var x=0;var y=0;for(var i=0;i<n;i++){x=x+b;y=y+4200000}return x+y}
        print(sum(580,0.25),sum(2,0.75));
        print(overflow(521,0.25));
    ",
    );
    assert_eq!(count(&stats, "osr"), 2, "{stats}");
    assert_eq!(count(&stats, "slow_exits"), 1, "{stats}");
    assert_eq!(count(&stats, "returns"), 2, "{stats}");
}

#[test]
#[ignore = "requires bounded RUST_SHELL and NATIVE_JSC"]
fn conversion_retry_preserves_effects() {
    let stats = differential(
        "
        function mask(x){return (x+0.5)|0}
        for(var i=0;i<40;i++)mask(1.5);
        print(mask(2.5),mask(-2.75),mask(NaN),mask(Infinity));
        let trace='';
        let o={valueOf(){trace=trace+'v';return 7.25}};
        print(mask(o),trace);
    ",
    );
    assert_eq!(count(&stats, "slow_exits"), 3, "{stats}");
    assert_eq!(count(&stats, "guards"), 1, "{stats}");
    assert!(count(&stats, "returns") > 0);
}

#[test]
#[ignore = "requires bounded RUST_SHELL and NATIVE_JSC"]
fn remainder_and_signed_zero() {
    let stats = differential(
        "
        function rem(x,y){return x%y}
        for(var i=0;i<40;i++)rem(2.25,1.5);
        print(rem(1.5,0.25),1/rem(-4.5,1.5),rem(1,0.1));
        print(rem(2.25,0),rem(1.125,Infinity),rem(Infinity,2.5));
    ",
    );
    assert_eq!(count(&stats, "compiled"), 3, "{stats}");
    assert_eq!(count(&stats, "slow_exits"), 0, "{stats}");
    assert!(count(&stats, "returns") >= 10);
}

#[test]
#[ignore = "requires bounded RUST_SHELL and NATIVE_JSC"]
fn changing_live_loops_and_widened_entry() {
    let stats = differential(
        "
        function f(n,b){var k=0;while(k<2){print(k);k++}
            var x=0;for(var i=0;i<n;i++)x=x+b;return x}
        print(f(520,4250000),f(7,0.5),f(8,2));
        print(f(2,{valueOf(){print('coerce');return 3}}));
        function q(x){return 1/x}
        for(var i=0;i<52;i++)q(2);
        print(q(2),q(-0),q(NaN));
    ",
    );
    assert!(count(&stats, "osr") >= 3, "{stats}");
    assert_eq!(count(&stats, "slow_exits"), 9, "{stats}");
}
