// SPDX-License-Identifier: BSD-3-Clause
//! The `0xfd` instructions on operands: every lane operation, the vector loads
//! and stores, their traps and the rejected encodings.
//!
//! The golden file is the pinned native shell's output with `--useJIT=0`: its
//! optimizing tiers give other results for some relaxed instructions, which
//! the specification leaves to the implementation.
//!
//! ```text
//! NATIVE_JSC=<path to jsc> cargo test --test parity2_09_simd -- --include-ignored
//! ```

use jsc_rs::compiler::{Script, compile};
use jsc_rs::wasm_exec::{CallError, Instance, Trap, Value};

const CORPUS: &str = include_str!("parity2_09_simd/corpus.js");
const GOLDEN: &str = include_str!("parity2_09_simd/corpus.golden");

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

#[test]
fn every_instruction_trap_and_rejection_prints_what_the_native_shell_printed() {
    let mut out = Vec::new();
    script(CORPUS)
        .execute_value_with_output(4_000_000_000, |args| {
            let words: Vec<_> = args.iter().map(ToString::to_string).collect();
            out.push(words.join(" "));
        })
        .unwrap();
    for (got, want) in out.iter().zip(GOLDEN.lines()) {
        assert_eq!(got, want);
    }
    assert_eq!(out.len(), GOLDEN.lines().count());
}

#[test]
#[ignore = "requires NATIVE_JSC"]
fn native_corpus() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    let corpus = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/parity2_09_simd/corpus.js"
    );
    let output = std::process::Command::new(native)
        .args(["--useJIT=0", corpus])
        .output()
        .expect("run the native shell");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8_lossy(&output.stdout), GOLDEN);
}

/// `(i32) -> i32` over one page. `run` adds a splat of its argument to the
/// vector at 0, stores it back and returns lane 2; `trap` loads at its
/// argument.
fn module() -> Vec<u8> {
    fn section(id: u8, body: &[u8], out: &mut Vec<u8>) {
        assert!(body.len() < 128);
        out.extend([id, body.len() as u8]);
        out.extend(body);
    }
    let run: &[u8] = &[
        0x41, 0, 0x41, 0, 0xfd, 0x00, 4, 0, 0x20, 0, 0xfd, 0x11, 0xfd, 0xae, 0x01, 0xfd, 0x0b, 4,
        0, 0x41, 0, 0xfd, 0x00, 4, 0, 0xfd, 0x1b, 2, 0x0b,
    ];
    let trap: &[u8] = &[0x20, 0, 0xfd, 0x00, 4, 0, 0xfd, 0x1b, 0, 0x0b];
    let mut out = b"\0asm\x01\0\0\0".to_vec();
    section(1, &[1, 0x60, 1, 0x7f, 1, 0x7f], &mut out);
    section(3, &[2, 0, 0], &mut out);
    section(5, &[1, 0, 1], &mut out);
    section(7, &[2, 1, b'r', 0, 0, 1, b't', 0, 1], &mut out);
    let mut code = vec![2];
    for body in [run, trap] {
        code.push(body.len() as u8 + 1);
        code.push(0);
        code.extend(body);
    }
    section(10, &code, &mut out);
    out
}

fn sum(instance: &mut Instance) {
    let mut total = 0i32;
    for i in 1..=64 {
        total += i;
        assert_eq!(
            instance.call("r", &[Value::I32(i)]),
            Ok(vec![Value::I32(total)])
        );
    }
    assert_eq!(
        instance.call("t", &[Value::I32(65520)]),
        Ok(vec![Value::I32(0)])
    );
    assert_eq!(
        instance.call("t", &[Value::I32(65521)]),
        Err(CallError::Trap(Trap::OutOfBoundsMemory))
    );
}

#[test]
fn compiled_tiers_decline_lane_instructions_and_agree() {
    let bytes = module();
    sum(&mut Instance::new(&bytes).unwrap());

    let mut compiled = Instance::new(&bytes).unwrap();
    let report = compiled.enable_b3();
    assert_eq!(report.compiled_functions, 0, "{report:?}");
    sum(&mut compiled);

    let mut hot = Instance::new(&bytes).unwrap();
    hot.enable_hot_b3(2);
    sum(&mut hot);
    let profile = hot.b3_profile(0).unwrap();
    // `entries` counts calls; a declined function is never entered natively.
    assert!(
        profile.osr_entries == 0 && profile.rejections > 0,
        "{profile:?}"
    );
}

#[cfg(feature = "baseline-jit")]
#[test]
fn native_blocks_leave_lane_instructions_to_the_interpreter() {
    let mut native = Instance::new(&module()).unwrap();
    native.enable_native_b3();
    sum(&mut native);
}
