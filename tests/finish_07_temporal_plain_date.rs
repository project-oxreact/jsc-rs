// SPDX-License-Identifier: BSD-3-Clause
//! Script-visible tests and paired native-JSC evidence for `Temporal.PlainDate` (ISO 8601).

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
    if let Ok(path) = std::env::var("NATIVE_JSC") {
        let p = PathBuf::from(path);
        if p.exists() {
            return Some(p);
        }
    }
    let fallback = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../native-jsc");
    fallback.exists().then_some(fallback)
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

// 1. Namespace and constructor/prototype descriptors
print("typeof Temporal:", typeof Temporal);
print("tag Temporal:", Object.prototype.toString.call(Temporal));
print("Temporal proto:", Object.getPrototypeOf(Temporal) === Object.prototype);
let td = Object.getOwnPropertyDescriptor(globalThis, "Temporal");
print("global Temporal desc:", td.writable, td.enumerable, td.configurable);
let pd = Object.getOwnPropertyDescriptor(Temporal, "PlainDate");
print("Temporal.PlainDate desc:", pd.writable, pd.enumerable, pd.configurable);
let pp = Object.getOwnPropertyDescriptor(Temporal.PlainDate, "prototype");
print("PlainDate.prototype desc:", pp.writable, pp.enumerable, pp.configurable);
print("PlainDate meta:", Temporal.PlainDate.length, Temporal.PlainDate.name,
      Temporal.PlainDate.from.length, Temporal.PlainDate.compare.length,
      Temporal.PlainDate.prototype.constructor === Temporal.PlainDate,
      Object.prototype.toString.call(new Temporal.PlainDate(2024, 2, 29)));

for (let name of ["calendarId","year","month","monthCode","day","dayOfWeek","dayOfYear",
                  "weekOfYear","yearOfWeek","daysInWeek","daysInMonth","daysInYear",
                  "monthsInYear","inLeapYear","era","eraYear"]) {
  let d = Object.getOwnPropertyDescriptor(Temporal.PlainDate.prototype, name);
  print("getter " + name + ":", d.enumerable, d.configurable, typeof d.get, d.set === undefined, d.get.name, d.get.length);
}
for (let name of ["withCalendar","add","subtract","with","equals","toString","toJSON","valueOf"]) {
  let d = Object.getOwnPropertyDescriptor(Temporal.PlainDate.prototype, name);
  print("method " + name + ":", d.writable, d.enumerable, d.configurable, d.value.length, d.value.name);
}

// 2. Construction, leap centuries, limits, conversion order, subclassing
check("ctor valid", () => new Temporal.PlainDate(2024, 2, 29));
check("ctor leap 2000", () => new Temporal.PlainDate(2000, 2, 29));
check("ctor nonleap 1900", () => new Temporal.PlainDate(1900, 2, 29));
check("ctor nonleap 2100", () => new Temporal.PlainDate(2100, 2, 29));
check("ctor leap 0", () => new Temporal.PlainDate(0, 2, 29));
check("ctor leap -4", () => new Temporal.PlainDate(-4, 2, 29));
check("ctor nonleap -100", () => new Temporal.PlainDate(-100, 2, 29));
check("ctor leap -400", () => new Temporal.PlainDate(-400, 2, 29));
check("ctor min", () => new Temporal.PlainDate(-271821, 4, 19));
check("ctor below min", () => new Temporal.PlainDate(-271821, 4, 18));
check("ctor max", () => new Temporal.PlainDate(275760, 9, 13));
check("ctor above max", () => new Temporal.PlainDate(275760, 9, 14));
check("ctor trunc", () => new Temporal.PlainDate(2024.9, 2.9, 29.9));
check("ctor -0", () => new Temporal.PlainDate(-0, 1, 1));
check("ctor null year", () => new Temporal.PlainDate(null, 1, 1));
check("ctor year 10000", () => new Temporal.PlainDate(10000, 1, 1));
check("ctor year -1", () => new Temporal.PlainDate(-1, 1, 1));
check("ctor NaN", () => new Temporal.PlainDate(NaN, 1, 1));
check("ctor Infinity", () => new Temporal.PlainDate(Infinity, 1, 1));
check("ctor -Infinity", () => new Temporal.PlainDate(-Infinity, 1, 1));
check("ctor undef year", () => new Temporal.PlainDate(undefined, 1, 1));
check("ctor 0 args", () => new Temporal.PlainDate());
check("ctor 1 arg", () => new Temporal.PlainDate(2024));
check("ctor 2 args", () => new Temporal.PlainDate(2024, 1));
check("ctor cal undef", () => new Temporal.PlainDate(2024, 1, 1, undefined));
check("ctor cal iso8601", () => new Temporal.PlainDate(2024, 1, 1, "iso8601"));
check("ctor cal ISO8601", () => new Temporal.PlainDate(2024, 1, 1, "ISO8601"));
check("ctor cal null", () => new Temporal.PlainDate(2024, 1, 1, null));
check("ctor cal num", () => new Temporal.PlainDate(2024, 1, 1, 123));
check("ctor cal obj", () => new Temporal.PlainDate(2024, 1, 1, { toString() { return "iso8601"; } }));
check("ctor cal bad", () => new Temporal.PlainDate(2024, 1, 1, "invalid-cal"));
check("ctor without new", () => Temporal.PlainDate(2024, 1, 1));

