// SPDX-License-Identifier: BSD-3-Clause

//! General_Category property escapes through the shell and the pinned Yarr
//! data.
//!
//! The generated corpus covers category groups and lone categories, their
//! aliases, `General_Category=`/`gc=` forms, complements, character-class
//! complements and astral code points. The pinned ignore-case stress is run
//! after removing only its `v`-mode section and its Script cases, whose paths
//! remain explicitly unsupported by this engine. The test asserts every
//! removal marker before running the remainder unchanged.
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_RELEASE=/path/to/release \
//!   WEBKIT_SOURCE=/path/to/WebKit \
//!   cargo test --test regexp_unicode_general_category -- --ignored
//! ```

use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "40s";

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

#[test]
fn script_properties_remain_explicitly_unsupported_and_general_category_names_are_exact() {
    use jsc_rs::yarr::{CompileError, Regex};

    for pattern in [
        r"\p{Script=Greek}",
        r"\p{sc=Grek}",
        r"\p{Script_Extensions=Greek}",
        r"\p{scx=Grek}",
        r"\p{Script=Unknown}",
        r"\p{Script_Extensions=Zzzz}",
    ] {
        assert!(
            matches!(Regex::new(pattern, "u"), Err(CompileError::Unsupported(_))),
            "{pattern:?}"
        );
    }
    for pattern in [
        r"\p{gc=Greek}",
        r"\p{General_Category=Bogus}",
        r"\p{Greek}",
        r"\p{Latn}",
        r"\p{Script=Bogus}",
        r"\p{scx=Bogus}",
    ] {
        assert_eq!(
            Regex::new(pattern, "u").unwrap_err(),
            CompileError::InvalidUnicodePropertyExpression,
            "{pattern:?}"
        );
    }
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn generated_general_category_corpus_matches_native() {
    let script = r#"
function text(codePoint) {
    return codePoint <= 0xffff
        ? String.fromCharCode(codePoint)
        : String.fromCodePoint(codePoint);
}
const categories = [
    "Lu", "Uppercase_Letter", "Ll", "Lowercase_Letter", "Lt", "Titlecase_Letter",
    "Lm", "Modifier_Letter", "Lo", "Other_Letter", "L", "Letter",
    "LC", "Cased_Letter", "Mn", "Nonspacing_Mark", "Mc", "Spacing_Mark",
    "Me", "Enclosing_Mark", "M", "Mark", "Nd", "Decimal_Number", "digit",
    "Nl", "Letter_Number", "No", "Other_Number", "N", "Number",
    "Pc", "Connector_Punctuation", "Pd", "Dash_Punctuation", "Ps",
    "Open_Punctuation", "Pe", "Close_Punctuation", "Pi", "Initial_Punctuation",
    "Pf", "Final_Punctuation", "Po", "Other_Punctuation", "P", "Punctuation",
    "punct", "Sm", "Math_Symbol", "Sc", "Currency_Symbol", "Sk",
    "Modifier_Symbol", "So", "Other_Symbol", "S", "Symbol",
    "Zs", "Space_Separator", "Zl", "Line_Separator", "Zp",
    "Paragraph_Separator", "Z", "Separator", "Cc", "Control", "cntrl",
    "Cf", "Format", "Cs", "Surrogate", "Co", "Private_Use", "Cn",
    "Unassigned", "C", "Other", "Assigned", "Any", "ASCII",
];
const codePoints = [
    0x00, 0x20, 0x41, 0x61, 0x7f, 0xad, 0x1c5, 0x1c6, 0x300, 0x3000,
    0x0378, 0xd800, 0xe000, 0x1f600, 0x10400, 0x10428, 0x1d7d8, 0xe0000,
    0x10ffff,
];
for (const category of categories) {
    for (const codePoint of codePoints) {
        const input = text(codePoint);
        for (const pattern of ["\\p{" + category + "}", "\\P{" + category + "}",
                               "[^\\p{" + category + "}]"]) {
            print(category + ":" + codePoint.toString(16) + ":" + pattern + ":" +
                  new RegExp("^(?:" + pattern + ")$", "u").test(input));
        }
    }
}
for (const [name, category] of [["gc", "Lu"], ["General_Category", "Letter"],
                                ["gc", "LC"], ["General_Category", "Cn"],
                                ["gc", "Any"], ["General_Category", "ASCII"]]) {
    for (const codePoint of codePoints) {
        const input = text(codePoint);
        const pattern = "\\p{" + name + "=" + category + "}";
        print(name + "=" + category + ":" + codePoint.toString(16) + ":" +
              new RegExp("^(?:" + pattern + ")$", "u").test(input));
    }
}
"#;
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), script);
    let actual = run_script(rust_shell(), None, script);
    assert_same_output("general category corpus", &expected, &actual);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_ignore_case_general_category_subset_matches_native() {
    let path = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    )
    .join("JSTests/stress/regexp-unicode-property-escape-ignore-case.js");
    let source = fs::read_to_string(&path).expect("read pinned ignore-case stress");

    let flags_pinned = r#"for (const flags of ["iu", "iv"])"#;
    let flags_u = r#"for (const flags of ["iu"])"#;
    assert!(
        source.contains(flags_pinned),
        "pinned stress no longer contains {flags_pinned}"
    );
    let source = source.replacen(flags_pinned, flags_u, 1);

    let script_cases = [
        r#"    test("\\p{sc=Greek}", flags, "\u00B5", true);"#,
        r#"    test("\\p{sc=Latin}", flags, "\u212A", true);"#,
    ];
    let mut source = source;
    for case in script_cases {
        assert!(
            source.contains(case),
            "pinned stress no longer contains the Script case {case}"
        );
        source = source.replacen(&format!("{case}\n"), "", 1);
    }

    let v_mode = "// In v mode, \\P{...} and [^...] are complemented after case folding";
    assert!(
        source.contains(v_mode),
        "pinned stress no longer contains the v-mode marker"
    );
    let source = &source[..source.find(v_mode).expect("v-mode marker")];

    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), source);
    let actual = run_script(rust_shell(), None, source);
    assert_same_output(
        "regexp-unicode-property-escape-ignore-case.js u-mode subset",
        &expected,
        &actual,
    );
}
