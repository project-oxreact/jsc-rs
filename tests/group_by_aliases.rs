// SPDX-License-Identifier: BSD-3-Clause

//! `Map.groupBy` and `Object.groupBy` as first-class functions.
//!
//! The compiler lowers both methods into the same builtin frame whether they
//! are called by name or reached through an alias, `call`, `apply`,
//! `Reflect.apply` or `bind`. This covers the grouping behavior that the frame
//! shares with the direct call: callback validation, iterator lookup and
//! closing, callback indices and `this`, and key conversion.
//!
//! Object groups convert the callback result with `ToPropertyKey`. A null or
//! undefined data `Symbol.toPrimitive` is absent to `ToPrimitive`, so the host
//! can still use the ordinary object tag instead of requiring a script hook.
//! An accessor's nullish result, a typed buffer and an arguments object take
//! the string path and then the `Object.prototype.toString` tag, including
//! `Symbol.toStringTag`, as the native virtual fallback does. Callable and
//! invalid hooks keep their script conversion and errors.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use jsc_rs::compiler::compile;
use jsc_rs::interpreter::Error;

const TIMEOUT: &str = "40s";

const SCRIPT: &str = r#"
function show(label, f) { try { print(label + ":" + JSON.stringify(f())); } catch (e) { print(label + ":" + e.name + ":" + e.message); } }
function attempt(f) { try { return f(); } catch (e) { return e.name + ":" + e.message; } }
function keysOf(o) { return Reflect.ownKeys(o).map(function (k) { return typeof k === "symbol" ? "sym:" + k.description : String(k); }); }
function state(m) { return Array.from(m).map(function (e) { return [e[0], e[1]]; }); }
let OG = Object.groupBy, MG = Map.groupBy;
show("mapAlias", function () { return state(MG([1, 2, 3], function (x) { return x % 2; })); });
show("mapCall", function () { return state(MG.call(null, [1, 2, 3], function (x) { return x % 2; })); });
show("mapApply", function () { return state(MG.apply(null, [[1, 2, 3], function (x) { return x % 2; }])); });
show("mapReflect", function () { return state(Reflect.apply(MG, null, [[1, 2, 3], function (x) { return x % 2; }])); });
show("mapBound", function () { return state(MG.bind(null, [1, 2, 3])(function (x) { return x % 2; })); });
show("mapOptional", function () { return state(MG?.call(null, [1, 2, 3], function (x) { return x % 2; })); });
show("objAlias", function () { return keysOf(OG([1, 2, 3], function (x) { return x % 2; })); });
show("objCall", function () { return keysOf(OG.call(null, [1, 2, 3], function (x) { return x % 2; })); });
show("objApply", function () { return keysOf(OG.apply(null, [[1, 2, 3], function (x) { return x % 2; }])); });
show("objReflect", function () { return keysOf(Reflect.apply(OG, null, [[1, 2, 3], function (x) { return x % 2; }])); });
show("objBound", function () { return keysOf(OG.bind(null, [1, 2, 3])(function (x) { return x % 2; })); });
show("badCallback", function () { return attempt(function () { return MG.call(null, [], null); }); });
show("badObjectCallback", function () { return attempt(function () { return OG.call(null, [], {}); }); });
show("nullItems", function () { return attempt(function () { return OG.call(null, null, function () {}); }); });
show("nullItemsFirst", function () { return attempt(function () { return OG.call(null, null, null); }); });
show("notIterable", function () { return attempt(function () { return MG.call(null, {}, function () {}); }); });
show("closeOnCallback", function () {
    let log = [];
    let it = { [Symbol.iterator]: function () { return this; }, next: function () { if (log.length < 1) { log.push("next"); return { done: false, value: 1 }; } return { done: true }; }, return: function () { log.push("return"); return {}; } };
    let result = attempt(function () { return OG.call(null, it, function () { throw new Error("cb"); }); });
    return [result, log];
});
show("closeOnKey", function () {
    let log = [];
    let it = { [Symbol.iterator]: function () { return this; }, next: function () { if (log.length < 1) { log.push("next"); return { done: false, value: 1 }; } return { done: true }; }, return: function () { log.push("return"); return {}; } };
    let result = attempt(function () { return OG.call(null, it, function () { return { toString: function () { throw new RangeError("key"); } }; }); });
    return [result, log];
});
show("mapKeyIdentity", function () { let key = { [Symbol.toPrimitive]: null }; let m = MG.call(null, [1, 2], function () { return key; }); return [m.size, m.get(key).length]; });
show("nullPrimitiveKey", function () { return keysOf(OG.call(null, [1, 2], function () { return { [Symbol.toPrimitive]: null }; })); });
show("undefinedPrimitiveKey", function () { return keysOf(OG.call(null, [1, 2], function () { return { [Symbol.toPrimitive]: undefined }; })); });
show("inheritedPrimitiveKey", function () { let proto = { [Symbol.toPrimitive]: undefined }; let key = Object.create(proto); return keysOf(OG.call(null, [1], function () { return key; })); });
show("taggedPrimitiveKey", function () { return keysOf(OG.call(null, [1], function () { return { [Symbol.toPrimitive]: null, [Symbol.toStringTag]: "Tag" }; })); });
show("accessorPrimitiveKey", function () { return keysOf(OG.call(null, [1], function () { return { get [Symbol.toPrimitive]() { return undefined; } }; })); });
show("taggedAccessorKey", function () { return keysOf(OG.call(null, [1], function () { return { get [Symbol.toPrimitive]() { return null; }, [Symbol.toStringTag]: "Accessor" }; })); });
show("arrayBufferKey", function () { return keysOf(OG.call(null, [1], function () { return new ArrayBuffer(4); })); });
show("argumentsKey", function () { return keysOf(OG.call(null, [1], function () { return (function () { return arguments; })(1, 2); })); });
show("ownStringWins", function () { return keysOf(OG.call(null, [1], function () { return { [Symbol.toPrimitive]: undefined, toString: function () { return "own"; } }; })); });
show("invalidPrimitiveKey", function () { return attempt(function () { return OG.call(null, [1], function () { return { [Symbol.toPrimitive]: 0 }; }); }); });
show("indicesAndThis", function () { let seen = []; let r = OG.call(null, [10, 20], function (x, i) { seen.push([x, i, this === globalThis]); return i % 2; }); return [seen, keysOf(r)]; });
show("orderAcrossKeys", function () { let m = MG.call(null, [3, 1, 2, 4], function (x) { return x % 2; }); return state(m); });
"#;

