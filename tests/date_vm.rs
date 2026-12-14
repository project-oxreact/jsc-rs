// SPDX-License-Identifier: BSD-3-Clause
//! `Date` in compiled scripts: objects on the traced heap, the UTC surface, `Date.parse`,
//! unsupported paths, and, behind `system-icu`, the local zone. The live tests compare the
//! real shell with the pinned native one.
//!
//! ```text
//! NATIVE_JSC=<path to jsc> WEBKIT_RELEASE=<release dir> \
//!     cargo test --test date_vm -- --include-ignored
//! NATIVE_JSC=... WEBKIT_RELEASE=... cargo test --features system-icu --test date_vm -- --include-ignored
//! ```

use jsc_rs::compiler::{Error as CompileError, RuntimeValue, Script, compile};
use jsc_rs::interpreter::Error;
use std::process::Command;

#[path = "date_vm/intrinsics.rs"]
mod intrinsics;

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

/// The lines `print` produced, with the arguments joined by spaces.
fn lines(source: &str) -> Vec<String> {
    let mut out = Vec::new();
    script(source)
        .execute_value_with_output(1_000_000, |args| {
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

fn compile_error(source: &str) -> CompileError {
    compile(&source.encode_utf16().collect::<Vec<_>>())
        .err()
        .unwrap_or_else(|| panic!("{source} compiled"))
}

#[test]
fn utc_surface_matches_known_native_output() {
    // Each expectation was produced by the pinned native shell (see native_utc_corpus).
    let out = lines(
        r"let d = new Date(Date.UTC(2021, 2, 14, 1, 30, 5, 678));
          print(d.getTime(), d.toISOString(), d.toUTCString(), d.getUTCDay(), d.setUTCHours(25),
                d.toISOString(), new Date('2020-02-29T12:00:00Z').getTime(), Date.parse('2020-02-29'),
                Date.parse('Tue, 20 Apr 2021 13:04:05 GMT'), new Date(5).valueOf(), +new Date(7),
                new Date(8) - new Date(3), d < new Date(0), d > new Date(0), d <= d, d == d,
                d === new Date(1));
          try { new Date(NaN).toISOString() } catch (e) { print(e.name, e.message) }",
    );
    assert_eq!(
        out,
        [
            "1615685405678 2021-03-14T01:30:05.678Z Sun, 14 Mar 2021 01:30:05 GMT 0 1615771805678 \
             2021-03-15T01:30:05.678Z 1582977600000 1582934400000 1618923845000 5 7 5 false true \
             true true false",
            "RangeError Invalid Date",
        ]
    );
}

/// ISO and legacy strings that name their own zone, so the expectations do not depend on the
/// host zone or on `system-icu`. `Date.parse` and `new Date(string)` must agree, including at
/// the TimeClip boundary, and each `p` is the value the pinned native shell records.
#[test]
fn zoned_strings_parse_through_parse_and_the_constructor() {
    let out = lines(
        r"let strings = [
              '2020-01-01T00:00:00Z',
              '2020-01-01T00:00:00.123456Z',
              '2020-01-01',
              '2020-01',
              '2020',
              '+275760-09-13T00:00:00.000Z',
              '+275760-09-13T00:00:00.001Z',
              '-271821-04-20T00:00:00.000Z',
              '-271821-04-19T23:59:59.999Z',
              '2020-01-01T00:00:00+05:30',
              '2020-01-01T00:00:00-0800',
              '2020-01-01T24:00:00Z',
              '2020-02-30T00:00:00Z',
              '2020-13-01',
              '2020-01-01T24:00:01Z',
              '2020-01-01T00:00:00+24:00',
              'Tue, 20 Apr 2021 13:04:05 GMT',
              'Jan 1 2000 00:00 GMT+0100',
              'garbage',
              '',
              '2020-01-01T00:00:00Z junk'
          ];
          for (let i = 0; i < strings.length; ++i) {
              let s = strings[i], p = Date.parse(s), c = new Date(s).getTime();
              let same = (p === c) || (isNaN(p) && isNaN(c));
              print(i, same, p);
          }
          let neg = new Date('-000001-01-01T00:00:00Z');
          print(neg.toISOString(), neg.getTime() === Date.parse('-000001-01-01T00:00:00Z'));",
    );
    assert_eq!(
        out,
        [
            "0 true 1577836800000",
            "1 true 1577836800123",
            "2 true 1577836800000",
            "3 true 1577836800000",
            "4 true 1577836800000",
            "5 true 8640000000000000",
            "6 true NaN",
            "7 true -8640000000000000",
            "8 true NaN",
            "9 true 1577817000000",
            "10 true 1577865600000",
            "11 true 1577923200000",
            "12 true NaN",
            "13 true NaN",
            "14 true NaN",
            "15 true NaN",
            "16 true 1618923845000",
            "17 true 946681200000",
            "18 true NaN",
            "19 true NaN",
            "20 true NaN",
            "-000001-01-01T00:00:00.000Z true",
        ]
    );
}

/// `toISOString` and `toUTCString` for the expanded-year ends and a negative year, which is
/// the formatting side of the same range.
#[test]
fn extended_year_formatting_matches_the_native_forms() {
    let out = lines(
        r"function iso(t) { try { return new Date(t).toISOString() } catch (e) { return e.name } }
          print(iso(253402300800000), new Date(253402300800000).toUTCString());
          print(iso(-62167219200001), new Date(-62167219200001).toUTCString());
          print(iso(8.64e15), iso(-8.64e15), iso(NaN));",
    );
    assert_eq!(
        out,
        [
            "+010000-01-01T00:00:00.000Z Sat, 01 Jan 10000 00:00:00 GMT",
            "-000001-12-31T23:59:59.999Z Fri, 31 Dec -0001 23:59:59 GMT",
            "+275760-09-13T00:00:00.000Z -271821-04-20T00:00:00.000Z RangeError",
        ]
    );
}

#[test]
fn constructor_forms_and_clipping() {
    let out = lines(
        r"print(new Date(8.64e15).getTime(), new Date(8.64e15 + 1).getTime(), new Date(-0).getTime(),
                new Date(1.9).getTime(), new Date(-1.9).getTime(), new Date(undefined).getTime(),
                new Date(null).getTime(), new Date(true).getTime(), new Date('').getTime(),
                new Date('2000-01-01T00:00:00Z').getTime(), new Date(Date.UTC(99, 0)).getTime(),
                new Date(Date.UTC(100, 0)).getTime(), Date.UTC(), Date.UTC(2020), Date.UTC(2020, 12),
                Date.UTC(275760, 8, 13, 0, 0, 0, 1), Date.UTC(1970, 0, 1, 0, 0, 0, 0, 99));",
    );
    assert_eq!(
        out,
        [
            "8640000000000000 NaN 0 1 -1 NaN 0 1 NaN 946684800000 915148800000 -59011459200000 NaN \
          1577836800000 1609459200000 NaN 0"
        ]
    );
}

#[test]
fn invalid_date_does_not_overwrite_writes_from_setter_arguments() {
    for field in [
        "Milliseconds",
        "Seconds",
        "Minutes",
        "Hours",
        "Date",
        "Month",
    ] {
        for prefix in ["setUTC", "set"] {
            if prefix == "set" && !cfg!(feature = "system-icu") {
                continue;
            }
            let input = format!(
                r#"
                let d = new Date(NaN), calls = 0;
                let arg = {{ valueOf() {{ d.setTime(42); ++calls; return 1 }} }};
                print(d.{prefix}{field}(arg), calls, d.getTime());
            "#
            );
            assert_eq!(lines(&input), ["NaN 1 42"], "{prefix}{field}");
        }
    }
    assert_eq!(
        lines(
            r#"
        let d = new Date(NaN), log = "";
        function value(s) { return {valueOf(){log+=s;d.setTime(log.length);return 1}} }
        print(d.setUTCMinutes(value("m"),value("s"),value("f")),log,d.getTime());
        print(new Date(NaN).setUTCFullYear(1970));
    "#
        ),
        ["NaN msf 3", "0"]
    );
}

#[test]
fn copies_are_independent_and_mutation_is_stored() {
    let out = lines(
        r"let a = new Date(1000); let b = new Date(a);
          b.setUTCSeconds(30); a.setTime(5);
          let o = {}; o.d = b; o.d.setUTCMinutes(1);
          print(a.getTime(), b.getTime(), o.d.getTime(), o.d === b, a === b, typeof a);
          let bad = new Date(NaN); print(bad.setUTCDate(), bad.getTime(), bad.setUTCFullYear(2020),
                                         bad.toISOString());",
    );
    assert_eq!(
        out,
        [
            "5 90000 90000 true false object",
            "NaN NaN 1577836800000 2020-01-01T00:00:00.000Z"
        ]
    );
}

#[test]
fn numeric_date_operations() {
    let out = lines(
        r"let a = new Date(100), b = new Date(250);
          print(b - a, +a, -a, Math.max(a, b), Math.floor(b), isNaN(a), isNaN(new Date(NaN)),
                Number(b), Boolean(a), !a, a < b, a >= b, a == b, a != b, a === a, a == null,
                a != undefined, a == {}, Number.isNaN(a), Number.isInteger(a), typeof (a - 0));",
    );
    assert_eq!(
        out,
        [
            "150 100 -100 250 250 false true 250 true false true false false true true false true false false false number"
        ]
    );
}

#[test]
fn objects_hold_dates_across_collections() {
    // Thousands of dead Dates and plain objects force the collector to run and reuse cells.
    // The kept Dates keep their values, and no later object inherits a stale time value.
    let out = lines(
        r"let keep = {}; keep.a = new Date(111); keep.b = new Date(222);
          let arr = [new Date(333), new Date(444)];
          for (let i = 0; i < 6000; ++i) { let d = new Date(i); d.setUTCSeconds(i % 60); }
          let stale = 0;
          for (let i = 0; i < 6000; ++i) { let o = {}; o.n = i; if (!isNaN(o - 0)) ++stale; }
          print(keep.a.getTime(), keep.b.getTime(), arr[0].getTime(), arr[1].getTime(), stale);",
    );
    assert_eq!(out, ["111 222 333 444 0"]);
}

#[test]
fn script_results_expose_the_time_value() {
    let value = script("new Date(Date.UTC(2000, 0, 1))")
        .execute_value(1000)
        .unwrap();
    assert_eq!(value.date_value(), Some(946_684_800_000.0));
    let RuntimeValue::Object(object) = &value else {
        panic!("{value:?}");
    };
    assert_eq!(object.date_value(), Some(946_684_800_000.0));
    assert_eq!(
        script("({})").execute_value(100).unwrap().date_value(),
        None
    );
    assert_eq!(value.to_string(), "[object Date]");
}

#[test]
fn now_is_whole_milliseconds_inside_the_call_window() {
    use std::time::{SystemTime, UNIX_EPOCH};
    let millis = || {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as f64
    };
    let before = millis();
    let out = lines(
        "let beforeDate = new Date().getTime(); print(Date.now(), beforeDate, Date.now() - beforeDate)",
    );
    let after = millis();
    let numbers: Vec<f64> = out[0].split(' ').map(|n| n.parse().unwrap()).collect();
    for n in &numbers[..2] {
        assert!(before <= *n && *n <= after && n.fract() == 0.0, "{n}");
    }
    assert!((0.0..=after - before).contains(&numbers[2]));
}

#[test]
fn exceptions_from_host_calls_reach_handlers_and_unwind_frames() {
    let out = lines(
        r"function inner(d) { return d.toISOString() }
          function outer(d) { try { return inner(d) } catch (e) { return e.name + ':' + e.message } }
          print(outer(new Date(0)), outer(new Date(NaN)), outer(new Date(Infinity)));
          let r = 'none'; try { new Date(NaN).toISOString(); r = 'no' } catch (e) { r = e.name } print(r);",
    );
    assert_eq!(
        out,
        [
            "1970-01-01T00:00:00.000Z RangeError:Invalid Date RangeError:Invalid Date",
            "RangeError"
        ]
    );
    // Uncaught, the exception leaves the script as a thrown value.
    let error = script("new Date(NaN).toISOString()")
        .execute_value(100)
        .unwrap_err();
    let Error::Thrown { value, .. } = error else {
        panic!("{error:?}");
    };
    assert_eq!(value.to_string(), "RangeError: Invalid Date");
}

#[test]
fn to_json_and_the_gmt_alias() {
    let out = lines(
        r"print(new Date(0).toJSON(), new Date(NaN).toJSON(), new Date(Infinity).toJSON(),
                new Date(0).toGMTString() === new Date(0).toUTCString(), 'abc'.toString(), 'abc'.valueOf());",
    );
    assert_eq!(out, ["1970-01-01T00:00:00.000Z null null true abc abc"]);
}

