// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::{
    bytecode,
    compiler::{self, compile},
    interpreter::Error,
};
use std::{ffi::OsStr, path::PathBuf, process::Command};

const CASES: &[(&str, &str)] = &[
    (
        "function Array(n){this.n=n}let a=new Array(3);print(a.n,a instanceof Array);
         let Uint8Array=1,DataView=1;
         try{new Uint8Array(1)}catch(e){print(e.name)}
         try{new DataView(new ArrayBuffer(1))}catch(e){print(e.name)}",
        "3 true\nTypeError\nTypeError",
    ),
    (
        "function A(){} let a=new A;print(new a.constructor() instanceof A);
         let k='constructor';let o={constructor:A};print(new o[k] instanceof o[k]);
         let t={constructor:undefined};try{new t.constructor()}catch(e){print(e.name)}",
        "true\ntrue\nTypeError",
    ),
    (
        "let o=new Point(2,3); function Point(x,y){this.x=x;this.y=y}
         Point.prototype.sum=function(){return this.x+this.y};
         print(o.sum(),o.constructor===Point,o instanceof Point,Object.getPrototypeOf(o)===Point.prototype);
         let d=Object.getOwnPropertyDescriptor(Point,'prototype');
         let c=Object.getOwnPropertyDescriptor(d.value,'constructor');
         print(d.writable,d.enumerable,d.configurable,c.writable,c.enumerable,c.configurable,delete Point.prototype)",
        "5 true true true\ntrue false false true false true false",
    ),
    (
        "function C(){} let old=C.prototype,a=new C;
         C.prototype={x:3};let b=new C; C.prototype.x=4;
         print(a instanceof C,b instanceof C,b.x,old.constructor===C,old===Object.getPrototypeOf(a));
         C.prototype=old;print(a instanceof C,b instanceof C);
         Object.setPrototypeOf(b,old);print(b instanceof C)",
        "false true 4 true true\ntrue false\ntrue",
    ),
    (
        "function Base(x){this.x=x}function Sub(x){Base.call(this,x)}
         Sub.prototype=Object.create(Base.prototype);Sub.prototype.constructor=Sub;
         let a=new Sub(19);print(a.x,a instanceof Base,a instanceof Sub,a.constructor===Sub);
         Object.setPrototypeOf(Sub.prototype,null);print(a instanceof Base,a instanceof Sub)",
        "19 true true true\nfalse true",
    ),
    (
        "function C(v){this.saved=v;return v}
         for(let v of [undefined,null,0,true,'text',1n]){let a=new C(v);print(a instanceof C,a.saved===v)}
         for(let x of [{},[],()=>3,/x/])print(new C(x)===x)",
        "true true\ntrue true\ntrue true\ntrue true\ntrue true\ntrue true\ntrue\ntrue\ntrue\ntrue",
    ),
    (
        "function C(){this.x=9}for(let v of [undefined,null,42,'str',1n]){
            C.prototype=v;let c=new C;print(c.x,Object.getPrototypeOf(c)===Object.prototype,0 instanceof C);
            try{print(c instanceof C)}catch(e){print(e.name)}
        }",
        "9 true false\nTypeError\n9 true false\nTypeError\n9 true false\nTypeError\n9 true false\nTypeError\n9 true false\nTypeError",
    ),
    (
        "let log='';function A(n){log+='A';this.n=n}function B(){log+='B'}
         let obj={C:A};function base(){log+='b';return obj}function key(){log+='k';return 'C'}
         function arg(){log+='x';obj.C=B;A.prototype={v:7};return 2}
         let a=new (base()[key()])(arg());print(log,a.n,a.v,a instanceof A,a instanceof B)",
        "bkxA 2 7 true false",
    ),
    (
        "function C(){C.prototype={v:4};this.y=this.v}C.prototype.v=1;
         let x=new C();print(x.y,x instanceof C,new C().y);
         let old=C;let holder={C};let a=new holder.C(holder.C=()=>1);print(a.y,a.constructor===old)",
        "1 false 4\n4 false",
    ),
    (
        "function outer(n){return function Self(x){
           if(!new.target)return new Self(x);
           this.x=x+n;this.read=()=>[this.x,Self===new.target].join(':')
         }}
         let F=outer(10),G=outer(20),a=F(3),b=new G(4);
         print(a.read(),b.read(),a instanceof F,a instanceof G,F.prototype!==G.prototype)",
        "13:true 24:true true false true",
    ),
    (
        "const C=function Self(x=new.target){this.x=x;this.f=()=>Self};
         let a=new C;print(a.x===C,a.f()===C,a instanceof C,typeof Self);
         function Target(){'use strict';if(!new.target)return this;this.which=()=>new.target}
         print(Target()===undefined,new Target().which()===Target)",
        "true true true undefined\ntrue true",
    ),
    (
        "function Inner(x){this.x=x}function Outer(x){this.i=new Inner(x);return 0}
         function Factory(){return Inner}
         print(new new Factory()(9).x,new Outer(new Inner(4).x).i.x);
         function Fn(){return ()=>new.target}print(new Fn()()===Fn)",
        "9 4\ntrue",
    ),
    (
        "let calls=0;let arrow=()=>++calls;let method=({m(){calls++}}).m;
         print(arrow.prototype,method.prototype);
         for(let f of [arrow,method]){f.prototype={};print(Object.create(f.prototype) instanceof f);
            try{new f(++calls)}catch(e){print(e.name,calls)}}
         try{new ({m(){}}).m()}catch(e){print(e.name)}
         print(calls)",
        "undefined undefined\ntrue\nTypeError 1\ntrue\nTypeError 2\nTypeError\n2",
    ),
    (
        "let Date=1,n=0;try{new Date(n++)}catch(e){print(e.name,n)}
         for(let f of [null,undefined,{},42]){try{new f(n++)}catch(e){print(e.name,n)}
         try{print(1 instanceof f)}catch(e){print(e.name)}}",
        "TypeError 1\nTypeError 2\nTypeError\nTypeError 3\nTypeError\nTypeError 4\nTypeError\nTypeError 5\nTypeError",
    ),
    (
        "let f=()=>3;try{new f()}catch(e){print(e.message)}
         try{({}) instanceof f}catch(e){print(e.message)}
         try{0 instanceof 0}catch(e){print(e.message)}
         let obj={};try{42 instanceof obj}catch(e){print(e.message)}",
        "function is not a constructor (evaluating 'new f()')\ninstanceof called on an object with an invalid prototype property.\nRight hand side of instanceof is not an object\nobj is not a function. (evaluating '42 instanceof obj')",
    ),
    (
        "let log='';function Fail(){this.x=7;throw this}
         function Wrapper(){try{new Fail()}finally{log+='f'}}
         try{new Wrapper()}catch(e){print(log,e.x,e instanceof Fail,e instanceof Wrapper)}
         function bad(){throw 19}let x=null;try{new x(bad())}catch(e){print(e)}
         function A(){try{return {x:1}}finally{this.x=2;return 3}}print(new A().x)",
        "f 7 true false\n19\n2",
    ),
    (
        "function Link(n){if(n)this.next=new Link(n-1);this.n=n}
         let x=new Link(3);print(x.next.next.n,x.next instanceof Link);
         function R(){new R()}try{new R()}catch(e){print(e.name)}print(new Link(0).n)",
        "1 true\nRangeError\n0",
    ),
    (
        "function F(x){++x;this.a=arguments[0]}function G(x){'use strict';++x;this.a=arguments[0]}
         print(new F(2).a,new G(2).a);
         let cs=[];for(let i=0;i<3;i++){function C(){this.i=i}cs.push(C)}
         let c=new cs[1];print(c.i,c instanceof cs[1],c instanceof cs[2])",
        "3 2\n1 true false",
    ),
    (
        "function A(){}function B(){}B.prototype=A.prototype;let x=new A;
         print(x instanceof B,A.prototype instanceof A);let y=x;
         print(x instanceof (x={},A),x instanceof A,y instanceof A);
         let k=0;try{new X(k++)}catch(e){print(e.name,k)}let X=A",
        "true false\ntrue false true\nReferenceError 0",
    ),
];

