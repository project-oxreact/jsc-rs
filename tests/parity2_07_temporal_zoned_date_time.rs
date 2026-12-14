// SPDX-License-Identifier: BSD-3-Clause
//! Script-visible parity tests, GC coverage, and focused Test262 replay for
//! `Temporal.ZonedDateTime` and `Temporal.Instant.prototype.toZonedDateTimeISO`.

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

const PARITY_SCRIPT_CORE: &str = r#"
function check(label, fn) {
  try {
    print(label + ": " + String(fn()));
  } catch (e) {
    print(label + ": " + e.name);
  }
}

// 1. Constructor & prototype descriptors
let d = Object.getOwnPropertyDescriptor(Temporal, "ZonedDateTime");
print("Temporal.ZonedDateTime desc:", d.writable, d.enumerable, d.configurable);
let p = Object.getOwnPropertyDescriptor(Temporal.ZonedDateTime, "prototype");
print("ZonedDateTime.prototype desc:", p.writable, p.enumerable, p.configurable);
print("ZonedDateTime meta:", Temporal.ZonedDateTime.length, Temporal.ZonedDateTime.name,
      Temporal.ZonedDateTime.from.length, Temporal.ZonedDateTime.compare.length,
      Temporal.ZonedDateTime.prototype.constructor === Temporal.ZonedDateTime,
      Object.prototype.toString.call(new Temporal.ZonedDateTime(0n, "UTC")));

let tziso = Object.getOwnPropertyDescriptor(Temporal.Instant.prototype, "toZonedDateTimeISO");
print("Instant.toZonedDateTimeISO desc:", tziso.writable, tziso.enumerable, tziso.configurable, tziso.value.length, tziso.value.name);

for (let name of ["calendarId","timeZoneId","era","eraYear","year","month","monthCode","day",
                  "hour","minute","second","millisecond","microsecond","nanosecond",
                  "epochMilliseconds","epochNanoseconds",
                  "dayOfWeek","dayOfYear","weekOfYear","yearOfWeek",
                  "hoursInDay","daysInWeek","daysInMonth","daysInYear","monthsInYear","inLeapYear",
                  "offsetNanoseconds","offset"]) {
  let desc = Object.getOwnPropertyDescriptor(Temporal.ZonedDateTime.prototype, name);
  print("getter " + name + ":", desc.enumerable, desc.configurable, typeof desc.get, desc.set === undefined, desc.get.name, desc.get.length);
}
for (let name of ["toInstant","toPlainDate","toPlainTime","toPlainDateTime","until","since","equals",
                  "toString","toJSON","valueOf","withTimeZone","withCalendar",
                  "startOfDay","getTimeZoneTransition"]) {
  let desc = Object.getOwnPropertyDescriptor(Temporal.ZonedDateTime.prototype, name);
  print("method " + name + ":", desc.writable, desc.enumerable, desc.configurable, desc.value.length, desc.value.name);
}

// 2. Construction, epoch ns limits, zone validation, calendar validation, subclassing
const MIN_NS = -8640000000000000000000n;
const MAX_NS = 8640000000000000000000n;
check("ctor 0n UTC", () => new Temporal.ZonedDateTime(0n, "UTC"));
check("ctor Etc/UTC", () => new Temporal.ZonedDateTime(0n, "Etc/UTC"));
check("ctor offset +0200", () => new Temporal.ZonedDateTime(0n, "+0200"));
check("ctor offset -00:00", () => new Temporal.ZonedDateTime(0n, "-00:00"));
check("ctor min", () => new Temporal.ZonedDateTime(MIN_NS, "UTC"));
check("ctor max", () => new Temporal.ZonedDateTime(MAX_NS, "UTC"));
check("ctor below min", () => new Temporal.ZonedDateTime(MIN_NS - 1n, "UTC"));
check("ctor above max", () => new Temporal.ZonedDateTime(MAX_NS + 1n, "UTC"));
check("ctor gregory", () => new Temporal.ZonedDateTime(0n, "UTC", "gregory"));
check("ctor iso string tz rejects", () => new Temporal.ZonedDateTime(0n, "1970-01-01T00:00Z"));
check("ctor sub-min offset rejects", () => new Temporal.ZonedDateTime(0n, "+01:00:00"));
check("ctor bad tz", () => new Temporal.ZonedDateTime(0n, "Mars/Olympus"));
check("ctor non-string tz", () => new Temporal.ZonedDateTime(0n, 0));
check("ctor zdt tz rejects", () => new Temporal.ZonedDateTime(0n, new Temporal.ZonedDateTime(0n, "UTC")));
check("ctor bad cal", () => new Temporal.ZonedDateTime(0n, "UTC", "invalid-cal"));
check("ctor non-string cal", () => new Temporal.ZonedDateTime(0n, "UTC", 123));
check("ctor 0 args", () => new Temporal.ZonedDateTime());
check("ctor 1 arg", () => new Temporal.ZonedDateTime(0n));
check("ctor without new", () => Temporal.ZonedDateTime(0n, "UTC"));

class MyZDT extends Temporal.ZonedDateTime {}
let mz = new MyZDT(1000000000n, "+02:30");
print("subclass:", mz instanceof MyZDT, mz instanceof Temporal.ZonedDateTime,
      Object.getPrototypeOf(mz) === MyZDT.prototype, mz.toString());

function Target() {}
let rc = Reflect.construct(Temporal.ZonedDateTime, [0n, "+01:00"], Target);
print("Reflect.construct:", rc instanceof Target, Object.getPrototypeOf(rc) === Target.prototype, rc.toString());

let BoundZDT = Temporal.ZonedDateTime.bind(null, 0n);
let bz = new BoundZDT("-05:00");
print("bound ctor:", bz instanceof Temporal.ZonedDateTime, bz.toString());

{
  let protoRead = false;
  let BadTarget = function () {}.bind();
  Object.defineProperty(BadTarget, "prototype", {
    get() { protoRead = true; return Temporal.ZonedDateTime.prototype; }
  });
  try { Reflect.construct(Temporal.ZonedDateTime, [0n, "Bad/Zone"], BadTarget); } catch (e) {
    print("invalid ctor skips newTarget.prototype:", e.name, protoRead);
  }
}

