// SPDX-License-Identifier: BSD-3-Clause

//! Array species construction and its JavaScript errors.
//!
//! `ArraySpeciesCreate` accepts any constructor, including a typed array, a
//! class, a built-in or a constructor from another realm. The constructor and
//! `Symbol.species` getters are read once in that order, the constructor is
//! called with the requested length once, and a non-constructor produces the
//! native `Species construction did not get a valid constructor` error.
//!
//! A typed array species stores through the integer-indexed exotic, so an
//! out-of-bounds create throws `Attempting to store out-of-bounds property on
//! a typed array at index: 0`, while `slice`, `splice` and `concat` keep their
//! usual order and `length` behavior.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "60s";

const CORE: &str = r#"
function attempt(f) { try { return f(); } catch (e) { return e.name + ":" + e.message; } }
function show(label, f) { print(label + ":" + JSON.stringify(attempt(f))); }
function species(v) { Object.defineProperty(Array, Symbol.species, { value: v, configurable: true }); }
class A extends Array {}
species(A);
var foo = [1, 2, 3, 4];
show("class-concat", function () { foo = [1, 2, 3, 4]; return foo.concat([1]) instanceof A; });
show("class-splice", function () { foo = [1, 2, 3, 4]; return foo.splice() instanceof A; });
show("class-slice", function () { foo = [1, 2, 3, 4]; return foo.slice() instanceof A; });
species(Int32Array);
Object.defineProperty(Int32Array.prototype, "length", { value: 0, writable: true });
show("typed-concat", function () { foo = [1, 2, 3, 4]; return foo.concat([1]); });
show("typed-slice", function () { foo = [1, 2, 3, 4]; return foo.slice(0) instanceof Int32Array; });
show("typed-splice-empty", function () { foo = [1, 2, 3, 4]; var r = foo.splice(); return [r instanceof Int32Array, r.length]; });
show("typed-splice-zero", function () { foo = [1, 2, 3, 4]; var r = foo.splice(0); return [r instanceof Int32Array, foo.length]; });
species(Function);
show("function-concat", function () { foo = [1, 2, 3, 4]; return foo.concat([1]); });
species(ArrayBuffer);
show("arraybuffer-slice", function () { foo = [1, 2, 3, 4]; var r = foo.slice(); return [r.constructor.name, r.length]; });
species({});
show("object-slice", function () { foo = [1, 2, 3, 4]; return foo.slice(); });
species((() => {}));
show("arrow-slice", function () { foo = [1, 2, 3, 4]; return foo.slice(); });
species(class C { constructor(n) { this.n = n; } });
show("class-ctor-slice", function () { foo = [1, 2, 3, 4]; var r = foo.slice(); return [r.constructor.name, r.n]; });
species(Date);
show("date-slice", function () { foo = [1, 2, 3, 4]; var r = foo.slice(); return [r.constructor.name, r.length]; });
species(RegExp);
show("regexp-slice", function () { foo = [1, 2, 3, 4]; var r = foo.slice(); return [r.constructor.name, r.length]; });
species(undefined);
"#;

const CORE_EXPECTED: &str = r#"class-concat:true
class-splice:true
class-slice:true
typed-concat:"TypeError:Attempting to store out-of-bounds property on a typed array at index: 0"
typed-slice:true
typed-splice-empty:[true,0]
typed-splice-zero:[true,0]
function-concat:"TypeError:Attempted to assign to readonly property."
arraybuffer-slice:["ArrayBuffer",4]
object-slice:"TypeError:Species construction did not get a valid constructor"
arrow-slice:"TypeError:Species construction did not get a valid constructor"
class-ctor-slice:["C",4]
date-slice:["Date",4]
regexp-slice:["RegExp",4]
"#;

