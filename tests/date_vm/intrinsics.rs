// SPDX-License-Identifier: BSD-3-Clause
use super::{Error, compare_with_native, lines, script};

const CASES: &[(&str, &str)] = &[
    (
        "const D=Date,p=D.prototype;
let d=Object.getOwnPropertyDescriptor(D,'prototype'),m=Object.getOwnPropertyDescriptor(p,'getTime');
print(D===globalThis.Date,D.name,D.length,p.constructor===D,Object.getPrototypeOf(D)===Function.prototype,Object.getPrototypeOf(p)===Object.prototype);
print(d.writable,d.enumerable,d.configurable,m.writable,m.enumerable,m.configurable);
print(D.UTC.length,D.now.length,D.parse.length,p.setUTCHours.length,p.setMinutes.length,p.toUTCString===p.toGMTString,p.toGMTString.name);
let a=new D(...[7]);let k='getTime';print(a[k](),Object.getPrototypeOf(a)===p,a instanceof D,p instanceof D);
for(let f of [()=>p.getTime(),()=>a.getUTCYear(),()=>a.setUTCYear(1),()=>a.unknown(),()=>D.unknown()])try{f()}catch(e){print(e.name)}",
        "true Date 7 true true true\nfalse false false true false true\n7 0 1 4 3 true toUTCString\n7 true true false\nTypeError\nTypeError\nTypeError\nTypeError\nTypeError",
    ),
    (
        "class D extends Date{constructor(...args){super(...args);this.nt=new.target}getTime(){return super.getTime()+1}}
class E extends D{field=7}
let x=new E(41);gc();print(x.nt===E,x instanceof E,x instanceof Date,x.field,x.getTime(),Date.prototype.valueOf.call(x),E.UTC(2000,0));
let a=Reflect.construct(D,[2],E);print(a.nt===E,a.getTime(),a.field);
let g=createGlobalObject();class F extends g.Date{}let b=new F(3);
print(g.Date!==Date,g.Date.prototype!==Date.prototype,b instanceof g.Date,b instanceof Date,Date.prototype.getTime.call(b));
function T(){}T.prototype=null;
let v=Reflect.construct(g.Date,[5],T);print(v instanceof Date,v instanceof g.Date,v.getTime());
try{g.Date.prototype.getTime.call({})}catch(e){print(e instanceof g.TypeError,e instanceof TypeError)}
try{g.Date.prototype.toISOString.call(new Date(NaN))}catch(e){print(e instanceof g.RangeError)}",
        "true true true 7 42 41 946684800000\ntrue 3 undefined\ntrue true true false 3\ntrue false 5\ntrue false\ntrue",
    ),
    (
        "let log='';let target=new Proxy(function(){},{get(t,k){log+=k;gc();return t[k]}});
let t=Reflect.construct(Date,[{[Symbol.toPrimitive](h){log+=h;return 12}}],target);
print(log,Date.prototype.valueOf.call(t)); log='';
let x=new Date(5);Object.defineProperty(x,Symbol.toPrimitive,{value(){throw 3}});print(new Date(x).getTime());
let d=new Date(0);d.setUTCMonth({valueOf(){d.setTime(86400000);return 1}});print(d.toISOString());
let a={valueOf(){log+='a';return NaN}},b={valueOf(){log+='b';throw 4}};
try{Date.UTC(a,b)}catch(e){print(e,log)}
try{Date.prototype.setTime.call({},b)}catch(e){print(e.name,log)}
let u=Date.UTC,parse=Date.parse;Date=1;gc();print(u(1970,0),parse({toString(){return '1970-01-01'}}))",
        "defaultprototype 12\n5\n1970-02-01T00:00:00.000Z\n4 ab\nTypeError ab\n0 0",
    ),
    (
        "print(new Date({}).getTime(),Date.UTC({}),Date.UTC(2000,[1]),Date.parse({}),new Date(0).setUTCHours({}),new Date(0).setTime({}));
let d=new Date(0);for(let f of [()=>new Date(1n),()=>Date.parse(Symbol()),()=>Date.UTC(1n),()=>d.setUTCFullYear(Symbol())])try{f()}catch(e){print(e.name)}
print(d.getTime())",
        "NaN NaN 949363200000 NaN NaN NaN\nTypeError\nTypeError\nTypeError\nTypeError\n0",
    ),
    (
        "let p=Date.prototype,s=Symbol.toPrimitive,f=p[s],d=Object.getOwnPropertyDescriptor(p,s);
print(f.name,f.length,d.writable,d.enumerable,d.configurable,Object.getOwnPropertySymbols(p)[0]===s);
let log='',obj={get toString(){log+='s';return function(){log+='S';gc();return {}}},
get valueOf(){log+='v';return function(){log+='V';return 4}},[s](){throw 9}};
for(let h of ['default','number','string']){log='';print(f.call(obj,h),log)}
for(let g of [()=>f.call(1,'number'),()=>f.call(obj),()=>f.call(obj,'other'),()=>f.call({toString:0,valueOf:0},'default')])try{g()}catch(e){print(e.name)}
let t=new Date(2);t.toString=()=>'text';t.valueOf=()=>42;
print(String(t),Number(t),f.call(t,'default'),f.call(t,'number'));
delete Date.prototype.valueOf;delete t.valueOf;print(f.call(t,'number'))",
        "[Symbol.toPrimitive] 1 false false true true\n4 sSvV\n4 vV\n4 sSvV\nTypeError\nTypeError\nTypeError\nTypeError\ntext 42 text 42\ntext",
    ),
    (
        "let log='',json=Date.prototype.toJSON;
let o={[Symbol.toPrimitive](h){log+=h;return 'NaN'},get toISOString(){log+='get';gc();return function(){return this===o}}};
print(json.length,json.call(o,42),log);
for(let x of [NaN,Infinity,-Infinity])print(json.call({valueOf(){return x},get toISOString(){throw 1}}));
let a=new Date(0);a.toISOString=()=>17;print(a.toJSON());
let b=new Date(NaN);b.valueOf=()=>0;try{b.toJSON()}catch(e){print(e.name)}
for(let x of [null,undefined,{},1])try{json.call(x)}catch(e){print(e.name)}
for(let x of [{get valueOf(){throw 1}},{get toISOString(){throw 2}},{toISOString(){throw 3}}])try{json.call(x)}catch(e){print(e)}
let g=createGlobalObject();try{g.Date.prototype.toJSON.call({})}catch(e){print(e instanceof g.TypeError,e instanceof TypeError)}",
        "1 true numberget\nnull\nnull\nnull\n17\nRangeError\nTypeError\nTypeError\nTypeError\nTypeError\n1\n2\n3\ntrue false",
    ),
    (
        "let bad=new Date(NaN);print(bad.getFullYear(),bad.getTimezoneOffset(),String(bad),bad.toDateString(),bad.toTimeString(),bad.toJSON());
let d=new Date(0),log='';d.toString=()=>{log+='s';return '2000-01-01'};d.valueOf=()=>{log+='v';return 5};
print(String(d),Date.parse(d),new Date(0).setTime(d),log);
try{d.setFullYear({valueOf(){throw 3}})}catch(e){print(e,d.getTime())}",
        "NaN NaN Invalid Date Invalid Date Invalid Date null\n2000-01-01 946684800000 5 ssv\n3 0",
    ),
    (
        "let g=createGlobalObject();class D extends g.Date{}let d=new D(0),b=new Date(NaN);d.self=d;
Object.defineProperty(b,'toISOString',{get(){throw 9}});
print(JSON.stringify(d),JSON.stringify([b,{d}]));
let a=new Date(0);a.toJSON=null;a.x=1;print(JSON.stringify(a));",
        r#""1970-01-01T00:00:00.000Z" [null,{"d":"1970-01-01T00:00:00.000Z"}]
{"toJSON":null,"x":1}"#,
    ),
];

