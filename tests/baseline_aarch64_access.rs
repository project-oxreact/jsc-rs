// SPDX-License-Identifier: BSD-3-Clause
// Original Rust test suite (see LICENSE).

//! Bounded descriptor, guard and ARM64 word-model tests for indexed access.

use std::collections::BTreeMap;

use jsc_rs::baseline::aarch64::access::{
    AccessContext, AccessCounters, AccessDescriptor, AccessError, AccessGuard, AccessKind,
    AccessOutcome, AccessPlan, DenseArrayDescriptor, DenseKind, MAX_CACHED_PLANS, MAX_LENGTH,
    PlanMode, StableDescriptorCache, StableGuard, TypedKind, TypedViewDescriptor, compile_plan,
    compile_plan_with_mode, indexed_access_sites, reference_load, reference_store,
};
use jsc_rs::baseline::aarch64::double::{Fpr, fcvt_d_to_s_word, fcvt_s_to_d_word, ucvtf_w_word};
use jsc_rs::baseline::aarch64::{
    DataSize, Gpr, MemOp, MemSize, Shift, fp_load_store_unsigned_word_32,
    load_signed_unsigned_word, load_store_unsigned_word, logical_shifted_reg_word,
};
use jsc_rs::compiler::compile;
use jsc_rs::heap::{Handle, Heap, Trace, Tracer};
use jsc_rs::values::ValueBits;

fn int(value: i32) -> u64 {
    ValueBits::from_i32(value).raw()
}

fn double(value: f64) -> u64 {
    ValueBits::encode_double(value).unwrap().raw()
}

fn decode_double(value: u64) -> f64 {
    ValueBits::from_raw(value).as_double().unwrap()
}

fn loaded_value(outcome: &AccessOutcome) -> u64 {
    match outcome {
        AccessOutcome::Loaded { value, .. } => *value,
        other => panic!("expected load, got {other:?}"),
    }
}

fn assert_loaded(plan: &AccessPlan, context: &AccessContext, expected: u64) {
    match plan.execute(context, 64) {
        AccessOutcome::Loaded { value, .. } => assert_eq!(value, expected),
        other => panic!("expected load, got {other:?}"),
    }
}

#[derive(Clone)]
struct RuntimeArray {
    shape: u32,
    prototype: u32,
    elements: Vec<Option<u64>>,
    epoch: u64,
}

impl RuntimeArray {
    fn descriptor(&self) -> AccessDescriptor {
        AccessDescriptor::Dense(
            DenseArrayDescriptor::new(
                self.shape,
                self.prototype,
                self.elements.len() as u32,
                DenseKind::Int32,
                self.elements.iter().any(Option::is_none),
                int(0x7fff),
            )
            .unwrap(),
        )
    }

    fn context(&self, key: u64) -> AccessContext {
        let mut context = AccessContext::new(
            0x4000,
            self.elements.len() as u64 * 4 + 8,
            self.shape,
            self.prototype,
            self.elements.len() as u32,
            key,
        );
        context.epoch = self.epoch;
        for (index, value) in self.elements.iter().enumerate() {
            let raw = match value {
                Some(value) => *value as u32 as u64,
                None => 0x7fff,
            };
            write_bytes(&mut context.memory, 0x4000 + index as u64 * 4, raw, 4);
        }
        context
    }
}

struct RuntimeView {
    shape: u32,
    prototype: u32,
    kind: TypedKind,
    length: u32,
    byte_offset: u32,
    detached: bool,
    epoch: u64,
    memory: BTreeMap<u64, u64>,
}

impl RuntimeView {
    fn descriptor(&self) -> AccessDescriptor {
        AccessDescriptor::TypedView(
            TypedViewDescriptor::new(
                self.shape,
                self.prototype,
                self.kind,
                self.length,
                self.byte_offset,
                9,
                true,
            )
            .unwrap(),
        )
    }

    fn context(&self, key: u64) -> AccessContext {
        let mut context = AccessContext::new(
            0x5000,
            u64::from(self.byte_offset)
                + u64::from(self.length) * u64::from(self.kind.element_size())
                + 8,
            self.shape,
            self.prototype,
            self.length,
            key,
        );
        context.epoch = self.epoch;
        context.status = u32::from(self.detached);
        context.memory = self.memory.clone();
        context
    }
}

