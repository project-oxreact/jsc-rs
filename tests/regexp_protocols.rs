// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::{compiler::compile, interpreter::Error};
use std::process::Command;

const CASES: &[(&str, &str)] = &[
    (
        include_str!("regexp_protocols/match_all_subclass.js"),
        include_str!("regexp_protocols/match_all_subclass.txt"),
    ),
    (
        include_str!("regexp_protocols/match_all_lifetime.js"),
        include_str!("regexp_protocols/match_all_lifetime.txt"),
    ),
    (
        include_str!("regexp_protocols/match_all_species.js"),
        include_str!("regexp_protocols/match_all_species.txt"),
    ),
    (
        include_str!("regexp_protocols/match_all.js"),
        include_str!("regexp_protocols/match_all.txt"),
    ),
    (
        include_str!("regexp_protocols/match_all_next.js"),
        include_str!("regexp_protocols/match_all_next.txt"),
    ),
    (
        include_str!("regexp_protocols/edges.js"),
        include_str!("regexp_protocols/edges.txt"),
    ),
    (
        include_str!("regexp_protocols/split.js"),
        include_str!("regexp_protocols/split.txt"),
    ),
    (
        include_str!("regexp_protocols/match.js"),
        include_str!("regexp_protocols/match.txt"),
    ),
    (
        include_str!("regexp_protocols/search.js"),
        include_str!("regexp_protocols/search.txt"),
    ),
];

fn run(source: &str, budget: usize) -> Result<String, Error> {
    let program = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    let mut output = String::new();
    program.execute_value_with_output(budget, |args| {
        for (i, v) in args.iter().enumerate() {
            if i != 0 {
                output.push(' ');
            }
            output.push_str(&v.try_display(1024).unwrap());
        }
        output.push('\n');
    })?;
    Ok(output)
}

#[test]
fn protocol_transcripts() {
    for &(source, expected) in CASES {
        assert_eq!(
            run(source, 500_000).unwrap_or_else(|e| panic!("{source}: {e:?}")),
            expected,
            "{source}"
        );
    }
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn protocols_match_native() {
    for &(source, expected) in CASES {
        let native = Command::new(std::env::var_os("NATIVE_JSC").expect("set bounded NATIVE_JSC"))
            .args(["-e", source])
            .output()
            .unwrap();
        assert!(
            native.status.success() && native.stderr.is_empty(),
            "{native:?}"
        );
        assert_eq!(native.stdout, expected.as_bytes());
        assert_eq!(run(source, 500_000).unwrap().as_bytes(), native.stdout);
    }
}

#[test]
fn repeated_exec_uses_the_callers_budget() {
    let source = "let n=0,r={flags:'g',exec(){return ++n < 32 ? ['x'] : null}};print(RegExp.prototype[Symbol.match].call(r,'a').length)";
    assert!(matches!(run(source, 450), Err(Error::BudgetExceeded(_))));
    assert_eq!(run(source, 500_000).unwrap(), "31\n");
}

#[test]
fn capture_iteration_uses_the_callers_budget() {
    let source = r#"
        function Species() {
            return { exec() { this.lastIndex = 1; return { length: 128 }; } };
        }
        let r = /a/;
        r.constructor = { [Symbol.species]: Species };
        print('a'.split(r).length);
    "#;
    assert!(matches!(run(source, 900), Err(Error::BudgetExceeded(_))));
    assert_eq!(run(source, 500_000).unwrap(), "129\n");
}

#[test]
fn native_empty_matches_still_charge_each_iteration() {
    let source = "print('a'.repeat(512).match(/(?:)/g).length)";
    assert!(matches!(run(source, 1200), Err(Error::BudgetExceeded(_))));
    assert_eq!(run(source, 25_000).unwrap(), "513\n");
}

#[test]
fn match_all_next_and_species_share_the_callers_budget() {
    let source = r#"
        let calls = 0;
        function Species() {
            return { exec() { return ++calls <= 32 ? ['x'] : null; } };
        }
        let r = /x/g;
        r.constructor = { [Symbol.species]: Species };
        let it = 'x'.matchAll(r);
        print(calls);
        for (let i = 0; i < 33; ++i) it.next();
        print(calls);
    "#;
    assert!(matches!(run(source, 1500), Err(Error::BudgetExceeded(_))));
    assert_eq!(run(source, 100_000).unwrap(), "0\n33\n");
    let native = "let it = 'x'.repeat(256).matchAll(/x/g); for(let i=0;i<256;++i)it.next();print(it.next().done)";
    assert!(matches!(run(native, 1500), Err(Error::BudgetExceeded(_))));
    assert_eq!(run(native, 100_000).unwrap(), "true\n");
}
