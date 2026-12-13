// SPDX-License-Identifier: BSD-3-Clause
//! Script and matcher coverage for Unicode Sets. Native runs require
//! WEBKIT_SOURCE and NATIVE_JSC pointing at the bounded shell.

use jsc_rs::{
    compiler::compile,
    yarr::{CompileError, Regex},
};
use std::{path::PathBuf, process::Command};

fn run(source: &str) -> String {
    let code = compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap_or_else(|e| panic!("compile: {e:?}"));
    let mut lines = Vec::new();
    code.execute_value_with_output(2_000_000, |args| {
        lines.push(
            args.iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(" "),
        );
    })
    .unwrap_or_else(|e| panic!("execution: {e:?}"));
    lines.join("\n")
}

fn compare(source: &str) {
    let shell = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    let native = Command::new("timeout")
        .arg("20s")
        .arg(shell)
        .args(["-e", source])
        .output()
        .unwrap();
    assert!(
        native.status.success() && native.stderr.is_empty(),
        "{native:?}"
    );
    assert_eq!(
        run(source),
        String::from_utf8(native.stdout)
            .unwrap()
            .trim_end_matches('\n')
    );
}

fn pinned(name: &str) {
    let root = PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"));
    eprintln!("checking {name}");
    let mut script =
        std::fs::read_to_string(root.join("JSTests/stress").join(format!("{name}.js"))).unwrap();
    if name == "regexp-vflag-property-of-strings" {
        // The fixture's diagnostic helpers assign implicit globals.
        // Predeclare them in both shells for the static compiler.
        assert!(
            script.contains("firstEntry = true;") && script.contains("groupStr = objectToString")
        );
        script.insert_str(0, "var firstEntry,groupStr;\n");
    }
    compare(
        &script
            .replace("i < 1e4", "i < 4")
            .replace("testLoopCount", "4"),
    );
}

