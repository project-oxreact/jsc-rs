// SPDX-License-Identifier: BSD-3-Clause
//! `WebAssembly.Global` in compiled scripts: construction, `value` and `valueOf`, mutable globals
//! that scripts and instances alias, immutable ones that are copied, and globals that instances
//! import and export with the identities the engine gives them. The live tests compare the real
//! shell with the pinned native one.
//!
//! ```text
//! NATIVE_JSC=<path to jsc> WEBKIT_RELEASE=<release dir> \
//!     cargo test --test wasm_global_vm -- --include-ignored
//! ```

use jsc_rs::compiler::{Error as CompileError, compile};
use jsc_rs::interpreter::Error;
use std::process::Command;

/// The programs both shells run: the modules, then one independent statement per line, and what
/// the pinned native shell printed for them.
const CORPUS: &str = include_str!("wasm_global_vm/corpus.js");
const GOLDEN: &str = include_str!("wasm_global_vm/corpus.golden");

/// The corpus up to its first test, which defines the modules and helpers.
fn prelude() -> &'static str {
    let end = CORPUS.find("t('").expect("the corpus has tests");
    &CORPUS[..end]
}

fn program(body: &str) -> String {
    format!("{}\n{body}", prelude())
}

fn lines(source: &str) -> Vec<String> {
    let mut out = Vec::new();
    compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap()
        .execute_value_with_output(100_000_000, |args| {
            out.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        })
        .unwrap();
    out
}

fn refused(source: &str) -> bool {
    match compile(&source.encode_utf16().collect::<Vec<_>>()) {
        Err(CompileError::Unsupported { .. } | CompileError::Binding { .. }) => true,
        Err(other) => panic!("{source}: {other:?}"),
        Ok(script) => matches!(
            script.execute_value(100_000_000),
            Err(Error::Unsupported { .. })
        ),
    }
}

#[test]
fn the_corpus_prints_what_the_native_shell_printed() {
    let printed = lines(CORPUS).join("\n");
    let out: Vec<&str> = printed.lines().collect();
    let expected: Vec<&str> = GOLDEN.lines().collect();
    for (index, (got, want)) in out.iter().zip(&expected).enumerate() {
        assert_eq!(got, want, "output line {}", index + 1);
    }
    assert_eq!(out.len(), expected.len());
    assert!(expected.len() > 250, "{} lines", expected.len());
}

