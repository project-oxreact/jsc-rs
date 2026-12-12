// SPDX-License-Identifier: BSD-3-Clause
//! Compare Rust results with two independent executions of a native jsc.
use jsc_rs::numeric;
use std::process::Command;

fn oracle(script: &str) -> String {
    let binary = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to a native jsc binary");
    let execute = || {
        let output = Command::new(&binary)
            .args(["-e", script])
            .output()
            .expect("launch JavaScriptCore");
        assert!(
            output.status.success() && output.stderr.is_empty(),
            "{} {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!output.stdout.is_empty());
        String::from_utf8(output.stdout).unwrap()
    };
    let first = execute();
    assert!(first == execute(), "native results changed between runs");
    first
}

fn bits(value: f64) -> String {
    if value.is_nan() {
        "nan".into()
    } else {
        format!("{:x}", value.to_bits())
    }
}

#[test]
#[ignore = "requires the NATIVE_JSC shell"]
fn numeric_holdout() {
    let actual = oracle(
        r#"
        const f = new Float64Array(1), b = new BigUint64Array(f.buffer);
        function bits(x) {
            if (Number.isNaN(x)) return "nan";
            f[0] = x;
            return b[0].toString(16);
        }
        let seed = 23;
        function next() {
            seed = (Math.imul(1664525,seed) + 1013904223) >>> 0;
            return BigInt(seed);
        }
        function check(x) {
            print([bits(x), x | 0, x >>> 0, Number.isInteger(x), Number.isSafeInteger(x),
                bits(Math.round(x)), bits(Math.sign(x)), bits(Math.min(0,x)), bits(Math.max(x,-0))].join(" "));
        }
        for (const x of [NaN,-0,0,-1.5,-0.5,0.5,Infinity,-Infinity]) check(x);
        for (let i=0; i<16384; i++) {
            b[0] = (next()<<32n) | next();
            check(f[0]);
        }
    "#,
    );
    assert_eq!(actual.lines().count(), 16392);
    for line in actual.lines() {
        let (input, result) = line.split_once(' ').unwrap();
        let x = if input == "nan" {
            f64::NAN
        } else {
            f64::from_bits(u64::from_str_radix(input, 16).unwrap())
        };
        let expected = format!(
            "{} {} {} {} {} {} {} {}",
            numeric::to_int32(x),
            numeric::to_uint32(x),
            numeric::is_integer(x),
            numeric::is_safe_integer(x),
            bits(numeric::round(x)),
            bits(numeric::sign(x)),
            bits(numeric::min(0., x)),
            bits(numeric::max(x, -0.))
        );
        assert_eq!(result, expected, "input {input}");
    }
}

#[test]
#[ignore = "requires the NATIVE_JSC shell"]
fn regexp_flags() {
    use jsc_rs::regexp::{parse_flags, parse_flags_latin1};
    let records = oracle(
        r#"
        for (let mask = 0; mask < 256; ++mask) {
            const flags = [..."yvusmigd"].filter((_, i) => mask & (1 << i)).join("");
            for (const suffix of ["", "g", "v", "u", "x"]) {
                const input = flags + suffix;
                try { print(input + ":" + new RegExp("", input).flags); }
                catch (error) { print(input + ":" + error.name); }
            }
        }
    "#,
    );
    assert_eq!(records.lines().count(), 1280);
    for line in records.lines() {
        let (input, expected) = line.split_once(':').unwrap();
        let parsed = parse_flags_latin1(input.as_bytes());
        assert_eq!(
            parsed,
            parse_flags(&input.encode_utf16().collect::<Vec<_>>())
        );
        assert_eq!(
            parsed.map_or_else(|| "SyntaxError".to_string(), |f| f.to_string()),
            expected,
            "{input}"
        );
    }
}

#[test]
#[ignore = "requires the NATIVE_JSC shell"]
fn signed_limbs() {
    use jsc_rs::bigint::BigInt;
    let records = oracle(
        r#"
        let v = 928375n;
        function next(count) {
            let result = 0n;
            for (let i=0;i<count;++i) {
                v = BigInt.asUintN(64, v * 6364136223846793005n + 1n);
                result = (result << 64n) | v;
            }
            return result;
        }
        for (let i=0; i<1024; ++i) {
            let a = next(i%10), b = next((i%5)+1) || 1n;
            if (i&1) a = -a;
            if (i&2) b = -b;
            print([a,b,a+b,a-b,a*b,a/b,a%b,a&b,a|b,a^b,~a,a>>BigInt(i%130),a.toString(36)].join(" "));
        }
    "#,
    );
    assert_eq!(records.lines().count(), 1024);
    for (index, line) in records.lines().enumerate() {
        let mut parts = line.split_whitespace();
        let a = BigInt::parse(parts.next().unwrap()).unwrap();
        let b = BigInt::parse(parts.next().unwrap()).unwrap();
        for value in [
            a.add(&b),
            a.sub(&b),
            a.mul(&b),
            a.div(&b),
            a.rem(&b),
            a.bitand(&b),
            a.bitor(&b),
            a.bitxor(&b),
            a.bitnot(),
            a.shr((index % 130) as u64),
        ] {
            assert_eq!(
                value.unwrap().to_string(),
                parts.next().unwrap(),
                "case {index}: {a} and {b}"
            );
        }
        assert_eq!(a.to_string_radix(36).unwrap(), parts.next().unwrap());
        assert!(parts.next().is_none());
    }
}
