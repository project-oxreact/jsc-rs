// SPDX-License-Identifier: BSD-3-Clause
//! `WebAssembly.Global` of the reference types in compiled scripts: `externref` globals that hold any
//! script value, `funcref` (and `anyfunc`) globals that hold `null` or an exported function, and
//! what they do as constructed objects, as the globals instances define, import and export, in
//! wasm code that moves them between globals and tables, and through `WebAssembly.instantiate`.
//! The live tests compare the real shell with the pinned native one.
//!
//! ```text
//! NATIVE_JSC=<path to jsc> WEBKIT_RELEASE=<release dir> \
//!     cargo test --test wasm_ref_global_vm -- --include-ignored
//! ```

use jsc_rs::compiler::{Error as CompileError, compile};
use jsc_rs::interpreter::Error;
use std::process::Command;

/// The programs both shells run: the modules and helpers, then one independent statement per
/// line (the cases of promises last, which run one after another), and what the pinned native
/// shell printed for them.
const CORPUS: &str = include_str!("wasm_ref_global_vm/corpus.js");
const GOLDEN: &str = include_str!("wasm_ref_global_vm/corpus.golden");

/// The corpus up to its first test, which defines the modules and helpers.
fn prelude() -> &'static str {
    let end = CORPUS.find("\nt('").expect("the corpus has tests");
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
    assert!(expected.len() > 230, "{} lines", expected.len());
}

/// Programs over the corpus modules and what the native shell printed for each.
const PROGRAMS: &[(&str, &[&str])] = &[
    (
        r#"var o = { id: 1 };
var m = G('externref', true), e = E({ x: o, m: m });
print(e.x.value === o, m.value, e.mnull());
e.mx(); print(m.value === o, e.m.value === o, e.mnull());
e.tabm(); print(e.tab.get(1) === o, e.tab.get(0));
e.tab.set(0, 'a'); e.mtab(); print(m.value, e.mnull());
e.mnullify(); print(m.value, e.mnull());
m.value = undefined; print(e.mnull(), m.value);"#,
        &[
            "true undefined 0",
            "true true 0",
            "true null",
            "a 0",
            "null 1",
            "0 undefined",
        ],
    ),
    (
        r#"var a = inst(FNCM).exports, b = inst(FNCM).exports;
print(a.g0.value === a.f0, a.g1.value, a.g2.value === a.f1, a.g1 === a.g1b, a.g0 === a.g0b);
a.g1.value = b.f1; print(a.g1.value === b.f1, a.g1.value === a.f1, a.g1null());
a.gtab(); print(a.calltab(), a.tab.get(0) === b.f1);
a.g1.value = a.f0; a.gtab(); print(a.calltab(), a.tab.get(0) === a.f0);
a.g1.value = null; print(a.g1null(), a.g1.value);
try { a.g1.value = function () {} } catch (e) { print(e.name, e.message) }"#,
        &[
            "true null true true false",
            "true false 0",
            "9 true",
            "7 true",
            "1 null",
            "TypeError Argument value did not match the reference type",
        ],
    ),
    (
        r#"var a = inst(FNCM).exports;
var g = G('funcref', false, a.f1);
var e = inst(IMPF, { e: { f: g } }).exports;
e.store(); print(e.call(), e.tab.get(0) === a.f1, e.f === g, e.g1.value === a.f1, e.fnull());
var p = inst(IMPF, { e: { f: a.f0 } }).exports; p.store(); print(p.call(), p.f.value === a.f0, p.f === p.f2);
try { inst(IMPF, { e: { f: G('funcref', true) } }) } catch (e) { print(e.name, e.message) }"#,
        &[
            "9 true true true 0",
            "7 true false",
            "LinkError imported global e:f must be a same mutability (evaluating 'new WebAssembly.Instance(new WebAssembly.Module(b),i)')",
        ],
    ),
    (
        r#"var o = {};
WebAssembly.instantiate(EXTM, { e: { x: o, m: G('externref', true) } }).then(function (r) {
  var e = r.instance.exports; print(e.x.value === o, e.d.value === o);
  return WebAssembly.instantiate(r.module, { e: { x: 5, m: e.m } });
}).then(function (i) { print(i.exports.x.value, i.exports.mnull()); }).catch(function (e) { print('failed', e.name) });
print('sync done');"#,
        &["sync done", "true true", "5 0"],
    ),
    (
        r#"var g = G('externref', true); var o = { g: g }; g.value = o; o = null; gc(); print(g.value.g === g);
var h = G('funcref', true, inst(FNCM).exports.f0); gc(); print(h.value());
var s = G('externref', false, 'str'); print(s.value, s + '!', s == 'str', typeof s.value);"#,
        &["true", "7", "str str! true string"],
    ),
    // A `valueOf` the script gave a global converts it, and the prototype's members are function
    // values that a `for in` lists.
    (
        "var g = G('externref', true, {}); g.valueOf = function () { return 1 }; print(g + 1);\nvar s = G('externref', false, 1); print(typeof s.valueOf);\nvar n = 0; for (var k in G('funcref', false)) n++; print(n);",
        &["2", "function", "2"],
    ),
];

fn check(index: usize) {
    let (body, expected) = PROGRAMS[index];
    assert_eq!(lines(&program(body)), expected, "{body}");
}

#[test]
fn an_externref_global_keeps_a_value_and_wasm_moves_it_between_globals_and_tables() {
    check(0);
}

#[test]
fn a_funcref_global_holds_the_functions_of_its_own_and_of_other_instances() {
    check(1);
}