#[test]
fn stringify_observes_date_overrides() {
    for (source, expected) in [
        ("let d=new Date(0);d.toJSON=()=>0;JSON.stringify(d)", "0"),
        (
            "let d=new Date(0);d.toISOString=()=>0;JSON.stringify([d])",
            "[0]",
        ),
        (
            "let d=new Date(0);d.valueOf=()=>NaN;JSON.stringify(d)",
            "null",
        ),
    ] {
        assert_eq!(
            script(source).execute_value(10_000).unwrap().to_string(),
            expected
        );
    }
}

/// Every one of these must fail loudly, never produce a value.
#[test]
fn unsupported_paths_fail_explicitly() {
    assert!(matches!(
        compile_error("new Foo()"),
        CompileError::Unsupported { .. } | CompileError::Binding { .. }
    ));
    for source in [
        "new Date(0).toLocaleDateString()",
        "new Date(0).toLocaleTimeString()",
        "new Date(0).toTemporalInstant()",
        "new Date(0).toLocaleString()",
        "let d=new Date(0);d.toString=()=>1;print(d)",
        #[cfg(not(feature = "system-icu"))]
        "'abc'.indexOf(new Date(0))",
    ] {
        let result = script(source).execute_value(10_000);
        assert!(
            matches!(result, Err(Error::Unsupported { .. })),
            "{source}: {result:?}"
        );
    }
}

