// SPDX-License-Identifier: BSD-3-Clause
//! A call target may be any expression. Short-circuit and comma expressions
//! produce a function value that the ordinary call path must invoke, including
//! in the middle of an expression that feeds a conditional and an array.

use jsc_rs::compiler;

const SCRIPT: &str = r#"
const left = () => 2, right = () => 3, nil = null;
print((1 && left)(), (nil || right)(), (left, right)());
print((0 || left)() + (1 ? right : left)());
const add = (a, b) => a + b;
print((true && add)(4, 5), (false || add)(6, 7), (add, add)(8, 9));
"#;

#[test]
fn binary_expressions_are_call_targets() {
    let source: Vec<_> = SCRIPT.encode_utf16().collect();
    let script = compiler::compile(&source).unwrap();
    let mut log = Vec::new();
    script
        .execute_value_with_output(10_000, |args| {
            log.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        })
        .unwrap();
    assert_eq!(log, ["2 3 3", "5", "9 13 17"]);
}
