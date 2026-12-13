// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::compiler::compile;

fn run(source: &str) -> String {
    let code = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    let value = code.execute_value(500_000).unwrap();
    String::from_utf16(value.as_utf16().unwrap()).unwrap()
}

#[test]
fn declarations_retain_names_lengths_and_utf16_source() {
    assert_eq!(
        run(
            "function C(a, b = 1, ...tail) { /* 🦀 */ return a; } [C.name,C.length,String(C)].join('|')"
        ),
        "C|1|function C(a, b = 1, ...tail) { /* 🦀 */ return a; }"
    );
    assert_eq!(
        run(
            "function outer(){ function Inner(a,b){} return Inner; } let f=outer();gc(); [f.name,f.length,String(f)].join('|')"
        ),
        "Inner|2|function Inner(a,b){}"
    );
    assert_eq!(run("let f = (n) => n * 2; String(f)"), "(n) => n * 2");
}

#[test]
fn distinct_sources_survive_nested_evaluation() {
    assert_eq!(
        run(
            "let a = eval('(function alpha() { return 42; })'); let b = eval('x => x'); gc(); [String(a),String(b)].join('|')"
        ),
        "function alpha() { return 42; }|x => x"
    );
}
