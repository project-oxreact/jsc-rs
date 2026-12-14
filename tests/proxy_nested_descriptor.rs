// SPDX-License-Identifier: BSD-3-Clause
//! `Object.getOwnPropertyDescriptor` and `Reflect.getOwnPropertyDescriptor`
//! through nested proxies. An absent intermediate trap forwards to the inner
//! `getOwnPropertyDescriptor` trap, while validation and revocation errors are
//! preserved. Cases that would need a suspended descriptor lookup during outer
//! trap validation run the target's own traps.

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
var inner=new Proxy({x:1}, { getOwnPropertyDescriptor(t,k){ log.push("ig:"+k); return Object.getOwnPropertyDescriptor(t,k); } });
var outer=new Proxy(inner,{});
show("gopd", function(){ log=[]; var d=Object.getOwnPropertyDescriptor(outer,"x"); return [d.value,d.writable,d.enumerable,d.configurable,log.join(",")].join("|"); });
show("rgopd", function(){ log=[]; var d=Reflect.getOwnPropertyDescriptor(outer,"x"); return [d.value,d.configurable,log.join(",")].join("|"); });
show("two-level", function(){ log=[]; var mid=new Proxy(inner,{}); var top=new Proxy(mid,{}); var d=Object.getOwnPropertyDescriptor(top,"x"); return [d.value,log.join(",")].join("|"); });
show("missing", function(){ return String(Object.getOwnPropertyDescriptor(outer,"y")); });
var target={};
Object.defineProperty(target,"z",{value:3,configurable:false,enumerable:true,writable:false});
var bad=new Proxy(target,{ getOwnPropertyDescriptor(t,k){ log.push("bad"); return {value:3,configurable:true,writable:true,enumerable:true}; } });
var badOuter=new Proxy(bad,{});
show("invariant", function(){ log=[]; try { return String(Object.getOwnPropertyDescriptor(badOuter,"z"))+"|"+log.join(","); } catch(e){ return e.name+"|"+e.message+"|"+log.join(","); } });
var undef=new Proxy(target,{ getOwnPropertyDescriptor(t,k){ log.push("undef"); return undefined; } });
var undefOuter=new Proxy(undef,{});
show("invariant-undef", function(){ log=[]; try { return String(Object.getOwnPropertyDescriptor(undefOuter,"z"))+"|"+log.join(","); } catch(e){ return e.name+"|"+e.message+"|"+log.join(","); } });
var r=Proxy.revocable({x:1},{}); var o=new Proxy(r.proxy,{}); r.revoke();
show("inner-revoked", function(){ return Object.getOwnPropertyDescriptor(o,"x"); });
show("inner-revoked-reflect", function(){ return Reflect.getOwnPropertyDescriptor(o,"x"); });
var r2=Proxy.revocable({x:1},{}); var o2=r2.proxy; r2.revoke();
show("outer-revoked", function(){ return Object.getOwnPropertyDescriptor(o2,"x"); });
show("deep", function(){
    log=[];
    var innerTrap=new Proxy({x:1},{ getOwnPropertyDescriptor(t,k){ log.push("gopd:"+k); return Object.getOwnPropertyDescriptor(t,k); } });
    var top=innerTrap;
    for (let i=0;i<128;i++) top=new Proxy(top,{});
    var d=Object.getOwnPropertyDescriptor(top,"x");
    return [d.value,d.configurable,log.join(",")].join("|");
});
"#;

const EXPECTED: &str = "\
gopd:1|true|true|true|ig:x
rgopd:1|true|ig:x
two-level:1|ig:x
missing:undefined
invariant:TypeError|Result from 'getOwnPropertyDescriptor' fails the IsCompatiblePropertyDescriptor test|bad
invariant-undef:TypeError|When the result of 'getOwnPropertyDescriptor' is undefined the target must be configurable|undef
inner-revoked:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
inner-revoked-reflect:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
outer-revoked:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
deep:1|true|gopd:x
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
        .expect("run nested descriptor shell")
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
fn nested_proxy_descriptors_forward_to_inner_traps() {
    let output = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("rust nested proxy descriptors", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn nested_proxy_descriptors_match_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("native nested proxy descriptors", &expected);
    assert_success("rust nested proxy descriptors", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
fn outer_trap_validation_runs_over_a_proxy_target() {
    // Recorded from the pinned native shell.
    for (source, expected) in [
        (
            r#"
        var inner = new Proxy({x:1}, { getOwnPropertyDescriptor(t,k) { return Object.getOwnPropertyDescriptor(t,k); } });
        var outer = new Proxy(inner, { getOwnPropertyDescriptor(t,k) { return {value:9,configurable:true,enumerable:true,writable:true}; } });
        print(show(Object.getOwnPropertyDescriptor(outer, "x")));
        "#,
            "{\"value\":9,\"writable\":true,\"enumerable\":true,\"configurable\":true}\n",
        ),
        (
            r#"
        var inner = new Proxy({x:1}, { getOwnPropertyDescriptor(t,k) { return Object.getOwnPropertyDescriptor(t,k); } });
        var outer = new Proxy(inner, { getOwnPropertyDescriptor(t,k) { return {value:9,configurable:true,enumerable:true,writable:true}; } });
        print(show(Reflect.getOwnPropertyDescriptor(outer, "x")));
        "#,
            "{\"value\":9,\"writable\":true,\"enumerable\":true,\"configurable\":true}\n",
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
