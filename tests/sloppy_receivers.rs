// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::{compiler, interpreter::Error};
use std::process::Command;

type Case = (&'static str, &'static str);

const CALLS: &[Case] = &[
    (
        include_str!("sloppy_receivers/calls.js"),
        "number object true true true true true true\nstring object true true true true true true\nboolean object true true true true true true\nbigint object true true true true true true\nsymbol object true true true true true true\ntrue true\n",
    ),
    (
        include_str!("sloppy_receivers/realms.js"),
        "number true true true\nstring true true true\nboolean true true true\nbigint true true true\nsymbol true true true\ntrue true\ntrue\n",
    ),
    (
        include_str!("sloppy_receivers/proxy.js"),
        "trap number\ntrap number\n2 true\n2 object true\ntrue\nobject number number\n",
    ),
    (
        include_str!("sloppy_receivers/captures.js"),
        "true true true object\nobject\ntrue\nasync object true\n",
    ),
    (
        include_str!("sloppy_receivers/resume.js"),
        "true true\ntrue\ntrue true\ntrue\n",
    ),
    (
        include_str!("sloppy_receivers/callbacks.js"),
        "string\ntrue\nobject 4\nobject 3\ntrue true\nfalse\ntrue\n",
    ),
    (
        include_str!("sloppy_receivers/defaults.js"),
        "object true true\nobject\nobject\nobject\nobject\n",
    ),
    (
        include_str!("sloppy_receivers/reflect.js"),
        "true true\ntrue\nobject hi\ntrue object 2\n",
    ),
    (
        include_str!("sloppy_receivers/accessors.js"),
        "number true true true true true true true\nnumber true true true true true true true\nstring true true true true true true true\nstring true true true true true true true\nboolean true true true true true true true\nboolean true true true true true true true\nbigint true true true true true true true\nbigint true true true true true true true\nsymbol true true true true true true true\nsymbol true true true true true true true\n",
    ),
    (
        include_str!("sloppy_receivers/strict_accessors.js"),
        "number true true true\nstring true true true\nboolean true true true\nbigint true true true\nsymbol true true true\nsetter ab 1\nsetter  2\nsetter ab 3\ntrue 1\n",
    ),
    (
        include_str!("sloppy_receivers/accessor_calls.js"),
        "true\ntrue true\ntrap number\ntrue true 7\ntrue\ntrue false true\n",
    ),
];

fn execute(script: &str, budget: usize) -> Result<String, Error> {
    let compiled = compiler::compile(&script.encode_utf16().collect::<Vec<_>>()).unwrap();
    let mut out = String::new();
    compiled.execute_value_with_output(budget, |args| {
        for (i, arg) in args.iter().enumerate() {
            if i > 0 {
                out.push(' ')
            }
            out.push_str(&arg.try_display(1024).unwrap());
        }
        out.push('\n');
    })?;
    Ok(out)
}

fn verify(cases: &[Case], live: bool) {
    for &(source, expected) in cases {
        let rust = execute(source, 1_000_000).unwrap_or_else(|e| panic!("{source}: {e:?}"));
        assert_eq!(rust, expected, "{source}");
        if live {
            let native =
                Command::new(std::env::var_os("NATIVE_JSC").expect("set bounded NATIVE_JSC"))
                    .args(["-e", source])
                    .output()
                    .unwrap();
            assert!(
                native.status.success() && native.stderr.is_empty(),
                "{native:?}"
            );
            assert_eq!(rust, String::from_utf8(native.stdout).unwrap(), "{source}");
        }
    }
}

#[test]
fn call_paths() {
    verify(CALLS, false);
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_call_paths() {
    verify(CALLS, true);
}

#[test]
fn indexed_receiver_work_shares_the_vm_budget() {
    let body = r#"function f(){return this}let x='a'.repeat(1024); try{print(f.call(x).length)}catch(e){print('caught')}"#;
    assert!(matches!(execute(body, 512), Err(Error::BudgetExceeded(_))));
    assert_eq!(execute(body, 5000).unwrap(), "1024\n");
    let strict =
        r#"function f(){'use strict';return this}let x='a'.repeat(1024);print(f.call(x)===x)"#;
    assert_eq!(execute(strict, 512).unwrap(), "true\n");
}