const EXPECTED: &str = r#"mapAlias:[[1,[1,3]],[0,[2]]]
mapCall:[[1,[1,3]],[0,[2]]]
mapApply:[[1,[1,3]],[0,[2]]]
mapReflect:[[1,[1,3]],[0,[2]]]
mapBound:[[1,[1,3]],[0,[2]]]
mapOptional:[[1,[1,3]],[0,[2]]]
objAlias:["0","1"]
objCall:["0","1"]
objApply:["0","1"]
objReflect:["0","1"]
objBound:["0","1"]
badCallback:"TypeError:Map.groupBy requires that the second argument must be a function"
badObjectCallback:"TypeError:Object.groupBy requires that the second argument must be a function"
nullItems:"TypeError:Object.groupBy requires that the first argument not be null or undefined"
nullItemsFirst:"TypeError:Object.groupBy requires that the first argument not be null or undefined"
notIterable:"TypeError:Map.groupBy requires that the property of the first argument, items[Symbol.iterator] be a function"
closeOnCallback:["Error:cb",["next","return"]]
closeOnKey:["RangeError:key",["next","return"]]
mapKeyIdentity:[1,2]
nullPrimitiveKey:["[object Object]"]
undefinedPrimitiveKey:["[object Object]"]
inheritedPrimitiveKey:["[object Object]"]
taggedPrimitiveKey:["[object Tag]"]
accessorPrimitiveKey:["[object Object]"]
taggedAccessorKey:["[object Accessor]"]
arrayBufferKey:["[object ArrayBuffer]"]
argumentsKey:["[object Arguments]"]
ownStringWins:["own"]
invalidPrimitiveKey:"TypeError:Symbol.toPrimitive is not a function, undefined, or null"
indicesAndThis:[[[10,0,true],[20,1,true]],["0","1"]]
orderAcrossKeys:[[1,[3,1]],[0,[2,4]]]
"#;

fn run_script(shell: &OsStr, native_lib: Option<&Path>, script: &str) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command
        .args(["-e", script])
        .output()
        .expect("run groupBy shell")
}

fn assert_success(label: &str, output: &Output) {
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{label}: {:?}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
}

fn native_shell() -> (OsString, PathBuf) {
    let native = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the pinned jsc shell");
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");
    (native, lib)
}

#[test]
fn group_by_aliases_print_what_the_native_shell_printed() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("fixed groupBy aliases", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
fn group_by_aliases_use_the_instruction_budget() {
    let source = r#"
        let groupBy = Map.groupBy;
        let source = {
            [Symbol.iterator]() { return this; },
            next() { return { done: false, value: 1 }; }
        };
        groupBy(source, function () { return 0; });
    "#;
    let code = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    assert!(matches!(
        code.execute_value(5_000),
        Err(Error::BudgetExceeded(_))
    ));
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn group_by_aliases_match_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("native groupBy aliases", &expected);
    assert_success("rust groupBy aliases", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
