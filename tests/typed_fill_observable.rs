// SPDX-License-Identifier: BSD-3-Clause

//! Observable `TypedArray.prototype.fill`: value conversion before start/end,
//! live length after resizable-buffer changes, BigInt element checks and the
//! primitive fast path kept separate from generic `Array.prototype.fill`.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "40s";

const SCRIPT: &str = r#"function show(n,f){try{print(n+':'+f())}catch(e){print(n+':'+e.name+'|'+e.message)}}
show('order',function(){var log=[];var a=new Uint8Array(5);var v={valueOf(){log.push('v');return 9}};var s={valueOf(){log.push('s');return 1}};var e={valueOf(){log.push('e');return 4}};a.fill(v,s,e);return [a.join(','),log.join(',')].join('|')});
show('value-only',function(){var a=new Uint8Array(3);a.fill({valueOf(){return 7}});return a.join(',')});
show('start-object',function(){var a=new Uint8Array(4);a.fill(5,{valueOf(){return 1}});return a.join(',')});
show('end-object',function(){var a=new Uint8Array(4);a.fill(5,1,{valueOf(){return 3}});return a.join(',')});
show('negative',function(){var log=[];var a=new Uint8Array(4);a.fill(9,{valueOf(){log.push('s');return -2}},{valueOf(){log.push('e');return -1}});return [a.join(','),log.join(',')].join('|')});
show('value-throw',function(){var log=[];var a=new Uint8Array(4);var v={valueOf(){log.push('v');throw new RangeError('val')}};var s={valueOf(){log.push('s');return 1}};try{a.fill(v,s)}catch(e){return [e.name,e.message,log.join(',')].join('|')}return 'no'});
show('start-throw',function(){var log=[];var a=new Uint8Array(4);var v={valueOf(){log.push('v');return 1}};var s={valueOf(){log.push('s');throw new RangeError('start')}};var e={valueOf(){log.push('e');return 2}};try{a.fill(v,s,e)}catch(e){return [e.name,e.message,log.join(',')].join('|')}return 'no'});
show('end-throw',function(){var log=[];var a=new Uint8Array(4);var e={valueOf(){log.push('e');throw new RangeError('end')}};try{a.fill(1,0,e)}catch(e){return [e.name,e.message,log.join(',')].join('|')}return 'no'});
show('bigint-object',function(){var a=new BigInt64Array(3);a.fill({valueOf(){return 5n}});return a.join(',')});
show('bigint-array',function(){var a=new BigInt64Array(3);a.fill([7n]);return a.join(',')});
show('bigint-mismatch',function(){var log=[];var a=new BigInt64Array(3);var s={valueOf(){log.push('s');return 1}};try{a.fill(1,s)}catch(e){return [e.name,e.message,log.join(',')].join('|')}return 'no'});
show('numeric-bigint',function(){var log=[];var a=new Uint8Array(3);var s={valueOf(){log.push('s');return 1}};try{a.fill(1n,s)}catch(e){return [e.name,e.message,log.join(',')].join('|')}return 'no'});
show('target-shrink-value',function(){var b=new ArrayBuffer(4,{maxByteLength:8});var a=new Uint8Array(b);var v={valueOf(){b.resize(2);return 9}};a.fill(v,0,4);return [a.length,a[0],a[1]].join(',')});
show('target-shrink-start',function(){var b=new ArrayBuffer(4,{maxByteLength:8});var a=new Uint8Array(b);var s={valueOf(){b.resize(2);return 0}};a.fill(9,s,4);return [a.length,a[0],a[1]].join(',')});
show('target-detach-value',function(){var b=new ArrayBuffer(4);var a=new Uint8Array(b);var v={valueOf(){b.transfer();return 9}};return a.fill(v,0,2)});
show('target-detach-start',function(){var b=new ArrayBuffer(4);var a=new Uint8Array(b);var s={valueOf(){b.transfer();return 0}};return a.fill(9,s,2)});
show('array-fill-generic',function(){var a=new Array(2);var o={};a.fill(o);return [a[0]===o,a[1]===o].join(',')});"#;

const EXPECTED: &[&str] = &[
    "order:0,9,9,9,0|v,s,e",
    "value-only:7,7,7",
    "start-object:0,5,5,5",
    "end-object:0,5,5,0",
    "negative:0,0,9,0|s,e",
    "value-throw:RangeError|val|v",
    "start-throw:RangeError|start|v,s",
    "end-throw:RangeError|end|e",
    "bigint-object:5,5,5",
    "bigint-array:7,7,7",
    "bigint-mismatch:TypeError|Invalid argument type in ToBigInt operation|",
    "numeric-bigint:TypeError|Conversion from 'BigInt' to 'number' is not allowed.|",
    "target-shrink-value:2,9,9",
    "target-shrink-start:2,9,9",
    "target-detach-value:TypeError|Underlying ArrayBuffer has been detached from the view or out-of-bounds",
    "target-detach-start:TypeError|Underlying ArrayBuffer has been detached from the view or out-of-bounds",
    "array-fill-generic:true,true",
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
        .expect("run typed fill shell")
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
fn typed_fill_converts_value_and_offsets_observably() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn typed_fill_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("native", &expected);
    assert_success("rust", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_typed_fill_programs_match_native() {
    let root = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    )
    .join("JSTests/stress");
    let (native, lib) = native_shell();
    for name in [
        "typed-array-fill.js",
        "typed-array-fill-complicated.js",
        "bigint-typed-array-fill.js",
    ] {
        let path = root.join(name);
        let source = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("read pinned fill test {}: {error}", path.display()));
        let expected = run_script(&native, Some(&lib), &source);
        let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &source);
        assert_success(&format!("native {name}"), &expected);
        assert_success(&format!("rust {name}"), &actual);
        assert_eq!(actual.stdout, expected.stdout, "{name}");
    }
}