// 3. Instant.prototype.toZonedDateTimeISO
let inst = Temporal.Instant.from("2024-02-29T12:34:56.789123456Z");
check("inst toZDT UTC", () => inst.toZonedDateTimeISO("UTC"));
check("inst toZDT +05:30", () => inst.toZonedDateTimeISO("+05:30"));
check("inst toZDT -00:00", () => inst.toZonedDateTimeISO("-00:00"));
check("inst toZDT from ISO string", () => inst.toZonedDateTimeISO("2020-01-01T00:00:00+03:00[+03:00]"));
check("inst toZDT from Z string", () => inst.toZonedDateTimeISO("2020-01-01T00:00:00Z"));
check("inst toZDT from ZDT", () => inst.toZonedDateTimeISO(new Temporal.ZonedDateTime(0n, "-04:00")));
check("inst toZDT invalid", () => inst.toZonedDateTimeISO("Invalid/Zone"));
check("inst toZDT undefined", () => inst.toZonedDateTimeISO());
check("inst toZDT bad receiver", () => Temporal.Instant.prototype.toZonedDateTimeISO.call({}, "UTC"));

// 4. All 28 getters on ISO and gregory
let z = new Temporal.ZonedDateTime(1709210096789123456n, "+05:30");
print("iso getters:",
      z.calendarId, z.timeZoneId, z.era, z.eraYear,
      z.year, z.month, z.monthCode, z.day,
      z.hour, z.minute, z.second, z.millisecond, z.microsecond, z.nanosecond,
      z.epochMilliseconds, z.epochNanoseconds,
      z.dayOfWeek, z.dayOfYear, z.weekOfYear, z.yearOfWeek,
      z.hoursInDay, z.daysInWeek, z.daysInMonth, z.daysInYear, z.monthsInYear, z.inLeapYear,
      z.offsetNanoseconds, z.offset);

let zg = new Temporal.ZonedDateTime(0n, "UTC", "gregory");
print("gregory getters:", zg.calendarId, zg.era, zg.eraYear, zg.year, zg.weekOfYear, zg.yearOfWeek, zg.toString());
let zbc = Temporal.ZonedDateTime.from({ era: "bce", eraYear: 44, month: 3, day: 15, timeZone: "UTC", calendar: "gregory" });
print("gregory bce:", zbc.era, zbc.eraYear, zbc.year, zbc.toString());

// 5. from, compare, equals, conversions, withTimeZone, withCalendar, startOfDay, toString
check("from Z string", () => Temporal.ZonedDateTime.from("2024-02-29T12:00:00Z[+02:00]"));
check("from offset string", () => Temporal.ZonedDateTime.from("2024-02-29T14:00:00+02:00[+02:00]"));
check("from date-only string", () => Temporal.ZonedDateTime.from("2024-02-29[+02:00]"));
check("from mismatch reject", () => Temporal.ZonedDateTime.from("2024-02-29T14:00:00+03:00[+02:00]"));
check("from mismatch use", () => Temporal.ZonedDateTime.from("2024-02-29T14:00:00+03:00[+02:00]", { offset: "use" }));
check("from mismatch ignore", () => Temporal.ZonedDateTime.from("2024-02-29T14:00:00+03:00[+02:00]", { offset: "ignore" }));
check("from mismatch prefer", () => Temporal.ZonedDateTime.from("2024-02-29T14:00:00+03:00[+02:00]", { offset: "prefer" }));
check("from unzoned rejects", () => Temporal.ZonedDateTime.from("2024-02-29T14:00:00+02:00"));
check("from bag", () => Temporal.ZonedDateTime.from({ year: 2024, month: 2, day: 29, hour: 10, timeZone: "+02:00" }));
check("from bag missing tz", () => Temporal.ZonedDateTime.from({ year: 2024, month: 2, day: 29 }));
{
  let order = [];
  let bag = {};
  for (let k of ["year","timeZone","second","offset","nanosecond","monthCode","month","minute","millisecond","microsecond","hour","day","calendar"]) {
    Object.defineProperty(bag, k, {
      get() {
        order.push(k);
        if (k === "calendar") return "iso8601";
        if (k === "timeZone") return "+02:00";
        if (k === "offset") return "+02:00";
        if (k === "monthCode") return "M02";
        if (k === "year") return 2024;
        if (k === "month") return 2;
        return 1;
      }
    });
  }
  Temporal.ZonedDateTime.from(bag);
  print("bag read order:", order.join(","));
}

print("compare:",
      Temporal.ZonedDateTime.compare(new Temporal.ZonedDateTime(0n, "UTC"), new Temporal.ZonedDateTime(0n, "+02:00")),
      Temporal.ZonedDateTime.compare("1970-01-01T00:00:00Z[UTC]", "1970-01-01T00:00:01Z[UTC]"),
      Temporal.ZonedDateTime.compare("1970-01-01T00:00:01Z[UTC]", "1970-01-01T00:00:00Z[UTC]"));

print("equals:",
      new Temporal.ZonedDateTime(0n, "UTC").equals(new Temporal.ZonedDateTime(0n, "Etc/UTC")),
      new Temporal.ZonedDateTime(0n, "UTC").equals(new Temporal.ZonedDateTime(0n, "+00:00")),
      new Temporal.ZonedDateTime(0n, "UTC").equals(new Temporal.ZonedDateTime(0n, "UTC", "gregory")));

print("conversions:",
      z.toInstant().toString(),
      z.toPlainDate().toString(),
      z.toPlainTime().toString(),
      z.toPlainDateTime().toString(),
      z.startOfDay().toString(),
      z.withTimeZone("UTC").toString(),
      z.withCalendar("gregory").toString(),
      z.getTimeZoneTransition("next"),
      z.getTimeZoneTransition("previous"));

check("transition missing", () => z.getTimeZoneTransition());
check("transition bad str", () => z.getTimeZoneTransition("sideways"));
check("transition empty obj", () => z.getTimeZoneTransition({}));
check("valueOf", () => z.valueOf());
check("branding getter", () => Object.getOwnPropertyDescriptor(Temporal.ZonedDateTime.prototype, "timeZoneId").get.call({}));