/// Programs over the corpus modules and what the native shell printed for each.
const PROGRAMS: &[(&str, &[&str])] = &[
    (
        r#"var e = inst(GEXP).exports; e.mi.value = 42; print(e.get_mi());
e.set_mi(-3); print(e.mi.value);
var g = new WebAssembly.Global({ value: 'i32', mutable: true }, 5);
var a = inst(GIMPI32, { env: { c: 1, m: g } }).exports, b = inst(GIMPI32, { env: { c: 2, m: g } }).exports;
a.set_m(77); print(b.get_m(), g.value);
g.value = 8; print(a.get_m(), b.get_m());
var x = inst(GEXP).exports, y = inst(GIMPM, { env: { m: x.mi } }).exports;
y.set_m(33); print(x.get_mi(), x.mi.value, y.m === x.mi);
var big = new WebAssembly.Global({ value: 'i64', mutable: true }, 6n), w = inst(GIMPI64, { env: { c: 1n, m: big } }).exports;
w.set_m(-1n); print(big.value); big.value = 2n ** 62n; print(w.get_m());
var f = new WebAssembly.Global({ value: 'f32', mutable: true }, 2.5), v = inst(GIMPF32, { env: { c: 1, m: f } }).exports;
v.set_m(0.1); print(f.value); f.value = 0.1; print(v.get_m());
var s = inst(GINIT, { env: { c: 5 } }).exports; print(s.get_d()); s.d.value = 100; print(s.get_d());"#,
        &[
            "42",
            "-3",
            "77 77",
            "8 8",
            "33 33 true",
            "-1",
            "4611686018427387904",
            "0.10000000149011612",
            "0.10000000149011612",
            "6",
            "100",
        ],
    ),
    (
        r#"var e = inst(GEXP).exports;
print(e.mi === e.mi2, e.ci === e.ci2, e.ci === e.ci, inst(GEXP).exports.mi === e.mi);
var c = new WebAssembly.Global({ value: 'i32' }, 13), m = new WebAssembly.Global({ value: 'i32', mutable: true }, 1);
var i = inst(GIMPI32, { env: { c: c, m: m } }).exports;
print(i.outc === c, i.outc2 === c, i.outm === m, i.outm2 === m);
var n = inst(GIMPI32, { env: { c: 7, m: m } }).exports;
print(n.outc.value, n.outc === n.outc2, n.outm === m);
var chain = inst(GIMPM, { env: { m: e.mi } }).exports; print(chain.m === e.mi);"#,
        &[
            "true false true false",
            "true true true true",
            "7 false true",
            "true",
        ],
    ),
    (
        r#"var g = new WebAssembly.Global({ value: 'i32' }, 1);
try { g.value = 2 } catch (e) { print(e.name, e instanceof TypeError, e.message) }
try { (function () { 'use strict'; g.value = 1 })() } catch (e) { print(e.name) }
try { g.value++ } catch (e) { print(e.name) }
var x = inst(GEXP).exports;
try { x.ci.value = 1 } catch (e) { print(e.name) }
try { inst(GIMPI32, { env: { c: 7, m: new WebAssembly.Global({ value: 'i32', mutable: true }) } }).exports.outc.value = 1 } catch (e) { print(e.name) }
print(g.value, x.ci.value);"#,
        &[
            "TypeError true WebAssembly.Global.prototype.value attempts to modify immutable global value",
            "TypeError",
            "TypeError",
            "TypeError",
            "TypeError",
            "1 7",
        ],
    ),
    (
        r#"function make(t, v) { return new WebAssembly.Global({ value: t, mutable: true }, v) }
print(make('i32', 5.9).value, make('i32', -5.9).value, make('i32', 4294967299).value, make('i32', 2147483648).value, make('i32', '12').value, make('i32', NaN).value);
print(make('i64', 2n ** 64n + 3n).value, make('i64', 2n ** 63n).value, make('i64', true).value, make('i64', '12').value);
print(make('f32', 1.1).value, make('f32', 1e40).value, make('f32', 1e-50).value, make('f32', '2.5').value);
print(make('f64', Math.PI).value, make('f64', null).value, make('f64', '0x10').value);
var g = make('i32'); g.value = 2147483648; print(g.value); g.value = -7.9; print(g.value); g.value = 'x'; print(g.value);
var h = make('i64'); h.value = -9n; print(h.value, typeof h.value);
var f = make('f32'); f.value = 0.1; print(f.value);
for (var bad of [function () { make('i64', 5) }, function () { make('i32', 1n) }, function () { make('i64').value = 1 }, function () { make('f64').value = 1n }, function () { make('i64', 'x') }]) { try { bad() } catch (e) { print(e.name + ': ' + e.message) } }"#,
        &[
            "5 -5 3 -2147483648 12 0",
            "3 -9223372036854775808 1 12",
            "1.100000023841858 Infinity 0 2.5",
            "3.141592653589793 0 16",
            "-2147483648",
            "-7",
            "0",
            "-9 bigint",
            "0.10000000149011612",
            "TypeError: Invalid argument type in ToBigInt operation",
            "TypeError: Conversion from 'BigInt' to 'number' is not allowed.",
            "TypeError: Invalid argument type in ToBigInt operation",
            "TypeError: Conversion from 'BigInt' to 'number' is not allowed.",
            "SyntaxError: Failed to parse String to BigInt",
        ],
    ),
    (
        r#"var i = new WebAssembly.Global({ value: 'i32' }, -8), f = new WebAssembly.Global({ value: 'f64' }, 2.5), b = new WebAssembly.Global({ value: 'i64' }, 3n);
print(i + 1, 1 + i, i + 'x', 'x' + f, '' + f, i + f, i - 1, f * 2, -f, +i, ~i, i % 3, i ** 2);
print(i >> 1, i >>> 28, i & 7, i | 1, i ^ 1, i << 1);
print(b + 1n, b + 'x', b * 2n, -b, ~b, b < 5n, b < 5, b == 3n, b == 3, b === 3n);
print(i < 0, 0 > i, i == -8, i == '-8', i === -8, i != -8, i == i, i == new WebAssembly.Global({ value: 'i32' }, -8));
print(String(i), `${f}`, i.valueOf(), b.valueOf(), typeof b.valueOf(), Number(b), BigInt(b), BigInt(i), Math.max(i, f), isNaN(i), !!new WebAssembly.Global({ value: 'i32' }, 0));
print(parseInt(i), JSON.stringify(f), JSON.stringify({ a: f.value }), JSON.stringify([i]), [i, f].join());
var u = new Uint8Array(2); u[0] = new WebAssembly.Global({ value: 'i32' }, 7); print(u[0]);
var o = {}; o[i] = 1; print(Object.keys(o).join(), typeof i);
var n = new WebAssembly.Global({ value: 'i32', mutable: true }, 0), total = 0;
while (n < 3) { n.value = n.value + 1; total += n } print(total, n.value);
if (i < 0) print('negative'); if (i == -8) print('equal'); if (i != -8) print('unequal'); if (f >= 2.5) print('at least'); if (b > 2n) print('big');
var s64 = new WebAssembly.Global({ value: 'i64' }, 5n), t64 = new WebAssembly.Global({ value: 'i64', mutable: true }, s64);
print(t64.value); t64.value = new WebAssembly.Global({ value: 'i64' }, 7n); print(t64.value);
for (var bad of [function () { return +b }, function () { return b + 1 }, function () { return b * 2 }, function () { return Math.max(b, 1) }]) { try { print(bad()) } catch (e) { print(e.name) } }"#,
        &[
            "-7 -7 -8x x2.5 2.5 -5.5 -9 5 -2.5 -8 7 -2 64",
            "-4 15 0 -7 -7 -16",
            "4 3x 6 -3 -4 true true true true false",
            "true true true true false false true false",
            "[object WebAssembly.Global] [object WebAssembly.Global] -8 3 bigint 3 3 -8 2.5 false true",
            "NaN {} {\"a\":2.5} [{}] [object WebAssembly.Global],[object WebAssembly.Global]",
            "7",
            "[object WebAssembly.Global] object",
            "6 3",
            "negative",
            "equal",
            "at least",
            "big",
            "5",
            "7",
            "TypeError",
            "TypeError",
            "TypeError",
            "TypeError",
        ],
    ),
    (
        r#"var e = inst(GEXP).exports, g = e.mi; e = null;
for (var i = 0; i < 300; i++) inst(GEXP);
g.value = 4; print(g.value);
var m = new WebAssembly.Global({ value: 'i32', mutable: true }, 2), k = inst(GIMPM, { env: { m: m } }), x = k.exports; k = null;
for (var i = 0; i < 300; i++) inst(GEXP);
x.set_m(6); print(m.value, x.m === m);
var held = []; for (var i = 0; i < 2000; i++) held.push(new WebAssembly.Global({ value: 'f64', mutable: true }, i));
for (var i = 0; i < 20000; i++) new WebAssembly.Global({ value: 'i64', mutable: true }, 1n);
var sum = 0; for (var i = 0; i < 2000; i++) sum += held[i].value; print(sum);
var shared = new WebAssembly.Global({ value: 'i32', mutable: true }, 2), es = [];
for (var i = 0; i < 40; i++) es.push(inst(GIMPM, { env: { m: shared } }).exports);
es[39].set_m(9); print(es[0].get_m(), shared.value);
var mem = new WebAssembly.Memory({ initial: 1, maximum: 2 }), z = inst(GEXP).exports;
mem.grow(1); z.mi.value = 3; print(new Uint8Array(mem.buffer).length, z.get_mi());"#,
        &["4", "6 true", "1999000", "9 9", "131072 3"],
    ),
];

