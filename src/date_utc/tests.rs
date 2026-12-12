// SPDX-License-Identifier: BSD-3-Clause
//! Tests for the UTC `Date` operations.
//!
//! The always-run tests check hand-derived values and a small table recorded once from the
//! pinned native `jsc` shell. The live differential tests are `#[ignore]`d: they run the same
//! operations in the shell, over boundary time values, boundary arguments and a seeded
//! random walk, and compare every result and every stored time value. They need two
//! environment variables, `NATIVE_JSC` (the shell) and `WEBKIT_RELEASE` (the build
//! directory, whose `lib` holds the shared library the shell loads):
//!
//! ```text
//! NATIVE_JSC=/path/to/jsc WEBKIT_RELEASE=/path/to/release cargo test -- --include-ignored
//! ```
//!
//! Run explicitly, they fail, rather than skip, if either is missing, and the shell is
//! killed if it does not finish in two minutes. The shell runs in a zone other than UTC to
//! show that nothing here depends on it.

use super::*;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const MAX: f64 = 8.64e15;

/// What an operation gave back.
#[derive(Clone, Debug, PartialEq)]
enum Out {
    Num(f64),
    Text(String),
    /// `RangeError`: only `toISOString` throws.
    Throws,
}

/// A return value and the time value of the object afterwards.
#[derive(Clone, Debug)]
struct Outcome {
    ret: Out,
    time: f64,
}

/// Equal as `Object.is` says: NaN is NaN, and `-0` is not `+0`.
fn same_num(a: f64, b: f64) -> bool {
    (a.is_nan() && b.is_nan()) || a.to_bits() == b.to_bits()
}

fn same(a: &Outcome, b: &Outcome) -> bool {
    same_num(a.time, b.time)
        && match (&a.ret, &b.ret) {
            (Out::Num(x), Out::Num(y)) => same_num(*x, *y),
            (x, y) => x == y,
        }
}

/// A number as JavaScript source reads it back exactly.
fn js_num(x: f64) -> String {
    if x.is_nan() {
        "NaN".to_owned()
    } else if x.is_infinite() {
        if x < 0.0 { "-Infinity" } else { "Infinity" }.to_owned()
    } else {
        format!("{x:?}")
    }
}

fn parse_num(s: &str) -> f64 {
    match s {
        "-0" => -0.0,
        "Infinity" => f64::INFINITY,
        "-Infinity" => f64::NEG_INFINITY,
        _ => s.parse().unwrap_or_else(|_| panic!("not a number: {s:?}")),
    }
}

fn parse_args(s: &str) -> Vec<f64> {
    if s.is_empty() {
        Vec::new()
    } else {
        s.split(',').map(parse_num).collect()
    }
}

/// Every operation under test, by its JavaScript name.
const GETTERS: &[&str] = &[
    "getTime",
    "valueOf",
    "getUTCFullYear",
    "getUTCMonth",
    "getUTCDate",
    "getUTCDay",
    "getUTCHours",
    "getUTCMinutes",
    "getUTCSeconds",
    "getUTCMilliseconds",
    "toISOString",
    "toUTCString",
    "toGMTString",
];
/// The setters, each with the number of arguments it uses.
const SETTERS: &[(&str, usize)] = &[
    ("setTime", 1),
    ("setUTCMilliseconds", 1),
    ("setUTCSeconds", 2),
    ("setUTCMinutes", 3),
    ("setUTCHours", 4),
    ("setUTCDate", 1),
    ("setUTCMonth", 2),
    ("setUTCFullYear", 3),
];

/// Runs one operation the way the host function would, on a date holding `time` (clipped,
/// like `new Date(time)`).
fn run_rust(time: f64, method: &str, args: &[f64]) -> Outcome {
    let mut date = UtcDate::clipped(time);
    let num = |x: f64| Out::Num(x);
    let ret = match method {
        "getTime" | "valueOf" => num(date.get_time()),
        "getUTCFullYear" => num(date.get_utc_full_year()),
        "getUTCMonth" => num(date.get_utc_month()),
        "getUTCDate" => num(date.get_utc_date()),
        "getUTCDay" => num(date.get_utc_day()),
        "getUTCHours" => num(date.get_utc_hours()),
        "getUTCMinutes" => num(date.get_utc_minutes()),
        "getUTCSeconds" => num(date.get_utc_seconds()),
        "getUTCMilliseconds" => num(date.get_utc_milliseconds()),
        "toISOString" => date.to_iso_string().map_or(Out::Throws, Out::Text),
        "toUTCString" | "toGMTString" => Out::Text(date.to_utc_string()),
        "setTime" => num(date.set_time(args.first().copied().unwrap_or(f64::NAN))),
        "setUTCMilliseconds" => num(date.set_utc_milliseconds(args)),
        "setUTCSeconds" => num(date.set_utc_seconds(args)),
        "setUTCMinutes" => num(date.set_utc_minutes(args)),
        "setUTCHours" => num(date.set_utc_hours(args)),
        "setUTCDate" => num(date.set_utc_date(args)),
        "setUTCMonth" => num(date.set_utc_month(args)),
        "setUTCFullYear" => num(date.set_utc_full_year(args)),
        "UTC" => num(date_utc(args)),
        _ => panic!("unknown method {method}"),
    };
    Outcome {
        ret,
        time: date.get_time(),
    }
}

/// Reads an outcome as the native script prints it: `kind TAB result TAB time`.
fn parse_outcome(kind: &str, ret: &str, time: &str) -> Outcome {
    let ret = match kind {
        "n" => Out::Num(parse_num(ret)),
        "s" => Out::Text(ret.to_owned()),
        "e" => {
            assert_eq!(ret, "RangeError");
            Out::Throws
        }
        _ => panic!("unknown kind {kind:?}"),
    };
    Outcome {
        ret,
        time: parse_num(time),
    }
}

fn check(time: f64, method: &str, args: &[f64], expected: &Outcome) {
    let actual = run_rust(time, method, args);
    assert!(
        same(&actual, expected),
        "new Date({}).{method}({}): rust {actual:?}, jsc {expected:?}",
        js_num(time),
        args.iter()
            .map(|&a| js_num(a))
            .collect::<Vec<_>>()
            .join(", ")
    );
}

/// A date at the given UTC fields.
fn at(year: f64, month: f64, day: f64, hour: f64, minute: f64, second: f64, ms: f64) -> f64 {
    date_utc(&[year, month, day, hour, minute, second, ms])
}

