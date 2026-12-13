// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::{compiler::compile, interpreter::Error};
use std::process::Command;

fn run(source: &str) -> String {
    let script = compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"));
    let mut lines = Vec::new();
    script
        .execute_value_with_output(500_000, |values| {
            lines.push(
                values
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        })
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"));
    lines.join("\n")
}

fn compare(source: &str) {
    compare_with(source, &[]);
}

fn compare_with(source: &str, options: &[&str]) {
    let shell = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    let output = Command::new("timeout")
        .arg("15s")
        .arg(shell)
        .args(options)
        .args(["-e", source])
        .output()
        .unwrap();
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{source}\n{output:?}"
    );
    assert_eq!(
        run(source),
        String::from_utf8(output.stdout)
            .unwrap()
            .trim_end_matches('\n'),
        "{source}"
    );
}

const PARSE: &[(&str, &str)] = &[
    (
        r#"let parse=JSON.parse,log=[];let v=parse(' {"b":1,"1":2,"b": 2.00,"a":[-0,null,true,"\\u0061"]} ',function(k,v,c){
log.push(k+":"+c.source); if(k==="0")return; return v
});print(log.join("|"),v.a.length,0 in v.a,Object.keys(v).join(","))"#,
        r#"1:2|b:2.00|0:-0|1:null|2:true|3:"\u0061"|a:undefined|:undefined 4 false 1,b,a"#,
    ),
    (
        r#"let last;let ans=JSON.parse(" 9007199254740993 ",function(k,v,c){gc();print(k==="",this[k]===v,arguments.length,Object.keys(c).join(","));return BigInt(c.source)});print(ans)"#,
        "true true 3 source\n9007199254740993",
    ),
    (
        r#"let x=JSON.parse('{"a":0,"b":1,"c":{"q":2},"d":3,"e":4}',function(k,v,c){
if(k==="a"){this.b=9;this.c={q:2};delete this.d;this.z=5;Object.defineProperty(this,'e',{get(){gc();return 4},configurable:true})}
print(k,v===this[k],c.source);return k==="b"?undefined:v
});print(Object.keys(x).join(","),x.e)"#,
        "a true 0\nb true undefined\nq true undefined\nc true undefined\nd true undefined\ne true 4\n true undefined\na,c,e,z 4",
    ),
    (
        r#"let obj=JSON.parse('[1,2,3]',function(k,v,c){if(k==='0'){this.length=1;this[1]=5}print(k,c.source);return k==='2'?9:v});print(obj.length,obj[2])"#,
        "0 1\n1 undefined\n2 undefined\n undefined\n3 9",
    ),
    (
        r#"let p=JSON.parse;try{p('[1,2]',function(k,v){if(k==='0')Object.defineProperty(this,1,{get(){throw 42}});return v})}catch(e){print(e)};try{p('0',()=>{throw 7})}catch(e){print(e)};print(p({toString(){gc();return '3'}},(k,v)=>v+p('4',(k,w)=>w)))"#,
        "42\n7\n7",
    ),
    (
        r#"let r=createGlobalObject(),p=r.JSON.parse;let x=p('{"x":2}',function(k,v,c){gc();print(this instanceof r.Object,c instanceof r.Object);return v});print(x instanceof r.Object);try{p('?',()=>1)}catch(e){print(e instanceof r.SyntaxError)}"#,
        "true true\ntrue true\ntrue\ntrue",
    ),
    (
        r#"let x=JSON.parse('{"a":1,"b":2}',function(k,v){if(k==='a'){Object.freeze(this);return 4}if(k==='b')return;return v});print(x.a,x.b);print(JSON.parse("1",()=>undefined))"#,
        "1 2\nundefined",
    ),
    (
        r#"let o=JSON.parse('{"a":0,"b":1}',function(k,v,c){if(k==="a")this.b=new Proxy({x:1,y:2},{get(t,k){print("read",k);return t[k]},deleteProperty(t,k){print("del",k);return true},defineProperty(t,k,d){print("def",k,d.value);return true}});return k==="x"?undefined:v});print(typeof o.b)"#,
        "read x\ndel x\nread y\ndef y 2\nobject",
    ),
];
#[test]
fn revive() {
    for &(s, expected) in PARSE {
        assert_eq!(run(s), expected, "{s}")
    }
}
#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn live_revive() {
    for &(s, _) in PARSE {
        compare(s)
    }
}
fn exhaust(s: &str) {
    let program = compile(&s.encode_utf16().collect::<Vec<_>>()).unwrap();
    assert!(
        matches!(program.execute_value(2000), Err(Error::BudgetExceeded(_))),
        "{s}"
    )
}
#[test]
fn revive_budget() {
    exhaust("JSON.parse('['+'1,'.repeat(100)+'0]', (k,v)=>v)");
    exhaust("JSON.parse('1',()=>{let i=1000;while(i-->0){} })");
}