#[test]
fn numeric_parsers_convert_dates_through_the_local_string() {
    for name in ["parseInt", "parseFloat"] {
        let source = format!("{name}(new Date(0))");
        if cfg!(feature = "system-icu") {
            assert_eq!(lines(&format!("print({source})")), ["NaN"]);
        } else {
            assert!(matches!(
                script(&source).execute_value(10_000),
                Err(Error::Unsupported { .. })
            ));
        }
    }
}

#[test]
fn implicit_date_conversions_use_the_local_zone() {
    let cases = [
        ("'abc'.concat(new Date(0))", "'abc' + text"),
        ("[[new Date(0)], 2].toString()", "text + ',2'"),
        ("new Date(0) + 1", "text + 1"),
        ("1 + new Date(0)", "1 + text"),
        ("'' + new Date(0)", "text"),
        ("`${new Date(0)}`", "text"),
        ("new Date(0) == 0", "false"),
        ("0 != new Date(0)", "true"),
        ("new Date(0) == 'x'", "false"),
    ];
    for (source, expected) in cases {
        if cfg!(feature = "system-icu") {
            let test =
                format!("let text = new Date(0).toString(); print(({source}) === ({expected}))");
            assert_eq!(lines(&test), ["true"], "{source}");
        } else {
            let result = script(source).execute_value(10_000);
            assert!(
                matches!(result, Err(Error::Unsupported { .. })),
                "{source}: {result:?}"
            );
        }
    }
}

const INDEX_OF_HOOKS: &str = r#"let d = new Date(0);
d.toString = () => { print("key"); return "bc" };
print("abc".indexOf(d, { valueOf() { print("start"); return 1 } }));
d.toString = () => { throw "stop" };
try {
    "abc".indexOf(d, { valueOf() { print("unexpected"); return 0 } });
} catch (e) { print(e) }"#;

#[test]
fn index_of_converts_the_date_before_the_start_position() {
    assert_eq!(lines(INDEX_OF_HOOKS), ["key", "start", "1", "stop"]);
}

#[cfg(feature = "system-icu")]
const INDEX_OF_DATE: &str = r#"let d = new Date(0);
let text = "x" + d.toString();
print("abc".indexOf(new Date(0)), text.indexOf(d), text.indexOf(d, 2));"#;

#[cfg(feature = "system-icu")]
#[test]
fn index_of_searches_for_the_local_date_string() {
    assert_eq!(lines(INDEX_OF_DATE), ["-1 1 -1"]);
}

/// Date methods on other receivers, as the native shell throws them.
const RECEIVERS: &str = r#"try { ({}).getTime() } catch (e) { print(e.name + ": " + e.message) }
           try { (5).getUTCDay() } catch (e) { print(e.name + ": " + e.message) }
           try { "x".toISOString() } catch (e) { print(e.name + ": " + e.message) }
           try { let u; u.getTime() } catch (e) { print(e.name + ": " + e.message) }
           try { null.toUTCString() } catch (e) { print(e.name + ": " + e.message) }
           try { [1].setTime(5) } catch (e) { print(e.name + ": " + e.message) }
           try { ({}).setUTCHours(print(9)) } catch (e) { print(e.name + ": " + e.message) }"#;

