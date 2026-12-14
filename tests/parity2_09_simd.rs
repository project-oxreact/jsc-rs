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
use jsc_rs::wasm_compiler::{Decline, FunctionTier};
use jsc_rs::wasm_exec::{CallError, Instance, Trap, Value};
use std::process::Command;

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

/// Each stage of one SIMD module per row, from `validate` to the call.
#[test]
fn each_stage_prints_what_the_native_shell_printed() {
    let mut out = Vec::new();
    script(include_str!("parity2_09_simd/stages.js"))
        .execute_value_with_output(100_000_000, |args| {
            let words: Vec<_> = args.iter().map(ToString::to_string).collect();
            out.push(words.join(" "));
        })
        .unwrap();
    let golden = include_str!("parity2_09_simd/stages.golden");
    assert_eq!(out, golden.lines().collect::<Vec<_>>());
}

/// What only disabled SIMD rejects, beside bytes that are malformed either way.
/// The switch is process-wide, so each mode is a shell of its own. With SIMD
/// enabled the last seven rows need types or constant expressions this engine
/// refuses, which ends the script.
#[test]
fn disabled_simd_is_told_apart_from_malformed_bytes() {
    let file = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/parity2_09_simd/disabled.js"
    );
    for (flag, golden) in [
        (
            "--useWasmSIMD=false",
            include_str!("parity2_09_simd/disabled.golden"),
        ),
        (
            "--useWasmSIMD=true",
            include_str!("parity2_09_simd/malformed.golden"),
        ),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_jsc"))
            .args([flag, "--max-instructions", "100000000", file])
            .output()
            .expect("run the shell");
        let printed = String::from_utf8(output.stdout).unwrap();
        assert_eq!(
            printed.lines().collect::<Vec<_>>(),
            golden.lines().collect::<Vec<_>>(),
            "{flag}"
        );
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{flag}: {errors}");
    }
}

/// `v128` locals: two frame slots each, numbered among scalar locals.
#[test]
fn vector_locals_print_what_the_native_shell_printed() {
    let mut out = Vec::new();
    script(include_str!("parity2_09_simd/locals.js"))
        .execute_value_with_output(400_000_000, |args| {
            let words: Vec<_> = args.iter().map(ToString::to_string).collect();
            out.push(words.join(" "));
        })
        .unwrap();
    let golden = include_str!("parity2_09_simd/locals.golden");
    assert_eq!(out, golden.lines().collect::<Vec<_>>());
}

/// Compiled entry is read from the tier's counters, not from its being enabled:
/// a scalar loop is the control that shows the counter moving.
#[test]
fn a_vector_local_does_not_keep_a_function_out_of_compiled_code() {
    // `(i32) -> i32`: count the argument down to zero, with locals of the
    // given count and type that are never read.
    fn module(count: u8, local: u8) -> Vec<u8> {
        let body = [
            1, count, local, 0x03, 0x40, 0x20, 0, 0x41, 1, 0x6b, 0x22, 0, 0x0d, 0, 0x0b, 0x20, 0,
            0x0b,
        ];
        let mut out = b"\0asm\x01\0\0\0\x01\x06\x01\x60\x01\x7f\x01\x7f\x03\x02\x01\0".to_vec();
        out.extend([0x07, 5, 1, 1, b'f', 0, 0]);
        out.extend([0x0a, body.len() as u8 + 2, 1, body.len() as u8]);
        out.extend(body);
        out
    }
    // The control is one slot more than a block passes on.
    for (count, local, compiled) in [(1, 0x7f, true), (1, 0x7b, true), (64, 0x7f, false)] {
        let mut instance = Instance::new(&module(count, local)).unwrap();
        instance.enable_hot_b3(2);
        for _ in 0..16 {
            assert_eq!(
                instance.call("f", &[Value::I32(1000)]),
                Ok(vec![Value::I32(0)])
            );
        }
        let profile = instance.b3_profile(0).unwrap();
        // `entries` counts calls in any tier; these two only move in native code.
        let native = profile.osr_entries > 0 || profile.native_backedges > 0;
        assert_eq!(native, compiled, "{local:#x}: {profile:?}");

        #[cfg(feature = "baseline-jit")]
        {
            let mut blocks = Instance::new(&module(count, local)).unwrap();
            blocks.enable_native_b3();
            assert_eq!(
                blocks.call("f", &[Value::I32(1000)]),
                Ok(vec![Value::I32(0)])
            );
            let report = blocks.b3_report();
            let entered = report.native_entries + report.region_entries > 0;
            assert_eq!(entered, compiled, "{local:#x}: {report:?}");
        }
    }
}

#[test]
#[ignore = "requires NATIVE_JSC"]
fn native_corpus() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/parity2_09_simd/");
    for (simd, file, golden) in [
        ("true", "corpus.js", GOLDEN),
        (
            "true",
            "locals.js",
            include_str!("parity2_09_simd/locals.golden"),
        ),
        (
            "true",
            "stages.js",
            include_str!("parity2_09_simd/stages.golden"),
        ),
        (
            "true",
            "disabled.js",
            include_str!("parity2_09_simd/malformed.golden"),
        ),
        (
            "false",
            "disabled.js",
            include_str!("parity2_09_simd/disabled.golden"),
        ),
    ] {
        let output = Command::new(&native)
            .arg("--useJIT=0")
            .arg(format!("--useWasmSIMD={simd}"))
            .arg(format!("{root}{file}"))
            .output()
            .expect("run the native shell");
        assert!(output.status.success(), "{output:?}");
        assert_eq!(String::from_utf8_lossy(&output.stdout), golden, "{file}");
    }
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
fn compiled_tiers_take_lane_instructions_and_agree() {
    let bytes = module();
    sum(&mut Instance::new(&bytes).unwrap());

    let mut compiled = Instance::new(&bytes).unwrap();
    let report = compiled.enable_b3();
    assert_eq!(report.compiled_functions, 2, "{report:?}");
    sum(&mut compiled);

    let mut hot = Instance::new(&bytes).unwrap();
    hot.enable_hot_b3(2);
    sum(&mut hot);
    // Both functions are almost all lane instructions: the dispatcher would
    // do the work, so a hot tier leaves them interpreted and says so.
    for function in hot.b3_functions() {
        assert_eq!(
            function.tier,
            FunctionTier::Declined(Decline::Steps),
            "{function:?}"
        );
    }
}

#[cfg(feature = "baseline-jit")]
#[test]
fn native_blocks_leave_lane_instructions_to_the_dispatcher() {
    let mut native = Instance::new(&module()).unwrap();
    native.enable_native_b3();
    sum(&mut native);
    assert!(native.b3_report().native_entries > 0);
    for function in native.b3_functions() {
        let FunctionTier::Compiled { steps, .. } = &function.tier else {
            panic!("{function:?}");
        };
        assert!(
            steps.keys().any(|name| name.starts_with("Simd")),
            "{steps:?}"
        );
    }
}
