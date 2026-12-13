// SPDX-License-Identifier: BSD-3-Clause

use super::{
    parse_float, parse_float_latin1, parse_int, parse_int_latin1, to_number, to_number_latin1,
};

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn check(input: &[u16], expected: [f64; 3]) {
    let actual = [to_number(input), parse_float(input), parse_int(input, 0)];
    assert_eq!(
        actual.map(f64::to_bits),
        expected.map(f64::to_bits),
        "{input:?}"
    );
}

#[test]
fn whole_string_and_longest_prefix_have_different_grammars() {
    let nan = f64::NAN;
    for (text, expected) in [
        ("", [0.0, nan, nan]),
        (" -0 ", [-0.0; 3]),
        ("-.5", [-0.5, -0.5, nan]),
        ("1.e+2", [100.0, 100.0, 1.0]),
        ("-0.e-!", [nan, -0.0, -0.0]),
        ("+1.25e+foo", [nan, 1.25, 1.0]),
        ("2.3e1.2", [nan, 23.0, 2.0]),
        ("1_000", [nan, 1.0, 1.0]),
        ("0xff", [255.0, 0.0, 255.0]),
        ("-0Xff", [nan, -0.0, -255.0]),
        ("0x", [nan, 0.0, nan]),
        ("0b101", [5.0, 0.0, 0.0]),
        ("0O77", [63.0, 0.0, 0.0]),
        ("0o8", [nan, 0.0, 0.0]),
        ("-Infinity", [f64::NEG_INFINITY, f64::NEG_INFINITY, nan]),
        ("+Infinity!", [nan, f64::INFINITY, nan]),
    ] {
        check(&units(text), expected);
    }
    for text in [
        ".", "e2", "-.", ".e2", "++1", "- 1", "infinity", "Inf", "NaN", "１２",
    ] {
        check(&units(text), [nan; 3]);
    }
}

#[test]
fn ecmascript_whitespace_and_line_terminators() {
    let spaces = "\t\n\u{b}\u{c}\r \u{a0}\u{1680}\u{2000}\u{2001}\u{2002}\u{2003}\u{2004}\u{2005}\u{2006}\u{2007}\u{2008}\u{2009}\u{200a}\u{2028}\u{2029}\u{202f}\u{205f}\u{3000}\u{feff}";
    check(&units(spaces), [0.0, f64::NAN, f64::NAN]);
    check(&units(&format!("{spaces}-42{spaces}")), [-42.0; 3]);
    for c in ['\0', '\u{85}', '\u{180e}', '\u{200b}', '\u{2060}'] {
        check(&units(&format!("{c}1")), [f64::NAN; 3]);
        check(&units(&format!("1{c}")), [f64::NAN, 1.0, 1.0]);
    }
}

#[test]
fn lone_surrogates_and_non_ascii_low_bytes_stop_scanning() {
    for unit in [0xd800, 0xd831, 0xdc65, 0xdfff, 0x0132, 0x012e] {
        check(&[unit, 49], [f64::NAN; 3]);
        check(&[49, unit, 50], [f64::NAN, 1.0, 1.0]);
        check(&[49, 101, 45, unit], [f64::NAN, 1.0, 1.0]);
    }
    check(&units("3.5😃"), [f64::NAN, 3.5, 3.0]);
}

#[test]
fn decimal_rounding_and_range() {
    for (text, expected) in [
        ("9007199254740993", 9007199254740992.0),
        ("9007199254740995", 9007199254740996.0),
        ("18446744073709551615", 18446744073709551616.0),
    ] {
        check(&units(text), [expected; 3]);
    }
    for (text, expected) in [
        ("2.4703282292062327e-324", 0.0),
        ("2.4703282292062328e-324", f64::from_bits(1)),
        ("1.7976931348623158e308", f64::MAX),
        ("1.7976931348623159e308", f64::INFINITY),
        ("-1e-100000", -0.0),
        ("-0e999999999999999999999", -0.0),
    ] {
        let input = units(text);
        assert_eq!(to_number(&input).to_bits(), expected.to_bits());
        assert_eq!(parse_float(&input).to_bits(), expected.to_bits());
    }
}

#[test]
fn long_digits_and_exponents_can_cancel() {
    let zeros = "0".repeat(1_000_000);
    for text in [format!("1{zeros}e-1000000"), format!("0.{zeros}1e1000001")] {
        let input = units(&text);
        assert_eq!(to_number(&input), 1.0);
        assert_eq!(parse_float(&input), 1.0);
    }
    let halfway = "1.00000000000000011102230246251565404236316680908203125";
    let padded = format!("{halfway}{}", "0".repeat(900));
    assert_eq!(to_number(&units(&padded)), 1.0);
    assert_eq!(to_number(&units(&format!("{padded}1"))), 1.0_f64.next_up());
}

#[test]
fn radix_and_optional_hex_prefix() {
    for radix in [i32::MIN, -1, 1, 37, i32::MAX] {
        assert!(parse_int(&units("10"), radix).is_nan());
    }
    for radix in 2..=36 {
        assert_eq!(parse_int(&units("10!"), radix), f64::from(radix));
    }
    assert_eq!(
        parse_int(&units(" -0x0"), 16).to_bits(),
        (-0.0_f64).to_bits()
    );
    assert_eq!(parse_int(&units("0x10"), 10), 0.0);
    assert_eq!(parse_int(&units("0x10"), 36), 42804.0);
    assert_eq!(parse_int(&units("0b11"), 16), 0xb11 as f64);
    assert_eq!(parse_int(&units("Zz"), 36), 1295.0);
    assert!(parse_int(&units("0xg"), 16).is_nan());
}

