// SPDX-License-Identifier: BSD-3-Clause

//! Borrowed `BigInt.prototype.toString.call` with primitive and boxed BigInts:
//! receiver validation, observable radix conversion, throwing hooks and the
//! direct method form.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

const SCRIPT: &str = r#"
function show(label, fn) {
    try { print(label + ":" + JSON.stringify(fn())); }
    catch (e) { print(label + ":" + e.name + ":" + JSON.stringify(e.message)); }
}
const toString = BigInt.prototype.toString;
show("typeof", () => typeof toString);
show("direct", () => [(255n).toString(), Object(255n).toString()]);
show("callPrimitive", () => [toString.call(255n), toString.call(-255n, 2)]);
show("callBoxed", () => [toString.call(Object(255n)), toString.call(Object(255n), 16)]);
show("callUndefinedRadix", () => toString.call(255n, undefined));
show("callNullRadix", () => toString.call(255n, null));
show("callFractionRadix", () => toString.call(255n, 16.9));
show("callStringRadix", () => toString.call(255n, "16"));
show("callObjectRadix", () => {
    let log = [];
    let radix = { valueOf() { log.push("valueOf"); return 16; } };
    return [toString.call(255n, radix), log.join(",")];
});
show("callToStringRadix", () => {
    let log = [];
    let radix = { toString() { log.push("toString"); return "16"; } };
    return [toString.call(255n, radix), log.join(",")];
});
show("callToPrimitiveRadix", () => {
    let log = [];
    let radix = { [Symbol.toPrimitive](hint) { log.push(hint); return 16; } };
    return [toString.call(255n, radix), log.join(",")];
});
show("callValueOfThenToString", () => {
    let log = [];
    let radix = {
        valueOf() { log.push("valueOf"); return {}; },
        toString() { log.push("toString"); return "8"; }
    };
    return [toString.call(255n, radix), log.join(",")];
});
show("callThrowingRadix", () => {
    let radix = { valueOf() { throw new RangeError("radix"); } };
    return toString.call(255n, radix);
});
show("callBigIntRadix", () => toString.call(255n, 16n));
show("callSymbolRadix", () => toString.call(255n, Symbol("r")));
show("callBadRadix", () => toString.call(255n, 1));
show("receiverNumber", () => toString.call(1, 16));
show("receiverObject", () => toString.call({}, 16));
show("receiverNull", () => toString.call(null, 16));
show("receiverProto", () => toString.call(BigInt.prototype, 16));
show("receiverBeforeRadix", () => {
    let log = [];
    let radix = { valueOf() { log.push("radix"); return 16; } };
    try { toString.call({}, radix); } catch (e) {}
    return log.join(",");
});
show("wrapperIgnoresValueOf", () => {
    let wrapper = Object(255n);
    wrapper.valueOf = function () { return 16; };
    return toString.call(wrapper, 10);
});
show("storedAfterReplacement", () => {
    let original = BigInt.prototype.toString;
    BigInt.prototype.toString = function () { return "replaced"; };
    try {
        let direct = (255n).toString();
        let log = [];
        let radix = { valueOf() { log.push("radix"); return 2; } };
        return [direct, original.call(Object(255n), radix), log.join(",")];
    } finally {
        BigInt.prototype.toString = original;
    }
});
show("forwardedRadix", () => {
    let count = 0;
    let radix = { valueOf() { ++count; return 16; } };
    let saved = toString.bind(255n);
    return [toString.apply(255n, [radix]), Reflect.apply(toString, 255n, [radix]),
            saved(radix), count];
});
show("restored", () => [
    toString.call(Object(255n), 36),
    (255n).toString(16)
]);
"#;

const EXPECTED: &[&str] = &[
    r#"typeof:"function""#,
    r#"direct:["255","255"]"#,
    r#"callPrimitive:["255","-11111111"]"#,
    r#"callBoxed:["255","ff"]"#,
    r#"callUndefinedRadix:"255""#,
    r#"callNullRadix:RangeError:"toString() radix argument must be between 2 and 36""#,
    r#"callFractionRadix:"ff""#,
    r#"callStringRadix:"ff""#,
    r#"callObjectRadix:["ff","valueOf"]"#,
    r#"callToStringRadix:["ff","toString"]"#,
    r#"callToPrimitiveRadix:["ff","number"]"#,
    r#"callValueOfThenToString:["377","valueOf,toString"]"#,
    r#"callThrowingRadix:RangeError:"radix""#,
    r#"callBigIntRadix:TypeError:"Conversion from 'BigInt' to 'number' is not allowed.""#,
    r#"callSymbolRadix:TypeError:"Cannot convert a symbol to a number""#,
    r#"callBadRadix:RangeError:"toString() radix argument must be between 2 and 36""#,
    r#"receiverNumber:TypeError:"'this' value must be a BigInt or BigIntObject""#,
    r#"receiverObject:TypeError:"'this' value must be a BigInt or BigIntObject""#,
    r#"receiverNull:TypeError:"'this' value must be a BigInt or BigIntObject""#,
    r#"receiverProto:TypeError:"'this' value must be a BigInt or BigIntObject""#,
    r#"receiverBeforeRadix:"""#,
    r#"wrapperIgnoresValueOf:"255""#,
    r#"storedAfterReplacement:["replaced","11111111","radix"]"#,
    r#"forwardedRadix:["ff","ff","ff",3]"#,
    r#"restored:["73","ff"]"#,
];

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
        .expect("run BigInt toString shell")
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
fn bigint_to_string_matches_the_expected_transcript() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust BigInt toString", &output);
    let actual = String::from_utf8(output.stdout).expect("rust stdout is UTF-8");
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn bigint_to_string_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("native BigInt toString", &expected);
    assert_success("rust BigInt toString", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn bigint_to_string_corpus_matches_native() {
    let script = r#"
function show(label, fn) {
    try { print(label + ":" + JSON.stringify(fn())); }
    catch (e) { print(label + ":" + e.name + ":" + JSON.stringify(e.message)); }
}
const method = BigInt.prototype.toString;
const values = [0n, 1n, 255n, -255n, 12345678901234567890n];
const radices = [
    function () { return 2; },
    function () { return 8; },
    function () { return 10; },
    function () { return 16; },
    function () { return 36; },
    function () { return "16"; },
    function () { return undefined; },
    function () { return { valueOf() { return 16; } }; },
];
for (let v = 0; v < values.length; v++) {
    for (let r = 0; r < radices.length; r++) {
        show(v + ":" + r, function () {
            let radix = radices[r]();
            return [method.call(values[v], radix), values[v].toString(radix)];
        });
    }
}
"#;
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), script);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, script);
    assert_success("native BigInt toString corpus", &expected);
    assert_success("rust BigInt toString corpus", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
