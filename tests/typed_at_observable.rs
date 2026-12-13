// SPDX-License-Identifier: BSD-3-Clause

//! Observable `TypedArray.prototype.at`: index conversion after the target
//! length is captured, offset from that original length, then a live-bounds
//! element read. Covers throws, resize, detach and borrowed forms.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "40s";

const SCRIPT: &str = r#"function show(n,f){try{print(n+':'+f())}catch(e){print(n+':'+e.name+'|'+e.message)}}
show('positive',function(){var a=new Uint8Array([10,20,30]);return a.at({valueOf(){return 1}})});
show('negative',function(){var a=new Uint8Array([10,20,30,40,50]);return a.at({valueOf(){return -2}})});
show('below',function(){var a=new Uint8Array([10,20,30]);return a.at({valueOf(){return -4}})});
show('above',function(){var a=new Uint8Array([10,20,30]);return a.at({valueOf(){return 4}})});
show('nan',function(){var a=new Uint8Array([10,20]);return a.at({valueOf(){return NaN}})});
show('infinity',function(){var a=new Uint8Array([10,20]);return [a.at({valueOf(){return Infinity}}),a.at({valueOf(){return -Infinity}})].join(',')});
show('order',function(){var log=[];var a=new Uint8Array([10,20,30]);var r=a.at({valueOf(){log.push('i');return -1}});return [r,log.join(',')].join('|')});
show('throw',function(){var a=new Uint8Array([10,20]);return a.at({valueOf(){throw new RangeError('idx')}})});
show('shrink',function(){var b=new ArrayBuffer(5,{maxByteLength:10});var a=new Uint8Array(b);a.set([1,2,3,4,5]);var r=a.at({valueOf(){b.resize(2);return -2}});return [r,a.length].join(',')});
show('shrink-hit',function(){var b=new ArrayBuffer(5,{maxByteLength:10});var a=new Uint8Array(b);a.set([1,2,3,4,5]);var r=a.at({valueOf(){b.resize(2);return -1}});return [r,a.length].join(',')});
show('grow',function(){var b=new ArrayBuffer(2,{maxByteLength:10});var a=new Uint8Array(b);a.set([1,2]);var r=a.at({valueOf(){b.resize(5);return 2}});return [r,a.length].join(',')});
show('detach',function(){var b=new ArrayBuffer(4);var a=new Uint8Array(b);a.set([1,2,3,4]);var r=a.at({valueOf(){b.transfer();return 1}});return [r,a.length].join(',')});
show('detached-before',function(){var log=[];var b=new ArrayBuffer(4);var a=new Uint8Array(b);b.transfer();try{a.at({valueOf(){log.push('i');return 0}})}catch(e){return [e.name,e.message,log.join(',')].join('|')}return 'no'});
show('bigint',function(){var a=new BigInt64Array([1n,2n,3n]);return a.at({valueOf(){return -1}})});
show('float',function(){var a=new Float32Array([NaN,-0,1.5]);return [Object.is(a.at({valueOf(){return 0}}),NaN),Object.is(a.at({valueOf(){return 1}}),-0),a.at({valueOf(){return 2}})].join(',')});
show('call',function(){var a=new Uint8Array([1,2,3]);return Uint8Array.prototype.at.call(a,{valueOf(){return 1}})});
show('bound',function(){var a=new Uint8Array([1,2,3]);return a.at.bind(a)({valueOf(){return 2}})});
show('reflect',function(){var a=new Uint8Array([1,2,3]);return Reflect.apply(Uint8Array.prototype.at,a,[{valueOf(){return -1}}])});
show('primitive',function(){var a=new Uint8Array([1,2,3]);return [a.at(0),a.at(-1),a.at(3)].join(',')});"#;

const EXPECTED: &[&str] = &[
    "positive:20",
    "negative:40",
    "below:undefined",
    "above:undefined",
    "nan:10",
    "infinity:,",
    "order:30|i",
    "throw:RangeError|idx",
    "shrink:,2",
    "shrink-hit:,2",
    "grow:,5",
    "detach:,0",
    "detached-before:TypeError|Underlying ArrayBuffer has been detached from the view or out-of-bounds|",
    "bigint:3",
    "float:true,true,1.5",
    "call:2",
    "bound:3",
    "reflect:3",
    "primitive:1,3,",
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
        .expect("run typed at shell")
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
fn typed_at_converts_index_observably() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn typed_at_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("native", &expected);
    assert_success("rust", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
