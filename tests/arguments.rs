// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::compiler::{self, Script, compile};
use jsc_rs::interpreter::Error;
use std::{ffi::OsStr, path::PathBuf, process::Command};

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"))
}

const CASES: &[(&str, &str)] = &[
    (
        "function f(x){'use strict';let a=arguments, child=Object.create(a);
           function read(){return child.callee}
           try{read()}catch(e){print(e.name,e.message)}
           try{Object.assign(a,{0:9,callee:1})}catch(e){print(e.name,e.message)}
           try{delete a.callee}catch(e){print(e.name,e.message)}
           print('callee' in child,Object.hasOwn(a,'callee'),Object.keys(a).join(),x,a[0])}f(2)",
        "TypeError 'arguments', 'callee', and 'caller' cannot be accessed in this context.\nTypeError 'arguments', 'callee', and 'caller' cannot be accessed in this context.\nTypeError Unable to delete property.\ntrue true 0 2 9",
    ),
    (
        "function f(x){let a=arguments;const read=()=>arguments[0];
           function step(y){arguments[0]+=2; x+=y; print(x,a[0],arguments[0],read())}
           step(3);arguments=[8];step(1);a[0]=11;print(x,read())} f(2)",
        "7 7 5 7\n10 10 3 8\n11 8",
    ),
    (
        "function outer(x){let a=arguments;
           function inc(){x++; return a[0]}
           function recur(n){if(n) return recur(n-1)+inc();return inc()}
           if(x) outer(x-1);
           print(recur(1),x,a[0])} outer(2)",
        "3 2 2\n5 3 3\n7 4 4",
    ),
    (
        "function f(x){let a=arguments;
           function fail(){a[0]=5;throw 1}
           try{fail()}catch(e){print(x,e)}
           const detach=()=>{delete arguments[0];arguments[0]=9};
           detach(); (function(){x+=4})(); print(x++,x,a[0])} f(2)",
        "5 1\n9 10 9",
    ),
    (
        "function f(x,x){const a=arguments;
           function set(){x=7; a[0]=4; a[1]=5}
           set();print(x,a[0],a[1],a.length)} f(2);f(2,undefined)",
        "7 4 5 1\n5 4 5 2",
    ),
    (
        "function f(x){'use strict'; const a=arguments;
           function step(){x++;a[0]+=3}
           step();print(x,(()=>arguments[0])(),Object.hasOwn(a,'callee'));
           try{(()=>arguments.callee)()}catch(e){print(e.name)}} f(1)",
        "2 4 true\nTypeError",
    ),
    (
        "function f(x){let a=arguments; function bump(){++x}
           Object.seal(a);print(delete a[0]);bump();print(x,a[0]);
           Object.freeze(a);bump();print(x,a[0]);
           function write(){'use strict';a[0]=8}
           try{write()}catch(e){print(e.name,x,a[0])}} f(1)",
        "false\n2 2\n3 2\nTypeError 3 2",
    ),
    (
        "function f(x){const read=()=>arguments[0];print(read());
           let arguments=[9];print(read());
           {try{(()=>arguments[0])()}catch(e){print(e.name)}let arguments=[4];
            print((()=>arguments[0])())}}f(2)",
        "2\n9\nReferenceError\n4",
    ),
    (
        "function f(x){const a=arguments;let s='';
           function step(){for(x of [2,3])s+=a[0]; for (x in {z:1})s+=a[0]}
           step();print(s,x);Object.setPrototypeOf(a,{0:9});
           delete a[0]; for(let v of a)print(v,x)}f(1)",
        "23z z\n9 z",
    ),
    (
        "function f(x){let a=arguments;
           function change(){Object.assign(a,{0:encodeURIComponent(x)});return /%20/.test(x)}
           print(change(),a[0],decodeURIComponent(x),Object.getPrototypeOf(a)===Object.getPrototypeOf({}))}
           f('a b')",
        "true a%20b a b true",
    ),
    (
        "function f(x){const a=arguments;
           function update(){x+=later}
           try{update()}catch(e){print(e.name,x,a[0])}
           let later=2;update();print(x,a[0])}f(1)",
        "ReferenceError 1 1\n3 3",
    ),
    (
        "function f(x){var a=arguments;var arguments=7;x+=3;print(arguments,a[0])}
         function g(x){try{throw 'inner'}catch(x){x+=1;print(x,arguments[0])}
           throw arguments}
         f(2);try{g(3)}catch(a){print(a[0],a.length)}",
        "7 5\ninner1 3\n3 1",
    ),
    (
        "function f(x){let a=arguments; let inner=(function(x){x++;return arguments})(8);
           a[0].p=9;print(x.p,inner[0],a===inner)}f({p:1})",
        "9 9 false",
    ),
    (
        "function f(x,y){let s='';for(let v of arguments){s+=v;y=8;
           if(v===1){delete arguments[2];arguments.length=3}}return s}
         print(f(1,2,3,4),(function(){'use strict';let n=0;
           for(let a of arguments)n+=a;return n})(4,5))",
        "18undefined 9",
    ),
    (
        "function f(a,b,c){ return arguments.length }
         print(f(),f(1),f(1,2),f(1,2,3),f(1,2,3,4));",
        "0 1 2 3 4",
    ),
    (
        "function sum(){var s=0; for(var i=0;i<arguments.length;i++)s+=arguments[i];return s}
         var total=0; for(var i=0;i<100;i++) total+=sum(i,i+1,i+2);
         print(total,sum(),sum(7));",
        "15150 0 7",
    ),
    (
        "function f(x){print(typeof arguments,arguments===arguments,Array.isArray(arguments),
           arguments['0'],arguments['00'],arguments[-1],arguments[1],arguments[2],arguments[3])}
         f('a',null,true)",
        "object true false a undefined undefined null true undefined",
    ),
    (
        "function f(x,y){var x=4; y=5; arguments[1]=9;
           print(x,arguments[0],y,arguments[1],arguments.length)}
         f(1); f(1,undefined); f()",
        "4 4 5 9 1\n4 4 9 9 2\n4 undefined 5 9 0",
    ),
    (
        "function f(x,x){arguments[0]=10; print(x, arguments[1]); x=7;
           print(arguments[0],arguments[1]);arguments[1]=12;print(x)}
         f(3,4); f(3)",
        "4 4\n10 7\n12\nundefined undefined\n10 undefined\n7",
    ),
    (
        "function f(x){'use strict'; let a=arguments; x++; print(a[0],x);
           a[0]=42;print(a.length,arguments[0],x,a[1])} f(4,6)",
        "4 5\n2 42 5 6",
    ),
    (
        "'use strict'; const f=function(x){arguments[0]++;print(x,arguments[0]);x=8;return arguments};
         print(f(3)[0])",
        "3 4\n4",
    ),
    (
        "function f(x){arguments[0]++;print(x++,arguments[0],++x,arguments[0]);
           x+= (arguments[0]=10); x ||= 13;print(x,arguments[0]);
           arguments[0]=0;x ||= 20;print(x,arguments[0])} f(1)",
        "2 3 4 4\n14 14\n20 20",
    ),
    (
        "function f(x){var a=arguments; arguments=[]; x=8;
           print(a[0],arguments.length);a[0]=9; print(x);
           for(x of [2,4]) print(a[0]); for(var x in {foo:1}) print(a[0])} f(3)",
        "8 0\n9\n2\n4\nfoo",
    ),
    (
        "function change(o){o.a[0]=5;throw 3}
         function detach(o){delete o.a[0];o.a[0]=11}
         function f(x){let o={a:arguments};try{change(o)}catch(e){print(x,e)}
           detach(o);print(x,arguments[0]);x++;print(x,o.a[0])} f(2)",
        "5 3\n5 11\n6 11",
    ),
    (
        "function f(x){arguments.length=0;x=8;arguments[4]=9;
           let keys='';for(let k in arguments)keys+=k;
           print(keys,arguments[0],arguments.length,1 in arguments,2 in arguments);
           delete arguments.length;print('length' in arguments,arguments[1])} f(1,2)",
        "014 8 0 true false\nfalse 2",
    ),
    (
        "function f(arguments){var arguments;return arguments}
         function g(x){var arguments;{let arguments=7;print(arguments)}
           {let x=3;x++} return arguments[0]}
         function h(){let arguments='local';return arguments}
         print(f(12),g(5),h(),(function arguments(){return typeof arguments})(),
           ((arguments)=>arguments+1)(2))",
        "7\n12 5 local object 3",
    ),
    (
        "function f(x){let a=arguments;if(x)f(x-1);x+=2; print(a[0]);return a}
         let a=f(2), b=f(0);a[0]=10;print(a===b,a[0],b[0])",
        "2\n3\n4\n2\nfalse 10 2",
    ),
    (
        "function f(x){'use strict';return arguments}
         let a=f(4);print('callee' in a,delete a.callee);
         try {a.callee} catch(e){print(e.name)}
         try {a.callee=1} catch(e){print(e.name)}",
        "true false\nTypeError\nTypeError",
    ),
    (
        "function f(x){let a=arguments;delete a[0];x=a; a[0]=x;
           for(let i=0;i<1500;i++)({});return x}
         let a=f({});print(a===a[0],a.length,a===f(2))",
        "true 1 false",
    ),
];

