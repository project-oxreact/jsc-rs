// SPDX-License-Identifier: BSD-3-Clause

//! `TypedArray.from` fast path for pristine typed-array sources.
//!
//! A mapper, a non-typed source, a custom iterator, a foreign or derived
//! constructor, or a script override keeps the observable generic path. The
//! fast path copies only when a built-in constructor of this realm receives a
//! pristine typed view and no mapper, with the detached/resizable and content
//! type errors of the pinned shell.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "40s";

const SCRIPT: &str = r#"function show(name, f) { try { print(name + ':' + f()); } catch (e) { print(name + ':' + e.name + '|' + e.message); } }
show('same', function () { var a = new Uint8Array([1,2,3]); var b = Uint8Array.from(a); return [b.length,b[0],b[1],b[2],b===a].join(','); });
show('numeric-cross', function () { var a = new Int32Array([1,-1,300,1.9]); var b = Uint8Array.from(a); return [b.length,b[0],b[1],b[2],b[3]].join(','); });
show('bigint-mismatch', function () { return BigInt64Array.from(new Int32Array([0,1,2,3])); });
show('numeric-from-bigint', function () { return Int32Array.from(new BigInt64Array([1n,2n])); });
show('array-to-bigint', function () { return BigInt64Array.from([0,1,2,3]); });
show('array-double-to-bigint', function () { return BigInt64Array.from([0.0,0.1]); });
show('mapper', function () { var a = new Uint8Array([1,2,3]); var log=[]; var b = Uint8Array.from(a, function(v,i){log.push(i+':'+v);return v*2;}); return [b[0],b[1],b[2],log.join(',')].join('|'); });
show('mapper-this', function () { var a = new Uint8Array([1,2]); var o={k:10}; var b=Uint8Array.from(a,function(v){return v+this.k;},o); return b[0]+','+b[1]; });
show('custom-iter', function () { var a = new Uint8Array([1,2,3]); a[Symbol.iterator]=function(){var i=0;return {next:function(){return i<3?{value:10+i++,done:false}:{value:undefined,done:true};}};}; var b=Uint8Array.from(a); return [b[0],b[1],b[2]].join(','); });
show('iter-undefined', function () { var a = new Uint8Array([1,2,3]); a[Symbol.iterator]=undefined; var b=Uint8Array.from(a); return [b.length,b[0],b[1],b[2]].join(','); });
show('iter-undefined-bigint', function () { var a = new Uint8Array([1,2,3]); a[Symbol.iterator]=undefined; return BigInt64Array.from(a); });
show('values-override', function () { var a = new Uint8Array([1,2,3]); var p=Object.getPrototypeOf(Uint8Array.prototype); var old=p.values; p.values=function(){var i=0;return {next:function(){return i<3?{value:50+i++,done:false}:{value:undefined,done:true};}};}; try { var b=Uint8Array.from(a); return [b[0],b[1],b[2]].join(','); } finally { p.values=old; } });
show('iterator-next-override', function () { var a = new Uint8Array([1,2,3]); var p=Object.getPrototypeOf([].values()); var old=p.next; p.next=function(){return {done:true};}; try { return Uint8Array.from(a).length; } finally { p.next=old; } });
show('iterator-next-restore', function () { var a = new Uint8Array([1,2,3]); var p=Object.getPrototypeOf([].values()); var old=p.next; p.next=function(){return {done:true};}; var during=Uint8Array.from(a).length; p.next=old; return [during,Uint8Array.from(a).length].join(','); });
show('detached-source', function () { var buf=new ArrayBuffer(4); var a=new Uint8Array(buf); buf.transfer(); return Uint8Array.from(a); });
show('resizable-shrink', function () { var buf=new ArrayBuffer(8,{maxByteLength:16}); var a=new Uint8Array(buf); a[0]=1;a[1]=2;a[2]=3;a[3]=4; buf.resize(2); var b=Uint8Array.from(a); return [a.length,b.length,b[0],b[1]].join(','); });
show('target-proto', function () { var old=Uint8Array.prototype; Uint8Array.prototype={}; try { var b=Uint8Array.from(new Uint8Array([1,2])); return Object.getPrototypeOf(b)===old; } finally { Uint8Array.prototype=old; } });
show('dataview', function () { var b=new DataView(new ArrayBuffer(4)); var r=Uint8Array.from(b); return [r.length, r[0]].join(','); });
show('call-other-ctor', function () { var b = Uint8Array.from.call(Int8Array, new Uint8Array([1,2,3])); return [b.constructor===Int8Array,b.length,b[0],b[1],b[2]].join(','); });
show('derived', function () { class My extends Uint8Array {} var b=My.from(new Uint8Array([1,2,3])); return [b instanceof My,b.constructor===My,b.length,b[0],b[1],b[2]].join(','); });
show('derived-mapper', function () { class My extends Uint8Array {} var b=My.from(new Uint8Array([1,2]),function(v){return v+1;}); return [b instanceof My,b.length,b[0],b[1]].join(','); });
show('override-from', function () { var old=Uint8Array.from; Uint8Array.from=function(x){return 'custom';}; try { return Uint8Array.from(new Uint8Array([1,2])); } finally { Uint8Array.from=old; } });"#;

