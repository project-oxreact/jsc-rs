// SPDX-License-Identifier: BSD-3-Clause
//! Agent 10 task 10-3 (Target 4): Wasm B3/Air compiled lowering verification under
//! `--features wasm-b3,baseline-jit` (strictly separate from Owner 09's 09-2 feature semantics).
//! Includes positive controls (hot native loops, linear memory, JS WebAssembly bridge) and
//! negative controls (traps: div-by-zero, OOB memory, fuel limit).

#![cfg(all(
    feature = "wasm-b3",
    feature = "baseline-jit",
    target_os = "linux",
    target_arch = "x86_64"
))]

use jsc_rs::auto_tier::AutoTier;
use jsc_rs::compiler;
use jsc_rs::interpreter;
use jsc_rs::wasm_exec::{CallError, Instance, Limits, Trap, Value};
use std::process::Command;

/// Build `(func (export "sum") (param i32) (result i32))` computing sum(0..n).
fn wasm_sum_loop_module() -> Vec<u8> {
    let body: &[u8] = &[
        1, 1, 0x7f, // 1 local of i32
        0x03, 0x40, // loop
        0x20, 1, // local.get 1 (acc)
        0x20, 0,    // local.get 0 (n)
        0x6a, // i32.add
        0x21, 1, // local.set 1
        0x20, 0, // local.get 0
        0x41, 1,    // i32.const 1
        0x6b, // i32.sub
        0x22, 0, // local.tee 0
        0x0d, 0,    // br_if 0
        0x0b, // end
        0x20, 1,    // local.get 1
        0x0b, // end func
    ];
    let mut out = b"\0asm\x01\0\0\0".to_vec();
    out.extend([0x01, 6, 1, 0x60, 1, 0x7f, 1, 0x7f]);
    out.extend([0x03, 2, 1, 0]);
    out.extend([0x07, 7, 1, 3, b's', b'u', b'm', 0, 0]);
    out.extend([0x0a, body.len() as u8 + 2, 1, body.len() as u8]);
    out.extend(body);
    out
}

/// Build module with 1 page of exported memory `"m"` and exported `div_mem(addr, x, y)`
/// that writes `x` to `mem[addr]` and then returns `x / y`.
fn wasm_mem_and_trap_module() -> Vec<u8> {
    let body: &[u8] = &[
        0, // 0 extra locals
        0x20, 0, // local.get 0 (addr)
        0x20, 1, // local.get 1 (x)
        0x36, 2, 0, // i32.store align=2 offset=0
        0x20, 1, // local.get 1 (x)
        0x20, 2,    // local.get 2 (y)
        0x6d, // i32.div_s
        0x0b, // end
    ];
    let mut out = b"\0asm\x01\0\0\0".to_vec();
    out.extend([0x01, 8, 1, 0x60, 3, 0x7f, 0x7f, 0x7f, 1, 0x7f]);
    out.extend([0x03, 2, 1, 0]);
    out.extend([0x05, 3, 1, 0, 1]);
    out.extend([
        0x07, 15, 2, 7, b'd', b'i', b'v', b'_', b'm', b'e', b'm', 0x00, 0, 1, b'm', 0x02, 0,
    ]);
    out.extend([0x0a, body.len() as u8 + 2, 1, body.len() as u8]);
    out.extend(body);
    out
}

#[test]
fn wasm_b3_positive_control_enters_native_code_and_matches_interpreter() {
    let bytes = wasm_sum_loop_module();

    let mut interp = Instance::new(&bytes).unwrap();
    let mut compiled = Instance::new(&bytes).unwrap();
    compiled.enable_hot_b3(2);
    compiled.enable_native_b3();

    for n in [1, 10, 100, 1000, 2000] {
        let exp = interp.call("sum", &[Value::I32(n)]).unwrap();
        let got = compiled.call("sum", &[Value::I32(n)]).unwrap();
        assert_eq!(got, exp, "n={n}");
    }

    let report = compiled.b3_report();
    assert!(
        report.native_entries + report.region_entries > 0,
        "expected hot Wasm loop to enter sealed native B3 backend: {report:?}"
    );
}