print("toString opts:",
      z.toString({ offset: "never", timeZoneName: "never" }),
      z.toString({ timeZoneName: "critical", calendarName: "always" }),
      z.toString({ smallestUnit: "minute", roundingMode: "halfExpand" }),
      z.toString({ fractionalSecondDigits: 3 }),
      z.toJSON());

{
  let order = [];
  let opts = {};
  for (let k of ["timeZoneName","smallestUnit","roundingMode","offset","fractionalSecondDigits","calendarName"]) {
    Object.defineProperty(opts, k, {
      get() {
        order.push(k);
        if (k === "fractionalSecondDigits") return "auto";
        if (k === "smallestUnit") return undefined;
        if (k === "roundingMode") return "trunc";
        return "auto";
      }
    });
  }
  z.toString(opts);
  print("toString option order:", order.join(","));
}

{
  let other = createGlobalObject();
  let oz = new other.Temporal.ZonedDateTime(0n, "UTC");
  print("cross-realm:",
    other.Temporal.ZonedDateTime !== Temporal.ZonedDateTime,
    oz instanceof other.Temporal.ZonedDateTime,
    oz instanceof Temporal.ZonedDateTime,
    Temporal.ZonedDateTime.prototype.toString.call(oz),
    Temporal.ZonedDateTime.from(oz) instanceof Temporal.ZonedDateTime);
}

// 6. PlainDateTime.prototype.toZonedDateTime & PlainDate.prototype.toZonedDateTime
let pdtDesc = Object.getOwnPropertyDescriptor(Temporal.PlainDateTime.prototype, "toZonedDateTime");
print("PDT.toZonedDateTime desc:", pdtDesc.writable, pdtDesc.enumerable, pdtDesc.configurable, pdtDesc.value.length, pdtDesc.value.name);
let pdDesc = Object.getOwnPropertyDescriptor(Temporal.PlainDate.prototype, "toZonedDateTime");
print("PD.toZonedDateTime desc:", pdDesc.writable, pdDesc.enumerable, pdDesc.configurable, pdDesc.value.length, pdDesc.value.name);

let pdt = new Temporal.PlainDateTime(2024, 2, 29, 12, 34, 56, 789, 123, 456);
print("pdt toZDT UTC:", pdt.toZonedDateTime("UTC").toString());
print("pdt toZDT +05:30:", pdt.toZonedDateTime("+05:30").toString());
print("pdt toZDT gregory:", new Temporal.PlainDateTime(2024, 2, 29, 12, 0).withCalendar("gregory").toZonedDateTime("+02:00").toString());
check("pdt toZDT bad disamb", () => pdt.toZonedDateTime("UTC", { disambiguation: "bogus" }));
check("pdt toZDT bad tz", () => pdt.toZonedDateTime(42));
check("pdt toZDT bad receiver", () => Temporal.PlainDateTime.prototype.toZonedDateTime.call({}, "UTC"));

let pd = new Temporal.PlainDate(2024, 2, 29);
print("pd toZDT str:", pd.toZonedDateTime("UTC").toString());
print("pd toZDT zdt:", pd.toZonedDateTime(new Temporal.ZonedDateTime(0n, "+03:00")).toString());
print("pd toZDT bag time:", pd.toZonedDateTime({ timeZone: "+02:00", plainTime: new Temporal.PlainTime(9, 15, 30) }).toString());
print("pd toZDT bag zdt time:", pd.toZonedDateTime({ timeZone: "UTC", plainTime: new Temporal.ZonedDateTime(-13849764999999999n, "UTC") }).epochNanoseconds);
print("pd toZDT gregory:", new Temporal.PlainDate(2024, 2, 29, "gregory").toZonedDateTime("+01:00").toString());
check("pd toZDT empty bag", () => pd.toZonedDateTime({}));
check("pd toZDT bad receiver", () => Temporal.PlainDate.prototype.toZonedDateTime.call({}, "UTC"));

// 7. Reverse conversions from ZonedDateTime into PlainDateTime / PlainDate / PlainTime + negative epoch ns
let negZ = new Temporal.ZonedDateTime(-13849764999999999n, "UTC");
print("negZ reverse:",
  negZ.toPlainDateTime().toString(),
  Temporal.PlainDateTime.from(negZ).toString(),
  Temporal.PlainDate.from(negZ).toString(),
  Temporal.PlainTime.from(negZ).toString(),
  Temporal.PlainDateTime.compare(negZ, "1969-07-24T16:50:35.000000001"),
  Temporal.PlainDate.compare(negZ, "1969-07-24"));

let balZ = new Temporal.ZonedDateTime(1001n, "-00:02");
print("balZ reverse:", balZ.toPlainDateTime().toString(), Temporal.PlainDateTime.from(balZ).toString());

let minZ = new Temporal.ZonedDateTime(-8640000000000000000000n, "-23:59");
let maxZ = new Temporal.ZonedDateTime(8640000000000000000000n, "+23:59");
print("limit reverse:", minZ.toPlainDateTime().toString(), maxZ.toPlainDateTime().toString());

let gregZ = new Temporal.ZonedDateTime(0n, "UTC", "gregory");
print("greg reverse:",
  Temporal.PlainDateTime.from(gregZ).calendarId,
  Temporal.PlainDate.from(gregZ).calendarId,
  Temporal.PlainDateTime.from(gregZ).toString());

{
  let touched = false;
  let origGet = Object.getOwnPropertyDescriptor(Temporal.ZonedDateTime.prototype, "year").get;
  Object.defineProperty(Temporal.ZonedDateTime.prototype, "year", {
    get() { touched = true; return origGet.call(this); },
    configurable: true,
  });
  Temporal.PlainDateTime.from(negZ);
  Temporal.PlainDate.from(negZ);
  Temporal.PlainTime.from(negZ);
  Object.defineProperty(Temporal.ZonedDateTime.prototype, "year", {
    get: origGet,
    configurable: true,
  });
  print("reverse slots skip getters:", !touched);
}

