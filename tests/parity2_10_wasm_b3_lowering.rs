// SPDX-License-Identifier: BSD-3-Clause
//! Native x86-64 Wasm floating-point operations, memory effects and fuel limits.
//! Check fallback execution with i32.popcnt and compare the JS bridge to C++ JSC.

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

/// Build `(func (export "u") (param T) (result T))` executing a single unary Wasm opcode.
fn wasm_fp_unary_module(val_type: u8, opcode: u8) -> Vec<u8> {
    let body: &[u8] = &[0, 0x20, 0, opcode, 0x0b];
    let mut out = b"\0asm\x01\0\0\0".to_vec();
    out.extend([0x01, 6, 1, 0x60, 1, val_type, 1, val_type]);
    out.extend([0x03, 2, 1, 0]);
    out.extend([0x07, 5, 1, 1, b'u', 0, 0]);
    out.extend([0x0a, body.len() as u8 + 2, 1, body.len() as u8]);
    out.extend(body);
    out
}

/// Build module with 1 page of exported memory `"m"` and exported `sqrt_floor_mem(addr)`:
/// loads `f64` from `mem[addr]`, applies `f64.sqrt` then `f64.floor`, stores to `mem[addr + 8]`,
/// and returns the result.
fn wasm_fp_mem_module() -> Vec<u8> {
    // locals: 1 f64 (local 1)
    let body: &[u8] = &[
        1, 1, 0x7c, // 1 local of f64
        0x20, 0, // local.get 0 (addr)
        0x2b, 3, 0,    // f64.load align=3 offset=0
        0x9f, // f64.sqrt
        0x9c, // f64.floor
        0x21, 1, // local.set 1
        0x20, 0, // local.get 0 (addr)
        0x20, 1, // local.get 1
        0x39, 3, 8, // f64.store align=3 offset=8
        0x20, 1,    // local.get 1
        0x0b, // end
    ];
    let mut out = b"\0asm\x01\0\0\0".to_vec();
    out.extend([0x01, 6, 1, 0x60, 1, 0x7f, 1, 0x7c]); // (i32) -> f64
    out.extend([0x03, 2, 1, 0]);
    out.extend([0x05, 3, 1, 0, 1]); // memory min=1 page
    out.extend([
        0x07, 9, 2, // 2 exports: "f" (func 0), "m" (mem 0)
        1, b'f', 0x00, 0, 1, b'm', 0x02, 0,
    ]);
    out.extend([0x0a, body.len() as u8 + 2, 1, body.len() as u8]);
    out.extend(body);
    // Active data segment at byte zero. The result is stored at byte eight.
    out.extend([0x0b, 14, 1, 0, 0x41, 0, 0x0b, 8]);
    out.extend(15.75_f64.to_le_bytes());
    out
}

