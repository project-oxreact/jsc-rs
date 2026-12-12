// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::compiler::{Script, compile};
use jsc_rs::interpreter::Error;
use std::{ffi::OsStr, path::PathBuf, process::Command};

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap_or_else(|err| panic!("{source}\n{err:?}"))
}

const CASES: &[(&str, &str)] = &[
    (
        "let log='';function mark(x){log+=x;return x}
         function f(x){try{if(x)return mark(x);mark('n')}finally{mark('f')}return mark('r')}
         function g(){try{return}finally{mark('g')}}
         print(f('t'),f(''),g(),log)",
        "t r undefined tfnfrg",
    ),
    (
        "function f(x){try{return x++}finally{x+=10;print(x)}}
         function g(o){try{return o}finally{o.x=7;o=null}}
         let obj={};print(f(2),g(obj)===obj,obj.x)",
        "13\n2 true 7",
    ),
    (
        "function f(x){try{throw x}catch(e){if(e)return e;throw 'catch'}
              finally{if(x===2)return 3;if(x===4)throw 'last';print('done')}}
         print(f(1),f(2));try{f(0)}catch(e){print(e)}
         try{f(4)}catch(e){print(e)}",
        "done\n1 3\ndone\ncatch\nlast",
    ),
    (
        "let log='';function f(x){
            try{try{return x}finally{log+='i';if(x)throw 6}}
            catch(e){log+=e;return 7}
            finally{log+='o';if(!x)return 8}}
         print(f(0),f(1),log)",
        "8 7 ioi6o",
    ),
    (
        "function fail(){throw 11}
         function f(){try{try{return fail()}catch(e){throw e+1}finally{print('inner')}}
            finally{print('outer')}}
         try{f()}catch(e){print(e)}
         function g(){try{throw 9}finally{try{fail()}catch(e){print(e)}}}
         try{g()}catch(e){print(e)}",
        "inner\nouter\n12\n11\n9",
    ),
    (
        "let o={};function f(x){try{throw x}finally{
            try{throw 2}catch(e){o.n=e}finally{o.n++}}}
         try{f(o)}catch(e){print(e===o,e.n)}
         try{f(undefined)}catch(e){print(e===undefined)}
         try{f(null)}catch(e){print(e===null)}",
        "true 3\ntrue\ntrue",
    ),
    (
        "function f(n){try{if(n===0)return 0;return n+f(n-1)}
            finally{print(n);if(n===2)return 20}}
         print(f(4))",
        "0\n1\n2\n3\n4\n27",
    ),
    (
        "let log='';for(let i=0;i<5;i++){
            try{try{if(i===0)continue;if(i===2)break;log+=i}
                finally{log+='i'}}
            finally{log+='o'}log+='!'}
         print(log)",
        "io1io!io",
    ),
    (
        "let s='';try{for(let i of [1,2,3]){
           try{switch(i){case 1:s+='a';break;case 2:continue;default:s+='c'}
              s+='b';if(i===3)break}finally{s+='f'}s+='!'}s+='t'}
         finally{s+='o'}print(s)",
        "abf!fcbfto",
    ),
    (
        "let s='';for(let i=0;i<4;i++){
           try{switch(i){
             case 0:try{s+='a';break}finally{s+='b'}
             case 1:try{s+='c';continue}finally{s+='d'}
             default:try{throw i}catch(e){s+=e;break}finally{s+='f'}}
             s+='x'}finally{s+='z'}}print(s)",
        "abxzcdz2fxz3fxz",
    ),
    (
        "function run(){let s='';
          for(let i of [1,2,3,4]){
             try{if(i===1)break;if(i===2)return 8;throw 9}
             finally{s+=i;if(i<3)continue;break}}
          return s}
         function other(){while(true){try{continue}finally{return 4}}}
         print(run(),other())",
        "123 4",
    ),
    (
        "let s='';for(let i=0;i<3;i++){
           try{try{returnMissing()}finally{s+='a';continue}}
           finally{s+='b';if(i===1)break}}
         function returnMissing(){throw 4}print(s)",
        "abab",
    ),
    (
        "function f(){try{return 6}finally{
             let x=0;while(x++<3){if(x===1)continue;break}
             switch(1){case 1:break}print(x)}}
         function g(){try{throw 1}finally{try{return 2}finally{print(3)}}}
         print(f(),g())",
        "2\n3\n6 2",
    ),
    (
        "'use strict';let e='outer',read;
         function f(){try{throw 'caught'}catch(e){
           function capture(){return e}read=capture;return capture}
           finally{function capture(){return e}print(capture())}}
         let a=f();print(a(),read(),a===read)",
        "outer\ncaught caught true",
    ),
    (
        "let a=[],b=[];for(let i of [1,2,3]){
           try{throw i}catch(e){a.push(()=>e);continue}
           finally{let v=i*10;function read(){return v}b.push(read)}}
         let [x,,y]=a,[u,,v]=b;print(x(),y(),u(),v())",
        "1 3 10 30",
    ),
    (
        "function f(){try{let x=4;return ()=>x}finally{
           try{print(x)}catch(e){print(e.name)}let x=7;print(x)}}
         print(f()());function g(){try{return ()=>a}finally{var a=9}}print(g()())",
        "ReferenceError\n7\n4\n9",
    ),
    (
        "function f(){try{return decodeURIComponent('%')}finally{print('uri')}}
         try{f()}catch(e){print(e.name)}
         function g(){try{return 1}finally{let x=null;x.a}}
         try{g()}catch(e){print(e.name)}
         try{try{let x=x}finally{print('tdz')}}catch(e){print(e.name)}",
        "uri\nURIError\nTypeError\ntdz\nReferenceError",
    ),
    (
        "function f(obj){for(let key in obj){try{
           for(let k in obj){return k+'!'}}finally{return key}}}
         let s='';for(let k in {a:1,b:2}){try{continue}finally{s+=k}}
         print(f([1,2]),s)",
        "0 ab",
    ),
];

