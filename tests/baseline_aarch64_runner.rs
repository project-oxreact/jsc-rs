// SPDX-License-Identifier: BSD-3-Clause
// Original Rust test suite (see LICENSE).

//! Bounded runner tests over real frontend function bytecode.

use jsc_rs::baseline::aarch64::access::TypedKind;
use jsc_rs::baseline::aarch64::runner::{
    RunnerArg, RunnerConfig, RunnerError, RuntimeObjects, ScriptRunner,
};
use jsc_rs::baseline::aarch64::script::BlockClass;
use jsc_rs::compiler::{Script, compile};
use jsc_rs::heap::{Handle, Heap, Trace, Tracer};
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

fn make_runner(script: &Script, config: RunnerConfig) -> ScriptRunner<'_> {
    ScriptRunner::new(
        script.function_block(0).unwrap(),
        BlockClass::Function(0),
        config,
    )
    .unwrap()
}

#[test]
fn runner_dense_loop_is_matched_and_repeatable() {
    let script = compile_source(
        "function f(a,n){ var s=0,i=0; while(i<n){ s=s+a[i]; i=i+1; } return s; } f(0,3);",
    );
    let config = RunnerConfig::default();
    let mut runner = make_runner(&script, config);
    let mut objects = RuntimeObjects::new(config);
    let array = objects
        .add_dense(vec![Some(int(1)), Some(int(2)), Some(int(3))], 1, 2)
        .unwrap();
    let args = [RunnerArg::Object(array), RunnerArg::Number(int(3))];
    for _ in 0..3 {
        let outcome = runner.run(&args, &mut objects).unwrap();
        assert_eq!(outcome.value, int(6));
        assert_eq!(outcome.counters.hot_loads, 3);
        assert_eq!(outcome.counters.slow_loads, 0);
        assert_eq!(outcome.counters.guard_failures, 0);
    }

    let mut fallback_config = config;
    fallback_config.force_fallback = true;
    let mut fallback = make_runner(&script, fallback_config);
    let outcome = fallback.run(&args, &mut objects).unwrap();
    assert_eq!(outcome.value, int(6));
    assert_eq!(outcome.counters.slow_loads, 3);
    assert_eq!(outcome.counters.hot_loads, 0);
}

#[test]
fn runner_dense_store_loop_mutates_objects() {
    let script = compile_source(
        "function f(a,n){ var i=0; while(i<n){ a[i]=i+1; i=i+1; } return a[2]; } f(0,3);",
    );
    let config = RunnerConfig::default();
    let mut runner = make_runner(&script, config);
    let mut objects = RuntimeObjects::new(config);
    let array = objects.add_dense(vec![None, None, None], 1, 2).unwrap();
    let outcome = runner
        .run(
            &[RunnerArg::Object(array), RunnerArg::Number(int(3))],
            &mut objects,
        )
        .unwrap();
    assert_eq!(outcome.value, int(3));
    assert_eq!(outcome.counters.hot_stores, 3);
    assert_eq!(outcome.counters.hot_loads, 1);
    assert_eq!(objects.load(array, int(0)).unwrap(), int(1));
    assert_eq!(objects.load(array, int(1)).unwrap(), int(2));
    assert_eq!(objects.load(array, int(2)).unwrap(), int(3));
}