const STRINGIFY: &[(&str, &str)] = &[
    (
        r#"let log=[],a={get b(){log.push('get');delete this.d;this.c=9;this.e=7;return {get toJSON(){log.push('hook');return function(k){log.push('call'+k);gc();return 1}}}},c:2,d:3};
let s=JSON.stringify(a,function(k,v){log.push((this===a?'a':'r')+k+arguments.length);return k==='d'?5:v});print(s,log.join(','))"#,
        r#"{"b":1,"c":9,"d":5} r2,get,hook,callb,ab2,ac2,ad2"#,
    ),
    (
        r#"let a=[1,,3];Object.setPrototypeOf(a,{1:4});let s=JSON.stringify(a,function(k,v){if(k==='0'){this.length=2;return undefined}return v});print(s);print(JSON.stringify([Symbol(),undefined,function(){}],(k,v)=>v));print(JSON.stringify({},()=>undefined))"#,
        "[null,4,null]\n[null,null,null]\nundefined",
    ),
    (
        r#"let a={get first(){print('first');return 1},get x(){print('second');return 2}};print(JSON.stringify(a));let f=function(){};f.toJSON=k=>k;print(JSON.stringify({x:f,y:1}));print(JSON.stringify({toJSON(){return {toJSON(){throw 3},n:4}}}))"#,
        r#"first
second
{"first":1,"x":2}
{"x":"x","y":1}
{"n":4}"#,
    ),
    (
        r#"let d=new Date(0),x=new Date(NaN);d.toISOString=()=>5; print(JSON.stringify([x,d,new Date(0)],(k,v)=>v));try{JSON.stringify([1n],(k,v)=>v)}catch(e){print(e.name,e.message)}
print(JSON.stringify(new BigInt64Array([2n,3n]),(k,v)=>typeof v==='bigint'?String(v):v));BigInt.prototype.toJSON=function(k){'use strict';return k+typeof this};print(JSON.stringify([1n,Object(2n)]))"#,
        r#"[null,5,"1970-01-01T00:00:00.000Z"]
TypeError JSON.stringify cannot serialize BigInt.
{"0":"2","1":"3"}
["0bigint","1object"]"#,
    ),
    (
        r#"let a=new Uint8Array([1,2]);a.x=8;print(JSON.stringify(a,function(k,v){if(k==='0'){gc();this[1]=4}return v}));let d={};d.d=d;print(JSON.stringify(d,(k,v)=>k?undefined:v));try{JSON.stringify({a:1},function(k,v){return k?this:v})}catch(e){print(e.name,e.message)}"#,
        r#"{"0":1,"1":4,"x":8}
{}
TypeError JSON.stringify cannot serialize cyclic structures."#,
    ),
    (
        r#"let s=JSON.stringify;try{s({get a(){throw 5}})}catch(e){print(e)}try{s({get toJSON(){throw 6}})}catch(e){print(e)}try{s([1],(k,v)=>{if(k)throw 7;return v})}catch(e){print(e)}
let shared={x:1};print(s([shared,shared],function(k,v){gc();return k==='x'?JSON.parse(s(v,(k,v)=>v))+1:v}))"#,
        r#"5
6
7
[{"x":2},{"x":2}]"#,
    ),
    (
        r#"let log=[];let p=new Proxy({a:1,b:2},{ownKeys(t){log.push('keys');return ['b','a']},getOwnPropertyDescriptor(t,k){log.push('d'+k);return {enumerable:true,configurable:true}},get(t,k){log.push('g'+k);return t[k]}});print(JSON.stringify(p),log.join('/'));log=[];let a=new Proxy([1,2],{get(t,k){log.push(k);return t[k]}});print(JSON.stringify(a),log.join('/'))"#,
        r#"{"b":2,"a":1} gtoJSON/keys/db/da/gb/ga
[1,2] toJSON/length/0/1"#,
    ),
    (
        r#"let p=new Proxy(function(){},{apply(t,r,args){print(args[0],r[args[0]]===args[1]);return args[1]}});print(JSON.stringify({a:1},p));let {proxy,revoke}=Proxy.revocable([],{});revoke();let gap=new Number(2);gap.valueOf=()=>{throw 42};try{JSON.stringify({},proxy,gap)}catch(e){print(e.name,e.message)}"#,
        " true\na true\n{\"a\":1}\nTypeError Array.isArray cannot be called on a Proxy that has been revoked",
    ),
    (
        r#"let log=[],x=new String('a'),gap=new Number(8);x.toString=function(){log.push('x');return 'b'};let keys=new Proxy([x,'a','b',1n],{get(t,k){log.push(k);return t[k]}});gap.valueOf=()=>{log.push('gap');keys[1]='z';return 0};print(JSON.stringify({a:1,b:2},keys,gap),log.join('/'));let y=new Number(1);y.valueOf=()=>9;print(JSON.stringify([x,y],(k,v)=>v))"#,
        r#"{"b":2,"a":1} length/0/x/1/2/3/gap
["b",9]"#,
    ),
    (
        r#"let r=createGlobalObject(),s=r.JSON.stringify;print(s([1],function(k,v){print(k,this instanceof r.Object);return v}));try{s(2n)}catch(e){print(e instanceof r.TypeError)}let old=JSON.stringify;JSON.stringify=()=>4;print(JSON.stringify(3),old.call(null,3,(k,v)=>v))"#,
        " true\n0 false\n[1]\ntrue\n4 3",
    ),
    (
        r#"let a={};a.a=a;let b={toJSON(k){return k}};print(JSON.stringify({b,a},(k,v)=>k==='a'?b:v));let called=0;let x=Object.create({get toJSON(){called++;return function(k){return this.a+k}}});x.a=2;print(JSON.stringify({z:x}),called)"#,
        r#"{"b":"b","a":{}}
{"z":"2z"} 1"#,
    ),
];
#[test]
fn stringify() {
    for &(s, expected) in STRINGIFY {
        assert_eq!(run(s), expected, "{s}")
    }
}
#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn live_stringify() {
    for &(s, _) in STRINGIFY {
        compare(s)
    }
}
#[test]
fn stringify_budget() {
    exhaust("JSON.stringify(new Array(120),(k,v)=>v)");
    exhaust("JSON.stringify({get x(){let i=1000;while(i-->0){}return 1}})");
    exhaust("JSON.stringify({toJSON(){let i=1000;while(i-->0){}return 1}})");
}

