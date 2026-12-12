// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::compiler::compile;
use jsc_rs::interpreter::Error;
use std::process::Command;

const SOURCE: &str = r#"
function invoke(fn, x) { return fn(x); }
function twice(fn, x) { return invoke(fn, invoke(fn, x)); }
function recursive(n) {
    if (!n) return 1;
    let captured = n;
    return invoke(function (v) { return captured * recursive(v-1); }, n);
}
function check(action) {
    try { action(); } catch(e) { return e.name; }
    return 'missed';
}
function outer(n) {
    let total = 0;
    let result = twice(x => { total += x; return x+1; }, n);
    print(total, result);
}
outer(3); outer(9);
print(recursive(5), check(() => {throw new TypeError("caught");}));
function identities(a, b) {
    print(a === a, a === b, typeof a, JSON.stringify([a,b]));
}
identities(() => 1, () => 1);
function before(fn) { return fn(fn = 42); }
print(before(x => x+1));
function keep(fn) { let a=[fn]; return invoke(a[0], 4); }
print(keep(x => x * x));
function mapped(fn) { return fn(arguments[0] === fn); }
function strict(fn) { 'use strict'; arguments[0] = 0; return fn(42); }
print(mapped(flag => flag ? 42 : 0), strict(x => x));
function shadow(f) { return f(); }
function f(){return 0;}
print(shadow(()=>7), check(42));
"#;

#[test]
fn inline_callbacks_follow_the_defining_activation() {
    let script = compile(&SOURCE.encode_utf16().collect::<Vec<_>>()).unwrap();
    let mut output = Vec::new();
    script
        .execute_value_with_output(10000, |args| {
            output.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        })
        .unwrap();
    assert_eq!(
        output,
        [
            "7 5",
            "19 11",
            "120 TypeError",
            "true false function [null,null]",
            "43",
            "16",
            "42 42",
            "7 TypeError"
        ]
    );
}

#[test]
fn escaped_callback_cannot_reuse_an_unrelated_frame() {
    let source = r#"
        function pass(fn){return fn;}
        function invoke(fn){return fn();}
        function make(x){return pass(()=>x);}
        function unrelated(x, cb){return invoke(cb);}
        let saved = make(1);
        unrelated(2, saved);
    "#;
    let script = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    assert!(matches!(
        script.execute_value(1000),
        Err(Error::Unsupported {
            opcode: "op_call",
            ..
        })
    ));
}

#[test]
#[ignore = "requires NATIVE_JSC"]
fn callback_output_matches_native() {
    let mut results = Vec::new();
    for shell in [
        std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC"),
        env!("CARGO_BIN_EXE_jsc").into(),
    ] {
        let out = Command::new("timeout")
            .arg("15s")
            .arg(shell)
            .args(["-e", SOURCE])
            .output()
            .unwrap();
        assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
        results.push(out.stdout);
    }
    assert_eq!(results[0], results[1]);
}