const EXPECTED: &[&str] = &[
    "same:3,1,2,3,false",
    "numeric-cross:4,1,255,44,1",
    "bigint-mismatch:TypeError|Content types of source and destination typed arrays are different",
    "numeric-from-bigint:TypeError|Content types of source and destination typed arrays are different",
    "array-to-bigint:TypeError|Invalid argument type in ToBigInt operation",
    "array-double-to-bigint:TypeError|Invalid argument type in ToBigInt operation",
    "mapper:2|4|6|0:1,1:2,2:3",
    "mapper-this:11,12",
    "custom-iter:10,11,12",
    "iter-undefined:3,1,2,3",
    "iter-undefined-bigint:TypeError|Invalid argument type in ToBigInt operation",
    "values-override:1,2,3",
    "iterator-next-override:0",
    "iterator-next-restore:0,3",
    "detached-source:TypeError|Underlying ArrayBuffer has been detached from the view or out-of-bounds",
    "resizable-shrink:2,2,1,2",
    "target-proto:true",
    "dataview:0,",
    "call-other-ctor:true,3,1,2,3",
    "derived:true,true,3,1,2,3",
    "derived-mapper:true,2,2,3",
    "override-from:custom",
];

const MAPPER_OOB: &str = r#"function show(name, f) { try { print(name + ':' + f()); } catch (e) { print(name + ':' + e.name + '|' + e.message); } }
show('source-shrink', function () { var rab=new ArrayBuffer(32,{maxByteLength:64}); var source=new Int32Array(rab,0,8); for(var i=0;i<8;i++) source[i]=i+1; source[Symbol.iterator]=null; var calls=0; var result=Int32Array.from(source,function(v,k){calls++; if(k===4) rab.resize(16); return v;}); return [calls,result.length,result[4],result[5]].join(','); });
show('source-shrink-early', function () { var rab=new ArrayBuffer(32,{maxByteLength:64}); var source=new Int32Array(rab,0,8); for(var i=0;i<8;i++) source[i]=i+1; source[Symbol.iterator]=null; var calls=0; var result=Int32Array.from(source,function(v,k){calls++; if(k===0) rab.resize(8); return v;}); return [calls,result.length,result[0],result[1]].join(','); });
show('source-detach', function () { var buffer=new ArrayBuffer(256); var source=new Int32Array(buffer); source[Symbol.iterator]=null; var calls=0; try { Int32Array.from(source,function(v,k){ if(k===4) buffer.transfer(); calls++; return v; }); } catch (e) { return 'throw'; } return calls; });
show('source-detach-early', function () { var buffer=new ArrayBuffer(256); var source=new Int32Array(buffer); source[Symbol.iterator]=null; var calls=0; try { Int32Array.from(source,function(v,k){ if(k===0) buffer.transfer(); calls++; return v; }); } catch (e) { return 'throw'; } return calls; });
show('result-shrink', function () { var rab; class Fixed extends Int32Array { constructor(n) { rab=new ArrayBuffer(4*n,{maxByteLength:8*n}); super(rab,0,n); } } var calls=0; Fixed.from({length:8},function(v,k){calls++; if(k===2) rab.resize(4); return k;}); return calls; });
show('result-detach', function () { var buffer; class View extends Int32Array { constructor(n) { buffer=new ArrayBuffer(4*n); super(buffer); } } var calls=0; View.from({length:8},function(v,k){calls++; if(k===2) buffer.transfer(); return k;}); return calls; });
show('oob-mapped-valueof', function () { var rab; class Fixed extends Int32Array { constructor(n) { rab=new ArrayBuffer(4*n,{maxByteLength:8*n}); super(rab,0,n); } } var calls=0, valueOf=0; Fixed.from({length:8},function(v,k){calls++; if(k===2) rab.resize(4); return {valueOf:function(){valueOf++; return k;}};}); return [calls,valueOf].join(','); });
show('custom-iterator-shrink', function () { var rab=new ArrayBuffer(32,{maxByteLength:64}); var source=new Int32Array(rab,0,8); for(var i=0;i<8;i++) source[i]=i+1; source[Symbol.iterator]=function(){ var i=0; return { next:function(){ var r=i<8 ? {value:i+1,done:false} : {done:true}; i++; return r; } }; }; var calls=0; var result=Int32Array.from(source,function(v,k){calls++; if(k===4) rab.resize(16); return v;}); return [calls,result.length,result[7]].join(','); });
show('custom-iterator-detach', function () { var buffer=new ArrayBuffer(32); var source=new Int32Array(buffer); for(var i=0;i<8;i++) source[i]=i+1; source[Symbol.iterator]=function(){ var i=0; return { next:function(){ var r=i<8 ? {value:i+1,done:false} : {done:true}; i++; return r; } }; }; var calls=0; try { Int32Array.from(source,function(v,k){calls++; if(k===4) buffer.transfer(); return v;}); } catch (e) { return 'throw'; } return calls; });
show('no-mapper-shrink', function () { var rab=new ArrayBuffer(32,{maxByteLength:64}); var source=new Int32Array(rab,0,8); for(var i=0;i<8;i++) source[i]=i+1; source[Symbol.iterator]=null; rab.resize(8); var result=Int32Array.from(source); return [result.length,result[0],result[1]].join(','); });"#;

