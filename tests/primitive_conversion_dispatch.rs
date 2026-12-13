// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::compiler::compile;
use std::process::Command;

const SCRIPT: &str = include_str!("primitive_conversion_dispatch.js");
const EXPECTED: &str = "joined joined get join|true|get join|true
1,2 [object Array]
5 get string|call string|value
7 7 get bits|bits|get value|value|get value|value
true number
1,2 1,2 [object Uint8Array] 1,2 1,2
42 42 42 get join|join|get join|join|get join|join
5 5 5 51
[object custom] [object custom] tag|tag
true
255 77 true false
3 get|arg|call
aa!
";

fn output() -> String {
    let script = compile(&SCRIPT.encode_utf16().collect::<Vec<_>>()).unwrap();
    let mut text = String::new();
    script
        .execute_value_with_output(500_000, |args| {
            for (i, arg) in args.iter().enumerate() {
                if i != 0 {
                    text.push(' ');
                }
                text.push_str(&arg.try_display(512).unwrap());
            }
            text.push('\n');
        })
        .unwrap();
    text
}

#[test]
fn conversions_observe_lookup_order() {
    assert_eq!(output(), EXPECTED);
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn conversion_order_matches_native() {
    let native = Command::new(std::env::var_os("NATIVE_JSC").expect("set bounded NATIVE_JSC"))
        .args(["-e", SCRIPT])
        .output()
        .unwrap();
    assert!(
        native.status.success() && native.stderr.is_empty(),
        "{native:?}"
    );
    assert_eq!(output().as_bytes(), native.stdout);
}