#[test]
fn receivers_that_are_not_dates_throw_the_native_type_errors() {
    let out = lines(RECEIVERS);
    assert_eq!(
        out,
        [
            "TypeError: ({}).getTime is not a function. (In '({}).getTime()', '({}).getTime' is undefined)",
            "TypeError: (5).getUTCDay is not a function. (In '(5).getUTCDay()', '(5).getUTCDay' is undefined)",
            "TypeError: \"x\".toISOString is not a function. (In '\"x\".toISOString()', '\"x\".toISOString' is undefined)",
            "TypeError: undefined is not an object (evaluating 'u.getTime')",
            "TypeError: null is not an object (evaluating 'null.toUTCString')",
            "TypeError: [1].setTime is not a function. (In '[1].setTime(5)', '[1].setTime' is undefined)",
            "9",
            "TypeError: ({}).setUTCHours is not a function. (In '({}).setUTCHours(print(9))', '({}).setUTCHours' is undefined)",
        ]
    );
}

/// Dates beside strict writes, ropes, arrays, integrity levels and enumeration.
const INTERACTIONS: &str = r#"'use strict';
           let d = new Date(5);
           d.tag = 'x';
           let own = [];
           for (let key in d) own.push(key);
           let long = ' '.repeat(70000) + '2020-01-01T00:00:00Z';
           let frozen = Object.freeze(new Date(9));
           frozen.setTime(10);
           let a = [d, new Date(1)];
           a.push(new Date(2));
           print(d.tag, own.join(), Object.keys(d).join(), Date.parse(long), new Date(long).getTime(),
                 frozen.getTime(), Object.isFrozen(frozen), a.length, a[2].getTime(), a.indexOf(d),
                 a.includes(frozen), Array.isArray(d), Object.entries(d).length);
           try { frozen.tag = 1 } catch (e) { print(e.name) }
           try { 'use strict'; let o = Object.freeze({}); o.x = new Date(0) } catch (e) { print(e.name) }"#;

#[test]
fn dates_work_with_strict_writes_ropes_arrays_and_enumeration() {
    let out = lines(INTERACTIONS);
    assert_eq!(
        out,
        [
            "x tag tag 1577836800000 1577836800000 10 true 3 2 0 false false 1",
            "TypeError",
            "TypeError"
        ]
    );
}

#[test]
fn shadowed_and_dynamic_names_keep_their_old_meaning() {
    let out = lines(
        r"function getTime(x) { return x + 1 } let s = 'abc';
          print(getTime(1), s.toString(), s.valueOf(), s.slice(1), typeof Date, typeof new Date(0));",
    );
    assert_eq!(out, ["2 abc abc bc function object"]);
    assert_eq!(
        lines("var Date = 1; print(Date, typeof Date)"),
        ["1 number"]
    );
    assert_eq!(lines("var Date;print(Date===globalThis.Date)"), ["true"]);
}

#[cfg(not(feature = "system-icu"))]
mod without_a_zone {
    use super::*;

    /// Local time is never guessed. Without `system-icu` every call that needs a zone
    /// reports Unsupported, and the ones that do not still work.
    #[test]
    fn local_time_is_unsupported() {
        for source in [
            "Date()",
            "[new Date(0)].join()",
            "String([1, new Date(0)])",
            "[1, 2].join(new Date(0))",
            "let o = {}; o[new Date(0)] = 1; 'unreachable'",
            "String(new Date(0))",
            "Date.parse(new Date(0))",
            "new Date(2020, 0)",
            "new Date(2020, 0, 1, 2, 3, 4, 5)",
            "new Date(NaN, NaN)",
            "new Date('2020-01-01T00:00:00')",
            "new Date('Jan 1 2020 10:00')",
            "Date.parse('2020-01-01T00:00:00')",
            "new Date(0).getFullYear()",
            "new Date(0).getMonth()",
            "new Date(0).getDate()",
            "new Date(0).getDay()",
            "new Date(0).getHours()",
            "new Date(0).getMinutes()",
            "new Date(0).getSeconds()",
            "new Date(0).getMilliseconds()",
            "new Date(0).getTimezoneOffset()",
            "new Date(0).getYear()",
            "new Date(0).setYear(1)",
            "new Date(0).setFullYear(2000)",
            "new Date(0).setMonth(1)",
            "new Date(0).setDate(1)",
            "new Date(0).setHours(1)",
            "new Date(0).setMinutes(1)",
            "new Date(0).setSeconds(1)",
            "new Date(0).setMilliseconds(1)",
            "new Date(0).toString()",
            "new Date(0).toDateString()",
            "new Date(0).toTimeString()",
            "print(new Date(0))",
        ] {
            let result = script(source).execute_value_with_output(10_000, |_| {});
            assert!(
                matches!(result, Err(Error::Unsupported { .. })),
                "{source}: {result:?}"
            );
        }
    }

    #[test]
    fn strings_that_name_their_zone_need_none() {
        let out = lines(
            r"print(Date.parse('2020-01-01T00:00:00Z'), Date.parse('2020-01-01'),
                    Date.parse('2020-01-01T00:00:00+05:30'), Date.parse('Jan 1 2020 00:00 GMT+0100'),
                    Date.parse('garbage'), new Date('Tue, 20 Apr 2021 13:04:05 GMT').getTime());",
        );
        assert_eq!(
            out,
            ["1577836800000 1577836800000 1577817000000 1577833200000 NaN 1618923845000"]
        );
    }
}

#[cfg(feature = "system-icu")]
mod with_the_host_zone {
    use super::*;

