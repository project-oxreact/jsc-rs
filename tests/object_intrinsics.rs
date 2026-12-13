// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::compiler;
use std::process::Command;

const CASES: &[(&str, &str)] = &[
    (
        "let O=Object,a={x:1};print(O===globalThis.Object,O===a.constructor,O===O.prototype.constructor,O.name,O.length,O instanceof Function);
         print(O(a)===a,new O(a)===a,O.call(null,a)===a,new Object(...[a])===a);
         print(O(3) instanceof Number,new O('x') instanceof String,O(false) instanceof Boolean,O(null) instanceof O);
         let d=O.getOwnPropertyDescriptor(O,'prototype');print(d.writable,d.enumerable,d.configurable,O.getPrototypeOf(O.prototype)===null)",
        "true true true Object 1 true\ntrue true true true\ntrue true true true\nfalse false false true",
    ),
    (
        "class Base extends Object{n=2;constructor(x){super(x);this.target=new.target} get(){return this.n}}
         class D extends Base{}let arg={x:1};let d=new D(arg);gc();
         print(d!==arg,d.x,d.target===D,d.get(),d instanceof D,d instanceof Base,d instanceof Object);
         class A extends Object{}let a=new A(3);print(a instanceof A,a instanceof Number,Object.getPrototypeOf(a)===A.prototype);
         print(Object.getPrototypeOf(Base)===Object,Object.getPrototypeOf(Base.prototype)===Object.prototype)",
        "true undefined true 2 true true true\ntrue false true\ntrue true",
    ),
    (
        "let O=Object,v={},p={x:7};function F(){}F.prototype=p;
         let N=new Proxy(F,{get(t,k){print(k);gc();return t[k]}});
         let a=Reflect.construct(O,{get length(){print('length');return 1},get 0(){print('index');return v}},N);
         print(a!==v,a.x,O.getPrototypeOf(a)===p,a instanceof F,Reflect.construct(O,[v],O)===v);
         try{Reflect.construct(Object,[],new Proxy(F,{get(){throw 'proto'}}))}catch(e){print(e)}
         function C(){this.t=new.target}let c=Reflect.construct(C,[],Object);print(c.t===Object,c instanceof C,c instanceof O)",
        "length\nindex\nprototype\ntrue 7 true true true\nproto\ntrue false true",
    ),
    (
        "let g=createGlobalObject(),O=g.Object,v={};let x=new O(),y=O(1);
         print(O!==Object,O===x.constructor,x instanceof O,x instanceof Object,y instanceof g.Number,y instanceof Number);
         let F=g.eval('(function F(){})');F.prototype=3;
         let d=Reflect.construct(Object,[v],F);print(d!==v,d instanceof O,d instanceof Object);
         let e=Reflect.construct(O,[v],Object);print(e!==v,e instanceof Object,e instanceof O);
         class D extends O{}let a=new D(v);print(a!==v,a instanceof O,a instanceof Object,a instanceof D)",
        "true true true false true false\ntrue true false\ntrue true false\ntrue true false true",
    ),
    (
        "let O=Object;Object=class C{constructor(x){this.x=x}};print(Object===globalThis.Object,new Object(3).x,new O() instanceof O);
         Object=O;let x={};let v=new Object((Object=function(){},x));print(v===x,Object!==O);globalThis.Object=O;
         function f(Object){return new Object(2)}print(f(O) instanceof Number)",
        "true 3 true\ntrue true\ntrue",
    ),];

fn script(source: &str) -> compiler::Script {
    compiler::compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"))
}

fn output(source: &str) -> String {
    let mut lines = vec![];
    script(source)
        .execute_value_with_output(100_000, |args| {
            lines.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        })
        .unwrap_or_else(|e| panic!("{source}\n{lines:?} {e:?}"));
    lines.join("\n")
}

#[test]
fn object_intrinsics() {
    for &(source, expected) in CASES {
        assert_eq!(output(source), expected, "{source}");
    }
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and timeout"]
fn native_object_intrinsics() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    for &(source, _) in CASES {
        let result = Command::new("timeout")
            .arg("20s")
            .arg(&native)
            .args(["-e", source])
            .output()
            .unwrap();
        assert!(
            result.status.success() && result.stderr.is_empty(),
            "{source}\n{result:?}"
        );
        assert_eq!(
            output(source),
            String::from_utf8(result.stdout)
                .unwrap()
                .trim_end_matches('\n'),
            "{source}"
        );
    }
}
