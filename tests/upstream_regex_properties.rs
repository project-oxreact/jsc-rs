// SPDX-License-Identifier: BSD-3-Clause

//! Live comparisons for Unicode property escapes against the pinned shell.
//!
//! `NATIVE_JSC` is expected to name the bounded native wrapper. The test runs
//! the same bounded script through both shells under a timeout and compares the
//! transcripts, while a second test checks that valid but unimplemented
//! properties are reported explicitly instead of being approximated.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

/// Every binary property in the pinned Unicode Character Database, sampled at
/// representative ASCII, BMP, and astral code points in both polarities and
/// both case modes.
const BINARY_PROPERTIES: &str = r#"
function show(pattern, flags, input) {
    try {
        let regexp = new RegExp(pattern, flags);
        let matched = regexp.test(input);
        let text = null;
        if (matched) {
            let plain = new RegExp(pattern, flags.replace("g", "").replace("y", ""));
            let result = plain.exec(input);
            text = result && result[0];
        }
        print(JSON.stringify(pattern), flags, JSON.stringify(input), matched, JSON.stringify(text));
    } catch (error) {
        print(JSON.stringify(pattern), flags, error.name + ":" + error.message);
    }
}
const chars = ["A","a","0"," ","\u00a0","\u0085","\u200b","\u0301","\u00e9","\u00df","\u03bc","\u0410","\u4e00","\u{10400}","\u{1f600}","\u{10ffff}","\u{fffe}","\u{200d}","\u{200c}","-","\u2014","\u20ac","\u{1d7ce}","\u{3000}","\u{feff}","\u{16ee}"];
const properties = [
    "Alphabetic","Any","ASCII","ASCII_Hex_Digit","Assigned","Bidi_Control","Bidi_Mirrored",
    "Case_Ignorable","Cased","Changes_When_Casefolded","Changes_When_Casemapped",
    "Changes_When_Lowercased","Changes_When_NFKC_Casefolded","Changes_When_Titlecased",
    "Changes_When_Uppercased","Dash","Default_Ignorable_Code_Point","Deprecated","Diacritic",
    "Emoji","Emoji_Component","Emoji_Modifier_Base","Emoji_Modifier","Emoji_Presentation",
    "Extended_Pictographic","Extender","Grapheme_Base","Grapheme_Extend","Hex_Digit",
    "ID_Continue","ID_Start","Ideographic","IDS_Binary_Operator","IDS_Trinary_Operator",
    "Join_Control","Logical_Order_Exception","Lowercase","Math","Noncharacter_Code_Point",
    "Pattern_Syntax","Pattern_White_Space","Quotation_Mark","Radical","Regional_Indicator",
    "Sentence_Terminal","Soft_Dotted","Terminal_Punctuation","Unified_Ideograph","Uppercase",
    "Variation_Selector","White_Space","XID_Continue","XID_Start"
];
for (const name of properties) {
    for (const flags of ["u", "iu"]) {
        for (const ch of chars) {
            show("\\p{" + name + "}", flags, ch);
            show("\\P{" + name + "}", flags, ch);
        }
    }
}
const patterns = [
    "[\\p{ASCII}]", "[^\\p{ASCII}]", "[\\P{ASCII}]", "[^\\P{ASCII}]",
    "[\\p{ASCII}a]", "[a\\p{ASCII}]", "[\\p{ASCII}0-9]", "[\\p{ASCII}-]", "[-\\p{ASCII}]",
    "[\\p{ASCII_Hex_Digit}]", "[^\\p{ASCII_Hex_Digit}]", "[\\P{ASCII_Hex_Digit}]",
    "[^\\P{ASCII_Hex_Digit}]", "[\\p{White_Space}]", "[^\\p{White_Space}]",
    "[\\P{White_Space}]", "[^\\P{White_Space}]", "[\\p{Any}]", "[^\\p{Any}]",
    "[\\P{Any}]", "[^\\P{Any}]", "\\p{Any}+", "\\p{ASCII}*", "\\p{ASCII}{2}",
    "(?:\\p{ASCII}|😀)+", "(?=a)\\p{ASCII}", "(?<=a)\\p{ASCII}", ".(?<=\\p{ASCII})x",
    ".(?<!\\p{ASCII})x", "(?i:\\p{ASCII})", "(?-i:\\p{ASCII})", "(?i:[\\P{ASCII}])",
    "(?-i:[\\P{ASCII}])", "(?im-s:\\p{ASCII})", "(?:\\p{ASCII})",
    "[\\p{ASCII}\\p{White_Space}]", "[^\\p{ASCII}\\p{White_Space}]", "\\p{Any}{0}",
    "\\p{Any}{0,1}", "\\p{Any}?", "\\p{Any}??", "\\p{gc=Any}", "\\P{gc=Any}",
    "\\p{General_Category=Any}", "\\p{gc=ASCII}", "\\p{gc=Assigned}", "\\P{gc=Assigned}"
];
const inputs = ["A","a","0","G"," ","\u00a0","\ufeff","\u0085","😀","\u{10400}","ſ","K","\u212a","ı","İ","\n","-","\u2014"];
for (const pattern of patterns) {
    for (const flags of ["u", "iu", "gu"]) {
        for (const ch of inputs) show(pattern, flags, ch);
    }
}
for (const pattern of [
    "\\p", "\\p{", "\\p{}", "\\p{ASCII", "\\p{Bogus}", "\\p{ascii}", "\\p{a=b=c}",
    "\\p{=ASCII}", "\\p{ASCII=}", "\\p{ASCII==}", "\\p{gc}", "\\p{Greek}",
    "\\p{Script=Bogus}", "\\p{gc=Bogus}", "\\p{Script=}\\p{ASCII}", "\\p{ASCII-}",
    "\\p{ASCII }", "[\\p{ASCII}-a]", "[a-\\p{ASCII}]", "[\\p-\\p{ASCII}]",
    "\\p{ascii_hex_digit}"
]) show(pattern, "u", "A");
for (const pattern of ["\\p", "\\p{ASCII}", "\\P", "\\P{ASCII}", "[\\p{ASCII}]"]) {
    for (const ch of ["p", "P", "A", "{", "}"]) show(pattern, "", ch);
}
"#;

