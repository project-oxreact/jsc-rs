// SPDX-License-Identifier: BSD-3-Clause
//! Array change-by-copy method regressions.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

const SCRIPT: &str = r#"
function state(array) {
    let result = 'len=' + array.length + '[';
    for (let index = 0; index < array.length; index++) {
        result += (index in array) ? String(array[index]) : 'H';
        result += ',';
    }
    return result + ']';
}
function show(name, array) {
    print(name + ':' + state(array));
}
var source = [10, 2, 1];
var sorted = source.toSorted();
show('toSorted', sorted);
show('toSorted-source', source);
print('toSorted-identity:' + (sorted === source));
show('toSorted-undef', [3, 1, 2].toSorted(undefined));
show('toSorted-strings', ['b', 'a', 'c', 'aa'].toSorted());
var holes = [1, , 3];
show('toReversed', holes.toReversed());
show('toReversed-source', holes);
show('toSorted-holes', holes.toSorted());
show('toSpliced-holes', holes.toSpliced());
show('with-hole0', holes.with(0, 9));
show('with-hole1', holes.with(1, 9));
show('with-source', holes);
print('toReversed-empty:' + state([].toReversed()));
show('toSpliced-none', [1, 2, 3].toSpliced());
show('toSpliced-one', [1, 2, 3].toSpliced(1));
show('toSpliced-undefined', [1, 2, 3].toSpliced(undefined));
show('toSpliced-del0', [1, 2, 3].toSpliced(1, 0));
show('toSpliced-del1', [1, 2, 3].toSpliced(1, 1));
show('toSpliced-ins', [1, 2, 3].toSpliced(1, 0, 8, 9));
show('toSpliced-repl', [1, 2, 3].toSpliced(1, 2, 8));
show('toSpliced-neg', [1, 2, 3].toSpliced(-2, 1, 8));
show('toSpliced-past', [1, 2, 3].toSpliced(10, 1, 8));
show('toSpliced-frac', [1, 2, 3, 4].toSpliced(1.9, 1.9, 8));
show('toSpliced-delundef', [1, 2, 3].toSpliced(1, undefined));
show('with-neg', [1, 2, 3].with(-1, 8));
show('with-neg2', [1, 2, 3].with(-3, 8));
show('with-frac', [1, 2, 3].with(1.9, 8));
show('with-fracneg', [1, 2, 3].with(-0.5, 8));
show('with-nargs', [1, 2, 3].with());
var proto = [];
proto[0] = 'q';
proto[1] = 'p';
var inherited = [1, , 3];
Object.setPrototypeOf(inherited, proto);
show('proto-toReversed', inherited.toReversed());
show('proto-toSorted', inherited.toSorted());
show('proto-toSpliced', inherited.toSpliced(1, 0, 9));
show('proto-with', inherited.with(0, 9));
var sparse = [];
sparse.length = 2000000;
sparse[1999990] = 'y';
sparse[1999999] = 'z';
show('toSpliced-sparse', sparse.toSpliced(0, 1999990));
print('toSpliced-sparse-source:' + sparse.length + ':' + sparse[1999990] + ':' + sparse[1999999]);
print('toSpliced-emptySource:' + state(sparse.toSpliced(0)));
"#;

const EXPECTED: &[&str] = &[
    "toSorted:len=3[1,10,2,]",
    "toSorted-source:len=3[10,2,1,]",
    "toSorted-identity:false",
    "toSorted-undef:len=3[1,2,3,]",
    "toSorted-strings:len=4[a,aa,b,c,]",
    "toReversed:len=3[3,undefined,1,]",
    "toReversed-source:len=3[1,H,3,]",
    "toSorted-holes:len=3[1,3,undefined,]",
    "toSpliced-holes:len=3[1,undefined,3,]",
    "with-hole0:len=3[9,undefined,3,]",
    "with-hole1:len=3[1,9,3,]",
    "with-source:len=3[1,H,3,]",
    "toReversed-empty:len=0[]",
    "toSpliced-none:len=3[1,2,3,]",
    "toSpliced-one:len=1[1,]",
    "toSpliced-undefined:len=0[]",
    "toSpliced-del0:len=3[1,2,3,]",
    "toSpliced-del1:len=2[1,3,]",
    "toSpliced-ins:len=5[1,8,9,2,3,]",
    "toSpliced-repl:len=2[1,8,]",
    "toSpliced-neg:len=3[1,8,3,]",
    "toSpliced-past:len=4[1,2,3,8,]",
    "toSpliced-frac:len=4[1,8,3,4,]",
    "toSpliced-delundef:len=3[1,2,3,]",
    "with-neg:len=3[1,2,8,]",
    "with-neg2:len=3[8,2,3,]",
    "with-frac:len=3[1,8,3,]",
    "with-fracneg:len=3[8,2,3,]",
    "with-nargs:len=3[undefined,2,3,]",
    "proto-toReversed:len=3[3,p,1,]",
    "proto-toSorted:len=3[1,3,p,]",
    "proto-toSpliced:len=4[1,9,p,3,]",
    "proto-with:len=3[9,p,3,]",
    "toSpliced-sparse:len=10[y,undefined,undefined,undefined,undefined,undefined,undefined,undefined,undefined,z,]",
    "toSpliced-sparse-source:2000000:y:z",
    "toSpliced-emptySource:len=0[]",
];

