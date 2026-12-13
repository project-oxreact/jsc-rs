// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::{
    bytecode,
    compiler::{self, compile},
    interpreter::Error,
};
use std::{path::PathBuf, process::Command};

const CASES: &[(&str, &str)] = &[
    (
        "class C extends Date { valueOf(){return super.valueOf()+1} }
         let d=new C(42);print(d instanceof Date,d instanceof C,d.getTime(),Number(d))",
        "true true 42 43",
    ),
    ("class C extends Uint8Array { constructor(n){super(n);this.target=new.target} sum(){return this[0]+this[1]} }
      class D extends C { x=3 } let a=new D([256,5]);gc();
      print(a.sum(),a.x,a.target===D,a instanceof C,a instanceof D,a instanceof Uint8Array,a.constructor===D)",
     "5 3 true true true true true"),
    ("class Wide extends BigInt64Array{} const a=new Wide([2n,-1n]);print(a[0],a[1],a instanceof Wide,a instanceof BigInt64Array)",
     "2 -1 true true"),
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

const COMPUTED_KEYS: &[(&str, &str)] = &[(
    r#"
function show(name, f) { try { print(name + ':' + f()); } catch (e) { print(name + ':' + e.name + '|' + e.message); } }
show('method', function () { var log = [], key = {toString: function () { log.push('key'); return 'm'; }}; class C { [key]() { return 7; } } return [new C().m(), log.join(',')].join('|'); });
show('field', function () { var log = [], key = {toString: function () { log.push('key'); return 'x'; }}; class C { [key] = 5; } return [new C().x, log.join(',')].join('|'); });
show('static-field', function () { var log = [], key = {toString: function () { log.push('key'); return 'x'; }}; class C { static [key] = 5; static y = (log.push('init'), 6); } return [C.x, C.y, log.join(',')].join('|'); });
show('order', function () { var log = []; function k(n) { return {toString: function () { log.push('key' + n); return 'k' + n; }}; } class C { [k(1)]() {} static [k(2)] = (log.push('field2'), 2); static { log.push('block'); } [k(3)] = (log.push('field3'), 3); static [k(4)]() {} } new C(); return [Object.getOwnPropertyNames(C).join(','), Object.getOwnPropertyNames(C.prototype).join(','), log.join(',')].join('|'); });
show('symbol', function () { var k = Symbol('k'); class C { [k]() { return 8; } static [k] = 9; } var c = new C(); return [c[k](), C[k], Object.getOwnPropertySymbols(C).length].join('|'); });
show('primitive-hook', function () { var log = [], key = {}; key[Symbol.toPrimitive] = function (hint) { log.push('prim:' + hint); return 'p'; }; class C { [key]() { return 1; } } return [new C().p(), log.join(',')].join('|'); });
show('throw-method', function () { var log = [], key = {toString: function () { log.push('key'); throw new RangeError('key'); }}; try { class C { [key]() {} } return 'no'; } catch (e) { return [e.name, e.message, log.join(',')].join('|'); } });
show('throw-static', function () { var log = [], key = {toString: function () { log.push('key'); throw new SyntaxError('key'); }}; try { class C { static [key] = (log.push('init'), 1); } return 'no'; } catch (e) { return [e.name, e.message, log.join(',')].join('|'); } });
show('object-result', function () { var key = {}; key[Symbol.toPrimitive] = function () { return {}; }; try { class C { [key]() {} } return 'no'; } catch (e) { return [e.name, e.message].join('|'); } });
show('no-default', function () { try { class C { [Object.create(null)]() {} } return 'no'; } catch (e) { return [e.name, e.message].join('|'); } });
show('static-prototype', function () { var key = {toString: function () { return 'prototype'; }}; try { class C { static [key] = 1; } return 'no'; } catch (e) { return [e.name, e.message].join('|'); } });
show('computed-constructor', function () { var key = {toString: function () { return 'constructor'; }}; class C { [key]() { return 'm'; } } return [typeof C, new C().constructor()].join('|'); });
show('instance-after-static', function () { var log = [], key = {toString: function () { log.push('key'); return 'x'; }}; class C { static y = (log.push('static'), 1); [key] = (log.push('inst'), 2); } var c = new C(); return [c.x, C.y, log.join(',')].join('|'); });
"#,
    "method:7|key\n\
     field:5|key\n\
     static-field:5|6|key,init\n\
     order:length,name,prototype,k4,k2|constructor,k1|key1,key2,key3,key4,field2,block,field3\n\
     symbol:8|9|1\n\
     primitive-hook:1|prim:string\n\
     throw-method:RangeError|key|key\n\
     throw-static:SyntaxError|key|key\n\
     object-result:TypeError|Symbol.toPrimitive returned an object\n\
     no-default:TypeError|No default value\n\
     static-prototype:TypeError|Cannot declare a static field named 'prototype'\n\
     computed-constructor:function|m\n\
     instance-after-static:2|1|key,static,inst",
)];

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

const FIELDS: &[(&str, &str)] = &[
    (
        "class C { x; y=3; static z; static n=7; list=[]; static shared={} }
         let a=new C,b=new C; a.list.push(1);
         print(a.x,a.y,b.list.length,C.z,C.n,Object.keys(a).join(),Object.keys(C).join());
         print('x' in a,'x' in C.prototype,'z' in a,Object.hasOwn(C,'z'));
         function show(o,k){let d=Object.getOwnPropertyDescriptor(o,k);
            print(d.value,d.writable,d.enumerable,d.configurable)}
         show(a,'x');show(C,'n');print(delete a.y,delete C.z)",
        "undefined 3 0 undefined 7 x,y,list z,n,shared\ntrue false false true\nundefined true true true\n7 true true true\ntrue true",
    ),
    (
        "let log='';function t(x){log+=x;return x}
         class A { [t('a')]=t('f');static [t('b')]=t('s');[t('m')](){}static [t('c')]=t('u');
           constructor(x=t('p')){t('A')} who=new.target }
         class B extends A {y=t('g');constructor(v=t('d')){t('1');super();t('B')}}
         print(log);let b=new B;print(log,b.who,B.b);new B;print(log)",
        "abmcsu\nabmcsud1fpAgB undefined s\nabmcsud1fpAgBd1fpAgB",
    ),
    (
        "let key='early',i=0,s=Symbol('id');
         class K { [key]=++i; [s]=this.early; static [s]=()=>this; [1+1]='two';
           ['constructor']=4; __proto__=9; static ['__proto__']=10 }
         key='late';let a=new K,b=new K;
         print(a.early,b.early,b.late,a[s],K[s]()===K,K[s].name,a[2],a.constructor);
         print(a.__proto__,K.__proto__,Object.getPrototypeOf(a)===K.prototype,a instanceof K)",
        "1 2 undefined 1 true [id] two 4\n9 10 true true",
    ),
    (
        "class A { x=1; y=this.x+2; static v=4; static f(){return this.v+2}
           read(){return this.x+this.y} }
         class B extends A { x=super.read(); fromBase=super.read(); fn=()=>super.read();
           static v=super.v+3; static fromBase=super.f();static fn=()=>super.f() }
         class C extends B { z=this.fromBase }
         let c=new C,f=c.fn,g=C.fn;
         print(c.x,c.fromBase,c.z,f.call({}),C.v,C.fromBase,g.call({}),Object.hasOwn(C,'v'))",
        "4 7 7 7 7 9 9 false",
    ),
    (
        "function make(k,v){
           class C { [arguments[0]]=v; [this.key]=()=>this; value=()=>v; owner=C;
             static self=this; static read=()=>this; target=()=>new.target;
             constructor(v){this.arg=v} }
           let saved=C;C=0;return saved
         }
         let C=make.call({key:'me'},'x',4), a=new C(9), b=new C(1), f=a.me;
         print(a.x,a.arg,a.value(),f.call(b)===a,a.owner===C,C.self===C,C.read.call(b)===C,a.target());
         print(a.me!==b.me,a.me.name,a.value.name,C.read.name)",
        "4 9 4 true true true true undefined\ntrue me value read",
    ),
    (
        "class C { static early = new C; x=this.calc(); static mid=this.later;
            calc(){return 4} static later=C.early.x+1; static getValue=()=>this.later }
         print(C.early instanceof C,C.early.x,C.mid,C.later,C.getValue());
         class D extends C { static other=new this; z=7 }
         print(D.early===C.early,D.other instanceof D,D.other.z,D.getValue===C.getValue)",
        "true 4 undefined 5 5\ntrue true 7 true",
    ),
    (
        "let log='';function mark(x){log+=x;return x}
         class A { a=mark('a');constructor(){mark('b');return {x:5}} }
         class B extends A { y=mark('y'); z=this.x+1;
            constructor(skip){if(skip)return {};let init=()=>super();let obj=init();print(obj===this,obj.z);mark('c')} }
         let b=new B(false);new B(true);print(log,b.a,b.y,b.z,b instanceof B);
         class D extends A { field=this.x+2 } print(new D().field,log)",
        "true 6\nabyc undefined y 6 false\n7 abycab",
    ),
    (
        "let count=0;class A{constructor(){count++}}
         class B extends A{n=++count;constructor(x=super()){print(x===this,x.n);try{super()}catch(e){print(e.name)}}}
         let b=new B;print(count,b.n)",
        "true 2\nReferenceError\n3 2",
    ),
    (
        "let log='';function fail(){log+='x';throw 7}
         class A{} class B extends A{a=1; b=fail();c=2;constructor(){
            try{super()}catch(e){print(e,this.a,'b' in this,'c' in this)}
            try{super()}catch(e){print(e.name)}
         }}
         let b=new B;print(log,b.a);
         try{class C {static a=fail();static b=fail()}}catch(e){print(e,log)}
         try{class D {static x=fail();[fail()]=1}}catch(e){print(e,log)}",
        "7 1 false false\nReferenceError\nx 1\n7 xx\n7 xxx",
    ),
    (
        "let log='';try{class X{static ['prototype']=(log+='i');[(log+='k')]=1}}catch(e){print(e.name,e.message,log.length)}
         try{class Y{[Y]=1}}catch(e){print(e.name)}
         try{class Z{static [Z]=1}}catch(e){print(e.name)}
         class P{constructor(){return Object.freeze({x:7})}}
         class Q extends P{x=3}class R extends P{y=5}
         for(let f of [Q,R])try{new f}catch(e){print(e.name,e.message)}",
        "TypeError Cannot declare a static field named 'prototype' 0\nReferenceError\nReferenceError\nTypeError Attempting to change configurable attribute of unconfigurable property.\nTypeError Attempting to define property on object that is not extensible.",
    ),
    (
        "class Base{} Object.defineProperty(Base.prototype,'x',{value:3});
         class Sub extends Base {x=4;static name='field'; static length=8; static f(){return 1} static f=9}
         let s=new Sub, d=Object.getOwnPropertyDescriptor(s,'x');
         print(s.x,Base.prototype.x,d.writable,d.enumerable,d.configurable);
         print(Sub.name,Sub.length,Sub.f,Object.keys(Sub).join())",
        "4 3 true true true\nfield 8 9 length,name,f",
    ),
    (
        "class Base {static caller=4;static ['arguments']=6; a=1; x=3}
         class Sub extends Base {a; ['x']=this.x+1; x=this.x+1; static caller=super.caller+1}
         let sub=new Sub;
         print(Sub.caller,Sub.arguments,Base.caller,sub.a,sub.x,Object.keys(sub).join())",
        "5 6 4 undefined 5 a,x",
    ),
    (
        "let cs=[];for(let i=0;i<3;i++){class C {x=i; [i]=i+1; static [i]=this} cs.push(C)}
         let a=new cs[0],b=new cs[2];print(a.x,a[0],a[2],b.x,b[2],cs[0][0]===cs[0],cs[2][2]===cs[2])",
        "0 1 undefined 2 3 true true",
    ),
    (
        "class C {f=function(x){return this.v+arguments[0]}; g=function named(){return this};
           static ['h']=function(a,b=3){return this}; static target=new.target; v=2 }
         let c=new C,g=c.g;
         print(c.f(5),c.f.name,c.f.length,c.g.name,g()===undefined,C.h()===C,C.h.name,C.h.length,C.target)",
        "7 f 1 named true true h 1 undefined",
    ),
    (
        "function build(k){class A{n=2;read(){return this.n}static n=5;static read(){return this.n}}
           class B extends A{[k]=()=>super.read();static r=()=>super.read()}return B}
         let B=build('read'),x=new B;print(x.read(),B.r());x.n=6;B.n=8;print(x.read(),B.r())",
        "2 5\n6 8",
    ),
];