const RAW: &[(&str, &str)] = &[
    (
        r#"let r=createGlobalObject(),raw=r.JSON.rawJSON,is=JSON.isRawJSON;let x=raw("1.00e4");gc();print(is(x),r.JSON.isRawJSON(x),is(new Proxy(x,{})),is({rawJSON:x.rawJSON}));print(Object.getPrototypeOf(x),Object.isFrozen(x),Object.keys(x).join(","));print(JSON.stringify(Object.getOwnPropertyDescriptor(x,'rawJSON')));print(JSON.stringify([x,{x}]),r.JSON.stringify(x,(k,v)=>v));print(raw!==JSON.rawJSON,raw.name,raw.length,is.name,is.length)"#,
        r#"true true false false
null true rawJSON
{"value":"1.00e4","writable":false,"enumerable":true,"configurable":false}
[1.00e4,{"x":1.00e4}] 1.00e4
true rawJSON 1 isRawJSON 1"#,
    ),
    (
        r#"let raw=JSON.rawJSON, x=raw({[Symbol.toPrimitive](hint){print(hint);gc();return '"\\u0041"'}}); print(JSON.stringify({x,a:raw('-0'),z:raw('null')}));print(JSON.stringify({toJSON(){return x}},(k,v)=>JSON.isRawJSON(v)?raw("true"):v));let v=JSON.parse("9007199254740993",(k,v,c)=>BigInt(c.source));print(JSON.stringify([v],(k,v)=>typeof v==="bigint"?raw(String(v)):v))"#,
        r#"string
{"x":"\u0041","a":-0,"z":null}
true
[9007199254740993]"#,
    ),
    (
        r#"let r=createGlobalObject(),raw=r.JSON.rawJSON;for(let s of [""," 1","1 ","01","[]","{}","1 2","false,7"])try{raw(s)}catch(e){print(e instanceof r.SyntaxError,e.message)}try{raw({toString(){throw 9}})}catch(e){print(e)}try{raw(Symbol())}catch(e){print(e instanceof r.TypeError)}"#,
        r#"true JSON.rawJSON cannot accept empty string
true JSON.rawJSON cannot accept string starting with ' '
true JSON.rawJSON cannot accept string ending with ' '
true JSON Parse error: Unexpected content at end of JSON literal
true JSON Parse error: Could not parse value expression
true JSON Parse error: Could not parse value expression
true JSON Parse error: Unexpected content at end of JSON literal
true JSON Parse error: Unexpected content at end of JSON literal
9
true"#,
    ),
    (
        r#"let p=Proxy.revocable(JSON.rawJSON('1'),{});p.revoke();print(JSON.isRawJSON(p.proxy),JSON.isRawJSON(null),JSON.isRawJSON());let x=JSON.rawJSON("true");try{(function(){'use strict';x.rawJSON='0'})()}catch(e){print(e.name)}print(JSON.stringify(x),JSON.stringify(new Proxy(x,{})))"#,
        "false false false\nTypeError\ntrue {\"rawJSON\":\"true\"}",
    ),
];

