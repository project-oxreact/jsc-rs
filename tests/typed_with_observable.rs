// SPDX-License-Identifier: BSD-3-Clause

//! Observable `TypedArray.prototype.with`: the index and replacement convert
//! in order after the original length is captured, then the live view supplies
//! a copy of that length with shrunk-tail defaults. Covers throws, resize,
//! detach, numeric and BigInt views, floating tails and borrowed forms.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "40s";

const SCRIPT: &str = r#"function show(n,f){try{print(n+':'+f())}catch(e){print(n+':'+e.name+'|'+e.message)}}
function showA(n,f){try{var a=f();print(n+':'+a.length+'|'+Array.prototype.join.call(a,','))}catch(e){print(n+':'+e.name+'|'+e.message)}}
showA('positive',function(){return new Uint8Array([1,2,3]).with({valueOf(){return 1}},9)});
showA('negative',function(){return new Uint8Array([1,2,3]).with({valueOf(){return -1}},9)});
showA('nan-index',function(){return new Uint8Array([1,2,3]).with({valueOf(){return NaN}},9)});
showA('neg-zero',function(){return new Uint8Array([1,2,3]).with({valueOf(){return -0}},9)});
showA('missing',function(){return new Uint8Array([1,2,3]).with()});
showA('undefined-index',function(){return new Uint8Array([1,2,3]).with(undefined,{valueOf(){return 9}})});
showA('missing-value',function(){return new Uint8Array([1,2,3]).with({valueOf(){return 1}})});
showA('infinity',function(){return new Uint8Array([1,2,3]).with({valueOf(){return Infinity}},9)});
showA('below',function(){return new Uint8Array([1,2,3]).with({valueOf(){return -4}},9)});
showA('above',function(){return new Uint8Array([1,2,3]).with({valueOf(){return 4}},9)});
show('order',function(){var log=[];var a=new Uint8Array([1,2,3]);var r=a.with({valueOf(){log.push('i');return 1}},{valueOf(){log.push('v');return 9}});return [Array.prototype.join.call(r,','),log.join(',')].join('|')});
show('index-throw',function(){var log=[];var a=new Uint8Array([1,2,3]);try{a.with({valueOf(){log.push('i');throw new RangeError('idx')}},{valueOf(){log.push('v');return 9}})}catch(e){return [e.name,e.message,log.join(',')].join('|')}});
show('value-throw',function(){var log=[];var a=new Uint8Array([1,2,3]);try{a.with({valueOf(){log.push('i');return 10}},{valueOf(){log.push('v');throw new RangeError('val')}})}catch(e){return [e.name,e.message,log.join(',')].join('|')}});
show('value-before-range',function(){var log=[];var a=new Uint8Array([1,2,3]);try{a.with({valueOf(){log.push('i');return 10}},{valueOf(){log.push('v');return 9}})}catch(e){return [e.name,e.message,log.join(',')].join('|')}});
show('neg-zero-order',function(){var log=[];var a=new Uint8Array([1,2,3]);var r=a.with({valueOf(){log.push('i');return -0}},{valueOf(){log.push('v');return 9}});return [Array.prototype.join.call(r,','),log.join(',')].join('|')});
showA('shrink-index',function(){var b=new ArrayBuffer(5,{maxByteLength:10});var a=new Uint8Array(b);a.set([1,2,3,4,5]);return a.with({valueOf(){b.resize(2);return 4}},9)});
show('shrink-index-error',function(){var b=new ArrayBuffer(5,{maxByteLength:10});var a=new Uint8Array(b);a.set([1,2,3,4,5]);try{a.with({valueOf(){b.resize(2);return 4}},9)}catch(e){return e.name+'|'+e.message}return 'no'});
showA('shrink-value',function(){var b=new ArrayBuffer(5,{maxByteLength:10});var a=new Uint8Array(b);a.set([1,2,3,4,5]);return a.with(0,{valueOf(){b.resize(2);return 9}})});
show('shrink-value-order',function(){var log=[];var b=new ArrayBuffer(5,{maxByteLength:10});var a=new Uint8Array(b);a.set([1,2,3,4,5]);var r=a.with({valueOf(){log.push('i');return 0}},{valueOf(){log.push('v');b.resize(2);return 9}});return [Array.prototype.join.call(r,','),log.join(',')].join('|')});
showA('grow',function(){var b=new ArrayBuffer(2,{maxByteLength:10});var a=new Uint8Array(b);a.set([1,2]);return a.with({valueOf(){b.resize(5);return 3}},9)});
show('grow-len',function(){var b=new ArrayBuffer(2,{maxByteLength:10});var a=new Uint8Array(b);a.set([1,2]);var r=a.with({valueOf(){b.resize(5);return 3}},9);return [r.length,a.length].join(',')});
showA('grow-index-old',function(){var b=new ArrayBuffer(2,{maxByteLength:10});var a=new Uint8Array(b);a.set([1,2]);return a.with({valueOf(){b.resize(5);return 1}},9)});
showA('shrink-zero',function(){var b=new ArrayBuffer(8,{maxByteLength:16});var a=new Uint8Array(b);return a.with(0,{valueOf(){b.resize(0);return 9}})});
show('shrink-zero-error',function(){var b=new ArrayBuffer(8,{maxByteLength:16});var a=new Uint8Array(b);try{a.with(0,{valueOf(){b.resize(0);return 9}})}catch(e){return e.name+'|'+e.message}return 'no'});
show('shrink-float',function(){var b=new ArrayBuffer(16,{maxByteLength:32});var a=new Float64Array(b);a.set([1.5,2.5]);var r=a.with(0,{valueOf(){b.resize(8);return 9}});return [r.length,Array.prototype.join.call(r,','),Object.is(r[1],NaN)].join('|')});
show('shrink-float-bits',function(){var b=new ArrayBuffer(16,{maxByteLength:32});var a=new Float64Array(b);a.set([1.5,2.5]);var r=a.with(0,{valueOf(){b.resize(8);return 9}});var dv=new DataView(r.buffer);return [dv.getUint32(8).toString(16),dv.getUint32(12).toString(16)].join(',')});
show('shrink-bigint',function(){var b=new ArrayBuffer(32,{maxByteLength:64});var a=new BigInt64Array(b);a.set([1n,2n,3n,4n]);try{a.with(0,{valueOf(){b.resize(16);return 9n}})}catch(e){return e.name+'|'+e.message}return 'no'});
show('shrink-bigint-order',function(){var log=[];var b=new ArrayBuffer(32,{maxByteLength:64});var a=new BigInt64Array(b);a.set([1n,2n,3n,4n]);try{a.with({valueOf(){log.push('i');return 0}},{valueOf(){log.push('v');b.resize(16);return 9n}})}catch(e){return [e.name,e.message,log.join(',')].join('|')}return 'no'});
show('detach-index',function(){var b=new ArrayBuffer(5);var a=new Uint8Array(b);try{a.with({valueOf(){b.transfer();return 1}},9)}catch(e){return e.name+'|'+e.message}return 'no'});
show('detach-value',function(){var b=new ArrayBuffer(5);var a=new Uint8Array(b);try{a.with(1,{valueOf(){b.transfer();return 9}})}catch(e){return e.name+'|'+e.message}return 'no'});
show('detach-before',function(){var b=new ArrayBuffer(5);var a=new Uint8Array(b);b.transfer();try{a.with({valueOf(){return 1}},9)}catch(e){return e.name+'|'+e.message}return 'no'});
showA('bigint',function(){return new BigInt64Array([1n,2n,3n]).with({valueOf(){return -1}},{valueOf(){return 9n}})});
show('bigint-number-value',function(){try{new BigInt64Array([1n]).with(0,{valueOf(){return 9}})}catch(e){return e.name+'|'+e.message}return 'no'});
show('number-bigint-value',function(){try{new Uint8Array([1]).with(0,{valueOf(){return 9n}})}catch(e){return e.name+'|'+e.message}return 'no'});
showA('value-string',function(){return new Uint8Array([1,2]).with(0,{toString(){return '7'}})});
show('value-symbol',function(){try{new Uint8Array([1]).with(0,Symbol('s'))}catch(e){return e.name+'|'+e.message}return 'no'});
show('value-nan-float',function(){var a=new Float32Array([1,2]);var r=a.with(0,{valueOf(){return NaN}});return [Object.is(r[0],NaN),r[1]].join(',')});
show('value-negzero-float',function(){var a=new Float32Array([1,2]);var r=a.with(0,{valueOf(){return -0}});return [Object.is(r[0],-0),r[1]].join(',')});
show('alias',function(){var a=new Uint8Array([1,2,3]);var r=a.with({valueOf(){a[1]=8;return 1}},9);return [Array.prototype.join.call(a,','),Array.prototype.join.call(r,',')].join('|')});
show('independent',function(){var a=new Uint8Array([1,2,3]);var r=a.with(1,9);a[1]=7;r[2]=8;return [Array.prototype.join.call(a,','),Array.prototype.join.call(r,',')].join('|')});
showA('call',function(){var a=new Uint8Array([1,2,3]);return Uint8Array.prototype.with.call(a,{valueOf(){return 1}},{valueOf(){return 9}})});
showA('apply',function(){var a=new Uint8Array([1,2,3]);return Uint8Array.prototype.with.apply(a,[{valueOf(){return 1}},{valueOf(){return 9}}])});
showA('bound',function(){var a=new Uint8Array([1,2,3]);return a.with.bind(a)({valueOf(){return 1}},{valueOf(){return 9}})});
showA('reflect',function(){var a=new Uint8Array([1,2,3]);return Reflect.apply(Uint8Array.prototype.with,a,[{valueOf(){return 1}},{valueOf(){return 9}}])});
showA('primitive',function(){return new Uint8Array([1,2,3]).with(1,9)});
showA('primitive-negzero',function(){return new Uint8Array([1,2,3]).with(-0,9)});
show('frac',function(){var a=new Uint8Array([1,2,3]);var r=a.with({valueOf(){return -1.9}},9);return Array.prototype.join.call(r,',')});
show('frac2',function(){var a=new Uint8Array([1,2,3]);var r=a.with({valueOf(){return 1.9}},9);return Array.prototype.join.call(r,',')});
show('clamped',function(){var a=new Uint8ClampedArray([1,2,3]);var r=a.with({valueOf(){return 1}},{valueOf(){return 300}});return Array.prototype.join.call(r,',')});
show('bigint-u',function(){var a=new BigUint64Array([1n,2n]);var r=a.with({valueOf(){return 1}},{valueOf(){return -1n}});return Array.prototype.join.call(r,',')});
show('f32bits',function(){var b=new ArrayBuffer(8,{maxByteLength:16});var a=new Float32Array(b);a.set([1.5,2.5]);var r=a.with(0,{valueOf(){b.resize(4);return 9}});var dv=new DataView(r.buffer);return [r.length,r[1],dv.getUint32(4).toString(16),r.buffer.resizable,r.buffer.maxByteLength].join('|')});
show('f16bits',function(){var b=new ArrayBuffer(8,{maxByteLength:16});var a=new Float16Array(b);a.set([1.5,2.5,3.5,4.5]);var r=a.with(0,{valueOf(){b.resize(4);return 9}});var dv=new DataView(r.buffer);return [r.length,r[1],Object.is(r[1],NaN),dv.getUint16(2).toString(16),dv.getUint16(4).toString(16),dv.getUint16(6).toString(16)].join('|')});
show('result-resizable',function(){var b=new ArrayBuffer(4,{maxByteLength:8});var a=new Uint8Array(b);var r=a.with({valueOf(){return 0}},1);return [r.buffer===b,r.buffer.resizable,r.buffer.maxByteLength].join(',')});"#;