const UNIMPLEMENTED_PROPERTIES: &str = r#"
function classify(pattern) {
    try {
        new RegExp(pattern, "u");
        print(pattern + ":ok");
    } catch (error) {
        print(pattern + ":" + (error.message.includes("Unsupported regular expression feature") ? "unsupported" : error.name + ":" + error.message));
    }
}
for (const pattern of [
    "\\p{Lu}", "\\p{Ll}", "\\p{L}", "\\p{Letter}", "\\p{General_Category=Lu}",
    "\\p{gc=Lu}", "\\p{Script=Greek}", "\\p{sc=Grek}", "\\p{Script_Extensions=Greek}",
    "\\p{scx=Grek}", "\\p{Cn}", "\\p{Unassigned}", "\\p{Script=Unknown}", "\\p{sc=Zzzz}"
]) classify(pattern);
"#;

fn native_shell() -> (std::ffi::OsString, PathBuf) {
    let native =
        std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the bounded jsc wrapper");
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");
    (native, lib)
}

fn run_script(shell: &OsStr, native_lib: Option<&std::path::Path>, source: &str) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command
        .arg("-e")
        .arg(source)
        .output()
        .expect("run property escape shell")
}

fn assert_success(label: &str, output: &Output) {
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{label}: {:?}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn unicode_property_escapes_match_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), BINARY_PROPERTIES);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, BINARY_PROPERTIES);
    assert_success("native property escapes", &expected);
    assert_success("rust property escapes", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn valid_unimplemented_properties_are_explicit() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), UNIMPLEMENTED_PROPERTIES);
    let actual = run_script(
        env!("CARGO_BIN_EXE_jsc").as_ref(),
        None,
        UNIMPLEMENTED_PROPERTIES,
    );
    assert_success("native unimplemented properties", &expected);
    assert_success("rust unimplemented properties", &actual);

    let expected = String::from_utf8(expected.stdout).expect("native stdout is UTF-8");
    let actual = String::from_utf8(actual.stdout).expect("rust stdout is UTF-8");
    for (native_line, rust_line) in expected.lines().zip(actual.lines()) {
        assert!(native_line.ends_with(":ok"), "{native_line}");
        assert!(rust_line.ends_with(":unsupported"), "{rust_line}");
        assert_eq!(
            native_line.strip_suffix(":ok"),
            rust_line.strip_suffix(":unsupported"),
            "{native_line} / {rust_line}"
        );
    }
    assert_eq!(expected.lines().count(), actual.lines().count());
}