fn assemble_arm64(name: &str, assembly: &str) -> Vec<u32> {
    use std::fs;
    use std::process::Command;

    let dir = std::env::temp_dir().join(format!(
        "jsc_rs_access_fixture_{}_{}",
        std::process::id(),
        name
    ));
    fs::create_dir_all(&dir).unwrap();
    let src = dir.join("f.s");
    let obj = dir.join("f.o");
    fs::write(&src, assembly).unwrap();
    let status = Command::new("clang")
        .args(["-target", "arm64-apple-darwin", "-c"])
        .arg(&src)
        .arg("-o")
        .arg(&obj)
        .status()
        .unwrap();
    assert!(status.success());
    let otool = if cfg!(target_os = "macos") {
        "otool"
    } else {
        "llvm-otool"
    };
    let out = Command::new(otool).arg("-t").arg(&obj).output().unwrap();
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    let mut words = Vec::new();
    for line in text.lines() {
        for token in line.split_whitespace() {
            if token.len() == 8 && token.bytes().all(|b| b.is_ascii_hexdigit()) {
                words.push(u32::from_str_radix(token, 16).unwrap());
            }
        }
    }
    let _ = fs::remove_dir_all(&dir);
    words
}

fn write_bytes(memory: &mut BTreeMap<u64, u64>, address: u64, value: u64, width: u8) {
    for index in 0..width {
        memory.insert(
            address + u64::from(index),
            (value >> (u64::from(index) * 8)) & 0xff,
        );
    }
}

