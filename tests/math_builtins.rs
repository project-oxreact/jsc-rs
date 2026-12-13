// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::compiler::{RuntimeValue, Script, compile};
use jsc_rs::values::ValueBits as Word;

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

fn value(source: &str) -> RuntimeValue {
    script(source).execute_value(100_000).unwrap()
}

#[test]
fn math_constants_have_reference_values() {
    for (name, expected) in [
        ("E", 1.0_f64.exp()),
        ("LN2", 2.0_f64.ln()),
        ("LN10", 10.0_f64.ln()),
        ("LOG2E", 1.0_f64.exp().log2()),
        ("LOG10E", 1.0_f64.exp().log10()),
        ("PI", std::f64::consts::PI),
        ("SQRT1_2", 0.5_f64.sqrt()),
        ("SQRT2", 2.0_f64.sqrt()),
    ] {
        assert_eq!(
            value(&format!("Math.{name}")).to_number().to_bits(),
            expected.to_bits(),
            "{name}"
        );
    }
    assert_eq!(
        value("Math['LN2']").to_number().to_bits(),
        2.0_f64.ln().to_bits()
    );
}

#[test]
fn math_rounding_and_missing_operations() {
    assert_eq!(
        script(
            r"
            Math.fround(1.1) === 1.100000023841858 &&
                Math.f16round(1.1) === 1.099609375 &&
                Math.f16round(65504) === 65504 &&
                Math.f16round(65520) === Infinity &&
                Math.f16round(-65520) === -Infinity &&
                Object.is(Math.f16round(-0), -0) &&
                1 / Math.fround(-0) === -Infinity
            "
        )
        .execute(10_000),
        Ok(Word::TRUE)
    );

    assert_eq!(
        script(
            r"
            Math.hypot() === 0 && Math.hypot(-3) === 3 &&
                Math.hypot(3, 4) === 5 && Math.hypot(1, 2, 2) === 3 && Math.hypot(1, 2, 2, 4) === 5 &&
                Math.hypot(Infinity, NaN) === Infinity &&
                isNaN(Math.hypot(NaN, 3)) &&
                Math.cbrt(27) === 3 && Math.cbrt(-8) === -2
            "
        )
        .execute(10_000),
        Ok(Word::TRUE)
    );
}

#[test]
fn math_exp_log_trig_and_signed_edges() {
    assert_eq!(
        script(
            r"
            Math.exp(0) === 1 && Math.log(1) === 0 &&
                Math.log2(8) === 3 && Math.log10(1000) === 3 &&
                Math.expm1(0) === 0 && Math.log1p(0) === 0 &&
                Math.sin(0) === 0 && Math.cos(0) === 1 &&
                Math.tan(0) === 0 && Math.asin(0) === 0 &&
                Math.acos(1) === 0 && Math.atan(0) === 0 &&
                Math.atan2(0, -1) === Math.PI &&
                Math.sinh(0) === 0 && Math.cosh(0) === 1 &&
                Math.tanh(0) === 0 && Math.asinh(0) === 0 &&
                Math.acosh(1) === 0 && Math.atanh(0) === 0
            "
        )
        .execute(10_000),
        Ok(Word::TRUE)
    );

    assert_eq!(
        script(
            r"
            isNaN(Math.sin(NaN)) && isNaN(Math.exp(NaN)) &&
                isNaN(Math.log(-1)) && isNaN(Math.sqrt(-1)) &&
                isNaN(Math.sign(NaN)) &&
                1 / Math.sign(-0) === -Infinity &&
                1 / Math.trunc(-0.5) === -Infinity &&
                Math.atan2(0, 0) === 0 && Math.atan2(-0, -1) === -Math.PI
            "
        )
        .execute(10_000),
        Ok(Word::TRUE)
    );
}

#[test]
fn math_is_shadowable() {
    assert_eq!(
        value("var Math = {PI: 3, abs: 'local'}; Math.PI + ':' + Math.abs")
            .as_utf16()
            .unwrap(),
        "3:local".encode_utf16().collect::<Vec<_>>()
    );
}

#[test]
fn random_evaluates_arguments_without_coercing_them() {
    assert_eq!(
        script(
            "let n=0, ok=true;
            for(let i=0;i<256;i++){
                let x=Math.random(++n,Symbol(),1n);
                if(!(x>=0 && x<1 && Number.isInteger(x*9007199254740992))) ok=false;
            }
            ok && n===256"
        )
        .execute(100_000),
        Ok(Word::TRUE)
    );
    assert_eq!(
        value("function draw(Math){return Math.random()} draw({random(){return 42}})").to_number(),
        42.0
    );
}
