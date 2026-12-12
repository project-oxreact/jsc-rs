// SPDX-License-Identifier: BSD-3-Clause

use super::*;
use crate::interpreter::Error::{BudgetExceeded, StackOverflow};

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

fn eval(source: &str) -> Word {
    script(source).execute(100_000).unwrap()
}

#[test]
fn hoisted_declarations_and_independent_activations() {
    assert_eq!(
        eval("fact(8); function fact(n) { let x=n; if(n<2)return 1; return fact(n-1)*x; }"),
        Word::from_i32(40320)
    );
    assert_eq!(
        eval(
            "function even(n){return !n || odd(n-1)} function odd(n){return n && even(n-1)} even(42)"
        ),
        Word::TRUE
    );
    assert_eq!(
        eval("function fib(n){return n<2?n:fib(n-1)+fib(n-2)} fib(12)"),
        Word::from_i32(144)
    );
    assert_eq!(eval("12; function f(){}"), Word::from_i32(12));
    assert_eq!(eval("function f(){1; 2;} f()"), Word::UNDEFINED);
    assert_eq!(eval("function f(){return\n42} f()"), Word::UNDEFINED);
    assert_eq!(
        eval("function f(x){'use strict'; while(x){if(x===2)return x; x--} return;} f(4)"),
        Word::from_i32(2)
    );
}

#[test]
fn parameters_vars_and_wide_registers() {
    for (text, expected) in [
        ("function f(a,b){return b} f(1)", Word::UNDEFINED),
        ("function f(x,x){return x} f(1)", Word::UNDEFINED),
        ("function f(x,x){return x} f(1,2)", Word::from_i32(2)),
        ("function f(x){var x;return ++x} f(4)", Word::from_i32(5)),
        ("function f(x){var x=6;return x} f(2)", Word::from_i32(6)),
        ("function f(){return x;var x=1} f()", Word::UNDEFINED),
        (
            "function f(){if(false)var x=1;return x} f()",
            Word::UNDEFINED,
        ),
        (
            "function f(x){ {let x=7; x++} return x} f(2)",
            Word::from_i32(2),
        ),
        ("function f(x){x=7} let x=2;f(x);x", Word::from_i32(2)),
        (
            "function f(){let x=3;return x} let x=9;f()",
            Word::from_i32(3),
        ),
        ("function print(n){return n+1} print(4)", Word::from_i32(5)),
    ] {
        assert_eq!(eval(text), expected, "{text}");
    }

    // Cross both compact argument-register cutoffs and widen the call site.
    let params = (0..70)
        .map(|i| format!("a{i}"))
        .collect::<Vec<_>>()
        .join(",");
    let args = (0..300)
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let text = format!("function f({params}){{return a0+a11+a69}} f({args})");
    assert_eq!(eval(&text), Word::from_i32(80));
}

#[test]
fn actuals_run_once_left_to_right_even_if_unused() {
    let code = script(
        "
        function mark(x){print(x);return x}
        function pair(a,b){print(a,b);return 10*a+b}
        let n=1;
        pair(mark(n++),mark(n++),mark(n++));
    ",
    );
    let mut log = Vec::new();
    let result = code.execute_with_output(500, |args| {
        log.push(args.iter().map(|v| v.as_i32().unwrap()).collect::<Vec<_>>());
    });
    assert_eq!(log, [vec![1], vec![2], vec![3], vec![1, 2]]);
    assert_eq!(result, Ok(Word::from_i32(12)));
}

#[test]
fn shared_budget_charges_callers_and_callees() {
    let code = script("function f(){} f(); f()");
    // Each stream has one straight-line path, including its final return.
    let count = |block: &Block<Builtin>| crate::bytecode::instructions(&block.code.bytes).count();
    let cost = count(&code.main) + 2 * count(&code.functions[0]);
    assert!(matches!(code.execute(cost - 1), Err(BudgetExceeded(_))));
    assert_eq!(code.execute(cost), Ok(Word::UNDEFINED));
    let spin = script("function spin(){while(true){}} spin()");
    assert!(matches!(spin.execute(100), Err(BudgetExceeded(_))));
}

#[test]
fn stack_limits_are_distinct_from_instruction_budget() {
    let code = script("function f(n){return n?f(n-1):1} f(255)");
    assert_eq!(code.execute(20_000), Ok(Word::from_i32(1)));
    let code = script("function f(){return f()} f()");
    assert!(matches!(code.execute(16), Err(BudgetExceeded(_))));
    assert_eq!(code.execute(100_000), Err(StackOverflow));
    // Many sequential calls should release their register storage.
    assert_eq!(
        eval("function f(x){return x+1}var i=0;while(i<500)i=f(i);i"),
        Word::from_i32(500)
    );
}

