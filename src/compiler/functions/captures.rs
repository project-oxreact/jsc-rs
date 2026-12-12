// SPDX-License-Identifier: BSD-3-Clause

use super::*;

// Each case runs in an independent activation, including the native pass.
const CASES: &[(&str, i32)] = &[
    (
        "const x=1;try{x++}catch(e){return +(e.name==='TypeError')+x}",
        2,
    ),
    (
        "try{x=1}catch(e){return +(e.name==='ReferenceError')}const x=2",
        1,
    ),
    (
        "try{typeof shadow}catch(e){return +(e.name==='ReferenceError')}let shadow=1",
        1,
    ),
    ("let n=0;try{x=++n}catch(e){n+=10}let x;return n", 11),
    (
        "let n=0;try{x=++n}catch(e){n+=10}let x;const late=()=>x;return n",
        10,
    ),
    (
        "let n=0;try{x=++n}catch(e){n+=10}let x;function early(){return x}return n",
        10,
    ),
    ("return add(40,2); function add(a,b){return a+b}", 42),
    (
        "noInline(inc); function inc(x){return x+1} return inc(41)",
        42,
    ),
    ("function f(x){const g=()=>x;return g()} return f(1)", 1),
    (
        "const outer=x=>{const f=()=>typeof x;return f()};return +(outer(1)==='number')",
        1,
    ),
    ("let a=1; function f(){return a} a=42;return f()", 42),
    ("function f(){x=1} var x; f(); return x", 1),
    ("let x=1; (()=>x++)();return x", 2),
    ("const x=42; return (function(){return x})()", 42),
    (
        "function f(x){return (function(){x++;return x})()} return f(1)",
        2,
    ),
    ("try{throw 2}catch(x){return (()=>++x)()}", 3),
    (
        "function outer(x){function inc(){return ++x}function pair(x){return inc()*10+inc()}return pair(99)}return outer(2)",
        34,
    ),
    (
        "function outer(n){let x=n; function read(){return x} function run(){return n?outer(n-1)*10+read():read()}return run()}return outer(4)",
        1234,
    ),
    (
        "function a(x){function b(y){function c(z){x+=z;y++;return x+y}return c(1)+c(2)}return b(10)+x}return a(1)",
        33,
    ),
    (
        "let count=0; function even(n){++count;return n?odd(n-1):true} function odd(n){++count;return n?even(n-1):false}return +even(8)*100+count",
        109,
    ),
    (
        "const even=n=>n?odd(n-1):true,odd=n=>n?even(n-1):false;return +odd(7)",
        1,
    ),
    (
        "function f(n){let x=0;const step=m=>m?++x+step(m-1):x;return step(n)} return f(3)+f(4)",
        23,
    ),
    (
        "let x=5;function rhs(){x=20;return 2}function change(){x+=rhs();return x}return change()*10+x",
        77,
    ),
    (
        "let x=null;function change(){x??=2;x&&=3;x||=42;return x++ + ++x}return change()*10+x",
        85,
    ),
    (
        "let x=1;function read(){return x} {let x=77;const add=()=>++x;return read()+add()}",
        79,
    ),
    (
        "let x=0;for(let i=0;i<4;i++){let n=i;const step=()=>x+=++n;step()}return x",
        10,
    ),
    (
        "let o={x:1};function inc(){o.x++;return o}return +(inc()===o)*10+o.x",
        12,
    ),
    (
        "let x=0; function fail(){x=42;throw 1}try{fail()}catch(e){return x+e}",
        43,
    ),
    ("function f(){return x} let x;return +(f()===undefined)", 1),
    (
        "function f(){return x} return +(f()===undefined);var x=42",
        1,
    ),
    (
        "let r=0;function f(){return x}try{f()}catch(e){r=+(e.name==='ReferenceError')}let x=41;return f()+r",
        42,
    ),
    (
        "let hits=0;for(let i=0;i<3;i++){const read=()=>typeof x;try{read()}catch(e){hits+=+(e.name==='ReferenceError')}let x=1;hits+=+(read()==='number')}return hits",
        6,
    ),
    (
        "let n=0;function set(){x=++n}try{set()}catch(e){n+=10}let x;set();return x",
        11,
    ),
    (
        "let n=0;function set(){x+=++n}try{set()}catch(e){n+=10}let x=1;set();return x",
        12,
    ),
    (
        "const x=5;function change(){'use strict';x=42}try{change()}catch(e){return +(e.name==='TypeError')+x}",
        6,
    ),
    (
        "let n=0;function call(){return f(++n)}try{call()}catch(e){n+=10}const f=x=>x;return call()",
        11,
    ),
    (
        "let n=0;function hint(){noInline(f)}try{hint()}catch(e){n+=+(e.name==='ReferenceError')}const f=()=>41;hint();return f()+n",
        42,
    ),
    (
        "let n=0;function a(x){function b(x){n++;return x?b(x-1):n}return b(x)}return a(3)+a(2)",
        11,
    ),
];

