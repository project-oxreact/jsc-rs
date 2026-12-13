// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::{
    compiler::{self, compile},
    interpreter::Error,
};
use std::process::Command;

const CASES: &[(&str, &str)] = &[
    (
        "let o={[Symbol.iterator](){return this},[Symbol.toStringTag]:'M',n:1};
         print(o[Symbol.iterator]()===o,Object.keys(o).join(),Object.getOwnPropertySymbols(o).length,
           Object.getOwnPropertyDescriptor(o,Symbol.iterator).enumerable,String(o))",
        "true n 2 true [object M]",
    ),
    (
        "let o={x:1,inc(a){return this.x+=a},me(){return this}};
         print(o.inc(4),o.x,o.me()===o,typeof o.inc);
         let d=Object.getOwnPropertyDescriptor(o,'inc');
         print(d.value===o.inc,d.enumerable,d.writable,d.configurable)",
        "5 5 true function\ntrue true true true",
    ),
    (
        "let o={f(){return this},g(){'use strict';return this},h:()=>this};
         let f=o.f,g=o.g;
         print(o.f()===o,o.g()===o,f()===globalThis,g()===undefined,o.h()===globalThis)",
        "true true true true true",
    ),
    (
        "function make(x){return {[this.k](y){return this.a+y+arguments.length+x},a:1}}
         let f={k:'go',make};let o=f.make(3);print(o.go(2))",
        "7",
    ),
    (
        "function outer(k){return {[arguments[0]](x){return this.z+arguments[0]},z:1}}
         print(outer('f').f(5))",
        "6",
    ),
    (
        "let o={n:3, f(x=this.n){return x+arguments.length},
             [2](n){return this.n+n}, __proto__(){return 77}};
         print(o.f(),o[2](4),o.__proto__(),Object.keys(o).join())",
        "3 7 77 2,n,f,__proto__",
    ),
    (
        "let o={1(){return 'old'},'1'(){return this.x}, x:42, get(){return this[1]()},
           set(n){this.x=n},default(){return this.get()}};
         print(o.default());o.set(7);print(o[1](),o['get']())",
        "42\n7 7",
    ),
    (
        "let i=0;function make(){return {[i++](){return this.n},n:i,[i++](){return i}}}
         let a=make(),b=make();print(i,a[0](),b[2](),a[1](),b[3](),a[0]===b[2])",
        "4 1 3 4 4 false",
    ),
    (
        "let log='';let o={x:7,f(n){log+='f';return this.x+n}};
         function obj(){log+='b';return o}function key(){log+='k';return 'f'}
         function arg(){log+='a';o.f=()=>3;return 8}
         print(obj()[key()](arg()),log,o.f())",
        "15 bkaf 3",
    ),
    (
        "let o={n:4,f(){return this.n}};let p={__proto__:o,n:8};
         print(p.f(),p['f'](),p.f===o.f);
         let other={n:12,m:o.f};print(other.m((other.m=()=>0,other.n=5)),other.m())",
        "8 8 true\n5 0",
    ),
    (
        "let a={n:3,f(){return ()=>this.n++}};let get=a.f();
         let b={n:10,get};print(get(),b.get(),a.n,b.n)",
        "3 4 5 10",
    ),
    (
        "function make(n){return {add(x){return this.scale*(n+=x)},scale:2}}
         let a=make(4),b=make(5);print(a.add===b.add,a.add(1),b.add(3),a.add(2));
         let fs=[];for(let i=0;i<3;i++)fs.push({read(){return i}});
         print(fs[0].read(),fs[1].read(),fs[2].read())",
        "false 10 16 14\n0 1 2",
    ),
    (
        "let m={f(x){++x;return arguments[0]},g(x){'use strict';++x;return arguments[0]}};
         print(m.f(1),m.g(1));let list=[function(){return this===list}];print(list[0]())",
        "2 1\ntrue",
    ),
    (
        "let o={x:2,get(){return this.x},map(n){return this.x*n},
           toString(){return 'ok'},slice(n){return n},hasOwnProperty(n){return n+1}};
         print(o.get(),o.map(3),o.toString(),o.slice(7),o.hasOwnProperty(2))",
        "2 6 ok 7 3",
    ),
    (
        "function f(Math,Number){return Math.sqrt(1)+Number.isFinite(3)}
         print(f({sqrt(x){return x+1}},{isFinite(n){return n*2}}),Math.sqrt(4),Number.isFinite(3));
         try {let Math=0; (()=>Math.abs(-1))()}catch(e){print(e.name)}",
        "8 2 true\nTypeError",
    ),
    (
        "let a=[1,2];a.push=function(x){return this.length+x};
         a.map=function(){return this[0]};print(a.push(7),a.map(),a.join());
         delete a.map;print(a.map(n=>n+1).join())",
        "9 1 1,2\n2,3",
    ),
    (
        "let proto={map(v){return this.x+v}}; let o={__proto__:proto,x:5};
         print(o.map((delete proto.map,7)));
         let t={x:1};print(t.hasOwnProperty((t.hasOwnProperty=()=>false,'x')),t.hasOwnProperty('x'))",
        "12\ntrue false",
    ),
    (
        "let n=0;try{null[(n++,'m')](++n)}catch(e){print(e.name,n)}
         try{({}).x(++n)}catch(e){print(e.name,n)}
         let o={map:undefined};try{o.map(++n)}catch(e){print(e.name,n)}
         try{({fail(){throw 42}}).fail()}catch(e){print(e)}",
        "TypeError 1\nTypeError 2\nTypeError 3\n42",
    ),
    (
        "let o={base:7,count(n){return n?1+this.count(n-1):this.base}};
         let f=o.count; print(o.count(5),o.count===f);
         try{let t={read(){return x}};t.read();let x=1}catch(e){print(e.name)}",
        "12 true\nReferenceError",
    ),
    (
        "let obj={x:1,m(x){return this.x+x}}, alias=obj;
         print(obj.m((obj={x:42},4)),alias.x,obj.x);
         let m=alias.m;let copied={m,x:5};print(copied.m(8))",
        "5 1 42\n13",
    ),
    (
        "let a=[1];Object.setPrototypeOf(a,null);try{a.push(7)}catch(e){print(e.name,a.length)}
         let o={__proto__:null,toString(){return this.x},x:7};print(o.toString());
         delete o.toString;try{o.toString()}catch(e){print(e.name)}",
        "TypeError 1\n7\nTypeError",
    ),
    (
        "Object.prototype.push=function(){return 45};let a=[];print(a.push(2),a.length,({}).push())",
        "1 1 45",
    ),
    (
        "let a={f(x){return this.n+x},n:4};print([1,2].map(a.f,a).join(','));
         let k='f';let b={n:10};b[k]=a[k];print(b[k](3))",
        "5,6\n13",
    ),
    (
        "let o={n:2,call(){return this.n},apply(x){return this.n+x}};print(o.call(),o.apply(3))",
        "2 5",
    ),
    ("let o={n:5,m(x){return this.n+x}};print(o.m.call(o,1),o.m.apply(o,[2]))", "6 7"),
    ("function f(){} f.call=function(x){return x+3};print(f.call((f.call=1,4)))", "7"),
];

