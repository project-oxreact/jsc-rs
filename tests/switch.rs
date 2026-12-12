// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::compiler::{Script, compile};
use jsc_rs::interpreter::Error;
use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::Command;

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap_or_else(|err| panic!("{source}\n{err:?}"))
}

const CASES: &[(&str, &str)] = &[
    ("function check(n){'use strict'; switch(n){case inner():return 'match'; case 2:function inner(){return 1} return inner(); default:return 'miss'}}
        print(check(1),check(2),check(3))","match 1 miss"),
    ("let f,g;for(let i=0;i<2;i++){switch(i){case 0:case 1:let x=i;function get(){return ++x} if(i)g=get;else f=get;}}
        print(f(),g(),f(),g())","1 2 2 3"),
    (
        "function run(n){let log='';
           function tag(v){log+=v;return v}
           switch(tag(n)){
              case tag(1):log+='a';
              default:log+='d';
              case tag(2):log+='b';break;
              case tag(3):log+='c';
           }return log}
         print(run(1),run(2),run(3),run(4))",
        "11adb 212b 3123c 4123db",
    ),
    (
        "let x=1, count=0;
         switch(x){case (x=2):print('wrong');break;
           case x-1:print(x);break;case ++count:print('miss')}
         switch(++count){} switch(count){case 1:print('first');break;case 1:print('second')}
         switch(x){default:print('earlier');case ++count:print(count)}",
        "2\nfirst\n2",
    ),
    (
        "let obj={}; function pick(v){switch(v){
           case NaN:return 'nan';case null:return 'null';case undefined:return 'undef';
           case '0':return 'string';case false:return 'bool';case 0:return 'zero';
           case obj:return 'same';case pick:return 'function';case 'π😀':return 'utf16';
           default:return 'miss'}}
         print(pick(NaN),pick(null),pick(),pick('0'),pick(false),pick(-0),pick({}),
               pick(obj),pick(pick),pick('π'+'😀'))",
        "miss null undef string bool zero miss same function utf16",
    ),
    (
        "let x=1;switch(x){case 1: let x=4; print(x);break}
         try{switch(x){case typeof x:break;default:let x=2}}catch(e){print(e.name,e.message)}
         switch(x){case 1: print(x); break;case x:print('miss')}",
        "4\nReferenceError Cannot access 'x' before initialization.\n1",
    ),
    (
        "function f(n){try{switch(n){
             case 0: let [x]=[3];const {y=x+1}={};
             case 1: return x+y;
             case 2: return typeof y;
             default: return z;case 3: let z=1;
         }}catch(e){return e.name}}
         print(f(0),f(1),f(2),f(9),f(3))",
        "7 ReferenceError ReferenceError ReferenceError undefined",
    ),
    (
        "function run(n){let calls=0;
           try{switch(n){case 0:let x=4;case 1:x=++calls;print(x,calls);break;
               default:()=>x}}catch(e){print(e.name,calls)}}
         run(0);run(1);
         let side=0;try{switch(2){case 1:let y;case 2:y=++side}}catch(e){print(e.name,side)}",
        "1 1\nReferenceError 0\nReferenceError 1",
    ),
    (
        "function f(n){try{switch(n){case 0:const x=1;
             case 1:x=2;break;case 2:x++;}}catch(e){return e.name}}
         function g(n){try{switch(n){case 0:const fn=()=>8;
             case 1:return fn()}}catch(e){return e.name}}
         print(f(0),f(1),f(2),g(0),g(1))",
        "TypeError ReferenceError ReferenceError 8 ReferenceError",
    ),
    (
        "function make(n){let read;
           switch(n){case (read=()=>++x,0):let x=5;case 1:return read}}
         let a=make(0),b=make(1);print(a(),a());try{b()}catch(e){print(e.name)}
         function read(n){switch(n){case 0:let v=7;case 1:return ()=>v}}
         print(read(0)());try{read(1)()}catch(e){print(e.name)}",
        "6 7\nReferenceError\n7\nReferenceError",
    ),
    (
        "let s='';for(let i=0;i<4;i++){
            switch(i){case 0:continue;case 1:s+='a';break;
              case 2:switch(i){case 2:s+='b';break} s+='c';break;
              default:for(let j=0;j<4;j++){if(j===1)continue;if(j===2)break;s+=j}}
            s+='!'}
         print(s)",
        "a!bc!0!",
    ),
    (
        "let s='';for(let x of [1,2,3]){
            switch(x){case 1:switch(0){default:continue}case 2:break;default:s+='d'}
            s+=x}
         for(const k in {a:1,b:2}){switch(k){case 'a':continue;default:s+=k}}
         let i=0;do{switch(++i){case 1:continue;default:break}s+=i}while(i<2);
         while(i--){switch(i){case 1:continue;default:s+=i}}
         print(s)",
        "2d3b20",
    ),
    (
        "for(let i of [0,1,0]){
             try{switch(i){case 0:let v=3;case 1:print(v)}}catch(e){print(e.name)}}
         let s='';switch(0){case 0:{let x=1;s+=x}case 1:{let x=2;s+=x}}
         print(s,typeof x)",
        "3\nReferenceError\n3\n12 undefined",
    ),
    (
        "function f(n){print(x,typeof y);
            switch(n){case 1:var [x]=[3];case 2:{var y=4}}
            return x+y}
         print(f(1),f(2));
         function g(a=hidden){switch(a){case 0:var {hidden}={hidden:6}}return hidden}
         try{g()}catch(e){print(e.name)}print(g(0))",
        "undefined undefined\nundefined undefined\n7 NaN\nReferenceError\n6",
    ),
    (
        "function fail(){throw 9}
         try{switch(1){default:print('miss');case fail():print('miss')}}catch(e){print(e)}
         switch(1){case 1:try{throw 4}catch(e){print(e);break}
           case fail():print('miss')}
         try{switch(fail()){default:print('miss')}}catch(e){print(e)}",
        "9\n4\n9",
    ),
];