#[test]
fn register_limit_counts_only_live_activations() {
    let mut code = script("function f(n){print(n); if(n) return f(n-1)} f(0); f(1)");
    // Model a large function with unused temporaries. Either call fits
    // alone, but the nested call exceeds the aggregate register limit.
    code.functions[0].locals = 1 << 19;
    let mut log = Vec::new();
    let result = code.execute_with_output(100, |args| log.push(args[0]));
    assert_eq!(result, Err(StackOverflow));
    assert_eq!(log, [Word::from_i32(0), Word::from_i32(1)]);
}

#[test]
fn reject_escaping_functions_and_shadowed_callees() {
    for text in [
        "function f(x){function g(){return x} return g}",
        "let saved; function f(){function g(){} saved=g} f()",
        "function f(){function g(){} return {g}}",
        "function f(){function g(){} return [g]}",
        "function f(){function g(){} return g.call(null)}",
        "function f(){function g(){} return g()} g()",
        "function f(){function g(){} return function(){return g()}}",
        "function f(){return function(){return 1}}",
        "function f(){return this}",
        "function f(){return arguments[0]}",
        "function f(){var arguments; return arguments}",
        "let f=function(x){return x}",
        "function f(){} f",
        "function f(){} f=0; f()",
        "function f(){} function f(){}",
        "function f(){} var f=3",
        "function f(){} function g(f){return f()}",
        "function f(){} function g(){return f();var f}",
        "function f(){} {f(); let f=1;}",
        "function f(){return print(1)} let print=0;",
        "function f(Math){return Math.sqrt(1)}",
        "function f(){print(1);var print;}",
        "function f(){return f()} function g(){return f(f)}",
        "function f(){return 1} f.call(null)",
    ] {
        assert!(
            matches!(
                compile(&text.encode_utf16().collect::<Vec<_>>()),
                Err(Error::Binding { .. } | Error::Unsupported { .. })
            ),
            "{text}"
        );
    }
}

#[test]
#[ignore = "requires NATIVE_JSC pointing to the native JavaScriptCore shell"]
fn native_function_calls() {
    let source = r#"
        print(fact(0),fact(9),fib(12),even(23),odd(23));
        function fact(n){if(n<=1)return 1;return n*fact(n-1)}
        function fib(n){return n<2?n:fib(n-1)+fib(n-2)}
        function odd(n){return n===0?false:even(n-1)}
        function even(n){return n===0?true:odd(n-1)}
        function mark(x){print(x);return x}
        function pair(a,b){print(a,b);return a*10+b}
        function trace(n){
            var saved=n;
            print(n);
            if(!n)return 0;
            let child=trace(--n);
            print(saved,n,child);
            return saved+child
        }
        function empty(x){x+1;}
        function early(){return;print(111)}
        function dup(x,x){return x}
        function sum(n){
            "use strict";
            var total=0;
            for(let i=0;i<n;i++) total+=Math.abs(-i);
            return total;
        }
        let i=1;
        print(pair(mark(i++),pair(mark(i++),mark(i++)),mark(i++)),i);
        print(pair(8),dup(1),dup(1,2),empty(3),early());
        print(trace(4),sum(10),1/mark(-0),mark(null),mark(true));
        print(false && mark(777), true || mark(888), 0 ?? mark(999));
        for(let j=0;j<12;j++)print(fib(j),even(j),sum(j));
    "#;
    let output = native(source);
    assert!(
        output.status.success() && output.stderr.is_empty() && !output.stdout.is_empty(),
        "{output:?}"
    );
    let mut actual = String::new();
    script(source)
        .execute_with_output(1_000_000, |args| {
            for (index, word) in args.iter().enumerate() {
                if index != 0 {
                    actual.push(' ');
                }
                if let Some(n) = word.as_number() {
                    actual.push_str(&crate::number_format::to_string(n));
                } else if let Some(b) = word.as_bool() {
                    actual.push_str(if b { "true" } else { "false" });
                } else if word.is_null() {
                    actual.push_str("null");
                } else {
                    assert!(word.is_undefined());
                    actual.push_str("undefined");
                }
            }
            actual.push('\n');
        })
        .unwrap();
    assert_eq!(actual, String::from_utf8(output.stdout).unwrap());
    eprintln!(
        "{} ordered output lines matched native JSC",
        actual.lines().count()
    );
}