#[test]
fn runner_typed_views_match_real_bytecode() {
    let script = compile_source(
        "function f(v,n){ var s=0,i=0; while(i<n){ s=s+v[i]; i=i+1; } return s; } f(0,3);",
    );
    let config = RunnerConfig::default();
    let mut runner = make_runner(&script, config);
    let mut objects = RuntimeObjects::new(config);
    let buffer = objects.add_buffer(vec![1, 2, 3]).unwrap();
    let int8 = objects
        .add_view(1, 2, TypedKind::Int8, buffer, 3, 0, true)
        .unwrap();
    let outcome = runner
        .run(
            &[RunnerArg::Object(int8), RunnerArg::Number(int(3))],
            &mut objects,
        )
        .unwrap();
    assert_eq!(outcome.value, int(6));
    assert_eq!(outcome.counters.hot_loads, 3);

    let float_buffer = objects
        .add_buffer(
            [1.5f32, 2.5, 3.5]
                .iter()
                .flat_map(|value| value.to_bits().to_le_bytes())
                .collect(),
        )
        .unwrap();
    let float32 = objects
        .add_view(1, 2, TypedKind::Float32, float_buffer, 3, 0, true)
        .unwrap();
    let outcome = runner
        .run(
            &[RunnerArg::Object(float32), RunnerArg::Number(int(3))],
            &mut objects,
        )
        .unwrap();
    assert_eq!(decode_double(outcome.value), 7.5);
}

#[test]
fn runner_typed_store_clamps_numbers_and_refreshes() {
    let script = compile_source("function f(v,x){ v[0]=x; return v[0]; } f(0,0);");
    let config = RunnerConfig::default();
    let mut runner = make_runner(&script, config);
    let mut objects = RuntimeObjects::new(config);
    let buffer = objects.add_buffer(vec![0]).unwrap();
    let clamped = objects
        .add_view(1, 2, TypedKind::Uint8Clamped, buffer, 1, 0, true)
        .unwrap();
    let outcome = runner
        .run(
            &[RunnerArg::Object(clamped), RunnerArg::Number(double(300.7))],
            &mut objects,
        )
        .unwrap();
    assert_eq!(outcome.value, int(255));
    assert_eq!(outcome.counters.slow_stores, 1);
    assert_eq!(buffer_bytes(&objects, buffer), &[255]);

    let int_buffer = objects.add_buffer(vec![0]).unwrap();
    let int8 = objects
        .add_view(1, 2, TypedKind::Int8, int_buffer, 1, 0, true)
        .unwrap();
    let outcome = runner
        .run(
            &[RunnerArg::Object(int8), RunnerArg::Number(double(257.9))],
            &mut objects,
        )
        .unwrap();
    assert_eq!(outcome.value, int(1));

    let float_buffer = objects.add_buffer(vec![0; 4]).unwrap();
    let float32 = objects
        .add_view(1, 2, TypedKind::Float32, float_buffer, 1, 0, true)
        .unwrap();
    let outcome = runner
        .run(
            &[RunnerArg::Object(float32), RunnerArg::Number(double(1.1))],
            &mut objects,
        )
        .unwrap();
    assert_eq!(decode_double(outcome.value), f64::from(1.1f32));

    let nan_buffer = objects.add_buffer(vec![0; 4]).unwrap();
    let nan_view = objects
        .add_view(1, 2, TypedKind::Float32, nan_buffer, 1, 0, true)
        .unwrap();
    let outcome = runner
        .run(
            &[
                RunnerArg::Object(nan_view),
                RunnerArg::Number(double(f64::NAN)),
            ],
            &mut objects,
        )
        .unwrap();
    assert!(decode_double(outcome.value).is_nan());
    assert_eq!(outcome.counters.slow_stores, 1);
}

fn buffer_bytes(objects: &RuntimeObjects, id: u32) -> &[u8] {
    objects.buffer_bytes(id).unwrap()
}

#[test]
fn runner_aliases_share_live_buffer_bytes() {
    let script = compile_source("function f(a,b){ a[0]=0x01020304; return b[1]; } f(0,0);");
    let config = RunnerConfig::default();
    let mut runner = make_runner(&script, config);
    let mut objects = RuntimeObjects::new(config);
    let buffer = objects.add_buffer(vec![0; 4]).unwrap();
    let word = objects
        .add_view(1, 2, TypedKind::Int32, buffer, 1, 0, true)
        .unwrap();
    let byte = objects
        .add_view(1, 2, TypedKind::Uint8, buffer, 4, 0, true)
        .unwrap();
    let outcome = runner
        .run(
            &[RunnerArg::Object(word), RunnerArg::Object(byte)],
            &mut objects,
        )
        .unwrap();
    assert_eq!(outcome.value, int(3));
    assert_eq!(buffer_bytes(&objects, buffer), &[4, 3, 2, 1]);
}

