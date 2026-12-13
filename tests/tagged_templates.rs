// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::{compiler::compile, interpreter::Error};
use std::{env, process::Command};

type Case = (&'static str, &'static str);

fn units(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn output(source: &str) -> String {
    let script = compile(&units(source)).unwrap_or_else(|e| panic!("{e:?}: {source}"));
    let mut lines = Vec::new();
    script
        .execute_value_with_output(500_000, |args| {
            lines.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        })
        .unwrap_or_else(|e| panic!("{e:?}: {source}"));
    lines.join("\n")
}

fn native(source: &str) -> String {
    let result = Command::new(env::var_os("NATIVE_JSC").expect("set bounded NATIVE_JSC"))
        .args(["-e", source])
        .output()
        .unwrap();
    assert!(result.status.success(), "{source}: {result:?}");
    let text = String::from_utf8(result.stdout).unwrap();
    text.strip_suffix('\n').unwrap_or(&text).to_owned()
}

fn check(cases: &[Case], live: bool) {
    for &(source, expected) in cases {
        let actual = output(source);
        assert_eq!(actual, expected, "{source}");
        if live {
            assert_eq!(native(source), actual, "{source}");
        }
    }
}

const BASIC: &[Case] = &[
    (
        r#"let t={toString(){throw 2}};try{t`x${String(1)}`}catch(e){print(e.message)}try{(null?.t)``}catch(e){print(e.message)}"#,
        "Object is not a function (near '...t`x${String(1)}`...')\nundefined is not a function (near '...(null?.t)``...')",
    ),
    (
        r#"let t=a=>a;let r=t`\u{}${1}\0${2}\9${3}\u{10000000}${4}\xG${5}\07`;print(JSON.stringify(r),JSON.stringify(r.raw))"#,
        r#"[null,"\u0000",null,null,null,null] ["\\u{}","\\0","\\9","\\u{10000000}","\\xG","\\07"]"#,
    ),
    (
        r#"function t(a){return function(){this.x=a[0]}}print(new t`abc`().x,eval`a`[0]);let f=a=>a;class A{x=f`x`;static m(){return f`x`}}let a=new A,b=new A;function g(x=f`x`){return x}print(a.x===b.x,a.x!==A.m(),g()===g(),g()!==b.x)"#,
        "abc a\ntrue true true true",
    ),
    (
        r#"function tag(a,...v){print(JSON.stringify(a),JSON.stringify(a.raw),v.length,v[0]===o,v[1]===s)}let o={toString(){throw 42}},s=Symbol();tag`\x61${o}\n${s}`"#,
        r#"["a","\n",""] ["\\x61","\\n",""] 2 true true"#,
    ),
    (
        r#"function t(s){print(s.length,JSON.stringify(s),JSON.stringify(s.raw),0 in s,s[0]===undefined)}t`\x${0}\u{110000}${1}\8${2}x${3}\u0`"#,
        r#"5 [null,null,null,"x",null] ["\\x","\\u{110000}","\\8","x","\\u0"] true true"#,
    ),
    (
        r#"function tag(a){let r=a.raw;print(Array.isArray(a),Array.isArray(r),Object.isFrozen(a),Object.isFrozen(r),Object.getPrototypeOf(a)===Array.prototype,Object.getOwnPropertyNames(a).join(),Object.keys(r).join());for(let o of [a,r])for(let k of ['0','length']){let d=Object.getOwnPropertyDescriptor(o,k);print(k,d.writable,d.enumerable,d.configurable)}let d=Object.getOwnPropertyDescriptor(a,'raw');print(d.value===r,d.writable,d.enumerable,d.configurable)}tag`a${1}b`"#,
        "true true true true true 0,1,length,raw 0,1\n0 false true false\nlength false false false\n0 false true false\nlength false false false\ntrue false false false",
    ),
    (
        r#"let n=0;let o={get t(){n=n*10+1;return function(a,x){n=n*10+3;print(this===o,x,n)}}};let k={toString(){n=4;return 't'}};o[k]`x${n=n*10+2}`;let f=function(a,x){print(x)};f`${f=7}`"#,
        "true 412 4123\n7",
    ),
    (
        r#"function t(a,x){'use strict';return this}let o={t};print(t``===undefined,(o.t)``===o,(0,o.t)``===undefined,(o?.t)``===o);let log='';try{(null?.[log+='k'])`${log+='a'}`}catch(e){print(e.name,log)}"#,
        "true true true true\nTypeError a",
    ),
    (
        r#"let a='';let o={get t(){throw 4}};try{o.t`${a+='s'}`}catch(e){print(e,a.length)}try{(1)`${a+='x'}`}catch(e){print(e.name,a)}function bad(){throw 9}try{(()=>{a+='c'})`${bad()}${a+='z'}`}catch(e){print(e,a)}"#,
        "4 0\nTypeError x\n9 x",
    ),
    (
        r#"function t(a,x){return a[0]+x+a[1]}print(t`a${t`b${3}c`}d`);function outer(a){return b=>a[0]+b[0]}print(outer`x``y`);print((a=>()=>a[0])`q`())"#,
        "ab3cd\nxy\nq",
    ),
    (
        r#"function tag(s){return s}function f(n){let a=tag`x`;return n?a===f(n-1)&&a:a}let a=f(3);gc();print(a===f(0),a!==tag`x`,a.raw===f(1).raw);function make(){return ()=>tag`x`}print(make()()===make()())"#,
        "true true true\ntrue",
    ),
];

#[test]
fn tagged_calls() {
    check(BASIC, false)
}
#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn live_tagged_calls() {
    check(BASIC, true)
}

