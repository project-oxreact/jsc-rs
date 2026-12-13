// SPDX-License-Identifier: BSD-3-Clause
//! `Uint8Array.prototype.toBase64` in compiled scripts: the standard and
//! URL-safe alphabets, `omitPadding`, invalid options, offset views and
//! detached/out-of-bounds receivers, with the pinned errors. The live tests
//! compare the real shell with the pinned native one.
//!
//! ```text
//! NATIVE_JSC=<path to jsc> WEBKIT_RELEASE=<release dir> WEBKIT_SOURCE=<WebKit source> \
//!     cargo test --test uint8_base64 -- --include-ignored
//! ```

use jsc_rs::compiler::{Error as CompileError, Script, compile};
use jsc_rs::interpreter::Error;
use std::process::Command;

/// RFC 4648 vectors, both alphabets, padding on and off, and an empty view.
const VECTORS: &str = r#"function attempt(f) { try { print(f()) } catch (e) { print(e.name + ': ' + e.message) } }
attempt(() => new Uint8Array(0).toBase64());
attempt(() => new Uint8Array([0x66]).toBase64());
attempt(() => new Uint8Array([0x66, 0x6f]).toBase64());
attempt(() => new Uint8Array([0x66, 0x6f, 0x6f]).toBase64());
attempt(() => new Uint8Array([0x66, 0x6f, 0x6f, 0x62]).toBase64());
attempt(() => new Uint8Array([0x66, 0x6f, 0x6f, 0x62, 0x61]).toBase64());
attempt(() => new Uint8Array([0x66, 0x6f, 0x6f, 0x62, 0x61, 0x72]).toBase64());
attempt(() => new Uint8Array([0x66]).toBase64({omitPadding: true}));
attempt(() => new Uint8Array([0x66, 0x6f]).toBase64({omitPadding: true}));
attempt(() => new Uint8Array([0xfb, 0xff, 0xbe]).toBase64());
attempt(() => new Uint8Array([0xfb, 0xff, 0xbe]).toBase64({alphabet: "base64url"}));
attempt(() => new Uint8Array([0xfb, 0xff]).toBase64({alphabet: "base64url"}));
attempt(() => new Uint8Array([0xfb, 0xff, 0xbe]).toBase64({alphabet: "base64url", omitPadding: true}));
attempt(() => new Uint8Array([0x66, 0x6f, 0x6f]).toBase64({alphabet: "base64", omitPadding: false}));
attempt(() => { var a = new Uint8Array(256); for (var i = 0; i < 256; ++i) a[i] = i; return [a.toBase64().length, a.toBase64({alphabet: "base64url"}).length, a.toBase64({omitPadding: true}).length].join(',') });
attempt(() => { var a = new Uint8Array(256); for (var i = 0; i < 256; ++i) a[i] = i; return a.toBase64() === "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8gISIjJCUmJygpKissLS4vMDEyMzQ1Njc4OTo7PD0+P0BBQkNERUZHSElKS0xNTk9QUVJTVFVWV1hZWltcXV5fYGFiY2RlZmdoaWprbG1ub3BxcnN0dXZ3eHl6e3x9fn+AgYKDhIWGh4iJiouMjY6PkJGSk5SVlpeYmZqbnJ2en6ChoqOkpaanqKmqq6ytrq+wsbKztLW2t7i5uru8vb6/wMHCw8TFxsfIycrLzM3Oz9DR0tPU1dbX2Nna29zd3t/g4eLj5OXm5+jp6uvs7e7v8PHy8/T19vf4+fr7/P3+/w==" });
attempt(() => typeof new Uint8Array(1).toBase64());"#;

