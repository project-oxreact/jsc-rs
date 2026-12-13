// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::compiler;
use std::process::Command;

const CASES: &[(&str, &str)] = &[
    (
        "let A=Array;var Array;eval('Array = class Other {}');print(new Array() instanceof globalThis.Array,[] instanceof A,[] instanceof Array);
         let r=Array;delete globalThis.Array;try{(function(){'use strict';Array=r})()}catch(e){print(e.name)}
         print(typeof Array,A.isArray([]))",
        "true true false\nReferenceError\nundefined true",
    ),
    (
        "let A=Array;Array=class Other{};gc();print(new Array() instanceof globalThis.Array,[] instanceof Array,[] instanceof A);
         print([1].slice().constructor===A,[2].map(x=>x).constructor===A);
         delete globalThis.Array;print(typeof Array);try{print(Array)}catch(e){print(e.name)}
         Array=A;print(Array===globalThis.Array,Array===Array.prototype.constructor)",
        "true false true\ntrue true\nundefined\nReferenceError\ntrue true",
    ),
    (
        "var Array;let A=Array;function f(){return Array}
         var Array=function(){};print(A!==Array,Array===globalThis.Array,f()===Array,new A() instanceof A);
         Array=A;let a=Array(Array=class D{});print(a[0]===Array,a instanceof A,Array!==A)",
        "true true true true\ntrue true true",
    ),
    (
        "let v=[0];let c=v.slice(v);print(c!==v,c.length,c[0],v.indexOf(c,0));
         let a=[0,1,2,3];for(let k of [1,'1',[1],[[1]],[[[2]]],[-2],[],[1,2],[null],[undefined]])
         print(a.slice(k).join(),Array.prototype.slice.call(a,k).join());
         print(a.slice([1],[[3]]).join(),Array.prototype.slice.call({length:[2],0:4,1:5},[[1]])[0])",
        "true 1 0 -1\n1,2,3 1,2,3\n1,2,3 1,2,3\n1,2,3 1,2,3\n1,2,3 1,2,3\n2,3 2,3\n2,3 2,3\n0,1,2,3 0,1,2,3\n0,1,2,3 0,1,2,3\n0,1,2,3 0,1,2,3\n0,1,2,3 0,1,2,3\n1,2 5",
    ),
    (
        "let a=[0,1,2];let k=[5];k.valueOf=function(){print('valueOf');return this};
         Object.defineProperty(k,'join',{get(){print('getter');return function(){gc();print(this===k,arguments.length);return '1'}}});
         print(a.slice(k).join());k.toString=function(){print('toString');return 2};
         print(Array.prototype.slice.call(a,k).join());k[Symbol.toPrimitive]=function(h){print(h);return 1};
         print(a.slice(k).join());let b=[1];b.join=4;print(a.slice(b).join())",
        "valueOf\ngetter\ntrue 0\n1,2\nvalueOf\ntoString\n2\nnumber\n1,2\n0,1,2",
    ),
    (
        "let a=[1,2,3];let key=[[]];Object.defineProperty(key,0,{get(){print('index');a.push(4);return [{[Symbol.toPrimitive](h){print(h);gc();return 1}}]}});
         a.constructor={get [Symbol.species](){print('species');return null}};
         print(a.slice(key).join());let k=[];k.join=()=>{throw 'join'};try{Array.prototype.slice.call(a,k)}catch(e){print(e)}
         k.join=()=>({});try{a.slice(k)}catch(e){print(e.name)}
         let x=[];x[0]=x;try{a.slice(x)}catch(e){print(e.name)}",
        "index\nstring\nspecies\n2,3\njoin\nTypeError\nRangeError",
    ),
    (
        "let proto={};let n=new Proxy(function(){},{get(t,k){print('get',k);gc();return proto}});
         let a=Reflect.construct(Array,{length:1,get 0(){print('arg');return 3}},n);
         print(Object.getPrototypeOf(a)===proto,Array.isArray(a),a.length,0 in a);
         try{Reflect.construct(Array,[-1],n)}catch(e){print(e.name)}
         class D extends Array{}let b=Reflect.construct(D,[4,5],n);print(b[0],b[1],Object.getPrototypeOf(b)===proto)",
        "arg\nget prototype\ntrue true 3 false\nget prototype\nRangeError\nget prototype\n4 5 true",
    ),
    (
        "let fail=new Proxy(function(){},{get(){throw 'newTarget'}});
         try{Reflect.construct(Array,[-1],fail)}catch(e){print(e)}
         let a=[1,2];a.constructor={[Symbol.species]:new Proxy(function(){},{construct(t,args,n){print('construct',args[0]);return {}}})};
         let r=a.slice();print(r[1],r.length)",
        "newTarget\nconstruct 2\n2 2",
    ),
    (
        "class A extends Array{}let a=A.of(4),b=A.from([1,2],function(x,i){gc();return x+this.n+i},{n:2});
         print(a instanceof A,a.length,a[0],b instanceof A,b.join(),A.of===Array.of,A.from===Array.from);
         let of=A.of,from=A.from;print(of(3).length,from('abc').join(),of(4) instanceof A,from([1]) instanceof Array);
         print(Array.isArray instanceof Function,of instanceof Function,Object.getOwnPropertyDescriptor(Array,Symbol.species).get instanceof Function)",
        "true 1 4 true 3,5 true true\n1 a,b,c false true\ntrue true true",
    ),
    (
        "class C{constructor(...args){print('new',args.length,args[0])}set length(n){print('length',n)}}
         let input={get [Symbol.iterator](){print('get');return function(){print('call');return [5].values()}}};
         let a=Array.from.call(C,input,x=>x*2);print(a instanceof C,a[0]);
         let b=Array.from.call(C,{get length(){print('len');return 1},0:3});print(b[0]);
         let c=Array.of.call(C,4,6);print(c[1])",
        "get\nnew 0 undefined\ncall\nlength 1\ntrue 10\nlen\nnew 1 1\nlength 1\n3\nnew 1 2\nlength 2\n6",
    ),
    (
        "let f=Array.from;
         let i=0;let items={[Symbol.iterator](){return this},next(){return {value:1,done:i++>0}},return(){print('closed');return {}}};
         try{f.call(class {constructor(){return Object.freeze({})}},items)}catch(e){print(e.name)}
         for(let k of ['from','of','isArray']){let d=Object.getOwnPropertyDescriptor(Array,k);print(k,d.writable,d.enumerable,d.configurable,d.value.length,d.value.name)}
         Array.from=()=>4;Array.isArray=()=>3;Array.of=()=>2;print(Array.from([]),Array.isArray([]),Array.of(1),f([5])[0])",
        "closed\nTypeError\nfrom true false true 1 from\nof true false true 0 of\nisArray true false true 1 isArray\n4 3 2 5",
    ),
    (
        "let Old=Array;globalThis.Array={prototype:5,of(){return 6}};gc();
         print(typeof Array,Array.prototype,Array.of(),[] instanceof Old,[1].constructor===Old);
         let a=Old.of(2,4);print(a instanceof Old,Old.isArray(a),Old.from(a).join())",
        "object 5 6 true true\ntrue true 2,4",
    ),
    (
        "class A extends Array{}function copy(a){return a.splice(2,2).slice(0,5).concat([1,2,3])}
         for(let i=0;i<2;i++){let p=copy([1,2,3,4,5]);let d=copy(new A(1,2,3,4,5));
         print(p instanceof A,d instanceof A,d.join());delete Array.prototype.sort;gc()}",
        "false true 3,4,1,2,3\nfalse true 3,4,1,2,3",
    ),
    (
        "let b=[4];b[Symbol.isConcatSpreadable]=false;
         let a=[1].concat({[Symbol.isConcatSpreadable]:true,length:2,0:2},b);
         print(a.length,a[1],2 in a,a[3]===b);
         let p={0:6,length:1,[Symbol.isConcatSpreadable]:true};print(Array.prototype.concat.call(p,7).join())",
        "4 2 false true\n6,7",
    ),
    (
        "class C{constructor(n){print('new',n)}set length(n){print('length',n)}}
         class A extends Array{static get [Symbol.species](){print('species');gc();return C}
         get [Symbol.isConcatSpreadable](){print('spread');return undefined}}
         let a=new A(1,2);let b={get [Symbol.isConcatSpreadable](){print('b');return true},
         get length(){print('len');return 2},get 0(){gc();print('index');return 8}};
         let c=a.concat(b,3);print(c instanceof C,c[0],c[2],3 in c,c[4])",
        "species\nnew 0\nspread\nb\nlen\nindex\nlength 5\ntrue 1 8 false 3",
    ),
    (
        "let a=[1];a.constructor={get [Symbol.species](){throw 'species'}};
         let b={get [Symbol.isConcatSpreadable](){throw 'spread'}};
         try{a.concat(b)}catch(e){print(e)}try{[].concat(b)}catch(e){print(e)}
         try{[1].concat({[Symbol.isConcatSpreadable]:true,length:9007199254740991})}catch(e){print(e.name,e.message)}
         Object.defineProperty(Array,Symbol.species,{get(){print('changed');return null}});print([2].concat([3]).join())",
        "species\nspread\nTypeError Length exceeded the maximum array length\nchanged\n2,3",
    ),
    (
        "class A extends Array{}let a=new A(1,2,3,4,5);delete a[2];
         let b=a.splice(1,2,7,8,9);print(b instanceof A,b.join(),1 in b,a.join());
         let c=a.splice(-4,3);print(c instanceof A,c.join(),a.join());
         print(a.splice() instanceof A,Array.prototype.splice.call(a,1).join(),a.join())",
        "true 2, false 1,7,8,9,4,5\ntrue 8,9,4 1,7,5\ntrue 7,5 1",
    ),
    (
        "let a=[1,2,3];class C{constructor(n){print('new',n);gc()}set length(n){print('set',n,a.join());throw 'stop'}}
         a.constructor={get [Symbol.species](){print('species');return C}};
         try{a.splice({valueOf(){print('start');return 1}},{valueOf(){print('count');return 2}},8)}catch(e){print(e,a.join())}",
        "start\ncount\nspecies\nnew 2\nset 2 1,2,3\nstop 1,2,3",
    ),
    (
        "class A extends Array{static get [Symbol.species](){return class Removed{constructor(n){this.n=n}}}}
         let a=new A(1,2,3,4);delete a[2];let r=a.splice(0,1);print(r.n,r.length,r[0],a.join(),1 in a);
         let s=a.splice(0,0,7);print(s.n,s.length,a.join(),2 in a);
         Object.defineProperty(a,3,{configurable:false});try{a.splice(2)}catch(e){print(e.name,a.length)}",
        "1 1 1 2,,4 false\n0 0 7,2,,4 false\nTypeError 4",
    ),
    (
        "let a=[0,2,3];Object.defineProperty(a,1,{configurable:true,get(){print('read');return 8},set(x){print('write',x)}});
         let r=a.splice(1,1);print(r.join(),a.length)",
        "read\nwrite 3\n8 2",
    ),
    (
        "class A extends Array{}let a=new A(4);a[1]=5;a[3]=8;
         let m=a.map((x,i,s)=>{gc();return s===a?x+i:0}),f=a.filter(x=>x>5),b=a.slice(1);
         print(m instanceof A,f instanceof A,b instanceof A,m.join(),f.join(),b.join(),0 in m,1 in b);
         print(Array.prototype.map.call(a,x=>x+1).join(),Array.prototype.filter.apply(a,[x=>true]).join())",
        "true true true ,6,,11 8 5,,8 false false\n,6,,9 5,8",
    ),
    (
        "class C{constructor(n){print('new',n);this.len=n}set 0(v){print('setter')}}
         class A extends Array{static get [Symbol.species](){print('get',this===A);gc();return C}}
         let a=new A(2,3);delete a[1];
         for(let b of [a.map(x=>x*2),a.filter(x=>true),a.slice()])print(b instanceof C,b[0],b.length,Object.keys(b).join())",
        "get true\nnew 2\nget true\nnew 0\nget true\nnew 2\ntrue 4 undefined 0,len\ntrue 2 undefined 0,len\ntrue 2 2 0,len,length",
    ),
    (
        "let a=[1,2,3];Object.defineProperty(a,'constructor',{get(){print('ctor');return {get [Symbol.species](){print('species');delete a[1];return C}}}});
         class C{constructor(n){print('size',n);gc();a.push(4)}set length(n){print('length',n)}}
         Object.defineProperty(a,'0',{get(){print('index');return 6}});
         let b=a.slice({valueOf(){print('start');return 0}});print(b[0],1 in b,b[2],3 in b)",
        "start\nctor\nspecies\nsize 3\nindex\nlength 3\n6 false 3 false",
    ),
    (
        "class A extends Array{static get [Symbol.species](){throw 'getter'}}
         let a=new A();try{a.map(1)}catch(e){print(e.name)}try{a.filter(x=>false)}catch(e){print(e)}
         let b=[];b.constructor=3;try{b.slice()}catch(e){print(e.name)}
         b.constructor={[Symbol.species]:()=>{}};try{b.map(x=>1)}catch(e){print(e.name,e.message)}
         b.constructor={[Symbol.species]:null};print(b.filter(x=>true) instanceof Array)",
        "TypeError\ngetter\nTypeError\nTypeError Species construction did not get a valid constructor\ntrue",
    ),
    (
        "let a=[2];a.constructor={[Symbol.species]:function(){return Object.preventExtensions({})}};
         try{a.map(x=>x)}catch(e){print(e.name)}
         a.constructor={[Symbol.species]:function(){return {set length(n){throw n}}}};
         try{a.slice()}catch(e){print(e)}
         try{a.filter(x=>{throw 'callback'})}catch(e){print(e)}
         a.constructor={[Symbol.species]:function(){throw 'ctor'}};try{a.map(x=>print('bad'))}catch(e){print(e)}",
        "TypeError\n1\ncallback\nctor",
    ),
    (
        "let A=Array,a=A(2),b=new A('4'),c=Array.call({},3,5);
         print(A===globalThis.Array,A===a.constructor,A.prototype===Object.getPrototypeOf(b),A===Array.prototype.constructor);
         print(typeof A,A.name,A.length,A instanceof Function,Array.isArray(Array.prototype),Array.prototype instanceof Array);
         print(a.length,0 in a,b.length,b[0],c.join(),a instanceof A,[] instanceof A);gc();
         let is=A.isArray;print(is(a),is({}),A===Array)",
        "true true true true\nfunction Array 1 true true false\n2 false 1 4 3,5 true true\ntrue false true",
    ),
    (
        "function flags(o,k){let d=Object.getOwnPropertyDescriptor(o,k);print(d.writable,d.enumerable,d.configurable)}
         flags(globalThis,'Array');flags(Array,'prototype');flags(Array,'name');flags(Array,'length');flags(Array.prototype,'constructor');
         let d=Object.getOwnPropertyDescriptor(Array,Symbol.species);
         print(Array[Symbol.species]===Array,d.enumerable,d.configurable,d.set===undefined,d.get.length,d.get.name,d.get.call(5))",
        "true false true\nfalse false false\nfalse false true\nfalse false true\ntrue false true\ntrue false true true 0 get [Symbol.species] 5",
    ),
    (
        "let A=Array;for(let x of [-1,1.5,NaN,Infinity,4294967296])try{new A(x)}catch(e){print(e.name,e.message)}
         print(A(-0).length,A(4294967295).length,A(null)[0],A(true)[0],A(2n)[0]===2n);
         print(Array(...[3]).length,new Array(...[4,5]).join(),new [].constructor(2).length)",
        "RangeError Array length must be a positive integer of safe magnitude.\nRangeError Array length must be a positive integer of safe magnitude.\nRangeError Array length must be a positive integer of safe magnitude.\nRangeError Array length must be a positive integer of safe magnitude.\nRangeError Array length must be a positive integer of safe magnitude.\n0 4294967295 null true true\n3 4,5 2",
    ),
    (
        "class A extends Array{tag='a';sum(){return this[0]+this[1]}}
         class B extends A{constructor(...xs){super(...xs);this.target=new.target}}
         let b=new B(2,3);fullGC();print(b instanceof B,b instanceof A,b instanceof Array,Array.isArray(b),b.tag,b.sum(),b.target===B);
         print(Object.getPrototypeOf(B)===A,Object.getPrototypeOf(A)===Array,B[Symbol.species]===B,B.isArray(b));
         print(b.push(7),b.join(),Object.keys(b).join())",
        "true true true true a 5 true\ntrue true true true\n3 2,3,7 0,1,2,tag,target",
    ),
    (
        "let Base=Array;let C=class extends Base{};
         let a=new C(5);a[2]=6;let d=Object.getOwnPropertyDescriptor(a,'length');
         print(a.length,d.writable,d.enumerable,d.configurable,0 in a,Object.keys(a).join());
         Object.defineProperty(a,'3',{value:9,configurable:false});a.length=1;print(a.length,a[3],a[2],a.constructor===C);
         try{new C(-2)}catch(e){print(e.name)}",
        "5 true false false false 2\n4 9 6 true\nRangeError",
    ),
    (
        "function F(){}let a=Reflect.construct(Array,[1,2],F);print(Array.isArray(a),a instanceof F,a instanceof Array,a.length,a[1]);
         F.prototype=3;let b=Reflect.construct(Array,[2],F);print(b instanceof Array,0 in b);
         let o=Reflect.construct(function(){this.v=new.target},[],Array);print(o instanceof Array,Array.isArray(o),o.v===Array);
         let x=Object.create(Array.prototype);print(x instanceof Array,Array.isArray(x))",
        "true true false 2 2\ntrue false\ntrue false true\ntrue false",
    ),
    (
        "let A=Array;let old=A.prototype;let replacement=function Fake(){};Array.prototype.constructor=replacement;
         print([].constructor===replacement,A===Array,[] instanceof A);delete old.constructor;gc();print(Array===A,Array.prototype===old);
         function f(Array){class D extends Array{}return new D().x}print(f(class {x=8}))",
        "true true true\ntrue true\n8",
    ),
];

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
fn array_subclasses() {
    for &(source, expected) in CASES {
        assert_eq!(output(source), expected, "{source}");
    }
}

