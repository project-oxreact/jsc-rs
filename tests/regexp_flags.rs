// SPDX-License-Identifier: BSD-3-Clause

//! Real `RegExp` flag accessors and constructor flag conversion through the
//! shell.
//!
//! The fixed script pins the descriptors and behavior of the
//! `RegExp.prototype` accessors, the generic `flags` getter, own-property shape
//! and the coercion of arrays and primitive flag arguments.
//!
//! The ignored tests compare with the pinned native shell:
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_RELEASE=/path/to/release \
//!   WEBKIT_SOURCE=/path/to/WebKit \
//!   cargo test --test regexp_flags -- --ignored
//! ```
//!
//! `regexp-all-flags.js` and the DFG regression run exactly as pinned. The
//! `new-regexp-flags-rope-or-non-string.js` stress is bounded to 128 loop
//! iterations, and its two cases that call a script-defined `toString` are
//! removed: this host conversion path cannot enter script code, and the shell
//! refuses such a conversion explicitly rather than returning a wrong flag
//! string. The test asserts every replacement marker before running the rest
//! unchanged. Unicode properties and Unicode Sets remain out of scope.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "40s";

const SCRIPT: &str = r#"
function show(label, f) {
    try { print(label + ":" + f()); }
    catch (e) { print(label + ":" + e.name + ":" + e.message); }
}
let r = /a/gimsy;
print(Object.getOwnPropertyNames(r).join(","));
print(r.source, r.flags, r.global, r.ignoreCase, r.multiline, r.dotAll, r.sticky,
      r.hasIndices, r.unicode, r.unicodeSets);
print(r.hasOwnProperty("source"), r.hasOwnProperty("flags"), r.hasOwnProperty("global"));
print(JSON.stringify(RegExp.prototype.source), JSON.stringify(RegExp.prototype.flags));
for (const name of ["source", "flags", "global", "ignoreCase", "multiline", "dotAll",
                    "sticky", "hasIndices", "unicode", "unicodeSets"]) {
    let d = Object.getOwnPropertyDescriptor(RegExp.prototype, name);
    print(name, typeof d.get, d.set, d.enumerable, d.configurable);
}
let flagsGet = Object.getOwnPropertyDescriptor(RegExp.prototype, "flags").get;
let sourceGet = Object.getOwnPropertyDescriptor(RegExp.prototype, "source").get;
let globalGet = Object.getOwnPropertyDescriptor(RegExp.prototype, "global").get;
print(JSON.stringify(flagsGet.call({})));
print(flagsGet.call({global: 1, ignoreCase: true, multiline: 1, dotAll: 1,
                     unicode: 1, unicodeSets: 1, sticky: 1, hasIndices: 1}));
print(sourceGet.call(RegExp.prototype));
print(globalGet.call(RegExp.prototype));
show("flags-number", function () { return flagsGet.call(1); });
show("flags-null", function () { return flagsGet.call(null); });
show("source-object", function () { return sourceGet.call({}); });
show("global-object", function () { return globalGet.call({}); });
show("array-flags", function () { return new RegExp("a", []).flags; });
show("array-pattern", function () { return new RegExp([]).source; });
show("array-pattern-elements", function () { return new RegExp([1, 2]).source; });
show("null-pattern", function () { return new RegExp(null).source; });
show("true-pattern", function () { return new RegExp(true).source; });
show("object-pattern", function () { return new RegExp({}).source; });
show("null-flags", function () { return new RegExp("a", null).flags; });
show("true-flags", function () { return new RegExp("a", true).flags; });
show("number-flags", function () { return new RegExp("a", 1).flags; });
show("fraction-flags", function () { return new RegExp("a", 1.5).flags; });
show("array-element-flags", function () { return new RegExp("a", [1, 2]).flags; });
show("object-flags", function () { return new RegExp("a", {}).flags; });
show("symbol-flags", function () { return new RegExp("a", Symbol()).flags; });
show("regexp-flags", function () { return new RegExp("a", /x/g).flags; });
show("clone-flags", function () { return new RegExp(/a/g, "im").flags; });
show("rope-flags", function () { return new RegExp("a", "g" + "i").flags; });
let last = Object.getOwnPropertyDescriptor(r, "lastIndex");
print("lastIndex", last.writable, last.enumerable, last.configurable);
"#;

const EXPECTED: &str = r#"lastIndex
a gimsy true true true true true false false false
false false false
"(?:)" ""
source function undefined false true
flags function undefined false true
global function undefined false true
ignoreCase function undefined false true
multiline function undefined false true
dotAll function undefined false true
sticky function undefined false true
hasIndices function undefined false true
unicode function undefined false true
unicodeSets function undefined false true
""
dgimsuvy
(?:)
undefined
flags-number:TypeError:The RegExp.prototype.flags getter can only be called on an object
flags-null:TypeError:The RegExp.prototype.flags getter can only be called on an object
source-object:TypeError:The RegExp.prototype.source getter can only be called on a RegExp object
global-object:TypeError:The RegExp.prototype.global getter can only be called on a RegExp object
array-flags:
array-pattern:(?:)
array-pattern-elements:1,2
null-pattern:null
true-pattern:true
object-pattern:[object Object]
null-flags:SyntaxError:Invalid flags supplied to RegExp constructor.
true-flags:SyntaxError:Invalid flags supplied to RegExp constructor.
number-flags:SyntaxError:Invalid flags supplied to RegExp constructor.
fraction-flags:SyntaxError:Invalid flags supplied to RegExp constructor.
array-element-flags:SyntaxError:Invalid flags supplied to RegExp constructor.
object-flags:SyntaxError:Invalid flags supplied to RegExp constructor.
symbol-flags:TypeError:Cannot convert a symbol to a string
regexp-flags:SyntaxError:Invalid flags supplied to RegExp constructor.
clone-flags:im
rope-flags:gi
lastIndex true false false
"#;

