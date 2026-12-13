// SPDX-License-Identifier: BSD-3-Clause
//! Callable proxies used as property accessors: receiver and argument
//! forwarding through apply traps, setter accessors and nested proxy chains.
//! The fixed script runs bounded and the ignored test compares it with the
//! native shell.

use jsc_rs::compiler::compile;
use jsc_rs::interpreter::Error;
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
var obj = {};
var getter = new Proxy(function () { log.push("target"); return "got"; }, {
    apply(target, thisArg, args) {
        log.push("apply:" + (thisArg === obj) + ":" + args.length);
        return target(...args);
    }
});
Object.prototype.__defineGetter__("getterKey", getter);
show("getter", function () { return obj.getterKey + "|" + log.join(","); });
delete Object.prototype.getterKey;
log = [];
var setter = new Proxy(function (value) { log.push("set:" + value); }, {
    apply(target, thisArg, args) {
        log.push("setter:" + (thisArg === obj) + ":" + args.length + ":" + args[0]);
        return target(...args);
    }
});
Object.prototype.__defineSetter__("setterKey", setter);
show("setter", function () { obj.setterKey = 7; return log.join(","); });
delete Object.prototype.setterKey;
log = [];
var target = function (value) { log.push("target:" + value); return "got"; };
var inner = new Proxy(target, {
    apply(t, th, a) {
        log.push("inner:" + (th === obj) + ":" + a.length);
        return Reflect.apply(t, th, a);
    }
});
var outer = new Proxy(inner, {
    apply(t, th, a) {
        log.push("outer:" + (th === obj) + ":" + a.length);
        return Reflect.apply(t, th, a);
    }
});
Object.prototype.__defineGetter__("nestedKey", outer);
show("nested-getter", function () { return obj.nestedKey + "|" + log.join(","); });
delete Object.prototype.nestedKey;
log = [];
var setterTarget = function (value) { log.push("starget:" + value); };
var setterInner = new Proxy(setterTarget, {
    apply(t, th, a) {
        log.push("sinner:" + (th === obj) + ":" + a.length + ":" + a[0]);
        return Reflect.apply(t, th, a);
    }
});
var setterOuter = new Proxy(setterInner, {
    apply(t, th, a) {
        log.push("souter:" + (th === obj) + ":" + a.length + ":" + a[0]);
        return Reflect.apply(t, th, a);
    }
});
Object.prototype.__defineSetter__("nestedSetterKey", setterOuter);
show("nested-setter", function () { obj.nestedSetterKey = 9; return log.join(","); });
delete Object.prototype.nestedSetterKey;
log = [];
var applyProxy = new Proxy(function (t, th, a) {
    log.push("applyProxyTarget");
    return Reflect.apply(t, th, a);
}, {
    apply(t, th, a) {
        log.push("applyProxyTrap:" + a.length);
        return Reflect.apply(t, th, a);
    }
});
var callProxy = new Proxy(function (x) { log.push("target:" + x); return x + 1; }, {
    apply: applyProxy
});
show("apply-trap-proxy", function () { return callProxy(4) + "|" + log.join(","); });
log = [];
var getProxy = new Proxy(function (t, key, receiver) {
    log.push("getProxyTarget:" + key);
    return t[key];
}, {
    apply(t, th, a) {
        log.push("getProxyTrap:" + a.length);
        return Reflect.apply(t, th, a);
    }
});
var objProxy = new Proxy({ x: 9 }, { get: getProxy });
show("get-trap-proxy", function () { return objProxy.x + "|" + log.join(","); });
"#;

const EXPECTED: &str = "\
getter:got|apply:true:0,target
setter:setter:true:1:7,set:7
nested-getter:got|outer:true:0,inner:true:0,target:undefined
nested-setter:souter:true:1:9,sinner:true:1:9,starget:9
apply-trap-proxy:5|applyProxyTrap:3,applyProxyTarget,target:4
get-trap-proxy:9|getProxyTrap:3,getProxyTarget:x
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
        .expect("run proxy accessor shell")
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
fn accessor_proxy_chains_preserve_receiver_and_arguments() {
    let output = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("rust proxy accessors", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn accessor_proxy_chains_match_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("native proxy accessors", &expected);
    assert_success("rust proxy accessors", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
fn a_nested_accessor_chain_uses_the_instruction_budget() {
    let source = r#"
        let log = [];
        let target = function () { return 1; };
        for (let i = 0; i < 12; i++)
            target = new Proxy(target, {
                apply(t, th, a) { log.push(i); return Reflect.apply(t, th, a); }
            });
        Object.prototype.__defineGetter__("k", target);
        let obj = {};
        let result = obj.k;
        delete Object.prototype.k;
        result + "|" + log.length
    "#;
    let script = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    assert!(matches!(
        script.execute_value(100),
        Err(Error::BudgetExceeded(_))
    ));
    let value = script.execute_value(10_000).unwrap();
    assert_eq!(value.to_string(), "1|12");
}
