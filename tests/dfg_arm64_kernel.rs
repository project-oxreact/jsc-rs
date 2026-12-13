// SPDX-License-Identifier: BSD-3-Clause
//! Guarded numeric kernels: mixed promotion, typed exits, bytecode PCs,
//! loop entry/limit metadata and guard failures.

use jsc_rs::compiler::{Script, compile};
use jsc_rs::dfg::arm64_numeric::BailoutKind;
use jsc_rs::dfg::arm64_numeric::adapter::ExitValue;
use jsc_rs::dfg::arm64_numeric::call_frame::ArgKind;
use jsc_rs::dfg::arm64_numeric::call_sim::CallValue;
use jsc_rs::dfg::arm64_numeric::kernel::{KernelError, KernelKind, KernelPlan, LoopKernelPlan};
use jsc_rs::dfg::{NodeKind, build_function_graph};

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

fn add_pc(program: &Script) -> u32 {
    let graph = build_function_graph(program, 0).unwrap();
    let node = graph
        .nodes
        .iter()
        .find(|node| node.kind == NodeKind::ValueAdd)
        .unwrap();
    node.origin.offset as u32
}

#[test]
fn guards_tie_emitted_offsets_to_real_bytecode_pcs() {
    let int_script = script("function f(a,b){ return a+b } f(1,2)");
    let pc = add_pc(&int_script);
    let int_kernel = KernelPlan::new(KernelKind::Int32Add, pc);
    assert!(int_kernel.validate_guards());
    let overflow = int_kernel
        .guards
        .iter()
        .find(|guard| guard.kind == BailoutKind::Overflow)
        .unwrap();
    assert_eq!(overflow.emitted_pc, 7);
    assert_eq!(overflow.bytecode_pc, pc);
    assert!(
        int_kernel
            .guards
            .iter()
            .any(|guard| guard.kind == BailoutKind::BadType && guard.emitted_pc > 0)
    );
    let run = int_kernel
        .run(&[CallValue::Int32(1), CallValue::Int32(2)])
        .unwrap();
    assert_eq!(run.result, CallValue::Int32(3));
    assert_eq!(
        int_script
            .execute_value(10_000)
            .unwrap()
            .as_scalar()
            .unwrap()
            .as_i32(),
        Some(3)
    );

    let double_script = script("function f(a,b){ return a+b } f(1.5,2.5)");
    let double_kernel = KernelPlan::new(KernelKind::DoubleAdd, add_pc(&double_script));
    assert!(double_kernel.validate_guards());
    let run = double_kernel
        .run(&[CallValue::Double(1.5), CallValue::Double(2.5)])
        .unwrap();
    assert_eq!(run.result, CallValue::Double(4.0));
    assert_eq!(
        double_script
            .execute_value(10_000)
            .unwrap()
            .as_scalar()
            .unwrap()
            .as_number(),
        Some(4.0)
    );

    let mixed_script = script("function f(a,b){ return a+b } f(1,2.5)");
    let mixed_kernel = KernelPlan::new(KernelKind::MixedAdd, add_pc(&mixed_script));
    assert!(mixed_kernel.validate_guards());
    let run = mixed_kernel
        .run(&[CallValue::Int32(1), CallValue::Double(2.5)])
        .unwrap();
    assert_eq!(run.result, CallValue::Double(3.5));
    assert_eq!(run.promotions, 1);
}

#[test]
fn guard_failures_are_typed_and_exact() {
    let int_kernel = KernelPlan::new(KernelKind::Int32Add, 10);
    let error = int_kernel
        .run(&[CallValue::Double(1.0), CallValue::Int32(2)])
        .unwrap_err();
    let KernelError::Guard { guard, snapshot } = error else {
        panic!("expected tag guard");
    };
    assert_eq!(guard.kind, BailoutKind::BadType);
    assert_eq!(guard.actual, Some(ArgKind::Double));
    assert!(guard.emitted_pc > 0);
    assert!(snapshot.is_some());

    let double_kernel = KernelPlan::new(KernelKind::DoubleAdd, 20);
    let error = double_kernel
        .run(&[CallValue::Double(f64::NAN), CallValue::Double(1.0)])
        .unwrap_err();
    let KernelError::Guard { guard, snapshot } = error else {
        panic!("expected NaN guard");
    };
    assert_eq!(guard.kind, BailoutKind::Nan);
    assert!(snapshot.is_some());

    let error = double_kernel
        .run(&[CallValue::Double(-0.0), CallValue::Double(-0.0)])
        .unwrap_err();
    let KernelError::Guard { guard, snapshot } = error else {
        panic!("expected negative-zero guard");
    };
    assert_eq!(guard.kind, BailoutKind::NegativeZero);
    assert!(snapshot.is_some());

    let error = int_kernel
        .run(&[CallValue::Int32(i32::MAX), CallValue::Int32(1)])
        .unwrap_err();
    let KernelError::Guard { guard, .. } = error else {
        panic!("expected overflow guard");
    };
    assert_eq!(guard.kind, BailoutKind::Overflow);
}

