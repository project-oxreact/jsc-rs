// SPDX-License-Identifier: BSD-3-Clause
//! `Object.isExtensible`, `Reflect.isExtensible`, `Object.preventExtensions`
//! and `Reflect.preventExtensions` through nested proxies. An absent
//! intermediate trap forwards to the inner trap with native invariants,
//! revocation order and a bounded chain. Outer-trap validation that would need
//! a nested extensibility lookup runs the target's own trap.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

const SCRIPT: &str = r#"
function show(label, f) {
    try { print(label + ":" + f()); }
    catch (e) { print(label + ":" + e.name + "|" + e.message); }
}
var log=[];
var inner=new Proxy({}, { isExtensible(t){ log.push("ie"); return Reflect.isExtensible(t); }, preventExtensions(t){ log.push("pe"); return Reflect.preventExtensions(t); } });
var outer=new Proxy(inner,{});
show("isExt-object", function(){ log=[]; return Object.isExtensible(outer)+"|"+log.join(","); });
show("isExt-reflect", function(){ log=[]; return Reflect.isExtensible(outer)+"|"+log.join(","); });
show("prevent-object", function(){ log=[]; var r=Object.preventExtensions(outer); return [r===outer,Object.isExtensible(outer),log.join(",")].join("|"); });
var inner2=new Proxy({}, { isExtensible(t){ log.push("ie2"); return Reflect.isExtensible(t); }, preventExtensions(t){ log.push("pe2"); return Reflect.preventExtensions(t); } });
var outer2=new Proxy(inner2,{});
show("prevent-reflect", function(){ log=[]; var r=Reflect.preventExtensions(outer2); return [r,Reflect.isExtensible(outer2),log.join(",")].join("|"); });
show("two-level", function(){ log=[]; var i=new Proxy({}, { isExtensible(t){ log.push("i"); return true; }, preventExtensions(t){ log.push("p"); return Reflect.preventExtensions(t); } }); var mid=new Proxy(i,{}); var top=new Proxy(mid,{}); var a=Object.isExtensible(top); var b=Object.preventExtensions(top); return [a,b===top,Object.isExtensible(top),log.join(",")].join("|"); });
show("no-trap", function(){ var p=new Proxy({},{}); var o=new Proxy(p,{}); var a=Object.isExtensible(o); var b=Object.preventExtensions(o); return [a,b===o,Object.isExtensible(o)].join("|"); });
var tgt=Object.preventExtensions({});
var bad=new Proxy(tgt,{ isExtensible(t){ log.push("bad"); return true; } });
var badOuter=new Proxy(bad,{});
show("isExt-invariant", function(){ log=[]; try { return Object.isExtensible(badOuter)+"|"+log.join(","); } catch(e){ return e.name+"|"+e.message+"|"+log.join(","); } });
var bad2=new Proxy({}, { preventExtensions(t){ log.push("bad2"); return true; } });
var bad2Outer=new Proxy(bad2,{});
show("prevent-invariant", function(){ log=[]; try { return String(Object.preventExtensions(bad2Outer))+"|"+log.join(","); } catch(e){ return e.name+"|"+e.message+"|"+log.join(","); } });
var r=Proxy.revocable({},{}); var o=new Proxy(r.proxy,{}); r.revoke();
show("inner-revoked-isExt", function(){ return Object.isExtensible(o); });
show("inner-revoked-prevent", function(){ return Reflect.preventExtensions(o); });
var r2=Proxy.revocable({},{}); var o2=r2.proxy; r2.revoke();
show("outer-revoked-isExt", function(){ return Object.isExtensible(o2); });
show("outer-revoked-prevent", function(){ return Reflect.preventExtensions(o2); });
show("middle-revoked", function(){ var i=new Proxy({},{}); var rr=Proxy.revocable(i,{}); var top=new Proxy(rr.proxy,{}); rr.revoke(); return Reflect.isExtensible(top); });
show("deep-isExt", function(){ log=[]; var inner=new Proxy({}, { isExtensible(t){ log.push("ie"); return Reflect.isExtensible(t); } }); var top=inner; for (let i=0;i<1024;i++) top=new Proxy(top,{}); return Object.isExtensible(top)+"|"+log.join(","); });
show("deep-prevent-object", function(){ log=[]; var inner=new Proxy({}, { preventExtensions(t){ log.push("pe"); return Reflect.preventExtensions(t); } }); var top=inner; for (let i=0;i<1024;i++) top=new Proxy(top,{}); var r=Object.preventExtensions(top); return [r===top,Object.isExtensible(top),log.join(",")].join("|"); });
show("deep-prevent-reflect", function(){ log=[]; var inner=new Proxy({}, { preventExtensions(t){ log.push("pe"); return Reflect.preventExtensions(t); } }); var top=inner; for (let i=0;i<1024;i++) top=new Proxy(top,{}); var r=Reflect.preventExtensions(top); return [r,Reflect.isExtensible(top),log.join(",")].join("|"); });
"#;

const EXPECTED: &str = "\
isExt-object:true|ie
isExt-reflect:true|ie
prevent-object:true|false|pe,ie
prevent-reflect:true|false|pe2,ie2
two-level:TypeError|Proxy object's 'isExtensible' trap returned true when the target is non-extensible. It should have returned false
no-trap:true|true|false
isExt-invariant:TypeError|Proxy object's 'isExtensible' trap returned true when the target is non-extensible. It should have returned false|bad
prevent-invariant:TypeError|Proxy's 'preventExtensions' trap returned true even though its target is extensible. It should have returned false|bad2
inner-revoked-isExt:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
inner-revoked-prevent:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
outer-revoked-isExt:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
outer-revoked-prevent:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
middle-revoked:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
deep-isExt:true|ie
deep-prevent-object:true|false|pe
deep-prevent-reflect:true|false|pe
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
        .expect("run nested extensibility shell")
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
fn nested_proxy_extensibility_forwards_to_inner_traps() {
    let output = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("rust nested extensibility", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn nested_proxy_extensibility_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("native nested extensibility", &expected);
    assert_success("rust nested extensibility", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
fn outer_trap_validation_runs_over_a_proxy_target() {
    // Recorded from the pinned native shell.
    for (source, expected) in [
        (
            r#"
        var inner = new Proxy({}, { isExtensible(t) { return true; } });
        var outer = new Proxy(inner, { isExtensible(t) { return true; } });
        print(show(Object.isExtensible(outer)));
        "#,
            "true\n",
        ),
        (
            r#"
        var inner = new Proxy({}, { preventExtensions(t) { return Reflect.preventExtensions(t); } });
        var outer = new Proxy(inner, { preventExtensions(t) { return Reflect.preventExtensions(t); } });
        print(show(Reflect.preventExtensions(outer)));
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
