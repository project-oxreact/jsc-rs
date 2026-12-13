// SPDX-License-Identifier: BSD-3-Clause
//! `Uint8Array.fromBase64` in compiled scripts: the standard and URL-safe
//! alphabets, padding, `lastChunkHandling` modes, invalid inputs and invalid
//! options, with the pinned errors. The live tests compare the real shell
//! with the pinned native one.
//!
//! ```text
//! NATIVE_JSC=<path to jsc> WEBKIT_RELEASE=<release dir> WEBKIT_SOURCE=<WebKit source> \
//!     cargo test --test uint8_from_base64 -- --include-ignored
//! ```

use jsc_rs::compiler::{Error as CompileError, Script, compile};
use jsc_rs::interpreter::Error;
use std::process::Command;

/// RFC 4648 vectors and both alphabets, read back through `toHex`.
const VECTORS: &str = r#"function attempt(f) { try { print(f()) } catch (e) { print(e.name + ': ' + e.message) } }
attempt(() => { const a = (Uint8Array.fromBase64)(""); return a.length + ',' + a.toHex() });
attempt(() => (Uint8Array.fromBase64)("Zg==").toHex());
attempt(() => (Uint8Array.fromBase64)("Zm8=").toHex());
attempt(() => (Uint8Array.fromBase64)("Zm9v").toHex());
attempt(() => (Uint8Array.fromBase64)("Zm9vYg==").toHex());
attempt(() => (Uint8Array.fromBase64)("Zm9vYmE=").toHex());
attempt(() => (Uint8Array.fromBase64)("Zm9vYmFy").toHex());
attempt(() => (Uint8Array.fromBase64)("-_--", {alphabet: "base64url"}).toHex());
attempt(() => (Uint8Array.fromBase64)("-_8=", {alphabet: "base64url"}).toHex());
attempt(() => (Uint8Array.fromBase64)("+/++").toHex());
attempt(() => (Uint8Array.fromBase64)("-_--"));
attempt(() => (Uint8Array.fromBase64)("+/++", {alphabet: "base64url"}));
attempt(() => { const s = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8gISIjJCUmJygpKissLS4vMDEyMzQ1Njc4OTo7PD0+P0BBQkNERUZHSElKS0xNTk9QUVJTVFVWV1hZWltcXV5fYGFiY2RlZmdoaWprbG1ub3BxcnN0dXZ3eHl6e3x9fn+AgYKDhIWGh4iJiouMjY6PkJGSk5SVlpeYmZqbnJ2en6ChoqOkpaanqKmqq6ytrq+wsbKztLW2t7i5uru8vb6/wMHCw8TFxsfIycrLzM3Oz9DR0tPU1dbX2Nna29zd3t/g4eLj5OXm5+jp6uvs7e7v8PHy8/T19vf4+fr7/P3+/w=="; const a = (Uint8Array.fromBase64)(s); let ok = a.length === 256; for (let i = 0; i < 256 && ok; ++i) ok = a[i] === i; return a.length + ',' + ok });
attempt(() => { const a = (Uint8Array.fromBase64)("TWFu"); return a.length + ',' + a.byteOffset + ',' + a.buffer.byteLength });"#;

/// Padding and `lastChunkHandling`: loose, strict, stop-before-partial, and
/// whitespace skipping in every mode.
const CHUNKS: &str = r#"function attempt(f) { try { print(f()) } catch (e) { print(e.name + ': ' + e.message) } }
attempt(() => (Uint8Array.fromBase64)("TQ==").toHex());
attempt(() => (Uint8Array.fromBase64)("TWE=").toHex());
attempt(() => (Uint8Array.fromBase64)("TWE").toHex());
attempt(() => (Uint8Array.fromBase64)("TQ").toHex());
attempt(() => (Uint8Array.fromBase64)("T"));
attempt(() => (Uint8Array.fromBase64)("TWFuT"));
attempt(() => (Uint8Array.fromBase64)("TQ==", {lastChunkHandling: "loose"}).toHex());
attempt(() => (Uint8Array.fromBase64)("TQ==", {lastChunkHandling: "strict"}).toHex());
attempt(() => (Uint8Array.fromBase64)("TWE=", {lastChunkHandling: "strict"}).toHex());
attempt(() => (Uint8Array.fromBase64)("TWFu", {lastChunkHandling: "strict"}).toHex());
attempt(() => (Uint8Array.fromBase64)(" TQ== ", {lastChunkHandling: "strict"}).toHex());
attempt(() => (Uint8Array.fromBase64)("T Q== ", {lastChunkHandling: "strict"}).toHex());
attempt(() => (Uint8Array.fromBase64)("TWE", {lastChunkHandling: "strict"}));
attempt(() => (Uint8Array.fromBase64)("TQ", {lastChunkHandling: "strict"}));
attempt(() => (Uint8Array.fromBase64)("TQ=", {lastChunkHandling: "strict"}));
attempt(() => (Uint8Array.fromBase64)("TWE==", {lastChunkHandling: "strict"}));
attempt(() => (Uint8Array.fromBase64)("TQ===", {lastChunkHandling: "strict"}));
attempt(() => (Uint8Array.fromBase64)("TWFuTWE", {lastChunkHandling: "stop-before-partial"}).toHex());
attempt(() => (Uint8Array.fromBase64)("T", {lastChunkHandling: "stop-before-partial"}).toHex());
attempt(() => (Uint8Array.fromBase64)("TQ==", {lastChunkHandling: "stop-before-partial"}).toHex());
attempt(() => (Uint8Array.fromBase64)(" T Q== ", {lastChunkHandling: "loose"}).toHex());
attempt(() => (Uint8Array.fromBase64)("T W F u", {lastChunkHandling: "stop-before-partial"}).toHex());
attempt(() => (Uint8Array.fromBase64)("TQ\n==").toHex());
attempt(() => (Uint8Array.fromBase64)("   ").length);
attempt(() => (Uint8Array.fromBase64)("   ", {lastChunkHandling: "strict"}).toHex());"#;

/// Invalid inputs and invalid options, in the pinned check order.
const INVALID: &str = r#"function attempt(f) { try { print(f()) } catch (e) { print(e.name + ': ' + e.message) } }
attempt(() => (Uint8Array.fromBase64)("TW!u"));
attempt(() => (Uint8Array.fromBase64)("TQĀ="));
attempt(() => (Uint8Array.fromBase64)("T=Fu"));
attempt(() => (Uint8Array.fromBase64)("T=Fu", {lastChunkHandling: "strict"}));
attempt(() => (Uint8Array.fromBase64)("TQ==TWFu"));
attempt(() => (Uint8Array.fromBase64)("===="));
attempt(() => (Uint8Array.fromBase64)(5));
attempt(() => (Uint8Array.fromBase64)({}));
attempt(() => (Uint8Array.fromBase64)());
attempt(() => (Uint8Array.fromBase64)(null));
attempt(() => (Uint8Array.fromBase64)("TQ==", null));
attempt(() => (Uint8Array.fromBase64)("TQ==", 5));
attempt(() => (Uint8Array.fromBase64)("TQ==", "base64"));
attempt(() => (Uint8Array.fromBase64)("TQ==", true));
attempt(() => (Uint8Array.fromBase64)("TQ==", {alphabet: "hex"}));
attempt(() => (Uint8Array.fromBase64)("TQ==", {alphabet: 5}));
attempt(() => (Uint8Array.fromBase64)("TQ==", {alphabet: "Base64"}));
attempt(() => (Uint8Array.fromBase64)("TQ==", {alphabet: ""}));
attempt(() => (Uint8Array.fromBase64)("-_--", {alphabet: {toString: function () { return "base64url" }}}));
attempt(() => (Uint8Array.fromBase64)("TQ==", {lastChunkHandling: "x"}));
attempt(() => (Uint8Array.fromBase64)("TQ==", {lastChunkHandling: 5}));
attempt(() => (Uint8Array.fromBase64)("TWE", {lastChunkHandling: {toString: function () { return "strict" }}}));
attempt(() => (Uint8Array.fromBase64)("TQ==", {lastChunkHandling: "x", alphabet: "bad"}));
attempt(() => (Uint8Array.fromBase64)("TQ==", {foo: 1}).toHex());
attempt(() => (Uint8Array.fromBase64)("TQ==", {}, 1).toHex());
attempt(() => (Uint8Array.fromBase64)("TQ==", {omitPadding: true}).toHex());"#;

/// Statics behavior: bound call, shadowed global, and reading the method value.
const STATIC: &str = r#"function attempt(f) { try { print(f()) } catch (e) { print(e.name + ': ' + e.message) } }
attempt(() => (Uint8Array.fromBase64)("TWFu").toHex());
attempt(() => { let Uint8Array = 1; return String(Uint8Array.fromBase64) });
attempt(() => { let Uint8Array = {fromBase64: function () { return 9 }}; return (Uint8Array.fromBase64)("TQ==") });"#;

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
            "0,",
            "66",
            "666f",
            "666f6f",
            "666f6f62",
            "666f6f6261",
            "666f6f626172",
            "fbffbe",
            "fbff",
            "fbffbe",
            "SyntaxError: Uint8Array.fromBase64 requires a valid base64 string",
            "SyntaxError: Uint8Array.fromBase64 requires a valid base64 string",
            "256,true",
            "3,0,3",
        ]
    );
}

