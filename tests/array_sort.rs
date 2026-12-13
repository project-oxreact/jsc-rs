// SPDX-License-Identifier: BSD-3-Clause
//! Bounded Array.prototype.sort regressions.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "20s";

const SCRIPT: &str = r#"
function state(array) {
    let result = 'len=' + array.length + '[';
    for (let index = 0; index < array.length; index++) {
        result += (index in array) ? String(array[index]) : 'H';
        result += ',';
    }
    return result + ']';
}
function show(name, array) {
    print(name + ':' + state(array));
}
var a = [10, 2, 1];
var returned = a.sort();
show('numbers', a);
print('identity:' + (returned === a) + ' length:' + a.length);
a = ['b', 'a', 'c', 'aa', 'A', ''];
a.sort();
show('strings', a);
a = [true, false, null, 1, '1', 'true', [1, 2], 'a', 0, '0', ''];
a.sort();
show('mixed', a);
a = ['\uFFFF', '\uFFFE', '\uE000', 'a', '\uD800', '\uDFFF'];
a.sort();
var units = '';
for (var unitIndex = 0; unitIndex < a.length; unitIndex++) {
    if (unitIndex) units += ':';
    units += a[unitIndex].charCodeAt(0);
}
print('codeunits:' + units);
a = [3, undefined, 1, , 2];
a.sort();
show('holes-undef', a);
a = [undefined, undefined, undefined];
a.sort();
show('all-undef', a);
a = new Array(5);
a.sort();
show('all-holes', a);
a = [];
a.sort();
show('empty', a);
a = [42];
a.sort();
show('single', a);
a = [2, 1];
returned = a.sort(undefined);
print('explicit-undef:' + state(returned));
var objects = [{id:0}, {id:1}, {id:2}, {id:3}, {id:4}];
objects.sort();
var ids = '';
for (var index = 0; index < objects.length; index++)
    ids += objects[index].id;
print('stable-objects:' + ids);
a = [[2], [1], [10], [1, 2], []];
a.sort();
show('arrays', a);
a = [];
a.length = 2000000;
a[1999999] = 'a';
a[500000] = 'b';
a.sort();
print('sparse:' + a.length + ':' + a[0] + ':' + a[1] + ':' + (2 in a) + ':' + (500000 in a) + ':' + (1999999 in a));
var proto = [];
proto[0] = 'z';
proto[1] = 'y';
var inherited = [, 'x'];
Object.setPrototypeOf(inherited, proto);
inherited.sort();
print('inherited:' + state(inherited));
var beyond = [];
beyond[5] = 'z';
var short = [];
short.length = 3;
Object.setPrototypeOf(short, beyond);
short.sort();
print('inherited-beyond:' + state(short) + ':5in=' + (5 in short));
var frozen = [2, 1];
Object.freeze(frozen);
try { frozen.sort(); } catch (e) { print('frozen:' + e.name + '|' + e.message); }
print('frozen-state:' + state(frozen));
var sealed = [2, 1];
Object.seal(sealed);
sealed.sort();
print('sealed-sort:' + state(sealed));
var sealedHole = [, 1];
Object.seal(sealedHole);
try { sealedHole.sort(); } catch (e) { print('sealed-hole:' + e.name + '|' + e.message); }
print('sealed-hole-state:' + state(sealedHole));
"#;

const EXPECTED: &[&str] = &[
    "numbers:len=3[1,10,2,]",
    "identity:true length:3",
    "strings:len=6[,A,a,aa,b,c,]",
    "mixed:len=11[,0,0,1,1,1,2,a,false,null,true,true,]",
    "codeunits:97:55296:57343:57344:65534:65535",
    "holes-undef:len=5[1,2,3,undefined,H,]",
    "all-undef:len=3[undefined,undefined,undefined,]",
    "all-holes:len=5[H,H,H,H,H,]",
    "empty:len=0[]",
    "single:len=1[42,]",
    "explicit-undef:len=2[1,2,]",
    "stable-objects:01234",
    "arrays:len=5[,1,1,2,10,2,]",
    "sparse:2000000:a:b:false:false:false",
    "inherited:len=2[x,z,]",
    "inherited-beyond:len=3[H,H,H,]:5in=true",
    "frozen:TypeError|Attempted to assign to readonly property.",
    "frozen-state:len=2[2,1,]",
    "sealed-sort:len=2[1,2,]",
    "sealed-hole:TypeError|Attempted to assign to readonly property.",
    "sealed-hole-state:len=2[H,1,]",
];

