// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::compiler::{self, compile};
use jsc_rs::interpreter::Error;
use std::{ffi::OsStr, path::PathBuf, process::Command};

const CASES: &[(&str, &str)] = &[
    (
        "'use strict';let n=0;{function f(){}}
         try{f=++n}catch(e){print(e.name,n)}
         try{f++}catch(e){print(e.name)}",
        "ReferenceError 1\nReferenceError",
    ),
    (
        "let a,b;for(let i of [0,1]){let x=i;
            function f(){return function(){return ++x}}
            if(!i)a=f;else b=f
         }let left=a(),right=b();print(left(),left(),right())",
        "1 2 2",
    ),
    (
        "function test(){let x=0;while(x<3){
            function read(){return n}let n=++x
         }print(read())}test()",
        "3",
    ),
    (
        "'use strict'; {print(f());function f(){return 1}}
         print(typeof f);try{f()}catch(e){print(e.name)}",
        "1\nundefined\nReferenceError",
    ),
    (
        "function wrap(n){'use strict';{
            function even(n){return !n||odd(n-1)}
            function odd(n){return !!n&&even(n-1)}
            return even(n)
         }} print(wrap(5),wrap(6))",
        "false true",
    ),
    (
        "function run(){'use strict';{
            try{get()}catch(e){print(e.name)}
            function get(){return x} let x=12; print(get())
         }try{print(get)}catch(e){print(e.name)}}run()",
        "ReferenceError\n12\nReferenceError",
    ),
    (
        "'use strict'; function f(){return 8}
         {print(f());function f(){return 3}f=4;print(f)}print(f())",
        "3\n4\n8",
    ),
    (
        "function f(){print(typeof a,a);if(false){function a(){return 0}}
         print(typeof a);try{a()}catch(e){print(e.name)}} f()",
        "undefined undefined\nundefined\nTypeError",
    ),
    (
        "function f(){let read=()=>typeof a; {
            print(read(),a());function a(){return 4}
            print(read());a=2;print(a,read())
         } print(a())}f()",
        "undefined 4\nfunction\n2 function\n4",
    ),
    ("var a=8; {a=9;function a(){} print(a)}print(a)", "9\n9"),
    (
        "function read(){return a}
         {print(a(),typeof read());function a(){return 1}
          print(read()());a=7;function a(){return 2}}print(a)",
        "2 undefined\n2\n7",
    ),
    (
        "function run(){var f=3;try{print(f());throw 1;function f(){return 2}}
         catch(e){print(e)}print(f)}run()",
        "2\n1\n3",
    ),
    (
        "function choose(x){if(x)function f(){return 7}else function f(){return 8}
         return f}print(choose(1)(),choose(0)())",
        "7 8",
    ),
    (
        "function g(){function f(){return 1} print(f());
         {function f(){return 2}}print(f())}g()",
        "1\n2",
    ),
    (
        "function f(x){{function x(){return 4}print(x())}print(x,arguments[0])}
         function g(x=8){{function x(){return 5}print(x())}return x}
         f(10);print(g())",
        "4\n10 10\n5\n8",
    ),
    (
        "function f(){var a=3;{ {function a(){return 5}print(a())}
         let a=4;print(a)}print(a)}f();
         {function b(){return 7}print(b())} const b=9;print(b)",
        "5\n4\n3\n7\n9",
    ),
    (
        "function g(){var a=1;{function a(){return 3}
         {function a(){return 4}print(a())}print(a())}print(a())}g()",
        "4\n3\n3",
    ),
    (
        "function f(){try{throw 3}catch(x){{function x(){return 9}}print(x)}
         print(x())}f()",
        "3\n9",
    ),
    (
        "function f(){print(typeof arguments);{function arguments(){return 9}}
         print(typeof arguments,arguments())} f()",
        "object\nfunction 9",
    ),
    (
        "function run(){for(let i=0;i<4;++i){
            if(i===1)continue;if(i===3)break;function f(){return i}
         }return f}print(run()())",
        "2",
    ),
    (
        "'use strict'; let first, second; for(let i=0;i<2;i++){
            let x=10*i;function f(n){return n?f(n-1):++x+i}
            if(i)second=f;else first=f
         }print(first===second,first(1),second(1),first(2))",
        "false 1 12 2",
    ),
    (
        "let a,b,c,d;for(let i of [1,9]){
            let x=i;function f(){return ++x} function g(){return x}
            if(i<2){a=f;b=g}else{c=f;d=g}
         }print(a(),b(),c(),d(),a(),d(),g())",
        "2 2 10 10 3 10 10",
    ),
    (
        "let a,b;for(let k in {a:1,b:2}){
            function f(){return k} if(k==='a')a=f;else b=f
         }print(a(),b(),f())",
        "a b b",
    ),
    (
        "let a,b;for(var i=0;i<2;i++){
            function f(){return i} if(i)a=f;else b=f
         }print(a===b,a(),b())",
        "false 2 2",
    ),
    (
        "let a,b;for(let i=0;i<2;i++){try{throw i}catch(e){
            function f(){return e}if(i)a=f;else b=f
         }}print(a(),b(),f())",
        "1 0 1",
    ),
    (
        "let a,b;for(let i=0;i<2;i++){for(let j=0;j<2;++j){
            function f(){return ++i*10 + ++j}
            if(i===0&&j===0)a=f;else b=f
         }}print(a(),b(),a(),b())",
        "11 22 22 33",
    ),
    (
        "let a,b; for(let n=0;n<2;n++){
            if(n===0)a=f;else b=f;function f(){return x}
            if(n)continue;let x=42
         }print(a());try{b()}catch(e){print(e.name)}",
        "42\nReferenceError",
    ),
    (
        "var x=1;for(let x of [2,3]){{function x(){return 5}print(x())}
         print(x)}print(x)",
        "5\n2\n5\n3\n1",
    ),
];