#[test]
fn public_fields() {
    for &(source, expected) in FIELDS {
        assert_eq!(output(source), expected, "{source}");
    }
}

#[test]
fn proxy_class_fields_use_define_property() {
    let source = "let log=[];class Base{constructor(){return new Proxy(this,{defineProperty(t,k,d){log.push(String(k));return Reflect.defineProperty(t,k,d)},get(t,k,r){return Reflect.get(t,k,r)},has(t,k){return Reflect.has(t,k)}})}}class C extends Base{x=1;y=this.x+2;get sum(){return this.x+this.y}}let c=new C;print(c.x,c.y,c.sum,Object.keys(c).join(),log.join())";
    assert_eq!(output(source), "1 3 4 x,y x,y", "{source}");
    let refused = "class Base{constructor(){return new Proxy(this,{defineProperty(){return false}})}}class C extends Base{x=1}try{new C}catch(e){print(e.name)}";
    assert_eq!(output(refused), "TypeError", "{refused}");
}

const EXPRESSIONS: &[(&str, &str)] = &[
    (
        "let Inner=8, Outer=class Inner {
            static self=Inner; static make(){return new Inner}
            who=()=>Inner; read(){return Inner} assign(){Inner=3}
            constructor(n=Inner){this.n=n}
         };
         let C=Outer;Outer=null;let x=C.make();
         print(Inner,C.name,C.self===C,x.n===C,x.who()===C,x.read()===C);
         try{x.assign()}catch(e){print(e.name,e.message)}print(x.read()===C,Inner)",
        "8 Inner true true true true\nTypeError Attempted to assign to readonly property.\ntrue 8",
    ),
    (
        "let a=class Local{static f(){return Local}};
         print(a.f()===a,typeof Local);
         try{print(Local)}catch(e){print(e.name,e.message)}
         try{new Local}catch(e){print(e.name,e.message)}
         let b=class {owner=()=>b;static self=this;static label=this.name};
         let B=b;b=7;print(B.name,B.label,B.self===B,new B().owner())",
        "true undefined\nReferenceError Can't find variable: Local\nReferenceError Can't find variable: Local\nb b true 7",
    ),
    (
        "let C=1;
         try{C=class C extends C{}}catch(e){print(e.name,e.message)}
         try{C=class C{static [C](){}}}catch(e){print(e.name,e.message)}
         try{let D=class{static x=D}}catch(e){print(e.name,e.message)}
         try{let E=class Z{[(E=2)](){}}}catch(e){print(e.name,e.message)}
         let get;let X=class Y{[(get=()=>Y,'a')]=Y};
         print(C,get()===X,new X().a===X)",
        "ReferenceError Cannot access 'C' before initialization.\nReferenceError Cannot access 'C' before initialization.\nReferenceError Cannot access '' before initialization.\nReferenceError Cannot access 'E' before initialization.\n1 true true",
    ),
    (
        "const A=class {};var B=(class{});let C;C=class{};let D;D ||= class{};let E;E ??= class{};
         let [F=class{}]=[];let {x:G=class{}}={};
         function label(H=class{}){return H.name}
         print(A.name,B.name,C.name,D.name,E.name,F.name,G.name,label());
         let t=true?class{}:null, a=[class{}],o={};o.m=class{};
         print(t.name==='',a[0].name==='',o.m.name==='',(class{}).name==='');
         let d=Object.getOwnPropertyDescriptor(A,'name');
         print(d.value,d.writable,d.enumerable,d.configurable)",
        "A B C D E F G H\ntrue true true true\nA false false true",
    ),
    (
        "let k='key',s=Symbol('tag'),u=Symbol();
         let o={foo:class {static v=this.name}, 3:class{}, [k]:class{},[s]:class{},[u]:class{},z:class Named{}};
         class Box {static a=class{}; b=class{static v=this.name}; [s]=class{};static [k]=class{}}
         let b=new Box;
         print(o.foo.name,o.foo.v,o[3].name,o.key.name,o[s].name,o[u].name==='',o.z.name);
         print(Box.a.name,b.b.name,b.b.v,b[s].name,Box.key.name)",
        "foo foo 3 key [tag] true Named\na b b [tag] key",
    ),
    (
        "let o={['read']:class{static label=this.name},['a']:class{static name=3},
            ['b']:class{static name(){return 7}}, ['c']:class{static key=Object.getOwnPropertyDescriptor(this,'name').value},
            ['d']:class{static x=0},e:class{static name=11}};
         print(o.read.label==='',o.read.name==='',o.a.name,o.b.name(),o.c.key==='',o.c.name==='',o.d.name,o.e.name);
         let T=class{static ['inner']=class{static label=this.name}};
         print(T.inner.label==='',T.inner.name==='')",
        "true true 3 7 true true d 11\ntrue true",
    ),
    (
        "let log=''; function key(x){log+=x;return x}
         let A=class extends class Base{
            constructor(x){this.x=x;this.t=new.target;log+='b'}
            m(){return this.x} static f(){return this.value}
         } {
            [key('a')]=super.m()+1; static [key('s')]=key('i'); [key('m')](){return this.a+1}
            static value=5;static fn=()=>super.f(); static example=new this(4)
         };
         let B=class extends A{z=super.m();constructor(x){super(x);log+='B'}};
         let b=new B(8);print(log,A.name,B.name,A.example.m(),A.fn(),b.z,b.t===B,b instanceof A,b instanceof B)",
        "asmibbB A B 6 5 10 true true true",
    ),
    (
        "function factory(k){
           return class Self { [this.key]=eleven(); [arguments[0]](){return this.v}
             v=k;ref=()=>Self;static make(){return new Self} }
         }
         function eleven(){return 11}
         let A=factory.call({key:'field'},'a'), B=factory.call({key:'other'},'b');
         print(A!==B,A.make().field,B.make().other,A.make().a(),B.make().b(),A.make().ref()===A,B.make().ref()===B)",
        "true 11 11 a b true true",
    ),
    (
        "let all=[];for(let i=0;i<4;i++)all.push(class { [i]=i; static [i]=this; x=i });
         let a=new all[0],b=new all[3];
         print(a.x,a[0],a[3],b.x,b[3],all[0][0]===all[0],all[3][3]===all[3])",
        "0 0 undefined 3 3 true true",
    ),
    (
        "let tests=[],steps=[];
         for(let n=0; n<3 && tests.push(class T {ref=T; id=n});steps.push(class S{ref=S; id=n})) {n++}
         print(new tests[0]().ref===tests[0],new tests[1]().id,new steps[0]().ref===steps[0],new steps[1]().id)",
        "true 2 true 3",
    ),
    (
        "let a=[]; for(let i=0;i<4;i++){a.push(class C {static make(){return new C};v=i;ref=()=>C})}
         print(a[1].make().v,a[2].make().v,a[0].make().ref()===a[0],a[1]!==a[2]);
         let X=class Outer {static Inner=class Inner {outer=Outer;inner=Inner}; child=class extends Outer {}};
         let x=new X.Inner; print(x.outer===X,x.inner===X.Inner,new (new X().child) instanceof X)",
        "1 2 true true\ntrue true true",
    ),
    (
        "let n=0;let A=class{constructor(x=++n){n++}},B=class Named{};
         for(let C of [A,B])try{C()}catch(e){print(e.name,e.message,n)}
         let D=class extends A{constructor(){return 1}};
         try{new D()}catch(e){print(e.name,e.message)}
         try{(class {})()}catch(e){print(e.name,e.message)}",
        "TypeError Cannot call a class constructor without |new| 0\nTypeError Cannot call a class constructor Named without |new| 0\nTypeError Cannot return a non-object type in the constructor of a derived class.\nTypeError Cannot call a class constructor without |new|",
    ),
    (
        "let save=5,log='';function fail(){log+='!';throw 9}
         try{save=class C{static a=fail();[log+='k']=0}}catch(e){print(e,save,log)}
         try{save=class C{static a=fail();[fail()]=0}}catch(e){print(e,save,log)}
         try{save=class C extends 1{[fail()]=0}}catch(e){print(e.name,e.message,save,log)}
         let ok=new class{v=7;read(){return this.v}};print(ok.read())",
        "9 5 k!\n9 5 k!!\nTypeError The superclass is not a constructor. 5 k!!\n7",
    ),
];