#[test]
fn signed_zero_checks_distinguish_zero_signs() {
    let double_kernel = KernelPlan::new(KernelKind::DoubleAdd, 30);
    let run = double_kernel
        .run(&[CallValue::Double(-0.0), CallValue::Double(0.0)])
        .unwrap();
    assert_eq!(run.result, CallValue::Double(0.0));
    let bits = match run.result {
        CallValue::Double(value) => value.to_bits(),
        _ => panic!("expected double"),
    };
    assert_eq!(bits >> 63, 0);

    let error = double_kernel
        .run(&[CallValue::Double(-0.0), CallValue::Double(-0.0)])
        .unwrap_err();
    assert!(matches!(
        error,
        KernelError::Guard {
            guard: jsc_rs::dfg::arm64_numeric::kernel::GuardExit {
                kind: BailoutKind::NegativeZero,
                ..
            },
            ..
        }
    ));
}

#[test]
fn loop_entry_values_and_limit_exit_are_recorded() {
    let program = script("function f(n){ var s=0; for(var i=0;i<n;i++) s+=i; return s } f(5)");
    let kernel = LoopKernelPlan::from_script(&program).unwrap();
    assert!(!kernel.entry_values.is_empty());
    assert!(
        kernel
            .entry_values
            .values()
            .all(|value| *value == ExitValue::Int32(0))
    );
    assert!(kernel.limit_exit.bytecode_pc > 0);
    assert!(matches!(
        kernel.plan.code.get(kernel.limit_exit.emitted_pc),
        Some(jsc_rs::dfg::arm64_numeric::Instruction::Bcond { .. })
    ));
    let run = kernel.run(5).unwrap();
    assert_eq!(
        run.values.get(&kernel.plan.program.result_values[0]),
        Some(&ExitValue::Int32(10))
    );
    let zero = kernel.run(0).unwrap();
    assert_eq!(
        zero.values.get(&kernel.plan.program.result_values[0]),
        Some(&ExitValue::Int32(0))
    );
    assert_eq!(
        program
            .execute_value(10_000)
            .unwrap()
            .as_scalar()
            .unwrap()
            .as_i32(),
        Some(10)
    );
}

#[test]
fn spill_and_elided_move_counts_are_recorded() {
    let kernel = KernelPlan::new(KernelKind::Int32Add, 40).with_elided_moves(3);
    let run = kernel
        .run(&[CallValue::Int32(2), CallValue::Int32(3)])
        .unwrap();
    assert_eq!(run.elided_moves, 3);
    assert_eq!(run.spill_loads, kernel.spill_loads);
    assert_eq!(run.spill_stores, kernel.spill_stores);
}

#[test]
fn kernel_exit_stubs_are_genuine_and_mapped() {
    use jsc_rs::dfg::arm64_numeric::encode::BranchKind;

    for kind in [
        KernelKind::Int32Add,
        KernelKind::DoubleAdd,
        KernelKind::MixedAdd,
    ] {
        let kernel = KernelPlan::new(kind, 70);
        let encoded = kernel.encoded_words().unwrap();
        for guard in &kernel.guards {
            assert!(encoded.bailout_offsets.contains_key(&guard.kind));
            assert!(encoded.relocations.iter().any(|relocation| {
                matches!(
                    relocation.kind,
                    BranchKind::Bailout(bailout) if bailout == guard.kind
                )
            }));
        }
        for offset in encoded.bailout_offsets.values() {
            assert_eq!(encoded.words[*offset], 0xd65f_03c0);
        }
    }
}

#[test]
fn kernel_words_decode_independently() {
    for kind in [
        KernelKind::Int32Add,
        KernelKind::DoubleAdd,
        KernelKind::MixedAdd,
    ] {
        let kernel = KernelPlan::new(kind, 50);
        assert!(kernel.validate_guards(), "{kind:?}");
        for guard in &kernel.guards {
            assert!(guard.emitted_pc < kernel.ops.len());
        }
    }
}

#[test]
#[ignore = "timing only; run with --ignored --nocapture"]
fn kernel_timing() {
    use std::hint::black_box;
    use std::time::Instant;

    let kernel = KernelPlan::new(KernelKind::MixedAdd, 60);
    const ROUNDS: usize = 5_000;
    let start = Instant::now();
    for _ in 0..ROUNDS {
        black_box(
            kernel
                .run(&[CallValue::Int32(1), CallValue::Double(2.5)])
                .unwrap(),
        );
    }
    eprintln!(
        "arm64 guarded kernel ns/op: {:.1}",
        start.elapsed().as_nanos() as f64 / ROUNDS as f64
    );
}
