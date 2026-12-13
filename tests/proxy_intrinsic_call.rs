// SPDX-License-Identifier: BSD-3-Clause
//! Callable intrinsic targets through Proxy: `Math.abs` and `Array.isArray`.
//! Calls forward transparently through the existing VM dispatch with apply
//! traps, receiver, `Reflect.apply`, nested proxies and revocation. Other
//! intrinsic shapes remain explicit refusals.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

const SCRIPT: &str = r#"
function show(label, f) { try { print(label + ":" + f()); } catch (e) { print(label + ":" + e.name + "|" + e.message); } }
var log=[];
show("math-direct", function(){ var p=new Proxy(Math.abs,{}); return [typeof p,p(-3),p(4)].join("|"); });
show("math-reflect", function(){ var p=new Proxy(Math.abs,{}); return Reflect.apply(p,{tag:1},[-9]); });
show("math-nested", function(){ var p=new Proxy(Math.abs,{}); var q=new Proxy(p,{}); return q(-7); });
show("math-apply-trap", function(){ log=[]; var p=new Proxy(Math.abs,{ apply(t,th,a){ log.push("a:"+(th&&th.tag)+":"+a.length); return Reflect.apply(t,th,a); } }); return p.call({tag:"x"},-5)+"|"+log.join(","); });
show("math-nested-trap", function(){ log=[]; var p=new Proxy(Math.abs,{ apply(t,th,a){ log.push("i"); return Reflect.apply(t,th,a); } }); var q=new Proxy(p,{}); return Reflect.apply(q,{tag:"y"},[-8])+"|"+log.join(","); });
show("math-max", function(){ var p=new Proxy(Math.max,{}); return p(3,9,4); });
show("isarray-direct", function(){ var p=new Proxy(Array.isArray,{}); return [p([]),p({}),p(new Proxy([],{}))].join("|"); });
show("isarray-reflect", function(){ var p=new Proxy(Array.isArray,{}); return Reflect.apply(p,null,[[]]); });
show("isarray-apply-trap", function(){ log=[]; var p=new Proxy(Array.isArray,{ apply(t,th,a){ log.push("a:"+(th===undefined)+":"+a.length); return Reflect.apply(t,th,a); } }); return p([])+"|"+log.join(","); });
var r=Proxy.revocable(Math.abs,{}); var ro=new Proxy(r.proxy,{}); r.revoke();
show("inner-revoked", function(){ return ro(-1); });
var r2=Proxy.revocable(Array.isArray,{}); var ro2=r2.proxy; r2.revoke();
show("outer-revoked", function(){ return ro2([]); });
var midBase=new Proxy(Math.abs,{}); var rr=Proxy.revocable(midBase,{}); var top=new Proxy(rr.proxy,{}); rr.revoke();
show("middle-revoked", function(){ return top(-1); });
"#;

const EXPECTED: &str = "\
math-direct:function|3|4
math-reflect:9
math-nested:7
math-apply-trap:5|a:x:1
math-nested-trap:8|i
math-max:9
isarray-direct:true|false|true
isarray-reflect:true
isarray-apply-trap:true|a:true:1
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
        .expect("run intrinsic proxy shell")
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
fn proxy_intrinsic_calls_forward_transparently() {
    let output = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("rust intrinsic proxy", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn proxy_intrinsic_calls_match_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("native intrinsic proxy", &expected);
    assert_success("rust intrinsic proxy", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
fn unsupported_intrinsic_shapes_are_explicitly_refused() {
    let output = run_script(
        OsStr::new(env!("CARGO_BIN_EXE_jsc")),
        None,
        "var p = new Proxy(parseInt, {}); p('1')",
    );
    assert!(!output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("Unsupported"), "{stderr}");
    assert!(!stderr.contains("Heap"), "{stderr}");
}
