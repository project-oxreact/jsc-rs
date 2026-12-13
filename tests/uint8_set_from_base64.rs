// SPDX-License-Identifier: BSD-3-Clause
//! `Uint8Array.prototype.setFromBase64` in compiled scripts: read/written
//! counts, partial writes, destination bounds, options and errors, with the
//! pinned behavior. The live tests compare the real shell with the pinned
//! native one.
//!
//! ```text
//! NATIVE_JSC=<path to jsc> WEBKIT_RELEASE=<release dir> WEBKIT_SOURCE=<WebKit source> \
//!     cargo test --test uint8_set_from_base64 -- --include-ignored
//! ```

use jsc_rs::compiler::{Error as CompileError, Script, compile};
use jsc_rs::interpreter::Error;
use std::process::Command;

/// Basic writes, read/written counts, empty inputs, and the result object shape.
const WRITES: &str = r#"function attempt(f) { try { print(f()) } catch (e) { print(e.name + ': ' + e.message) } }
attempt(() => { const a = new Uint8Array(8); const r = a.setFromBase64("TWFu"); return [r.read, r.written, a.toHex()].join(',') });
attempt(() => { const a = new Uint8Array(0); const r = a.setFromBase64(""); return [r.read, r.written].join(',') });
attempt(() => { const a = new Uint8Array(4); const r = a.setFromBase64(""); return [r.read, r.written, a.toHex()].join(',') });
attempt(() => { const a = new Uint8Array(4); const r = a.setFromBase64("   "); return [r.read, r.written, a.toHex()].join(',') });
attempt(() => { const a = new Uint8Array(4); const r = a.setFromBase64("TQ=="); return [r.read, r.written, a.toHex()].join(',') });
attempt(() => { const a = new Uint8Array(4); const r = a.setFromBase64("TWE="); return [r.read, r.written, a.toHex()].join(',') });
attempt(() => { const a = new Uint8Array(4); const r = a.setFromBase64(" T Q== "); return [r.read, r.written, a.toHex()].join(',') });
attempt(() => { const a = new Uint8Array(8); const r = a.setFromBase64("TWFu", {alphabet: "base64"}); return [r.read, r.written, a.toHex()].join(',') });
attempt(() => { const a = new Uint8Array(4); const r = a.setFromBase64("-_--", {alphabet: "base64url"}); return [r.read, r.written, a.toHex()].join(',') });
attempt(() => { const a = new Uint8Array(4); const r = a.setFromBase64("TQ==", {lastChunkHandling: "loose"}); return [r.read, r.written].join(',') });
attempt(() => { const a = new Uint8Array(4); const r = a.setFromBase64("TQ==", {lastChunkHandling: "strict"}); return [r.read, r.written, a.toHex()].join(',') });
attempt(() => { const a = new Uint8Array(8); const r = a.setFromBase64("TWFuTWE", {lastChunkHandling: "stop-before-partial"}); return [r.read, r.written, a.toHex()].join(',') });
attempt(() => { const a = new Uint8Array(8); const r = a.setFromBase64("T", {lastChunkHandling: "stop-before-partial"}); return [r.read, r.written, a.toHex()].join(',') });
attempt(() => { const a = new Uint8Array(8); const r = a.setFromBase64("TQ==", {lastChunkHandling: "stop-before-partial"}); return [r.read, r.written, a.toHex()].join(',') });
attempt(() => { const a = new Uint8Array(4); const r = a.setFromBase64("TQ=="); return [typeof r, Object.keys(r).join(','), r.propertyIsEnumerable("read")].join(',') });
attempt(() => { const a = new Uint8Array(4); return a.setFromBase64("TQ==", {}, 1).written });"#;

