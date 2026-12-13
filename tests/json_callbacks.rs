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
    let shell = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    let output = Command::new("timeout")
        .arg("15s")
        .arg(shell)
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
