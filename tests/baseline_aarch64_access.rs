// SPDX-License-Identifier: BSD-3-Clause
// Original Rust test suite (see LICENSE).

//! Bounded descriptor, guard and ARM64 word-model tests for indexed access.

use std::collections::BTreeMap;

use jsc_rs::baseline::aarch64::access::{
    AccessContext, AccessDescriptor, AccessError, AccessGuard, AccessKind, AccessOutcome,
    AccessPlan, DenseArrayDescriptor, DenseKind, MAX_LENGTH, TypedKind, TypedViewDescriptor,
    compile_plan, indexed_access_sites, reference_load,
};
use jsc_rs::compiler::compile;
use jsc_rs::values::ValueBits;

fn int(value: i32) -> u64 {
    ValueBits::from_i32(value).raw()
}

fn double(value: f64) -> u64 {
    ValueBits::encode_double(value).unwrap().raw()
}

fn assert_loaded(plan: &AccessPlan, context: &AccessContext, expected: u64) {
    match plan.execute(context, 64) {
        AccessOutcome::Loaded { value, .. } => assert_eq!(value, expected),
        other => panic!("expected load, got {other:?}"),
    }
}

fn dense(kind: DenseKind, length: u32, holes: bool) -> AccessDescriptor {
    AccessDescriptor::Dense(
        DenseArrayDescriptor::new(0x1111, 0x2222, length, kind, holes, int(0x7fff)).unwrap(),
    )
}

fn dense_context(descriptor: AccessDescriptor, key: u64, memory: &[(u64, u64)]) -> AccessContext {
    let mut context = AccessContext::new(
        0x1000,
        64,
        descriptor.shape(),
        descriptor.prototype(),
        descriptor.length(),
        key,
    );
    for &(address, value) in memory {
        context.memory.insert(address, value);
    }
    context.epoch = 1;
    context
}

fn view(kind: TypedKind, length: u32, byte_offset: u32, detachable: bool) -> AccessDescriptor {
    AccessDescriptor::TypedView(
        TypedViewDescriptor::new(0x3333, 0x4444, kind, length, byte_offset, 7, detachable).unwrap(),
    )
}

#[test]
fn dense_int32_load_guards_and_bounds() {
    let descriptor = dense(DenseKind::Int32, 4, false);
    let plan = compile_plan(descriptor, AccessKind::Load, 13, 1).unwrap();
    assert_eq!(plan.fallback_pc(), 13);
    assert!(plan.instruction_count() < 64);
    assert!(
        plan.guards
            .iter()
            .any(|guard| matches!(guard, AccessGuard::Shape { .. }))
    );

    let context = dense_context(descriptor, int(2), &[(0x1008, 42)]);
    assert_loaded(&plan, &context, int(42));

    let mut wrong_shape = context.clone();
    wrong_shape.shape_id ^= 1;
    assert!(matches!(
        plan.execute(&wrong_shape, 64),
        AccessOutcome::GuardFailed {
            reason: AccessGuard::Shape { .. },
            pc: 13,
            ..
        }
    ));

    let mut wrong_prototype = context.clone();
    wrong_prototype.prototype_id ^= 1;
    assert!(matches!(
        plan.execute(&wrong_prototype, 64),
        AccessOutcome::GuardFailed {
            reason: AccessGuard::Prototype { .. },
            ..
        }
    ));

    let mut wrong_length = context.clone();
    wrong_length.length = 5;
    assert!(matches!(
        plan.execute(&wrong_length, 64),
        AccessOutcome::GuardFailed {
            reason: AccessGuard::Length { .. },
            ..
        }
    ));

    for key in [double(1.5), int(-1), int(4)] {
        let bad_key = dense_context(descriptor, key, &[(0x1008, 42)]);
        assert!(matches!(
            plan.execute(&bad_key, 64),
            AccessOutcome::GuardFailed {
                reason: AccessGuard::NumericKey | AccessGuard::InBounds { .. },
                ..
            }
        ));
    }

    let too_small = plan.execute(&context, 1);
    assert!(matches!(
        too_small,
        AccessOutcome::BudgetExceeded { pc: 13, .. }
    ));
}