{
  let log = [];
  let d = new Temporal.PlainDate(
    { valueOf() { log.push("y"); return 2024; } },
    { valueOf() { log.push("m"); return 2; } },
    { valueOf() { log.push("d"); return 29; } },
    "ISO8601"
  );
  print("ctor order ok:", d.toString(), log.join(","));
}
{
  let log = [];
  try {
    new Temporal.PlainDate(
      { valueOf() { log.push("y"); return NaN; } },
      { valueOf() { log.push("m"); return 1; } },
      1
    );
  } catch (e) {
    print("ctor order NaN:", e.name, log.join(","));
  }
}
{
  let log = [];
  try {
    new Temporal.PlainDate(
      { valueOf() { log.push("y"); return 2024; } },
      { valueOf() { log.push("m"); return 99; } },
      { valueOf() { log.push("d"); return 99; } },
      123
    );
  } catch (e) {
    print("ctor order bad cal:", e.name, log.join(","));
  }
}

class MyDate extends Temporal.PlainDate {}
let md = new MyDate(2024, 2, 29);
print("subclass:", md instanceof MyDate, md instanceof Temporal.PlainDate,
      Object.getPrototypeOf(md) === MyDate.prototype, md.toString());

function Target() {}
let rc = Reflect.construct(Temporal.PlainDate, [2024, 3, 15], Target);
print("Reflect.construct:", rc instanceof Target, Object.getPrototypeOf(rc) === Target.prototype, rc.toString());

let BoundDate = Temporal.PlainDate.bind(null, 2024, 4);
let bd = new BoundDate(5);
print("bound ctor:", bd instanceof Temporal.PlainDate, bd.toString());

// 3. Getters across dates and ISO week-year boundaries
for (let [y, m, d] of [[2024,2,29],[1900,2,28],[2000,2,29],[2020,12,31],[2021,1,1],[2024,12,30],[0,1,1],[-1,12,31],[10000,1,1]]) {
  let x = new Temporal.PlainDate(y, m, d);
  print("fields " + x.toString() + ":",
    x.calendarId, x.year, x.month, x.monthCode, x.day,
    x.dayOfWeek, x.dayOfYear, x.weekOfYear, x.yearOfWeek,
    x.daysInWeek, x.daysInMonth, x.daysInYear, x.monthsInYear,
    x.inLeapYear, x.era, x.eraYear);
}

