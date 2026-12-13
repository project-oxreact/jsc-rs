// SPDX-License-Identifier: BSD-3-Clause
// Original Rust test suite (see LICENSE).

//! Bounded decoded-word runner tests for real frontend functions.

use jsc_rs::baseline::aarch64::access::TypedKind;
use jsc_rs::baseline::aarch64::runner::{RunnerArg, RunnerConfig, RuntimeObjects, ScriptRunner};
use jsc_rs::baseline::aarch64::script::{BlockClass, ScriptSlowExitKind};
use jsc_rs::baseline::aarch64::word_runner::{
    WordArg, WordConfig, WordError, WordEvent, WordHookAction, WordRunner,
};
use jsc_rs::baseline::aarch64::{AddOp, DataSize, Gpr, add_sub_imm_word};
use jsc_rs::compiler::{Script, compile};
use jsc_rs::values::ValueBits;

fn compile_source(source: &str) -> Script {
    let utf16: Vec<u16> = source.encode_utf16().collect();
    compile(&utf16).expect("compile test script")
}

fn int(value: i32) -> u64 {
    ValueBits::from_i32(value).raw()
}

fn double(value: f64) -> u64 {
    ValueBits::encode_double(value).unwrap().raw()
}

fn decode_double(value: u64) -> f64 {
    ValueBits::from_raw(value).as_double().expect("double")
}

fn word_runner(script: &Script, index: usize, config: WordConfig) -> WordRunner<'_> {
    WordRunner::new(
        script.function_block(index).unwrap(),
        BlockClass::Function(index as u32),
        config,
    )
    .unwrap()
}

fn bytecode_runner(script: &Script, index: usize, config: RunnerConfig) -> ScriptRunner<'_> {
    ScriptRunner::new(
        script.function_block(index).unwrap(),
        BlockClass::Function(index as u32),
        config,
    )
    .unwrap()
}

#[test]
fn word_runner_executes_compiled_add_and_matches_bytecode() {
    let script = compile_source("function f(a,b){ return a+b; } f(1,2);");
    let config = WordConfig::default();
    let mut word = word_runner(&script, 0, config);
    let mut objects = RuntimeObjects::new(config.runner);
    let args = [WordArg::Number(int(1)), WordArg::Number(int(2))];
    let outcome = word.run(&args, &mut objects).unwrap();
    assert_eq!(outcome.value, int(3));
    assert!(outcome.side_exit.is_none());
    assert_eq!(outcome.steps, 25);
    let repeated = word.run(&args, &mut objects).unwrap();
    assert_eq!(repeated.value, int(3));
    assert_eq!(repeated.steps, 25);

    let mut bytecode = bytecode_runner(&script, 0, config.runner);
    let reference = bytecode
        .run(
            &[RunnerArg::Number(int(1)), RunnerArg::Number(int(2))],
            &mut objects,
        )
        .unwrap();
    assert_eq!(reference.value, outcome.value);
}

#[test]
fn word_runner_dense_loop_matches_bytecode_and_osr() {
    let script = compile_source(
        "function f(a,n){ var s=0,i=0; while(i<n){ s=s+a[i]; i=i+1; } return s; } f(0,4);",
    );
    let mut config = WordConfig::default();
    config.runner.max_steps = 100_000;
    let mut word = word_runner(&script, 0, config);
    let mut objects = RuntimeObjects::new(config.runner);
    let array = objects
        .add_dense(
            vec![Some(int(1)), Some(int(2)), Some(int(3)), Some(int(4))],
            1,
            2,
        )
        .unwrap();
    let args = [WordArg::Object(array), WordArg::Number(int(4))];
    let outcome = word.run(&args, &mut objects).unwrap();
    assert_eq!(outcome.value, int(10));
    assert_eq!(outcome.counters.hot_loads, 4);
    assert!(outcome.side_exit.is_none());

    let mut bytecode = bytecode_runner(&script, 0, config.runner);
    let reference = bytecode
        .run(
            &[RunnerArg::Object(array), RunnerArg::Number(int(4))],
            &mut objects,
        )
        .unwrap();
    assert_eq!(reference.value, outcome.value);

    // A one-backedge budget side-exits at the loop header; OSR recovers.
    let mut limited_config = config;
    limited_config.budget = 1;
    let mut limited = word_runner(&script, 0, limited_config);
    let exit_outcome = limited.run(&args, &mut objects).unwrap();
    let exit = exit_outcome.side_exit.expect("budget side exit");
    assert_eq!(exit.reason, ScriptSlowExitKind::BudgetExceeded);
    let osr = limited.osr_entries()[0].clone();
    assert_eq!(exit.pc, osr.bytecode_offset);
    assert!(!exit.live.is_empty());
    let mut resumed = word_runner(&script, 0, config);
    let recovered = resumed
        .resume_osr(&osr, exit.state.clone(), &mut objects)
        .unwrap();
    assert_eq!(recovered.value, int(10));

    // The bytecode runner resumes the same exact side-exit state.
    let recovered = limited.recover(&exit, &mut objects).unwrap();
    assert_eq!(recovered.value, int(10));
}

#[test]
fn word_runner_typed_view_and_number_store() {
    let script = compile_source(
        "function f(v,n){ var s=0,i=0; while(i<n){ s=s+v[i]; i=i+1; } return s; } f(0,3);",
    );
    let config = WordConfig::default();
    let mut word = word_runner(&script, 0, config);
    let mut objects = RuntimeObjects::new(config.runner);
    let buffer = objects.add_buffer(vec![1, 2, 3]).unwrap();
    let view = objects
        .add_view(1, 2, TypedKind::Uint8, buffer, 3, 0, true)
        .unwrap();
    let outcome = word
        .run(
            &[WordArg::Object(view), WordArg::Number(int(3))],
            &mut objects,
        )
        .unwrap();
    assert_eq!(outcome.value, int(6));
    assert_eq!(outcome.counters.hot_loads, 3);

    let store_script = compile_source("function f(v,x){ v[0]=x; return v[0]; } f(0,0);");
    let mut store = word_runner(&store_script, 0, config);
    let buffer = objects.add_buffer(vec![0]).unwrap();
    let clamped = objects
        .add_view(1, 2, TypedKind::Uint8Clamped, buffer, 1, 0, true)
        .unwrap();
    let outcome = store
        .run(
            &[WordArg::Object(clamped), WordArg::Number(double(300.7))],
            &mut objects,
        )
        .unwrap();
    assert_eq!(outcome.value, int(255));
    assert_eq!(outcome.counters.slow_stores, 1);
    assert_eq!(objects.buffer_bytes(buffer), Some([255].as_slice()));
}

#[test]
fn word_runner_nested_numeric_leaf_call() {
    let script =
        compile_source("function h(x){ return x+1; } function f(g,a){ return g(a); } f(h,2);");
    let config = WordConfig::default();
    let mut runner = word_runner(&script, 1, config);
    let handle = 0xF000;
    runner
        .add_leaf(
            handle,
            script.function_block(0).unwrap(),
            BlockClass::Function(0),
        )
        .unwrap();
    let mut objects = RuntimeObjects::new(config.runner);
    let outcome = runner
        .run(
            &[WordArg::Function(handle), WordArg::Number(int(2))],
            &mut objects,
        )
        .unwrap();
    assert_eq!(outcome.value, int(3));
    assert_eq!(outcome.counters.calls, 1);
    assert!(outcome.counters.nested_steps > 0);
}

