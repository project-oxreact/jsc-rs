// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::{
    compiler, embedding,
    interpreter::{Error, RuntimeValue},
    modules,
};
use std::collections::HashMap;

fn units(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn run(script: &compiler::Script, budget: usize) -> Result<(RuntimeValue, String), Error> {
    let mut lines = Vec::new();
    let value = script.execute_value_with_output(budget, |args| {
        lines.push(
            args.iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(" "),
        );
    })?;
    Ok((value, lines.join("\n")))
}

fn compile(source: &str, files: &[(&str, &str)]) -> compiler::Script {
    let files = files.iter().copied().collect();
    compiler::compile_with_modules(&units(source), "app/main.js", &files).unwrap()
}

#[test]
fn ordinary_completion_and_fresh_registry_per_execution() {
    let mut files = HashMap::from([
        (
            "app/state.js",
            "print('init');export let n=await 1;export function inc(){n++}",
        ),
        ("unused.js", "invalid javascript !"),
    ]);
    let input = units(
        "var calls=0; let a=import('./state.js'),b=import('./dir/../state.js');
        print(a===b,a instanceof Promise);
        Promise.all([a,b]).then(([one,two])=>{one.inc();gc();print(one===two,two.n,++calls)});
        Promise.resolve().then(()=>print('tick'));print('sync');42",
    );
    let mut script =
        compiler::compile_with_modules(&input, "app/nested/../main.js", &files).unwrap();
    script.set_source_url("diagnostics/only.js");
    files.clear();
    for _ in 0..2 {
        let (value, log) = run(&script, 100_000).unwrap();
        assert_eq!(value.to_string(), "42");
        assert_eq!(log, "false true\nsync\ntick\ninit\ntrue 2 1");
    }
}

#[test]
fn embedding_has_no_shell_globals_or_file_access() {
    let source = units(
        "let result={}; import('./dep').then(ns=>{result.answer=ns.x;result.host=ns.host}); result",
    );
    let files = HashMap::from([(
        "app/dep",
        "export const host=typeof print+':'+typeof load;export const x=await 42",
    )]);
    let script = embedding::compile_with_modules(&source, "app/main", &files).unwrap();
    let RuntimeValue::Object(result) = script.execute_value(20_000).unwrap() else {
        panic!("expected script object")
    };
    assert_eq!(result.get(&units("answer")).unwrap().to_string(), "42");
    assert_eq!(
        result.get(&units("host")).unwrap().to_string(),
        "undefined:undefined"
    );
}

#[test]
fn imported_code_sees_the_global_scope_but_not_the_callers_locals() {
    let script = compile(
        "let x=1; const log=n=>print('value',n); var visible=5;
        function start(x){let secret=3;return import('./worker')}
        start(9).then(ns=>{gc();print(x,visible,ns.read(),ns.here,typeof secret)})",
        &[(
            "app/worker",
            "log(x);x++;visible++;print(typeof secret);export const here=import.meta.url;
        export function read(){return x+visible}",
        )],
    );
    assert_eq!(
        run(&script, 100_000).unwrap().1,
        "value 1\nundefined\n2 6 8 app/worker undefined"
    );
}

#[test]
fn caller_and_source_limits_are_checked_before_execution() {
    let source = units("import('x')");
    let files = HashMap::from([("x", "export default 0")]);
    assert!(matches!(
        compiler::compile_with_modules(&source, "../invalid", &files),
        Err(modules::Error::InvalidSpecifier(_))
    ));
    let long = "x".repeat(4097);
    assert!(matches!(
        compiler::compile_with_modules(&source, "main", &HashMap::from([(long, "")])),
        Err(modules::Error::Limit)
    ));
    assert!(matches!(
        compiler::compile_with_modules(&units("import.meta"), "main", &files),
        Err(modules::Error::Parse { .. })
    ));
}

#[test]
fn absent_and_empty_maps_are_distinct() {
    let source = "import('./dep').catch(e=>print(e.name))";
    let plain = compiler::compile(&units(source)).unwrap();
    assert_eq!(run(&plain, 10_000).unwrap().1, "TypeError");
    assert_eq!(run(&compile(source, &[]), 10_000).unwrap().1, "Error");
}