// 4. Temporal.PlainDate.from (PlainDate, property bag, ISO string, getter order, overflow)
{
  let a = new Temporal.PlainDate(2024, 2, 29);
  let b = Temporal.PlainDate.from(a);
  print("from PlainDate:", a === b, b.toString());
  check("from PlainDate bad opts", () => Temporal.PlainDate.from(a, { overflow: "bad" }));
}
{
  let log = [];
  let bag = {
    get year() { log.push("year"); return 2024; },
    get month() { log.push("month"); return 2; },
    get monthCode() { log.push("monthCode"); return "M02"; },
    get day() { log.push("day"); return 29; },
    get calendar() { log.push("calendar"); return "iso8601"; },
  };
  let opts = { get overflow() { log.push("overflow"); return "reject"; } };
  let r = Temporal.PlainDate.from(bag, opts);
  print("from bag order:", r.toString(), log.join(","));
}
{
  let log = [];
  try {
    Temporal.PlainDate.from({
      get day() { log.push("day"); return 1; },
      get month() { log.push("month"); return 1; },
      get year() { log.push("year"); return 2024; },
    }, null);
  } catch (e) {
    print("from bag bad opts after fields:", e.name, log.join(","));
  }
}
check("from constrain feb 31", () => Temporal.PlainDate.from({ year: 2023, month: 2, day: 31 }));
check("from reject feb 31", () => Temporal.PlainDate.from({ year: 2023, month: 2, day: 31 }, { overflow: "reject" }));
check("from constrain leap 1900", () => Temporal.PlainDate.from({ year: 1900, month: 2, day: 29 }));
check("from reject leap 1900", () => Temporal.PlainDate.from({ year: 1900, month: 2, day: 29 }, { overflow: "reject" }));
check("from constrain month 15", () => Temporal.PlainDate.from({ year: 2023, month: 15, day: 40 }));
check("from reject month 13", () => Temporal.PlainDate.from({ year: 2023, month: 13, day: 1 }, { overflow: "reject" }));
check("from huge day constrain", () => Temporal.PlainDate.from({ year: 2024, month: 2, day: 1e9 }));
check("from huge day reject", () => Temporal.PlainDate.from({ year: 2024, month: 2, day: 1e9 }, { overflow: "reject" }));
check("from huge year", () => Temporal.PlainDate.from({ year: 1e9, month: 1, day: 1 }));
check("from missing year", () => Temporal.PlainDate.from({ month: 2, day: 1 }));
check("from missing day", () => Temporal.PlainDate.from({ year: 2023, month: 2 }));
check("from missing month", () => Temporal.PlainDate.from({ year: 2023, day: 1 }));
check("from day 0", () => Temporal.PlainDate.from({ year: 2024, month: 1, day: 0 }));
check("from day 0.9", () => Temporal.PlainDate.from({ year: 2024, month: 1, day: 0.9 }));
check("from day 1.9", () => Temporal.PlainDate.from({ year: 2024, month: 1, day: 1.9 }));
check("from month 0", () => Temporal.PlainDate.from({ year: 2024, month: 0, day: 1 }));
check("from monthCode obj", () => Temporal.PlainDate.from({ year: 2024, monthCode: { toString() { return "M02"; } }, day: 1 }));
check("from monthCode num", () => Temporal.PlainDate.from({ year: 2024, monthCode: 2, day: 1 }));
check("from monthCode M00", () => Temporal.PlainDate.from({ year: 2024, monthCode: "M00", day: 1 }));
check("from monthCode M00L", () => Temporal.PlainDate.from({ year: 2024, monthCode: "M00L", day: 1 }));
check("from monthCode M02L", () => Temporal.PlainDate.from({ year: 2024, monthCode: "M02L", day: 1 }));
check("from monthCode M13", () => Temporal.PlainDate.from({ year: 2024, monthCode: "M13", day: 1 }));
check("from monthCode mismatch", () => Temporal.PlainDate.from({ year: 2024, month: 3, monthCode: "M02", day: 1 }));
check("from cal date str", () => Temporal.PlainDate.from({ year: 2024, month: 2, day: 29, calendar: "2020-01-01" }));
check("from cal PlainDate", () => Temporal.PlainDate.from({ year: 2024, month: 2, day: 29, calendar: new Temporal.PlainDate(2020, 1, 1) }));
check("from prim num", () => Temporal.PlainDate.from(20240229));
check("from prim null", () => Temporal.PlainDate.from(null));
check("from prim undef", () => Temporal.PlainDate.from(undefined));

