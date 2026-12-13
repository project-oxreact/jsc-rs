// SPDX-License-Identifier: BSD-3-Clause
//! `Array.isArray` through proxies. The operation follows proxy targets to
//! the underlying array or ordinary object without consulting a handler or
//! any trap. A revoked proxy in the chain reports the native callee-named
//! TypeError, and a deep chain is walked iteratively within the proxy budget.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

const SCRIPT: &str = r#"
function show(label, f) { try { print(label + ":" + String(f())); } catch (e) { print(label + ":" + e.name + "|" + e.message); } }
function arrayLoop(make) {
    let trapCalled = false;
    let handler = new Proxy({}, { get() { trapCalled = true; return undefined; } });
    let proxy = new Proxy(make(), handler);
    let result = true;
    for (let i = 0; i < 64; i++)
        result = result && Array.isArray(proxy) === true;
    return result + "," + trapCalled;
}
show("array-target", function () { return arrayLoop(function () { return [1]; }); });
show("object-target", function () { return arrayLoop(function () { return {}; }); });

show("plain", function () {
    let hits = [];
    let handler = {
        get() { hits.push("get"); return undefined; },
        getPrototypeOf() { hits.push("proto"); return null; },
        has() { hits.push("has"); return false; },
        ownKeys() { hits.push("keys"); return []; },
        getOwnPropertyDescriptor() { hits.push("desc"); return undefined; }
    };
    let proxy = new Proxy([1], handler);
    let ok = true;
    for (let i = 0; i < 64; i++)
        ok = ok && Array.isArray(proxy) === true;
    return ok + "," + hits.length;
});

show("revoked", function () {
    let r = Proxy.revocable([1], {});
    r.revoke();
    return Array.isArray(r.proxy);
});
show("revoked-nested", function () {
    let r = Proxy.revocable([1], {});
    let outer = new Proxy(r.proxy, {});
    r.revoke();
    return Array.isArray(outer);
});
show("revoked-middle", function () {
    let inner = [1];
    let r = Proxy.revocable(inner, {});
    let outer = new Proxy(r.proxy, {});
    let top = new Proxy(outer, {});
    r.revoke();
    return Array.isArray(top);
});
show("revoked-alias", function () {
    let f = Array.isArray;
    let r = Proxy.revocable([1], {});
    r.revoke();
    return f(r.proxy);
});
show("revoked-reflect", function () {
    let r = Proxy.revocable([1], {});
    r.revoke();
    return Reflect.apply(Array.isArray, null, [r.proxy]);
});

show("deep-array", function () {
    let value = [1];
    for (let i = 0; i < 1024; i++)
        value = new Proxy(value, {});
    return Array.isArray(value);
});
show("deep-object", function () {
    let value = {};
    for (let i = 0; i < 1024; i++)
        value = new Proxy(value, {});
    return Array.isArray(value);
});
show("deep-budget", function () {
    let value = [1];
    for (let i = 0; i < 256; i++)
        value = new Proxy(value, {});
    let ok = true;
    for (let i = 0; i < 256; i++)
        ok = ok && Array.isArray(value) === true;
    return ok;
});

let handler = new Proxy({}, { get() { throw new SyntaxError("handler trap"); } });
let proxy = new Proxy([1], handler);
show("handler-proxy", function () { return Array.isArray(proxy); });
show("handler-proxy-after", function () { return Array.isArray(proxy) + "," + Array.isArray(new Proxy({}, handler)); });
"#;

const EXPECTED: &str = "\
array-target:true,false
object-target:false,false
plain:true,0
revoked:TypeError|Array.isArray cannot be called on a Proxy that has been revoked
revoked-nested:TypeError|Array.isArray cannot be called on a Proxy that has been revoked
revoked-middle:TypeError|Array.isArray cannot be called on a Proxy that has been revoked
revoked-alias:TypeError|Array.isArray cannot be called on a Proxy that has been revoked
revoked-reflect:TypeError|Array.isArray cannot be called on a Proxy that has been revoked
deep-array:true
deep-object:false
deep-budget:true
handler-proxy:true
handler-proxy-after:true,false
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
        .expect("run array isArray shell")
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
fn proxied_array_is_array_follows_chains_without_traps() {
    let output = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("rust proxy Array.isArray", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn proxied_array_is_array_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("native proxy Array.isArray", &expected);
    assert_success("rust proxy Array.isArray", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn upstream_array_is_array_proxy_effects_matches_native() {
    let path = PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"))
        .join("JSTests/stress/array-is-array-proxy-effects.js");
    assert!(path.is_file(), "missing {}", path.display());
    let text = std::fs::read_to_string(&path).expect("read pinned array isArray test");
    let source = format!("var testLoopCount = 64;\n{text}");
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), &source);
    let actual = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, &source);
    assert_success("native pinned array isArray", &expected);
    assert_success("rust pinned array isArray", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
