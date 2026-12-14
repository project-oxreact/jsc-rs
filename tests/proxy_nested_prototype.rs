// SPDX-License-Identifier: BSD-3-Clause
//! `Object.getPrototypeOf` and `Reflect.getPrototypeOf` through nested
//! proxies. An absent intermediate trap forwards to the inner trap with
//! native prototype invariants, revocation order and a bounded chain. Outer
//! trap validation runs the target's own trap.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

const SCRIPT: &str = r#"
function show(label, f) {
    try { print(label + ":" + f()); }
    catch (e) { print(label + ":" + e.name + "|" + e.message); }
}
var proto={p:1};
var log=[];
var inner=new Proxy(Object.create(proto), { getPrototypeOf(t){ log.push("ig"); return Object.getPrototypeOf(t); } });
var outer=new Proxy(inner,{});
show("object", function(){ log=[]; return (Object.getPrototypeOf(outer)===proto)+"|"+log.join(","); });
show("reflect", function(){ log=[]; return (Reflect.getPrototypeOf(outer)===proto)+"|"+log.join(","); });
show("two-level", function(){ log=[]; var mid=new Proxy(inner,{}); var top=new Proxy(mid,{}); return (Object.getPrototypeOf(top)===proto)+"|"+log.join(","); });
show("no-trap", function(){ var p=new Proxy(Object.create(null),{}); var o=new Proxy(p,{}); return String(Object.getPrototypeOf(o)); });
var sealedTarget=Object.preventExtensions(Object.create(proto));
var bad=new Proxy(sealedTarget,{ getPrototypeOf(t){ log.push("bad"); return Object.create(null); } });
var badOuter=new Proxy(bad,{});
show("invariant", function(){ log=[]; try { return String(Object.getPrototypeOf(badOuter))+"|"+log.join(","); } catch(e){ return e.name+"|"+e.message+"|"+log.join(","); } });
show("trap-not-object", function(){ log=[]; var p=new Proxy({}, { getPrototypeOf(t){ log.push("x"); return 1; } }); var o=new Proxy(p,{}); try { return String(Object.getPrototypeOf(o))+"|"+log.join(","); } catch(e){ return e.name+"|"+e.message+"|"+log.join(","); } });
var r=Proxy.revocable({},{}); var o=new Proxy(r.proxy,{}); r.revoke();
show("inner-revoked", function(){ return Object.getPrototypeOf(o); });
show("inner-revoked-reflect", function(){ return Reflect.getPrototypeOf(o); });
var r2=Proxy.revocable({},{}); var o2=r2.proxy; r2.revoke();
show("outer-revoked", function(){ return Object.getPrototypeOf(o2); });
show("middle-revoked", function(){ var inner2=new Proxy(Object.create(proto),{ getPrototypeOf(t){ return Object.getPrototypeOf(t); } }); var rr=Proxy.revocable(inner2,{}); var top=new Proxy(rr.proxy,{}); rr.revoke(); return Object.getPrototypeOf(top); });
show("nested-invariant", function(){ var proto2={q:2}; var base=Object.preventExtensions(Object.create(proto)); var inner2=new Proxy(base,{ getPrototypeOf(t){ return proto2; } }); var mid=new Proxy(inner2,{}); var top=new Proxy(mid,{}); try { return String(Object.getPrototypeOf(top)); } catch(e){ return e.name+"|"+e.message; } });
show("deep", function(){ log=[]; var deep=new Proxy(Object.create(proto), { getPrototypeOf(t){ log.push("d"); return Object.getPrototypeOf(t); } }); var top=deep; for (let i=0;i<1024;i++) top=new Proxy(top,{}); return (Reflect.getPrototypeOf(top)===proto)+"|"+log.join(","); });
"#;

const EXPECTED: &str = "\
object:true|ig
reflect:true|ig
two-level:true|ig
no-trap:null
invariant:TypeError|Proxy's 'getPrototypeOf' trap for a non-extensible target should return the same value as the target's prototype|bad
trap-not-object:TypeError|Proxy handler's 'getPrototypeOf' trap should either return an object or null|x
inner-revoked:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
inner-revoked-reflect:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
outer-revoked:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
middle-revoked:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
nested-invariant:TypeError|Proxy's 'getPrototypeOf' trap for a non-extensible target should return the same value as the target's prototype
deep:true|d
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
        .expect("run nested prototype shell")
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
fn nested_proxy_prototypes_forward_to_inner_traps() {
    let output = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("rust nested proxy prototypes", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn nested_proxy_prototypes_match_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("native nested proxy prototypes", &expected);
    assert_success("rust nested proxy prototypes", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
fn outer_trap_validation_runs_over_a_proxy_target() {
    // Recorded from the pinned native shell.
    for (source, expected) in [
        (
            r#"
        var proto = {p:1};
        var inner = new Proxy(Object.create(proto), { getPrototypeOf(t) { return Object.getPrototypeOf(t); } });
        var outer = new Proxy(inner, { getPrototypeOf(t) { return Object.getPrototypeOf(t); } });
        print(show(Object.getPrototypeOf(outer)));
        "#,
            "{\"p\":1}\n",
        ),
        (
            r#"
        var proto = {p:1};
        var inner = new Proxy(Object.create(proto), { getPrototypeOf(t) { return Object.getPrototypeOf(t); } });
        var outer = new Proxy(inner, { getPrototypeOf(t) { return Object.getPrototypeOf(t); } });
        print(show(Reflect.getPrototypeOf(outer)));
        "#,
            "{\"p\":1}\n",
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