#[test]
fn code_units_and_line_terminators() {
    let mut text = units("function t(a){return a[0]+'|'+a.raw[0]} t`");
    text.extend([0xd800, 0, 0xdfff]);
    text.extend(units("\r\nA\rB\\\r\nC\u{2028}D\u{2029}`"));
    let value = compile(&text).unwrap().execute_value(2000).unwrap();
    let mut expected = vec![0xd800, 0, 0xdfff];
    expected.extend(units("\nA\nBC\u{2028}D\u{2029}|"));
    expected.extend([0xd800, 0, 0xdfff]);
    expected.extend(units("\nA\nB\\\nC\u{2028}D\u{2029}"));
    assert_eq!(value.as_utf16().unwrap(), expected);
}

#[test]
fn diagnostic_preserves_unpaired_surrogates() {
    let mut source = units("let m;try{'");
    source.extend([0xd800, 39, 96, 0xdc00, 96]);
    source.extend(units("}catch(e){m=e.message}m"));
    let text = compile(&source).unwrap().execute_value(4000).unwrap();
    let mut expected = vec![34, 0xd800, 34];
    expected.extend(units(" is not a function (near '..."));
    expected.extend([39, 0xd800, 39, 96, 0xdc00, 96]);
    expected.extend(units("...')"));
    assert_eq!(text.as_utf16().unwrap(), expected);
}

#[test]
fn charges_materialization_before_publishing_any_array() {
    let program = compile(&units(&format!("(a=>a)`{}`", "x".repeat(256)))).unwrap();
    assert!(matches!(
        program.execute_value(200),
        Err(Error::BudgetExceeded(_))
    ));
    let first = program.execute_value(2000).unwrap();
    let second = program.execute_value(2000).unwrap();
    assert_ne!(first, second);
}