fn run_script(shell: &OsStr, native_lib: Option<&Path>, script: &str) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command
        .args(["-e", script])
        .output()
        .expect("run JavaScript shell")
}

fn run_file(shell: &OsStr, native_lib: Option<&Path>, path: &Path) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command.arg(path).output().expect("run JavaScript shell")
}

fn assert_success(label: &str, output: &Output) {
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{label}: {:?}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
}

fn assert_same_output(label: &str, expected: &Output, actual: &Output) {
    assert_success(&format!("native {label}"), expected);
    assert_success(&format!("rust {label}"), actual);
    assert_eq!(
        String::from_utf8(actual.stdout.clone()).unwrap(),
        String::from_utf8(expected.stdout.clone()).unwrap(),
        "{label}"
    );
}

fn native_shell() -> (OsString, PathBuf) {
    let native = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the pinned jsc shell");
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");
    (native, lib)
}

fn rust_shell() -> &'static OsStr {
    OsStr::new(env!("CARGO_BIN_EXE_jsc"))
}

fn webkit_stress(name: &str) -> PathBuf {
    PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    )
    .join("JSTests/stress")
    .join(name)
}

#[test]
fn accessors_and_flag_conversion_print_what_the_native_shell_printed() {
    let output = run_script(rust_shell(), None, SCRIPT);
    assert_success("fixed", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
fn script_defined_to_string_is_refused_not_turned_into_a_wrong_flag_string() {
    let output = run_script(
        rust_shell(),
        None,
        r#"new RegExp("a", { toString() { return "gi"; } }).flags"#,
    );
    assert!(!output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("Unsupported"), "{stderr}");
    assert!(stderr.contains("op_call"), "{stderr}");
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn generated_flag_variations_match_native() {
    let script = r#"
function show(label, value) {
    print(label + ":" + value);
}
const chars = ["d", "g", "i", "m", "s", "u", "y"];
const names = ["hasIndices", "global", "ignoreCase", "multiline", "dotAll", "unicode", "sticky"];
for (let variation = 0; variation < 128; variation++) {
    let flags = "";
    for (let i = 0; i < chars.length; i++)
        if (variation & (1 << i)) flags += chars[i];
    let r = new RegExp("foo", flags);
    show("regexp", [r.flags, r.hasIndices, r.global, r.ignoreCase, r.multiline,
                    r.dotAll, r.sticky, r.unicode, r.unicodeSets].join(" "));
    let object = {};
    for (let i = 0; i < names.length; i++)
        if (variation & (1 << i)) object[names[i]] = true;
    show("object", Object.getOwnPropertyDescriptor(RegExp.prototype, "flags").get.call(object));
}
"#;
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), script);
    let actual = run_script(rust_shell(), None, script);
    assert_same_output("generated flag variations", &expected, &actual);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_all_flags_and_dfg_regression_match_native() {
    let (native, lib) = native_shell();
    for name in [
        "regexp-all-flags.js",
        "dfg-new-regexp-untyped-should-say-spec-object.js",
    ] {
        let path = webkit_stress(name);
        let expected = run_file(&native, Some(&lib), &path);
        let actual = run_file(rust_shell(), None, &path);
        assert_same_output(name, &expected, &actual);
    }
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_rope_and_non_string_flags_without_script_conversion_match_native() {
    let path = webkit_stress("new-regexp-flags-rope-or-non-string.js");
    let source = fs::read_to_string(&path).expect("read pinned flags stress");

    let loop_pinned = "for (let i = 0; i < testLoopCount; ++i)";
    let loop_bounded = "for (let i = 0; i < 128; ++i)";
    assert!(
        source.contains(loop_pinned),
        "pinned stress no longer contains {loop_pinned}"
    );
    let source = source.replacen(loop_pinned, loop_bounded, 1);

    let conversion_pinned = r#"    let before = count;
    shouldBe(create("a", object).flags, "gi");
    shouldBe(count, before + 1);

"#;
    assert!(
        source.contains(conversion_pinned),
        "pinned stress no longer contains the script conversion block"
    );
    let source = source.replacen(conversion_pinned, "", 1);

    let thrower_pinned = "shouldThrow(() => new RegExp(\"a\", thrower), RangeError);\n";
    assert!(
        source.contains(thrower_pinned),
        "pinned stress no longer contains the script thrower case"
    );
    let source = source.replacen(thrower_pinned, "", 1);

    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), &source);
    let actual = run_script(rust_shell(), None, &source);
    assert_same_output(
        "new-regexp-flags-rope-or-non-string.js without script conversion",
        &expected,
        &actual,
    );
}
