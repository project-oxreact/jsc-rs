// SPDX-License-Identifier: BSD-3-Clause
//! Per-realm legacy `RegExp` static match state and its aliases.

use jsc_rs::compiler::{RuntimeValue, Script, compile};
use std::process::Command;

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

fn value(source: &str) -> RuntimeValue {
    script(source).execute_value(200_000).unwrap()
}

fn text(source: &str) -> Vec<u16> {
    value(source).as_utf16().unwrap().to_vec()
}

fn utf16(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

#[test]
fn regexp_statics_start_empty_and_follow_test() {
    assert_eq!(
        text(
            r#"
            [
                RegExp.input, RegExp.$_, RegExp.leftContext, RegExp['$`'],
                RegExp.rightContext, RegExp["$'"], RegExp.lastMatch, RegExp['$&'],
                RegExp.lastParen, RegExp['$+'], RegExp.$1, RegExp.$2, RegExp.$9
            ].join("|")
            "#
        ),
        utf16("||||||||||||")
    );
    assert_eq!(
        text(
            r#"
            var regexp = /(a)(b)?/;
            [
                regexp.test("xaby"),
                RegExp.input, RegExp.leftContext, RegExp.rightContext,
                RegExp.lastMatch, RegExp.lastParen,
                RegExp.$1, RegExp.$2, RegExp.$3,
                RegExp.$_, RegExp['$`'], RegExp["$'"], RegExp['$&'], RegExp['$+']
            ].join("|")
            "#
        ),
        utf16("true|xaby|x|y|ab|b|a|b||xaby|x|y|ab|b")
    );
    assert_eq!(
        text(
            r#"
            var regexp = /(a)(b)?/;
            regexp.test("xay");
            [
                RegExp.input, RegExp.leftContext, RegExp.rightContext,
                RegExp.lastMatch, RegExp.lastParen, RegExp.$1, RegExp.$2
            ].join("|")
            "#
        ),
        utf16("xay|x|y|a||a|")
    );
}

#[test]
fn regexp_statics_follow_exec_match_search_and_replacement() {
    assert_eq!(
        text(
            r#"
            var regexp = /(z)?(a)(b)?/;
            var out = [];
            regexp.exec("xabq");
            out.push([RegExp.input, RegExp.leftContext, RegExp.rightContext,
                RegExp.lastMatch, RegExp.lastParen, RegExp.$1, RegExp.$2, RegExp.$3].join(":"));
            "qabz".search(/(a)(b)/);
            out.push([RegExp.input, RegExp.leftContext, RegExp.rightContext,
                RegExp.lastMatch, RegExp.lastParen].join(":"));
            "qabz".match(/(a)(b)?/);
            out.push(RegExp.input + ":" + RegExp.lastMatch + ":" + RegExp.$1);
            "abab".match(/(a)(b)/g);
            out.push([RegExp.input, RegExp.leftContext, RegExp.rightContext,
                RegExp.lastMatch, RegExp.lastParen].join(":"));
            "qabz".replace(/(a)(b)/, "X");
            out.push(RegExp.input + ":" + RegExp.lastMatch + ":" + RegExp.$2);
            "abab".replaceAll(/(a)(b)/g, "X");
            out.push(RegExp.input + ":" + RegExp.leftContext + ":" +
                RegExp.rightContext + ":" + RegExp.lastMatch);
            out.join("|")
            "#
        ),
        utf16("xabq:x:q:ab:b::a:b|qabz:q:z:ab:b|qabz:ab:a|abab:ab::ab:b|qabz:ab:b|abab:ab::ab")
    );
    assert_eq!(
        text(
            r#"
            var good = /(a)(b)/.exec("ab");
            var before = [RegExp.input, RegExp.lastMatch, RegExp.$1].join("|");
            /z/.test("ab");
            /z/.exec("ab");
            "ab".replace(/z/, "X");
            [before, [RegExp.input, RegExp.lastMatch, RegExp.$1].join("|")].join(";")
            "#
        ),
        utf16("ab|ab|a;ab|ab|a")
    );
}

#[test]
fn regexp_last_paren_uses_the_last_declared_capture_group() {
    assert_eq!(
        text(
            r#"
            var out = [];
            /(a)(b)?(c)?/.exec("a");
            out.push(RegExp.lastParen + ":" + RegExp['$+']);
            /(a)?(b)(c)?/.exec("b");
            out.push(RegExp.lastParen);
            /(a)?(b)?(c)/.exec("c");
            out.push(RegExp.lastParen);
            /(a)(b)?/.exec("ab");
            out.push(RegExp.lastParen);
            /a/.exec("a");
            out.push(RegExp.lastParen);
            out.join("|")
            "#
        ),
        utf16(":||c|b|")
    );
}

#[test]
fn regexp_input_setters_update_the_aliases_and_realms_are_independent() {
    assert_eq!(
        text(
            r#"
            RegExp.input = "abc";
            var first = RegExp.input + ":" + RegExp['$_'];
            RegExp['$_'] = "under";
            first + "|" + RegExp.input + ":" + RegExp['$_']
            "#
        ),
        utf16("abc:abc|under:under")
    );
    let first = script(r"/(a)(b)/.exec('ab'); RegExp.input")
        .execute_value(100_000)
        .unwrap();
    assert_eq!(first.as_utf16().unwrap(), utf16("ab"));
    let second = script("RegExp.input").execute_value(100_000).unwrap();
    assert_eq!(second.as_utf16().unwrap(), utf16(""));
}

#[test]
fn regexp_statics_handle_high_overlap_unicode_and_lookbehind() {
    assert_eq!(
        text(
            r#"
            var input = "aaaaaaaaaaaaaaaa";
            var regexp = /(a)(a)?/g;
            var last;
            while ((last = regexp.exec(input)) !== null) {
                if (last[0] === "") break;
            }
            [
                RegExp.input, RegExp.leftContext, RegExp.rightContext,
                RegExp.lastMatch, RegExp.lastParen, RegExp.$1, RegExp.$2
            ].join("|")
            "#
        ),
        utf16("aaaaaaaaaaaaaaaa|aaaaaaaaaaaaaa||aa|a|a|a")
    );
    assert_eq!(
        text(
            r#"
            /(?<=(😀))b/u.exec("x😀by");
            [
                RegExp.input, RegExp.leftContext, RegExp.rightContext,
                RegExp.lastMatch, RegExp.lastParen, RegExp.$1
            ].join("|")
            "#
        ),
        utf16("x😀by|x😀|y|b|😀|😀")
    );
    assert_eq!(
        text(
            r#"
            /(?<=(a+))b/.exec("aaab");
            [
                RegExp.leftContext, RegExp.rightContext, RegExp.lastMatch,
                RegExp.lastParen, RegExp.$1
            ].join("|")
            "#
        ),
        utf16("aaa||b|aaa|aaa")
    );
}

const EXTRACTED: &str = r#"
class Derived extends RegExp {}
/(a)(b)/.test('xaby');
let results = [];
for (let name of ['input','$_','lastMatch','$&','lastParen','$+','leftContext','rightContext','$1','$9','multiline']) {
    let d = Object.getOwnPropertyDescriptor(RegExp, name);
    let errors = 0;
    for (let other of [undefined, null, 0, 's', {}, Derived, /a/]) {
        try { d.get.call(other); } catch (e) { if (e instanceof TypeError) errors++; }
    }
    try { Derived[name]; } catch (e) { if (e instanceof TypeError) errors++; }
    if (d.set) {
        try { d.set.call(Derived, 'bad'); } catch (e) { if (e instanceof TypeError) errors++; }
    }
    results.push([name, typeof d.get, d.get.call(RegExp), errors].join(':'));
}
let set = Object.getOwnPropertyDescriptor(RegExp,'$_').set;
set.call(RegExp,'new');
results.push(typeof set,RegExp.input);
results.join('|')
"#;

#[test]
fn legacy_regexp_accessors_require_the_owning_constructor() {
    assert_eq!(
        text(EXTRACTED),
        utf16(
            "input:function:xaby:9|$_:function:xaby:9|lastMatch:function:ab:8|$&:function:ab:8|lastParen:function:b:8|$+:function:b:8|leftContext:function:x:8|rightContext:function:y:8|$1:function:a:8|$9:function::8|multiline:function:false:9|function|new"
        )
    );
}

fn native_jsc(source: &str) -> String {
    let native =
        std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the bounded jsc shell");
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = std::path::PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");
    let output = Command::new("timeout")
        .arg("20s")
        .env("LD_LIBRARY_PATH", lib)
        .arg(&native)
        .arg("-e")
        .arg(source)
        .output()
        .expect("run bounded native jsc");
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "native: {:?} {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
#[ignore = "needs NATIVE_JSC (bounded) and WEBKIT_RELEASE"]
fn regexp_legacy_statics_match_native_jsc() {
    let (setup, result) = EXTRACTED.trim_end().rsplit_once('\n').unwrap();
    let printed = native_jsc(&format!("{setup}\nprint({result});"));
    assert_eq!(text(EXTRACTED), utf16(printed.trim_end()));
    let source = r#"
    function show(label, thunk) {
        try { print(label + '=' + String(thunk())); }
        catch (error) { print(label + '!' + error.name + ':' + error.message); }
    }
    function state() {
        return [RegExp.input, RegExp.$_, RegExp.leftContext, RegExp['$`'],
            RegExp.rightContext, RegExp["$'"], RegExp.lastMatch, RegExp['$&'],
            RegExp.lastParen, RegExp['$+'], RegExp.$1, RegExp.$2, RegExp.$3, RegExp.$9].join('|');
    }
    show('initial', state);
    show('test', function () { var r = /(a)(b)?/; r.test('xaby'); return state(); });
    show('testUnmatched', function () { var r = /(a)(b)?/; r.test('xay'); return state(); });
    show('exec', function () { /(a)(b)?/.exec('xay'); return state(); });
    show('search', function () { 'qabz'.search(/(a)(b)/); return state(); });
    show('match', function () { 'qabz'.match(/(a)(b)?/); return state(); });
    show('matchGlobal', function () { 'abab'.match(/(a)(b)/g); return state(); });
    show('replace', function () { 'qabz'.replace(/(a)(b)/, 'X'); return state(); });
    show('replaceAll', function () { 'abab'.replaceAll(/(a)(b)/g, 'X'); return state(); });
    show('failed', function () {
        /(a)(b)/.exec('ab');
        var before = state();
        /z/.test('ab'); /z/.exec('ab'); 'ab'.replace(/z/, 'X');
        return before + ';' + state();
    });
    show('lastParen', function () {
        var out = [];
        /(a)(b)?(c)?/.exec('a'); out.push(RegExp.lastParen);
        /(a)?(b)(c)?/.exec('b'); out.push(RegExp.lastParen);
        /(a)?(b)?(c)/.exec('c'); out.push(RegExp.lastParen);
        /a/.exec('a'); out.push(RegExp.lastParen);
        return out.join(',');
    });
    show('setters', function () {
        RegExp.input = 'abc';
        var first = RegExp.input + ':' + RegExp.$_;
        RegExp.$_ = 'under';
        return first + '|' + RegExp.input + ':' + RegExp._;
    });
    "#;
    let expected = native_jsc(source);
    let output = Command::new("timeout")
        .arg("20s")
        .arg(env!("CARGO_BIN_EXE_jsc"))
        .arg("-e")
        .arg(source)
        .output()
        .expect("run Rust shell");
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "rust: {:?} {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual, expected);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC (bounded) and WEBKIT_RELEASE"]
fn pinned_regexp_stress_scripts_match_native() {
    let root = std::path::PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE").expect("WEBKIT_SOURCE must name the pinned checkout"),
    );
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = std::path::PathBuf::from(release).join("lib");
    let native =
        std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the bounded jsc shell");
    for name in [
        "regexp-cache-adjustment.js",
        "regexp--bm-search-long-character.js",
    ] {
        let path = root.join("JSTests/stress").join(name);
        assert!(path.is_file(), "missing {}", path.display());
        let run = |shell: &std::ffi::OsStr, bounded: bool| {
            let mut command = Command::new("timeout");
            command.args(["30s"]).arg(shell).arg(&path);
            if bounded {
                command.env("LD_LIBRARY_PATH", &lib);
            }
            let output = command.output().expect("run pinned regexp test");
            assert!(
                output.status.success() && output.stderr.is_empty(),
                "{shell:?} {name}: {:?} {}",
                output.status,
                String::from_utf8_lossy(&output.stderr)
            );
            output.stdout
        };
        let expected = run(&native, true);
        let actual = run(env!("CARGO_BIN_EXE_jsc").as_ref(), false);
        assert_eq!(actual, expected, "{name}");
    }
}