const RECEIVERS: &[Case] = &[
    (
        r#"function tag(){'use strict';return this}
           let o={tag};with(o){print(tag`x${delete o.tag}`===o,tag`y`===undefined)}"#,
        "true true",
    ),
    (
        r#"function tag(){'use strict';return this}
           let a={tag},b={tag,[Symbol.unscopables]:{tag:true}},f;
           with(a)with(b)f=()=>tag`x`;print(f()===a)"#,
        "true",
    ),
    (
        r#"class A{get t(){let r=this;return function(s,x){print(r===this,this.x,s[0],x)}}static tag(){return this}}class B extends A{run(){let k={toString(){print('key');return 't'}};super[k]`q${3}`;eval('super.t`ok`');return (()=>super.t`arrow`)()}static f(){return super.tag``}}let b=new B;b.x=5;b.run();print(B.f()===B)"#,
        "key\ntrue 5 q 3\ntrue 5 ok undefined\ntrue 5 arrow undefined\ntrue",
    ),
    (
        r#"let list=[];for(let i=0;i<2;i++){let o={__proto__:{t(){return this.x+i}},m(){return super.t`x`}};list.push(o.m)}gc();print(list[0].call({x:10}),list[1].call({x:20}))"#,
        "10 21",
    ),
    (
        r#"let a={t(){return this}},o={__proto__:a,m(){return eval('super.t`x`')}};print(o.m()===o);Object.setPrototypeOf(o,{t(){return 6}});print(o.m())"#,
        "true\n6",
    ),
    (
        r#"class A{t(){return 3}}class B extends A{constructor(flag){if(flag)super.t`x`;super();this.n=(super.t)`x`}}try{new B(1)}catch(e){print(e.name)}print(new B(0).n)"#,
        "ReferenceError\n3",
    ),
    (
        r#"class C{#t(a){return this}m(){return (this?.#t)``}}let c=new C;print(c.m()===c);for(let s of ['super`x`','class C{m(){super`x`}}'])try{eval(s)}catch(e){print(e.name,e.message)}"#,
        "true\nSyntaxError super is not valid in this context.\nSyntaxError Cannot use super as tag for tagged templates.",
    ),
    (
        r#"function g(){'use strict'`a`}try{g()}catch(e){print(e.name)}function sloppy(a=0){'use strict'
`x`}try{sloppy()}catch(e){print(e.name)}"#,
        "TypeError\nTypeError",
    ),
];

#[test]
fn receivers() {
    check(RECEIVERS, false)
}
#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn live_receivers() {
    check(RECEIVERS, true)
}

#[test]
fn template_early_errors() {
    for s in [
        r#"o?.t`x`"#,
        r#"o?.a.b`x`"#,
        r#"`\x`"#,
        r#"`a${1}\u{}`"#,
        "tag`x${}`",
        "tag`unfinished",
        "super``",
        "class C{m(){super`x`}}",
    ] {
        assert!(jsc_rs::parser::parse(&units(s)).is_err(), "{s}");
    }
}

fn stress(name: &str) {
    let path =
        std::path::PathBuf::from(env::var_os("WEBKIT_SOURCE").expect("set pinned WEBKIT_SOURCE"))
            .join("JSTests/stress")
            .join(format!("{name}.js"));
    let source = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{path:?}: {e}"))
        .replace("testLoopCount", "2")
        .replace("i < 1000", "i < 4")
        .replace("i < 1e4", "i < 4");
    assert!(source.len() < 5000, "{name}");
    assert_eq!(native(&source), "", "{name}");
    assert_eq!(output(&source), "", "{name}");
}

#[test]
#[ignore = "requires WEBKIT_SOURCE and bounded NATIVE_JSC"]
fn live_template_syntax_and_receivers() {
    for name in [
        "lift-template-literal",
        "optional-chaining-parenthesized-tagged-template-nullish",
        "optional-chaining-parenthesized-tagged-template-this",
        "tagged-template-call-resolve",
        "tagged-template-super-property-this",
        "tagged-template-tdz",
        "tagged-templates-this",
        "tagged-templates-syntax",
        "tagged-templates-raw-strings",
        "tagged-templates-template-object",
        "tagged-templates",
        "template-literal-line-terminators",
    ] {
        stress(name)
    }
}