// 8. Buddhist & Gregory calendar year projection and field resolution (both directions)
for (const d of [
  new Temporal.PlainDate(2024, 2, 29, "buddhist").toPlainDateTime(),
  new Temporal.ZonedDateTime(1709164800000000000n, "UTC", "buddhist"),
]) {
  print("buddhist proj:", d.calendarId, d.year, d.era, d.eraYear, d.dayOfYear, d.daysInYear, d.inLeapYear, d.weekOfYear, d.yearOfWeek, d.toString());
  print("buddhist -> PYM:", Temporal.PlainYearMonth.from(d).toJSON());
}

// Forward (calendar fields -> ISO storage) and reverse (ISO -> calendar getters)
let pdtBud = Temporal.PlainDateTime.from({ calendar: "buddhist", era: "be", eraYear: 2567, month: 2, day: 29, hour: 12, minute: 30 });
print("pdt buddhist from:", pdtBud.toString(), pdtBud.year, pdtBud.era, pdtBud.eraYear, pdtBud.inLeapYear);
let pdtBudWith = pdtBud.with({ year: 2566 });
print("pdt buddhist with nonleap:", pdtBudWith.toString(), pdtBudWith.year, pdtBudWith.eraYear, pdtBudWith.day);
let pdtBudNeg = Temporal.PlainDateTime.from({ calendar: "buddhist", year: -1, month: 2, day: 29 });
print("pdt buddhist neg leap:", pdtBudNeg.toString(), pdtBudNeg.year, pdtBudNeg.era, pdtBudNeg.eraYear, pdtBudNeg.inLeapYear);

let zdtBud = Temporal.ZonedDateTime.from({ calendar: "buddhist", era: "be", eraYear: 2567, month: 2, day: 29, hour: 12, timeZone: "UTC" });
print("zdt buddhist from:", zdtBud.toString(), zdtBud.year, zdtBud.era, zdtBud.eraYear, zdtBud.inLeapYear);
let zdtBudZero = Temporal.ZonedDateTime.from({ calendar: "buddhist", year: 0, month: 2, day: 29, timeZone: "UTC" });
print("zdt buddhist year 0 constrain:", zdtBudZero.toString(), zdtBudZero.year, zdtBudZero.eraYear);
let zdtBudNeg = Temporal.ZonedDateTime.from({ calendar: "buddhist", year: -1, month: 2, day: 29, timeZone: "UTC" });
print("zdt buddhist neg leap:", zdtBudNeg.toString(), zdtBudNeg.year, zdtBudNeg.eraYear, zdtBudNeg.inLeapYear);

// Exception controls: missing year/era pair, inconsistent year vs eraYear, wrong era, leap reject
check("pdt buddhist missing year", () => Temporal.PlainDateTime.from({ calendar: "buddhist", month: 2, day: 28 }));
check("pdt buddhist missing eraYear", () => Temporal.PlainDateTime.from({ calendar: "buddhist", era: "be", month: 2, day: 28 }));
check("pdt buddhist missing era", () => Temporal.PlainDateTime.from({ calendar: "buddhist", eraYear: 2567, month: 2, day: 28 }));
check("pdt buddhist inconsistent year", () => Temporal.PlainDateTime.from({ calendar: "buddhist", year: 2567, era: "be", eraYear: 2566, month: 2, day: 28 }));
check("pdt buddhist wrong era", () => Temporal.PlainDateTime.from({ calendar: "buddhist", era: "ce", eraYear: 2024, month: 2, day: 28 }));
check("pdt buddhist nonleap reject", () => Temporal.PlainDateTime.from({ calendar: "buddhist", year: 2566, month: 2, day: 29 }, { overflow: "reject" }));
check("pdt buddhist with unpaired era", () => pdtBud.with({ era: "be" }));

check("zdt buddhist missing year", () => Temporal.ZonedDateTime.from({ calendar: "buddhist", month: 2, day: 28, timeZone: "UTC" }));
check("zdt buddhist missing eraYear", () => Temporal.ZonedDateTime.from({ calendar: "buddhist", era: "be", month: 2, day: 28, timeZone: "UTC" }));
check("zdt buddhist missing era", () => Temporal.ZonedDateTime.from({ calendar: "buddhist", eraYear: 2567, month: 2, day: 28, timeZone: "UTC" }));
check("zdt buddhist inconsistent year", () => Temporal.ZonedDateTime.from({ calendar: "buddhist", year: 2567, era: "be", eraYear: 2566, month: 2, day: 28, timeZone: "UTC" }));
check("zdt buddhist wrong era", () => Temporal.ZonedDateTime.from({ calendar: "buddhist", era: "ce", eraYear: 2024, month: 2, day: 28, timeZone: "UTC" }));
check("zdt buddhist nonleap reject", () => Temporal.ZonedDateTime.from({ calendar: "buddhist", year: 2566, month: 2, day: 29, timeZone: "UTC" }, { overflow: "reject" }));
check("zdt gregory missing eraYear", () => Temporal.ZonedDateTime.from({ calendar: "gregory", era: "ce", month: 2, day: 28, timeZone: "UTC" }));

// 9. ZonedDateTime.prototype.until & since (elapsed time, pre-epoch, rounding, error order)
let z0 = new Temporal.ZonedDateTime(0n, "UTC");
let z1 = new Temporal.ZonedDateTime(3661_002_003_004n, "UTC");
let zNeg = new Temporal.ZonedDateTime(-13849764_999_999_999n, "UTC");
print("until basic:", z0.until(z1).toString(), z1.until(z0).toString());
print("since basic:", z1.since(z0).toString(), z0.since(z1).toString());
print("pre-epoch until/since:", zNeg.until(z0).toString(), z0.since(zNeg).toString(), z0.until(zNeg).toString());
print("cross-tz hour:", z0.until(new Temporal.ZonedDateTime(3600_000_000_000n, "+02:00")).toString());
print("rounding until:",
  z0.until(z1, { smallestUnit: "second", roundingMode: "halfExpand" }).toString(),
  z0.until(z1, { smallestUnit: "minute", roundingIncrement: 15, roundingMode: "ceil" }).toString(),
  z1.until(z0, { smallestUnit: "second", roundingMode: "floor" }).toString());
print("rounding since:",
  z1.since(z0, { smallestUnit: "second", roundingMode: "floor" }).toString(),
  z0.since(z1, { smallestUnit: "second", roundingMode: "floor" }).toString());
