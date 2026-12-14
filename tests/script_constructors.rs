// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::{
    bytecode,
    compiler::{self, compile},
    interpreter::Error,
};
use std::{ffi::OsStr, path::PathBuf, process::Command};

const CASES: &[(&str, &str)] = &[
    (
        "let k='constructor';print(new ({}).constructor() instanceof Object,({}) instanceof ({})[k])",
        "true true",
    ),
    (
        "let log='', key=Symbol();function A(x){this.x=x}
         let proto={get [key](){log+=this.tag;return A}};
         let o=Object.create(proto);o.tag='g';
         function arg(){log+='a';return 7}
         let instance=new o[key](arg());print(log,instance.x,instance instanceof A);
         let bad={get constructor(){log+='e';throw 42}};
         try{new bad.constructor(arg())}catch(e){print(e,log)}",
        "ga 7 true\n42 gae",
    ),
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

const REFLECT: &[(&str, &str)] = &[
    (
        "function C(){this.tag=new.target}let x=Reflect.construct(C,[],RegExp);
         print(Object.getPrototypeOf(x)===RegExp.prototype,x instanceof RegExp,x instanceof C,x.tag===RegExp)",
        "true true false true",
    ),
    (
        "let log='', token={}, sym=Symbol();
         let key={[Symbol.toPrimitive](hint){log+=hint;return sym}};
         let obj={get [sym](){log+='g';return function C(v){this.value=v}}};
         let instance=new obj[key]((log+='a',42));print(log,instance.value);
         log='';let bad={toString(){log+='t';throw token}};
         try { new obj[bad](log+='a') } catch(e) { print(e===token,log) }
         log='';try { new (null)[bad](log+='a') } catch(e) { print(e instanceof TypeError,log.length) }",
        "stringga 42\ntrue t\ntrue 0",
    ),
    (
        "function F(a,b=5){this.sum=a+b;this.count=arguments.length;this.who=()=>new.target;return 1}
         let x=Reflect.construct(F,[2]),y=Reflect['construct'](F,[3,4,5]);
         print(x.sum,x.count,x.who()===F,x instanceof F,y.sum,y.count,y.who()===F)",
        "7 1 true true 7 3 true",
    ),
    (
        "function Base(x){this.x=x;this.seen=new.target}
         class Child extends Base {n=this.x+1;constructor(x){super(x);this.target=new.target}}
         class Grandchild extends Child {}
         class Other {ignored=1;constructor(){throw 4}}
         let a=Reflect.construct(Grandchild,[8],Other);
         print(a.x,a.n,a.ignored,a.seen===Other,a.target===Other,a instanceof Other,a instanceof Child);
         let b=Reflect.construct(Child,[2]);
         print(b.n,b.target===Child,b.seen===Child,b instanceof Base)",
        "8 9 undefined true true true false\n3 true true true",
    ),
    (
        "function C(){this.n=this.value;this.target=new.target}
         function N(){throw 9}
         let p={value:17},list={length:1,get 0(){N.prototype=p;return 0}};
         let a=Reflect.construct(C,list,N);
         print(a.n,a.target===N,Object.getPrototypeOf(a)===p,a instanceof N,a instanceof C);
         for(let v of [null,3,'x']){N.prototype=v;
           let b=Reflect.construct(C,[],N);print(Object.getPrototypeOf(b)===Object.prototype,b.target===N)}",
        "17 true true true false\ntrue true\ntrue true\ntrue true",
    ),
    (
        "function N(){}
         class Base {constructor(v){this.x=v;this.t=new.target}}
         class Derived extends Base {constructor(v){N.prototype={late:7};super(v)}}
         let obj=Reflect.construct(Derived,[6],N);
         print(obj.x,obj.late,obj.t===N,obj instanceof N,obj instanceof Base)",
        "6 7 true true false",
    ),
    (
        "let log='';
         function mark(k,v){log+=k;return v}
         function F(x,y,z){log+='F';this.v=[x,y,z,arguments.length].join();this.t=new.target}
         function N(){}
         let f=F,n=N;
         let proto={get 1(){log+='b';return this.x}};
         let list={__proto__:proto,get length(){log+='l';return '3.9'},
           get 0(){log+='a';this.x=8;delete this[2];n=F;return 7},2:9,
           get [Symbol.iterator](){throw 9}};
         let a=Reflect.construct(mark('t',f),mark('i',list),mark('n',n),mark('e',f=N));
         print(log,a.v,a.t===N,a instanceof N)",
        "tinelabF 7,8,,3 true true",
    ),
    (
        "class C {constructor(...args){this.items=args}}
         function fromArgs(){return Reflect.construct(C,arguments)}
         print(fromArgs(1,2).items.join(),Reflect.construct(C,new Uint8Array([3,4])).items.join());
         let a=[5,,7];a[Symbol.iterator]=()=>{throw 1};
         let r=Reflect.construct(C,a);print(r.items.length,r.items.join(),1 in r.items);
         for(let o of [{},{length:-2},{length:NaN},{length:true,0:8}])
           print(Reflect.construct(C,o).items.length)",
        "1,2 3,4\n3 5,,7 true\n0\n0\n0\n1",
    ),
    (
        "let a=[4,5],override={ok:1};
         class F {constructor(x,y){a[1]=0;this.sum=x+y}}
         class G extends F {constructor(){return override}}
         function H(){return override}
         print(Reflect.construct(F,a).sum,a[1]);
         print(Reflect.construct(G,[],H)===override,Reflect.construct(H,[],G)===override);
         let make=k=>class {constructor(x){this.y=k+x}};
         print(Reflect.construct(make(2),[3]).y)",
        "9 0\ntrue true\n5",
    ),
    (
        "function F(){} let log='';
         function arg(k,v){log+=k;return v}
         let list={get length(){log+='l';throw 1}};
         try{Reflect.construct(arg('t',{}),arg('a',list),arg('n',null),arg('x',0))}
         catch(e){print(e.name,e.message,log)}
         try{Reflect.construct(F,null,undefined)}catch(e){print(e.name,e.message)}
         try{Reflect.construct(F)}catch(e){print(e.name,e.message)}
         try{Reflect.construct(F,list,()=>{})}catch(e){print(e.name,log)}
         try{Reflect.construct()}catch(e){print(e.name)}
         try{Reflect.construct(F,'abc')}catch(e){print(e.name)}
         try{Reflect.construct(Error,null,0)}catch(e){print(e.name,e.message)}
         try{new Reflect.construct(F,[])}catch(e){print(e.name,e.message)}",
        "TypeError Reflect.construct requires the first argument be a constructor tanx\nTypeError Reflect.construct requires the third argument be a constructor if present\nTypeError Reflect.construct requires the second argument be an object\nTypeError tanx\nTypeError\nTypeError\nTypeError Reflect.construct requires the third argument be a constructor if present\nTypeError function is not a constructor (evaluating 'new Reflect.construct(F,[])')",
    ),
    (
        "let hits=0;function F(){hits++}
         class A {m(){} static get x(){throw 1}}
         for(let bad of [null,3,{},()=>{},new A().m,Object.getOwnPropertyDescriptor(A,'x').get]){
           try{Reflect.construct(bad,[],F)}catch(e){if(e instanceof TypeError)hits+=10}
           try{Reflect.construct(F,[],bad)}catch(e){if(e instanceof TypeError)hits+=100}
         } print(hits)",
        "660",
    ),
    (
        "let log='';function fail(c){log+=c;throw c}
         class C {constructor(){fail('c')}}
         let list={get length(){log+='l';return 2},get 0(){fail('i')},get 1(){fail('x')}};
         try{Reflect.construct(null,list,fail('t'))}catch(e){log+=e}
         try{Reflect.construct(C,{get length(){fail('n')}})}catch(e){log+=e}
         try{Reflect.construct(C,list)}catch(e){log+=e}finally{log+='f'}
         try{Reflect.construct(C,[])}catch(e){log+=e}finally{log+='F'}
         print(log)",
        "ttnnliifccF",
    ),
    (
        "function F(){} for(let length of [Symbol(),1n]){
           try{Reflect.construct(F,{length})}catch(e){print(e.name,e.message)}
         }
         function shadow(Reflect){return Reflect.construct(F,[2])}
         print(shadow({n:8,construct(t,a){return this.n+a[0]}}))",
        "TypeError Cannot convert a symbol to a number\nTypeError Conversion from 'BigInt' to 'number' is not allowed.\n10",
    ),
];