#[test]
fn word_runner_limits_and_abi_fixture() {
    let script = compile_source(
        "function f(a,n){ var s=0,i=0; while(i<n){ s=s+a[i]; i=i+1; } return s; } f(0,2);",
    );
    let config = WordConfig::default();
    let word = word_runner(&script, 0, config);
    let frame = word.frame_size();
    assert!(frame > 0);
    let prologue = add_sub_imm_word(DataSize::X, AddOp::Sub, Gpr::SP, Gpr::SP, frame, 0).unwrap();
    let first = u32::from_le_bytes(word.code_bytes()[..4].try_into().unwrap());
    assert_eq!(first, prologue);

    let mut limited = config;
    limited.runner.max_steps = 1;
    let mut runner = word_runner(&script, 0, limited);
    let mut objects = RuntimeObjects::new(limited.runner);
    let array = objects
        .add_dense(vec![Some(int(1)), Some(int(2))], 1, 2)
        .unwrap();
    assert!(matches!(
        runner.run(
            &[WordArg::Object(array), WordArg::Number(int(2))],
            &mut objects
        ),
        Err(WordError::StepLimit { limit: 1 })
    ));

    let mut limited = config;
    limited.runner.max_instructions = 1;
    assert!(
        WordRunner::new(
            script.function_block(0).unwrap(),
            BlockClass::Function(0),
            limited
        )
        .is_err()
    );
}

#[test]
fn word_runner_overflow_side_exit_recovers_through_bytecode() {
    let script = compile_source("function f(a,b){ return a+b; } f(1,2);");
    let config = WordConfig::default();
    let mut word = word_runner(&script, 0, config);
    let mut objects = RuntimeObjects::new(config.runner);
    let outcome = word
        .run(
            &[WordArg::Number(int(i32::MAX)), WordArg::Number(int(1))],
            &mut objects,
        )
        .unwrap();
    let exit = outcome.side_exit.expect("overflow side exit");
    assert_eq!(exit.reason, ScriptSlowExitKind::Int32Overflow);
    assert!(!exit.live.is_empty());
    let recovered = word.recover(&exit, &mut objects).unwrap();
    assert_eq!(decode_double(recovered.value), 2147483648.0);
}

#[test]
fn word_runner_declines_unregistered_or_too_deep_leaves() {
    let script =
        compile_source("function h(x){ return x+1; } function f(g,a){ return g(a); } f(h,2);");
    let config = WordConfig::default();
    let mut runner = word_runner(&script, 1, config);
    let mut objects = RuntimeObjects::new(config.runner);
    assert!(matches!(
        runner.run(
            &[WordArg::Function(0xF000), WordArg::Number(int(2))],
            &mut objects
        ),
        Err(WordError::CallDeclined { .. })
    ));

    runner
        .add_leaf(
            0xF000,
            script.function_block(0).unwrap(),
            BlockClass::Function(0),
        )
        .unwrap();
    let mut shallow = config;
    shallow.max_call_depth = 0;
    let mut limited = word_runner(&script, 1, shallow);
    limited
        .add_leaf(
            0xF000,
            script.function_block(0).unwrap(),
            BlockClass::Function(0),
        )
        .unwrap();
    assert!(matches!(
        limited.run(
            &[WordArg::Function(0xF000), WordArg::Number(int(2))],
            &mut objects
        ),
        Err(WordError::Limit {
            what: "call-depth",
            ..
        })
    ));
}

#[test]
fn word_runner_marshals_computed_call_arguments() {
    for (source, expected) in [
        (
            "function h(x){ return x+1; } function f(g,a){ return g(a+1); } f(h,2);",
            int(4),
        ),
        (
            "function h(x){ return x+1; } function f(g,a){ return g(a); } f(h,2);",
            int(3),
        ),
        (
            "function h(x){ return x+1; } function f(g){ return g(5); } f(h);",
            int(6),
        ),
        (
            "function h(x){ return x+1; } function f(g,a){ var r=g(a); return r+1; } f(h,2);",
            int(4),
        ),
    ] {
        let script = compile_source(source);
        let config = WordConfig::default();
        let mut runner = word_runner(&script, 1, config);
        runner
            .add_leaf(
                0xF000,
                script.function_block(0).unwrap(),
                BlockClass::Function(0),
            )
            .unwrap();
        let mut objects = RuntimeObjects::new(config.runner);
        let args = if source.contains("f(g)") {
            vec![WordArg::Function(0xF000)]
        } else {
            vec![WordArg::Function(0xF000), WordArg::Number(int(2))]
        };
        let outcome = runner.run(&args, &mut objects).unwrap();
        assert_eq!(outcome.value, expected, "{source}");
        assert_eq!(outcome.counters.calls, 1);
    }
}

#[test]
fn word_runner_callee_save_pressure_keeps_parent_locals() {
    let script = compile_source(
        "function h(x){ return x+1; } function f(g,a){ var p1=1,p2=2,p3=3,p4=4,p5=5,p6=6,p7=7,p8=8,p9=9,p10=10; var r=g(a); return r+p1+p2+p3+p4+p5+p6+p7+p8+p9+p10; } f(h,2);",
    );
    let config = WordConfig::default();
    let mut runner = word_runner(&script, 1, config);
    runner
        .add_leaf(
            0xF000,
            script.function_block(0).unwrap(),
            BlockClass::Function(0),
        )
        .unwrap();
    let mut objects = RuntimeObjects::new(config.runner);
    let outcome = runner
        .run(
            &[WordArg::Function(0xF000), WordArg::Number(int(2))],
            &mut objects,
        )
        .unwrap();
    assert_eq!(outcome.value, int(58));
    assert_eq!(outcome.counters.calls, 1);
    assert!(outcome.counters.callee_saved_saves > 0);
    assert_eq!(outcome.counters.max_shadow_depth, 1);
}

#[test]
fn word_runner_refreshes_after_backing_changes_and_safepoints() {
    let script = compile_source("function f(a){ return a[0]; } f(0);");
    let config = WordConfig::default();
    let mut runner = word_runner(&script, 0, config);
    let mut objects = RuntimeObjects::new(config.runner);
    let array = objects.add_dense(vec![Some(int(1))], 1, 2).unwrap();
    let args = [WordArg::Object(array)];
    assert_eq!(runner.run(&args, &mut objects).unwrap().value, int(1));

    objects.mutate_dense(array, 0, Some(int(9))).unwrap();
    let outcome = runner.run(&args, &mut objects).unwrap();
    assert_eq!(outcome.value, int(9));
    assert!(outcome.counters.refreshes >= 1);

    let loop_script = compile_source(
        "function f(a,n){ var s=0,i=0; while(i<n){ s=s+a[1]; i=i+1; } return s; } f(0,3);",
    );
    let mut loop_config = config;
    loop_config.safepoint_interval = Some(2);
    let mut loop_runner = word_runner(&loop_script, 0, loop_config);
    let loop_array = objects
        .add_dense(vec![Some(int(1)), Some(int(5)), Some(int(3))], 1, 2)
        .unwrap();
    let outcome = loop_runner
        .run(
            &[WordArg::Object(loop_array), WordArg::Number(int(3))],
            &mut objects,
        )
        .unwrap();
    assert_eq!(outcome.value, int(15));
    assert!(outcome.counters.safepoints > 0);
    assert!(outcome.counters.plans_compiled > 1);
}