#[test]
fn arguments_on_the_vm() {
    for &(source, expected) in CASES {
        let mut lines = vec![];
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
        assert_eq!(lines.join("\n"), expected, "{source}");
    }
}

#[test]
fn rejects_unavailable_aliases() {
    for source in [
        "function f(x){return ()=>arguments[0]}",
        "function f(x){let a=arguments;return ()=>a[0]}",
        "function f(x){return function(){return x}}",
        "function f(x){function g(){return x} arguments[0]=g}",
        "function f(x){return f.arguments}",
    ] {
        assert!(
            matches!(
                compile(&source.encode_utf16().collect::<Vec<_>>()),
                Err(compiler::Error::Unsupported { .. })
            ),
            "{source}"
        );
    }
    for action in ["a[k]", "a[k]=3", "delete a[k]"] {
        let source = format!("function f(){{return arguments}} let a=f(), k='callee';{action}");
        assert!(
            matches!(
                script(&source).execute_value(100),
                Err(Error::Unsupported {
                    opcode: "arguments.callee",
                    ..
                })
            ),
            "{source}"
        );
    }
}

#[test]
fn iterator_respects_cursor_and_work_limits() {
    for length in ["4294967296", "{}"] {
        let source =
            format!("function f(){{arguments.length={length}; for(let x of arguments)break}} f()");
        assert!(matches!(
            script(&source).execute_value(100),
            Err(Error::Unsupported {
                opcode: "arguments iterator length",
                ..
            })
        ));
    }
    let code = script("function f(){arguments.length=4294967295; for(let x of arguments){}} f()");
    assert!(matches!(
        code.execute_value(100),
        Err(Error::BudgetExceeded(_))
    ));
}

