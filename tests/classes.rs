// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::{
    bytecode,
    compiler::{self, compile},
    interpreter::Error,
};
use std::{path::PathBuf, process::Command};

const CASES: &[(&str, &str)] = &[
    (
        "class Empty {} let a=new Empty,b=new Empty(7);
         print(typeof Empty,Empty.name,Empty.length,a!==b,a instanceof Empty,b.constructor===Empty);
         print(Object.getPrototypeOf(a)===Empty.prototype,Object.getPrototypeOf(Empty.prototype)===Object.prototype);
         print(Object.keys(a).length,Object.keys(Empty.prototype).length,Object.keys(Empty).length)",
        "function Empty 0 true true true\ntrue true\n0 0 0",
    ),
    (
        "class Point {
           sum(){return this.x+this.y}
           constructor(x,y=3){this.x=x;this.y=y;this.target=()=>new.target}
           static make(x){return new this(x)}
         }
         let a=Point.make(5),b=new Point(9,8);
         print(a.sum(),b.sum(),a.sum===b.sum,a.target()===Point,Point.length,Point.make.length);
         print(Object.getOwnPropertyNames(Point).join(),Object.getOwnPropertyNames(Point.prototype).join());
         print(a.sum.name,a.sum.length,a.sum.prototype,typeof a.make,typeof Point.sum)",
        "8 17 true true 1 1\nlength,name,prototype,make constructor,sum\nsum 0 undefined undefined undefined",
    ),
    (
        "class C { m(){} static f(){} }
         function show(o,k){let d=Object.getOwnPropertyDescriptor(o,k);
           print(k,d.value===o[k],d.writable,d.enumerable,d.configurable)}
         let p=C.prototype;show(C,'prototype');show(p,'constructor');show(p,'m');show(C,'f');
         show(C,'name');show(p.m,'length');
         C.prototype={};print(C.prototype===p,delete C.prototype);
         try{(function(){'use strict'; C.prototype=null})()}catch(e){print(e.name)}
         p.m=()=>9;print(new C().m(),delete p.m,delete p.constructor)",
        "prototype true false false false\nconstructor true true false true\nm true true false true\nf true true false true\nname true false false true\nlength true false false true\ntrue false\nTypeError\n9 true true",
    ),
    (
        "class Strict {
           constructor(x){++x;this.a=arguments[0]}
           who(){return this}
           read(x){++x;return ()=>[arguments[0],this.a,new.target===undefined].join(':')}
           static detached(){return this}
         }
         let s=new Strict(3),f=s.who,g=Strict.detached;
         print(s.a,s.read(4)(),f()===undefined,f.call(null)===null,f.call(7)===7,g()===undefined);
         try{new s.who()}catch(e){print(e.name)}
         try{new Strict.detached()}catch(e){print(e.name)}",
        "3 4:3:true true true true true\nTypeError\nTypeError",
    ),
    (
        "let n=0; class C {constructor(x=++n){n+=10}} let alias=C,obj={C};
         try{C()}catch(e){print(e.name,e.message,n)}
         try{alias(++n)}catch(e){print(e.name,n)}
         try{obj.C()}catch(e){print(e.name,n)}
         try{C.call({})}catch(e){print(e.name,n)}
         try{C.apply(null,[])}catch(e){print(e.name,n)}
         try{[1].map(C)}catch(e){print(e.name,n)}
         new C;print(n);
         class Empty{} try{Empty()}catch(e){print(e.message)}",
        "TypeError Cannot call a class constructor C without |new| 0\nTypeError 1\nTypeError 1\nTypeError 1\nTypeError 1\nTypeError 1\n12\nCannot call a class constructor Empty without |new|",
    ),
    (
        "class Replace {constructor(x){this.x=x;return x}}
         let o={},a=new Replace(4);print(a.x,a instanceof Replace,new Replace(o)===o);
         class Fail {constructor(){this.n=5;throw this}}
         try{new Fail()}catch(e){print(e instanceof Fail,e.n)}",
        "4 true true\ntrue 5",
    ),
    (
        "function early(){return new C}
         try{early()}catch(e){print(e.name)}
         try{print(typeof C)}catch(e){print(e.name)}
         class C { constructor(x=C){this.saved=x} self(){return C} static write(){C=1} }
         let old=C,a=early(); C=42; print(a.saved===old,a.self()===old,new old().saved===old,C);
         try{old.write()}catch(e){print(e.name)}
         {class C{} print(typeof C,new C instanceof C)} print(C)",
        "ReferenceError\nReferenceError\ntrue true true 42\nTypeError\nfunction true\n42",
    ),
    (
        "let list=[];for(let i=0;i<3;++i){
           class Item{value(){return i} static self(){return Item}}
           list.push(Item)
         }
         let first=list[0],last=list[2];
         print(first.self()===first,last.self()===last,new first().value(),new last().value());
         print(first.prototype!==last.prototype,new first instanceof last,typeof Item);
         try{new Item}catch(e){print(e.name)}",
        "true true 0 2\ntrue false undefined\nReferenceError",
    ),
    (
        "function make(k,n){class Counter {
           [arguments[0]](x=1){return this.n+=x}
           constructor({start}={start:n}){this.n=start}
           static of(...xs){return new Counter({start:xs.length})}
         }return Counter}
         let A=make('inc',7),B=make('add',2);
         print(new A().inc(),B.of(1,2).add(5),A.prototype.inc.name,A.length,A.of.length)",
        "8 7 inc 0 0",
    ),
    (
        "let i=0,k=Symbol('v');class X {
           [i++](){return 4} static [i++](){return 5}
           [k](){return 6} __proto__(){return 7}
           'a'(){return 8} a(){return 9} 2(){return 10}
         }
         let x=new X;print(i,x[0](),X[1](),x[k](),x[k].name,x.__proto__(),x.a(),x[2].name);
         try{class Bad{[Bad](){}}}catch(e){print(e.name)}
         try{class Bad{static ['prototype'](){}}}catch(e){print(e.name)}",
        "2 4 5 6 [v] 7 9 2\nReferenceError\nTypeError",
    ),
    (
        "class Array {constructor(x){this.x=x} map(f){return f(this.x)}}
         let a=new Array(3);print(a.map(x=>x+2),a instanceof Array);
         let other={x:10,map:a.map};print(other.map(x=>x*2))",
        "5 true\n20",
    ),
];

