// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::{
    compiler::{Script, compile},
    interpreter::Error,
};
use std::process::Command;

const CASES: &[(&str, &str)] = &[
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
    for source in ["eval(' '.repeat(300))", "let s='eval(s)';eval(s)"] {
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
        ("eval('var x=1')", "eval statements"),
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
