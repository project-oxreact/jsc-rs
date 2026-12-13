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
        r"let x=()=> ( 5  /*x*/ );let y=async n => ((n +1));return [x.toString(),y.toString(),(function \u0061(){}).toString()].join('|')",
        r"()=> ( 5  /*x*/ )|async n => ((n +1))|function \u0061(){}",
    ),
    (
        "let f=()=>{};delete Function.prototype.toString;let n=0;Object.defineProperty(f,Symbol.toStringTag,{get(){return 'tag'+ ++n}});return [f.toString(),String(f),f+''].join('|')",
        "[object tag1]|[object tag2]|[object tag3]",
    ),
    (
        "let t=Function.prototype.toString;let g=() => 3;Object.defineProperty(g,'text',{get:t});return g.text",
        "() => 3",
    ),
    (
        "function f(){}let t=f.toString;delete Function.prototype.toString;return [String(f),f+'',f.toString(),t.call(f)].join('|')",
        "[object Function]|[object Function]|[object Function]|function f(){}",
    ),
    (
        "function f(){}let a=[10,f].toLocaleString();f[Symbol.toPrimitive]=()=>{throw 1};let n=0;Object.defineProperty(f,'toString',{get(){++n;return function(){return this===f?42:0}}});return [a,[f].toLocaleString(),f.toLocaleString(),n].join('|')",
        "10,function f(){}|42|42|2",
    ),
    (
        "let g=createGlobalObject();let t=g.Function.prototype.toString;try{t.call(7)}catch(e){return [e instanceof g.TypeError,e instanceof TypeError,e.message].join('|')}",
        "true|false|Type error",
    ),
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

const CLASSES: &[Case] = &[
    (
        "let key='con'+'structor',local=9;let f=(()=>{})[key]('return typeof local');return f.toString()+'|'+f()",
        "function anonymous(\n) {\nreturn typeof local\n}|undefined",
    ),
    (
        "let k='con'+'structor',s='to'+'String';function f(){}let a=(()=>{})[k]('return 7'),b=f.constructor('return 8');return [a[s](),b[s](),f[s](),(()=>9)[s]()].join('|')",
        "function anonymous(\n) {\nreturn 7\n}|function anonymous(\n) {\nreturn 8\n}|function f(){}|()=>9",
    ),
    (
        "let g=createGlobalObject();let f=new g.Function('a //p','return a //body');let h=Reflect.construct(Function,['a','return a']);gc();return [f instanceof g.Function,f(2),f.toString(),g.Function.prototype.toString.call(h)].join('|')",
        "true|2|function anonymous(a //p\n) {\nreturn a //body\n}|function anonymous(a\n) {\nreturn a\n}",
    ),
    (
        "let A=(async()=>{}).constructor;let G=(async function*(){}).constructor;let a=A('x','return await x');let g=new G('x','yield x');gc();return [A.name,G.name,a.toString(),g.toString(),G.toString()].join('|')",
        "AsyncFunction|AsyncGeneratorFunction|async function anonymous(x\n) {\nreturn await x\n}|async function* anonymous(x\n) {\nyield x\n}|function AsyncGeneratorFunction() {\n    [native code]\n}",
    ),
    (
        "let C=(function(){})['constructor'];let f=C({toString(){return 'return 3'}});return f.toString()+'|'+f()",
        "function anonymous(\n) {\nreturn 3\n}|3",
    ),
    (
        "class C /* c */ { constructor (x){this.x=x} static /*s*/ m ( ) { } get x(){return 0} } let t=Function.prototype.toString;return [t.call(C),C.m.toString(),Object.getOwnPropertyDescriptor(C.prototype,'x').get.toString()].join('|')",
        "class C /* c */ { constructor (x){this.x=x} static /*s*/ m ( ) { } get x(){return 0} }|m ( ) { }|get x(){return 0}",
    ),
    (
        "class Base {} let Child=(((class  extends Base {/* 🐾 */ static async *[ 'g' ] (a){} })));return [Base,Child,Child.g].map(x=>String(x)).join('|')",
        "class Base {}|class  extends Base {/* 🐾 */ static async *[ 'g' ] (a){} }|async *[ 'g' ] (a){}",
    ),
    (
        "let C=eval('(class { #f ( ) {} m(){return this.#f} })');let f=new C().m();gc();return [C.toString(),f.toString()].join('|')",
        "class { #f ( ) {} m(){return this.#f} }|#f ( ) {}",
    ),
    (
        "let a=Function(),b=new Function('a','b /*x*/','return a+b');let G=(function*(){}).constructor;let c=G('x','yield x');fullGC();return [a,b,c].map(x=>x.toString()).join('|')",
        "function anonymous(\n) {\n\n}|function anonymous(a,b /*x*/\n) {\nreturn a+b\n}|function* anonymous(x\n) {\nyield x\n}",
    ),
    (
        "let f=Function('/*a*/ x','return [typeof anonymous, () => /*x*/ x]');let result=f(3);return result[0]+'|'+result[1].toString()",
        "undefined|() => /*x*/ x",
    ),
];
#[test]
fn class_and_dynamic_source() {
    compare(CLASSES, false)
}
#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn live_class_and_dynamic_source() {
    compare(CLASSES, true)
}