check("from str basic", () => Temporal.PlainDate.from("2024-02-29"));
check("from str compact", () => Temporal.PlainDate.from("20240229"));
check("from str ext +", () => Temporal.PlainDate.from("+002024-02-29"));
check("from str ext -", () => Temporal.PlainDate.from("-000400-02-29"));
check("from str dt", () => Temporal.PlainDate.from("2024-02-29T12:34:60.123456789+02:00[u-ca=iso8601]"));
check("from str dt space", () => Temporal.PlainDate.from("2024-02-29 12:34:56,5-05:00[UTC][foo=bar]"));
check("from str multi cal", () => Temporal.PlainDate.from("2024-01-01[u-ca=iso8601][u-ca=iso8601]"));
check("from str Z", () => Temporal.PlainDate.from("2024-02-29T00:00:00Z"));
check("from str -000000", () => Temporal.PlainDate.from("-000000-01-01"));
check("from str mixed sep", () => Temporal.PlainDate.from("2024-0229"));
check("from str crit unknown", () => Temporal.PlainDate.from("2024-01-01[!foo=bar]"));
check("from str crit multi cal", () => Temporal.PlainDate.from("2024-01-01[!u-ca=iso8601][u-ca=iso8601]"));
check("from str nonleap 1900", () => Temporal.PlainDate.from("1900-02-29"));
check("from str unicode minus", () => Temporal.PlainDate.from("\u2212002024-01-01"));
check("from str bad opts", () => Temporal.PlainDate.from("2024-02-29", { overflow: "bad" }));
check("from bad str before opts", () => Temporal.PlainDate.from("not-a-date", null));

// 5. add and subtract (getter order, constrain vs reject, 24h rollover, strings, errors)
{
  let log = [];
  let dur = {};
  for (let k of ["days","hours","microseconds","milliseconds","minutes","months","nanoseconds","seconds","weeks","years"]) {
    Object.defineProperty(dur, k, { get() { log.push(k); return k === "months" ? 1 : undefined; } });
  }
  let opts = { get overflow() { log.push("overflow"); return "constrain"; } };
  let r = new Temporal.PlainDate(2024, 1, 31).add(dur, opts);
  print("add getter order:", r.toString(), log.join(","));
}
check("add constrain jan31+1m", () => new Temporal.PlainDate(2024, 1, 31).add({ months: 1 }));
check("add reject jan31+1m", () => new Temporal.PlainDate(2024, 1, 31).add({ months: 1 }, { overflow: "reject" }));
check("add constrain feb29+1y", () => new Temporal.PlainDate(2024, 2, 29).add({ years: 1 }));
check("add reject feb29+1y", () => new Temporal.PlainDate(2024, 2, 29).add({ years: 1 }, { overflow: "reject" }));
check("add century 1900", () => new Temporal.PlainDate(1899, 2, 28).add({ years: 1, days: 1 }));
check("add century 2000", () => new Temporal.PlainDate(1999, 2, 28).add({ years: 1, days: 1 }));
check("add century 2100", () => new Temporal.PlainDate(2099, 2, 28).add({ years: 1, days: 1 }));
check("add 24h", () => new Temporal.PlainDate(2024, 2, 28).add({ hours: 24 }));
check("add 47h", () => new Temporal.PlainDate(2024, 2, 28).add({ hours: 47 }));
check("add -24h", () => new Temporal.PlainDate(2024, 3, 1).add({ hours: -24 }));
check("add -23h", () => new Temporal.PlainDate(2024, 3, 1).add({ hours: -23 }));
check("add str full", () => new Temporal.PlainDate(2024, 1, 31).add("P1Y1M1W1D"));
check("add str lower", () => new Temporal.PlainDate(2024, 1, 1).add("p1d"));
check("add str P0D", () => new Temporal.PlainDate(2024, 3, 1).add("P0D"));
check("add str -PT24H", () => new Temporal.PlainDate(2024, 3, 1).add("-PT24H"));
check("add str PT24,5H", () => new Temporal.PlainDate(2024, 1, 1).add("PT24,5H"));
check("add empty", () => new Temporal.PlainDate(2024, 1, 1).add({}));
check("add mixed sign", () => new Temporal.PlainDate(2024, 1, 1).add({ months: 1, days: -1 }));
check("add non-int", () => new Temporal.PlainDate(2024, 1, 1).add({ days: 1.5 }));
check("add years 2^32", () => new Temporal.PlainDate(2024, 1, 1).add({ years: 4294967296 }));
check("add bad opts", () => new Temporal.PlainDate(2024, 1, 1).add({ days: 1 }, 5));
check("add overflow max", () => new Temporal.PlainDate(275760, 9, 13).add({ days: 1 }));
check("subtract 1m", () => new Temporal.PlainDate(2024, 3, 31).subtract({ months: 1 }));
check("subtract 1m reject", () => new Temporal.PlainDate(2024, 3, 31).subtract({ months: 1 }, { overflow: "reject" }));
check("subtract -P1D", () => new Temporal.PlainDate(2024, 2, 28).subtract("-P1D"));

