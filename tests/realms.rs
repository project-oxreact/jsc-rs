// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::{
    compiler::{Script, compile},
    interpreter::Error,
};
use std::process::Command;

const CASES: &[(&str, &str)] = &[
    ("let a=createGlobalObject(), b=a.createGlobalObject();
      print(typeof createGlobalObject,createGlobalObject.length,a!==b,a!==globalThis,a.globalThis===a,b.globalThis===b);
      a.x=42; b.y=a; gc();print(b.y===a,b.y.x,b.x,globalThis.x,a.Array!==Array,a.Array!==b.Array)",
     "function 0 true true true true\ntrue 42 undefined undefined true true"),
    ("const make=globalThis.createGlobalObject;const a=make();print(make===createGlobalObject,typeof a.eval);
      try{new createGlobalObject()}catch(e){print(e.name)}", "true function\nTypeError"),
];

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"))
}

fn output(source: &str) -> String {
    let mut lines = vec![];
    script(source)
        .execute_value_with_output(100_000, |args| {
            lines.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        })
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"));
    lines.join("\n")
}

#[test]
fn realm_cases() {
    for &(source, expected) in CASES {
        assert_eq!(output(source), expected, "{source}");
    }
}

#[test]
fn creation_is_bounded() {
    assert!(matches!(
        script("createGlobalObject()").execute_value(100),
        Err(Error::BudgetExceeded(_))
    ));
    assert!(matches!(
        script("for(let i=0;i<32;i++)createGlobalObject()").execute_value(100_000),
        Err(Error::Unsupported {
            opcode: "shell global limit",
            ..
        })
    ));
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and timeout"]
fn native_realms() {
    let shell = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to the bounded JSC wrapper");
    for &(source, _) in CASES {
        let native = Command::new("timeout")
            .arg("15s")
            .arg(&shell)
            .arg("-e")
            .arg(source)
            .output()
            .unwrap();
        assert!(native.status.success(), "{source} {native:?}");
        assert_eq!(
            String::from_utf8(native.stdout).unwrap().trim_end(),
            output(source),
            "{source}"
        );
    }
}
