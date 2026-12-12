// SPDX-License-Identifier: BSD-3-Clause
//! `Map.prototype.forEach` and `Set.prototype.forEach` lowered to live
//! iterator bytecode, plus the unchanged array fast path.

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

#[test]
fn map_and_set_for_each_pass_callback_arguments_in_order() {
    assert_eq!(
        text(
            r#"
            var out = [];
            new Map([[1, "a"], [2, "b"]]).forEach(function (value, key, map) {
                out.push(value + ":" + key + ":" + map.size);
            });
            out.join()
            "#
        ),
        utf16("a:1:2,b:2:2")
    );
    assert_eq!(
        text(
            r#"
            var out = [];
            new Set([1, 2]).forEach(function (value, key, set) {
                out.push(value + ":" + key + ":" + set.size);
            });
            out.join()
            "#
        ),
        utf16("1:1:2,2:2:2")
    );
    assert_eq!(
        text(
            r#"
            var seen = [];
            new Set([1]).forEach(function (value) {
                seen.push(this.tag + ":" + value);
            }, {tag: "this"});
            seen.join()
            "#
        ),
        utf16("this:1")
    );
    assert_eq!(
        script("new Map().forEach(function () {})").execute(100_000),
        Ok(Word::UNDEFINED)
    );
    assert_eq!(
        script("new Set().forEach(function () {})").execute(100_000),
        Ok(Word::UNDEFINED)
    );
}

#[test]
fn collection_for_each_is_live_for_add_delete_and_clear() {
    assert_eq!(
        text(
            r#"
            var set = new Set([1, 2, 3]);
            var out = [];
            set.forEach(function (value) {
                out.push(value);
                if (value === 1) {
                    set.add(4);
                    set.delete(2);
                }
            });
            out.join()
            "#
        ),
        utf16("1,3,4")
    );
    assert_eq!(
        text(
            r#"
            var map = new Map([["a", 1], ["b", 2]]);
            var out = [];
            map.forEach(function (value, key) {
                out.push(key);
                if (key === "a") {
                    map.set("c", 3);
                }
            });
            out.join()
            "#
        ),
        utf16("a,b,c")
    );
    assert_eq!(
        text(
            r#"
            var set = new Set([1, 2, 3]);
            var out = [];
            set.forEach(function (value) {
                out.push(value);
                if (value === 1) {
                    set.clear();
                    set.add(5);
                }
            });
            out.join()
            "#
        ),
        utf16("1,5")
    );
    assert_eq!(
        text(
            r#"
            var set = new Set([1]);
            var out = [];
            set.forEach(function (value) {
                out.push(value);
                if (value === 1) {
                    set.add(2);
                    set.delete(1);
                }
            });
            out.join()
            "#
        ),
        utf16("1,2")
    );
}

#[test]
fn collection_for_each_handles_nan_nesting_exceptions_and_trailing_arguments() {
    assert_eq!(
        text(
            r#"
            var out = [];
            new Set([NaN, -0]).forEach(function (value) {
                out.push(typeof value + ":" + (value !== value ? "nan" : 1 / value));
            });
            out.join()
            "#
        ),
        utf16("number:nan,number:Infinity")
    );
    assert_eq!(
        text(
            r#"
            var out = [];
            new Map([[1, 2], [3, 4]]).forEach(function (value, key) {
                new Set(["a", "b"]).forEach(function (letter) {
                    out.push(key + "" + value + letter);
                });
            });
            out.join()
            "#
        ),
        utf16("12a,12b,34a,34b")
    );
    assert_eq!(
        text(
            r#"
            var out = [];
            try {
                new Set([1, 2]).forEach(function (value) {
                    out.push(value);
                    if (value === 2) throw new Error("boom");
                });
            } catch (error) {
                out.push(error.message);
            }
            out.join()
            "#
        ),
        utf16("1,2,boom")
    );
    assert_eq!(
        text(
            r#"
            var count = 0;
            new Set([1]).forEach(function () {}, {tag: 1}, count++);
            String(count)
            "#
        ),
        utf16("1")
    );
    for (source, expected) in [
        (
            "var e; try { new Map().forEach() } catch (x) { e = x.name + ':' + x.message } e",
            "TypeError:Map.prototype.forEach callback must be a function",
        ),
        (
            "var e; try { new Set().forEach(1) } catch (x) { e = x.name + ':' + x.message } e",
            "TypeError:Set.prototype.forEach callback must be a function",
        ),
    ] {
        assert_eq!(text(source), utf16(expected), "{source}");
    }
}

