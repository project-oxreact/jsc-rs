// SPDX-License-Identifier: BSD-3-Clause

//! Property keys produced by `Object.groupBy` and `Object.fromEntries`.
//!
//! Both consumers run the same iterator key conversion: `ToPropertyKey` on
//! the callback result or entry key. The conversion uses the callback's
//! script hooks when they exist, and otherwise takes the intrinsic string form
//! the native virtual `Object.prototype.toString` gives. This covers own and
//! inherited `toString`, `Symbol.toPrimitive` data and accessor hooks,
//! `Symbol.toStringTag`, arrays with a custom `join`, boxed numbers,
//! functions, symbols and arguments objects, through direct and borrowed
//! calls.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "40s";

const SCRIPT: &str = r#"
function keysOf(o) {
  return Reflect.ownKeys(o).map(function (k) {
    return typeof k === "symbol" ? "sym:" + k.description : "str:" + String(k);
  });
}
function attempt(f) { try { return f(); } catch (e) { return e.name + ":" + e.message; } }
var OG = Object.groupBy, OF = Object.fromEntries;
var log;
function run(label, make) {
  var g = attempt(function () { log = []; return [keysOf(OG([0], make)), log]; });
  var f = attempt(function () { log = []; return [keysOf(OF([[make(), 1]])), log]; });
  var ga = attempt(function () { log = []; return [keysOf(OG.call(null, [0], make)), log]; });
  var fa = attempt(function () { log = []; return [keysOf(Reflect.apply(OF, null, [[[make(), 1]]])), log]; });
  print(label + ":" + JSON.stringify([g, f, ga, fa]));
}
var cases = [
  ["ownToString", function () { return { toString: function () { return "own"; } }; }],
  ["inheritedToString", function () { return Object.create({ toString: function () { return "inherited"; } }); }],
  ["toPrimitive", function () { return { [Symbol.toPrimitive]: function () { return "prim"; } }; }],
  ["toPrimitiveNull", function () { return { [Symbol.toPrimitive]: null }; }],
  ["toPrimitiveGetterNull", function () { return { get [Symbol.toPrimitive]() { return null; } }; }],
  ["tagged", function () { return { [Symbol.toStringTag]: "Tag" }; }],
  ["tagGetter", function () { log = []; return { get [Symbol.toStringTag]() { log.push("tag"); return "G"; } }; }],
  ["tagGetterWithToString", function () { log = []; return { get [Symbol.toStringTag]() { log.push("tag"); return "G"; }, toString: function () { log.push("ts"); return "T"; } }; }],
  ["array", function () { return [1, 2]; }],
  ["arrayHole", function () { return [1, , 3]; }],
  ["arrayCustomJoin", function () { log = []; var a = [1, 2]; a.join = function () { log.push("join"); return "J"; }; return a; }],
  ["boxedNumber", function () { return new Number(7); }],
  ["function", function () { return function f() {}; }],
  ["symbol", function () { return Symbol("s"); }],
  ["symbolWrapper", function () { return Object(Symbol("s")); }],
  ["arguments", function () { return (function () { return arguments; })(1); }],
  ["map", function () { return new Map(); }],
  ["proxy", function () { return new Proxy({}, {}); }],
  ["nullProto", function () { return Object.create(null); }]
];
for (var i = 0; i < cases.length; i++) run(cases[i][0], cases[i][1]);
function closeCase(label, key) {
  var glog = [];
  var git = { [Symbol.iterator]: function () { return this; }, next: function () { if (glog.length < 1) { glog.push("next"); return { done: false, value: 1 }; } return { done: true }; }, return: function () { glog.push("return"); return {}; } };
  var g = attempt(function () { return OG(git, function () { return key(); }); });
  var flog = [];
  var fit = { [Symbol.iterator]: function () { return this; }, next: function () { if (flog.length < 1) { flog.push("next"); return { done: false, value: [key(), 1] }; } return { done: true }; }, return: function () { flog.push("return"); return {}; } };
  var f = attempt(function () { return OF(fit); });
  print(label + ":" + JSON.stringify([[g, glog], [f, flog]]));
}
closeCase("closeTagThrows", function () { return { get [Symbol.toStringTag]() { throw new RangeError("tag"); } }; });
closeCase("closeStringThrows", function () { return { get toString() { throw new RangeError("str"); } }; });
var nlog = [];
var nullKey = Object.create(null);
Object.defineProperty(nullKey, Symbol.toStringTag, { get: function () { nlog.push("tag"); return "N"; } });
print("nullProtoTagGetter:" + JSON.stringify([attempt(function () { return keysOf(OG([0], function () { return nullKey; })); }), attempt(function () { return keysOf(OF([[nullKey, 1]])); }), nlog]));

