// SPDX-License-Identifier: BSD-3-Clause
//! Script-visible parity tests and Test262 replay for
//! `Temporal.Instant.prototype.{until,since}` and `Temporal.PlainDate.prototype.{until,since}`.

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

// 1. Method descriptors
for (let [ctorName, proto] of [
  ["Instant", Temporal.Instant.prototype],
  ["PlainDate", Temporal.PlainDate.prototype],
]) {
  for (let name of ["until", "since"]) {
    let d = Object.getOwnPropertyDescriptor(proto, name);
    print(ctorName + "." + name + ":", d.writable, d.enumerable, d.configurable, d.value.length, d.value.name);
  }
}

// 2. Instant.prototype.until & since
let i1 = Temporal.Instant.from("2020-01-01T00:00:00Z");
let i2 = Temporal.Instant.from("2020-01-01T02:35:45.123456789Z");
print("i until default:", i1.until(i2).toString());
print("i since default:", i2.since(i1).toString());
print("i until rev:", i2.until(i1).toString());
print("i since rev:", i1.since(i2).toString());
print("i until hour:", i1.until(i2, { largestUnit: "hour" }).toString());
print("i until min ceil:", i1.until(i2, { largestUnit: "hour", smallestUnit: "minute", roundingMode: "ceil" }).toString());
print("i since min ceil:", i2.since(i1, { largestUnit: "hour", smallestUnit: "minute", roundingMode: "ceil" }).toString());
print("i since min floor:", i2.since(i1, { largestUnit: "hour", smallestUnit: "minute", roundingMode: "floor" }).toString());
print("i until inc 15m:", i1.until(i2, { smallestUnit: "minute", roundingIncrement: 15, roundingMode: "halfExpand" }).toString());
print("i until string arg:", i1.until("2020-01-01T00:01:30Z").toString());
check("i until day disallowed", () => i1.until(i2, { largestUnit: "day" }));
check("i until inc 24h disallowed", () => i1.until(i2, { smallestUnit: "hour", roundingIncrement: 24 }));
check("i until branding", () => Temporal.Instant.prototype.until.call({}, i2));
check("i since bad string", () => i1.since("not-an-instant"));

// Option read order on Instant.until
{
  let order = [];
  let opts = {
    get largestUnit() { order.push("largestUnit"); return "hour"; },
    get roundingIncrement() { order.push("roundingIncrement"); return 5; },
    get roundingMode() { order.push("roundingMode"); return "floor"; },
    get smallestUnit() { order.push("smallestUnit"); return "minute"; },
  };
  let r = i1.until(i2, opts);
  print("i until order:", order.join(","), r.toString());
}

// 3. PlainDate.prototype.until & since
let d1 = new Temporal.PlainDate(2020, 1, 31);
let d2 = new Temporal.PlainDate(2024, 3, 15);
print("d until default:", d1.until(d2).toString());
print("d since default:", d2.since(d1).toString());
print("d until rev:", d2.until(d1).toString());
print("d since rev:", d1.since(d2).toString());
print("d until eq:", d1.until(d1).toString());
print("d until year:", d1.until(d2, { largestUnit: "year" }).toString());
print("d until month:", d1.until(d2, { largestUnit: "month" }).toString());
print("d until week:", d1.until(d2, { largestUnit: "week" }).toString());
print("d until round month ceil:", d1.until(d2, { largestUnit: "year", smallestUnit: "month", roundingMode: "ceil" }).toString());
print("d since round month ceil:", d2.since(d1, { largestUnit: "year", smallestUnit: "month", roundingMode: "ceil" }).toString());
print("d since round month floor:", d2.since(d1, { largestUnit: "year", smallestUnit: "month", roundingMode: "floor" }).toString());
print("d until round 10d:", d1.until(d2, { smallestUnit: "day", roundingIncrement: 10, roundingMode: "halfExpand" }).toString());
print("d until bag arg:", d1.until({ year: 2020, month: 2, day: 29 }, { largestUnit: "month" }).toString());
check("d until hour disallowed", () => d1.until(d2, { largestUnit: "hour" }));
check("d since smallest>largest", () => d2.since(d1, { largestUnit: "month", smallestUnit: "year" }));
check("d until branding", () => Temporal.PlainDate.prototype.until.call(i1, d2));
check("d since bad inc", () => d2.since(d1, { roundingIncrement: 0 }));

// Cross-realm Duration returned from until/since
{
  let other = createGlobalObject();
  let oi = new other.Temporal.Instant(1_000_000_000n);
  let r = Temporal.Instant.prototype.until.call(oi, new Temporal.Instant(2_000_000_000n));
  print("cross-realm diff:", r instanceof Temporal.Duration, r instanceof other.Temporal.Duration, r.toString());
}
"#;

#[test]
fn temporal_instant_and_plain_date_diff_match_pinned_native_jsc() {
    let rust_out = run_rust(PARITY_SCRIPT);
    assert!(rust_out.len() > 30);
    if let Some(jsc) = native_jsc_path() {
        let native_out = run_native(&jsc, PARITY_SCRIPT);
        assert_eq!(
            rust_out, native_out,
            "Rust Instant/PlainDate until/since diverged from live pinned NATIVE_JSC"
        );
    }
}

const DIFF_TEST262_CASES: &[&str] = &[
    "test/built-ins/Temporal/Instant/prototype/since/argument-string-invalid.js",
    "test/built-ins/Temporal/Instant/prototype/since/valid-increments.js",
    "test/built-ins/Temporal/Instant/prototype/until/argument-string-invalid.js",
    "test/built-ins/Temporal/Instant/prototype/until/argument-string-limits.js",
    "test/built-ins/Temporal/Instant/prototype/until/branding.js",
    "test/built-ins/Temporal/Instant/prototype/until/no-fractional-minutes-hours.js",
    "test/built-ins/Temporal/PlainDate/prototype/since/argument-string-minus-sign.js",
    "test/built-ins/Temporal/PlainDate/prototype/since/largestunit-invalid-string.js",
    "test/built-ins/Temporal/PlainDate/prototype/since/roundingincrement-out-of-range.js",
    "test/built-ins/Temporal/PlainDate/prototype/until/argument-string-with-utc-designator.js",
    "test/built-ins/Temporal/PlainDate/prototype/until/smallestunit-invalid-string.js",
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
fn replay_instant_and_plain_date_diff_test262_cases() {
    let Some(webkit) = std::env::var_os("WEBKIT_SOURCE")
        .map(PathBuf::from)
        .filter(|p| p.exists())
    else {
        return;
    };
    let sta = git_show_test262(&webkit, "harness/sta.js");
    let assert_js = git_show_test262(&webkit, "harness/assert.js");
    let native = native_jsc_path();

    for &path in DIFF_TEST262_CASES {
        let body = git_show_test262(&webkit, path);
        let combined = format!("{sta}\n{assert_js}\n{body}");
        let rust_out = run_rust(&combined);
        if let Some(jsc) = &native {
            let native_out = run_native(jsc, &combined);
            assert_eq!(rust_out, native_out, "Test262 parity mismatch on {path}");
        }
    }
}
