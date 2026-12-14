// SPDX-License-Identifier: BSD-3-Clause
//! Script-visible parity tests, GC coverage, and focused Test262 replay for `Temporal.PlainDateTime`.

use jsc_rs::compiler::{Script, compile};
use std::path::PathBuf;
use std::process::Command;

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).expect("compile parity script")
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
        .expect("execute parity script");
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
let d = Object.getOwnPropertyDescriptor(Temporal, "PlainDateTime");
print("Temporal.PlainDateTime desc:", d.writable, d.enumerable, d.configurable);
let p = Object.getOwnPropertyDescriptor(Temporal.PlainDateTime, "prototype");
print("PlainDateTime.prototype desc:", p.writable, p.enumerable, p.configurable);
print("PlainDateTime meta:", Temporal.PlainDateTime.length, Temporal.PlainDateTime.name,
      Temporal.PlainDateTime.from.length, Temporal.PlainDateTime.compare.length,
      Temporal.PlainDateTime.prototype.constructor === Temporal.PlainDateTime,
      Object.prototype.toString.call(new Temporal.PlainDateTime(2024, 2, 29)));

for (let name of ["calendarId","era","eraYear","year","month","monthCode","day",
                  "hour","minute","second","millisecond","microsecond","nanosecond",
                  "dayOfWeek","dayOfYear","weekOfYear","yearOfWeek",
                  "daysInWeek","daysInMonth","daysInYear","monthsInYear","inLeapYear"]) {
  let desc = Object.getOwnPropertyDescriptor(Temporal.PlainDateTime.prototype, name);
  print("getter " + name + ":", desc.enumerable, desc.configurable, typeof desc.get, desc.set === undefined, desc.get.name, desc.get.length);
}
for (let name of ["with","withPlainTime","withCalendar","add","subtract","until","since",
                  "round","equals","toString","toJSON","valueOf","toPlainDate","toPlainTime"]) {
  let desc = Object.getOwnPropertyDescriptor(Temporal.PlainDateTime.prototype, name);
  print("method " + name + ":", desc.writable, desc.enumerable, desc.configurable, desc.value.length, desc.value.name);
}

// 2. Construction, limits, subclassing, Reflect.construct, bound ctor
check("ctor date only", () => new Temporal.PlainDateTime(2024, 2, 29));
check("ctor full", () => new Temporal.PlainDateTime(2024, 2, 29, 12, 34, 56, 789, 123, 456, "iso8601"));
check("ctor undef time gaps", () => new Temporal.PlainDateTime(2024, 1, 2, undefined, 30, undefined, 5));
check("ctor min", () => new Temporal.PlainDateTime(-271821, 4, 19, 0, 0, 0, 0, 0, 1));
check("ctor below min", () => new Temporal.PlainDateTime(-271821, 4, 19, 0, 0, 0, 0, 0, 0));
check("ctor max", () => new Temporal.PlainDateTime(275760, 9, 13, 23, 59, 59, 999, 999, 999));
check("ctor above max", () => new Temporal.PlainDateTime(275760, 9, 14, 0, 0, 0));
check("ctor bad hour", () => new Temporal.PlainDateTime(2024, 1, 1, 24));
check("ctor bad cal", () => new Temporal.PlainDateTime(2024, 1, 1, 0, 0, 0, 0, 0, 0, "invalid"));
check("ctor without new", () => Temporal.PlainDateTime(2024, 1, 1));

class MyDateTime extends Temporal.PlainDateTime {}
let mdt = new MyDateTime(2024, 6, 15, 9, 30);
print("subclass:", mdt instanceof MyDateTime, mdt instanceof Temporal.PlainDateTime,
      Object.getPrototypeOf(mdt) === MyDateTime.prototype, mdt.toString());

function Target() {}
let rc = Reflect.construct(Temporal.PlainDateTime, [2024, 3, 10, 8, 15], Target);
print("Reflect.construct:", rc instanceof Target, Object.getPrototypeOf(rc) === Target.prototype, rc.toString());