const COMPLETIONS: &[(&str, &str)] = &[
    ("9;switch(1){}", "undefined"),
    ("9;switch(1){case 2:3}", "undefined"),
    ("9;switch(1){case 1:break;default:3}", "undefined"),
    ("9;switch(1){case 1:2;case 2:break}", "2"),
    ("switch(1){case 1:2;default:3;case 2:let y=4}", "3"),
    ("switch(2){default:4;case 2:5;case 3:6}", "6"),
    ("switch(9){case 2:2;default:4;case 3:;}", "4"),
    ("switch(0){case 0:1;switch(9){case 1:2}}", "undefined"),
];

#[test]
fn case_selection_and_control_flow() {
    for &(source, expected) in CASES {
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
            .unwrap_or_else(|err| panic!("{source}\n{err:?}"));
        assert_eq!(lines.join("\n"), expected, "{source}");
    }
}

#[test]
fn switch_completion() {
    for &(source, expected) in COMPLETIONS {
        assert_eq!(
            script(source).execute_value(1000).unwrap().to_string(),
            expected,
            "{source}"
        );
    }
}

#[test]
fn wide_switch_is_iterative_and_budgeted() {
    let mut source = String::from("let x;switch(2047){");
    for i in 0..2048 {
        source.push_str(&format!("case {i}:x={i};break;"));
    }
    source.push_str("}x");
    let code = script(&source);
    assert!(matches!(
        code.execute_value(100),
        Err(Error::BudgetExceeded(_))
    ));
    assert_eq!(code.execute_value(10_000).unwrap().to_number(), 2047.);
}

fn run(shell: &OsStr, args: &[&OsStr]) -> Vec<u8> {
    let out = Command::new("timeout")
        .arg("30s")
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
fn native_switch() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    let rust = OsStr::new(env!("CARGO_BIN_EXE_jsc"));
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
#[ignore = "requires NATIVE_JSC, WEBKIT_SOURCE and timeout"]
fn upstream_switch() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    let stress = PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"))
        .join("JSTests/stress");
    for file in [
        "switch-imm-baseline.js",
        "switch-imm-int32-max.js",
        "ftl-switch-string-slow-duplicate-cases.js",
        "switch-on-char-llint-rope.js",
        "switch-typeof.js",
    ] {
        let path = stress.join(file);
        let args = [path.as_os_str()];
        assert_eq!(
            run(env!("CARGO_BIN_EXE_jsc").as_ref(), &args),
            run(&native, &args),
            "{file}"
        );
    }
}
