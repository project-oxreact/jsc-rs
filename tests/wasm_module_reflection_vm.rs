// SPDX-License-Identifier: BSD-3-Clause
//! `WebAssembly.Module.imports`, `exports` and `customSections` in compiled scripts: the
//! descriptors in module order, custom sections by name, payloads copied into fresh buffers,
//! and the engine's errors for arguments that are no module. The live tests compare the real
//! shell with the pinned native one.
//!
//! ```text
//! NATIVE_JSC=<path to jsc> WEBKIT_RELEASE=<release dir> \
//!     cargo test --test wasm_module_reflection_vm -- --include-ignored
//! ```

use jsc_rs::compiler::{Error as CompileError, compile};
use jsc_rs::interpreter::Error;
use std::process::Command;

/// The programs both shells run: the modules, then one independent test per line, and what the
/// pinned native shell printed for them.
const CORPUS: &str = include_str!("wasm_module_reflection_vm/corpus.js");
const GOLDEN: &str = include_str!("wasm_module_reflection_vm/corpus.golden");

/// The corpus up to its first test, which defines the modules and helpers.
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

#[test]
fn the_corpus_prints_what_the_native_shell_printed() {
    let printed = lines(CORPUS).join("\n");
    let out: Vec<&str> = printed.lines().collect();
    let expected: Vec<&str> = GOLDEN.lines().collect();
    for (index, (got, want)) in out.iter().zip(&expected).enumerate() {
        assert_eq!(got, want, "output line {}", index + 1);
    }
    assert_eq!(out.len(), expected.len());
    assert!(expected.len() > 100, "{} lines", expected.len());
}

