// SPDX-License-Identifier: BSD-3-Clause
//! Remaining internal `Reflect.set` / `Reflect.get` / `Reflect.defineProperty`
//! cases before the shell `$vm` section of the pinned reflect-set stress test:
//! typed array indexed access, array length conversion of primitive strings,
//! and the legacy `RegExp.multiline` constructor accessor.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

const SCRIPT: &str = r#"
function show(n,f){ try { print(n+':'+String(f())); } catch(e){ print(n+':'+e.name+'|'+e.message); } }
show('typed-get', function(){ var a=new Uint8Array(2); a[1]=7; return Reflect.get(a,0)+','+Reflect.get(a,1)+','+Reflect.get(a,5); });
show('typed-set', function(){ var a=new Uint8Array(1); var ok=Reflect.set(a,0,42); return ok+','+a[0]; });
show('typed-set-float', function(){ var a=new Uint8Array(1); var ok=Reflect.set(a,0,300); return ok+','+a[0]; });
show('typed-set-receiver', function(){ var a=new Uint8Array(1); var r={}; var ok=Reflect.set(a,0,42,r); return ok+','+r[0]+','+a[0]; });
show('typed-def-value', function(){ var a=new Uint8Array(1); var ok=Reflect.defineProperty(a,0,{value:42}); return ok+','+a[0]; });
show('typed-def-wfalse', function(){ var a=new Uint8Array(1); return Reflect.defineProperty(a,0,{value:1,writable:false}); });
show('typed-def-enumfalse', function(){ var a=new Uint8Array(1); return Reflect.defineProperty(a,0,{value:1,enumerable:false}); });
show('typed-def-getter', function(){ var a=new Uint8Array(1); return Reflect.defineProperty(a,0,{get:function(){return 1;}}); });
show('typed-def-oob', function(){ var a=new Uint8Array(1); return Reflect.defineProperty(a,5,{value:1}); });
show('typed-def-config', function(){ var a=new Uint8Array(1); var ok=Reflect.defineProperty(a,0,{value:45,configurable:true}); return ok+','+a[0]; });
show('typed-def-configfalse', function(){ var a=new Uint8Array([7]); return Reflect.defineProperty(a,0,{value:9,configurable:false})+','+a[0]; });
show('typed-obj-configfalse', function(){ var a=new Uint8Array([7]); Object.defineProperty(a,0,{value:9,configurable:false}); return a[0]; });
show('typed-obj-wfalse', function(){ var a=new Uint8Array(1); Object.defineProperty(a,0,{value:1,writable:false}); return a[0]; });
show('typed-canonical', function(){ var a=new Uint8Array([7]); var out=[]; for (var k of ['-0','NaN','-1','Infinity','1.5']) out.push(Reflect.defineProperty(a,k,{value:9})); return out.join(',')+','+a[0]; });
show('typed-canonical-error', function(){ var a=new Uint8Array([7]); try { Object.defineProperty(a,'-1',{value:9}); } catch (e) { return e.name+'|'+e.message; } });
show('typed-error-order', function(){ var a=new Uint8Array([7]); try { Object.defineProperty(a,0,{value:9,writable:false,configurable:false}); } catch (e) { return e.name+'|'+e.message; } });
show('array-len-hex', function(){ var a=[]; var ok=Reflect.set(a,'length','0x14'); return ok+','+a.length; });
show('array-len-empty', function(){ var a=[]; var ok=Reflect.set(a,'length',''); return ok+','+a.length; });
show('array-len-bool', function(){ var a=[]; var ok=Reflect.set(a,'length',true); return ok+','+a.length; });
show('array-len-bad', function(){ var a=[]; return Reflect.set(a,'length','Cappuccino'); });
show('regexp-multiline', function(){ var a=Reflect.set(RegExp,'multiline','Cappuccino'); var b=Reflect.get(RegExp,'multiline'); var c=Reflect.set(RegExp,'multiline',0); var d=Reflect.get(RegExp,'multiline'); return [a,b,c,d].join(','); });
show('regexp-get-receiver', function(){ return Reflect.get(RegExp,'multiline',{}); });
show('regexp-set-receiver', function(){ return Reflect.set(RegExp,'multiline','x',{}); });
show('regexp-set-own-receiver', function(){ return Reflect.set(RegExp,'multiline','x',RegExp); });
show('array-len-object', function(){ var a=[]; var ok=Reflect.set(a,'length',{valueOf(){return 3}}); return ok+','+a.length; });
show('array-len-object-str', function(){ var a=[]; var ok=Reflect.set(a,'length',{toString(){return '4'}}); return ok+','+a.length; });
show('array-len-object-bad', function(){ var a=[]; return Reflect.set(a,'length',{valueOf(){return 'Cappuccino'}}); });
show('array-len-object-side', function(){ var log=[]; var a=[]; var ok=Reflect.set(a,'length',{valueOf(){log.push('v'); return 2}}); return ok+','+a.length+','+log.join(','); });
show('array-len-object-throw', function(){ var a=[]; return Reflect.set(a,'length',{valueOf(){throw new Error('x')}}); });
show('array-len-object-receiver', function(){ var a=[]; var r={}; var ok=Reflect.set(a,'length',{valueOf(){return 5}},r); return ok+','+r.length+','+a.length; });
show('array-len-proxy', function(){ var t=[]; var p=new Proxy(t,{}); var ok=Reflect.set(p,'length',{valueOf(){return 7}}); return ok+','+t.length; });
show('array-len-proxy-trap', function(){ var t=[]; var seen; var p=new Proxy(t,{set(t,k,v,r){seen=v; return Reflect.set(t,k,v,r)}}); var log=[]; var v={valueOf(){log.push('v'); return 8}}; var ok=Reflect.set(p,'length',v); return ok+','+t.length+','+log.join(',')+','+(seen===v); });
show('array-len-nested-proxy', function(){ var t=[]; var p=new Proxy(new Proxy(t,{}),{}); var ok=Reflect.set(p,'length',{valueOf(){return 9}}); return ok+','+t.length; });
"#;

