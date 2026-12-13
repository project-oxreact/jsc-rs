// SPDX-License-Identifier: BSD-3-Clause
//! Array predicate intrinsics as Proxy call targets. `forEach`, `find`,
//! `findIndex`, `findLast` and `findLastIndex` forward through the existing
//! builtin dispatch with their array receiver, callback thisArg, apply traps,
//! nested proxies and revocation.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

const SCRIPT: &str = r#"
function show(label, f) { try { print(label + ":" + f()); } catch (e) { print(label + ":" + e.name + "|" + e.message); } }
var log=[];
show("foreach", function(){ var p=new Proxy(Array.prototype.forEach,{}); var out=[]; p.call([1,2,3], function(v,i){ out.push(v+":"+i); }); return out.join(","); });
show("find", function(){ var p=new Proxy(Array.prototype.find,{}); return p.call([1,2,3], function(v){ return v>1; }); });
show("findindex", function(){ var p=new Proxy(Array.prototype.findIndex,{}); return p.call([1,2,3], function(v){ return v>1; }); });
show("findlast", function(){ var p=new Proxy(Array.prototype.findLast,{}); return p.call([1,2,3], function(v){ return v>1; }); });
show("findlastindex", function(){ var p=new Proxy(Array.prototype.findLastIndex,{}); return p.call([1,2,3], function(v){ return v>1; }); });
show("thisarg", function(){ var p=new Proxy(Array.prototype.forEach,{}); var ctx={tag:"c"}; var got; p.call([1], function(){ got=this; }, ctx); return got===ctx; });
show("reflect", function(){ var p=new Proxy(Array.prototype.forEach,{}); var out=[]; Reflect.apply(p,[4,5],[function(v){ out.push(v); }]); return out.join(","); });
show("apply-trap", function(){ log=[]; var p=new Proxy(Array.prototype.forEach,{ apply(t,th,a){ log.push("a:"+(Array.isArray(th))+":"+a.length); return Reflect.apply(t,th,a); } }); var out=[]; p.call([6,7], function(v){ out.push(v); }); return out.join(",")+"|"+log.join(","); });
show("nested", function(){ var p=new Proxy(Array.prototype.find,{}); var q=new Proxy(p,{}); return q.call([8,9], function(v){ return v===9; }); });
show("deep", function(){ var p=new Proxy(Array.prototype.find,{}); var top=p; for (let i=0;i<128;i++) top=new Proxy(top,{}); return top.call([1,2], function(v){ return v===2; }); });
var r=Proxy.revocable(Array.prototype.forEach,{}); var ro=new Proxy(r.proxy,{}); r.revoke();
show("inner-revoked", function(){ return ro.call([], function(){}); });
var r2=Proxy.revocable(Array.prototype.find,{}); var ro2=r2.proxy; r2.revoke();
show("outer-revoked", function(){ return ro2.call([], function(){}); });
var midBase=new Proxy(Array.prototype.forEach,{}); var rr=Proxy.revocable(midBase,{}); var top=new Proxy(rr.proxy,{}); rr.revoke();
show("middle-revoked", function(){ return top.call([], function(){}); });
"#;

const EXPECTED: &str = "\
foreach:1:0,2:1,3:2
find:2
findindex:1
findlast:3
findlastindex:2
thisarg:true
reflect:4,5
apply-trap:6,7|a:true:1
nested:9
deep:2
inner-revoked:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
outer-revoked:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
middle-revoked:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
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
        .expect("run intrinsic predicate shell")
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
fn proxy_array_predicates_forward_with_receiver_and_traps() {
    let output = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("rust intrinsic predicates", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn proxy_array_predicates_match_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("native intrinsic predicates", &expected);
    assert_success("rust intrinsic predicates", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