#[test]
fn class_expressions() {
    for &(source, expected) in EXPRESSIONS {
        assert_eq!(output(source), expected, "{source}");
    }
}

#[test]
fn class_expression_limits() {
    let source = "let A=class extends class{} { static x=new this; y=1 }; A.x.y";
    let class = script(source);
    assert!(matches!(class.execute(10), Err(Error::BudgetExceeded(_))));
    assert_eq!(class.execute(1_000).unwrap().get_u32(), Some(1));

    let recursive = "new (class Recur { next=new Recur })";
    assert!(matches!(
        script(recursive).execute_value(100_000),
        Err(Error::StackOverflow)
    ));
    assert_eq!(
        output("try{new (class Recur {next=new Recur})}catch(e){print(e.name,e.message)}"),
        "RangeError Maximum call stack size exceeded."
    );
}

const STATIC_BLOCKS: &[(&str, &str)] = &[
    (
        "let log='',key='score';
         class A {
           static n=1;
           static get score(){log+='g';return this.n}
           static set score(v){log+='s';this.n=v}
         }
         class B extends A {
           static n=7;
           static {super[key]+=2;this.saved=super.score;super.score=this.saved+1}
           static after=this.n
         }
         print(log,A.n,B.n,B.saved,B.after,Object.hasOwn(B,'score'))",
        "gsgs 1 10 9 10 false",
    ),
    (
        "let log=''; function mark(c){log+=c;return c}
         class C {
           static {mark('a');this.first=this.later;this.m=this.last();this.item=new C}
           [mark('i')]=mark('x');static [mark('k')]=mark('b');
           static {mark('c');this.seen=this.k}
           static later=mark('d');static {mark('e')}
           static [mark('m')](){return 1} static last(){return 8}
         }
         print(log,C.first,C.m,C.seen,C.later,C.item.i,C.item instanceof C);
         new C;print(log)",
        "ikmaxbcde undefined 8 b d x true\nikmaxbcdex",
    ),
    (
        "let n='outer';class C{
           static {print(n,typeof f);var n=1;var f;function f(){return ++n}
             this.next=f;this.read=()=>n;{var j=2;let k=4;this.add=()=>j+k}}
           static copy=n;
           static {print(n,typeof f,typeof j,typeof k);let x=8;this.readX=()=>x}
           static {let x=9;this.other=()=>x}
         }
         print(C.copy,C.next(),C.read(),C.add(),C.readX(),C.other(),n,typeof j);
         try{print(j)}catch(e){print(e.name,e.message)}",
        "undefined function\nouter undefined undefined undefined\nouter 2 2 6 8 9 outer undefined\nReferenceError Can't find variable: j",
    ),
    (
        "let V=class Local {
            static {this.saved=Local;this.arrow=()=>this;this.t=new.target;
              function f(){return [this,arguments[0],new.target]}
              let r=f(6);print(r[0]===undefined,r[1],r[2]);this.target=()=>new.target}
            static {let Local='shadow';print(Local,this.name)}
            static {this.again=Local}
         };
         let C=V; V=4;print(C.saved===C,C.again===C,C.arrow.call({})===C,C.t,C.target(),typeof Local)",
        "true 6 undefined\nshadow Local\ntrue true true undefined undefined undefined",
    ),
    (
        "function make(k){
           class A{static x=3;static f(v){return this.x+v}}
           return class B extends A {
             static x=7;
             static {this.p=super.x;this.q=super[k](1);this.read=()=>super.f(this.p)}
             static y=this.q+super.x;
           }
         }
         let C=make('f'), f=C.read; print(C.x,C.p,C.q,C.y,f.call({x:1}));
         Object.setPrototypeOf(C,{f(n){return this.y+n}});print(f())",
        "7 3 8 11 10\n14",
    ),
    (
        "class A{static x=2}
         Object.defineProperty(A,'ro',{value:4});let keys=0;
         class B extends A {static x=9; static {
           super[(++keys,'x')]+=4;super.y=this; print(this.x,super.x,keys,this.y===this);
           try{super.ro=2}catch(e){print(e.name,e.message)}
           this.bump=()=>++super.x
         }}
         print(B.bump(),A.x,B.x,A.y,B.ro)",
        "6 2 1 true\nTypeError Attempted to assign to readonly property.\n3 2 3 undefined 4",
    ),
    (
        "let C=class {static {this.label=this.name}};
         let o={field:class{static{this.v=this.name}},
            ['key']:class{static{this.v=this.name}},
            ['other']:class{static{this.v=4}},
            ['x']:class{static{Object.defineProperty(this,'name',{value:'renamed'})}}};
         class Box { static A=class{static {this.s=this.name}}; B=class{static {this.s=this.name}} }
         print(C.label,o.field.v,o.key.v==='',o.key.name==='',o.other.name,o.x.name,Box.A.s,new Box().B.s)",
        "C field true true other renamed A B",
    ),
    (
        "let log='',saved,old=5,token={};
         try{old=class Inner {
             static a=(log+='a');static {saved=this;this.ref=()=>Inner;
                 try{log+='b';throw token}finally{log+='f'}}
             static c=(log+='c');static {log+='d'}
         }}catch(e){print(e===token,log,old,saved.ref()===saved,saved.a,'c' in saved)}
         try{class K{static {log+='x'}static [(log+='k',fail())]=1}}catch(e){print(e,log)}
         function fail(){throw 7}
         try{class D {static {log+='z'}static next=fail();static {log+='!'}}}catch(e){print(e,log)}",
        "true abf 5 true a false\n7 abfk\n7 abfkz",
    ),
    (
        "let side=0;
         try{class C{static{missingStatic=++side}static late=++side}}catch(e){print(e.name,e.message,side)}
         try{class C {static {C=1}}}catch(e){print(e.name,e.message)}
         try{class C{static {print(x);let x=1}}}catch(e){print(e.name,e.message)}
         try{let D=class {static{print(D)}}}catch(e){print(e.name,e.message)}
         try{class C{static{this.prototype=1}}}catch(e){print(e.name,e.message)}",
        "ReferenceError Can't find variable: missingStatic 1\nTypeError Attempted to assign to readonly property.\nReferenceError Cannot access 'x' before initialization.\nReferenceError Cannot access 'D' before initialization.\nTypeError Attempted to assign to readonly property.",
    ),
    (
        "let classes=[];for(let i=0;i<3;i++)classes.push(class Self {
           static {let count=0;for(let j=0;j<4;j++){if(j===1)continue;if(j===3)break;count+=j}
             this.read=()=>[i,++count,this===Self].join(':')}
           static {try{throw i}catch(e){this.caught=e}finally{this.done=true}}
         });
         print(classes[0].read(),classes[2].read(),classes[0].read(),classes[1].caught,classes[2].done)",
        "0:3:true 2:3:true 0:4:true 1 true",
    ),
    (
        "function Outer(a){let parent=this;
           class A { static {this.args=()=>arguments;this.o={arguments};this.t=new.target;
             this.nested=class Inner {static {this.x=this===Inner;this.a=A}}} }
           print(A.args().length,A.args()===A.o.arguments,A.args()===arguments,A.t,
              A.nested.x,A.nested.a===A,this===parent,new.target===Outer,arguments[0])}
         new Outer(4)",
        "0 true false undefined true true true true 4",
    ),
    (
        "class C {static {
            this.call=attempt;
            function attempt(){undeclaredInStaticFn=1}
            function f(){return 'first'} function f(){return 'second'}
            this.value=f()
         }}
         try{C.call()}catch(e){print(e.name,e.message,C.value)}",
        "ReferenceError Can't find variable: undeclaredInStaticFn second",
    ),
    (
        "let count=0;class A {static {++count} static x=4}
         class B extends A{static{this.x=super.x+count;count++}static {}}
         class C extends B {static{this.x=super.x+count;count++}}
         new B;new C;print(A.x,B.x,C.x,count)",
        "4 5 7 3",
    ),
];

