// SPDX-License-Identifier: BSD-3-Clause
//! Bounded Array.prototype.splice regressions.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "20s";

const SCRIPT: &str = r#"
function state(array) {
    let result = 'len=' + array.length + '[';
    for (let index = 0; index < array.length; index++) {
        result += (index in array) ? array[index] : 'H';
        result += ',';
    }
    return result + ']';
}
function show(name, array, removed) {
    print(name + ':arr=' + state(array) + ' rem=' + state(removed));
}
var a=[1,2,3,4,5]; var r=a.splice(1,2); show('basic',a,r);
a=[1,2,3,4,5]; r=a.splice(1); show('one-arg',a,r);
a=[1,2,3,4,5]; r=a.splice(-2); show('neg-one',a,r);
a=[1,2,3,4,5]; r=a.splice(1,0,9,8); show('insert',a,r);
a=[1,2,3,4,5]; r=a.splice(1,3,9,8); show('replace-more',a,r);
a=[1,2,3,4,5]; r=a.splice(1,1,9,8,7); show('replace-less',a,r);
a=[1,2,3,4,5]; r=a.splice(1,2,9,8); show('equal',a,r);
a=[1,2,3,4,5]; r=a.splice(); show('none',a,r);
a=[1,2,3,4,5]; r=a.splice(10,2,9); show('past-end',a,r);
a=[1,2,3,4,5]; r=a.splice(-10,2,9); show('past-start',a,r);
a=[1,,3,,5]; r=a.splice(1,2); show('holes',a,r);
a=[1,,3,,5]; r=a.splice(1,2,9,8,7); show('holes-insert',a,r);
a=[1,,3,4]; r=a.splice(1,1); show('hole-delete',a,r);
a=[1,2,3,4,5]; r=a.splice(1,NaN,9); show('nan-delete',a,r);
a=[1,2,3,4,5]; r=a.splice(1,1.9,9); show('frac-delete',a,r);
a=[1,2,3,4,5]; r=a.splice(1,Infinity,9); show('inf-delete',a,r);
a=[1,2,3]; print('ret-same:'+(a.splice(0,0)===a));
try{let f=[1,2];Object.freeze(f);f.splice(0,1);}catch(e){print('frozen-delete:'+e.name+'|'+e.message);}
try{let f=[1,2];Object.freeze(f);f.splice(0,0,3);}catch(e){print('frozen-insert:'+e.name+'|'+e.message);}
try{let f=[];Object.freeze(f);f.splice();}catch(e){print('frozen-none:'+e.name+'|'+e.message);}
try{let f=[1,2];Object.seal(f);f.splice(0,1);}catch(e){print('sealed-delete:'+e.name+'|'+e.message);}
try{let f=[1,2];Object.preventExtensions(f);f.splice(0,1);print('nonext-delete:'+state(f));}catch(e){print('nonext-delete:'+e.name+'|'+e.message);}
"#;

const EXPECTED: &[&str] = &[
    "basic:arr=len=3[1,4,5,] rem=len=2[2,3,]",
    "one-arg:arr=len=1[1,] rem=len=4[2,3,4,5,]",
    "neg-one:arr=len=3[1,2,3,] rem=len=2[4,5,]",
    "insert:arr=len=7[1,9,8,2,3,4,5,] rem=len=0[]",
    "replace-more:arr=len=4[1,9,8,5,] rem=len=3[2,3,4,]",
    "replace-less:arr=len=7[1,9,8,7,3,4,5,] rem=len=1[2,]",
    "equal:arr=len=5[1,9,8,4,5,] rem=len=2[2,3,]",
    "none:arr=len=5[1,2,3,4,5,] rem=len=0[]",
    "past-end:arr=len=6[1,2,3,4,5,9,] rem=len=0[]",
    "past-start:arr=len=4[9,3,4,5,] rem=len=2[1,2,]",
    "holes:arr=len=3[1,H,5,] rem=len=2[H,3,]",
    "holes-insert:arr=len=6[1,9,8,7,H,5,] rem=len=2[H,3,]",
    "hole-delete:arr=len=3[1,3,4,] rem=len=1[H,]",
    "nan-delete:arr=len=6[1,9,2,3,4,5,] rem=len=0[]",
    "frac-delete:arr=len=5[1,9,3,4,5,] rem=len=1[2,]",
    "inf-delete:arr=len=2[1,9,] rem=len=4[2,3,4,5,]",
    "ret-same:false",
    "frozen-delete:TypeError|Attempted to assign to readonly property.",
    "frozen-insert:TypeError|Attempted to assign to readonly property.",
    "frozen-none:TypeError|Attempted to assign to readonly property.",
    "sealed-delete:TypeError|Unable to delete property.",
    "nonext-delete:len=1[2,]",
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
        .expect("run splice shell")
}

fn run_file(shell: &OsStr, native_lib: Option<&Path>, path: &Path) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command.arg(path).output().expect("run splice file")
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
fn splice_preserves_holes_bounds_overlap_and_errors() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
fn huge_splice_moves_are_bounded_but_tail_splices_work() {
    for source in [
        "var a=[];a.length=2000000;a.splice(0,0,1);",
        "var a=[];a.length=2000000;a.splice(0,2000000);",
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
        var a=[];a.length=2000000;a[1999999]=1;a.splice(1999998,1,7);
        print(a.length,a[1999998],a[1999999]);
        var b=[];b.length=2000000;b.splice(2000000,0,9);
        print(b.length,b[2000000]);
        "#,
    );
    assert_success("sparse tails", &output);
    assert_eq!(output.stdout, b"2000000 7 1\n2000001 9\n");
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn splice_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("native", &expected);
    assert_success("rust", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_splice_stress_files() {
    let source_root = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    );
    let (native, lib) = native_shell();
    for name in [
        "array-prototype-splice-deleteCount-not-int32.js",
        "array-splice-empty-dfg.js",
        "sparse_splice.js",
    ] {
        let path = source_root.join("JSTests/stress").join(name);
        let expected = run_file(&native, Some(&lib), &path);
        let actual = run_file(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &path);
        assert_success(&format!("native {name}"), &expected);
        assert_success(&format!("rust {name}"), &actual);
        assert_eq!(actual.stdout, expected.stdout, "{name}");
    }
}