/// Options handling: undefined, non-object, bad alphabet (type and value), and
/// the order of the checks against a detached receiver.
const OPTIONS: &str = r#"function attempt(f) { try { print(f()) } catch (e) { print(e.name + ': ' + e.message) } }
attempt(() => new Uint8Array([77]).toBase64(undefined));
attempt(() => new Uint8Array([77]).toBase64());
attempt(() => new Uint8Array([77]).toBase64(null));
attempt(() => new Uint8Array([77]).toBase64(5));
attempt(() => new Uint8Array([77]).toBase64("base64"));
attempt(() => new Uint8Array([77]).toBase64(true));
attempt(() => new Uint8Array([77]).toBase64(["x"]));
attempt(() => new Uint8Array([77]).toBase64(function () {}));
attempt(() => new Uint8Array([77]).toBase64({alphabet: "hex"}));
attempt(() => new Uint8Array([77]).toBase64({alphabet: 5}));
attempt(() => new Uint8Array([77]).toBase64({alphabet: "Base64"}));
attempt(() => new Uint8Array([77]).toBase64({alphabet: ""}));
attempt(() => new Uint8Array([251, 255, 190]).toBase64({alphabet: {toString: function () { return "base64url" }}}));
attempt(() => new Uint8Array([77]).toBase64({omitPadding: 1}));
attempt(() => new Uint8Array([77]).toBase64({omitPadding: 0}));
attempt(() => new Uint8Array([77]).toBase64({omitPadding: "x"}));
attempt(() => new Uint8Array([77]).toBase64({foo: 1, alphabet: "base64"}));
attempt(() => new Uint8Array([77]).toBase64({}, 1, 2));
attempt(() => { var b = new ArrayBuffer(8, {maxByteLength: 8}); var a = new Uint8Array(b, 4, 4); b.resize(2); return a.toBase64({alphabet: "bad"}) });
attempt(() => { var b = new ArrayBuffer(8, {maxByteLength: 8}); var a = new Uint8Array(b, 4, 4); b.resize(2); return a.toBase64(undefined) });
attempt(() => { var b = new ArrayBuffer(8, {maxByteLength: 8}); var a = new Uint8Array(b, 4, 4); b.resize(2); return a.toBase64() });"#;

/// Offset views, auto-length tracking and receivers that are not a Uint8Array.
const VIEWS: &str = r#"function attempt(f) { try { print(f()) } catch (e) { print(e.name + ': ' + e.message) } }
attempt(() => { var b = new ArrayBuffer(8); var a = new Uint8Array(b, 2, 3); a.set([77, 97, 110]); return a.toBase64() + ',' + a.byteOffset });
attempt(() => { var b = new ArrayBuffer(8); var a = new Uint8Array(b, 2, 3); a.set([77, 97, 110]); return new Uint8Array(b).toBase64() });
attempt(() => { var b = new ArrayBuffer(4, {maxByteLength: 16}); var a = new Uint8Array(b, 1); a[0] = 77; b.resize(3); return a.toBase64() + ',' + a.length });
attempt(() => { var b = new ArrayBuffer(8, {maxByteLength: 8}); var f = new Uint8Array(b, 4, 4); b.resize(2); return f.toBase64() });
attempt(() => new Uint16Array(2).toBase64());
attempt(() => new Int8Array(2).toBase64());
attempt(() => new Uint8ClampedArray(2).toBase64());
attempt(() => new DataView(new ArrayBuffer(2)).toBase64());
attempt(() => new ArrayBuffer(2).toBase64());
attempt(() => (5).toBase64());
attempt(() => "ab".toBase64());
attempt(() => [].toBase64());
attempt(() => ({}).toBase64());
attempt(() => undefined.toBase64());
attempt(() => { var a = new Uint8Array(2); return a.zzz === undefined && "toBase64" in new Uint16Array(2) === false && "toBase64" in a });
attempt(() => { let a = new BigInt64Array(1); try { a.toBase64() } catch (e) { return e.name } });
attempt(() => { let a = new BigUint64Array(1); try { a.toBase64() } catch (e) { return e.name } });
attempt(() => { var a = new Uint8Array(2); a.toBase64 = function () { return "shadow" }; return a.toBase64() });
attempt(() => { var a = new Uint8Array([77]); return a.toBase64?.() });"#;

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

/// The lines `print` produced, with the arguments joined by spaces.
fn lines(source: &str) -> Vec<String> {
    let mut out = Vec::new();
    script(source)
        .execute_value_with_output(100_000_000, |args| {
            out.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        })
        .unwrap();
    out
}

