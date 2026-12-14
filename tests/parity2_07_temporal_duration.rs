// SPDX-License-Identifier: BSD-3-Clause
//! Script-visible parity tests and Test262 replay for `Temporal.Duration`.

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
    std::env::var_os("NATIVE_JSC_BIN")
        .or_else(|| std::env::var_os("NATIVE_JSC"))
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
let dd = Object.getOwnPropertyDescriptor(Temporal, "Duration");
print("Temporal.Duration desc:", dd.writable, dd.enumerable, dd.configurable);
let dp = Object.getOwnPropertyDescriptor(Temporal.Duration, "prototype");
print("Duration.prototype desc:", dp.writable, dp.enumerable, dp.configurable);
print("Duration meta:", Temporal.Duration.length, Temporal.Duration.name,
      Temporal.Duration.from.length, Temporal.Duration.compare.length,
      Temporal.Duration.prototype.constructor === Temporal.Duration,
      Object.prototype.toString.call(new Temporal.Duration()));

for (let name of ["years","months","weeks","days","hours","minutes","seconds",
                  "milliseconds","microseconds","nanoseconds","sign","blank"]) {
  let d = Object.getOwnPropertyDescriptor(Temporal.Duration.prototype, name);
  print("getter " + name + ":", d.enumerable, d.configurable, typeof d.get, d.set === undefined, d.get.name, d.get.length);
}
for (let name of ["with","negated","abs","add","subtract","round","total","toString","toJSON","valueOf"]) {
  let d = Object.getOwnPropertyDescriptor(Temporal.Duration.prototype, name);
  print("method " + name + ":", d.writable, d.enumerable, d.configurable, d.value.length, d.value.name);
}

// 2. Construction, validation, subclassing, Reflect.construct, bound ctor
check("ctor blank", () => new Temporal.Duration());
check("ctor all 10", () => new Temporal.Duration(1, 2, 3, 4, 5, 6, 7, 8, 9, 10));
check("ctor neg", () => new Temporal.Duration(-1, -2, -3, -4, -5, -6, -7, -8, -9, -10));
check("ctor -0", () => {
  let d = new Temporal.Duration(-0, -0, -0, -0, -0, -0, -0, -0, -0, -0);
  return Object.is(d.years, 0) + "," + Object.is(d.nanoseconds, 0) + "," + d.sign + "," + d.blank;
});
check("ctor mixed sign", () => new Temporal.Duration(1, -1));
check("ctor frac", () => new Temporal.Duration(1.5));
check("ctor NaN", () => new Temporal.Duration(NaN));
check("ctor Inf", () => new Temporal.Duration(Infinity));
check("ctor years limit", () => new Temporal.Duration(2 ** 32));
check("ctor years max valid", () => new Temporal.Duration(2 ** 32 - 1));
check("ctor without new", () => Temporal.Duration(1));

class MyDuration extends Temporal.Duration {}
let md = new MyDuration(1, 2);
print("subclass:", md instanceof MyDuration, md instanceof Temporal.Duration,
      Object.getPrototypeOf(md) === MyDuration.prototype, md.toString());

function Target() {}
let rc = Reflect.construct(Temporal.Duration, [0, 0, 0, 5], Target);
print("Reflect.construct:", rc instanceof Target, Object.getPrototypeOf(rc) === Target.prototype, rc.toString());

let BoundDur = Temporal.Duration.bind(null, 0, 0, 0, 0, 3);
let bd = new BoundDur(15);
print("bound ctor:", bd instanceof Temporal.Duration, bd.toString());

{
  let protoRead = false;
  let BadTarget = function () {}.bind();
  Object.defineProperty(BadTarget, "prototype", {
    get() { protoRead = true; return Temporal.Duration.prototype; }
  });
  try { Reflect.construct(Temporal.Duration, [1, -1], BadTarget); } catch (e) {
    print("invalid ctor skips newTarget.prototype:", e.name, protoRead);
  }
}