/// Programs over the corpus modules and what the native shell printed for each.
const PROGRAMS: &[(&str, &[&str])] = &[
    (
        r#"print(JSON.stringify(WebAssembly.Module.imports(M)));
print(JSON.stringify(WebAssembly.Module.exports(M)));
print(JSON.stringify(WebAssembly.Module.imports(R)));
print(JSON.stringify(WebAssembly.Module.exports(R)));
print(JSON.stringify(WebAssembly.Module.imports(I)));
print(JSON.stringify(WebAssembly.Module.exports(E)));
var e = WebAssembly.Module.exports(R)[0], i = WebAssembly.Module.imports(R)[0];
print(Object.keys(e).join(), Object.keys(i).join(), Array.isArray(WebAssembly.Module.imports(R)));
print(JSON.stringify(WebAssembly.Module.imports(new WebAssembly.Module(new Uint8Array([0, 97, 115, 109, 1, 0, 0, 0])))));"#,
        &[
            "[{\"module\":\"env\",\"name\":\"f\",\"kind\":\"function\"},{\"module\":\"env\",\"name\":\"g\",\"kind\":\"global\"},{\"module\":\"envé\",\"name\":\"m\",\"kind\":\"memory\"},{\"module\":\"x\",\"name\":\"t\",\"kind\":\"table\"},{\"module\":\"x\",\"name\":\"mm\",\"kind\":\"global\"}]",
            "[{\"name\":\"run\",\"kind\":\"function\"},{\"name\":\"mem\",\"kind\":\"memory\"},{\"name\":\"tab\",\"kind\":\"table\"},{\"name\":\"glob\",\"kind\":\"global\"}]",
            "[{\"module\":\"a\",\"name\":\"tf\",\"kind\":\"table\"},{\"module\":\"a\",\"name\":\"te\",\"kind\":\"table\"},{\"module\":\"a\",\"name\":\"gr\",\"kind\":\"global\"},{\"module\":\"a\",\"name\":\"ge\",\"kind\":\"global\"},{\"module\":\"a\",\"name\":\"mm\",\"kind\":\"memory\"},{\"module\":\"a\",\"name\":\"fn\",\"kind\":\"function\"}]",
            "[{\"name\":\"f1\",\"kind\":\"function\"},{\"name\":\"f2\",\"kind\":\"function\"},{\"name\":\"t\",\"kind\":\"table\"},{\"name\":\"mem\",\"kind\":\"memory\"},{\"name\":\"g0\",\"kind\":\"global\"},{\"name\":\"g2\",\"kind\":\"global\"},{\"name\":\"g3\",\"kind\":\"global\"},{\"name\":\"imp\",\"kind\":\"function\"},{\"name\":\"tfi\",\"kind\":\"table\"}]",
            "[{\"module\":\"\",\"name\":\"\",\"kind\":\"function\"},{\"module\":\"é\",\"name\":\"😀\",\"kind\":\"function\"},{\"module\":\"a\",\"name\":\"a\",\"kind\":\"function\"},{\"module\":\"a\",\"name\":\"a\",\"kind\":\"function\"}]",
            "[{\"name\":\"é€😀\",\"kind\":\"function\"},{\"name\":\"\",\"kind\":\"function\"},{\"name\":\"b\",\"kind\":\"function\"}]",
            "name,kind module,name,kind true",
            "[]",
        ],
    ),
    (
        r#"function bytes(m, n) { return WebAssembly.Module.customSections(m, n).map(function (b) { return Array.from(new Uint8Array(b)).join('.') }).join('|') }
print(bytes(M, 'a'), bytes(M, 'b'), bytes(M, 'zz'));
print(bytes(Z, 'a'), bytes(Z, 'b'), bytes(Z, 'end'));
print(bytes(R, 'name'), bytes(R, 'x'));
print(bytes(S, '\u00e9'), bytes(S, '\u20ac'), bytes(S, '\ud83d\ude00'), bytes(S, '\ud83d'), bytes(S, '\u00c3\u00a9'));
print(bytes(S, ''), bytes(S, 'a\u0000b'), bytes(S, 'a'), bytes(S, 'A'), bytes(S, 'sourceMappingURL'));
print(bytes(S, 1), bytes(S, null), bytes(S, ['a']), bytes(S, 5n), bytes(S, true));"#,
        &[
            "1.2.3|9  ",
            "1|3|4.5 2 ",
            "0.1.0 1|",
            "1 2 3  ",
            "4 5 7 6 0",
            "  7  ",
        ],
    ),
    (
        r#"var first = WebAssembly.Module.customSections(Z, 'a'), second = WebAssembly.Module.customSections(Z, 'a');
print(first.length, first[0] === second[0], first[2].byteLength);
new Uint8Array(first[2])[0] = 99;
print(new Uint8Array(first[2])[0], new Uint8Array(second[2])[0], new Uint8Array(WebAssembly.Module.customSections(Z, 'a')[2])[0]);
var empty = WebAssembly.Module.customSections(Z, 'end')[0];
print(empty.byteLength, String(empty), empty.resizable, empty.detached);
var view = new Uint8Array(WebAssembly.Module.customSections(Z, 'a')[2]);
view[1] = 7; print(Array.from(view).join(), Array.from(new Uint8Array(WebAssembly.Module.customSections(Z, 'a')[2])).join());"#,
        &[
            "3 false 2",
            "99 4 4",
            "0 [object ArrayBuffer] false false",
            "4,7 4,5",
        ],
    ),
    (
        r#"var a = WebAssembly.Module.exports(R), b = WebAssembly.Module.exports(R);
print(a === b, a[0] === b[0], a.length);
a[0].name = 'changed'; a.push(1); delete a[1].kind; a.length = 3;
print(JSON.stringify(a), JSON.stringify(WebAssembly.Module.exports(R)[0]), WebAssembly.Module.exports(R).length);
var d = WebAssembly.Module.imports(M)[0]; d.extra = 1; print(Object.keys(d).join(), JSON.stringify(WebAssembly.Module.imports(M)[0]));"#,
        &[
            "false false 9",
            "[{\"name\":\"changed\",\"kind\":\"function\"},{\"name\":\"f2\"},{\"name\":\"t\",\"kind\":\"table\"}] {\"name\":\"f1\",\"kind\":\"function\"} 9",
            "module,name,kind,extra {\"module\":\"env\",\"name\":\"f\",\"kind\":\"function\"}",
        ],
    ),
    (
        r#"function t2(f) { try { print(JSON.stringify(f())) } catch (e) { print(e.name + ': ' + e.message) } }
t2(function () { return WebAssembly.Module.imports() });
t2(function () { return WebAssembly.Module.imports({}) });
t2(function () { return WebAssembly.Module.exports(new WebAssembly.Instance(Z)) });
t2(function () { return WebAssembly.Module.exports(new Uint8Array(8)) });
t2(function () { return WebAssembly.Module.customSections(Z) });
t2(function () { return WebAssembly.Module.customSections() });
t2(function () { return WebAssembly.Module.customSections({}, 'a') });
t2(function () { return WebAssembly.Module.customSections(Z, Symbol('s')) });
t2(function () { return new WebAssembly.Module.imports(Z) });
t2(function () { return new WebAssembly.Module.customSections(Z, 'a') });
t2(function () { return WebAssembly.Module.customSections(Z, 'a', 1, 2).length });
t2(function () { return WebAssembly.Module.imports(Z, 1, 2).length });"#,
        &[
            "TypeError: WebAssembly.Module.imports called with non WebAssembly.Module argument",
            "TypeError: WebAssembly.Module.imports called with non WebAssembly.Module argument",
            "TypeError: WebAssembly.Module.exports called with non WebAssembly.Module argument",
            "TypeError: WebAssembly.Module.exports called with non WebAssembly.Module argument",
            "TypeError: Not enough arguments",
            "TypeError: Not enough arguments",
            "TypeError: WebAssembly.Module.customSections called with non WebAssembly.Module argument",
            "TypeError: Cannot convert a symbol to a string",
            "TypeError: function is not a constructor (evaluating 'new WebAssembly.Module.imports(Z)')",
            "TypeError: function is not a constructor (evaluating 'new WebAssembly.Module.customSections(Z, 'a')')",
            "3",
            "0",
        ],
    ),
    (
        r#"var held = [];
for (var i = 0; i < 40; i++) held.push(WebAssembly.Module.customSections(Z, 'a')[0], WebAssembly.Module.imports(R), WebAssembly.Module.exports(R));
for (var i = 0; i < 2000; i++) { WebAssembly.Module.exports(R); WebAssembly.Module.customSections(Z, 'a'); WebAssembly.Module.imports(M) }
print(held.length, held[0].byteLength, held[39 * 3 + 1].length, JSON.stringify(held[2][0]));
held = null;
var keep = WebAssembly.Module.customSections(Z, 'a'); var m = null;
for (var i = 0; i < 300; i++) m = new WebAssembly.Module(new Uint8Array([0, 97, 115, 109, 1, 0, 0, 0]));
print(keep.length, Array.from(new Uint8Array(keep[1])).join(), WebAssembly.Module.exports(m).length);"#,
        &["120 1 6 {\"name\":\"f1\",\"kind\":\"function\"}", "3 3 0"],
    ),
];