#[test]
fn wide_indices_and_budgeted_copy() {
    let params = (0..300)
        .map(|i| format!("x{i}"))
        .collect::<Vec<_>>()
        .join(",");
    let args = (0..310)
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let code = script(&format!(
        "function f({params}){{x299++; return arguments[299]+arguments[309]+arguments.length}} f({args})"
    ));
    assert_eq!(code.execute_value(2000).unwrap().to_number(), 919.);
    // The call's argument moves fit. Materializing 310 indexed properties
    // would exceed the remaining dispatch budget.
    assert!(matches!(
        code.execute_value(500),
        Err(Error::BudgetExceeded(_))
    ));
}

fn compare(args: &[&OsStr]) {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    let run = |bin: &OsStr| {
        let output = Command::new("timeout")
            .arg("30s")
            .arg(bin)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success() && output.stderr.is_empty(),
            "{bin:?} {args:?}\n{output:?}"
        );
        String::from_utf8(output.stdout).unwrap()
    };
    assert_eq!(
        run(env!("CARGO_BIN_EXE_jsc").as_ref()),
        run(&native),
        "{args:?}"
    );
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn native_arguments() {
    for &(source, _) in CASES {
        compare(&["-e".as_ref(), source.as_ref()]);
    }
}

#[test]
#[ignore = "requires WEBKIT_SOURCE, NATIVE_JSC and timeout"]
fn upstream_arguments_stress() {
    let stress = PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"))
        .join("JSTests/stress");
    for name in [
        "arguments-captured.js",
        "scoped-arguments-in-by-val.js",
        "scoped-arguments-test.js",
        "arguments-exit.js",
        "arguments-exit-fixed.js",
        "arguments-exit-strict-mode.js",
        "arguments-exit-strict-mode-fixed.js",
        "arguments-inlined-exit.js",
        "arguments-inlined-exit-strict-mode.js",
        "arguments-inlined-exit-strict-mode-fixed.js",
        "arguments-interference.js",
        "arguments-interference-cfg.js",
        "direct-arguments-in-bounds-to-out-of-bounds.js",
    ] {
        compare(&[stress.join(name).as_os_str()]);
    }
}
