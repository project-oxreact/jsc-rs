// SPDX-License-Identifier: BSD-3-Clause
//! `JSON.parse` where the parser shares names and strings within one parse.
//! The golden file is the pinned native shell's output.

use jsc_rs::compiler::compile;

#[test]
fn parsing_prints_what_the_native_shell_printed() {
    let source: Vec<u16> = include_str!("parity2_09_json/corpus.js")
        .encode_utf16()
        .collect();
    let mut out = Vec::new();
    compile(&source)
        .unwrap()
        .execute_value_with_output(100_000_000, |args| {
            let words: Vec<_> = args.iter().map(ToString::to_string).collect();
            out.push(words.join(" "));
        })
        .unwrap();
    let want = include_str!("parity2_09_json/corpus.golden");
    assert_eq!(out, want.lines().collect::<Vec<_>>());
}