#[test]
fn rfc_4648_vectors_match_the_pinned_shell() {
    assert_eq!(
        lines(VECTORS),
        [
            "",
            "Zg==",
            "Zm8=",
            "Zm9v",
            "Zm9vYg==",
            "Zm9vYmE=",
            "Zm9vYmFy",
            "Zg",
            "Zm8",
            "+/++",
            "-_--",
            "-_8=",
            "-_--",
            "Zm9v",
            "344,344,342",
            "true",
            "string",
        ]
    );
}

#[test]
fn options_are_checked_in_the_pinned_order() {
    assert_eq!(
        lines(OPTIONS),
        [
            "TQ==",
            "TQ==",
            "TypeError: Uint8Array.prototype.toBase64 requires that options be an object",
            "TypeError: Uint8Array.prototype.toBase64 requires that options be an object",
            "TypeError: Uint8Array.prototype.toBase64 requires that options be an object",
            "TypeError: Uint8Array.prototype.toBase64 requires that options be an object",
            "TQ==",
            "TQ==",
            "TypeError: Uint8Array.prototype.toBase64 requires that alphabet be \"base64\" or \"base64url\"",
            "TypeError: Uint8Array.prototype.toBase64 requires that alphabet be \"base64\" or \"base64url\"",
            "TypeError: Uint8Array.prototype.toBase64 requires that alphabet be \"base64\" or \"base64url\"",
            "TypeError: Uint8Array.prototype.toBase64 requires that alphabet be \"base64\" or \"base64url\"",
            "TypeError: Uint8Array.prototype.toBase64 requires that alphabet be \"base64\" or \"base64url\"",
            "TQ",
            "TQ==",
            "TQ",
            "TQ==",
            "TQ==",
            "TypeError: Uint8Array.prototype.toBase64 requires that alphabet be \"base64\" or \"base64url\"",
            "TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds",
            "TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds",
        ]
    );
}

#[test]
fn offset_views_and_wrong_receivers_follow_the_native_shell() {
    assert_eq!(
        lines(VIEWS),
        [
            "TWFu,2",
            "AABNYW4AAAA=",
            "TQA=,2",
            "TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds",
            "TypeError: new Uint16Array(2).toBase64 is not a function. (In 'new Uint16Array(2).toBase64()', 'new Uint16Array(2).toBase64' is undefined)",
            "TypeError: new Int8Array(2).toBase64 is not a function. (In 'new Int8Array(2).toBase64()', 'new Int8Array(2).toBase64' is undefined)",
            "TypeError: new Uint8ClampedArray(2).toBase64 is not a function. (In 'new Uint8ClampedArray(2).toBase64()', 'new Uint8ClampedArray(2).toBase64' is undefined)",
            "TypeError: new DataView(new ArrayBuffer(2)).toBase64 is not a function. (In 'new DataView(new ArrayBuffer(2)).toBase64()', 'new DataView(new ArrayBuffer(2)).toBase64' is undefined)",
            "TypeError: new ArrayBuffer(2).toBase64 is not a function. (In 'new ArrayBuffer(2).toBase64()', 'new ArrayBuffer(2).toBase64' is undefined)",
            "TypeError: (5).toBase64 is not a function. (In '(5).toBase64()', '(5).toBase64' is undefined)",
            "TypeError: \"ab\".toBase64 is not a function. (In '\"ab\".toBase64()', '\"ab\".toBase64' is undefined)",
            "TypeError: [].toBase64 is not a function. (In '[].toBase64()', '[].toBase64' is undefined)",
            "TypeError: ({}).toBase64 is not a function. (In '({}).toBase64()', '({}).toBase64' is undefined)",
            "TypeError: undefined is not an object (evaluating 'undefined.toBase64')",
            "true",
            "TypeError",
            "TypeError",
            "shadow",
            "TQ==",
        ]
    );
}

const OTHER_VIEW: &str = "let a = new Uint16Array(2); print(a.toBase64); print('toBase64' in a)";

#[test]
fn other_views_do_not_inherit_the_uint8_method() {
    assert_eq!(lines(OTHER_VIEW), ["undefined", "false"]);
}

