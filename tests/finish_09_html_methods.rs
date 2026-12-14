// SPDX-License-Identifier: BSD-3-Clause
//! Annex B `String.prototype` HTML methods. The expected lines are what the pinned native shell
//! printed for the same program.

use jsc_rs::compiler::compile;

fn lines(source: &str) -> Vec<String> {
    let mut out = Vec::new();
    compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap()
        .execute_value_with_output(10_000_000, |args| {
            let words: Vec<_> = args.iter().map(ToString::to_string).collect();
            out.push(words.join(" "));
        })
        .unwrap();
    out
}

const PROGRAM: &str = include_str!("finish_09_html_methods/corpus.js");
const GOLDEN: &str = include_str!("finish_09_html_methods/corpus.golden");

#[test]
fn wrappers_coerce_describe_and_escape_as_the_native_shell_does() {
    assert_eq!(lines(PROGRAM), GOLDEN.lines().collect::<Vec<_>>());
}
