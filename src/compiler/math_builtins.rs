// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
// Original Rust code is BSD-3-Clause. The `Math.f16round` and `Math.hypot`
// argument handling are adapted from WebKit
// Source/JavaScriptCore/runtime/MathObject.cpp (mathProtoFuncF16Round,
// mathProtoFuncHypot), whose LGPL-2.0-or-later notice is reproduced in
// WEBKIT-LICENSES. The f16round rounding itself calls the
// `WTF::convertFloat64ToFloat16` port in src/buffers.rs, which carries the
// Float16.h notices.
//!
//! Direct `Math` methods and constants.
//!
//! The unary and binary transcendental functions use the Rust standard
//! library's `f64` operations, which on Linux resolve to the same platform libm
//! as the pinned JavaScriptCore build. `hypot` follows JavaScriptCore's
//! argument-count special cases: `hypot(a)` is `abs(a)`, `hypot(a,b)` is libm
//! `hypot` with an infinity check, `hypot(a,b,c)` scales all three terms by
//! `max(|a|, |b|, |c|)` before summing squares (matching the pinned build's
//! `std::hypot(a, b, c)` without spurious overflow or underflow), and longer
//! lists use JavaScriptCore's running-max `fma` scaled sum (`mathProtoFuncHypot`).
//! `fround` and `f16round` perform explicit IEEE-754 binary32 and binary16
//! rounding, including signed zero, subnormals and overflow.
//!
//! # Accuracy limits
//!
//! Deterministic algebraic and conversion operations (`abs`, `ceil`, `floor`,
//! `round`, `trunc`, `sign`, `sqrt`, `fround`, `f16round`, `imul`,
//! `clz32`, `max`, `min`) are expected to be bit-exact on the pinned x86-64
//! reference. The libm-backed transcendental functions (`cbrt`, `exp`, `log`, `log2`,
//! `log10`, `log1p`, `expm1` and the trigonometric/hyperbolic family) can differ
//! from a different libm or libm version by a small number of ULPs. On the
//! pinned x86-64 reference the live comparison observed at most **1 ULP**,
//! only for `cbrt` and `atanh`; every other tested result was bit-exact.
//! Callers must not assume exact bit equality across platforms or libm
//! versions.
//!
//! The stateful `Math.random` path lives in the interpreter. `Math.sumPrecise`
//! is lowered to an iterator loop by the compiler (`sum_precise.rs`); the exact
//! accumulator it feeds lives in [`crate::precise_sum`].

use super::{RuntimeValue, Word};
use crate::numeric;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MathMethod {
    Abs,
    Acos,
    Acosh,
    Asin,
    Asinh,
    Atan,
    Atan2,
    Atanh,
    Cbrt,
    Ceil,
    Clz32,
    Cos,
    Cosh,
    Exp,
    Expm1,
    Floor,
    Fround,
    F16Round,
    Hypot,
    Imul,
    Log,
    Log1p,
    Log10,
    Log2,
    Max,
    Min,
    Pow,
    Round,
    Sign,
    Sin,
    Sinh,
    Sqrt,
    Tan,
    Tanh,
    Trunc,
}

impl MathMethod {
    /// The prefix of `args` that this `Math` operation converts to numbers.
    pub(crate) fn consumed_args(self, args: &[RuntimeValue]) -> &[RuntimeValue] {
        match self {
            Self::Hypot | Self::Max | Self::Min => args,
            Self::Atan2 | Self::Imul | Self::Pow => &args[..args.len().min(2)],
            _ => &args[..args.len().min(1)],
        }
    }
}

pub(crate) fn method(name: &str) -> Option<MathMethod> {
    Some(match name {
        "abs" => MathMethod::Abs,
        "acos" => MathMethod::Acos,
        "acosh" => MathMethod::Acosh,
        "asin" => MathMethod::Asin,
        "asinh" => MathMethod::Asinh,
        "atan" => MathMethod::Atan,
        "atan2" => MathMethod::Atan2,
        "atanh" => MathMethod::Atanh,
        "cbrt" => MathMethod::Cbrt,
        "ceil" => MathMethod::Ceil,
        "clz32" => MathMethod::Clz32,
        "cos" => MathMethod::Cos,
        "cosh" => MathMethod::Cosh,
        "exp" => MathMethod::Exp,
        "expm1" => MathMethod::Expm1,
        "floor" => MathMethod::Floor,
        "fround" => MathMethod::Fround,
        "f16round" => MathMethod::F16Round,
        "hypot" => MathMethod::Hypot,
        "imul" => MathMethod::Imul,
        "log" => MathMethod::Log,
        "log1p" => MathMethod::Log1p,
        "log10" => MathMethod::Log10,
        "log2" => MathMethod::Log2,
        "max" => MathMethod::Max,
        "min" => MathMethod::Min,
        "pow" => MathMethod::Pow,
        "round" => MathMethod::Round,
        "sign" => MathMethod::Sign,
        "sin" => MathMethod::Sin,
        "sinh" => MathMethod::Sinh,
        "sqrt" => MathMethod::Sqrt,
        "tan" => MathMethod::Tan,
        "tanh" => MathMethod::Tanh,
        "trunc" => MathMethod::Trunc,
        _ => return None,
    })
}

