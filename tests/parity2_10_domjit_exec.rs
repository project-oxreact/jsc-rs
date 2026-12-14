// SPDX-License-Identifier: BSD-3-Clause
//! Agent 10 task 10-3 (Target 5): DOMJIT typed host execution and numeric kernels
//! across both `BaselineTier` and `AutoTier`, including positive and negative controls.

#![cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]

use jsc_rs::auto_tier::{AutoPolicy, AutoTier};
use jsc_rs::baseline::BaselineTier;
use jsc_rs::compiler::{Script, compile};
use jsc_rs::dfg::SpeculatedType;
use jsc_rs::domjit::{
    Call, DirectFunction, Effect, HostFunction, NumericKernel, Receiver, Revocation, Signature,
    spec,
};
use jsc_rs::interpreter::RuntimeValue;
use jsc_rs::values::ValueBits;

const BUDGET: usize = 5_000_000;

fn int32() -> SpeculatedType {
    spec::of(SpeculatedType::INT32_ONLY)
}

fn number() -> SpeculatedType {
    spec::of(SpeculatedType::BYTECODE_NUMBER)
}

fn string(text: &str) -> RuntimeValue {
    RuntimeValue::String(text.encode_utf16().collect::<Vec<_>>().into())
}

fn as_i32(value: &RuntimeValue) -> Option<i32> {
    value.as_scalar().and_then(|word| word.as_i32())
}

fn compile_js(source: &str) -> Script {
    let units: Vec<u16> = source.encode_utf16().collect();
    compile(&units).expect("compile script")
}

fn dom_add(call: &Call<'_>) -> Result<RuntimeValue, RuntimeValue> {
    let (Some(a), Some(b)) = (as_i32(&call.arguments[0]), as_i32(&call.arguments[1])) else {
        return Err(string("bad-arg"));
    };
    Ok(RuntimeValue::Scalar(ValueBits::from_number_purified(
        f64::from(a) + f64::from(b),
    )))
}

fn dom_add_checked(call: &Call<'_>) -> Result<RuntimeValue, RuntimeValue> {
    let n = |v: &RuntimeValue| v.as_scalar().and_then(|w| w.as_number());
    match call.arguments {
        [a, b, ..] => Ok(RuntimeValue::Scalar(ValueBits::from_number_purified(
            n(a).unwrap_or(f64::NAN) + n(b).unwrap_or(f64::NAN),
        ))),
        _ => Err(string("arity")),
    }
}

fn dom_sub(call: &Call<'_>) -> Result<RuntimeValue, RuntimeValue> {
    let (Some(a), Some(b)) = (as_i32(&call.arguments[0]), as_i32(&call.arguments[1])) else {
        return Err(string("bad-arg"));
    };
    Ok(RuntimeValue::Scalar(ValueBits::from_number_purified(
        f64::from(a) - f64::from(b),
    )))
}

fn dom_throw(_: &Call<'_>) -> Result<RuntimeValue, RuntimeValue> {
    Err(string("domjit-boom"))
}

fn kernel_mul_add(a: f64, b: f64) -> f64 {
    a * 2.0 + b
}