/// `(time, method, arguments, kind, result, time afterwards)`, recorded from the pinned native
/// shell under `TZ=America/Los_Angeles`. Numbers are as JavaScript prints them; `kind` is `n`
/// for a number, `s` for a string and `e` for a `RangeError`.
#[rustfmt::skip]
const NATIVE: &[(&str, &str, &str, &str, &str, &str)] = &[
    ("0", "getTime", "", "n", "0", "0"),
    ("0", "getUTCFullYear", "", "n", "1970", "0"),
    ("0", "getUTCMonth", "", "n", "0", "0"),
    ("0", "getUTCDate", "", "n", "1", "0"),
    ("0", "getUTCDay", "", "n", "4", "0"),
    ("0", "getUTCHours", "", "n", "0", "0"),
    ("0", "getUTCMinutes", "", "n", "0", "0"),
    ("0", "getUTCSeconds", "", "n", "0", "0"),
    ("0", "getUTCMilliseconds", "", "n", "0", "0"),
    ("0", "toISOString", "", "s", "1970-01-01T00:00:00.000Z", "0"),
    ("0", "toUTCString", "", "s", "Thu, 01 Jan 1970 00:00:00 GMT", "0"),
    ("-1", "getTime", "", "n", "-1", "-1"),
    ("-1", "getUTCFullYear", "", "n", "1969", "-1"),
    ("-1", "getUTCMonth", "", "n", "11", "-1"),
    ("-1", "getUTCDate", "", "n", "31", "-1"),
    ("-1", "getUTCDay", "", "n", "3", "-1"),
    ("-1", "getUTCHours", "", "n", "23", "-1"),
    ("-1", "getUTCMinutes", "", "n", "59", "-1"),
    ("-1", "getUTCSeconds", "", "n", "59", "-1"),
    ("-1", "getUTCMilliseconds", "", "n", "999", "-1"),
    ("-1", "toISOString", "", "s", "1969-12-31T23:59:59.999Z", "-1"),
    ("-1", "toUTCString", "", "s", "Wed, 31 Dec 1969 23:59:59 GMT", "-1"),
    ("951782400000", "getTime", "", "n", "951782400000", "951782400000"),
    ("951782400000", "getUTCFullYear", "", "n", "2000", "951782400000"),
    ("951782400000", "getUTCMonth", "", "n", "1", "951782400000"),
    ("951782400000", "getUTCDate", "", "n", "29", "951782400000"),
    ("951782400000", "getUTCDay", "", "n", "2", "951782400000"),
    ("951782400000", "getUTCHours", "", "n", "0", "951782400000"),
    ("951782400000", "getUTCMinutes", "", "n", "0", "951782400000"),
    ("951782400000", "getUTCSeconds", "", "n", "0", "951782400000"),
    ("951782400000", "getUTCMilliseconds", "", "n", "0", "951782400000"),
    ("951782400000", "toISOString", "", "s", "2000-02-29T00:00:00.000Z", "951782400000"),
    ("951782400000", "toUTCString", "", "s", "Tue, 29 Feb 2000 00:00:00 GMT", "951782400000"),
    ("1709210096789", "getTime", "", "n", "1709210096789", "1709210096789"),
    ("1709210096789", "getUTCFullYear", "", "n", "2024", "1709210096789"),
    ("1709210096789", "getUTCMonth", "", "n", "1", "1709210096789"),
    ("1709210096789", "getUTCDate", "", "n", "29", "1709210096789"),
    ("1709210096789", "getUTCDay", "", "n", "4", "1709210096789"),
    ("1709210096789", "getUTCHours", "", "n", "12", "1709210096789"),
    ("1709210096789", "getUTCMinutes", "", "n", "34", "1709210096789"),
    ("1709210096789", "getUTCSeconds", "", "n", "56", "1709210096789"),
    ("1709210096789", "getUTCMilliseconds", "", "n", "789", "1709210096789"),
    ("1709210096789", "toISOString", "", "s", "2024-02-29T12:34:56.789Z", "1709210096789"),
    ("1709210096789", "toUTCString", "", "s", "Thu, 29 Feb 2024 12:34:56 GMT", "1709210096789"),
    ("-62167219200001", "getTime", "", "n", "-62167219200001", "-62167219200001"),
    ("-62167219200001", "getUTCFullYear", "", "n", "-1", "-62167219200001"),
    ("-62167219200001", "getUTCMonth", "", "n", "11", "-62167219200001"),
    ("-62167219200001", "getUTCDate", "", "n", "31", "-62167219200001"),
    ("-62167219200001", "getUTCDay", "", "n", "5", "-62167219200001"),
    ("-62167219200001", "getUTCHours", "", "n", "23", "-62167219200001"),
    ("-62167219200001", "getUTCMinutes", "", "n", "59", "-62167219200001"),
    ("-62167219200001", "getUTCSeconds", "", "n", "59", "-62167219200001"),
    ("-62167219200001", "getUTCMilliseconds", "", "n", "999", "-62167219200001"),
    ("-62167219200001", "toISOString", "", "s", "-000001-12-31T23:59:59.999Z", "-62167219200001"),
    ("-62167219200001", "toUTCString", "", "s", "Fri, 31 Dec -0001 23:59:59 GMT", "-62167219200001"),
    ("253402300800000", "getTime", "", "n", "253402300800000", "253402300800000"),
    ("253402300800000", "getUTCFullYear", "", "n", "10000", "253402300800000"),
    ("253402300800000", "getUTCMonth", "", "n", "0", "253402300800000"),
    ("253402300800000", "getUTCDate", "", "n", "1", "253402300800000"),
    ("253402300800000", "getUTCDay", "", "n", "6", "253402300800000"),
    ("253402300800000", "getUTCHours", "", "n", "0", "253402300800000"),
    ("253402300800000", "getUTCMinutes", "", "n", "0", "253402300800000"),
    ("253402300800000", "getUTCSeconds", "", "n", "0", "253402300800000"),
    ("253402300800000", "getUTCMilliseconds", "", "n", "0", "253402300800000"),
    ("253402300800000", "toISOString", "", "s", "+010000-01-01T00:00:00.000Z", "253402300800000"),
    ("253402300800000", "toUTCString", "", "s", "Sat, 01 Jan 10000 00:00:00 GMT", "253402300800000"),
    ("8.64e15", "getTime", "", "n", "8640000000000000", "8640000000000000"),
    ("8.64e15", "getUTCFullYear", "", "n", "275760", "8640000000000000"),
    ("8.64e15", "getUTCMonth", "", "n", "8", "8640000000000000"),
    ("8.64e15", "getUTCDate", "", "n", "13", "8640000000000000"),
    ("8.64e15", "getUTCDay", "", "n", "6", "8640000000000000"),
    ("8.64e15", "getUTCHours", "", "n", "0", "8640000000000000"),
    ("8.64e15", "getUTCMinutes", "", "n", "0", "8640000000000000"),
    ("8.64e15", "getUTCSeconds", "", "n", "0", "8640000000000000"),
    ("8.64e15", "getUTCMilliseconds", "", "n", "0", "8640000000000000"),
    ("8.64e15", "toISOString", "", "s", "+275760-09-13T00:00:00.000Z", "8640000000000000"),
    ("8.64e15", "toUTCString", "", "s", "Sat, 13 Sep 275760 00:00:00 GMT", "8640000000000000"),
    ("-8.64e15", "getTime", "", "n", "-8640000000000000", "-8640000000000000"),
    ("-8.64e15", "getUTCFullYear", "", "n", "-271821", "-8640000000000000"),
    ("-8.64e15", "getUTCMonth", "", "n", "3", "-8640000000000000"),
    ("-8.64e15", "getUTCDate", "", "n", "20", "-8640000000000000"),
    ("-8.64e15", "getUTCDay", "", "n", "2", "-8640000000000000"),
    ("-8.64e15", "getUTCHours", "", "n", "0", "-8640000000000000"),
    ("-8.64e15", "getUTCMinutes", "", "n", "0", "-8640000000000000"),
    ("-8.64e15", "getUTCSeconds", "", "n", "0", "-8640000000000000"),
    ("-8.64e15", "getUTCMilliseconds", "", "n", "0", "-8640000000000000"),
    ("-8.64e15", "toISOString", "", "s", "-271821-04-20T00:00:00.000Z", "-8640000000000000"),
    ("-8.64e15", "toUTCString", "", "s", "Tue, 20 Apr -271821 00:00:00 GMT", "-8640000000000000"),
    ("NaN", "getTime", "", "n", "NaN", "NaN"),
    ("NaN", "getUTCFullYear", "", "n", "NaN", "NaN"),
    ("NaN", "getUTCMonth", "", "n", "NaN", "NaN"),
    ("NaN", "getUTCDate", "", "n", "NaN", "NaN"),
    ("NaN", "getUTCDay", "", "n", "NaN", "NaN"),
    ("NaN", "getUTCHours", "", "n", "NaN", "NaN"),
    ("NaN", "getUTCMinutes", "", "n", "NaN", "NaN"),
    ("NaN", "getUTCSeconds", "", "n", "NaN", "NaN"),
    ("NaN", "getUTCMilliseconds", "", "n", "NaN", "NaN"),
    ("NaN", "toISOString", "", "e", "RangeError", "NaN"),
    ("NaN", "toUTCString", "", "s", "Invalid Date", "NaN"),
    ("0", "setUTCMilliseconds", "1500", "n", "1500", "1500"),
    ("0", "setUTCMilliseconds", "-1", "n", "-1", "-1"),
    ("0", "setUTCMilliseconds", "", "n", "NaN", "NaN"),
    ("0", "setUTCMilliseconds", "NaN", "n", "NaN", "NaN"),
    ("1709210096789", "setUTCSeconds", "75", "n", "1709210115789", "1709210115789"),
    ("1709210096789", "setUTCSeconds", "5,1234", "n", "1709210046234", "1709210046234"),
    ("1709210096789", "setUTCSeconds", "-1", "n", "1709210039789", "1709210039789"),
    ("1709210096789", "setUTCSeconds", "1,Infinity", "n", "NaN", "NaN"),
    ("1709210096789", "setUTCMinutes", "90", "n", "1709213456789", "1709213456789"),
    ("1709210096789", "setUTCMinutes", "1,2,3", "n", "1709208062003", "1709208062003"),
    ("1709210096789", "setUTCMinutes", "0,0,0,5", "n", "1709208000000", "1709208000000"),
    ("1709210096789", "setUTCHours", "25", "n", "1709256896789", "1709256896789"),
    ("1709210096789", "setUTCHours", "0,0,0,0", "n", "1709164800000", "1709164800000"),
    ("1709210096789", "setUTCHours", "-1,-1,-1,-1", "n", "1709161138999", "1709161138999"),
    ("1709210096789", "setUTCHours", "1e21", "n", "NaN", "NaN"),
    ("1709210096789", "setUTCHours", "24,0,0,0", "n", "1709251200000", "1709251200000"),
    ("1709210096789", "setUTCDate", "0", "n", "1706704496789", "1706704496789"),
    ("1709210096789", "setUTCDate", "1", "n", "1706790896789", "1706790896789"),
    ("1709210096789", "setUTCDate", "31", "n", "1709382896789", "1709382896789"),
    ("1709210096789", "setUTCDate", "-30", "n", "1704112496789", "1704112496789"),
    ("1709210096789", "setUTCDate", "1e12", "n", "NaN", "NaN"),
    ("1709210096789", "setUTCDate", "0.9", "n", "1706704496789", "1706704496789"),
    ("1709210096789", "setUTCMonth", "0", "n", "1706531696789", "1706531696789"),
    ("1709210096789", "setUTCMonth", "12", "n", "1738154096789", "1738154096789"),
    ("1709210096789", "setUTCMonth", "-1", "n", "1703853296789", "1703853296789"),
    ("1709210096789", "setUTCMonth", "1,31", "n", "1709382896789", "1709382896789"),
    ("1709210096789", "setUTCMonth", "1,29", "n", "1709210096789", "1709210096789"),
    ("1709210096789", "setUTCMonth", "3000000", "n", "7890944531696789", "7890944531696789"),
    ("1709210096789", "setUTCMonth", "NaN", "n", "NaN", "NaN"),
    ("1709210096789", "setUTCFullYear", "2023", "n", "1677674096789", "1677674096789"),
    ("1709210096789", "setUTCFullYear", "2023,1,29", "n", "1677674096789", "1677674096789"),
    ("1709210096789", "setUTCFullYear", "275760,8,13", "n", "NaN", "NaN"),
    ("1709210096789", "setUTCFullYear", "275760,8,14", "n", "NaN", "NaN"),
    ("1709210096789", "setUTCFullYear", "-271821,3,20", "n", "-8639999954703211", "-8639999954703211"),
    ("1709210096789", "setUTCFullYear", "-271821,3,19", "n", "NaN", "NaN"),
    ("1709210096789", "setUTCFullYear", "275761", "n", "NaN", "NaN"),
    ("1709210096789", "setUTCFullYear", "99", "n", "-59037852303211", "-59037852303211"),
    ("1709210096789", "setUTCFullYear", "-1", "n", "-62193612303211", "-62193612303211"),
    ("1709210096789", "setUTCFullYear", "0", "n", "-62162076303211", "-62162076303211"),
    ("1709210096789", "setUTCFullYear", "2147483648", "n", "NaN", "NaN"),
    ("NaN", "setUTCFullYear", "2000", "n", "946684800000", "946684800000"),
    ("NaN", "setUTCFullYear", "2000,5,6", "n", "960249600000", "960249600000"),
    ("NaN", "setUTCFullYear", "NaN", "n", "NaN", "NaN"),
    ("NaN", "setUTCMonth", "1", "n", "NaN", "NaN"),
    ("NaN", "setUTCDate", "1", "n", "NaN", "NaN"),
    ("NaN", "setUTCHours", "1", "n", "NaN", "NaN"),
    ("NaN", "setUTCMilliseconds", "1", "n", "NaN", "NaN"),
    ("NaN", "setTime", "5", "n", "5", "5"),
    ("NaN", "setUTCFullYear", "", "n", "NaN", "NaN"),
    ("0", "setTime", "8.64e15", "n", "8640000000000000", "8640000000000000"),
    ("0", "setTime", "8.64e15", "n", "8640000000000000", "8640000000000000"),
    ("0", "setTime", "8640000000000001", "n", "NaN", "NaN"),
    ("0", "setTime", "-0", "n", "0", "0"),
    ("0", "setTime", "1.9", "n", "1", "1"),
    ("0", "setTime", "-1.9", "n", "-1", "-1"),
    ("0", "setTime", "Infinity", "n", "NaN", "NaN"),
    ("0", "setTime", "", "n", "NaN", "NaN"),
    ("8.64e15", "setUTCMilliseconds", "1", "n", "NaN", "NaN"),
    ("8.64e15", "setUTCMilliseconds", "0", "n", "8640000000000000", "8640000000000000"),
    ("-8.64e15", "setUTCMilliseconds", "-1", "n", "NaN", "NaN"),
    ("8.64e15", "setUTCDate", "14", "n", "NaN", "NaN"),
    ("-8.64e15", "setUTCFullYear", "-271821,3,20", "n", "-8640000000000000", "-8640000000000000"),
    ("-1", "setUTCSeconds", "0", "n", "-59001", "-59001"),
    ("-1", "setUTCDate", "1", "n", "-2592000001", "-2592000001"),
    ("-62167219200001", "setUTCFullYear", "2000", "n", "978307199999", "978307199999"),
    ("0", "UTC", "", "n", "NaN", "0"),
    ("0", "UTC", "2000", "n", "946684800000", "0"),
    ("0", "UTC", "99", "n", "915148800000", "0"),
    ("0", "UTC", "100", "n", "-59011459200000", "0"),
    ("0", "UTC", "0", "n", "-2208988800000", "0"),
    ("0", "UTC", "2000,0", "n", "946684800000", "0"),
    ("0", "UTC", "2000,0,1", "n", "946684800000", "0"),
    ("0", "UTC", "2000,1,29", "n", "951782400000", "0"),
    ("0", "UTC", "2001,1,29", "n", "983404800000", "0"),
    ("0", "UTC", "1970,0,1,0,0,0,1", "n", "1", "0"),
    ("0", "UTC", "2000,0,1,24", "n", "946771200000", "0"),
    ("0", "UTC", "2000,0,1,0,0,0,0,9", "n", "946684800000", "0"),
    ("0", "UTC", "99,11,31,23,59,59,999", "n", "946684799999", "0"),
    ("0", "UTC", "-1,0,1", "n", "-62198755200000", "0"),
    ("0", "UTC", "275760,8,13", "n", "8640000000000000", "0"),
    ("0", "UTC", "275760,8,13,0,0,0,1", "n", "NaN", "0"),
    ("0", "UTC", "-271821,3,20", "n", "-8640000000000000", "0"),
    ("0", "UTC", "-271821,3,19,23,59,59,999", "n", "NaN", "0"),
    ("0", "UTC", "NaN", "n", "NaN", "0"),
    ("0", "UTC", "Infinity", "n", "NaN", "0"),
    ("0", "UTC", "2000,NaN", "n", "NaN", "0"),
    ("0", "UTC", "1e9", "n", "NaN", "0"),
    ("0", "UTC", "2000,1e9", "n", "NaN", "0"),
    ("0", "UTC", "2000,-1e10", "n", "NaN", "0"),
    ("0", "UTC", "0,0,1e9", "n", "NaN", "0"),
    ("0", "UTC", "1.9,1.9,1.9,1.9,1.9,1.9,1.9", "n", "-2174770738999", "0"),
    ("0", "UTC", "-0.5", "n", "-2208988800000", "0"),
    ("0", "UTC", "2000,0,1,0,0,0,-1", "n", "946684799999", "0"),
];