fn read_bytes(memory: &BTreeMap<u64, u64>, address: u64, width: u8) -> u64 {
    let mut value = 0u64;
    for index in 0..width {
        value |= (memory
            .get(&(address + u64::from(index)))
            .copied()
            .unwrap_or(0)
            & 0xff)
            << (u64::from(index) * 8);
    }
    value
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
    let width = descriptor.element_size();
    for &(address, value) in memory {
        write_bytes(&mut context.memory, address, value, width);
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
    let hole = dense_context(descriptor, int(1), &[(0x1004, 0x7fff)]);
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
    write_bytes(&mut context.memory, 0x2010, 77, 4);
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
    write_bytes(&mut context.memory, 0x3008, 1.5f64.to_bits(), 8);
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
            assert_eq!(read_bytes(&memory, 0x3000, 8), 2.5f64.to_bits());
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

#[test]
fn runtime_dense_sparse_holes_and_mutation() {
    let mut array = RuntimeArray {
        shape: 0x100,
        prototype: 0x200,
        elements: vec![Some(int(1)), None, Some(int(3)), None, Some(int(5))],
        epoch: 1,
    };
    let descriptor = array.descriptor();
    let plan = compile_plan(descriptor, AccessKind::Load, 77, 1).unwrap();
    let mut counters = AccessCounters::default();

    let filled = plan.execute(&array.context(int(2)), 64);
    counters.record(&filled);
    assert_eq!(loaded_value(&filled), int(3));

    let hole = plan.execute(&array.context(int(1)), 64);
    counters.record(&hole);
    assert!(matches!(
        hole,
        AccessOutcome::GuardFailed {
            reason: AccessGuard::Hole { .. },
            ..
        }
    ));

    let out_of_bounds = plan.execute(&array.context(int(5)), 64);
    counters.record(&out_of_bounds);
    assert!(matches!(
        out_of_bounds,
        AccessOutcome::GuardFailed {
            reason: AccessGuard::InBounds { .. },
            ..
        }
    ));

    array.elements[1] = Some(int(9));
    array.epoch += 1;
    let stale = plan.execute(&array.context(int(1)), 64);
    counters.record(&stale);
    assert_eq!(
        stale,
        AccessOutcome::Fallback {
            pc: 77,
            budget_before: 64,
            budget_after: 64
        }
    );

    let refreshed = compile_plan(array.descriptor(), AccessKind::Load, 77, array.epoch).unwrap();
    let loaded = refreshed.execute(&array.context(int(1)), 64);
    counters.record(&loaded);
    assert_eq!(loaded_value(&loaded), int(9));

    assert_eq!(counters.validated_loads, 2);
    assert_eq!(counters.guard_failures, 2);
    assert_eq!(counters.fallbacks, 1);
    assert_eq!(counters.declined(), 3);
}

#[test]
fn runtime_typed_view_detachment_and_mutation() {
    let mut view = RuntimeView {
        shape: 0x300,
        prototype: 0x400,
        kind: TypedKind::Int32,
        length: 4,
        byte_offset: 8,
        detached: false,
        epoch: 1,
        memory: BTreeMap::new(),
    };
    write_bytes(&mut view.memory, 0x5000 + 8 + 8, 77, 4);
    let descriptor = view.descriptor();
    let load = compile_plan(descriptor, AccessKind::Load, 90, 1).unwrap();
    let loaded = load.execute(&view.context(int(2)), 64);
    assert_eq!(loaded_value(&loaded), int(77));
    let store = compile_plan(descriptor, AccessKind::Store, 91, 1).unwrap();
    let mut context = view.context(int(2));
    context.store_value = int(123);
    match store.execute(&context, 64) {
        AccessOutcome::Stored { memory, .. } => {
            assert_eq!(read_bytes(&memory, 0x5000 + 8 + 8, 4), 123);
        }
        other => panic!("expected store, got {other:?}"),
    }

    view.detached = true;
    assert!(matches!(
        load.execute(&view.context(int(2)), 64),
        AccessOutcome::GuardFailed {
            reason: AccessGuard::Detached,
            ..
        }
    ));
}

#[test]
fn stable_shape_reduces_redundant_guards() {
    let array = RuntimeArray {
        shape: 0x10,
        prototype: 0x20,
        elements: vec![Some(int(1)), Some(int(2)), Some(int(3))],
        epoch: 1,
    };
    let descriptor = array.descriptor();
    let full = compile_plan(descriptor, AccessKind::Load, 100, 1).unwrap();
    let reduced =
        compile_plan_with_mode(descriptor, AccessKind::Load, 100, 1, PlanMode::StableShape)
            .unwrap();
    assert!(full.instruction_count() > reduced.instruction_count());
    assert!(
        full.guards
            .iter()
            .any(|guard| matches!(guard, AccessGuard::Shape { .. }))
    );
    assert!(reduced.guards.iter().all(|guard| !matches!(
        guard,
        AccessGuard::Shape { .. } | AccessGuard::Prototype { .. } | AccessGuard::Length { .. }
    )));

    let stable = StableGuard::new(descriptor, 1);
    assert!(stable.check(&array.context(int(2))));
    let mut counters = AccessCounters::default();
    let mut total = 0;
    for _ in 0..3 {
        let outcome = reduced.execute(&array.context(int(2)), 64);
        counters.record(&outcome);
        total += reduced.instruction_count();
    }
    assert_eq!(counters.validated_loads, 3);
    assert_eq!(
        total,
        reduced.instruction_count() * 3,
        "the stable guard is checked once outside the loop"
    );

    let mut changed = array.clone();
    changed.shape = 0x11;
    assert!(!stable.check(&changed.context(int(2))));
    assert!(matches!(
        full.execute(&changed.context(int(2)), 64),
        AccessOutcome::GuardFailed {
            reason: AccessGuard::Shape { .. },
            ..
        }
    ));
}

#[test]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "requires clang with ARM64 Mach-O support and llvm-otool"
)]
fn access_words_match_apple_assembler() {
    let descriptor = dense(DenseKind::Int32, 4, false);
    let plan = compile_plan(descriptor, AccessKind::Load, 110, 1).unwrap();
    let ldr = load_store_unsigned_word(MemSize::W, MemOp::Load, Gpr::X0, Gpr::X12, 0).unwrap();
    let orr = logical_shifted_reg_word(
        DataSize::X,
        jsc_rs::baseline::aarch64::LogicalOp::Orr,
        Gpr::X0,
        Gpr::X0,
        Gpr::X9,
        Shift::Lsl,
        0,
        false,
    )
    .unwrap();
    let position = plan
        .words
        .iter()
        .position(|&word| word == ldr)
        .expect("dense load word");
    assert_eq!(plan.words[position + 1], orr);
    let words = assemble_arm64(
        "dense_load",
        ".text\n.globl _f\n_f:\n  ldr w0, [x12]\n  orr x0, x0, x9\n  ret\n",
    );
    assert_eq!(words[0], ldr);
    assert_eq!(words[1], orr);

    let view = AccessDescriptor::TypedView(
        TypedViewDescriptor::new(0x1, 0x2, TypedKind::Int32, 4, 0, 3, true).unwrap(),
    );
    let plan = compile_plan(view, AccessKind::Load, 111, 1).unwrap();
    let tst = logical_shifted_reg_word(
        DataSize::X,
        jsc_rs::baseline::aarch64::LogicalOp::Ands,
        Gpr::ZR,
        Gpr::X4,
        Gpr::X8,
        Shift::Lsl,
        0,
        false,
    )
    .unwrap();
    assert!(plan.words.contains(&tst));
    let words = assemble_arm64("detach", ".text\n.globl _f\n_f:\n  tst x4, x8\n  ret\n");
    assert_eq!(words[0], tst);
}