fn script(source: &str) -> compiler::Script {
    compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"))
}

#[test]
fn construct_and_test_identity() {
    for &(source, expected) in CASES.iter().chain(REFLECT) {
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
fn reflect_construct_bytecode_and_limits() {
    let code = script("function F(){}Reflect.construct(F,{length:128})");
    // The ordinary call resolves the mutable Reflect.construct property.
    // Its shared builtin frame snapshots the list and constructs the target.
    assert!(
        bytecode::instructions(&code.bytecode().bytes)
            .any(|op| op.unwrap().opcode().name == "op_call")
    );
    assert!(matches!(
        code.execute_value(100),
        Err(Error::BudgetExceeded(_))
    ));
    let oversized = script("function F(){}try{Reflect.construct(F,{length:1e12})}catch(e){e.name}");
    assert_eq!(
        oversized.execute_value(200).unwrap().to_string(),
        "RangeError"
    );
    let coerced = script(
        "function C(){this.n=arguments.length}
        Reflect.construct(C,{length:{valueOf(){return 2}}}).n",
    );
    assert_eq!(coerced.execute_value(2000).unwrap().to_string(), "2");
    assert_eq!(
        script("Reflect.construct(Error,[]) instanceof Error")
            .execute_value(1000)
            .unwrap()
            .to_string(),
        "true"
    );
}

#[test]
fn computed_constructor_and_custom_instance_check() {
    let source =
        "let k={toString(){return 'C'}};let obj={C:function(){}};new obj[k]() instanceof obj.C";
    assert!(script(source).execute(1000).unwrap().as_bool().unwrap());

    // A `Symbol.hasInstance` method takes over `instanceof` and runs in the
    // shared instance frame.
    assert_eq!(
        script("function C(){}Object.defineProperty(C,Symbol.hasInstance,{value:()=>true});1 instanceof C")
            .execute_value(1000)
            .unwrap()
            .to_string(),
        "true"
    );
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
    for &(source, _) in CASES.iter().chain(REFLECT) {
        compare(&["-e".as_ref(), source.as_ref()]);
    }
}

#[test]
#[ignore = "requires WEBKIT_SOURCE, NATIVE_JSC and timeout"]
fn upstream_constructors() {
    let root = PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"))
        .join("JSTests/stress");
    // Bound the stress harness on both shells without rewriting the scripts.
    for file in [
        "reflect-construct-constant-array-literal.js",
        "reflect-construct-array-literal-argument-counts.js",
        "reflect-construct-array-literal-shapes.js",
    ] {
        let source = std::fs::read_to_string(root.join(file)).unwrap();
        let source = format!("const testLoopCount=3;\n{source}");
        assert!(
            compare(&["-e".as_ref(), source.as_ref()]).is_empty(),
            "{file}"
        );
    }
    for file in [
        "construct-overwritten-variable.js",
        "instanceof-non-object-prototype.js",
        "instanceof-dst-value-alias.js",
        "instanceof-get-by-status-for-prototype-from-llint.js",
    ] {
        assert!(compare(&[root.join(file).as_os_str()]).is_empty(), "{file}");
    }
}
