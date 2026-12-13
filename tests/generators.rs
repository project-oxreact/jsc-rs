// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::parser::{self, ExprKind};
use std::{env, path::PathBuf, process::Command};

const SYNTAX: &[(&str, bool)] = &[
    ("function* g(){yield; yield 1; return yield* [2]}", true),
    ("let g=function* named(){yield yield 3}", true),
    ("({*g(){yield this},*[Symbol.iterator](){yield 1}})", true),
    ("class C{*f(){yield 1} static *g(){yield* this.h()}}", true),
    ("function* f(){yield\n1; yield (2+3); yield /x/}", true),
    (
        "function* f(){function g(yield){return yield}; yield g(1)}",
        true,
    ),
    ("function* f(){yield*;}", false),
    ("function* f(){yield\n* [1]}", false),
    ("function* f(yield){}", false),
    ("function* f(x=yield 1){}", false),
    ("function* f(){let yield=1}", false),
    ("function* f(){let x=1+yield 2}", false),
    ("function* f(){(yield)=>1}", false),
    ("class A{*constructor(){}}", false),
    ("(function* yield(){})", false),
    ("({get *g(){}})", false),
];

fn native(source: &str) -> String {
    let native = env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to the bounded native wrapper");
    let release = PathBuf::from(env::var_os("WEBKIT_RELEASE").expect("set WEBKIT_RELEASE"));
    let result = Command::new(native)
        .env("LD_LIBRARY_PATH", release.join("lib"))
        .args(["-e", source])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{source}\n{}",
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}

#[test]
fn generator_grammar() {
    for &(source, valid) in SYNTAX {
        assert_eq!(
            parser::parse(&source.encode_utf16().collect::<Vec<_>>()).is_ok(),
            valid,
            "{source}"
        );
    }
    let source = "function* f(){yield\n1;yield* [2]}";
    let p = parser::parse(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    assert!(p.functions[0].is_generator);
    let yields = p
        .expressions
        .iter()
        .filter_map(|e| match e.kind {
            ExprKind::Yield { value, delegate } => Some((value.is_some(), delegate)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(yields, [(false, false), (true, true)]);
    for source in [
        "async function* f(){}",
        "({async *f(){}})",
        "class C{async *f(){}}",
    ] {
        assert!(parser::parse(&source.encode_utf16().collect::<Vec<_>>()).is_err());
    }
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_grammar() {
    let mut checks = String::new();
    let mut expected = vec![];
    for &(source, _) in SYNTAX {
        checks.push_str(&format!(
            "try{{new Function({source:?});print(true)}}catch(e){{print(false)}}\n"
        ));
        expected.push(
            parser::parse(&source.encode_utf16().collect::<Vec<_>>())
                .is_ok()
                .to_string(),
        );
    }
    assert_eq!(native(&checks), expected.join("\n"));
}
