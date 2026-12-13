// SPDX-License-Identifier: BSD-3-Clause
//! `Reflect.set` with an explicit receiver. String, symbol and BigInt values
//! occupy heap cells but are still primitive receivers, so an ordinary data
//! write on them is refused. Target setters still receive the primitive and
//! proxy traps see it unchanged.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

const SCRIPT: &str = r#"
function show(n,f){ try { print(n+':'+String(f())); } catch(e){ print(n+':'+e.name+'|'+e.message); } }
show('string', function(){ return Reflect.set({}, 'k', 42, 'receiver'); });
show('symbol', function(){ return Reflect.set({}, 'k', 42, Symbol('s')); });
show('bigint', function(){ return Reflect.set({}, 'k', 42, 1n); });
show('number', function(){ return Reflect.set({}, 'k', 42, 1); });
show('boolean', function(){ return Reflect.set({}, 'k', 42, true); });
show('undefined', function(){ return Reflect.set({}, 'k', 42, undefined); });
show('null', function(){ return Reflect.set({}, 'k', 42, null); });
show('existing-nonwritable-receiver', function(){ var o={}; var r={}; Object.defineProperty(r,'k',{value:'good',writable:false}); return Reflect.set(o,'k',42,r); });
show('setter-object', function(){ var got; var t={ set k(v){ got=this; } }; var r={}; var ok=Reflect.set(t,'k',1,r); return ok+','+(got===r); });
show('setter-string', function(){ var got; var t={ set k(v){ got=this; } }; var ok=Reflect.set(t,'k',1,'str'); return ok+','+typeof got+','+String(got); });
show('setter-string-strict', function(){ var got; var t={ set k(v){ 'use strict'; got=this; } }; var ok=Reflect.set(t,'k',1,'str'); return ok+','+typeof got+','+String(got); });
show('setter-symbol-strict', function(){ var got; var t={ set k(v){ 'use strict'; got=this; } }; var ok=Reflect.set(t,'k',1,Symbol('s')); return ok+','+typeof got; });
show('setter-bigint-strict', function(){ var got; var t={ set k(v){ 'use strict'; got=this; } }; var ok=Reflect.set(t,'k',1,2n); return ok+','+typeof got+','+String(got); });
show('nonwritable', function(){ var t={}; Object.defineProperty(t,'k',{value:1,writable:false}); return Reflect.set(t,'k',2,'str'); });
show('proxy-trap', function(){ var seen; var p=new Proxy({}, { set(t,k,v,r){ seen=r; return true; } }); var ok=Reflect.set(p,'k',1,'str'); return ok+','+typeof seen+','+String(seen); });
show('proxy-forward', function(){ var p=new Proxy({},{}); return Reflect.set(p,'k',1,'str'); });
show('typed-index-primitive', function(){ var a=new Uint8Array(1); var ok=Reflect.set(a,0,42,'str'); return ok+','+a[0]; });
show('typed-named-primitive', function(){ var a=new Uint8Array(1); return Reflect.set(a,'x',42,'str'); });
show('typed-index-object-receiver', function(){ var a=new Uint8Array(1); var r={}; var ok=Reflect.set(a,0,42,r); return ok+','+r[0]+','+a[0]; });
show('sloppy-string', function(){ var s='abc'; s.x=1; return s.x; });
show('strict-string', function(){ 'use strict'; var s='abc'; s.x=1; return s.x; });
show('sloppy-string-index', function(){ var s='abc'; s[0]='X'; return s[0]; });
show('strict-string-index', function(){ 'use strict'; var s='abc'; s[0]='X'; return s[0]; });
show('sloppy-symbol', function(){ var s=Symbol('s'); s.x=1; return s.x; });
show('strict-symbol', function(){ 'use strict'; var s=Symbol('s'); s.x=1; return s.x; });
show('sloppy-bigint', function(){ var s=1n; s.x=1; return s.x; });
show('strict-bigint', function(){ 'use strict'; var s=1n; s.x=1; return s.x; });
show('sloppy-number', function(){ var s=1; s.x=1; return s.x; });
show('strict-number', function(){ 'use strict'; var s=1; s.x=1; return s.x; });
show('proto-proxy-set', function(){ var t={}; var got; var p=new Proxy(t,{set(t,k,v,r){got=r; t[k]=v; return true;}}); var o=Object.create(p); var ok=Reflect.set(o,'x',3); return ok+','+t.x+','+o.x+','+(got===o); });
show('proto-proxy-set-own', function(){ var t={}; var called=false; var p=new Proxy(t,{set(){called=true; return true;}}); var o=Object.create(p,{own:{writable:true,configurable:true,value:null}}); var ok=Reflect.set(o,'own',4); return ok+','+o.own+','+called; });
show('proto-proxy-no-trap', function(){ var t={}; var p=new Proxy(t,{}); var o=Object.create(p); var ok=Reflect.set(o,'y',5); return ok+','+o.y+','+String(t.y)+','+String(p.y); });
show('proto-proxy-get', function(){ var got; var p=new Proxy({a:7},{get(t,k,r){got=r; return t[k];}}); var o=Object.create(p); var v=o.a; return v+','+(got===o); });
show('proto-proxy-numeric-set', function(){ var t={}; var got; var p=new Proxy(t,{set(t,k,v,r){got=r; t[k]=v; return true;}}); var o=Object.create(p,{0:{writable:true,configurable:true,value:null}}); var ok=Reflect.set(o,1,5); return ok+','+o[1]+','+p[1]+','+t[1]+','+(got===o); });
show('proto-proxy-numeric-no-trap', function(){ var t={}; var p=new Proxy(t,{}); var o=Object.create(p); var ok=Reflect.set(o,1,5); return ok+','+o[1]+','+String(p[1])+','+String(t[1]); });
show('proto-proxy-distinct-receiver', function(){ var got; var p=new Proxy({},{set(t,k,v,r){got=r; return true;}}); var o=Object.create(p); var r={}; var ok=Reflect.set(o,'x',5,r); return ok+','+(got===r); });
show('proto-proxy-distinct-no-trap', function(){ var p=new Proxy({},{}); var o=Object.create(p); var r={}; var ok=Reflect.set(o,'x',5,r); return ok+','+r.x+','+String(o.x); });
show('proto-proxy-setter-distinct', function(){ var got; var p=new Proxy({set x(v){got=this; this.y=v}},{}); var o=Object.create(p); var r={}; var ok=Reflect.set(o,'x',6,r); return ok+','+(got===r)+','+r.y; });
"#;