    /// Any zone satisfies these for dates after 1970: local components rebuild the same
    /// instant, and the local offset is what separates a date from its UTC reading of the
    /// same fields. Earlier local mean times have offsets in seconds, which getTimezoneOffset
    /// rounds to minutes.
    #[test]
    fn local_fields_round_trip_in_the_host_zone() {
        let out = lines(
            r"let bad = 0, checked = 0;
              let times = [0, 1e9, 1.2e12, 1.6e12 + 15 * 86400000, 1.6e12 + 195 * 86400000,
                           2.5e12, 3e11, 4e12];
              for (let i = 0; i < 8; ++i) {
                  let d = new Date(times[i] + 43200000);
                  let r = new Date(d.getFullYear(), d.getMonth(), d.getDate(), d.getHours(),
                                   d.getMinutes(), d.getSeconds(), d.getMilliseconds());
                  let u = Date.UTC(d.getFullYear(), d.getMonth(), d.getDate(), d.getHours(),
                                   d.getMinutes(), d.getSeconds(), d.getMilliseconds());
                  ++checked;
                  if (r.getTime() !== d.getTime() || u - d.getTime() !== -d.getTimezoneOffset() * 60000)
                      ++bad;
              }
              print(checked, bad);",
        );
        assert_eq!(out, ["8 0"]);
    }

    #[test]
    fn local_strings_setters_and_formats_use_the_zone() {
        // Strings without an offset are local time, and with one they are not.
        let out = lines(
            r"let d = new Date(0); d.setHours(5, 6, 7, 8);
              print(Date.parse('1970-01-01T00:00:00Z'), Date.parse('1970-01-01'),
                    new Date('1970-01-01T00:00:00').getTime() === Date.parse('1970-01-01T00:00:00'),
                    new Date('1970-01-01T00:00:00').getTime() === new Date(1970, 0, 1).getTime(),
                    d.getHours(), d.getMinutes(), d.getSeconds(), d.getMilliseconds(),
                    new Date(NaN).toString(), new Date(0).toString().indexOf('GMT'),
                    new Date(0).toDateString().length, new Date(0).toTimeString().indexOf('GMT'));",
        );
        assert_eq!(out, ["0 0 true true 5 6 7 8 Invalid Date 25 15 9"]);
    }

    #[test]
    fn local_parse_matches_the_constructor_in_the_host_zone() {
        // A local string is read in the host zone, so only relationships that hold in every
        // zone are asserted: the two entry points agree, the resolved instant is stable, and
        // an explicit offset is unaffected. The chosen wall times include a spring gap, a
        // fall overlap and two sides of a historical offset change.
        let out = lines(
            r"let strings = ['2020-01-01T00:00:00', '2020-06-15T12:30:45.5',
                            '2021-03-14T02:30:00', '2021-11-07T01:30:00',
                            '1985-12-31T23:50:00', '1986-01-01T00:10:00',
                            'Jan 1 2020 10:00', '12/31/1999'];
              for (let i = 0; i < strings.length; ++i) {
                  let s = strings[i], p = Date.parse(s), c = new Date(s).getTime();
                  let same = (p === c) || (isNaN(p) && isNaN(c));
                  print(i, same, new Date(p).getTime() === p);
              }
              print(Date.parse('2020-01-01T00:00:00Z'), Date.parse('2020-01-01T00:00:00+05:30'),
                    Date.parse('2020-01-01T00:00:00.5Z'));",
        );
        assert_eq!(
            out,
            [
                "0 true true",
                "1 true true",
                "2 true true",
                "3 true true",
                "4 true true",
                "5 true true",
                "6 true true",
                "7 true true",
                "1577836800000 1577817000000 1577836800500",
            ]
        );
    }

    #[test]
    fn print_shows_a_date_as_to_string_does() {
        let out = lines("let d = new Date(0); print(d); print('x', d, 1)");
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("1970") && out[0].contains("GMT"), "{out:?}");
        assert!(
            out[1].starts_with("x ") && out[1].ends_with(" 1"),
            "{out:?}"
        );
    }
}

// ---------------------------------------------------------------------------------------
// Live comparison with the pinned native shell.
// ---------------------------------------------------------------------------------------

fn required(name: &str, value: Option<std::ffi::OsString>) -> std::ffi::OsString {
    value.unwrap_or_else(|| panic!("set {name} to run the live comparison"))
}

fn live_binaries() -> (std::ffi::OsString, std::ffi::OsString) {
    (
        required("NATIVE_JSC", std::env::var_os("NATIVE_JSC")),
        required("WEBKIT_RELEASE", std::env::var_os("WEBKIT_RELEASE")),
    )
}

/// Run a program with a zone in `TZ`. The native shell needs its own libraries.
fn run_program(
    shell: &std::ffi::OsStr,
    library: Option<&std::path::Path>,
    tz: &str,
    file: &std::path::Path,
) -> String {
    let mut command = Command::new("timeout");
    command.arg("120s").arg(shell).arg(file).env("TZ", tz);
    if let Some(library) = library {
        command.env("LD_LIBRARY_PATH", library);
    }
    let output = command.output().expect("run the shell");
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{} on {}: {}",
        shell.to_string_lossy(),
        tz,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("UTF-8 output")
}

