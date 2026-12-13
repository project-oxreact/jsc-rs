// SPDX-License-Identifier: BSD-3-Clause

//! The shell-only `transferArrayBuffer` hook: detach an ArrayBuffer, leave
//! shared and WebAssembly.Memory buffers alone, reject non-buffer inputs, and
//! stay out of embeddings. Compared with the pinned shell.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "40s";

const SCRIPT: &str = r#"function show(n,f){try{print(n+':'+f())}catch(e){print(n+':'+e.name+'|'+e.message)}}
show('typeof',function(){return [typeof transferArrayBuffer,transferArrayBuffer.length,transferArrayBuffer.name].join('|')});
show('missing',function(){try{transferArrayBuffer()}catch(e){return e.name+'|'+e.message}return 'no'});
show('undefined',function(){try{transferArrayBuffer(undefined)}catch(e){return e.name+'|'+e.message}return 'no'});
show('null',function(){try{transferArrayBuffer(null)}catch(e){return e.name+'|'+e.message}return 'no'});
show('number',function(){try{transferArrayBuffer(1)}catch(e){return e.name+'|'+e.message}return 'no'});
show('string',function(){try{transferArrayBuffer('x')}catch(e){return e.name+'|'+e.message}return 'no'});
show('object',function(){try{transferArrayBuffer({})}catch(e){return e.name+'|'+e.message}return 'no'});
show('array',function(){try{transferArrayBuffer([])}catch(e){return e.name+'|'+e.message}return 'no'});
show('typed',function(){try{transferArrayBuffer(new Uint8Array(2))}catch(e){return e.name+'|'+e.message}return 'no'});
show('dataview',function(){try{transferArrayBuffer(new DataView(new ArrayBuffer(2)))}catch(e){return e.name+'|'+e.message}return 'no'});
show('shared',function(){var s=new SharedArrayBuffer(4);var a=new Uint8Array(s);a[0]=7;try{var r=transferArrayBuffer(s);return [r,s.byteLength,s.detached,a[0]].join('|')}catch(e){return e.name+'|'+e.message}});
show('return',function(){var b=new ArrayBuffer(2);return [transferArrayBuffer(b),b.byteLength].join('|')});
show('extra-args',function(){var b=new ArrayBuffer(2);return [transferArrayBuffer(b,1,2),b.byteLength].join('|')});
show('detach-view',function(){var b=new ArrayBuffer(4);var a=new Uint8Array(b);a.set([1,2,3,4]);transferArrayBuffer(b);return [b.byteLength,b.detached,a.length,a.byteLength,a[0],a.buffer===b].join('|')});
show('second',function(){var b=new ArrayBuffer(4);transferArrayBuffer(b);try{transferArrayBuffer(b)}catch(e){return e.name+'|'+e.message}return 'no'});
show('resizable',function(){var b=new ArrayBuffer(4,{maxByteLength:8});var a=new Uint8Array(b);var r=transferArrayBuffer(b);return [b.byteLength,b.detached,b.resizable,b.maxByteLength,a.length,a[0]].join('|')});
show('cross-realm',function(){var g=createGlobalObject();var b=new g.ArrayBuffer(2);var a=new g.Uint8Array(b);transferArrayBuffer(b);return [b.byteLength,a.length].join('|')});
show('wasm-memory',function(){var m=new WebAssembly.Memory({initial:1});var b=m.buffer;try{transferArrayBuffer(b)}catch(e){return [e.name,e.message,b.detached,m.buffer===b,m.buffer.byteLength].join('|')}return [b.detached,b.byteLength].join('|')});
show('call',function(){var b=new ArrayBuffer(2);return [transferArrayBuffer.call(null,b),b.byteLength].join('|')});
show('apply',function(){var b=new ArrayBuffer(2);return [transferArrayBuffer.apply(null,[b]),b.byteLength].join('|')});
show('reflect',function(){var b=new ArrayBuffer(2);return [Reflect.apply(transferArrayBuffer,null,[b]),b.byteLength].join('|')});
show('bound',function(){var b=new ArrayBuffer(2);return [transferArrayBuffer.bind(null)(b),b.byteLength].join('|')});
show('new',function(){var b=new ArrayBuffer(2);try{return new transferArrayBuffer(b)}catch(e){return e.name+'|'+e.message}});
show('new-missing',function(){try{return new transferArrayBuffer()}catch(e){return e.name+'|'+e.message}});
show('shadow',function(){var old=transferArrayBuffer;var b=new ArrayBuffer(2);transferArrayBuffer=function(x){return 'shadow'};var r=transferArrayBuffer(b);transferArrayBuffer=old;return [r,b.byteLength].join('|')});"#;

const EXPECTED: &[&str] = &[
    "typeof:function|1|transferArrayBuffer",
    "missing:Error|Not enough arguments",
    "undefined:Error|Expected an array buffer",
    "null:Error|Expected an array buffer",
    "number:Error|Expected an array buffer",
    "string:Error|Expected an array buffer",
    "object:Error|Expected an array buffer",
    "array:Error|Expected an array buffer",
    "typed:Error|Expected an array buffer",
    "dataview:Error|Expected an array buffer",
    "shared:|4||7",
    "return:|0",
    "extra-args:|0",
    "detach-view:0|true|0|0||true",
    "second:no",
    "resizable:0|true|true|0|0|",
    "cross-realm:0|0",
    "wasm-memory:false|65536",
    "call:|0",
    "apply:|0",
    "reflect:|0",
    "bound:|0",
    "new:TypeError|function is not a constructor (evaluating 'new transferArrayBuffer(b)')",
    "new-missing:TypeError|function is not a constructor (evaluating 'new transferArrayBuffer()')",
    "shadow:shadow|2",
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
        .expect("run transferArrayBuffer shell")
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
fn transfer_array_buffer_detaches_like_the_shell_hook() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn transfer_array_buffer_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("native", &expected);
    assert_success("rust", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