fn check(index: usize) {
    let (body, expected) = PROGRAMS[index];
    assert_eq!(lines(&program(body)), expected, "{body}");
}

#[test]
fn mutable_globals_alias_between_script_and_instances() {
    check(0);
}

#[test]
fn exported_globals_have_the_identities_the_engine_gives_them() {
    check(1);
}

#[test]
fn writes_to_immutable_globals_throw_in_every_mode() {
    check(2);
}

#[test]
fn values_convert_for_the_type_of_the_global() {
    check(3);
}

#[test]
fn a_global_is_its_value_in_expressions() {
    check(4);
}

#[test]
fn globals_and_instances_keep_each_other_alive_and_are_collected() {
    check(5);
}

/// Programs that run natively and require an unsupported interface here.
const REFUSED: &[&str] = &[
    // Globals of reference types hold script values the executor has none for.
    "new WebAssembly.Global({ value: 'funcref' })",
    "new WebAssembly.Global({ value: 'anyfunc' }, null)",
    "new WebAssembly.Global({ value: 'externref', mutable: true }, 5)",
    "print(inst(GEXT).exports.x.value)",
    "inst(GREF, { env: { r: null } })",
    // The prototype members are not function values here.
    "var g = new WebAssembly.Global({ value: 'i32' }); print(typeof g.valueOf)",
    "var g = new WebAssembly.Global({ value: 'i32' }, 4); var f = g.valueOf; print(f.call(g))",
    "print(typeof WebAssembly.Global)",
    "print(new WebAssembly.Global({ value: 'i32' }) instanceof WebAssembly.Global)",
    "print(Object.getPrototypeOf(new WebAssembly.Global({ value: 'i32' })))",
    // for-in lists the prototype's enumerable members, `value` and `valueOf`.
    "var n = 0; for (var k in new WebAssembly.Global({ value: 'i32' })) n++; print(n)",
    // A member the script gave the global would run in place of the conversion.
    "var g = new WebAssembly.Global({ value: 'i32' }, 1); g.valueOf = function () { return 9 }; print(g + 1)",
    "var g = new WebAssembly.Global({ value: 'i32' }, 1); g.toString = function () { return 'x' }; print(String(g))",
    // A BigInt where a builtin wants a number, which it cannot read as one.
    "print(String.fromCharCode(new WebAssembly.Global({ value: 'i64' }, 65n)))",
    "print('abc'.charAt(new WebAssembly.Global({ value: 'i64' }, 1n)))",
];

