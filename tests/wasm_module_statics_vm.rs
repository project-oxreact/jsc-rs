// SPDX-License-Identifier: BSD-3-Clause
//! `WebAssembly.Module.imports`, `exports` and `customSections` as function objects: the
//! descriptors, names and lengths of the properties of the constructor; calls through aliases,
//! `call`, `apply`, `Reflect` and borrowed receivers; statics a script replaces, deletes or turns
//! into accessors, and subclasses that override them; the module check that comes before the
//! conversion of the section name, hooks that throw or call back, and results that belong to the
//! realm of the function called. The recorded outputs are what the pinned native shell printed; the
//! live tests compare the real shells.
//!
//! ```text
//! NATIVE_JSC=<path to jsc> WEBKIT_RELEASE=<release dir> \
//!     cargo test --test wasm_module_statics_vm -- --include-ignored
//! ```

use jsc_rs::compiler::{Error as CompileError, compile};
use jsc_rs::interpreter::Error;
use std::process::Command;

/// The corpus: the modules and helpers, then one independent test per line.
const CORPUS: &str = include_str!("wasm_module_statics_vm/corpus.js");
const GOLDEN: &str = include_str!("wasm_module_statics_vm/corpus.golden");
/// The constructor as a script reads it, in realms nothing has touched.
const DESCRIPTORS: &str = include_str!("wasm_module_statics_vm/descriptors.js");
const DESCRIPTORS_GOLDEN: &str = include_str!("wasm_module_statics_vm/descriptors.golden");

fn prelude() -> &'static str {
    let end = CORPUS
        .find("// ---- tests ----")
        .expect("the corpus has tests");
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