const DERIVED: &[(&str, &str)] = &[
    (
        "class A{} class B extends A {
            proto(){return super.__proto__}
            static missing(){return super.unknown()}
         }
         let b=new B;print(b.proto()===B.prototype,b.proto.call({})===Object.prototype);
         try{B.missing()}catch(e){print(e.name)}",
        "true true\nTypeError",
    ),
    (
        "class A {
           constructor(x,y){this.total=x+y;this.count=arguments.length;this.target=()=>new.target}
           read(){return this.total}
           static make(x){return new this(x,2)}
         }
         class B extends A {}
         class C extends B {}
         let c=C.make(4), b=new B(2,3,4);
         print(c.read(),c.target()===C,b.target()===B,b.count,B.length,C.name);
         print(c instanceof A,c instanceof B,c instanceof C,c.constructor===C);
         print(Object.getPrototypeOf(C)===B,Object.getPrototypeOf(B.prototype)===A.prototype);
         print(B.make===A.make,C.prototype.read===A.prototype.read,Object.keys(c).join());
         try{C()}catch(e){print(e.name,e.message)}",
        "6 true true 3 0 C\ntrue true true true\ntrue true\ntrue true total,count,target\nTypeError Cannot call a class constructor C without |new|",
    ),
    (
        "class A { constructor(x){this.x=x;this.which=new.target}
           f(y){return this.x+y} static who(){return this.name} }
         class B extends A {
           constructor(x){let result=super(x*2);this.same=result===this;this.y=super.f(1)}
           f(y){return super.f(y)+3}
           static who(){return super.who()+'!'}
         }
         class C extends B {f(y){return super.f(y)+4}}
         let c=new C(5), f=B.prototype.f, g=C.who;
         print(c.same,c.which===C,c.y,c.f(2),C.who(),f.call({x:7},2),g.call({name:'ok'}))",
        "true true 11 19 C! 12 ok!",
    ),
    (
        "function Base(a,b){this.x=a+b;this.ctor=new.target;return 1}
         Base.prototype.read=function(){return this.x};
         class Sub extends Base {constructor(...args){super(...args)}}
         let a=new Sub(3,8);print(a.read(),a.ctor===Sub,a instanceof Base,a instanceof Sub);
         let old=Base.prototype; Base.prototype={}; let b=new Sub(4,6);
         print(b.read(),Object.getPrototypeOf(Sub.prototype)===old,b instanceof Base,b instanceof Sub)",
        "11 true true true\n10 true false true",
    ),
    (
        "let n=0;class A{constructor(){this.n=++n}}
         class B extends A {constructor(mode){
           if(mode===1)this.x=1;
           if(mode===2)return 42;
           if(mode===3){super();super()}
           if(mode===4){super();return null}
           if(mode===5)return {};
           if(mode===6){super();return undefined}
           if(mode===7)super.f();
         }}
         for(let i=0;i<8;++i)try{let b=new B(i);print(b.n,b instanceof B)}catch(e){print(e.name)}
         print(n);try{new B(0)}catch(e){print(e.message)}
         try{new B(2)}catch(e){print(e.message)}
         try{new B(3)}catch(e){print(e.message)}",
        "ReferenceError\nReferenceError\nTypeError\nReferenceError\nTypeError\nundefined false\n4 true\nReferenceError\n4\n'super()' must be called in derived constructor before accessing |this| or returning non-object.\nCannot return a non-object type in the constructor of a derived class B.\n'super()' can't be called more than once in a constructor.",
    ),
    (
        "let log='';class A{constructor(x){log+=x;if(x===1)throw 8;return {x}}}
         class B extends A{constructor(){
           try{super(1)}catch(e){print(e)}
           try{this.x}catch(e){print(e.name)}
           super(2);try{super(3)}catch(e){print(e.name,this.x)}
           this.y=5
         }}let b=new B;print(log,b.x,b.y,b instanceof B)",
        "8\nReferenceError\nReferenceError 2\n123 2 5 false",
    ),
    (
        "class A{constructor(){this.n=7}}
         class B extends A{constructor(x){try{if(x)return 1;return}finally{super();if(x)return this}}}
         print(new B(0).n,new B(1).n);
         class C extends A{constructor(){try{return 1}catch(e){return {}}}}
         try{new C}catch(e){print(e.name)}",
        "7 7\nTypeError",
    ),
    (
        "class A{constructor(v){this.v=v} get(){return this.v}}
         class B extends A {
           constructor(read=()=>this){try{read()}catch(e){print(e.name)}
             let init=()=>super(new.target);init();this.read=read}
           fn(){return ()=>super.get()}
         }
         let b=new B;print(b.read()===b,b.fn()()===B);
         class C extends A{constructor(x=super(8)){this.same=x===this}}
         let c=new C;print(c.v,c.same);try{new C(1)}catch(e){print(e.name)}",
        "ReferenceError\ntrue true\n8 true\nReferenceError",
    ),
    (
        "let log='';class A {f(x){return this.v+x} static f(){return this.name}}
         class B extends A {f(){return super[(log+='k','f')]((log+='a',2))} static f(){return super.f()}}
         let old=B, o={v:5,f:B.prototype.f}; B=0;
         print(o.f(),log,old.f());
         Object.setPrototypeOf(old.prototype,{f(x){return this.v*x}});
         Object.setPrototypeOf(old,{f(){return this.name+'!'}});
         print(o.f(),old.f(),log)",
        "7 ka B\n10 B! kaka",
    ),
    (
        "class A{constructor(){this.kind='A'}} class X{constructor(){this.kind='X'}}
         class B extends A{constructor(){super(Object.setPrototypeOf(B,X))}}
         let b=new B,c=new B; print(b.kind,c.kind,c instanceof B,c instanceof A,c instanceof X)",
        "A X true true false",
    ),
    (
        "let log='';function base(){log+='b';return A}
         class A{} class B extends base(){[(log+='k','m')](){return super.constructor}}
         print(log,new B().m()===A);
         try{class Self extends Self{}}catch(e){print(e.name)}
         for(let x of [undefined,0,{},()=>1])try{class Bad extends x{[(log+='x','m')](){}}}catch(e){print(e.message)}
         function F(){} F.prototype=2;try{class Bad extends F{}}catch(e){print(e.message)}
         F.prototype=null; class Good extends F{} print(Object.getPrototypeOf(Good.prototype)===null,log)",
        "bk true\nReferenceError\nThe superclass is not a constructor.\nThe superclass is not a constructor.\nThe superclass is not a constructor.\nThe superclass is not a constructor.\nThe value of the superclass's prototype property is not an object or null.\ntrue bk",
    ),
    (
        "class N extends null{constructor(){return Object.create(new.target.prototype)}}
         let n=new N;print(n instanceof N,Object.getPrototypeOf(N.prototype)===null);
         class Bad extends null{}try{new Bad}catch(e){print(e.name,e.message)}
         class Array {read(){return 3}}class Local extends Array{} print(new Local().read())",
        "true true\nTypeError function is not a constructor (evaluating 'super(...args)')\n3",
    ),
    (
        "let list=[];for(let i=0;i<3;i++){
           class A{m(){return i} static get(){return i}}
           class B extends A{m(){return super.m()} static get(){return super.get()}}
           list.push(B)
         }
         let F=list[0],G=list[2];print(new F().m(),F.get(),new G().m(),G.get(),new F instanceof G)",
        "0 0 2 2 false",
    ),
];

