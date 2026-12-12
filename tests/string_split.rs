// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::compiler::compile;

fn run(source: &str) -> Vec<String> {
    let script = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    let mut lines = Vec::new();
    script
        .execute_value_with_output(1_000_000, |args| {
            lines.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        })
        .unwrap();
    lines
}

fn native_output(source: &str) -> String {
    let jsc = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    let output = std::process::Command::new(jsc)
        .args(["-e", source])
        .output()
        .expect("launch native JSC");
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{output:?}"
    );
    String::from_utf8(output.stdout).unwrap()
}

const SPLIT_SCRIPT: &str = r#"
    function enc(v) {
        if (v === undefined) return "u";
        if (v.length === 0) return "e";
        return v.length + ":" + v.charCodeAt(0);
    }
    function show(a) {
        let out = [];
        for (let i = 0; i < a.length; i++) out.push(enc(a[i]));
        return out.join(",");
    }
    print(show("a,b,c".split(",")));
    print(show("a,b,c".split(",",2)));
    print(show("abc".split("")));
    print(show("".split("")));
    print(show("".split(",")));
    print(show("abc".split(undefined)));
    print(show("aundefinedb".split(undefined)));
    print(show("a,b".split(",",0)));
    let global=/a/g; global.lastIndex=1;
    print(show("aba".split(global)), global.lastIndex);
    let sticky=/a/y; sticky.lastIndex=1;
    print(show("aba".split(sticky)), sticky.lastIndex);
    let empty=/(?:)/g; empty.lastIndex=1;
    print(show("ab".split(empty)), empty.lastIndex);
    print(show("a1b".split(/(\d)/)));
    print(show("ab".split(/(a)?(b)/)));
    print(show("a😀b".split("")));
    print(show("a😀b".split(/(?:)/)));
    print(show("a,b".split(",",NaN)));
    print(show("a,b".split(null)));
    print(show("a1b2c".split(/(\d)/,3)));
    print(show("".split(/(?:)/)));
    print(show("".split(/a/)));
    let rope="xy".repeat(100000).split(/x/);
    print(rope.length, rope[0]==="", rope[rope.length-1]==="y");
"#;

#[test]
fn split_matches_native_string_and_regex_rules() {
    assert_eq!(
        run(SPLIT_SCRIPT),
        [
            "1:97,1:98,1:99",
            "1:97,1:98",
            "1:97,1:98,1:99",
            "",
            "e",
            "3:97",
            "11:97",
            "",
            "e,1:98,e 1",
            "e,1:98,e 1",
            "1:97,1:98 1",
            "1:97,1:49,1:98",
            "e,1:97,1:98,e",
            "1:97,1:55357,1:56832,1:98",
            "1:97,1:55357,1:56832,1:98",
            "",
            "3:97",
            "1:97,1:49,1:98",
            "",
            "e",
            "100001 true true",
        ]
    );
}

#[test]
#[ignore = "requires NATIVE_JSC pointing at a JavaScriptCore shell"]
fn native_split_matches() {
    let expected = native_output(SPLIT_SCRIPT);
    let mut actual = String::new();
    for line in run(SPLIT_SCRIPT) {
        actual.push_str(&line);
        actual.push('\n');
    }
    assert_eq!(actual, expected);
}

const BIG_SPLIT_SCRIPT: &str = r#"
    var bigString = "xy";
    while (bigString.length < 200000) bigString = bigString + bigString;
    if (bigString.length !== 262144) throw "bad input length";
    var result = bigString.split(/x/);
    if (result.length !== 131073) throw "bad result length";
    if (result[0] !== "") throw "bad first element";
    if (result[1] !== "y" || result[131072] !== "y") throw "bad edges";
    print("big split ok");
"#;

const BIG_SPLIT_CAPTURES_SCRIPT: &str = r#"
    var bigString = "xyz";
    while (bigString.length < 200000) bigString = bigString + bigString;
    if (bigString.length !== 393216) throw "bad input length";
    var result = bigString.split(/(x)(y)(z)/);
    if (result.length !== 524289) throw "bad result length";
    if (result[0] !== "") throw "bad first element";
    if (result[1] !== "x" || result[2] !== "y" || result[3] !== "z" || result[4] !== "")
        throw "bad first group";
    if (result[524285] !== "x" || result[524286] !== "y" || result[524287] !== "z" || result[524288] !== "")
        throw "bad last group";
    print("big split captures ok");
"#;

#[test]
fn split_handles_pinned_large_results() {
    assert_eq!(run(BIG_SPLIT_SCRIPT), ["big split ok"]);
    assert_eq!(run(BIG_SPLIT_CAPTURES_SCRIPT), ["big split captures ok"]);
}

#[test]
#[ignore = "requires NATIVE_JSC pointing at a JavaScriptCore shell"]
fn native_large_splits_match() {
    for script in [BIG_SPLIT_SCRIPT, BIG_SPLIT_CAPTURES_SCRIPT] {
        let mut actual = String::new();
        for line in run(script) {
            actual.push_str(&line);
            actual.push('\n');
        }
        assert_eq!(actual, native_output(script), "{script}");
    }
}