/// Reading the method as a value, or a getter in the options object, needs a
/// script call this engine refuses, never a stand-in.
#[test]
fn unsupported_paths_fail_explicitly() {
    for source in [
        "new Uint8Array(2).toBase64",
        "var a = new Uint8Array(2); var m = a.toBase64; m()",
        "new Uint8Array(2).toBase64({get alphabet() { return 'base64' }})",
        "new Uint8Array(2).toBase64({get omitPadding() { return true }})",
    ] {
        match compile(&source.encode_utf16().collect::<Vec<_>>()) {
            Err(CompileError::Unsupported { .. } | CompileError::Binding { .. }) => {}
            Err(other) => panic!("{source}: {other:?}"),
            Ok(program) => {
                let result = program.execute_value(10_000);
                assert!(
                    matches!(result, Err(Error::Unsupported { .. })),
                    "{source}: {result:?}"
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------------------
// Live comparison with the pinned native shell.
// ---------------------------------------------------------------------------------------

fn required(name: &str, value: Option<std::ffi::OsString>) -> std::ffi::OsString {
    value.unwrap_or_else(|| panic!("set {name} to run the live comparison"))
}

/// Run a program and return its output. The native shell needs its own libraries.
fn run_program(
    shell: &std::ffi::OsStr,
    library: Option<&std::path::Path>,
    file: &std::path::Path,
) -> String {
    let mut command = Command::new("timeout");
    command.arg("120s").arg(shell).arg(file);
    if let Some(library) = library {
        command.env("LD_LIBRARY_PATH", library);
    }
    let output = command.output().expect("run the shell");
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{}: {}",
        shell.to_string_lossy(),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("UTF-8 output")
}

/// Run `program` in both shells and return the output they agree on.
fn compare_with_native(name: &str, program: &str) -> String {
    let native = required("NATIVE_JSC", std::env::var_os("NATIVE_JSC"));
    let release = required("WEBKIT_RELEASE", std::env::var_os("WEBKIT_RELEASE"));
    let library = std::path::Path::new(&release).join("lib");
    let file =
        std::env::temp_dir().join(format!("jsc_rs_uint8_b64_{}_{name}.js", std::process::id()));
    std::fs::write(&file, program).expect("write the program");
    let expected = run_program(&native, Some(&library), &file);
    let actual = run_program(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &file);
    std::fs::remove_file(&file).expect("remove the program");
    assert_eq!(
        expected.lines().count(),
        actual.lines().count(),
        "{name}: line counts"
    );
    for (index, (want, got)) in expected.lines().zip(actual.lines()).enumerate() {
        assert_eq!(got, want, "{name}: output line {}", index + 1);
    }
    expected
}

/// The programs whose output the other tests spell out, so those expectations are the native
/// ones.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_programs() {
    compare_with_native("other_view", OTHER_VIEW);
    for (name, program) in [("vectors", VECTORS), ("options", OPTIONS), ("views", VIEWS)] {
        assert!(!compare_with_native(name, program).is_empty(), "{name}");
    }
}

/// A bounded generated sweep: pseudo-random byte arrays of bounded length encoded
/// with every option combination, compared line for line with the pinned shell.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_generated_sweep() {
    let program = r#"function attempt(f) { try { return '' + f() } catch (e) { return 'ERR:' + e.name } }
let seed = 987654321;
function next() { seed = (Math.imul(1103515245, seed) + 12345) >>> 0; return seed; }
let out = [];
for (let i = 0; i < 300; ++i) {
    let len = next() % 40;
    let a = new Uint8Array(len);
    for (let j = 0; j < len; ++j) a[j] = next() & 0xff;
    out.push(attempt(() => a.toBase64()));
    out.push(attempt(() => a.toBase64({alphabet: "base64url"})));
    out.push(attempt(() => a.toBase64({omitPadding: true})));
    out.push(attempt(() => a.toBase64({alphabet: "base64url", omitPadding: true})));
    // An offset view of a larger buffer.
    if (len > 0) {
        let b = new ArrayBuffer(len + 5);
        let v = new Uint8Array(b, 5, len);
        v.set(a);
        out.push(attempt(() => v.toBase64({alphabet: "base64url", omitPadding: true})));
    }
}
print(out.join('\n'));
"#;
    let expected = compare_with_native("sweep", program);
    let rows: Vec<&str> = expected.lines().collect();
    assert_eq!(rows.len(), 1500, "300 iterations, five encodings each");
    assert!(rows.iter().all(|row| !row.starts_with("ERR:")), "{rows:?}");
}