/// Build `(func (export "sqrt_loop") (param i32 f64) (result f64))` that applies
/// `f64.sqrt` + `f64.add(1.0)` in a counted loop (tests native loop + fuel exhaustion).
fn wasm_fp_sqrt_loop_module() -> Vec<u8> {
    let one = 1.0_f64.to_le_bytes();
    let mut body = vec![
        0, // 0 extra locals
        0x03, 0x40, // loop
        0x20, 1,    // local.get 1 (x)
        0x9f, // f64.sqrt
        0x44, // f64.const 1.0
    ];
    body.extend(one);
    body.extend([
        0xa0, // f64.add
        0x21, 1, // local.set 1
        0x20, 0, // local.get 0 (n)
        0x41, 1,    // i32.const 1
        0x6b, // i32.sub
        0x22, 0, // local.tee 0
        0x0d, 0,    // br_if 0
        0x0b, // end loop
        0x20, 1,    // local.get 1
        0x0b, // end func
    ]);
    let mut out = b"\0asm\x01\0\0\0".to_vec();
    out.extend([0x01, 7, 1, 0x60, 2, 0x7f, 0x7c, 1, 0x7c]); // (i32, f64) -> f64
    out.extend([0x03, 2, 1, 0]);
    out.extend([
        0x07, 13, 1, 9, b's', b'q', b'r', b't', b'_', b'l', b'o', b'o', b'p', 0, 0,
    ]);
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

fn same_f32_value(got: &[Value], exp: &[Value]) -> bool {
    match (got, exp) {
        ([Value::F32(a)], [Value::F32(b)]) => {
            if a.is_nan() && b.is_nan() {
                true
            } else {
                a.to_bits() == b.to_bits()
            }
        }
        _ => false,
    }
}

fn same_f64_value(got: &[Value], exp: &[Value]) -> bool {
    match (got, exp) {
        ([Value::F64(a)], [Value::F64(b)]) => {
            if a.is_nan() && b.is_nan() {
                true
            } else {
                a.to_bits() == b.to_bits()
            }
        }
        _ => false,
    }
}

#[test]
fn wasm_x86_native_executes_f32_and_f64_sqrt_ceil_floor_trunc_with_numerical_and_exceptional_controls()
 {
    let has_sse41 = std::arch::is_x86_feature_detected!("sse4.1");

    let f32_samples: [f32; 16] = [
        0.0,
        -0.0,
        0.25,
        0.5,
        -0.5,
        1.0,
        1.5,
        -1.5,
        2.25,
        -2.5,
        f32::MIN_POSITIVE / 4.0, // subnormal
        f32::MAX,
        -1.0,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::from_bits(0x7fc0_0042), // quiet NaN with payload
    ];
    for (name, op, needs_sse41) in [
        ("f32.sqrt", 0x91u8, false),
        ("f32.ceil", 0x8du8, true),
        ("f32.floor", 0x8eu8, true),
        ("f32.trunc", 0x8fu8, true),
    ] {
        let bytes = wasm_fp_unary_module(0x7d, op);
        let mut interp = Instance::new(&bytes).unwrap();
        let mut compiled = Instance::new(&bytes).unwrap();
        compiled.enable_native_b3();

        for &x in &f32_samples {
            let exp = interp.call("u", &[Value::F32(x)]).unwrap();
            let got = compiled.call("u", &[Value::F32(x)]).unwrap();
            assert!(
                same_f32_value(&got, &exp),
                "{name}({x:?} / {:#010x}): got={got:?} exp={exp:?}",
                x.to_bits()
            );
        }
        let report = compiled.b3_report();
        if !needs_sse41 || has_sse41 {
            assert!(
                report.native_blocks >= 1 && report.native_entries >= f32_samples.len() as u64,
                "{name}: expected real native compilation & entries: {report:?}"
            );
        }
    }

    let f64_samples: [f64; 16] = [
        0.0,
        -0.0,
        0.25,
        0.5,
        -0.5,
        1.0,
        1.5,
        -1.5,
        2.25,
        -2.5,
        f64::MIN_POSITIVE / 4.0, // subnormal
        f64::MAX,
        -1.0,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::from_bits(0x7ff8_0000_0000_0042), // quiet NaN with payload
    ];
    for (name, op, needs_sse41) in [
        ("f64.sqrt", 0x9fu8, false),
        ("f64.ceil", 0x9bu8, true),
        ("f64.floor", 0x9cu8, true),
        ("f64.trunc", 0x9du8, true),
    ] {
        let bytes = wasm_fp_unary_module(0x7c, op);
        let mut interp = Instance::new(&bytes).unwrap();
        let mut compiled = Instance::new(&bytes).unwrap();
        compiled.enable_native_b3();

        for &x in &f64_samples {
            let exp = interp.call("u", &[Value::F64(x)]).unwrap();
            let got = compiled.call("u", &[Value::F64(x)]).unwrap();
            assert!(
                same_f64_value(&got, &exp),
                "{name}({x:?} / {:#018x}): got={got:?} exp={exp:?}",
                x.to_bits()
            );
        }
        let report = compiled.b3_report();
        if !needs_sse41 || has_sse41 {
            assert!(
                report.native_blocks >= 1 && report.native_entries >= f64_samples.len() as u64,
                "{name}: expected real native compilation & entries: {report:?}"
            );
        }
    }

    // `i32.popcnt` (0x69 -> B3 `Opcode::Popcount`) has machine code where the processor has
    // the instruction, and otherwise runs in the B3 evaluator. The interpreting instance is
    // the control for both counters.
    let popcnt_bytes = wasm_fp_unary_module(0x7f, 0x69);
    let mut interp_p = Instance::new(&popcnt_bytes).unwrap();
    let mut comp_p = Instance::new(&popcnt_bytes).unwrap();
    comp_p.enable_native_b3();
    for x in [0i32, 1, -1, 0x5555_5555, i32::MIN, i32::MAX] {
        let exp = interp_p.call("u", &[Value::I32(x)]).unwrap();
        let got = comp_p.call("u", &[Value::I32(x)]).unwrap();
        assert_eq!(got, exp, "i32.popcnt({x:#x})");
    }
    let popcnt_report = comp_p.b3_report();
    assert_eq!(popcnt_report.compiled_functions, 1, "{popcnt_report:?}");
    #[cfg(target_arch = "x86_64")]
    let has_popcnt = std::arch::is_x86_feature_detected!("popcnt");
    #[cfg(not(target_arch = "x86_64"))]
    let has_popcnt = false;
    if has_popcnt {
        assert_eq!(popcnt_report.native_blocks, 1, "{popcnt_report:?}");
        assert_eq!(popcnt_report.native_entries, 6, "{popcnt_report:?}");
        assert_eq!(popcnt_report.ir_entries, 0, "{popcnt_report:?}");
    } else {
        assert_eq!(popcnt_report.native_blocks, 0, "{popcnt_report:?}");
        assert!(popcnt_report.ir_entries >= 6, "{popcnt_report:?}");
    }
    let control = interp_p.b3_report();
    assert_eq!((control.native_entries, control.ir_entries), (0, 0));
}

#[test]
fn wasm_x86_native_fp_memory_and_fuel_controls_match_interpreter() {
    // 1. Memory load -> f64.sqrt -> f64.floor -> memory store (positive + OOB trap negative control)
    let mem_bytes = wasm_fp_mem_module();
    let mut interp_m = Instance::new(&mem_bytes).unwrap();
    let mut comp_m = Instance::new(&mem_bytes).unwrap();
    comp_m.enable_native_b3();

    // floor(sqrt(15.75)) is 3. The zero-filled destination must change.
    for _ in 0..8 {
        let exp = interp_m.call("f", &[Value::I32(0)]).unwrap();
        let got = comp_m.call("f", &[Value::I32(0)]).unwrap();
        assert!(same_f64_value(&got, &exp));
        assert_eq!(got, [Value::F64(3.0)]);
        assert_eq!(&comp_m.memory("m").unwrap()[8..16], &3.0_f64.to_le_bytes());
    }
    assert_eq!(
        &*comp_m.memory("m").unwrap(),
        &*interp_m.memory("m").unwrap()
    );
    let mem_report = comp_m.b3_report();
    if std::arch::is_x86_feature_detected!("sse4.1") {
        assert!(
            mem_report.native_entries + mem_report.region_entries > 0,
            "expected native FP+memory entries: {mem_report:?}"
        );
    } else {
        assert!(mem_report.ir_entries > 0, "{mem_report:?}");
    }
    // OOB memory access traps identically and leaves memory untouched.
    assert_eq!(
        comp_m.call("f", &[Value::I32(65536)]),
        Err(CallError::Trap(Trap::OutOfBoundsMemory))
    );
    assert_eq!(
        interp_m.call("f", &[Value::I32(65536)]),
        Err(CallError::Trap(Trap::OutOfBoundsMemory))
    );
    assert_eq!(
        &*comp_m.memory("m").unwrap(),
        &*interp_m.memory("m").unwrap()
    );

    // 2. Counted f64.sqrt loop: positive native execution + negative fuel exhaustion control.
    let loop_bytes = wasm_fp_sqrt_loop_module();
    let mut interp_l = Instance::new(&loop_bytes).unwrap();
    let mut comp_l = Instance::new(&loop_bytes).unwrap();
    comp_l.enable_hot_b3(1);
    comp_l.enable_native_b3();
    for n in [1, 10, 50, 200] {
        let exp = interp_l
            .call("sqrt_loop", &[Value::I32(n), Value::F64(9.0)])
            .unwrap();
        let got = comp_l
            .call("sqrt_loop", &[Value::I32(n), Value::F64(9.0)])
            .unwrap();
        assert!(same_f64_value(&got, &exp), "n={n}: got={got:?} exp={exp:?}");
    }
    let loop_report = comp_l.b3_report();
    assert!(
        loop_report.native_entries + loop_report.region_entries > 0,
        "expected native f64.sqrt loop entries: {loop_report:?}"
    );

    // Fuel exhaustion on native f64.sqrt loop matches interpreter identically.
    let tight = Limits {
        fuel: 50,
        ..Limits::default()
    };
    let mut interp_f = Instance::with_limits(&loop_bytes, tight).unwrap();
    let mut comp_f = Instance::with_limits(&loop_bytes, tight).unwrap();
    comp_f.enable_hot_b3(1);
    comp_f.enable_native_b3();
    for engine in [&mut interp_f, &mut comp_f] {
        assert_eq!(
            engine.call("sqrt_loop", &[Value::I32(1000), Value::F64(9.0)]),
            Err(CallError::Trap(Trap::OutOfFuel))
        );
    }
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
    let sum_list = wasm_sum_loop_module()
        .iter()
        .map(|b| b.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let sqrt_list = wasm_fp_unary_module(0x7c, 0x9f)
        .iter()
        .map(|b| b.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let floor_list = wasm_fp_unary_module(0x7c, 0x9c)
        .iter()
        .map(|b| b.to_string())
        .collect::<Vec<_>>()
        .join(",");
    format!(
        r#"
        var sum = new WebAssembly.Instance(new WebAssembly.Module(new Uint8Array([{sum_list}]))).exports.sum;
        var wsqrt = new WebAssembly.Instance(new WebAssembly.Module(new Uint8Array([{sqrt_list}]))).exports.u;
        var wfloor = new WebAssembly.Instance(new WebAssembly.Module(new Uint8Array([{floor_list}]))).exports.u;
        var acc = 0;
        var fp = 0;
        for (var i = 1; i <= 30; ++i) {{
            acc = (acc + sum(i * 10)) | 0;
            fp += wfloor(wsqrt(i * i + 0.5));
        }}
        print(acc, fp, Object.is(wsqrt(-0), -0), Number.isNaN(wsqrt(-1)));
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
        .execute_interpreted_with_output_result(5_000_000, |args| {
            for (i, value) in args.iter().enumerate() {
                if i != 0 {
                    interp_out.push(' ');
                }
                interp_out.push_str(&value.try_display(interpreter::HOST_STRING_LIMIT).unwrap());
            }
            interp_out.push('\n');
            Ok(())
        })
        .unwrap();

    let mut auto = AutoTier::new(&script);
    let mut auto_out = String::new();
    auto.execute_value_with_output_result(5_000_000, |args| {
        for (i, value) in args.iter().enumerate() {
            if i != 0 {
                auto_out.push(' ');
            }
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
        for (i, value) in args.iter().enumerate() {
            if i != 0 {
                auto_out.push(' ');
            }
            auto_out.push_str(&value.try_display(interpreter::HOST_STRING_LIMIT).unwrap());
        }
        auto_out.push('\n');
        Ok(())
    })
    .unwrap();
    assert_eq!(auto_out, String::from_utf8_lossy(&out.stdout));
}
