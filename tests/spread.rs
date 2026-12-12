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
        "print([...new Uint8Array(2)].join(), [...new Int16Array([-2,3])].join())",
        "0,0 -2,3",
    ),
    (
        "let a=[,,...[],,...[1,2],,...[]];let b=[...a];
      print(a.length, Object.keys(a).join(), b.length, Object.keys(b).join(), b[2])",
        "6 3,4 6 0,1,2,3,4,5 undefined",
    ),
    (
        "Object.defineProperty(Array.prototype,'0',{value:7,writable:false});
      let a=[...[,2]];
      print(a.join(),Object.keys(a).join())",
        "7,2 0,1",
    ),
    (
        "let a=[1,2];function change(){a[0]=9;a.push(3);return 4}
      print([...a,change(),...a].join())",
        "1,2,4,9,2,3",
    ),
    (
        "let a=[1,2],log='';function mark(s,x){log+=s;return x}
      function change(){a[0]=9;a.push(3);return 4}
      function f(...xs){return mark('f',xs.join())}
      print(f(mark('a',0),...mark('b',a),mark('c',change()),...mark('d',a)),log)",
        "0,1,2,4,9,2,3 abcdf",
    ),
    (
        "let fn=x=>'a'+x; function swap(){fn=x=>'b'+x;return [3]}
      print(fn(...swap()),fn(...[4]))",
        "a3 b4",
    ),
    (
        r"let s='a\ud83d'+'\ude00b\ud800';let a=[...s];
       function count(...x){return x.length}
       print(a.length,a[1].length,a[3].charCodeAt(0),count(...s))",
        "4 2 55296 4",
    ),
    (
        "function f(a,b){a=5;delete arguments[1];return [...arguments]}
      function g(a=0){a=8;print([...arguments][0]);return f(...arguments)}
      let a=g(1,2,3);print(a.join(),Object.keys(a).join())",
        "1\n5,,3 0,1,2",
    ),
    (
        "function sum(n){return n?n+sum(...[n-1]):0}
      function make(n){return (...xs)=>xs.length+n}
      print(sum(...[5]),make(...[3])(...[],1,...'ab'),
        (function(){'use strict';return this===undefined})(...[]))",
        "15 6 true",
    ),
    (
        "function f(x=3,...r){print(x,r.join(),arguments.length,arguments[0])}
      f(...[,2],...new Set([3,4,3]))",
        "3 2,3,4 4 undefined",
    ),
    (
        "let m=new Map([[1,'a'],[2,'b']]);let a=[...m];a[0][1]='z';
      function f(...entries){return JSON.stringify(entries)}
      print(f(...m),[...m.keys()].join(),[...m.values()].join(),a[0]===([...m])[0])",
        r#"[[1,"a"],[2,"b"]] 1,2 a,b false"#,
    ),
    (
        "let s=new Set([1,2,3]);let it=s.values();it.next();s.delete(2);s.add(4);
      print([...it,...it].join(),JSON.stringify([...s.entries()]))",
        "3,4 [[1,1],[3,3],[4,4]]",
    ),
    (
        "let log='';function fail(){log+='x';throw 'oops'}function f(){log+='f'}
      try{f(...[1],...fail(),log+='y')}catch(e){log+=e}finally{log+='!'}
      print(log)",
        "xoops!",
    ),
    (
        "let log='';function f(){log+='f'}
      try{f(...null,log+='a')}catch(e){print(e.name,e.message,log.length)}
      try{[...{},log+='b']}catch(e){print(e.name,e.message,log.length)}",
        "TypeError Spread syntax requires ...iterable not be null or undefined 0\nTypeError Spread syntax requires ...iterable[Symbol.iterator] to be a function 0",
    ),
    (
        "function f(){arguments.length=1n;try{[...arguments]}catch(e){print(e.name)}}f(1)",
        "TypeError",
    ),
    (
        "let s=new Set([1]);Object.setPrototypeOf(s,null);
      try{[...s]}catch(e){print(e.name)}",
        "TypeError",
    ),
    (
        "let log='',x=0;
      try{f(...(log+='a',[1]));let f=()=>1}catch(e){print(log.length,e.name)}
      try{x(...(log+='b',[2]))}catch(e){print(log,e.name)}",
        "0 ReferenceError\nb TypeError",
    ),
    (
        r"let a='a'.repeat(100)+'\ud83d';let b='\ude00'+'b'.repeat(100);
      let c=[...(a+b)];print(c.length,c[100].length)",
        "201 2",
    ),
    (
        "let m=new Map([[1,2]]);m.delete(1);
      let s=new Set([1]);s.clear();let a=[0,,...m,...s];print(a.length,1 in a)",
        "2 false",
    ),
    (
        "function f(x){throw x}
      try{f(...new Set([7,8]))}catch(e){print(e)}",
        "7",
    ),
    (
        "function f(){return arguments.length+arguments[299]}
      print(f(...Array(300).fill(1)))",
        "301",
    ),
];

