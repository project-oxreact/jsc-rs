// SPDX-License-Identifier: BSD-3-Clause
//! `Uint8Array.fromHex`, `Uint8Array.prototype.setFromHex` and
//! `Uint8Array.prototype.toHex` in compiled scripts: valid, partial, malformed
//! and empty strings, offset views and destination limits, with the pinned
//! errors. The live tests compare the real shell with the pinned native one.
//!
//! ```text
//! NATIVE_JSC=<path to jsc> WEBKIT_RELEASE=<release dir> WEBKIT_SOURCE=<WebKit source> \
//!     cargo test --test uint8_hex -- --include-ignored
//! ```

use jsc_rs::compiler::{Error as CompileError, Script, compile};
use jsc_rs::interpreter::Error;
use std::process::Command;

/// Valid, partial, malformed and empty strings through all three methods.
const CODECS: &str = r#"function attempt(f) { try { print(f()) } catch (e) { print(e.name + ': ' + e.message) } }
attempt(() => Uint8Array.fromHex("").length);
attempt(() => { var a = Uint8Array.fromHex("00ff10Ab"); return a.length + ' ' + a.toHex() });
attempt(() => Uint8Array.fromHex("abc"));
attempt(() => Uint8Array.fromHex("0g"));
attempt(() => Uint8Array.fromHex("g0"));
attempt(() => Uint8Array.fromHex("0 "));
attempt(() => Uint8Array.fromHex("0Ā"));
attempt(() => Uint8Array.fromHex("Ā0"));
attempt(() => Uint8Array.fromHex(5));
attempt(() => Uint8Array.fromHex({}));
attempt(() => Uint8Array.fromHex(null));
attempt(() => Uint8Array.fromHex());
attempt(() => Uint8Array.fromHex({toString: function () { return "ff" }}));
attempt(() => Uint8Array.fromHex("DEADBEEF").toHex());
attempt(() => { var s = "00"; for (var i = 0; i < 8; ++i) s += s; return Uint8Array.fromHex(s).length });
attempt(() => { var a = new Uint8Array(4); var r = a.setFromHex("00ff10"); return r.read + ',' + r.written + ',' + a.toHex() });
attempt(() => { var a = new Uint8Array(2); var r = a.setFromHex("00ff10ab"); return r.read + ',' + r.written + ',' + a.toHex() });
attempt(() => { var a = new Uint8Array(4); var r = a.setFromHex("ff"); return r.read + ',' + r.written + ',' + a.toHex() });
attempt(() => { var a = new Uint8Array(2); var r = a.setFromHex(""); return r.read + ',' + r.written + ',' + a.toHex() });
attempt(() => { var a = new Uint8Array(4); try { a.setFromHex("abc") } catch (e) { return e.name + ':' + a.toHex() } });
attempt(() => { var a = new Uint8Array(4); try { a.setFromHex("ffeezz") } catch (e) { return e.name + ':' + a.toHex() } });
attempt(() => { var a = new Uint8Array(1); var r = a.setFromHex("ffzz"); return r.read + ',' + r.written + ',' + a.toHex() });
attempt(() => new Uint8Array(4).setFromHex("zz"));
attempt(() => new Uint8Array(4).setFromHex(5));
attempt(() => new Uint8Array(4).setFromHex());
attempt(() => new Uint8Array(0).setFromHex("z"));
attempt(() => { var a = new Uint8Array(4); var r = a.setFromHex("00ff"); return typeof r + ',' + Object.keys(r).join(',') + ',' + r.propertyIsEnumerable("read") });
attempt(() => new Uint8Array(0).toHex());
attempt(() => new Uint8Array([0, 1, 15, 16, 255, 171]).toHex());
attempt(() => { var a = new Uint8Array(1024); a[1023] = 0xab; return a.toHex().length + ',' + a.toHex().slice(0, 2) + ',' + a.toHex().slice(-2) });"#;