#[test]
fn word_runner_typed_widths_and_signed_zero() {
    let script = compile_source("function f(v){ return v[0]; } f(0);");
    let config = WordConfig::default();
    let mut runner = word_runner(&script, 0, config);
    let mut objects = RuntimeObjects::new(config.runner);
    for (kind, bytes, expected) in [
        (TypedKind::Int8, vec![0x80], int(-128)),
        (TypedKind::Uint8, vec![0xff], int(255)),
        (TypedKind::Int16, vec![0xff, 0xff], int(-1)),
        (TypedKind::Uint16, vec![0xff, 0xff], int(65535)),
    ] {
        let buffer = objects.add_buffer(bytes).unwrap();
        let view = objects.add_view(1, 2, kind, buffer, 1, 0, true).unwrap();
        let outcome = runner.run(&[WordArg::Object(view)], &mut objects).unwrap();
        assert_eq!(outcome.value, expected, "{kind:?}");
    }

    let negative_zero = objects
        .add_buffer((-0.0f32).to_bits().to_le_bytes().to_vec())
        .unwrap();
    let view = objects
        .add_view(1, 2, TypedKind::Float32, negative_zero, 1, 0, true)
        .unwrap();
    let outcome = runner.run(&[WordArg::Object(view)], &mut objects).unwrap();
    assert!(decode_double(outcome.value).is_sign_negative());

    let nan = objects
        .add_buffer(0x7fc0_0000u32.to_le_bytes().to_vec())
        .unwrap();
    let view = objects
        .add_view(1, 2, TypedKind::Float32, nan, 1, 0, true)
        .unwrap();
    let outcome = runner.run(&[WordArg::Object(view)], &mut objects).unwrap();
    assert!(decode_double(outcome.value).is_nan());
    assert_eq!(outcome.counters.slow_loads, 1);

    let multiply = compile_source("function f(a){ return 0*a; } f(0);");
    let mut multiply = word_runner(&multiply, 0, config);
    let outcome = multiply
        .run(&[WordArg::Number(int(-1))], &mut objects)
        .unwrap();
    assert_eq!(outcome.value, int(0));
    let divide = compile_source("function f(a){ return 0/a; } f(0);");
    let mut divide = word_runner(&divide, 0, config);
    let outcome = divide
        .run(&[WordArg::Number(int(-1))], &mut objects)
        .unwrap();
    assert!(decode_double(outcome.value).is_sign_negative());
}

#[test]
fn word_runner_reports_exact_access_guard_metadata() {
    let script = compile_source("function f(a){ return a[0]; } f(0);");
    let config = WordConfig::default();
    let mut runner = word_runner(&script, 0, config);
    let mut objects = RuntimeObjects::new(config.runner);
    let array = objects.add_dense(vec![None], 1, 2).unwrap();
    let outcome = runner.run(&[WordArg::Object(array)], &mut objects).unwrap();
    assert_eq!(outcome.value, ValueBits::UNDEFINED.raw());
    assert_eq!(outcome.counters.guard_failures, 1);
    assert_eq!(outcome.access_slows.len(), 1);
    assert!(matches!(
        outcome.access_slows[0].guard,
        jsc_rs::baseline::aarch64::access::AccessGuard::Hole { .. }
    ));
    assert!(outcome.access_slows[0].slow_offset > 0);
    let site = runner
        .access_sites()
        .iter()
        .find(|site| site.kind == jsc_rs::baseline::aarch64::access::AccessKind::Load)
        .expect("access site");
    assert_eq!(outcome.access_slows[0].pc, site.pc);

    let buffer = objects.add_buffer(vec![0; 4]).unwrap();
    let view = objects
        .add_view(1, 2, TypedKind::Int32, buffer, 1, 0, true)
        .unwrap();
    objects.detach_view(view).unwrap();
    let outcome = runner.run(&[WordArg::Object(view)], &mut objects).unwrap();
    assert!(matches!(
        outcome.access_slows[0].guard,
        jsc_rs::baseline::aarch64::access::AccessGuard::Detached
    ));
}

#[test]
fn word_runner_safepoint_callback_recovers_and_accounts() {
    let script = compile_source("function f(a){ return a[0]; } f(0);");
    let config = WordConfig {
        safepoint_interval: Some(1),
        ..WordConfig::default()
    };
    let mut runner = word_runner(&script, 0, config);
    let mut objects = RuntimeObjects::new(config.runner);
    let array = objects.add_dense(vec![Some(int(1))], 1, 2).unwrap();
    let mut callback = |objects: &mut RuntimeObjects| {
        objects.mutate_dense(array, 0, Some(int(9)))?;
        Ok(())
    };
    let outcome = runner
        .run_with_safepoint_hook(&[WordArg::Object(array)], &mut objects, &mut callback)
        .unwrap();
    assert_eq!(outcome.value, int(9));
    assert!(outcome.counters.safepoints > 0);
    assert!(outcome.counters.collections > 0);
    assert!(outcome.counters.plans_compiled > 0);
}

#[test]
fn word_runner_propagates_thrown_callback() {
    let script = compile_source("function f(a){ return a[0]; } f(0);");
    let config = WordConfig {
        safepoint_interval: Some(1),
        ..WordConfig::default()
    };
    let mut runner = word_runner(&script, 0, config);
    let mut objects = RuntimeObjects::new(config.runner);
    let array = objects.add_dense(vec![Some(int(1))], 1, 2).unwrap();
    let mut callback = |_objects: &mut RuntimeObjects| {
        Err(WordError::Declined {
            pc: 0,
            reason: "callback threw",
        })
    };
    assert!(matches!(
        runner.run_with_safepoint_hook(&[WordArg::Object(array)], &mut objects, &mut callback),
        Err(WordError::Declined {
            reason: "callback threw",
            ..
        })
    ));
}

#[test]
fn word_runner_call_descriptor_handles_control_flow_merges() {
    let script = compile_source(
        "function h(x){ return x+1; } function f(g,a,b){ var x; if (b) { x=a+1; } else { x=a+2; } return g(x); } f(h,2,1);",
    );
    let config = WordConfig::default();
    let mut runner = word_runner(&script, 1, config);
    let descriptors = runner.call_descriptors();
    assert_eq!(descriptors.len(), 1);
    let descriptor = descriptors.values().next().unwrap();
    assert_eq!(descriptor.arguments.len(), 1);
    assert!(descriptor.arguments[0].home.is_some());
    assert!(!descriptor.resume_map.is_empty());
    let call_pc = descriptor.pc;
    let resume_pc = descriptor.resume_pc;

    runner
        .add_leaf(
            0xF000,
            script.function_block(0).unwrap(),
            BlockClass::Function(0),
        )
        .unwrap();
    let mut objects = RuntimeObjects::new(config.runner);
    let outcome = runner
        .run(
            &[
                WordArg::Function(0xF000),
                WordArg::Number(int(2)),
                WordArg::Number(int(1)),
            ],
            &mut objects,
        )
        .unwrap();
    assert_eq!(outcome.value, int(4));
    assert_eq!(
        runner.call_descriptors().values().next().unwrap().pc,
        call_pc
    );
    assert_eq!(
        runner.call_descriptors().values().next().unwrap().resume_pc,
        resume_pc
    );

    let outcome = runner
        .run(
            &[
                WordArg::Function(0xF000),
                WordArg::Number(int(2)),
                WordArg::Number(int(0)),
            ],
            &mut objects,
        )
        .unwrap();
    assert_eq!(outcome.value, int(5));
}

