// SPDX-License-Identifier: BSD-3-Clause
//! `Set.prototype` algebra over real `Set` and `Map` arguments.

use jsc_rs::compiler::{RuntimeValue, Script, compile};
use jsc_rs::interpreter::Error;
use jsc_rs::values::ValueBits as Word;
use std::process::Command;

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

fn value(source: &str) -> RuntimeValue {
    script(source).execute_value(100_000).unwrap()
}

fn text(source: &str) -> Vec<u16> {
    value(source).as_utf16().unwrap().to_vec()
}

fn utf16(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn shown(expression: &str) -> Vec<u16> {
    text(&format!("String({expression})"))
}

#[test]
fn set_algebra_results_follow_iteration_order() {
    for (expression, expected) in [
        (
            "Array.from(new Set([1, 2]).union(new Set([2, 3]))).join()",
            "1,2,3",
        ),
        (
            "Array.from(new Set([2, 3]).union(new Set([1, 2]))).join()",
            "2,3,1",
        ),
        (
            "Array.from(new Set([1, 2, 3]).intersection(new Set([3, 2]))).join()",
            "3,2",
        ),
        (
            "Array.from(new Set([2, 3]).intersection(new Set([3, 2, 1]))).join()",
            "2,3",
        ),
        (
            "Array.from(new Set([1, 2, 3]).difference(new Set([2]))).join()",
            "1,3",
        ),
        (
            "Array.from(new Set([1, 2]).symmetricDifference(new Set([2, 3, 4]))).join()",
            "1,3,4",
        ),
        (
            "Array.from(new Set([1, 3]).symmetricDifference(new Set([3, 2]))).join()",
            "1,2",
        ),
        (
            "Array.from(new Set([1, 2]).union(new Map([[2, 'a'], [4, 'b']]))).join()",
            "1,2,4",
        ),
        (
            "Array.from(new Set([1, 2, 3]).intersection(new Map([[3, 0], [2, 0]]))).join()",
            "3,2",
        ),
        (
            "Array.from(new Set([1, 2, 3]).difference(new Map([[2, 0]]))).join()",
            "1,3",
        ),
        (
            "Array.from(new Set([1, 2]).symmetricDifference(new Map([[2, 0], [4, 0]]))).join()",
            "1,4",
        ),
    ] {
        assert_eq!(shown(expression), utf16(expected), "{expression}");
    }
}

#[test]
fn set_algebra_predicates_match_real_sets_and_maps() {
    for (expression, expected) in [
        ("new Set().isSubsetOf(new Set())", true),
        ("new Set([1, 2]).isSubsetOf(new Set([2, 1, 3]))", true),
        ("new Set([1, 2]).isSubsetOf(new Set([1]))", false),
        ("new Set([1, 2, 3]).isSupersetOf(new Set([2, 1]))", true),
        ("new Set([1]).isSupersetOf(new Set([1, 2]))", false),
        ("new Set([1, 2]).isDisjointFrom(new Set([3, 4]))", true),
        ("new Set([1, 2]).isDisjointFrom(new Set([2, 3]))", false),
        (
            "new Set([1, 2]).isSubsetOf(new Map([[2, 0], [1, 0], [3, 0]]))",
            true,
        ),
        (
            "new Set([1, 2, 3]).isSupersetOf(new Map([[2, 0], [1, 0]]))",
            true,
        ),
        ("new Set([1, 2]).isDisjointFrom(new Map([[3, 0]]))", true),
        ("new Set([1, 2]).isDisjointFrom(new Map([[2, 0]]))", false),
    ] {
        assert_eq!(
            script(&format!("{expression} ? 1 : 0")).execute(100_000),
            Ok(Word::from_i32(if expected { 1 } else { 0 })),
            "{expression}"
        );
    }
}

#[test]
fn set_algebra_uses_same_value_zero() {
    assert_eq!(
        text(
            r#"
            var a = {};
            var b = {};
            [
                new Set([NaN]).union(new Set([NaN])).size,
                new Set([-0]).union(new Set([0])).size,
                new Set(["x"]).union(new Set(["x"])).size,
                new Set([a]).union(new Set([a])).size,
                new Set([a]).intersection(new Set([b])).size,
                new Set([a, b]).difference(new Set([a])).size,
                new Set([NaN]).symmetricDifference(new Set([NaN])).size
            ].join()
            "#
        ),
        utf16("1,1,1,1,0,1,0")
    );
    assert_eq!(
        text(
            r#"
            var n = new Set([NaN]).union(new Set([NaN]));
            [n.has(NaN), 1 / Array.from(new Set([-0]).union(new Set([0])))[0]].join()
            "#
        ),
        utf16("true,Infinity")
    );
}

#[test]
fn set_algebra_distinguishes_bigints_from_other_primitive_keys() {
    assert_eq!(
        text(
            r#"
            var big = 1n;
            var again = BigInt(1);
            [
                new Set([big]).union(new Set([again])).size,
                new Set([big]).union(new Set([1])).size,
                new Set([big]).union(new Set(["1"])).size,
                new Set([big]).intersection(new Set([again, 1, "1"])).size,
                Array.from(new Set([big, 1, "1"]).difference(new Set([again]))).join(","),
                new Set([big]).isSubsetOf(new Map([[again, 0]])),
                new Set([1, "1"]).isDisjointFrom(new Set([big]))
            ].join("|")
            "#
        ),
        utf16("1|2|2|1|1,1|true|true")
    );
}

#[test]
fn set_algebra_guards_unsupported_set_like_protocols() {
    for source in [
        "new Set([1]).union({})",
        "new Set([1]).intersection({ size: 0, has: function () {}, keys: function () {} })",
        "new Set([1]).difference([1])",
        "new Set([1]).isSubsetOf({})",
        "new Set([1]).isSupersetOf({})",
        "new Set([1]).isDisjointFrom({})",
    ] {
        let result = compile(&source.encode_utf16().collect::<Vec<_>>())
            .unwrap()
            .execute_value(100_000);
        assert!(
            matches!(
                result,
                Err(Error::Unsupported {
                    opcode: "op_call",
                    ..
                })
            ),
            "{source}: {result:?}"
        );
    }
    for (source, expected) in [
        (
            "var e; try { new Set([1]).union(1) } catch (x) { e = x.name + ':' + x.message } e",
            "TypeError:Set operation expects first argument to be an object",
        ),
        (
            "var e; try { new Set([1]).union() } catch (x) { e = x.name + ':' + x.message } e",
            "TypeError:Set operation expects first argument to be an object",
        ),
        (
            "var e; try { new Map().union(new Set()) } catch (x) { e = x.name + ':' + x.message } e",
            "TypeError:new Map().union is not a function. (In 'new Map().union(new Set())', 'new Map().union' is undefined)",
        ),
    ] {
        assert_eq!(text(source), utf16(expected), "{source}");
    }
}

fn native_jsc(source: &str) -> String {
    let native = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the pinned jsc shell");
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
        .expect("run native jsc");
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "native: {:?} {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn set_algebra_matches_native_jsc() {
    let source = r#"
    function show(label, thunk) {
        try { print(label + '=' + String(thunk())); }
        catch (error) { print(label + '!' + error.name + ':' + error.message); }
    }
    function arr(set) { return Array.from(set).join(','); }
    var a = {};
    var b = {};
    var set1 = new Set([1, 2, 3]);
    var set2 = new Set([2, 3, 4]);
    var map1 = new Map([['a', 1], ['b', 2], [a, b]]);
    show('union', function () { return arr(set1.union(set2)); });
    show('unionMap', function () { return arr(set1.union(map1)); });
    show('intersection', function () { return arr(set1.intersection(set2)); });
    show('intersectionMap', function () { return arr(set1.intersection(map1)); });
    show('difference', function () { return arr(set1.difference(set2)); });
    show('differenceMap', function () { return arr(set1.difference(map1)); });
    show('symmetric', function () { return arr(set1.symmetricDifference(set2)); });
    show('symmetricMap', function () { return arr(set1.symmetricDifference(map1)); });
    show('subset', function () { return new Set([1, 2]).isSubsetOf(map1); });
    show('superset', function () { return new Set([1, 2, 'a', 'b', a, b]).isSupersetOf(map1); });
    show('disjoint', function () { return new Set([1, 2]).isDisjointFrom(map1); });
    show('nan', function () { return new Set([NaN]).union(new Set([NaN])).size; });
    show('zero', function () { return 1 / Array.from(new Set([-0]).union(new Set([0])))[0]; });
    show('objects', function () {
        return [new Set([a]).intersection(new Set([a, b])).size,
            new Set([a]).intersection(new Set([b])).size].join(',');
    });
    show('primitive', function () { return new Set([1]).union(1); });
    show('missing', function () { return new Set([1]).union(); });
    show('mapReceiver', function () { return new Map().union(new Set()); });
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
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn set_iteration_reference_is_an_explicit_unsupported_case() {
    let root = std::path::PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE").expect("WEBKIT_SOURCE must name the pinned checkout"),
    );
    let path = root.join("JSTests/stress/set-iteration-reference.js");
    assert!(path.is_file(), "missing {}", path.display());
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = std::path::PathBuf::from(release).join("lib");
    let native = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the pinned jsc shell");
    let reference = Command::new("timeout")
        .arg("30s")
        .env("LD_LIBRARY_PATH", lib)
        .arg(&native)
        .arg(&path)
        .output()
        .expect("run native jsc");
    assert!(
        reference.status.success() && reference.stderr.is_empty(),
        "native: {:?} {}",
        reference.status,
        String::from_utf8_lossy(&reference.stderr)
    );
    let result = Command::new("timeout")
        .arg("30s")
        .arg(env!("CARGO_BIN_EXE_jsc"))
        .arg(&path)
        .output()
        .expect("run Rust shell");
    assert!(!result.status.success());
    assert!(
        String::from_utf8_lossy(&result.stderr).contains("Unsupported"),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}
