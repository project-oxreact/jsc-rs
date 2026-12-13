// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::compiler::{self, compile};
use std::{env, path::PathBuf, process::Command};

fn native(source: &str) -> String {
    let native = env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to the bounded native wrapper");
    let release = PathBuf::from(env::var_os("WEBKIT_RELEASE").expect("set WEBKIT_RELEASE"));
    let result = Command::new(native)
        .env("LD_LIBRARY_PATH", release.join("lib"))
        .args(["-e", source])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{source}\n{}",
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}

fn script(source: &str) -> compiler::Script {
    compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"))
}

fn output(source: &str) -> String {
    let mut lines = vec![];
    script(source)
        .execute_value_with_output(200_000, |args| {
            lines.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        })
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"));
    lines.join("\n")
}

fn check(cases: &[(&str, &str)], live: bool) {
    for &(source, expected) in cases {
        if live {
            assert_eq!(native(source), expected, "{source}");
        }
        assert_eq!(output(source), expected, "{source}");
    }
}
const CALLS: &[(&str, &str)] = &[
    (
        "print([3,1,2].sort(function(x,y){return x-y}.bind(null)).join());let f=function(x){return x}.bind(null); print(new BigInt64Array([1n]).map(f)+'');let g=function(x){return x>1n}.bind(null);print(new BigInt64Array([1n,2n]).findIndex(g))",
        "1,2,3\n1\n1",
    ),
    (
        "function f(a,b,c){'use strict';print(this.x,a,b,c,arguments.length)}let g=f.bind({x:7},1);let h=g.bind({x:9},2);print(typeof h,g.name,g.length,h.name,h.length,h instanceof Function);h(3);h.call(null,4);h.apply({},[5]);Reflect.apply(h,{},[6])",
        "function bound f 2 bound bound f 1 true\n7 1 2 3 3\n7 1 2 4 3\n7 1 2 5 3\n7 1 2 6 3",
    ),
    (
        "let b=Function.prototype.bind;function f(a,b=2,c){}let h=b.call(f,4);print(b.name,b.length,h.name,h.length,Object.getOwnPropertyNames(h).join());for(let k of ['length','name']){let d=Object.getOwnPropertyDescriptor(h,k);print(d.writable,d.enumerable,d.configurable)}print(h.prototype===undefined);try{b.call(2)}catch(e){print(e instanceof TypeError)}",
        "bind 1 bound f 1 length,name\nfalse false true\nfalse false true\ntrue\ntrue",
    ),
    (
        "function make(){let a={x:4};let f=function(b,c){gc();return this.x+b.x+c+a.x};let g=f.bind(a,a);a.self=g;return g}let h=make();fullGC();print(h(5));let obj={f(a){return this.x+a}};let m=obj.f.bind({x:3});print(m(2));print([2,3].map(function(n,v){return n+v}.bind(null,4)).join())",
        "17\n5\n6,7",
    ),
    (
        "let f=(a,b)=>a+b;let g=f.bind(null,1);print(g.name,g.length,g(2));let b=Function.prototype.bind;let h=b.apply(f,[null,3]);print(h(4));for(let k of ['caller','arguments'])try{print(g[k])}catch(e){print(e instanceof TypeError)}",
        "bound f 1 3\n7\ntrue\ntrue",
    ),
    (
        "function f(){}Object.defineProperty(f,'length',{get(){print('length');return 3.9}});Object.defineProperty(f,'name',{get(){print('name');gc();return 'custom'}});let b=f.bind(null,1);print(b.length,b.name);let g=()=>1;Object.defineProperty(g,'length',{value:Infinity});Object.defineProperty(g,'name',{value:3});let h=g.bind(null,1);print(h.length,h.name==='bound ')",
        "length\nname\n2 bound custom\nInfinity true",
    ),
];
#[test]
fn calls() {
    check(CALLS, false)
}
#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn live_calls() {
    check(CALLS, true)
}