/// Offset views, destination limits and receivers that are not a Uint8Array.
const VIEWS: &str = r#"function attempt(f) { try { print(f()) } catch (e) { print(e.name + ': ' + e.message) } }
attempt(() => { var b = new ArrayBuffer(8); var a = new Uint8Array(b, 2, 4); a.set([1, 2, 3, 4]); return a.toHex() + ',' + a.byteOffset });
attempt(() => { var b = new ArrayBuffer(8); var a = new Uint8Array(b, 2, 4); a.set([1, 2, 3, 4]); var r = a.setFromHex("aabbccddee"); return r.read + ',' + r.written + ',' + new Uint8Array(b).toHex() });
attempt(() => { var b = new ArrayBuffer(8, {maxByteLength: 16}); var a = new Uint8Array(b, 1); var r = a.setFromHex("00112233"); return r.read + ',' + r.written + ',' + a.toHex() + ',' + a.byteOffset });
attempt(() => { var b = new ArrayBuffer(8, {maxByteLength: 16}); var a = new Uint8Array(b, 2); b.resize(4); return a.toHex() + ',' + a.length });
attempt(() => { var b = new ArrayBuffer(8, {maxByteLength: 8}); var f = new Uint8Array(b, 4, 4); b.resize(2); return f.toHex() });
attempt(() => { var b = new ArrayBuffer(8, {maxByteLength: 8}); var f = new Uint8Array(b, 4, 4); b.resize(2); return f.setFromHex("00ff") });
attempt(() => { var a = new Uint16Array(2); return a.zzz === undefined && "toHex" in a === false });
attempt(() => { var a = new Int8Array(2); return "toHex" in a === false });
attempt(() => { var a = new Uint8ClampedArray(2); return "toHex" in a === false });
attempt(() => { let a=new BigInt64Array(1); try { a.toHex() } catch(e) { return e.name } });
attempt(() => { let a=new BigInt64Array(1); try { a.setFromHex("00") } catch(e) { return e.name } });
attempt(() => { let a=new BigUint64Array(1); try { a.toHex() } catch(e) { return e.name } });
attempt(() => { let a=new BigUint64Array(1); try { a.setFromHex("00") } catch(e) { return e.name } });
attempt(() => new Uint8ClampedArray(2).setFromHex("ff"));
attempt(() => new Uint16Array(2).setFromHex("ff"));
attempt(() => { var a = new DataView(new ArrayBuffer(2)); return "toHex" in a === false });
attempt(() => { var a = new ArrayBuffer(2); return "toHex" in a === false });
attempt(() => (5).toHex());
attempt(() => "ab".toHex());
attempt(() => [].toHex());
attempt(() => ({}).toHex());
attempt(() => undefined.toHex());
attempt(() => ({fromHex: 1}).fromHex("ff"));
attempt(() => { var a = new Uint8Array(2); a.toHex = function () { return "shadow" }; return a.toHex() });
attempt(() => { var a = new Uint8Array(2); a.setFromHex = function () { return 7 }; return a.setFromHex("ff") });
attempt(() => { var a = new Uint8Array([0xab]); return a.toHex() });
attempt(() => { var a = new Uint8Array([1]); return a.toHex?.() });
attempt(() => { return (Uint8Array.fromHex)("ab").toHex() });
attempt(() => Uint8Array.fromHex("ff").toHex());
attempt(() => Uint8Array.fromHex("ff", "zz").toHex());
attempt(() => { var a = new Uint8Array(4); return a.setFromHex("ff", 1).written + ',' + a.toHex() });"#;

/// Out-of-bounds receivers throw the shared view message. Detach is unreachable in
/// script here (`ArrayBuffer.prototype.transfer` is reserved), so the resizable
/// out-of-bounds form stands in for both.
const DETACHED: &str = r#"function attempt(f) { try { print(f()) } catch (e) { print(e.name + ': ' + e.message) } }
attempt(() => { var b = new ArrayBuffer(8, {maxByteLength: 8}); var f = new Uint8Array(b, 4, 4); b.resize(2); return f.setFromHex("00ff") });
attempt(() => { var b = new ArrayBuffer(8, {maxByteLength: 8}); var f = new Uint8Array(b, 4, 4); b.resize(2); return f.toHex() });
attempt(() => { var b = new ArrayBuffer(8, {maxByteLength: 8}); var f = new Uint8Array(b, 4, 4); b.resize(2); return f.length });"#;

/// A non-Uint8 view does not have the method at all: it reads as undefined.
const OTHER_VIEW: &str = "let a = new Uint16Array(2); print(a.toHex); print('toHex' in a)";

#[test]
fn other_views_do_not_inherit_the_uint8_method() {
    assert_eq!(lines(OTHER_VIEW), ["undefined", "false"]);
}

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
fn codecs_accept_and_reject_the_pinned_strings() {
    assert_eq!(
        lines(CODECS),
        [
            "0",
            "4 00ff10ab",
            "SyntaxError: Uint8Array.fromHex requires a string of even length",
            "SyntaxError: Uint8Array.prototype.fromHex requires a string containing only \"0123456789abcdefABCDEF\"",
            "SyntaxError: Uint8Array.prototype.fromHex requires a string containing only \"0123456789abcdefABCDEF\"",
            "SyntaxError: Uint8Array.prototype.fromHex requires a string containing only \"0123456789abcdefABCDEF\"",
            "SyntaxError: Uint8Array.prototype.fromHex requires a string containing only \"0123456789abcdefABCDEF\"",
            "SyntaxError: Uint8Array.prototype.fromHex requires a string containing only \"0123456789abcdefABCDEF\"",
            "TypeError: Uint8Array.fromHex requires a string",
            "TypeError: Uint8Array.fromHex requires a string",
            "TypeError: Uint8Array.fromHex requires a string",
            "TypeError: Uint8Array.fromHex requires a string",
            "TypeError: Uint8Array.fromHex requires a string",
            "deadbeef",
            "256",
            "6,3,00ff1000",
            "4,2,00ff",
            "2,1,ff000000",
            "0,0,0000",
            "SyntaxError:00000000",
            "SyntaxError:ffee0000",
            "2,1,ff",
            "SyntaxError: Uint8Array.prototype.setFromHex requires a string containing only \"0123456789abcdefABCDEF\"",
            "TypeError: Uint8Array.prototype.setFromHex requires a string",
            "TypeError: Uint8Array.prototype.setFromHex requires a string",
            "SyntaxError: Uint8Array.prototype.setFromHex requires a string of even length",
            "object,read,written,true",
            "",
            "00010f10ffab",
            "2048,00,ab",
        ]
    );
}