#[test]
fn runner_subnormal_and_nan_loads_are_exact() {
    let script = compile_source("function f(v){ return v[0]; } f(0);");
    let config = RunnerConfig::default();
    let mut runner = make_runner(&script, config);
    let mut objects = RuntimeObjects::new(config);
    let subnormal = objects.add_buffer(1u32.to_le_bytes().to_vec()).unwrap();
    let view = objects
        .add_view(1, 2, TypedKind::Float32, subnormal, 1, 0, true)
        .unwrap();
    let outcome = runner
        .run(&[RunnerArg::Object(view)], &mut objects)
        .unwrap();
    assert_eq!(decode_double(outcome.value), f64::from(f32::from_bits(1)));
    assert_eq!(outcome.counters.hot_loads, 1);

    let nan_buffer = objects
        .add_buffer(0x7fc0_0000u32.to_le_bytes().to_vec())
        .unwrap();
    let nan_view = objects
        .add_view(1, 2, TypedKind::Float32, nan_buffer, 1, 0, true)
        .unwrap();
    let outcome = runner
        .run(&[RunnerArg::Object(nan_view)], &mut objects)
        .unwrap();
    assert!(decode_double(outcome.value).is_nan());
    assert_eq!(outcome.counters.slow_loads, 1);
}

#[test]
fn runner_fallback_captures_exact_pre_op_state_and_refreshes() {
    let script = compile_source("function f(a){ return a[0]; } f(0);");
    let config = RunnerConfig::default();
    let mut runner = make_runner(&script, config);
    let mut objects = RuntimeObjects::new(config);
    let array = objects.add_dense(vec![None], 1, 2).unwrap();
    let args = [RunnerArg::Object(array)];
    let outcome = runner.run(&args, &mut objects).unwrap();
    assert_eq!(outcome.value, ValueBits::UNDEFINED.raw());
    assert_eq!(outcome.counters.slow_loads, 1);
    assert_eq!(outcome.counters.guard_failures, 1);
    let site = runner
        .access_sites()
        .find(|site| site.kind == jsc_rs::baseline::aarch64::access::AccessKind::Load)
        .expect("access site");
    assert_eq!(outcome.slow_events.len(), 1);
    assert_eq!(outcome.slow_events[0].pc, site.pc);
    assert!(!outcome.slow_events[0].live.is_empty());

    objects.mutate_dense(array, 0, Some(int(9))).unwrap();
    let outcome = runner.run(&args, &mut objects).unwrap();
    assert_eq!(outcome.value, int(9));
    assert!(outcome.counters.refreshes >= 1);
    assert_eq!(outcome.counters.hot_loads, 1);

    objects.collector_safepoint();
    let outcome = runner.run(&args, &mut objects).unwrap();
    assert_eq!(outcome.value, int(9));
    assert!(outcome.counters.refreshes >= 1);
}

#[test]
fn runner_safepoint_callback_recovers() {
    let script = compile_source(
        "function f(a,n){ var s=0,i=0; while(i<n){ s=s+a[1]; i=i+1; } return s; } f(0,3);",
    );
    let config = RunnerConfig {
        safepoint_interval: Some(2),
        ..RunnerConfig::default()
    };
    let mut runner = make_runner(&script, config);
    let mut objects = RuntimeObjects::new(config);
    let array = objects
        .add_dense(vec![Some(int(1)), Some(int(5)), Some(int(3))], 1, 2)
        .unwrap();
    let mut callback = |objects: &mut RuntimeObjects| {
        objects.collector_safepoint();
    };
    let outcome = runner
        .run_with_hook(
            &[RunnerArg::Object(array), RunnerArg::Number(int(3))],
            &mut objects,
            &mut callback,
        )
        .unwrap();
    assert_eq!(outcome.value, int(15));
    assert!(outcome.counters.safepoints > 0);
    assert!(outcome.counters.plans_compiled > 1);
}