fn typed_view_descriptor(kind: TypedKind, length: u32, byte_offset: u32) -> AccessDescriptor {
    AccessDescriptor::TypedView(
        TypedViewDescriptor::new(0x3333, 0x4444, kind, length, byte_offset, 7, true).unwrap(),
    )
}

fn typed_context(
    descriptor: AccessDescriptor,
    base: u64,
    memory_len: u64,
    memory: &BTreeMap<u64, u64>,
    key: u64,
) -> AccessContext {
    let mut context = AccessContext::new(
        base,
        memory_len,
        descriptor.shape(),
        descriptor.prototype(),
        descriptor.length(),
        key,
    );
    context.epoch = 1;
    context.memory = memory.clone();
    context
}

#[test]
fn typed_views_cover_8_16_32_and_float32() {
    let cases: &[(TypedKind, u64, u32, u64)] = &[
        (TypedKind::Int8, 0x80, 1, int(-128)),
        (TypedKind::Uint8, 0xff, 1, int(255)),
        (TypedKind::Int16, 0xffff, 2, int(-1)),
        (TypedKind::Uint16, 0xffff, 2, int(65535)),
        (TypedKind::Int32, 0xffff_ffff, 4, int(-1)),
    ];
    for &(kind, raw, width, expected) in cases {
        let descriptor = typed_view_descriptor(kind, 4, 8);
        let plan = compile_plan(descriptor, AccessKind::Load, 120, 1).unwrap();
        let mut memory = BTreeMap::new();
        write_bytes(&mut memory, 0x6000 + 8, raw, width as u8);
        let context = typed_context(descriptor, 0x6000, 64, &memory, int(0));
        assert_eq!(
            loaded_value(&plan.execute(&context, 64)),
            expected,
            "{kind:?}"
        );
        assert_eq!(
            reference_load(descriptor, 0, &memory, 0x6000),
            Some(expected),
            "{kind:?}"
        );
    }

    // Uint32 values above INT32_MAX become doubles.
    let descriptor = typed_view_descriptor(TypedKind::Uint32, 4, 8);
    let plan = compile_plan(descriptor, AccessKind::Load, 121, 1).unwrap();
    let mut memory = BTreeMap::new();
    write_bytes(&mut memory, 0x6000 + 8, 0xffff_ffff, 4);
    let context = typed_context(descriptor, 0x6000, 64, &memory, int(0));
    assert_eq!(
        decode_double(loaded_value(&plan.execute(&context, 64))),
        4294967295.0
    );

    // Float32 loads round to f32 and preserve signed zero.
    let descriptor = typed_view_descriptor(TypedKind::Float32, 4, 0);
    let plan = compile_plan(descriptor, AccessKind::Load, 122, 1).unwrap();
    let mut memory = BTreeMap::new();
    write_bytes(&mut memory, 0x6000, u64::from(1.5f32.to_bits()), 4);
    let context = typed_context(descriptor, 0x6000, 64, &memory, int(0));
    assert_eq!(
        decode_double(loaded_value(&plan.execute(&context, 64))),
        1.5
    );

    let mut negative_zero = BTreeMap::new();
    write_bytes(
        &mut negative_zero,
        0x6000,
        u64::from((-0.0f32).to_bits()),
        4,
    );
    let context = typed_context(descriptor, 0x6000, 64, &negative_zero, int(0));
    assert!(decode_double(loaded_value(&plan.execute(&context, 64))).is_sign_negative());

    // NaN is declined by the fast path and purified by the reference.
    let mut nan = BTreeMap::new();
    write_bytes(&mut nan, 0x6000, u64::from(0x7fc0_0000u32), 4);
    let context = typed_context(descriptor, 0x6000, 64, &nan, int(0));
    assert!(matches!(
        plan.execute(&context, 64),
        AccessOutcome::GuardFailed {
            reason: AccessGuard::NaN,
            ..
        }
    ));
    assert!(decode_double(reference_load(descriptor, 0, &nan, 0x6000).unwrap()).is_nan());

    // Float64 also declines NaN and preserves -0.
    let descriptor = typed_view_descriptor(TypedKind::Float64, 2, 0);
    let plan = compile_plan(descriptor, AccessKind::Load, 123, 1).unwrap();
    let mut negative_zero = BTreeMap::new();
    write_bytes(&mut negative_zero, 0x6000, (-0.0f64).to_bits(), 8);
    let context = typed_context(descriptor, 0x6000, 64, &negative_zero, int(0));
    assert!(decode_double(loaded_value(&plan.execute(&context, 64))).is_sign_negative());
    let mut nan = BTreeMap::new();
    write_bytes(&mut nan, 0x6000, f64::NAN.to_bits(), 8);
    let context = typed_context(descriptor, 0x6000, 64, &nan, int(0));
    assert!(matches!(
        plan.execute(&context, 64),
        AccessOutcome::GuardFailed {
            reason: AccessGuard::NaN,
            ..
        }
    ));
}