print("largestUnit minute:", z0.until(z1, { largestUnit: "minute" }).toString());
print("zero date unit:", z0.until(new Temporal.ZonedDateTime(0n, "Etc/UTC"), { largestUnit: "day" }).toString());
check("invalid increment 24h", () => z0.until(z1, { smallestUnit: "hour", roundingIncrement: 24 }));
check("invalid increment 11h", () => z0.until(z1, { smallestUnit: "hour", roundingIncrement: 11 }));
check("smallest > largest", () => z0.until(z1, { largestUnit: "minute", smallestUnit: "hour" }));
check("until branding", () => Temporal.ZonedDateTime.prototype.until.call({}, z0));
check("since branding", () => Temporal.ZonedDateTime.prototype.since.call({}, z0));
{
  let optsRead = false;
  let opts = { get largestUnit() { optsRead = true; return "day"; } };
  try { z0.until(new Temporal.ZonedDateTime(0n, "UTC", "gregory"), opts); } catch (e) {
    print("cal mismatch before opts:", e.name, optsRead);
  }
  optsRead = false;
  try { z0.until(new Temporal.ZonedDateTime(0n, "+01:00"), opts); } catch (e) {
    print("tz mismatch after opts:", e.name, optsRead);
  }
}
{
  let order = [];
  let opts = {};
  for (let k of ["smallestUnit","roundingMode","roundingIncrement","largestUnit"]) {
    Object.defineProperty(opts, k, {
      get() {
        order.push(k);
        if (k === "roundingIncrement") return 1;
        if (k === "roundingMode") return "trunc";
        if (k === "largestUnit") return "hour";
        return "nanosecond";
      }
    });
  }
  z0.until(z1, opts);
  print("until option order:", order.join(","));
}
"#;

#[cfg(feature = "system-icu")]
const PARITY_SCRIPT_ICU: &str = r#"
function check(label, fn) {
  try {
    print(label + ": " + String(fn()));
  } catch (e) {
    print(label + ": " + e.name);
  }
}

// 1. IANA DST offsets, gap disambiguation, fold disambiguation, hoursInDay, transitions
let winter = Temporal.Instant.from("2020-01-15T12:00:00Z").toZonedDateTimeISO("America/New_York");
let summer = Temporal.Instant.from("2020-07-15T12:00:00Z").toZonedDateTimeISO("America/New_York");
print("ny winter:", winter.toString(), winter.offset, winter.offsetNanoseconds, winter.hoursInDay);
print("ny summer:", summer.toString(), summer.offset, summer.offsetNanoseconds, summer.hoursInDay);

// Spring-forward gap: 2020-03-08 02:00 -> 03:00 in America/New_York
check("gap compatible", () => Temporal.ZonedDateTime.from({ year: 2020, month: 3, day: 8, hour: 2, minute: 30, timeZone: "America/New_York" }, { disambiguation: "compatible" }));
check("gap earlier", () => Temporal.ZonedDateTime.from({ year: 2020, month: 3, day: 8, hour: 2, minute: 30, timeZone: "America/New_York" }, { disambiguation: "earlier" }));
check("gap later", () => Temporal.ZonedDateTime.from({ year: 2020, month: 3, day: 8, hour: 2, minute: 30, timeZone: "America/New_York" }, { disambiguation: "later" }));
check("gap reject", () => Temporal.ZonedDateTime.from({ year: 2020, month: 3, day: 8, hour: 2, minute: 30, timeZone: "America/New_York" }, { disambiguation: "reject" }));

let springDay = Temporal.ZonedDateTime.from("2020-03-08T12:00:00[America/New_York]");
print("spring hoursInDay:", springDay.hoursInDay);

// Fall-back fold: 2020-11-01 01:00..02:00 repeated in America/New_York
check("fold compatible", () => Temporal.ZonedDateTime.from({ year: 2020, month: 11, day: 1, hour: 1, minute: 30, timeZone: "America/New_York" }, { disambiguation: "compatible" }));
check("fold earlier", () => Temporal.ZonedDateTime.from({ year: 2020, month: 11, day: 1, hour: 1, minute: 30, timeZone: "America/New_York" }, { disambiguation: "earlier" }));
check("fold later", () => Temporal.ZonedDateTime.from({ year: 2020, month: 11, day: 1, hour: 1, minute: 30, timeZone: "America/New_York" }, { disambiguation: "later" }));
check("fold reject", () => Temporal.ZonedDateTime.from({ year: 2020, month: 11, day: 1, hour: 1, minute: 30, timeZone: "America/New_York" }, { disambiguation: "reject" }));
check("fold offset -04:00", () => Temporal.ZonedDateTime.from("2020-11-01T01:30:00-04:00[America/New_York]"));
check("fold offset -05:00", () => Temporal.ZonedDateTime.from("2020-11-01T01:30:00-05:00[America/New_York]"));

let fallDay = Temporal.ZonedDateTime.from("2020-11-01T12:00:00[America/New_York]");
print("fall hoursInDay:", fallDay.hoursInDay);

// Transitions
let nextT = winter.getTimeZoneTransition("next");
let prevT = summer.getTimeZoneTransition({ direction: "previous" });
print("transitions:", nextT.toString(), prevT.toString(), nextT.equals(prevT));

// Midnight in DST gap: America/Sao_Paulo 2018-11-04 00:00 -> 01:00
let sp = Temporal.ZonedDateTime.from("2018-11-04[America/Sao_Paulo]");
print("sao paulo startOfDay:", sp.toString(), sp.startOfDay().toString(), sp.hoursInDay);

// Sub-minute historical offset: Africa/Monrovia at epoch 0 (-00:44:30)
let mon = new Temporal.ZonedDateTime(0n, "Africa/Monrovia");
print("monrovia:", mon.offset, mon.offsetNanoseconds, mon.toString());
check("monrovia string roundtrip", () => Temporal.ZonedDateTime.from(mon.toString()));
check("monrovia bag rounded offset rejects", () => Temporal.ZonedDateTime.from({
  year: 1969, month: 12, day: 31, hour: 23, minute: 15, second: 30,
  offset: "-00:45", timeZone: "Africa/Monrovia"
}));
check("monrovia bag exact offset ok", () => Temporal.ZonedDateTime.from({
  year: 1969, month: 12, day: 31, hour: 23, minute: 15, second: 30,
  offset: "-00:44:30", timeZone: "Africa/Monrovia"
}));

