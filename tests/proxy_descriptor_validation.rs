// SPDX-License-Identifier: BSD-3-Clause
//! `getOwnPropertyDescriptor` validation through proxy targets. A descriptor
//! trap that returns undefined on a configurable own property asks the target
//! for its extensibility; a nested proxy target answers through its own
//! `isExtensible` trap while the outer result is still pending. Incomplete
//! trap results keep the native IsCompatiblePropertyDescriptor errors.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

const SCRIPT: &str = r#"
function show(n,f){ try { print(n+':'+String(f())); } catch(e){ print(n+':'+e.name+'|'+e.message); } }
show('nested-extensible-count', function(){
  var calls=0;
  var inner=new Proxy({x:1},{ isExtensible(){ calls++; return true; } });
  var outer=new Proxy(inner,{ getOwnPropertyDescriptor(){ return undefined; } });
  var results=[];
  for(var i=0;i<8;i++) results.push(Object.getOwnPropertyDescriptor(outer,'x')===undefined);
  return results.join(',')+'|'+calls;
});
show('deep-extensible', function(){
  var calls=0;
  var inner=new Proxy({x:1},{ isExtensible(){ calls++; return true; } });
  var middle=new Proxy(inner,{});
  var outer=new Proxy(middle,{ getOwnPropertyDescriptor(){ return undefined; } });
  var r1=Object.getOwnPropertyDescriptor(outer,'x');
  var r2=Reflect.getOwnPropertyDescriptor(outer,'x');
  return String(r1)+','+String(r2)+'|'+calls;
});
show('nonextensible-target', function(){
  var t={x:1}; Object.preventExtensions(t);
  var inner=new Proxy(t,{ isExtensible(){ return false; } });
  var outer=new Proxy(inner,{ getOwnPropertyDescriptor(){ return undefined; } });
  return Object.getOwnPropertyDescriptor(outer,'x');
});
show('trap-lies-false', function(){
  var calls=0;
  var inner=new Proxy({x:1},{ isExtensible(){ calls++; return false; } });
  var outer=new Proxy(inner,{ getOwnPropertyDescriptor(){ return undefined; } });
  Object.getOwnPropertyDescriptor(outer,'x');
  return 'ok';
});
show('trap-throws', function(){
  var inner=new Proxy({x:1},{ isExtensible(){ throw new RangeError('ext'); } });
  var outer=new Proxy(inner,{ getOwnPropertyDescriptor(){ return undefined; } });
  Object.getOwnPropertyDescriptor(outer,'x');
});
show('nonconfigurable-current', function(){
  var calls=0;
  var t={}; Object.defineProperty(t,'x',{value:1,enumerable:true,configurable:false});
  var inner=new Proxy(t,{ isExtensible(){ calls++; return true; } });
  var outer=new Proxy(inner,{ getOwnPropertyDescriptor(){ return undefined; } });
  try { return Object.getOwnPropertyDescriptor(outer,'x'); } finally { print('config-calls:'+calls); }
});
show('absent-current', function(){
  var calls=0;
  var inner=new Proxy({},{ isExtensible(){ calls++; return false; } });
  var outer=new Proxy(inner,{ getOwnPropertyDescriptor(){ return undefined; } });
  var r=Object.getOwnPropertyDescriptor(outer,'x');
  return String(r)+'|'+calls;
});
show('invalid-result', function(){
  var outer=new Proxy({}, { getOwnPropertyDescriptor(){ return 25; } });
  Object.getOwnPropertyDescriptor(outer,'x');
});
show('incomplete-value', function(){
  var t={}; Object.defineProperty(t,'foo',{value:1,writable:false,enumerable:true,configurable:false});
  var p=new Proxy(t,{ getOwnPropertyDescriptor(){ return {writable:false,enumerable:true,configurable:false}; } });
  Object.getOwnPropertyDescriptor(p,'foo');
});
show('incomplete-accessor', function(){
  var g=function(){};
  var t={}; Object.defineProperty(t,'foo',{get:g,set:undefined,enumerable:true,configurable:false});
  var p=new Proxy(t,{ getOwnPropertyDescriptor(){ return {set:undefined,enumerable:true,configurable:false}; } });
  Object.getOwnPropertyDescriptor(p,'foo');
});
show('mixed-result', function(){
  var g=function(){};
  var p=new Proxy({}, { getOwnPropertyDescriptor(t,k){ return {configurable:true,set:g,get:g,enumerable:true,value:2,writable:true}; } });
  var d=Object.getOwnPropertyDescriptor(p,'x');
  return [d.configurable,d.enumerable,d.writable,d.value===2,d.get===g,d.set===g].join(',');
});
show('trap-getter-throws', function(){
  var err=new Error('getter');
  var p=new Proxy({}, { get getOwnPropertyDescriptor(){ throw err; } });
  try { Object.getOwnPropertyDescriptor(p,'x'); } catch(e){ return e===err; }
});
"#;

const EXPECTED: &str = "\
nested-extensible-count:true,true,true,true,true,true,true,true|8
deep-extensible:undefined,undefined|2
nonextensible-target:TypeError|When 'getOwnPropertyDescriptor' returns undefined, the 'target' of a Proxy should be extensible
trap-lies-false:TypeError|Proxy object's 'isExtensible' trap returned false when the target is extensible. It should have returned true
trap-throws:RangeError|ext
config-calls:0
nonconfigurable-current:TypeError|When the result of 'getOwnPropertyDescriptor' is undefined the target must be configurable
absent-current:undefined|0
invalid-result:TypeError|result of 'getOwnPropertyDescriptor' call should either be an Object or undefined
incomplete-value:TypeError|Result from 'getOwnPropertyDescriptor' fails the IsCompatiblePropertyDescriptor test
incomplete-accessor:TypeError|Result from 'getOwnPropertyDescriptor' fails the IsCompatiblePropertyDescriptor test
mixed-result:TypeError|Invalid property.  'value' present on property with getter or setter.
trap-getter-throws:true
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
        .expect("run descriptor validation shell")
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
fn proxy_descriptor_validation_matches_invariants() {
    let output = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("rust descriptor validation", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn proxy_descriptor_validation_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("native descriptor validation", &expected);
    assert_success("rust descriptor validation", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn upstream_incomplete_descriptor_matches_native() {
    let path = PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"))
        .join("JSTests/stress/proxy-returning-incomplete-property-descriptor-error.js");
    assert!(path.is_file(), "missing {}", path.display());
    let source = std::fs::read_to_string(&path).expect("read pinned incomplete descriptor test");
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), &source);
    let actual = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, &source);
    assert_success("native pinned incomplete descriptor", &expected);
    assert_success("rust pinned incomplete descriptor", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