const MAPPER_OOB_EXPECTED: &[&str] = &[
    "source-shrink:5,8,5,0",
    "source-shrink-early:1,8,1,0",
    "source-detach:5",
    "source-detach-early:1",
    "result-shrink:3",
    "result-detach:3",
    "oob-mapped-valueof:3,2",
    "custom-iterator-shrink:8,8,8",
    "custom-iterator-detach:8",
    "no-mapper-shrink:0,,",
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
        .expect("run typed from shell")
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
fn typed_array_from_fast_path_matches_pinned_semantics() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
fn mapper_bounds_stop_source_and_result_views() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, MAPPER_OOB);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), MAPPER_OOB_EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn mapper_out_of_bounds_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), MAPPER_OOB);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, MAPPER_OOB);
    assert_success("native", &expected);
    assert_success("rust", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn typed_array_from_fast_path_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("native", &expected);
    assert_success("rust", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_mapper_out_of_bounds_programs_match_native() {
    let root = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    )
    .join("JSTests/stress");
    let (native, lib) = native_shell();
    for name in [
        "typedarray-from-oob.js",
        "typedarray-from-oob-not-detached.js",
    ] {
        let path = root.join(name);
        let source = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("read pinned from test {}: {error}", path.display()));
        let script = format!("var testLoopCount=1;\n{source}");
        let expected = run_script(&native, Some(&lib), &script);
        let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &script);
        assert_success(&format!("native {name}"), &expected);
        assert_success(&format!("rust {name}"), &actual);
        assert_eq!(actual.stdout, expected.stdout, "{name}");
    }
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn bigint64_array_from_array_throw_matches_native() {
    let path = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    )
    .join("JSTests/stress/bigint64-array-from-array-throw.js");
    let source = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read pinned from test {}: {error}", path.display()));
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), &source);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &source);
    assert_success("native", &expected);
    assert_success("rust", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