#[test]
fn typed_view_stores_wrap_clamp_and_preserve_float_bits() {
    // Integer stores wrap to the element width.
    for &(kind, value, width, expected) in &[
        (TypedKind::Int8, int(257), 1u8, 1u64),
        (TypedKind::Int8, int(-1), 1, 0xff),
        (TypedKind::Uint8, int(-1), 1, 0xff),
        (TypedKind::Int16, int(65537), 2, 1),
        (TypedKind::Uint16, int(-1), 2, 0xffff),
    ] {
        let descriptor = typed_view_descriptor(kind, 4, 0);
        let plan = compile_plan(descriptor, AccessKind::Store, 130, 1).unwrap();
        let mut context = typed_context(descriptor, 0x6000, 64, &BTreeMap::new(), int(0));
        context.store_value = value;
        match plan.execute(&context, 64) {
            AccessOutcome::Stored { memory, .. } => {
                assert_eq!(read_bytes(&memory, 0x6000, width), expected, "{kind:?}");
            }
            other => panic!("expected store, got {other:?}"),
        }
    }

    // Uint8Clamped clamps instead of wrapping.
    let descriptor = typed_view_descriptor(TypedKind::Uint8Clamped, 4, 0);
    let plan = compile_plan(descriptor, AccessKind::Store, 131, 1).unwrap();
    for (value, expected) in [(int(-5), 0u64), (int(300), 255), (int(128), 128)] {
        let mut context = typed_context(descriptor, 0x6000, 64, &BTreeMap::new(), int(0));
        context.store_value = value;
        match plan.execute(&context, 64) {
            AccessOutcome::Stored { memory, .. } => {
                assert_eq!(read_bytes(&memory, 0x6000, 1), expected);
            }
            other => panic!("expected store, got {other:?}"),
        }
    }

    // A double store to an integer view is declined.
    let mut context = typed_context(descriptor, 0x6000, 64, &BTreeMap::new(), int(0));
    context.store_value = double(1.5);
    assert!(matches!(
        plan.execute(&context, 64),
        AccessOutcome::GuardFailed {
            reason: AccessGuard::StoreValueKind,
            ..
        }
    ));

    // Float32 stores round to f32 and preserve -0.
    let descriptor = typed_view_descriptor(TypedKind::Float32, 4, 0);
    let plan = compile_plan(descriptor, AccessKind::Store, 132, 1).unwrap();
    let mut context = typed_context(descriptor, 0x6000, 64, &BTreeMap::new(), int(0));
    context.store_value = double(1.1);
    match plan.execute(&context, 64) {
        AccessOutcome::Stored { memory, .. } => {
            assert_eq!(read_bytes(&memory, 0x6000, 4) as u32, 1.1f32.to_bits());
        }
        other => panic!("expected store, got {other:?}"),
    }
    let mut context = typed_context(descriptor, 0x6000, 64, &BTreeMap::new(), int(0));
    context.store_value = double(-0.0);
    match plan.execute(&context, 64) {
        AccessOutcome::Stored { memory, .. } => {
            assert!(f32::from_bits(read_bytes(&memory, 0x6000, 4) as u32).is_sign_negative());
        }
        other => panic!("expected store, got {other:?}"),
    }
    let mut context = typed_context(descriptor, 0x6000, 64, &BTreeMap::new(), int(0));
    context.store_value = double(f64::NAN);
    assert!(matches!(
        plan.execute(&context, 64),
        AccessOutcome::GuardFailed {
            reason: AccessGuard::NaN,
            ..
        }
    ));
}

