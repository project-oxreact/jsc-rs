// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::parser::{self, StmtKind};
use std::{env, path::PathBuf, process::Command};

const SYNTAX: &[(&str, bool)] = &[
    ("async function f(){for await (const x of xs) break}", true),
    ("async x=>{for await (let [a,b] of await x)continue}", true),
    ("(async function(){for\nawait (var {x} of (a,b)) {}})", true),
    ("class C{async f(){for await(this.x of xs){}}}", true),
    ("({async f(){for await(async of xs){}}})", true),
    ("async function* f(){for await(x of xs)yield x}", true),
    (
        "async function f(){for await (var x of y) for await(const z of x){}}",
        true,
    ),
    ("for await (x of xs);", false),
    ("function f(){for await(x of xs){}}", false),
    ("function* g(){for await(x of xs){}}", false),
    (
        "async function f(){function g(){for await(x of xs){}}}",
        false,
    ),
    (
        "async function f(){let g=()=>{for await(x of xs){}}}",
        false,
    ),
    (
        "async function f(){class C{static{for await(x of xs){}}}}",
        false,
    ),
    ("async function f(){for await (x in xs);}", false),
    ("async function f(){for await (var x in xs);}", false),
    ("async function f(){for await (;;);}", false),
    ("async function f(){for await (let x=1 of xs);}", false),
    ("async function f(){for await (var x,y of xs);}", false),
    ("async function f(){for await (let x of a,b);}", false),
    ("async function f(){for await (let of xs);}", false),
    ("async function f(){for await (const await of xs);}", false),
    ("async function f(){for (async of xs);}", false),
    ("async function f(){for await (x+1 of xs);}", false),
];

fn valid(source: &str) -> bool {
    parser::parse(&source.encode_utf16().collect::<Vec<_>>()).is_ok()
}

#[test]
fn async_loop_grammar() {
    for &(source, expected) in SYNTAX {
        assert_eq!(valid(source), expected, "{source}");
    }
    let p = parser::parse(&SYNTAX[0].0.encode_utf16().collect::<Vec<_>>()).unwrap();
    assert!(matches!(
        p.stmt(p.functions[0].body[0]).kind,
        StmtKind::ForAwaitOf { .. }
    ));
}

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
