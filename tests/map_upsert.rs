// SPDX-License-Identifier: BSD-3-Clause
//! `Map.prototype.getOrInsert` and `getOrInsertComputed` through the compiler.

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
fn get_or_insert_keeps_existing_values_and_order() {
    assert_eq!(
        text(
            r#"
            var map = new Map();
            var out = [];
            out.push(map.getOrInsert("a", 1));
            out.push(map.getOrInsert("a", 2));
            out.push(map.getOrInsert("b", 3));
            out.push(map.getOrInsert("b", 2));
            out.push(Array.from(map).join());
            out.join("|")
            "#
        ),
        utf16("1|1|3|3|a,1,b,3")
    );
    assert_eq!(
        text(
            r#"
            var map = new Map([["u", undefined], ["n", null]]);
            [
                map.getOrInsert("u", 5),
                map.get("u"),
                map.getOrInsert("n", 6),
                map.getOrInsert("missing")
            ].join("|")
            "#
        ),
        utf16("|||")
    );
}

#[test]
fn get_or_insert_uses_canonical_map_keys() {
    assert_eq!(
        text(
            r#"
            var map = new Map();
            map.getOrInsert(-0, "zero");
            map.getOrInsert(NaN, "nan");
            var key = {};
            map.getOrInsert(key, "object");
            [
                map.has(0), map.get(0),
                map.has(NaN), map.get(NaN),
                map.getOrInsert(key, "other"),
                map.getOrInsert({}, "other")
            ].join("|")
            "#
        ),
        utf16("true|zero|true|nan|object|other")
    );
}

#[test]
fn get_or_insert_computed_calls_only_for_absent_keys() {
    assert_eq!(
        text(
            r#"
            var map = new Map();
            var out = [];
            out.push(map.getOrInsertComputed("a", function (key) {
                out.push("call:" + key);
                return 1;
            }));
            out.push(map.getOrInsertComputed("a", function () {
                out.push("not-called");
                return 2;
            }));
            out.push(Array.from(map).join());
            out.join("|")
            "#
        ),
        utf16("call:a|1|1|a,1")
    );
    assert_eq!(
        text(
            r#"
            var map = new Map();
            var key = {};
            [
                map.getOrInsertComputed(key, function (seen) { return seen === key; }),
                map.getOrInsertComputed(NaN, function (seen) { return seen !== seen; }),
                map.getOrInsertComputed(-0, function (seen) { return 1 / seen; })
            ].join("|")
            "#
        ),
        utf16("true|true|Infinity")
    );
}

#[test]
fn get_or_insert_treats_bigint_keys_by_value_and_distinct_from_other_primitives() {
    assert_eq!(
        text(
            r#"
            var map = new Map();
            var one = 1n;
            var equal = BigInt(1);
            [
                map.getOrInsert(one, "one"),
                map.getOrInsert(equal, "other"),
                map.getOrInsert(1, "num"),
                map.getOrInsert("1", "str"),
                map.getOrInsertComputed(2n, function (key) { return String(key) + ":first"; }),
                map.getOrInsertComputed(BigInt(2), function () { return "bad"; }),
                map.getOrInsert(2, "num2"),
                map.getOrInsertComputed(2n + 0n, function () { return "bad"; }),
                map.size,
                Array.from(map).join()
            ].join("|")
            "#
        ),
        utf16("one|one|num|str|2:first|2:first|num2|2:first|5|1,one,1,num,1,str,2,2:first,2,num2")
    );
}

#[test]
fn get_or_insert_computed_handles_finite_mutations_during_callback() {
    // The callback inserts the same key; the native implementation then
    // overwrites that entry with the callback result.
    assert_eq!(
        text(
            r#"
            var map = new Map();
            var result = map.getOrInsertComputed("x", function (key) {
                map.set(key, 99);
                return 7;
            });
            result + "|" + map.get("x") + "|" + Array.from(map).join()
            "#
        ),
        utf16("7|7|x,7")
    );
    // Deleting the key during the callback makes the final insertion append
    // after the entries that remain.
    assert_eq!(
        text(
            r#"
            var map = new Map([["a", 1], ["b", 2]]);
            map.getOrInsertComputed("c", function (key) {
                map.delete("a");
                return 9;
            });
            Array.from(map).join()
            "#
        ),
        utf16("b,2,c,9")
    );
    // A bounded clear/add cycle observes the final map only.
    assert_eq!(
        text(
            r#"
            var map = new Map([["a", 1], ["b", 2]]);
            map.getOrInsertComputed("c", function (key) {
                map.clear();
                map.set("z", 0);
                return 3;
            });
            Array.from(map).join()
            "#
        ),
        utf16("z,0,c,3")
    );
}

