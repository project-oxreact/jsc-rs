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
        "print(({}).hasOwnProperty(...['x']),({x:1}).hasOwnProperty(...['x']))",
        "false true",
    ),
    (
        "function f(){return arguments.length} print(f.call(null,...[]))",
        "0",
    ),
    (
        "print(Math.max(...[1,3,2]), Math.sumPrecise(...[[1,2]]))",
        "3 3",
    ),
    (
        "let m = new Map; print(m.getOrInsertComputed?.(...[1, () => 2]), m.get(1))",
        "2 2",
    ),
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
    (
        "var s={a:1,b:2};print(JSON.stringify({a:0,...s}),JSON.stringify({...s,a:3}),JSON.stringify({...s,...{a:4,c:5}}))",
        r#"{"a":1,"b":2} {"a":3,"b":2} {"a":4,"b":2,"c":5}"#,
    ),
    (
        "var o={...null,...undefined,...5,...true,...1n,...Symbol('x'),...'ab'};print(JSON.stringify(o),Object.keys(o).join(','))",
        r#"{"0":"a","1":"b"} 0,1"#,
    ),
    (
        r"var o={...'😀'};print(Object.keys(o).join(','),o[0].length,o[1].length,o[0].charCodeAt(0),o[1].charCodeAt(0))",
        "0,1 1 1 55357 56832",
    ),
    (
        "var k=Symbol('k'),src={b:1,2:2,a:3,1:4};src[k]=5;Object.defineProperty(src,'hidden',{value:6,enumerable:false});var o={...src};print(Object.keys(o).join(','),Object.getOwnPropertySymbols(o).length,o[k],Object.hasOwn(o,'hidden'))",
        "1,2,b,a 1 5 false",
    ),
    (
        "var src={};Object.defineProperty(src,'__proto__',{value:7,enumerable:true,configurable:true,writable:true});var o={...src};var d=Object.getOwnPropertyDescriptor(o,'__proto__');print(Object.getPrototypeOf(o)===Object.prototype,Object.hasOwn(o,'__proto__'),o.__proto__,d.enumerable)",
        "true true 7 true",
    ),
    (
        "var src={a:1},o={__proto__:null,...src};print(Object.getPrototypeOf(o)===null,JSON.stringify(o))",
        r#"true {"a":1}"#,
    ),
    (
        "var log='';function bad(){log+='s';throw new Error('boom')}try{let o={a:1,...bad(),b:2}}catch(e){print(e.message,log)}",
        "boom s",
    ),
    (
        "var a=[7,,9];a.x=1;var o={...a};print(Object.keys(o).join(','),o[0],o[1],o[2],o.x)",
        "0,2,x 7 undefined 9 1",
    ),
    (
        "var v=new Uint8Array([7,8]);v.x=1;var o={...v};print(Object.keys(o).join(','),o[0],o[1],o.x)",
        "0,1,x 7 8 1",
    ),
    ("print(JSON.stringify({...new Map([[1,2]])}))", "{}"),
    (
        "var log='';function f(n){log+=n;var o={};o['k'+n]=n;return o}var o={...f(1),a:0,...f(2)};print(Object.keys(o).join(','),log)",
        "k1,a,k2 12",
    ),
    (
        "var log=[];var src={get b(){log.push('b');return 2;},get a(){log.push('a');return 1;}};var o={...src};print(log.join(','),o.a+o.b)",
        "b,a 3",
    ),
    (
        "var log=[];var src={get a(){log.push('a');delete src.b;src.c=3;return 1;},get b(){log.push('b');return 2;}};var o={...src};print(log.join(','),Object.keys(o).join(','),o.a,o.c)",
        "a a 1 undefined",
    ),
    (
        "var src={get a(){src.b=9;return 1;},b:2};var o={...src};print(o.a,o.b)",
        "1 9",
    ),
    (
        "var src={get a(){Object.defineProperty(src,'b',{value:2,enumerable:false});return 1;},b:2};var o={...src};print(Object.keys(o).join(','),o.b)",
        "a undefined",
    ),
    (
        "var k=Symbol('k'),log=[];var src={get a(){log.push('a');return 1;},get [k](){log.push('k');return 2;}};var o={...src};print(log.join(','),Object.keys(o).join(','),Object.getOwnPropertySymbols(o).length,o[k])",
        "a,k a 1 2",
    ),
    (
        "var log=[];var src={a:1,get b(){log.push('b');throw new Error('boom')},c:3};try{var o={...src}}catch(e){print(e.name+'|'+e.message+'|'+log.join(',')+'|'+log.length)}",
        "Error|boom|b|1",
    ),
    (
        "var src={get a(){return {...src}}};try{var o={...src}}catch(e){print(e.name+'|'+e.message)}",
        "RangeError|Maximum call stack size exceeded.",
    ),
    (
        "let log='',xs=[1,2],o={v:4,push(...ys){log+='m';return this.v+':'+ys.join()}};
         function base(){log+='b';return o}
         function key(){log+='k';return 'push'}
         function arg(){log+='a';return xs}
         function change(){log+='c';o.push=null;o=null;xs[0]=8;return 3}
         print(base()[key()](0,...arg(),change(),...arg()),log)",
        "4:0,1,2,3,8,2 bkacam",
    ),
    (
        "let obj={v:3,map(a,...r){return this.v+a+r.length},call(){return this.v}};
         let child=Object.create(obj);child.v=7;
         print(obj.map(...[2,3]),child?.map?.(...[2,3]),(child?.['map'])(...[1]),obj.call(...[]));
         let a=[1];a.push=function(x){return this[0]+x};print(a.push(...[8]))",
        "6 10 8 3\n9",
    ),
    (
        "let k=Symbol('m');let o={[k](...xs){return this===o && xs[0]===k}};
         print(o?.[k]?.(...new Set([k])));
         function C(x){this.x=x}o[k]=C;print(new o[k](...[k]).x===k);
         C.call=function(x){return this===C && x};print(C.call(...[3]))",
        "true\ntrue\n3",
    ),
    (
        "let o={m(...xs){return xs.join()}},it=[1,2].values();
         print(o.m(...it,it.next().done,...it));
         let xs=[3,4];function C(...args){this.args=args}
         let c=new C(...xs,xs.pop(),...xs);print(c.args.join())",
        "1,2,true\n3,4,4,3",
    ),
    (
        "let n=0,it=[1,2].values(),o={push:null};
         print(null?.[n++](...it).x,o.push?.(...it,n++),(null?.push)?.(...null),n);
         print(it.next().value);
         try{(null?.push)(...it,n++)}catch(e){print(e.name,n,it.next().done)}
         try{null.push?.(...[n++])}catch(e){print(e.name,n)}
         try{({push:0}).push?.(...[n++])}catch(e){print(e.name,n)}",
        "undefined undefined undefined 0\n1\nTypeError 1 true\nTypeError 1\nTypeError 2",
    ),
    (
        "let n=0,o={m:42};try{o.m(...[n++])}catch(e){print(e.message,n)}
         try{o.m(...null,n++)}catch(e){print(e.name,e.message,n)}
         try{new o.m(...{},n++)}catch(e){print(e.name,e.message,n)}",
        "o.m is not a function. (In 'o.m(...[n++])', 'o.m' is 42) 1\nTypeError Spread syntax requires ...iterable not be null or undefined 1\nTypeError Spread syntax requires ...iterable[Symbol.iterator] to be a function 1",
    ),
    (
        "let log='';function C(a,...rest){log+='C';this.args=[a,...rest];this.t=new.target}
         function B(){log+='B'}let obj={C};
         function base(){log+='b';return obj}function key(){log+='k';return 'C'}
         function arg(){log+='s';obj.C=B;C.prototype={v:8};return [1,2]}
         let c=new (base()[key()])(...arg(),3,...'xy');
         print(log,c.args.join(),c.t===C,c.v,c instanceof C,c instanceof B)",
        "bksC 1,2,3,x,y true 8 true false",
    ),
    (
        "function C(x=7,...r){this.x=x;this.n=arguments.length;this.r=r;return 1}
         let a=new C(...[]),b=new C(...[,3],...new Set([4,5,4]));
         print(a.x,a.n,b.x,b.n,b.r.join());
         function F(x){return {n:x}}print(new F(...[9]).n);
         let factory=()=>C;print(new (factory())(...[6]).x)",
        "7 0 7 4 3,4,5\n9\n6",
    ),
    (
        "class Box { constructor(x,...r){this.x=x;this.r=r;this.t=new.target}
           static of(...a){return new this(...a)}
           map(...a){return this.x+this.r.length+a.length} }
         let b=Box.of(...new Uint8Array([4,5,6]));
         print(b instanceof Box,b.t===Box,b.map(...'hi'),b?.map?.(...[]))",
        "true true 8 6",
    ),
    (
        "function Array(x){this.x=x}let c=new Array(...[9]);print(c.x,c instanceof Array);
         function C(x){this.x=x}let obj={C};print(new (obj?.C)(...[2]).x);
         let n=0;try{new (null?.C)(...[++n])}catch(e){print(e.name,n)}
         try{new X(...[++n])}catch(e){print(e.name,n)}let X=C",
        "9 true\n2\nTypeError 1\nReferenceError 1",
    ),
    (
        "let n=0,f=()=>++n;try{new f(...[n++])}catch(e){print(e.name,n)}
         let o={m(){n++}};try{new o.m(...[n++])}catch(e){print(e.name,n)}
         function Bad(x){this.x=x;throw this}
         try{new Bad(...[3])}catch(e){print(e.x,e instanceof Bad)}",
        "TypeError 1\nTypeError 2\n3 true",
    ),
    (
        "let log='';function C(){log+='C'}let o={m(){log+='m'}};
         function fail(){log+='x';throw 42}
         try{new C(log+='a',...fail(),log+='b')}catch(e){log+=e}finally{log+='!'}
         try{o?.m?.(...[1],...fail(),log+='y')}catch(e){log+=e}print(log)",
        "ax42!x42",
    ),
    (
        "let b=new ArrayBuffer(4,{maxByteLength:8}),v=new Uint8Array(b,0,4),it=v.values();
         let n=0;function C(){n++}let o={m:C};b.resize(0);
         try{o.m(...it,n++)}catch(e){print(e.name,n)}
         try{new C(...it,n++)}catch(e){print(e.name,n)}
         b.resize(4);v[0]=7;print(it.next().value)",
        "TypeError 0\nTypeError 0\n7",
    ),
    (
        "let log='';function C(){log+='c'}let obj={m:C};
         function f(){arguments.length=1n;
           try{new C(...arguments,log+='x')}catch(e){log+=e.name}
           try{obj.m(...arguments,log+='y')}catch(e){log+=e.name}}
         f(1);print(log)",
        "TypeErrorTypeError",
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
    let code = script(
        "function F(...xs){this.xs=xs} F.prototype.m=function(){return this.xs.length};
        function f(x){return x} f(...[new F(0,...[1],...['a']).m(...[])])",
    );
    assert_eq!(code.execute(1000).unwrap().get_u32(), Some(3));
    let ops = jsc_rs::bytecode::instructions(&code.bytecode().bytes)
        .map(|i| i.unwrap().opcode().name)
        .collect::<Vec<_>>();
    for op in [
        "op_iterator_open",
        "op_iterator_next",
        "op_call_varargs",
        "op_construct_varargs",
    ] {
        assert!(ops.contains(&op), "{ops:?}");
    }
    for source in [
        "let a=[];a.length=4294967295;[...a]",
        "function f(){} let a=[];a.length=4294967295;f(...a)",
        "function F(){} new F(...Array(100))",
        "({m(){}}).m(...Array(100))",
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
    assert!(matches!(
        compile(&"print(...[1])".encode_utf16().collect::<Vec<_>>()),
        Err(jsc_rs::compiler::Error::Unsupported { .. })
    ));
    // These keys may resolve to script shadows. Reject virtual builtins
    // at lookup, before a missing value can silently short-circuit.
    for source in ["let k='push'; [][k](...[1])", "[].push?.(...[1])"] {
        assert!(
            matches!(
                script(source).execute_value(1000),
                Err(Error::Unsupported {
                    opcode: "op_call",
                    ..
                })
            ),
            "{source}"
        );
    }
    for (source, expected) in [
        (
            "function C(){} new C(...{[Symbol.iterator](){throw 1}})",
            1.,
        ),
        ("({m(){}}).m(...{[Symbol.iterator](){throw 1}})", 1.),
        (
            "let it=[1].values();it.next=()=>{throw 1};({m(){}}).m(...it)",
            1.,
        ),
        (
            "let it=new Set([1]).values();it.next=()=>{throw 2};function C(){}new C(...it)",
            2.,
        ),
    ] {
        assert!(
            matches!(script(source).execute_value(1000), Err(Error::Thrown{value,..}) if value.to_number()==expected),
            "{source}"
        );
    }
    assert_eq!(
        script("let it=new Set().values();it.next=()=>({done:true});[...it].length")
            .execute_value(1000)
            .unwrap()
            .to_number(),
        0.
    );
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
#[ignore = "requires WEBKIT_SOURCE, NATIVE_JSC and timeout"]
fn upstream_constructor_spread() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    let stress = PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"))
        .join("JSTests/stress");
    for name in [
        "construct-spread-overwritten-variable.js",
        "construct-spread-overwritten-variable-2.js",
        "construct-forward-varargs-for-inlined-escaped-arguments.js",
        "construct-varargs-inline-smaller-Foo.js",
        "construct-varargs-inline.js",
        "construct-varargs-no-inline.js",
    ] {
        let source = std::fs::read_to_string(stress.join(name)).unwrap();
        // Exercise all six arities without the JIT warm-up count.
        let source = format!(
            "var testLoopCount = 8; if (testLoopCount !== 8) throw 'loop count';\n{source}"
        );
        let args = ["-e".as_ref(), source.as_ref()];
        assert!(run(&native, &args).is_empty(), "{name}");
        assert!(
            run(env!("CARGO_BIN_EXE_jsc").as_ref(), &args).is_empty(),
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

#[test]
#[ignore = "materializes a million elements"]
fn array_spread_cap_is_an_engine_limit() {
    let source = "try { [...Array(1048577)] } catch(e) { 'caught' }";
    assert!(matches!(
        script(source).execute_value(20_000_000),
        Err(Error::Unsupported {
            opcode: "array spread materialization limit",
            ..
        })
    ));
}