// 3. Getters, branding, negated, abs, with, valueOf, toJSON
let d1 = new Temporal.Duration(1, 2, 3, 4, 5, 6, 7, 8, 9, 10);
print("fields:", d1.years, d1.months, d1.weeks, d1.days, d1.hours, d1.minutes, d1.seconds,
      d1.milliseconds, d1.microseconds, d1.nanoseconds, d1.sign, d1.blank);
print("negated:", d1.negated().toString(), d1.negated().sign);
print("abs:", d1.negated().abs().toString(), d1.negated().abs().sign);
print("with:", d1.with({ hours: 10, seconds: 0 }).toString());
check("with mixed sign", () => d1.with({ days: -1 }));
check("with empty bag", () => d1.with({}));
check("with non-object", () => d1.with("P1D"));
check("valueOf", () => d1.valueOf());
print("toJSON:", d1.toJSON());
check("branding getter", () => Object.getOwnPropertyDescriptor(Temporal.Duration.prototype, "years").get.call({}));
check("branding negated", () => Temporal.Duration.prototype.negated.call(new Temporal.PlainDate(2024, 1, 1)));

// 4. Duration.from (branded fast path, property bag order, string, errors)
{
  let orig = new Temporal.Duration(1, 2, 3);
  let copy = Temporal.Duration.from(orig);
  print("from branded:", copy !== orig, copy.toString());
}
{
  let order = [];
  let bag = {};
  for (let k of ["years","weeks","seconds","nanoseconds","months","minutes","milliseconds","microseconds","hours","days"]) {
    Object.defineProperty(bag, k, { get() { order.push(k); return 1; } });
  }
  let fromBag = Temporal.Duration.from(bag);
  print("from bag order:", order.join(","), fromBag.toString());
}
check("from string", () => Temporal.Duration.from("-P1Y2M3W4DT5H6M7.123456789S"));
check("from string frac hours", () => Temporal.Duration.from("PT1.5H"));
check("from empty bag", () => Temporal.Duration.from({}));
check("from num", () => Temporal.Duration.from(42));
check("from bad string", () => Temporal.Duration.from("P"));

// 5. add / subtract (balancing, float64 precision, calendar unit rejection)
let t1 = Temporal.Duration.from({ hours: 1, minutes: 30 });
let t2 = Temporal.Duration.from({ minutes: 45, seconds: 30 });
print("add:", t1.add(t2).toString());
print("subtract:", t1.subtract(t2).toString());
print("subtract flip:", t2.subtract(t1).toString());
check("add calendar rejects", () => new Temporal.Duration(1).add({ days: 1 }));
check("add max safe us", () => new Temporal.Duration(0, 0, 0, 0, 0, 0, 0, 0, Number.MAX_SAFE_INTEGER, 0).add({ microseconds: 1 }).toString());

// 6. compare (pure time, days, PlainDate relativeTo, string/bag/fixed-offset relativeTo)
print("compare time:", Temporal.Duration.compare("PT1H", "PT60M"),
      Temporal.Duration.compare("PT1H1S", "PT60M"),
      Temporal.Duration.compare("PT59M", "PT1H"));
print("compare days:", Temporal.Duration.compare("P1D", "PT24H"));
check("compare cal no rel", () => Temporal.Duration.compare("P1M", "P30D"));
print("compare cal feb:", Temporal.Duration.compare("P1M", "P30D", { relativeTo: "2023-02-01" }));
print("compare cal jan:", Temporal.Duration.compare("P1M", "P30D", { relativeTo: new Temporal.PlainDate(2023, 1, 1) }));
print("compare cal bag:", Temporal.Duration.compare("P1Y", "P365D", { relativeTo: { year: 2024, month: 1, day: 1 } }));
print("compare cal fixed tz:", Temporal.Duration.compare("P1M", "P30D", { relativeTo: "2024-02-01T12:00:00+02:00[+02:00]" }));
check("compare wrong offset:", () => Temporal.Duration.compare("P1M", "P30D", { relativeTo: "2024-02-01T12:00:00+01:00[+02:00]" }));

