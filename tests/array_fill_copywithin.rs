// SPDX-License-Identifier: BSD-3-Clause
//! Array.prototype.fill and copyWithin regressions.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "20s";

const SCRIPT: &str = r#"
function state(array) {
    let result = 'len=' + array.length + '[';
    for (let index = 0; index < array.length; index++) {
        result += (index in array) ? array[index] : 'H';
        result += ',';
    }
    return result + ']';
}
var a=[1,2,3,4,5]; a.fill(9); print('fill-all:'+state(a));
a=[1,2,3,4,5]; a.fill(9,1,3); print('fill-range:'+state(a));
a=[1,2,3,4,5]; a.fill(9,-2); print('fill-neg:'+state(a));
a=[1,2,3,4,5]; a.fill(9,4,1); print('fill-noop:'+state(a));
a=[1,2,3,4,5]; a.fill(9,NaN,NaN); print('fill-nan:'+state(a));
a=[1,2,3,4,5]; a.fill(9,-Infinity,Infinity); print('fill-inf:'+state(a));
a=new Array(5); a.fill(7,1,3); print('fill-holes:'+state(a));
a=[]; a.length=10; a.fill(undefined,2,4); print('fill-undefined:'+state(a));
a=[1,2,3,4,5]; a.copyWithin(1,0,3); print('cw-fwd:'+state(a));
a=[1,2,3,4,5]; a.copyWithin(0,1,4); print('cw-back:'+state(a));
a=[1,2,3,4,5]; a.copyWithin(-2,-4,-1); print('cw-neg:'+state(a));
a=[1,2,3,4,5]; a.copyWithin(NaN,NaN,NaN); print('cw-nan:'+state(a));
a=[1,2,3,4,5]; a.copyWithin(Infinity,-Infinity,Infinity); print('cw-inf:'+state(a));
a=[0,,2,,4]; a.copyWithin(1,3); print('cw-holes:'+state(a));
a=[0,,2,3]; a.copyWithin(0,1,2); print('cw-hole-src:'+state(a));
a=[0,1,2]; delete a[1]; a.copyWithin(1,1); print('cw-self-hole:'+state(a));
a=[1,2,3]; print('cw-ret:'+(a.copyWithin(1,0)===a));
a=[1,2,3]; print('fill-ret:'+(a.fill(0)===a));
a=[1,,3]; a.fill(2,1,2); print('fill-then-join:'+a.join('-'));
try { let f=[1,2]; Object.freeze(f); f.fill(0); } catch(e) { print('fill-frozen:'+e.name+'|'+e.message); }
try { let f=[1,2]; Object.freeze(f); f.copyWithin(0,1); } catch(e) { print('cw-frozen:'+e.name+'|'+e.message); }
try { let f=[1,2]; Object.seal(f); f.copyWithin(0,1); print('cw-sealed:'+state(f)); } catch(e) { print('cw-sealed:'+e.name+'|'+e.message); }
"#;

const EXPECTED: &[&str] = &[
    "fill-all:len=5[9,9,9,9,9,]",
    "fill-range:len=5[1,9,9,4,5,]",
    "fill-neg:len=5[1,2,3,9,9,]",
    "fill-noop:len=5[1,2,3,4,5,]",
    "fill-nan:len=5[1,2,3,4,5,]",
    "fill-inf:len=5[9,9,9,9,9,]",
    "fill-holes:len=5[H,7,7,H,H,]",
    "fill-undefined:len=10[H,H,undefined,undefined,H,H,H,H,H,H,]",
    "cw-fwd:len=5[1,1,2,3,5,]",
    "cw-back:len=5[2,3,4,4,5,]",
    "cw-neg:len=5[1,2,3,2,3,]",
    "cw-nan:len=5[1,2,3,4,5,]",
    "cw-inf:len=5[1,2,3,4,5,]",
    "cw-holes:len=5[0,H,4,H,4,]",
    "cw-hole-src:len=4[H,H,2,3,]",
    "cw-self-hole:len=3[0,H,2,]",
    "cw-ret:true",
    "fill-ret:true",
    "fill-then-join:1-2-3",
    "fill-frozen:TypeError|Attempted to assign to readonly property.",
    "cw-frozen:TypeError|Attempted to assign to readonly property.",
    "cw-sealed:len=2[2,2,]",
];