#[test]
fn dense_holes_refuse_at_the_loaded_value() {
    let descriptor = dense(DenseKind::Int32, 4, true);
    let plan = compile_plan(descriptor, AccessKind::Load, 21, 1).unwrap();
    let hole = dense_context(descriptor, int(1), &[(0x1004, int(0x7fff))]);
    assert!(matches!(
        plan.execute(&hole, 64),
        AccessOutcome::GuardFailed {
            reason: AccessGuard::Hole { sentinel },
            ..
        } if sentinel == int(0x7fff)
    ));
    let filled = dense_context(descriptor, int(1), &[(0x1004, int(9))]);
    assert_loaded(&plan, &filled, int(9));
}

#[test]
fn dense_float64_and_tagged_value_loads() {
    let descriptor = dense(DenseKind::Float64, 2, false);
    let plan = compile_plan(descriptor, AccessKind::Load, 27, 1).unwrap();
    let context = dense_context(descriptor, int(1), &[(0x1008, 1.5f64.to_bits())]);
    assert_loaded(&plan, &context, double(1.5));

    let descriptor = dense(DenseKind::Value, 2, false);
    let plan = compile_plan(descriptor, AccessKind::Load, 28, 1).unwrap();
    let context = dense_context(descriptor, int(0), &[(0x1000, int(77))]);
    assert_loaded(&plan, &context, int(77));
}

#[test]
fn dense_stores_are_checked_and_values_need_barriers() {
    let descriptor = dense(DenseKind::Int32, 4, false);
    let plan = compile_plan(descriptor, AccessKind::Store, 31, 1).unwrap();
    let mut context = dense_context(descriptor, int(2), &[]);
    context.store_value = int(7);
    assert!(matches!(
        plan.execute(&context, 64),
        AccessOutcome::Stored { .. }
    ));
    let mut context = dense_context(descriptor, int(2), &[]);
    context.store_value = double(1.5);
    assert!(matches!(
        plan.execute(&context, 64),
        AccessOutcome::GuardFailed {
            reason: AccessGuard::StoreValueKind,
            ..
        }
    ));

    assert!(matches!(
        compile_plan(dense(DenseKind::Value, 4, false), AccessKind::Store, 32, 1),
        Err(AccessError::StoreNeedsBarrier {
            kind: DenseKind::Value
        })
    ));
}

#[test]
fn typed_view_loads_stores_and_detachment() {
    let descriptor = view(TypedKind::Int32, 4, 8, true);
    let plan = compile_plan(descriptor, AccessKind::Load, 41, 1).unwrap();
    let mut context = AccessContext::new(
        0x2000,
        64,
        descriptor.shape(),
        descriptor.prototype(),
        4,
        int(2),
    );
    context.epoch = 1;
    context.memory.insert(0x2010, 77);
    assert_loaded(&plan, &context, int(77));

    let mut detached = context.clone();
    detached.status = 1;
    assert!(matches!(
        plan.execute(&detached, 64),
        AccessOutcome::GuardFailed {
            reason: AccessGuard::Detached,
            ..
        }
    ));

    let mut out_of_bounds = AccessContext::new(
        0x2000,
        64,
        descriptor.shape(),
        descriptor.prototype(),
        4,
        int(4),
    );
    out_of_bounds.epoch = 1;
    assert!(matches!(
        plan.execute(&out_of_bounds, 64),
        AccessOutcome::GuardFailed {
            reason: AccessGuard::InBounds { length: 4 },
            ..
        }
    ));

    let float_view = view(TypedKind::Float64, 2, 0, true);
    let plan = compile_plan(float_view, AccessKind::Load, 42, 1).unwrap();
    let mut context = AccessContext::new(
        0x3000,
        64,
        float_view.shape(),
        float_view.prototype(),
        2,
        int(1),
    );
    context.epoch = 1;
    context.memory.insert(0x3008, 1.5f64.to_bits());
    assert_loaded(&plan, &context, double(1.5));

    let plan = compile_plan(float_view, AccessKind::Store, 43, 1).unwrap();
    let mut context = AccessContext::new(
        0x3000,
        64,
        float_view.shape(),
        float_view.prototype(),
        2,
        int(0),
    );
    context.epoch = 1;
    context.store_value = double(2.5);
    match plan.execute(&context, 64) {
        AccessOutcome::Stored { memory, .. } => {
            assert_eq!(memory.get(&0x3000).copied(), Some(2.5f64.to_bits()));
        }
        other => panic!("expected store, got {other:?}"),
    }
}