// Case-insensitive IANA lookup + alias equality
let calcutta = new Temporal.ZonedDateTime(0n, "asia/calcutta");
let kolkata = new Temporal.ZonedDateTime(0n, "Asia/Kolkata");
print("alias:", calcutta.timeZoneId, kolkata.timeZoneId, calcutta.equals(kolkata));

// Instant.prototype.toString with IANA timeZone and ZDT object
let i = Temporal.Instant.from("2020-07-15T12:00:00Z");
print("instant toString IANA:", i.toString({ timeZone: "America/Vancouver" }), i.toString({ timeZone: summer }));

// PlainDateTime.prototype.toZonedDateTime real DST gap & fold disambiguation
let gapDt = new Temporal.PlainDateTime(2020, 3, 8, 2, 30);
check("pdt gap compatible", () => gapDt.toZonedDateTime("America/New_York", { disambiguation: "compatible" }));
check("pdt gap earlier", () => gapDt.toZonedDateTime("America/New_York", { disambiguation: "earlier" }));
check("pdt gap later", () => gapDt.toZonedDateTime("America/New_York", { disambiguation: "later" }));
check("pdt gap reject", () => gapDt.toZonedDateTime("America/New_York", { disambiguation: "reject" }));

let foldDt = new Temporal.PlainDateTime(2020, 11, 1, 1, 30);
check("pdt fold compatible", () => foldDt.toZonedDateTime("America/New_York", { disambiguation: "compatible" }));
check("pdt fold earlier", () => foldDt.toZonedDateTime("America/New_York", { disambiguation: "earlier" }));
check("pdt fold later", () => foldDt.toZonedDateTime("America/New_York", { disambiguation: "later" }));
check("pdt fold reject", () => foldDt.toZonedDateTime("America/New_York", { disambiguation: "reject" }));

// PlainDate.prototype.toZonedDateTime midnight-in-gap (America/Sao_Paulo 2018-11-04) & DST gap plainTime
let spDate = new Temporal.PlainDate(2018, 11, 4);
print("pd sao paulo startOfDay:", spDate.toZonedDateTime("America/Sao_Paulo").toString());
print("pd ny gap time:", new Temporal.PlainDate(2020, 3, 8).toZonedDateTime({ timeZone: "America/New_York", plainTime: "02:30" }).toString());

// ZonedDateTime.prototype.until/since across DST transitions
let torontoStart = new Temporal.PlainDate(1919, 3, 31).toZonedDateTime("America/Toronto");
let torontoMid = new Temporal.PlainDate(1919, 3, 31).toZonedDateTime({ timeZone: "America/Toronto", plainTime: new Temporal.PlainTime() });
print("toronto cross-midnight gap:", torontoStart.until(torontoMid).toString(), torontoMid.since(torontoStart).toString(), torontoStart.since(torontoMid).toString());
let nySpring0 = Temporal.ZonedDateTime.from("2020-03-08T00:00:00[America/New_York]");
let nySpring1 = Temporal.ZonedDateTime.from("2020-03-09T00:00:00[America/New_York]");
let nyFall0 = Temporal.ZonedDateTime.from("2020-11-01T00:00:00[America/New_York]");
let nyFall1 = Temporal.ZonedDateTime.from("2020-11-02T00:00:00[America/New_York]");
print("ny dst elapsed:", nySpring0.until(nySpring1).toString(), nyFall0.until(nyFall1).toString());
print("alias date zero:", calcutta.until(kolkata, { largestUnit: "day" }).toString());

// Rule change without UTC offset change (Europe/London 1968-10-27 skipped)
let londonPrev = new Temporal.ZonedDateTime(0n, "Europe/London").getTimeZoneTransition("previous");
let londonNext = new Temporal.ZonedDateTime(-39488400000000000n, "Europe/London").getTimeZoneTransition("next");
print("london real transitions:", londonPrev.epochNanoseconds, londonPrev.toString(), londonNext.epochNanoseconds, londonNext.toString());

// International Date Line skipped day (Pacific/Apia 2011-12-30: -10:00 -> +14:00)
let apiaSkipped = new Temporal.PlainDate(2011, 12, 30);
print("apia skipped startOfDay:", apiaSkipped.toZonedDateTime("Pacific/Apia").toString(), Temporal.ZonedDateTime.from("2011-12-30[Pacific/Apia]").toString());
for (let dis of ["compatible", "earlier", "later", "reject"]) {
  check("apia 12:30 " + dis, () => new Temporal.PlainDateTime(2011, 12, 30, 12, 30).toZonedDateTime("Pacific/Apia", { disambiguation: dis }));
}
"#;

#[test]
fn temporal_zoned_date_time_core_matches_pinned_native_jsc() {
    let rust_out = run_rust(PARITY_SCRIPT_CORE);
    assert!(!rust_out.is_empty());
    if let Some(jsc) = native_jsc_path() {
        let native_out = run_native(&jsc, PARITY_SCRIPT_CORE);
        assert_eq!(
            rust_out, native_out,
            "Rust Temporal.ZonedDateTime core output diverged from live pinned NATIVE_JSC"
        );
    }
}

#[cfg(feature = "system-icu")]
#[test]
fn temporal_zoned_date_time_icu_matches_pinned_native_jsc() {
    let rust_out = run_rust(PARITY_SCRIPT_ICU);
    assert!(!rust_out.is_empty());
    if let Some(jsc) = native_jsc_path() {
        let native_out = run_native(&jsc, PARITY_SCRIPT_ICU);
        assert_eq!(
            rust_out, native_out,
            "Rust Temporal.ZonedDateTime ICU output diverged from live pinned NATIVE_JSC"
        );
    }
}

