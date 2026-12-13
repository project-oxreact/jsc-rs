// SPDX-License-Identifier: BSD-3-Clause

//! Observable `TypedArray.prototype.lastIndexOf` fromIndex: empty early return,
//! missing versus explicit undefined, length snapshot, live-length trimming,
//! mutation, resize, detach and strict equality.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "40s";

const SCRIPT: &str = r#"function show(n,f){try{print(n+':'+f())}catch(e){print(n+':'+e.name+'|'+e.message)}}
show('positive',function(){var a=new Uint8Array([1,2,1,2]);return a.lastIndexOf(1,{valueOf(){return 3}})});
show('negative',function(){var a=new Uint8Array([1,2,1,2]);return a.lastIndexOf(1,{valueOf(){return -2}})});
show('below',function(){var a=new Uint8Array([1,2,1]);return a.lastIndexOf(1,{valueOf(){return -4}})});
show('above',function(){var a=new Uint8Array([1,2,1]);return a.lastIndexOf(1,{valueOf(){return 10}})});
show('nan-index',function(){var a=new Uint8Array([1,2,1]);return a.lastIndexOf(1,{valueOf(){return NaN}})});
show('missing-vs-undefined',function(){var a=new Uint8Array([1,2,1]);return [a.lastIndexOf(1),a.lastIndexOf(1,undefined)].join(',')});
show('order',function(){var log=[];var a=new Uint8Array([1,2,1]);var r=a.lastIndexOf(1,{valueOf(){log.push('f');return 2}});return [r,log.join(',')].join('|')});
show('throw',function(){var a=new Uint8Array([1]);return a.lastIndexOf(1,{valueOf(){throw new RangeError('f')}})});
show('empty-skip',function(){var log=[];var a=new Uint8Array(0);var r=a.lastIndexOf(1,{valueOf(){log.push('f');return 0}});return [r,log.join(',')].join('|')});
show('shrink',function(){var b=new ArrayBuffer(5,{maxByteLength:10});var a=new Uint8Array(b);a.set([1,2,1,2,1]);var r=a.lastIndexOf(1,{valueOf(){b.resize(2);return 4}});return [r,a.length].join(',')});
show('shrink-negative',function(){var b=new ArrayBuffer(5,{maxByteLength:10});var a=new Uint8Array(b);a.set([1,2,1,2,1]);var r=a.lastIndexOf(2,{valueOf(){b.resize(2);return -1}});return [r,a.length].join(',')});
show('grow',function(){var b=new ArrayBuffer(2,{maxByteLength:10});var a=new Uint8Array(b);a.set([1,2]);var r=a.lastIndexOf(undefined,{valueOf(){b.resize(5);return 4}});return [r,a.length].join(',')});
show('grow-old',function(){var b=new ArrayBuffer(2,{maxByteLength:10});var a=new Uint8Array(b);a.set([1,2]);var r=a.lastIndexOf(2,{valueOf(){b.resize(5);return 4}});return [r,a.length].join(',')});
show('detach',function(){var b=new ArrayBuffer(4);var a=new Uint8Array(b);a.set([1,2,1,2]);var r=a.lastIndexOf(undefined,{valueOf(){b.transfer();return 2}});return [r,a.length].join(',')});
show('detach-value',function(){var b=new ArrayBuffer(4);var a=new Uint8Array(b);a.set([1,2,1,2]);var r=a.lastIndexOf(1,{valueOf(){b.transfer();return 2}});return [r,a.length].join(',')});
show('detached-before',function(){var log=[];var b=new ArrayBuffer(4);var a=new Uint8Array(b);b.transfer();try{a.lastIndexOf(1,{valueOf(){log.push('f');return 0}})}catch(e){return [e.name,e.message,log.join(',')].join('|')}return 'no'});
show('nan-search',function(){var a=new Float32Array([NaN,-0,1.5,NaN]);return [a.lastIndexOf(NaN,{valueOf(){return 3}}),a.lastIndexOf(0,{valueOf(){return 3}}),a.lastIndexOf(1.5,{valueOf(){return 3}})].join(',')});
show('bigint',function(){var a=new BigInt64Array([1n,2n,1n]);return [a.lastIndexOf(1n,{valueOf(){return 2}}),a.lastIndexOf(1,{valueOf(){return 2}})].join(',')});
show('strings',function(){var a=new Uint8Array([1,2,1]);return [a.lastIndexOf('1',{valueOf(){return 2}}),a.lastIndexOf(1,{valueOf(){return 2}})].join(',')});
show('alias',function(){var a=new Uint8Array([1,2,1]);var b=a;return b.lastIndexOf(2,{valueOf(){a[1]=9;return 2}})});
show('call',function(){var a=new Uint8Array([1,2,1]);return Uint8Array.prototype.lastIndexOf.call(a,1,{valueOf(){return 2}})});
show('apply',function(){var a=new Uint8Array([1,2,1]);return Uint8Array.prototype.lastIndexOf.apply(a,[1,{valueOf(){return 2}}])});
show('bound',function(){var a=new Uint8Array([1,2,1]);return a.lastIndexOf.bind(a)(1,{valueOf(){return 2}})});
show('reflect',function(){var a=new Uint8Array([1,2,1]);return Reflect.apply(Uint8Array.prototype.lastIndexOf,a,[1,{valueOf(){return 2}}])});
show('primitive',function(){var a=new Uint8Array([1,2,1]);return [a.lastIndexOf(1),a.lastIndexOf(1,1),a.lastIndexOf(2,-1)].join(',')});
show('search-not-converted',function(){var called=false;var a=new Uint8Array([0,2,3]);var r=a.lastIndexOf({valueOf(){called=true;return 2}});return [r,called].join(',')});
show('nonnative',function(){var a=new Uint8Array([0,2,3]);return [a.lastIndexOf(null,{valueOf(){return 2}}),a.lastIndexOf(undefined,{valueOf(){return 2}}),a.lastIndexOf({1:''},{valueOf(){return 2}}),a.lastIndexOf('',{valueOf(){return 2}})].join(',')});
show('neg-zero-index',function(){var a=new Uint8Array([1,2,1]);return a.lastIndexOf(1,{valueOf(){return -0}})});
show('float-infinity',function(){var a=new Float32Array([0,2.0,3.6,NaN,Infinity]);return [a.lastIndexOf(Infinity,{valueOf(){return 4}}),a.lastIndexOf(2.5,{valueOf(){return 4}}),a.lastIndexOf(3.600001,{valueOf(){return 4}})].join(',')});
show('detached-primitive',function(){var b=new ArrayBuffer(4);var a=new Uint8Array(b);b.transfer();try{a.lastIndexOf(undefined)}catch(e){return e.name+'|'+e.message}return 'no'});"#;