const STATES: &[Case] = &[
    (
        r#"let trace='';let o={get tag(){trace+='g';return function(s,x,y){print(this===o,s.raw.join('|'),x,y,trace);return s}}}; function* run(){return o.tag`a${yield 1}b${yield 2}c`}let a=run(),b=run();print(a.next().value,b.next().value);gc();a.next(3);b.next(5);let first=b.next(6).value;fullGC();print(first===a.next(4).value)"#,
        "1 1\ntrue a|b|c 5 6 gg\ntrue a|b|c 3 4 gg\ntrue",
    ),
    (
        r#"let trace='',old;let o={get tag(){trace+='g';return function(s,x){print(this===o,x,trace,old===s);old=s}}};async function run(v){try{o.tag`a${await v}b`}catch(e){print(e)}}run(3);run(Promise.reject(9));run(7);gc()"#,
        "true 3 ggg false\n9\ntrue 7 ggg true",
    ),
    (
        r#"function tag(s){return s}function f(){return eval('()=>tag`x`')}let a=f(),b=f();print(a()===a(),a()!==b());let c=Function('return (s=>s)`x`'),d=Function('return (s=>s)`x`');gc();print(c()===new c(),c()!==d())"#,
        "true true\ntrue true",
    ),
    (
        r#"let g=createGlobalObject();let f=g.eval('(tag=>tag`abc`)');let a=f(s=>s),b=f(s=>s);gc();print(a===b,a instanceof g.Array,a.raw instanceof g.Array,a instanceof Array);let local=t=>t`abc`,r=local(g.eval('s=>s'));print(r instanceof Array,r.raw instanceof Array,r===a)"#,
        "true true true false\ntrue true false",
    ),
    (
        r#"function t(a){return a}let seen;function f(x){try{if(x) return 1;throw 2}finally{let s=t`x`;print(!seen||seen===s);seen=s}}f(1);gc();try{f(0)}catch(e){print(e)}"#,
        "true\ntrue\n2",
    ),
    (
        r#"let hits=0;Object.defineProperty(Array.prototype,'0',{set(v){hits++},configurable:true});function f(a){'use strict';let n=0;try{a[0]=5}catch(e){n++}try{delete a.raw[0]}catch(e){n++}try{a.raw=[]}catch(e){n++}return n+':'+a[0]+a.raw[0]}let result=f`x`;delete Array.prototype[0];print(hits,result)"#,
        "0 3:xx",
    ),
];