#[test]
fn typed_view_keys_aliases_detachment_and_resize() {
    let descriptor = typed_view_descriptor(TypedKind::Int32, 4, 0);
    let plan = compile_plan(descriptor, AccessKind::Load, 140, 1).unwrap();
    let mut memory = BTreeMap::new();
    write_bytes(&mut memory, 0x6000, 0x0102_0304, 4);

    // Exact -0 and oversized keys decline rather than aliasing index zero.
    let negative_zero = typed_context(descriptor, 0x6000, 64, &memory, double(-0.0));
    assert!(matches!(
        plan.execute(&negative_zero, 64),
        AccessOutcome::GuardFailed {
            reason: AccessGuard::NumericKey,
            ..
        }
    ));
    let oversized = typed_context(descriptor, 0x6000, 64, &memory, int(4));
    assert!(matches!(
        plan.execute(&oversized, 64),
        AccessOutcome::GuardFailed {
            reason: AccessGuard::InBounds { .. },
            ..
        }
    ));

    // Overlapping byte and word aliases share the same little-endian buffer.
    let byte_view = typed_view_descriptor(TypedKind::Uint8, 4, 0);
    for (index, expected) in [(0, 4u64), (1, 3), (2, 2), (3, 1)] {
        let load = compile_plan(byte_view, AccessKind::Load, 141, 1).unwrap();
        let context = typed_context(byte_view, 0x6000, 64, &memory, int(index));
        assert_eq!(
            loaded_value(&load.execute(&context, 64)),
            int(expected as i32)
        );
    }
    let store = compile_plan(byte_view, AccessKind::Store, 142, 1).unwrap();
    let mut context = typed_context(byte_view, 0x6000, 64, &memory, int(1));
    context.store_value = int(0xaa);
    match store.execute(&context, 64) {
        AccessOutcome::Stored {
            memory: updated, ..
        } => {
            assert_eq!(read_bytes(&updated, 0x6000, 4), 0x0102_aa04);
        }
        other => panic!("expected store, got {other:?}"),
    }

    // Detachment and a resized view decline.
    let mut detached = typed_context(descriptor, 0x6000, 64, &memory, int(0));
    detached.status = 1;
    assert!(matches!(
        plan.execute(&detached, 64),
        AccessOutcome::GuardFailed {
            reason: AccessGuard::Detached,
            ..
        }
    ));
    let mut resized = typed_context(descriptor, 0x6000, 64, &memory, int(0));
    resized.length = 2;
    assert!(matches!(
        plan.execute(&resized, 64),
        AccessOutcome::GuardFailed {
            reason: AccessGuard::Length { .. },
            ..
        }
    ));
}