const EXPECTED: &str = "\
typed-get:0,7,undefined
typed-set:true,42
typed-set-float:true,44
typed-set-receiver:true,42,0
typed-def-value:true,42
typed-def-wfalse:false
typed-def-enumfalse:false
typed-def-getter:false
typed-def-oob:false
typed-def-config:true,45
typed-def-configfalse:false,7
typed-obj-configfalse:TypeError|Attempting to store non-configurable property on a typed array at index: 0
typed-obj-wfalse:TypeError|Attempting to store non-writable property on a typed array at index: 0
typed-canonical:false,false,false,false,false,7
typed-canonical-error:TypeError|Attempting to store canonical numeric string property on a typed array
typed-error-order:TypeError|Attempting to store non-configurable property on a typed array at index: 0
array-len-hex:true,20
array-len-empty:true,0
array-len-bool:true,1
array-len-bad:RangeError|Invalid array length
regexp-multiline:true,true,true,false
regexp-get-receiver:TypeError|RegExp.multiline getter require RegExp constructor as |this|
regexp-set-receiver:TypeError|RegExp.multiline setters require RegExp constructor as |this|
regexp-set-own-receiver:true
array-len-object:true,3
array-len-object-str:true,4
array-len-object-bad:RangeError|Invalid array length
array-len-object-side:true,2,v,v
array-len-object-throw:Error|x
array-len-object-receiver:true,5,0
array-len-proxy:true,7
array-len-proxy-trap:true,8,v,v,true
array-len-nested-proxy:true,9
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
        .expect("run Reflect internal shell")
}

fn assert_success(label: &str, output: &Output) {
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{label}: {:?}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
}

fn pinned_pre_vm_source() -> String {
    let path = PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"))
        .join("JSTests/stress/reflect-set.js");
    assert!(path.is_file(), "missing {}", path.display());
    let source = std::fs::read_to_string(&path).expect("read pinned Reflect.set test");
    let source = source.replace("object[1000000]", "object[1024]");
    let marker = "(function customValue() {";
    assert!(source.contains(marker), "pinned Reflect.set $vm marker");
    let source = source.replacen(marker, &format!("quit(0);\n\n{marker}"), 1);
    let diagnostic = r#"
function describe(v) {
    var t = typeof v;
    if (t === "string") return JSON.stringify(v);
    if (t === "symbol") return String(v);
    if (v === null) return "null";
    if (t === "object") { try { return Object.prototype.toString.call(v); } catch (e) { return "object"; } }
    return String(v);
}
"#;
    format!("{diagnostic}{source}")
}

#[test]
fn reflect_internal_cases_match_expected() {
    let output = run(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("rust Reflect internals", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn reflect_internal_cases_match_native() {
    let (native, lib) = native_shell();
    let expected = run(&native, Some(&lib), SCRIPT);
    let actual = run(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("native Reflect internals", &expected);
    assert_success("rust Reflect internals", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_reflect_set_before_vm_matches_native() {
    let source = pinned_pre_vm_source();
    let (native, lib) = native_shell();
    let expected = run(&native, Some(&lib), &source);
    let actual = run(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, &source);
    assert_success("native pinned Reflect.set", &expected);
    assert_success("rust pinned Reflect.set", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
