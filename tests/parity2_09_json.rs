// SPDX-License-Identifier: BSD-3-Clause
//! `JSON.parse` where the parser shares names, strings and layouts. Each golden
//! file is the pinned native shell's output for its script.

use jsc_rs::compiler::compile;

fn prints(source: &str, want: &str) {
    let source: Vec<u16> = source.encode_utf16().collect();
    let mut out = Vec::new();
    compile(&source)
        .unwrap()
        .execute_value_with_output(100_000_000, |args| {
            let words: Vec<_> = args.iter().map(ToString::to_string).collect();
            out.push(words.join(" "));
        })
        .unwrap();
    assert_eq!(out, want.lines().collect::<Vec<_>>());
}

#[test]
fn parsing_prints_what_the_native_shell_printed() {
    prints(
        include_str!("parity2_09_json/corpus.js"),
        include_str!("parity2_09_json/corpus.golden"),
    );
}

#[test]
fn materialized_values_match_the_native_shell() {
    prints(
        include_str!("parity2_09_json/materialize.js"),
        include_str!("parity2_09_json/materialize.golden"),
    );
}
