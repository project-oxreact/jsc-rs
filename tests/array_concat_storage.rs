// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::compiler::{Script, compile};
use jsc_rs::values::ValueBits as Word;

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

#[test]
fn large_dense_concat_preserves_length_and_edges() {
    let code = script(
        r"
        function make(n) {
            const a = [];
            for (let i = 0; i < n; i++) a.push(i | 0);
            return a;
        }
        noInline(make);
        const a = make(60000);
        const b = make(60000);
        let ok = true;
        for (let i = 0; i < 20; i++) {
            const r = a.concat(b);
            if (r.length !== 120000 || r[0] !== 0 || r[59999] !== 59999 ||
                r[60000] !== 0 || r[119999] !== 59999)
                ok = false;
        }
        ok
        ",
    );
    assert_eq!(code.execute(10_000_000), Ok(Word::TRUE));
}

#[test]
fn concat_preserves_holes_scalars_and_nested_array_lengths() {
    let code = script(
        r"
        const a = [];
        a.length = 3;
        a[1] = 2;
        const r = a.concat([3,,4], 9, [5]);
        r.length === 8 &&
            !(0 in r) && r[1] === 2 && !(2 in r) &&
            r[3] === 3 && !(4 in r) && r[5] === 4 &&
            r[6] === 9 && r[7] === 5
        ",
    );
    assert_eq!(code.execute(10_000), Ok(Word::TRUE));
}

#[test]
fn concat_of_a_large_sparse_array_keeps_holes_and_length() {
    let code = script(
        r"
        const a = [];
        a.length = 1000000;
        a[999999] = 7;
        const r = a.concat([8]);
        r.length === 1000001 && r[999999] === 7 && r[1000000] === 8 &&
            !(0 in r) && !(500000 in r)
        ",
    );
    assert_eq!(code.execute(10_000), Ok(Word::TRUE));
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn native_concat_dense_and_sparse_edges() {
    use std::process::Command;

    let native = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the pinned jsc shell");
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = std::path::PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");

    let source = r#"
        function make(n) {
            const a = [];
            for (let i = 0; i < n; i++) a.push(i | 0);
            return a;
        }
        const a = make(60000), b = make(30000);
        const r = a.concat(b);
        print(r.length, r[0], r[59999], r[60000], r[89999]);
        const h = [];
        h.length = 3;
        h[1] = 2;
        const q = h.concat([3,,4], 9, [5]);
        print(q.length, 0 in q, q[1], 2 in q, q[3], 4 in q, q[5], q[6], q[7]);
        const s = [];
        s.length = 1000000;
        s[999999] = 7;
        const t = s.concat([8]);
        print(t.length, t[999999], t[1000000], 0 in t, 500000 in t);
    "#;

    let run = |binary: &std::ffi::OsStr, native: bool| {
        let mut command = Command::new("timeout");
        command.arg("30s").arg(binary);
        if native {
            command.env("LD_LIBRARY_PATH", &lib);
        }
        command
            .arg("-e")
            .arg(source)
            .output()
            .expect("run array concat shell")
    };
    let expected = run(&native, true);
    let actual = run(env!("CARGO_BIN_EXE_jsc").as_ref(), false);
    assert!(
        expected.status.success() && expected.stderr.is_empty(),
        "native: {:?} {}",
        expected.status,
        String::from_utf8_lossy(&expected.stderr)
    );
    assert!(
        actual.status.success() && actual.stderr.is_empty(),
        "rust: {:?} {}",
        actual.status,
        String::from_utf8_lossy(&actual.stderr)
    );
    assert_eq!(
        String::from_utf8(actual.stdout).unwrap(),
        String::from_utf8(expected.stdout).unwrap()
    );
}