const CALL_SCRIPT: &str = r#"
function show(name, f) { try { print(name + ':' + f()); } catch (e) { print(name + ':' + e.name + '|' + e.message); } }
show('array', function () { var a = [1,2,3,4]; var r = Array.prototype.copyWithin.call(a, 0, 2); return [r === a, a.join(',')].join('|'); });
show('overlap', function () { var a = [1,2,3,4,5]; Array.prototype.copyWithin.call(a, 1, 0, 4); return a.join(','); });
show('object', function () { var o = {0:'a',1:'b',2:'c',length:3}; var r = Array.prototype.copyWithin.call(o, 0, 1); return [r === o, o[0],o[1],o[2]].join('|'); });
show('hole', function () { var a = [1,,3,4]; Array.prototype.copyWithin.call(a, 0, 1, 3); return [0 in a, 1 in a, 2 in a, 3 in a, a.length].join('|'); });
show('bigint', function () { var a = new BigInt64Array([1n,2n,3n,4n]); var r = Array.prototype.copyWithin.call(a, 0, 2); return [r === a, a[0],a[1],a[2],a[3]].join('|'); });
show('rab-bigint', function () { var rab = new ArrayBuffer(4*BigInt64Array.BYTES_PER_ELEMENT,{maxByteLength:8*BigInt64Array.BYTES_PER_ELEMENT}); var a = new BigInt64Array(rab,0,4); a[0]=1n;a[1]=2n;a[2]=3n;a[3]=4n; Array.prototype.copyWithin.call(a,0,2); return [a[0],a[1],a[2],a[3]].join('|'); });
show('typed-number', function () { var a = new Uint8Array([1,2,3,4]); Array.prototype.copyWithin.call(a,0,2); return a.join(','); });
show('effect-offset', function () { var log = [], a = [1,2,3,4]; var t = {valueOf: function(){log.push('t'); return 0;}}; var s = {valueOf: function(){log.push('s'); return 2;}}; var e = {valueOf: function(){log.push('e'); return 4;}}; Array.prototype.copyWithin.call(a,t,s,e); return [a.join(','),log.join(',')].join('|'); });
show('shrink', function () { var b = new ArrayBuffer(16,{maxByteLength:32}); var a = new BigInt64Array(b); a[0]=1n;a[1]=2n;a[2]=3n;a[3]=4n; var s={valueOf:function(){b.resize(16);return 2;}}; Array.prototype.copyWithin.call(a,0,s); return [a.length,a[0],a[1],a[2],a[3]].join('|'); });
show('null-this', function () { try { Array.prototype.copyWithin.call(null,0,1); return 'no'; } catch(e){ return [e.name,e.message].join('|'); } });
show('readonly', function () { var o={length:2}; Object.defineProperty(o,'0',{value:1,writable:false,configurable:true}); o[1]=2; Array.prototype.copyWithin.call(o,0,1); return 'no'; });
show('delete-fail', function () { var o = {}; Object.defineProperty(o,'0',{value:1,configurable:false}); o.length=2; try { Array.prototype.copyWithin.call(o,0,1); return 'no'; } catch(e){ return [e.name,e.message].join('|'); } });
"#;

const CALL_EXPECTED: &[&str] = &[
    "array:true|3,4,3,4",
    "overlap:1,1,2,3,4",
    "object:true|b|c|c",
    "hole:false|true|true|true|4",
    "bigint:true|3|4|3|4",
    "rab-bigint:3|4|3|4",
    "typed-number:3,4,3,4",
    "effect-offset:3,4,3,4|t,s,e",
    "shrink:2|1|2||",
    "null-this:TypeError|Array.prototype.copyWithin requires that |this| not be null or undefined",
    "readonly:TypeError|Attempted to assign to readonly property.",
    "delete-fail:TypeError|Unable to delete property.",
];