#[test]
fn suspended_and_dynamic_sites() {
    check(STATES, false)
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn live_suspended_and_dynamic_sites() {
    check(STATES, true)
}

#[test]
fn equal_module_offsets_are_independent() {
    let body = "function t(a){return a}export let x=t`a`;export function f(){return t`a`}";
    let files = std::collections::HashMap::from([
        ("a", body),
        ("b", body),
        (
            "main",
            "import * as a from './a';import * as b from './b';import {f} from './a';let first=f();gc();print(first===a.f(),first!==b.f(),a.x!==b.x,a.x!==first,a.x.raw!==b.x.raw)",
        ),
    ]);
    let graph = jsc_rs::modules::link("main", &files).unwrap();
    for _ in 0..2 {
        let script = graph.compile().unwrap();
        let mut output = Vec::new();
        script
            .execute_value_with_output(100_000, |args| {
                output.extend(args.iter().map(ToString::to_string))
            })
            .unwrap();
        assert_eq!(output, ["true"; 5]);
    }
}

#[test]
#[ignore = "requires WEBKIT_SOURCE and bounded NATIVE_JSC"]
fn live_pinned_site_identity() {
    for name in [
        "call-and-construct-should-return-same-tagged-templates",
        "direct-eval-cache-tagged-template-per-evaluation",
        "tagged-template-object-collect",
        "tagged-template-object",
        "tagged-templates-identity",
        "tagged-templates-in-direct-eval-should-not-produce-same-site-object",
        "tagged-templates-in-function-in-direct-eval",
        "tagged-templates-in-global-function-should-not-produce-same-site-object",
        "tagged-templates-in-indirect-eval-should-not-produce-same-site-object",
        "tagged-templates-in-multiple-functions",
        "tagged-templates-with-same-start-offset",
        "template-string-tags-eval",
    ] {
        stress(name)
    }
}

const RAW: &[Case] = &[
    (
        r#"Object.defineProperty(Boolean.prototype,'raw',{get(){'use strict';print(typeof this);return 'ab'}});print(String.raw(true,'!'));let p=new Proxy({toString(){return 'x'}},{get(t,k,r){print(String(k));return Reflect.get(t,k,r)}});print(String.raw({raw:[p]},Symbol()))"#,
        "object\na!b\nSymbol(Symbol.toPrimitive)\ntoString\nx",
    ),
    (
        r#"let f=new Proxy(String.raw,{apply(t,r,args){print(r.x,args[0].raw[0]);return Reflect.apply(t,r,args)}});let o={x:7,f};print(o.f`hi`);print(String.raw?.({raw:'ok'}),String['raw'](...[{raw:'ok'}]));delete String.raw;print(typeof String.raw)"#,
        "7 hi\nhi\nok ok\nundefined",
    ),
    (
        r#"let raw=String.raw,d=Object.getOwnPropertyDescriptor(String,'raw');print(raw.name,raw.length,d.value===raw,d.writable,d.enumerable,d.configurable);print(raw`\x61${3}\n${4}\u{z}`);let t={raw:'xy'};print(raw.call(null,t,1),raw.apply({},[t,2]),raw.bind({},t)(3),Reflect.apply(raw,null,[t,4]));String.raw=()=>7;print(String.raw(t),raw(t));try{new raw(t)}catch(e){print(e.name)}"#,
        "raw 1 true true false true\n\\x613\\n4\\u{z}\nx1y x2y x3y x4y\n7 xy\nTypeError",
    ),
    (
        r#"let log='';let raw={get length(){log+='l';return {valueOf(){log+='n';return 3.7}}},get 0(){log+='a';return {toString(){log+='b';return 'A'}}},1:'old',get 2(){log+='c';return 'C'}};let t={get length(){throw 1},get raw(){log+='r';return raw}};let x={[Symbol.toPrimitive](hint){log+=hint;raw[1]='B';gc();return ':'}};print(String.raw(t,x,undefined,Symbol()),log)"#,
        "A:BundefinedC rlnabstringc",
    ),
    (
        r#"let log='';let raw=new Proxy(['a','b','c'],{get(t,k,r){log+=k;return Reflect.get(t,k,r)}});let t=new Proxy({raw},{get(t,k){log+=k;return t[k]}});let x={toString(){log+='!';throw 7}};try{String.raw(t,2,x)}catch(e){print(e,log)}print(String.raw({raw:['a','b']},undefined),String.raw({raw:['a','b']}))"#,
        "7 rawlength01!\naundefinedb ab",
    ),
    (
        r#"let log='';let t={get raw(){log+='r';return {get length(){throw 4},get 0(){throw 5}}}};try{String.raw(t)}catch(e){print(e,log)}for(let raw of [{length:Symbol()},{length:1n},[Symbol()],['a','b']]){try{String.raw({raw},Symbol())}catch(e){print(e.name)}}print(String.raw({raw:{length:-1}},Symbol()).length)"#,
        "4 r\nTypeError\nTypeError\nTypeError\nTypeError\n0",
    ),
    (
        r#"let r=String.raw;let raw={__proto__:{get 1(){return this.x}},x:'Y',length:3,get 0(){fullGC();return r`x${1}`}};let z=r({raw},'!',{toString(){return 'Z'}});print(z);let u=r({raw:['\ud800','\udfff']},'\0');print(u.length,u.charCodeAt(0),u.charCodeAt(1),u.charCodeAt(2))"#,
        "x1!YZundefined\n3 55296 0 57343",
    ),
    (
        r#"let g=createGlobalObject();let raw=g.String.raw;print(raw!==String.raw,raw`a${2}b`);try{raw(null)}catch(e){print(e instanceof g.TypeError,e instanceof TypeError)}"#,
        "true a2b\ntrue false",
    ),
];

#[test]
fn raw_aliases_and_observable_conversion() {
    check(RAW, false);
}

#[test]
fn raw_charges_each_read_to_the_caller() {
    let program = compile(&units("String.raw({raw:{length:64}}).length")).unwrap();
    assert!(matches!(
        program.execute_value(300),
        Err(Error::BudgetExceeded(_))
    ));
    assert_eq!(program.execute_value(100_000).unwrap().to_string(), "576");
}

#[test]
#[ignore = "requires WEBKIT_SOURCE and bounded NATIVE_JSC"]
fn live_string_raw() {
    check(RAW, true);
    stress("string-raw");
}

#[cfg(feature = "baseline-jit")]
#[test]
fn baseline_tagged_templates_and_raw() {
    for &(source, expected) in BASIC.iter().chain(RECEIVERS).chain(STATES).chain(RAW) {
        let mut out = Vec::new();
        let script = compile(&units(source)).unwrap();
        jsc_rs::baseline::execute_script_with_baseline_and_output(&script, 500_000, |args| {
            out.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        })
        .unwrap_or_else(|e| panic!("{e:?}: {source}"));
        assert_eq!(out.join("\n"), expected, "{source}");
    }
}
