// SPDX-License-Identifier: BSD-3-Clause

//! `TypedArray.prototype.set` over an array-like source: observable length and
//! element Gets, per-element ToNumber/ToBigInt conversion, resizable-target
//! behavior and the pinned order of errors.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "40s";

const SCRIPT: &str = r#"function show(n, f) { try { print(n + ':' + f()); } catch (e) { print(n + ':' + e.name + '|' + e.message); } }
show('length-order', function () { var log=[]; var a=new Uint8Array(4); var o={get length(){log.push('l');return 2},get 0(){log.push('g0');return 1},get 1(){log.push('g1');return 2}}; a.set(o); return [a[0],a[1],log.join(',')].join('|'); });
show('offset-before-length', function () { var log=[]; var a=new Uint8Array(4); var off={valueOf(){log.push('o');return 1}}; var o={get length(){log.push('l');return 2},0:3,1:4}; a.set(o,off); return [a[1],a[2],log.join(',')].join('|'); });
show('length-valueof', function () { var log=[]; var a=new Uint8Array(4); var o={get length(){return {valueOf(){log.push('l');return 2}}},0:5,1:6}; a.set(o); return [a[0],a[1],log.join(',')].join('|'); });
show('range', function () { var log=[]; var a=new Uint8Array(4); var o={get length(){log.push('l');return 3},0:{valueOf(){log.push('v');return 1}}}; try { a.set(o,2); } catch(e){ return [e.name,e.message,log.join(',')].join('|'); } return 'no'; });
show('length-throw', function () { var a=new Uint8Array(4); var o={get length(){throw new RangeError('len')}}; return a.set(o); });
show('element-throw', function () { var a=new Uint8Array(4); var o={length:2,get 0(){throw new RangeError('get')}}; return a.set(o); });
show('convert-throw', function () { var a=new Uint8Array(4); var o={length:1,0:{valueOf(){throw new RangeError('conv')}}}; return a.set(o); });
show('shrink-convert', function () { var b=new ArrayBuffer(4,{maxByteLength:8}); var a=new Uint8Array(b); var n=0; var o={length:3,0:{valueOf(){n++;return 1}},1:{valueOf(){n++;b.resize(1);return 2}},2:{valueOf(){n++;return 3}}}; a.set(o); return [a.length,a[0],a[1],n].join(','); });
show('bigint-objects', function () { var a=new BigInt64Array(2); var o={length:2,0:{valueOf(){return 1n}},1:{valueOf(){return 2n}}}; a.set(o); return [a[0],a[1]].join(','); });
show('proxy-source', function () { var log=[]; var p=new Proxy({0:1,1:2,length:2},{get(t,k){log.push(String(k));return t[k]}}); var a=new Uint8Array(2); a.set(p); return [a[0],a[1],log.join(',')].join('|'); });
show('missing-offset', function () { var a=new Uint8Array(3); a.set({length:2,0:7,1:8}); return [a[0],a[1],a[2]].join(','); });
show('negative-offset', function () { var a=new Uint8Array(3); return a.set({length:1,0:1},-1); });
show('offset-object-negative', function () { var a=new Uint8Array(3); return a.set({length:1,0:1},{valueOf(){return -1}}); });"#;

const EXPECTED: &[&str] = &[
    "length-order:1|2|l,g0,g1",
    "offset-before-length:3|4|o,l",
    "length-valueof:5|6|l",
    "range:RangeError|Range consisting of offset and length are out of bounds|l",
    "length-throw:RangeError|len",
    "element-throw:RangeError|get",
    "convert-throw:RangeError|conv",
    "shrink-convert:1,1,,3",
    "bigint-objects:1,2",
    "proxy-source:1|2|length,0,1",
    "missing-offset:7,8,0",
    "negative-offset:RangeError|Offset should not be negative",
    "offset-object-negative:RangeError|Offset should not be negative",
];