#[test]
fn word_runner_shadow_stack_self_recursion_and_limits() {
    let script =
        compile_source("function f(g,n){ if (n <= 0) return 0; return g(g,n-1); } f(f,3);");
    let config = WordConfig::default();
    let mut runner = word_runner(&script, 0, config);
    runner
        .add_leaf(
            0xF000,
            script.function_block(0).unwrap(),
            BlockClass::Function(0),
        )
        .unwrap();
    let mut objects = RuntimeObjects::new(config.runner);
    let outcome = runner
        .run(
            &[WordArg::Function(0xF000), WordArg::Number(int(3))],
            &mut objects,
        )
        .unwrap();
    assert_eq!(outcome.value, int(0));
    assert_eq!(outcome.counters.calls, 3);
    assert_eq!(outcome.counters.max_shadow_depth, 3);
    assert_eq!(outcome.counters.shadow_pushes, 3);
    assert_eq!(outcome.counters.shadow_pops, 3);

    let mut shallow = config;
    shallow.max_call_depth = 2;
    let mut limited = word_runner(&script, 0, shallow);
    limited
        .add_leaf(
            0xF000,
            script.function_block(0).unwrap(),
            BlockClass::Function(0),
        )
        .unwrap();
    assert!(matches!(
        limited.run(
            &[WordArg::Function(0xF000), WordArg::Number(int(3))],
            &mut objects
        ),
        Err(WordError::Limit {
            what: "call-depth",
            ..
        })
    ));

    let mut frames = config;
    frames.max_shadow_frames = 2;
    let mut bounded = word_runner(&script, 0, frames);
    bounded
        .add_leaf(
            0xF000,
            script.function_block(0).unwrap(),
            BlockClass::Function(0),
        )
        .unwrap();
    assert!(matches!(
        bounded.run(
            &[WordArg::Function(0xF000), WordArg::Number(int(3))],
            &mut objects
        ),
        Err(WordError::Limit {
            what: "shadow-stack",
            ..
        })
    ));
}

#[test]
fn word_runner_mutual_recursion_uses_linked_leaves() {
    let script = compile_source(
        "function ping(pong,n){ if (n <= 0) return 1; return pong(pong,n-1); } function pong(ping,n){ if (n <= 0) return 2; return ping(ping,n-1); } ping(pong,3);",
    );
    let config = WordConfig::default();
    let mut runner = word_runner(&script, 0, config);
    runner
        .add_leaf(
            0xF001,
            script.function_block(0).unwrap(),
            BlockClass::Function(0),
        )
        .unwrap();
    runner
        .add_leaf(
            0xF002,
            script.function_block(1).unwrap(),
            BlockClass::Function(1),
        )
        .unwrap();
    let mut objects = RuntimeObjects::new(config.runner);
    let outcome = runner
        .run(
            &[WordArg::Function(0xF002), WordArg::Number(int(3))],
            &mut objects,
        )
        .unwrap();
    assert_eq!(outcome.value, int(2));
    assert_eq!(outcome.counters.calls, 3);
    assert_eq!(outcome.counters.max_shadow_depth, 3);
}

#[test]
fn word_runner_effectful_hook_orders_calls_and_returns_once() {
    let script = compile_source(
        "function h(x){ return x+1; } function f(g,a){ var b=g(a); return g(b); } f(h,2);",
    );
    let config = WordConfig::default();
    let mut runner = word_runner(&script, 1, config);
    let descriptors = runner.call_descriptors().clone();
    let mut call_pcs: Vec<usize> = descriptors.keys().copied().collect();
    call_pcs.sort_unstable();
    runner
        .add_leaf(
            0xF000,
            script.function_block(0).unwrap(),
            BlockClass::Function(0),
        )
        .unwrap();
    let mut objects = RuntimeObjects::new(config.runner);
    let array = objects.add_dense(vec![Some(int(7))], 1, 2).unwrap();
    let mut events = Vec::new();
    let mut collections = 0;
    let outcome = runner
        .run_with_events(
            &[WordArg::Function(0xF000), WordArg::Number(int(2))],
            &mut objects,
            &mut |event, objects| match event {
                WordEvent::Call {
                    pc,
                    resume_pc,
                    receiver,
                    arguments,
                    ..
                } => {
                    assert_eq!(
                        descriptors.get(pc).unwrap().resume_pc,
                        *resume_pc,
                        "resume map per call site"
                    );
                    assert_eq!(*receiver, ValueBits::UNDEFINED.raw());
                    events.push(("call", *pc, arguments[0]));
                    objects.mutate_dense(array, 0, Some(int(7)))?;
                    collections += 1;
                    Ok(WordHookAction::Collect)
                }
                WordEvent::Return {
                    pc,
                    resume_pc,
                    value,
                } => {
                    assert_eq!(descriptors.get(pc).unwrap().resume_pc, *resume_pc);
                    events.push(("return", *pc, *value));
                    Ok(WordHookAction::Continue)
                }
                WordEvent::Safepoint => Ok(WordHookAction::Continue),
            },
        )
        .unwrap();
    assert_eq!(outcome.value, int(4));
    assert_eq!(collections, 2);
    assert_eq!(outcome.counters.calls, 2);
    assert_eq!(outcome.counters.returns, 2);
    assert_eq!(outcome.counters.hook_events, 4);
    assert_eq!(outcome.counters.collections, 2);
    assert_eq!(
        events,
        vec![
            ("call", call_pcs[0], int(2)),
            ("return", call_pcs[0], int(3)),
            ("call", call_pcs[1], int(3)),
            ("return", call_pcs[1], int(4)),
        ]
    );
}

#[test]
fn word_runner_hook_can_revoke_and_throw() {
    let script =
        compile_source("function h(x){ return x+1; } function f(g,a){ return g(a); } f(h,2);");
    let config = WordConfig::default();
    let mut runner = word_runner(&script, 1, config);
    runner
        .add_leaf(
            0xF000,
            script.function_block(0).unwrap(),
            BlockClass::Function(0),
        )
        .unwrap();
    let mut objects = RuntimeObjects::new(config.runner);
    let mut revoked = 0;
    let result = runner.run_with_events(
        &[WordArg::Function(0xF000), WordArg::Number(int(2))],
        &mut objects,
        &mut |event, _| match event {
            WordEvent::Call { callee, .. } => {
                revoked += 1;
                Ok(WordHookAction::Revoke(*callee))
            }
            _ => Ok(WordHookAction::Continue),
        },
    );
    assert!(matches!(result, Err(WordError::InvalidatedCode { .. })));
    assert_eq!(revoked, 1);
    assert_eq!(runner.counters().calls, 0);
    let counters = runner.counters();
    assert_eq!(counters.revoked_targets, 1);
    assert_eq!(counters.invalidations, 1);

    let mut throwing = word_runner(&script, 1, config);
    throwing
        .add_leaf(
            0xF000,
            script.function_block(0).unwrap(),
            BlockClass::Function(0),
        )
        .unwrap();
    let result = throwing.run_with_events(
        &[WordArg::Function(0xF000), WordArg::Number(int(2))],
        &mut objects,
        &mut |event, _| match event {
            WordEvent::Call { .. } => Ok(WordHookAction::Throw(WordError::Declined {
                pc: 0,
                reason: "effectful hook threw",
            })),
            _ => Ok(WordHookAction::Continue),
        },
    );
    assert!(matches!(
        result,
        Err(WordError::Declined {
            reason: "effectful hook threw",
            ..
        })
    ));
}

#[test]
fn word_runner_dense_load_snippet_reports_decoder_pcs() {
    let script = compile_source("function f(a){ return a[0]; } f(0);");
    let config = WordConfig::default();
    let mut runner = word_runner(&script, 0, config);
    let mut objects = RuntimeObjects::new(config.runner);
    let array = objects.add_dense(vec![Some(int(3))], 1, 2).unwrap();
    let outcome = runner.run(&[WordArg::Object(array)], &mut objects).unwrap();
    assert_eq!(outcome.value, int(3));
    assert_eq!(outcome.access_snippets.len(), 1);
    let snippet = &outcome.access_snippets[0];
    assert!(snippet.loaded);
    assert_eq!(snippet.steps, snippet.decoder_pcs.len());
    assert_eq!(snippet.decoder_pcs[0], 0);
    assert!(snippet.decoder_pcs.iter().all(|pc| pc % 4 == 0));
    assert!(snippet.slow_offset > 0);
    assert!(!snippet.decoder_pcs.contains(&snippet.slow_offset));
    assert_eq!(outcome.counters.snippet_loads, 1);
    assert_eq!(outcome.counters.snippet_steps, snippet.steps);

    let hole_script = compile_source("function f(a){ return a[1]; } f(0);");
    let mut hole_runner = word_runner(&hole_script, 0, config);
    let hole_array = objects.add_dense(vec![Some(int(3))], 1, 1).unwrap();
    let outcome = hole_runner
        .run(&[WordArg::Object(hole_array)], &mut objects)
        .unwrap();
    assert_eq!(outcome.value, ValueBits::UNDEFINED.raw());
    assert_eq!(outcome.access_snippets.len(), 1);
    let snippet = &outcome.access_snippets[0];
    assert!(!snippet.loaded);
    assert!(snippet.steps > 1);
    assert!(!snippet.decoder_pcs.contains(&snippet.slow_offset));
    assert_eq!(outcome.counters.snippet_loads, 0);
    assert_eq!(outcome.counters.guard_failures, 1);
}

