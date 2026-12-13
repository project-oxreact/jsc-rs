// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::{compiler::compile, interpreter::Error};
use std::process::Command;

const CASES: &[(&str, &str)] = &[
    (
        "let seen;let p={get x(){'use strict';return this},set x(v){'use strict';seen=this+v}};
         print(Reflect.get(p,'x',17),Reflect.set(p,'x','b','a'),seen);
         let log='';let o={set __proto__(x){log+=x},__proto__:p};
         print(Object.getPrototypeOf(o)===p,o.x===o,log.length);o.__proto__='z';print(log)",
        "17 true ab\ntrue true 0\nz",
    ),
    (
        "let trace='';let o={get v(){trace+='g';return 1},set v(x){trace+='s'+x}};
         function base(){trace+='b';return o} function key(){trace+='k';return 'v'}
         function rhs(){trace+='r';return 2}
         print(base()[key()]+=rhs(),trace); trace='';print(base()[key()]=rhs(),trace);
         let a={get x(){throw 1},x(){return this===a}};print(a.x())",
        "3 bkgrs3\n2 bkrs2\ntrue",
    ),
    (
        "let n=0; let o={get x(){++n;return this.v},set x(a){this.v=a;return 99},v:1};
         let d=Object.getOwnPropertyDescriptor(o,'x');
         print(n,Object.keys(o).join(),Object.keys(d).join(),d.enumerable,d.configurable);
         print(d.get.name,d.get.length,d.set.name,d.set.length,typeof d.get.prototype);
         print(d.get===Reflect.getOwnPropertyDescriptor(o,'x').get,
               d.set===Object.getOwnPropertyDescriptors(o).x.set);
         print(o.x,o.x=3,o.x,n,delete o.x,'x' in o)",
        "0 x,v get,set,enumerable,configurable true true\nget x 0 set x 1 undefined\ntrue true\n1 3 3 2 true false",
    ),
    (
        "let log='';function k(i){log+=i;return 'x'}
         let o={get [k(1)](){return 1},set x(v){log+='a'},y:(log+='d'),
            get x(){return 2},set [k(3)](v){log+='s'+v},get [k(4)](){return 7}};
         print(log,Object.keys(o).join(),o.x);o.x=5;print(log);
         let a={get x(){throw 1},set x(v){throw 2},x:4,set x(v){this.y=v}};
         print(a.x,a.x=9,a.y,Object.getOwnPropertyDescriptor(a,'x').get);
         let b={set x(v){throw 1},get x(){throw 2},x:8};
         print(b.x,b.x=7,b.x,Object.getOwnPropertyDescriptor(b,'x').writable)",
        "1d34 x,y 7\n1d34s5\nundefined 9 9 undefined\n8 7 7 true",
    ),
    (
        "let s=Symbol('item');let o={get [s](){return this.v},set [s](n){this.v=n},
           get 2(){return 4},set ['2'](n){this.n=n},get ['__proto__'](){return 7},__proto__:null};
         let d=Object.getOwnPropertyDescriptor(o,s);o[s]=9;o[2]=6;
         print(o[s],d.get.name,d.set.name,o['2'],o.n,Object.getPrototypeOf(o)===null,o.__proto__);
         print(Object.keys(o).join(),Object.getOwnPropertySymbols(o)[0]===s)",
        "9 get [item] set [item] 4 6 true 7\n2,__proto__,v,n true",
    ),
    (
        "let p={v:1,get x(){return this.v},set x(n){this.v=n;return false}};
         let o=Object.create(p), t={v:4};print(o.x++,o.x,p.x,o.hasOwnProperty('x'));
         print(Reflect.get(p,'x',t),Reflect.set(p,'x',7,t),t.v,p.v);
         let d=Object.getOwnPropertyDescriptor(p,'x');print(d.get.call(t),d.set.call(t,8),t.v);
         Object.freeze(p); print(o.x+=3,o.v,Object.getOwnPropertyDescriptor(p,'x').configurable)",
        "1 2 1 false\n4 true 7 1\n7 false 8\n5 5 false",
    ),
    (
        "let log='';let o={get x(){log+='g';throw 12},set x(v){log+='s';throw v}};
         function rhs(){log+='r';return 3}
         try{o.x+=rhs()}catch(e){print(e,log)}
         try{o.x=rhs()}catch(e){print(e,log)}
         try{Reflect.set(o,'x',8)}catch(e){print(e,log)}
         function key(){log+='k';throw 'stop'}
         try{({a:rhs(), get [key()](){}, b:rhs()})}catch(e){print(e,log)}",
        "12 g\n3 grs\n8 grss\nstop grssrk",
    ),
    (
        "function make(k,n){return {get [arguments[0]](){return n+arguments.length},
            set [k](v=4){n=v+arguments.length}}}
         let a=make('x',1),b=make('x',2);a.x=undefined;
         print(a.x,b.x,Object.getOwnPropertyDescriptor(a,'x').set.length);
         let o={get only(){return 2},set put({v}){this.v=v}};o.only=7;o.put={v:9};
         print(o.only,o.put,o.v);try{function f(){'use strict';o.only=1}f()}catch(e){print(e.name)}",
        "5 2 0\n2 undefined 9\nTypeError",
    ),
    (
        "let log='';let o={n:5,get f(){log+='g';return function(x){return this.n+x}},
            get once(){delete this.once;return 9}};
         print(o.f((log+='a',2)),log,o.once,o.once);
         let d=Object.getOwnPropertyDescriptor(o,'f');try{new d.get()}catch(e){print(e.name)}",
        "7 ga 9 undefined\nTypeError",
    ),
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
fn object_methods_and_accessors_resolve_super() {
    for source in [
        "({__proto__:{x:42},m(){return super.x}}).m()",
        "({__proto__:{x:42},get x(){return super.x}}).x",
    ] {
        let program = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
        assert_eq!(
            program.execute_value(5000).unwrap().to_number(),
            42.,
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

#[test]
fn accessor_frames_obey_execution_and_recursion_limits() {
    let source = "let o={get x(){return this.x}};try{o.x}catch(e){e.name}";
    let code = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    assert!(matches!(
        code.execute_value(48),
        Err(Error::BudgetExceeded(_))
    ));
    assert_eq!(
        code.execute_value(20_000).unwrap().to_string(),
        "RangeError"
    );
}

#[test]
fn accessor_definitions_emit_ordered_property_bytecodes() {
    let source = "let k='x';({set x(v){}, get [k](){}, set [k](v){}})";
    let code = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    let ops: Vec<_> = jsc_rs::bytecode::instructions(&code.bytecode().bytes)
        .map(|inst| inst.unwrap().opcode().name)
        .filter(|op| matches!(*op, "op_put_getter_by_val" | "op_put_setter_by_val"))
        .collect();
    assert_eq!(
        ops,
        [
            "op_put_setter_by_val",
            "op_put_getter_by_val",
            "op_put_setter_by_val"
        ]
    );
}

#[test]
#[ignore = "requires WEBKIT_SOURCE and NATIVE_JSC"]
fn upstream_accessor_name_clash_with_constant() {
    let file =
        std::path::PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"))
            .join("JSTests/stress/object-literal-accessor-name-clash-with-constant.js");
    let source = std::fs::read_to_string(&file).unwrap();
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    let output = Command::new("timeout")
        .arg("20s")
        .arg(native)
        .arg(file)
        .output()
        .unwrap();
    assert!(
        output.status.success() && output.stdout.is_empty() && output.stderr.is_empty(),
        "{output:?}"
    );
    compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap()
        .execute_value(20_000)
        .unwrap();
}