const NATIVE: &[Case] = &[
    (
        "let d=Object.getOwnPropertyDescriptor(RegExp,'input');let f=Object.getOwnPropertyDescriptor(RegExp,'$1').get;let p=Object.getOwnPropertyDescriptor(Object.prototype,'__proto__').get;delete f.name;gc();return [d.get.toString(),d.set.toString(),Function.prototype.toString.call(f),p.toString()].join('|')",
        "function input() {\n    [native code]\n}|function input() {\n    [native code]\n}|function $1() {\n    [native code]\n}|function get __proto__() {\n    [native code]\n}",
    ),
    (
        "let m=new WebAssembly.Module(new Uint8Array([0,97,115,109,1,0,0,0,1,4,1,96,0,0,3,2,1,0,7,5,1,1,102,0,0,10,4,1,2,0,11]));let f=new WebAssembly.Instance(m).exports.f;let t=createGlobalObject().Function.prototype.toString;gc();return [t.call(f),String(f),f.toString()].join('|')",
        "function 0() {\n    [native code]\n}|function 0() {\n    [native code]\n}|function 0() {\n    [native code]\n}",
    ),
    (
        "let t=Function.prototype.toString;return [t,Function.prototype,Function,Math.abs,Symbol,Symbol.for,Array.prototype[Symbol.iterator]].map(f=>t.call(f)).join('|')",
        "function toString() {\n    [native code]\n}|function () {\n    [native code]\n}|function Function() {\n    [native code]\n}|function abs() {\n    [native code]\n}|function Symbol() {\n    [native code]\n}|function for() {\n    [native code]\n}|function values() {\n    [native code]\n}",
    ),
    (
        "function foo(){}let a=foo.bind(null),b=a.bind(null);Object.defineProperty(a,'name',{get(){throw 1}});delete foo.name;gc();return [a.toString(),String(b)].join('|')",
        "function foo() {\n    [native code]\n}|function bound foo() {\n    [native code]\n}",
    ),
    (
        "let t=Function.prototype.toString;let p=Proxy.revocable(function hidden(){},{get(){throw 3},getPrototypeOf(){throw 4}});let a=t.call(p.proxy);p.revoke();fullGC();return [a,t.call(p.proxy),t.call(p.revoke)].join('|')",
        "function ProxyObject() {\n    [native code]\n}|function ProxyObject() {\n    [native code]\n}|function () {\n    [native code]\n}",
    ),
    (
        "let f=Math.max;Object.defineProperty(f,'name',{get(){throw 7}});let g=createGlobalObject();let t=g.Function.prototype.toString;let m=g.Set.prototype.add;delete m.name;gc();return [t.call(f),Function.prototype.toString.call(m),t.call(g.Math.max)].join('|')",
        "function max() {\n    [native code]\n}|function add() {\n    [native code]\n}|function max() {\n    [native code]\n}",
    ),
    (
        "let t=Function.prototype.toString;return [print,Promise.resolve,(function*(){})().next,Object.getOwnPropertyDescriptor(Map.prototype,'size').get,Symbol.prototype[Symbol.toPrimitive]].map(f=>t.call(f)).join('|')",
        "function print() {\n    [native code]\n}|function resolve() {\n    [native code]\n}|function next() {\n    [native code]\n}|function get size() {\n    [native code]\n}|function [Symbol.toPrimitive]() {\n    [native code]\n}",
    ),
    (
        "let g=createGlobalObject();let t=g.Function.prototype.toString;return [t.call(WebAssembly.Module),t.call(WebAssembly.validate),Function.prototype.toString.call(g.WebAssembly.Instance)].join('|')",
        "function Module() {\n    [native code]\n}|function validate() {\n    [native code]\n}|function Instance() {\n    [native code]\n}",
    ),
];
#[test]
fn native_functions() {
    compare(NATIVE, false)
}
#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn live_native_functions() {
    compare(NATIVE, true)
}

