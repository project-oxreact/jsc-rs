// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::{
    compiler::{self, ReparsableScript, compile},
    modules,
    parser::{parse, parse_module},
};
use std::{collections::HashMap, process::Command};

#[test]
fn symbol_construct_and_heritage_have_distinct_origins() {
    let src = include_str!("../evidence/04/trace/symbol.js");
    let units: Vec<_> = src.encode_utf16().collect();
    let eager = compile(&units).unwrap();
    let lazy = ReparsableScript::new(&units).unwrap();
    let mut traces = Vec::new();
    for _ in 0..2 {
        let mut lines = Vec::new();
        lazy.execute_value_with_output(10_000_000, |args| {
            lines.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        })
        .unwrap();
        assert_eq!(lazy.linked_layout().unwrap(), eager.layout());
        traces.push(lines.join("\n") + "\n");
    }
    assert_eq!(traces[0], traces[1]);
    assert!(traces[0].contains("explicit threw TypeError 6 48 before,argument,finally"));
    assert!(traces[0].contains("heritage threw TypeError 28 40"));
    assert!(traces[0].contains("call ok symbol undefined argument,coerce"));
    for shell in [
        Some(env!("CARGO_BIN_EXE_jsc").into()),
        std::env::var_os("NATIVE_JSC"),
    ]
    .into_iter()
    .flatten()
    {
        for goal in [None, Some("-m")] {
            let output = Command::new(&shell)
                .args(goal)
                .arg("evidence/04/trace/symbol.js")
                .output()
                .unwrap();
            assert!(
                output.status.success() && output.stderr.is_empty(),
                "{output:?}"
            );
            assert_eq!(String::from_utf8(output.stdout).unwrap(), traces[0]);
        }
    }
}

#[test]
fn unused_bodies_still_fail_early_and_failed_replacement_is_atomic() {
    let original: Vec<_> = "function f(){return 42}f()".encode_utf16().collect();
    let mut script = ReparsableScript::new(&original).unwrap();
    for (body, token) in [
        ("constructor(){}\nconstructor\n(){\n}", "constructor"),
        ("constructor(a,a){}", "a"),
        ("constructor(){super.#name}", "#name"),
        ("constructor(){super?.x}", "?."),
        ("m(){super()}", "("),
    ] {
        let source = format!("function hidden(){{class C extends Symbol{{{body}}}}}");
        let units: Vec<_> = source.encode_utf16().collect();
        let expected = parse(&units).err().unwrap();
        let start = source.rfind(token).unwrap();
        assert_eq!(expected.span.range(), start..start + token.len());
        assert_eq!(parse_module(&units).err(), Some(expected.clone()));
        for result in [
            compile(&units).err(),
            ReparsableScript::new(&units).err(),
            script.replace(&units).err(),
        ] {
            let Some(compiler::Error::Parse(error)) = result else {
                panic!("{source}")
            };
            assert_eq!(error, expected);
        }
    }
    assert!(script.linked_layout().is_none());
    assert_eq!(script.execute_value(100_000).unwrap().to_string(), "42");
}

#[test]
fn class_errors_report_the_validation_line_in_both_syntax_goals() {
    let js = r#"for (let check of [checkScriptSyntax,checkModuleSyntax]) {
        for (let body of [
            "constructor(){}\nconstructor\n(){\n}",
            "constructor(a,\na\n){}",
            "constructor(){super.\n#x}",
            "constructor(){super?.x}",
            "static prototype(){}",
            "get constructor(){}",
            "constructor(){} constructor(){super?.x}",
            "constructor(){super()} static constructor(){}"
        ]) {
            try {check("function hidden(){class X extends Symbol{"+body+"}}"); print("ok")}
            catch(e){print(e)}
        }
    }"#;
    let expected = "SyntaxError: Cannot declare multiple constructors in a single class.:4
SyntaxError: Cannot declare a parameter named 'a' in strict mode as it has already been declared.:3
SyntaxError: Unexpected private name #x. Cannot access private names from super.:2
SyntaxError: Cannot use super as the base of an optional chain.:1
SyntaxError: Cannot declare a static method named 'prototype'.:1
SyntaxError: Cannot declare a getter or setter named 'constructor'.:1
SyntaxError: Cannot use super as the base of an optional chain.:1
ok\n";
    for shell in [
        Some(env!("CARGO_BIN_EXE_jsc").into()),
        std::env::var_os("NATIVE_JSC"),
    ]
    .into_iter()
    .flatten()
    {
        let output = Command::new(shell).args(["-e", js]).output().unwrap();
        assert!(output.status.success() && output.stderr.is_empty());
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            expected.repeat(2)
        );
    }
}

#[test]
fn invalid_heritage_points_at_the_module_expression() {
    let lib = "export function make(){return class Bad extends\n   (Symbol.for) {}}";
    let files = HashMap::from([
        (
            "main",
            "import {make} from './lib'; try {make()} catch(e){print(e.name,e.line,e.column)}",
        ),
        ("lib", lib),
    ]);
    let program = modules::link("main", &files).unwrap().compile().unwrap();
    let blocks = program.layout();
    let start = lib.find("(Symbol.for)").unwrap();
    let origin = start..start + "(Symbol.for)".len();
    assert!(blocks.iter().any(|b| {
        b.linked_sites().unwrap().iter().any(|site| {
            site.source_id == Some("lib")
                && site.position == Some(start)
                && site.expression.as_ref() == Some(&origin)
        })
    }));
    let mut lines = Vec::new();
    program
        .execute_value_with_output(100_000, |args| {
            lines.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        })
        .unwrap();
    assert_eq!(lines, ["TypeError 2 4"]);
}