/// Destination bounds: truncation, mid-group cutoffs, offset views, auto-length
/// views, and detached/out-of-bounds receivers. The pinned order puts the
/// string and options checks before the bounds check.
const BOUNDS: &str = r#"function attempt(f) { try { print(f()) } catch (e) { print(e.name + ': ' + e.message) } }
attempt(() => { const a = new Uint8Array(2); const r = a.setFromBase64("TWFuTWFu"); return [r.read, r.written, a.toHex()].join(',') });
attempt(() => { const a = new Uint8Array(2); const r = a.setFromBase64("TWFuTWE="); return [r.read, r.written, a.toHex()].join(',') });
attempt(() => { const a = new Uint8Array(1); const r = a.setFromBase64("TWFu"); return [r.read, r.written, a.toHex()].join(',') });
attempt(() => { const a = new Uint8Array(4); const r = a.setFromBase64("TWFuTWFu"); return [r.read, r.written, a.toHex()].join(',') });
attempt(() => { const a = new Uint8Array(6); const r = a.setFromBase64("TWFuTWFu"); return [r.read, r.written, a.toHex()].join(',') });
attempt(() => { const a = new Uint8Array(2); const r = a.setFromBase64("TWE="); return [r.read, r.written, a.toHex()].join(',') });
attempt(() => { const a = new Uint8Array(1); const r = a.setFromBase64("TQ=="); return [r.read, r.written, a.toHex()].join(',') });
attempt(() => { const a = new Uint8Array(2); const r = a.setFromBase64("TQ=="); return [r.read, r.written, a.toHex()].join(',') });
attempt(() => { const a = new Uint8Array(2); const r = a.setFromBase64("TWE", {lastChunkHandling: "stop-before-partial"}); return [r.read, r.written, a.toHex()].join(',') });
attempt(() => { const a = new Uint8Array(2); const r = a.setFromBase64("TWE"); return [r.read, r.written, a.toHex()].join(',') });
attempt(() => { const a = new Uint8Array(2); const r = a.setFromBase64(" T W F u "); return [r.read, r.written, a.toHex()].join(',') });
attempt(() => { const a = new Uint8Array(0); const r = a.setFromBase64("TQ=="); return [r.read, r.written].join(',') });
attempt(() => { const a = new Uint8Array(0); try { a.setFromBase64("!!") } catch (e) { return e.name } return "none" });
attempt(() => { const b = new ArrayBuffer(8); const a = new Uint8Array(b, 2, 4); a.set([1, 2, 3, 4]); const r = a.setFromBase64("TWFu"); return [r.read, r.written, new Uint8Array(b).toHex()].join(',') });
attempt(() => { const b = new ArrayBuffer(8); const a = new Uint8Array(b, 6, 2); const r = a.setFromBase64("TWFuTWFu"); return [r.read, r.written, new Uint8Array(b).toHex()].join(',') });
attempt(() => { const b = new ArrayBuffer(4, {maxByteLength: 16}); const a = new Uint8Array(b, 1); const r = a.setFromBase64("TWFu"); return [r.read, r.written, a.toHex(), a.length].join(',') });
attempt(() => { const b = new ArrayBuffer(8, {maxByteLength: 8}); const a = new Uint8Array(b, 4, 4); b.resize(2); return a.setFromBase64("TQ==") });
attempt(() => { const b = new ArrayBuffer(8, {maxByteLength: 8}); const a = new Uint8Array(b, 4, 4); b.resize(2); return a.setFromBase64(5) });
attempt(() => { const b = new ArrayBuffer(8, {maxByteLength: 8}); const a = new Uint8Array(b, 4, 4); b.resize(2); return a.setFromBase64("TQ==", {alphabet: "x"}) });"#;

