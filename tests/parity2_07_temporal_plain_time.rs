// SPDX-License-Identifier: BSD-3-Clause
//! Script-visible parity tests and Test262 replay for `Temporal.PlainTime`.

use jsc_rs::compiler::{Script, compile};
use std::path::PathBuf;
use std::process::Command;

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

fn run_rust(source: &str) -> Vec<String> {
    let mut out = Vec::new();
    script(source)
        .execute_value_with_output(4_000_000, |args| {
            out.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        })
        .unwrap();
    out
}

fn native_jsc_path() -> Option<PathBuf> {
    std::env::var_os("NATIVE_JSC")
        .map(PathBuf::from)
        .filter(|p| p.exists())
}

fn run_native(jsc: &PathBuf, source: &str) -> Vec<String> {
    let output = Command::new(jsc)
        .arg("-e")
        .arg(source)
        .output()
        .expect("failed to execute NATIVE_JSC");
    assert!(
        output.status.success(),
        "NATIVE_JSC exited with {}: stderr={}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .expect("NATIVE_JSC stdout must be UTF-8")
        .lines()
        .map(str::to_owned)
        .collect()
}

const PARITY_SCRIPT: &str = r#"
function check(label, fn) {
  try {
    print(label + ": " + String(fn()));
  } catch (e) {
    print(label + ": " + e.name);
  }
}

// 1. Constructor & prototype descriptors
let td = Object.getOwnPropertyDescriptor(Temporal, "PlainTime");
print("Temporal.PlainTime desc:", td.writable, td.enumerable, td.configurable);
let tp = Object.getOwnPropertyDescriptor(Temporal.PlainTime, "prototype");
print("PlainTime.prototype desc:", tp.writable, tp.enumerable, tp.configurable);
print("PlainTime meta:", Temporal.PlainTime.length, Temporal.PlainTime.name,
      Temporal.PlainTime.from.length, Temporal.PlainTime.compare.length,
      Temporal.PlainTime.prototype.constructor === Temporal.PlainTime,
      Object.prototype.toString.call(new Temporal.PlainTime()));

for (let name of ["hour","minute","second","millisecond","microsecond","nanosecond"]) {
  let d = Object.getOwnPropertyDescriptor(Temporal.PlainTime.prototype, name);
  print("getter " + name + ":", d.enumerable, d.configurable, typeof d.get, d.set === undefined, d.get.name, d.get.length);
}
for (let name of ["add","subtract","with","until","since","round","equals","toString","toJSON","valueOf"]) {
  let d = Object.getOwnPropertyDescriptor(Temporal.PlainTime.prototype, name);
  print("method " + name + ":", d.writable, d.enumerable, d.configurable, d.value.length, d.value.name);
}

// 2. Construction, validation, subclassing, Reflect.construct, bound ctor
check("ctor default", () => new Temporal.PlainTime());
check("ctor full", () => new Temporal.PlainTime(12, 34, 56, 789, 123, 456));
check("ctor trunc", () => new Temporal.PlainTime(12.9, 34.9, 56.9));
check("ctor undef gaps", () => new Temporal.PlainTime(undefined, 15, undefined, 5));
check("ctor hour 24", () => new Temporal.PlainTime(24));
check("ctor min -1", () => new Temporal.PlainTime(0, -1));
check("ctor sec 60", () => new Temporal.PlainTime(0, 0, 60));
check("ctor ms 1000", () => new Temporal.PlainTime(0, 0, 0, 1000));
check("ctor NaN", () => new Temporal.PlainTime(NaN));
check("ctor Inf", () => new Temporal.PlainTime(Infinity));
check("ctor without new", () => Temporal.PlainTime(12));

class MyTime extends Temporal.PlainTime {}
let mt = new MyTime(8, 30);
print("subclass:", mt instanceof MyTime, mt instanceof Temporal.PlainTime,
      Object.getPrototypeOf(mt) === MyTime.prototype, mt.toString());

function Target() {}
let rc = Reflect.construct(Temporal.PlainTime, [9, 15, 30], Target);
print("Reflect.construct:", rc instanceof Target, Object.getPrototypeOf(rc) === Target.prototype, rc.toString());

let BoundTime = Temporal.PlainTime.bind(null, 14);
let bt = new BoundTime(45);
print("bound ctor:", bt instanceof Temporal.PlainTime, bt.toString());

{
  let protoRead = false;
  let BadTarget = function () {}.bind();
  Object.defineProperty(BadTarget, "prototype", {
    get() { protoRead = true; return Temporal.PlainTime.prototype; }
  });
  try { Reflect.construct(Temporal.PlainTime, [25], BadTarget); } catch (e) {
    print("invalid ctor skips newTarget.prototype:", e.name, protoRead);
  }
}

// 3. Getters, from, compare, equals, valueOf, toJSON, branding
let t1 = new Temporal.PlainTime(12, 34, 56, 789, 123, 456);
print("fields:", t1.hour, t1.minute, t1.second, t1.millisecond, t1.microsecond, t1.nanosecond);
print("toJSON:", t1.toJSON());
check("valueOf", () => t1.valueOf());
check("branding", () => Object.getOwnPropertyDescriptor(Temporal.PlainTime.prototype, "hour").get.call({}));

check("from string", () => Temporal.PlainTime.from("12:34:56.789123456"));
check("from T string", () => Temporal.PlainTime.from("T09:05"));
check("from datetime string", () => Temporal.PlainTime.from("2024-02-29T18:30:00+02:00"));
check("from leap second", () => Temporal.PlainTime.from("23:59:60"));
check("from Z rejects", () => Temporal.PlainTime.from("2024-02-29T18:30:00Z"));
check("from date-only rejects", () => Temporal.PlainTime.from("2024-02-29"));
check("from bag constrain", () => Temporal.PlainTime.from({ hour: 25, minute: 99 }));
check("from bag reject", () => Temporal.PlainTime.from({ hour: 25 }, { overflow: "reject" }));
check("from empty bag", () => Temporal.PlainTime.from({}));
{
  let order = [];
  let bag = {};
  for (let k of ["second","nanosecond","minute","millisecond","microsecond","hour"]) {
    Object.defineProperty(bag, k, { get() { order.push(k); return 1; } });
  }
  let res = Temporal.PlainTime.from(bag);
  print("from bag order:", order.join(","), res.toString());
}

print("compare:", Temporal.PlainTime.compare("09:00", "10:00"),
      Temporal.PlainTime.compare("10:00", "10:00:00.000000000"),
      Temporal.PlainTime.compare("10:00:01", "10:00:00"));
print("equals:", t1.equals("12:34:56.789123456"), t1.equals("12:34:56"));

// 4. add, subtract, with
print("add wrap:", new Temporal.PlainTime(23, 30).add({ hours: 2, minutes: 45 }).toString());
print("add ignores date:", new Temporal.PlainTime(10, 0).add({ years: 5, days: 3, minutes: 30 }).toString());
print("subtract wrap:", new Temporal.PlainTime(0, 15).subtract("PT30M").toString());
print("with:", t1.with({ hour: 20, nanosecond: 0 }).toString());
print("with constrain:", t1.with({ minute: 99 }).toString());
check("with reject", () => t1.with({ minute: 99 }, { overflow: "reject" }));
check("with PlainTime rejects", () => t1.with(new Temporal.PlainTime(1, 2)));
check("with calendar rejects", () => t1.with({ hour: 1, calendar: "iso8601" }));

// 5. until, since, round, toString options
let a = new Temporal.PlainTime(9, 15, 30, 500);
let b = new Temporal.PlainTime(12, 45, 10, 250);
print("until default:", a.until(b).toString());
print("since default:", b.since(a).toString());
print("until min ceil:", a.until(b, { largestUnit: "minute", smallestUnit: "minute", roundingMode: "ceil" }).toString());
print("since min ceil:", b.since(a, { largestUnit: "minute", smallestUnit: "minute", roundingMode: "ceil" }).toString());
print("round string:", t1.round("minute").toString());
print("round wrap midnight:", new Temporal.PlainTime(23, 59, 59, 900).round("second").toString());
print("round inc 15m:", new Temporal.PlainTime(12, 22, 30).round({ smallestUnit: "minute", roundingIncrement: 15, roundingMode: "halfExpand" }).toString());
check("round day rejects", () => t1.round("day"));
print("toString minute:", t1.toString({ smallestUnit: "minute" }));
print("toString d3 ceil:", t1.toString({ fractionalSecondDigits: 3, roundingMode: "ceil" }));
print("toString midnight wrap:", new Temporal.PlainTime(23, 59, 59, 999).toString({ smallestUnit: "second", roundingMode: "ceil" }));
check("toString hour rejects", () => t1.toString({ smallestUnit: "hour" }));

// 6. Cross-realm
{
  let other = createGlobalObject();
  let ot = new other.Temporal.PlainTime(6, 30);
  print("cross-realm:",
    other.Temporal.PlainTime !== Temporal.PlainTime,
    ot instanceof other.Temporal.PlainTime,
    ot instanceof Temporal.PlainTime,
    Temporal.PlainTime.prototype.toString.call(ot),
    Temporal.PlainTime.from(ot) instanceof Temporal.PlainTime,
    Temporal.PlainTime.prototype.until.call(ot, "08:00") instanceof Temporal.Duration);
}
"#;

#[test]
fn temporal_plain_time_matches_pinned_native_jsc() {
    let rust_out = run_rust(PARITY_SCRIPT);
    assert!(rust_out.len() > 60);
    if let Some(jsc) = native_jsc_path() {
        let native_out = run_native(&jsc, PARITY_SCRIPT);
        assert_eq!(
            rust_out, native_out,
            "Rust Temporal.PlainTime output diverged from live pinned NATIVE_JSC"
        );
    }
}

#[test]
fn temporal_plain_time_survives_gc() {
    let out = run_rust(
        r#"
        let keep = new Temporal.PlainTime(12, 34, 56, 789, 123, 456);
        for (let i = 0; i < 2000; ++i) {
          let tmp = new Temporal.PlainTime(i % 24, i % 60, i % 60);
          tmp.toString();
        }
        print("gc survivor:", keep.toString(), keep.hour, keep.nanosecond);
        "#,
    );
    assert_eq!(out, ["gc survivor: 12:34:56.789123456 12 456"]);
}

const PLAIN_TIME_TEST262_CASES: &[&str] = &[
    "test/built-ins/Temporal/PlainTime/compare/argument-string-multiple-time-zone.js",
    "test/built-ins/Temporal/PlainTime/compare/argument-string-with-time-designator.js",
    "test/built-ins/Temporal/PlainTime/compare/basic.js",
    "test/built-ins/Temporal/PlainTime/from/argument-string-no-implicit-midnight.js",
    "test/built-ins/Temporal/PlainTime/from/no-fractional-minutes-hours.js",
    "test/built-ins/Temporal/PlainTime/prototype/add/argument-duration-out-of-range.js",
    "test/built-ins/Temporal/PlainTime/prototype/add/argument-not-object.js",
    "test/built-ins/Temporal/PlainTime/prototype/add/branding.js",
    "test/built-ins/Temporal/PlainTime/prototype/equals/argument-number.js",
    "test/built-ins/Temporal/PlainTime/prototype/equals/argument-string-no-implicit-midnight.js",
    "test/built-ins/Temporal/PlainTime/prototype/equals/argument-string-unknown-annotation.js",
    "test/built-ins/Temporal/PlainTime/prototype/equals/argument-wrong-type.js",
    "test/built-ins/Temporal/PlainTime/prototype/round/builtin.js",
    "test/built-ins/Temporal/PlainTime/prototype/round/roundingincrement-nan.js",
    "test/built-ins/Temporal/PlainTime/prototype/since/options-invalid.js",
    "test/built-ins/Temporal/PlainTime/prototype/since/smallestunit-invalid-string.js",
    "test/built-ins/Temporal/PlainTime/prototype/subtract/argument-string-duration-too-large.js",
    "test/built-ins/Temporal/PlainTime/prototype/toString/rounding-cross-midnight.js",
    "test/built-ins/Temporal/PlainTime/prototype/toString/roundingmode-invalid-string.js",
    "test/built-ins/Temporal/PlainTime/prototype/toString/roundingmode-trunc.js",
    "test/built-ins/Temporal/PlainTime/prototype/toString/roundingmode-undefined.js",
    "test/built-ins/Temporal/PlainTime/prototype/toString/smallestunit-invalid-string.js",
    "test/built-ins/Temporal/PlainTime/prototype/until/branding.js",
    "test/built-ins/Temporal/PlainTime/prototype/until/roundingincrement-out-of-range.js",
    "test/built-ins/Temporal/PlainTime/prototype/with/argument-not-object.js",
];

fn git_show_test262(webkit: &PathBuf, rel: &str) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(webkit)
        .arg("show")
        .arg(format!("HEAD:JSTests/test262/{rel}"))
        .output()
        .expect("failed to run git show on WEBKIT_SOURCE");
    assert!(
        output.status.success(),
        "git show HEAD:JSTests/test262/{rel} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("Test262 source must be UTF-8")
}

#[test]
fn replay_plain_time_test262_cases() {
    let Some(webkit) = std::env::var_os("WEBKIT_SOURCE")
        .map(PathBuf::from)
        .filter(|p| p.exists())
    else {
        return;
    };
    let sta = git_show_test262(&webkit, "harness/sta.js");
    let assert_js = git_show_test262(&webkit, "harness/assert.js");
    let native = native_jsc_path();

    for &path in PLAIN_TIME_TEST262_CASES {
        let body = git_show_test262(&webkit, path);
        let combined = format!("{sta}\n{assert_js}\n{body}");
        let rust_out = run_rust(&combined);
        if let Some(jsc) = &native {
            let native_out = run_native(jsc, &combined);
            assert_eq!(rust_out, native_out, "Test262 parity mismatch on {path}");
        }
    }
}
