// SPDX-License-Identifier: BSD-3-Clause

use super::{OpaqueJSString, Storage};
use std::mem::MaybeUninit;

#[test]
fn invalid_utf8_and_empty_are_distinct() {
    let empty = OpaqueJSString::from_utf8(Some(b""));
    assert_eq!(empty.nullable_units(), Some(&[][..]));
    assert_eq!(empty.maximum_utf8_size(), 1);
    for bytes in [
        None,
        Some(&b"abc\xff"[..]),
        Some(b"\xed\xa0\x80"),
        Some(b"\xf0\x90"),
    ] {
        let invalid = OpaqueJSString::from_utf8(bytes);
        assert_eq!(invalid.len(), 0);
        assert!(invalid.nullable_units().is_none());
        assert!(invalid != empty);
        assert_eq!(invalid.write_utf8(&mut [MaybeUninit::uninit()]), 1);
    }
}

#[test]
fn only_complete_code_points_fit_before_the_terminator() {
    let s = OpaqueJSString::from_utf8(Some("Aé€😀".as_bytes()));
    assert_eq!(
        s.nullable_units(),
        Some(&[65, 0xe9, 0x20ac, 0xd83d, 0xde00][..])
    );
    assert_eq!(s.len(), 5);
    assert_eq!(s.maximum_utf8_size(), 16);
    let mut output = [MaybeUninit::uninit(); 16];
    for (capacity, expected) in [0, 1, 2, 2, 4, 4, 4, 7, 7, 7, 7, 11, 11]
        .into_iter()
        .enumerate()
    {
        assert_eq!(s.write_utf8(&mut output[..capacity]), expected);
    }
}

#[test]
fn embedded_nul_is_data_and_unpaired_surrogate_ends_conversion() {
    for invalid in [0xd800, 0xdbff, 0xdc00, 0xdfff] {
        let value = OpaqueJSString {
            storage: Storage::Owned(Box::new([65, 0, 66, invalid, 67])),
        };
        assert_eq!(value.len(), 5);
        assert_eq!(value.write_utf8(&mut [MaybeUninit::uninit(); 16]), 4);
    }
}

#[test]
#[ignore = "requires WebKit release headers, private headers, library, cc and timeout"]
fn native_c_api() {
    compare_client("compare", &[]);
}

#[test]
#[ignore = "requires WebKit release headers, private headers, library, cc and timeout"]
fn native_no_copy() {
    assert_eq!(compare_client("no-copy", &["--no-copy"]), 7);
}

fn compare_client(name: &str, args: &[&str]) -> usize {
    use std::path::{Path, PathBuf};
    use std::process::Command;

    let native = PathBuf::from(std::env::var_os("WEBKIT_RELEASE").expect("set WEBKIT_RELEASE"));
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/jsstring-test");
    let build = Command::new("timeout")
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
    assert!(build.success());

    // Link two separate executables so symbol interposition cannot make
    // one implementation accidentally call the other.
    let run = |dir: &Path, library: &str| {
        let binary = target.join(format!("{name}-{library}"));
        let mut cc = Command::new("timeout");
        cc.args([
            "30s", "cc", "-std=c11", "-Wall", "-Wextra", "-Werror", "-pthread",
        ]);
        if library == "jsc_rs" {
            cc.arg("-DRUST_SUBSET");
        }
        let compiled = cc
            .arg("-I")
            .arg(native.join("JavaScriptCore/Headers"))
            .arg("-I")
            .arg(native.join("JavaScriptCore/PrivateHeaders"))
            .args(["src/api_string/compare.c", "-L"])
            .arg(dir)
            .arg(format!("-l{library}"))
            .arg("-o")
            .arg(&binary)
            .status()
            .unwrap();
        assert!(compiled.success());
        let output = Command::new("timeout")
            .arg("30s")
            .arg(binary)
            .args(args)
            .env("LD_LIBRARY_PATH", dir)
            .output()
            .unwrap();
        assert!(
            output.status.success() && output.stderr.is_empty(),
            "{library} exited with {}. {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    };
    let reference = run(&native.join("lib"), "JavaScriptCore");
    let rust = run(&target.join("release"), "jsc_rs");
    let mut actual = rust.lines();
    assert!(!reference.is_empty());
    let mut count = 0;
    for (index, line) in reference.lines().enumerate() {
        assert_eq!(actual.next(), Some(line), "case {index}");
        count += 1;
    }
    assert!(actual.next().is_none());
    count
}