/// What running `source` ends with, when it ends in an error.
fn failure(source: &str) -> Option<Error> {
    compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap()
        .execute_value(100_000_000)
        .err()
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

fn assert_prints(source: &str, golden: &str, what: &str) {
    let printed = lines(source).join("\n");
    let out: Vec<&str> = printed.lines().collect();
    let expected: Vec<&str> = golden.lines().collect();
    for (index, (got, want)) in out.iter().zip(&expected).enumerate() {
        assert_eq!(got, want, "{what}: output line {}", index + 1);
    }
    assert_eq!(out.len(), expected.len(), "{what}: line count");
}

#[test]
fn the_corpus_prints_what_the_native_shell_printed() {
    assert_prints(CORPUS, GOLDEN, "corpus");
    assert!(GOLDEN.lines().count() > 120);
}

#[test]
fn the_constructor_reads_as_it_does_natively() {
    assert_prints(DESCRIPTORS, DESCRIPTORS_GOLDEN, "descriptors");
}

/// Programs and what the native shell printed for them.
const PROGRAMS: &[(&str, &[&str])] = &[
    // A function read once and called many times, from another object and through `call`, reads
    // the module like the name on the constructor.
    (
        "var imports = WebAssembly.Module.imports, exports = WebAssembly.Module.exports, n = 0;\nfor (var i = 0; i < 200; i++) n += imports.call(null, M).length + exports.apply({}, [M]).length;\nprint(n, imports === WebAssembly.Module.imports);",
        &["1800 true"],
    ),
    // A static the script replaced is what a call by name runs, and the function it saved still
    // reads the module.
    (
        "var saved = WebAssembly.Module.customSections;\nWebAssembly.Module.customSections = function (m, n) { return 'mine ' + n };\nvar a = WebAssembly.Module.customSections(Z, 'a');\nWebAssembly.Module.customSections = saved;\nprint(a, saved(Z, 'a').length, WebAssembly.Module.customSections(Z, 'a').length);",
        &["mine a 3 3"],
    ),
    // The hook of the name runs once, after the module is checked, and may read modules itself.
    (
        "var order = [];\nvar r = WebAssembly.Module.customSections(Z, { toString() { order.push('hook'); return WebAssembly.Module.exports(M).length + 'x' } });\ntry { WebAssembly.Module.customSections(1, { toString() { order.push('late') } }) } catch (e) { order.push(e.name) }\nprint(r.length, order.join());",
        &["0 hook,TypeError"],
    ),
    // Results of a function of another realm belong to that realm, and its hooks' errors pass through.
    (
        "var other = createGlobalObject().WebAssembly.Module, f = other.customSections;\nvar r = f(Z, 'a');\nvar e; try { f(Z, { toString() { throw new RangeError('boom') } }) } catch (x) { e = x }\nprint(r instanceof Array, r.length, e.name, e.message);",
        &["false 3 RangeError boom"],
    ),
    // Collections made and dropped one after another are collected, hooks and all.
    (
        "var last;\nfor (var i = 0; i < 400; i++) { var h = { self: null, toString() { return 'a' } }; h.self = h; last = WebAssembly.Module.customSections(Z, h); WebAssembly.Module.imports(M); WebAssembly.Module.exports(R) }\ngc();\nprint(last.length, new Uint8Array(last[2]).join());",
        &["3 4,5"],
    ),
];

#[test]
fn programs_print_what_the_native_shell_printed() {
    for &(body, expected) in PROGRAMS {
        assert_eq!(lines(&program(body)), expected, "{body}");
    }
}

#[test]
fn reading_through_an_alias_ends_the_script_at_the_wasm_budget() {
    // Far fewer instructions than the script's own budget, but more reads than the wasm fuel
    // pays for, by an alias, a borrowed call and a function of another realm.
    for call in [
        "imports(small); exports(small)",
        "imports.call(null, small); exports.apply(null, [small])",
        "holder.imports(small); holder.exports(small)",
        "other.imports(small); other.exports(small)",
    ] {
        let source = program(&format!(
            "var small = new WebAssembly.Module(mod());\n\
             var imports = WebAssembly.Module.imports, exports = WebAssembly.Module.exports;\n\
             var holder = {{ imports: imports, exports: exports }}, other = createGlobalObject().WebAssembly.Module;\n\
             for (var i = 0; i < 75000; i++) {{ {call} }}\n\
             print('finished');"
        ));
        assert!(
            matches!(failure(&source), Some(Error::BudgetExceeded(_))),
            "{call}"
        );
    }
    let copies = program(
        "var big = new WebAssembly.Module(mod(custom('big', new Array(100000).fill(7))));\n\
         var cs = WebAssembly.Module.customSections;\n\
         for (var i = 0; i < 2000; i++) cs.call(null, big, { toString() { return 'big' } });\n\
         print('finished');",
    );
    assert!(matches!(failure(&copies), Some(Error::BudgetExceeded(_))));
    // What the budget pays for runs to its end.
    let within = program(
        "var big = new WebAssembly.Module(mod(custom('big', new Array(100000).fill(7))));\n\
         var cs = WebAssembly.Module.customSections;\n\
         for (var i = 0; i < 200; i++) cs.call(null, big, { toString() { return 'big' } });\n\
         print('finished');",
    );
    assert_eq!(lines(&within), ["finished"]);
}

#[test]
fn copies_made_through_an_alias_count_against_the_buffer_budget_and_are_given_back() {
    // Seven buffers of 16 MiB, the module and its source bytes leave room for 28 copies of 500000
    // bytes and not for 34.
    let fill = "var pinned = []; for (var i = 0; i < 7; i++) pinned.push(new ArrayBuffer(16777216));\n\
                var big = new WebAssembly.Module(mod(custom('big', new Array(500000).fill(7))));\n\
                var cs = WebAssembly.Module.customSections, held = [];\n";
    let hold = |count: usize| {
        format!(
            "for (var i = 0; i < {count}; i++) held.push(cs.call(null, big, 'big')[0]);\n\
             print(held.length, held[{count} - 1].byteLength);\n"
        )
    };
    let fits = program(&format!("{fill}{}", hold(28)));
    assert_eq!(lines(&fits), ["28 500000"]);
    let over = program(&format!("{fill}{}", hold(34)));
    assert!(matches!(failure(&over), Some(Error::Unsupported { .. })));
    // Copies nobody holds are collected, and their reservation with them.
    let churn = program(&format!(
        "{fill}for (var i = 0; i < 100; i++) cs(big, 'big');\n\
         print(cs(big, 'big')[0].byteLength);"
    ));
    assert_eq!(lines(&churn), ["500000"]);
}

/// Programs that run natively and require what this engine does not model: a proxy where a
/// module is expected.
const REFUSED: &[&str] = &[
    r#"t('proxy module', ()=>MC(new Proxy(Z, {}), 'a'));"#,
    r#"t('proxy imports', ()=>MI(new Proxy(M, {})));"#,
];

#[test]
fn unsupported_paths_fail_explicitly() {
    for &body in REFUSED {
        assert!(refused(&program(body)), "{body}");
    }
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
        "jsc_rs_wasm_module_statics_vm_{}_{number}.js",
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

/// The recorded outputs are what the pinned shell prints today, so they cannot rot, and the real
/// shell prints the same as this engine.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_corpus() {
    for (source, golden) in [(CORPUS, GOLDEN), (DESCRIPTORS, DESCRIPTORS_GOLDEN)] {
        let expected = compare_with_native(source);
        assert_eq!(expected, golden, "the recorded output is stale");
    }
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