#[test]
fn an_immutable_funcref_import_is_a_copy_that_calls_the_function() {
    check(2);
}

#[test]
fn promises_instantiate_modules_that_import_reference_globals() {
    check(3);
}

#[test]
fn what_a_global_holds_survives_collections_and_cycles() {
    check(4);
}

/// Programs that run natively and require an unsupported interface here.
const REFUSED: &[&str] = &[
    // A script's own getter on what the constructor or the import reads would have to run.
    "new WebAssembly.Global({ get value() { return 'externref' } })",
    "new WebAssembly.Global({ value: 'externref', get mutable() { return true } }, 1)",
];

#[test]
fn reference_signatures_and_getters_are_observable() {
    let body = "var f=inst(REFFN).exports.f;
        var a=inst(IMPF,{e:{f:f}}).exports;
        var b=inst(IMPF,{e:{f:G('funcref',false,f)}}).exports;
        a.store();gc();
        print(a.f.value===f,b.f.value===f,a.tab.get(0)===f,f({}));
        inst(EXTM,{e:{get x(){print('getter');return 1},m:G('externref',true)}});";
    assert_eq!(
        lines(&program(body)),
        ["true true true undefined", "getter"]
    );
}

#[test]
fn unsupported_paths_fail_explicitly() {
    for &body in REFUSED {
        assert!(refused(&program(body)), "{body}");
    }
}

const MUTABLE: &str = r#"var SHARE=mod(types([[[],[FNC]],[[FNC],[]],[[],[]],[[],[I32]]]),
 sec(2,vec([imp('e','mf',[3,FNC,1]),imp('e','cb',[0,2])])),
 funcs([0,1,0,3,3]),sec(4,vec([[FNC,0,1]])),
 sec(7,vec([exp('get',0,1),exp('set',0,2),exp('after',0,3),exp('run',0,4),exp('own',0,5)])),
 sec(10,vec([body([GET,0]),body([32,0,SET,0]),body([16,0,GET,0]),
 body([65,0,GET,0,TSET,0,65,0,17,3,0]),body([65,13])])));
function exercise(g){
 var a=inst(FNCM).exports,b=inst(MUTF,{e:{mf:g}}).exports;
 var c=inst(SHARE,{e:{mf:g,cb:function(){g.value=a.f1;gc()}}}).exports;
 print(b.mf===g,b.mfnull(),c.get()===null);
 c.set(c.own);gc();print(g.value===c.own,c.get()===c.own,c.run());
 print(c.after()===a.f1,c.run(),b.mfnull());
 g.value=a.f0;print(c.get()===a.f0,c.run());
 c.set(null);print(g.value===null,b.mfnull())
}
exercise(G('funcref',true));exercise(inst(FNCM).exports.g1);
var seen=0;
try{inst(SHARE,{e:{mf:G('funcref',false),get cb(){seen++}}})}catch(e){print(e.name,seen,e.message.split(' (evaluating')[0])}
var z=G('funcref',true);
WebAssembly.instantiate(MUTF,{e:{mf:z}}).then(function(r){print(r.instance.exports.mf===z,r.instance.exports.mfnull())});"#;
const MUTABLE_RESULT: &str = "true 1 true
true true 13
true 9 0
true 7
true 1
true 1 true
true true 13
true 9 0
true 7
true 1
LinkError 0 imported global e:mf must be a same mutability
true 1";

#[test]
fn mutable_funcref_globals_share_live_cells() {
    assert_eq!(lines(&program(MUTABLE)).join("\n"), MUTABLE_RESULT);
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_mutable_funcref_globals_share_live_cells() {
    let (native, library) = live_binaries();
    let file = program_file(&program(MUTABLE));
    let output = run_program(&native, Some(&library), &file, &[]);
    std::fs::remove_file(&file).unwrap();
    assert_eq!(output.trim_end(), MUTABLE_RESULT);
}

// ---------------------------------------------------------------------------------------
// What this engine bounds that the native shell does not.
// ---------------------------------------------------------------------------------------

/// The realm gives out a fixed number of handles at once. A script that makes more globals than
/// that and drops them is not refused, since the handles of dead globals are given back.
#[test]
fn handles_of_dead_globals_are_given_back() {
    let out = lines(&program(
        "var n = 0;
         for (var i = 0; i < 140000; i++) { var g = G('externref', true, { i: i }); n += g.value.i & 1 }
         print(n);",
    ));
    assert_eq!(out, ["70000"]);
}

#[test]
fn more_values_held_at_once_than_the_realm_has_handles_for_are_refused() {
    let source = program(
        "var held = [];
         for (var i = 0; i < 140000; i++) held.push(G('externref', true, { i: i }));
         print(held.length);",
    );
    assert!(refused(&source));
}

/// A handle names one value at a time: instances and globals that come and go while others hold
/// theirs never read each other's.
#[test]
fn handles_that_are_given_back_never_name_two_values() {
    let out = lines(&program(
        "var held = [];
         for (var i = 0; i < 50; i++) held.push(i % 2 ? G('externref', true, { i: i }) : E({ x: { i: i }, m: G('externref', true) }).d);
         for (var round = 0; round < 8; round++) { for (var j = 0; j < 4000; j++) G('externref', true, { j: j }); E({ x: { r: round }, m: G('externref', true) }); gc() }
         var ok = true;
         for (var i = 0; i < 50; i++) if (held[i].value.i !== i) ok = false;
         print(ok);",
    ));
    assert_eq!(out, ["true"]);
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
        "jsc_rs_wasm_ref_global_vm_{}_{number}.js",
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
