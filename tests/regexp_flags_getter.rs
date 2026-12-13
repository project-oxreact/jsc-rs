// SPDX-License-Identifier: BSD-3-Clause

//! `RegExp.prototype.flags` getter: the generic receiver algorithm, its
//! property-read order, script getters, exceptions, symbol and primitive
//! receivers, proxies, and the direct `.flags` access on script receivers.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

const SCRIPT: &str = r#"
function show(label, fn) {
    try { print(label + ":" + JSON.stringify(fn())); }
    catch (e) { print(label + ":" + e.name + ":" + JSON.stringify(e.message)); }
}
const flagsGet = Object.getOwnPropertyDescriptor(RegExp.prototype, "flags").get;
show("regex", () => /a/gimsy.flags);
show("indirect", () => {
    let reads = 0;
    let o = { get global() { ++reads; return true; } };
    return [flagsGet.bind(o)(), Reflect.apply(flagsGet, o, []), reads];
});
show("orderCall", () => {
    let log = [];
    let o = {};
    for (let name of ["hasIndices", "global", "ignoreCase", "multiline", "dotAll",
                      "unicode", "unicodeSets", "sticky"]) {
        Object.defineProperty(o, name, { get() { log.push(name); return name === "global" || name === "sticky"; } });
    }
    return [flagsGet.call(o), log.join(",")];
});
show("partialThrowCall", () => {
    let log = [];
    let o = {
        get hasIndices() { log.push("hasIndices"); return true; },
        get global() { log.push("global"); throw new RangeError("global"); },
        get ignoreCase() { log.push("ignoreCase"); return true; }
    };
    try { flagsGet.call(o); } catch (e) {}
    return log.join(",");
});
show("primitive", () => flagsGet.call(1));
show("null", () => flagsGet.call(null));
show("undefined", () => flagsGet.call());
show("symbol", () => flagsGet.call(Symbol()));
show("plain", () => flagsGet.call({}));
show("truthy", () => flagsGet.call({
    hasIndices: 1, global: "", ignoreCase: {}, multiline: 0,
    dotAll: null, unicode: NaN, unicodeSets: [], sticky: true
}));
show("proxyTrap", () => {
    let log = [];
    let p = new Proxy({}, {
        get(t, key) {
            log.push(String(key));
            return key === "global" || key === "sticky";
        }
    });
    return [flagsGet.call(p), log.join(",")];
});
show("proxyForward", () => {
    let log = [];
    let target = {};
    for (let name of ["hasIndices", "global", "ignoreCase", "multiline", "dotAll",
                      "unicode", "unicodeSets", "sticky"]) {
        Object.defineProperty(target, name, { get() { log.push(name); return name === "global"; } });
    }
    let p = new Proxy(target, {
        get(t, key, receiver) {
            log.push("trap:" + String(key));
            return Reflect.get(t, key, receiver);
        }
    });
    return [flagsGet.call(p), log.join(",")];
});
show("proxyThrow", () => flagsGet.call(new Proxy({}, { get() { throw new RangeError("trap"); } })));
show("getterThrow", () => flagsGet.call({ get global() { throw new RangeError("getter"); } }));
show("genericFlagsGetterAll", () => {
    let log = [];
    let o = Object.create(RegExp.prototype);
    for (let name of ["hasIndices", "global", "ignoreCase", "multiline", "dotAll",
                      "unicode", "unicodeSets", "sticky"]) {
        Object.defineProperty(o, name, { get() { log.push(name); return name === "hasIndices" || name === "unicodeSets"; } });
    }
    return [o.flags, log.join(",")];
});
show("genericFlagsGetterPartial", () => {
    let log = [];
    let o = Object.create(RegExp.prototype);
    Object.defineProperty(o, "hasIndices", { get() { log.push("hasIndices"); return true; } });
    try { o.flags; } catch (e) { return [e.name, e.message, log.join(",")]; }
});
show("regexOwnGetters", () => {
    let log = [];
    let r = /a/g;
    for (let name of ["global", "sticky"]) {
        let inherited = Object.getOwnPropertyDescriptor(RegExp.prototype, name);
        Object.defineProperty(r, name, { get() { log.push(name); return inherited.get.call(r); } });
    }
    return [r.flags, log.join(",")];
});
show("plainFlags", () => ({ global: true }).flags);
show("ownFlagsShadow", () => {
    let r = /a/g;
    Object.defineProperty(r, "flags", { value: "zz" });
    return r.flags;
});
show("ownFlagsGetterShadow", () => {
    let log = [];
    let r = /a/g;
    Object.defineProperty(r, "flags", { get() { log.push("flags"); return "zz"; } });
    return [r.flags, log.join(",")];
});
"#;