#[test]
fn get_or_insert_computed_errors_and_argument_evaluation() {
    for (source, expected) in [
        (
            "var e; try { new Map().getOrInsertComputed(1, 2) } catch (x) { e = x.name + ':' + x.message } e",
            "TypeError:Map.prototype.getOrInsertComputed requires the callback argument to be callable.",
        ),
        (
            "var e; try { new Map().getOrInsertComputed(1) } catch (x) { e = x.name + ':' + x.message } e",
            "TypeError:Map.prototype.getOrInsertComputed requires the callback argument to be callable.",
        ),
        (
            "var e; var m = new Map([['a', 1]]); try { m.getOrInsertComputed('a', 2) } catch (x) { e = x.name + ':' + x.message } e",
            "TypeError:Map.prototype.getOrInsertComputed requires the callback argument to be callable.",
        ),
        (
            "var e; try { new Set().getOrInsertComputed(1, function () {}) } catch (x) { e = x.name + ':' + x.message } e",
            "TypeError:new Set().getOrInsertComputed is not a function. (In 'new Set().getOrInsertComputed(1, function () {})', 'new Set().getOrInsertComputed' is undefined)",
        ),
    ] {
        assert_eq!(text(source), utf16(expected), "{source}");
    }
    assert_eq!(
        text(
            r#"
            var evaluated = 0;
            var map = new Map();
            map.getOrInsertComputed("a", function (key) {
                return key;
            }, evaluated++);
            map.getOrInsert("b", 2, evaluated++);
            String(evaluated)
            "#
        ),
        utf16("2")
    );
    assert_eq!(
        text(
            r#"
            var map = new Map();
            var out = [];
            try {
                map.getOrInsertComputed("a", function () { throw new Error("boom"); });
            } catch (error) {
                out.push(error.message);
            }
            out.push(map.has("a"));
            out.join("|")
            "#
        ),
        utf16("boom|false")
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
fn map_upsert_matches_native_jsc() {
    let source = r#"
    function show(label, thunk) {
        try { print(label + '=' + String(thunk())); }
        catch (error) { print(label + '!' + error.name + ':' + error.message); }
    }
    show('get', function () {
        var map = new Map();
        return [map.getOrInsert('a', 1), map.getOrInsert('a', 2),
            map.getOrInsert('b', 3), Array.from(map).join()].join('|');
    });
    show('undefined', function () {
        var map = new Map([['u', undefined]]);
        return [map.getOrInsert('u', 5), map.get('u'), map.getOrInsert('x')].join('|');
    });
    show('keys', function () {
        var map = new Map(), key = {};
        return [map.getOrInsert(-0, 'zero'), map.has(0), map.get(0),
            map.getOrInsert(NaN, 'nan'), map.has(NaN),
            map.getOrInsert(key, 'object'), map.getOrInsert(key, 'other'),
            map.getOrInsert({}, 'other')].join('|');
    });
    show('computed', function () {
        var map = new Map(), out = [];
        out.push(map.getOrInsertComputed('a', function (key) { return key + '1'; }));
        out.push(map.getOrInsertComputed('a', function () { return 'bad'; }));
        out.push(map.getOrInsertComputed(-0, function (key) { return 1 / key; }));
        out.push(map.getOrInsertComputed(NaN, function (key) { return key !== key; }));
        out.push(Array.from(map).join());
        return out.join('|');
    });
    show('sameKeyMutation', function () {
        var map = new Map();
        var result = map.getOrInsertComputed('x', function (key) {
            map.set(key, 99);
            return 7;
        });
        return result + '|' + map.get('x') + '|' + Array.from(map).join();
    });
    show('deleteMutation', function () {
        var map = new Map([['a', 1], ['b', 2]]);
        map.getOrInsertComputed('c', function () { map.delete('a'); return 9; });
        return Array.from(map).join();
    });
    show('clearMutation', function () {
        var map = new Map([['a', 1], ['b', 2]]);
        map.getOrInsertComputed('c', function () {
            map.clear();
            map.set('z', 0);
            return 3;
        });
        return Array.from(map).join();
    });
    show('throwing', function () {
        var map = new Map(), out = [];
        try {
            map.getOrInsertComputed('a', function () { throw new Error('boom'); });
        } catch (error) {
            out.push(error.message);
        }
        out.push(map.has('a'));
        return out.join('|');
    });
    show('nonCallable', function () { return new Map().getOrInsertComputed(1, 2); });
    show('missingCallback', function () { return new Map().getOrInsertComputed(1); });
    show('setReceiver', function () { return new Set().getOrInsertComputed(1, function () {}); });
    show('evaluated', function () {
        var map = new Map(), count = 0;
        map.getOrInsertComputed('a', function (key) { return key; }, count++);
        map.getOrInsert('b', 2, count++);
        return count;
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
fn upstream_map_upsert_scripts_match_native() {
    let root = std::path::PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE").expect("WEBKIT_SOURCE must name the pinned checkout"),
    );
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = std::path::PathBuf::from(release).join("lib");
    let native =
        std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the bounded jsc shell");
    for name in ["map-getOrInsert.js", "map-getOrInsertComputed.js"] {
        let path = root.join("JSTests/stress").join(name);
        assert!(path.is_file(), "missing {}", path.display());
        let run = |shell: &std::ffi::OsStr, bounded: bool| {
            let mut command = Command::new("timeout");
            command.args(["30s"]).arg(shell).arg(&path);
            if bounded {
                command.env("LD_LIBRARY_PATH", &lib);
            }
            let output = command.output().expect("run map upsert test");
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