#[test]
fn runner_limits_are_checked() {
    let script = compile_source("function f(a){ return a[0]; } f(0);");
    let config = RunnerConfig {
        max_steps: 1,
        ..RunnerConfig::default()
    };
    let mut limited = make_runner(&script, config);
    let mut objects = RuntimeObjects::new(config);
    let array = objects.add_dense(vec![Some(int(1))], 1, 2).unwrap();
    assert!(matches!(
        limited.run(&[RunnerArg::Object(array)], &mut objects),
        Err(RunnerError::StepLimit { .. })
    ));

    let config = RunnerConfig {
        max_objects: 1,
        ..RunnerConfig::default()
    };
    let mut objects = RuntimeObjects::new(config);
    assert!(objects.add_dense(vec![Some(int(1))], 1, 2).is_ok());
    assert!(objects.add_dense(vec![Some(int(2))], 1, 2).is_err());

    let config = RunnerConfig {
        max_buffer_bytes: 2,
        ..RunnerConfig::default()
    };
    let mut objects = RuntimeObjects::new(config);
    assert!(objects.add_buffer(vec![0; 3]).is_err());

    let config = RunnerConfig {
        max_instructions: 1,
        ..RunnerConfig::default()
    };
    assert!(
        ScriptRunner::new(
            script.function_block(0).unwrap(),
            BlockClass::Function(0),
            config
        )
        .is_err()
    );
}

struct Probe {
    edges: Vec<Handle>,
}

impl Trace for Probe {
    fn trace(&self, tracer: &mut Tracer<'_, Self>) {
        for edge in &self.edges {
            tracer.visit(*edge);
        }
    }
}

#[test]
fn runner_executes_between_collector_probes() {
    let script = compile_source(
        "function f(a,n){ var s=0,i=0; while(i<n){ s=s+a[i]; i=i+1; } return s; } f(0,2);",
    );
    let config = RunnerConfig::default();
    let mut runner = make_runner(&script, config);
    let mut objects = RuntimeObjects::new(config);
    let array = objects
        .add_dense(vec![Some(int(4)), Some(int(5))], 1, 2)
        .unwrap();
    let args = [RunnerArg::Object(array), RunnerArg::Number(int(2))];

    let mut heap: Heap<Probe> = Heap::new();
    let leaf = heap.alloc(Probe { edges: Vec::new() }).unwrap();
    let root = heap.alloc(Probe { edges: vec![leaf] }).unwrap();
    let root_id = heap.add_root(root).unwrap();
    let leaf_weak = heap.new_weak(leaf).unwrap();

    let outcome = runner.run(&args, &mut objects).unwrap();
    assert_eq!(outcome.value, int(9));
    let collection = heap.collect();
    assert_eq!(collection.freed_cells, 0);
    assert_eq!(collection.stale_edges, 0);
    assert!(heap.contains(root) && heap.contains(leaf));
    assert!(heap.weak_get(leaf_weak).unwrap().is_some());

    heap.remove_root(root_id).unwrap();
    let collection = heap.collect();
    assert_eq!(collection.freed_cells, 2);
    assert!(heap.weak_get(leaf_weak).unwrap().is_none());
}

#[test]
fn runner_preserves_negative_zero_in_integer_products() {
    let script = compile_source("function f(a,b){ return a*b; } f(0,-1);");
    let config = RunnerConfig::default();
    let mut runner = make_runner(&script, config);
    let mut objects = RuntimeObjects::new(config);
    for (a, b) in [(0, -1), (i32::MIN, 0)] {
        let args = [RunnerArg::Number(int(a)), RunnerArg::Number(int(b))];
        let result = runner.run(&args, &mut objects).unwrap();
        assert_eq!(decode_double(result.value).to_bits(), (-0.0f64).to_bits());
    }
}
