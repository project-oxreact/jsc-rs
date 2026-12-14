// SPDX-License-Identifier: BSD-3-Clause
//! The description of a symbol and what is said about a symbol in an error.
//!
//! `Symbol(description)` keeps the description as the string it was given: a
//! long one is a rope that is never copied flat, `description` gives that rope
//! back, and `String(symbol)` joins the rest to it lazily. Only an error
//! message reads units of it, and no more than the first 2048 that the pinned
//! engine keeps of a message. A description that leaves no room for the rest
//! of the message changes the error the way the pinned engine changes it:
//! `Symbol` alone when `Symbol(...)` is longer than a string can be, and the
//! RangeError `Out of memory` when the message after it would be.
//!
//! The scripts print what the native shell printed for them, at sizes the
//! native shell can hold. The ignored test compares them with the native
//! shell live:
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test symbol_descriptions -- --ignored
//! ```
//!
//! It fails loudly when `NATIVE_JSC` or `WEBKIT_RELEASE` is unset or wrong, and
//! kills a shell that outlives its timeout. The sizes near the largest string
//! need gigabytes natively, so the Rust tests below pin those from the source.

use jsc_rs::compiler::{RuntimeValue, compile};
use jsc_rs::interpreter::Error;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Each script with the output the native shell gave for it. A script is a
/// preamble of definitions and one `show(...)` call per line. Each call runs in
/// a process of its own after the preamble, since several of them replace a
/// prototype method that cannot be put back, and the outputs are joined.
const SCRIPTS: &[(&str, &str, &str)] = &[(
    "cases",
    include_str!("symbol_descriptions/cases.js"),
    include_str!("symbol_descriptions/cases.txt"),
)];

/// The program for each `show(...)` line of `script`, led by its preamble.
fn cases(script: &str) -> Vec<String> {
    let preamble: Vec<&str> = script
        .lines()
        .filter(|line| !line.starts_with("show("))
        .collect();
    script
        .lines()
        .filter(|line| line.starts_with("show("))
        .map(|line| format!("{}\n{line}\n", preamble.join("\n")))
        .collect()
}

fn run_cases(script: &str, run: fn(&str) -> String) -> String {
    cases(script).iter().map(|case| run(case)).collect()
}

fn run_ours(script: &str) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_jsc"))
        .args(["-e", script])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn scripts_print_what_the_native_shell_printed() {
    for (name, script, expected) in SCRIPTS {
        assert_eq!(run_cases(script, run_ours), *expected, "{name}");
    }
}

fn native_jsc() -> PathBuf {
    let path = PathBuf::from(
        std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to the native jsc shell"),
    );
    assert!(
        path.is_file(),
        "NATIVE_JSC is not a file: {}",
        path.display()
    );
    path
}