#[test]
fn matches_recorded_native_results() {
    for &(time, method, args, kind, ret, after) in NATIVE {
        let expected = parse_outcome(kind, ret, after);
        check(parse_num(time), method, &parse_args(args), &expected);
    }
}

#[test]
fn date_utc_reads_components_as_utc() {
    assert_eq!(date_utc(&[1970.0]), 0.0);
    assert_eq!(date_utc(&[1970.0, 0.0, 1.0]), 0.0);
    assert_eq!(date_utc(&[2000.0, 0.0]), 946_684_800_000.0);
    assert_eq!(date_utc(&[2000.0, 1.0, 29.0]), 951_782_400_000.0);
    assert_eq!(
        date_utc(&[2024.0, 1.0, 29.0, 12.0, 34.0, 56.0, 789.0]),
        1_709_210_096_789.0
    );
    // Years 0..=99 are 19xx; 100 and negative years are literal.
    assert_eq!(date_utc(&[99.0]), date_utc(&[1999.0]));
    assert_eq!(date_utc(&[0.0]), date_utc(&[1900.0]));
    assert_ne!(date_utc(&[100.0]), date_utc(&[2000.0]));
    assert_eq!(date_utc(&[-1.0, 0.0]), -62_198_755_200_000.0);
    // Fields carry in both directions, and fractions are truncated.
    assert_eq!(date_utc(&[2000.0, 12.0]), date_utc(&[2001.0, 0.0]));
    assert_eq!(date_utc(&[2000.0, -1.0]), date_utc(&[1999.0, 11.0]));
    assert_eq!(
        date_utc(&[2000.0, 0.0, 0.0]),
        date_utc(&[1999.0, 11.0, 31.0])
    );
    assert_eq!(
        date_utc(&[2000.0, 0.0, 1.0, 24.0]),
        date_utc(&[2000.0, 0.0, 2.0])
    );
    assert_eq!(
        date_utc(&[1999.9, 11.9, 31.9, 23.9, 59.9, 59.9, 999.9]),
        date_utc(&[1999.0, 11.0, 31.0, 23.0, 59.0, 59.0, 999.0])
    );
    // Arguments past the seventh do not matter, and a non-finite one anywhere gives NaN.
    assert_eq!(
        date_utc(&[2000.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 99.0]),
        946_684_800_000.0
    );
    assert!(date_utc(&[]).is_nan());
    assert!(date_utc(&[f64::NAN]).is_nan());
    assert!(date_utc(&[2000.0, f64::INFINITY]).is_nan());
    assert!(date_utc(&[2000.0, 0.0, 1.0, 0.0, 0.0, 0.0, f64::NEG_INFINITY]).is_nan());
    // timeClip: the limits hold, one millisecond past either is NaN.
    assert_eq!(at(275_760.0, 8.0, 13.0, 0.0, 0.0, 0.0, 0.0), MAX);
    assert!(at(275_760.0, 8.0, 13.0, 0.0, 0.0, 0.0, 1.0).is_nan());
    assert_eq!(at(-271_821.0, 3.0, 20.0, 0.0, 0.0, 0.0, 0.0), -MAX);
    assert!(at(-271_821.0, 3.0, 19.0, 23.0, 59.0, 59.0, 999.0).is_nan());
    assert!(date_utc(&[1e9]).is_nan());
}