let BoundDT = Temporal.PlainDateTime.bind(null, 2024, 12, 31);
let bdt = new BoundDT(23, 59);
print("bound ctor:", bdt instanceof Temporal.PlainDateTime, bdt.toString());

{
  let protoRead = false;
  let BadTarget = function () {}.bind();
  Object.defineProperty(BadTarget, "prototype", {
    get() { protoRead = true; return Temporal.PlainDateTime.prototype; }
  });
  try { Reflect.construct(Temporal.PlainDateTime, [2024, 2, 30], BadTarget); } catch (e) {
    print("invalid ctor skips newTarget.prototype:", e.name, protoRead);
  }
}

// 3. Accessors, branding, valueOf, toJSON
let dt = new Temporal.PlainDateTime(2024, 2, 29, 13, 45, 59, 123, 456, 789);
print("fields:", dt.calendarId, dt.era, dt.eraYear, dt.year, dt.month, dt.monthCode, dt.day,
      dt.hour, dt.minute, dt.second, dt.millisecond, dt.microsecond, dt.nanosecond,
      dt.dayOfWeek, dt.dayOfYear, dt.weekOfYear, dt.yearOfWeek,
      dt.daysInWeek, dt.daysInMonth, dt.daysInYear, dt.monthsInYear, dt.inLeapYear);
print("toJSON:", dt.toJSON());
check("valueOf", () => dt.valueOf());
check("branding getter", () => Object.getOwnPropertyDescriptor(Temporal.PlainDateTime.prototype, "year").get.call({}));
check("branding toPlainDate", () => Temporal.PlainDateTime.prototype.toPlainDate.call(new Temporal.PlainDate(2024, 1, 1)));

// 4. from, compare, equals, date/time/Duration conversions
check("from string", () => Temporal.PlainDateTime.from("2024-02-29T13:45:59.123456789"));
check("from date string", () => Temporal.PlainDateTime.from("2024-02-29"));
check("from offset string", () => Temporal.PlainDateTime.from("2024-02-29T13:45+02:00"));
check("from Z rejects", () => Temporal.PlainDateTime.from("2024-02-29T13:45Z"));
check("from PlainDate", () => Temporal.PlainDateTime.from(new Temporal.PlainDate(2024, 2, 29)));
check("from bag constrain", () => Temporal.PlainDateTime.from({ year: 2024, month: 2, day: 31, hour: 25 }));
check("from bag reject", () => Temporal.PlainDateTime.from({ year: 2024, month: 2, day: 31 }, { overflow: "reject" }));
{
  let order = [];
  let bag = {};
  for (let k of ["year","second","nanosecond","monthCode","month","minute","millisecond","microsecond","hour","day","calendar"]) {
    Object.defineProperty(bag, k, {
      get() {
        order.push(k);
        if (k === "calendar") return "iso8601";
        if (k === "monthCode") return "M02";
        if (k === "year") return 2024;
        if (k === "month") return 2;
        return 1;
      }
    });
  }
  let r = Temporal.PlainDateTime.from(bag);
  print("from bag order:", order.join(","), r.toString());
}

print("toPlainDate:", dt.toPlainDate() instanceof Temporal.PlainDate, dt.toPlainDate().toString());
print("toPlainTime:", dt.toPlainTime() instanceof Temporal.PlainTime, dt.toPlainTime().toString());
print("PlainDate.from(pdt):", Temporal.PlainDate.from(dt).toString());
print("PlainTime.from(pdt):", Temporal.PlainTime.from(dt).toString());
print("PlainDate.toPlainDateTime():", new Temporal.PlainDate(2024, 2, 29).toPlainDateTime().toString());
print("PlainDate.toPlainDateTime(t):", new Temporal.PlainDate(2024, 2, 29).toPlainDateTime("15:30:45").toString());
print("withPlainTime():", dt.withPlainTime().toString());
print("withPlainTime(t):", dt.withPlainTime({ hour: 6, minute: 15 }).toString());
print("withCalendar:", dt.withCalendar("iso8601").toString());
print("Duration total rel pdt:", new Temporal.Duration(0, 1, 0, 15).total({ unit: "month", relativeTo: new Temporal.PlainDateTime(2024, 1, 1, 12, 0) }));