const BORROWED: &str = r#"function show(n,f){try{print(n+':'+f())}catch(e){print(n+':'+e.name+'|'+e.message)}}
var forms=[
 ['call', function(a,o,off){ Uint8Array.prototype.set.call(a,o,off); }],
 ['apply', function(a,o,off){ Uint8Array.prototype.set.apply(a,[o,off]); }],
 ['bound', function(a,o,off){ var f=Uint8Array.prototype.set.bind(a); f(o,off); }],
 ['bound-method', function(a,o,off){ var f=a.set.bind(a); f(o,off); }],
 ['reflect-proto', function(a,o,off){ Reflect.apply(Uint8Array.prototype.set,a,[o,off]); }],
 ['reflect-method', function(a,o,off){ Reflect.apply(a.set,a,[o,off]); }],
 ['call-method', function(a,o,off){ a.set.call(a,o,off); }],
 ['apply-method', function(a,o,off){ a.set.apply(a,[o,off]); }],
];
for(var i=0;i<forms.length;i++){
  (function(name,form){
    show('form-'+name,function(){
      var log=[]; var a=new Uint8Array(2); var o={get length(){log.push('l');return 1},get 0(){log.push('g');return 9}}; form(a,o); var getter=[a[0],log.join('')].join(',');
      var b=new ArrayBuffer(2,{maxByteLength:4}); var c=new Uint8Array(b); var o2={length:2,0:{valueOf(){b.resize(1);return 1}},1:{valueOf(){return 2}}}; form(c,o2); var resize=[c.length,c[0],c[1]].join(',');
      var d=new Uint8Array([1,2,3,4]); var o3={length:3,0:d[1],1:d[2],2:d[3]}; form(d,o3,1); var alias=d.join('');
      var e=new Uint8Array(4); var offLog=[]; var o4={length:1,0:5}; form(e,o4,{valueOf(){offLog.push('o');return 2}}); var offset=[e[2],offLog.join('')].join(',');
      var t=new Uint8Array([1,2,3,4]); form(t,t.subarray(0,3),1); var typed=t.join('');
      return [getter,resize,alias,offset,typed].join('|');
    });
  })(forms[i][0],forms[i][1]);
}"#;

const BORROWED_EXPECTED: &[&str] = &[
    "form-call:9,lg|1,1,|1234|5,o|1123",
    "form-apply:9,lg|1,1,|1234|5,o|1123",
    "form-bound:9,lg|1,1,|1234|5,o|1123",
    "form-bound-method:9,lg|1,1,|1234|5,o|1123",
    "form-reflect-proto:9,lg|1,1,|1234|5,o|1123",
    "form-reflect-method:9,lg|1,1,|1234|5,o|1123",
    "form-call-method:9,lg|1,1,|1234|5,o|1123",
    "form-apply-method:9,lg|1,1,|1234|5,o|1123",
];