#[test]
fn padding_and_last_chunk_handling_match_the_pinned_shell() {
    assert_eq!(
        lines(CHUNKS),
        [
            "4d",
            "4d61",
            "4d61",
            "4d",
            "SyntaxError: Uint8Array.fromBase64 requires a valid base64 string",
            "SyntaxError: Uint8Array.fromBase64 requires a valid base64 string",
            "4d",
            "4d",
            "4d61",
            "4d616e",
            "4d",
            "4d",
            "SyntaxError: Uint8Array.fromBase64 requires a valid base64 string",
            "SyntaxError: Uint8Array.fromBase64 requires a valid base64 string",
            "SyntaxError: Uint8Array.fromBase64 requires a valid base64 string",
            "SyntaxError: Uint8Array.fromBase64 requires a valid base64 string",
            "SyntaxError: Uint8Array.fromBase64 requires a valid base64 string",
            "4d616e",
            "",
            "4d",
            "4d",
            "4d616e",
            "4d",
            "0",
            "",
        ]
    );
}

#[test]
fn invalid_inputs_and_options_match_the_pinned_shell() {
    assert_eq!(
        lines(INVALID),
        [
            "SyntaxError: Uint8Array.fromBase64 requires a valid base64 string",
            "SyntaxError: Uint8Array.fromBase64 requires a valid base64 string",
            "SyntaxError: Uint8Array.fromBase64 requires a valid base64 string",
            "SyntaxError: Uint8Array.fromBase64 requires a valid base64 string",
            "SyntaxError: Uint8Array.fromBase64 requires a valid base64 string",
            "SyntaxError: Uint8Array.fromBase64 requires a valid base64 string",
            "TypeError: Uint8Array.fromBase64 requires a string",
            "TypeError: Uint8Array.fromBase64 requires a string",
            "TypeError: Uint8Array.fromBase64 requires a string",
            "TypeError: Uint8Array.fromBase64 requires a string",
            "TypeError: Uint8Array.fromBase64 requires that options be an object",
            "TypeError: Uint8Array.fromBase64 requires that options be an object",
            "TypeError: Uint8Array.fromBase64 requires that options be an object",
            "TypeError: Uint8Array.fromBase64 requires that options be an object",
            "TypeError: Uint8Array.fromBase64 requires that alphabet be \"base64\" or \"base64url\"",
            "TypeError: Uint8Array.fromBase64 requires that alphabet be \"base64\" or \"base64url\"",
            "TypeError: Uint8Array.fromBase64 requires that alphabet be \"base64\" or \"base64url\"",
            "TypeError: Uint8Array.fromBase64 requires that alphabet be \"base64\" or \"base64url\"",
            "TypeError: Uint8Array.fromBase64 requires that alphabet be \"base64\" or \"base64url\"",
            "TypeError: Uint8Array.fromBase64 requires that lastChunkHandling be \"loose\", \"strict\", or \"stop-before-partial\"",
            "TypeError: Uint8Array.fromBase64 requires that lastChunkHandling be \"loose\", \"strict\", or \"stop-before-partial\"",
            "TypeError: Uint8Array.fromBase64 requires that lastChunkHandling be \"loose\", \"strict\", or \"stop-before-partial\"",
            "TypeError: Uint8Array.fromBase64 requires that alphabet be \"base64\" or \"base64url\"",
            "4d",
            "4d",
            "4d",
        ]
    );
}

