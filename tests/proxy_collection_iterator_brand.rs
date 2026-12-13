// SPDX-License-Identifier: BSD-3-Clause
//! Proxy targets that are Map and Set iterators. WebKit keeps the iterator
//! cursor in an internal slot with the real Map or Set brand: ordinary
//! properties forward through the proxy, while `next` still rejects a proxy
//! receiver with the brand of the iterator prototype that owns it.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

const SCRIPT: &str = r#"
function show(label, f) { try { print(label + ":" + String(f())); } catch (e) { print(label + ":" + e.name + "|" + e.message); } }
var MAP_BRAND = "%MapIteratorPrototype%.next requires that |this| be a Map Iterator instance";
var SET_BRAND = "%SetIteratorPrototype%.next requires that |this| be a Set Iterator instance";
var leaked = [];
function note(key) {
    if (typeof key === "string" && key.indexOf("PrivateSymbol") === 0)
        leaked.push(key);
}
function brandLoop(make, message) {
    var seen = false;
    var keys = [];
    var proxy = new Proxy(make(), {
        get(target, key, receiver) {
            note(key);
            keys.push(typeof key === "string" ? key : "symbol");
            if (typeof key === "string" && key.indexOf("PrivateSymbol") === 0)
                seen = true;
            return target[key];
        }
    });
    for (let i = 0; i < 16; i++) {
        let threw = false;
        try { proxy.next(); }
        catch (e) { threw = e.message === message; }
        if (!threw) throw new Error("iterator proxy accepted the proxy receiver");
    }
    return seen + "," + leaked.length + "," + keys.length + "," + keys[0];
}

show("map-keys", function () { return brandLoop(function () { return new Map([[1, "a"]]).keys(); }, MAP_BRAND); });
show("map-values", function () { return brandLoop(function () { return new Map([[1, "a"]]).values(); }, MAP_BRAND); });
show("map-entries", function () { return brandLoop(function () { return new Map([[1, "a"]]).entries(); }, MAP_BRAND); });
show("set-values", function () { return brandLoop(function () { return new Set([1]).values(); }, SET_BRAND); });
show("set-keys", function () { return brandLoop(function () { return new Set([1]).keys(); }, SET_BRAND); });
show("set-entries", function () { return brandLoop(function () { return new Set([1]).entries(); }, SET_BRAND); });

var mapReal = new Map([[1, "a"], [2, "b"]]).entries();
var mapProxy = new Proxy(mapReal, {});
show("map-real", function () { return mapProxy.next.call(mapReal).value.join(","); });
show("map-reflect", function () { return Reflect.apply(mapProxy.next, mapReal, []).value.join(","); });
show("map-exhausted", function () { var r = mapProxy.next.call(mapReal); return r.done + "," + String(r.value); });

var setReal = new Set([7]).values();
var setProxy = new Proxy(setReal, {});
show("set-real", function () { return setProxy.next.call(setReal).value; });
show("set-reflect", function () { return Reflect.apply(setProxy.next, setReal, []).value; });

show("map-proxy-on-set", function () { var p = new Proxy(new Set([1]).values(), {}); return p.next(); });
show("set-proxy-on-map", function () { var p = new Proxy(new Map().keys(), {}); return p.next(); });
show("map-next-on-set-real", function () { var next = Object.getPrototypeOf(new Map().keys()).next; return next.call(new Set([1]).values()); });
show("set-next-on-map-real", function () { var next = Object.getPrototypeOf(new Set().values()).next; return next.call(new Map().keys()); });

var keys = [];
var entriesReal = new Map([[3, "c"]]).entries();
var entriesProxy = new Proxy(entriesReal, {
    get(target, key, receiver) {
        note(key);
        keys.push(typeof key === "string" ? key : "symbol");
        return target[key];
    }
});
show("get-next", function () { return typeof entriesProxy.next; });
show("get-keys", function () { return keys.join(","); });
show("proxy-brand", function () { return entriesProxy.next(); });
show("in-next", function () { return "next" in entriesProxy; });
show("proto", function () { return Object.getPrototypeOf(entriesProxy) === Object.getPrototypeOf(entriesReal); });
show("names", function () { var p = new Proxy(new Set([1]).values(), {}); return Object.getOwnPropertyNames(p).join(","); });
show("symbols", function () { var p = new Proxy(new Set([1]).values(), {}); return Object.getOwnPropertySymbols(p).length; });
show("descriptor", function () { var p = new Proxy(new Set([1]).values(), {}); return String(Object.getOwnPropertyDescriptor(p, "next")); });
show("set-prop", function () { var p = new Proxy(new Set([1]).values(), {}); p.foo = 7; return p.foo; });
show("define-prop", function () { var p = new Proxy(new Set([1]).values(), {}); Object.defineProperty(p, "x", { value: 8 }); return p.x; });
show("delete-prop", function () { var p = new Proxy(new Set([1]).values(), {}); p.foo = 1; return delete p.foo; });
show("extensible", function () { var p = new Proxy(new Set([1]).values(), {}); Object.preventExtensions(p); return Object.isExtensible(p); });
show("set-proto", function () { var p = new Proxy(new Set([1]).values(), {}); var np = { tag: 1 }; Object.setPrototypeOf(p, np); return Object.getPrototypeOf(p) === np; });

var nestedMap = new Proxy(new Proxy(new Map([[5, "e"]]).values(), {}), {});
show("nested-brand", function () { return nestedMap.next(); });
var nestedReal = new Map([[6, "f"]]).keys();
var nestedProxy = new Proxy(new Proxy(nestedReal, {}), {});
show("nested-real", function () { return nestedProxy.next.call(nestedReal).value; });

var revokedGet = Proxy.revocable(new Map().keys(), {});
revokedGet.revoke();
show("revoked-get", function () { return revokedGet.proxy.next; });
var revokedCall = Proxy.revocable(new Set().values(), {});
revokedCall.revoke();
show("revoked-call", function () { return revokedCall.proxy.next(); });
show("total-leaks", function () { return leaked.length + "," + leaked.join("|"); });
"#;

const EXPECTED: &str = "\
map-keys:false,0,16,next
map-values:false,0,16,next
map-entries:false,0,16,next
set-values:false,0,16,next
set-keys:false,0,16,next
set-entries:false,0,16,next
map-real:1,a
map-reflect:2,b
map-exhausted:true,undefined
set-real:7
set-reflect:undefined
map-proxy-on-set:TypeError|%SetIteratorPrototype%.next requires that |this| be a Set Iterator instance
set-proxy-on-map:TypeError|%MapIteratorPrototype%.next requires that |this| be a Map Iterator instance
map-next-on-set-real:TypeError|%MapIteratorPrototype%.next requires that |this| be a Map Iterator instance
set-next-on-map-real:TypeError|%SetIteratorPrototype%.next requires that |this| be a Set Iterator instance
get-next:function
get-keys:next
proxy-brand:TypeError|%MapIteratorPrototype%.next requires that |this| be a Map Iterator instance
in-next:true
proto:true
names:
symbols:0
descriptor:undefined
set-prop:7
define-prop:8
delete-prop:true
extensible:false
set-proto:true
nested-brand:TypeError|%MapIteratorPrototype%.next requires that |this| be a Map Iterator instance
nested-real:6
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
        .expect("run collection iterator shell")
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
fn proxied_map_and_set_iterators_keep_their_real_brands() {
    let output = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("rust proxy collection iterator brand", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn proxied_map_and_set_iterators_match_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("native proxy collection iterator brand", &expected);
    assert_success("rust proxy collection iterator brand", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