#[test]
fn word_runner_shadow_byte_budget_tracks_peak() {
    let script =
        compile_source("function f(g,n){ if (n <= 0) return 0; return g(g,n-1); } f(f,3);");
    let config = WordConfig::default();
    let mut runner = word_runner(&script, 0, config);
    runner
        .add_leaf(
            0xF000,
            script.function_block(0).unwrap(),
            BlockClass::Function(0),
        )
        .unwrap();
    let mut objects = RuntimeObjects::new(config.runner);
    let outcome = runner
        .run(
            &[WordArg::Function(0xF000), WordArg::Number(int(3))],
            &mut objects,
        )
        .unwrap();
    let peak = outcome.counters.shadow_bytes_peak;
    assert!(peak >= outcome.counters.max_shadow_depth * 16);
    assert!(peak <= config.max_shadow_bytes);

    let mut exact = config;
    exact.max_shadow_bytes = peak;
    let mut exact_runner = word_runner(&script, 0, exact);
    exact_runner
        .add_leaf(
            0xF000,
            script.function_block(0).unwrap(),
            BlockClass::Function(0),
        )
        .unwrap();
    assert!(
        exact_runner
            .run(
                &[WordArg::Function(0xF000), WordArg::Number(int(3))],
                &mut objects
            )
            .is_ok()
    );

    let mut tight = config;
    tight.max_shadow_bytes = peak - 1;
    let mut tight_runner = word_runner(&script, 0, tight);
    tight_runner
        .add_leaf(
            0xF000,
            script.function_block(0).unwrap(),
            BlockClass::Function(0),
        )
        .unwrap();
    assert!(matches!(
        tight_runner.run(
            &[WordArg::Function(0xF000), WordArg::Number(int(3))],
            &mut objects
        ),
        Err(WordError::Limit {
            what: "shadow-stack",
            ..
        })
    ));
}

#[test]
fn word_runner_call_traces_capture_resume_and_return() {
    let script = compile_source(
        "function h(x){ return x+1; } function f(g,a){ var b=g(a); return g(b); } f(h,2);",
    );
    let config = WordConfig::default();
    let mut runner = word_runner(&script, 1, config);
    runner
        .add_leaf(
            0xF000,
            script.function_block(0).unwrap(),
            BlockClass::Function(0),
        )
        .unwrap();
    let mut objects = RuntimeObjects::new(config.runner);
    let outcome = runner
        .run(
            &[WordArg::Function(0xF000), WordArg::Number(int(2))],
            &mut objects,
        )
        .unwrap();
    assert_eq!(outcome.value, int(4));
    assert_eq!(outcome.call_traces.len(), 2);
    assert_eq!(outcome.call_traces[0].arguments, vec![int(2)]);
    assert_eq!(outcome.call_traces[1].arguments, vec![int(3)]);
    assert_eq!(outcome.call_traces[0].return_value, Some(int(3)));
    assert_eq!(outcome.call_traces[1].return_value, Some(int(4)));
    for trace in &outcome.call_traces {
        assert_eq!(trace.receiver, ValueBits::UNDEFINED.raw());
        assert!(trace.resume_live > 0);
        assert!(runner.call_descriptors().contains_key(&trace.pc));
        assert_eq!(
            runner.call_descriptors()[&trace.pc].resume_pc,
            trace.resume_pc
        );
    }
}

#[test]
fn word_runner_linked_typed_stores_and_post_store_loads() {
    let script = compile_source("function f(v,x){ v[0]=x; return v[0]; } f(0,0);");
    let config = WordConfig::default();
    let mut runner = word_runner(&script, 0, config);
    let mut objects = RuntimeObjects::new(config.runner);

    for (kind, value, expected_bytes, expected) in [
        (TypedKind::Int8, int(-5), vec![0xfb], int(-5)),
        (TypedKind::Uint8, int(200), vec![200], int(200)),
        (TypedKind::Uint8Clamped, int(300), vec![255], int(255)),
        (TypedKind::Int16, int(-1234), vec![0x2e, 0xfb], int(-1234)),
        (TypedKind::Uint16, int(60000), vec![0x60, 0xea], int(60000)),
        (
            TypedKind::Int32,
            int(-123456),
            (-123456i32).to_le_bytes().to_vec(),
            int(-123456),
        ),
        (
            TypedKind::Uint32,
            int(-1),
            vec![0xff, 0xff, 0xff, 0xff],
            double(4_294_967_295.0),
        ),
        (
            TypedKind::Float32,
            double(1.5),
            1.5f32.to_le_bytes().to_vec(),
            double(1.5),
        ),
    ] {
        let buffer = objects.add_buffer(vec![0; expected_bytes.len()]).unwrap();
        let view = objects.add_view(1, 2, kind, buffer, 1, 0, true).unwrap();
        let outcome = runner
            .run(
                &[WordArg::Object(view), WordArg::Number(value)],
                &mut objects,
            )
            .unwrap();
        assert_eq!(outcome.value, expected, "{kind:?}");
        assert_eq!(
            objects.buffer_bytes(buffer),
            Some(expected_bytes.as_slice())
        );
        assert!(outcome.counters.snippet_stores >= 1, "{kind:?}");
        assert!(outcome.counters.snippet_loads >= 1, "{kind:?}");
    }

    let float64 = objects.add_buffer(vec![0; 8]).unwrap();
    let view = objects
        .add_view(1, 2, TypedKind::Float64, float64, 1, 0, true)
        .unwrap();
    let outcome = runner
        .run(
            &[WordArg::Object(view), WordArg::Number(double(-2.25))],
            &mut objects,
        )
        .unwrap();
    assert_eq!(decode_double(outcome.value), -2.25);
    assert_eq!(
        objects.buffer_bytes(float64),
        Some((-2.25f64).to_bits().to_le_bytes().as_slice())
    );

    let dense_script = compile_source("function f(a,x){ a[0]=x; return a[0]; } f(0,0);");
    let mut dense = word_runner(&dense_script, 0, config);
    let array = objects.add_dense(vec![Some(int(1))], 1, 2).unwrap();
    let outcome = dense
        .run(
            &[WordArg::Object(array), WordArg::Number(int(7))],
            &mut objects,
        )
        .unwrap();
    assert_eq!(outcome.value, int(7));
    assert!(outcome.counters.snippet_stores >= 1);
    assert!(outcome.counters.snippet_loads >= 1);
}

