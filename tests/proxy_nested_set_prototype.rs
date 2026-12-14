// SPDX-License-Identifier: BSD-3-Clause
//! `Object.setPrototypeOf` and `Reflect.setPrototypeOf` through nested proxies.
//! An absent intermediate trap forwards to the inner trap with Object returning
//! the outermost proxy and Reflect returning the boolean status. Prototype
//! invariants, revocation order and a bounded chain are preserved. Outer-trap
//! validation that would need a nested prototype lookup stays explicit.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

const SCRIPT: &str = r#"
function show(label, f) {
    try { print(label + ":" + f()); }
    catch (e) { print(label + ":" + e.name + "|" + e.message); }
}
var p1={a:1}, p2={b:2}, base=Object.create(p1);
var log=[];
var inner=new Proxy(base, { setPrototypeOf(t,p){ log.push("it:"+(p===p2)); return Reflect.setPrototypeOf(t,p); } });
var outer=new Proxy(inner,{});
show("object", function(){ log=[]; var r=Object.setPrototypeOf(outer,p2); return [r===outer,Object.getPrototypeOf(outer)===p2,log.join(",")].join("|"); });
show("reflect", function(){ log=[]; var r=Reflect.setPrototypeOf(outer,p1); return [r,Object.getPrototypeOf(outer)===p1,log.join(",")].join("|"); });
show("two-level", function(){ log=[]; var mid=new Proxy(inner,{}); var top=new Proxy(mid,{}); var r=Reflect.setPrototypeOf(top,p2); return [r,Object.getPrototypeOf(top)===p2,log.join(",")].join("|"); });
show("no-trap", function(){ var p=new Proxy(Object.create(p1),{}); var o=new Proxy(p,{}); var r=Reflect.setPrototypeOf(o,p2); return [r,Object.getPrototypeOf(o)===p2].join("|"); });
var sealed=Object.preventExtensions(Object.create(p1));
var bad=new Proxy(sealed,{ setPrototypeOf(t,p){ log.push("bad"); return true; } });
var badOuter=new Proxy(bad,{});
show("invariant-object", function(){ log=[]; try { return String(Object.setPrototypeOf(badOuter,p2))+"|"+log.join(","); } catch(e){ return e.name+"|"+e.message+"|"+log.join(","); } });
show("invariant-reflect", function(){ log=[]; try { return Reflect.setPrototypeOf(badOuter,p2)+"|"+log.join(","); } catch(e){ return e.name+"|"+e.message+"|"+log.join(","); } });
var r=Proxy.revocable({},{}); var o=new Proxy(r.proxy,{}); r.revoke();
show("inner-revoked", function(){ return Object.setPrototypeOf(o,p2); });
show("inner-revoked-reflect", function(){ return Reflect.setPrototypeOf(o,p2); });
var r2=Proxy.revocable({},{}); var o2=r2.proxy; r2.revoke();
show("outer-revoked", function(){ return Reflect.setPrototypeOf(o2,p2); });
show("middle-revoked", function(){ var inner2=new Proxy({},{}); var rr=Proxy.revocable(inner2,{}); var top=new Proxy(rr.proxy,{}); rr.revoke(); return Reflect.setPrototypeOf(top,p2); });
show("nonobj-proto", function(){ return Reflect.setPrototypeOf(outer,1); });
show("deep-object", function(){ log=[]; var deep=new Proxy(Object.create(p1),{ setPrototypeOf(t,p){ log.push("it"); return Reflect.setPrototypeOf(t,p); } }); var top=deep; for (let i=0;i<1024;i++) top=new Proxy(top,{}); var r=Object.setPrototypeOf(top,p2); return [r===top,Object.getPrototypeOf(top)===p2,log.join(",")].join("|"); });
show("deep-reflect", function(){ log=[]; var deep=new Proxy(Object.create(p1),{ setPrototypeOf(t,p){ log.push("it"); return Reflect.setPrototypeOf(t,p); } }); var top=deep; for (let i=0;i<1024;i++) top=new Proxy(top,{}); var r=Reflect.setPrototypeOf(top,p2); return [r,Object.getPrototypeOf(top)===p2,log.join(",")].join("|"); });
"#;

const EXPECTED: &str = "\
object:true|true|it:true
reflect:true|true|it:false
two-level:true|true|it:true
no-trap:true|true
invariant-object:TypeError|Proxy 'setPrototypeOf' trap returned true when its target is non-extensible and the new prototype value is not the same as the current prototype value. It should have returned false|bad
invariant-reflect:TypeError|Proxy 'setPrototypeOf' trap returned true when its target is non-extensible and the new prototype value is not the same as the current prototype value. It should have returned false|bad
inner-revoked:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
inner-revoked-reflect:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
outer-revoked:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
middle-revoked:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
nonobj-proto:TypeError|Reflect.setPrototypeOf requires the second argument be either an object or null
deep-object:true|true|it
deep-reflect:true|true|it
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
        .expect("run nested setPrototypeOf shell")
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
fn nested_proxy_set_prototype_forwards_to_inner_traps() {
    let output = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("rust nested setPrototypeOf", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn nested_proxy_set_prototype_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("native nested setPrototypeOf", &expected);
    assert_success("rust nested setPrototypeOf", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
fn outer_trap_validation_runs_over_a_proxy_target() {
    // Recorded from the pinned native shell.
    for (source, expected) in [
        (
            r#"
        var p1 = {a:1}, p2 = {b:2};
        var inner = new Proxy(Object.create(p1), { setPrototypeOf(t,p) { return Reflect.setPrototypeOf(t,p); } });
        var outer = new Proxy(inner, { setPrototypeOf(t,p) { return Reflect.setPrototypeOf(t,p); } });
        print(show(Object.setPrototypeOf(outer, p2)));
        "#,
            "{}\n",
        ),
        (
            r#"
        var p1 = {a:1}, p2 = {b:2};
        var inner = new Proxy(Object.create(p1), { setPrototypeOf(t,p) { return Reflect.setPrototypeOf(t,p); } });
        var outer = new Proxy(inner, { setPrototypeOf(t,p) { return Reflect.setPrototypeOf(t,p); } });
        print(show(Reflect.setPrototypeOf(outer, p2)));
        "#,
            "true\n",
        ),
    ] {
        let program = format!("{SHOW}{source}");
        let output = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, &program);
        assert_success("rust nested proxy target", &output);
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            expected,
            "{source}"
        );
    }
}

const SHOW: &str = r#"function show(v) { return typeof v === "object" && v ? JSON.stringify(v) : String(v); }
"#;