static PROGRAMS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Run `program` in both shells under every zone and compare each output line. Returns the
/// number of lines compared.
fn compare_with_native(program: &str, zones: &[&str], expected_lines: usize) -> usize {
    let (native, release) = live_binaries();
    let library = std::path::Path::new(&release).join("lib");
    let file = std::env::temp_dir().join(format!(
        "jsc_rs_date_vm_{}_{}.js",
        std::process::id(),
        PROGRAMS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::write(&file, program).expect("write the program");
    let mut total = 0;
    for tz in zones {
        let expected = run_program(&native, Some(&library), tz, &file);
        let actual = run_program(env!("CARGO_BIN_EXE_jsc").as_ref(), None, tz, &file);
        assert_eq!(
            expected.lines().count(),
            expected_lines,
            "native lines in {tz}"
        );
        assert_eq!(
            actual.lines().count(),
            expected_lines,
            "jsc-rs lines in {tz}"
        );
        for (i, (left, right)) in actual.lines().zip(expected.lines()).enumerate() {
            assert_eq!(left, right, "{tz}: output line {}", i + 1);
        }
        total += expected_lines;
    }
    let _ = std::fs::remove_file(&file);
    eprintln!("{total} date output lines matched native JSC");
    total
}

/// A seeded generator shared by the live programs.
const PRELUDE: &str = r"
function rnd(st) { st.s = (Math.imul(st.s, 1664525) + 1013904223) | 0; return (st.s >>> 0) / 4294967296; }
function pick(st, list) { return list[Math.floor(rnd(st) * list.length)]; }
function time(st) {
    let k = rnd(st);
    if (k < 0.04) return NaN;
    if (k < 0.07) return Infinity;
    if (k < 0.09) return -0;
    let v = (rnd(st) * 2 - 1) * pick(st, [1000, 100000000, 100000000000, 10000000000000, 8.64e15, 9e15, 3e17]);
    return rnd(st) < 0.6 ? Math.trunc(v) : v;
}
function arg(st) {
    let k = rnd(st);
    if (k < 0.04) return NaN;
    if (k < 0.06) return Infinity;
    if (k < 0.08) return -Infinity;
    if (k < 0.12) return undefined;
    if (k < 0.15) return '7';
    if (k < 0.17) return null;
    if (k < 0.19) return true;
    let v = Math.trunc((rnd(st) * 2 - 1) * pick(st, [12, 31, 59, 40, 100, 1000, 100000, 1000000000, 1e14]));
    return rnd(st) < 0.2 ? v + 0.75 : v;
}
function yarg(st) {
    return pick(st, [0, 1, 50, 99, 100, 1969, 1970, 2000, 2020, 2038, 2100, 1600, 275760, 275761, -271821, -271822, NaN, '2020', 1e10, 99.9, -0.5]);
}
function iso(d) { try { return d.toISOString() } catch (e) { return e.name + ':' + e.message } }
let st = { s: 20240607 };
";

fn utc_program() -> String {
    let mut program = String::from(PRELUDE);
    program.push_str(
        r"
function getters(v) {
    let d = new Date(v);
    print('get', v, d.getTime(), d.valueOf(), d.getUTCFullYear(), d.getUTCMonth(), d.getUTCDate(),
          d.getUTCDay(), d.getUTCHours(), d.getUTCMinutes(), d.getUTCSeconds(), d.getUTCMilliseconds(),
          iso(d), d.toUTCString(), d.toGMTString(), d.toJSON());
}
function setters(st, v) {
    let a = arg(st), b = arg(st), c = arg(st), d4 = arg(st), e;
    let r = 'set ' + v + ' ' + a + ' ' + b + ' ' + c + ' ' + d4;
    e = new Date(v); r += ' ' + e.setUTCMilliseconds(a) + '/' + e.getTime();
    e = new Date(v); r += ' ' + e.setUTCSeconds(a, b) + '/' + e.getTime();
    e = new Date(v); r += ' ' + e.setUTCMinutes(a, b, c) + '/' + e.getTime();
    e = new Date(v); r += ' ' + e.setUTCHours(a, b, c, d4) + '/' + e.getTime();
    e = new Date(v); r += ' ' + e.setUTCDate(a) + '/' + e.getTime();
    e = new Date(v); r += ' ' + e.setUTCMonth(a, b) + '/' + e.getTime();
    e = new Date(v); r += ' ' + e.setUTCFullYear(a, b, c) + '/' + e.getTime();
    e = new Date(v); r += ' ' + e.setTime(a) + '/' + e.getTime();
    e = new Date(v); r += ' ' + e.setUTCHours() + '/' + e.getTime();
    e = new Date(v); r += ' ' + e.setUTCFullYear() + '/' + e.getTime();
    e = new Date(v); r += ' ' + e.setUTCHours(a, b, c, d4, 99) + '/' + e.getTime();
    print(r);
}
function utc(st, n) {
    let a = yarg(st), b = arg(st), c = arg(st), d = arg(st), e = arg(st), f = arg(st), g = arg(st), r;
    if (n === 0) r = Date.UTC();
    else if (n === 1) r = Date.UTC(a);
    else if (n === 2) r = Date.UTC(a, b);
    else if (n === 3) r = Date.UTC(a, b, c);
    else if (n === 4) r = Date.UTC(a, b, c, d);
    else if (n === 5) r = Date.UTC(a, b, c, d, e);
    else if (n === 6) r = Date.UTC(a, b, c, d, e, f);
    else if (n === 7) r = Date.UTC(a, b, c, d, e, f, g);
    else r = Date.UTC(a, b, c, d, e, f, g, 5);
    print('utc', n, a, b, c, d, e, f, g, r, new Date(r).getTime());
}
function sane(st, n) {
    let a = 1900 + Math.floor(rnd(st) * 300), b = Math.floor(rnd(st) * 14) - 1, c = Math.floor(rnd(st) * 33) - 1;
    let d = Math.floor(rnd(st) * 26), e = Math.floor(rnd(st) * 62), f = Math.floor(rnd(st) * 62), g = Math.floor(rnd(st) * 1002), r;
    if (n === 1) r = Date.UTC(a);
    else if (n === 2) r = Date.UTC(a, b);
    else if (n === 3) r = Date.UTC(a, b, c);
    else if (n === 4) r = Date.UTC(a, b, c, d);
    else if (n === 5) r = Date.UTC(a, b, c, d, e);
    else if (n === 6) r = Date.UTC(a, b, c, d, e, f);
    else r = Date.UTC(a, b, c, d, e, f, g);
    let x = new Date(r);
    print('sane', n, a, b, c, d, e, f, g, r, iso(x), x.getUTCDay(), x.toUTCString());
}
function relations(x, y) {
    let p = new Date(x), q = new Date(y);
    print('rel', x, y, q - p, +p, p < q, p <= q, p > q, p >= q, p == q, p != q, p === q, p == p,
          Math.max(p, q), Math.min(p, q), isNaN(p), Number(q), Boolean(p), typeof p, new Date(p).getTime());
}
for (let i = 0; i < 700; ++i) { getters(time(st)); setters(st, time(st)); }
for (let i = 0; i < 180; ++i) utc(st, i % 9);
for (let i = 0; i < 140; ++i) sane(st, 1 + i % 7);
for (let i = 0; i < 120; ++i) relations(time(st), time(st));
",
    );
    program
}

/// Strings that fix their own zone, so no zone is read.
const ZONED_STRINGS: &[&str] = &[
    "2020-01-01T00:00:00Z",
    "2020-01-01T00:00:00.123456Z",
    "2020-01-01T00:00:00.1Z",
    "2020-01-01",
    "2020-01",
    "2020",
    "+275760-09-13T00:00:00.000Z",
    "+275760-09-13T00:00:00.001Z",
    "-271821-04-20T00:00:00.000Z",
    "-271821-04-19T23:59:59.999Z",
    "-000001-01-01T00:00:00Z",
    "-000000-01-01T00:00:00Z",
    "2020-02-30T00:00:00Z",
    "2020-02-29T00:00:00Z",
    "2021-02-29T00:00:00Z",
    "2020-13-01",
    "2020-01-01T24:00:00Z",
    "2020-01-01T24:00:01Z",
    "2020-01-01T00:00:00+05:30",
    "2020-01-01T00:00:00-00:00",
    "2020-01-01T00:00:00+0530",
    "2020-01-01T00:00:00+24:00",
    "Tue, 20 Apr 2021 13:04:05 GMT",
    "Tue Apr 20 2021 13:04:05 GMT+0200",
    "20 Apr 2021 13:04:05 UTC",
    "Apr 20 2021 13:04:05 GMT-0800",
    "1 January 2000 00:00 GMT",
    "Jan 1, 2000 GMT",
    "Sat, 01 Jan 2000 00:00:00 GMT+0000 (UTC)",
    "Thu, 01 Jan 1970 00:00:00 GMT",
    "1/2/03 GMT",
    "12/31/1999 23:59 GMT",
    "garbage",
    "",
    " 2020-01-01T00:00:00Z ",
    "2020-01-01T00:00:00Z junk",
    "Mon, 32 Jan 2000 00:00:00 GMT",
    "undefined",
];

/// Strings with no zone, which are read in the local one.
#[cfg(feature = "system-icu")]
const LOCAL_STRINGS: &[&str] = &[
    "2020-01-01T00:00:00",
    "2020-01-01T00:00",
    "2020-06-15T12:30:45.5",
    "2021-03-14T02:30:00",
    "2021-11-07T01:30:00",
    "1985-12-31T23:50:00",
    "1986-01-01T00:10:00",
    "2021-04-04T01:45:00",
    "2021-10-03T02:15:00",
    "2021-03-26T02:30:00",
    "2021-10-31T01:30:00",
    "Jan 1 2020",
    "Jan 1 2020 10:00",
    "12/31/1999",
    "Tue Apr 20 2021 13:04:05",
];

fn string_list(strings: &[&str]) -> String {
    let quoted: Vec<String> = strings
        .iter()
        .map(|s| format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'")))
        .collect();
    format!("[{}]", quoted.join(","))
}

fn parse_program(strings: &[&str]) -> String {
    format!(
        "let strings = {};\nfor (let i = 0; i < strings.length; ++i) {{ let s = strings[i]; \
         print('parse', '|' + s + '|', Date.parse(s), new Date(s).getTime()); }}\n",
        string_list(strings)
    )
}

#[test]
#[ignore = "requires NATIVE_JSC, WEBKIT_RELEASE and a timeout"]
fn native_utc_corpus() {
    // UTC behaviour reads no zone: native output must not change with TZ, and ours must
    // match it in every one.
    let zones = ["UTC", "America/New_York", "Asia/Kathmandu"];
    let lines = compare_with_native(&utc_program(), &zones, 700 * 2 + 180 + 140 + 120);
    assert_eq!(lines, zones.len() * 1840);
}

#[test]
#[ignore = "requires NATIVE_JSC, WEBKIT_RELEASE and a timeout"]
fn native_parse_of_zoned_strings() {
    let zones = ["UTC", "Asia/Jerusalem"];
    let lines = compare_with_native(&parse_program(ZONED_STRINGS), &zones, ZONED_STRINGS.len());
    assert_eq!(lines, zones.len() * ZONED_STRINGS.len());
}

#[test]
#[ignore = "requires NATIVE_JSC, WEBKIT_RELEASE and a timeout"]
fn native_index_of_date() {
    let zones = ["UTC", "America/New_York", "Asia/Kathmandu"];
    compare_with_native(INDEX_OF_HOOKS, &zones, 4);
    #[cfg(feature = "system-icu")]
    compare_with_native(INDEX_OF_DATE, &zones, 1);
}

#[test]
#[ignore = "requires NATIVE_JSC, WEBKIT_RELEASE and a timeout"]
fn native_execution_errors_are_exceptions_only_where_native_throws() {
    // The one place Date throws that this subset reaches. Everything else that native
    // accepts and we refuse is covered by unsupported_paths_fail_explicitly.
    let program = "function f(d) { try { return d.toISOString() } catch (e) { return e.name + ': ' + e.message } }\n\
                   print(f(new Date(NaN)), f(new Date(Infinity)), f(new Date(-1)), f(new Date(8.64e15)), \
                         f(new Date(-8.64e15)), f(new Date(Date.UTC(-1, 0))), f(new Date(Date.UTC(10000, 0))));\n";
    compare_with_native(program, &["UTC"], 1);
}

#[test]
#[ignore = "requires NATIVE_JSC, WEBKIT_RELEASE and a timeout"]
fn native_receiver_errors_and_interactions() {
    // The directive of INTERACTIONS must be the first statement, so run them apart.
    compare_with_native(RECEIVERS, &["UTC", "Asia/Kathmandu"], 8);
    compare_with_native(INTERACTIONS, &["UTC", "Asia/Kathmandu"], 3);
}

#[cfg(feature = "system-icu")]
fn local_program() -> String {
    let mut program = String::from(PRELUDE);
    program.push_str(
        r"
function local(v) {
    let d = new Date(v);
    print('loc', v, d.getFullYear(), d.getMonth(), d.getDate(), d.getDay(), d.getHours(), d.getMinutes(),
          d.getSeconds(), d.getMilliseconds(), d.getTimezoneOffset(), d.getYear(), d.toString(),
          d.toDateString(), d.toTimeString());
    print(d, 'obj');
}
function lset(st, v) {
    let a = arg(st), b = arg(st), c = arg(st), d4 = arg(st), e;
    let r = 'lset ' + v + ' ' + a + ' ' + b + ' ' + c + ' ' + d4;
    e = new Date(v); r += ' ' + e.setMilliseconds(a) + '/' + e.getTime();
    e = new Date(v); r += ' ' + e.setSeconds(a, b) + '/' + e.getTime();
    e = new Date(v); r += ' ' + e.setMinutes(a, b, c) + '/' + e.getTime();
    e = new Date(v); r += ' ' + e.setHours(a, b, c, d4) + '/' + e.getTime();
    e = new Date(v); r += ' ' + e.setDate(a) + '/' + e.getTime();
    e = new Date(v); r += ' ' + e.setMonth(a, b) + '/' + e.getTime();
    e = new Date(v); r += ' ' + e.setFullYear(a, b, c) + '/' + e.getTime();
    e = new Date(v); r += ' ' + e.setYear(a) + '/' + e.getTime();
    e = new Date(v); r += ' ' + e.setHours() + '/' + e.getTime();
    print(r);
}
function ctor(st, n) {
    let a = yarg(st), b = arg(st), c = arg(st), d = arg(st), e = arg(st), f = arg(st), g = arg(st), r;
    if (n === 2) r = new Date(a, b);
    else if (n === 3) r = new Date(a, b, c);
    else if (n === 4) r = new Date(a, b, c, d);
    else if (n === 5) r = new Date(a, b, c, d, e);
    else if (n === 6) r = new Date(a, b, c, d, e, f);
    else if (n === 7) r = new Date(a, b, c, d, e, f, g);
    else r = new Date(a, b, c, d, e, f, g, 5);
    print('ctor', n, a, b, c, d, e, f, g, r.getTime());
}
function probe(y, m, d, h, mi) {
    let x = new Date(y, m, d, h, mi);
    let before = new Date(x.getTime() - 1), after = new Date(x.getTime() + 3600000);
    print('probe', y, m, d, h, mi, x.getTime(), x.getHours(), x.getMinutes(), x.getTimezoneOffset(),
          before.getTimezoneOffset(), after.getTimezoneOffset(), x.toString());
}
for (let i = 0; i < 250; ++i) { local(time(st)); lset(st, time(st)); }
for (let i = 0; i < 140; ++i) ctor(st, 2 + i % 7);
probe(2021, 2, 14, 2, 30); probe(2021, 10, 7, 1, 30); probe(2021, 3, 4, 1, 45);
probe(2021, 9, 3, 2, 15); probe(2021, 2, 26, 2, 30); probe(2021, 9, 31, 1, 30);
probe(1985, 11, 31, 23, 50); probe(1986, 0, 1, 0, 10); probe(2021, 2, 14, 1, 59);
probe(2021, 2, 14, 3, 0); probe(2021, 10, 7, 0, 59); probe(2021, 10, 7, 2, 0);
probe(1970, 0, 1, 0, 0); probe(1900, 0, 1, 0, 0); probe(1600, 5, 1, 12, 0); probe(2100, 6, 4, 12, 0);
",
    );
    program
}

#[cfg(feature = "system-icu")]
const PROBES: usize = 16;

#[cfg(feature = "system-icu")]
#[test]
#[ignore = "requires NATIVE_JSC, WEBKIT_RELEASE, a timeout and the system ICU"]
fn native_zone_corpus() {
    // The zones with gaps, overlaps, half-hour and 45-minute offsets, and none at all.
    let zones = [
        "UTC",
        "America/New_York",
        "Australia/Lord_Howe",
        "Asia/Jerusalem",
        "Asia/Kathmandu",
    ];
    let per_zone = 250 * 3 + 140 + PROBES;
    let lines = compare_with_native(&local_program(), &zones, per_zone);
    assert_eq!(lines, zones.len() * per_zone);
}

#[cfg(feature = "system-icu")]
#[test]
#[ignore = "requires NATIVE_JSC, WEBKIT_RELEASE, a timeout and the system ICU"]
fn native_zone_parse() {
    let zones = [
        "UTC",
        "America/New_York",
        "Australia/Lord_Howe",
        "Asia/Jerusalem",
        "Asia/Kathmandu",
    ];
    let all: Vec<&str> = ZONED_STRINGS.iter().chain(LOCAL_STRINGS).copied().collect();
    let lines = compare_with_native(&parse_program(&all), &zones, all.len());
    assert_eq!(lines, zones.len() * all.len());
}

#[cfg(feature = "system-icu")]
#[test]
fn live_tests_cover_the_corpus_sizes() {
    // Guards the line counts hard-coded in the live tests above.
    assert_eq!(250 * 3 + 140 + PROBES, 906);
}

#[test]
#[should_panic(expected = "set NATIVE_JSC to run the live comparison")]
fn a_missing_native_shell_is_an_error_not_a_skip() {
    required("NATIVE_JSC", None);
}