#[test]
fn word_runner_store_guard_hands_off_without_partial_effect() {
    let script = compile_source("function f(v,x){ v[3]=x; return v[0]; } f(0,0);");
    let config = WordConfig::default();
    let mut runner = word_runner(&script, 0, config);
    let mut objects = RuntimeObjects::new(config.runner);
    let buffer = objects.add_buffer(vec![9]).unwrap();
    let view = objects
        .add_view(1, 2, TypedKind::Uint8, buffer, 1, 0, true)
        .unwrap();
    let outcome = runner
        .run(
            &[WordArg::Object(view), WordArg::Number(int(5))],
            &mut objects,
        )
        .unwrap();
    assert_eq!(outcome.value, int(9));
    assert_eq!(objects.buffer_bytes(buffer), Some([9].as_slice()));
    assert!(outcome.counters.guard_failures >= 1);
    assert_eq!(outcome.counters.snippet_stores, 0);
    let snippet = &outcome.access_snippets[0];
    assert!(!snippet.loaded && !snippet.stored);
    assert_eq!(
        snippet.kind,
        jsc_rs::baseline::aarch64::access::AccessKind::Store
    );
    assert!(!snippet.decoder_pcs.contains(&snippet.slow_offset));
    assert_eq!(outcome.access_slows[0].pc, snippet.pc);
}

#[test]
fn word_runner_bounded_index_modes_and_alias_order() {
    let script = compile_source("function f(v,i){ return v[i]; } f(0,0);");
    let config = WordConfig::default();
    let mut runner = word_runner(&script, 0, config);
    let mut objects = RuntimeObjects::new(config.runner);
    let buffer = objects.add_buffer(vec![10, 20, 30]).unwrap();
    let view = objects
        .add_view(1, 2, TypedKind::Uint8, buffer, 3, 0, true)
        .unwrap();
    for (index, expected, hot) in [
        (0, int(10), true),
        (2, int(30), true),
        (-1, ValueBits::UNDEFINED.raw(), false),
        (3, ValueBits::UNDEFINED.raw(), false),
        (0x7fff_ffff, ValueBits::UNDEFINED.raw(), false),
    ] {
        let outcome = runner
            .run(
                &[WordArg::Object(view), WordArg::Number(int(index))],
                &mut objects,
            )
            .unwrap();
        assert_eq!(outcome.value, expected, "index {index}");
        if hot {
            assert_eq!(outcome.counters.snippet_loads, 1, "index {index}");
        } else {
            assert_eq!(outcome.counters.snippet_loads, 0, "index {index}");
            assert_eq!(outcome.counters.guard_failures, 1, "index {index}");
        }
    }

    let fractional = runner
        .run(
            &[WordArg::Object(view), WordArg::Number(double(1.5))],
            &mut objects,
        )
        .unwrap();
    assert_eq!(fractional.value, ValueBits::UNDEFINED.raw());
    assert_eq!(fractional.counters.guard_failures, 1);

    let alias = compile_source(
        "function f(v,x,y){ v[0]=x; var a=v[0]; v[0]=y; return a*10+v[0]; } f(0,0,0);",
    );
    let mut alias = word_runner(&alias, 0, config);
    let buffer = objects.add_buffer(vec![0]).unwrap();
    let view = objects
        .add_view(1, 2, TypedKind::Uint8, buffer, 1, 0, true)
        .unwrap();
    let outcome = alias
        .run(
            &[
                WordArg::Object(view),
                WordArg::Number(int(3)),
                WordArg::Number(int(4)),
            ],
            &mut objects,
        )
        .unwrap();
    assert_eq!(outcome.value, int(34));
    assert_eq!(objects.buffer_bytes(buffer), Some([4].as_slice()));
    assert_eq!(outcome.counters.snippet_stores, 2);
    assert_eq!(outcome.counters.snippet_loads, 2);
}

#[test]
fn word_runner_tracks_view_length_and_buffer_generation() {
    let script = compile_source("function f(v,i){ return v[i]; } f(0,0);");
    let config = WordConfig::default();
    let mut runner = word_runner(&script, 0, config);
    let mut objects = RuntimeObjects::new(config.runner);
    let buffer = objects.add_buffer(vec![0, 1, 2, 3, 4, 5, 30, 40]).unwrap();
    let view = objects
        .add_tracking_view(1, 2, TypedKind::Uint8, buffer, 0, true)
        .unwrap();
    let outcome = runner
        .run(
            &[WordArg::Object(view), WordArg::Number(int(6))],
            &mut objects,
        )
        .unwrap();
    assert_eq!(outcome.value, int(30));

    objects.resize_view(view, 4).unwrap();
    let outcome = runner
        .run(
            &[WordArg::Object(view), WordArg::Number(int(6))],
            &mut objects,
        )
        .unwrap();
    assert_eq!(outcome.value, ValueBits::UNDEFINED.raw());
    assert_eq!(outcome.counters.guard_failures, 1);

    objects.resize_view(view, 8).unwrap();
    let outcome = runner
        .run(
            &[WordArg::Object(view), WordArg::Number(int(6))],
            &mut objects,
        )
        .unwrap();
    assert_eq!(outcome.value, int(30));
    assert!(outcome.counters.refreshes >= 1);

    objects.mutate_buffer(buffer, 6, 99).unwrap();
    let outcome = runner
        .run(
            &[WordArg::Object(view), WordArg::Number(int(6))],
            &mut objects,
        )
        .unwrap();
    assert_eq!(outcome.value, int(99));
    assert!(outcome.counters.refreshes >= 1);

    let store_script = compile_source("function f(v,x){ v[7]=x; return v[7]; } f(0,0);");
    let mut store = word_runner(&store_script, 0, config);
    let outcome = store
        .run(
            &[WordArg::Object(view), WordArg::Number(int(77))],
            &mut objects,
        )
        .unwrap();
    assert_eq!(outcome.value, int(77));
    assert_eq!(objects.buffer_bytes(buffer).map(|bytes| bytes[7]), Some(77));
    assert_eq!(outcome.counters.snippet_stores, 1);
    assert_eq!(outcome.counters.snippet_loads, 1);
}

#[test]
fn word_runner_call_frames_are_disjoint_and_record_arguments() {
    let script =
        compile_source("function f(g,n){ if (n <= 0) return 0; return g(g,n-1); } f(f,3);");
    let config = WordConfig::default();
    let mut runner = word_runner(&script, 0, config);
    runner
        .add_leaf(
            0xF000,
            script.function_block(0).unwrap(),
            BlockClass::Function(0),
        )
        .unwrap();
    let mut objects = RuntimeObjects::new(config.runner);
    let outcome = runner
        .run(
            &[WordArg::Function(0xF000), WordArg::Number(int(3))],
            &mut objects,
        )
        .unwrap();
    assert_eq!(outcome.call_traces.len(), 3);
    assert_eq!(outcome.stack.base, config.stack_base);
    assert_eq!(outcome.stack.top, config.stack_base);
    assert_eq!(outcome.stack.used_bytes, 0);
    assert!(outcome.stack.peak_bytes >= 3 * 16);
    assert_eq!(outcome.stack.max_depth, 3);
    let mut ranges: Vec<(u64, u64)> = outcome
        .call_traces
        .iter()
        .map(|trace| (trace.spill_base, trace.spill_end))
        .collect();
    ranges.sort_unstable();
    for (index, (base, end)) in ranges.iter().enumerate() {
        assert!(end > base);
        assert_eq!(base % 16, 0);
        assert_eq!(end % 16, 0);
        if index > 0 {
            assert_eq!(
                ranges[index - 1].1,
                *base,
                "frames must be contiguous: {ranges:?}"
            );
        }
    }
    for trace in &outcome.call_traces {
        assert_eq!(trace.frame_pointer % 16, 0);
        assert!(trace.frame_pointer < trace.spill_end);
    }
    let root = &outcome.call_traces[0];
    assert_eq!(root.receiver_slot, root.spill_base);
    assert_eq!(root.return_slot, root.spill_base + 8);
    assert_eq!(root.argument_slots.len(), 2);
    assert_eq!(
        outcome.state.memory[&root.receiver_slot],
        ValueBits::UNDEFINED.raw()
    );
    for (slot, argument) in root.argument_slots.iter().zip(&root.arguments) {
        assert_eq!(outcome.state.memory[slot], *argument);
    }
    assert_eq!(outcome.state.memory[&root.return_slot], int(0));
    let again = runner
        .run(
            &[WordArg::Function(0xF000), WordArg::Number(int(3))],
            &mut objects,
        )
        .unwrap();
    assert_eq!(again.value, int(0));
    assert_eq!(again.counters.calls, 3);
    for trace in &outcome.call_traces {
        assert!(
            trace
                .argument_slots
                .iter()
                .all(|slot| *slot >= trace.spill_base && *slot + 8 <= trace.spill_end)
        );
    }
}

