// SPDX-License-Identifier: BSD-3-Clause

use super::*;

fn source(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

#[test]
fn distinguishes_completion_from_failure() {
    for (text, expected) in [
        ("", ValueBits::UNDEFINED),
        ("let x = 1;", ValueBits::UNDEFINED),
        ("null", ValueBits::NULL),
        ("true && false", ValueBits::FALSE),
        ("3 < 4", ValueBits::TRUE),
        ("let x = 2; x * 21", ValueBits::from_i32(42)),
    ] {
        assert_eq!(
            evaluate(&source(text), 100),
            Ok(Completion::Normal(expected.into())),
            "{text}"
        );
    }
    let input = source("let x = ;");
    assert_eq!(check_syntax(&input), Err(Failure::Syntax));
    assert_eq!(evaluate(&input, 100), Err(Failure::Syntax));
    assert_eq!(evaluate(&source("missing"), 100), Err(Failure::Binding));
}

#[test]
fn checking_never_executes_or_requires_lowering() {
    let infinite = source("while(true) {}");
    assert_eq!(check_syntax(&infinite), Ok(()));
    assert_eq!(evaluate(&infinite, 64), Err(Failure::Execution));
    for text in [
        "1n",
        "print(1)",
        "function f(){} noInline(f)",
        r"pr\u0069nt(1)",
    ] {
        assert_eq!(check_syntax(&source(text)), Ok(()), "{text}");
        assert_eq!(
            evaluate(&source(text), 100),
            Err(Failure::Unsupported),
            "{text}"
        );
    }
}

#[test]
fn conversions_preserve_negative_zero_and_reject_non_scalars() {
    for (text, expected, truthy) in [
        ("-0", -0.0_f64, false),
        ("null", 0.0, false),
        ("false", 0.0, false),
        ("true", 1.0, true),
        ("Infinity", f64::INFINITY, true),
        ("-0.125", -0.125, true),
    ] {
        let Completion::Normal(RuntimeValue::Scalar(word)) = evaluate(&source(text), 100).unwrap()
        else {
            panic!("expected a scalar result for {text}");
        };
        let v = Value::scalar(word).unwrap();
        assert_eq!(v.number().unwrap().to_bits(), expected.to_bits(), "{text}");
        assert_eq!(v.truthy(), truthy, "{text}");
    }
    for word in [ValueBits::UNDEFINED, ValueBits::nan()] {
        let value = Value::scalar(word).unwrap();
        assert!(value.number().unwrap().is_nan());
        assert!(!value.truthy());
    }
    for word in [
        ValueBits::EMPTY,
        ValueBits::DELETED,
        ValueBits::from_raw(0x1000),
    ] {
        assert!(Value::scalar(word).is_none());
    }
}

#[test]
fn thrown_scalars_keep_their_type_and_payload() {
    let id = OpaqueJSContext::create().unwrap();
    let ctx = OpaqueJSContext::lookup(id).unwrap();
    for (expr, expected) in [
        ("null", ValueBits::NULL),
        ("undefined", ValueBits::UNDEFINED),
        ("false", ValueBits::FALSE),
        ("true", ValueBits::TRUE),
        ("-0", ValueBits::from_number_purified(-0.0)),
        ("-123.5", ValueBits::from_number_purified(-123.5)),
        ("6 * 7", ValueBits::from_i32(42)),
        ("Infinity", ValueBits::from_number_purified(f64::INFINITY)),
    ] {
        let input = source(&format!("function fail() {{throw {expr}}} fail()"));
        let Completion::Thrown(value) = evaluate(&input, 100).unwrap() else {
            panic!("expected an uncaught throw for {expr}");
        };
        let token = ctx.store_result(value).unwrap();
        assert_ne!(token, 0);
        assert_eq!(token, expected.raw() as usize, "{expr}");
        assert_eq!(
            ctx.decode(token).unwrap().ty(),
            Value::scalar(expected).unwrap().ty()
        );
    }
    assert_eq!(
        ctx.store_result(ValueBits::EMPTY.into()),
        Err(Failure::Unsupported)
    );
    assert_eq!(
        ctx.store_result(ValueBits::from_raw(0x1000).into()),
        Err(Failure::Unsupported)
    );
    OpaqueJSContext::release(id);
}

#[test]
fn string_completions_keep_the_engine_buffer_until_context_release() {
    let id = OpaqueJSContext::create().unwrap();
    let ctx = OpaqueJSContext::lookup(id).unwrap();
    let expected = [0xd800, 0, 0xd83d, 0xde00, 0xdfff];
    let mut buffers = Vec::new();
    for (text, thrown) in [
        (r"'\ud800' + '\0\u{1f600}\udfff'", false),
        (
            r"function fail(s){throw s + '\udfff'} fail('\ud800\0\u{1f600}')",
            true,
        ),
        (
            r"try {throw '\ud800\0'} catch (e) {e + '\u{1f600}\udfff'}",
            false,
        ),
        (
            r"try {throw '\ud800\0'} catch (e) {throw e + '\u{1f600}\udfff'}",
            true,
        ),
    ] {
        let completion = evaluate(&source(text), 100).unwrap();
        let value = match (completion, thrown) {
            (Completion::Normal(v), false) | (Completion::Thrown(v), true) => v,
            _ => panic!("wrong completion for {text}"),
        };
        let RuntimeValue::String(units) = &value else {
            panic!("expected a string")
        };
        let weak = Arc::downgrade(units);
        let token = ctx.store_result(value).unwrap();
        let Some(Value::String(stored)) = ctx.decode(token) else {
            panic!("missing string")
        };
        assert!(Arc::ptr_eq(&weak.upgrade().unwrap(), &stored));
        assert_eq!(&*stored, &expected);
        buffers.push(weak);
    }
    drop(ctx);
    assert!(buffers.iter().all(|s| s.upgrade().is_some()));
    OpaqueJSContext::release(id);
    assert!(buffers.iter().all(|s| s.upgrade().is_none()));
}

#[test]
fn a_date_result_is_refused_rather_than_snapshotted_as_a_plain_object() {
    let id = OpaqueJSContext::create().unwrap();
    let ctx = OpaqueJSContext::lookup(id).unwrap();
    for text in ["new Date(0)", "({when: new Date(0)})", "[1, new Date(NaN)]"] {
        let Completion::Normal(value) = evaluate(&source(text), 1000).unwrap() else {
            panic!("{text} threw");
        };
        assert_eq!(ctx.store_result(value), Err(Failure::Unsupported), "{text}");
    }
    let Completion::Normal(plain) = evaluate(&source("({when: 0})"), 1000).unwrap() else {
        panic!("threw");
    };
    assert!(ctx.store_result(plain).is_ok());
    drop(ctx);
    OpaqueJSContext::release(id);
}

#[test]
fn custom_global_classes_are_rejected_without_inspection() {
    let mut marker = 0_u8;
    assert!(JSGlobalContextCreate(std::ptr::from_mut(&mut marker).cast()).is_null());
}

#[test]
fn strings_compare_as_code_units_and_coerce_only_when_needed() {
    let text = |s: &str| Value::String(source(s).into());
    let one = text("1");
    let hex = text("\u{feff}0x1");
    assert!(one.strict_equal(&text("1")));
    assert!(!one.strict_equal(&Value::Number(1.0)));
    assert!(!one.equal(&hex).unwrap());
    assert!(hex.equal(&Value::Boolean(true)).unwrap());
    assert!(Value::Boolean(false).equal(&text("")).unwrap());
    assert!(!Value::Null.equal(&text("")).unwrap());
    assert!(Value::Null.equal(&Value::Undefined).unwrap());
    assert!(!text("é").strict_equal(&text("e\u{301}")));
    assert!(!text("1\0").equal(&Value::Number(1.0)).unwrap());
    let units = [0, 0xd800, 0x31, 0xdc00];
    let malformed = Value::String(Arc::from(units));
    assert_eq!(malformed.text().unwrap().as_ref(), units);
    assert!(malformed.truthy());
    assert!(malformed.number().unwrap().is_nan());
}

#[test]
fn symbols_have_identity_and_cannot_be_coerced_to_numbers_or_strings() {
    let symbol = || Value::Symbol(Arc::new(Some(source("name").into())));
    let a = symbol();
    assert!(a.strict_equal(&a.clone()));
    assert!(!a.equal(&symbol()).unwrap());
    assert!(!a.equal(&Value::Boolean(true)).unwrap());
    assert!(a.truthy());
    assert!(a.number().is_err());
    assert!(a.text().is_err());
}

#[test]
fn predicates_require_issued_handles_and_preserve_numeric_semantics() {
    let id = OpaqueJSContext::create().unwrap();
    let ctx = std::ptr::without_provenance(id);
    let unissued = std::ptr::without_provenance(ValueBits::from_i32(7).raw() as usize);
    assert!(!JSValueIsNumber(ctx, unissued));
    assert!(!JSValueIsUndefined(ctx, unissued));
    assert!(!JSValueIsStrictEqual(ctx, unissued, unissued));
    assert!(JSValueIsNull(ctx, std::ptr::null()));
    let seven = JSValueMakeNumber(ctx, 7.0);
    assert!(JSValueIsNumber(ctx, seven));
    assert!(JSValueIsStrictEqual(
        ctx,
        seven,
        JSValueMakeNumber(ctx, 7.0)
    ));
    let zero = JSValueMakeNumber(ctx, -0.0);
    assert!(JSValueIsStrictEqual(ctx, zero, JSValueMakeNumber(ctx, 0.0)));
    assert!(!JSValueIsStrictEqual(
        ctx,
        zero,
        JSValueMakeBoolean(ctx, false)
    ));
    let nan = JSValueMakeNumber(ctx, f64::from_bits(u64::MAX));
    assert!(JSValueIsNumber(ctx, nan));
    assert!(!JSValueIsStrictEqual(ctx, nan, nan));
    OpaqueJSContext::release(id);
    assert!(!JSValueIsNumber(ctx, seven));
    assert!(JSValueMakeNull(ctx).is_null());
}

#[test]
fn roots_are_counted_and_context_release_reclaims_storage() {
    let id = OpaqueJSContext::create().unwrap();
    let ctx = OpaqueJSContext::lookup(id).unwrap();
    let string: Arc<[u16]> = source("test").into();
    let weak = Arc::downgrade(&string);
    let cell = ctx.allocate(Value::String(string)).unwrap();
    let number = ctx.immediate(ValueBits::from_i32(123)).unwrap();
    assert_eq!(ctx.protect(number, true), Some(0));
    assert_eq!(ctx.protect(cell, true), Some(1));
    assert_eq!(ctx.protect(cell, true), Some(2));
    assert_eq!(ctx.protect(cell, false), Some(1));
    assert_eq!(ctx.protect(cell, false), Some(0));
    assert_eq!(ctx.protect(cell, false), None);
    assert_eq!(ctx.protect(cell, true), Some(1));

    assert_eq!(OpaqueJSContext::retain(id), Some(id));
    OpaqueJSContext::release(id);
    assert!(OpaqueJSContext::lookup(id).is_some());
    OpaqueJSContext::release(id);
    assert!(OpaqueJSContext::lookup(id).is_none());
    // In-flight operations still own the context until their last Arc drops.
    assert!(ctx.decode(cell).is_some());
    drop(ctx);
    assert!(weak.upgrade().is_none());
    assert!(OpaqueJSContext::retain(id).is_none());

    let next = OpaqueJSContext::create().unwrap();
    let other = OpaqueJSContext::lookup(next).unwrap();
    assert_ne!(id, next);
    assert!(other.decode(cell).is_none());
    assert!(other.decode(number).is_none());
    assert!(other.protect(cell, true).is_none());
    OpaqueJSContext::release(next);
}

// Run with WEBKIT_RELEASE set and cargo test embedding::tests::native_client -- --ignored.
#[test]
#[ignore = "requires WEBKIT_RELEASE headers and libJavaScriptCore, cc and timeout"]
fn native_client() {
    use std::path::{Path, PathBuf};
    use std::process::Command;

    let native = PathBuf::from(std::env::var_os("WEBKIT_RELEASE").expect("set WEBKIT_RELEASE"));
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/embedding-test");
    let built = Command::new("timeout")
        .arg("120s")
        .arg(env!("CARGO"))
        .args([
            "rustc",
            "--lib",
            "--release",
            "--crate-type=cdylib",
            "--target-dir",
        ])
        .arg(&target)
        .status()
        .unwrap();
    assert!(built.success(), "cdylib build failed: {built}");

    // Keep implementations in different processes to prevent accidental
    // symbol interposition or sharing of incompatible context allocations.
    let run = |dir: &Path, library: &str| {
        let binary = target.join(format!("client-{library}"));
        let mut cc = Command::new("timeout");
        cc.args(["30s", "cc", "-std=c11", "-Wall", "-Wextra", "-Werror"]);
        if library == "jsc_rs" {
            cc.arg("-DRUST_SUBSET");
        }
        let compiled = cc
            .arg("-I")
            .arg(native.join("JavaScriptCore/Headers"))
            .args([
                "src/embedding/client.c",
                "src/embedding/values.c",
                "src/embedding/objects.c",
                "-L",
            ])
            .arg(dir)
            .arg(format!("-l{library}"))
            .arg("-o")
            .arg(&binary)
            .status()
            .unwrap();
        assert!(compiled.success(), "C compilation failed: {compiled}");
        let output = Command::new("timeout")
            .arg("15s")
            .arg(binary)
            .env("LD_LIBRARY_PATH", dir)
            .output()
            .unwrap();
        assert!(
            output.status.success() && output.stderr.is_empty(),
            "{library}: {} {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    };

    let reference = run(&native.join("lib"), "JavaScriptCore");
    let actual = run(&target.join("release"), "jsc_rs");
    const SCRIPTS: usize = 328 + 2 * 2048; // Return and throw every surrogate.
    const OBJECT_CASES: usize = 6;
    const WRITE_CASES: usize = 8 * 2 + 2 + 3 + 3;
    const NAME_CASES: usize = 10 + 4;
    // Eight JSON texts, raw UTF-16, four wrappers and eight scripts at four indents.
    const JSON_CASES: usize = (8 + 1 + 4 + 8) * 4;
    const INVALID_JSON: usize = 3;
    const VALUES: usize = 62;
    assert_eq!(
        reference
            .lines()
            .filter(|s| s.starts_with("syntax="))
            .count(),
        SCRIPTS
    );
    assert_eq!(
        reference
            .lines()
            .filter(|s| s.starts_with("invalid json "))
            .count(),
        INVALID_JSON
    );
    assert_eq!(
        reference.lines().filter(|s| s.starts_with("type=")).count(),
        VALUES
    );
    assert_eq!(
        reference
            .lines()
            .filter(|s| s.starts_with("objects "))
            .count(),
        OBJECT_CASES
    );
    assert_eq!(
        reference.lines().filter(|s| s.starts_with("json ")).count(),
        JSON_CASES
    );
    assert_eq!(
        reference
            .lines()
            .filter(|s| s.starts_with("write "))
            .count(),
        WRITE_CASES
    );
    assert_eq!(
        reference
            .lines()
            .filter(|s| s.starts_with("names "))
            .count(),
        NAME_CASES
    );
    // Each value contributes a conversion row and an equality row.
    assert_eq!(
        reference.lines().count(),
        SCRIPTS + OBJECT_CASES + WRITE_CASES + NAME_CASES + JSON_CASES + INVALID_JSON + 2 * VALUES
    );
    assert_eq!(actual.lines().count(), reference.lines().count());
    for (index, (rust, native)) in actual.lines().zip(reference.lines()).enumerate() {
        assert_eq!(rust, native, "case {index}");
    }
}
