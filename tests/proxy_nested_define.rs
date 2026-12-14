// SPDX-License-Identifier: BSD-3-Clause
//! `Object.defineProperty` and `Reflect.defineProperty` through nested proxies.
//! An absent intermediate trap forwards to the inner `defineProperty` trap,
//! preserving descriptor read order, Object/Reflect results, revocation and
//! define invariants. Outer-trap validation over a proxy target stays explicit.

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
var inner=new Proxy({}, { defineProperty(t,k,d){ log.push("id:"+k+":"+d.value); return Reflect.defineProperty(t,k,d); } });
var outer=new Proxy(inner,{});
show("object", function(){ log=[]; var r=Object.defineProperty(outer,"x",{value:1,configurable:true,enumerable:true,writable:true}); return [r===outer,outer.x,log.join(",")].join("|"); });
show("reflect", function(){ log=[]; var r=Reflect.defineProperty(outer,"y",{value:2,configurable:true,enumerable:true,writable:true}); return [r,outer.y,log.join(",")].join("|"); });
show("two-level", function(){ log=[]; var mid=new Proxy(inner,{}); var top=new Proxy(mid,{}); var r=Reflect.defineProperty(top,"z",{value:3,configurable:true,enumerable:true,writable:true}); return [r,top.z,log.join(",")].join("|"); });
show("no-trap", function(){ var p=new Proxy({},{}); var o=new Proxy(p,{}); var r=Reflect.defineProperty(o,"a",{value:1,configurable:true}); return [r,o.a].join("|"); });
show("descriptor-order", function(){ log=[]; var d={ get value(){ log.push("value"); return 1; }, get configurable(){ log.push("configurable"); return true; }, get enumerable(){ log.push("enumerable"); return true; }, get writable(){ log.push("writable"); return true; } }; Object.defineProperty(outer,"o",d); return log.join(","); });
var sealed=Object.preventExtensions({});
var bad=new Proxy(sealed,{ defineProperty(t,k,d){ log.push("bad"); return true; } });
var badOuter=new Proxy(bad,{});
show("invariant-new", function(){ log=[]; try { return String(Object.defineProperty(badOuter,"n",{value:1,configurable:true}))+"|"+log.join(","); } catch(e){ return e.name+"|"+e.message+"|"+log.join(","); } });
var t2={}; Object.defineProperty(t2,"n",{value:1,configurable:false,writable:true});
var bad2=new Proxy(t2,{ defineProperty(t,k,d){ log.push("bad2"); return true; } });
var bad2Outer=new Proxy(bad2,{});
show("invariant-nonconfig", function(){ log=[]; try { return Reflect.defineProperty(bad2Outer,"n",{value:2})+"|"+log.join(","); } catch(e){ return e.name+"|"+e.message+"|"+log.join(","); } });
var r=Proxy.revocable({},{}); var o=new Proxy(r.proxy,{}); r.revoke();
show("inner-revoked-object", function(){ return Object.defineProperty(o,"x",{value:1}); });
show("inner-revoked-reflect", function(){ return Reflect.defineProperty(o,"x",{value:1}); });
var r2=Proxy.revocable({},{}); var o2=r2.proxy; r2.revoke();
show("outer-revoked", function(){ return Reflect.defineProperty(o2,"x",{value:1}); });
show("middle-revoked", function(){ var i=new Proxy({},{}); var rr=Proxy.revocable(i,{}); var top=new Proxy(rr.proxy,{}); rr.revoke(); return Reflect.defineProperty(top,"x",{value:1}); });
show("deep-object", function(){ log=[]; var inner=new Proxy({}, { defineProperty(t,k,d){ log.push("id"); return Reflect.defineProperty(t,k,d); } }); var top=inner; for (let i=0;i<1024;i++) top=new Proxy(top,{}); var r=Object.defineProperty(top,"x",{value:1,configurable:true}); return [r===top,top.x,log.join(",")].join("|"); });
show("deep-reflect", function(){ log=[]; var inner=new Proxy({}, { defineProperty(t,k,d){ log.push("id"); return Reflect.defineProperty(t,k,d); } }); var top=inner; for (let i=0;i<1024;i++) top=new Proxy(top,{}); var r=Reflect.defineProperty(top,"y",{value:2,configurable:true}); return [r,top.y,log.join(",")].join("|"); });
"#;

const EXPECTED: &str = "\
object:true|1|id:x:1
reflect:true|2|id:y:2
two-level:true|3|id:z:3
no-trap:true|1
descriptor-order:enumerable,configurable,value,writable,id:o:1
invariant-new:TypeError|Proxy's 'defineProperty' trap returned true even though getOwnPropertyDescriptor of the Proxy's target returned undefined and the target is non-extensible|bad
invariant-nonconfig:true|bad2
inner-revoked-object:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
inner-revoked-reflect:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
outer-revoked:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
middle-revoked:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
deep-object:true|1|id
deep-reflect:true|2|id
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
        .expect("run nested defineProperty shell")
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
fn nested_proxy_define_forwards_to_inner_traps() {
    let output = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("rust nested defineProperty", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn nested_proxy_define_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("native nested defineProperty", &expected);
    assert_success("rust nested defineProperty", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
fn outer_trap_validation_runs_over_a_proxy_target() {
    // Recorded from the pinned native shell.
    for (source, expected) in [
        (
            r#"
        var inner = new Proxy({}, { defineProperty(t,k,d) { return Reflect.defineProperty(t,k,d); } });
        var outer = new Proxy(inner, { defineProperty(t,k,d) { return Reflect.defineProperty(t,k,d); } });
        print(show(Object.defineProperty(outer, "x", {value:1,configurable:true})));
        "#,
            "{}\n",
        ),
        (
            r#"
        var inner = new Proxy({}, { defineProperty(t,k,d) { return Reflect.defineProperty(t,k,d); } });
        var outer = new Proxy(inner, { defineProperty(t,k,d) { return Reflect.defineProperty(t,k,d); } });
        print(show(Reflect.defineProperty(outer, "x", {value:1,configurable:true})));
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