const EXPECTED: &[&str] = &[
    "positive:2",
    "negative:2",
    "below:-1",
    "above:2",
    "nan-index:0",
    "missing-vs-undefined:2,0",
    "order:2|f",
    "throw:RangeError|f",
    "empty-skip:-1|",
    "shrink:0,2",
    "shrink-negative:1,2",
    "grow:-1,5",
    "grow-old:1,5",
    "detach:-1,0",
    "detach-value:-1,0",
    "detached-before:TypeError|Underlying ArrayBuffer has been detached from the view or out-of-bounds|",
    "nan-search:-1,1,2",
    "bigint:2,-1",
    "strings:-1,2",
    "alias:-1",
    "call:2",
    "apply:2",
    "bound:2",
    "reflect:2",
    "primitive:2,0,1",
    "search-not-converted:-1,false",
    "nonnative:-1,-1,-1,-1",
    "neg-zero-index:0",
    "float-infinity:4,-1,-1",
    "detached-primitive:TypeError|Underlying ArrayBuffer has been detached from the view or out-of-bounds",
];

fn run_script(shell: &OsStr, native_lib: Option<&Path>, script: &str) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command
        .args(["-e", script])
        .output()
        .expect("run typed lastIndexOf shell")
}

fn assert_success(label: &str, output: &Output) {
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{label}: {:?}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
}

fn native_shell() -> (std::ffi::OsString, PathBuf) {
    let native = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the pinned jsc shell");
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");
    (native, lib)
}

#[test]
fn typed_last_index_of_converts_from_index_observably() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn typed_last_index_of_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("native", &expected);
    assert_success("rust", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

/// The pinned `typedarray-lastIndexOf.js` relies on the stress harness and a
/// shell `transferArrayBuffer` builtin. Inline the harness and provide that
/// builtin when the engine does not define it, then compare the whole program.
#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_typed_last_index_of_matches_native() {
    let root = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    )
    .join("JSTests");
    let stress = root.join("stress");
    let read = |path: &Path| {
        std::fs::read_to_string(path)
            .unwrap_or_else(|error| panic!("read pinned {}: {error}", path.display()))
    };
    let pre = read(&stress.join("resources/standalone-pre.js"));
    let helper = read(&stress.join("resources/typedarray-test-helper-functions.js"));
    let helper = helper.replacen(
        "load(\"./standalone-pre.js\", \"caller relative\");\n",
        "",
        1,
    );
    let program = read(&stress.join("typedarray-lastIndexOf.js"));
    let program = program.replacen(
        "load(\"./resources/typedarray-test-helper-functions.js\", \"caller relative\");\n",
        "",
        1,
    );
    let shim = "if (typeof transferArrayBuffer === \"undefined\") { \
                function transferArrayBuffer(buffer) { buffer.transfer(); } }\n";
    let source = format!("{pre}\n{helper}\n{shim}{program}\n");
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), &source);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &source);
    assert_success("native", &expected);
    assert_success("rust", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