const INVALID_STATIC_BLOCKS: &[&str] = &[
    "class C {static {return 1}}",
    "function f(){let C=class {static {return}}}",
    "class C {static {arguments}}",
    "class C {static {var arguments}}",
    "class C {static {var await}}",
    "class C {static {await 0}}",
    "class C {static {yield 1}}",
    "class C extends Object {static {super()}}",
    "class C {static {let x;var x}}",
    "class C {static {with({}){}}}",
    "class C {static {delete missing}}",
    "while(false){class C {static {break}}}",
    "for(;false;){let C=class {static {continue}}}",
    "switch(1){case 1:class C{static{break}}}",
];

#[test]
fn static_blocks() {
    for &(source, expected) in STATIC_BLOCKS {
        assert_eq!(output(source), expected, "{source}");
    }
    let code = script("13;class C {static {1;2;3}}");
    assert_eq!(code.execute(1_000).unwrap().get_u32(), Some(13));
    let code = script("try{class C {static {for(let i=0;i<10;i++)this.x=i}}}catch(e){}");
    assert!(matches!(code.execute(50), Err(Error::BudgetExceeded(_))));
}

#[test]
fn static_block_syntax() {
    for source in INVALID_STATIC_BLOCKS {
        assert!(
            matches!(
                compile(&source.encode_utf16().collect::<Vec<_>>()),
                Err(compiler::Error::Parse(_))
            ),
            "{source}"
        );
    }
}