const ORDER: &str = r#"
function attempt(f) { try { return f(); } catch (e) { return e.name + ":" + e.message; } }
function desc(r) { return r && r.constructor ? r.constructor.name : String(r); }
function withSpecies(species, f) {
  Object.defineProperty(Array, Symbol.species, { value: species, configurable: true });
  try { return f(); } finally { Object.defineProperty(Array, Symbol.species, { value: undefined, configurable: true }); }
}
var log;
function order(label, make, op) {
  log = [];
  var source = make();
  var r = attempt(function () { return withSpecies(undefined, function () { return op(source); }); });
  print(label + ":" + JSON.stringify([desc(r), log]));
}
function customSource(C) {
  var a = [1, 2, 3];
  Object.defineProperty(a, "constructor", { configurable: true, get: function () { log.push("constructor"); return { get [Symbol.species]() { log.push("species"); return C; } }; } });
  return a;
}
function Ctor(n) { log.push("construct:" + n); this.length = n; }
order("slice", function () { return customSource(Ctor); }, function (a) { return a.slice(); });
order("concat", function () { return customSource(Ctor); }, function (a) { return a.concat([1]); });
order("splice", function () { return customSource(Ctor); }, function (a) { return a.splice(); });
order("borrowedSlice", function () { return customSource(Ctor); }, function (a) { return Array.prototype.slice.call(a); });
order("borrowedConcat", function () { return customSource(Ctor); }, function (a) { return Array.prototype.concat.call(a, [1]); });
order("borrowedSplice", function () { return customSource(Ctor); }, function (a) { return Array.prototype.splice.call(a); });
order("badSpecies", function () { return customSource({}); }, function (a) { return a.slice(); });
order("throwConstructorGet", function () { var a = [1,2,3]; Object.defineProperty(a, "constructor", { configurable: true, get: function () { log.push("constructor"); throw new RangeError("c"); } }); return a; }, function (a) { return a.slice(); });
order("throwSpeciesGet", function () { var a = [1,2,3]; Object.defineProperty(a, "constructor", { configurable: true, get: function () { log.push("constructor"); return { get [Symbol.species]() { log.push("species"); throw new RangeError("s"); } }; } }); return a; }, function (a) { return a.slice(); });
order("throwConstruct", function () { return customSource(function (n) { log.push("construct:" + n); throw new RangeError("k"); }); }, function (a) { return a.slice(); });
order("foreignArray", function () { var a = [1,2,3]; a.constructor = createGlobalObject().Array; return a; }, function (a) { return a.slice(); });
order("foreignSubclass", function () { var g = createGlobalObject(); class F extends g.Array {}; var a = [1,2,3]; a.constructor = F; return a; }, function (a) { return a.slice(); });
order("foreignTyped", function () { var g = createGlobalObject(); var a = [1,2,3]; a.constructor = g.Int32Array; return a; }, function (a) { return a.slice(); });
"#;

const ORDER_EXPECTED: &str = r#"slice:["Ctor",["constructor","species","construct:3"]]
concat:["Ctor",["constructor","species","construct:0"]]
splice:["Ctor",["constructor","species","construct:0"]]
borrowedSlice:["Ctor",["constructor","species","construct:3"]]
borrowedConcat:["Ctor",["constructor","species","construct:0"]]
borrowedSplice:["Ctor",["constructor","species","construct:0"]]
badSpecies:["String",["constructor","species"]]
throwConstructorGet:["String",["constructor"]]
throwSpeciesGet:["String",["constructor","species"]]
throwConstruct:["String",["constructor","species","construct:3"]]
foreignArray:["Array",[]]
foreignSubclass:["F",[]]
foreignTyped:["String",[]]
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
        .expect("run species shell")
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
fn species_constructors_print_what_the_native_shell_printed() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, CORE);
    assert_success("fixed species core", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), CORE_EXPECTED);
}

#[test]
fn species_access_order_prints_what_the_native_shell_printed() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, ORDER);
    assert_success("fixed species order", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), ORDER_EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn species_constructors_match_native() {
    let (native, lib) = native_shell();
    for (label, script) in [("core", CORE), ("order", ORDER)] {
        let expected = run_script(&native, Some(&lib), script);
        let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, script);
        assert_success(&format!("native species {label}"), &expected);
        assert_success(&format!("rust species {label}"), &actual);
        assert_eq!(actual.stdout, expected.stdout, "{label}");
    }
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_species_config_file_matches_native() {
    let path = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    )
    .join("JSTests/stress/array-species-config-array-constructor.js");
    let source = std::fs::read_to_string(&path).expect("read array species stress");
    // The pinned file uses implicit globals, which this engine does not bind.
    // Declaring those two names is the only adaptation.
    let adapted = format!("var foo, result;\n{source}");
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), &adapted);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &adapted);
    assert_success("native array species config", &expected);
    assert_success("rust array species config", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