#[test]
fn unsupported_paths_fail_explicitly() {
    for &body in REFUSED {
        assert!(refused(&program(body)), "{body}");
    }
}

#[test]
fn a_global_the_script_gave_a_member_still_calls_it() {
    // The script's own method is the callee, and the engine runs it.
    let out = lines(&program(
        "var g = new WebAssembly.Global({ value: 'i32' }, 1); g.valueOf = function () { return 9 }; print(g.valueOf());",
    ));
    assert_eq!(out, ["9"]);
}

#[test]
fn a_global_the_script_gave_a_valueof_converts_through_it() {
    // Unary plus and Number() run the method as an ordinary call.
    let out = lines(&program(
        "var g = new WebAssembly.Global({ value: 'i32' }, 1); g.valueOf = function () { return 9 }; print(+g, Number(g));",
    ));
    assert_eq!(out, ["9 9"]);
}

#[test]
fn a_write_to_a_global_the_script_froze_still_reaches_the_setter() {
    // `value` is an accessor of the prototype, so freezing the object does not stop it.
    let out = lines(&program(
        "var g = new WebAssembly.Global({ value: 'i32', mutable: true }, 1); Object.freeze(g); g.value = 4; print(g.value, Object.isExtensible(g));",
    ));
    assert_eq!(out, ["4 false"]);
}