#[test]
fn derived_classes() {
    for &(source, expected) in DERIVED {
        assert_eq!(output(source), expected, "{source}");
    }
}

fn script(source: &str) -> compiler::Script {
    compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"))
}

fn output(source: &str) -> String {
    let mut lines = Vec::new();
    script(source)
        .execute_value_with_output(1_000_000, |args| {
            lines.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        })
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"));
    lines.join("\n")
}

#[test]
fn base_classes() {
    for &(source, expected) in CASES {
        assert_eq!(output(source), expected, "{source}");
    }
}

#[test]
fn declarations_emit_definitions_and_preserve_completion() {
    let code = script("13; class C { m(){} }");
    let ops: Vec<_> = bytecode::instructions(&code.bytecode().bytes)
        .map(|inst| inst.unwrap().opcode().name)
        .collect();
    assert!(ops.contains(&"op_define_data_property"));
    assert_eq!(code.execute(100).unwrap().get_u32(), Some(13));
    assert!(matches!(code.execute(4), Err(Error::BudgetExceeded(_))));
}

#[test]
fn unsupported_class_features() {
    for (source, expected) in [
        (
            "class C extends Array {}",
            "class heritage from a native constructor",
        ),
        (
            "class C extends Map {}",
            "class heritage from a native constructor",
        ),
        (
            "class C extends Error {}",
            "class heritage from a native constructor",
        ),
        (
            "class C extends Uint8Array {}",
            "class heritage from a native constructor",
        ),
        ("let C=class {}", "class expression"),
        ("class C { x=1 }", "class field"),
        ("class C { static x }", "class field"),
        ("class C { #x }", "class field"),
        ("class C { #f(){} }", "private class method"),
        ("class C { static {} }", "class static block"),
        ("class C { get x(){} }", "class accessor"),
        ("class C { set x(v){} }", "class accessor"),
        ("class C { m(){super.x=2} }", "super"),
    ] {
        assert!(
            matches!(
                compile(&source.encode_utf16().collect::<Vec<_>>()),
                Err(compiler::Error::Unsupported { feature, .. }) if feature == expected
            ),
            "{source}"
        );
    }
    for source in [
        "class C{constructor(){} constructor(){}}",
        "class C{m(x,x){}}",
        "class C{constructor(eval){}}",
        "class C{} let C",
        "class C{*g(){}}",
        "class C{async f(){}}",
        "class C{constructor(){super()}}",
        "class C extends A{m(){super()}}",
    ] {
        assert!(
            matches!(
                compile(&source.encode_utf16().collect::<Vec<_>>()),
                Err(compiler::Error::Parse(_))
            ),
            "{source}"
        );
    }
}

#[test]
#[ignore = "requires NATIVE_JSC, WEBKIT_SOURCE and timeout"]
fn native_classes() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    let compare = |source: &str| {
        let reference = Command::new("timeout")
            .arg("20s")
            .arg(&native)
            .args(["-e", source])
            .output()
            .unwrap();
        assert!(
            reference.status.success() && reference.stderr.is_empty(),
            "{source}\n{reference:?}"
        );
        let expected = String::from_utf8(reference.stdout).unwrap();
        assert_eq!(output(source), expected.trim_end_matches('\n'), "{source}");
    };
    for &(source, _) in CASES.iter().chain(DERIVED) {
        compare(source);
    }
    let root = PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"));
    for file in [
        "class-syntax-block-scoping.js",
        "super-dot-call-and-apply.js",
    ] {
        compare(&std::fs::read_to_string(root.join("JSTests/stress").join(file)).unwrap());
    }
}
