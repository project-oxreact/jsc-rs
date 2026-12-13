// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::{
    compiler::{self, ReparsableScript, compile},
    interpreter::Error,
};

fn units(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

#[test]
fn evicted_code_only_relinks_on_activation() {
    let text = units("function unused(){return 7} unused.toString()");
    let lazy = ReparsableScript::new(&text).unwrap();
    assert!(lazy.linked_layout().is_none());
    assert_eq!(
        lazy.execute_value(10000).unwrap().to_string(),
        "function unused(){return 7}"
    );
    assert!(lazy.linked_layout().is_none());
}

#[test]
fn published_functions_keep_their_cold_layout() {
    for source in [
        "function f(a){'use strict';let x=a+1;return ()=>eval('x')}let g=f(41);gc();g()",
        "function f(n){return n?f(n-1)+1:0}f(12)",
        "function* g(){yield 42}g().next().value",
        "const obj={get x(){return 42}};obj.x",
        "class Base{m(){return 40}}class C extends Base{#x=2;read(){return super.m()+this.#x}}new C().read()",
        "function f(){try{throw 42}catch(e){return e}}f()",
        "function f(){let arr=[];for(let i=0;i<3;i++){arr.push(()=>i)}return arr[2]()}f()",
        "function f(){return runString('function g(){return 42}').g()}f()",
    ] {
        let src = units(source);
        let lazy = ReparsableScript::new(&src).unwrap();
        let cold = compile(&src).unwrap();
        let expected = cold.execute_value(100_000).unwrap().to_string();
        for _ in 0..2 {
            assert_eq!(
                lazy.execute_value(100_000).unwrap().to_string(),
                expected,
                "{source}"
            );
            assert_eq!(lazy.linked_layout().unwrap(), cold.layout(), "{source}");
        }
    }
}

#[test]
fn queued_callbacks_and_nested_eval_retain_origin() {
    let src = units(
        "Promise.resolve().then(()=>{gc();let e=eval('new Error()');print(e.stack.includes('origin.js:1:'))})",
    );
    let mut lazy = ReparsableScript::new(&src).unwrap();
    lazy.set_source_url("origin.js");
    let mut out = Vec::new();
    lazy.execute_value_with_output(100_000, |args| out.push(args[0].to_string()))
        .unwrap();
    assert_eq!(out, ["true"]);
    assert_eq!(lazy.linked_layout().unwrap()[1].source[0].id, "origin.js");
}

#[test]
fn replacement_rejects_stale_and_foreign_keys() {
    let text = units("function f(){return '😃'} f()");
    let mut a = ReparsableScript::new(&text).unwrap();
    let key = a.function_key(0).unwrap();
    let b = ReparsableScript::new(&text).unwrap();
    assert!(b.function_source(&key).is_none());
    assert!(a.function_key(usize::MAX).is_none());
    assert!(a.replace(&units("function (")).is_err());
    assert_eq!(
        a.function_source(&key).unwrap(),
        units("function f(){return '😃'}")
    );
    a.replace(&units("function f(){return 2} f()")).unwrap();
    assert!(a.function_source(&key).is_none());
    assert_eq!(a.execute_value(10_000).unwrap().to_string(), "2");
}

#[test]
fn budget_and_source_limits_before_and_after_relink() {
    let source = units(&format!("function f(){{return 2}}{}f()", " ".repeat(512)));
    let lazy = ReparsableScript::new(&source).unwrap();
    for _ in 0..2 {
        assert!(matches!(
            lazy.execute_value(300),
            Err(Error::BudgetExceeded(_))
        ));
        assert_eq!(lazy.execute_value(10_000).unwrap().to_string(), "2");
    }
    assert!(matches!(
        ReparsableScript::new(&vec![32; 16385]),
        Err(compiler::Error::Limit)
    ));
    let deep = format!(
        "function f(){{return {}1{}}}",
        "(".repeat(80),
        ")".repeat(80)
    );
    assert!(matches!(
        ReparsableScript::new(&units(&deep)),
        Err(compiler::Error::Parse(_))
    ));
}
