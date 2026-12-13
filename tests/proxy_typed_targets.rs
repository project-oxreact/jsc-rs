// SPDX-License-Identifier: BSD-3-Clause
//! Typed-array proxy targets through public operations. Indexed get/set,
//! descriptors, own keys, prototype and extensibility use existing typed
//! interfaces; named prototype accessors keep their receiver brand check.
//! Traps, nested proxies and revocation observe the same target identity.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

const SCRIPT: &str = r#"
function show(n,f){try{print(n+':'+String(f()))}catch(e){print(n+':'+e.name+'|'+e.message)}}
show('get-index',function(){var p=new Proxy(new Uint8Array([1,2,3]),{});return p[0]+','+p[1];});
show('get-length',function(){var p=new Proxy(new Uint8Array([1,2,3]),{});return p.length;});
show('set-index',function(){var t=new Uint8Array([1,2,3]);var p=new Proxy(t,{});p[0]=9;return t[0]+','+p[0];});
show('reflect-set-receiver',function(){var t=new Uint8Array([1,2,3]);var p=new Proxy(t,{});var r={};var ok=Reflect.set(p,0,9,r);return ok+','+t[0]+','+r[0];});
show('has',function(){var p=new Proxy(new Uint8Array([1]),{});return (0 in p)+','+('x' in p);});
show('delete',function(){var p=new Proxy(new Uint8Array([1]),{});return delete p[0];});
show('ownkeys',function(){var p=new Proxy(new Uint8Array([1,2]),{});return Object.getOwnPropertyNames(p).join(',');});
show('gopd',function(){var p=new Proxy(new Uint8Array([7]),{});var d=Object.getOwnPropertyDescriptor(p,0);return d.value+','+d.writable+','+d.enumerable+','+d.configurable;});
show('define',function(){var p=new Proxy(new Uint8Array([7]),{});return Reflect.defineProperty(p,0,{value:9})+','+p[0];});
show('proto',function(){var t=new Uint8Array(1);var p=new Proxy(t,{});return Object.getPrototypeOf(p)===Object.getPrototypeOf(t);});
show('extensible',function(){var p=new Proxy(new Uint8Array(1),{});return Object.isExtensible(p)+','+(Object.preventExtensions(p),Object.isExtensible(p));});
show('trap-get',function(){var log=[];var p=new Proxy(new Uint8Array([4]),{get(t,k,r){log.push(String(k));return t[k];}});var v=p[0];return v+','+log.join(',');});
show('trap-set',function(){var log=[];var t=new Uint8Array([1]);var p=new Proxy(t,{set(t,k,v,r){log.push(String(k));t[k]=v;return true;}});p[0]=6;return t[0]+','+log.join(',');});
show('trap-define',function(){var log=[];var p=new Proxy(new Uint8Array([1]),{defineProperty(t,k,d){log.push(String(k));return Reflect.defineProperty(t,k,d);}});var ok=Reflect.defineProperty(p,0,{value:5});return ok+','+p[0]+','+log.join(',');});
show('nested',function(){var t=new Uint8Array([2]);var p=new Proxy(new Proxy(t,{}),{});p[0]=7;return t[0]+','+p[0];});
var r=Proxy.revocable(new Uint8Array([1]),{});r.revoke();
show('revoked-get',function(){return r.proxy[0];});
show('revoked-set',function(){return r.proxy[0]=2;});
show('revoked-keys',function(){return Object.getOwnPropertyNames(r.proxy);});
"#;

const EXPECTED: &str = "\
get-index:1,2
get-length:TypeError|Receiver should be a typed array view
set-index:9,9
reflect-set-receiver:true,1,9
has:true,false
delete:false
ownkeys:0,1
gopd:7,true,true,true
define:true,9
proto:true
extensible:true,false
trap-get:4,0
trap-set:6,0
trap-define:true,5,0
nested:7,7
revoked-get:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
revoked-set:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
revoked-keys:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
";

fn native_shell() -> (std::ffi::OsString, PathBuf) {
    let native =
        std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the bounded jsc wrapper");
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");
    (native, lib)
}

fn run(shell: &OsStr, native_lib: Option<&std::path::Path>, source: &str) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command
        .arg("-e")
        .arg(source)
        .output()
        .expect("run typed proxy shell")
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
fn typed_array_proxy_targets_use_public_operations() {
    let output = run(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("rust typed proxy", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn typed_array_proxy_targets_match_native() {
    let (native, lib) = native_shell();
    let expected = run(&native, Some(&lib), SCRIPT);
    let actual = run(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("native typed proxy", &expected);
    assert_success("rust typed proxy", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