#[test]
fn block_bindings_on_vm() {
    for &(source, expected) in CASES {
        let script = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
        let mut lines = Vec::new();
        script
            .execute_value_with_output(100_000, |args| {
                lines.push(
                    args.iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(" "),
                );
            })
            .unwrap_or_else(|e| panic!("{source}\n{e:?}"));
        assert_eq!(lines.join("\n"), expected, "{source}");
    }
}

#[test]
fn wide_captures_and_bounded_reentry() {
    let vars = (0..300)
        .map(|i| format!("a{i}"))
        .collect::<Vec<_>>()
        .join(",");
    let source = format!(
        "var {vars};let first;for(let i=0;i<100;i++){{
        function read(){{return i}}if(!i)first=read
    }}first()+read()"
    );
    let script = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    assert!(matches!(script.execute(100), Err(Error::BudgetExceeded(_))));
    assert_eq!(script.execute_value(10_000).unwrap().to_number(), 99.);
}

#[test]
fn unsupported_host_replacement_is_explicit() {
    for source in ["{function print(){}}", "if(false)function Array(){}"] {
        assert!(matches!(
            compile(&source.encode_utf16().collect::<Vec<_>>()),
            Err(compiler::Error::Unsupported {
                feature: "block function replacing a host global",
                ..
            })
        ));
    }
}

fn compare(source: &str) {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    let run = |bin: &OsStr| {
        let out = Command::new("timeout")
            .arg("20s")
            .arg(bin)
            .args(["-e", source])
            .output()
            .unwrap();
        assert!(
            out.status.success() && out.stderr.is_empty(),
            "{bin:?} {source}\n{out:?}"
        );
        out.stdout
    };
    assert_eq!(
        run(env!("CARGO_BIN_EXE_jsc").as_ref()),
        run(&native),
        "{source}"
    );
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn native_block_functions() {
    for &(source, _) in CASES {
        compare(source);
    }
}

#[test]
#[ignore = "requires WEBKIT_SOURCE, NATIVE_JSC and timeout"]
fn upstream_block_function_prefixes() {
    let stress = PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"))
        .join("JSTests/stress");
    // The first four strict and first two sloppy tests are independent.
    // Later cases require switch, catch patterns or eval.
    for (file, end, marker, count) in [
        ("block-scoped-function-declarations.js", 87, "test(foo);", 4),
        (
            "sloppy-mode-function-hoisting-2.js",
            57,
            "test(function()",
            2,
        ),
    ] {
        let source = std::fs::read_to_string(stress.join(file)).unwrap();
        let prefix = source.lines().take(end).collect::<Vec<_>>().join("\n");
        assert_eq!(prefix.matches(marker).count(), count, "{file}");
        compare(&prefix);
    }
}
