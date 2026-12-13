// SPDX-License-Identifier: BSD-3-Clause
//! `for-in` over proxy objects. Own-key and prototype snapshots go through
//! `ownKeys` and `getPrototypeOf`; each visited key asks the source's
//! `getOwnPropertyDescriptor` chain, so deletion, hidden keys, thrown traps,
//! revoked proxies and prototype proxies keep their observable order.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

const SCRIPT: &str = r#"
function show(n,f){ try { print(n+':'+String(f())); } catch(e){ print(n+':'+e.name+'|'+e.message); } }
function sum(o){ var s=0; for(var k in o) s+=o[k]; return s; }
show('global', function(){ var g=createGlobalObject(); g.a=1; g.b=2; g.c=3; g.d=4; var p=new Proxy(g,{}); var s=0; for(var i=0;i<32;i++) s=sum(p); return s; });
show('ownkeys-mixed', function(){ var s=Symbol('s'); var t={a:1,b:2}; var p=new Proxy(t,{ ownKeys(){ return ['a',s,'b']; }, getOwnPropertyDescriptor(t,k){ return {enumerable:true,configurable:true,value:t[k]}; } }); var out=[]; for(var k in p) out.push(k); return out.join(','); });
show('gopd-undefined', function(){ var called=0; var proto={z:9}; var t=Object.create(proto); t.a=1; var p=new Proxy(t,{ getOwnPropertyDescriptor(t,k){ called++; if(k==='z') return undefined; return Reflect.getOwnPropertyDescriptor(t,k); } }); var out=[]; for(var k in p) out.push(k); return out.join(',')+'|'+called; });
show('gopd-nonenum', function(){ var t={a:1}; Object.defineProperty(t,'b',{value:2,enumerable:false}); var p=new Proxy(t,{ getOwnPropertyDescriptor(t,k){ return Reflect.getOwnPropertyDescriptor(t,k); } }); var out=[]; for(var k in p) out.push(k); return out.join(','); });
show('proto-trap', function(){ var log=[]; var base={x:1}; var p=new Proxy(base,{ ownKeys(t){ log.push('ok'); return Reflect.ownKeys(t); }, getPrototypeOf(t){ log.push('proto'); return {y:2}; }, getOwnPropertyDescriptor(t,k){ log.push('g:'+k); return Reflect.getOwnPropertyDescriptor(t,k); } }); var out=[]; for(var k in p) out.push(k); return out.join(',')+'|'+log.join(','); });
show('delete-body', function(){ var t={a:1,b:2,c:3}; var p=new Proxy(t,{ getOwnPropertyDescriptor(t,k){ return Reflect.getOwnPropertyDescriptor(t,k); } }); var out=[]; for(var k in p){ out.push(k); if(k==='a') delete t.b; } return out.join(','); });
show('hide-body', function(){ var t={a:1,b:2,c:3}; var p=new Proxy(t,{ getOwnPropertyDescriptor(t,k){ return Reflect.getOwnPropertyDescriptor(t,k); } }); var out=[]; for(var k in p){ out.push(k); if(k==='a') Object.defineProperty(t,'c',{enumerable:false}); } return out.join(','); });
show('proto-delete', function(){ var proto={z:9}; var t=Object.create(proto); t.a=1; var p=new Proxy(t,{ getOwnPropertyDescriptor(t,k){ return Reflect.getOwnPropertyDescriptor(t,k); }, getPrototypeOf(t){ return Reflect.getPrototypeOf(t); } }); var out=[]; for(var k in p){ out.push(k); if(k==='a') delete proto.z; } return out.join(','); });
show('nested', function(){ var t={a:1,b:2}; var p=new Proxy(new Proxy(t,{ ownKeys(t){ return Reflect.ownKeys(t); }, getOwnPropertyDescriptor(t,k){ return Reflect.getOwnPropertyDescriptor(t,k); } }),{}); var out=[]; for(var k in p) out.push(k); return out.join(','); });
show('revoked', function(){ var r=Proxy.revocable({a:1},{}); r.revoke(); for(var k in r.proxy) {} return 'ok'; });
show('throw-ownkeys', function(){ var p=new Proxy({}, { ownKeys(){ throw new SyntaxError('own'); } }); for(var k in p) {} return 'ok'; });
show('throw-proto', function(){ var p=new Proxy({a:1}, { getPrototypeOf(){ throw new RangeError('proto'); } }); for(var k in p) {} return 'ok'; });
show('create-proxy-proto', function(){ var proto={z:3}; var p=new Proxy(proto,{}); var o=Object.create(p,{a:{value:1,enumerable:true},b:{value:2,enumerable:true}}); var out=[]; for(var k in o) out.push(k); return out.join(','); });
"#;

const EXPECTED: &str = "\
global:10
ownkeys-mixed:a,b
gopd-undefined:a,z|2
gopd-nonenum:a
proto-trap:x,y|ok,proto,g:x,g:y,proto
delete-body:a,c
hide-body:a,b
proto-delete:a
nested:a,b
revoked:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
throw-ownkeys:SyntaxError|own
throw-proto:RangeError|proto
create-proxy-proto:a,b,z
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

fn run_script(shell: &OsStr, native_lib: Option<&std::path::Path>, source: &str) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command
        .arg("-e")
        .arg(source)
        .output()
        .expect("run for-in shell")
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
fn proxy_for_in_preserves_traps_and_effects() {
    let output = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("rust proxy for-in", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn proxy_for_in_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("native proxy for-in", &expected);
    assert_success("rust proxy for-in", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn upstream_proxy_get_own_property_matches_native() {
    let path = PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"))
        .join("JSTests/stress/proxy-get-own-property.js");
    assert!(path.is_file(), "missing {}", path.display());
    let source = std::fs::read_to_string(&path).expect("read pinned proxy property test");
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), &source);
    let actual = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, &source);
    assert_success("native pinned proxy properties", &expected);
    assert_success("rust pinned proxy properties", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn upstream_for_in_proxy_matches_native() {
    let path = PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"))
        .join("JSTests/stress/for-in-proxy.js");
    assert!(path.is_file(), "missing {}", path.display());
    let text = std::fs::read_to_string(&path).expect("read pinned for-in proxy test");
    // The script uses the $vm test harness. Provide its two functions from
    // shell primitives and bound the loop count for this focused test.
    let shim = "var $vm = { createGlobalObject: function(){ return createGlobalObject(); }, \
                createGlobalProxy: function(o){ return new Proxy(o,{}); } };\n\
                var testLoopCount = 32;\n";
    let source = format!("{shim}{text}");
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), &source);
    let actual = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, &source);
    assert_success("native pinned for-in proxy", &expected);
    assert_success("rust pinned for-in proxy", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