#[test]
fn nested_calls_use_their_lexical_parent() {
    for &(body, expected) in CASES {
        let source = format!("(function(){{{body}}})()");
        assert_eq!(eval(&source).as_number(), Some(expected as f64), "{body}");
    }
}

#[test]
fn captures_survive_wide_slots_unwinding_and_reentrant_execution() {
    let vars = (0..300)
        .map(|i| format!("v{i}"))
        .collect::<Vec<_>>()
        .join(",");
    let code = script(&format!(
        "var {vars}; v299=0; function outer(n){{function bump(){{v299+=n}} bump()}} outer(42); print(v299); v299"
    ));
    let result = code.execute_with_output(1000, |args| {
        assert_eq!(args, [Word::from_i32(42)]);
        assert_eq!(code.execute(1000), Ok(Word::from_i32(42)));
    });
    assert_eq!(result, Ok(Word::from_i32(42)));
    let overflow = script(
        "function f(){let n=0; function recurse(){++n;recurse()} try{recurse()}catch(e){return e.name==='RangeError' && n>100}} f() && f()",
    );
    assert_eq!(overflow.execute(100_000), Ok(Word::TRUE));
    assert!(matches!(overflow.execute(100), Err(BudgetExceeded(_))));
}

#[test]
fn shell_hints_cannot_make_a_nested_function_escape() {
    for source in [
        "function outer(){function g(){return 42}return g}outer()",
        "function outer(){function g(){}return print(g)}outer()",
        "function outer(){function g(){}let a={};a.x=g}outer()",
        "function outer(){function g(){}throw g}outer()",
        "function outer(){function g(){}function g(){}return g()}outer()",
        "function outer(){function g(){}noInline(g);g=1}outer()",
        "function outer(){function g(){}let noInline=0; noInline(g)}outer()",
        "function outer(){function g(){}noInline(g,1)}outer()",
        "function outer(){function g(){}return (()=>arguments[0])()}outer(3)",
    ] {
        assert!(
            matches!(
                compile(&source.encode_utf16().collect::<Vec<_>>()),
                Err(Error::Unsupported { .. } | Error::Binding { .. })
            ),
            "{source}"
        );
    }
    let source = "(function(){function f(){}noInline(f)})()";
    assert!(compile_with_shell(&source.encode_utf16().collect::<Vec<_>>(), false).is_err());
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn native_nested_calls() {
    let mut source = String::from(
        "let global=1; function mutate(){global+=41} mutate();print(global);let count=0;function assign(){later=++count}try{assign()}catch(e){print(count)}let later;",
    );
    for (body, _) in CASES {
        source.push_str(&format!("print((function(){{{body}}})());\n"));
    }
    let output = native(&source);
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{output:?}"
    );
    let expected = String::from_utf8(output.stdout).unwrap();
    let mut actual = String::new();
    script(&source)
        .execute_value_with_output(1_000_000, |args| {
            actual.push_str(&args[0].to_string());
            actual.push('\n');
        })
        .unwrap();
    assert_eq!(expected.lines().count(), CASES.len() + 2);
    assert_eq!(actual, expected);
    eprintln!(
        "{} nested call outputs matched native JSC",
        expected.lines().count()
    );
}