/// Returns the value of a `Math` constant, matching how JavaScriptCore builds
/// the constants from the same `exp`, `log`, `log2` and `log10` operations.
pub(super) fn constant(name: &str) -> Option<f64> {
    Some(match name {
        "E" => 1.0_f64.exp(),
        "LN2" => 2.0_f64.ln(),
        "LN10" => 10.0_f64.ln(),
        "LOG2E" => 1.0_f64.exp().log2(),
        "LOG10E" => 1.0_f64.exp().log10(),
        "PI" => std::f64::consts::PI,
        "SQRT1_2" => 0.5_f64.sqrt(),
        "SQRT2" => 2.0_f64.sqrt(),
        _ => return None,
    })
}

fn hypot(args: &[f64]) -> f64 {
    match args.len() {
        0 => 0.0,
        1 => args[0].abs(),
        2 => {
            if args[0].is_infinite() || args[1].is_infinite() {
                f64::INFINITY
            } else {
                args[0].hypot(args[1])
            }
        }
        3 => {
            if args.iter().any(|a| a.is_infinite()) {
                f64::INFINITY
            } else if args.iter().any(|a| a.is_nan()) {
                f64::NAN
            } else {
                // Match the pinned build's `std::hypot(a, b, c)` path: scale
                // every component by the true maximum magnitude before
                // squaring so similar-magnitude triples do not suffer the
                // intermediate division rounding of a running-max update,
                // while still preventing spurious overflow and underflow.
                let (ax, ay, az) = (args[0].abs(), args[1].abs(), args[2].abs());
                let max_abs = ax.max(ay).max(az);
                if max_abs == 0.0 {
                    0.0
                } else {
                    let (dx, dy, dz) = (ax / max_abs, ay / max_abs, az / max_abs);
                    max_abs * (dx * dx + dy * dy + dz * dz).sqrt()
                }
            }
        }
        _ => {
            let mut has_infinity = false;
            let mut has_nan = false;
            let mut max_abs = 0.0;
            let mut sum: f64 = 0.0;
            for &argument in args {
                if argument.is_infinite() {
                    has_infinity = true;
                    continue;
                }
                if argument.is_nan() {
                    has_nan = true;
                    continue;
                }
                let abs = argument.abs();
                if max_abs < abs {
                    let scaled = max_abs / abs;
                    sum = sum.mul_add(scaled * scaled, 1.0);
                    max_abs = abs;
                } else if max_abs != 0.0 {
                    let scaled = abs / max_abs;
                    sum = scaled.mul_add(scaled, sum);
                }
            }
            if has_infinity {
                f64::INFINITY
            } else if has_nan {
                f64::NAN
            } else if max_abs == 0.0 {
                0.0
            } else {
                sum.sqrt() * max_abs
            }
        }
    }
}

/// Rounds a double to IEEE-754 binary16 and widens the exact binary16 value
/// back to `f64`, as `Float16 { x }` does in the pinned `mathProtoFuncF16Round`:
/// the `WTF::convertFloat64ToFloat16` bits are decoded with
/// [`crate::buffers::f16_to_f64`] and the NaN result is purified, preserving
/// signed zero, subnormals and overflow to infinity with round-to-nearest,
/// ties-to-even.
fn f16round(value: f64) -> f64 {
    crate::buffers::purify_nan(crate::buffers::f16_to_f64(crate::buffers::f64_to_f16_bits(
        value,
    )))
}

pub(crate) fn apply(method: MathMethod, args: &[RuntimeValue]) -> Word {
    let mut numbers = args.iter().map(RuntimeValue::to_number);
    if matches!(method, MathMethod::Max) {
        return Word::from_number_purified(numbers.fold(f64::NEG_INFINITY, numeric::max));
    }
    if matches!(method, MathMethod::Min) {
        return Word::from_number_purified(numbers.fold(f64::INFINITY, numeric::min));
    }
    if method == MathMethod::Hypot {
        let values: Vec<f64> = numbers.collect();
        return Word::from_number_purified(hypot(&values));
    }
    let x = numbers.next().unwrap_or(f64::NAN);
    let value = match method {
        MathMethod::Abs => x.abs(),
        MathMethod::Acos => x.acos(),
        MathMethod::Acosh => x.acosh(),
        MathMethod::Asin => x.asin(),
        MathMethod::Asinh => x.asinh(),
        MathMethod::Atan => x.atan(),
        MathMethod::Atan2 => x.atan2(numbers.next().unwrap_or(f64::NAN)),
        MathMethod::Atanh => x.atanh(),
        MathMethod::Cbrt => x.cbrt(),
        MathMethod::Ceil => x.ceil(),
        MathMethod::Clz32 => numeric::to_uint32(x).leading_zeros() as f64,
        MathMethod::Cos => x.cos(),
        MathMethod::Cosh => x.cosh(),
        MathMethod::Exp => x.exp(),
        MathMethod::Expm1 => x.exp_m1(),
        MathMethod::Floor => x.floor(),
        MathMethod::Fround => f64::from(x as f32),
        MathMethod::F16Round => f16round(x),
        MathMethod::Imul => numeric::to_int32(x)
            .wrapping_mul(numeric::to_int32(numbers.next().unwrap_or(f64::NAN)))
            as f64,
        MathMethod::Log => x.ln(),
        MathMethod::Log1p => x.ln_1p(),
        MathMethod::Log10 => x.log10(),
        MathMethod::Log2 => x.log2(),
        MathMethod::Pow => numeric::pow(x, numbers.next().unwrap_or(f64::NAN)),
        MathMethod::Round => numeric::round(x),
        MathMethod::Sign => numeric::sign(x),
        MathMethod::Sin => x.sin(),
        MathMethod::Sinh => x.sinh(),
        MathMethod::Sqrt => x.sqrt(),
        MathMethod::Tan => x.tan(),
        MathMethod::Tanh => x.tanh(),
        MathMethod::Trunc => x.trunc(),
        MathMethod::Hypot | MathMethod::Max | MathMethod::Min => unreachable!(),
    };
    Word::from_number_purified(value)
}