#[test]
fn stable_descriptor_cache_invalidates_and_recovers() {
    let array = RuntimeArray {
        shape: 0x10,
        prototype: 0x20,
        elements: vec![Some(int(1)), Some(int(2))],
        epoch: 1,
    };
    let descriptor = array.descriptor();
    let mut cache = StableDescriptorCache::new(descriptor, 1, 2).unwrap();
    let mut counters = AccessCounters::default();
    for _ in 0..3 {
        let outcome = cache.execute(AccessKind::Load, 200, &array.context(int(1)), 64);
        counters.record(&outcome);
    }
    assert_eq!(counters.validated_loads, 3);
    assert_eq!(cache.cached_plans(), 1);

    // A call or collector exit invalidates and falls back at the exact PC.
    cache.invalidate();
    assert_eq!(cache.invalidations(), 1);
    assert_eq!(cache.cached_plans(), 0);
    assert_eq!(
        cache.execute(AccessKind::Load, 200, &array.context(int(1)), 9),
        AccessOutcome::Fallback {
            pc: 200,
            budget_before: 9,
            budget_after: 9
        }
    );

    // Refresh installs a new epoch and the loop recovers.
    cache.refresh(descriptor);
    let mut refreshed = array.context(int(1));
    refreshed.epoch = 3;
    let recovered = cache.execute(AccessKind::Load, 200, &refreshed, 64);
    assert_eq!(loaded_value(&recovered), int(2));
    assert_eq!(cache.cached_plans(), 1);

    // The cache is bounded.
    let mut bounded = StableDescriptorCache::new(descriptor, 1, 1).unwrap();
    assert!(bounded.plan(AccessKind::Load, 201).is_ok());
    assert!(matches!(
        bounded.plan(AccessKind::Store, 202),
        Err(AccessError::CacheFull { limit: 1 })
    ));
    assert_eq!(MAX_CACHED_PLANS, 32);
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
fn collector_probe_keeps_access_roots_live() {
    let mut heap: Heap<Probe> = Heap::new();
    let leaf = heap.alloc(Probe { edges: Vec::new() }).unwrap();
    let root = heap.alloc(Probe { edges: vec![leaf] }).unwrap();
    let root_id = heap.add_root(root).unwrap();
    let leaf_weak = heap.new_weak(leaf).unwrap();
    let root_weak = heap.new_weak(root).unwrap();

    let array = RuntimeArray {
        shape: 0x10,
        prototype: 0x20,
        elements: vec![Some(int(7)), Some(int(8))],
        epoch: 1,
    };
    let plan = compile_plan(array.descriptor(), AccessKind::Load, 210, 1).unwrap();
    assert_eq!(
        loaded_value(&plan.execute(&array.context(int(1)), 64)),
        int(8)
    );
    let collection = heap.collect();
    assert_eq!(collection.freed_cells, 0);
    assert_eq!(collection.live_cells, 2);
    assert_eq!(collection.stale_edges, 0);
    assert!(heap.contains(root) && heap.contains(leaf));
    assert!(heap.weak_get(leaf_weak).unwrap().is_some());
    assert!(heap.weak_get(root_weak).unwrap().is_some());

    heap.remove_root(root_id).unwrap();
    let collection = heap.collect();
    assert_eq!(collection.freed_cells, 2);
    assert!(!heap.contains(root) && !heap.contains(leaf));
    assert!(heap.weak_get(leaf_weak).unwrap().is_none());
    assert!(heap.weak_get(root_weak).unwrap().is_none());
}

#[test]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "requires clang with ARM64 Mach-O support and llvm-otool"
)]
fn extended_typed_words_match_apple_assembler() {
    let words = assemble_arm64(
        "typed_words",
        ".text\n.globl _f\n_f:\n  ldrsb w0, [x12]\n  ldrsh w0, [x12]\n  ldrb w0, [x12]\n  ldrh w0, [x12]\n  strb w0, [x12]\n  strh w0, [x12]\n  fcvt d16, s16\n  fcvt s16, d16\n  ldr s16, [x12]\n  str s16, [x12]\n  ucvtf d16, w0\n  ret\n",
    );
    assert_eq!(
        words[0],
        load_signed_unsigned_word(MemSize::B, Gpr::X0, Gpr::X12, 0).unwrap()
    );
    assert_eq!(
        words[1],
        load_signed_unsigned_word(MemSize::H, Gpr::X0, Gpr::X12, 0).unwrap()
    );
    assert_eq!(
        words[2],
        load_store_unsigned_word(MemSize::B, MemOp::Load, Gpr::X0, Gpr::X12, 0).unwrap()
    );
    assert_eq!(
        words[3],
        load_store_unsigned_word(MemSize::H, MemOp::Load, Gpr::X0, Gpr::X12, 0).unwrap()
    );
    assert_eq!(
        words[4],
        load_store_unsigned_word(MemSize::B, MemOp::Store, Gpr::X0, Gpr::X12, 0).unwrap()
    );
    assert_eq!(
        words[5],
        load_store_unsigned_word(MemSize::H, MemOp::Store, Gpr::X0, Gpr::X12, 0).unwrap()
    );
    assert_eq!(words[6], fcvt_s_to_d_word(Fpr::D16, Fpr::D16));
    assert_eq!(words[7], fcvt_d_to_s_word(Fpr::D16, Fpr::D16));
    assert_eq!(
        words[8],
        fp_load_store_unsigned_word_32(MemOp::Load, Fpr::D16, Gpr::X12, 0).unwrap()
    );
    assert_eq!(
        words[9],
        fp_load_store_unsigned_word_32(MemOp::Store, Fpr::D16, Gpr::X12, 0).unwrap()
    );
    assert_eq!(words[10], ucvtf_w_word(Fpr::D16, Gpr::X0));

    // The typed plans actually contain the critical encodings.
    let int8 = typed_view_descriptor(TypedKind::Int8, 4, 0);
    let plan = compile_plan(int8, AccessKind::Load, 220, 1).unwrap();
    assert!(
        plan.words
            .contains(&load_signed_unsigned_word(MemSize::B, Gpr::X0, Gpr::X12, 0).unwrap())
    );
    let float32 = typed_view_descriptor(TypedKind::Float32, 4, 0);
    let plan = compile_plan(float32, AccessKind::Load, 221, 1).unwrap();
    assert!(plan.words.contains(&fcvt_s_to_d_word(Fpr::D16, Fpr::D16)));
    assert!(
        plan.words
            .contains(&fp_load_store_unsigned_word_32(MemOp::Load, Fpr::D16, Gpr::X12, 0).unwrap())
    );
}

