// SPDX-License-Identifier: BSD-3-Clause
//! `in`, `delete` and their `Reflect` forms through nested proxies. A missing
//! has or deleteProperty trap forwards to the target, including another proxy,
//! with native revocation order and trap/target invariant checks.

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
var inner = new Proxy({x:1}, {
    has(t,k) { log.push("ih:"+k); return k in t; },
    deleteProperty(t,k) { log.push("id:"+k); return delete t[k]; }
});
var outer = new Proxy(inner, {});
show("in", function () { log=[]; return ("x" in outer) + "|" + ("y" in outer) + "|" + log.join(","); });
show("delete", function () { log=[]; return (delete outer.x) + "|" + log.join(","); });
show("reflect-has", function () { log=[]; return Reflect.has(outer,"x") + "|" + Reflect.has(outer,"y") + "|" + log.join(","); });
show("reflect-delete", function () { log=[]; return Reflect.deleteProperty(outer,"y") + "|" + log.join(","); });
show("two-level", function () { log=[]; var mid=new Proxy(inner,{}); var top=new Proxy(mid,{}); return ("x" in top) + "|" + (delete top.x) + "|" + log.join(","); });
var target = {};
Object.defineProperty(target, "x", { value: 1, configurable: false, writable: false, enumerable: true });
var guarded = new Proxy(target, { has(t,k) { log.push("ih"); return false; }, deleteProperty(t,k) { log.push("id"); return true; } });
var guardedOuter = new Proxy(guarded, {});
show("has-invariant", function () { log=[]; try { return ("x" in guardedOuter) + "|" + log.join(","); } catch (e) { return e.name + "|" + e.message + "|" + log.join(","); } });
show("delete-invariant", function () { log=[]; try { return (delete guardedOuter.x) + "|" + log.join(","); } catch (e) { return e.name + "|" + e.message + "|" + log.join(","); } });
var plainInner = new Proxy(target, {});
var plainOuter = new Proxy(plainInner, {});
show("delete-missing-nonconfig", function () { try { return String(delete plainOuter.x); } catch (e) { return e.name + "|" + e.message; } });
show("has-missing-nonconfig", function () { return ("x" in plainOuter) + "|" + ("y" in plainOuter); });
var r1 = Proxy.revocable({x:1}, {});
var o1 = new Proxy(r1.proxy, {});
r1.revoke();
show("inner-revoked-has", function () { return "x" in o1; });
show("inner-revoked-delete", function () { return delete o1.x; });
show("inner-revoked-reflect-has", function () { return Reflect.has(o1,"x"); });
show("inner-revoked-reflect-delete", function () { return Reflect.deleteProperty(o1,"x"); });
var r2 = Proxy.revocable({x:1}, {});
var o2 = r2.proxy;
r2.revoke();
show("outer-revoked-has", function () { return "x" in o2; });
show("outer-revoked-delete", function () { return delete o2.x; });
var midTarget = {y:2};
var innerTrap = new Proxy(midTarget, { has(t,k) { log.push("inner"); return true; } });
var r3 = Proxy.revocable(innerTrap, {});
var top = new Proxy(r3.proxy, {});
r3.revoke();
show("middle-revoked-has", function () { log=[]; try { return ("y" in top) + "|" + log.join(","); } catch (e) { return e.name + "|" + e.message + "|" + log.join(","); } });
var innerTrap2 = new Proxy(midTarget, { deleteProperty(t,k) { log.push("inner"); return true; } });
var r4 = Proxy.revocable(innerTrap2, {});
var top2 = new Proxy(r4.proxy, {});
r4.revoke();
show("middle-revoked-delete", function () { log=[]; try { return (delete top2.y) + "|" + log.join(","); } catch (e) { return e.name + "|" + e.message + "|" + log.join(","); } });
show("deep", function () {
    log = [];
    var deepTarget = new Proxy({x:1,y:2}, {
        has(t,k) { log.push("h:"+k); return k in t; },
        deleteProperty(t,k) { log.push("d:"+k); delete t[k]; return true; }
    });
    var top = deepTarget;
    for (let i = 0; i < 128; i++) top = new Proxy(top, {});
    var hasX = "x" in top;
    var delY = delete top.y;
    var hasY = Reflect.has(top, "y");
    return [hasX, delY, hasY, log.join(",")].join("|");
});
"#;

const EXPECTED: &str = "\
in:true|false|ih:x,ih:y
delete:true|id:x
reflect-has:false|false|ih:x,ih:y
reflect-delete:true|id:y
two-level:false|true|ih:x,id:x
has-invariant:TypeError|Proxy 'has' must return 'true' for non-configurable properties|ih
delete-invariant:TypeError|Proxy handler's 'deleteProperty' method should return false when the target's property is not configurable|id
delete-missing-nonconfig:false
has-missing-nonconfig:true|false
inner-revoked-has:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
inner-revoked-delete:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
inner-revoked-reflect-has:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
inner-revoked-reflect-delete:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
outer-revoked-has:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
outer-revoked-delete:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
middle-revoked-has:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it|
middle-revoked-delete:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it|
deep:true|true|false|h:x,d:y,h:y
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
        .expect("run nested proxy query shell")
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
fn nested_proxy_has_and_delete_forward_bounded() {
    let output = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("rust nested proxy queries", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn nested_proxy_has_and_delete_match_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("native nested proxy queries", &expected);
    assert_success("rust nested proxy queries", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