#[cfg(test)]
mod tests {
    use super::{MathMethod, apply, constant, method};
    use crate::interpreter::RuntimeValue;
    use crate::values::ValueBits as Word;
    use std::fmt::Write as _;
    use std::process::Command;

    fn ordered(bits: u64) -> i64 {
        if bits >> 63 == 0 {
            bits as i64
        } else {
            (bits & !(1 << 63)).wrapping_neg() as i64
        }
    }

    fn ulp(a: u64, b: u64) -> u64 {
        ordered(a).abs_diff(ordered(b))
    }

    fn js_number(value: f64) -> String {
        if value.is_nan() {
            "NaN".to_owned()
        } else if value == f64::INFINITY {
            "Infinity".to_owned()
        } else if value == f64::NEG_INFINITY {
            "-Infinity".to_owned()
        } else if value == 0.0 && value.is_sign_negative() {
            "-0".to_owned()
        } else {
            format!("{value:?}")
        }
    }

    fn run_native(script: &str) -> String {
        let jsc =
            std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the pinned jsc shell");
        // Each call writes its own script so parallel tests never collide.
        let path = std::env::temp_dir().join(format!(
            "jsc-rs-math-{}-{}.js",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::write(&path, script).expect("write math script");
        // Always go through the bounded wrapper; NATIVE_JSC names it.
        let output = Command::new(&jsc)
            .arg(&path)
            .output()
            .expect("run native jsc");
        let _ = std::fs::remove_file(&path);
        assert!(
            output.status.success() && output.stderr.is_empty(),
            "native jsc failed: {:?} {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    #[test]
    #[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
    fn math_accuracy_and_constants_match_native() {
        let unary = [
            "abs", "acos", "acosh", "asin", "asinh", "atan", "atanh", "cbrt", "ceil", "clz32",
            "cos", "cosh", "exp", "expm1", "floor", "fround", "f16round", "log", "log1p", "log10",
            "log2", "round", "sign", "sin", "sinh", "sqrt", "tan", "tanh", "trunc",
        ];
        let inputs: &[(&str, f64)] = &[
            ("NaN", f64::NAN),
            ("Infinity", f64::INFINITY),
            ("-Infinity", f64::NEG_INFINITY),
            ("-0", -0.0),
            ("0", 0.0),
            ("0.5", 0.5),
            ("-0.5", -0.5),
            ("1", 1.0),
            ("-1", -1.0),
            ("2", 2.0),
            ("-2", -2.0),
            ("1e-300", 1e-300),
            ("1e300", 1e300),
            ("123.456", 123.456),
            ("-123.456", -123.456),
            ("2^-25", 2.0f64.powi(-25)),
            ("2^-24", 2.0f64.powi(-24)),
            ("65520", 65520.0),
            ("-65520", -65520.0),
            ("1e10", 1e10),
        ];

        let mut script = String::from(
            "const f=new Float64Array(1),b=new BigUint64Array(f.buffer);\
             function bits(x){if(Number.isNaN(x))return 'nan';f[0]=x;return b[0].toString(16)}\n",
        );
        for method_name in unary {
            for (label, _) in inputs {
                let expression = match *label {
                    "-0" => "-0".to_owned(),
                    "2^-25" => "2**-25".to_owned(),
                    "2^-24" => "2**-24".to_owned(),
                    _ => label.to_string(),
                };
                let _ = writeln!(
                    script,
                    "print('{}|{}|'+bits(Math.{}({})));",
                    method_name, label, method_name, expression
                );
            }
        }
        for (name, _) in [
            ("E", 0.0),
            ("LN2", 0.0),
            ("LN10", 0.0),
            ("LOG2E", 0.0),
            ("LOG10E", 0.0),
            ("PI", 0.0),
            ("SQRT1_2", 0.0),
            ("SQRT2", 0.0),
        ] {
            let _ = writeln!(script, "print('constant|{name}|'+bits(Math.{name}));");
        }
        for method_name in ["atan2", "hypot", "imul", "max", "min", "pow"] {
            for first in inputs {
                for second in inputs {
                    let _ = writeln!(
                        script,
                        "print('{}|{}|{}|'+bits(Math.{}({},{})));",
                        method_name,
                        first.0,
                        second.0,
                        method_name,
                        js_number(first.1),
                        js_number(second.1)
                    );
                }
            }
        }

        let native = run_native(&script);
        let mut max_ulp = 0u64;
        let mut mismatches = Vec::new();
        for line in native.lines() {
            let fields: Vec<&str> = line.split('|').collect();
            let expected_nan = fields.last() == Some(&"nan");
            let expected_bits = if expected_nan {
                f64::NAN.to_bits()
            } else {
                u64::from_str_radix(fields.last().unwrap(), 16).unwrap()
            };
            let bits = match fields[0] {
                "constant" => constant(fields[1]).unwrap().to_bits(),
                name => {
                    let method = method(name).unwrap();
                    let mut args = Vec::new();
                    for label in &fields[1..fields.len() - 1] {
                        let value = inputs
                            .iter()
                            .find(|(input, _)| *input == *label)
                            .map(|(_, value)| *value)
                            .unwrap_or_else(|| label.parse().unwrap());
                        args.push(RuntimeValue::Scalar(Word::from_number_purified(value)));
                    }
                    apply(method, &args).as_number().unwrap().to_bits()
                }
            };
            let actual_nan = f64::from_bits(bits).is_nan();
            if expected_nan || actual_nan {
                if expected_nan != actual_nan {
                    mismatches.push((line.to_owned(), bits, expected_bits, u64::MAX));
                }
                continue;
            }
            let difference = ulp(bits, expected_bits);
            max_ulp = max_ulp.max(difference);
            if difference != 0 {
                mismatches.push((line.to_owned(), bits, expected_bits, difference));
            }
        }
        eprintln!("max math ULP difference: {max_ulp}");
        for (line, actual, expected, difference) in mismatches.iter().take(20) {
            eprintln!("{line}: rust={actual:016x} native={expected:016x} ulp={difference}");
        }
        assert!(
            max_ulp <= 2,
            "math results differ from native by up to {max_ulp} ULPs; first mismatches: {mismatches:?}"
        );
    }

    #[test]
    fn hypot_argument_count_special_cases() {
        let h = |args: &[f64]| {
            apply(
                MathMethod::Hypot,
                &args
                    .iter()
                    .map(|&v| RuntimeValue::Scalar(Word::from_number_purified(v)))
                    .collect::<Vec<_>>(),
            )
            .as_number()
            .unwrap()
        };
        // 0 args: +0. 1 arg: absolute value, signed zero preserved.
        assert_eq!(h(&[]).to_bits(), 0.0f64.to_bits());
        assert_eq!(h(&[-0.0]).to_bits(), 0.0f64.to_bits());
        assert_eq!(h(&[-5.0]), 5.0);
        assert_eq!(h(&[f64::NEG_INFINITY]), f64::INFINITY);
        assert!(h(&[f64::NAN]).is_nan());
        // 2 args: an infinity wins over NaN; otherwise libm hypot.
        assert_eq!(h(&[f64::INFINITY, f64::NAN]), f64::INFINITY);
        assert_eq!(h(&[f64::NEG_INFINITY, f64::NAN]), f64::INFINITY);
        assert!(h(&[f64::NAN, 3.0]).is_nan());
        assert_eq!(h(&[3.0, 4.0]), 5.0);
        // 3 args: infinity wins over NaN, NaN propagates, no spurious
        // overflow or underflow.
        assert_eq!(h(&[f64::INFINITY, f64::NAN, 1.0]), f64::INFINITY);
        assert!(h(&[3.0, 4.0, f64::NAN]).is_nan());
        assert_eq!(
            h(&[3.0, 4.0, 5.0]).to_bits(),
            (3.0f64 * 3.0 + 4.0 * 4.0 + 5.0 * 5.0).sqrt().to_bits()
        );
        // 3 * 1e308 overflows in binary64 but not here: the scaled sum gives
        // sqrt(3) * 1e308 (pinned native: 7feed4df0150215a).
        assert_eq!(h(&[1e308, 1e308, 1e308]).to_bits(), 0x7feed4df0150215a);
        assert_eq!(h(&[1e-320, 1e-320, 1e-320]).to_bits(), 0x0db2);
        // 3 * 5e-324 rounds to 2 * 5e-324 (the subnormal 2), as natively.
        assert_eq!(h(&[5e-324, 5e-324, 5e-324]).to_bits(), 2u64);
        // Similar-magnitude triples scale by the true max first, matching
        // pinned native `std::hypot(x, y, z)` bit-for-bit.
        assert_eq!(h(&[1.1, 1.3, 1.7]).to_bits(), 0x4003_3ffb_be91_8ca2);
        assert_eq!(h(&[1.7, 1.3, 1.1]).to_bits(), 0x4003_3ffb_be91_8ca3);
        assert_eq!(h(&[1e-320, 2e-320, 3e-320]).to_bits(), 0x1d95);
        assert_eq!(h(&[5e-324, 1e-323, 1.5e-323]).to_bits(), 4u64);
        // Overflow threshold near f64::MAX / sqrt(3) (adjacent binary64 ULPs).
        assert_eq!(
            h(&[1.0378986153331002e308; 3]).to_bits(),
            f64::MAX.to_bits()
        );
        assert_eq!(
            h(&[1.0378986153331004e308; 3]).to_bits(),
            f64::INFINITY.to_bits()
        );
        // 4+ args: JavaScriptCore's running-max fma scaled sum; same flag rules.
        assert_eq!(h(&[f64::INFINITY, f64::NAN, 1.0, 2.0]), f64::INFINITY);
        assert!(h(&[1.0, 2.0, 3.0, f64::NAN]).is_nan());
        assert_eq!(h(&[1.0, 2.0, 2.0, 4.0]), 5.0);
        assert_eq!(h(&[0.0, -0.0, -0.0, 0.0]).to_bits(), 0.0f64.to_bits());
        assert_eq!(h(&[-0.0, -0.0]).to_bits(), 0.0f64.to_bits());
        assert_eq!(h(&[-0.0, -0.0, -0.0]).to_bits(), 0.0f64.to_bits());
        assert_eq!(
            h(&[1e308, 1e308, 1e308, 1e308]).to_bits(),
            f64::INFINITY.to_bits()
        );
        assert_eq!(
            h(&[1e-308, 1e-308, 1e-308, 1e308]).to_bits(),
            1e308_f64.to_bits()
        );
        assert_eq!(
            h(&[1e308, 1e-308, 1e-308, 1e-308]).to_bits(),
            1e308_f64.to_bits()
        );
        assert_eq!(h(&[5e-324; 4]).to_bits(), 2u64);
        assert_eq!(h(&[1.0; 100]), 10.0);
        // 5 * 1e-300 squares to a subnormal; the scaled sum keeps it exact.
        let five = h(&[1e-300; 5]);
        assert!(five > 2.236e-300 && five < 2.237e-300, "{five:e}");
    }

    /// Bounded differential test of `Math.hypot` against the pinned native
    /// jsc: fixed edge cases plus 4096 pseudo-random calls with 0..6 arguments,
    /// compared bit-for-bit. Runs through the bounded wrapper only.
    #[test]
    #[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
    fn hypot_matches_native_on_edges_and_random() {
        let script = r#"
            function bits(x){
                if (Number.isNaN(x)) return "nan";
                const f = new Float64Array(1), b = new BigUint64Array(f.buffer);
                if (x === Infinity) return "7ff0000000000000";
                if (x === -Infinity) return "fff0000000000000";
                if (x === 0) return 1/x < 0 ? "8000000000000000" : "0";
                f[0] = x; return b[0].toString(16);
            }
            function H0(){return Math.hypot();}
            function H1(a){return Math.hypot(a);}
            function H2(a,b){return Math.hypot(a,b);}
            function H3(a,b,c){return Math.hypot(a,b,c);}
            function H4(a,b,c,d){return Math.hypot(a,b,c,d);}
            function H5(a,b,c,d,e){return Math.hypot(a,b,c,d,e);}
            function H6(a,b,c,d,e,g){return Math.hypot(a,b,c,d,e,g);}
            const edge = [
                [], [-0], [NaN], [Infinity], [-Infinity], [-5],
                [Infinity, NaN], [NaN, Infinity], [NaN, 3], [-Infinity, NaN], [3, 4],
                [Infinity, NaN, 1], [NaN, Infinity, 1], [3, 4, NaN], [-Infinity, 0, 0],
                [3, 4, 5], [1, 1, 1], [1e154, 1e154, 1e154], [1e155, 1e155, 1e155],
                [1e308, 1e308], [1e308, 1e308, 1e308], [1e-320, 1e-320], [5e-324, 5e-324],
                [1e308, 1e-308], [1e308, 1e308, 1e-308], [1e-300, 2e-300, 3e-300],
                [-0, -0], [-0, -0, -0], [0, 0, 0], [1, 2, 2], [1, 2, 2, 4],
                [1e308, 1, 1, 1, 1], [1, 1, 1, 1, 1e308], [65536, 65536, 65536, 65536],
                [1e100, 2e100, 3e100, 4e100, 5e100], [1e-200, 1e-200, 1e-200, 1e-200, 1e-200],
                [Infinity, NaN, 1, 2], [NaN, 1, Infinity, 2], [1, 2, 3, NaN], [1, NaN, 2, Infinity, 3],
                [1.1, 1.3, 1.7], [1.7, 1.3, 1.1], [1.1, 1.3, 1.7, 1.9], [1.9, 1.7, 1.3, 1.1],
                [1e-320, 2e-320, 3e-320], [5e-324, 1e-323, 1.5e-323],
                [1.0378986153331002e308, 1.0378986153331002e308, 1.0378986153331002e308],
                [1.0378986153331004e308, 1.0378986153331004e308, 1.0378986153331004e308],
            ];
            for (const c of edge) {
                let r;
                if (c.length === 0) r = H0();
                else if (c.length === 1) r = H1(c[0]);
                else if (c.length === 2) r = H2(c[0], c[1]);
                else if (c.length === 3) r = H3(c[0], c[1], c[2]);
                else if (c.length === 4) r = H4(c[0], c[1], c[2], c[3]);
                else if (c.length === 5) r = H5(c[0], c[1], c[2], c[3], c[4]);
                else r = H6(c[0], c[1], c[2], c[3], c[4], c[5]);
                print(bits(r));
            }
            let seed = 987654321;
            function next() { seed = (Math.imul(1664525, seed) + 1013904223) >>> 0; return seed; }
            function r() { return next() / 4294967296; }
            for (let i = 0; i < 4096; i++) {
                const n = next() % 7;
                const args = [];
                for (let j = 0; j < n; j++) {
                    const pick = next() % 8;
                    let v;
                    if (pick === 0) v = (r() * 2 - 1) * Math.pow(2, (next() % 300) - 150);
                    else if (pick === 1) { const f = new Float64Array(1), b = new BigUint64Array(f.buffer); b[0] = BigInt(next()) << 32n | BigInt(next()); v = f[0]; }
                    else if (pick === 2) v = [0, -0, NaN, Infinity, -Infinity][next() % 5];
                    else if (pick === 3) v = Math.round(r() * 1e6) - 5e5;
                    else if (pick === 4) v = r() * 1e-300;
                    else if (pick === 5) v = r() * 1e300;
                    else if (pick === 6) { const e = Math.min(300, (next() % 2048) - 1024); v = (next() % 2 ? -1 : 1) * Math.pow(2, e); }
                    else v = (r() * 2 - 1) * 1e308;
                    args.push(v);
                }
                let out;
                if (n === 0) out = H0();
                else if (n === 1) out = H1(args[0]);
                else if (n === 2) out = H2(args[0], args[1]);
                else if (n === 3) out = H3(args[0], args[1], args[2]);
                else if (n === 4) out = H4(args[0], args[1], args[2], args[3]);
                else if (n === 5) out = H5(args[0], args[1], args[2], args[3], args[4]);
                else out = H6(args[0], args[1], args[2], args[3], args[4], args[5]);
                print(bits(out));
            }
            for (let i = 0; i < 512; i++) {
                const a = 0.5 + r() * 1.5;
                const b = 0.5 + r() * 1.5;
                const c = 0.5 + r() * 1.5;
                print(bits(H3(a, b, c)));
            }
        "#;
        let native = run_native(script);
        let lines: Vec<&str> = native.lines().collect();
        // 48 edge cases + 4096 general pseudo-random + 512 similar-magnitude triples.
        assert_eq!(lines.len(), 48 + 4096 + 512, "bounded line count");
        // Rebuild the same inputs in Rust.
        let mut cases: Vec<Vec<f64>> = vec![
            vec![],
            vec![-0.0],
            vec![f64::NAN],
            vec![f64::INFINITY],
            vec![f64::NEG_INFINITY],
            vec![-5.0],
            vec![f64::INFINITY, f64::NAN],
            vec![f64::NAN, f64::INFINITY],
            vec![f64::NAN, 3.0],
            vec![f64::NEG_INFINITY, f64::NAN],
            vec![3.0, 4.0],
            vec![f64::INFINITY, f64::NAN, 1.0],
            vec![f64::NAN, f64::INFINITY, 1.0],
            vec![3.0, 4.0, f64::NAN],
            vec![f64::NEG_INFINITY, 0.0, 0.0],
            vec![3.0, 4.0, 5.0],
            vec![1.0, 1.0, 1.0],
            vec![1e154, 1e154, 1e154],
            vec![1e155, 1e155, 1e155],
            vec![1e308, 1e308],
            vec![1e308, 1e308, 1e308],
            vec![1e-320, 1e-320],
            vec![5e-324, 5e-324],
            vec![1e308, 1e-308],
            vec![1e308, 1e308, 1e-308],
            vec![1e-300, 2e-300, 3e-300],
            vec![-0.0, -0.0],
            vec![-0.0, -0.0, -0.0],
            vec![0.0, 0.0, 0.0],
            vec![1.0, 2.0, 2.0],
            vec![1.0, 2.0, 2.0, 4.0],
            vec![1e308, 1.0, 1.0, 1.0, 1.0],
            vec![1.0, 1.0, 1.0, 1.0, 1e308],
            vec![65536.0; 4],
            vec![1e100, 2e100, 3e100, 4e100, 5e100],
            vec![1e-200; 5],
            vec![f64::INFINITY, f64::NAN, 1.0, 2.0],
            vec![f64::NAN, 1.0, f64::INFINITY, 2.0],
            vec![1.0, 2.0, 3.0, f64::NAN],
            vec![1.0, f64::NAN, 2.0, f64::INFINITY, 3.0],
            vec![1.1, 1.3, 1.7],
            vec![1.7, 1.3, 1.1],
            vec![1.1, 1.3, 1.7, 1.9],
            vec![1.9, 1.7, 1.3, 1.1],
            vec![1e-320, 2e-320, 3e-320],
            vec![5e-324, 1e-323, 1.5e-323],
            vec![1.0378986153331002e308; 3],
            vec![1.0378986153331004e308; 3],
        ];
        let mut seed: u32 = 987654321;
        let mut next = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            seed
        };
        let r = |next: &mut dyn FnMut() -> u32| next() as f64 / 4294967296.0;
        for _ in 0..4096 {
            let n = (next() % 7) as usize;
            let mut args = Vec::with_capacity(n);
            for _ in 0..n {
                let pick = next() % 8;
                let v = match pick {
                    0 => (r(&mut next) * 2.0 - 1.0) * 2.0f64.powi((next() % 300) as i32 - 150),
                    1 => f64::from_bits(u64::from(next()) << 32 | u64::from(next())),
                    2 => [0.0, -0.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY]
                        [(next() % 5) as usize],
                    3 => {
                        let x = r(&mut next) * 1e6 - 5e5;
                        let rounded =
                            x.abs().floor() + if x.abs().fract() >= 0.5 { 1.0 } else { 0.0 };
                        if x < 0.0 { -rounded } else { rounded }
                    }
                    4 => r(&mut next) * 1e-300,
                    5 => r(&mut next) * 1e300,
                    6 => {
                        let e = ((next() % 2048) as i32 - 1024).min(300);
                        let sign = if next() % 2 == 0 { 1.0 } else { -1.0 };
                        sign * 2.0f64.powi(e)
                    }
                    _ => (r(&mut next) * 2.0 - 1.0) * 1e308,
                };
                args.push(v);
            }
            cases.push(args);
        }
        for _ in 0..512 {
            let a = 0.5 + r(&mut next) * 1.5;
            let b = 0.5 + r(&mut next) * 1.5;
            let c = 0.5 + r(&mut next) * 1.5;
            cases.push(vec![a, b, c]);
        }
        assert_eq!(cases.len(), lines.len());
        for (line, args) in lines.iter().zip(&cases) {
            let result = apply(
                MathMethod::Hypot,
                &args
                    .iter()
                    .map(|&v| RuntimeValue::Scalar(Word::from_number_purified(v)))
                    .collect::<Vec<_>>(),
            )
            .as_number()
            .unwrap();
            let actual = if result.is_nan() {
                "nan".to_owned()
            } else {
                format!("{:x}", result.to_bits())
            };
            assert_eq!(&actual, line, "args {args:?}");
        }
    }

    #[test]
    fn f16round_edges() {
        let f16 = |x| {
            apply(
                MathMethod::F16Round,
                &[RuntimeValue::Scalar(Word::from_number_purified(x))],
            )
        };
        for (input, expected) in [
            (f64::NAN, f64::NAN),
            (f64::INFINITY, f64::INFINITY),
            (f64::NEG_INFINITY, f64::NEG_INFINITY),
            (-0.0, -0.0),
            (0.0, 0.0),
            (1.1, 1.099609375),
            (65504.0, 65504.0),
            (65519.999999, 65504.0),
            (65520.0, f64::INFINITY),
            (-65520.0, f64::NEG_INFINITY),
            (2.0f64.powi(-25), 0.0),
            (2.0f64.powi(-25) + 2.0f64.powi(-60), 2.0f64.powi(-24)),
            (2.0f64.powi(-25) - 2.0f64.powi(-60), 0.0),
        ] {
            let actual = f16(input);
            if expected.is_nan() {
                assert!(actual.as_number().unwrap().is_nan(), "{input}");
            } else {
                assert_eq!(
                    actual.raw(),
                    Word::from_number_purified(expected).raw(),
                    "{input}"
                );
            }
        }
    }

    #[test]
    fn f16round_ties_to_even_and_boundaries() {
        let f16 = |x: f64| {
            apply(
                MathMethod::F16Round,
                &[RuntimeValue::Scalar(Word::from_number_purified(x))],
            )
            .as_number()
            .unwrap()
        };
        let bits = |x: f64| f16(x).to_bits();
        // Subnormal ties round to the even f16 mantissa (pinned native
        // values): 2^-25 ties to +0, 3*2^-25 and 5*2^-25 tie to 2^-23 (even
        // mantissa 2), 7*2^-25 to 2^-22.
        assert_eq!(bits(2.0f64.powi(-25)), 0.0f64.to_bits());
        assert_eq!(bits(3.0 * 2.0f64.powi(-25)), (2.0f64.powi(-23)).to_bits());
        assert_eq!(bits(5.0 * 2.0f64.powi(-25)), (2.0f64.powi(-23)).to_bits());
        assert_eq!(bits(7.0 * 2.0f64.powi(-25)), (2.0f64.powi(-22)).to_bits());
        // Signed zero keeps its sign through a tie.
        assert_eq!(bits(-2.0f64.powi(-25)), (-0.0f64).to_bits());
        // Normal ties (pinned native values): 1 + 2^-11 ties between 1 and
        // 1 + 2^-10 and rounds to 1; 1 + 3*2^-11 ties between 1 + 2^-10 and
        // 1 + 2^-9 and rounds up to 1 + 2^-9.
        assert_eq!(bits(1.0 + 2.0f64.powi(-11)), 1.0f64.to_bits());
        assert_eq!(
            bits(1.0 + 3.0 * 2.0f64.powi(-11)),
            (1.0 + 2.0f64.powi(-9)).to_bits()
        );
        // Overflow boundary: the largest finite 65504 stays, exactly halfway
        // to infinity (65520) rounds to infinity, ties-even between 65504
        // and infinity at 65520 rounds up because 65504's mantissa is even.
        assert_eq!(bits(65504.0), 65504.0f64.to_bits());
        assert_eq!(bits(65520.0), f64::INFINITY.to_bits());
        assert_eq!(bits(-65520.0), f64::NEG_INFINITY.to_bits());
        assert_eq!(bits(65519.999999), 65504.0f64.to_bits());
        // The smallest normal and just below it: 2^-14 - 2^-25 is exactly
        // halfway between 2^-14 - 2^-24 and 2^-14 and ties to the even
        // mantissa, which is 2^-14 (pinned native value).
        assert_eq!(bits(2.0f64.powi(-14)), 2.0f64.powi(-14).to_bits());
        assert_eq!(
            bits(2.0f64.powi(-14) - 2.0f64.powi(-25)),
            2.0f64.powi(-14).to_bits()
        );
        // NaN stays NaN (purified), infinities pass through.
        assert!(f16(f64::NAN).is_nan());
        assert_eq!(bits(f64::INFINITY), f64::INFINITY.to_bits());
        assert_eq!(bits(f64::NEG_INFINITY), f64::NEG_INFINITY.to_bits());
    }

    /// Bounded differential test of `Math.f16round` against the pinned native
    /// jsc: boundary values, ties and pseudo-random doubles, compared
    /// bit-for-bit. Runs the native shell twice and requires identical output.
    #[test]
    #[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
    fn f16round_matches_native_on_boundaries_and_random() {
        let script = r#"
            function bits(x){
                if (Number.isNaN(x)) return "nan";
                const f = new Float64Array(1), b = new BigUint64Array(f.buffer);
                if (x === Infinity) return "7ff0000000000000";
                if (x === -Infinity) return "fff0000000000000";
                if (x === 0) return 1/x < 0 ? "8000000000000000" : "0";
                f[0] = x; return b[0].toString(16);
            }
            const P = (a, b) => Math.pow(a, b);
            const cases = [
                0, -0, 1, -1, NaN, Infinity, -Infinity, 65504, 65519.9, 65520, 65536,
                1e21, -1e21, 6.1e-5, 5.96e-8, P(2,-24), P(2,-25), 3*P(2,-25), 5*P(2,-25),
                7*P(2,-25), P(2,-25)+P(2,-26), P(2,-25)+P(2,-60), P(2,-25)-P(2,-60), P(2,-26),
                P(2,-14), P(2,-14)-P(2,-25), P(2,-14)+P(2,-25), 1+P(2,-11), 1+3*P(2,-11),
                0.5+P(2,-12), 0.1, 1/3, 2/3, 1.1, 1.499023437499999, 1024*P(2,-24),
                -P(2,-25), -3*P(2,-25), -65520, 2.0, 3.141592653589793,
            ];
            for (const v of cases) print(bits(Math.f16round(v)));
            let seed = 1234567;
            function next() { seed = (Math.imul(1664525, seed) + 1013904223) >>> 0; return seed; }
            function r() { return next() / 4294967296; }
            for (let i = 0; i < 4096; i++) {
                let v;
                const pick = i % 7;
                if (pick === 0) v = (r() * 2 - 1) * Math.pow(2, (next() % 140) - 70);
                else if (pick === 1) { const f = new Float64Array(1), b = new BigUint64Array(f.buffer); b[0] = BigInt(next()) << 32n | BigInt(next()); v = f[0]; }
                else if (pick === 2) v = Math.round(r() * 131072) - 65536;
                else if (pick === 3) v = r() * 1e-7;
                else if (pick === 4) { const lo = next() & 0x7ff; v = Math.pow(2, (lo % 31) - 15) + (next() % 1024) * Math.pow(2, (lo % 31) - 25); if (next() & 1) v = -v; }
                else if (pick === 5) v = (next() % 3 === 0 ? 1 : -1) * [65504, 65519.9, 65520, 65535.99, 6.1e-5, 5.96e-8, P(2,-25), P(2,-24), P(2,-26)][next() % 9];
                else v = (r() * 2 - 1) * 65535;
                print(bits(Math.f16round(v)));
            }
        "#;
        let native = run_native(script);
        let lines: Vec<&str> = native.lines().collect();
        // 41 boundary cases plus 4096 bounded pseudo-random ones.
        assert_eq!(lines.len(), 41 + 4096, "bounded line count");
        // Rebuild the same inputs in Rust and compare bit patterns.
        let p = |a: f64, b: i32| a.powi(b);
        let mut inputs: Vec<f64> = vec![
            0.0,
            -0.0,
            1.0,
            -1.0,
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            65504.0,
            65519.9,
            65520.0,
            65536.0,
            1e21,
            -1e21,
            6.1e-5,
            5.96e-8,
            p(2.0, -24),
            p(2.0, -25),
            3.0 * p(2.0, -25),
            5.0 * p(2.0, -25),
            7.0 * p(2.0, -25),
            p(2.0, -25) + p(2.0, -26),
            p(2.0, -25) + p(2.0, -60),
            p(2.0, -25) - p(2.0, -60),
            p(2.0, -26),
            p(2.0, -14),
            p(2.0, -14) - p(2.0, -25),
            p(2.0, -14) + p(2.0, -25),
            1.0 + p(2.0, -11),
            1.0 + 3.0 * p(2.0, -11),
            0.5 + p(2.0, -12),
            0.1,
            1.0 / 3.0,
            2.0 / 3.0,
            1.1,
            1.499023437499999,
            1024.0 * p(2.0, -24),
            -p(2.0, -25),
            -3.0 * p(2.0, -25),
            -65520.0,
            2.0,
            std::f64::consts::PI,
        ];
        let mut seed: u32 = 1234567;
        let mut next = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            seed
        };
        let r = |next: &mut dyn FnMut() -> u32| next() as f64 / 4294967296.0;
        for i in 0..4096 {
            let pick = i % 7;
            let v = match pick {
                0 => (r(&mut next) * 2.0 - 1.0) * 2.0f64.powi((next() % 140) as i32 - 70),
                1 => f64::from_bits(u64::from(next()) << 32 | u64::from(next())),
                2 => {
                    // JS Math.round halves away from zero.
                    let x = r(&mut next) * 131072.0 - 65536.0;
                    let rounded = x.abs().floor() + if x.abs().fract() >= 0.5 { 1.0 } else { 0.0 };
                    if x < 0.0 { -rounded } else { rounded }
                }
                3 => r(&mut next) * 1e-7,
                4 => {
                    let lo = next() & 0x7ff;
                    let mut v = 2.0f64.powi((lo % 31) as i32 - 15)
                        + (next() % 1024) as f64 * 2.0f64.powi((lo % 31) as i32 - 25);
                    if next() & 1 != 0 {
                        v = -v;
                    }
                    v
                }
                5 => {
                    let table = [
                        65504.0,
                        65519.9,
                        65520.0,
                        65535.99,
                        6.1e-5,
                        5.96e-8,
                        p(2.0, -25),
                        p(2.0, -24),
                        p(2.0, -26),
                    ];
                    // JS: (next() % 3 === 0 ? 1 : -1) * table[next() % 9]; the
                    // sign draw and the index draw each consume one word.
                    let positive = next() % 3 == 0;
                    let index = (next() % 9) as usize;
                    if positive {
                        table[index]
                    } else {
                        -table[index]
                    }
                }
                _ => (r(&mut next) * 2.0 - 1.0) * 65535.0,
            };
            inputs.push(v);
        }
        assert_eq!(inputs.len(), lines.len());
        for (line, input) in lines.iter().zip(&inputs) {
            let result = apply(
                MathMethod::F16Round,
                &[RuntimeValue::Scalar(Word::from_number_purified(*input))],
            )
            .as_number()
            .unwrap();
            let actual = if result.is_nan() {
                "nan".to_owned()
            } else {
                format!("{:x}", result.to_bits())
            };
            assert_eq!(&actual, line, "input {input:e} ({:016x})", input.to_bits());
        }
    }
}