const TYPED_OFFSET: &str = r#"function show(n,f){try{print(n+':'+f())}catch(e){print(n+':'+e.name+'|'+e.message)}}
show('basic',function(){var a=new Uint8Array(4);var s=new Uint8Array([1,2]);a.set(s,{valueOf(){return 1}});return a.join(',')});
show('negative',function(){var a=new Uint8Array(4);var s=new Uint8Array([1]);return a.set(s,{valueOf(){return -1}}) });
show('throw',function(){var a=new Uint8Array(4);var s=new Uint8Array([1]);return a.set(s,{valueOf(){throw new RangeError('off')}}) });
show('range',function(){var log=[];var a=new Uint8Array(2);var s=new Uint8Array([1,2]);try{a.set(s,{valueOf(){log.push('o');return 1}})}catch(e){return [e.name,e.message,log.join(',')].join('|')}return 'no'});
show('target-shrink',function(){var b=new ArrayBuffer(4,{maxByteLength:8});var a=new Uint8Array(b);var s=new Uint8Array([1,2]);a.set(s,{valueOf(){b.resize(2);return 0}});return [a.length,a[0],a[1]].join(',')});
show('target-grow',function(){var b=new ArrayBuffer(2,{maxByteLength:8});var a=new Uint8Array(b);var s=new Uint8Array([1,2]);a.set(s,{valueOf(){b.resize(4);return 0}});return [a.length,a[0],a[1]].join(',')});
show('target-detach',function(){var b=new ArrayBuffer(4);var a=new Uint8Array(b);var s=new Uint8Array([1,2]);return a.set(s,{valueOf(){b.transfer();return 0}}) });
show('source-shrink',function(){var a=new Uint8Array(4);var b=new ArrayBuffer(4,{maxByteLength:8});var s=new Uint8Array(b);s[0]=1;s[1]=2;s[2]=3;s[3]=4;a.set(s,{valueOf(){b.resize(2);return 1}});return [a.length,a[0],a[1],a[2]].join(',')});
show('source-grow',function(){var a=new Uint8Array(6);var b=new ArrayBuffer(2,{maxByteLength:8});var s=new Uint8Array(b);s[0]=1;s[1]=2;a.set(s,{valueOf(){b.resize(4);return 0}});return [a[0],a[1],a[2],a[3]].join(',')});
show('source-detach',function(){var a=new Uint8Array(4);var b=new ArrayBuffer(4);var s=new Uint8Array(b);return a.set(s,{valueOf(){b.transfer();return 0}}) });
show('target-detached-before',function(){var b=new ArrayBuffer(4);var a=new Uint8Array(b);var s=new Uint8Array([1]);b.transfer();return a.set(s,{valueOf(){return 0}}) });
show('source-detached-before',function(){var a=new Uint8Array(4);var b=new ArrayBuffer(4);var s=new Uint8Array(b);b.transfer();return a.set(s,{valueOf(){return 0}}) });
show('content-mismatch',function(){var a=new BigInt64Array(2);var s=new Uint8Array([1,2]);return a.set(s,{valueOf(){return 0}}) });
show('overlap',function(){var a=new Uint8Array([1,2,3,4,5]);a.set(a.subarray(0,4),{valueOf(){return 1}});return a.join(',')});
show('call',function(){var a=new Uint8Array(3);var s=new Uint8Array([1,2]);Uint8Array.prototype.set.call(a,s,{valueOf(){return 1}});return a.join(',')});
show('apply',function(){var a=new Uint8Array(3);var s=new Uint8Array([3,4]);Reflect.apply(Uint8Array.prototype.set,a,[s,{valueOf(){return 1}}]);return a.join(',')});
show('bound',function(){var a=new Uint8Array(3);var s=new Uint8Array([5,6]);var f=a.set.bind(a);f(s,{valueOf(){return 1}});return a.join(',')});"#;

const TYPED_OFFSET_EXPECTED: &[&str] = &[
    "basic:0,1,2,0",
    "negative:RangeError|Offset should not be negative",
    "throw:RangeError|off",
    "range:RangeError|Range consisting of offset and length are out of bounds|o",
    "target-shrink:2,1,2",
    "target-grow:4,1,2",
    "target-detach:TypeError|Underlying ArrayBuffer has been detached from the view or out-of-bounds",
    "source-shrink:4,0,1,2",
    "source-grow:1,2,0,0",
    "source-detach:TypeError|Underlying ArrayBuffer has been detached from the view or out-of-bounds",
    "target-detached-before:TypeError|Underlying ArrayBuffer has been detached from the view or out-of-bounds",
    "source-detached-before:TypeError|Underlying ArrayBuffer has been detached from the view or out-of-bounds",
    "content-mismatch:TypeError|Content types of source and destination typed arrays are different",
    "overlap:1,1,2,3,4",
    "call:0,1,2",
    "apply:0,3,4",
    "bound:0,5,6",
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
        .expect("run typed set shell")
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
fn array_like_set_reads_and_converts_observably() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
fn borrowed_forms_share_array_like_set_dispatch() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, BORROWED);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), BORROWED_EXPECTED);
}

#[test]
fn typed_source_set_converts_object_offset_observably() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, TYPED_OFFSET);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), TYPED_OFFSET_EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn typed_source_set_offset_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), TYPED_OFFSET);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, TYPED_OFFSET);
    assert_success("native", &expected);
    assert_success("rust", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn borrowed_forms_match_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), BORROWED);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, BORROWED);
    assert_success("native", &expected);
    assert_success("rust", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn array_like_set_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("native", &expected);
    assert_success("rust", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_typedarray_set_resize_matches_native() {
    let path = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    )
    .join("JSTests/stress/typedarray-set-resize.js");
    let source = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read pinned set test {}: {error}", path.display()));
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), &source);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &source);
    assert_success("native", &expected);
    assert_success("rust", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