const FILL_CALL_SCRIPT: &str = r#"
function show(name, f) { try { print(name + ':' + f()); } catch (e) { print(name + ':' + e.name + '|' + e.message); } }
show('array', function () { var a = [1,2,3,4]; var r = Array.prototype.fill.call(a, 9, 1, 3); return [r === a, a.join(',')].join('|'); });
show('object', function () { var o = {0:'a',1:'b',2:'c',length:3}; var r = Array.prototype.fill.call(o, 'z', 1); return [r === o, o[0],o[1],o[2],o.length].join('|'); });
show('hole', function () { var a = [1,,3,4]; Array.prototype.fill.call(a, 9, 0, 2); return [0 in a, 1 in a, 2 in a, 3 in a, a.length, a.join(',')].join('|'); });
show('negative', function () { var a = [1,2,3,4,5]; Array.prototype.fill.call(a, 9, -2); return a.join(','); });
show('infinity', function () { var a = [1,2,3,4,5]; Array.prototype.fill.call(a, 9, -Infinity, Infinity); return a.join(','); });
show('nan', function () { var a = [1,2,3,4,5]; Array.prototype.fill.call(a, 9, NaN, NaN); return a.join(','); });
show('noop', function () { var a = [1,2,3,4,5]; Array.prototype.fill.call(a, 9, 4, 1); return a.join(','); });
show('bigint', function () { var a = new BigInt64Array([1n,2n,3n,4n]); var r = Array.prototype.fill.call(a, 7n, 1, 3); return [r === a, a[0],a[1],a[2],a[3]].join(','); });
show('bigint-number', function () { var a = new BigInt64Array([1n,2n]); Array.prototype.fill.call(a, 7, 0, 1); return a.join(','); });
show('rab-bigint', function () { var rab = new ArrayBuffer(4*BigInt64Array.BYTES_PER_ELEMENT,{maxByteLength:8*BigInt64Array.BYTES_PER_ELEMENT}); var a = new BigInt64Array(rab,0,4); Array.prototype.fill.call(a, 5n, 0, 2); return [a[0],a[1],a[2],a[3]].join(','); });
show('typed-number', function () { var a = new Uint8Array([1,2,3,4]); Array.prototype.fill.call(a, 9, 1, 3); return a.join(','); });
show('typed-truncate', function () { var a = new Uint8Array([1,2,3]); Array.prototype.fill.call(a, 300, 0, 2); return a.join(','); });
show('effect-offset', function () { var log = [], a = [1,2,3,4]; var s = {valueOf: function(){log.push('s'); return 1;}}; var e = {valueOf: function(){log.push('e'); return 3;}}; var v = {valueOf: function(){log.push('v'); return 9;}}; Array.prototype.fill.call(a,v,s,e); return [a.join(','),log.join(',')].join('|'); });
show('effect-skip', function () { var log = [], a = [1,2,3]; var s = {valueOf: function(){log.push('s'); return 2;}}; var e = {valueOf: function(){log.push('e'); return 1;}}; var v = {valueOf: function(){log.push('v'); return 9;}}; Array.prototype.fill.call(a,v,s,e); return [a.join(','),log.join(',')].join('|'); });
show('shrink-end', function () { var b = new ArrayBuffer(16,{maxByteLength:32}); var a = new BigInt64Array(b); a[0]=1n;a[1]=2n;a[2]=3n;a[3]=4n; var e = {valueOf:function(){b.resize(8);return 4;}}; Array.prototype.fill.call(a,9n,0,e); return [a.length,a[0],a[1],a[2],a[3]].join(','); });
show('detach-end', function () { var b = new ArrayBuffer(16); var a = new BigInt64Array(b); a[0]=1n;a[1]=2n; var e = {valueOf:function(){b.transfer();return 2;}}; Array.prototype.fill.call(a,9n,0,e); return [a.length,a[0],a[1]].join(','); });
show('grow-end', function () { var b = new ArrayBuffer(8,{maxByteLength:32}); var a = new BigInt64Array(b); a[0]=1n; var e = {valueOf:function(){b.resize(24);return 3;}}; Array.prototype.fill.call(a,9n,0,e); return [a.length,a[0],a[1],a[2]].join(','); });
show('typed-number-end', function () { var b = new ArrayBuffer(2,{maxByteLength:8}); var a = new Uint8Array(b); a[0]=1; var e = {valueOf:function(){b.resize(4);return 4;}}; Array.prototype.fill.call(a,9,0,e); return [a.length,a[0],a[1],a[2],a[3]].join(','); });
show('length-order', function () { var log = []; var o = {get length(){log.push('l'); return 3;}}; Object.defineProperty(o,'0',{set:function(v){log.push('0:'+v);},configurable:true}); Object.defineProperty(o,'1',{set:function(v){log.push('1:'+v);},configurable:true}); Object.defineProperty(o,'2',{set:function(v){log.push('2:'+v);},configurable:true}); var s={valueOf:function(){log.push('s');return 0;}}; var e={valueOf:function(){log.push('e');return 3;}}; Array.prototype.fill.call(o,7,s,e); return log.join(','); });
show('null-this', function () { try { Array.prototype.fill.call(null,0); return 'no'; } catch(e){ return [e.name,e.message].join('|'); } });
show('readonly', function () { var o={length:2}; Object.defineProperty(o,'0',{value:1,writable:false,configurable:true}); o[1]=2; Array.prototype.fill.call(o,9,0,2); return 'no'; });
show('frozen', function () { var f=[1,2]; Object.freeze(f); Array.prototype.fill.call(f,0); return 'no'; });
show('string', function () { try { Array.prototype.fill.call('abc', 'x', 0, 1); return 'no'; } catch(e){ return [e.name,e.message].join('|'); } });
show('setter', function () { var a=[1,2,3,4,5,6]; var count=0; Object.defineProperty(a,2,{set:function(v){count++;}}); Array.prototype.fill.call(a,12,1,4); return [count,a[0],a[1],a[2],a[3],a[4],a[5]].join('|'); });
show('undefined-args', function () { var a=[1,2,3]; Array.prototype.fill.call(a,9,undefined,undefined); return a.join(','); });
show('zero-length', function () { var o={}; Object.defineProperty(o,'length',{get:function(){return 0;}}); return Array.prototype.fill.call(o,9) === o; });
"#;