print("compare:", Temporal.PlainDateTime.compare("2024-01-01T10:00", "2024-01-01T11:00"),
      Temporal.PlainDateTime.compare(dt, "2024-02-29T13:45:59.123456789"),
      Temporal.PlainDateTime.compare("2024-01-02T00:00", "2024-01-01T23:59"));
print("equals:", dt.equals("2024-02-29T13:45:59.123456789"), dt.equals("2024-02-29T13:45:59"));

// 5. with, add, subtract, until, since, round, toString options
print("with:", dt.with({ day: 1, hour: 0, nanosecond: 0 }).toString());
check("with pdt rejects", () => dt.with(dt));
check("with calendar rejects", () => dt.with({ day: 1, calendar: "iso8601" }));
print("add:", dt.add({ months: 1, hours: 12 }).toString());
print("subtract:", dt.subtract({ days: 1, hours: 15 }).toString());
check("add reject", () => new Temporal.PlainDateTime(2024, 1, 31, 12, 0).add({ months: 1 }, { overflow: "reject" }));

let dt1 = new Temporal.PlainDateTime(2020, 1, 31, 9, 0);
let dt2 = new Temporal.PlainDateTime(2024, 3, 15, 14, 30, 15);
print("until default:", dt1.until(dt2).toString());
print("since default:", dt2.since(dt1).toString());
print("until year:", dt1.until(dt2, { largestUnit: "year" }).toString());
print("until round min ceil:", dt1.until(dt2, { largestUnit: "hour", smallestUnit: "minute", roundingMode: "ceil" }).toString());
print("since round min ceil:", dt2.since(dt1, { largestUnit: "hour", smallestUnit: "minute", roundingMode: "ceil" }).toString());

print("round day:", new Temporal.PlainDateTime(2024, 2, 29, 12, 0).round("day").toString());
print("round hour:", new Temporal.PlainDateTime(2024, 2, 29, 23, 45).round("hour").toString());
print("round inc 15m:", new Temporal.PlainDateTime(2024, 2, 29, 12, 22, 30).round({ smallestUnit: "minute", roundingIncrement: 15 }).toString());
check("round month rejects", () => dt.round("month"));
check("round day inc 2 rejects", () => dt.round({ smallestUnit: "day", roundingIncrement: 2 }));

print("toString cal always:", dt.toString({ calendarName: "always", fractionalSecondDigits: 3 }));
print("toString minute:", dt.toString({ smallestUnit: "minute" }));
print("toString midnight rollover:", new Temporal.PlainDateTime(2024, 2, 29, 23, 59, 59, 999).toString({ smallestUnit: "second", roundingMode: "ceil" }));
check("toString hour rejects", () => dt.toString({ smallestUnit: "hour" }));

// 6. Cross-realm
{
  let other = createGlobalObject();
  let odt = new other.Temporal.PlainDateTime(2024, 5, 1, 10, 20);
  print("cross-realm:",
    other.Temporal.PlainDateTime !== Temporal.PlainDateTime,
    odt instanceof other.Temporal.PlainDateTime,
    odt instanceof Temporal.PlainDateTime,
    Temporal.PlainDateTime.prototype.toString.call(odt),
    Temporal.PlainDateTime.from(odt) instanceof Temporal.PlainDateTime,
    Temporal.PlainDateTime.prototype.toPlainDate.call(odt) instanceof Temporal.PlainDate,
    Temporal.PlainDateTime.prototype.toPlainTime.call(odt) instanceof Temporal.PlainTime);
}
"#;