#[test]
fn static_behavior_matches_the_pinned_shell() {
    assert_eq!(lines(STATIC), ["4d616e", "undefined", "9"]);
}

/// Reading the static as a bare value is refused, never a stand-in; a getter
/// in the options object needs a script call and is refused too.
#[test]
fn unsupported_paths_fail_explicitly() {
    for source in [
        "Uint8Array.fromBase64",
        "var f = Uint8Array.fromBase64; f('TQ==')",
        "(Uint8Array.fromBase64)('TQ==', {get alphabet() { return 'base64' }})",
        "(Uint8Array.fromBase64)('TQ==', {get lastChunkHandling() { return 'loose' }})",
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
    let file = std::env::temp_dir().join(format!(
        "jsc_rs_uint8_from_b64_{}_{name}.js",
        std::process::id()
    ));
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
    for (name, program) in [
        ("vectors", VECTORS),
        ("chunks", CHUNKS),
        ("invalid", INVALID),
        ("static", STATIC),
    ] {
        assert!(!compare_with_native(name, program).is_empty(), "{name}");
    }
}

/// A bounded generated sweep: pseudo-random base64-ish strings of bounded
/// length over both alphabets and every `lastChunkHandling`, compared line for
/// line with the pinned shell, plus round-trips of random byte arrays.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_generated_sweep() {
    let program = r#"function attempt(f) { try { return '' + f() } catch (e) { return 'ERR:' + e.name } }
let seed = 24680;
function next() { seed = (Math.imul(1103515245, seed) + 12345) >>> 0; return seed; }
let out = [];
const alphabetChars = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/-_ =!";
for (let i = 0; i < 300; ++i) {
    let len = next() % 30;
    let s = '';
    for (let j = 0; j < len; ++j) s += alphabetChars[next() % alphabetChars.length];
    out.push(attempt(() => (Uint8Array.fromBase64)(s).toHex()));
    out.push(attempt(() => (Uint8Array.fromBase64)(s, {alphabet: "base64url"}).toHex()));
    out.push(attempt(() => (Uint8Array.fromBase64)(s, {lastChunkHandling: "strict"}).toHex()));
    out.push(attempt(() => (Uint8Array.fromBase64)(s, {lastChunkHandling: "stop-before-partial"}).toHex()));
}
// Round-trips of random byte arrays through both alphabets.
for (let i = 0; i < 60; ++i) {
    let len = next() % 24;
    let a = new Uint8Array(len);
    for (let j = 0; j < len; ++j) a[j] = next() & 0xff;
    out.push(attempt(() => (Uint8Array.fromBase64)(a.toBase64()).toHex() === a.toHex()));
    out.push(attempt(() => (Uint8Array.fromBase64)(a.toBase64({alphabet: "base64url", omitPadding: true}), {alphabet: "base64url"}).toHex() === a.toHex()));
}
print(out.join('\n'));
"#;
    let expected = compare_with_native("sweep", program);
    let rows: Vec<&str> = expected.lines().collect();
    assert_eq!(
        rows.len(),
        1320,
        "300 strings x 4 modes plus 120 round-trips"
    );
}