#[test]
fn array_constructor_is_distinct_per_realm() {
    let code = script("Array");
    let first = code.execute_value(100).unwrap();
    let second = code.execute_value(100).unwrap();
    assert_ne!(first, second);
}

#[test]
fn species_calls_share_frame_and_instruction_limits() {
    use jsc_rs::interpreter::Error;
    let recursive = script(
        "class A extends Array{static get [Symbol.species](){return new A().slice()}}
         try{new A().slice()}catch(e){e.name}",
    );
    assert!(matches!(
        recursive.execute_value(200),
        Err(Error::BudgetExceeded(_))
    ));
    assert_eq!(
        recursive.execute_value(200_000).unwrap().to_string(),
        "RangeError"
    );
    let sparse = script("class A extends Array{} new A(1000).map(x=>x)");
    assert!(matches!(
        sparse.execute_value(250),
        Err(Error::BudgetExceeded(_))
    ));
}

#[test]
fn array_bound_conversion_shares_limits() {
    use jsc_rs::interpreter::Error;
    // Neither direct slicing nor nested joins may walk a sparse array
    // outside the instruction budget.
    for source in [
        "[1].slice(new Array(1000))",
        "Array.prototype.slice.call([1], [new Array(1000)])",
    ] {
        assert!(matches!(
            script(source).execute_value(400),
            Err(Error::BudgetExceeded(_))
        ));
    }
    let repeated = script("let a=[1];a.slice(a);a.slice(a);a.slice(a);a.slice(a)");
    assert!(repeated.locals() < 256, "{}", repeated.locals());
}

#[test]
fn shell_array_constructor() {
    let source = "class A extends Array{}let a=new A(2);gc();print(a instanceof Array,a.constructor===A,0 in a)";
    let result = Command::new(env!("CARGO_BIN_EXE_jsc"))
        .args(["-e", source])
        .output()
        .unwrap();
    assert!(
        result.status.success() && result.stderr.is_empty(),
        "{result:?}"
    );
    assert_eq!(result.stdout, b"true true false\n");
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and timeout"]
fn native_arrays() {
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