#[test]
fn wasm_b3_negative_controls_preserve_traps_memory_and_fuel_limits() {
    let bytes = wasm_mem_and_trap_module();

    let mut interp = Instance::new(&bytes).unwrap();
    let mut compiled = Instance::new(&bytes).unwrap();
    compiled.enable_hot_b3(1);
    compiled.enable_native_b3();

    for i in 1..=8 {
        let args = [Value::I32(0), Value::I32(i * 10), Value::I32(2)];
        assert_eq!(
            compiled.call("div_mem", &args),
            interp.call("div_mem", &args)
        );
    }

    // 1. Divide-by-zero trap after valid memory write matches interpreter identically.
    let div0 = [Value::I32(16), Value::I32(77), Value::I32(0)];
    assert_eq!(
        compiled.call("div_mem", &div0),
        Err(CallError::Trap(Trap::DivisionByZero))
    );
    assert_eq!(
        interp.call("div_mem", &div0),
        Err(CallError::Trap(Trap::DivisionByZero))
    );
    assert_eq!(
        &*compiled.memory("m").unwrap(),
        &*interp.memory("m").unwrap()
    );

    // 2. Out-of-bounds memory write traps before divide and leaves memory matching interpreter.
    let oob = [Value::I32(65536), Value::I32(99), Value::I32(0)];
    assert_eq!(
        compiled.call("div_mem", &oob),
        Err(CallError::Trap(Trap::OutOfBoundsMemory))
    );
    assert_eq!(
        interp.call("div_mem", &oob),
        Err(CallError::Trap(Trap::OutOfBoundsMemory))
    );
    assert_eq!(
        &*compiled.memory("m").unwrap(),
        &*interp.memory("m").unwrap()
    );

    // 3. Fuel exhaustion on hot loop matches interpreter trap.
    let loop_bytes = wasm_sum_loop_module();
    let limits = Limits {
        fuel: 50,
        ..Limits::default()
    };
    let mut interp_fuel = Instance::with_limits(&loop_bytes, limits).unwrap();
    let mut comp_fuel = Instance::with_limits(&loop_bytes, limits).unwrap();
    comp_fuel.enable_hot_b3(1);
    comp_fuel.enable_native_b3();
    assert_eq!(
        comp_fuel.call("sum", &[Value::I32(1000)]),
        interp_fuel.call("sum", &[Value::I32(1000)])
    );
}

fn js_wasm_bridge_source() -> String {
    let bytes = wasm_sum_loop_module();
    let list = bytes
        .iter()
        .map(|b| b.to_string())
        .collect::<Vec<_>>()
        .join(",");
    format!(
        r#"
        var bytes = new Uint8Array([{list}]);
        var inst = new WebAssembly.Instance(new WebAssembly.Module(bytes));
        var sum = inst.exports.sum;
        var acc = 0;
        for (var i = 1; i <= 30; ++i) {{
            acc = (acc + sum(i * 10)) | 0;
        }}
        print(acc);
        "#
    )
}

#[test]
fn js_webassembly_bridge_auto_tier_matches_interpreter() {
    let source = js_wasm_bridge_source();
    let units: Vec<u16> = source.encode_utf16().collect();
    let script = compiler::compile(&units).unwrap();
    let mut interp_out = String::new();
    script
        .execute_value_with_output_result(5_000_000, |args| {
            for value in args {
                interp_out.push_str(&value.try_display(interpreter::HOST_STRING_LIMIT).unwrap());
            }
            interp_out.push('\n');
            Ok(())
        })
        .unwrap();

    let mut auto = AutoTier::new(&script);
    let mut auto_out = String::new();
    auto.execute_value_with_output_result(5_000_000, |args| {
        for value in args {
            auto_out.push_str(&value.try_display(interpreter::HOST_STRING_LIMIT).unwrap());
        }
        auto_out.push('\n');
        Ok(())
    })
    .unwrap();
    assert_eq!(auto_out, interp_out);
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn paired_native_jsc_js_webassembly_bridge() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    let source = js_wasm_bridge_source();
    let out = Command::new(&native)
        .args(["-e", &source])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let units: Vec<u16> = source.encode_utf16().collect();
    let script = compiler::compile(&units).unwrap();
    let mut auto = AutoTier::new(&script);
    let mut auto_out = String::new();
    auto.execute_value_with_output_result(5_000_000, |args| {
        for value in args {
            auto_out.push_str(&value.try_display(interpreter::HOST_STRING_LIMIT).unwrap());
        }
        auto_out.push('\n');
        Ok(())
    })
    .unwrap();
    assert_eq!(auto_out, String::from_utf8_lossy(&out.stdout));
}
