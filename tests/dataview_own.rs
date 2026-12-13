// SPDX-License-Identifier: BSD-3-Clause
//! `DataView` own-property behavior, addressing the pinned
//! JSTests/stress/dataview-no-own-properties.js: the `byteLength`, `byteOffset`
//! and `buffer` accessors are prototype accessors, not own properties, so
//! deleting their names reports true, `Reflect.ownKeys` sees no virtual
//! members, `Object.defineProperty` can shadow them with an own property, and
//! `for-in` enumerates only script own properties. The live tests compare the
//! real shell with the pinned native one.
//!
//! ```text
//! NATIVE_JSC=<path to jsc> WEBKIT_RELEASE=<release dir> \
//!     cargo test --test dataview_own -- --include-ignored
//! ```

use jsc_rs::compiler::{Script, compile};
use std::process::Command;

/// The pinned stress scenario, bounded down, plus the shadowing and
/// enumeration cases, read through byteLength/byteOffset/buffer.
const OWN_PROPERTIES: &str = r#""use strict";
function t(name, f) { try { print(name + " => " + f()) } catch (e) { print(name + " !! " + e.name + ": " + e.message) } }
t("delete byteLength", () => delete (new DataView(new ArrayBuffer(4))).byteLength);
t("delete byteOffset", () => delete (new DataView(new ArrayBuffer(4))).byteOffset);
t("delete buffer", () => delete (new DataView(new ArrayBuffer(4))).buffer);
t("ownKeys empty", () => Reflect.ownKeys(new DataView(new ArrayBuffer(4))).length);
t("define byteLength shadows", () => { const d = new DataView(new ArrayBuffer(4)); Object.defineProperty(d, "byteLength", {value: 1}); return d.byteLength; });
t("define byteOffset shadows", () => { const d = new DataView(new ArrayBuffer(4)); Object.defineProperty(d, "byteOffset", {value: 2}); return d.byteOffset; });
t("define buffer shadows", () => { const d = new DataView(new ArrayBuffer(4)); const b = new ArrayBuffer(8); Object.defineProperty(d, "buffer", {value: b}); return [d.buffer === b, d.buffer.byteLength].join(","); });
t("ownKeys after define", () => { const d = new DataView(new ArrayBuffer(4)); Object.defineProperty(d, "byteLength", {value: 1}); return Reflect.ownKeys(d).join(","); });
t("define then delete restores accessor value", () => { const d = new DataView(new ArrayBuffer(4)); Object.defineProperty(d, "byteLength", {value: 1, configurable: true}); const r = delete d.byteLength; return [r, d.byteLength].join(","); });
t("define non-configurable delete throws", () => { const d = new DataView(new ArrayBuffer(4)); Object.defineProperty(d, "byteLength", {value: 1, configurable: false}); try { return String(delete d.byteLength); } catch (e) { return e.name + ": " + e.message; } });
t("keys empty", () => Object.keys(new DataView(new ArrayBuffer(4))).length);
t("own names empty", () => Object.getOwnPropertyNames(new DataView(new ArrayBuffer(4))).length);
t("for-in empty", () => { let n = 0; for (const k in new DataView(new ArrayBuffer(4))) n++; return n; });
t("for-in sees own prop", () => { const d = new DataView(new ArrayBuffer(4)); d.x = 1; let ks = []; for (const k in d) ks.push(k); return ks.join(","); });
t("hasOwnProperty accessor", () => new DataView(new ArrayBuffer(4)).hasOwnProperty("byteLength"));
t("propertyIsEnumerable accessor", () => new DataView(new ArrayBuffer(4)).propertyIsEnumerable("byteLength"));
t("descriptor accessor undefined", () => String(Object.getOwnPropertyDescriptor(new DataView(new ArrayBuffer(4)), "byteLength") === undefined));
t("plain assignment to accessor throws", () => { const d = new DataView(new ArrayBuffer(4)); d.byteLength = 9; return d.byteLength; });
t("plain buffer assignment throws", () => { const d = new DataView(new ArrayBuffer(4)); d.buffer = new ArrayBuffer(8); return "no"; });
t("stress loop", () => {
    function assert(c) { if (!c) throw new Error("Bad assertion"); }
    function make() { return new DataView(new ArrayBuffer(4)); }
    for (let i = 0; i < 200; ++i) {
        assert(delete make().byteLength);
        assert(delete make().byteOffset);
        assert(Reflect.ownKeys(make()).length === 0);
        const dv1 = make(); Object.defineProperty(dv1, "byteLength", {value: 1}); assert(dv1.byteLength === 1);
        const dv2 = make(); Object.defineProperty(dv2, "byteOffset", {value: 2}); assert(dv2.byteOffset === 2);
        const dv3 = make(); Object.defineProperty(dv3, "buffer", {value: new ArrayBuffer(8)}); assert(dv3.buffer.byteLength === 8);
    }
    return "ok";
});"#;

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
fn dataview_own_properties_match_the_pinned_shell() {
    assert_eq!(
        lines(OWN_PROPERTIES),
        [
            "delete byteLength => true",
            "delete byteOffset => true",
            "delete buffer => true",
            "ownKeys empty => 0",
            "define byteLength shadows => 1",
            "define byteOffset shadows => 2",
            "define buffer shadows => true,8",
            "ownKeys after define => byteLength",
            "define then delete restores accessor value => true,4",
            "define non-configurable delete throws => TypeError: Unable to delete property.",
            "keys empty => 0",
            "own names empty => 0",
            "for-in empty => 0",
            "for-in sees own prop => x",
            "hasOwnProperty accessor => false",
            "propertyIsEnumerable accessor => false",
            "descriptor accessor undefined => true",
            "plain assignment to accessor throws !! TypeError: Attempted to assign to readonly property.",
            "plain buffer assignment throws !! TypeError: Attempted to assign to readonly property.",
            "stress loop => ok",
        ]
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
    let file = std::env::temp_dir().join(format!("jsc_rs_dv_own_{}_{name}.js", std::process::id()));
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

/// The program whose output the other test spells out, so that expectation is the native one,
/// plus a bounded generated sweep of defineProperty/delete/enumeration over the three accessor
/// names and plain shadow properties.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_differential() {
    assert!(!compare_with_native("own", OWN_PROPERTIES).is_empty());
    let sweep = r#"function t(f) { try { return '' + f() } catch (e) { return 'ERR:' + e.name } }
let out = [];
const names = ["byteLength", "byteOffset", "buffer", "x", "0"];
let seed = 777;
function next() { seed = (Math.imul(1103515245, seed) + 12345) >>> 0; return seed; }
for (let i = 0; i < 120; ++i) {
    const name = names[next() % names.length];
    const cfg = next() % 2 === 0;
    out.push(t(() => {
        const d = new DataView(new ArrayBuffer(8));
        Object.defineProperty(d, name, {value: next() % 100, configurable: cfg, enumerable: next() % 2 === 0});
        const del = delete d[name];
        let keys = []; for (const k in d) keys.push(k);
        return [d[name] === undefined ? "undef" : typeof d[name], del, keys.join("|"), Reflect.ownKeys(d).length, d.byteLength, d.byteOffset, d.buffer.byteLength].join(",");
    }));
}
print(out.join('\n'));
"#;
    let expected = compare_with_native("sweep", sweep);
    assert_eq!(expected.lines().count(), 120);
}