fn native(source: &str) -> std::process::Output {
    std::process::Command::new("timeout")
        .arg("15s")
        .arg(std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC"))
        .args(["-e", source])
        .output()
        .expect("launch native JSC")
}

#[test]
fn direct_literals_and_const_calls_use_independent_frames() {
    for (source, expected) in [
        ("(function(x){return x+1})(41)", 42),
        ("(function(x,x){return x}(4,5))", 5),
        ("(x=>x+1)(41)", 42),
        ("((x,y)=>{'use strict';return x*y})(6,7)", 42),
        ("(x=>({a:x}))(42).a", 42),
        ("const f=x=>x*2,g=function(x){return f(x)+2}; g(20)", 42),
        (
            "function outer(x){const inc=n=>n+1;return inc(x)} outer(41)",
            42,
        ),
        (
            "(function(){const fib=n=>n<2?n:fib(n-2)+fib(n-1);return fib(10)})()",
            55,
        ),
        (
            "(function fact(n){'use strict';return n?n*fact(n-1):1})(5)",
            120,
        ),
        ("const f=function(n){return n?1+f(n-1):0}; f(9)", 9),
        ("const f=function g(n){return n?f(n-1)+g(n-1):1}; f(5)", 32),
        ("const f=()=>1; {const f=()=>2; f()} f()", 1),
        (
            "let x=0; for(let i=0;i<5;i++){const f=x=>x+1; x+=f(i)} x",
            15,
        ),
        ("try{(()=>{throw 42})()}catch(x){x}", 42),
        (
            "function outer(n){return (x=>x*2)(n)} (()=>outer(21))()",
            42,
        ),
    ] {
        assert_eq!(eval(source), Word::from_i32(expected), "{source}");
    }
    assert_eq!(eval("(() => {42})()"), Word::UNDEFINED);
    assert_eq!(eval("19; const f=()=>1"), Word::from_i32(19));
    assert_eq!(eval("(function(a,a){return a})(1)"), Word::UNDEFINED);
    assert_eq!(eval("((x,y)=>y)(1)"), Word::UNDEFINED);
    let code = script("const recurse=n=>recurse(n+1); recurse(0)");
    assert!(matches!(code.execute(20), Err(BudgetExceeded(_))));
    assert_eq!(code.execute(100_000), Err(StackOverflow));
}

#[test]
fn named_expression_scope_is_private_and_shadowed_by_locals() {
    for source in [
        "(function name(){return typeof name})() === 'function' && typeof name === 'undefined'",
        "const f=function priv(){return typeof priv}; f()==='function' && typeof priv==='undefined'",
        "(function f(f){return f})(3)===3",
        "(function f(){var f;return typeof f})()==='undefined'",
        "(function f(){let f=3;return f})()===3",
        "let f=3; (function f(x){return typeof f+x})(f)==='function3'",
        "const inc=x=>x+1; (function inc(x){return x?inc(x-1):9})(2)===9 && inc(2)===3",
        "const f=()=>5; typeof f==='function' && (f=>f)(6)===6",
        "'use strict'; (function fact(n){return n?n*fact(n-1):1})(4)===24",
    ] {
        assert_eq!(eval(source), Word::TRUE, "{source}");
    }
}

const STRICT_ERRORS: &[&str] = &[
    "(function(x,x){'use strict';return x})(1,2)",
    "'use strict'; (function(x,x){return x})(1,2)",
    "(function eval(){'use strict'})()",
    "const fn = arguments=>{'use strict'; return arguments}",
    "((a,a)=>a)(1,2)",
    "(()=>{'use strict';return (function(x,x){return x})(1,2)})()",
];

const TDZ_ERRORS: &[&str] = &[
    "f(); const f=()=>1",
    "typeof f; const f=function(){}",
    "const n=f(),f=()=>1",
    "const f=(function(){return f})()",
    "const f=()=>1; {f();const f=()=>2}",
    "function f(){} {typeof f; const f=()=>2}",
    "function run(){return f()} run(); const f=()=>1",
    "const run=()=>f();run();const f=()=>1",
    "(()=>{return typeof f; const f=()=>1})()",
    "(function f(){return f();const f=()=>2})()",
    "(()=>{Number('1');const Number=()=>1})()",
];

#[test]
fn strict_early_errors_and_runtime_tdz_errors() {
    for source in STRICT_ERRORS {
        assert!(
            matches!(
                compile(&source.encode_utf16().collect::<Vec<_>>()),
                Err(Error::Parse(_))
            ),
            "{source}"
        );
    }
    for source in TDZ_ERRORS {
        let Err(interpreter::Error::Thrown {
            value: RuntimeValue::Object(error),
            ..
        }) = script(source).execute_value(1000)
        else {
            panic!("expected a runtime TDZ exception for {source}")
        };
        assert_eq!(
            error
                .get(&"name".encode_utf16().collect::<Vec<_>>())
                .unwrap()
                .to_string(),
            "ReferenceError",
            "{source}"
        );
    }
}

#[test]
fn reject_unsupported_lexical_contexts_explicitly() {
    for (source, expected) in [
        (
            "(function(x){return (()=>arguments[0])()})(4)",
            "arguments object",
        ),
        ("(()=>typeof arguments)()", "arguments object"),
        (
            "(function(){typeof arguments;let arguments=1})()",
            "arguments object",
        ),
        (
            "(function arguments(){return typeof arguments})()",
            "arguments object",
        ),
        ("(function(){'use strict';return this})()", "this"),
        ("(()=>this)()", "this"),
    ] {
        assert!(
            matches!(compile(&source.encode_utf16().collect::<Vec<_>>()),
          Err(Error::Unsupported { feature, .. }) if feature == expected),
            "{source}"
        );
    }
}

#[test]
fn bound_nesting_across_literal_bodies() {
    let source = format!("{}42{}", "(()=>".repeat(12), ")()".repeat(12));
    assert_eq!(eval(&source), Word::from_i32(42));
    // Long left-associated chains have shallow parser nesting. They must
    // still respect the compiler depth bound inside function bodies.
    let source = format!("const f=()=>1{}; f()", "+1".repeat(200));
    assert!(matches!(
        compile(&source.encode_utf16().collect::<Vec<_>>()),
        Err(Error::Limit)
    ));
}

#[test]
fn reject_closures_and_dynamic_function_values() {
    for source in [
        "function f(x){const g=()=>x;return g} f(1)",
        "const outer=x=>{const f=()=>typeof x;return f};outer(1)",
        "const outer=x=>()=>x;outer(1)",
        "const f=(function(){return f()})()",
        "let g;try{throw 2}catch(x){g=()=>x}",
        "let Number=42; (()=>Number(1))()",
        "let Math=0; (()=>Math.abs(-1))()",
        "let f=x=>x; f(1)",
        "var f=function(){}",
        "const f=()=>1; f=2",
        "(function f(){'use strict';f=42})()",
        "const f=x=>x; const g=f; g(1)",
        "const f=x=>x; print(f)",
        "(true?(()=>1):(()=>2))()",
        "const f=function inner(){};inner()",
    ] {
        assert!(
            matches!(
                compile(&source.encode_utf16().collect::<Vec<_>>()),
                Err(Error::Unsupported { .. } | Error::Binding { .. })
            ),
            "{source}"
        );
    }
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn native_direct_calls_and_early_errors() {
    let source = r#"
        function mark(x){print('arg',x);return x}
        function run(n) {
            const f = k=>k<2?k:f(k-1)+f(k-2);
            const twice = function(x){'use strict';return 2*f(x)};
            return (x=>x+1)(twice(n))
        }
        let i=0;
        print((function(a,b){print('in',a,b);return b})(mark(i++),mark(i++),mark(i++)),i);
        print(((a,b)=>a+b)(mark(i++),mark(i++)),(x=>x)(),(()=>{42})());
        const square = x=>x*x, cube = function pow(x){return x*square(x)};
        print(typeof square,typeof cube,typeof pow,cube(3));
        const sum = function inner(n){return n ? inner(n-1)+n : 0};
        for(let n=0;n<10;n++)print(n,run(n),sum(n),cube(n));
        print((function fact(n){'use strict';return n?n*fact(n-1):1})(8),typeof fact);
        print((function priv(x){return typeof priv+x})(typeof priv));
        print((function f(f){return f})(9),(function f(){var f;return f})());
        print((function(a,a){return a})(1),(function(a,a){return a})(1,2));
        print((s=>s.trim().slice(1))(' ok '), (x=>({n:x+1}))(41).n);
        print((x=>1/x)(-0), (x=>typeof x)(),((x)=>{'use strict';return x})(true));
        try{(function boom(){throw 7})()}catch(e){print('caught',e)}
    "#;
    let output = native(source);
    assert!(
        output.status.success() && output.stderr.is_empty() && !output.stdout.is_empty(),
        "{output:?}"
    );
    let mut actual = String::new();
    script(source)
        .execute_value_with_output(1_000_000, |args| {
            for (i, value) in args.iter().enumerate() {
                if i != 0 {
                    actual.push(' ')
                }
                actual.push_str(&value.to_string());
            }
            actual.push('\n');
        })
        .unwrap();
    assert_eq!(actual, String::from_utf8(output.stdout).unwrap());
    for (cases, kind) in [
        (STRICT_ERRORS, "SyntaxError"),
        (TDZ_ERRORS, "ReferenceError"),
    ] {
        for source in cases {
            let output = native(source);
            assert!(
                !output.status.success() && String::from_utf8_lossy(&output.stdout).contains(kind),
                "{source}: {output:?}"
            );
        }
    }
    eprintln!(
        "{} output lines and {} exception cases matched native JSC",
        actual.lines().count(),
        STRICT_ERRORS.len() + TDZ_ERRORS.len()
    );
}

mod captures;