const ERRORS: &str = r#"
function show(name, fn) {
    try { print(name + ':ok:' + fn()); }
    catch (e) { print(name + ':' + e.name + '|' + e.message); }
}
show('with-oob', function () { return [1, 2].with(2, 3); });
show('with-oob-neg', function () { return [1, 2].with(-3, 3); });
show('with-empty', function () { return [].with(0, 1); });
show('with-inf', function () { return [1].with(Infinity, 1); });
show('with-ninf', function () { return [1].with(-Infinity, 1); });
show('toSorted-null', function () { return [1, 2].toSorted(null); });
show('toSorted-number', function () { return [1, 2].toSorted(0); });
"#;

const EXPECTED_ERRORS: &[&str] = &[
    "with-oob:RangeError|Array index out of range",
    "with-oob-neg:RangeError|Array index out of range",
    "with-empty:RangeError|Array index out of range",
    "with-inf:RangeError|Array index out of range",
    "with-ninf:RangeError|Array index out of range",
    "toSorted-null:TypeError|Array.prototype.toSorted requires the comparator argument to be a function or undefined",
    "toSorted-number:TypeError|Array.prototype.toSorted requires the comparator argument to be a function or undefined",
];

fn run_script(shell: &OsStr, native_lib: Option<&Path>, source: &str) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command
        .args(["-e", source])
        .output()
        .expect("run copying array shell")
}

fn run_file(shell: &OsStr, native_lib: Option<&Path>, path: &Path) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command.arg(path).output().expect("run copying array file")
}

fn native_shell() -> (std::ffi::OsString, PathBuf) {
    let native = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the pinned jsc shell");
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");
    (native, lib)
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
fn change_by_copy_methods_preserve_sources_and_densify_holes() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
fn change_by_copy_methods_report_native_errors() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, ERRORS);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED_ERRORS);
}

#[test]
fn change_by_copy_methods_bound_dense_results() {
    for source in [
        "var a=[];a.length=2000000;a.toReversed();",
        "var a=[];a.length=2000000;a.toSorted();",
        "var a=[];a.length=2000000;a.with(0,1);",
        "var a=[];a.length=2000000;a.toSpliced();",
        "var a=[];a.length=1048576;a.toSpliced(0,0,1);",
        "var a=[];var s='x'.repeat(1048576);for(var i=0;i<17;i++)a.push(s);a.toSorted();",
    ] {
        let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, source);
        assert!(!output.status.success(), "{source}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("StringLimit"),
            "{source}: {:?}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    let output = run_script(
        env!("CARGO_BIN_EXE_jsc").as_ref(),
        None,
        r#"
        function state(a){let s='len='+a.length+'[';for(let i=0;i<a.length;i++){s+=(i in a)?String(a[i]):'H';s+=',';}return s+']';}
        var a=[];a.length=2000000;a[1999990]='y';a[1999999]='z';
        print('small:'+state(a.toSpliced(0,1999990)));
        print('empty:'+state(a.toSpliced(0)));
        "#,
    );
    assert_success("sparse bounds", &output);
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "small:len=10[y,undefined,undefined,undefined,undefined,undefined,undefined,undefined,undefined,z,]\nempty:len=0[]\n"
    );
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn change_by_copy_methods_match_native() {
    let (native, lib) = native_shell();
    for (label, source, expected) in [
        ("values", SCRIPT, EXPECTED),
        ("errors", ERRORS, EXPECTED_ERRORS),
    ] {
        let native_output = run_script(&native, Some(&lib), source);
        let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, source);
        assert_success(&format!("native {label}"), &native_output);
        assert_success(&format!("rust {label}"), &actual);
        let native_text = String::from_utf8_lossy(&native_output.stdout);
        assert_eq!(native_text.lines().collect::<Vec<_>>(), expected, "{label}");
        assert_eq!(actual.stdout, native_output.stdout, "{label}");
    }
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_change_by_copy_stress_files() {
    let source_root = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    );
    let (native, lib) = native_shell();
    for name in [
        "array-prototype-toReversed-int32.js",
        "array-prototype-toReversed-double.js",
        "array-prototype-toReversed-contiguous.js",
        "array-prototype-toReversed-hole-contiguous.js",
        "array-prototype-toReversed-storage.js",
        "array-prototype-toSpliced-fast-path.js",
        "array-prototype-toSpliced-hole-check.js",
        "array-prototype-with-fast.js",
        "array-prototype-with-hole-contiguous.js",
        "array-prototype-with-storage.js",
    ] {
        let path = source_root.join("JSTests/stress").join(name);
        let expected = run_file(&native, Some(&lib), &path);
        let actual = run_file(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &path);
        assert_success(&format!("native {name}"), &expected);
        assert_success(&format!("rust {name}"), &actual);
        assert_eq!(actual.stdout, expected.stdout, "{name}");
    }
}