#[test]
fn getters_decompose_in_utc() {
    let d = UtcDate::new(1_709_210_096_789.0);
    assert_eq!(d.get_time(), 1_709_210_096_789.0);
    assert_eq!(d.get_utc_full_year(), 2024.0);
    assert_eq!(d.get_utc_month(), 1.0);
    assert_eq!(d.get_utc_date(), 29.0);
    assert_eq!(d.get_utc_day(), 4.0); // Thursday
    assert_eq!(d.get_utc_hours(), 12.0);
    assert_eq!(d.get_utc_minutes(), 34.0);
    assert_eq!(d.get_utc_seconds(), 56.0);
    assert_eq!(d.get_utc_milliseconds(), 789.0);

    // Before 1970 the fields still count forward from the start of the second.
    let d = UtcDate::new(-1.0);
    assert_eq!(d.get_utc_full_year(), 1969.0);
    assert_eq!(d.get_utc_month(), 11.0);
    assert_eq!(d.get_utc_date(), 31.0);
    assert_eq!(d.get_utc_day(), 3.0); // Wednesday
    assert_eq!(d.get_utc_hours(), 23.0);
    assert_eq!(d.get_utc_minutes(), 59.0);
    assert_eq!(d.get_utc_seconds(), 59.0);
    assert_eq!(d.get_utc_milliseconds(), 999.0);

    // The ends of the range.
    let last = UtcDate::new(MAX);
    assert_eq!(
        [
            last.get_utc_full_year(),
            last.get_utc_month(),
            last.get_utc_date(),
            last.get_utc_day()
        ],
        [275_760.0, 8.0, 13.0, 6.0]
    );
    let first = UtcDate::new(-MAX);
    assert_eq!(
        [
            first.get_utc_full_year(),
            first.get_utc_month(),
            first.get_utc_date(),
            first.get_utc_day()
        ],
        [-271_821.0, 3.0, 20.0, 2.0]
    );

    // An invalid date has no fields; the time stays NaN.
    let nan = UtcDate::new(f64::NAN);
    for value in [
        nan.get_time(),
        nan.get_utc_full_year(),
        nan.get_utc_month(),
        nan.get_utc_date(),
        nan.get_utc_day(),
        nan.get_utc_hours(),
        nan.get_utc_minutes(),
        nan.get_utc_seconds(),
        nan.get_utc_milliseconds(),
    ] {
        assert!(value.is_nan());
    }
}

