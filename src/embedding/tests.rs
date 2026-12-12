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
        assert_eq!(evaluate(&source(text), 100), Ok(expected), "{text}");
    }
    let input = source("let x = ;");
    assert_eq!(check_syntax(&input), Err(Failure::Syntax));
    assert_eq!(evaluate(&input, 100), Err(Failure::Syntax));
    assert_eq!(evaluate(&source("missing"), 100), Err(Failure::Binding));
}

#[test]
fn checking_never_executes_or_requires_scalar_lowering() {
    let infinite = source("while(true) {}");
    assert_eq!(check_syntax(&infinite), Ok(()));
    assert_eq!(evaluate(&infinite, 64), Err(Failure::Execution));
    for text in [
        "({a:1})",
        "'hello'",
        "1n",
        "[1]",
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
        let v = Value::scalar(evaluate(&source(text), 100).unwrap()).unwrap();
        assert_eq!(v.number().to_bits(), expected.to_bits(), "{text}");
        assert_eq!(v.truthy(), truthy, "{text}");
    }
    for word in [ValueBits::UNDEFINED, ValueBits::nan()] {
        let value = Value::scalar(word).unwrap();
        assert!(value.number().is_nan());
        assert!(!value.truthy());
    }
    for word in [
        ValueBits::EMPTY,
        ValueBits::DELETED,
        ValueBits::from_raw(0x1000),
    ] {
        assert_eq!(Value::scalar(word), None);
    }
}

#[test]
fn custom_global_classes_are_rejected_without_inspection() {
    let mut marker = 0_u8;
    assert!(JSGlobalContextCreate(std::ptr::from_mut(&mut marker).cast()).is_null());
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
            .args(["src/embedding/client.c", "-L"])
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
    assert_eq!(reference.lines().count(), 300);
    assert_eq!(actual.lines().count(), reference.lines().count());
    for (index, (rust, native)) in actual.lines().zip(reference.lines()).enumerate() {
        assert_eq!(rust, native, "case {index}");
    }
}
