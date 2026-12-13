// SPDX-License-Identifier: BSD-3-Clause

//! Observable `TypedArray.prototype.copyWithin`: target/start/end conversions
//! in order, live resizable-buffer length, overlap-safe byte copies and raw
//! bit preservation for BigInt and floating elements.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "40s";

const SCRIPT: &str = r#"function show(n,f){try{print(n+':'+f())}catch(e){print(n+':'+e.name+'|'+e.message)}}
show('order',function(){var log=[];var a=new Uint8Array([1,2,3,4,5]);var t={valueOf(){log.push('t');return 1}};var s={valueOf(){log.push('s');return 0}};var e={valueOf(){log.push('e');return 3}};a.copyWithin(t,s,e);return [a.join(','),log.join(',')].join('|')});
show('negative',function(){var log=[];var a=new Uint8Array([1,2,3,4,5]);a.copyWithin({valueOf(){log.push('t');return -2}},{valueOf(){log.push('s');return -4}},{valueOf(){log.push('e');return -1}});return [a.join(','),log.join(',')].join('|')});
show('noop',function(){var log=[];var a=new Uint8Array([1,2,3]);a.copyWithin({valueOf(){log.push('t');return 2}},{valueOf(){log.push('s');return 0}},{valueOf(){log.push('e');return 1}});return [a.join(','),log.join(',')].join('|')});
show('target-throw',function(){var log=[];var a=new Uint8Array([1,2,3]);var t={valueOf(){log.push('t');throw new RangeError('t')}};var s={valueOf(){log.push('s');return 0}};try{a.copyWithin(t,s,2)}catch(e){return [e.name,e.message,log.join(',')].join('|')}return 'no'});
show('start-throw',function(){var log=[];var a=new Uint8Array([1,2,3]);var t={valueOf(){log.push('t');return 1}};var s={valueOf(){log.push('s');throw new RangeError('s')}};var e={valueOf(){log.push('e');return 2}};try{a.copyWithin(t,s,e)}catch(e){return [e.name,e.message,log.join(',')].join('|')}return 'no'});
show('end-throw',function(){var a=new Uint8Array([1,2,3]);var e={valueOf(){throw new RangeError('e')}};try{a.copyWithin(1,0,e)}catch(e){return [e.name,e.message].join('|')}return 'no'});
show('shrink-target',function(){var b=new ArrayBuffer(5,{maxByteLength:10});var a=new Uint8Array(b);a.set([1,2,3,4,5]);var t={valueOf(){b.resize(3);return 1}};a.copyWithin(t,0,4);return [a.length,a.join(',')].join('|')});
show('shrink-start',function(){var b=new ArrayBuffer(5,{maxByteLength:10});var a=new Uint8Array(b);a.set([1,2,3,4,5]);var s={valueOf(){b.resize(2);return 0}};a.copyWithin(2,s,5);return [a.length,a.join(',')].join('|')});
show('grow-target',function(){var b=new ArrayBuffer(3,{maxByteLength:10});var a=new Uint8Array(b);a.set([1,2,3]);var t={valueOf(){b.resize(5);return 3}};a.copyWithin(t,0,3);return [a.length,a.join(',')].join('|')});
show('detach-target',function(){var b=new ArrayBuffer(4);var a=new Uint8Array(b);a.set([1,2,3,4]);var t={valueOf(){b.transfer();return 1}};return a.copyWithin(t,0,3)});
show('detach-end',function(){var b=new ArrayBuffer(4);var a=new Uint8Array(b);a.set([1,2,3,4]);var e={valueOf(){b.transfer();return 3}};return a.copyWithin(1,0,e)});
show('overlap-forward',function(){var a=new Uint8Array([1,2,3,4,5]);a.copyWithin({valueOf(){return 1}},{valueOf(){return 0}},{valueOf(){return 4}});return a.join(',')});
show('overlap-backward',function(){var a=new Uint8Array([1,2,3,4,5]);a.copyWithin({valueOf(){return 0}},{valueOf(){return 1}},{valueOf(){return 4}});return a.join(',')});
show('bigint',function(){var a=new BigInt64Array([1n,2n,3n,4n]);a.copyWithin({valueOf(){return 1}},{valueOf(){return 0}},{valueOf(){return 3}});return a.join(',')});
show('float-bits',function(){var b=new ArrayBuffer(24);var f=new Float32Array(b);var u=new Uint32Array(b);u[0]=0x7fc00001;u[1]=0xff800000;u[2]=0x80000000;u[3]=0x3fc00000;f.copyWithin({valueOf(){return 1}},{valueOf(){return 0}},{valueOf(){return 3}});return [u[1].toString(16),u[2].toString(16),Object.is(f[1],NaN),Object.is(f[2],-Infinity)].join(',')});
show('call',function(){var a=new Uint8Array([1,2,3]);Uint8Array.prototype.copyWithin.call(a,{valueOf(){return 1}},{valueOf(){return 0}},{valueOf(){return 2}});return a.join(',')});"#;

const EXPECTED: &[&str] = &[
    "order:1,1,2,3,5|t,s,e",
    "negative:1,2,3,2,3|t,s,e",
    "noop:1,2,1|t,s,e",
    "target-throw:RangeError|t|t",
    "start-throw:RangeError|s|t,s",
    "end-throw:RangeError|e",
    "shrink-target:3|1,1,2",
    "shrink-start:2|1,2",
    "grow-target:5|1,2,3,0,0",
    "detach-target:TypeError|Underlying ArrayBuffer has been detached from the view or out-of-bounds",
    "detach-end:TypeError|Underlying ArrayBuffer has been detached from the view or out-of-bounds",
    "overlap-forward:1,1,2,3,4",
    "overlap-backward:2,3,4,4,5",
    "bigint:1,1,2,3",
    "float-bits:7fc00001,ff800000,true,true",
    "call:1,1,2",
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
        .expect("run typed copyWithin shell")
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
fn typed_copy_within_converts_offsets_observably() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn typed_copy_within_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("native", &expected);
    assert_success("rust", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_resizable_copy_within_matches_native() {
    let path = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    )
    .join("JSTests/stress/resizable-array-buffer-copy-within-length-update.js");
    let source = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read pinned copyWithin test {}: {error}", path.display()));
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), &source);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &source);
    assert_success("native", &expected);
    assert_success("rust", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