#[test]
fn set_time_clips() {
    let mut d = UtcDate::new(0.0);
    assert_eq!(d.set_time(MAX), MAX);
    assert_eq!(d.get_time(), MAX);
    assert!(d.set_time(MAX + 1.0).is_nan());
    assert!(d.get_time().is_nan());
    assert_eq!(d.set_time(1.9), 1.0);
    assert_eq!(d.set_time(-1.9), -1.0);
    // `timeClip` turns -0 into +0.
    assert_eq!(d.set_time(-0.0).to_bits(), 0.0_f64.to_bits());
    assert!(d.set_time(f64::INFINITY).is_nan());
    assert_eq!(
        UtcDate::clipped(MAX + 1.0).get_time().to_bits(),
        f64::NAN.to_bits()
    );
    assert_eq!(
        UtcDate::from_components(&[2000.0, 0.0]).get_time(),
        946_684_800_000.0
    );
}

#[test]
fn time_setters_carry_into_larger_units() {
    let base = 951_782_400_000.0; // 2000-02-29T00:00:00.000Z
    let apply = |f: fn(&mut UtcDate, &[f64]) -> f64, args: &[f64]| {
        let mut d = UtcDate::new(base);
        let result = f(&mut d, args);
        assert_eq!(result.to_bits(), d.get_time().to_bits());
        result
    };
    assert_eq!(
        apply(UtcDate::set_utc_milliseconds, &[1500.0]),
        base + 1500.0
    );
    assert_eq!(apply(UtcDate::set_utc_seconds, &[90.0]), base + 90_000.0);
    assert_eq!(apply(UtcDate::set_utc_seconds, &[1.0, 5.0]), base + 1005.0);
    assert_eq!(
        apply(UtcDate::set_utc_minutes, &[61.0]),
        base + 61.0 * 60_000.0
    );
    assert_eq!(
        apply(UtcDate::set_utc_hours, &[25.0]),
        base + 25.0 * 3_600_000.0
    );
    assert_eq!(
        apply(UtcDate::set_utc_hours, &[1.0, 2.0, 3.0, 4.0]),
        base + 3_723_004.0
    );
    // A negative value borrows.
    assert_eq!(apply(UtcDate::set_utc_hours, &[-1.0]), base - 3_600_000.0);
    // Fractions truncate toward zero.
    assert_eq!(
        apply(UtcDate::set_utc_minutes, &[1.9, -0.9]),
        base + 60_000.0
    );
    // Fields that are not named keep their value; the ones that are replace it.
    let mut d = UtcDate::new(1_709_210_096_789.0);
    d.set_utc_minutes(&[5.0]);
    assert_eq!(
        [
            d.get_utc_hours(),
            d.get_utc_minutes(),
            d.get_utc_seconds(),
            d.get_utc_milliseconds()
        ],
        [12.0, 5.0, 56.0, 789.0]
    );
    d.set_utc_hours(&[1.0, 2.0]);
    assert_eq!(
        [
            d.get_utc_hours(),
            d.get_utc_minutes(),
            d.get_utc_seconds(),
            d.get_utc_milliseconds()
        ],
        [1.0, 2.0, 56.0, 789.0]
    );
    // Only as many arguments as the setter takes are read.
    let mut d = UtcDate::new(base);
    d.set_utc_milliseconds(&[7.0, f64::NAN, f64::INFINITY]);
    assert_eq!(d.get_time(), base + 7.0);
}

#[test]
fn date_setters_carry_and_keep_the_time_of_day() {
    let noon = date_utc(&[2000.0, 0.0, 31.0, 12.0, 30.0, 15.0, 250.0]);
    let apply = |f: fn(&mut UtcDate, &[f64]) -> f64, args: &[f64]| {
        let mut d = UtcDate::new(noon);
        f(&mut d, args)
    };
    let same_time = |y: f64, m: f64, d: f64| date_utc(&[y, m, d, 12.0, 30.0, 15.0, 250.0]);
    assert_eq!(
        apply(UtcDate::set_utc_date, &[1.0]),
        same_time(2000.0, 0.0, 1.0)
    );
    assert_eq!(
        apply(UtcDate::set_utc_date, &[0.0]),
        same_time(1999.0, 11.0, 31.0)
    );
    assert_eq!(
        apply(UtcDate::set_utc_date, &[32.0]),
        same_time(2000.0, 1.0, 1.0)
    );
    assert_eq!(
        apply(UtcDate::set_utc_date, &[-30.0]),
        same_time(1999.0, 11.0, 1.0)
    );
    // January 31 -> setUTCMonth(1): February has no 31st, so it is March 2 (leap year).
    assert_eq!(
        apply(UtcDate::set_utc_month, &[1.0]),
        same_time(2000.0, 2.0, 2.0)
    );
    assert_eq!(
        apply(UtcDate::set_utc_month, &[1.0, 29.0]),
        same_time(2000.0, 1.0, 29.0)
    );
    assert_eq!(
        apply(UtcDate::set_utc_month, &[12.0]),
        same_time(2001.0, 0.0, 31.0)
    );
    assert_eq!(
        apply(UtcDate::set_utc_month, &[-1.0]),
        same_time(1999.0, 11.0, 31.0)
    );
    assert_eq!(
        apply(UtcDate::set_utc_full_year, &[2001.0]),
        same_time(2001.0, 0.0, 31.0)
    );
    assert_eq!(
        apply(UtcDate::set_utc_full_year, &[2001.0, 1.0]),
        same_time(2001.0, 2.0, 3.0)
    );
    assert_eq!(
        apply(UtcDate::set_utc_full_year, &[2001.0, 1.0, 28.0]),
        same_time(2001.0, 1.0, 28.0)
    );
    // A year is literal here: no 1900 offset as in `Date.UTC`.
    for (year, text) in [(99.0, "0099"), (0.0, "0000"), (-1.0, "-000001")] {
        let mut d = UtcDate::new(noon);
        d.set_utc_full_year(&[year]);
        assert_eq!(
            d.to_iso_string().unwrap(),
            format!("{text}-01-31T12:30:15.250Z")
        );
    }
    // Leap day to a non-leap year.
    let mut d = UtcDate::new(date_utc(&[2000.0, 1.0, 29.0]));
    d.set_utc_full_year(&[2001.0]);
    assert_eq!((d.get_utc_month(), d.get_utc_date()), (2.0, 1.0));
}