#[test]
fn temporal_zoned_date_time_survives_gc_and_has_no_placeholders() {
    let out = run_rust(
        r#"
        print("unimplemented methods absent:",
          typeof Temporal.ZonedDateTime.prototype.with,
          typeof Temporal.ZonedDateTime.prototype.add,
          typeof Temporal.ZonedDateTime.prototype.subtract,
          typeof Temporal.ZonedDateTime.prototype.until,
          typeof Temporal.ZonedDateTime.prototype.since,
          typeof Temporal.ZonedDateTime.prototype.round,
          Object.hasOwn(Temporal.ZonedDateTime.prototype, "toLocaleString"));

        let keep = new Temporal.ZonedDateTime(1709210096789123456n, "+05:30", "gregory");
        for (let i = 0; i < 2000; ++i) {
          let tmp = new Temporal.ZonedDateTime(BigInt(i) * 1000000000n, "UTC");
          tmp.toString();
        }
        print("gc survivor:", keep.toString(), keep.epochNanoseconds, keep.era, keep.eraYear, keep.offset);
        "#,
    );
    assert_eq!(
        out,
        [
            "unimplemented methods absent: undefined undefined undefined function function undefined false",
            "gc survivor: 2024-02-29T18:04:56.789123456+05:30[+05:30][u-ca=gregory] 1709210096789123456 ce 2024 +05:30",
        ]
    );
}

#[test]
fn zoned_date_time_calendar_difference_is_explicitly_unsupported() {
    let err = script(
        r#"
        const a = new Temporal.ZonedDateTime(0n, "UTC");
        const b = new Temporal.ZonedDateTime(86400_000_000_000n, "UTC");
        a.until(b, { largestUnit: "day" });
        "#,
    )
    .execute_value_with_output(1_000_000, |_| {})
    .expect_err("non-zero date-unit ZonedDateTime.until must remain explicitly unsupported");
    let msg = format!("{err:?}");
    assert!(
        msg.contains("Unsupported") && msg.contains("Temporal.ZonedDateTime calendar difference"),
        "expected explicit Unsupported error, got: {msg}"
    );
}