const FILL_CALL_EXPECTED: &[&str] = &[
    "array:true|1,9,9,4",
    "object:true|a|z|z|3",
    "hole:true|true|true|true|4|9,9,3,4",
    "negative:1,2,3,9,9",
    "infinity:9,9,9,9,9",
    "nan:1,2,3,4,5",
    "noop:1,2,3,4,5",
    "bigint:true,1,7,7,4",
    "bigint-number:TypeError|Invalid argument type in ToBigInt operation",
    "rab-bigint:5,5,0,0",
    "typed-number:1,9,9,4",
    "typed-truncate:44,44,3",
    "effect-offset:1,[object Object],[object Object],4|s,e",
    "effect-skip:1,2,3|s,e",
    "shrink-end:1,9,,,",
    "detach-end:0,,",
    "grow-end:3,9,0,0",
    "typed-number-end:4,9,9,0,0",
    "length-order:l,s,e,0:7,1:7,2:7",
    "null-this:TypeError|Array.prototype.fill requires that |this| not be null or undefined",
    "readonly:TypeError|Attempted to assign to readonly property.",
    "frozen:TypeError|Attempted to assign to readonly property.",
    "string:TypeError|Attempted to assign to readonly property.",
    "setter:1|1|12||12|5|6",
    "undefined-args:9,9,9",
    "zero-length:true",
];

fn run_script(shell: &OsStr, native_lib: Option<&Path>, source: &str) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command
        .args(["-e", source])
        .output()
        .expect("run array mutator shell")
}

fn run_file(shell: &OsStr, native_lib: Option<&Path>, path: &Path) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command.arg(path).output().expect("run array mutator file")
}

fn native_shell() -> (std::ffi::OsString, PathBuf) {
    let native = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the pinned jsc shell");
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");
    (native, lib)
}

fn assert_success(label: &str, output: &Output) {
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{label}: {:?}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn fill_and_copy_within_preserve_holes_bounds_overlap_and_errors() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
fn borrowed_copy_within_covers_array_likes_and_bigint_views() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, CALL_SCRIPT);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), CALL_EXPECTED);
}

#[test]
fn borrowed_fill_covers_array_likes_and_typed_views() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, FILL_CALL_SCRIPT);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), FILL_CALL_EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn borrowed_fill_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), FILL_CALL_SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, FILL_CALL_SCRIPT);
    assert_success("native", &expected);
    assert_success("rust", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn borrowed_copy_within_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), CALL_SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, CALL_SCRIPT);
    assert_success("native", &expected);
    assert_success("rust", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
fn huge_slices_are_rejected_before_mutation_but_small_slices_work() {
    for source in [
        "var a=[];a.length=2000000;a.fill(0);",
        "var a=[];a.length=2000000;a.copyWithin(0,0,2000000);",
    ] {
        let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, source);
        assert!(!output.status.success(), "{source}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("StringLimit"),
            "{source}: {:?}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    let output = run_script(
        env!("CARGO_BIN_EXE_jsc").as_ref(),
        None,
        r#"
        var a=[];a.length=2000000;a.fill(7,1000,1010);
        print(a.length,a[1000],a[1009],a[1010]);
        var b=[];b.length=2000000;b[1999999]=1;b.copyWithin(0,1999990,2000000);
        print(b.length,b[9],b[10]);
        "#,
    );
    assert_success("sparse slices", &output);
    assert_eq!(
        output.stdout,
        b"2000000 7 7 undefined\n2000000 1 undefined\n"
    );
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn fill_and_copy_within_match_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("native", &expected);
    assert_success("rust", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_fill_and_copy_within_stress_files() {
    let source_root = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    );
    let (native, lib) = native_shell();
    for name in [
        "array-prototype-fill-fast.js",
        "array-prototype-fill-side-effects.js",
        "array-prototype-copyWithin-contiguous.js",
        "array-prototype-copyWithin-int32.js",
    ] {
        let path = source_root.join("JSTests/stress").join(name);
        let expected = run_file(&native, Some(&lib), &path);
        let actual = run_file(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &path);
        assert_success(&format!("native {name}"), &expected);
        assert_success(&format!("rust {name}"), &actual);
        assert_eq!(actual.stdout, expected.stdout, "{name}");
    }
}