#[test]
fn setters_fail_to_nan_when_they_cannot_hold_the_result() {
    let base = 1_709_210_096_789.0;
    let all: [fn(&mut UtcDate, &[f64]) -> f64; 7] = [
        UtcDate::set_utc_milliseconds,
        UtcDate::set_utc_seconds,
        UtcDate::set_utc_minutes,
        UtcDate::set_utc_hours,
        UtcDate::set_utc_date,
        UtcDate::set_utc_month,
        UtcDate::set_utc_full_year,
    ];
    for set in all {
        // No arguments, or a first argument that is not finite, invalidates the date.
        for args in [&[][..], &[f64::NAN], &[f64::INFINITY], &[f64::NEG_INFINITY]] {
            let mut d = UtcDate::new(base);
            assert!(set(&mut d, args).is_nan());
            assert!(d.get_time().is_nan());
        }
        // A result past the range is clipped to NaN, and stored.
        let mut d = UtcDate::new(MAX);
        assert!(set(&mut d, &[1e12]).is_nan());
        assert!(d.get_time().is_nan());
    }
    // The date arguments past what an int year could hold are refused before they wrap.
    let mut d = UtcDate::new(base);
    assert!(d.set_utc_full_year(&[275_761.0]).is_nan());
    let mut d = UtcDate::new(base);
    assert!(d.set_utc_full_year(&[2147483648.0]).is_nan());
    let mut d = UtcDate::new(base);
    assert!(d.set_utc_month(&[3.3e6]).is_nan());
}

#[test]
fn setters_on_an_invalid_date() {
    let nan = f64::NAN;
    // setUTCFullYear starts from +0 (1970-01-01T00:00:00.000Z) and makes the date valid.
    let mut d = UtcDate::new(nan);
    assert_eq!(d.set_utc_full_year(&[2000.0]), 946_684_800_000.0);
    let mut d = UtcDate::new(nan);
    assert_eq!(
        d.set_utc_full_year(&[2000.0, 5.0, 6.0]),
        date_utc(&[2000.0, 5.0, 6.0])
    );
    // Every other setter leaves it invalid, whatever the argument.
    let others: [fn(&mut UtcDate, &[f64]) -> f64; 6] = [
        UtcDate::set_utc_milliseconds,
        UtcDate::set_utc_seconds,
        UtcDate::set_utc_minutes,
        UtcDate::set_utc_hours,
        UtcDate::set_utc_date,
        UtcDate::set_utc_month,
    ];
    for set in others {
        let mut d = UtcDate::new(nan);
        assert!(set(&mut d, &[1.0]).is_nan());
        assert!(d.get_time().is_nan());
    }
    // setTime revives it.
    let mut d = UtcDate::new(nan);
    assert_eq!(d.set_time(5.0), 5.0);
}

#[test]
fn to_iso_string_formats_every_year_range() {
    let iso = |t: f64| UtcDate::new(t).to_iso_string().unwrap();
    assert_eq!(iso(0.0), "1970-01-01T00:00:00.000Z");
    assert_eq!(iso(-1.0), "1969-12-31T23:59:59.999Z");
    assert_eq!(iso(1_709_210_096_789.0), "2024-02-29T12:34:56.789Z");
    // Years 0..=9999 use four digits.
    assert_eq!(iso(-62_167_219_200_000.0), "0000-01-01T00:00:00.000Z");
    assert_eq!(iso(-62_135_596_800_000.0), "0001-01-01T00:00:00.000Z");
    assert_eq!(iso(253_402_300_799_999.0), "9999-12-31T23:59:59.999Z");
    // Outside them it is a signed six-digit year.
    assert_eq!(iso(-62_167_219_200_001.0), "-000001-12-31T23:59:59.999Z");
    assert_eq!(iso(253_402_300_800_000.0), "+010000-01-01T00:00:00.000Z");
    assert_eq!(iso(MAX), "+275760-09-13T00:00:00.000Z");
    assert_eq!(iso(-MAX), "-271821-04-20T00:00:00.000Z");
    // Invalid dates throw (a `RangeError` in the original), with its message.
    for t in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let error = UtcDate::new(t).to_iso_string().unwrap_err();
        assert_eq!(error.to_string(), "Invalid Date");
    }
}

