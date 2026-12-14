// SPDX-License-Identifier: BSD-3-Clause
//! Script-visible tests, paired native-JSC evidence, and Test262 replay for `Temporal.Instant`.

use jsc_rs::compiler::{Script, compile};
use std::path::PathBuf;
use std::process::Command;

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

fn run_rust(source: &str) -> Vec<String> {
    let mut out = Vec::new();
    script(source)
        .execute_value_with_output(2_000_000, |args| {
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
    std::env::var_os("NATIVE_JSC").map(PathBuf::from)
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

/// Shared script corpus whose behavior must match the pinned native JSC byte-for-byte.
const PARITY_SCRIPT: &str = r#"
function check(label, fn) {
  try {
    print(label + ": " + String(fn()));
  } catch (e) {
    print(label + ": " + e.name);
  }
}

// 1. Constructor & prototype descriptors
let id = Object.getOwnPropertyDescriptor(Temporal, "Instant");
print("Temporal.Instant desc:", id.writable, id.enumerable, id.configurable);
let ip = Object.getOwnPropertyDescriptor(Temporal.Instant, "prototype");
print("Instant.prototype desc:", ip.writable, ip.enumerable, ip.configurable);
print("Instant meta:", Temporal.Instant.length, Temporal.Instant.name,
      Temporal.Instant.from.length,
      Temporal.Instant.fromEpochMilliseconds.length,
      Temporal.Instant.fromEpochNanoseconds.length,
      Temporal.Instant.compare.length,
      Temporal.Instant.prototype.constructor === Temporal.Instant,
      Object.prototype.toString.call(new Temporal.Instant(0n)));

for (let name of ["epochMilliseconds", "epochNanoseconds"]) {
  let d = Object.getOwnPropertyDescriptor(Temporal.Instant.prototype, name);
  print("getter " + name + ":", d.enumerable, d.configurable, typeof d.get, d.set === undefined, d.get.name, d.get.length);
}
for (let name of ["add", "subtract", "round", "equals", "toString", "toJSON", "valueOf"]) {
  let d = Object.getOwnPropertyDescriptor(Temporal.Instant.prototype, name);
  print("method " + name + ":", d.writable, d.enumerable, d.configurable, d.value.length, d.value.name);
}

// 2. Construction, range rejection, BigInt conversion, subclassing
const MIN_NS = -8640000000000000000000n;
const MAX_NS = 8640000000000000000000n;
check("ctor 0n", () => new Temporal.Instant(0n));
check("ctor min", () => new Temporal.Instant(MIN_NS));
check("ctor max", () => new Temporal.Instant(MAX_NS));
check("ctor below min", () => new Temporal.Instant(MIN_NS - 1n));
check("ctor above max", () => new Temporal.Instant(MAX_NS + 1n));
check("ctor huge pos", () => new Temporal.Instant(1n << 200n));
check("ctor huge neg", () => new Temporal.Instant(-(1n << 200n)));
check("ctor string", () => new Temporal.Instant("1000000000"));
check("ctor bool true", () => new Temporal.Instant(true));
check("ctor bool false", () => new Temporal.Instant(false));
check("ctor obj valueOf", () => new Temporal.Instant({ valueOf() { return 42n; } }));
check("ctor num throws", () => new Temporal.Instant(0));
check("ctor null throws", () => new Temporal.Instant(null));
check("ctor undef throws", () => new Temporal.Instant(undefined));
check("ctor sym throws", () => new Temporal.Instant(Symbol()));
check("ctor bad str throws", () => new Temporal.Instant("not-a-bigint"));
check("ctor without new", () => Temporal.Instant(0n));

class MyInstant extends Temporal.Instant {}
let mi = new MyInstant(-1n);
print("subclass:", mi instanceof MyInstant, mi instanceof Temporal.Instant,
      Object.getPrototypeOf(mi) === MyInstant.prototype, mi.toString());

function Target() {}
let rc = Reflect.construct(Temporal.Instant, [123456789n], Target);
print("Reflect.construct:", rc instanceof Target, Object.getPrototypeOf(rc) === Target.prototype, rc.toString());

let BoundInstant = Temporal.Instant.bind(null, 500n);
let bi = new BoundInstant();
print("bound ctor:", bi instanceof Temporal.Instant, bi.epochNanoseconds);

{
  let protoRead = false;
  let BadTarget = function () {}.bind();
  Object.defineProperty(BadTarget, "prototype", {
    get() { protoRead = true; return Temporal.Instant.prototype; }
  });
  try { Reflect.construct(Temporal.Instant, [MAX_NS + 1n], BadTarget); } catch (e) {
    print("invalid ctor skips newTarget.prototype:", e.name, protoRead);
  }
}
{
  function PrimProto() {}
  PrimProto.prototype = 42;
  let inst = Reflect.construct(Temporal.Instant, [0n], PrimProto);
  print("non-object newTarget.prototype fallback:", Object.getPrototypeOf(inst) === Temporal.Instant.prototype, inst.toString());
}

// 3. Signed subsecond boundaries
for (let ns of [
  MIN_NS,
  -1000000001n,
  -1000000000n,
  -999999999n,
  -1000001n,
  -1000000n,
  -999999n,
  -1n,
  0n,
  1n,
  999999n,
  1000000n,
  1000001n,
  999999999n,
  1000000000n,
  MAX_NS,
]) {
  let x = new Temporal.Instant(ns);
  print("subsec " + String(ns) + ":", x.epochMilliseconds, x.epochNanoseconds, x.toString(), x.toJSON());
}

// 4. Static methods: from, fromEpochMilliseconds, fromEpochNanoseconds, compare
{
  let a = new Temporal.Instant(-1n);
  let b = Temporal.Instant.from(a);
  print("from Instant clone:", a === b, b.epochNanoseconds);
}
check("from Z", () => Temporal.Instant.from("1969-12-31T23:59:59.999999999Z"));
check("from lower z", () => Temporal.Instant.from("1970-01-01t00:00:00z"));
check("from space offset", () => Temporal.Instant.from("1970-01-01 02:30:00+02:30"));
check("from submin offset", () => Temporal.Instant.from("1970-01-01T00:00:01.000000001+00:00:01.000000001"));
check("from leap second 60", () => Temporal.Instant.from("2016-12-31T23:59:60Z"));
check("from comma frac", () => Temporal.Instant.from("1970-01-01T00:00:00,5Z"));
check("from tz + annot", () => Temporal.Instant.from("1970-01-01T00:00:00Z[UTC][u-ca=iso8601][foo=bar]"));
check("from crit unknown", () => Temporal.Instant.from("1970-01-01T00:00:00Z[!foo=bar]"));
check("from obj toString", () => Temporal.Instant.from({ toString() { return "1970-01-01T00:00:01Z"; } }));
check("from no offset", () => Temporal.Instant.from("1970-01-01T00:00:00"));
check("from bare date", () => Temporal.Instant.from("1970-01-01"));
check("from below min str", () => Temporal.Instant.from("-271821-04-19T23:59:59.999999999Z"));
check("from above max str", () => Temporal.Instant.from("+275760-09-13T00:00:00.000000001Z"));
check("from num", () => Temporal.Instant.from(0));
check("from null", () => Temporal.Instant.from(null));
check("from undef", () => Temporal.Instant.from(undefined));
check("from bigint", () => Temporal.Instant.from(0n));

check("fromEpochMs 0", () => Temporal.Instant.fromEpochMilliseconds(0));
check("fromEpochMs -1", () => Temporal.Instant.fromEpochMilliseconds(-1));
check("fromEpochMs min", () => Temporal.Instant.fromEpochMilliseconds(-8.64e15));
check("fromEpochMs max", () => Temporal.Instant.fromEpochMilliseconds(8.64e15));
check("fromEpochMs below min", () => Temporal.Instant.fromEpochMilliseconds(-8.64e15 - 1));
check("fromEpochMs above max", () => Temporal.Instant.fromEpochMilliseconds(8.64e15 + 1));
check("fromEpochMs frac", () => Temporal.Instant.fromEpochMilliseconds(1.5));
check("fromEpochMs NaN", () => Temporal.Instant.fromEpochMilliseconds(NaN));
check("fromEpochMs Inf", () => Temporal.Instant.fromEpochMilliseconds(Infinity));
check("fromEpochMs huge", () => Temporal.Instant.fromEpochMilliseconds(1e30));
check("fromEpochMs bigint", () => Temporal.Instant.fromEpochMilliseconds(0n));

check("fromEpochNs -1n", () => Temporal.Instant.fromEpochNanoseconds(-1n));
check("fromEpochNs str", () => Temporal.Instant.fromEpochNanoseconds("-1"));
check("fromEpochNs oob", () => Temporal.Instant.fromEpochNanoseconds(MAX_NS + 1n));
check("fromEpochNs num", () => Temporal.Instant.fromEpochNanoseconds(1));

print("compare:",
  Temporal.Instant.compare("1969-12-31T23:59:59.999999999Z", "1970-01-01T00:00:00Z"),
  Temporal.Instant.compare("1970-01-01T01:00:00+01:00", new Temporal.Instant(0n)),
  Temporal.Instant.compare(new Temporal.Instant(1n), "1970-01-01T00:00:00Z"));
print("equals:",
  new Temporal.Instant(0n).equals("1970-01-01T01:00:00+01:00"),
  new Temporal.Instant(0n).equals("1969-12-31T23:59:59.999999999Z"));

// 5. Exact nanosecond add / subtract & getter order
{
  let log = [];
  let dur = {};
  for (let k of ["days","hours","microseconds","milliseconds","minutes","months","nanoseconds","seconds","weeks","years"]) {
    Object.defineProperty(dur, k, { get() { log.push(k); return k === "nanoseconds" ? 1 : undefined; } });
  }
  let res = new Temporal.Instant(-1n).add(dur);
  print("add getter order:", res.epochNanoseconds, log.join(","));
}
check("add across 0", () => new Temporal.Instant(-1n).add({ nanoseconds: 2 }).epochNanoseconds);
check("sub across 0", () => new Temporal.Instant(1n).subtract({ nanoseconds: 2 }).epochNanoseconds);
check("add large ns", () => new Temporal.Instant(0n).add({ hours: 24, minutes: 30, seconds: 15, milliseconds: 123, microseconds: 456, nanoseconds: 789 }).epochNanoseconds);
check("add max safe ns", () => new Temporal.Instant(0n).add({ nanoseconds: 9007199254740991 }).epochNanoseconds);
check("sub max safe us", () => new Temporal.Instant(0n).subtract({ microseconds: 9007199254740991 }).epochNanoseconds);
check("add dur str", () => new Temporal.Instant(0n).add("PT1H2M3.004005006S").epochNanoseconds);
check("sub dur str", () => new Temporal.Instant(0n).subtract("PT0.000000001S").epochNanoseconds);
check("add years rejected", () => new Temporal.Instant(0n).add({ years: 1 }));
check("add months rejected", () => new Temporal.Instant(0n).add({ months: 1 }));
check("add weeks rejected", () => new Temporal.Instant(0n).add({ weeks: 1 }));
check("add days rejected", () => new Temporal.Instant(0n).add({ days: 1 }));
check("add zero days ok", () => new Temporal.Instant(0n).add({ days: 0, seconds: 1 }).epochNanoseconds);
check("add mixed sign", () => new Temporal.Instant(0n).add({ seconds: 1, nanoseconds: -1 }));
check("add non-int", () => new Temporal.Instant(0n).add({ seconds: 1.5 }));
check("add empty", () => new Temporal.Instant(0n).add({}));
check("add overflow max", () => new Temporal.Instant(MAX_NS).add({ nanoseconds: 1 }));
check("sub overflow min", () => new Temporal.Instant(MIN_NS).subtract({ nanoseconds: 1 }));

// 6. round (getter order, all 9 modes on positive & negative ties, errors)
{
  let log = [];
  let opts = {
    get smallestUnit() { log.push("smallestUnit"); return "second"; },
    get roundingMode() { log.push("roundingMode"); return "halfEven"; },
    get roundingIncrement() { log.push("roundingIncrement"); return 5; },
  };
  let r = new Temporal.Instant(2500000000n).round(opts);
  print("round getter order:", r.epochNanoseconds, log.join(","));
}
check("round str", () => new Temporal.Instant(1500000000n).round("second").epochNanoseconds);
check("round str plural", () => new Temporal.Instant(1500000000n).round("seconds").epochNanoseconds);
for (let mode of ["ceil", "floor", "expand", "trunc", "halfCeil", "halfFloor", "halfExpand", "halfTrunc", "halfEven"]) {
  let pos = new Temporal.Instant(1500000000n).round({ smallestUnit: "second", roundingMode: mode }).epochNanoseconds;
  let neg = new Temporal.Instant(-1500000000n).round({ smallestUnit: "second", roundingMode: mode }).epochNanoseconds;
  print("round " + mode + ":", pos, neg);
}
check("round undef", () => new Temporal.Instant(0n).round());
check("round null", () => new Temporal.Instant(0n).round(null));
check("round missing unit", () => new Temporal.Instant(0n).round({}));
check("round day rejected", () => new Temporal.Instant(0n).round("day"));
check("round auto rejected", () => new Temporal.Instant(0n).round("auto"));
check("round bad inc", () => new Temporal.Instant(0n).round({ smallestUnit: "second", roundingIncrement: 7 }));
check("round bad mode", () => new Temporal.Instant(0n).round({ smallestUnit: "second", roundingMode: "bogus" }));

// 7. toString (getter order, fractionalSecondDigits, smallestUnit, roundingMode, timeZone)
{
  let log = [];
  let opts = {
    get timeZone() { log.push("timeZone"); return "+02:30"; },
    get smallestUnit() { log.push("smallestUnit"); return undefined; },
    get roundingMode() { log.push("roundingMode"); return "halfExpand"; },
    get fractionalSecondDigits() { log.push("fractionalSecondDigits"); return 3; },
  };
  let s = new Temporal.Instant(1234567890n).toString(opts);
  print("toString getter order:", s, log.join(","));
}
check("toString frac auto", () => new Temporal.Instant(1200000000n).toString({ fractionalSecondDigits: "auto" }));
check("toString frac 0", () => new Temporal.Instant(1200000000n).toString({ fractionalSecondDigits: 0 }));
check("toString frac 6", () => new Temporal.Instant(-1n).toString({ fractionalSecondDigits: 6 }));
check("toString frac 9", () => new Temporal.Instant(0n).toString({ fractionalSecondDigits: 9 }));
check("toString frac obj", () => new Temporal.Instant(1200000000n).toString({ fractionalSecondDigits: { toString() { return "auto"; } } }));
check("toString frac 10", () => new Temporal.Instant(0n).toString({ fractionalSecondDigits: 10 }));
check("toString frac -1", () => new Temporal.Instant(0n).toString({ fractionalSecondDigits: -1 }));
check("toString unit min", () => new Temporal.Instant(1999999999n).toString({ smallestUnit: "minute" }));
check("toString unit sec ceil", () => new Temporal.Instant(-1500000000n).toString({ smallestUnit: "second", roundingMode: "ceil" }));
check("toString unit hour rejected", () => new Temporal.Instant(0n).toString({ smallestUnit: "hour" }));
check("toString tz UTC", () => new Temporal.Instant(0n).toString({ timeZone: "UTC" }));
check("toString tz +00:00", () => new Temporal.Instant(0n).toString({ timeZone: "+00:00" }));
check("toString tz -00:00", () => new Temporal.Instant(0n).toString({ timeZone: "-00:00" }));
check("toString tz -05:45", () => new Temporal.Instant(0n).toString({ timeZone: "-05:45" }));
check("toString tz year zero", () => new Temporal.Instant(0n).toString({ timeZone: "0000-01-01T00:00:00Z" }));
check("toString tz num", () => new Temporal.Instant(0n).toString({ timeZone: 0 }));
check("toString null opts", () => new Temporal.Instant(0n).toString(null));
check("valueOf", () => new Temporal.Instant(0n).valueOf());

// 8. Incorrect receivers & cross-realm
for (let bad of [{}, null, undefined, 42, new Date(), new Temporal.PlainDate(2024, 1, 1), Temporal.Instant.prototype]) {
  check("bad receiver epochMs", () => Object.getOwnPropertyDescriptor(Temporal.Instant.prototype, "epochMilliseconds").get.call(bad));
  check("bad receiver epochNs", () => Object.getOwnPropertyDescriptor(Temporal.Instant.prototype, "epochNanoseconds").get.call(bad));
  check("bad receiver add", () => Temporal.Instant.prototype.add.call(bad, { seconds: 1 }));
  check("bad receiver subtract", () => Temporal.Instant.prototype.subtract.call(bad, { seconds: 1 }));
  check("bad receiver round", () => Temporal.Instant.prototype.round.call(bad, "second"));
  check("bad receiver equals", () => Temporal.Instant.prototype.equals.call(bad, "1970-01-01T00:00:00Z"));
  check("bad receiver toString", () => Temporal.Instant.prototype.toString.call(bad));
  check("bad receiver toJSON", () => Temporal.Instant.prototype.toJSON.call(bad));
}

{
  let other = createGlobalObject();
  let inst = new other.Temporal.Instant(-1n);
  print("cross-realm instant:",
    other.Temporal.Instant !== Temporal.Instant,
    other.Temporal.Instant.prototype !== Temporal.Instant.prototype,
    inst instanceof other.Temporal.Instant,
    inst instanceof Temporal.Instant,
    Temporal.Instant.prototype.toString.call(inst),
    Temporal.Instant.from(inst) instanceof Temporal.Instant,
    other.Temporal.Instant.from(new Temporal.Instant(1n)) instanceof other.Temporal.Instant);
}
"#;

const PINNED_NATIVE_GOLDEN: &str = include_str!("finish_07_temporal_instant.golden");

#[test]
fn temporal_instant_matches_pinned_native_jsc() {
    let rust_out = run_rust(PARITY_SCRIPT);
    let golden: Vec<String> = PINNED_NATIVE_GOLDEN.lines().map(str::to_owned).collect();
    assert_eq!(
        rust_out, golden,
        "Rust Temporal.Instant output diverged from recorded pinned NATIVE_JSC golden"
    );
    if let Some(jsc) = native_jsc_path() {
        let native_out = run_native(&jsc, PARITY_SCRIPT);
        assert_eq!(
            rust_out, native_out,
            "Rust Temporal.Instant output diverged from live pinned NATIVE_JSC"
        );
    }
}

#[test]
fn temporal_instant_exposes_no_placeholders_and_survives_gc() {
    let out = run_rust(
        r#"
        print("implemented diff methods:",
          typeof Temporal.Instant.prototype.until,
          typeof Temporal.Instant.prototype.since);
        print("absent cross-type methods:",
          typeof Temporal.Instant.prototype.toZonedDateTimeISO,
          Object.hasOwn(Temporal.Instant.prototype, "toLocaleString"),
          Temporal.Instant.prototype.toLocaleString === Object.prototype.toLocaleString);

        let keep = new Temporal.Instant(-123456789n);
        for (let i = 0; i < 2000; ++i) {
          let tmp = new Temporal.Instant(BigInt(i) * 1000000n);
          tmp.toString();
        }
        print("gc survivor:", keep.toString(), keep.epochMilliseconds, keep.epochNanoseconds);
        "#,
    );
    assert_eq!(
        out,
        [
            "implemented diff methods: function function",
            "absent cross-type methods: function false true",
            "gc survivor: 1969-12-31T23:59:59.876543211Z -124 -123456789",
        ]
    );
}

/// Selected standalone Test262 cases from `early.tsv` for `Temporal.Instant` and `Temporal.PlainDate`.
const EARLY_TSV_TEST262_CASES: &[&str] = &[
    "test/built-ins/Temporal/Instant/from/argument-string.js",
    "test/built-ins/Temporal/Instant/from/argument-wrong-type.js",
    "test/built-ins/Temporal/Instant/prototype/add/argument-duration-max.js",
    "test/built-ins/Temporal/Instant/prototype/add/argument-string.js",
    "test/built-ins/Temporal/Instant/prototype/equals/argument-string-critical-unknown-annotation.js",
    "test/built-ins/Temporal/Instant/prototype/subtract/argument-duration-out-of-range.js",
    "test/built-ins/Temporal/Instant/prototype/subtract/argument-mixed-sign.js",
    "test/built-ins/Temporal/Instant/prototype/toJSON/year-format.js",
    "test/built-ins/Temporal/Instant/prototype/toString/fractionalseconddigits-auto.js",
    "test/built-ins/Temporal/Instant/prototype/toString/fractionalseconddigits-number.js",
    "test/built-ins/Temporal/Instant/prototype/toString/rounding-direction.js",
    "test/built-ins/Temporal/Instant/prototype/toString/timezone-string-year-zero.js",
    "test/built-ins/Temporal/PlainDate/compare/argument-number.js",
    "test/built-ins/Temporal/PlainDate/compare/argument-propertybag-calendar-invalid-iso-string.js",
    "test/built-ins/Temporal/PlainDate/compare/argument-propertybag-calendar-leap-second.js",
    "test/built-ins/Temporal/PlainDate/compare/argument-propertybag-calendar-string.js",
    "test/built-ins/Temporal/PlainDate/compare/argument-string-invalid.js",
    "test/built-ins/Temporal/PlainDate/from/argument-string-calendar-case-insensitive.js",
    "test/built-ins/Temporal/PlainDate/from/argument-string-with-utc-designator.js",
    "test/built-ins/Temporal/PlainDate/prototype/add/argument-propertybag-optional-properties.js",
    "test/built-ins/Temporal/PlainDate/prototype/daysInYear/branding.js",
    "test/built-ins/Temporal/PlainDate/prototype/subtract/makedate-float-arithmetic.js",
    "test/built-ins/Temporal/PlainDate/prototype/subtract/overflow-reject.js",
    "test/built-ins/Temporal/PlainDate/prototype/toString/calendarname-undefined.js",
    "test/built-ins/Temporal/PlainDate/prototype/toString/year-format.js",
    "test/built-ins/Temporal/PlainDate/prototype/year/prop-desc.js",
    "test/built-ins/Temporal/PlainDate/prototype/yearOfWeek/prop-desc.js",
    "test/built-ins/Temporal/Instant/from/argument-zoneddatetime.js",
    "test/built-ins/Temporal/Instant/compare/argument-zoneddatetime.js",
    "test/built-ins/Temporal/Instant/prototype/equals/argument-zoneddatetime.js",
    "test/built-ins/Temporal/Instant/prototype/until/argument-zoneddatetime.js",
    "test/built-ins/Temporal/Instant/prototype/since/argument-zoneddatetime.js",
    "test/built-ins/Temporal/PlainDate/prototype/withCalendar/calendar-temporal-object.js",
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
fn replay_early_tsv_temporal_test262_cases() {
    let Some(webkit) = std::env::var_os("WEBKIT_SOURCE").map(PathBuf::from) else {
        return;
    };
    if !webkit.exists() {
        return;
    }
    let sta = git_show_test262(&webkit, "harness/sta.js");
    let assert_js = git_show_test262(&webkit, "harness/assert.js");
    let helpers = git_show_test262(&webkit, "harness/temporalHelpers.js");
    let native = native_jsc_path();

    for &path in EARLY_TSV_TEST262_CASES {
        let body = git_show_test262(&webkit, path);
        let combined = format!("{sta}\n{assert_js}\n{helpers}\n{body}");
        let rust_out = run_rust(&combined);
        if let Some(jsc) = &native {
            let native_out = run_native(jsc, &combined);
            assert_eq!(rust_out, native_out, "Test262 parity mismatch on {path}");
        }
    }
}
