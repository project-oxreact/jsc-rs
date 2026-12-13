// SPDX-License-Identifier: BSD-3-Clause
//! Ordinary property get and set through nested proxies. Intermediate proxies
//! without a get or set trap forward to their target with the original
//! receiver, so an inner trap runs rather than being bypassed. The bounded
//! script also covers revocation order and thrown trap errors.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

const SCRIPT: &str = r#"
function show(label, f) {
    try { print(label + ":" + f()); }
    catch (e) { print(label + ":" + e.name + "|" + e.message); }
}
var log = [];
show("access-descriptor", function () {
    let trace = [];
    let t = Object.defineProperty({}, "x", {value: 7});
    let p = new Proxy(t, {getOwnPropertyDescriptor(t,k) {
        trace.push(k); gc(); return Reflect.getOwnPropertyDescriptor(t,k);
    }});
    let o = new Proxy(p, {get(t,k){return k==="x"?8:{n:3}},set(){return true},has(){return true}});
    let a = o.y.n;
    try {o.x;} catch (e) {trace.push(e.name)}
    try {o.x=1;} catch (e) {trace.push(e.name)}
    return [a, "x" in o, trace.join(",")].join("|");
});
show("descriptor-error", function () {
    let p = new Proxy({}, {getOwnPropertyDescriptor(){throw Error("inner")}});
    return new Proxy(p,{get(){return 42}}).x;
});
show("getter-absent", function () {
    let p = new Proxy({}, {get getOwnPropertyDescriptor(){return undefined}});
    return new Proxy(p,{get(){return 42}}).x;
});
var inner = new Proxy({x:1,y:2}, {
    get(t,k,r) { log.push("ig:"+k+":"+(r===outer)); return t[k]; },
    set(t,k,v,r) { log.push("is:"+k+":"+v+":"+(r===outer)); t[k]=v; return true; }
});
var outer = new Proxy(inner, {});
show("get", function () { log=[]; return outer.x + "|" + log.join(","); });
show("set", function () { log=[]; outer.y=9; return outer.y + "|" + log.join(","); });
show("two-level", function () {
    log=[];
    var mid = new Proxy(inner, {});
    var top = new Proxy(mid, {});
    return top.x + "|" + log.join(",");
});
show("deep", function () {
    log=[];
    var target = new Proxy({x:1,y:2}, {
        get(t,k,r) { log.push("get:"+(r===top)); return t[k]; },
        set(t,k,v,r) { log.push("set:"+(r===top)+":"+v); t[k]=v; return true; }
    });
    var top = target;
    for (let i = 0; i < 128; i++) top = new Proxy(top, {});
    var got = top.x;
    top.y = 7;
    return [got, top.y, log.join(",")].join("|");
});
show("inner-get-throw", function () {
    log=[];
    var p = new Proxy({}, { get(t,k,r) { log.push("throw"); throw new RangeError("get"); } });
    var o = new Proxy(p, {});
    try { o.x; } catch (e) { return e.name + "|" + e.message + "|" + log.join(","); }
    return "no";
});
show("inner-set-throw", function () {
    log=[];
    var p = new Proxy({}, { set(t,k,v,r) { log.push("throw"); throw new RangeError("set"); } });
    var o = new Proxy(p, {});
    try { o.x = 1; } catch (e) { return e.name + "|" + e.message + "|" + log.join(","); }
    return "no";
});
show("inner-revoked-get", function () {
    var r = Proxy.revocable({x:1}, {});
    var o = new Proxy(r.proxy, {});
    r.revoke();
    try { return o.x; } catch (e) { return e.name + "|" + e.message; }
});
show("inner-revoked-set", function () {
    var r = Proxy.revocable({x:1}, {});
    var o = new Proxy(r.proxy, {});
    r.revoke();
    try { o.x = 2; return "no"; } catch (e) { return e.name + "|" + e.message; }
});
show("middle-revoked", function () {
    log=[];
    var innerTrap = new Proxy({x:1}, { get(t,k,r) { log.push("inner"); return 1; } });
    var r = Proxy.revocable(innerTrap, {});
    var top = new Proxy(r.proxy, {});
    r.revoke();
    try { return String(top.x) + "|" + log.join(","); }
    catch (e) { return e.name + "|" + e.message + "|" + log.join(","); }
});
show("outer-revoked", function () {
    log=[];
    var innerTrap = new Proxy({x:1}, { get(t,k,r) { log.push("inner"); return 1; } });
    var r = Proxy.revocable(innerTrap, {});
    var top = r.proxy;
    r.revoke();
    try { return String(top.x) + "|" + log.join(","); }
    catch (e) { return e.name + "|" + e.message + "|" + log.join(","); }
});
"#;

const EXPECTED: &str = "\
access-descriptor:3|true|y,x,TypeError,x,TypeError
descriptor-error:Error|inner
getter-absent:42
get:1|ig:x:true
set:9|is:y:9:true,ig:y:true
two-level:1|ig:x:false
deep:1|7|get:true,set:true:7,get:true
inner-get-throw:RangeError|get|throw
inner-set-throw:RangeError|set|throw
inner-revoked-get:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
inner-revoked-set:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
middle-revoked:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it|
outer-revoked:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it|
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
        .expect("run nested proxy shell")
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
fn nested_proxy_get_and_set_forward_with_the_original_receiver() {
    let output = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("rust nested proxy properties", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn nested_proxy_get_and_set_match_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("native nested proxy properties", &expected);
    assert_success("rust nested proxy properties", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