const EXPECTED: &[&str] = &[
    r#"regex:"gimsy""#,
    r#"indirect:["g","g",2]"#,
    r#"orderCall:["gy","hasIndices,global,ignoreCase,multiline,dotAll,unicode,unicodeSets,sticky"]"#,
    r#"partialThrowCall:"hasIndices,global""#,
    r#"primitive:TypeError:"The RegExp.prototype.flags getter can only be called on an object""#,
    r#"null:TypeError:"The RegExp.prototype.flags getter can only be called on an object""#,
    r#"undefined:TypeError:"The RegExp.prototype.flags getter can only be called on an object""#,
    r#"symbol:TypeError:"The RegExp.prototype.flags getter can only be called on an object""#,
    "plain:\"\"",
    r#"truthy:"divy""#,
    r#"proxyTrap:["gy","hasIndices,global,ignoreCase,multiline,dotAll,unicode,unicodeSets,sticky"]"#,
    r#"proxyForward:["g","trap:hasIndices,hasIndices,trap:global,global,trap:ignoreCase,ignoreCase,trap:multiline,multiline,trap:dotAll,dotAll,trap:unicode,unicode,trap:unicodeSets,unicodeSets,trap:sticky,sticky"]"#,
    r#"proxyThrow:RangeError:"trap""#,
    r#"getterThrow:RangeError:"getter""#,
    r#"genericFlagsGetterAll:["dv","hasIndices,global,ignoreCase,multiline,dotAll,unicode,unicodeSets,sticky"]"#,
    r#"genericFlagsGetterPartial:["TypeError","The RegExp.prototype.global getter can only be called on a RegExp object","hasIndices"]"#,
    r#"regexOwnGetters:["g","global,sticky"]"#,
    r#"plainFlags:undefined"#,
    r#"ownFlagsShadow:"zz""#,
    r#"ownFlagsGetterShadow:["zz","flags"]"#,
];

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
        .expect("run RegExp flags shell")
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
fn flags_getter_matches_the_expected_transcript() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust RegExp flags getter", &output);
    let actual = String::from_utf8(output.stdout).expect("rust stdout is UTF-8");
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn flags_getter_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("native RegExp flags getter", &expected);
    assert_success("rust RegExp flags getter", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn flags_getter_corpus_matches_native() {
    let script = r#"
function show(label, fn) {
    try { print(label + ":" + JSON.stringify(fn())); }
    catch (e) { print(label + ":" + e.name + ":" + JSON.stringify(e.message)); }
}
const flagsGet = Object.getOwnPropertyDescriptor(RegExp.prototype, "flags").get;
const names = ["hasIndices", "global", "ignoreCase", "multiline", "dotAll",
               "unicode", "unicodeSets", "sticky"];
const receivers = [
    function () { return {}; },
    function () { return Object.create(RegExp.prototype); },
    function () { return new Proxy({}, { get(t, key) { return key === "global" || key === "unicodeSets"; } }); },
];
const values = [
    function () { return false; },
    function () { return true; },
    function (name) { return name === "global" || name === "sticky"; },
];
for (let r = 0; r < receivers.length; r++) {
    for (let v = 0; v < values.length; v++) {
        show(r + ":" + v, function () {
            let receiver = receivers[r]();
            if (r !== 2) {
                for (let name of names) {
                    Object.defineProperty(receiver, name, {
                        configurable: true,
                        get() { return values[v](name); }
                    });
                }
            }
            return [flagsGet.call(receiver), receiver.flags];
        });
    }
}
"#;
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), script);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, script);
    assert_success("native flags getter corpus", &expected);
    assert_success("rust flags getter corpus", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
