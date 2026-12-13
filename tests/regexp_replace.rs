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
    assert!(matches!(result, Err(Error::BudgetExceeded(_))), "{result:?}");
    assert_eq!(p.execute_value(20_000).unwrap().to_string(), "1".repeat(100));
}