#[test]
fn literal_and_dynamic_calls() {
    for &(source, expected) in CASES {
        let script = compile(&source.encode_utf16().collect::<Vec<_>>())
            .unwrap_or_else(|e| panic!("{source}\n{e:?}"));
        let mut lines = Vec::new();
        script
            .execute_value_with_output(100_000, |args| {
                lines.push(
                    args.iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(" "),
                );
            })
            .unwrap_or_else(|e| panic!("{source}\n{e:?}"));
        assert_eq!(lines.join("\n"), expected, "{source}");
    }
}

#[test]
fn unsupported_method_forms() {
    for source in [
        "({get x(){return 1}})",
        "({set x(v){}})",
        "({m(){return super.x}}).m()",
    ] {
        assert!(
            matches!(
                compile(&source.encode_utf16().collect::<Vec<_>>()),
                Err(compiler::Error::Unsupported { .. })
            ),
            "{source}"
        );
    }
}

#[test]
fn unsupported_dynamic_targets() {
    for source in [
        "let k='map';[1][k](x=>x)",
        "let k={toString(){return 'm'}};({m(){return 1}})[k]()",
    ] {
        let code = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
        assert!(
            matches!(code.execute_value(1000), Err(Error::Unsupported { .. })),
            "{source}"
        );
    }
}

#[test]
fn callback_lifetime_and_budget() {
    let source = "function make(n){return {step(){return ++n+this.inc},inc:2}}
        let saved=make(1);for(let i=0;i<5000;i++)make(i);saved.step()+saved.step()";
    let code = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    assert!(matches!(
        code.execute_value(100),
        Err(Error::BudgetExceeded(_))
    ));
    assert_eq!(code.execute_value(500_000).unwrap().to_number(), 9.);
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn native_object_methods() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    for &(source, _) in CASES {
        let run = |bin: &std::ffi::OsStr| {
            let out = Command::new("timeout")
                .arg("20s")
                .arg(bin)
                .args(["-e", source])
                .output()
                .unwrap();
            assert!(
                out.status.success() && out.stderr.is_empty(),
                "{bin:?}\n{source}\n{out:?}"
            );
            out.stdout
        };
        assert_eq!(
            run(env!("CARGO_BIN_EXE_jsc").as_ref()),
            run(&native),
            "{source}"
        );
    }
}
