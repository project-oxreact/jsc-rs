// SPDX-License-Identifier: BSD-3-Clause

//! Bounded Array.prototype.sort and toSorted edge cases: holes versus
//! undefined, inherited numeric properties, getters and non-writable
//! destinations, with custom comparators preserved.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

const SCRIPT: &str = r#"function show(n,f){try{print(n+':'+f())}catch(e){print(n+':'+e.name+'|'+e.message)}}
function st(a){let s='len='+a.length+'[';for(let i=0;i<a.length;i++){s+=(i in a)?String(a[i]):'H';s+=','}return s+']'}
function prop(a,i,get,set){Object.defineProperty(a,String(i),{get,set,configurable:true})}
show('sort-holes',function(){var log=[];var a=[3,,1,undefined,2];var r=a.sort((x,y)=>{log.push(x+'>'+y);return x-y});return [log.join(','),st(a),r===a].join('|')});
show('sort-inherited',function(){var log=[];var proto=Object.create(Array.prototype);prop(proto,0,()=>{log.push('g0');return 'b'},v=>log.push('w0'));prop(proto,1,()=>{log.push('g1');return 'a'},v=>log.push('w1'));var a=[];a.length=2;Object.setPrototypeOf(a,proto);a.sort();return [log.join(','),st(a),Object.hasOwn(a,'0')].join('|')});
show('sort-nonwritable',function(){var a=[3,1,2];Object.defineProperty(a,'0',{writable:false,configurable:true});try{a.sort()}catch(e){return [e.name,e.message,st(a)].join('|')}return st(a)});
show('sort-proto-setter',function(){var log=[];var proto=Object.create(Array.prototype);prop(proto,0,()=>{log.push('g0');return 'g'},v=>log.push('s0:'+v));var a=[];a.length=2;Object.setPrototypeOf(a,proto);a[1]='a';a.sort();return [log.join(','),st(a),Object.hasOwn(a,'0')].join('|')});
show('sort-proto-nonwritable',function(){var proto=Object.create(Array.prototype);Object.defineProperty(proto,'0',{value:'g',writable:false,configurable:true});var a=[];a.length=2;Object.setPrototypeOf(a,proto);a[1]='a';try{a.sort()}catch(e){return [e.name,e.message,st(a)].join('|')}return st(a)});
show('toSorted-holes',function(){var a=[];a.length=4;a[0]='c';a[2]='a';a[3]=undefined;var r=a.toSorted();return [st(a),st(r)].join('|')});
show('toSorted-holes-cmp',function(){var log=[];var a=[];a.length=4;a[0]=3;a[2]=1;a[3]=undefined;var r=a.toSorted((x,y)=>{log.push(x+'>'+y);return x-y});return [log.join(','),st(a),st(r)].join('|')});
show('toSorted-inherited',function(){var log=[];var proto=[];prop(proto,0,()=>{log.push('g0');return 'b'},v=>log.push('w0'));prop(proto,1,()=>{log.push('g1');return 'a'},v=>log.push('w1'));var a=[];a.length=2;Object.setPrototypeOf(a,proto);var r=a.toSorted();return [log.join(','),st(a),st(r)].join('|')});
show('toSorted-getters',function(){var log=[];var a=[];a.length=2;prop(a,0,()=>{log.push('g0');return 'b'},v=>log.push('w0'));prop(a,1,()=>{log.push('g1');return 'a'},v=>log.push('w1'));var r=a.toSorted();return [log.join(','),st(a),st(r)].join('|')});
show('toSorted-getter-throw',function(){var log=[];var a=[];a.length=2;prop(a,0,()=>{log.push('g0');throw new RangeError('g0')});prop(a,1,()=>{log.push('g1');return 'a'},v=>log.push('w1'));try{a.toSorted()}catch(e){return [e.name,e.message,log.join(',')].join('|')}return 'no'});
show('toSorted-nonwritable',function(){var a=[3,1,2];Object.defineProperty(a,'0',{writable:false,configurable:true});var r=a.toSorted();return [st(a),st(r)].join('|')});
show('toSorted-generic',function(){var o={length:3,0:'c',1:'a',2:'b'};var r=Array.prototype.toSorted.call(o);return [st(o),st(r)].join('|')});
show('toSorted-custom',function(){var a=[3,1,2];var f=function(x,y){return y-x}.bind(null);var r=a.toSorted(f);return [st(a),st(r)].join('|')});
show('toSorted-length',function(){var log=[];var o={};Object.defineProperty(o,'length',{get(){log.push('len');return 3}});prop(o,0,()=>{log.push('g0');return 'b'},v=>log.push('w0'));prop(o,1,()=>{log.push('g1');return 'a'},v=>log.push('w1'));prop(o,2,()=>{log.push('g2');return 'c'},v=>log.push('w2'));var r=Array.prototype.toSorted.call(o);return [log.join(','),st(r)].join('|')});"#;

const EXPECTED: &[&str] = &[
    "sort-holes:1>3,2>3,2>1|len=5[1,2,3,undefined,H,]|true",
    "sort-inherited:g0,g1,w0,w1|len=2[b,a,]|false",
    "sort-nonwritable:TypeError|Attempted to assign to readonly property.|len=3[3,1,2,]",
    "sort-proto-setter:g0,s0:a|len=2[g,g,]|false",
    "sort-proto-nonwritable:TypeError|Attempted to assign to readonly property.|len=2[g,a,]",
    "toSorted-holes:len=4[c,H,a,undefined,]|len=4[a,c,undefined,undefined,]",
    "toSorted-holes-cmp:1>3|len=4[3,H,1,undefined,]|len=4[1,3,undefined,undefined,]",
    "toSorted-inherited:g0,g1|len=2[b,a,]|len=2[a,b,]",
    "toSorted-getters:g0,g1|len=2[b,a,]|len=2[a,b,]",
    "toSorted-getter-throw:RangeError|g0|g0",
    "toSorted-nonwritable:len=3[3,1,2,]|len=3[1,2,3,]",
    "toSorted-generic:len=3[c,a,b,]|len=3[a,b,c,]",
    "toSorted-custom:len=3[3,1,2,]|len=3[3,2,1,]",
    "toSorted-length:len,g0,g1,g2|len=3[a,b,c,]",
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
        .expect("run Array.prototype.sort edge shell")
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
fn sort_and_to_sorted_cover_holes_and_destinations() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn sort_and_to_sorted_edges_match_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("native", &expected);
    assert_success("rust", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