// ---------------------------------------------------------------------------------------
// Live comparison with the pinned native shell.
// ---------------------------------------------------------------------------------------

fn required(name: &str, value: Option<std::ffi::OsString>) -> std::ffi::OsString {
    value.unwrap_or_else(|| panic!("set {name} to run the live comparison"))
}

fn live_binaries() -> (std::ffi::OsString, std::path::PathBuf) {
    let native = required("NATIVE_JSC", std::env::var_os("NATIVE_JSC"));
    let release = required("WEBKIT_RELEASE", std::env::var_os("WEBKIT_RELEASE"));
    (native, std::path::Path::new(&release).join("lib"))
}

fn run_program(
    shell: &std::ffi::OsStr,
    library: Option<&std::path::Path>,
    file: &std::path::Path,
    extra: &[&str],
) -> String {
    let mut command = Command::new("timeout");
    command.arg("120s").arg(shell).args(extra).arg(file);
    if let Some(library) = library {
        command.env("LD_LIBRARY_PATH", library);
    }
    let output = command.output().expect("run the shell");
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{}: {}",
        shell.to_string_lossy(),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("UTF-8 output")
}

static PROGRAMS_WRITTEN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn program_file(program: &str) -> std::path::PathBuf {
    let number = PROGRAMS_WRITTEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let file = std::env::temp_dir().join(format!(
        "jsc_rs_wasm_global_vm_{}_{number}.js",
        std::process::id()
    ));
    std::fs::write(&file, program).expect("write the program");
    file
}

/// Run `program` in both shells and return the output they agree on.
fn compare_with_native(program: &str) -> String {
    let (native, library) = live_binaries();
    let file = program_file(program);
    let expected = run_program(&native, Some(&library), &file, &[]);
    let actual = run_program(
        env!("CARGO_BIN_EXE_jsc").as_ref(),
        None,
        &file,
        &["--max-instructions", "100000000"],
    );
    std::fs::remove_file(&file).expect("remove the program");
    assert_eq!(
        expected.lines().count(),
        actual.lines().count(),
        "line counts"
    );
    for (index, (want, got)) in expected.lines().zip(actual.lines()).enumerate() {
        assert_eq!(got, want, "output line {}", index + 1);
    }
    expected
}

/// The recorded output is what the pinned shell prints today, so it cannot rot, and the real
/// shell prints the same.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_corpus() {
    let expected = compare_with_native(CORPUS);
    assert_eq!(expected, GOLDEN, "the recorded output is stale");
}

/// The programs whose output the tests above spell out, so those expectations are native.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_programs() {
    for &(body, expected) in PROGRAMS {
        let printed = compare_with_native(&program(body));
        assert_eq!(printed.lines().collect::<Vec<_>>(), expected, "{body}");
    }
    for body in [
        "var g = new WebAssembly.Global({ value: 'i32', mutable: true }, 1); g.valueOf = function () { return 9 }; print(g.valueOf());",
        "var g = new WebAssembly.Global({ value: 'i32', mutable: true }, 1); Object.freeze(g); g.value = 4; print(g.value, Object.isExtensible(g));",
    ] {
        compare_with_native(&program(body));
    }
}

/// What this engine refuses is what the native shell runs, so each refusal marks a real gap.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_runs_what_this_engine_refuses() {
    let (native, library) = live_binaries();
    for &body in REFUSED {
        // The native shell runs the program to its end, whatever it throws.
        let wrapped =
            format!("try {{ {body} }} catch (e) {{ print('threw', e.name) }}\nprint('done')");
        let file = program_file(&program(&wrapped));
        let output = run_program(&native, Some(&library), &file, &[]);
        std::fs::remove_file(&file).expect("remove the program");
        assert!(output.ends_with("done\n"), "{body}: {output}");
    }
}