fn check(index: usize) {
    let (body, expected) = PROGRAMS[index];
    assert_eq!(lines(&program(body)), expected, "{body}");
}

#[test]
fn descriptors_list_imports_and_exports_in_module_order() {
    check(0);
}

#[test]
fn custom_sections_match_by_name_in_module_order() {
    check(1);
}

#[test]
fn custom_section_payloads_are_copies() {
    check(2);
}

#[test]
fn results_belong_to_the_script() {
    check(3);
}

#[test]
fn arguments_that_are_not_modules_or_names_throw_the_engines_errors() {
    check(4);
}

#[test]
fn reflection_results_are_collected_and_stay_inside_the_budgets() {
    check(5);
}

/// A module with one custom section of `size` bytes, named `big`, and a program that reads it
/// `count` times and keeps every copy.
fn many_sections(size: usize, count: usize) -> String {
    format!(
        "var big = new WebAssembly.Module(mod(custom('big', new Array({size}).fill(7))));\n\
         var held = [];\n\
         for (var i = 0; i < {count}; i++) held.push(WebAssembly.Module.customSections(big, 'big')[0]);\n\
         print(held.length, held[{count} - 1].byteLength, new Uint8Array(held[0])[{size} - 1]);"
    )
}

/// Programs that run natively and require an unsupported interface here.
const REFUSED: &[&str] = &[
    r#"t('cs ctor',()=>WebAssembly.Module.customSections(M,'a')[0].constructor===ArrayBuffer);"#,
    r#"t('cs name obj',()=>WebAssembly.Module.customSections(M,{toString(){return 'a'}}).length);"#,
    r#"t('obj tostring order',()=>{var l=[];WebAssembly.Module.customSections(S,{toString(){l.push('ts');return 'a'}});return l});"#,
    r#"t('obj throws',()=>WebAssembly.Module.customSections(S,{toString(){throw new RangeError('boom')}}));"#,
    r#"t('spread',()=>WebAssembly.Module.imports(...[R]).length);"#,
    r#"t('optional member',()=>WebAssembly?.Module.imports(R).length);"#,
    r#"t('call apply',()=>WebAssembly.Module.imports.call(null,R).length);"#,
    r#"t('typeof',()=>typeof WebAssembly.Module.imports);"#,
    r#"t('as value',()=>{var f=WebAssembly.Module.imports;return f(R).length});"#,
    r#"t('name prop',()=>WebAssembly.Module.imports.name);"#,
    r#"t('cs slice',()=>WebAssembly.Module.customSections(Z,'a')[2].slice(1).byteLength);"#,
    r#"t('cs transfer',()=>{var b=WebAssembly.Module.customSections(Z,'a')[2];var c=b.transfer();return [b.byteLength,c.byteLength,b.detached]});"#,
    r#"t('obj name',()=>WebAssembly.Module.customSections(Z,{}).length);"#,
    r#"t('date name',()=>WebAssembly.Module.customSections(Z,new Date(0)).length);"#,
    // A name whose conversion would run the script's own method.
    "var o = { toString: function () { return 'a' } }; print(WebAssembly.Module.customSections(Z, o).length)",
    // Namespace values are not available, so the functions cannot be read or called by reference.
    "var f = WebAssembly.Module.exports; print(f(Z).length)",
    "print(WebAssembly.Module.exports.call(null, Z).length)",
];