function runArrayLike(label, make) {
  var log = [];
  var g = attempt(function () { log = []; return [keysOf(OG([0], function () { return make(log); })), log]; });
  var f = attempt(function () { log = []; return [keysOf(OF([[make(log), 1]])), log]; });
  print(label + ":" + JSON.stringify([g, f]));
}
// An object that inherits Array.prototype converts through the live
// Array.prototype.toString and join, not the Object tag.
runArrayLike("arrayProto", function () { return Object.create(Array.prototype); });
runArrayLike("arrayProtoIndexed", function () {
  var o = Object.create(Array.prototype);
  o.length = 2;
  o[0] = "a";
  return o;
});
runArrayLike("arrayProtoOwnJoin", function (log) {
  var o = Object.create(Array.prototype);
  o.length = 1;
  o[0] = "a";
  o.join = function () { log.push("join"); return "J"; };
  return o;
});
// A proxy over an array forwards the conversion to the target's methods.
runArrayLike("proxyArray", function (log) {
  var a = [1, 2];
  return new Proxy(a, { get: function (t, k) { log.push("get:" + String(k)); return t[k]; } });
});
"#;

const EXPECTED: &str = r#"ownToString:[[["str:own"],[]],[["str:own"],[]],[["str:own"],[]],[["str:own"],[]]]
inheritedToString:[[["str:inherited"],[]],[["str:inherited"],[]],[["str:inherited"],[]],[["str:inherited"],[]]]
toPrimitive:[[["str:prim"],[]],[["str:prim"],[]],[["str:prim"],[]],[["str:prim"],[]]]
toPrimitiveNull:[[["str:[object Object]"],[]],[["str:[object Object]"],[]],[["str:[object Object]"],[]],[["str:[object Object]"],[]]]
toPrimitiveGetterNull:[[["str:[object Object]"],[]],[["str:[object Object]"],[]],[["str:[object Object]"],[]],[["str:[object Object]"],[]]]
tagged:[[["str:[object Tag]"],[]],[["str:[object Tag]"],[]],[["str:[object Tag]"],[]],[["str:[object Tag]"],[]]]
tagGetter:[[["str:[object G]"],["tag"]],[["str:[object G]"],["tag"]],[["str:[object G]"],["tag"]],[["str:[object G]"],["tag"]]]
tagGetterWithToString:[[["str:T"],["ts"]],[["str:T"],["ts"]],[["str:T"],["ts"]],[["str:T"],["ts"]]]
array:[[["str:1,2"],[]],[["str:1,2"],[]],[["str:1,2"],[]],[["str:1,2"],[]]]
arrayHole:[[["str:1,,3"],[]],[["str:1,,3"],[]],[["str:1,,3"],[]],[["str:1,,3"],[]]]
arrayCustomJoin:[[["str:J"],["join"]],[["str:J"],["join"]],[["str:J"],["join"]],[["str:J"],["join"]]]
boxedNumber:[[["str:7"],[]],[["str:7"],[]],[["str:7"],[]],[["str:7"],[]]]
function:[[["str:function f() {}"],[]],[["str:function f() {}"],[]],[["str:function f() {}"],[]],[["str:function f() {}"],[]]]
symbol:[[["sym:s"],[]],[["sym:s"],[]],[["sym:s"],[]],[["sym:s"],[]]]
symbolWrapper:[[["sym:s"],[]],[["sym:s"],[]],[["sym:s"],[]],[["sym:s"],[]]]
arguments:[[["str:[object Arguments]"],[]],[["str:[object Arguments]"],[]],[["str:[object Arguments]"],[]],[["str:[object Arguments]"],[]]]
map:[[["str:[object Map]"],[]],[["str:[object Map]"],[]],[["str:[object Map]"],[]],[["str:[object Map]"],[]]]
proxy:[[["str:[object Object]"],[]],[["str:[object Object]"],[]],[["str:[object Object]"],[]],[["str:[object Object]"],[]]]
nullProto:["TypeError:No default value","TypeError:No default value","TypeError:No default value","TypeError:No default value"]
closeTagThrows:[["RangeError:tag",["next","return"]],["RangeError:tag",["next","return"]]]
closeStringThrows:[["RangeError:str",["next","return"]],["RangeError:str",["next","return"]]]
nullProtoTagGetter:["TypeError:No default value","TypeError:No default value",[]]
arrayProto:[[["str:"],[]],[["str:"],[]]]
arrayProtoIndexed:[[["str:a,"],[]],[["str:a,"],[]]]
arrayProtoOwnJoin:[[["str:J"],["join"]],[["str:J"],["join"]]]
proxyArray:[[["str:1,2"],["get:Symbol(Symbol.toPrimitive)","get:toString","get:join","get:length","get:0","get:1"]],[["str:1,2"],["get:Symbol(Symbol.toPrimitive)","get:toString","get:join","get:length","get:0","get:1"]]]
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
        .expect("run iterator key shell")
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
fn iterator_keys_print_what_the_native_shell_printed() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("fixed iterator keys", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn iterator_keys_match_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("native iterator keys", &expected);
    assert_success("rust iterator keys", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