const POINTS: &str = r#"
let r=/[[a-z]--[aeiou]]+/dgv;
print(r.flags,r.unicode,r.unicodeSets,r.source);
let m=r.exec("🙂 aeio xyz");print(m[0],m.index,r.lastIndex,m.indices[0].join(","));
print(/[[a-z]&&[^aeiou]]/v.test("e"), /[\p{ASCII}&&\p{L}]/v.test("K"));
print(/[\p{Lu}--[a-z]]/iv.test("K"), /[\p{Lu}&&\p{Ll}]/iv.test("A"));
print(/\P{Ll}/iu.test("a"), /\P{Ll}/iv.test("a"), /[^\p{Ll}]/iv.test("a"));
print(/[\W]/iv.test("K"), /[^\W]/iv.test("ſ"), /\bſ\b/iv.test("ſ"));
print(/(?i:[a--A])/v.test("a"), /(?-i:[a--A])/iv.test("a"));
print(/[[\u{10000}-\u{10005}]--[\u{10001}]]+/v.exec("𐀀𐀁")[0].length);
print(/[[^\u{10000}]&&[^\u{10001}]]/v.test("😀"), /[\uD800]/v.test("\uD800"));
print(/[\!\#\%\&\-\@\~]/v.test("-"),/[\uD83D\uDE00]/v.test("😀"));
"#;

#[test]
fn code_point_sets() {
    assert_eq!(
        run(POINTS),
        "dgv false true [[a-z]--[aeiou]]+\nxyz 8 11 8,11\nfalse true\nfalse true\ntrue false false\nfalse true true\nfalse true\n2\ntrue true\ntrue true"
    );
}

#[test]
fn grammar_and_limits() {
    for pattern in [
        r"[a-z&&b]",
        r"[a&&bc]",
        r"[a&&b--c]",
        r"[[a]--]",
        r"[-a]",
        r"[a-b-c]",
        r"[a-\d]",
        r"[\d-z]",
        r"[\w-]",
        r"[a---b]",
        r"[a&&&b]",
        r"[!!]",
        r"[++]",
        r"[a/]",
        r"[(]",
        r"[a|b]",
        r"[\_]",
        r"[a-[b]]",
        r"[\p{Unknown}]",
    ] {
        assert!(Regex::new(pattern, "v").is_err(), "{pattern}");
    }
    for flags in ["uv", "vu", "vv"] {
        assert_eq!(
            Regex::new("", flags).unwrap_err(),
            CompileError::InvalidRegularExpressionFlags
        );
    }
    assert_eq!(
        Regex::new(&"[".repeat(300), "v").unwrap_err(),
        CompileError::PatternTooLarge
    );
    assert!(Regex::new(r"[a--b]", "v").is_ok());
    assert!(Regex::new(r"[a-]", "u").is_ok());
    assert!(Regex::new(r"[a-]", "").is_ok());
}

#[test]
#[ignore = "requires WEBKIT_SOURCE and bounded NATIVE_JSC"]
fn native_point_sets() {
    compare(POINTS);
    for name in [
        "regexp-v-flag-dangling-hyphen",
        "regexp-v-flag-non-range-hyphen",
    ] {
        pinned(name);
    }
}

const STRINGS: &str = r#"
print(/[\q{a|abc|ab|abc}]/v.exec('abc')[0]);
print(/([\q{ab|a}])b/dv.exec('ab').indices[1].join(','));
print(/(?<=([\q{a|😀a|ba}]))x/dv.exec('😀ax').indices[1].join(','));
print(/^[\q{ab|a|}]{2}b$/v.test("ab"), /[\q{}]+/v.exec("x")[0].length);
print(/[\q{ABC|xyz}&&\q{abc|def}]/iv.test('abc'), /[\q{ABC}--\q{abc}]/iv.test('abc'), /[\q{A}&&\q{a}]/iv.test('a'));
print(/[\q{abc|ab|a}--\q{a|abc}]/v.exec('abc')[0]);
print(/^[\q{ab|cd|a}&&[a-z]]$/v.test("a"),/^[^\q{ab|x}&&[x]]$/v.test("x"));
print(/^[\q{\u{1F600}x|\x2D|\||\d}]$/v.test("d"), /^[\q{\||\-}]$/v.test("|"));
print(/^[\q{a}--a]$/v.test("a"), /^[a--\q{ab}]$/v.test("a"));
print("abc".replace(/[\q{ab|abc}]/gv,(m,i)=>m.length+i));
"#;

#[test]
fn string_members() {
    assert_eq!(
        run(STRINGS),
        "abc\n0,1\n0,3\ntrue 0\nfalse true true\nab\ntrue false\ntrue true\nfalse true\n3"
    );
    for source in [
        r"[^\q{ab}]",
        r"[^\q{a|}]",
        r"[^\q{ab}--\q{ab}]",
        r"[\q{a-b}]",
        r"[\q{abc",
        r"[\q{a++}]",
        r"\q{abc}",
    ] {
        assert!(Regex::new(source, "v").is_err(), "{source}");
    }
    let mut re = Regex::new(r"[\q{abcdefgh|abcdef|ab}]", "v").unwrap();
    re.set_limits(jsc_rs::yarr::Limits {
        max_steps: 4,
        ..Default::default()
    });
    assert_eq!(
        re.find_str("abcdefgh").unwrap_err(),
        jsc_rs::yarr::MatchError::StepLimit
    );
}

#[test]
#[ignore = "requires WEBKIT_SOURCE and bounded NATIVE_JSC"]
fn native_string_members() {
    compare(STRINGS);
    for name in [
        "regexp-v-flag-character-after-set-operand",
        "regexp-v-flag-escaped-hyphen-after-set-operand",
        "regexp-v-flag-class-set-op-character-widths",
        "regexp-v-flag-class-set-op-inverted-property",
    ] {
        pinned(name)
    }
}

const EMOJI: &str = r#"
const family="👨‍👩‍👧‍👦", wave="👋🏽";
let r=/\p{RGI_Emoji}/dgv,s="a"+family+wave+"!";
let a=r.exec(s),b=r.exec(s);
print(a[0]===family,a.indices[0].join(','),b[0]===wave,r.lastIndex);
print(/^\p{Basic_Emoji}$/v.test("❤️"),/^\p{Emoji_Keycap_Sequence}$/v.test("1️⃣"));
print(/^\p{RGI_Emoji_Flag_Sequence}$/v.test("🇺🇳"),/^\p{RGI_Emoji_Modifier_Sequence}$/v.test(wave));
print(/^\p{RGI_Emoji_ZWJ_Sequence}$/v.test(family),/^\p{RGI_Emoji_Tag_Sequence}$/v.test("🏴\u{e0067}\u{e0062}\u{e0065}\u{e006e}\u{e0067}\u{e007f}"));
print(/^[\p{RGI_Emoji}--\p{Basic_Emoji}]$/v.test(wave),/^[\p{RGI_Emoji}&&\p{ASCII}]$/v.test("a"));
print(/(?<=\p{RGI_Emoji})x/v.exec(wave+'x').index);
for(let [p,f] of [['\\P{RGI_Emoji}','v'],['\\p{Basic_Emoji}','u'],['[^\\p{Emoji_Keycap_Sequence}]','v']])try{new RegExp(p,f)}catch(e){print(e.name,e.message)}
"#;

#[test]
fn emoji_properties() {
    assert_eq!(
        run(EMOJI),
        "true 1,12 true 16\ntrue true\ntrue true\ntrue true\ntrue false\n4\nSyntaxError Invalid regular expression: negated class set may contain strings\nSyntaxError Invalid regular expression: invalid property expression\nSyntaxError Invalid regular expression: negated class set may contain strings"
    );
}

#[test]
#[ignore = "requires WEBKIT_SOURCE and bounded NATIVE_JSC"]
fn native_properties_of_strings() {
    compare(EMOJI);
    pinned("regexp-vflag-property-of-strings");
}

const BACKTRACKING: &str = r#"
for (let r of [/[\q{a|}]/v,/[\q{abc|a|}]/v,/[\q{abc|a|}]+/v,/[\q{abc|a|}]*/v,/[\q{abc|a|}]{2}/v,/[\q{abc|a|}]+?/v,/[\q{abc|a|}]b/v,/[\q{ab|a}]+b/v]) {
    print(r.source,["abc","a","ab","x",""].map(s=>r.exec(s)?.[0].length??"miss").join(","));
}
print(/([\q{aba|ab|a}]+)(b)$/dv.exec("abab").indices[1].join(","));
print(/(?<=([\q{ab|b}]+))x/dv.exec("ababx").indices[1].join(","));
print(/(?<=([a-z]+))x/dv.exec("ababx").indices[1].join(","));
for (let r of [/./gv,/./yv,/[\q{😀|a}]/gv,/(?:)/gv,/\uDE00/gv]) {
    r.lastIndex=1;
    let m=r.exec("😀a");
    print(r.source,m?.index,m?.[0].length,r.lastIndex);
}
for (let p of ["[a-\\q{b}]","[a-\\p{Lu}]","[a&&b-c]","[a&&[b]-c]","[\\q{ab}-]","[[a]-b]","[\\q{\\p}]","[\\q{\\P}]","[\\q{\\q}]","[\\d-\\d]"]) {
    try {new RegExp(p,"v");print("accepted",p)}catch(e){print(e.name,e.message)}
}
"#;

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_backtracking_and_advancement() {
    compare(BACKTRACKING);
}

#[test]
fn iterative_repetition_and_search_limits() {
    use jsc_rs::yarr::{Limits, MatchError};
    let fixed = "[a-z]😀".repeat(128);
    let text = "a😀".repeat(128);
    for pattern in [format!("^{fixed}$"), format!("(?<={fixed})$")] {
        let mut r = Regex::new(&pattern, "v").unwrap();
        r.set_limits(Limits {
            max_stack_depth: 16,
            ..Default::default()
        });
        assert_eq!(r.find_str(&text).unwrap().unwrap().end, 384);
    }
    let input = "ab".repeat(512);
    for pattern in [r"^[\q{ab|a}]+$", r"^[\q{|a|ab}]+?$", r"^[\q{ab}]{512}$"] {
        let mut r = Regex::new(pattern, "v").unwrap();
        r.set_limits(Limits {
            max_stack_depth: 16,
            ..Default::default()
        });
        assert_eq!(
            r.find_str(&input).unwrap().unwrap().end,
            input.len(),
            "{pattern}"
        );
    }
    let backwards = Regex::new(r"(?<=([\q{ab|b}]+))x", "v").unwrap();
    let m = backwards.exec_str(&(input + "x"), 1024).unwrap().unwrap();
    assert_eq!(m.capture(1), Some((0, 1024)));
    for (pattern, input) in [
        (r"[\q{abc|ab}]", "zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz"),
        (r"^(?![\q{ab|a}]+b)", "aaaaaaaaaaa"),
        (r"^[\q{a|aa}]+b", "aaaaaaaaaaa"),
        (r"[\q{}]{1000}", ""),
    ] {
        let mut r = Regex::new(pattern, "v").unwrap();
        r.set_limits(Limits {
            max_steps: 32,
            ..Default::default()
        });
        assert_eq!(r.find_str(input), Err(MatchError::StepLimit), "{pattern}");
    }
}