// 7. round (units, increments, modes, relativeTo, bubbling, option order)
let rd = Temporal.Duration.from({ hours: 1, minutes: 30, seconds: 45, milliseconds: 500 });
print("round string:", rd.round("minute").toString());
print("round floor:", rd.round({ smallestUnit: "minute", roundingMode: "floor" }).toString());
print("round ceil:", rd.round({ smallestUnit: "minute", roundingMode: "ceil" }).toString());
print("round inc 15m:", rd.round({ smallestUnit: "minute", roundingIncrement: 15, roundingMode: "halfExpand" }).toString());
print("round largest sec:", rd.round({ largestUnit: "second" }).toString());
print("round neg halfExpand:", rd.negated().round({ smallestUnit: "second", roundingMode: "halfExpand" }).toString());
print("round neg floor:", rd.negated().round({ smallestUnit: "second", roundingMode: "floor" }).toString());
print("round rel months:", Temporal.Duration.from({ days: 400 }).round({ largestUnit: "year", relativeTo: "2020-01-01" }).toString());
print("round rel bubble:", Temporal.Duration.from({ months: 11, days: 20 }).round({ smallestUnit: "month", largestUnit: "year", relativeTo: "2020-01-01" }).toString());
check("round no units", () => rd.round({}));
check("round undef", () => rd.round());
check("round bad inc", () => rd.round({ smallestUnit: "minute", roundingIncrement: 7 }));

// 8. total (pure time, PlainDate relativeTo, fractional months/years)
print("total min:", Temporal.Duration.from({ hours: 1, minutes: 30 }).total("minute"));
print("total days:", Temporal.Duration.from({ hours: 36 }).total({ unit: "days" }));
print("total rel months:", Temporal.Duration.from({ days: 45 }).total({ unit: "month", relativeTo: "2023-01-01" }));
print("total rel years:", Temporal.Duration.from({ months: 11, days: 396 }).total({ unit: "years", relativeTo: "2020-01-01" }));
check("total no unit", () => rd.total({}));
check("total cal no rel", () => Temporal.Duration.from({ months: 1 }).total("days"));

// 9. toString options (fractionalSecondDigits, smallestUnit, roundingMode)
let sd = new Temporal.Duration(1, 2, 3, 4, 5, 6, 7, 987, 654, 321);
print("toString auto:", sd.toString());
print("toString d0:", sd.toString({ fractionalSecondDigits: 0 }));
print("toString d3:", sd.toString({ fractionalSecondDigits: 3 }));
print("toString d9:", sd.toString({ fractionalSecondDigits: 9 }));
print("toString ms ceil:", sd.toString({ smallestUnit: "millisecond", roundingMode: "ceil" }));
print("toString sec halfExpand:", sd.toString({ smallestUnit: "second", roundingMode: "halfExpand" }));
print("toString neg floor:", sd.negated().toString({ smallestUnit: "second", roundingMode: "floor" }));
check("toString minute rejects", () => sd.toString({ smallestUnit: "minute" }));
check("toString bad digits", () => sd.toString({ fractionalSecondDigits: 10 }));

// 10. Cross-realm & PlainDate/Instant integration
{
  let other = createGlobalObject();
  let od = new other.Temporal.Duration(0, 0, 0, 5);
  print("cross-realm:",
    other.Temporal.Duration !== Temporal.Duration,
    od instanceof other.Temporal.Duration,
    od instanceof Temporal.Duration,
    Temporal.Duration.prototype.toString.call(od),
    Temporal.Duration.from(od) instanceof Temporal.Duration,
    new Temporal.PlainDate(2024, 2, 27).add(od).toString(),
    new Temporal.Instant(0n).add(new Temporal.Duration(0, 0, 0, 0, 1)).toString());
}
"#;

#[test]
fn temporal_duration_matches_pinned_native_jsc() {
    let rust_out = run_rust(PARITY_SCRIPT);
    assert!(
        rust_out.len() > 70,
        "expected full parity output, got {} lines",
        rust_out.len()
    );
    if let Some(jsc) = native_jsc_path() {
        let native_out = run_native(&jsc, PARITY_SCRIPT);
        assert_eq!(
            rust_out, native_out,
            "Rust Temporal.Duration output diverged from live pinned NATIVE_JSC"
        );
    }
}