#[test]
fn auto_tier_executes_domjit_hosts_and_numeric_kernels_alongside_ftl_promotion() {
    let source = r#"
        const domAdd = globalThis.domAdd;
        const domSub = globalThis.domSub;
        const domKernel = globalThis.domKernel;
        function jsScale(x) { return ((x * 3) + 1) | 0; }
        function runHost(n) {
            var s = 0;
            for (var i = 0; i < n; ++i) {
                s = domAdd(s, domSub(i, 1));
                s = (s + domKernel(i & 7, 1)) | 0;
            }
            return s;
        }
        var h = 0;
        for (var r = 0; r < 60; ++r) {
            h = (h + runHost(10)) | 0;
        }
        var f = 0;
        for (var k = 0; k < 200; ++k) {
            f = (f + jsScale(k)) | 0;
        }
        h + f;
    "#;

    let make_hosts = || {
        let sig = Signature::new(
            Receiver::Any,
            &[int32(), int32()],
            number(),
            Effect::for_pure(),
        )
        .unwrap();
        let add_fn = HostFunction {
            name: "domAdd".to_owned(),
            length: 2,
            signature: sig,
            fast: dom_add as DirectFunction,
            slow: Some(dom_add_checked as DirectFunction),
            scalar: None,
            revocation: None,
        };
        let sub_fn = HostFunction {
            name: "domSub".to_owned(),
            length: 2,
            signature: sig,
            fast: dom_sub as DirectFunction,
            slow: None,
            scalar: None,
            revocation: None,
        };
        let kernel = NumericKernel::binary("domKernel", kernel_mul_add);
        (add_fn, sub_fn, kernel)
    };

    let script_base = compile_js(source);
    let mut base = BaselineTier::new(&script_base);
    let (a1, s1, k1) = make_hosts();
    base.install_host_function(a1);
    base.install_host_function(s1);
    base.install_numeric_kernel(k1);
    let base_val = base.execute_value(BUDGET).expect("baseline domjit");

    let script_auto = compile_js(source);
    let mut auto = AutoTier::with_policy(&script_auto, AutoPolicy::default());
    let (a2, s2, k2) = make_hosts();
    auto.install_host_function(a2);
    auto.install_host_function(s2);
    auto.install_numeric_kernel(k2);
    let auto_val = auto.execute_value(BUDGET).expect("auto domjit");

    assert_eq!(auto_val, base_val);
    assert!(
        auto.dispatch_stats().hits > 0,
        "expected warm DOMJIT dispatch cache hits: {:?}",
        auto.dispatch_stats()
    );
    assert!(
        auto.host_call_stats().direct > 0,
        "expected direct DOMJIT host calls: {:?}",
        auto.host_call_stats()
    );
    assert!(
        auto.stats().promotions >= 1 && auto.stats().ftl_entries > 0,
        "expected FTL promotion alongside DOMJIT: {:?}",
        auto.stats()
    );
}

#[test]
fn negative_control_domjit_guard_mismatch_revocation_and_throw_match_baseline() {
    let revocation = Revocation::new();
    let rev_clone = revocation.clone();

    let source = r#"
        const domAdd = globalThis.domAdd;
        const domBoom = globalThis.domBoom;
        function callAdd(a, b) { return domAdd(a, b); }
        function callBomb() { return domBoom(); }
        var sum = 0;
        for (var i = 0; i < 60; ++i) {
            sum += callAdd(i, 2);
        }
        var frac = callAdd(1.5, 2.25);
        var caught = "none";
        try {
            callBomb();
        } catch (e) {
            caught = String(e);
        }
        print(sum, frac, caught);
    "#;

    let make_hosts = |rev: Revocation| {
        let add_sig = Signature::new(
            Receiver::Any,
            &[int32(), int32()],
            number(),
            Effect::for_pure(),
        )
        .unwrap();
        let add_fn = HostFunction {
            name: "domAdd".to_owned(),
            length: 2,
            signature: add_sig,
            fast: dom_add as DirectFunction,
            slow: Some(dom_add_checked as DirectFunction),
            scalar: None,
            revocation: Some(rev),
        };
        let boom_sig = Signature::new(Receiver::Any, &[], int32(), Effect::default()).unwrap();
        let boom_fn = HostFunction {
            name: "domBoom".to_owned(),
            length: 0,
            signature: boom_sig,
            fast: dom_throw as DirectFunction,
            slow: Some(dom_throw as DirectFunction),
            scalar: None,
            revocation: None,
        };
        (add_fn, boom_fn)
    };

    let script_base = compile_js(source);
    let mut base = BaselineTier::new(&script_base);
    let (a1, b1) = make_hosts(Revocation::new());
    base.install_host_function(a1);
    base.install_host_function(b1);
    let mut base_out = String::new();
    base.execute_value_with_output(BUDGET, |args| {
        base_out.push_str(
            &args
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(" "),
        );
        base_out.push('\n');
    })
    .expect("baseline negative domjit");

    let script_auto = compile_js(source);
    let mut auto = AutoTier::new(&script_auto);
    let (a2, b2) = make_hosts(revocation);
    auto.install_host_function(a2);
    auto.install_host_function(b2);
    let mut auto_out = String::new();
    auto.execute_with_output(BUDGET, |args| {
        auto_out.push_str(
            &args
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(" "),
        );
        auto_out.push('\n');
    })
    .expect("auto negative domjit");

    assert_eq!(auto_out, base_out);
    assert!(auto_out.contains("3.75 domjit-boom"), "{auto_out}");

    // Flipping Revocation after warm DispatchCache hits MUST cause subsequent calls to fail!
    rev_clone.revoke();
    let revoked_err = auto.execute_value(BUDGET);
    assert!(
        revoked_err.is_err(),
        "revoked DOMJIT host must throw even with warm cache: {revoked_err:?}"
    );
}