fn script(source: &str) -> compiler::Script {
    compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"))
}

#[test]
fn construct_and_test_identity() {
    for &(source, expected) in CASES {
        let mut lines = vec![];
        script(source)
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
fn bytecode_and_budgets() {
    let code = script("function F(){} new F() instanceof F");
    let bytes = &code.bytecode().bytes;
    let mut names = vec![];
    let mut pc = 0;
    while pc < bytes.len() {
        let inst = bytecode::decode_at(bytes, pc).unwrap();
        names.push(inst.opcode().name);
        pc = inst.next_offset();
    }
    assert!(names.contains(&"op_construct") && names.contains(&"op_instanceof"));
    let code = script(
        "function make(x){return function C(){this.x=x}} let f=make(17),a=new f;
        for(let i=0;i<5000;i++)new (make(i))();
        new a.constructor().x===17 && a instanceof f",
    );
    assert!(matches!(code.execute(100), Err(Error::BudgetExceeded(_))));
    assert!(code.execute(500_000).unwrap().as_bool().unwrap());
}

#[test]
fn unsupported_constructor_protocols() {
    for source in [
        "let k={toString(){return 'C'}};let obj={C:function(){}};new obj[k]()",
        "new ({}).constructor()",
        "let k='constructor'; ({}) instanceof ({})[k]",
    ] {
        assert!(
            matches!(
                script(source).execute_value(1000),
                Err(Error::Unsupported { .. })
            ),
            "{source}"
        );
    }

    // A `Symbol.hasInstance` method takes over `instanceof`, which would need
    // a script call: it compiles and running it is refused.
    assert!(matches!(
        script("function C(){}C[Symbol.hasInstance]=()=>true;1 instanceof C").execute_value(1000),
        Err(Error::Unsupported {
            opcode: "Symbol.hasInstance",
            ..
        })
    ));

    for source in [
        "class C extends Object{}new C()",
        "function C(){}Reflect.construct(C,[])",
        "function C(){}new Proxy(C,{})",
    ] {
        assert!(
            matches!(
                compile(&source.encode_utf16().collect::<Vec<_>>()),
                Err(compiler::Error::Unsupported { .. } | compiler::Error::Binding { .. })
            ),
            "{source}"
        );
    }
}

fn compare(args: &[&OsStr]) -> Vec<u8> {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    let run = |bin: &OsStr| {
        let out = Command::new("timeout")
            .arg("20s")
            .arg(bin)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success() && out.stderr.is_empty(),
            "{bin:?} {args:?} {out:?}"
        );
        out.stdout
    };
    let reference = run(&native);
    assert_eq!(
        run(env!("CARGO_BIN_EXE_jsc").as_ref()),
        reference,
        "{args:?}"
    );
    reference
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn native_constructors() {
    for &(source, _) in CASES {
        compare(&["-e".as_ref(), source.as_ref()]);
    }
}

#[test]
#[ignore = "requires WEBKIT_SOURCE, NATIVE_JSC and timeout"]
fn upstream_constructors() {
    let root = PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"))
        .join("JSTests/stress");
    for file in [
        "construct-overwritten-variable.js",
        "instanceof-non-object-prototype.js",
        "instanceof-dst-value-alias.js",
        "instanceof-get-by-status-for-prototype-from-llint.js",
    ] {
        assert!(compare(&[root.join(file).as_os_str()]).is_empty(), "{file}");
    }
}
