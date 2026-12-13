// SPDX-License-Identifier: BSD-3-Clause
//! Proxy targets that are array iterators. WebKit's
//! JSTests/stress/proxy-with-private-symbols.js expects a proxy over an array
//! iterator to forward ordinary properties while `next` keeps its brand check:
//! a proxy receiver is rejected before any private iterator state is read, so
//! no internal private-symbol name can reach a handler trap.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

const SCRIPT: &str = r#"
function show(label, f) { try { print(label + ":" + String(f())); } catch (e) { print(label + ":" + e.name + "|" + e.message); } }
var BRAND = "%ArrayIteratorPrototype%.next requires that |this| be an Array Iterator instance";
var leaked = [];
function note(key) {
    if (typeof key === "string" && key.indexOf("PrivateSymbol") === 0)
        leaked.push(key);
}

var arraySeen = false;
var arrayProxy = new Proxy([], {
    get(target, key, receiver) {
        note(key);
        if (key === "PrivateSymbol.arrayIterationKind")
            arraySeen = true;
        return target[key];
    }
});
for (let i = 0; i < 32; i++) {
    let threw = false;
    try { arrayProxy[Symbol.iterator]().next.call(arrayProxy); }
    catch (e) { threw = e.message === BRAND; }
    if (!threw) throw new Error("array target did not reject the proxy receiver");
}
show("array-target", function () { return arraySeen + "," + leaked.length; });

var descriptorSeen = false;
var descriptorProxy = new Proxy([], {
    getOwnPropertyDescriptor(target, key) {
        note(key);
        if (key === "PrivateSymbol.arrayIterationKind")
            descriptorSeen = true;
        return Reflect.getOwnPropertyDescriptor(target, key);
    }
});
for (let i = 0; i < 32; i++) {
    let threw = false;
    try { descriptorProxy[Symbol.iterator]().next.call(descriptorProxy); }
    catch (e) { threw = e.message === BRAND; }
    if (!threw) throw new Error("descriptor target did not reject the proxy receiver");
}
show("descriptor-target", function () { return descriptorSeen + "," + leaked.length; });

var source = [10, 20, 30];
var real = source[Symbol.iterator]();
var keys = [];
var iteratorProxy = new Proxy(real, {
    get(target, key, receiver) {
        note(key);
        keys.push(typeof key === "string" ? key : "symbol");
        return target[key];
    }
});
show("iterator-get", function () { return typeof iteratorProxy.next; });
show("iterator-keys", function () { return keys.join(","); });
show("iterator-brand", function () { return iteratorProxy.next(); });
show("iterator-real", function () { return iteratorProxy.next.call(real).value; });
show("iterator-reflect", function () { return Reflect.apply(iteratorProxy.next, real, []).value; });
show("iterator-proto", function () { return Object.getPrototypeOf(iteratorProxy) === Object.getPrototypeOf(real); });
show("iterator-in", function () { return "next" in iteratorProxy; });
show("iterator-leak", function () { return leaked.length + "," + keys.join(","); });
show("iterator-real-receiver", function () { return real.next.call(iteratorProxy); });

var typed = new Proxy(new Uint8Array([1, 2]).values(), {});
show("typed-brand", function () { return typed.next(); });

var nested = new Proxy(new Proxy([5, 6].values(), {}), {});
show("nested-brand", function () { return nested.next(); });
var nestedReal = [7].values();
var nestedOuter = new Proxy(new Proxy(nestedReal, {}), {});
show("nested-real", function () { return nestedOuter.next.call(nestedReal).value; });

var revocable = Proxy.revocable([1].values(), {});
revocable.revoke();
show("revoked-get", function () { return revocable.proxy.next; });
show("revoked-call", function () { return revocable.proxy.next(); });
show("total-leaks", function () { return leaked.length + "," + leaked.join("|"); });
"#;

const EXPECTED: &str = "\
array-target:false,0
descriptor-target:false,0
iterator-get:function
iterator-keys:next
iterator-brand:TypeError|%ArrayIteratorPrototype%.next requires that |this| be an Array Iterator instance
iterator-real:10
iterator-reflect:20
iterator-proto:true
iterator-in:true
iterator-leak:0,next,next,next,next
iterator-real-receiver:TypeError|%ArrayIteratorPrototype%.next requires that |this| be an Array Iterator instance
typed-brand:TypeError|%ArrayIteratorPrototype%.next requires that |this| be an Array Iterator instance
nested-brand:TypeError|%ArrayIteratorPrototype%.next requires that |this| be an Array Iterator instance
nested-real:7
revoked-get:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
revoked-call:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
total-leaks:0,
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
        .expect("run iterator brand shell")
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
fn proxied_array_iterators_keep_the_next_brand_check() {
    let output = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("rust proxy iterator brand", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn proxied_array_iterators_match_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("native proxy iterator brand", &expected);
    assert_success("rust proxy iterator brand", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
