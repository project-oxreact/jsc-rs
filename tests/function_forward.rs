// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::{compiler::compile, interpreter::Error};
use std::process::Command;

const SOURCE: &str = r#"
function collect(a,b,c) { 'use strict'; return [this,a,b,c,arguments.length].join('|'); }
print(collect.call(2,3,4,5),collect['apply'](7,[8,,10]));
print(collect.call(),collect.apply(null,undefined),collect.apply(0,null));
let o={x:10};
function add(step=1) { return this.x+=step; }
print(add.call(o,5),add.apply(o,[3]),add.apply(o,[]));
let actual={__proto__:{1:20},length:'3.5',0:10};
print(collect.apply('key',actual));
function wrapper(){return collect.apply('args',arguments);}
print(wrapper(3,4,5,6));
function parent(){return ()=>this.x}
print(parent.call(o).call({x:42}));
let fn=add;
print(fn.call(o, (fn=collect,4)),o.x);
let order='';
function tag(letter,x){order+=letter;return x}
print(collect.apply(tag('A',1),tag('B',[2]),tag('C',4)),order);
try {collect.apply(null,1)}catch(e){print(e.name)}
try {collect.apply(null,{length:1n})}catch(e){print(e.name)}
try {(function(){throw 123}).call()}catch(e){print(e)}
function recur(n){return n?1+recur.apply(null,[n-1]):0}
print(recur(7));
let hooked=[1,2];
Object.defineProperty(hooked,0,{get(){hooked[1]=4;return 3}});
print(collect.apply('own',hooked));
let sparse=[,6];
Object.setPrototypeOf(sparse,{get 0(){return 5}});
print(Reflect.apply(collect,'proto',sparse));
"#;

#[test]
fn forward_script_calls() {
    let script = compile(&SOURCE.encode_utf16().collect::<Vec<_>>()).unwrap();
    let mut out = Vec::new();
    script
        .execute_value_with_output(10000, |args| {
            out.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        })
        .unwrap();
    assert_eq!(
        out,
        [
            "2|3|4|5|3 7|8||10|3",
            "||||0 ||||0 0||||0",
            "15 18 19",
            "key|10|20||3",
            "args|3|4|5|4",
            "19",
            "23 23",
            "1|2|||1 ABC",
            "TypeError",
            "TypeError",
            "123",
            "7",
            "own|3|4||2",
            "proto|5|6||2"
        ]
    );
}

#[test]
fn shadowed_call_and_apply_use_the_override() {
    let source = r#"
        function target() { return "target"; }
        function own() { return "own"; }
        target.call = own;
        let proto = function () { return "target"; };
        Object.setPrototypeOf(proto, { call: function () { return "proto"; } });
        [target.call(), proto.call()].join("|")
    "#;
    let script = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    assert_eq!(script.execute_value(1000).unwrap().to_string(), "own|proto");
}

#[test]
fn plain_arguments_are_charged_once() {
    let source = "function f(x){return x} let a=new Array(1200); a[0]=42; f.apply(null,a)";
    let code = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    assert!(matches!(
        code.execute_value(1100),
        Err(Error::BudgetExceeded(_))
    ));
    assert_eq!(code.execute_value(2000).unwrap().to_string(), "42");
}

#[test]
fn charge_argument_expansion() {
    let code = compile(
        &"function f(){} f.apply(null,{length:5000})"
            .encode_utf16()
            .collect::<Vec<_>>(),
    )
    .unwrap();
    assert!(matches!(
        code.execute_value(100),
        Err(Error::BudgetExceeded(_))
    ));
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn compare_forwarded_calls() {
    let mut results = Vec::new();
    for shell in [
        std::env::var_os("NATIVE_JSC").unwrap(),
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
