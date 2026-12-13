// SPDX-License-Identifier: BSD-3-Clause

//! Observable `TypedArray.prototype.indexOf` fromIndex: early empty return,
//! length snapshot, live-length trimming, detach, conversion order and strict
//! equality, including borrowed aliases.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "40s";

const SCRIPT: &str = r#"function show(n,f){try{print(n+':'+f())}catch(e){print(n+':'+e.name+'|'+e.message)}}
show('positive',function(){var a=new Uint8Array([1,2,3]);return a.indexOf(2,{valueOf(){return 1}})});
show('negative',function(){var a=new Uint8Array([1,2,3,4]);return a.indexOf(2,{valueOf(){return -3}})});
show('negative-miss',function(){var a=new Uint8Array([1,2,3,4]);return a.indexOf(1,{valueOf(){return -3}})});
show('nan-index',function(){var a=new Uint8Array([1,2,3]);return a.indexOf(1,{valueOf(){return NaN}})});
show('order',function(){var log=[];var a=new Uint8Array([1,2,3]);var r=a.indexOf(3,{valueOf(){log.push('f');return 1}});return [r,log.join(',')].join('|')});
show('throw',function(){var a=new Uint8Array([1]);return a.indexOf(1,{valueOf(){throw new RangeError('f')}})});
show('shrink-undefined',function(){var b=new ArrayBuffer(5,{maxByteLength:10});var a=new Uint8Array(b);a.set([1,2,3,4,5]);var r=a.indexOf(undefined,{valueOf(){b.resize(2);return -2}});return [r,a.length].join(',')});
show('shrink-value',function(){var b=new ArrayBuffer(5,{maxByteLength:10});var a=new Uint8Array(b);a.set([1,2,3,4,5]);var r=a.indexOf(3,{valueOf(){b.resize(2);return 0}});return [r,a.length].join(',')});
show('shrink-prefix',function(){var b=new ArrayBuffer(5,{maxByteLength:10});var a=new Uint8Array(b);a.set([1,2,3,4,5]);var r=a.indexOf(1,{valueOf(){b.resize(2);return 0}});return [r,a.length].join(',')});
show('grow',function(){var b=new ArrayBuffer(2,{maxByteLength:10});var a=new Uint8Array(b);a.set([1,2]);var r=a.indexOf(undefined,{valueOf(){b.resize(5);return 3}});return [r,a.length].join(',')});
show('grow-old',function(){var b=new ArrayBuffer(2,{maxByteLength:10});var a=new Uint8Array(b);a.set([1,2]);var r=a.indexOf(1,{valueOf(){b.resize(5);return 0}});return [r,a.length].join(',')});
show('detach-undefined',function(){var b=new ArrayBuffer(4);var a=new Uint8Array(b);a.set([1,2,3,4]);var r=a.indexOf(undefined,{valueOf(){b.transfer();return 0}});return [r,a.length].join(',')});
show('detach-value',function(){var b=new ArrayBuffer(4);var a=new Uint8Array(b);a.set([1,2,3,4]);var r=a.indexOf(1,{valueOf(){b.transfer();return 0}});return [r,a.length].join(',')});
show('detached-before',function(){var log=[];var b=new ArrayBuffer(4);var a=new Uint8Array(b);b.transfer();try{a.indexOf(1,{valueOf(){log.push('f');return 0}})}catch(e){return [e.name,e.message,log.join(',')].join('|')}return 'no'});
show('empty-skip',function(){var log=[];var a=new Uint8Array(0);var r=a.indexOf(1,{valueOf(){log.push('f');return 0}});return [r,log.join(',')].join('|')});
show('nan-search',function(){var a=new Float32Array([NaN,-0,1.5]);return [a.indexOf(NaN,{valueOf(){return 0}}),a.indexOf(0,{valueOf(){return 1}}),a.indexOf(1.5,{valueOf(){return 2}})].join(',')});
show('bigint',function(){var a=new BigInt64Array([1n,2n,3n]);return [a.indexOf(2n,{valueOf(){return 1}}),a.indexOf(2,{valueOf(){return 1}})].join(',')});
show('strings',function(){var a=new Uint8Array([1,2,3]);return [a.indexOf('1',{valueOf(){return 0}}),a.indexOf(1,{valueOf(){return 0}})].join(',')});
show('alias',function(){var a=new Uint8Array([1,2,3]);var b=a;return b.indexOf(2,{valueOf(){a[1]=9;return 0}})});
show('call',function(){var a=new Uint8Array([1,2,3]);return Uint8Array.prototype.indexOf.call(a,2,{valueOf(){return 1}})});
show('apply',function(){var a=new Uint8Array([1,2,3]);return Uint8Array.prototype.indexOf.apply(a,[2,{valueOf(){return 1}}])});
show('bound',function(){var a=new Uint8Array([1,2,3]);return a.indexOf.bind(a)(2,{valueOf(){return 1}})});
show('reflect',function(){var a=new Uint8Array([1,2,3]);return Reflect.apply(Uint8Array.prototype.indexOf,a,[2,{valueOf(){return 1}}])});
show('primitive',function(){var a=new Uint8Array([1,2,3]);return [a.indexOf(1),a.indexOf(1,1),a.indexOf(2,-1)].join(',')});"#;

const EXPECTED: &[&str] = &[
    "positive:1",
    "negative:1",
    "negative-miss:-1",
    "nan-index:0",
    "order:2|f",
    "throw:RangeError|f",
    "shrink-undefined:-1,2",
    "shrink-value:-1,2",
    "shrink-prefix:0,2",
    "grow:-1,5",
    "grow-old:0,5",
    "detach-undefined:-1,0",
    "detach-value:-1,0",
    "detached-before:TypeError|Underlying ArrayBuffer has been detached from the view or out-of-bounds|",
    "empty-skip:-1|",
    "nan-search:-1,1,2",
    "bigint:1,-1",
    "strings:-1,0",
    "alias:-1",
    "call:1",
    "apply:1",
    "bound:1",
    "reflect:1",
    "primitive:0,-1,-1",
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
        .expect("run typed indexOf shell")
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
fn typed_index_of_converts_from_index_observably() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn typed_index_of_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("native", &expected);
    assert_success("rust", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