const OBSERVABLE: &str = r#"function show(n,f){try{print(n+':'+f())}catch(e){print(n+':'+e.name+'|'+e.message)}}
function st(a){let s='[';for(let i=0;i<a.length;i++){s+=(i in a)?String(a[i]):'H';s+=','}return s+']'}
function prop(a,i,get,set){Object.defineProperty(a,String(i),{get,set,configurable:true})}
show('cmp-order',function(){var log=[];var a=[2,1];a.sort(()=>{log.push('c');return {valueOf(){log.push('v');return -1},toString(){log.push('s');return '1'}}});return [log.join(','),st(a)].join('|')});
show('cmp-throw',function(){var log=[];var a=[2,1];try{a.sort(()=>{log.push('c');return {valueOf(){log.push('v');throw new RangeError('v')}}})}catch(e){return [e.name,e.message,log.join(','),st(a)].join('|')}return 'no'});
show('cmp-types',function(){var out=[];for(let v of [true,false,new Boolean(false),new Boolean(true),' -1 ','1',NaN,Infinity,null,undefined]){var a=[2,1];a.sort(()=>v);out.push(st(a))}return out.join('|')});
show('cmp-bigint',function(){var a=[2,1];try{a.sort(()=>-1n)}catch(e){return e.name+'|'+e.message}return 'no'});
show('cmp-symbol',function(){var a=[2,1];try{a.sort(()=>Symbol('s'))}catch(e){return e.name+'|'+e.message}return 'no'});
show('cmp-reenter',function(){var log=[];var a=[3,1,2];var once=false;a.sort((x,y)=>{log.push('c'+x+'>'+y);if(!once){once=true;a.sort((p,q)=>q-p)}if(log.length===2)a[0]=9;return x-y});return [log.join(','),st(a)].join('|')});
show('cmp-holes',function(){var log=[];var a=[3,,1,undefined,2];delete a[2];prop(a,4,()=>{log.push('g4');return 2},v=>log.push('w4'));a.sort((x,y)=>{log.push('c');return x-y});return [log.join(','),st(a)].join('|')});
show('def-order',function(){var log=[];var a=[];a.length=3;prop(a,0,()=>({toString(){log.push('s0');return 'b'}}),v=>log.push('w0'));prop(a,1,()=>({toString(){log.push('s1');return 'a'}}),v=>log.push('w1'));prop(a,2,()=>({toString(){log.push('s2');return 'c'}}),v=>log.push('w2'));a.sort();return log.join(',')});
show('def-getter-order',function(){var log=[];var a=[];a.length=2;prop(a,0,()=>{log.push('g0');return {toString(){log.push('s0');return 'b'}}},v=>log.push('w0'));prop(a,1,()=>{log.push('g1');return {toString(){log.push('s1');return 'a'}}},v=>log.push('w1'));a.sort();return log.join(',')});
show('def-holes',function(){var log=[];var a=[];a.length=4;a[0]={toString(){log.push('s0');return 'b'}};a[1]=undefined;delete a[2];a[3]={toString(){log.push('s3');return 'a'}};a.sort();return [log.join(','),st(a)].join('|')});
show('def-symbol',function(){var a=[Symbol('s'),1];try{a.sort()}catch(e){return e.name+'|'+e.message}return 'no'});
show('def-getter-throw',function(){var log=[];var a=[];a.length=2;prop(a,0,()=>{log.push('g0');return {toString(){log.push('s0');return 'b'}}},v=>log.push('w0'));prop(a,1,()=>{log.push('g1');throw new RangeError('g1')});try{a.sort()}catch(e){return [e.name,e.message,log.join(',')].join('|')}return 'no'});
show('def-reenter',function(){var log=[];var a=[];a.length=2;var once=false;prop(a,0,()=>({toString(){log.push('s0');if(!once){once=true;a.sort()}return 'b'}}),v=>log.push('w0'));prop(a,1,()=>({toString(){log.push('s1');return 'a'}}),v=>log.push('w1'));a.sort();return [log.join(','),st(a)].join('|')});
show('def-mutate',function(){var log=[];var a=[];a.length=2;a[0]={toString(){log.push('s0');a[0]=5;return 'b'}};a[1]={toString(){log.push('s1');return 'a'}};a.sort();return [log.join(','),st(a)].join('|')});"#;