/// Invalid strings and the error cases, plus receivers that are not a Uint8Array.
const ERRORS: &str = r#"function attempt(f) { try { print(f()) } catch (e) { print(e.name + ': ' + e.message) } }
attempt(() => { const a = new Uint8Array(8); try { a.setFromBase64("TW!u") } catch (e) { return [e.name, a.toHex()].join(',') } });
attempt(() => { const a = new Uint8Array(8); try { a.setFromBase64("T=Fu") } catch (e) { return [e.name, a.toHex()].join(',') } });
attempt(() => { const a = new Uint8Array(8); try { a.setFromBase64("TQ==TWFu") } catch (e) { return e.name } });
attempt(() => { const a = new Uint8Array(8); try { a.setFromBase64("TWFuT") } catch (e) { return [e.name, a.toHex()].join(',') } });
attempt(() => { const a = new Uint8Array(4); try { a.setFromBase64("TWE", {lastChunkHandling: "strict"}) } catch (e) { return [e.name, a.toHex()].join(',') } });
attempt(() => { const a = new Uint8Array(4); try { a.setFromBase64("TQ", {lastChunkHandling: "strict"}) } catch (e) { return [e.name, a.toHex()].join(',') } });
attempt(() => { const a = new Uint8Array(4); try { a.setFromBase64("TQ=", {lastChunkHandling: "strict"}) } catch (e) { return e.name } });
attempt(() => { const a = new Uint8Array(4); try { a.setFromBase64("TQ===", {lastChunkHandling: "strict"}) } catch (e) { return e.name } });
attempt(() => { const a = new Uint8Array(4); try { a.setFromBase64("TQĀ=") } catch (e) { return e.name } });
attempt(() => { const a = new Uint8Array(4); try { a.setFromBase64("-_--") } catch (e) { return e.name } });
attempt(() => { const a = new Uint8Array(4); try { a.setFromBase64("+/++", {alphabet: "base64url"}) } catch (e) { return e.name } });
attempt(() => new Uint8Array(4).setFromBase64(5));
attempt(() => new Uint8Array(4).setFromBase64());
attempt(() => new Uint8Array(4).setFromBase64(null));
attempt(() => new Uint8Array(4).setFromBase64("TQ==", null));
attempt(() => new Uint8Array(4).setFromBase64("TQ==", 5));
attempt(() => new Uint8Array(4).setFromBase64("TQ==", "base64"));
attempt(() => new Uint8Array(4).setFromBase64("TQ==", {alphabet: "hex"}));
attempt(() => new Uint8Array(4).setFromBase64("TQ==", {alphabet: 5}));
attempt(() => new Uint8Array(4).setFromBase64("TQ==", {lastChunkHandling: "x"}));
attempt(() => new Uint8Array(4).setFromBase64("TQ==", {lastChunkHandling: 5}));
attempt(() => new Uint8Array(4).setFromBase64("TQ==", {lastChunkHandling: "x", alphabet: "bad"}));
attempt(() => new Uint16Array(2).setFromBase64("TQ=="));
attempt(() => new Uint8ClampedArray(2).setFromBase64("TQ=="));
attempt(() => new DataView(new ArrayBuffer(2)).setFromBase64("TQ=="));
attempt(() => ({}).setFromBase64("TQ=="));
attempt(() => (5).setFromBase64("TQ=="));
attempt(() => undefined.setFromBase64("TQ=="));
attempt(() => { const a = new Uint8Array(2); return "setFromBase64" in new Uint16Array(2) === false && "setFromBase64" in a });
attempt(() => { const a = new Uint8Array(2); a.setFromBase64 = function () { return 7 }; return a.setFromBase64("TQ==") });
attempt(() => { const a = new Uint8Array([77]); const r = a.setFromBase64?.("TQ=="); return r.written });"#;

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
fn writes_report_read_written_and_the_result_object() {
    assert_eq!(
        lines(WRITES),
        [
            "4,3,4d616e0000000000",
            "0,0",
            "0,0,00000000",
            "3,0,00000000",
            "4,1,4d000000",
            "4,2,4d610000",
            "7,1,4d000000",
            "4,3,4d616e0000000000",
            "4,3,fbffbe00",
            "4,1",
            "4,1,4d000000",
            "4,3,4d616e0000000000",
            "0,0,0000000000000000",
            "4,1,4d00000000000000",
            "object,read,written,true",
            "1",
        ]
    );
}

#[test]
fn bounds_partial_writes_and_offset_views_match_the_pinned_shell() {
    assert_eq!(
        lines(BOUNDS),
        [
            "0,0,0000",
            "0,0,0000",
            "0,0,00",
            "4,3,4d616e00",
            "8,6,4d616e4d616e",
            "4,2,4d61",
            "4,1,4d",
            "4,1,4d00",
            "0,0,0000",
            "3,2,4d61",
            "0,0,0000",
            "0,0",
            "none",
            "4,3,00004d616e040000",
            "0,0,0000000000000000",
            "4,3,4d616e,3",
            "TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds",
            "TypeError: Uint8Array.prototype.setFromBase64 requires a string",
            "TypeError: Uint8Array.prototype.setFromBase64 requires that alphabet be \"base64\" or \"base64url\"",
        ]
    );
}