#[test]
fn offset_views_and_wrong_receivers_follow_the_native_shell() {
    assert_eq!(
        lines(VIEWS),
        [
            "01020304,2",
            "8,4,0000aabbccdd0000",
            "8,4,00112233000000,1",
            "0000,2",
            "TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds",
            "TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds",
            "true",
            "true",
            "true",
            "TypeError",
            "TypeError",
            "TypeError",
            "TypeError",
            "TypeError: new Uint8ClampedArray(2).setFromHex is not a function. (In 'new Uint8ClampedArray(2).setFromHex(\"ff\")', 'new Uint8ClampedArray(2).setFromHex' is undefined)",
            "TypeError: new Uint16Array(2).setFromHex is not a function. (In 'new Uint16Array(2).setFromHex(\"ff\")', 'new Uint16Array(2).setFromHex' is undefined)",
            "true",
            "true",
            "TypeError: (5).toHex is not a function. (In '(5).toHex()', '(5).toHex' is undefined)",
            "TypeError: \"ab\".toHex is not a function. (In '\"ab\".toHex()', '\"ab\".toHex' is undefined)",
            "TypeError: [].toHex is not a function. (In '[].toHex()', '[].toHex' is undefined)",
            "TypeError: ({}).toHex is not a function. (In '({}).toHex()', '({}).toHex' is undefined)",
            "TypeError: undefined is not an object (evaluating 'undefined.toHex')",
            "TypeError: ({fromHex: 1}).fromHex is not a function. (In '({fromHex: 1}).fromHex(\"ff\")', '({fromHex: 1}).fromHex' is 1)",
            "shadow",
            "7",
            "ab",
            "01",
            "ab",
            "ff",
            "ff",
            "1,ff000000",
        ]
    );
}

#[test]
fn out_of_bounds_views_throw_the_shared_message() {
    assert_eq!(
        lines(DETACHED),
        [
            "TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds",
            "TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds",
            "0",
        ]
    );
}

const OTHER_VIEW: &str = "let a = new Uint16Array(2); print(a.toHex); print('toHex' in a)";

#[test]
fn other_views_do_not_inherit_the_uint8_method() {
    assert_eq!(lines(OTHER_VIEW), ["undefined", "false"]);
}

/// Reading the methods as values is refused, never a stand-in; each prints
/// something natively (the non-Uint8 views print `undefined`).
#[test]
fn unsupported_paths_fail_explicitly() {
    for source in [
        "new Uint8Array(2).toHex",
        "new Uint8Array(2).setFromHex",
        "var a = new Uint8Array(2); var m = a.toHex; m()",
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
    // Shadowing the global constructor makes the member read an ordinary
    // property of the shadow value, which both shells answer alike.
    assert_eq!(
        lines("let Uint8Array = 1; print(Uint8Array.fromHex)"),
        ["undefined"]
    );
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
        std::env::temp_dir().join(format!("jsc_rs_uint8_hex_{}_{name}.js", std::process::id()));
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
    for (name, program) in [("codecs", CODECS), ("views", VIEWS), ("detached", DETACHED)] {
        assert!(!compare_with_native(name, program).is_empty(), "{name}");
    }
}

/// A bounded generated sweep: random strings of bounded length with malformed tails,
/// decoded by both `fromHex` and `setFromHex` into bounded destinations, compared
/// line for line with the pinned shell, plus every byte value round-tripped.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_generated_sweep() {
    let program = r#"function attempt(f) { try { return '' + f() } catch (e) { return 'ERR:' + e.name } }
let seed = 12345;
function next() { seed = (Math.imul(1103515245, seed) + 12345) >>> 0; return seed; }
let out = [];
for (let i = 0; i < 400; ++i) {
    let len = (next() % 25) * 2;
    let s = '';
    for (let j = 0; j < len; ++j) {
        s += String.fromCharCode(next() % 128);
    }
    if (i % 3 === 0) s += 'g';
    out.push(attempt(() => Uint8Array.fromHex(s).toHex()));
    out.push(attempt(() => { var a = new Uint8Array(next() % 9); var r = a.setFromHex(s); return r.read + ',' + r.written + ',' + a.toHex() }));
}
print(out.join('\n'));
let all = '';
for (let b = 0; b < 256; ++b) all += b.toString(16).padStart(2, '0');
print(Uint8Array.fromHex(all).toHex() === all);
print(Uint8Array.fromHex(all.toUpperCase()).toHex() === all);
"#;
    let expected = compare_with_native("sweep", program);
    let rows: Vec<&str> = expected.lines().collect();
    assert_eq!(rows.len(), 802, "400 pairs plus the two round-trips");
    assert_eq!(rows[800], "true");
    assert_eq!(rows[801], "true");
}