#[test]
fn word_runner_restores_registers_when_nested_call_throws() {
    let script =
        compile_source("function f(g,n){ if (n <= 0) return 0; return g(g,n-1); } f(f,3);");
    let config = WordConfig::default();
    let mut runner = word_runner(&script, 0, config);
    runner
        .add_leaf(
            0xF000,
            script.function_block(0).unwrap(),
            BlockClass::Function(0),
        )
        .unwrap();
    let mut objects = RuntimeObjects::new(config.runner);
    let mut calls = 0;
    let result = runner.run_with_events(
        &[WordArg::Function(0xF000), WordArg::Number(int(3))],
        &mut objects,
        &mut |event, _| match event {
            WordEvent::Call { .. } => {
                calls += 1;
                if calls == 2 {
                    Ok(WordHookAction::Throw(WordError::Declined {
                        pc: 0,
                        reason: "nested cancellation",
                    }))
                } else {
                    Ok(WordHookAction::Continue)
                }
            }
            _ => Ok(WordHookAction::Continue),
        },
    );
    assert!(matches!(
        result,
        Err(WordError::Declined {
            reason: "nested cancellation",
            ..
        })
    ));
    assert_eq!(calls, 2);
    assert!(runner.counters().call_aborts >= 1);
    assert!(runner.counters().registers_restored > 0);
    let state = runner.last_state().expect("restored caller state");
    for register in 0..=18 {
        assert_ne!(state.x[register], 0xDEAD_BEEF_0000_0000 | register as u64);
    }
}

#[test]
fn word_runner_nested_call_crosses_safepoint() {
    let script =
        compile_source("function h(x){ return x+1; } function f(g,a){ return g(a); } f(h,2);");
    let config = WordConfig {
        safepoint_interval: Some(1),
        ..WordConfig::default()
    };
    let mut runner = word_runner(&script, 1, config);
    runner
        .add_leaf(
            0xF000,
            script.function_block(0).unwrap(),
            BlockClass::Function(0),
        )
        .unwrap();
    let mut objects = RuntimeObjects::new(config.runner);
    let mut order = Vec::new();
    let outcome = runner
        .run_with_events(
            &[WordArg::Function(0xF000), WordArg::Number(int(2))],
            &mut objects,
            &mut |event, _| match event {
                WordEvent::Call { .. } => {
                    order.push("call");
                    Ok(WordHookAction::Continue)
                }
                WordEvent::Return { .. } => {
                    order.push("return");
                    Ok(WordHookAction::Continue)
                }
                WordEvent::Safepoint => {
                    order.push("safepoint");
                    Ok(WordHookAction::Collect)
                }
            },
        )
        .unwrap();
    assert_eq!(outcome.value, int(3));
    assert!(outcome.counters.safepoints > 0);
    assert!(outcome.counters.collections > 0);
    assert_eq!(outcome.counters.calls, 1);
    assert_eq!(outcome.counters.returns, 1);
    assert_eq!(outcome.counters.call_aborts, 0);
    assert_eq!(outcome.call_traces.len(), 1);
    assert_eq!(outcome.call_traces[0].return_value, Some(int(3)));
    let call = order.iter().position(|event| *event == "call").unwrap();
    let ret = order.iter().position(|event| *event == "return").unwrap();
    assert!(order.contains(&"safepoint"));
    assert!(call < ret);
    assert_eq!(order.iter().filter(|event| **event == "return").count(), 1);
}

#[test]
fn word_runner_nested_script_body_calls_registered_leaf() {
    let script = compile_source(
        "function inc(x){ return x+1; } function loop(h,a){ var s=0,i=0; while(i<2){ s=s+h(a); i=i+1; } return s; } function f(g,h,a){ return g(h,a); } inc(0); loop(0,0); f(0,0,0);",
    );
    let config = WordConfig::default();
    let mut runner = word_runner(&script, 2, config);
    runner
        .add_leaf(
            0xF001,
            script.function_block(1).unwrap(),
            BlockClass::Function(1),
        )
        .unwrap();
    runner
        .add_leaf(
            0xF002,
            script.function_block(0).unwrap(),
            BlockClass::Function(0),
        )
        .unwrap();
    let mut objects = RuntimeObjects::new(config.runner);
    let outcome = runner
        .run(
            &[
                WordArg::Function(0xF001),
                WordArg::Function(0xF002),
                WordArg::Number(int(3)),
            ],
            &mut objects,
        )
        .unwrap();
    assert_eq!(outcome.value, int(8));
    assert_eq!(outcome.counters.calls, 3);
    assert_eq!(outcome.call_traces.len(), 3);
    assert!(
        outcome
            .call_traces
            .iter()
            .all(|trace| trace.return_value.is_some())
    );
}

#[test]
fn word_runner_recovers_nested_slow_exit_with_live_values() {
    let script = compile_source(
        "function loop(a,n){ var s=0,i=0; while(i<n){ s=s+a[i]; i=i+1; } return s; } function f(g,a,n){ return g(a,n); } loop(0,0); f(0,0,0);",
    );
    let mut config = WordConfig::default();
    config.runner.max_steps = 100_000;
    config.budget = 1;
    let mut runner = word_runner(&script, 1, config);
    runner
        .add_leaf(
            0xF001,
            script.function_block(0).unwrap(),
            BlockClass::Function(0),
        )
        .unwrap();
    let mut objects = RuntimeObjects::new(config.runner);
    let array = objects
        .add_dense(
            vec![Some(int(1)), Some(int(2)), Some(int(3)), Some(int(4))],
            1,
            2,
        )
        .unwrap();
    let outcome = runner
        .run(
            &[
                WordArg::Function(0xF001),
                WordArg::Object(array),
                WordArg::Number(int(4)),
            ],
            &mut objects,
        )
        .unwrap();
    assert_eq!(outcome.value, int(10));
    assert_eq!(outcome.counters.nested_recoveries, 1);
    assert_eq!(outcome.call_traces.len(), 1);
    let trace = &outcome.call_traces[0];
    assert!(trace.recovered);
    assert!(!trace.live_values.is_empty());
    assert_eq!(trace.return_value, Some(int(10)));
}

#[test]
fn word_runner_traces_budget_exhaustion_at_depth() {
    let script =
        compile_source("function f(g,n){ if (n <= 0) return 0; return g(g,n-1); } f(f,3);");
    let config = WordConfig {
        max_nested_steps: 1,
        ..WordConfig::default()
    };
    let mut runner = word_runner(&script, 0, config);
    runner
        .add_leaf(
            0xF000,
            script.function_block(0).unwrap(),
            BlockClass::Function(0),
        )
        .unwrap();
    let mut objects = RuntimeObjects::new(config.runner);
    let result = runner.run(
        &[WordArg::Function(0xF000), WordArg::Number(int(3))],
        &mut objects,
    );
    assert!(matches!(
        result,
        Err(WordError::Limit { .. }) | Err(WordError::StepLimit { .. })
    ));
    assert!(runner.counters().budget_exhaustions > 0);
    assert!(runner.counters().max_budget_depth >= 1);
    assert!(runner.last_state().is_some());
}

