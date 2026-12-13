// SPDX-License-Identifier: BSD-3-Clause

//! The shell `$.detachArrayBuffer` method: the same detaching hook as the
//! global `transferArrayBuffer`, exposed as a first-class method on `$` with
//! pinned arity, receiver independence, realm and GC behaviour.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "40s";

const SCRIPT: &str = r#"function show(n,f){try{print(n+':'+f())}catch(e){print(n+':'+e.name+'|'+e.message)}}
show('typeof',function(){return [typeof $.detachArrayBuffer,$.detachArrayBuffer.length,$.detachArrayBuffer.name].join('|')});
show('same-fn',function(){return [$.detachArrayBuffer===transferArrayBuffer,$.detachArrayBuffer===$.detachArrayBuffer].join('|')});
show('desc',function(){var d=Object.getOwnPropertyDescriptor($,'detachArrayBuffer');return [d.writable,d.enumerable,d.configurable,typeof d.value].join('|')});
show('global-name',function(){return typeof detachArrayBuffer});
show('missing',function(){try{$.detachArrayBuffer()}catch(e){return e.name+'|'+e.message}return 'no'});
show('undefined',function(){try{$.detachArrayBuffer(undefined)}catch(e){return e.name+'|'+e.message}return 'no'});
show('object',function(){try{$.detachArrayBuffer({})}catch(e){return e.name+'|'+e.message}return 'no'});
show('typed',function(){try{$.detachArrayBuffer(new Uint8Array(2))}catch(e){return e.name+'|'+e.message}return 'no'});
show('shared',function(){var s=new SharedArrayBuffer(4);var a=new Uint8Array(s);a[0]=7;try{var r=$.detachArrayBuffer(s);return [r,s.byteLength,s.detached,a[0]].join('|')}catch(e){return e.name+'|'+e.message}});
show('return',function(){var b=new ArrayBuffer(2);return [$.detachArrayBuffer(b),b.byteLength].join('|')});
show('detach-view',function(){var b=new ArrayBuffer(4);var a=new Uint8Array(b);a.set([1,2,3,4]);$.detachArrayBuffer(b);return [b.byteLength,b.detached,a.length,a.byteLength,a[0],a.buffer===b].join('|')});
show('second',function(){var b=new ArrayBuffer(4);$.detachArrayBuffer(b);try{$.detachArrayBuffer(b)}catch(e){return e.name+'|'+e.message}return 'no'});
show('resizable',function(){var b=new ArrayBuffer(4,{maxByteLength:8});var a=new Uint8Array(b);var r=$.detachArrayBuffer(b);return [b.byteLength,b.detached,b.resizable,b.maxByteLength,a.length,a[0]].join('|')});
show('wasm-memory',function(){var m=new WebAssembly.Memory({initial:1});var b=m.buffer;try{$.detachArrayBuffer(b)}catch(e){return [e.name,e.message,b.detached,m.buffer===b,m.buffer.byteLength].join('|')}return [b.detached,b.byteLength].join('|')});
show('receiver',function(){var b=new ArrayBuffer(2);return [$.detachArrayBuffer.call({},b),b.byteLength].join('|')});
show('apply-receiver',function(){var b=new ArrayBuffer(2);return [$.detachArrayBuffer.apply(null,[b]),b.byteLength].join('|')});
show('bound',function(){var b=new ArrayBuffer(2);return [$.detachArrayBuffer.bind({})(b),b.byteLength].join('|')});
show('reflect',function(){var b=new ArrayBuffer(2);return [Reflect.apply($.detachArrayBuffer,{},[b]),b.byteLength].join('|')});
show('new',function(){var b=new ArrayBuffer(2);try{return new $.detachArrayBuffer(b)}catch(e){return e.name+'|'+e.message}});
show('cross-realm',function(){var g=createGlobalObject();return [typeof g.$,typeof g.$.detachArrayBuffer,typeof g.transferArrayBuffer].join('|')});
show('cross-realm-call',function(){var g=createGlobalObject();var b=new g.ArrayBuffer(2);var a=new g.Uint8Array(b);g.$.detachArrayBuffer(b);return [b.byteLength,a.length].join('|')});
show('cross-realm-main',function(){var g=createGlobalObject();var b=new g.ArrayBuffer(2);var a=new g.Uint8Array(b);$.detachArrayBuffer(b);return [b.byteLength,a.length].join('|')});
show('gc',function(){var f=$.detachArrayBuffer;var b=new ArrayBuffer(2);fullGC();var r=f(b);return [r,b.byteLength,typeof $.detachArrayBuffer,typeof releaseWeakRefs,typeof $.clearKeptObjects].join('|')});
show('shadow',function(){var old=$.detachArrayBuffer;var b=new ArrayBuffer(2);$.detachArrayBuffer=function(x){return 'shadow'};var r=$.detachArrayBuffer(b);$.detachArrayBuffer=old;return [r,b.byteLength].join('|')});
show('global-still',function(){var b=new ArrayBuffer(2);transferArrayBuffer(b);return b.byteLength});"#;

const EXPECTED: &[&str] = &[
    "typeof:function|1|detachArrayBuffer",
    "same-fn:false|true",
    "desc:true|true|true|function",
    "global-name:undefined",
    "missing:Error|Not enough arguments",
    "undefined:Error|Expected an array buffer",
    "object:Error|Expected an array buffer",
    "typed:Error|Expected an array buffer",
    "shared:|4||7",
    "return:|0",
    "detach-view:0|true|0|0||true",
    "second:no",
    "resizable:0|true|true|0|0|",
    "wasm-memory:false|65536",
    "receiver:|0",
    "apply-receiver:|0",
    "bound:|0",
    "reflect:|0",
    "new:TypeError|function is not a constructor (evaluating 'new $.detachArrayBuffer(b)')",
    "cross-realm:object|function|function",
    "cross-realm-call:0|0",
    "cross-realm-main:0|0",
    "gc:|0|function|function|function",
    "shadow:shadow|2",
    "global-still:0",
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
        .expect("run dollar detachArrayBuffer shell")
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

fn pinned_stress(name: &str) -> PathBuf {
    PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    )
    .join("JSTests/stress")
    .join(name)
}

fn compare_file(source: &str, file: &Path) {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), source);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, source);
    assert_success("native", &expected);
    assert_success("rust", &actual);
    assert_eq!(
        actual.stdout,
        expected.stdout,
        "{}",
        file.file_name().unwrap_or_default().to_string_lossy()
    );
}

#[test]
fn dollar_detach_array_buffer_matches_the_shell_hook() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn dollar_detach_array_buffer_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("native", &expected);
    assert_success("rust", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_detach_programs_match_native() {
    for name in [
        "arraybuffer-resizable-resize-update.js",
        "detached-typed-array-iteration.js",
    ] {
        let file = pinned_stress(name);
        let source = std::fs::read_to_string(&file)
            .unwrap_or_else(|error| panic!("read pinned {}: {error}", file.display()));
        compare_file(&source, &file);
    }
}