#[test]
fn temporal_plain_date_time_matches_pinned_native_jsc() {
    let rust_out = run_rust(PARITY_SCRIPT);
    assert!(rust_out.len() > 80);
    if let Some(jsc) = native_jsc_path() {
        let native_out = run_native(&jsc, PARITY_SCRIPT);
        assert_eq!(
            rust_out, native_out,
            "Rust Temporal.PlainDateTime output diverged from live pinned NATIVE_JSC"
        );
    }
}

#[test]
fn temporal_plain_date_time_survives_gc() {
    let out = run_rust(
        r#"
        let keep = new Temporal.PlainDateTime(2024, 2, 29, 12, 34, 56, 789, 123, 456);
        for (let i = 0; i < 2000; ++i) {
          let tmp = new Temporal.PlainDateTime(2024, 1, (i % 28) + 1, i % 24, i % 60);
          tmp.toString();
        }
        print("gc survivor:", keep.toString(), keep.year, keep.hour, keep.nanosecond, keep.inLeapYear);
        "#,
    );
    assert_eq!(
        out,
        ["gc survivor: 2024-02-29T12:34:56.789123456 2024 12 456 true"]
    );
}

const FOCUSED_TEST262_CASES: &[&str] = &[
    "test/built-ins/Temporal/PlainDateTime/from/argument-plaindate.js",
    "test/built-ins/Temporal/PlainDateTime/from/argument-string-with-utc-designator.js",
    "test/built-ins/Temporal/PlainDateTime/prototype/add/argument-string-negative-fractional-units.js",
    "test/built-ins/Temporal/PlainDateTime/prototype/equals/argument-string-calendar-annotation.js",
    "test/built-ins/Temporal/PlainDateTime/prototype/round/roundingincrement-non-integer.js",
    "test/built-ins/Temporal/PlainDateTime/prototype/since/largestunit-invalid-string.js",
    "test/built-ins/Temporal/PlainDateTime/prototype/toPlainDate/basic.js",
    "test/built-ins/Temporal/PlainDateTime/prototype/toPlainTime/basic.js",
    "test/built-ins/Temporal/PlainDateTime/prototype/toString/fractionalseconddigits-out-of-range.js",
    "test/built-ins/Temporal/PlainDateTime/prototype/until/branding.js",
    "test/built-ins/Temporal/PlainDateTime/prototype/with/argument-not-object.js",
    "test/built-ins/Temporal/PlainDateTime/prototype/withPlainTime/argument-string-no-implicit-midnight.js",
    "test/built-ins/Temporal/PlainDate/prototype/toPlainDateTime/builtin.js",
    "test/built-ins/Temporal/PlainDate/prototype/toPlainDateTime/argument-wrong-type.js",
    "test/built-ins/Temporal/Duration/prototype/total/relativeto-plaindatetime.js",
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
fn replay_focused_plain_date_time_test262_cases() {
    let Some(webkit) = std::env::var_os("WEBKIT_SOURCE")
        .map(PathBuf::from)
        .filter(|p| p.exists())
    else {
        return;
    };
    let sta = git_show_test262(&webkit, "harness/sta.js");
    let assert_js = git_show_test262(&webkit, "harness/assert.js");
    let temporal_helpers = git_show_test262(&webkit, "harness/temporalHelpers.js");
    let native = native_jsc_path();

    for &path in FOCUSED_TEST262_CASES {
        let body = git_show_test262(&webkit, path);
        let combined = format!("{sta}\n{assert_js}\n{temporal_helpers}\n{body}");
        let rust_out = run_rust(&combined);
        if let Some(jsc) = &native {
            let native_out = run_native(jsc, &combined);
            assert_eq!(rust_out, native_out, "Test262 parity mismatch on {path}");
        }
    }
}