#[test]
fn word_runner_rejects_malformed_stack_base() {
    let script =
        compile_source("function h(x){ return x+1; } function f(g,a){ return g(a); } f(h,2);");
    for base in [0x1008, 0x1000] {
        let config = WordConfig {
            stack_base: base,
            ..WordConfig::default()
        };
        let mut runner = word_runner(&script, 1, config);
        runner
            .add_leaf(
                0xF000,
                script.function_block(0).unwrap(),
                BlockClass::Function(0),
            )
            .unwrap();
        let mut objects = RuntimeObjects::new(config.runner);
        assert!(matches!(
            runner.run(
                &[WordArg::Function(0xF000), WordArg::Number(int(2))],
                &mut objects
            ),
            Err(WordError::MalformedFrame { .. })
        ));
    }
}

#[test]
fn word_runner_refreshes_descriptor_after_call_mutation() {
    let script = compile_source(
        "function h(x){ return x+1; } function f(a,g){ var z=a[0]; var y=g(1); return z+a[0]+y; } f(0,0);",
    );
    let config = WordConfig::default();
    let mut runner = word_runner(&script, 1, config);
    runner
        .add_leaf(
            0xF000,
            script.function_block(0).unwrap(),
            BlockClass::Function(0),
        )
        .unwrap();
    let mut objects = RuntimeObjects::new(config.runner);
    let array = objects.add_dense(vec![Some(int(1))], 1, 2).unwrap();
    let outcome = runner
        .run_with_events(
            &[WordArg::Object(array), WordArg::Function(0xF000)],
            &mut objects,
            &mut |event, objects| {
                if matches!(event, WordEvent::Call { .. }) {
                    objects.mutate_dense(array, 0, Some(int(9)))?;
                    Ok(WordHookAction::Continue)
                } else {
                    Ok(WordHookAction::Continue)
                }
            },
        )
        .unwrap();
    assert_eq!(outcome.value, int(12));
    assert!(outcome.counters.plans_compiled >= 2);
    assert_eq!(outcome.counters.hot_loads, 2);
    assert_eq!(outcome.counters.safepoints, 0);
}

#[test]
fn word_runner_call_trace_matches_independent_loop_semantics() {
    let script = compile_source(
        "function h(x){ return x+2; } function f(g,a,n){ var s=0,i=0; while(i<n){ s=s+g(a[i]); i=i+1; } return s; } f(0,0,0);",
    );
    let config = WordConfig::default();
    let mut runner = word_runner(&script, 1, config);
    runner
        .add_leaf(
            0xF000,
            script.function_block(0).unwrap(),
            BlockClass::Function(0),
        )
        .unwrap();
    let mut objects = RuntimeObjects::new(config.runner);
    let values = [1, 2, 3];
    let array = objects
        .add_dense(values.iter().map(|value| Some(int(*value))).collect(), 1, 2)
        .unwrap();
    let outcome = runner
        .run(
            &[
                WordArg::Function(0xF000),
                WordArg::Object(array),
                WordArg::Number(int(3)),
            ],
            &mut objects,
        )
        .unwrap();
    let expected: i32 = values.iter().map(|value| value + 2).sum();
    assert_eq!(outcome.value, int(expected));
    assert_eq!(outcome.call_traces.len(), 3);
    let traced: Vec<i32> = outcome
        .call_traces
        .iter()
        .filter_map(|trace| {
            trace
                .return_value
                .map(|value| ValueBits::from_raw(value).as_i32().unwrap())
        })
        .collect();
    assert_eq!(traced, vec![3, 4, 5]);
}

#[test]
fn word_runner_typed_store_admission_and_dense_store_decline() {
    let script = compile_source("function f(v,x){ v[0]=x; return 2; } f(0,0);");
    let config = WordConfig::default();
    let mut runner = word_runner(&script, 0, config);
    let mut objects = RuntimeObjects::new(config.runner);
    let buffer = objects.add_buffer(vec![0]).unwrap();
    let view = objects
        .add_view(1, 2, TypedKind::Int8, buffer, 1, 0, true)
        .unwrap();
    let outcome = runner
        .run(
            &[WordArg::Object(view), WordArg::Number(double(2.5))],
            &mut objects,
        )
        .unwrap();
    assert_eq!(outcome.value, int(2));
    assert_eq!(objects.buffer_bytes(buffer), Some([2].as_slice()));
    assert_eq!(outcome.counters.hot_stores, 0);
    assert_eq!(outcome.counters.slow_stores, 1);
    assert_eq!(outcome.counters.guard_failures, 1);

    let dense_script = compile_source("function f(a,x){ a[0]=x; return 1; } f(0,0);");
    let mut dense = word_runner(&dense_script, 0, config);
    let array = objects.add_dense(vec![Some(int(4))], 1, 2).unwrap();
    assert!(matches!(
        dense.run(
            &[WordArg::Object(array), WordArg::Number(double(1.5))],
            &mut objects
        ),
        Err(WordError::Runner(_))
    ));
}

#[test]
fn word_runner_nested_call_target_check_stops_at_callee() {
    let script = compile_source(
        "function h(x){ return x+1; } function loop(g,a){ return g(a); } function f(g,a){ return g(g,a); } h(0); loop(0,0); f(0,0);",
    );
    let config = WordConfig::default();
    let mut runner = word_runner(&script, 2, config);
    runner
        .add_leaf(
            0xF001,
            script.function_block(1).unwrap(),
            BlockClass::Function(1),
        )
        .unwrap();
    let mut objects = RuntimeObjects::new(config.runner);
    let result = runner.run(
        &[WordArg::Function(0xF001), WordArg::Number(0x7777)],
        &mut objects,
    );
    assert!(matches!(result, Err(WordError::CallDeclined { .. })));
    assert_eq!(runner.counters().call_aborts, 1);
    assert!(runner.last_state().is_some());
}

#[test]
fn word_runner_access_trace_matches_bytecode_reference() {
    let script = compile_source(
        "function f(a,n){ var s=0,i=0; while(i<n){ s=s+a[i]; a[i]=s; i=i+1; } return s; } f(0,3);",
    );
    let config = WordConfig::default();
    let mut word = word_runner(&script, 0, config);
    let mut bytecode = bytecode_runner(&script, 0, config.runner);
    let mut objects = RuntimeObjects::new(config.runner);
    let word_array = objects
        .add_dense(vec![Some(int(1)), Some(int(2)), Some(int(3))], 1, 2)
        .unwrap();
    let bytecode_array = objects
        .add_dense(vec![Some(int(1)), Some(int(2)), Some(int(3))], 1, 2)
        .unwrap();
    let word_outcome = word
        .run(
            &[WordArg::Object(word_array), WordArg::Number(int(3))],
            &mut objects,
        )
        .unwrap();
    let bytecode_outcome = bytecode
        .run(
            &[RunnerArg::Object(bytecode_array), RunnerArg::Number(int(3))],
            &mut objects,
        )
        .unwrap();
    assert_eq!(word_outcome.value, bytecode_outcome.value);
    assert_eq!(word_outcome.value, int(6));
    assert_eq!(word_outcome.counters.hot_loads, 3);
    assert_eq!(word_outcome.counters.hot_stores, 3);
    assert_eq!(bytecode_outcome.counters.hot_loads, 3);
    assert_eq!(bytecode_outcome.counters.hot_stores, 3);
    for index in 0..3 {
        assert_eq!(
            objects.load(word_array, int(index)).unwrap(),
            objects.load(bytecode_array, int(index)).unwrap(),
            "element {index}"
        );
    }
    assert_eq!(objects.load(word_array, int(2)).unwrap(), int(6));
}
