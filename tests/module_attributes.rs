// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::{
    modules::{self, Error, Evaluation},
    parser,
};
use std::collections::HashMap;
#[path = "modules/fixture.rs"]
mod fixture;
type Files = &'static [(&'static str, &'static str)];
fn source_map(files: Files) -> HashMap<&'static str, &'static str> {
    files.iter().copied().collect()
}
fn run(files: Files) -> String {
    let graph = modules::link("main", &source_map(files)).unwrap();
    let script = graph.compile_async().unwrap();
    let mut output = String::new();
    for _ in 0..2 {
        let mut lines = vec![];
        let state = script
            .execute_with_output(150_000, |args| {
                lines.push(
                    args.iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(" "),
                )
            })
            .unwrap();
        assert!(
            matches!(state, Evaluation::Fulfilled(_)),
            "{state:?} {lines:?}"
        );
        let text = lines.join("\n");
        if !output.is_empty() {
            assert_eq!(text, output)
        }
        output = text;
    }
    output
}
fn native(i: usize, files: Files) {
    let result = fixture::native(i, files);
    assert!(result.status.success(), "{result:?}");
    assert_eq!(
        run(files),
        String::from_utf8(result.stdout).unwrap().trim_end()
    );
}
const STATIC: Files = &[
    (
        "main",
        r#"import item from './data' /* attributes */ with {t\u0079pe:"j\u0073on",};
 import * as ns from "./data" with {"type":"json"};
 import {forward, all} from "./dir/barrel";
 print(item===forward,all===ns,item===ns.default,Object.keys(ns).join(','));
 print(item.n, item.a[1],item.__proto__,Object.getPrototypeOf(item)===Object.prototype);
 item.n++;gc();print(ns.default.n,all.default.n)"#,
    ),
    (
        "dir/barrel",
        r#"export {default as forward} from "../data" with { type: 'json' };
 export * as all from "../data" with {type:"json"}"#,
    ),
    ("data", r#"{"n":0,"n":41,"a":[null,"😃"],"__proto__":7}"#),
];
const TYPES: Files = &[
    (
        "main",
        r#"import json from './a' with {type:'json'};
 import text from './a' with {type:'text'};
 import './a';
 import raw from './code' with {type:'text'};
 print(json,typeof json,typeof text,text,raw)"#,
    ),
    ("a", "42"),
    ("code", "throw 3"),
];
#[test]
fn static_types_and_reexports() {
    assert_eq!(run(STATIC), "true true true default\n41 😃 7 true\n42 42");
    assert_eq!(run(TYPES), "42 number string 42 throw 3");
    let script = modules::link("main", &source_map(STATIC))
        .unwrap()
        .compile()
        .unwrap();
    script.execute_value(50000).unwrap();
}
#[test]
fn syntax_link_and_type_failures() {
    for source in [
        r#"import "a" with {type:"json","t\u0079pe":"json"}"#,
        r#"import "a" with {kind:"json"}"#,
        r#"import "a" with {type:"JSON"}"#,
    ] {
        assert!(parser::parse_module(&source.encode_utf16().collect::<Vec<_>>()).is_err());
    }
    for ty in ["css", "webassembly"] {
        let main = format!("import 'a' with {{type:'{ty}'}}");
        assert!(matches!(
            modules::link(
                "main",
                &HashMap::from([("main", main.as_str()), ("a", "42")])
            ),
            Err(Error::UnsupportedRequest { .. })
        ));
    }
    for bad in ["throw 3", "{a:42}", "[1,]", "true false", "// hi\n42"] {
        let files = HashMap::from([("main", "import 'a' with {type:'json'}"), ("a", bad)]);
        assert!(matches!(modules::link("main",&files),Err(Error::Json{module,..}) if module=="a"));
    }
    let files = HashMap::from([
        ("main", "import {x} from 'a' with {type:'json'}"),
        ("a", r#"{"x":42}"#),
    ]);
    assert!(matches!(modules::link("main",&files),Err(Error::MissingExport{name,..}) if name=="x"));
}
#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_static_types() {
    native(1, STATIC);
    native(2, TYPES);
}