// 6. with, equals, compare, withCalendar, toString, toJSON, valueOf
{
  let log = [];
  let bag = {
    get calendar() { log.push("calendar"); return undefined; },
    get timeZone() { log.push("timeZone"); return undefined; },
    get day() { log.push("day"); return 15; },
    get month() { log.push("month"); return 3; },
    get monthCode() { log.push("monthCode"); return undefined; },
    get year() { log.push("year"); return 2025; },
  };
  let opts = { get overflow() { log.push("overflow"); return "reject"; } };
  let r = new Temporal.PlainDate(2024, 1, 1).with(bag, opts);
  print("with getter order:", r.toString(), log.join(","));
}
check("with constrain", () => new Temporal.PlainDate(2024, 1, 31).with({ month: 2 }));
check("with reject", () => new Temporal.PlainDate(2024, 1, 31).with({ month: 2 }, { overflow: "reject" }));
check("with monthCode", () => new Temporal.PlainDate(2024, 1, 31).with({ monthCode: "M04" }));
check("with conflict", () => new Temporal.PlainDate(2024, 1, 15).with({ month: 3, monthCode: "M04" }));
check("with PlainDate", () => new Temporal.PlainDate(2024, 1, 1).with(new Temporal.PlainDate(2024, 2, 2)));
check("with calendar", () => new Temporal.PlainDate(2024, 1, 1).with({ calendar: "iso8601", day: 2 }));
check("with timeZone", () => new Temporal.PlainDate(2024, 1, 1).with({ timeZone: "UTC", day: 2 }));
check("with empty", () => new Temporal.PlainDate(2024, 1, 1).with({}));

print("equals:", new Temporal.PlainDate(2024, 2, 29).equals("2024-02-29"),
      new Temporal.PlainDate(2024, 2, 29).equals({ year: 2024, month: 2, day: 28 }));
print("compare:", Temporal.PlainDate.compare("2024-01-01", "2024-01-02"),
      Temporal.PlainDate.compare("2024-01-02", { year: 2024, month: 1, day: 2 }),
      Temporal.PlainDate.compare(new Temporal.PlainDate(2024, 1, 3), "2024-01-02"));

check("withCalendar iso", () => new Temporal.PlainDate(2024, 2, 29).withCalendar("ISO8601"));
check("withCalendar PlainDate", () => new Temporal.PlainDate(2024, 2, 29).withCalendar(new Temporal.PlainDate(2020, 1, 1)));
check("withCalendar num", () => new Temporal.PlainDate(2024, 2, 29).withCalendar(123));

