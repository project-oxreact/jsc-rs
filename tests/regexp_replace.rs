// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::{compiler::compile, interpreter::Error};
use std::process::Command;

fn run(source: &str) -> String {
    let script = compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"));
    let mut lines = Vec::new();
    script
        .execute_value_with_output(1_000_000, |values| {
            lines.push(
                values
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        })
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"));
    lines.join("\n")
}

fn compare(source: &str) {
    compare_with(source, &[]);
}

fn compare_with(source: &str, options: &[&str]) {
    let shell = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    let output = Command::new("timeout")
        .arg("15s")
        .arg(shell)
        .args(options)
        .args(["-e", source])
        .output()
        .unwrap();
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{source}\n{output:?}"
    );
    assert_eq!(
        run(source),
        String::from_utf8(output.stdout)
            .unwrap()
            .trim_end_matches('\n'),
        "{source}"
    );
}

const STRINGS: &[(&str, &str)] = &[
    (
        r#"for(let name of ['replace','replaceAll']){let m=String.prototype[name],d=Object.getOwnPropertyDescriptor(String.prototype,name);print(m.name,m.length,d.writable,d.configurable,d.enumerable,m==='x'[name],m.call('aba','a','X'))}"#,
        "replace 2 true true false true Xba\nreplaceAll 2 true true false true XbX",
    ),
    (
        r#"let f=String.prototype.replaceAll;print(f.apply('aba',['a',function(m,p,s){'use strict';gc();print(this===undefined,m,p,s,arguments.length);return '$&'}]));print(f.call('ab','',(x,i)=>i));print('bbb'.replace('b',()=>({toString(){return '1'}})))"#,
        "true a 0 aba 3\ntrue a 2 aba 3\n$&b$&\n0a1b2\n1bb",
    ),
    (
        r#"let log=[];function arg(t){return { [Symbol.toPrimitive](hint){log.push(t+hint);return t}}};let obj=arg('ab'),p=arg('a'),r=arg('r');print(String.prototype.replace.call(obj,p,r),log.join(','));p[Symbol.replace]=function(o,x){return this===p&&o===obj&&x===r};print(String.prototype.replaceAll.call(obj,p,r),log.length)"#,
        "rb abstring,astring,rstring\ntrue 3",
    ),
    (
        r#"let log=[];let x=new Proxy({[Symbol.match]:true,flags:'g',[Symbol.replace](s,r){return s+r}},{get(t,k){log.push(String(k));return t[k]},has(){throw 4}});print('a'.replaceAll(x,'b'),log.join(','));let f=String.prototype.replace;String.prototype.replace=()=>5;print('a'.replace('a','x'),f.call('a','a','x'))"#,
        "ab Symbol(Symbol.match),flags,Symbol(Symbol.replace)\n5 x",
    ),
    (
        r#"let r=createGlobalObject(),f=r.String.prototype.replace;print(f!==String.prototype.replace,f instanceof r.Function);for(let x of [null,undefined])try{f.call(x,'a','b')}catch(e){print(e instanceof r.TypeError,e.message)}try{f.call('a',{[Symbol.replace]:1},'x')}catch(e){print(e instanceof r.TypeError,e.message)}"#,
        "true true\ntrue String.prototype.replace requires that |this| not be null or undefined\ntrue String.prototype.replace requires that |this| not be null or undefined\ntrue @@replace method is not callable",
    ),
    (
        r#"let i=0;try{'ab'.replaceAll('',()=>{if(++i===2)throw 42;return 1})}catch(e){print(i,e)}print('xy'.replace('z',()=>{throw 1}));print('xx'.replaceAll('x',()=>'a'.replace('a',()=>3)))"#,
        "2 42\nxy\n33",
    ),
];
#[test]
fn string_methods() {
    for &(s, expected) in STRINGS {
        assert_eq!(run(s), expected, "{s}")
    }
}
#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_string_methods() {
    for &(s, _) in STRINGS {
        compare(s)
    }
}
#[test]
fn callback_budget() {
    let s = "'x'.repeat(100).replaceAll('x',()=>1)";
    let p = compile(&s.encode_utf16().collect::<Vec<_>>()).unwrap();
    let result = p.execute_value(800);
    assert!(
        matches!(result, Err(Error::BudgetExceeded(_))),
        "{result:?}"
    );
    assert_eq!(
        p.execute_value(20_000).unwrap().to_string(),
        "1".repeat(100)
    );
}

