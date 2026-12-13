// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::parser;
use std::process::Command;

const SYNTAX: &[(&str, bool)] = &[
    ("async function* f(){yield await 1;return yield* g()}", true),
    ("let f=async function* named(){yield;await 2}", true),
    ("({async *g(){yield this},async *[key](){yield* []}})", true),
    (
        "class C{async *f(){} static async *g(){} async *#p(){}}",
        true,
    ),
    (
        "async function* g(){function inner(yield,await){return yield+await}}",
        true,
    ),
    ("async function* f(await){}", false),
    ("async function* f(yield){}", false),
    ("async function* f(a=await 1){}", false),
    ("async function* f(a=yield 1){}", false),
    ("async function* f(){let yield}", false),
    ("async function* f(){let await}", false),
    ("async function* f(){await yield 2}", false),
    ("async function* f(){await (yield 2)}", true),
    ("async function* f(){yield\n* [1]}", false),
    ("class C{async *constructor(){}}", false),
    ("({async\n*g(){}})", false),
    ("(async function* yield(){})", false),
    ("(async function* await(){})", false),
    ("async function* f(){yield*;}", false),
];

fn valid(source: &str) -> bool {
    parser::parse(&source.encode_utf16().collect::<Vec<_>>()).is_ok()
}

#[test]
fn grammar() {
    for &(source, expected) in SYNTAX {
        assert_eq!(valid(source), expected, "{source}");
    }
    let source = "async function* f(){yield await 1}";
    let p = parser::parse(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    assert!(p.functions[0].is_async && p.functions[0].is_generator);
}

fn native(source: &str) -> String {
    let shell = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to the bounded wrapper");
    let output = Command::new("timeout")
        .arg("20s")
        .arg(shell)
        .args(["-e", source])
        .output()
        .unwrap();
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{source}\n{output:?}"
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and timeout"]
fn native_grammar() {
    let mut probe = String::new();
    let mut expected = Vec::new();
    for &(source, _) in SYNTAX {
        probe.push_str(&format!(
            "try{{checkScriptSyntax({source:?});print(true)}}catch(e){{print(false)}}\n"
        ));
        expected.push(valid(source).to_string());
    }
    assert_eq!(native(&probe), expected.join("\n"));
}