check("toString default", () => new Temporal.PlainDate(2024, 3, 5).toString());
check("toString auto", () => new Temporal.PlainDate(2024, 3, 5).toString({ calendarName: "auto" }));
check("toString always", () => new Temporal.PlainDate(2024, 3, 5).toString({ calendarName: "always" }));
check("toString never", () => new Temporal.PlainDate(2024, 3, 5).toString({ calendarName: "never" }));
check("toString critical", () => new Temporal.PlainDate(2024, 3, 5).toString({ calendarName: "critical" }));
check("toString obj opt", () => new Temporal.PlainDate(2024, 3, 5).toString({ calendarName: { toString() { return "always"; } } }));
check("toString undef opt", () => new Temporal.PlainDate(2024, 3, 5).toString({ calendarName: undefined }));
check("toString bad opt", () => new Temporal.PlainDate(2024, 3, 5).toString({ calendarName: "bogus" }));
check("toString null opts", () => new Temporal.PlainDate(2024, 3, 5).toString(null));
check("toString num opts", () => new Temporal.PlainDate(2024, 3, 5).toString(5));
check("toJSON", () => new Temporal.PlainDate(2024, 3, 5).toJSON());
check("valueOf", () => new Temporal.PlainDate(2024, 3, 5).valueOf());

// 7. Incorrect receivers for getters and methods
for (let bad of [{}, null, undefined, 42, new Date(), Temporal.PlainDate.prototype]) {
  check("bad receiver year", () => Object.getOwnPropertyDescriptor(Temporal.PlainDate.prototype, "year").get.call(bad));
  check("bad receiver add", () => Temporal.PlainDate.prototype.add.call(bad, { days: 1 }));
  check("bad receiver subtract", () => Temporal.PlainDate.prototype.subtract.call(bad, { days: 1 }));
  check("bad receiver with", () => Temporal.PlainDate.prototype.with.call(bad, { day: 1 }));
  check("bad receiver equals", () => Temporal.PlainDate.prototype.equals.call(bad, "2024-01-01"));
  check("bad receiver toString", () => Temporal.PlainDate.prototype.toString.call(bad));
  check("bad receiver toJSON", () => Temporal.PlainDate.prototype.toJSON.call(bad));
  check("bad receiver withCalendar", () => Temporal.PlainDate.prototype.withCalendar.call(bad, "iso8601"));
}

// 8. Proxy bags/options, throwing getters, BigInt/Symbol conversions, new.target.prototype, shadowing, cross-realm
{
  let log = [];
  let proxyBag = new Proxy({ year: 2024, month: 2, day: 29 }, {
    get(t, k, r) { log.push(String(k)); return Reflect.get(t, k, r); }
  });
  let proxyOpts = new Proxy({ overflow: "reject" }, {
    get(t, k, r) { log.push("opt:" + String(k)); return Reflect.get(t, k, r); }
  });
  let d = Temporal.PlainDate.from(proxyBag, proxyOpts);
  print("proxy from:", d.toString(), log.join(","));
}
check("throw getter from calendar", () => Temporal.PlainDate.from({ get calendar() { throw new SyntaxError("cal"); }, year: 2024, month: 1, day: 1 }));
check("throw getter from day", () => Temporal.PlainDate.from({ get day() { throw new URIError("day"); }, year: 2024, month: 1 }));
check("throw getter from overflow", () => Temporal.PlainDate.from({ year: 2024, month: 1, day: 1 }, { get overflow() { throw new EvalError("ovf"); } }));
check("throw getter add days", () => new Temporal.PlainDate(2024, 1, 1).add({ get days() { throw new SyntaxError("d"); } }));
check("throw getter toString", () => new Temporal.PlainDate(2024, 1, 1).toString({ get calendarName() { throw new URIError("cn"); } }));
check("ctor symbol", () => new Temporal.PlainDate(Symbol(), 1, 1));
check("ctor bigint", () => new Temporal.PlainDate(2024n, 1, 1));
check("from symbol day", () => Temporal.PlainDate.from({ year: 2024, month: 1, day: Symbol() }));
check("add bigint days", () => new Temporal.PlainDate(2024, 1, 1).add({ days: 1n }));