#[test]
fn to_utc_string_formats_every_year_range() {
    let text = |t: f64| UtcDate::new(t).to_utc_string();
    assert_eq!(text(0.0), "Thu, 01 Jan 1970 00:00:00 GMT");
    assert_eq!(text(-1.0), "Wed, 31 Dec 1969 23:59:59 GMT");
    assert_eq!(text(1_709_210_096_789.0), "Thu, 29 Feb 2024 12:34:56 GMT");
    assert_eq!(text(-62_167_219_200_000.0), "Sat, 01 Jan 0000 00:00:00 GMT");
    assert_eq!(
        text(253_402_300_800_000.0),
        "Sat, 01 Jan 10000 00:00:00 GMT"
    );
    assert_eq!(text(MAX), "Sat, 13 Sep 275760 00:00:00 GMT");
    assert_eq!(text(-MAX), "Tue, 20 Apr -271821 00:00:00 GMT");
    assert_eq!(
        text(-62_167_219_200_001.0),
        "Fri, 31 Dec -0001 23:59:59 GMT"
    );
    // Every weekday and month name appears once in a week and a year.
    let names: Vec<String> = (0..7)
        .map(|i| text(f64::from(i) * 86_400_000.0)[..3].to_owned())
        .collect();
    assert_eq!(names, ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"]);
    let months: Vec<String> = (0..12)
        .map(|m| text(date_utc(&[2001.0, f64::from(m)]))[8..11].to_owned())
        .collect();
    assert_eq!(
        months,
        [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"
        ]
    );
    assert_eq!(text(f64::NAN), "Invalid Date");
}

// ---------------------------------------------------------------------------
// Differential tests against the native jsc shell.
// ---------------------------------------------------------------------------

/// The shell and the build it belongs to, named by `NATIVE_JSC` and `WEBKIT_RELEASE`. Panics
/// if either is unset or wrong: a caller only gets here when the native comparison was
/// explicitly requested.
fn native() -> (PathBuf, PathBuf) {
    let jsc = PathBuf::from(
        std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the pinned jsc shell"),
    );
    let release = PathBuf::from(
        std::env::var_os("WEBKIT_RELEASE")
            .expect("WEBKIT_RELEASE must name the pinned WebKit release directory"),
    );
    assert!(
        jsc.is_file(),
        "NATIVE_JSC does not name a file: {}",
        jsc.display()
    );
    assert!(
        release.join("lib").is_dir(),
        "WEBKIT_RELEASE has no lib directory: {}",
        release.display()
    );
    (jsc, release)
}

const NATIVE_TIMEOUT: Duration = Duration::from_secs(120);

/// One operation for the shell: a time value, a method and its arguments.
type Case = (f64, &'static str, Vec<f64>);

/// Reads `count` then one `time TAB method TAB args` line per case, runs each on a fresh
/// `new Date(time)` and prints `kind TAB result TAB time-afterwards`.
const SCRIPT: &str = r#"
var fmt = function (x) { return Object.is(x, -0) ? "-0" : String(x); };
var n = +readline();
for (var i = 0; i < n; i++) {
  var p = readline().split("\t");
  var d = new Date(Number(p[0]));
  var args = p[2] === "" ? [] : p[2].split(",").map(Number);
  var r, k;
  try {
    r = p[1] === "UTC" ? Date.UTC.apply(null, args) : d[p[1]].apply(d, args);
    k = typeof r === "string" ? "s" : "n";
  } catch (e) {
    k = "e";
    r = e.name;
  }
  print(k + "\t" + (k === "n" ? fmt(r) : r) + "\t" + fmt(d.getTime()));
}
"#;

/// Runs every case in the native shell and returns what it printed. Kills the shell and fails
/// if it takes longer than [`NATIVE_TIMEOUT`].
fn run_native(cases: &[Case]) -> Vec<Outcome> {
    let (jsc, release) = native();
    let mut child = Command::new(jsc)
        // Not UTC: the UTC operations must not notice.
        .env("TZ", "America/Los_Angeles")
        .env("LD_LIBRARY_PATH", release.join("lib"))
        .args(["-e", SCRIPT])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("start the native shell");
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let mut input = format!("{}\n", cases.len());
    for (time, method, args) in cases {
        let args: Vec<String> = args.iter().map(|&a| js_num(a)).collect();
        input.push_str(&format!(
            "{}\t{method}\t{}\n",
            js_num(*time),
            args.join(",")
        ));
    }
    let writer = std::thread::spawn(move || {
        // A write error means the shell died; the wait below reports it.
        let _ = stdin.write_all(input.as_bytes());
    });
    let (sender, receiver) = mpsc::channel();
    let reader = std::thread::spawn(move || {
        let mut output = String::new();
        stdout.read_to_string(&mut output).unwrap();
        sender.send(output).unwrap();
    });

    let deadline = Instant::now() + NATIVE_TIMEOUT;
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() > deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("the native shell did not finish within {NATIVE_TIMEOUT:?}");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(status.success(), "the native shell failed: {status}");
    writer.join().unwrap();
    reader.join().unwrap();
    let output = receiver.recv().unwrap();
    let outcomes: Vec<Outcome> = output
        .lines()
        .map(|line| {
            let mut parts = line.split('\t');
            let (kind, ret, time) = (
                parts.next().unwrap(),
                parts.next().unwrap(),
                parts.next().unwrap(),
            );
            parse_outcome(kind, ret, time)
        })
        .collect();
    assert_eq!(outcomes.len(), cases.len());
    outcomes
}

/// Compares every case with the shell, and returns how many produced a valid date (for
/// `Date.UTC`, a valid time value).
fn compare(cases: &[Case]) -> usize {
    let native = run_native(cases);
    let mut valid = 0;
    for ((time, method, args), expected) in cases.iter().zip(&native) {
        check(*time, method, args, expected);
        let result = match (&expected.ret, *method) {
            (Out::Num(value), "UTC") => *value,
            _ => expected.time,
        };
        valid += usize::from(!result.is_nan());
    }
    valid
}

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 11
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn pick<T: Copy>(&mut self, items: &[T]) -> T {
        items[self.below(items.len())]
    }
}

/// Time values at the edges of every rule: the epoch, second, day and year boundaries on
/// both sides, leap days of the three kinds of century, both ends of the range, the ends of
/// the four-digit years, and an invalid date.
fn boundary_times() -> Vec<f64> {
    let mut times = vec![
        0.0,
        -0.0,
        1.0,
        -1.0,
        999.0,
        -999.0,
        1000.0,
        -1000.0,
        86_399_999.0,
        86_400_000.0,
        -86_400_000.0,
        -86_400_001.0,
        MAX,
        -MAX,
        MAX - 1.0,
        -MAX + 1.0,
        MAX - 86_400_000.0,
        -MAX + 86_400_000.0,
        f64::NAN,
    ];
    let days = [
        (-271_821.0, 3.0, 20.0),
        (-271_821.0, 11.0, 31.0),
        (-4.0, 1.0, 29.0),
        (-1.0, 11.0, 31.0),
        (0.0, 0.0, 1.0),
        (0.0, 1.0, 29.0),
        (1.0, 0.0, 1.0),
        (99.0, 11.0, 31.0),
        (100.0, 1.0, 28.0),
        (100.0, 2.0, 1.0),
        (1582.0, 9.0, 14.0),
        (1600.0, 1.0, 29.0),
        (1900.0, 1.0, 28.0),
        (1900.0, 2.0, 1.0),
        (1969.0, 11.0, 31.0),
        (1970.0, 0.0, 1.0),
        (2000.0, 1.0, 29.0),
        (2000.0, 2.0, 1.0),
        (2024.0, 1.0, 29.0),
        (2100.0, 1.0, 28.0),
        (2100.0, 2.0, 1.0),
        (2400.0, 1.0, 29.0),
        (9999.0, 11.0, 31.0),
        (10_000.0, 0.0, 1.0),
        (99_999.0, 5.0, 15.0),
        (275_760.0, 0.0, 1.0),
        (275_760.0, 8.0, 12.0),
        (275_760.0, 8.0, 13.0),
    ];
    for (year, month, day) in days {
        for (h, mi, s, ms) in [
            (0.0, 0.0, 0.0, 0.0),
            (23.0, 59.0, 59.0, 999.0),
            (12.0, 30.0, 15.0, 250.0),
        ] {
            // `Date.UTC` maps the years 0..=99 to 19xx, so set the year with a setter.
            let mut d = UtcDate::new(date_utc(&[2000.0, month, day, h, mi, s, ms]));
            d.set_utc_full_year(&[year, month, day]);
            times.push(d.get_time());
        }
    }
    times
}

/// Arguments at the edges of the rules: zero, unit steps, carries at 12/24/60/1000, the
/// int32 and int64 limits, the ECMAScript limits for years and times, fractions, -0, NaN and
/// the infinities.
const ARGUMENTS: &[f64] = &[
    0.0,
    -0.0,
    1.0,
    -1.0,
    2.0,
    11.0,
    12.0,
    13.0,
    -12.0,
    23.0,
    24.0,
    25.0,
    31.0,
    32.0,
    -31.0,
    59.0,
    60.0,
    61.0,
    99.0,
    100.0,
    999.0,
    1000.0,
    1001.0,
    -1000.0,
    0.9,
    -0.9,
    1.5,
    59.5,
    1900.0,
    1969.0,
    1970.0,
    2000.0,
    2100.0,
    9999.0,
    10_000.0,
    86_400_000.0,
    1e9,
    2_147_483_647.0,
    2_147_483_648.0,
    -2_147_483_649.0,
    4_294_967_296.0,
    4_294_967_297.0,
    275_760.0,
    275_761.0,
    -271_821.0,
    -271_822.0,
    1e12,
    1e21,
    -1e21,
    8.64e15,
    8.64e15 + 2.0,
    -8.64e15,
    9_007_199_254_740_993.0,
    f64::MAX,
    f64::NAN,
    f64::INFINITY,
    f64::NEG_INFINITY,
];

fn all_methods() -> impl Iterator<Item = &'static str> {
    GETTERS
        .iter()
        .copied()
        .chain(SETTERS.iter().map(|&(name, _)| name))
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn native_jsc_agrees_on_boundaries() {
    let times = boundary_times();
    let mut cases: Vec<Case> = Vec::new();
    // Every getter and formatter at every boundary time.
    for &time in &times {
        for &method in GETTERS {
            cases.push((time, method, Vec::new()));
        }
    }
    // Every setter with every single argument, and with none.
    for &time in &times {
        for &(method, _) in SETTERS {
            cases.push((time, method, Vec::new()));
            for &a in ARGUMENTS {
                cases.push((time, method, vec![a]));
            }
        }
    }
    // Pairs and triples from a smaller set, for the setters that take more than one.
    let few = [
        0.0,
        1.0,
        -1.0,
        12.0,
        24.0,
        60.0,
        1000.0,
        31.0,
        275_760.0,
        2_147_483_648.0,
        f64::NAN,
        1e21,
    ];
    for &time in &times {
        for &(method, uses) in SETTERS.iter().filter(|s| s.1 > 1) {
            for &a in &few {
                for &b in &few {
                    cases.push((time, method, vec![a, b]));
                    if uses >= 3 {
                        for &c in &[0.0, 1.0, -1.0, 29.0, 1e9] {
                            cases.push((time, method, vec![a, b, c]));
                        }
                    }
                }
            }
        }
    }
    // Four arguments for setUTCHours, and one extra that must be ignored.
    for &time in &times {
        for &a in &few {
            cases.push((time, "setUTCHours", vec![a, 1.0, 2.0, 3.0]));
            cases.push((time, "setUTCHours", vec![1.0, a, 2.0, 3.0, 4.0]));
            cases.push((time, "setUTCMilliseconds", vec![1.0, a]));
        }
    }
    let total = cases.len();
    let valid = compare(&cases);
    eprintln!("{total} operations compared, {valid} left a valid date");
    assert!(total > 30_000 && valid > total / 4);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn native_jsc_agrees_on_random_operations() {
    let mut rng = Lcg(0x51de_c0de);
    let times = boundary_times();
    let methods: Vec<&str> = all_methods().collect();
    let mut cases: Vec<Case> = Vec::new();
    for _ in 0..60_000 {
        // Times near the boundaries, anywhere within a few centuries, or anywhere at all.
        let time = match rng.below(4) {
            0 => {
                rng.pick(&times)
                    + (rng.below(5) as f64 - 2.0) * rng.pick(&[1.0, 1000.0, 86_400_000.0])
            }
            1 => (rng.next() % 12_000_000_000_000) as f64 - 6_000_000_000_000.0,
            2 => ((rng.next() % 17_280_000_000_000_001) as f64 - 8_640_000_000_000_000.0) * 1.0,
            _ => rng.pick(&times),
        };
        let method = rng.pick(&methods);
        let count = rng.below(6);
        let args = (0..count)
            .map(|_| match rng.below(3) {
                0 => rng.pick(ARGUMENTS),
                1 => (rng.next() % 4001) as f64 - 2000.0,
                _ => (rng.next() % 2_000_000) as f64 / 1000.0 - 1000.0,
            })
            .collect();
        cases.push((time, method, args));
    }
    let valid = compare(&cases);
    eprintln!(
        "{} operations compared, {valid} left a valid date",
        cases.len()
    );
    assert!(valid > cases.len() / 4);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn native_jsc_agrees_on_date_utc() {
    let mut rng = Lcg(0xda7e_07c0);
    let components: &[f64] = &[
        0.0,
        1.0,
        -1.0,
        2.0,
        11.0,
        12.0,
        24.0,
        31.0,
        59.0,
        60.0,
        99.0,
        100.0,
        999.0,
        1000.0,
        1900.0,
        1970.0,
        2000.0,
        2024.0,
        9999.0,
        10_000.0,
        275_760.0,
        275_761.0,
        -271_821.0,
        -271_822.0,
        1e9,
        1e12,
        1e21,
        0.5,
        -0.5,
        1.9,
        -1.9,
        -0.0,
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        2_147_483_647.0,
        2_147_483_648.0,
        -2_147_483_649.0,
    ];
    let mut cases: Vec<Case> = Vec::new();
    // One to nine arguments: all of them from the list at a time, then random mixes.
    for &a in components {
        cases.push((0.0, "UTC", vec![a]));
        for &b in components {
            cases.push((0.0, "UTC", vec![a, b]));
            for &c in components {
                cases.push((0.0, "UTC", vec![2000.0, a, b, c]));
            }
        }
    }
    cases.push((0.0, "UTC", Vec::new()));
    for _ in 0..30_000 {
        let count = 1 + rng.below(9);
        let args = (0..count).map(|_| rng.pick(components)).collect();
        cases.push((0.0, "UTC", args));
    }
    // Well-formed dates, which mostly come out valid.
    for _ in 0..20_000 {
        let args = vec![
            (rng.below(400) as f64) * 10.0 - 1000.0,
            rng.below(14) as f64 - 1.0,
            rng.below(34) as f64 - 1.0,
            rng.below(26) as f64 - 1.0,
            rng.below(62) as f64 - 1.0,
            rng.below(62) as f64 - 1.0,
            rng.below(1002) as f64 - 1.0,
        ][..1 + rng.below(7)]
            .to_vec();
        cases.push((0.0, "UTC", args));
    }
    let valid = compare(&cases);
    eprintln!("{} Date.UTC calls compared, {valid} valid", cases.len());
    assert!(valid > 20_000);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn native_jsc_agrees_after_chained_setters() {
    // Each step starts from what the previous one stored, as a script would use them.
    // Sequences are replayed as one operation list per step so the native shell sees the
    // same stored time as this implementation does.
    let mut rng = Lcg(0xc4a1_2ed5);
    let methods: Vec<&str> = SETTERS.iter().map(|s| s.0).collect();
    let mut cases: Vec<Case> = Vec::new();
    for _ in 0..4000 {
        let mut time = (rng.next() % 4_000_000_000_000) as f64 - 1_000_000_000_000.0;
        for _ in 0..6 {
            let method = rng.pick(&methods);
            let args: Vec<f64> = (0..1 + rng.below(4)).map(|_| rng.pick(ARGUMENTS)).collect();
            cases.push((time, method, args.clone()));
            time = run_rust(time, method, &args).time;
        }
    }
    let valid = compare(&cases);
    eprintln!("{} chained steps compared, {valid} valid", cases.len());
    assert!(valid > cases.len() / 4);
}