const OBSERVABLE_OUT: &[&str] = &[
    "cmp-order:c,v|[1,2,]",
    "cmp-throw:RangeError|v|c,v|[2,1,]",
    "cmp-types:[2,1,]|[1,2,]|[2,1,]|[2,1,]|[1,2,]|[2,1,]|[2,1,]|[2,1,]|[2,1,]|[2,1,]",
    "cmp-bigint:TypeError|Conversion from 'BigInt' to 'number' is not allowed.",
    "cmp-symbol:TypeError|Cannot convert a symbol to a number",
    "cmp-reenter:c1>3,c2>3,c2>1|[1,2,3,]",
    "cmp-holes:g4,c|[2,3,undefined,H,H,]",
    "def-order:s0,s1,s2,w0,w1,w2",
    "def-getter-order:g0,g1,s0,s1,w0,w1",
    "def-holes:s0,s3|[a,b,undefined,H,]",
    "def-symbol:TypeError|Cannot convert a symbol to a string",
    "def-getter-throw:RangeError|g1|g0,g1",
    "def-reenter:s0,s0,s1,w0,w1,s1,w0,w1|[b,a,]",
    "def-mutate:s0,s1|[a,b,]",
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
        .expect("run Array.prototype.sort shell")
}

fn run_file(shell: &OsStr, native_lib: Option<&Path>, path: &Path) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command
        .arg(path)
        .output()
        .expect("run Array.prototype.sort file")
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
fn sort_orders_strings_undefined_holes_and_inherited_indexes() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
fn sort_rejects_unsupported_inputs_and_bounds_cached_keys() {
    // A comparator that is neither a function nor undefined is the TypeError it is natively.
    for comparator in ["null", "0", "'f'", "{}"] {
        let source = format!(
            "try {{ [3,1,2].sort({comparator}); }} catch (e) {{ print(e.name + '|' + e.message); }}"
        );
        let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &source);
        assert_success("rust", &output);
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "TypeError|Array.prototype.sort requires the comparator argument to be a function or undefined\n",
            "{comparator}"
        );
    }

    let output = run_script(
        env!("CARGO_BIN_EXE_jsc").as_ref(),
        None,
        "var a=[new Date(2000),new Date(1000)];a.sort();print(a[0].getTime(), a[1].getTime())",
    );
    if cfg!(feature = "system-icu") {
        assert_success("rust", &output);
        assert_eq!(output.stdout, b"1000 2000\n");
    } else {
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("Unsupported"));
    }

    let output = run_script(
        env!("CARGO_BIN_EXE_jsc").as_ref(),
        None,
        "var a=[];var s='x'.repeat(1048576);for(var i=0;i<17;i++)a.push(s);a.sort();",
    );
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("StringLimit"),
        "{:?}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn sort_converts_comparator_results_and_default_keys_observably() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, OBSERVABLE);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), OBSERVABLE_OUT);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn sort_observable_conversions_match_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), OBSERVABLE);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, OBSERVABLE);
    assert_success("native", &expected);
    assert_success("rust", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn sort_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("native", &expected);
    assert_success("rust", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_array_sort_stress_files() {
    let source_root = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    );
    let (native, lib) = native_shell();
    let name = "ftl-osr-entry-should-not-exit-to-bc-zero.js";
    let path = source_root.join("JSTests/stress").join(name);
    let expected = run_file(&native, Some(&lib), &path);
    let actual = run_file(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &path);
    assert_success(&format!("native {name}"), &expected);
    assert_success(&format!("rust {name}"), &actual);
    assert_eq!(actual.stdout, expected.stdout, "{name}");
}