const COMPLETIONS: &[(&str, &str)] = &[
    ("7;try{4}finally{5}", "4"),
    ("7;try{}finally{5}", "undefined"),
    ("try{1;throw 2}catch(e){3}finally{4}", "3"),
    ("try{1;throw 2}catch{}finally{4}", "undefined"),
    ("try{try{2}finally{3}}finally{4}", "2"),
    ("while(1){try{4;break}finally{5}}", "4"),
    ("while(1){try{4;break}finally{5;break}}", "5"),
    ("while(1){try{4;break}finally{break}}", "undefined"),
    ("while(1){try{throw 4}finally{5;break}}", "5"),
    ("let i=0;while(i++<2){try{7;continue}finally{5}}", "7"),
    ("let i=0;while(i++<2){try{7;break}finally{5;continue}}", "5"),
    ("switch(0){case 0:try{3;break}finally{4}}", "3"),
];

// Exercise all five completions at each of three sites in the same
// activation. The loop distinguishes continue (two trips) from break.
const MATRIX: &str = "
    function run(a,b,c) {
        let n=0;
        while(n<2) {
            ++n;
            try {
                try {
                    if(a===1)return 'ra'; if(a===2)throw 'ta';
                    if(a===3)break; if(a===4)continue;
                } finally {
                    if(b===1)return 'rb'; if(b===2)throw 'tb';
                    if(b===3)break; if(b===4)continue;
                }
            } finally {
                if(c===1)return 'rc'; if(c===2)throw 'tc';
                if(c===3)break; if(c===4)continue;
            }
            return 'normal';
        }
        return n;
    }
    for(let a=0;a<5;a++)for(let b=0;b<5;b++)for(let c=0;c<5;c++){
        try{print(run(a,b,c))}catch(e){print(e)}
    }";

#[test]
fn last_abrupt_completion_wins() {
    let mut results = Vec::new();
    script(MATRIX)
        .execute_value_with_output(100_000, |args| results.push(args[0].to_string()))
        .unwrap();
    assert_eq!(results.len(), 125);
    for (i, result) in results.iter().enumerate() {
        let actions = [i / 25, i / 5 % 5, i % 5];
        let expected = match actions.iter().rposition(|&action| action != 0) {
            None => "normal",
            Some(j) => match actions[j] {
                1 => ["ra", "rb", "rc"][j],
                2 => ["ta", "tb", "tc"][j],
                3 => "1",
                4 => "2",
                _ => unreachable!(),
            },
        };
        assert_eq!(result, expected, "{actions:?}");
    }
}

#[test]
fn abrupt_exits_and_replacements() {
    for &(source, expected) in CASES {
        let mut output = Vec::new();
        script(source)
            .execute_value_with_output(100_000, |args| {
                output.push(
                    args.iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(" "),
                );
            })
            .unwrap_or_else(|err| panic!("{source}\n{err:?}"));
        assert_eq!(output.join("\n"), expected, "{source}");
    }
}

#[test]
fn script_completions() {
    for &(source, expected) in COMPLETIONS {
        assert_eq!(
            script(source).execute_value(1000).unwrap().to_string(),
            expected,
            "{source}"
        );
    }
}

#[test]
fn nested_cleanup_is_bounded() {
    let n = 58;
    let source = format!(
        "function f(){{{}return 7;{}}} f()",
        "try{".repeat(n),
        "}finally{1}".repeat(n)
    );
    assert_eq!(script(&source).execute_value(2000).unwrap().to_number(), 7.);
    let too_deep = "try{".repeat(2000);
    assert!(
        jsc_rs::parser::parse(&too_deep.encode_utf16().collect::<Vec<_>>())
            .unwrap_err()
            .message
            .contains("nesting limit")
    );
    let spin = script("function f(){try{return 1}finally{while(true){}}} f()");
    assert!(matches!(
        spin.execute_value(100),
        Err(Error::BudgetExceeded(_))
    ));
}

fn run(shell: &OsStr, args: &[&OsStr]) -> Vec<u8> {
    let out = Command::new("timeout")
        .arg("20s")
        .arg(shell)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success() && out.stderr.is_empty(),
        "{shell:?} {args:?}: {out:?}"
    );
    out.stdout
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn native_finally() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    let rust = OsStr::new(env!("CARGO_BIN_EXE_jsc"));
    let args = ["-e".as_ref(), MATRIX.as_ref()];
    assert_eq!(run(rust, &args), run(&native, &args));
    for &(source, _) in CASES {
        let args = ["-e".as_ref(), source.as_ref()];
        assert_eq!(run(rust, &args), run(&native, &args), "{source}");
    }
    for &(source, _) in COMPLETIONS {
        let print = format!("print(eval({source:?}))");
        assert_eq!(
            run(
                rust,
                &["--print-result".as_ref(), "-e".as_ref(), source.as_ref()]
            ),
            run(&native, &["-e".as_ref(), print.as_ref()]),
            "{source}"
        );
    }
}

#[test]
#[ignore = "requires WEBKIT_SOURCE, NATIVE_JSC and timeout"]
fn upstream_finally() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    let stress = PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"))
        .join("JSTests/stress");
    for name in [
        "deeply-nested-finallys.js",
        "optional-catch-binding.js",
        "exception-dfg-throw-from-catch-block.js",
    ] {
        let path = stress.join(name);
        let args = [path.as_os_str()];
        assert_eq!(
            run(env!("CARGO_BIN_EXE_jsc").as_ref(), &args),
            run(&native, &args),
            "{name}"
        );
    }
}
