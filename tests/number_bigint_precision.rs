// SPDX-License-Identifier: BSD-3-Clause
//! End-to-end Number and BigInt precision, coercion, dual-width parsing,
//! prototype mutation, Proxy/realm dispatch, allocation/budget limits, and
//! bounded differential tests against pinned native JSC.

use jsc_rs::bigint::{BigInt, BigIntError, MAX_BIT_LENGTH};
use jsc_rs::compiler::{RuntimeValue, compile};
use jsc_rs::decimal::{DecimalFractionSyntax, scan_decimal_number};
use jsc_rs::interpreter::Error as EvalError;
use jsc_rs::number;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn eval(source: &str) -> Result<RuntimeValue, String> {
    let script =
        compile(&source.encode_utf16().collect::<Vec<_>>()).map_err(|e| format!("{e:?}"))?;
    script
        .execute_value(50_000_000)
        .map_err(|e| format!("{e:?}"))
}

fn text(source: &str) -> String {
    eval(source)
        .unwrap_or_else(|e| panic!("{source}\n{e}"))
        .to_string()
}

fn run_ours(script: &str) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_jsc"))
        .args(["-e", script])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

fn run_native(script: &str) -> String {
    let path = PathBuf::from(
        std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to the bounded native jsc wrapper"),
    );
    assert!(
        path.is_file(),
        "NATIVE_JSC is not a file: {}",
        path.display()
    );
    let release = PathBuf::from(
        std::env::var_os("WEBKIT_RELEASE").expect("set WEBKIT_RELEASE to the WebKit release"),
    )
    .join("lib");
    assert!(
        release.is_dir(),
        "WEBKIT_RELEASE has no lib directory: {}",
        release.display()
    );
    let mut child = Command::new(path)
        .args(["-e", script])
        .env("LD_LIBRARY_PATH", release)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("native jsc starts");
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        if child.try_wait().unwrap().is_some() {
            break;
        }
        if Instant::now() >= deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("native jsc timed out");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

fn assert_same_f64_bits(actual: f64, expected: f64, label: &str) {
    if actual.is_nan() && expected.is_nan() {
        return;
    }
    assert_eq!(
        actual.to_bits(),
        expected.to_bits(),
        "{label}: actual={actual:?} (0x{:016x}) expected={expected:?} (0x{:016x})",
        actual.to_bits(),
        expected.to_bits()
    );
}

#[test]
fn dual_code_unit_width_parsers_agree_bit_for_bit() {
    let number_cases: &[&[u8]] = &[
        b"",
        b"   \t\n\r\x0b\x0c\xa0",
        b"0",
        b"-0",
        b"+0",
        b"-0.0",
        b"-0e0",
        b"-1e-400",
        b"1e309",
        b"-1e309",
        b"5e-324",
        b"2.4e-324",
        b"2.5e-324",
        b"1.7976931348623157e308",
        b"1.7976931348623159e308",
        b"Infinity",
        b"+Infinity",
        b"-Infinity",
        b"Infinity123",
        b"NaN",
        b"0x10",
        b"0XDeadBeef",
        b"-0x10",
        b"+0x10",
        b"0b101010",
        b"0o777",
        b"-0b1",
        b"-0o7",
        b"010",
        b"\xa0-42.5e+1\xa0",
        b"\x8542",
        b"1e",
        b".5",
        b"1.",
        b"0x",
    ];
    for &latin1 in number_cases {
        let utf16: Vec<u16> = latin1.iter().map(|&b| u16::from(b)).collect();
        assert_same_f64_bits(
            number::to_number_latin1(latin1),
            number::to_number(&utf16),
            &format!("to_number({latin1:?})"),
        );
        assert_same_f64_bits(
            number::parse_float_latin1(latin1),
            number::parse_float(&utf16),
            &format!("parse_float({latin1:?})"),
        );
        for radix in [0, 2, 8, 10, 16, 36, 1, 37] {
            assert_same_f64_bits(
                number::parse_int_latin1(latin1, radix),
                number::parse_int(&utf16, radix),
                &format!("parse_int({latin1:?}, {radix})"),
            );
        }
    }

    // Decimal fast-path scanner agrees on &[u8] and &[u16] for both syntaxes.
    for &(src, int_end, int_val) in &[
        (&b"123.45e-2"[..], 3usize, 123u64),
        (&b"0.00000000000000000005e10"[..], 1, 0),
        (&b"1."[..], 1, 1),
        (&b"1.e5"[..], 1, 1),
        (&b".5"[..], 0, 0),
        (&b"42_000"[..], 2, 42),
    ] {
        let utf16: Vec<u16> = src.iter().map(|&b| u16::from(b)).collect();
        for syntax in [
            DecimalFractionSyntax::AllowsEmpty,
            DecimalFractionSyntax::RequiresDigit,
        ] {
            assert_eq!(
                scan_decimal_number(src, 0, int_end, src.len(), int_val, syntax),
                scan_decimal_number(&utf16, 0, int_end, utf16.len(), int_val, syntax),
                "scan_decimal_number({src:?}, {syntax:?})"
            );
        }
    }

    // BigInt dual-width parsing agrees including whitespace, prefixes, and errors.
    let bigint_cases: &[&[u8]] = &[
        b"",
        b" \t\n\r\xa0 ",
        b"0",
        b"-0",
        b"+0",
        b"-000042",
        b"0xDeadBeefCafeBabe0123456789",
        b"0b10101010101010101010101010101010101010101010101010101010101010101",
        b"0o77777777777777777777777",
        b"-0x10",
        b"+0b10",
        b"0x",
        b"1_000",
        b"1e2",
        b"1.0",
        b"\x851",
    ];
    for &latin1 in bigint_cases {
        let utf16: Vec<u16> = latin1.iter().map(|&b| u16::from(b)).collect();
        assert_eq!(
            BigInt::parse_latin1(latin1),
            BigInt::parse_utf16(&utf16),
            "BigInt::parse({latin1:?})"
        );
    }

    // Wide UTF-16 whitespace and non-whitespace edges.
    let wide_space = [0xfeff_u16, 0x2000, b'-' as u16, b'0' as u16, 0x3000];
    assert_same_f64_bits(number::to_number(&wide_space), -0.0, "to_number wide -0");
    assert_same_f64_bits(
        number::parse_float(&wide_space),
        -0.0,
        "parse_float wide -0",
    );
    assert_same_f64_bits(
        number::parse_int(&wide_space, 10),
        -0.0,
        "parse_int wide -0",
    );
    assert_eq!(BigInt::parse_utf16(&wide_space), Ok(BigInt::zero()));
    let mongolian = [0x180e_u16, b'1' as u16];
    assert!(number::to_number(&mongolian).is_nan());
    assert!(number::parse_float(&mongolian).is_nan());
    assert!(number::parse_int(&mongolian, 10).is_nan());
    assert_eq!(BigInt::parse_utf16(&mongolian), Err(BigIntError::Syntax));
}

#[test]
fn bit_level_nan_infinity_negative_zero_and_bigint_rounding() {
    assert_eq!(
        text(
            r#"
            let buf = new ArrayBuffer(8);
            let f = new Float64Array(buf);
            let u = new BigUint64Array(buf);
            let hex = n => { f[0] = n; return u[0].toString(16).padStart(16, "0"); };
            [
                hex(-0),
                hex(Number("-0")),
                hex(Number("-0.0")),
                hex(Number("-1e-400")),
                hex(parseInt("-0")),
                hex(parseFloat("-0")),
                hex(parseFloat(-0)),
                hex(Number(0n)),
                hex(Number((1n << 53n) + 0n)),
                hex(Number((1n << 53n) + 1n)),
                hex(Number((1n << 53n) + 2n)),
                hex(Number((1n << 53n) + 3n)),
                hex(Number((1n << 1024n) - (1n << 970n) - 1n)),
                hex(Number((1n << 1024n) - (1n << 970n))),
                hex(Number(-((1n << 1024n) - (1n << 970n) - 1n))),
                hex(Number(-((1n << 1024n) - (1n << 970n)))),
                hex(Number((1n << 200n) + (1n << 147n))),
                hex(Number((1n << 200n) + (1n << 147n) + 1n)),
                Number.isNaN(Number("nope")),
                Number.isNaN(parseInt("0x")),
                Number.isNaN(parseFloat("")),
            ].join("|")
            "#
        ),
        "8000000000000000|8000000000000000|8000000000000000|8000000000000000|\
         8000000000000000|8000000000000000|0000000000000000|0000000000000000|\
         4340000000000000|4340000000000000|4340000000000001|4340000000000002|\
         7fefffffffffffff|7ff0000000000000|ffefffffffffffff|fff0000000000000|\
         4c70000000000000|4c70000000000001|true|true|true"
    );
}

#[test]
fn prototype_mutations_conversion_order_reentrant_errors_and_limits() {
    assert_eq!(
        text(
            r#"
            let out = [];
            // Prototype mutations on Number.prototype and BigInt.prototype.
            {
                let origN = Number.prototype.valueOf;
                let origB = BigInt.prototype.valueOf;
                try {
                    delete Number.prototype.valueOf;
                    delete BigInt.prototype.valueOf;
                    out.push(new Number(5) + 1);
                    out.push(new Number(5) - 1);
                    out.push(Object(5n) + 1n);
                    try { Object(5n) - 1n; out.push("ok"); } catch (e) { out.push(e.name); }
                    Number.prototype.valueOf = () => 100;
                    BigInt.prototype.valueOf = () => 200n;
                    out.push(new Number(5) + 1);
                    out.push(Object(5n) + 1n);
                    try { (10).toString(new Number(16)); out.push("ok"); } catch (e) { out.push(e.name); }
                    out.push(BigInt.asIntN(new Number(4), Object(15n)));
                } finally {
                    Number.prototype.valueOf = origN;
                    BigInt.prototype.valueOf = origB;
                }
            }
            // Reentrant conversion with allocation pressure during conversion.
            {
                let depth = 0;
                let nested = {
                    valueOf() {
                        depth++;
                        for (let i = 0; i < 64; i++) ({ a: i });
                        return depth === 1 ? Number(nested) + 10 : 7;
                    }
                };
                out.push(Number(nested));
            }
            // Exact BigInt-vs-Number comparisons across NaN, Infinity, -0, subnormal, 2^53+1, 2^1024.
            out.push([
                0n == -0,
                0n < 5e-324,
                0n > -5e-324,
                9007199254740993n > 9007199254740992,
                9007199254740993n == 9007199254740992,
                (1n << 1024n) < Infinity,
                -(1n << 1024n) > -Infinity,
                0n == NaN,
                0n < NaN,
                0n > NaN,
            ].join(","));
            // MAX_BIT_LENGTH boundaries run in bounded time.
            out.push(BigInt("0x" + "f".repeat(262144)).toString(16).length);
            out.push((1n << 1048575n).toString(2).length);
            try { BigInt("0x1" + "0".repeat(262144)); out.push("ok"); } catch (e) { out.push(e.name); }
            try { 1n << 1048576n; out.push("ok"); } catch (e) { out.push(e.name); }
            try { (-2n) ** 1048576n; out.push("ok"); } catch (e) { out.push(e.name); }
            out.join("|")
            "#
        ),
        "51|4|51|TypeError|101|201|RangeError|200|17|\
         true,true,true,true,false,true,true,false,false,false|\
         262144|1048576|RangeError|RangeError|RangeError"
    );

    // Budget exhaustion stops runaway conversion hooks cleanly.
    for source in [
        "Number({ valueOf() { while (true) {} } })",
        "BigInt({ valueOf() { while (true) {} } })",
        "parseInt({ toString() { while (true) {} } })",
        "BigInt.asIntN({ valueOf() { while (true) {} } }, 1n)",
        "(10n).toString({ valueOf() { while (true) {} } })",
    ] {
        let code = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
        assert!(
            matches!(code.execute(300), Err(EvalError::BudgetExceeded(_))),
            "{source}"
        );
    }

    // Allocation limit rejects oversized BigInt inputs without allocating past MAX_BIT_LENGTH.
    assert_eq!(
        BigInt::parse(&format!("1{}", "0".repeat(313_592))),
        Err(BigIntError::TooLarge)
    );
    assert_eq!(
        BigInt::from_u64(2).pow(MAX_BIT_LENGTH as u64),
        Err(BigIntError::TooLarge)
    );
}

const DIFFERENTIAL_SCRIPT: &str = r#"
function check(label, fn) {
  try {
    let v = fn();
    if (typeof v === "number") {
      if (Object.is(v, -0)) print(label + ": number:-0");
      else if (Number.isNaN(v)) print(label + ": number:NaN");
      else print(label + ": number:" + String(v));
    } else {
      print(label + ": " + typeof v + ":" + String(v));
    }
  } catch (e) {
    print(label + ": ERR:" + e.name);
  }
}

// 1. Constructors, statics, prototypes, Proxy targets/traps/accessors, realms
check("ctor.Number()", () => Number());
check("ctor.Number(undef)", () => Number(undefined));
check("ctor.Number(obj->5n)", () => Number({ valueOf() { return 5n; } }));
check("ctor.newNumber(obj->5n)", () => new Number({ valueOf() { return 5n; } }).valueOf());
check("ctor.newNumber(...[obj])", () => new Number(...[{ valueOf() { return 42; } }]).valueOf());
check("ctor.BigInt()", () => BigInt());
check("ctor.BigInt(obj->42n)", () => BigInt({ valueOf() { return 42n; } }));
check("ctor.BigInt(obj->42)", () => BigInt({ valueOf() { return 42; } }));
check("ctor.BigInt(obj->1.5)", () => BigInt({ valueOf() { return 1.5; } }));
check("ctor.BigInt(Proxy([42]))", () => BigInt(new Proxy([42], {})));
check("ctor.BigInt(Proxy({}))", () => BigInt(new Proxy({}, {})));
check("ctor.BigInt(Date.mut)", () => { let d = new Date(5); d.valueOf = () => ({}); d.toString = () => "42"; return BigInt(d); });
check("ctor.newBigInt", () => new BigInt({ valueOf() { throw new RangeError("x"); } }));
check("ctor.newParseInt", () => new parseInt("1"));
check("ctor.newIsNaN", () => new isNaN(1));
check("ctor.newNumberIsNaN", () => new Number.isNaN(1));
check("ctor.newAsIntN", () => new BigInt.asIntN(4, 1n));

check("proxy.Number.call", () => new Proxy(Number, {})({ valueOf() { return 7n; } }));
check("proxy.Number.new", () => new (new Proxy(Number, {}))({ valueOf() { return 7n; } }).valueOf());
check("proxy.BigInt.call", () => new Proxy(BigInt, {})({ valueOf() { return 9n; } }));
check("proxy.BigInt.new", () => new (new Proxy(BigInt, {}))(1));
check("proxy.parseInt", () => new Proxy(parseInt, {})({ toString() { return "ff"; } }, { valueOf() { return 16; } }));
check("proxy.asIntN", () => new Proxy(BigInt.asIntN, {})(4, 15n));
check("proxy.numToStr", () => new Proxy(Number.prototype.toString, {}).call(255, { valueOf() { return 16; } }));
check("proxy.bigToStr", () => new Proxy(BigInt.prototype.toString, {}).call(255n, { valueOf() { return undefined; } }));
check("bind.asIntN", () => BigInt.asIntN.bind(null, { valueOf() { return 4; } })({ valueOf() { return 15n; } }));
check("spread.asIntN", () => BigInt.asIntN(...[{ valueOf() { return 4; } }, { valueOf() { return 15n; } }]));
check("spread.numIsSafe", () => Number.isSafeInteger(...[9007199254740991]));
check("locale.extra3.num", () => (1234).toLocaleString(undefined, undefined, 1));
check("locale.extra3.big", () => (1234n).toLocaleString(undefined, undefined, 1));

check("realm.cross", () => {
  let g = createGlobalObject();
  let e1 = "", e2 = "";
  try { g.BigInt(1.5); } catch (e) { e1 = (e instanceof g.RangeError) + ":" + (e instanceof RangeError); }
  try { g.Number.prototype.valueOf.call({}); } catch (e) { e2 = (e instanceof g.TypeError) + ":" + (e instanceof TypeError); }
  return [
    Number.prototype.valueOf.call(new g.Number(11)),
    g.BigInt.prototype.valueOf.call(Object(22n)),
    e1,
    e2,
  ].join(",");
});

// 2. Radix, parsing, formatting argument validation & order
check("parseInt.order", () => {
  let log = [];
  let r = parseInt({ toString() { log.push("s"); return "10"; } }, { valueOf() { log.push("r"); return 16; } });
  return log.join(",") + ":" + r;
});
check("parseInt.wrap32", () => parseInt("10", 4294967296 + 16));
check("parseInt.bigRadix", () => parseInt("10", 16n));
check("parseInt.-5e-7", () => parseInt(-0.0000005));
check("parseFloat.-0", () => parseFloat("-0"));
check("parseFloat.num-0", () => parseFloat(-0));
check("num.toStr.objUndef", () => (10).toString({ valueOf() { return undefined; } }));
check("num.toPrec.objUndef", () => (12.34).toPrecision({ valueOf() { return undefined; } }));
check("num.toExp.objUndef", () => (12.34).toExponential({ valueOf() { return undefined; } }));
check("big.toStr.objUndef", () => (10n).toString({ valueOf() { return undefined; } }));
check("big.toStr.order", () => {
  let log = [];
  try { BigInt.prototype.toString.call({}, { valueOf() { log.push("r"); return 16; } }); }
  catch (e) { log.push(e.name); }
  return log.join(",");
});

// 3. Prototype mutation & boxed wrappers
check("mut.delNumProto", () => {
  let orig = Number.prototype.valueOf;
  try { delete Number.prototype.valueOf; return (new Number(5) + 1) + ":" + (new Number(5) - 1); }
  finally { Number.prototype.valueOf = orig; }
});
check("mut.delBigProto", () => {
  let orig = BigInt.prototype.valueOf;
  try { delete BigInt.prototype.valueOf; return Object(5n) + 1n; }
  finally { BigInt.prototype.valueOf = orig; }
});
check("mut.nullProtoNum", () => { let w = new Number(5); Object.setPrototypeOf(w, null); return w + 1; });
check("mut.swappedProto", () => { let w = new Number(5); Object.setPrototypeOf(w, BigInt.prototype); return w + 1; });

// 4. BigInt limb ops, Knuth div, shifts, pow, bitwise, asIntN/asUintN, comparisons, limits
check("big.knuth", () => {
  let u = (1n << 192n) - (1n << 128n) - 1n;
  let v = (1n << 128n) - (1n << 64n) + 1n;
  let q = u / v, r = u % v;
  return [q * v + r === u, (-u) / v === -q, (-u) % v === -r, u / (-v) === -q, u % (-v) === r].join(",");
});
check("big.shifts", () => [
  (-(1n << 64n)) >> 64n,
  (-(1n << 64n) - 1n) >> 64n,
  (-(1n << 128n) - 1n) >> 65n,
  1n >> (1n << 100n),
  (-1n) >> (1n << 100n),
  0n << (1n << 100n),
  0n >> -(1n << 100n),
].join(","));
check("big.pow.edges", () => [
  0n ** 0n,
  1n ** (1n << 100n),
  (-1n) ** (1n << 100n),
  (-1n) ** ((1n << 100n) + 1n),
  0n ** (1n << 100n),
].join(","));
check("big.bit.neg", () => [
  (-(1n << 64n)) & ((1n << 64n) - 1n),
  (-(1n << 64n)) | ((1n << 64n) - 1n),
  (-(1n << 64n)) ^ ((1n << 64n) - 1n),
  ~(-(1n << 64n)),
  ~((1n << 64n) - 1n),
].join(","));
check("big.mixed.ushr", () => {
  let log = [];
  try { ({ valueOf() { log.push("L"); return 1n; } }) >>> ({ valueOf() { log.push("R"); return 1n; } }); }
  catch (e) { log.push(e.name); }
  return log.join(",");
});
// Keep the live comparison small. Rust-only tests above cover the full limb limit.
check("big.asN.edges", () => [
  BigInt.asIntN(-0, 5n),
  BigInt.asIntN(-0.5, 5n),
  BigInt.asIntN(9007199254740991, -5n),
  BigInt.asUintN(1048577, 0n),
  BigInt.asIntN(256, 1n << 255n) === -(1n << 255n),
  BigInt.asUintN(256, -1n).toString(16).length,
].join(","));
check("big.parse.multiLimb", () => {
  let res = [];
  for (let s of [
    "0x" + "f".repeat(64),
    "0x1" + "0".repeat(64),
    "0xz" + "0".repeat(65),
    "0x1" + "0".repeat(64) + "z",
    "0o" + "7".repeat(85),
    "0o1" + "7".repeat(85),
    "1" + "0".repeat(77),
  ]) {
    try { res.push("OK:" + BigInt(s).toString(16).length); } catch (e) { res.push(e.name); }
  }
  return res.join(",");
});
check("big.toNumber.bits", () => {
  let buf = new ArrayBuffer(8);
  let f = new Float64Array(buf);
  let u = new BigUint64Array(buf);
  let hex = n => { f[0] = n; return u[0].toString(16).padStart(16, "0"); };
  return [
    hex(Number((1n << 53n) + 1n)),
    hex(Number((1n << 53n) + 3n)),
    hex(Number((1n << 1024n) - (1n << 970n) - 1n)),
    hex(Number((1n << 1024n) - (1n << 970n))),
    hex(Number((1n << 200n) + (1n << 147n))),
    hex(Number((1n << 200n) + (1n << 147n) + 1n)),
  ].join(",");
});
"#;

#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn number_and_bigint_end_to_end_matches_native_jsc() {
    let native = run_native(DIFFERENTIAL_SCRIPT);
    let ours = run_ours(DIFFERENTIAL_SCRIPT);
    assert_eq!(ours, native);
}