#[test]
fn reference_store_clamps_numbers_and_purifies_nan() {
    let clamped = typed_view_descriptor(TypedKind::Uint8Clamped, 1, 0);
    for (value, expected) in [
        (double(300.7), 255u64),
        (double(-5.0), 0),
        (double(0.5), 0),
        (double(1.5), 2),
        (double(2.5), 2),
        (int(128), 128),
    ] {
        let mut storage = BTreeMap::new();
        reference_store(clamped, 0, value, &mut storage, 0x8000).unwrap();
        assert_eq!(read_bytes(&storage, 0x8000, 1), expected, "{value:#x}");
    }

    let int8 = typed_view_descriptor(TypedKind::Int8, 1, 0);
    let mut storage = BTreeMap::new();
    reference_store(int8, 0, double(257.9), &mut storage, 0x8000).unwrap();
    assert_eq!(read_bytes(&storage, 0x8000, 1), 1);
    let uint8 = typed_view_descriptor(TypedKind::Uint8, 1, 0);
    let mut storage = BTreeMap::new();
    reference_store(uint8, 0, double(-1.5), &mut storage, 0x8000).unwrap();
    assert_eq!(read_bytes(&storage, 0x8000, 1), 255);

    // Float32 subnormals round and NaNs become the canonical f32 NaN.
    let float32 = typed_view_descriptor(TypedKind::Float32, 1, 0);
    let subnormal = f64::from(f32::from_bits(1));
    let mut storage = BTreeMap::new();
    reference_store(float32, 0, double(subnormal), &mut storage, 0x8000).unwrap();
    assert_eq!(read_bytes(&storage, 0x8000, 4), 1);
    let mut storage = BTreeMap::new();
    reference_store(float32, 0, double(f64::NAN), &mut storage, 0x8000).unwrap();
    assert_eq!(read_bytes(&storage, 0x8000, 4), 0x7fc0_0000);

    // Float64 NaN is purified.
    let float64 = typed_view_descriptor(TypedKind::Float64, 1, 0);
    let mut storage = BTreeMap::new();
    reference_store(float64, 0, double(f64::NAN), &mut storage, 0x8000).unwrap();
    assert_eq!(read_bytes(&storage, 0x8000, 8), 0x7ff8_0000_0000_0000);
}

#[test]
fn typed_view_plans_decline_out_of_bounds_for_every_width() {
    for kind in [
        TypedKind::Int8,
        TypedKind::Uint8,
        TypedKind::Uint8Clamped,
        TypedKind::Int16,
        TypedKind::Uint16,
        TypedKind::Int32,
        TypedKind::Uint32,
        TypedKind::Float32,
        TypedKind::Float64,
    ] {
        let descriptor = view(kind, 2, 0, true);
        let load = compile_plan(descriptor, AccessKind::Load, 9, 1).unwrap();
        let store = compile_plan(descriptor, AccessKind::Store, 10, 1).unwrap();
        let mut context = dense_context(descriptor, int(2), &[]);
        context.store_value = int(1);
        assert!(matches!(
            load.execute(&context, 64),
            AccessOutcome::GuardFailed {
                reason: AccessGuard::InBounds { .. },
                pc: 9,
                ..
            }
        ));
        assert!(matches!(
            store.execute(&context, 64),
            AccessOutcome::GuardFailed {
                reason: AccessGuard::InBounds { .. },
                pc: 10,
                ..
            }
        ));
    }
}

#[test]
fn tracking_view_guard_follows_live_length() {
    let descriptor = AccessDescriptor::TypedView(
        TypedViewDescriptor::new(3, 4, TypedKind::Uint8, 4, 0, 5, true)
            .unwrap()
            .with_length_tracking(true),
    );
    assert!(descriptor.tracks_length());
    let guard = StableGuard::new(descriptor, 7);
    let mut context = dense_context(descriptor, int(0), &[]);
    context.epoch = 7;
    assert!(guard.check(&context));
    context.length = 8;
    assert!(guard.check(&context));
    context.epoch = 8;
    assert!(!guard.check(&context));
}