#[test]
fn large_integers_follow_jsc_accumulation_order() {
    for (radix, text, bits) in [
        (
            2,
            "1000000000000000000000000000000000000000000000000000011",
            0x4350000000000001,
        ),
        (4, "2000000000000000000000000011", 0x4360000000000001),
        (8, "4000000000000000013", 0x4370000000000001),
        (16, "200000000000011", 0x4380000000000001),
        (32, "800000000011", 0x4390000000000001),
        (36, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", 0x4983914e6b4221f1),
    ] {
        assert_eq!(parse_int(&units(text), radix).to_bits(), bits);
    }
    let hex = format!("0x{}200000000000011", "0".repeat(300));
    assert_eq!(to_number(&units(&hex)).to_bits(), 0x4380000000000001);
    let overflow = format!("0x1{}", "0".repeat(256));
    assert_eq!(to_number(&units(&overflow)), f64::INFINITY);
    assert_eq!(parse_int(&units(&overflow), 0), f64::INFINITY);
}

#[test]
fn latin1_and_utf16_parsers_agree_bit_for_bit() {
    let cases: &[&[u8]] = &[
        b"",
        b" \t\n\x0b\x0c\r\xa0",
        b"\xa0-0\xa0",
        b"\xa0+0\xa0",
        b"\x8542",
        b"42\x85",
        b"-.5",
        b"1.e+2",
        b"-0.e-!",
        b"+1.25e+foo",
        b"0xff",
        b"-0Xff",
        b"0x",
        b"0b101",
        b"0O77",
        b"0o8",
        b"1_000",
        b"-Infinity",
        b"+Infinity!",
        b"2.4703282292062327e-324",
        b"2.4703282292062328e-324",
        b"1.7976931348623158e308",
        b"1.7976931348623159e308",
        b"9007199254740993",
        b"9007199254740995",
        b"0x200000000000011",
        b"3.5\xff",
    ];
    for &bytes in cases {
        let wide: Vec<u16> = bytes.iter().copied().map(u16::from).collect();
        assert_eq!(
            to_number_latin1(bytes).to_bits(),
            to_number(&wide).to_bits(),
            "to_number {bytes:?}"
        );
        assert_eq!(
            parse_float_latin1(bytes).to_bits(),
            parse_float(&wide).to_bits(),
            "parse_float {bytes:?}"
        );
        for radix in [0, 2, 8, 10, 16, 36, 1, 37] {
            assert_eq!(
                parse_int_latin1(bytes, radix).to_bits(),
                parse_int(&wide, radix).to_bits(),
                "parse_int({radix}) {bytes:?}"
            );
        }
    }
    let mut long = vec![b'1'];
    long.extend(std::iter::repeat_n(b'0', 2_000));
    long.extend_from_slice(b"e-2000");
    let wide: Vec<u16> = long.iter().copied().map(u16::from).collect();
    assert_eq!(to_number_latin1(&long).to_bits(), 1.0_f64.to_bits());
    assert_eq!(to_number(&wide).to_bits(), 1.0_f64.to_bits());
}

// Run with NATIVE_JSC=/path/to/jsc cargo test native_jsc -- --ignored
#[test]
#[ignore = "requires the native JavaScriptCore shell"]
fn native_jsc() {
    use std::io::{BufWriter, Write};
    use std::process::{Command, Stdio};

    // Pass raw code units so neither the OS nor a UTF-8 decoder replaces
    // unpaired surrogates. Buffer results until the parent closes stdin.
    let script = r#"
        const view = new DataView(new ArrayBuffer(8));
        function bits(n) {
            view.setFloat64(0, n);
            return view.getBigUint64(0).toString(16);
        }
        const results = [];
        for (let line; (line = readline());) {
            const [radix, ...units] = line.split(" ").map(Number);
            const s = String.fromCharCode(...units);
            results.push([Number(s), parseFloat(s), parseInt(s, radix)].map(bits).join(" "));
        }
        print(results.join("\n"));
    "#;
    let mut shell = Command::new(std::env::var_os("NATIVE_JSC").unwrap_or_else(|| "jsc".into()))
        .args(["-e", script])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut cases = Vec::new();
    for unit in 0..=u16::MAX {
        cases.push((vec![unit, 45, 49], 0));
        cases.push((vec![49, unit, 50], 16));
    }
    for radix in -1..=37 {
        for s in [
            "",
            "-0",
            "1.e5",
            "0b101",
            "0x200000000000011",
            "1e+",
            "-Infinity!",
            "2.4703282292062328e-324",
            "9007199254740995",
            "1.7976931348623159e308",
            "\u{feff}123\u{2028}",
            &"1".repeat(1100),
        ] {
            cases.push((units(s), radix));
        }
    }
    {
        let mut stdin = BufWriter::new(shell.stdin.take().unwrap());
        for (input, radix) in &cases {
            write!(stdin, "{radix}").unwrap();
            for unit in input {
                write!(stdin, " {unit}").unwrap();
            }
            writeln!(stdin).unwrap();
        }
        stdin.flush().unwrap();
    }
    let output = shell.wait_with_output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    let mut lines = stdout.lines();
    for (input, radix) in cases {
        let results = [
            to_number(&input),
            parse_float(&input),
            parse_int(&input, radix),
        ];
        let bits = results.map(|n| format!("{:x}", n.to_bits())).join(" ");
        assert_eq!(lines.next(), Some(bits.as_str()), "{input:?} radix {radix}");
    }
    assert!(lines.next().is_none());
}