#[cfg(feature = "system-icu")]
const FOCUSED_ZDT_TEST262_CASES: &[&str] = &[
    "test/built-ins/Temporal/Instant/prototype/toZonedDateTimeISO/to-zoned-date-time-iso.js",
    "test/built-ins/Temporal/Instant/prototype/toZonedDateTimeISO/branding.js",
    "test/built-ins/Temporal/Instant/prototype/toZonedDateTimeISO/timezone-case-insensitive.js",
    "test/built-ins/Temporal/Instant/prototype/toZonedDateTimeISO/timezone-string-datetime.js",
    "test/built-ins/Temporal/Instant/prototype/toZonedDateTimeISO/timezone-string-leap-second.js",
    "test/built-ins/Temporal/Instant/prototype/toZonedDateTimeISO/timezone-string-sub-minute-offset.js",
    "test/built-ins/Temporal/Instant/prototype/toZonedDateTimeISO/timezone-wrong-type.js",
    "test/built-ins/Temporal/ZonedDateTime/construction-and-properties.js",
    "test/built-ins/Temporal/ZonedDateTime/constructor.js",
    "test/built-ins/Temporal/ZonedDateTime/limits.js",
    "test/built-ins/Temporal/ZonedDateTime/calendar-case-insensitive.js",
    "test/built-ins/Temporal/ZonedDateTime/calendar-wrong-type.js",
    "test/built-ins/Temporal/ZonedDateTime/compare/basic.js",
    "test/built-ins/Temporal/ZonedDateTime/compare/argument-string-limits.js",
    "test/built-ins/Temporal/ZonedDateTime/compare/argument-string-time-zone-annotation.js",
    "test/built-ins/Temporal/ZonedDateTime/from/argument-zoneddatetime.js",
    "test/built-ins/Temporal/ZonedDateTime/from/argument-string-limits.js",
    "test/built-ins/Temporal/ZonedDateTime/from/argument-string-time-zone-annotation.js",
    "test/built-ins/Temporal/ZonedDateTime/from/argument-propertybag-timezone-wrong-type.js",
    "test/built-ins/Temporal/ZonedDateTime/from/offset-undefined.js",
    "test/built-ins/Temporal/ZonedDateTime/from/timezone-case-insensitive.js",
    "test/built-ins/Temporal/ZonedDateTime/prototype/equals/branding.js",
    "test/built-ins/Temporal/ZonedDateTime/prototype/epochMilliseconds/basic.js",
    "test/built-ins/Temporal/ZonedDateTime/prototype/epochNanoseconds/basic.js",
    "test/built-ins/Temporal/ZonedDateTime/prototype/hoursInDay/basic.js",
    "test/built-ins/Temporal/ZonedDateTime/prototype/offset/basic.js",
    "test/built-ins/Temporal/ZonedDateTime/prototype/offsetNanoseconds/basic.js",
    "test/built-ins/Temporal/ZonedDateTime/prototype/startOfDay/basic.js",
    "test/built-ins/Temporal/ZonedDateTime/prototype/toInstant/branding.js",
    "test/built-ins/Temporal/ZonedDateTime/prototype/toPlainDate/basic.js",
    "test/built-ins/Temporal/ZonedDateTime/prototype/toPlainTime/basic.js",
    "test/built-ins/Temporal/ZonedDateTime/prototype/toPlainDateTime/basic.js",
    "test/built-ins/Temporal/ZonedDateTime/prototype/toJSON/basic.js",
    "test/built-ins/Temporal/ZonedDateTime/prototype/valueOf/basic.js",
    "test/built-ins/Temporal/ZonedDateTime/prototype/withTimeZone/branding.js",
    "test/built-ins/Temporal/ZonedDateTime/prototype/withCalendar/branding.js",
    "test/built-ins/Temporal/ZonedDateTime/prototype/getTimeZoneTransition/branding.js",
    "test/built-ins/Temporal/PlainDateTime/prototype/toZonedDateTime/basic.js",
    "test/built-ins/Temporal/PlainDateTime/prototype/toZonedDateTime/disambiguation.js",
    "test/built-ins/Temporal/PlainDateTime/prototype/toZonedDateTime/fixed-offset-near-date-time-limits.js",
    "test/built-ins/Temporal/PlainDateTime/prototype/toZonedDateTime/invalid-instant.js",
    "test/built-ins/Temporal/PlainDateTime/prototype/toZonedDateTime/plain-date-time-near-limits.js",
    "test/built-ins/Temporal/PlainDateTime/prototype/toZonedDateTime/timezone-string-multiple-offsets.js",
    "test/built-ins/Temporal/PlainDateTime/prototype/toZonedDateTime/two-digit-year.js",
    "test/built-ins/Temporal/PlainDateTime/prototype/toZonedDateTime/negative-year.js",
    "test/built-ins/Temporal/PlainDate/prototype/toZonedDateTime/basic.js",
    "test/built-ins/Temporal/PlainDate/prototype/toZonedDateTime/argument-zoneddatetime-negative-epochnanoseconds.js",
    "test/built-ins/Temporal/PlainDate/prototype/toZonedDateTime/get-start-of-day-throws.js",
    "test/built-ins/Temporal/PlainDate/prototype/toZonedDateTime/throws-if-combined-date-time-outside-valid-iso-range.js",
    "test/intl402/Temporal/PlainDateTime/prototype/toZonedDateTime/dst-disambiguation.js",
    "test/intl402/Temporal/PlainDateTime/prototype/toZonedDateTime/multiple-instants.js",
    "test/built-ins/Temporal/PlainDateTime/compare/argument-zoneddatetime-negative-epochnanoseconds.js",
    "test/built-ins/Temporal/PlainDateTime/from/argument-zoneddatetime-balance-negative-time-units.js",
    "test/built-ins/Temporal/PlainDateTime/from/argument-zoneddatetime-negative-epochnanoseconds.js",
    "test/built-ins/Temporal/PlainDate/from/argument-zoneddatetime-slots.js",
    "test/built-ins/Temporal/PlainDate/compare/argument-zoneddatetime-slots.js",
    "test/built-ins/Temporal/ZonedDateTime/prototype/toPlainDateTime/limits.js",
    "test/built-ins/Temporal/ZonedDateTime/prototype/toPlainDateTime/negative-epochnanoseconds.js",
    "test/built-ins/Temporal/ZonedDateTime/prototype/toPlainDateTime/balance-negative-time-units.js",
    "test/intl402/Temporal/ZonedDateTime/prototype/toPlainDateTime/dst.js",
    "test/intl402/Temporal/ZonedDateTime/prototype/toPlainDate/preserves-calendar.js",
    "test/intl402/Temporal/PlainDateTime/from/calendar-invalid-era-with-era-year.js",
    "test/intl402/Temporal/PlainDateTime/from/canonicalize-era-codes.js",
    "test/intl402/Temporal/PlainDateTime/from/era-boundary-gregory.js",
    "test/intl402/Temporal/PlainDateTime/prototype/era/basic.js",
    "test/intl402/Temporal/PlainDateTime/prototype/eraYear/basic.js",
    "test/intl402/Temporal/PlainDateTime/prototype/inLeapYear/basic-buddhist.js",
    "test/intl402/Temporal/PlainDateTime/prototype/daysInYear/basic-buddhist.js",
    "test/intl402/Temporal/PlainDateTime/prototype/with/basic-buddhist.js",
    "test/intl402/Temporal/PlainDateTime/prototype/with/leap-year-buddhist.js",
    "test/intl402/Temporal/PlainDateTime/prototype/with/mutually-exclusive-fields-buddhist.js",
    "test/intl402/Temporal/PlainDateTime/prototype/add/leap-year-buddhist.js",
    "test/intl402/Temporal/ZonedDateTime/from/calendar-invalid-era-with-era-year.js",
    "test/intl402/Temporal/ZonedDateTime/from/canonicalize-era-codes.js",
    "test/intl402/Temporal/ZonedDateTime/from/era-boundary-gregory.js",
    "test/intl402/Temporal/ZonedDateTime/prototype/era/basic.js",
    "test/intl402/Temporal/ZonedDateTime/prototype/eraYear/basic.js",
    "test/intl402/Temporal/ZonedDateTime/prototype/inLeapYear/basic-buddhist.js",
    "test/intl402/Temporal/ZonedDateTime/prototype/daysInYear/basic-buddhist.js",
    "test/intl402/Temporal/PlainDate/prototype/toZonedDateTime/dst-skipped-cross-midnight.js",
    "test/intl402/Temporal/ZonedDateTime/from/dst-skipped-cross-midnight.js",
    "test/built-ins/Temporal/ZonedDateTime/prototype/until/zoneddatetime-string.js",
    "test/built-ins/Temporal/ZonedDateTime/prototype/until/invalid-increments.js",
    "test/built-ins/Temporal/ZonedDateTime/prototype/until/float64-representable-integer.js",
    "test/built-ins/Temporal/ZonedDateTime/prototype/until/defaults-to-returning-hours.js",
    "test/built-ins/Temporal/ZonedDateTime/prototype/until/branding.js",
    "test/built-ins/Temporal/ZonedDateTime/prototype/since/zoneddatetime-string.js",
    "test/built-ins/Temporal/ZonedDateTime/prototype/since/roundingincrement-out-of-range.js",
    "test/built-ins/Temporal/ZonedDateTime/prototype/since/float64-representable-integer.js",
    "test/built-ins/Temporal/ZonedDateTime/prototype/since/defaults-to-returning-hours.js",
    "test/built-ins/Temporal/ZonedDateTime/prototype/since/branding.js",
];

#[cfg(feature = "system-icu")]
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

#[cfg(feature = "system-icu")]
#[test]
fn replay_zoned_date_time_test262_cases() {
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

    for &path in FOCUSED_ZDT_TEST262_CASES {
        let body = git_show_test262(&webkit, path);
        let combined = format!("{sta}\n{assert_js}\n{helpers}\n{body}");
        let rust_out = run_rust(&combined);
        assert!(
            rust_out.is_empty(),
            "Test262 case {path} failed in Rust: {rust_out:?}"
        );
        if let Some(jsc) = &native {
            let native_out = run_native(jsc, &combined);
            assert_eq!(rust_out, native_out, "Test262 parity mismatch on {path}");
        }
    }
}