#[test]
fn errors_and_wrong_receivers_match_the_pinned_shell() {
    assert_eq!(
        lines(ERRORS),
        [
            "SyntaxError,0000000000000000",
            "SyntaxError,0000000000000000",
            "SyntaxError",
            "SyntaxError,4d616e0000000000",
            "SyntaxError,00000000",
            "SyntaxError,00000000",
            "SyntaxError",
            "SyntaxError",
            "SyntaxError",
            "SyntaxError",
            "SyntaxError",
            "TypeError: Uint8Array.prototype.setFromBase64 requires a string",
            "TypeError: Uint8Array.prototype.setFromBase64 requires a string",
            "TypeError: Uint8Array.prototype.setFromBase64 requires a string",
            "TypeError: Uint8Array.prototype.setFromBase64 requires that options be an object",
            "TypeError: Uint8Array.prototype.setFromBase64 requires that options be an object",
            "TypeError: Uint8Array.prototype.setFromBase64 requires that options be an object",
            "TypeError: Uint8Array.prototype.setFromBase64 requires that alphabet be \"base64\" or \"base64url\"",
            "TypeError: Uint8Array.prototype.setFromBase64 requires that alphabet be \"base64\" or \"base64url\"",
            "TypeError: Uint8Array.prototype.setFromBase64 requires that lastChunkHandling be \"loose\", \"strict\", or \"stop-before-partial\"",
            "TypeError: Uint8Array.prototype.setFromBase64 requires that lastChunkHandling be \"loose\", \"strict\", or \"stop-before-partial\"",
            "TypeError: Uint8Array.prototype.setFromBase64 requires that alphabet be \"base64\" or \"base64url\"",
            "TypeError: new Uint16Array(2).setFromBase64 is not a function. (In 'new Uint16Array(2).setFromBase64(\"TQ==\")', 'new Uint16Array(2).setFromBase64' is undefined)",
            "TypeError: new Uint8ClampedArray(2).setFromBase64 is not a function. (In 'new Uint8ClampedArray(2).setFromBase64(\"TQ==\")', 'new Uint8ClampedArray(2).setFromBase64' is undefined)",
            "TypeError: new DataView(new ArrayBuffer(2)).setFromBase64 is not a function. (In 'new DataView(new ArrayBuffer(2)).setFromBase64(\"TQ==\")', 'new DataView(new ArrayBuffer(2)).setFromBase64' is undefined)",
            "TypeError: ({}).setFromBase64 is not a function. (In '({}).setFromBase64(\"TQ==\")', '({}).setFromBase64' is undefined)",
            "TypeError: (5).setFromBase64 is not a function. (In '(5).setFromBase64(\"TQ==\")', '(5).setFromBase64' is undefined)",
            "TypeError: undefined is not an object (evaluating 'undefined.setFromBase64')",
            "true",
            "7",
            "1",
        ]
    );
}

/// Reading the method as a bare value, or a getter in the options object, needs
/// a script call this engine refuses, never a stand-in.
#[test]
fn unsupported_paths_fail_explicitly() {
    for source in [
        "new Uint8Array(2).setFromBase64",
        "var a = new Uint8Array(2); var m = a.setFromBase64; m('TQ==')",
        "new Uint8Array(2).setFromBase64('TQ==', {get alphabet() { return 'base64' }})",
        "new Uint8Array(2).setFromBase64('TQ==', {get lastChunkHandling() { return 'loose' }})",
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
        "jsc_rs_uint8_set_b64_{}_{name}.js",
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
    for (name, program) in [("writes", WRITES), ("bounds", BOUNDS), ("errors", ERRORS)] {
        assert!(!compare_with_native(name, program).is_empty(), "{name}");
    }
}

/// A bounded generated sweep: pseudo-random base64-ish strings written into
/// bounded destinations (including zero and offset views), with every
/// `lastChunkHandling`, compared line for line with the pinned shell.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_generated_sweep() {
    let program = r#"function attempt(f) { try { return '' + f() } catch (e) { return 'ERR:' + e.name } }
let seed = 13579;
function next() { seed = (Math.imul(1103515245, seed) + 12345) >>> 0; return seed; }
let out = [];
const chars = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/-_ =!";
for (let i = 0; i < 300; ++i) {
    let len = next() % 24;
    let s = '';
    for (let j = 0; j < len; ++j) s += chars[next() % chars.length];
    let dest = next() % 7;
    let url = (i % 2) === 0;
    let lch = ["loose", "strict", "stop-before-partial"][i % 3];
    out.push(attempt(() => {
        const b = new ArrayBuffer(dest + 2);
        const a = new Uint8Array(b, 1, dest);
        const r = a.setFromBase64(s, url ? {alphabet: "base64url", lastChunkHandling: lch} : {lastChunkHandling: lch});
        return r.read + ',' + r.written + ',' + new Uint8Array(b).toHex();
    }));
}
print(out.join('\n'));
"#;
    let expected = compare_with_native("sweep", program);
    let rows: Vec<&str> = expected.lines().collect();
    assert_eq!(rows.len(), 300, "one line per bounded case");
}