#[test]
fn spread_in_arrays_and_calls() {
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
fn expansion_uses_iterator_bytecode_and_shared_limits() {
    let code = script("function f(...xs){return xs.length} f(0,...[1],...['a'])");
    let ops = jsc_rs::bytecode::instructions(&code.bytecode().bytes)
        .map(|i| i.unwrap().opcode().name)
        .collect::<Vec<_>>();
    for op in ["op_iterator_open", "op_iterator_next", "op_call_varargs"] {
        assert!(ops.contains(&op), "{ops:?}");
    }
    for source in [
        "let a=[];a.length=4294967295;[...a]",
        "function f(){} let a=[];a.length=4294967295;f(...a)",
    ] {
        assert!(
            matches!(
                script(source).execute_value(200),
                Err(Error::BudgetExceeded(_))
            ),
            "{source}"
        );
    }
    let code = script("function f(){return f(...[1])}try{f()}catch(e){e.name}");
    assert_eq!(
        code.execute_value(100_000).unwrap().to_string(),
        "RangeError"
    );
}

#[test]
fn unsupported_spreads() {
    for source in [
        "print(...[1])",
        "Math.max(...[1])",
        "function f(){} f.call(null,...[])",
        "new Array(...[])",
        "new Set(...[[1]])",
        "({...{a:1}})",
    ] {
        assert!(
            matches!(
                compile(&source.encode_utf16().collect::<Vec<_>>()),
                Err(jsc_rs::compiler::Error::Unsupported { .. })
            ),
            "{source}"
        );
    }
    {
        let source = "let it=new Set().values();it.next=()=>({done:true});[...it]";
        assert!(
            matches!(
                script(source).execute_value(1000),
                Err(Error::Unsupported {
                    opcode: "op_iterator_open",
                    ..
                })
            ),
            "{source}"
        );
    }
}

fn run(shell: &OsStr, args: &[&OsStr]) -> Vec<u8> {
    let out = Command::new("timeout")
        .arg("60s")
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
fn native_spread() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    let rust = OsStr::new(env!("CARGO_BIN_EXE_jsc"));
    for &(source, _) in CASES {
        let args = ["-e".as_ref(), source.as_ref()];
        assert_eq!(run(rust, &args), run(&native, &args), "{source}");
    }
}

#[test]
#[ignore = "requires WEBKIT_SOURCE, NATIVE_JSC and timeout"]
fn upstream_spread() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    let stress = PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"))
        .join("JSTests/stress");
    for name in [
        "spread-string.js",
        "spread-arguments.js",
        "spread-arguments-slow.js",
        "set-spread-after-setPrototypeOf.js",
        "call-varargs-spread-new-array-buffer2.js",
        "call-varargs-spread.js",
        "call-varargs-spread-new-array-buffer.js",
        "spread-call-convert-to-static-call.js",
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

#[test]
#[ignore = "requires NATIVE_JSC, timeout and a million-element argument list"]
fn oversized_call_runs_later_arguments_before_throwing() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    let source = "function f(){print('called')}
        try{f(...Array(1048577),print('after'))}catch(e){print(e.name,e.message)}";
    let args = ["-e".as_ref(), source.as_ref()];
    let out = run(env!("CARGO_BIN_EXE_jsc").as_ref(), &args);
    assert_eq!(
        out,
        b"after\nRangeError Maximum call stack size exceeded.\n"
    );
    assert_eq!(out, run(&native, &args));
}
