// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::{
    compiler::{Script, compile},
    interpreter::Error,
};
use std::process::Command;

const CASES: &[(&str, &str)] = &[
    ("function handler(x){return eval('({get(t,k,r){return t[k]+x+(r===p)}})')}
      let p=new Proxy({v:3},handler(6));print(p.v,eval('p.v'))","10 10"),
    ("let C=eval('class C { #n=1; #inc(){return ++this.#n} get value(){return this.#inc()} } C');
      let c=new C; print(c.value,eval('c.value'),new C().value)", "2 3 2"),

    ("let o={},s=Symbol(),n=0; print(eval(),eval(null),eval(o,++n)===o,eval(s)===s,eval(7n)===7n,n);
      function f(eval){return eval('2+3')} print(f(x=>x))", "undefined null true true true 1\n2+3"),
    ("let code='x+=4; x*2',x=2;print(eval(code,code='x'),eval(code),eval(''),eval(';;'))",
     "12 6 undefined undefined"),
    ("function f(a){let b=3;let g=()=>eval('a+=b; this.x+arguments[0]');return g()+a}
      print(f.call({x:5},2))","15"),
    ("let f=[];for(let i=0;i<3;i++)f.push(()=>eval('i'));print(f[2](),f[0](),f[1]())","2 0 1"),
    ("let code='3+3';function twice(x){return x*2} let o={get x(){return 5}};
      print(eval('twice(o.x)'),eval('twice')===twice,eval('eval(code)'));", "10 true 6"),
    ("const c=2;try{eval('c=3')}catch(e){print(e.name,c)}
      try{eval('x')}catch(e){print(e.name)}let x=1;
      try{eval('missing')}catch(e){print(e.name)}", "TypeError 2\nReferenceError\nReferenceError"),
    ("function run(s){try{return eval(s)}catch(e){print(e.name);return 0}finally{print('done')}}
      print(run('1+'),run('throw new TypeError()'),run('2+3'))",
      "SyntaxError\ndone\nTypeError\ndone\ndone\n0 0 5"),
    ("function f(){'use strict'; try{eval('missing=1')}catch(e){return e.name}}
      print(f())","ReferenceError"),
    ("let x=8; print(eval('let x=2; const y=x+4; y; let z;'),x,
       eval('3; if(false) 9'),eval('let i=0; while(i<3){++i}'),eval('try{2}finally{3}'))",
      "6 8 undefined 3 2"),
    ("function f(x){'use strict';let g=eval('var x=7; function h(y){return ++x+y} h');
       return [g(1),g(2),x,typeof h].join()}print(f(2))","9,11,2,undefined"),
    ("function make(x){return eval('let v=x; ()=>++v')}
      let a=make(2),b=make(8);print(a(),b(),a(),a===b)","3 9 4 false"),
    ("let x=1; let a=eval('({get n(){return ++x}, set n(v){x=v}})');
      a.n=7; print(a.n,x);
      let C=eval('class C { constructor(v){this.x=v} read(){return this.x} } C');
      print(new C(4).read())","8 8\n4"),
    ("function F(){this.t=eval('new.target')}print(new F().t===F);
      try{eval('new.target')}catch(e){print(e.name)}
      try{eval('return 4')}catch(e){print(e.name)}
      try{eval('let a;let a')}catch(e){print(e.name)}","true\nSyntaxError\nSyntaxError\nSyntaxError"),
    ("let outer=7; print(eval('\"use strict\";var outer=4;outer'),outer);
      try{eval('(()=>{throw 17})()')}catch(e){print(e)}","4 7\n17"),
    ("let a=[];for(let i=0;i<3;i++)a.push(eval('()=>i'));print(a[0](),a[1](),a[2]())","0 1 2"),
];

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"))
}

fn output(source: &str) -> String {
    let mut lines = Vec::new();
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
    lines.join("\n")
}

#[test]
fn direct_eval() {
    for &(source, expected) in CASES {
        assert_eq!(output(source), expected, "{source}");
    }
}

#[test]
fn direct_eval_limits() {
    let repeat = script("let n=3;let f=eval('()=>++n');f()");
    for _ in 0..2 {
        assert_eq!(repeat.execute_value(1000).unwrap().to_string(), "4");
    }
    for source in [
        "eval('let n=200;while(n-->0){}')",
        "eval(' '.repeat(300))",
        "let s='eval(s)';eval(s)",
    ] {
        assert!(
            matches!(
                script(source).execute_value(200),
                Err(Error::BudgetExceeded(_))
            ),
            "{source}"
        );
    }
    assert_eq!(
        script("let s='eval(s)';try{eval(s)}catch(e){e.name}")
            .execute_value(500_000)
            .unwrap()
            .to_string(),
        "RangeError"
    );
    for (source, expected) in [
        ("eval(' '.repeat(17000))", "eval source limit"),
        ("eval('var x=1')", "sloppy eval declaration"),
    ] {
        assert!(
            matches!(script(source).execute_value(100_000),Err(Error::Unsupported{opcode,..}) if opcode==expected),
            "{source}"
        );
    }
}
#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn native_direct_eval() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    for &(source, _) in CASES {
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
        assert_eq!(
            output(source),
            String::from_utf8(reference.stdout)
                .unwrap()
                .trim_end_matches('\n'),
            "{source}"
        );
    }
}