#[test]
fn temporal_duration_survives_gc() {
    let out = run_rust(
        r#"
        let keep = new Temporal.Duration(1, 2, 3, 4, 5, 6, 7, 8, 9, 10);
        for (let i = 0; i < 2000; ++i) {
          let tmp = new Temporal.Duration(0, 0, 0, i % 30, i % 24, i % 60, i % 60);
          tmp.toString();
        }
        print("gc survivor:", keep.toString(), keep.years, keep.nanoseconds, keep.sign, keep.blank);
        "#,
    );
    assert_eq!(out, ["gc survivor: P1Y2M3W4DT5H6M7.00800901S 1 10 1 false"]);
}

const DURATION_TEST262_CASES: &[&str] = &[
    "test/built-ins/Temporal/Duration/compare/argument-duration-max.js",
    "test/built-ins/Temporal/Duration/compare/relativeto-propertybag-invalid.js",
    "test/built-ins/Temporal/Duration/compare/relativeto-argument-propertybag-calendar-invalid-iso-string.js",
    "test/built-ins/Temporal/Duration/fractional-throws-rangeerror.js",
    "test/built-ins/Temporal/Duration/from/argument-duration-out-of-range.js",
    "test/built-ins/Temporal/Duration/from/argument-duration-precision-exact-numerical-values.js",
    "test/built-ins/Temporal/Duration/prototype/add/argument-duration-precision-exact-numerical-values.js",
    "test/built-ins/Temporal/Duration/prototype/add/float64-representable-integer.js",
    "test/built-ins/Temporal/Duration/prototype/add/negative-infinity-throws-rangeerror.js",
    "test/built-ins/Temporal/Duration/prototype/add/result-out-of-range-2.js",
    "test/built-ins/Temporal/Duration/prototype/blank/prop-desc.js",
    "test/built-ins/Temporal/Duration/prototype/months/basic.js",
    "test/built-ins/Temporal/Duration/prototype/negated/builtin.js",
    "test/built-ins/Temporal/Duration/prototype/round/relativeto-propertybag-timezone-string-year-zero.js",
    "test/built-ins/Temporal/Duration/prototype/round/relativeto-propertybag-timezone-wrong-type.js",
    "test/built-ins/Temporal/Duration/prototype/round/relativeto-string-wrong-offset.js",
    "test/built-ins/Temporal/Duration/prototype/round/valid-increments.js",
    "test/built-ins/Temporal/Duration/prototype/toJSON/options.js",
    "test/built-ins/Temporal/Duration/prototype/toString/fractionalseconddigits-invalid-string.js",
    "test/built-ins/Temporal/Duration/prototype/toString/fractionalseconddigits-out-of-range.js",
    "test/built-ins/Temporal/Duration/prototype/toString/precision.js",
    "test/built-ins/Temporal/Duration/prototype/toString/roundingmode-floor.js",
    "test/built-ins/Temporal/Duration/prototype/toString/roundingmode-invalid-string.js",
    "test/built-ins/Temporal/Duration/prototype/total/balances-days-up-to-both-years-and-months.js",
    "test/built-ins/Temporal/Duration/prototype/total/calendar-possibly-required.js",
    "test/built-ins/Temporal/Duration/prototype/total/relativeto-argument-string-calendar-invalid-iso-string.js",
    "test/built-ins/Temporal/Duration/prototype/total/relativeto-plaindate-large-time-component-out-of-range.js",
    "test/built-ins/Temporal/Duration/prototype/total/relativeto-propertybag-timezone-string-year-zero.js",
    "test/built-ins/Temporal/Duration/compare/relativeto-string-limits.js",
    "test/built-ins/Temporal/Duration/compare/throws-when-target-zoned-date-time-outside-valid-limits.js",
    "test/built-ins/Temporal/Duration/prototype/round/case-where-relativeto-affects-rounding-mode-half-even.js",
    "test/built-ins/Temporal/Duration/prototype/round/next-day-out-of-range.js",
    "test/built-ins/Temporal/Duration/prototype/round/relativeto-string-limits.js",
    "test/built-ins/Temporal/Duration/prototype/total/relativeto-string-limits.js",
    "test/built-ins/Temporal/Duration/prototype/total/throws-if-target-nanoseconds-outside-valid-limits.js",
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
fn replay_duration_test262_cases() {
    let Some(webkit) = std::env::var_os("WEBKIT_SOURCE")
        .map(PathBuf::from)
        .filter(|p| p.exists())
    else {
        return;
    };
    let sta = git_show_test262(&webkit, "harness/sta.js");
    let assert_js = git_show_test262(&webkit, "harness/assert.js");
    let helpers = git_show_test262(&webkit, "harness/temporalHelpers.js");
    let native = native_jsc_path();

    for &path in DURATION_TEST262_CASES {
        let body = git_show_test262(&webkit, path);
        let combined = format!("{sta}\n{assert_js}\n{helpers}\n{body}");
        let rust_out = run_rust(&combined);
        if let Some(jsc) = &native {
            let native_out = run_native(jsc, &combined);
            assert_eq!(rust_out, native_out, "Test262 parity mismatch on {path}");
        }
    }
}

#[cfg(feature = "system-icu")]
const NAMED_ZONE_DURATION_SCRIPT: &str = r#"
function check(label, fn) {
  try {
    print(label, "OK", String(fn()));
  } catch (e) {
    print(label, "ERR", e.name);
  }
}

const p1d = Temporal.Duration.from("P1D");
const m1d = Temporal.Duration.from("-P1D");

// Core zone.js contract: named-zone strings, branded ZonedDateTime, and property bags
for (const [tag, rel] of [
  ["ny-spring-str", "2024-03-10T00:00[America/New_York]"],
  ["ny-spring-zdt", Temporal.ZonedDateTime.from("2024-03-10T00:00[America/New_York]")],
  ["ny-spring-bag", { year: 2024, month: 3, day: 10, timeZone: "America/New_York" }],
  ["ny-fall-str", "2024-11-03T00:00[America/New_York]"],
  ["ny-fall-zdt", Temporal.ZonedDateTime.from("2024-11-03T00:00[America/New_York]")],
  ["ny-fall-bag", { year: 2024, month: 11, day: 3, timeZone: "America/New_York" }],
  ["utc-str", "2024-03-10T00:00[UTC]"],
  ["utc-zdt", Temporal.ZonedDateTime.from("2024-03-10T00:00[UTC]")],
]) {
  check(tag + " total P1D->h", () => p1d.total({ unit: "hour", relativeTo: rel }));
  check(tag + " total PT24H->d", () => Temporal.Duration.from("PT24H").total({ unit: "day", relativeTo: rel }));
  check(tag + " cmp P1D vs PT24H", () => Temporal.Duration.compare(p1d, "PT24H", { relativeTo: rel }));
  check(tag + " round PT24H day", () => Temporal.Duration.from("PT24H").round({ largestUnit: "day", relativeTo: rel }));
  check(tag + " round PT13H ceil 12h", () => Temporal.Duration.from("PT13H").round({
    largestUnit: "day",
    smallestUnit: "hour",
    roundingIncrement: 12,
    roundingMode: "ceil",
    relativeTo: rel,
  }));
}

// Negative durations across DST transitions
check("neg spring total", () => m1d.total({ unit: "hour", relativeTo: "2024-03-11T00:00[America/New_York]" }));
check("neg fall total", () => m1d.total({ unit: "hour", relativeTo: "2024-11-04T00:00[America/New_York]" }));
check("neg spring round", () => Temporal.Duration.from("-PT24H").round({ largestUnit: "day", relativeTo: "2024-03-11T00:00[America/New_York]" }));
check("neg fall round", () => Temporal.Duration.from("-PT24H").round({ largestUnit: "day", relativeTo: "2024-11-04T00:00[America/New_York]" }));

// Fall-back fold: 1st (-07:00) vs 2nd (-08:00) occurrence in America/Vancouver
const fold1 = Temporal.ZonedDateTime.from("2020-11-01T01:30-07:00[America/Vancouver]");
const fold2 = Temporal.ZonedDateTime.from("2020-11-01T01:30-08:00[America/Vancouver]");
check("fold1 P1D->h", () => p1d.total({ unit: "hour", relativeTo: fold1 }));
check("fold2 P1D->h", () => p1d.total({ unit: "hour", relativeTo: fold2 }));
check("fold1 -P1D->h", () => m1d.total({ unit: "hour", relativeTo: fold1 }));
check("fold2 -P1D->h", () => m1d.total({ unit: "hour", relativeTo: fold2 }));
check("fold1 PT24H round d", () => Temporal.Duration.from("PT24H").round({ largestUnit: "day", relativeTo: fold1 }));
check("fold2 PT24H round d", () => Temporal.Duration.from("PT24H").round({ largestUnit: "day", relativeTo: fold2 }));

// Midnight gap start-of-day (America/Sao_Paulo 2018-11-04) and IDL skipped day (Pacific/Apia 2011-12-30)
check("saopaulo str P1D->h", () => p1d.total({ unit: "hour", relativeTo: "2018-11-04[America/Sao_Paulo]" }));
check("saopaulo bag P1D->h", () => p1d.total({ unit: "hour", relativeTo: { year: 2018, month: 11, day: 4, timeZone: "America/Sao_Paulo" } }));
check("apia P1D->h", () => p1d.total({ unit: "hour", relativeTo: "2011-12-29T12:00[Pacific/Apia]" }));
check("apia P2D->h", () => Temporal.Duration.from("P2D").total({ unit: "hour", relativeTo: "2011-12-29T12:00[Pacific/Apia]" }));
check("apia PT24H->d", () => Temporal.Duration.from("PT24H").total({ unit: "day", relativeTo: "2011-12-29T12:00[Pacific/Apia]" }));
check("apia PT12H round d", () => Temporal.Duration.from("PT12H").round({ largestUnit: "day", smallestUnit: "day", relativeTo: "2011-12-29T12:00[Pacific/Apia]" }));

// Sub-minute offset (Africa/Monrovia) and eraYear/calendar property bag validation
check("monrovia cmp", () => Temporal.Duration.compare("P1D", "PT24H", { relativeTo: "1970-01-01T00:00-00:44[Africa/Monrovia]" }));
check("monrovia exact err", () => Temporal.Duration.compare("P1D", "PT24H", { relativeTo: "1970-01-01T00:00-00:44:00[Africa/Monrovia]" }));
check("gregory eraYear Infinity", () => p1d.total({ unit: "day", relativeTo: { era: "ad", eraYear: Infinity, month: 5, day: 2, calendar: "gregory" } }));

// Negative controls: invalid zone and mismatched offset
check("bad zone str", () => p1d.total({ unit: "hour", relativeTo: "2024-03-10T00:00[Mars/Olympus]" }));
check("bad zone bag", () => p1d.total({ unit: "hour", relativeTo: { year: 2024, month: 3, day: 10, timeZone: "Mars/Olympus" } }));
check("wrong offset str", () => p1d.total({ unit: "hour", relativeTo: "2024-03-10T00:00-04:00[America/New_York]" }));
check("wrong offset bag", () => p1d.total({ unit: "hour", relativeTo: { year: 2024, month: 3, day: 10, hour: 0, offset: "-04:00", timeZone: "America/New_York" } }));
"#;

#[cfg(feature = "system-icu")]
#[test]
fn temporal_duration_named_zones_and_dst_match_native() {
    let rust_out = run_rust(NAMED_ZONE_DURATION_SCRIPT);
    assert!(rust_out.contains(&"ny-spring-str total P1D->h OK 23".to_owned()));
    assert!(rust_out.contains(&"ny-spring-zdt total P1D->h OK 23".to_owned()));
    assert!(rust_out.contains(&"ny-spring-bag total P1D->h OK 23".to_owned()));
    assert!(rust_out.contains(&"ny-fall-str total P1D->h OK 25".to_owned()));
    assert!(rust_out.contains(&"ny-fall-zdt total P1D->h OK 25".to_owned()));
    assert!(rust_out.contains(&"ny-fall-bag total P1D->h OK 25".to_owned()));
    assert!(rust_out.contains(&"utc-str total P1D->h OK 24".to_owned()));
    assert!(rust_out.contains(&"utc-zdt total P1D->h OK 24".to_owned()));
    assert!(rust_out.contains(&"bad zone str ERR RangeError".to_owned()));
    assert!(rust_out.contains(&"wrong offset str ERR RangeError".to_owned()));
    assert!(rust_out.contains(&"gregory eraYear Infinity ERR RangeError".to_owned()));
    if let Some(jsc) = native_jsc_path() {
        let native_out = run_native(&jsc, NAMED_ZONE_DURATION_SCRIPT);
        assert_eq!(
            rust_out, native_out,
            "Rust named-zone Temporal.Duration output diverged from live pinned NATIVE_JSC"
        );
    }
}

#[cfg(feature = "system-icu")]
const INTL402_DURATION_TEST262_CASES: &[&str] = &[
    "test/intl402/Temporal/Duration/compare/relativeto-hour.js",
    "test/intl402/Temporal/Duration/compare/relativeto-sub-minute-offset.js",
    "test/intl402/Temporal/Duration/compare/twenty-five-hour-day.js",
    "test/intl402/Temporal/Duration/prototype/round/adjust-rounded-duration-days.js",
    "test/intl402/Temporal/Duration/prototype/round/dst-balancing-result.js",
    "test/intl402/Temporal/Duration/prototype/round/dst-rounding-result.js",
    "test/intl402/Temporal/Duration/prototype/round/relativeto-dst-back-transition.js",
    "test/intl402/Temporal/Duration/prototype/round/relativeto-infinity-throws-rangeerror.js",
    "test/intl402/Temporal/Duration/prototype/round/relativeto-string-datetime.js",
    "test/intl402/Temporal/Duration/prototype/round/relativeto-sub-minute-offset.js",
    "test/intl402/Temporal/Duration/prototype/round/rounding-increment-relativeto.js",
    "test/intl402/Temporal/Duration/prototype/round/rounding-with-largestunit.js",
    "test/intl402/Temporal/Duration/prototype/total/dst-balancing-result.js",
    "test/intl402/Temporal/Duration/prototype/total/dst-day-length.js",
    "test/intl402/Temporal/Duration/prototype/total/dst-rounding-result.js",
    "test/intl402/Temporal/Duration/prototype/total/relativeto-dst-back-transition.js",
    "test/intl402/Temporal/Duration/prototype/total/relativeto-infinity-throws-rangeerror.js",
    "test/intl402/Temporal/Duration/prototype/total/relativeto-string-datetime.js",
    "test/intl402/Temporal/Duration/prototype/total/relativeto-sub-minute-offset.js",
];

#[cfg(feature = "system-icu")]
#[test]
fn replay_intl402_duration_test262_cases() {
    let Some(webkit) = std::env::var_os("WEBKIT_SOURCE")
        .map(PathBuf::from)
        .filter(|p| p.exists())
    else {
        return;
    };
    let sta = git_show_test262(&webkit, "harness/sta.js");
    let assert_js = git_show_test262(&webkit, "harness/assert.js");
    let compare_array = git_show_test262(&webkit, "harness/compareArray.js");
    let helpers = git_show_test262(&webkit, "harness/temporalHelpers.js");
    let native = native_jsc_path();

    for &path in INTL402_DURATION_TEST262_CASES {
        let body = git_show_test262(&webkit, path);
        let combined = format!("{sta}\n{assert_js}\n{compare_array}\n{helpers}\n{body}");
        let rust_out = run_rust(&combined);
        if let Some(jsc) = &native {
            let native_out = run_native(jsc, &combined);
            assert_eq!(rust_out, native_out, "Test262 parity mismatch on {path}");
        }
    }
}
