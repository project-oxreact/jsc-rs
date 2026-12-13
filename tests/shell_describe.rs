// SPDX-License-Identifier: BSD-3-Clause

//! The shell-only `describe(value)` diagnostic: scalar and string
//! descriptions, object classes without addresses, realm identity, descriptors,
//! shadowing, no argument and bounded rope output.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

const SCALARS: &str = r#"function show(n,f){try{print(n+':'+f())}catch(e){print(n+':'+e.name+'|'+e.message)}}
print('identity:'+[typeof describe,describe.length,describe.name].join('|'));
var d=Object.getOwnPropertyDescriptor(globalThis,'describe');
print('desc:'+[d.writable,d.enumerable,d.configurable].join('|'));
print('noarg:'+describe());
show('int',()=>describe(42));
show('negative',()=>describe(-1));
show('double',()=>describe(1.5));
show('nan',()=>describe(NaN));
show('inf',()=>describe(Infinity));
show('true',()=>describe(true));
show('false',()=>describe(false));
show('null',()=>describe(null));
show('undefined',()=>describe(undefined));"#;

const SCALARS_OUT: &[&str] = &[
    "identity:function|1|describe",
    "desc:true|false|true",
    "noarg:undefined",
    "int:Int32: 42",
    "negative:Int32: -1",
    "double:Double: 4609434218613702656, 1.500000",
    "nan:Double: 9221120237041090560, nan",
    "inf:Double: 9218868437227405312, inf",
    "true:True",
    "false:False",
    "null:Null",
    "undefined:Undefined",
];

const SCRIPT: &str = r#"function show(n,f){try{print(n+':'+f())}catch(e){print(n+':'+e.name+'|'+e.message)}}
var g=createGlobalObject();
print('identity:'+[typeof describe,describe.length,describe.name,describe===g.describe,typeof g.describe].join('|'));
var d=Object.getOwnPropertyDescriptor(globalThis,'describe');
print('desc:'+[d.writable,d.enumerable,d.configurable].join('|'));
print('noarg:'+describe());
show('string',()=>describe('hi'));
show('unicode',()=>describe('é😀'));
show('symbol',()=>describe(Symbol('s')));
show('bigint',()=>describe(123n));
show('object',()=>describe({b:2,a:1}));
show('array',()=>describe([1,2]));
show('function',()=>describe(function f(){}));
show('wrapper',()=>describe(new String('x')));
show('typed',()=>describe(new Uint8Array([1,2])));
show('map',()=>describe(new Map()));
show('weakmap',()=>describe(new WeakMap()));
show('weakset',()=>describe(new WeakSet()));
show('error',()=>describe(new TypeError('x')).startsWith('Object: Error'));
show('coercion',()=>{var log=[];var o={toString(){log.push('t')},valueOf(){log.push('v')},[Symbol.toPrimitive](){log.push('p')}};var d=describe(o);return [log.length,d.startsWith('Object:')].join('|')});
show('tag',()=>{var log=[];var o={};Object.defineProperty(o,Symbol.toStringTag,{get(){log.push('tag');return 'X'}});var d=describe(o);return [log.length,d.startsWith('Object:')].join('|')});
show('proxy',()=>{var log=[];var p=new Proxy({a:1},{get(){log.push('g');return 1},ownKeys(){log.push('k');return []},getOwnPropertyDescriptor(){log.push('d')}});var d=describe(p);return [log.length,d.startsWith('Object: Proxy')].join('|')});
show('revoked',()=>{var p=Proxy.revocable({},{});p.revoke();return describe(p.proxy).startsWith('Object:')});
show('shadow',()=>{var old=describe;describe=function(){return 'shadow'};var r=describe(1);describe=old;return r});"#;

const EXPECTED: &[&str] = &[
    "identity:function|1|describe|false|function",
    "desc:true|false|true",
    "noarg:undefined",
    "string:String,8Bit:(1),length:(2): hi",
    "unicode:String,8Bit:(0),length:(3): é😀",
    "symbol:Symbol: s",
    "bigint:BigInt[heap-allocated]: length=1, sign=false",
    "object:Object: Object {b,a}",
    "array:Object: Array, length: 2",
    "function:Object: Function",
    "wrapper:Object: String",
    "typed:Object: Uint8Array, length: 2",
    "map:Object: Map",
    "weakmap:Object: WeakMap",
    "weakset:Object: WeakSet",
    "error:true",
    "coercion:0|true",
    "tag:0|true",
    "proxy:0|true",
    "revoked:true",
    "shadow:shadow",
];

const TRUNCATED: &str = r#"var s='x'.repeat(1100000);
var d=describe(s);
print(d.length < 2000);
print(d.startsWith('String (rope),8Bit:(1),length:(1100000): x'));
print(d.includes('...[1099000 characters not shown]'));"#;

fn run_script(shell: &OsStr, native_lib: Option<&Path>, script: &str) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command
        .args(["-e", script])
        .output()
        .expect("run describe shell")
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
fn describe_scalars_cover_the_shell_contract() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCALARS);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), SCALARS_OUT);
}

#[test]
fn describe_reports_scalars_and_objects_without_hooks_or_addresses() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
    assert!(!actual.contains("0x"));
}

#[test]
fn describe_truncates_rope_output_to_a_bounded_prefix() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, TRUNCATED);
    assert_success("rust", &output);
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "true\ntrue\ntrue\n"
    );
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn describe_scalars_match_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCALARS);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCALARS);
    assert_success("native", &expected);
    assert_success("rust", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_describe_null_butterfly_matches_native() {
    let path = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    )
    .join("JSTests/stress/describe-null-butterfly.js");
    let source = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read pinned {}: {error}", path.display()));
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), &source);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &source);
    assert_success("native", &expected);
    assert_success("rust", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