const EXPECTED: &[&str] = &[
    "positive:3|1,9,3",
    "negative:3|1,2,9",
    "nan-index:3|9,2,3",
    "neg-zero:3|9,2,3",
    "missing:3|0,2,3",
    "undefined-index:3|9,2,3",
    "missing-value:3|1,0,3",
    "infinity:RangeError|index should be integer",
    "below:RangeError|index is out of range",
    "above:RangeError|index is out of range",
    "order:1,9,3|i,v",
    "index-throw:RangeError|idx|i",
    "value-throw:RangeError|val|i,v",
    "value-before-range:RangeError|index is out of range|i,v",
    "neg-zero-order:9,2,3|i,v",
    "shrink-index:RangeError|index is out of range",
    "shrink-index-error:RangeError|index is out of range",
    "shrink-value:5|9,2,0,0,0",
    "shrink-value-order:9,2,0,0,0|i,v",
    "grow:2|1,2",
    "grow-len:2,5",
    "grow-index-old:2|1,9",
    "shrink-zero:RangeError|index is out of range",
    "shrink-zero-error:RangeError|index is out of range",
    "shrink-float:2|9,NaN|true",
    "shrink-float-bits:0,f87f",
    "shrink-bigint:TypeError|Cannot convert undefined to BigInt",
    "shrink-bigint-order:TypeError|Cannot convert undefined to BigInt|i,v",
    "detach-index:RangeError|index is out of range",
    "detach-value:RangeError|index is out of range",
    "detach-before:TypeError|Underlying ArrayBuffer has been detached from the view or out-of-bounds",
    "bigint:3|1,2,9",
    "bigint-number-value:TypeError|Invalid argument type in ToBigInt operation",
    "number-bigint-value:TypeError|Conversion from 'BigInt' to 'number' is not allowed.",
    "value-string:2|7,2",
    "value-symbol:TypeError|Cannot convert a symbol to a number",
    "value-nan-float:true,2",
    "value-negzero-float:true,2",
    "alias:1,8,3|1,9,3",
    "independent:1,7,3|1,9,8",
    "call:3|1,9,3",
    "apply:3|1,9,3",
    "bound:3|1,9,3",
    "reflect:3|1,9,3",
    "primitive:3|1,9,3",
    "primitive-negzero:3|9,2,3",
    "frac:1,2,9",
    "frac2:1,9,3",
    "clamped:1,255,3",
    "bigint-u:1,18446744073709551615",
    "f32bits:2|NaN|c07f|false|8",
    "f16bits:4|2.5|false|41|7e|7e",
    "result-resizable:false,false,4",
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
        .expect("run typed with shell")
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
fn typed_with_converts_index_and_value_observably() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn typed_with_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("native", &expected);
    assert_success("rust", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

/// The pinned change-by-copy stress test also exercises `toReversed` and
/// `toSorted`. Inline it and supply the shell `transferArrayBuffer` builtin
/// when the engine does not define it.
#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_change_by_copy_matches_native() {
    let root = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    )
    .join("JSTests/stress");
    let path = root.join("typed-array-change-by-copy.js");
    let source = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read pinned {}: {error}", path.display()));
    let shim = "if (typeof transferArrayBuffer === \"undefined\") { \
                function transferArrayBuffer(buffer) { buffer.transfer(); } }\n";
    let source = format!("{shim}{source}");
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), &source);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &source);
    assert_success("native", &expected);
    assert_success("rust", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