#[test]
fn raw_json() {
    for &(s, expected) in RAW {
        assert_eq!(run(s), expected, "{s}")
    }
}
#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn live_raw_json() {
    for &(s, _) in RAW {
        compare(s)
    }
}
#[test]
#[ignore = "requires WEBKIT_SOURCE and bounded NATIVE_JSC"]
fn pinned_json_callbacks() {
    let stress =
        std::path::PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("WEBKIT_SOURCE"))
            .join("JSTests/stress");
    for name in [
        "json-raw-json.js",
        "json-raw-json-stringify.js",
        "json-const-raw-json-should-be-const.js",
        "json-parse-source-text-access.js",
        "json-parse-reviver-array-proxy.js",
        "json-parse-reviver-array-proxy-complex.js",
        "json-parse-reviver-revoked-proxy.js",
        "json-parse-reviver-revoked-proxy-complex.js",
    ] {
        let source = std::fs::read_to_string(stress.join(name)).unwrap();
        let options: &[&str] = if name.ends_with("-complex.js") {
            &["--useRecursiveJSONParse=0"]
        } else {
            &[]
        };
        compare_with(&source.replace("testLoopCount", "4"), options);
    }
}

const DISPATCH: &[(&str, &str)] = &[
    (
        r#"for(let f of [JSON.parse,JSON.rawJSON]){let o={get [Symbol.toStringTag](){throw 11}};try{f(o)}catch(e){print(e)}let a=[];a.join=()=>{gc();return "42"};print(JSON.stringify(f(a)))}"#,
        "11\n42\n11\n42",
    ),
    (
        r#"let x=new Proxy([],{get(t,k){if(k==='length')return 4294967296;if(k==='toJSON')return;throw 'unexpected'}});try{JSON.stringify(x)}catch(e){print(e.name,e.message)}try{JSON.parse('[1,2]',function(k,v){if(k==='0')this[1]=x;return v})}catch(e){print(e.name,e.message)}"#,
        "RangeError Out of memory\nRangeError Out of memory",
    ),
    (
        r#"let p=new Proxy(JSON.stringify,{}),q=new Proxy(JSON.parse,{});print(typeof p,p({a:1},(k,v)=>v));print(q("41",(k,v)=>v+1));let a={};Object.defineProperty(a,"x",{get:JSON.stringify});print(a.x);Object.defineProperty(a,"y",{get:JSON.isRawJSON});print(a.y)"#,
        "function {\"a\":1}\n42\nundefined\nfalse",
    ),
    (
        r#"let r=createGlobalObject();function f(fn){try{fn()}catch(e){let frames=e.stack.split("\n").filter(x=>x.includes("@[native code]"));print(e.name,frames.join(","))}}f(()=>r.JSON.stringify({get a(){throw new Error()}}));f(()=>JSON.parse("0",()=>{throw new Error()}));f(()=>JSON.parse("!"));f(()=>JSON.stringify(1n));f(()=>JSON.rawJSON('[]'))"#,
        "Error stringify@[native code]\nError parse@[native code]\nSyntaxError parse@[native code]\nTypeError stringify@[native code]\nSyntaxError rawJSON@[native code]",
    ),
    (
        r#"let r=createGlobalObject();let p=Promise.resolve('{"a":2}').then(r.JSON.parse);p.then(x=>print(x instanceof r.Object));p.then(JSON.stringify).then(s=>print(s));gc();drainMicrotasks()"#,
        "true\n{\"a\":2}",
    ),
    (
        r#"let s=JSON.stringify,rev=JSON.parse;let rec=0;function nest(k,v){if(!k && rec++<4){gc();return rev(s([v],(k,v)=>v),nest)}return v}print(s(rev("3",nest)));let a={get x(){return s({z:4},(k,v)=>v)}};print(s(a));"#,
        r#"[[[[3]]]]
{"x":"{\"z\":4}"}"#,
    ),
    (
        r#"let p=JSON.parse;let o=p('{"a":1,"b":-0,"c":"A","d":1}',function(k,v,c){if(k==='a'){this.b=0;this.c='A';this.d=2}print(k,c.source);return v});print(o.d)"#,
        "a 1\nb undefined\nc \"A\"\nd undefined\n undefined\n2",
    ),
];
#[test]
fn dispatch() {
    for &(s, expected) in DISPATCH {
        assert_eq!(run(s), expected, "{s}")
    }
}
#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn live_dispatch() {
    for &(s, _) in DISPATCH {
        compare(s)
    }
}

#[test]
fn sparse_size_check_does_not_mask_an_abrupt_first_read() {
    let script = "let a=[];Object.defineProperty(a,0,{get(){throw 42}});a.length=4294967295;try{JSON.stringify(a)}catch(e){print(e)}";
    assert_eq!(run(script), "42");
}
