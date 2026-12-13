// SPDX-License-Identifier: BSD-3-Clause
//! Direct `Math` methods and constants.
//!
//! The unary and binary transcendental functions use the Rust standard
//! library's `f64` operations, which on Linux resolve to the same platform libm
//! as the pinned JavaScriptCore build. `hypot` follows JavaScriptCore's
//! argument-count special cases, with the scaled compensated sum for larger
//! argument lists. `fround` and `f16round` perform explicit IEEE-754 binary32
//! and binary16 rounding, including signed zero, subnormals and overflow.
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
pub(super) enum MathMethod {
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

pub(super) fn method(name: &str) -> Option<MathMethod> {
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

/// Rounds a double to IEEE-754 binary16, preserving signed zero and returning
/// the exact binary16 value widened back to `f64`.
fn f16round(value: f64) -> f64 {
    if value.is_nan() {
        return f64::NAN;
    }
    if value.is_infinite() || value == 0.0 {
        return value;
    }
    let sign = value.is_sign_negative();
    let abs = value.abs();
    let exponent = ((abs.to_bits() >> 52) & 0x7ff) as i32 - 1023;
    let quantum = if abs < 2.0_f64.powi(-14) {
        2.0_f64.powi(-24)
    } else {
        2.0_f64.powi(exponent - 10)
    };
    let rounded = (abs / quantum).round_ties_even() * quantum;
    let result = if rounded > 65504.0 {
        f64::INFINITY
    } else {
        rounded
    };
    if sign { -result } else { result }
}

pub(super) fn apply(method: MathMethod, args: &[RuntimeValue]) -> Word {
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
        let release = std::env::var_os("WEBKIT_RELEASE")
            .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
        let lib = std::path::PathBuf::from(release).join("lib");
        assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");
        let path = std::env::temp_dir().join(format!("jsc-rs-math-{}.js", std::process::id()));
        std::fs::write(&path, script).expect("write math script");
        let output = Command::new("timeout")
            .env("LD_LIBRARY_PATH", lib)
            .args(["20s"])
            .arg(&jsc)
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
}