#[test]
fn source_calls_share_the_execution_budget() {
    let program = compile(&units(
        "function f(){}let t=Function.prototype.toString.bind(f);let n=0;for(let i=0;i<16;i++)n+=t().length;n",
    )).unwrap();
    assert_eq!(program.execute_value(100_000).unwrap().to_number(), 224.);
    assert!(matches!(
        program.execute_value(100),
        Err(jsc_rs::interpreter::Error::BudgetExceeded(_))
    ));
}

#[test]
fn bound_source_survives_a_job_and_collection() {
    let program = compile(&units(
        "function start(){let f=eval('(function job(){/* 🌱 */})');Promise.resolve(f).then(Function.prototype.call.bind(Function.prototype.toString)).then(s=>print(s))}start();fullGC()",
    )).unwrap();
    let mut output = Vec::new();
    program
        .execute_value_with_output(50_000, |args| {
            output.push(args[0].as_utf16().unwrap().to_vec());
        })
        .unwrap();
    assert_eq!(output, [units("function job(){/* 🌱 */}")]);
}

#[cfg(feature = "baseline-jit")]
#[test]
fn baseline_preserves_source() {
    for &(body, expected) in SCRIPT.iter().chain(CLASSES).chain(NATIVE) {
        let source = format!("let transcript = (()=>{{{body}}})(); transcript");
        let program = compile(&units(&source)).unwrap();
        let result =
            jsc_rs::baseline::execute_script_with_baseline_and_output(&program, 200_000, |_| {})
                .unwrap_or_else(|e| panic!("{source}: {e:?}"));
        assert_eq!(
            result.value.as_utf16().unwrap(),
            units(expected),
            "{source}"
        );
    }
}

#[test]
#[ignore = "requires pinned WEBKIT_SOURCE and bounded NATIVE_JSC"]
fn live_pinned_source_regressions() {
    let root = std::path::PathBuf::from(env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"))
        .join("JSTests/stress");
    for name in [
        "function-to-string.js",
        "function-toString-arrow.js",
        "arrowfunction-tostring.js",
        "function-body-to-string-before-parameter-syntax-check.js",
        "8bit-resolve-can-encounter-16bit-string.js",
    ] {
        let source = std::fs::read_to_string(root.join(name))
            .unwrap()
            .replace("testLoopCount", "3")
            .replace("i < 50", "i < 4");
        assert!(source.len() <= 4096, "{name}");
        let native = Command::new(env::var_os("NATIVE_JSC").expect("set bounded NATIVE_JSC"))
            .args(["-e", &source])
            .output()
            .unwrap();
        assert!(
            native.status.success() && native.stdout.is_empty(),
            "{name}: {native:?}"
        );
        let mut printed = false;
        compile(&units(&source))
            .unwrap_or_else(|e| panic!("{name}: {e:?}"))
            .execute_value_with_output(500_000, |_| printed = true)
            .unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert!(!printed, "{name}");
    }
}