#[test]
fn array_for_each_fast_path_is_unchanged() {
    assert_eq!(
        text(
            r#"
            var out = [];
            [1, , 3].forEach(function (value, index) {
                out.push(value + ":" + index + ":" + this.tag);
            }, {tag: 9});
            out.join()
            "#
        ),
        utf16("1:0:9,3:2:9")
    );
    assert_eq!(
        text(
            r#"
            var array = [1, 2, 3];
            var out = [];
            array.forEach(function (value) {
                out.push(value);
                if (value === 1) {
                    array.push(4);
                    array[2] = 30;
                }
            });
            out.join() + "|" + array.join()
            "#
        ),
        utf16("1,2,30|1,2,30,4")
    );
    assert_eq!(
        script("[1, 2].forEach(function () {})").execute(100_000),
        Ok(Word::UNDEFINED)
    );
}

#[test]
fn collection_for_each_obeys_the_instruction_budget() {
    let result =
        script("var set = new Set([1]); set.forEach(function () { set.delete(1); set.add(1); })")
            .execute_value(10_000);
    assert!(
        matches!(result, Err(Error::BudgetExceeded(_))),
        "{result:?}"
    );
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
fn collection_for_each_matches_native_jsc() {
    let source = r#"
    function show(label, thunk) {
        try { print(label + '=' + String(thunk())); }
        catch (error) { print(label + '!' + error.name + ':' + error.message); }
    }
    show('mapArgs', function () {
        var out = [];
        new Map([[1, 'a'], [2, 'b']]).forEach(function (value, key, map) {
            out.push(value + ':' + key + ':' + map.size);
        });
        return out.join();
    });
    show('setArgs', function () {
        var out = [];
        new Set([1, 2]).forEach(function (value, key, set) {
            out.push(value + ':' + key + ':' + set.size);
        });
        return out.join();
    });
    show('thisArg', function () {
        var out = [];
        new Set([1]).forEach(function (value) { out.push(this.tag + value); }, {tag: 't'});
        return out.join();
    });
    show('addDelete', function () {
        var set = new Set([1, 2, 3]), out = [];
        set.forEach(function (value) {
            out.push(value);
            if (value === 1) { set.add(4); set.delete(2); }
        });
        return out.join();
    });
    show('mapAdd', function () {
        var map = new Map([['a', 1], ['b', 2]]), out = [];
        map.forEach(function (value, key) {
            out.push(key);
            if (key === 'a') map.set('c', 3);
        });
        return out.join();
    });
    show('clearAdd', function () {
        var set = new Set([1, 2, 3]), out = [];
        set.forEach(function (value) {
            out.push(value);
            if (value === 1) { set.clear(); set.add(5); }
        });
        return out.join();
    });
    show('removeCurrent', function () {
        var set = new Set([1]), out = [];
        set.forEach(function (value) {
            out.push(value);
            if (value === 1) { set.add(2); set.delete(1); }
        });
        return out.join();
    });
    show('nan', function () {
        var out = [];
        new Set([NaN, -0]).forEach(function (value) {
            out.push(value !== value ? 'nan' : 1 / value);
        });
        return out.join();
    });
    show('nested', function () {
        var out = [];
        new Map([[1, 2], [3, 4]]).forEach(function (value, key) {
            new Set(['a', 'b']).forEach(function (letter) {
                out.push(key + '' + value + letter);
            });
        });
        return out.join();
    });
    show('throwing', function () {
        var out = [];
        try {
            new Set([1, 2]).forEach(function (value) {
                out.push(value);
                if (value === 2) throw new Error('boom');
            });
        } catch (error) {
            out.push(error.message);
        }
        return out.join();
    });
    show('trailing', function () {
        var count = 0;
        new Set([1]).forEach(function () {}, null, count++);
        return count;
    });
    show('missing', function () { return new Map().forEach(); });
    show('nonCallable', function () { return new Set().forEach(1); });
    show('array', function () {
        var out = [];
        [1, , 3].forEach(function (value, index) { out.push(value + ':' + index); });
        return out.join();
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