#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn dual_width_number_and_bigint_parsing_matches_native_jsc() {
    let cases = [
        "",
        "   ",
        "0",
        "-0",
        "-0.0",
        "-1e-400",
        "1e309",
        "5e-324",
        "2.4e-324",
        "2.5e-324",
        "0x10",
        "-0x10",
        "0b101010",
        "0o777",
        "010",
        "Infinity",
        "-Infinity",
        "Infinity123",
        "NaN",
        "1.7976931348623157e308",
        "1.7976931348623159e308",
        "\u{00a0}-42\u{00a0}",
        "\u{feff} 123 \u{3000}",
        "\u{180e}1",
        "\u{200b}1",
    ];
    let mut script = String::from(
        "let buf = new ArrayBuffer(8), f = new Float64Array(buf), u = new BigUint64Array(buf);\n\
         let hex = n => { if (Number.isNaN(n)) return 'NaN'; f[0] = n; return u[0].toString(16).padStart(16, '0'); };\n\
         let bi = s => { try { return 'OK:' + BigInt(s).toString(16); } catch (e) { return e.name; } };\n",
    );
    for (idx, s) in cases.iter().enumerate() {
        let escaped = s
            .chars()
            .map(|c| {
                if c.is_ascii_graphic() && c != '\\' && c != '"' {
                    c.to_string()
                } else {
                    format!("\\u{:04x}", c as u32)
                }
            })
            .collect::<String>();
        script.push_str(&format!(
            "print('{idx}|' + hex(Number(\"{escaped}\")) + '|' + hex(parseFloat(\"{escaped}\")) + '|' + hex(parseInt(\"{escaped}\", 0)) + '|' + hex(parseInt(\"{escaped}\", 16)) + '|' + bi(\"{escaped}\"));\n"
        ));
    }
    let native = run_native(&script);
    let lines: Vec<&str> = native.lines().collect();
    assert_eq!(lines.len(), cases.len());

    let hex = |v: f64| {
        if v.is_nan() {
            "NaN".to_string()
        } else {
            format!("{:016x}", v.to_bits())
        }
    };
    let bi_str = |r: Result<BigInt, BigIntError>| match r {
        Ok(v) => format!("OK:{}", v.to_string_radix(16).unwrap()),
        Err(BigIntError::Syntax) => "SyntaxError".to_string(),
        Err(BigIntError::TooLarge) => "RangeError".to_string(),
        Err(other) => format!("{other:?}"),
    };

    for (idx, (&s, &expected)) in cases.iter().zip(&lines).enumerate() {
        let utf16: Vec<u16> = s.encode_utf16().collect();
        let utf16_line = format!(
            "{idx}|{}|{}|{}|{}|{}",
            hex(number::to_number(&utf16)),
            hex(number::parse_float(&utf16)),
            hex(number::parse_int(&utf16, 0)),
            hex(number::parse_int(&utf16, 16)),
            bi_str(BigInt::parse_utf16(&utf16)),
        );
        assert_eq!(utf16_line, expected, "UTF-16 case {idx}: {s:?}");

        if s.chars().all(|c| (c as u32) <= 0xff) {
            let latin1: Vec<u8> = s.chars().map(|c| c as u8).collect();
            let latin1_line = format!(
                "{idx}|{}|{}|{}|{}|{}",
                hex(number::to_number_latin1(&latin1)),
                hex(number::parse_float_latin1(&latin1)),
                hex(number::parse_int_latin1(&latin1, 0)),
                hex(number::parse_int_latin1(&latin1, 16)),
                bi_str(BigInt::parse_latin1(&latin1)),
            );
            assert_eq!(latin1_line, expected, "Latin-1 case {idx}: {s:?}");
        }
    }
}