#[test]
fn unsupported_paths_fail_explicitly() {
    for &body in REFUSED {
        assert!(refused(&program(body)), "{body}");
    }
}

#[test]
fn a_shadowed_namespace_is_the_scripts_own() {
    let out = lines(&program(
        "(function (WebAssembly) { print(WebAssembly.Module.imports(Z), WebAssembly.Module.exports('x')) })({ Module: { imports: function () { return 'mine' }, exports: function (m) { return m + '!' } } });",
    ));
    assert_eq!(out, ["mine x!"]);
}

#[test]
fn reading_a_module_over_and_over_ends_the_script_at_the_wasm_budget() {
    // Far fewer instructions than the script's own budget, but more reads than the wasm fuel
    // pays for: 2000 copies of 100000 bytes, and 150000 reads of a module with nothing in it.
    let copies = program(
        "var big = new WebAssembly.Module(mod(custom('big', new Array(100000).fill(7))));\n\
         for (var i = 0; i < 2000; i++) WebAssembly.Module.customSections(big, 'big');\n\
         print('finished');",
    );
    assert!(matches!(failure(&copies), Some(Error::BudgetExceeded(_))));
    let descriptors = program(
        "var small = new WebAssembly.Module(mod());\n\
         for (var i = 0; i < 75000; i++) { WebAssembly.Module.imports(small); WebAssembly.Module.exports(small) }\n\
         print('finished');",
    );
    assert!(matches!(
        failure(&descriptors),
        Some(Error::BudgetExceeded(_))
    ));
    // What the budget pays for runs to its end.
    let within = program(
        "var big = new WebAssembly.Module(mod(custom('big', new Array(100000).fill(7))));\n\
         for (var i = 0; i < 200; i++) WebAssembly.Module.customSections(big, 'big');\n\
         print('finished');",
    );
    assert_eq!(lines(&within), ["finished"]);
}

#[test]
fn copied_payloads_count_against_the_buffer_budget_and_are_given_back() {
    // Seven buffers of 16 MiB, the module and its source bytes leave room for 28 copies of 500000
    // bytes and not for 34.
    let fill = "var pinned = []; for (var i = 0; i < 7; i++) pinned.push(new ArrayBuffer(16777216));\n\
                var big = new WebAssembly.Module(mod(custom('big', new Array(500000).fill(7))));\n\
                var held = [];\n";
    let hold = |count: usize| {
        format!(
            "for (var i = 0; i < {count}; i++) held.push(WebAssembly.Module.customSections(big, 'big')[0]);\n\
             print(held.length, held[{count} - 1].byteLength);\n"
        )
    };
    let fits = program(&format!("{fill}{}", hold(28)));
    assert_eq!(lines(&fits), ["28 500000"]);
    let over = program(&format!("{fill}{}", hold(34)));
    assert!(matches!(failure(&over), Some(Error::Unsupported { .. })));
    // Copies nobody holds are collected, and their reservation with them: far more than fit at
    // once can be made one after another.
    let churn = program(&format!(
        "{fill}for (var i = 0; i < 100; i++) WebAssembly.Module.customSections(big, 'big');\n\
         print(WebAssembly.Module.customSections(big, 'big')[0].byteLength);"
    ));
    assert_eq!(lines(&churn), ["500000"]);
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
        "jsc_rs_wasm_module_reflection_vm_{}_{number}.js",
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
    compare_with_native(&program(&many_sections(30, 30)));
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
