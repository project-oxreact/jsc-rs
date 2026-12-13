// SPDX-License-Identifier: BSD-3-Clause
//! Proxy targets that are callable or constructable builtins. Call and
//! construct forwarding reaches the same VM dispatch as the unproxied target,
//! including apply/construct traps, nested proxies, Reflect calls and revoked
//! proxies.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

const SCRIPT: &str = r#"
function show(n,f){ try { print(n+':'+String(f())); } catch(e){ print(n+':'+e.name+'|'+e.message); } }
show('parseInt', function(){ var p=new Proxy(parseInt,{}); return p('42'); });
show('parseInt-apply', function(){ var p=new Proxy(parseInt,{}); return Reflect.apply(p,null,['0x10']); });
show('fromCharCode', function(){ var p=new Proxy(String.fromCharCode,{}); return p(65,66); });
show('array-call', function(){ var p=new Proxy(Array,{}); var r=p(1,2); return Array.isArray(r)+','+r.join(','); });
show('array-new', function(){ var p=new Proxy(Array,{}); var r=new p(1,2); return Array.isArray(r)+','+r.join(','); });
show('array-reflect-new', function(){ var p=new Proxy(Array,{}); var r=Reflect.construct(p,[3,4]); return Array.isArray(r)+','+r.join(','); });
show('string-call', function(){ var p=new Proxy(String,{}); return p(65); });
show('string-new', function(){ var p=new Proxy(String,{}); var r=new p(65); return typeof r+','+String(r); });
show('regexp-call', function(){ var p=new Proxy(RegExp,{}); return String(p('a','g')); });
show('regexp-new', function(){ var p=new Proxy(RegExp,{}); return new p('a','g').global; });
show('error-new', function(){ var p=new Proxy(Error,{}); return new p('x') instanceof Error; });
show('date-new', function(){ var p=new Proxy(Date,{}); return new p(0).getTime(); });
show('apply-trap', function(){ var log=[]; var p=new Proxy(parseInt,{apply(t,th,a){log.push(a.length); return Reflect.apply(t,th,a);}}); return p('7')+'|'+log.join(','); });
show('construct-trap', function(){ var log=[]; var p=new Proxy(Array,{construct(t,a,nt){log.push(a.length); return Reflect.construct(t,a,nt);}}); var r=new p(1,2); return Array.isArray(r)+','+r.length+'|'+log.join(','); });
show('nested-call', function(){ var p=new Proxy(parseInt,{}); var q=new Proxy(p,{}); return q('8'); });
show('nested-new', function(){ var p=new Proxy(Array,{}); var q=new Proxy(p,{}); return new q(5,6).join(','); });
show('revocable-target', function(){ var p=new Proxy(Proxy.revocable,{construct(){return {};}}); try { new p(); } catch (e) { return e.name; } });
var r=Proxy.revocable(Array,{}); r.revoke();
show('revoked-call', function(){ return r.proxy(); });
show('revoked-new', function(){ return new r.proxy(); });
var exotic=[['date',function(){return new Date(0)}],['regexp',function(){return /a/g}],['arguments',function(){return (function(){return arguments})(1,2)}],['symbolobj',function(){return Object(Symbol('s'))}]];
for (var c of exotic) {
  show(c[0], function(){ var t=c[1](); var p=new Proxy(t,{}); var out=[]; p.foo=1; out.push(p.foo); out.push('foo' in p); out.push(delete p.foo); out.push(Object.getPrototypeOf(p)===Object.getPrototypeOf(t)); out.push(Object.getOwnPropertyNames(p).length>=0); Object.preventExtensions(p); out.push(Object.isExtensible(p)); return out.join(','); });
}
show('date-method', function(){ var p=new Proxy(new Date(0),{}); return p.getTime(); });
show('regexp-source', function(){ var p=new Proxy(/a/g,{}); return p.source; });
show('arguments-length', function(){ var p=new Proxy((function(){return arguments})(1,2),{}); return p.length+','+p[0]; });
show('symbol-desc', function(){ var p=new Proxy(Object(Symbol('s')),{}); return p.description; });
show('realm-array', function(){ var g=createGlobalObject(); var p=new Proxy(g.Array,{}); var r=new p(1,2); return Array.isArray(r)+','+(r instanceof g.Array)+','+r.join(','); });
show('realm-function-call', function(){ var g=createGlobalObject(); var f=g.eval('(function(x){return x+1})'); var p=new Proxy(f,{}); return p(4); });
show('realm-function-new', function(){ var g=createGlobalObject(); var F=g.eval('(function(x){this.x=x})'); var p=new Proxy(F,{}); var r=new p(5); return r.x+','+(r instanceof F); });
show('realm-trap', function(){ var g=createGlobalObject(); var h=g.eval('({get:function(t,k,r){return 7}})'); var p=new Proxy({x:1},h); return p.x; });
show('revocable-not-constructor', function(){ try { new Proxy.revocable({},{}); return false; } catch(e) { return e instanceof TypeError; } });
show('revocable-proxy-not-constructor', function(){ var p=new Proxy(Proxy.revocable,{}); try { new p({},{}); return false; } catch(e) { return e instanceof TypeError; } });
"#;

const EXPECTED: &str = "\
parseInt:42
parseInt-apply:16
fromCharCode:AB
array-call:true,1,2
array-new:true,1,2
array-reflect-new:true,3,4
string-call:65
string-new:object,65
regexp-call:/a/g
regexp-new:true
error-new:true
date-new:0
apply-trap:7|1
construct-trap:true,2|2
nested-call:8
nested-new:5,6
revocable-target:TypeError
revoked-call:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
revoked-new:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
date:1,true,true,true,true,false
regexp:1,true,true,true,true,false
arguments:1,true,true,true,true,false
symbolobj:1,true,true,true,true,false
date-method:TypeError|Type error
regexp-source:TypeError|The RegExp.prototype.source getter can only be called on a RegExp object
arguments-length:2,1
symbol-desc:TypeError|Symbol.prototype.description requires that |this| be a symbol or a symbol object
realm-array:true,true,1,2
realm-function-call:5
realm-function-new:5,true
realm-trap:7
revocable-not-constructor:true
revocable-proxy-not-constructor:true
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
        .expect("run proxy builtin shell")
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
fn proxy_builtin_targets_call_and_construct() {
    let output = run(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("rust proxy builtins", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn proxy_builtin_targets_match_native() {
    let (native, lib) = native_shell();
    let expected = run(&native, Some(&lib), SCRIPT);
    let actual = run(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("native proxy builtins", &expected);
    assert_success("rust proxy builtins", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
