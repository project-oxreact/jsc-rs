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
let x=new Date(5);x[Symbol.toPrimitive]=()=>{throw 3};print(new Date(x).getTime());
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
