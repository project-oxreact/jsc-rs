// SPDX-License-Identifier: BSD-3-Clause
//! The names that an object literal gives the functions under a computed key.
//!
//! `{[key]() {}}`, `{[key]: function () {}}`, an arrow, a class, an accessor and
//! an async or generator method take their `name` from the key, as
//! `SetFunctionName` does: a string or number is the name, a symbol is its
//! description in brackets, and a symbol without one is the empty name. A
//! function that has a name of its own keeps it, and so does one that is not
//! written in the literal. The key converts once. It converts before the value
//! when the value is an anonymous function or class definition, which needs
//! the name, and after it for any other value, as the pinned engine orders
//! them. `Function.prototype.bind` reads the name that the function was made
//! with and not the one a key gave it, until a script redefines `name`.
//!
//! The scripts print what the native shell printed for them. The ignored test
//! compares them with the native shell live:
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test computed_function_names -- --ignored
//! ```
//!
//! It fails loudly when `NATIVE_JSC` or `WEBKIT_RELEASE` is unset or wrong, and
//! kills a shell that outlives its timeout.

use jsc_rs::compiler::compile;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Each script with the output the native shell gave for it. A script is a
/// preamble of definitions and one `show(...)` call per line. Each call runs in
/// a process of its own after the preamble, since several of them replace a
/// prototype method that cannot be put back, and the outputs are joined.
const SCRIPTS: &[(&str, &str, &str)] = &[(
    "cases",
    include_str!("computed_function_names/cases.js"),
    include_str!("computed_function_names/cases.txt"),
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

/// The text of the completion value of `source` in the embedding, where the
/// shell's `print` and `gc` do not exist.
fn embedded(source: &str) -> String {
    compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap()
        .execute_value(1_000_000)
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"))
        .to_string()
}

#[test]
fn the_embedding_names_computed_functions_too() {
    assert_eq!(
        embedded(
            "var s = Symbol('d'), k = 'key';
             var o = { [k]() {}, [s]: function () {}, [3]: () => 1, get [k + 'g']() { return 1; }, [k + 'c']: class {} };
             [o.key.name, o[s].name, o[3].name,
              Object.getOwnPropertyDescriptor(o, 'keyg').get.name, o.keyc.name].join('|')"
        ),
        "key|[d]|3|get keyg|keyc"
    );
}

#[test]
fn a_key_converts_once_and_in_the_order_of_the_pinned_engine() {
    assert_eq!(
        embedded(
            "var log = [];
             var key = (name) => ({ toString() { log.push('key ' + name); return name; } });
             var o = { [key('a')]: (log.push('value a'), 1),
                       [key('b')]: function () { return 1; },
                       [key('c')]() {},
                       get [key('d')]() { return 1; },
                       [key('e')]: (log.push('value e'), () => 1) };
             log.join()"
        ),
        "value a,key a,key b,key c,key d,value e,key e"
    );
}

#[test]
fn a_function_is_named_once_for_each_literal() {
    // The same literal run again names the new functions, and a function that
    // an earlier run made keeps the name it had.
    assert_eq!(
        embedded(
            "function make(key) { return { [key]() {}, [key + 1]: function () {} }; }
             var a = make('a'), b = make('b');
             [a.a.name, a.a1.name, b.b.name, b.b1.name, make('a').a.name].join()"
        ),
        "a,a1,b,b1,a"
    );
}

#[test]
fn a_name_costs_a_few_instructions() {
    // Naming and noting the name of one function is two calls of the machine.
    let source = "var o = { ['a']() {}, ['b']: function () {}, get ['c']() { return 1; } }; o.a.name + o.b.name";
    let run = |budget| {
        compile(&source.encode_utf16().collect::<Vec<_>>())
            .unwrap()
            .execute_value(budget)
            .map(|v| v.to_string())
    };
    assert_eq!(run(300), Ok("ab".into()));
    assert!(matches!(
        run(10),
        Err(jsc_rs::interpreter::Error::BudgetExceeded(_))
    ));
}

#[test]
fn collected_functions_leave_nothing_of_their_names_behind() {
    let out = Command::new(env!("CARGO_BIN_EXE_jsc"))
        .args([
            "-e",
            "var keep;
             for (var round = 0; round < 40; round++) {
               for (var i = 0; i < 100; i++) { var o = { ['m' + i]() {}, ['f' + i]: function () {} }; if (i == 99) keep = o; }
               gc();
             }
             print(keep.m99.name, keep.f99.name, keep.m99.bind().name);",
        ])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(String::from_utf8(out.stdout).unwrap(), "m99 f99 bound \n");
}