const ACCESSORS: &[(&str, &str)] = &[
    (
        "class A {
           get x(){return this.n} set x(v){this.n=v;return 100}
           static get x(){return this.n} static set x(v){this.n=v}
         }
         class B extends A {}
         let b=new B;
         print(b.x=2,b.x++,b.x+=4,b.n,A.prototype.n);
         print(B.x=8,B.x,A.x,Object.hasOwn(B,'x'),Object.hasOwn(b,'x'));
         let other={n:9};
         print(Reflect.get(A.prototype,'x',other),Reflect.set(A,'x',12,other),other.n)",
        "2 2 7 7 undefined\n8 8 undefined false false\n9 true 12",
    ),
    (
        "let log='',s=Symbol('tag');
         function key(k,c){log+=c;return k}
         let C=class Inner {
           static first=log;
           get [key(s,'a')](){return this.n}
           set [key(s,'b')](v){this.n=v}
           static get [key(2,'c')](){return this===Inner}
           static set [key('2','d')](v){this.n=v}
           get ['constructor'](){return 42}
         };
         let c=new C;c[s]=7;C[2]=11;
         print(log,C.first,c[s],C[2],C.n,c.constructor);
         let d=Object.getOwnPropertyDescriptor(C.prototype,s);
         print(d.get.name,d.set.name,d.get.length,d.set.length,d.enumerable,d.configurable);
         let a=Object.getOwnPropertyDescriptor(C,2);
         print(a.get.name,a.set.name,a.enumerable,a.configurable)",
        "abcd abcd 7 true 11 42\nget [tag] set [tag] 0 1 false true\nget 2 set 2 false true",
    ),
    (
        "class C { get x(){return this} set x(v=5){this.n=v} static get y(){return 1} }
         let p=C.prototype,d=Object.getOwnPropertyDescriptor(p,'x'),g=d.get;
         print(Object.keys(p).length,Object.keys(C).length,d.enumerable,d.configurable,'value' in d,'writable' in d);
         print(g.name,g.length,d.set.name,d.set.length,g.prototype,g()===undefined);
         let c=new C;c.x=undefined;print(c.n,c.x===c,delete p.x,c.x);
         try{new g}catch(e){print(e.name)}",
        "0 0 false true false false\nget x 0 set x 0 undefined true\n5 true true undefined\nTypeError",
    ),
    (
        "class C {
           get x(){return 1} set x(v){this.n=0} get ['x'](){return this.n} set x(v){this.n=v+1}
           get y(){return 2} set y(v){throw v} y(){return 3} set ['y'](v){this.m=v}
           static set z(v){throw v} static z(){return 4} static get z(){return 5}
         }
         let c=new C;c.x=6;c.y=8;
         print(c.x,c.y,c.m,C.z,Object.getOwnPropertyDescriptor(C,'z').set);
         Object.defineProperty(C.prototype,'x',{value:11});
         print(c.x,Object.getOwnPropertyDescriptor(C.prototype,'x').get)",
        "7 undefined 8 5 undefined\n11 undefined",
    ),
    (
        "class A {set x(v){throw v} static set y(v){throw v}}
         class B extends A {x=4; static y=5; static get y(){return 0}}
         let b=new B;print(b.x,B.y,Object.keys(b).join(),Object.keys(B).join())",
        "4 5 x y",
    ),
    (
        "class A {get x(){return 1} set x(v){this.y=v}}
         class B extends A {get x(){return 8}}
         let b=new B;
         print(b.x,Reflect.set(b,'x',9),b.y);
         delete B.prototype.x;
         print(b.x,Reflect.set(b,'x',9),b.y)",
        "8 false undefined\n1 true 9",
    ),
    (
        "let hits=0;function key(){hits++;return 'x'}
         class A {
           get x(){return this.n} set x(v){this.n=v}
           static get x(){return this.n} static set x(v){this.n=v}
         }
         class B extends A {
           get y(){return super.x+1} set y(v){super[key()]+=v}
           static get y(){return super['x']} static set y(v){super.x=v}
         }
         class C extends B {}
         let c=new C;c.n=2;c.y=4;C.y=9;
         print(c.y,c.n,hits,C.y,C.n,B.n,A.n);
         let d=Object.getOwnPropertyDescriptor(B.prototype,'y'),o={n:20};
         d.set.call(o,3);print(d.get.call(o),o.n,hits)",
        "7 6 1 9 9 undefined undefined\n24 23 2",
    ),
    (
        "class A {get x(){return 1}}
         class B extends A {
           get y(){this.x=2}
           set y(v){super.x=v}
           set z(v){delete this.fixed}
         }
         let b=new B;Object.defineProperty(b,'fixed',{value:1});
         print(b.x=7,b.x,Reflect.set(b,'x',3));
         try{b.y}catch(e){print(e.name)}
         try{b.y=4}catch(e){print(e.name)}
         try{b.z=1}catch(e){print(e.name)}",
        "7 1 false\nTypeError\nTypeError\nTypeError",
    ),
    (
        "let log='';function rhs(){log+='r';return 4}
         class A {get x(){log+='g';throw 1} set x(v){log+='s';throw v}}
         class B extends A {
           get y(){try{return super.x}finally{log+='f'}}
           set y(v){try{super.x=v}finally{log+='F'}}
         }
         let b=new B;
         try{b.y+=rhs()}catch(e){log+=e}
         try{b.y=rhs()}catch(e){log+=e}
         print(log);print(42)",
        "gf1rsF4\n42",
    ),
    (
        "let log='';function fail(){log+='k';throw 9}
         try{class A {static a=(log+='a');static get [fail()](){} set [log+='s'](v){}}}catch(e){print(log,e)}
         try{class B {get [B](){}}}catch(e){print(e.name)}
         try{class C {static set ['prototype'](v){}}}catch(e){print(e.name)}",
        "k 9\nReferenceError\nTypeError",
    ),
    (
        "function make(n){return class {
           get value(){return n+arguments.length}
           set value({x}){n=x+arguments.length}
         }}
         let A=make(1),B=make(2),a=new A;a.value={x:7};
         print(a.value,new B().value,Object.getOwnPropertyDescriptor(A.prototype,'value').set.length)",
        "8 2 1",
    ),
];

