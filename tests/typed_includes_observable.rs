// SPDX-License-Identifier: BSD-3-Clause

//! Observable `TypedArray.prototype.includes` fromIndex: length snapshot,
//! object conversion, resize/detach, SameValueZero and thrown conversions.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "40s";

const SCRIPT: &str = r#"function show(n,f){try{print(n+':'+f())}catch(e){print(n+':'+e.name+'|'+e.message)}}
show('positive',function(){var a=new Uint8Array([1,2,3]);return a.includes(2,{valueOf(){return 1}})});
show('negative',function(){var a=new Uint8Array([1,2,3,4]);return a.includes(2,{valueOf(){return -3}})});
show('negative-miss',function(){var a=new Uint8Array([1,2,3,4]);return a.includes(1,{valueOf(){return -3}})});
show('nan-index',function(){var a=new Uint8Array([1,2,3]);return a.includes(1,{valueOf(){return NaN}})});
show('order',function(){var log=[];var a=new Uint8Array([1,2,3]);var r=a.includes(3,{valueOf(){log.push('f');return 1}});return [r,log.join(',')].join('|')});
show('throw',function(){var a=new Uint8Array([1]);return a.includes(1,{valueOf(){throw new RangeError('f')}})});
show('shrink-undefined',function(){var b=new ArrayBuffer(5,{maxByteLength:10});var a=new Uint8Array(b);a.set([1,2,3,4,5]);var r=a.includes(undefined,{valueOf(){b.resize(2);return -2}});return [r,a.length].join(',')});
show('shrink-value',function(){var b=new ArrayBuffer(5,{maxByteLength:10});var a=new Uint8Array(b);a.set([1,2,3,4,5]);var r=a.includes(3,{valueOf(){b.resize(2);return 0}});return [r,a.length].join(',')});
show('shrink-prefix',function(){var b=new ArrayBuffer(5,{maxByteLength:10});var a=new Uint8Array(b);a.set([1,2,3,4,5]);var r=a.includes(1,{valueOf(){b.resize(2);return 0}});return [r,a.length].join(',')});
show('grow',function(){var b=new ArrayBuffer(2,{maxByteLength:10});var a=new Uint8Array(b);a.set([1,2]);var r=a.includes(undefined,{valueOf(){b.resize(5);return 3}});return [r,a.length].join(',')});
show('grow-old',function(){var b=new ArrayBuffer(2,{maxByteLength:10});var a=new Uint8Array(b);a.set([1,2]);var r=a.includes(1,{valueOf(){b.resize(5);return 0}});return [r,a.length].join(',')});
show('detach-undefined',function(){var b=new ArrayBuffer(4);var a=new Uint8Array(b);a.set([1,2,3,4]);var r=a.includes(undefined,{valueOf(){b.transfer();return 0}});return [r,a.length].join(',')});
show('detach-value',function(){var b=new ArrayBuffer(4);var a=new Uint8Array(b);a.set([1,2,3,4]);var r=a.includes(1,{valueOf(){b.transfer();return 0}});return [r,a.length].join(',')});
show('detached-before',function(){var log=[];var b=new ArrayBuffer(4);var a=new Uint8Array(b);b.transfer();try{a.includes(1,{valueOf(){log.push('f');return 0}})}catch(e){return [e.name,e.message,log.join(',')].join('|')}return 'no'});
show('empty-skip',function(){var log=[];var a=new Uint8Array(0);var r=a.includes(1,{valueOf(){log.push('f');return 0}});return [r,log.join(',')].join('|')});
show('bigint',function(){var a=new BigInt64Array([1n,2n,3n]);return [a.includes(2n,{valueOf(){return 1}}),a.includes(2,{valueOf(){return 1}})].join(',')});
show('float',function(){var a=new Float32Array([NaN,-0,1.5]);return [a.includes(NaN,{valueOf(){return 0}}),a.includes(0,{valueOf(){return 1}}),a.includes(1.5,{valueOf(){return 2}})].join(',')});
show('call',function(){var a=new Uint8Array([1,2,3]);return Uint8Array.prototype.includes.call(a,2,{valueOf(){return 1}})});
show('apply',function(){var a=new Uint8Array([1,2,3]);return Uint8Array.prototype.includes.apply(a,[2,{valueOf(){return 1}}])});
show('bound',function(){var a=new Uint8Array([1,2,3]);return a.includes.bind(a)(2,{valueOf(){return 1}})});
show('reflect',function(){var a=new Uint8Array([1,2,3]);return Reflect.apply(Uint8Array.prototype.includes,a,[2,{valueOf(){return 1}}])});
show('primitive',function(){var a=new Uint8Array([1,2,3]);return [a.includes(1),a.includes(1,1),a.includes(2,-1)].join(',')});"#;

const EXPECTED: &[&str] = &[
    "positive:true",
    "negative:true",
    "negative-miss:false",
    "nan-index:true",
    "order:true|f",
    "throw:RangeError|f",
    "shrink-undefined:true,2",
    "shrink-value:false,2",
    "shrink-prefix:true,2",
    "grow:false,5",
    "grow-old:true,5",
    "detach-undefined:true,0",
    "detach-value:false,0",
    "detached-before:TypeError|Underlying ArrayBuffer has been detached from the view or out-of-bounds|",
    "empty-skip:false|",
    "bigint:true,false",
    "float:true,true,true",
    "call:true",
    "apply:true",
    "bound:true",
    "reflect:true",
    "primitive:true,false,false",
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
        .expect("run typed includes shell")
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
fn typed_includes_converts_from_index_observably() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn typed_includes_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("native", &expected);
    assert_success("rust", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_resizable_includes_matches_native() {
    let path = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    )
    .join("JSTests/stress/typedarray-resize-includes.js");
    let source = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read pinned includes test {}: {error}", path.display()));
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), &source);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &source);
    assert_success("native", &expected);
    assert_success("rust", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