const EXPECTED: &str = "\
string:false
symbol:false
bigint:false
number:false
boolean:false
undefined:false
null:false
existing-nonwritable-receiver:false
setter-object:true,true
setter-string:true,object,str
setter-string-strict:true,string,str
setter-symbol-strict:true,symbol
setter-bigint-strict:true,bigint,2
nonwritable:false
proxy-trap:true,string,str
proxy-forward:false
typed-index-primitive:false,0
typed-named-primitive:false
typed-index-object-receiver:true,42,0
sloppy-string:undefined
strict-string:TypeError|Attempted to assign to readonly property.
sloppy-string-index:a
strict-string-index:TypeError|Attempted to assign to readonly property.
sloppy-symbol:undefined
strict-symbol:TypeError|Attempted to assign to readonly property.
sloppy-bigint:undefined
strict-bigint:TypeError|Attempted to assign to readonly property.
sloppy-number:undefined
strict-number:TypeError|Attempted to assign to readonly property.
proto-proxy-set:true,3,3,true
proto-proxy-set-own:true,4,false
proto-proxy-no-trap:true,5,undefined,undefined
proto-proxy-get:7,true
proto-proxy-numeric-set:true,5,5,5,true
proto-proxy-numeric-no-trap:true,5,undefined,undefined
proto-proxy-distinct-receiver:true,true
proto-proxy-distinct-no-trap:true,5,undefined
proto-proxy-setter-distinct:true,true,6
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
        .expect("run Reflect.set receiver shell")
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
fn reflect_set_primitive_receivers_are_refused() {
    let output = run(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("rust Reflect.set receivers", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn reflect_set_primitive_receivers_match_native() {
    let (native, lib) = native_shell();
    let expected = run(&native, Some(&lib), SCRIPT);
    let actual = run(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("native Reflect.set receivers", &expected);
    assert_success("rust Reflect.set receivers", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_receiver_cases_match_native() {
    let source_root = PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"))
        .join("JSTests/stress");
    let path = source_root.join("reflect-set.js");
    assert!(path.is_file(), "missing {}", path.display());
    let text = std::fs::read_to_string(&path).expect("read pinned Reflect.set test");
    let start = text
        .find("function shouldBe(actual, expected)")
        .expect("pinned helper functions");
    let end = text
        .find("shouldBe(Reflect.set.length, 3);")
        .expect("pinned receiverTest end");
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
    let calls = r#"
receiverTest({}, {});
receiverTestIndexed({}, {});
receiverTest([], []);
receiverTest({}, []);
receiverTest([], {});
receiverTestIndexed([], []);
receiverTestIndexed({}, []);
receiverTestIndexed([], {});
print("receiver cases ok");
"#;
    let source = format!("{diagnostic}{}{calls}", &text[start..end]);
    let (native, lib) = native_shell();
    let expected = run(&native, Some(&lib), &source);
    let actual = run(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, &source);
    assert_success("native pinned receiver cases", &expected);
    assert_success("rust pinned receiver cases", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_reflect_set_proxy_set_matches_native() {
    let path = PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"))
        .join("JSTests/stress/reflect-set-proxy-set.js");
    assert!(path.is_file(), "missing {}", path.display());
    let source = std::fs::read_to_string(&path).expect("read pinned Reflect.set proxy test");
    let (native, lib) = native_shell();
    let expected = run(&native, Some(&lib), &source);
    let actual = run(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, &source);
    assert_success("native pinned Reflect.set proxy", &expected);
    assert_success("rust pinned Reflect.set proxy", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