#[test]
fn construction_and_methods() {
    for &(src, expected) in CASES {
        assert_eq!(lines(src).join("\n"), expected, "{src}");
    }
}

#[test]
fn conversion_shares_budget() {
    let s = script("new Date({valueOf(){let n=0;for(let i=0;i<64;i++)n+=i;return n}})");
    assert!(matches!(
        s.execute_value(100),
        Err(Error::BudgetExceeded(_))
    ));
    assert_eq!(s.execute_value(10_000).unwrap().date_value(), Some(2016.0));
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_construction_and_methods() {
    for &(src, expected) in CASES {
        compare_with_native(src, &["UTC"], expected.lines().count());
    }
}

#[cfg(feature = "system-icu")]
const LOCAL: &str = r#"
let seen=0;
function arg(){seen++;return {[Symbol.toPrimitive](){throw 1}}}
let a=Date(arg()), b=Date.call({},arg());
print(typeof a,typeof b,seen,a.indexOf('GMT')>0,b.indexOf('GMT')>0);
let d=new Date(0),s=String(d),o={};o[d]=72;
print(s===d.toString(),Date.parse(d),o[s],[d].join()===s,String([1,d])==='1,'+s,[1,2].join(d)==='1'+s+'2');
class Local extends Date {}
let log='';
function part(x){return {valueOf(){log+=x+',';gc();return x}}}
let v=new Local(part(2021),part(2),part(14),part(2),part(30),0,0,arg());
print(log,v.toISOString(),v.getTimezoneOffset(),v.toString());
let g=createGlobalObject();
let set=g.Date.prototype.setHours;log='';
print(set.call(v,part(1),part(45)),log,v.toISOString(),g.Date.prototype.toString.call(v));
let invalid=new Date(NaN);print(invalid.setFullYear(2000,0,1),String(invalid));
let epoch=new Date(0);epoch.setHours({valueOf(){epoch.setTime(86400000);return 8}});print(epoch.toISOString());
"#;

#[cfg(feature = "system-icu")]
#[test]
fn call_and_local_coercion() {
    let out = lines(LOCAL);
    assert_eq!(out[0], "string string 2 true true");
    assert_eq!(out[1], "true 0 72 true true true");
    assert!(out[2].starts_with("2021,2,14,2,30, "));
    assert!(out[3].contains(" 1,45, "));
}

#[cfg(feature = "system-icu")]
#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_local_coercion() {
    compare_with_native(
        LOCAL,
        &[
            "UTC",
            "America/New_York",
            "Australia/Lord_Howe",
            "Asia/Kathmandu",
        ],
        6,
    );
}