{
  let protoRead = false;
  let BadTarget = function () {}.bind();
  Object.defineProperty(BadTarget, "prototype", {
    get() { protoRead = true; return Temporal.PlainDate.prototype; }
  });
  try { Reflect.construct(Temporal.PlainDate, [2024, 99, 1], BadTarget); } catch (e) {
    print("invalid ctor skips newTarget.prototype:", e.name, protoRead);
  }
}
{
  function PrimProto() {}
  PrimProto.prototype = 42;
  let d = Reflect.construct(Temporal.PlainDate, [2024, 2, 29], PrimProto);
  print("non-object newTarget.prototype fallback:", Object.getPrototypeOf(d) === Temporal.PlainDate.prototype, d.toString());
}
{
  let orig = Temporal.PlainDate.prototype.toString;
  Temporal.PlainDate.prototype.toString = function () { return "shadowed"; };
  print("shadow toString:", new Temporal.PlainDate(2024, 1, 1).toString());
  Temporal.PlainDate.prototype.toString = orig;
}
{
  let other = createGlobalObject();
  let d = new other.Temporal.PlainDate(2024, 2, 29);
  print("cross-realm identity:",
    other.Temporal !== Temporal,
    other.Temporal.PlainDate !== Temporal.PlainDate,
    other.Temporal.PlainDate.prototype !== Temporal.PlainDate.prototype,
    d instanceof other.Temporal.PlainDate,
    d instanceof Temporal.PlainDate,
    Temporal.PlainDate.prototype.toString.call(d),
    Temporal.PlainDate.from(d) instanceof Temporal.PlainDate,
    other.Temporal.PlainDate.from(new Temporal.PlainDate(2024, 3, 1)) instanceof other.Temporal.PlainDate);
}
"#;

const PINNED_NATIVE_GOLDEN: &str = include_str!("finish_07_temporal_plain_date.golden");

#[test]
fn temporal_plain_date_matches_pinned_native_jsc() {
    let rust_out = run_rust(PARITY_SCRIPT);
    let golden: Vec<String> = PINNED_NATIVE_GOLDEN.lines().map(str::to_owned).collect();
    assert_eq!(
        rust_out, golden,
        "Rust Temporal.PlainDate output diverged from recorded pinned NATIVE_JSC golden"
    );
    if let Some(jsc) = native_jsc_path() {
        let native_out = run_native(&jsc, PARITY_SCRIPT);
        assert_eq!(
            rust_out, native_out,
            "Rust Temporal.PlainDate output diverged from live pinned NATIVE_JSC"
        );
    }
}

#[test]
fn temporal_exposes_no_placeholder_constructors_and_survives_gc() {
    let out = run_rust(
        r#"
        print("absent constructors:",
          typeof Temporal.Instant,
          typeof Temporal.Duration,
          typeof Temporal.PlainTime,
          typeof Temporal.PlainDateTime,
          typeof Temporal.PlainYearMonth,
          typeof Temporal.PlainMonthDay,
          typeof Temporal.ZonedDateTime,
          typeof Temporal.Now);
        print("absent cross-type methods:",
          typeof Temporal.PlainDate.prototype.until,
          typeof Temporal.PlainDate.prototype.since,
          typeof Temporal.PlainDate.prototype.toPlainDateTime,
          typeof Temporal.PlainDate.prototype.toPlainYearMonth,
          typeof Temporal.PlainDate.prototype.toPlainMonthDay,
          typeof Temporal.PlainDate.prototype.toZonedDateTime,
          typeof Temporal.PlainDate.prototype.toLocaleString);

        let keep = new Temporal.PlainDate(2024, 2, 29);
        for (let i = 0; i < 2000; ++i) {
          let tmp = new Temporal.PlainDate(2024, 1, (i % 28) + 1);
          tmp.toString();
        }
        print("gc survivor:", keep.toString(), keep.year, keep.month, keep.day, keep.inLeapYear);
        "#,
    );
    assert_eq!(
        out,
        [
            "absent constructors: undefined undefined undefined undefined undefined undefined undefined undefined",
            "absent cross-type methods: undefined undefined undefined undefined undefined undefined undefined",
            "gc survivor: 2024-02-29 2024 2 29 true",
        ]
    );
}