#[test]
fn class_accessors() {
    for &(source, expected) in ACCESSORS {
        assert_eq!(output(source), expected, "{source}");
    }
}

const PRIVATE_METHODS: &[(&str, &str)] = &[
    (
        "class C {static #m(){} static has(o){return #m in o}}
         print(C.has(C),C.has(/abc/),C.has({}));try{C.has(1)}catch(e){print(e.name)}",
        "true false false\nTypeError",
    ),
    (
        "class C {
           before=[#m in this,this.#m(1)]; #x=2;
           constructor(v=this.#m(3)){this.v=v}
           #m(x,y=4){return x+y}
           ref(){return this.#m}
           static has(o){return #m in o}
         }
         let a=new C,b=new C,m=a.ref();
         print(a.before.join(),a.v,m===b.ref(),m.name,m.length,Object.hasOwn(m,'prototype'));
         print(C.has(a),C.has(C),C.has(C.prototype),C.has(Object.create(a)),C.has({...a}));
         print(Reflect.ownKeys(a).join(),Reflect.ownKeys(C.prototype).join());
         try{new m}catch(e){print(e.name)}",
        "true,5 7 true #m 1 false\ntrue false false false false\nbefore,v constructor,ref\nTypeError",
    ),
    (
        "class A { #m(){return this} read(){return this.#m}
           direct(){return this.#m()===this && (this.#m)()===this}
           static check(o){return #m in o}
           static call(o){return o?.#m?.()}
         }
         class B extends A {#m(){return 8} run(){return this.#m()} static here(o){return #m in o}}
         let a=new A,b=new B,m=b.read();
         print(m()===undefined,m.call(a)===a,A.call(b)===b,b.direct(),b.run(),A.call(null));
         print(A.check(b),B.here(a),m===a.read(),B.here(b))",
        "true true true true 8 undefined\ntrue false true true",
    ),
    (
        "class A {
           static {print(this.#s()===this,#s in A)}
           static f=this.#s; static #s(){return this}
           static has(o){return #s in o}
           static call(){return this.#s()}
           static own(){return A.#s()}
         }
         class B extends A {}
         print(A.f.name,A.call()===A,B.own()===A,A.has(B),B.has(A),A.has(new A));
         try{B.call()}catch(e){print(e.name,e.message)}
         try{A.has(1)}catch(e){print(e.name,e.message)}",
        "true true\n#s true true false true false\nTypeError Cannot access static private method or accessor\nTypeError Cannot access static private method or accessor of a non-Object",
    ),
    (
        "let list=[];
         for(let i=0;i<3;i++){
           let C=class {
             #m(){return i} static #s(){return i+10}
             static test(o){return #m in o && #s in o.constructor}
             static read(o){return o.#m}
             static {this.closure=()=>this.#s()}
             escape(){return ()=>this.#m()}
           };
           list.push(new C)
         }
         let a=list[0],b=list[1],c=list[2],A=a.constructor,B=b.constructor;
         print(a.escape()(),b.escape()(),c.escape()(),A.closure(),B.closure());
         print(A.test(a),A.test(b),A.read(a)===B.read(b));
         try{A.read(b)}catch(e){print(e.name,e.message)}",
        "0 1 2 10 11\ntrue false false\nTypeError Cannot access private method or acessor (evaluating 'o.#m')",
    ),
    (
        "let n=0;class C {
           #m(){} static run(o){
             for(let f of [()=>o.#m(++n),()=>o.#m = ++n,()=>o.#m&&=++n,()=>#m in o])
               try{f()}catch(e){print(e.name,e.message)}
             print(n)
           }
         } C.run({}); C.run(null); C.run(new C)",
        "TypeError Cannot access private method or acessor (evaluating 'o.#m')\n\
         TypeError Cannot access private method or acessor (evaluating 'o.#m = ++n')\n\
         TypeError Cannot access private method or acessor (evaluating 'o.#m')\n1\n\
         TypeError null is not an object (evaluating 'o.#m')\n\
         TypeError null is not an object (evaluating 'o.#m = ++n')\n\
         TypeError null is not an object (evaluating 'o.#m')\nTypeError null is not an Object.\n2\n\
         TypeError Trying to access an undefined private setter\nTypeError Trying to access an undefined private setter\n5",
    ),
    (
        "class B {constructor(o){return o}}
         let count=0;
         class C extends B {
           x=++count; #m(){return this}
           static has(o){return #m in o}
           static run(o){return o.#m()}
         }
         let a={},b=Object.freeze({}); new C(a);
         for(let o of [a,b])try{new C(o)}catch(e){print(e.name,e.message)}
         print(C.has(a),C.has(b),C.run(a)===a,count)",
        "TypeError Cannot install same private methods on object more than once (evaluating 'super(...args)')\n\
         TypeError Attempting to define private method on object that is not extensible.\ntrue false true 1",
    ),
    (
        "class A {get x(){return this.n} set x(v){this.n=v} static f(){return this.n}}
         class B extends A {
           n=2; static n=42;
           #m(v){super.x+=v; return ()=>super.x}
           static #s(){return super.f()}
           static f(){return this.#s()}
           run(){return this.#m(...[3])}
         }
         let b=new B,read=b.run(); print(b.n,read(),B.f())",
        "5 5 42",
    ),
    (
        "let log='';
         class C {
           n=2; check=#p in this;
           set #p(v){log+='s';this.n=v}
           get #p(){log+='g';return this.n}
           run(){print(this.check,this.#p++,this.#p+=3,this.#p,log)}
           static {this.#x=9;print(#x in this,this.#x)}
           static get #x(){return this.x}
           static set #x(v){this.x=v}
         } new C().run()",
        "true 9\ntrue 2 6 6 gsgsg",
    ),
    (
        "class A {
           get #x(){return 1} set #y(v){}
           static run(o){for(let f of [()=>o.#x=3,()=>o.#y])try{f()}catch(e){print(e.name,e.message)}}
           static nested(){return class {set #x(v){} read(){return this.#x}}}
         }
         A.run(new A); A.run({});
         let B=A.nested(); try{new B().read()}catch(e){print(e.message)}",
        "TypeError Trying to access an undefined private setter\nTypeError Trying to access an undefined private getter\n\
         TypeError Cannot access private method or acessor (evaluating 'o.#x=3')\n\
         TypeError Cannot access private method or acessor (evaluating 'o.#y')\nTrying to access an undefined private getter",
    ),
    (
        "class Outer {
           #m(){return 7}
           static nested(){return class {read(o){return o.#m()} #other(){return 1}}}
           static #make(){return class {v=6}}
           static derived(){return class extends this.#make(){#make(){}}}
         }
         let Inner=Outer.nested(),D=Outer.derived();print(new Inner().read(new Outer),new D().v)",
        "7 6",
    ),
];

#[test]
fn private_methods_and_accessors() {
    for &(source, expected) in PRIVATE_METHODS {
        assert_eq!(output(source), expected, "{source}");
    }
}

const PRIVATE_FIELDS: &[(&str, &str)] = &[
    (
        "class C {
           before=#x in this; #x; after=#x in this;
           update(){print(this.#x,this.#x??=2,this.#x++,++this.#x,this.#x*=3,this.#x||=0)}
           static has(o){return #x in o}
           static read(o){return o?.#x}
         }
         let c=new C,d=new C; print(c.before,c.after,C.has(c),C.has(C.prototype));
         c.update(); print(C.read(c),C.read(d),C.read(null))",
        "false true true false\nundefined 2 2 4 12 12\n12 undefined undefined",
    ),
    (
        "let read,change; class A {
           static { print(#v in this); read=o=>o.#v }
           static #v=3; static x=this.#v++;
           static {change=()=>++this.#v; print(#v in this,this.#v)}
           static own(){return A.#v}
           static has(o){return #v in o}
         }
         class B extends A {static #v=9; static value(){return this.#v}}
         print(A.x,change(),B.own(),B.value(),B.has(A),B.has(B));
         try{read(B)}catch(e){print(e.name,e.message)}",
        "false\ntrue 4\n3 5 5 9 true false\nTypeError Cannot access invalid private field (evaluating 'o.#v')",
    ),
    (
        "class A {#v=2; f(){return this.#v++} static has(o){return #v in o}}
         class B extends A {
           #v=super.f()+5; g(){return this.#v}
           constructor(){super();this.#v+=1}
           static here(o){return #v in o}
         }
         let b=new B; print(b.f(),b.g(),A.has(b),B.here(b),B.here(new A),A.has(Object.create(b)))",
        "3 8 true true false false",
    ),
    (
        "function make(n){return class {
           static #s=n; #x=n; static has(o){return #x in o}
           reader(){return function(o){return o.#x}}
           next(){return ()=>++this.#x}
           static check(o){return #s in o}
         }}
         let A=make(1),B=make(2),a=new A,b=new B,read=a.reader(),next=a.next();
         print(next(),next(),read(a),read(new A),A.has(b),B.has(a),B.check(B),B.check(A));
         try{read(b)}catch(e){print(e.name)}",
        "2 3 3 1 false false true false\nTypeError",
    ),
    (
        "let classes=[];
         for(let i=0;i<4;i++){
           class C {#x=i; static #s=i; static test(o){return #x in o && o.#x===this.#s}}
           classes.push(C)
         }
         let count=0;
         for(let C of classes)for(let D of classes)if(C.test(new D))++count;
         print(count)",
        "4",
    ),
    (
        "class Outer {
           static #base=class {n=6}; #v=1;
           static inner(){return class extends this.#base {
             static #base=12;
             static get(o){return o.#v+this.#base}
           }}
           static shadow(){return class {#v=8; read(){return this.#v}}}
         }
         let I=Outer.inner(),S=Outer.shadow();
         print(new I().n,I.get(new Outer),new S().read())",
        "6 13 8",
    ),
    (
        "class C {
           #x=3; static #y=7;
           static has(o){return #x in o}
           read(){return this.#x}
         }
         let o=new C;print(Reflect.ownKeys(o).length,Object.getOwnPropertySymbols(o).length,
           Object.getOwnPropertyNames(o).length,Object.getOwnPropertyDescriptor(o,'#x'));
         print(Object.getOwnPropertySymbols(C).length,Object.getOwnPropertyNames(C).includes('#y'));
         o['#x']=42;print(o.read(),Object.keys(o).join(),JSON.stringify(o));
         print(C.has({...o}),C.has(Object.assign({},o)),C.has({'#x':3}))",
        "0 0 0 undefined\n0 false\n3 #x {\"#x\":42}\nfalse false false",
    ),
    (
        "class C { #f=function(x){return this.#x+x}; #x=10; #a=()=>this;
           #cls=class { static v=this.name };
           run(){print(this.#f.name,this.#a.name,this.#cls.name,this.#cls.v);
                 print(this.#f(1),this.#f?.(2),this.#f(...[3]),this.#a()===this)}
         } new C().run()",
        "#f #a #cls #cls\n11 12 13 true",
    ),
    (
        "let calls=0;
         class C {
           [#x in {} ? 'other' : 'read'](){return this.#x}
           #x=1;
           static set(o,p){let f=()=>{++calls;return o}; f().#x+=(o=p,3)}
         }
         let a=new C,b=new C; C.set(a,b); print(a.read(),b.read(),calls)",
        "4 1 1",
    ),
    (
        "class C {#x=1; static run(o){
           let n=0;
           for(let f of [()=>o.#x,()=>o.#x = ++n,()=>o.#x+=++n,()=>o.#x(++n)])
             try{f()}catch(e){print(e.name,e.message)}
           print(n)
         }} C.run({})",
        "TypeError Cannot access invalid private field (evaluating 'o.#x')\n\
         TypeError Cannot access invalid private field (evaluating 'o.#x = ++n')\n\
         TypeError Cannot access invalid private field (evaluating 'o.#x')\n\
         TypeError Cannot access invalid private field (evaluating 'o.#x')\n1",
    ),
    (
        "class C {#x; static has(o){return #x in o} static read(o){return o.#x}}
         for(let v of [null,undefined,1,'s']){
           try{C.has(v)}catch(e){print(e.name,e.message)}
           try{C.read(v)}catch(e){print(e.name,e.message)}
         }",
        "TypeError null is not an Object.\nTypeError null is not an object (evaluating 'o.#x')\n\
         TypeError undefined is not an Object.\nTypeError undefined is not an object (evaluating 'o.#x')\n\
         TypeError 1 is not an Object.\nTypeError Cannot access invalid private field (evaluating 'o.#x')\n\
         TypeError \"s\" is not an Object.\nTypeError Cannot access invalid private field (evaluating 'o.#x')",
    ),
    (
        "class Base {constructor(o){return o}}
         let count=0;
         class Stamp extends Base {
           #x=++count;static inc(o){return ++o.#x}
           static has(o){return #x in o}
         }
         let o={},p=Object.preventExtensions({});
         print(new Stamp(o)===o,Stamp.has(o),Stamp.has(Object.create(o)));
         for(let v of [o,p])try{new Stamp(v)}catch(e){print(e.name,e.message)}
         Object.freeze(o);print(Stamp.inc(o),Stamp.has(p),count)",
        "true true false\nTypeError Cannot redefine existing private field (evaluating 'super(...args)')\n\
         TypeError Attempting to define private field on object that is not extensible.\n2 false 3",
    ),
    (
        "class B {constructor(o){return o}}
         class C extends B {#x; constructor(o){if(o)super(o);else super({})}}
         let o={}; new C(o);
         try{new C(o)}catch(e){print(e.name,e.message)}
         class D extends B {#x=this.#x}
         try{new D({})}catch(e){print(e.name,e.message)}",
        "TypeError Cannot redefine existing private field (evaluating 'super(o)')\n\
         TypeError Cannot access invalid private field (evaluating 'super(...args)')",
    ),
    (
        "try{class Explicit { #x=this.#x; constructor() { this.z=2; } } new Explicit}catch(e){print(e.message)}
         try{class Static { static #x=this.#x; static #y=2; }}catch(e){print(e.message)}
         try{class C {static {this.#x} static #x}}catch(e){print(e.message)}",
        "Cannot access invalid private field (near '...ctor() { this.z=2; } } new Explicit}catc...')\n\
         Cannot access invalid private field (near '...try{class Static { stati...')\n\
         Cannot access invalid private field (evaluating 'this.#x')",
    ),
    (
        "let saved;
         class C {#a=(saved=this); #b=this.#b; #c;
           static check(o){print(#a in o,#b in o,#c in o)}
         }
         try{new C}catch(e){print(e.name,e.message)} C.check(saved);
         try{class D {static #v=this.#later; static #later=3}}catch(e){print(e.name)}",
        "TypeError Cannot access invalid private field (near '...(function () { })...')\ntrue false false\nTypeError",
    ),
];

const INVALID_PRIVATE_FIELDS: &[&str] = &[
    "class C {#m(){} static #m(){}}",
    "class C {#m(){} get #m(){}}",
    "class C {#m(){} #m}",
    "class C {#m(){} f(){delete this.#m}}",
    "class C {static get #x(){} set #x(v){}}",
    "class C {#x; #x}",
    "class C {static #x; #x}",
    "class C {#constructor}",
    "class C {m(){return this.#x}}",
    "class C {#x; m(){delete this.#x}}",
    "class C {#x; m(){delete this?.#x}}",
    "class C {#x; m(){return super.#x}}",
    "class C {#x; m(){return #x}}",
    "class C {#x} let c=new C; c.#x=1",
    "class C {#x} class D extends C {m(){return this.#x}}",
    "class C {static {print(#missing in this)}}",
];

#[test]
fn private_fields() {
    for &(source, expected) in PRIVATE_FIELDS {
        assert_eq!(output(source), expected, "{source}");
    }
}

#[test]
fn class_accessor_frames_obey_vm_limits() {
    for source in [
        "class C {static get x(){return this.x}} try{C.x}catch(e){e.name}",
        "class C {set x(v){this.x=v}} let c=new C;try{c.x=1}catch(e){e.name}",
    ] {
        let code = script(source);
        assert!(matches!(
            code.execute_value(100),
            Err(Error::BudgetExceeded(_))
        ));
        assert_eq!(
            code.execute_value(50_000).unwrap().to_string(),
            "RangeError"
        );
    }
}

#[test]
fn private_field_syntax() {
    for source in INVALID_PRIVATE_FIELDS {
        assert!(
            matches!(
                compile(&source.encode_utf16().collect::<Vec<_>>()),
                Err(compiler::Error::Parse(_))
            ),
            "{source}"
        );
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
fn computed_class_keys_are_observable() {
    for &(source, expected) in COMPUTED_KEYS {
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
    for source in [
        "let C=class eval{}",
        "let C=class {constructor(){} constructor(){}}",
        "let C=class {m(a,a){}}",
        "class C{constructor(){} constructor(){}}",
        "class C{m(x,x){}}",
        "class C{constructor(eval){}}",
        "class C{} let C",
        "class C{*constructor(){}}",
        "class C{async constructor(){}}",
        "class C{static prototype=1}",
        "class C{get constructor(){}}",
        "class C{static set prototype(v){}}",
        "class C{get x(a){}}",
        "class C{set x(){}}",
        "class C{set x(a,b){}}",
        "class C{set x(...args){}}",
        "class C{constructor=1}",
        "class C{x=()=>arguments}",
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
    let reference = |source: &str| {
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
        String::from_utf8(reference.stdout).unwrap()
    };
    for source in INVALID_STATIC_BLOCKS.iter().chain(INVALID_PRIVATE_FIELDS) {
        let probe = format!(
            "try{{checkScriptSyntax({source:?})}}catch(e){{print(String(e).split(':')[0])}}"
        );
        assert_eq!(reference(&probe), "SyntaxError\n", "{source}");
    }
    let compare = |source: &str| {
        assert_eq!(
            output(source),
            reference(source).trim_end_matches('\n'),
            "{source}"
        );
    };
    for &(source, _) in CASES
        .iter()
        .chain(COMPUTED_KEYS)
        .chain(DERIVED)
        .chain(FIELDS)
        .chain(EXPRESSIONS)
        .chain(STATIC_BLOCKS)
        .chain(ACCESSORS)
        .chain(PRIVATE_FIELDS)
        .chain(PRIVATE_METHODS)
    {
        compare(source);
    }
    let root = PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"));
    for file in [
        "array-literal-lexing-for-class-public-fields.js",
        "class-expression-assignment.js",
        "class-expression-generates-environment.js",
        "class-expression-should-be-tdz-in-heritage.js",
        "class-fields-function-name.js",
        "class-static-block-function-variable-declaration.js",
        "class-syntax-block-scoping.js",
        "class-static-get-weird.js",
        "class-static-accessor-name-clash-with-field.js",
        "super-dot-call-and-apply.js",
    ] {
        compare(&std::fs::read_to_string(root.join("JSTests/stress").join(file)).unwrap());
    }
    // Supply the stress harness globals and bound both engines to three iterations.
    for file in [
        "dfg-put-accessors-by-id-class.js",
        "dfg-put-getter-by-id-class.js",
        "dfg-put-getter-by-val-class.js",
        "dfg-put-setter-by-id-class.js",
        "dfg-put-setter-by-val-class.js",
    ] {
        let source = std::fs::read_to_string(root.join("JSTests/stress").join(file)).unwrap();
        compare(&format!(
            "const testLoopCount=3;function noInline(f){{}}\n{source}"
        ));
    }
}
