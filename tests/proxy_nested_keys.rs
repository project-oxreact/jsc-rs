// SPDX-License-Identifier: BSD-3-Clause
//! Own-key enumeration through nested proxies. An absent intermediate
//! `ownKeys` trap forwards to the inner trap, preserving string/symbol
//! filtering, revocation order and own-key invariants. Outer-trap validation
//! that would need a nested key lookup runs the target's own trap.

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
var sym = Symbol("s");
var inner = new Proxy({x:1,y:2,[sym]:3}, { ownKeys(t){ log.push("ik"); return Reflect.ownKeys(t); } });
var outer = new Proxy(inner,{});
show("keys", function(){ log=[]; return Object.keys(outer).join(",")+"|"+log.join(","); });
show("names", function(){ log=[]; return Object.getOwnPropertyNames(outer).join(",")+"|"+log.join(","); });
show("symbols", function(){ log=[]; return Object.getOwnPropertySymbols(outer).length+"|"+log.join(","); });
show("reflect", function(){ log=[]; return Reflect.ownKeys(outer).map(String).join(",")+"|"+log.join(","); });
show("two-level", function(){ log=[]; var mid=new Proxy(inner,{}); var top=new Proxy(mid,{}); return Reflect.ownKeys(top).map(String).join(",")+"|"+log.join(","); });
show("no-trap", function(){ var p=new Proxy({a:1},{}); var o=new Proxy(p,{}); return Reflect.ownKeys(o).join(","); });
show("inner-revoked", function(){ var r=Proxy.revocable({x:1},{}); var o=new Proxy(r.proxy,{}); r.revoke(); return Reflect.ownKeys(o).join(","); });
show("outer-revoked", function(){ var r=Proxy.revocable({x:1},{}); var o=r.proxy; r.revoke(); return Reflect.ownKeys(o).join(","); });
var target={};
Object.defineProperty(target,"z",{value:1,configurable:false,enumerable:true});
var missing=new Proxy(target,{ ownKeys(t){ log.push("m"); return []; } });
var missingOuter=new Proxy(missing,{});
show("missing-nonconfig", function(){ log=[]; try { return Reflect.ownKeys(missingOuter).join(",")+"|"+log.join(","); } catch(e){ return e.name+"|"+e.message+"|"+log.join(","); } });
var extra=new Proxy({}, { ownKeys(t){ log.push("e"); return ["a"]; } });
var extraOuter=new Proxy(extra,{});
show("extra", function(){ log=[]; try { return Reflect.ownKeys(extraOuter).join(",")+"|"+log.join(","); } catch(e){ return e.name+"|"+e.message+"|"+log.join(","); } });
show("deep", function(){ log=[]; var deep=new Proxy({x:1,y:2},{ ownKeys(t){ log.push("ok"); return Reflect.ownKeys(t); } }); var top=deep; for (let i=0;i<128;i++) top=new Proxy(top,{}); return Reflect.ownKeys(top).join(",")+"|"+log.join(","); });
"#;

const EXPECTED: &str = "\
keys:x,y|ik
names:x,y|ik
symbols:1|ik
reflect:x,y,Symbol(s)|ik
two-level:x,y,Symbol(s)|ik
no-trap:a
inner-revoked:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
outer-revoked:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
missing-nonconfig:TypeError|Proxy object's 'target' has the non-configurable property 'z' that was not in the result from the 'ownKeys' trap|m
extra:a|e
deep:x,y|ok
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
        .expect("run nested keys shell")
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
fn nested_proxy_own_keys_forward_to_inner_traps() {
    let output = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("rust nested proxy keys", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn nested_proxy_own_keys_match_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("native nested proxy keys", &expected);
    assert_success("rust nested proxy keys", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
fn outer_trap_validation_runs_over_a_proxy_target() {
    // Recorded from the pinned native shell.
    for (source, expected) in [
        (
            r#"
        var inner = new Proxy({x:1}, { ownKeys(t) { return Reflect.ownKeys(t); } });
        var outer = new Proxy(inner, { ownKeys(t) { return Reflect.ownKeys(t); } });
        print(show(Object.keys(outer)));
        "#,
            "[\"x\"]\n",
        ),
        (
            r#"
        var inner = new Proxy({x:1}, { ownKeys(t) { return Reflect.ownKeys(t); } });
        var outer = new Proxy(inner, { ownKeys(t) { return Reflect.ownKeys(t); } });
        print(show(Reflect.ownKeys(outer)));
        "#,
            "[\"x\"]\n",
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