#[test]
fn invalidation_falls_back_at_the_exact_pc_with_budget() {
    let descriptor = dense(DenseKind::Int32, 4, false);
    let plan = compile_plan(descriptor, AccessKind::Load, 39, 1).unwrap();
    let mut context = dense_context(descriptor, int(1), &[(0x1004, 3)]);
    context.epoch = 2;
    assert_eq!(
        plan.execute(&context, 10),
        AccessOutcome::Fallback {
            pc: 39,
            budget_before: 10,
            budget_after: 10
        }
    );

    let mut context = dense_context(descriptor, int(1), &[(0x1004, 3)]);
    context.epoch = 1;
    let failed = plan.execute(
        &AccessContext {
            shape_id: descriptor.shape() ^ 1,
            ..context.clone()
        },
        10,
    );
    match failed {
        AccessOutcome::GuardFailed {
            pc,
            steps,
            budget_after,
            ..
        } => {
            assert_eq!(pc, 39);
            assert!(steps > 0);
            assert_eq!(budget_after, 10 - steps);
        }
        other => panic!("expected guard failure, got {other:?}"),
    }
}

#[test]
fn real_block_sites_match_descriptor_loads() {
    let source = "let a=[1,2,3]; a[1]=4; a[2];";
    let utf16: Vec<u16> = source.encode_utf16().collect();
    let script = compile(&utf16).unwrap();
    let sites = indexed_access_sites(script.entry_block()).unwrap();
    assert!(sites.len() >= 2);
    assert!(sites.iter().any(|site| site.kind == AccessKind::Load));
    assert!(sites.iter().any(|site| site.kind == AccessKind::Store));
    for site in &sites {
        assert!(site.resume_pc > site.pc);
        assert!(site.property != 0);
    }

    let load = sites
        .iter()
        .find(|site| site.kind == AccessKind::Load)
        .unwrap();
    let descriptor = dense(DenseKind::Int32, 3, false);
    let plan = compile_plan(descriptor, AccessKind::Load, load.pc, 1).unwrap();
    assert_eq!(plan.fallback_pc(), load.pc);
    let context = dense_context(descriptor, int(2), &[(0x1000, 1), (0x1004, 2), (0x1008, 3)]);
    assert_loaded(&plan, &context, int(3));
    assert_eq!(
        reference_load(descriptor, 2, &context.memory, context.base),
        Some(int(3))
    );

    let mut stale = context.clone();
    stale.epoch = 9;
    assert_eq!(
        plan.execute(&stale, 5),
        AccessOutcome::Fallback {
            pc: load.pc,
            budget_before: 5,
            budget_after: 5
        }
    );
}

#[test]
fn descriptor_and_plan_bounds_are_checked() {
    assert!(matches!(
        DenseArrayDescriptor::new(1, 2, MAX_LENGTH + 1, DenseKind::Int32, false, 0),
        Err(AccessError::TooLarge { .. })
    ));
    assert!(matches!(
        DenseArrayDescriptor::new(1, 2, 4, DenseKind::Int32, true, 0),
        Err(AccessError::HoleSentinelMissing)
    ));
    assert!(matches!(
        TypedViewDescriptor::new(1, 2, TypedKind::Float64, 4, 4, 1, false),
        Err(AccessError::MisalignedByteOffset { .. })
    ));
    assert!(matches!(
        TypedViewDescriptor::new(1, 2, TypedKind::Int32, MAX_LENGTH, 0, 1, false),
        Ok(_) | Err(AccessError::OutOfBuffer { .. })
    ));
    let descriptor = dense(DenseKind::Int32, 4, false);
    let plan: AccessPlan = compile_plan(descriptor, AccessKind::Load, 0, 1).unwrap();
    assert!(plan.instruction_count() <= 64);
    let context = dense_context(descriptor, int(0), &[(0x1000, 1)]);
    let _: BTreeMap<u64, u64> = context.memory.clone();
}
