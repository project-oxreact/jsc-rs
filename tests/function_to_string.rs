// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::compiler::compile;
use std::{env, process::Command};

type Case = (&'static str, &'static str);

fn units(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn run(source: &[u16]) -> Vec<u16> {
    let script =
        compile(source).unwrap_or_else(|e| panic!("{e:?}: {}", String::from_utf16_lossy(source)));
    let value = script
        .execute_value(200_000)
        .unwrap_or_else(|e| panic!("{e:?}: {}", String::from_utf16_lossy(source)));
    value.as_utf16().expect("string result").to_vec()
}

fn compare(cases: &[Case], live: bool) {
    for &(body, expected) in cases {
        let source = format!("let transcript = (()=>{{{body}}})(); transcript");
        let actual = run(&units(&source));
        assert_eq!(String::from_utf16(&actual).unwrap(), expected, "{source}");
        if live {
            // Compare code units without trimming whitespace, escaping source
            // text, or relying on either shell's UTF-8 output conversion.
            let probe = format!(
                "{source}; if(typeof transcript!=='string'||transcript.length>1024)throw 1;let out=[];for(let i=0;i<transcript.length;i++)out.push(transcript.charCodeAt(i));print(out.join(','))"
            );
            let output = Command::new(env::var_os("NATIVE_JSC").expect("set bounded NATIVE_JSC"))
                .args(["-e", &probe])
                .output()
                .unwrap();
            assert!(output.status.success(), "{source}: {output:?}");
            let line = String::from_utf8(output.stdout).unwrap();
            let native: Vec<u16> = line
                .trim_end()
                .split(',')
                .map(|s| s.parse().unwrap())
                .collect();
            assert_eq!(actual, native, "{source}");
        }
    }
}

const SCRIPT: &[Case] = &[
    (
        "/* 🗺 */ function  f /*keep*/ (a,b=2) {\r\n  /* 🦀 */ return a+b;\n }  return f.toString()",
        "function  f /*keep*/ (a,b=2) {\r\n  /* 🦀 */ return a+b;\n }",
    ),
    (
        "let f= (( x /*a*/ => ( x + 1 )  )); let t=Function.prototype.toString;return [t.call(f),t.apply(f,[]),t.bind(f)(),Reflect.apply(t,f,[])].join('|')",
        "x /*a*/ => ( x + 1 )|x /*a*/ => ( x + 1 )|x /*a*/ => ( x + 1 )|x /*a*/ => ( x + 1 )",
    ),
    (
        "let o={ m /*c*/ (a){}, ['x' ] ( ){}, get q ( ){return 1},set q (x) {} };let d=Object.getOwnPropertyDescriptor(o,'q');return [o.m,o.x,d.get,d.set].map(Function.prototype.call.bind(Function.prototype.toString)).join('|')",
        "m /*c*/ (a){}|['x' ] ( ){}|get q ( ){return 1}|set q (x) {}",
    ),
    (
        "function* g ( ){ yield 1 } async function  a(){await 1} let b=async  (x)=> x; let c=async function* (){};return [g.toString(),a.toString(),b.toString(),c.toString()].join('|')",
        "function* g ( ){ yield 1 }|async function  a(){await 1}|async  (x)=> x|async function* (){}",
    ),
    (
        "let t=Function.prototype.toString;let d=Object.getOwnPropertyDescriptor(Function.prototype,'toString');let a=[t.name,t.length,d.writable,d.enumerable,d.configurable];for(let x of [undefined,null,3,{},'x'])try{t.call(x)}catch(e){a.push(e.name,e.message)}return a.join('|')",
        "toString|0|true|false|true|TypeError|Type error|TypeError|Type error|TypeError|Type error|TypeError|Type error|TypeError|Type error",
    ),
    (
        "function make(){return function /*X*/( ) {return 4}}let x=make(),t=x.toString;Object.defineProperty(x,'name',{get(){throw 1}});x.toString=()=> 'override';fullGC();return [String(x),t.call(x)].join('|')",
        "override|function /*X*/( ) {return 4}",
    ),
    (
        "let a=eval('(function q(  ) { /*a*/ })');let b=eval('x => x');let g=createGlobalObject();let h=g.eval('(x => /* ☃ */ x)');fullGC();return [g.Function.prototype.toString.call(a),b.toString(),Function.prototype.toString.call(h)].join('|')",
        "function q(  ) { /*a*/ }|x => x|x => /* ☃ */ x",
    ),
];

#[test]
fn compiled_functions() {
    compare(SCRIPT, false)
}
#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn live_compiled_functions() {
    compare(SCRIPT, true)
}
#[test]
fn unpaired_surrogate_and_nul() {
    let mut text = units("function f(){/*");
    text.extend([0xd800, 0, 0xdfff]);
    text.extend(units("*/}"));
    let mut source = text.clone();
    source.extend(units("; f.toString()"));
    assert_eq!(run(&source), text);
}