#[test]
#[ignore = "requires WEBKIT_SOURCE and bounded NATIVE_JSC"]
fn pinned_replace() {
    let root =
        std::path::PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"))
            .join("JSTests/stress");
    for case in [
        "basic",
        "capture-groups",
        "edge-cases",
        "flags-effects",
        "functional",
        "named-groups",
        "slow-path",
        "unicode",
    ] {
        eprintln!("checking {case}");
        let source = std::fs::read_to_string(
            root.join(format!("regexp-prototype-symbol-replace-{case}.js")),
        )
        .unwrap();
        compare(
            &source
                .replace("testLoopCount", "4")
                .replace("i < 100;", "i < 4;"),
        );
    }
}

const PROTOCOL: &[(&str, &str)] = &[
    (
        r#"const key=Symbol.replace,m=RegExp.prototype[key],d=Object.getOwnPropertyDescriptor(RegExp.prototype,key);print(m.name,m.length,m===/a/[key],d.writable,d.enumerable,d.configurable);let r=/a/y;r.lastIndex=1;print('ba'.replace(r,()=>3),r.lastIndex);print(m.call(r,'ba','X'),r.lastIndex);print(m.apply(/a/g,['aba','Z']))"#,
        "[Symbol.replace] 2 true true false true\nba 1\nbX 2\nZbZ",
    ),
    (
        r#"let f=RegExp.prototype[Symbol.replace],log=[];let i=0;let r={get flags(){log.push('flags');return 'g'},get exec(){log.push('get');return function(s){log.push('exec'+this.lastIndex);if(i>=2)return null;return {get 0(){log.push('match');return 'a'},get index(){log.push('idx');return i-1},get length(){log.push('len');return 2},1:++i,get groups(){log.push('groups')}}}}};print(f.call(r,'aa',function(x,c,p,s){'use strict';gc();log.push(this===undefined?'call':'bad');return c+p}),log.join(','))"#,
        "a11 flags,get,exec0,match,get,exec0,match,get,exec0,len,match,idx,groups,call,len,match,idx,groups,call",
    ),
    (
        r#"let f=RegExp.prototype[Symbol.replace];let n=0;let r={exec(){return {length:3,0:'x',index:0,1:'a',groups:{get a(){return ++n}}}}};print(f.call(r,'x','$<a>|$$<a>|$<a>|$<z>|$1|$2|$3|$&'));print(f.call(r,'x',function(x,a,b,p,s,g){return [arguments.length,x,a,b,p,s,g.a].join(':')}))"#,
        "1|$<a>|2||a||$3|x\n6:x:a::0:x:3",
    ),
    (
        r#"let r=/(?<c>a)?b/g;print('b ab'.replaceAll(r,(m,c,i,s,g)=>{gc();return [m,c,i,g.c].join(':')}),r.lastIndex);print(r[Symbol.replace]('b ab','$<c>!'),r.lastIndex);print('😀'.replace(/(?:)/gu,(x,i)=>i));print(/(?:)/gu[Symbol.replace]('😀',(x,i)=>i))"#,
        "b::0: ab:a:2:a 0\n! a! 0\n0😀2\n0😀2",
    ),
    (
        r#"let f=RegExp.prototype[Symbol.replace];for(let r of [null,{}, {exec(){return 0}},{exec(){throw 9}},{get flags(){throw 8}},{exec(){return {get length(){throw 7}}}}])try{f.call(r,'x','s')}catch(e){print(e.name||e)} let a=/./g;try{f.call(a,'abc',(m,p)=>{if(p===1)throw 6;return m})}catch(e){print(e,a.lastIndex)}"#,
        "TypeError\nTypeError\nTypeError\n9\n8\n7\n6 0",
    ),
    (
        r#"let g=createGlobalObject(),f=g.RegExp.prototype[Symbol.replace];print(f!==RegExp.prototype[Symbol.replace],f instanceof g.Function);try{f.call({exec(){return 3}},'x','')}catch(e){print(e instanceof g.TypeError)}print(f.call(/(a)/g,'aa',(m,c,i)=>i+c),g.String.prototype.replace.call('aa',/a/g,()=>1))"#,
        "true true\ntrue\n0a1a 11",
    ),
];

#[test]
fn protocol() {
    for &(s, expected) in PROTOCOL {
        assert_eq!(run(s), expected, "{s}")
    }
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_protocol() {
    for &(s, _) in PROTOCOL {
        compare(s)
    }
}
