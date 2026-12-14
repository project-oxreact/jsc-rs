// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::parser::{parse, parse_module};
use std::{env, process::Command};

fn check(source: &str, expected: &str) {
    for shell in [
        Some(env!("CARGO_BIN_EXE_jsc").into()),
        env::var_os("NATIVE_JSC"),
    ]
    .into_iter()
    .flatten()
    {
        let output = Command::new(&shell).args(["-e", source]).output().unwrap();
        assert!(
            output.status.success() && output.stderr.is_empty(),
            "{shell:?} {source}: {output:?}"
        );
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            format!("{expected}\n"),
            "{shell:?} {source}"
        );
    }
}

fn early_error(source: &str, token: &str, module: bool) {
    let input: Vec<_> = source.encode_utf16().collect();
    let err = if module {
        parse_module(&input).err()
    } else {
        parse(&input).err()
    }
    .expect(source);
    assert_eq!(
        err.span.start.offset,
        source[..source.rfind(token).unwrap()]
            .encode_utf16()
            .count(),
        "{source}: {err}"
    );
}

#[test]
fn contextual_labels() {
    check(
        r"var i=0; aw\u0061it: y\u0069eld: while (++i<4) {if (i==1) continue yield; break await} print(i)",
        "2",
    );
    check(
        r"'use strict'; await: {break aw\u0061it; print('bad')} print('ok')",
        "ok",
    );
    check(
        r"let: {break let} function f(){yield: {break yield} return 1} print(f())",
        "1",
    );
    for (src, token) in [
        ("'use strict'; yield: 1", "yield"),
        (r"function* g(){ y\u0069eld: 1 }", r"y\u0069eld"),
        ("async function f(){ await: 1 }", "await"),
        (r"class C { static { aw\u0061it: 1 } }", r"aw\u0061it"),
    ] {
        early_error(src, token, false);
    }
    early_error("await: 1", "await", true);
    early_error(r"function f(){aw\u0061it: 1}", r"aw\u0061it", true);
}