/// Runs the native shell on `script` and kills it after a minute.
fn run_native(script: &str) -> String {
    let release = PathBuf::from(
        std::env::var_os("WEBKIT_RELEASE").expect("set WEBKIT_RELEASE to the WebKit release"),
    )
    .join("lib");
    assert!(
        release.is_dir(),
        "WEBKIT_RELEASE has no lib directory: {}",
        release.display()
    );
    let mut child = Command::new(native_jsc())
        .args(["-e", script])
        .env("LD_LIBRARY_PATH", release)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("native jsc starts");
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        if child.try_wait().unwrap().is_some() {
            break;
        }
        if Instant::now() >= deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("native jsc timed out");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn scripts_match_native_jsc() {
    for (name, script, expected) in SCRIPTS {
        let native = run_cases(script, run_native);
        assert_eq!(native, *expected, "{name}: stored output is stale");
        assert_eq!(run_cases(script, run_ours), native, "{name}");
    }
}

/// The text of the completion value, or why the run failed.
fn eval(source: &str) -> Result<RuntimeValue, Error> {
    compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap()
        .execute_value(5_000_000)
}

/// What a script that catches its own exception says. `describe(f)` is
/// `name: message` when `f` throws, and its result otherwise.
fn run(body: &str) -> String {
    let source = format!(
        "var MAX = 2147483647;
         function describe(f) {{
           try {{ return String(f()); }}
           catch (e) {{ return e.name + ': ' + e.message; }}
         }}
         {body}"
    );
    eval(&source)
        .unwrap_or_else(|e| panic!("{body}\n{e:?}"))
        .to_string()
}

#[test]
fn a_description_as_long_as_a_string_can_be_describes_the_symbol_for_an_error() {
    // The case of out-of-memory-while-describing-symbol-for-error.js, and the
    // `description` that comes back from it without a copy.
    assert_eq!(
        run("var a = '?'.repeat(MAX);
             var s = Symbol(a);
             describe(function () { new s(2); }) + '|' +
             (s.description === a) + '|' + s.description.length"),
        "TypeError: Symbol is not a constructor (evaluating 'new s(2)')|true|2147483647"
    );
}

#[test]
fn a_rope_that_cannot_be_resolved_is_an_out_of_memory_error() {
    // The case of check-symbol-description-oom.js.
    assert_eq!(
        run("var s0 = (-1).toLocaleString();
             var s1 = s0.padEnd(MAX, '  ');
             describe(function () { Symbol(s1); })
               + '|' + s1.length"),
        "RangeError: Out of memory|2147483647",
    );
    // A string made of several pieces counts as one that cannot be resolved,
    // and one that is only a repeat of a unit that fits a byte does not.
    assert_eq!(
        run("describe(function () { return Symbol('ab'.repeat(MAX >> 1)).description.length; })"),
        "RangeError: Out of memory"
    );
    assert_eq!(
        run("describe(function () { return Symbol('\\u0100'.repeat(MAX)).description.length; })"),
        "RangeError: Out of memory"
    );
    assert_eq!(
        run(
            "describe(function () { return Symbol('\\u0100'.repeat(1 << 30)).description.length; })"
        ),
        "1073741824"
    );
}

#[test]
fn a_long_rope_stays_a_rope_in_the_symbol() {
    // None of these resolves a rope: it would fail at once for the size.
    assert_eq!(
        run("var d = '-1'.padEnd(MAX - 100, '  ');
             var s = Symbol(d);
             [s.description === d, s.description.length,
              Object(s).description === d,
              String(s).length, s.toString().length].join()"),
        "true,2147483547,true,2147483555,2147483555"
    );
    assert_eq!(
        run("var s = Symbol('x'.repeat(1 << 30));
             var o = {}; o[s] = 1;
             [Object.getOwnPropertySymbols(o)[0] === s,
              Object.getOwnPropertySymbols(o)[0].description.length].join()"),
        "true,1073741824"
    );
}

#[test]
fn the_symbol_text_is_an_out_of_memory_error_when_it_is_too_long() {
    // `Symbol(` and `)` are eight units: the text fits up to MAX - 8.
    assert_eq!(
        run("describe(function () { return String(Symbol('x'.repeat(MAX - 8))).length; })"),
        "2147483647"
    );
    for text in [
        "String(s)",
        "Reflect.apply(String, null, [s])",
        "s.toString()",
        "Symbol.prototype.toString.call(s)",
        "[s].toLocaleString()",
    ] {
        assert_eq!(
            run(&format!(
                "var s = Symbol('x'.repeat(MAX - 7)); describe(function () {{ return {text}; }})"
            )),
            "RangeError: Out of memory",
            "{text}"
        );
    }
    // The text is not made for the conversions that refuse a symbol.
    assert_eq!(
        run("var s = Symbol('x'.repeat(MAX - 7));
             describe(function () { return '' + s; }) + '|' +
             describe(function () { return `${s}`; })"),
        "TypeError: Cannot convert a symbol to a string|TypeError: Cannot convert a symbol to a string"
    );
}

#[test]
fn the_error_for_a_symbol_follows_the_length_of_its_message() {
    // `Symbol(description)` is eight units more, and ` is not a constructor`
    // another 21. Past the first the description is only `Symbol`, and past
    // the second there is no message to make, so it is the RangeError. The
    // message that is made keeps 2048 units and then the source text.
    let kept = format!("TypeError|{}", 2048 + " (evaluating 'new s(1)')".len());
    let bare = format!(
        "TypeError|{}",
        "Symbol is not a constructor (evaluating 'new s(1)')".len()
    );
    for (extra, expected) in [
        (100, kept.as_str()),
        (29, kept.as_str()),
        (28, "RangeError|13"),
        (8, "RangeError|13"),
        (7, bare.as_str()),
        (0, bare.as_str()),
    ] {
        assert_eq!(
            run(&format!(
                "var s = Symbol('x'.repeat(MAX - {extra}));
                 try {{ new s(1); }} catch (e) {{ e.name + '|' + e.message.length; }}"
            )),
            expected,
            "MAX - {extra}"
        );
    }
}

#[test]
fn a_message_keeps_the_units_the_pinned_engine_keeps() {
    // 2048 of the description and the type, then the source text.
    let tail = " (evaluating 'new s(1)')";
    assert_eq!(
        run("var s = Symbol('x'.repeat(5000));
             var m = describe(function () { new s(1); });
             [m.length, m.slice(0, 20), m.slice(-24)].join('|')"),
        format!(
            "{}|TypeError: Symbol(xx|{tail}",
            "TypeError: ".len() + 2048 + tail.len()
        )
    );
    // A string that is the callee is quoted, and is cut the same way, and
    // the message is the RangeError when the quoted string leaves no room.
    assert_eq!(
        run("var s = 'y'.repeat(MAX - 23);
             describe(function () { new s(1); }).length"),
        ("TypeError: ".len() + 2048 + tail.len()).to_string()
    );
    assert_eq!(
        run("var s = 'y'.repeat(MAX - 22); describe(function () { new s(1); })"),
        "RangeError: Out of memory"
    );
}

#[test]
fn symbol_for_keeps_its_bound_on_the_key() {
    // A registered key is a flat string, and the host string limit is not
    // raised for it: a longer key is an explicit limit, not a copy.
    assert_eq!(
        run("var k = 'f'.repeat(1 << 18); Symbol.keyFor(Symbol.for(k)) === k"),
        "true"
    );
    assert_eq!(
        eval("Symbol.for('f'.repeat(1 << 21))").map(|v| v.to_string()),
        Err(Error::StringLimit)
    );
}

#[test]
fn a_description_costs_no_more_than_the_budget_of_the_calls() {
    // The size of the description is no part of the cost of making it.
    let small = "Symbol('x'.repeat(10)).description.length";
    let large = "Symbol('x'.repeat(MAX)).description.length";
    for budget in [200, 400] {
        let result = |source: &str| {
            compile(
                &format!("var MAX = 2147483647; {source}")
                    .encode_utf16()
                    .collect::<Vec<_>>(),
            )
            .unwrap()
            .execute_value(budget)
        };
        assert_eq!(
            result(large).map(|v| v.to_string()),
            Ok("2147483647".into())
        );
        assert_eq!(result(small).map(|v| v.to_string()), Ok("10".into()));
    }
}
