// SPDX-License-Identifier: BSD-3-Clause
//! Tests of `funcref` values, tables and the table instructions.

use super::builder::op;
use super::builder::{Code, EXTERNREF, FUNCREF, I32, Module, type_block};
use super::*;

fn call(instance: &mut Instance, name: &str, args: &[Value]) -> Result<Vec<Value>, CallError> {
    instance.call(name, args)
}

fn ok(values: &[Value]) -> Result<Vec<Value>, CallError> {
    Ok(values.to_vec())
}

fn trap(trap: Trap) -> Result<Vec<Value>, CallError> {
    Err(CallError::Trap(trap))
}

fn func(index: u32) -> Value {
    Value::FuncRef(Some(index))
}

const NULL: Value = Value::FuncRef(None);

/// The entries of the exported table `name`, as function indices.
fn entries(instance: &Instance, name: &str) -> Vec<Option<u32>> {
    let size = instance.table_size(name).unwrap();
    (0..size)
        .map(|index| match instance.table_get(name, index).unwrap() {
            Value::FuncRef(entry) => entry,
            other => panic!("{other:?}"),
        })
        .collect()
}

/// Functions 0, 1 and 2 return 10, 11 and 12.
pub(super) fn add_constants(m: &mut Module) -> u32 {
    let ty = m.ty(&[], &[I32]);
    for value in 0..3 {
        let index = m.func(ty, &[], Code::new().i32(10 + value));
        m.export(&format!("c{value}"), 0, index);
    }
    ty
}

// ----- reference values -----

pub(super) fn values_module() -> Vec<u8> {
    let mut m = Module::new();
    add_constants(&mut m);
    m.declarative_elements(&[0, 1, 2]);
    m.export_func("ref1", &[], &[FUNCREF], &[], Code::new().ref_func(1));
    m.export_func("null", &[], &[FUNCREF], &[], Code::new().ref_null());
    m.export_func(
        "is_null",
        &[FUNCREF],
        &[I32],
        &[],
        Code::new().get(0).ref_is_null(),
    );
    m.export_func("id", &[FUNCREF], &[FUNCREF], &[], Code::new().get(0));
    // A fresh funcref local is null, and tee returns what it stores.
    m.export_func(
        "local",
        &[],
        &[I32, I32, FUNCREF],
        &[(1, FUNCREF)],
        Code::new()
            .get(0)
            .ref_is_null()
            .ref_func(2)
            .raw(&[0x22, 0])
            .ref_is_null()
            .get(0),
    );
    // Typed select, a block result and an if result of funcref type.
    m.export_func(
        "pick",
        &[I32],
        &[FUNCREF],
        &[],
        Code::new()
            .ref_func(0)
            .ref_func(2)
            .get(0)
            .raw(&[0x1c, 1, FUNCREF]),
    );
    m.export_func(
        "block",
        &[I32],
        &[FUNCREF],
        &[],
        Code::new().block(
            &[FUNCREF],
            Code::new()
                .ref_func(1)
                .get(0)
                .br_if(0)
                .op(op::DROP)
                .ref_null(),
        ),
    );
    let pass = m.ty(&[FUNCREF], &[FUNCREF]);
    m.export_func(
        "typed_block",
        &[FUNCREF],
        &[FUNCREF],
        &[],
        Code::new()
            .get(0)
            .raw(&[0x02])
            .raw(&type_block(pass))
            .op(0x0b),
    );
    m.build()
}

#[test]
fn reference_values_move_through_locals_parameters_results_and_blocks() {
    let mut instance = Instance::new(&values_module()).unwrap();
    assert_eq!(call(&mut instance, "ref1", &[]), ok(&[func(1)]));
    assert_eq!(call(&mut instance, "null", &[]), ok(&[NULL]));
    assert_eq!(
        call(&mut instance, "is_null", &[NULL]),
        ok(&[Value::I32(1)])
    );
    assert_eq!(
        call(&mut instance, "is_null", &[func(0)]),
        ok(&[Value::I32(0)])
    );
    assert_eq!(call(&mut instance, "id", &[func(2)]), ok(&[func(2)]));
    assert_eq!(call(&mut instance, "id", &[NULL]), ok(&[NULL]));
    assert_eq!(
        call(&mut instance, "local", &[]),
        ok(&[Value::I32(1), Value::I32(0), func(2)])
    );
    assert_eq!(
        call(&mut instance, "pick", &[Value::I32(1)]),
        ok(&[func(0)])
    );
    assert_eq!(
        call(&mut instance, "pick", &[Value::I32(0)]),
        ok(&[func(2)])
    );
    assert_eq!(
        call(&mut instance, "block", &[Value::I32(1)]),
        ok(&[func(1)])
    );
    assert_eq!(call(&mut instance, "block", &[Value::I32(0)]), ok(&[NULL]));
    assert_eq!(
        call(&mut instance, "typed_block", &[func(2)]),
        ok(&[func(2)])
    );
}

#[test]
fn a_fresh_frame_has_null_reference_locals() {
    let mut m = Module::new();
    add_constants(&mut m);
    m.declarative_elements(&[0]);
    let me = m.next_index();
    // Sets its local, calls itself once, and reports whether the callee's
    // fresh local was null.
    m.export_func(
        "fresh",
        &[I32],
        &[I32],
        &[(1, FUNCREF)],
        Code::new().get(0).if_(
            &[I32],
            Code::new().ref_func(0).set(1).i32(0).call(me),
            Some(Code::new().get(1).ref_is_null()),
        ),
    );
    let mut instance = Instance::new(&m.build()).unwrap();
    assert_eq!(
        call(&mut instance, "fresh", &[Value::I32(1)]),
        ok(&[Value::I32(1)])
    );
    assert_eq!(
        call(&mut instance, "fresh", &[Value::I32(0)]),
        ok(&[Value::I32(1)])
    );
}

pub(super) fn globals_module() -> Vec<u8> {
    let mut m = Module::new();
    add_constants(&mut m);
    m.declarative_elements(&[0, 1, 2]);
    let fixed = m.global(FUNCREF, false, Code::new().ref_func(1));
    let slot = m.global(FUNCREF, true, Code::new().ref_null());
    m.export("fixed", 3, fixed);
    m.export("slot", 3, slot);
    m.export_func(
        "get_fixed",
        &[],
        &[FUNCREF],
        &[],
        Code::new().global_get(fixed),
    );
    m.export_func("get", &[], &[FUNCREF], &[], Code::new().global_get(slot));
    m.export_func(
        "set",
        &[FUNCREF],
        &[],
        &[],
        Code::new().get(0).global_set(slot),
    );
    m.build()
}

#[test]
fn reference_globals_hold_set_and_export_function_references() {
    let mut instance = Instance::new(&globals_module()).unwrap();
    assert_eq!(instance.global("fixed"), Some(func(1)));
    assert_eq!(instance.global("slot"), Some(NULL));
    assert_eq!(call(&mut instance, "get_fixed", &[]), ok(&[func(1)]));
    assert_eq!(call(&mut instance, "set", &[func(2)]), ok(&[]));
    assert_eq!(call(&mut instance, "get", &[]), ok(&[func(2)]));
    assert_eq!(instance.global("slot"), Some(func(2)));
    assert_eq!(call(&mut instance, "set", &[NULL]), ok(&[]));
    assert_eq!(instance.global("slot"), Some(NULL));
}

#[test]
fn reference_arguments_are_checked_on_entry() {
    let mut m = Module::new();
    add_constants(&mut m);
    m.declarative_elements(&[0]);
    m.export_func("id", &[FUNCREF], &[FUNCREF], &[], Code::new().get(0));
    let mut instance = Instance::new(&m.build()).unwrap();
    // Functions 0 to 3 exist (three constants and `id`).
    assert_eq!(call(&mut instance, "id", &[func(3)]), ok(&[func(3)]));
    assert_eq!(
        call(&mut instance, "id", &[func(4)]),
        Err(CallError::BadFunctionReference(4))
    );
    assert_eq!(
        call(&mut instance, "id", &[Value::I32(0)]),
        Err(CallError::ArgumentType {
            index: 0,
            expected: ValueType::Ref(RefType::FuncRef),
            found: ValueType::I32,
        })
    );
    assert_eq!(instance.function_type("id").unwrap().params.len(), 1);
}

// ----- table.get, table.set, call_indirect -----

pub(super) fn dispatch_module() -> Vec<u8> {
    let mut m = Module::new();
    let ty = m.ty(&[I32], &[I32]);
    m.func(ty, &[], Code::new().get(0).i32(1).op(op::I32_ADD));
    m.func(ty, &[], Code::new().get(0).i32(2).op(op::I32_MUL));
    m.table(4, None);
    m.export("t", 1, 0);
    m.declarative_elements(&[0, 1]);
    for (name, function) in [
        ("install0", Some(0)),
        ("install1", Some(1)),
        ("clear", None),
    ] {
        let value = match function {
            Some(function) => Code::new().ref_func(function),
            None => Code::new().ref_null(),
        };
        m.export_func(
            name,
            &[I32],
            &[],
            &[],
            Code::new().get(0).then(value).table_set(0),
        );
    }
    m.export_func(
        "dispatch",
        &[I32, I32],
        &[I32],
        &[],
        Code::new().get(1).get(0).call_indirect(ty, 0),
    );
    m.export_func(
        "fetch",
        &[I32],
        &[FUNCREF],
        &[],
        Code::new().get(0).table_get(0),
    );
    m.build()
}

#[test]
fn table_get_and_set_feed_call_indirect() {
    let mut instance = Instance::new(&dispatch_module()).unwrap();
    assert_eq!(entries(&instance, "t"), [None; 4]);
    assert_eq!(call(&mut instance, "fetch", &[Value::I32(1)]), ok(&[NULL]));
    assert_eq!(call(&mut instance, "install0", &[Value::I32(1)]), ok(&[]));
    assert_eq!(
        call(&mut instance, "fetch", &[Value::I32(1)]),
        ok(&[func(0)])
    );
    assert_eq!(
        call(&mut instance, "dispatch", &[Value::I32(1), Value::I32(5)]),
        ok(&[Value::I32(6)])
    );
    assert_eq!(call(&mut instance, "install1", &[Value::I32(1)]), ok(&[]));
    assert_eq!(
        call(&mut instance, "dispatch", &[Value::I32(1), Value::I32(5)]),
        ok(&[Value::I32(10)])
    );
    assert_eq!(entries(&instance, "t"), [None, Some(1), None, None]);
    assert_eq!(call(&mut instance, "clear", &[Value::I32(1)]), ok(&[]));
    assert_eq!(
        call(&mut instance, "dispatch", &[Value::I32(1), Value::I32(5)]),
        trap(Trap::BadSignature)
    );
    // The last entry works, one past it and the negative indices do not.
    assert_eq!(call(&mut instance, "install0", &[Value::I32(3)]), ok(&[]));
    assert_eq!(entries(&instance, "t")[3], Some(0));
    for index in [4, -1, i32::MIN] {
        assert_eq!(
            call(&mut instance, "fetch", &[Value::I32(index)]),
            trap(Trap::OutOfBoundsTable)
        );
        assert_eq!(
            call(&mut instance, "install0", &[Value::I32(index)]),
            trap(Trap::OutOfBoundsTable)
        );
    }
    assert_eq!(
        Trap::OutOfBoundsTable.message(),
        "Out of bounds table access"
    );
    assert!(!Trap::OutOfBoundsTable.is_range_error());
}

// ----- table.size and table.grow -----

pub(super) fn grow_module(initial: u32, maximum: Option<u32>) -> Vec<u8> {
    let mut m = Module::new();
    add_constants(&mut m);
    m.table(initial, maximum);
    m.export("t", 1, 0);
    m.declarative_elements(&[0, 1, 2]);
    m.export_func(
        "grow",
        &[I32],
        &[I32],
        &[],
        Code::new().ref_func(1).get(0).table_grow(0),
    );
    m.export_func(
        "grow_null",
        &[I32],
        &[I32],
        &[],
        Code::new().ref_null().get(0).table_grow(0),
    );
    m.export_func("size", &[], &[I32], &[], Code::new().table_size(0));
    m.build()
}

#[test]
fn table_grow_returns_the_old_size_fills_and_fails_with_minus_one() {
    let mut instance = Instance::new(&grow_module(2, Some(6))).unwrap();
    assert_eq!(call(&mut instance, "size", &[]), ok(&[Value::I32(2)]));
    assert_eq!(
        call(&mut instance, "grow", &[Value::I32(2)]),
        ok(&[Value::I32(2)])
    );
    assert_eq!(entries(&instance, "t"), [None, None, Some(1), Some(1)]);
    assert_eq!(call(&mut instance, "size", &[]), ok(&[Value::I32(4)]));
    // Zero grows nothing and still reports the size.
    assert_eq!(
        call(&mut instance, "grow", &[Value::I32(0)]),
        ok(&[Value::I32(4)])
    );
    assert_eq!(
        call(&mut instance, "grow_null", &[Value::I32(2)]),
        ok(&[Value::I32(4)])
    );
    assert_eq!(entries(&instance, "t")[4..], [None, None]);
    // At the declared maximum: refused, and nothing changes.
    for delta in [1, 100, -1, i32::MIN] {
        assert_eq!(
            call(&mut instance, "grow", &[Value::I32(delta)]),
            ok(&[Value::I32(-1)])
        );
    }
    assert_eq!(call(&mut instance, "size", &[]), ok(&[Value::I32(6)]));
    assert_eq!(
        call(&mut instance, "grow", &[Value::I32(0)]),
        ok(&[Value::I32(6)])
    );
}

#[test]
fn table_grow_is_bounded_by_the_limit() {
    let limits = Limits {
        max_table_entries: 5,
        ..Limits::default()
    };
    let mut instance = Instance::with_limits(&grow_module(2, None), limits).unwrap();
    assert_eq!(
        call(&mut instance, "grow", &[Value::I32(3)]),
        ok(&[Value::I32(2)])
    );
    assert_eq!(
        call(&mut instance, "grow", &[Value::I32(1)]),
        ok(&[Value::I32(-1)])
    );
    assert_eq!(call(&mut instance, "size", &[]), ok(&[Value::I32(5)]));
    // Without a limit below it, a table grows far, but a 2^31 delta never does.
    let mut instance = Instance::new(&grow_module(0, None)).unwrap();
    assert_eq!(
        call(&mut instance, "grow", &[Value::I32(1000)]),
        ok(&[Value::I32(0)])
    );
    assert_eq!(
        call(&mut instance, "grow", &[Value::I32(i32::MIN)]),
        ok(&[Value::I32(-1)])
    );
}

// ----- table.fill and table.copy -----

pub(super) fn bulk_module() -> Vec<u8> {
    let mut m = Module::new();
    add_constants(&mut m);
    m.table(6, None);
    m.table(3, None);
    m.export("t", 1, 0);
    m.export("u", 1, 1);
    m.elements(0, 0, &[0, 1, 2]);
    m.elements(1, 0, &[2, 2, 1]);
    m.export_func(
        "fill",
        &[I32, I32],
        &[],
        &[],
        Code::new().get(0).ref_func(1).get(1).table_fill(0),
    );
    m.export_func(
        "wipe",
        &[I32, I32],
        &[],
        &[],
        Code::new().get(0).ref_null().get(1).table_fill(0),
    );
    m.export_func(
        "copy",
        &[I32, I32, I32],
        &[],
        &[],
        Code::new().get(0).get(1).get(2).table_copy(0, 0),
    );
    m.export_func(
        "copy_in",
        &[I32, I32, I32],
        &[],
        &[],
        Code::new().get(0).get(1).get(2).table_copy(0, 1),
    );
    m.export_func(
        "copy_out",
        &[I32, I32, I32],
        &[],
        &[],
        Code::new().get(0).get(1).get(2).table_copy(1, 0),
    );
    m.build()
}

fn ints(values: &[i32]) -> Vec<Value> {
    values.iter().map(|&v| Value::I32(v)).collect()
}

#[test]
fn table_fill_checks_bounds_before_writing() {
    let mut instance = Instance::new(&bulk_module()).unwrap();
    assert_eq!(call(&mut instance, "fill", &ints(&[1, 2])), ok(&[]));
    assert_eq!(
        entries(&instance, "t"),
        [Some(0), Some(1), Some(1), None, None, None]
    );
    // Empty fills at the end are fine, past it they trap.
    assert_eq!(call(&mut instance, "fill", &ints(&[6, 0])), ok(&[]));
    assert_eq!(call(&mut instance, "wipe", &ints(&[0, 0])), ok(&[]));
    let before = entries(&instance, "t");
    for args in [[7, 0], [6, 1], [3, 4], [5, 2], [0, 7], [-1, 1], [1, -1]] {
        assert_eq!(
            call(&mut instance, "fill", &ints(&args)),
            trap(Trap::OutOfBoundsTable),
            "{args:?}"
        );
        assert_eq!(entries(&instance, "t"), before, "{args:?}");
    }
    assert_eq!(call(&mut instance, "wipe", &ints(&[0, 6])), ok(&[]));
    assert_eq!(entries(&instance, "t"), [None; 6]);
}

#[test]
fn table_copy_handles_overlap_other_tables_and_bounds() {
    let mut instance = Instance::new(&bulk_module()).unwrap();
    let fresh = [Some(0), Some(1), Some(2), None, None, None];
    assert_eq!(entries(&instance, "t"), fresh);
    // Forwards then backwards overlapping copies behave like memmove.
    assert_eq!(call(&mut instance, "copy", &ints(&[1, 0, 3])), ok(&[]));
    assert_eq!(
        entries(&instance, "t"),
        [Some(0), Some(0), Some(1), Some(2), None, None]
    );
    assert_eq!(call(&mut instance, "copy", &ints(&[0, 1, 3])), ok(&[]));
    assert_eq!(
        entries(&instance, "t"),
        [Some(0), Some(1), Some(2), Some(2), None, None]
    );
    // Between tables, both ways.
    assert_eq!(call(&mut instance, "copy_in", &ints(&[3, 0, 3])), ok(&[]));
    assert_eq!(
        entries(&instance, "t"),
        [Some(0), Some(1), Some(2), Some(2), Some(2), Some(1)]
    );
    assert_eq!(call(&mut instance, "copy_out", &ints(&[0, 4, 2])), ok(&[]));
    assert_eq!(entries(&instance, "u"), [Some(2), Some(1), Some(1)]);
    // Empty copies at the end are fine; anything past an end traps and
    // changes nothing.
    assert_eq!(call(&mut instance, "copy", &ints(&[6, 6, 0])), ok(&[]));
    assert_eq!(call(&mut instance, "copy_in", &ints(&[6, 3, 0])), ok(&[]));
    let (t, u) = (entries(&instance, "t"), entries(&instance, "u"));
    for (name, args) in [
        ("copy", [4, 0, 3]),
        ("copy", [0, 4, 3]),
        ("copy", [7, 0, 0]),
        ("copy", [0, 7, 0]),
        ("copy", [0, 0, -1]),
        ("copy_in", [0, 1, 3]),
        ("copy_in", [4, 0, 3]),
        ("copy_out", [1, 0, 3]),
        ("copy_out", [0, 4, 3]),
    ] {
        assert_eq!(
            call(&mut instance, name, &ints(&args)),
            trap(Trap::OutOfBoundsTable),
            "{name} {args:?}"
        );
        assert_eq!(
            (entries(&instance, "t"), entries(&instance, "u")),
            (t.clone(), u.clone())
        );
    }
}

// ----- table.init and elem.drop -----

pub(super) fn init_module() -> Vec<u8> {
    let mut m = Module::new();
    add_constants(&mut m);
    m.table(5, None);
    m.export("t", 1, 0);
    // 0: passive [2, 1, 0]; 1: active at 0 [0]; 2: declarative [0, 1];
    // 3: passive expressions [ref.func 1, ref.null, ref.func 2].
    m.passive_elements(&[2, 1, 0]);
    m.elements(0, 0, &[0]);
    m.declarative_elements(&[0, 1]);
    m.passive_expressions(&[
        Code::new().ref_func(1),
        Code::new().ref_null(),
        Code::new().ref_func(2),
    ]);
    for (name, segment) in [
        ("init", 0),
        ("init_active", 1),
        ("init_declarative", 2),
        ("init_expressions", 3),
    ] {
        m.export_func(
            name,
            &[I32, I32, I32],
            &[],
            &[],
            Code::new().get(0).get(1).get(2).table_init(segment, 0),
        );
    }
    for (name, segment) in [("drop", 0), ("drop_active", 1), ("drop_declarative", 2)] {
        m.export_func(name, &[], &[], &[], Code::new().elem_drop(segment));
    }
    m.build()
}

#[test]
fn table_init_copies_from_passive_segments() {
    let mut instance = Instance::new(&init_module()).unwrap();
    assert_eq!(entries(&instance, "t"), [Some(0), None, None, None, None]);
    assert_eq!(call(&mut instance, "init", &ints(&[1, 0, 3])), ok(&[]));
    assert_eq!(
        entries(&instance, "t"),
        [Some(0), Some(2), Some(1), Some(0), None]
    );
    assert_eq!(call(&mut instance, "init", &ints(&[4, 2, 1])), ok(&[]));
    assert_eq!(entries(&instance, "t")[4], Some(0));
    // Items given as expressions, including a null.
    assert_eq!(
        call(&mut instance, "init_expressions", &ints(&[0, 0, 3])),
        ok(&[])
    );
    assert_eq!(
        entries(&instance, "t"),
        [Some(1), None, Some(2), Some(0), Some(0)]
    );
    // Empty copies at the ends are fine, one past traps; nothing changes.
    assert_eq!(call(&mut instance, "init", &ints(&[5, 3, 0])), ok(&[]));
    let before = entries(&instance, "t");
    for args in [
        [0, 4, 0],
        [6, 0, 0],
        [3, 0, 3],
        [0, 1, 3],
        [0, 0, 4],
        [0, 0, -1],
        [-1, 0, 1],
    ] {
        assert_eq!(
            call(&mut instance, "init", &ints(&args)),
            trap(Trap::OutOfBoundsTable),
            "{args:?}"
        );
        assert_eq!(entries(&instance, "t"), before, "{args:?}");
    }
}

#[test]
fn dropped_active_and_declarative_segments_are_empty() {
    let mut instance = Instance::new(&init_module()).unwrap();
    // Active and declarative segments are gone once instantiation is over.
    for name in ["init_active", "init_declarative"] {
        assert_eq!(call(&mut instance, name, &ints(&[0, 0, 0])), ok(&[]));
        assert_eq!(
            call(&mut instance, name, &ints(&[0, 0, 1])),
            trap(Trap::OutOfBoundsTable)
        );
    }
    // Dropping a passive segment empties it, and dropping twice is fine.
    assert_eq!(call(&mut instance, "init", &ints(&[0, 0, 1])), ok(&[]));
    assert_eq!(call(&mut instance, "drop", &[]), ok(&[]));
    assert_eq!(call(&mut instance, "drop", &[]), ok(&[]));
    assert_eq!(call(&mut instance, "init", &ints(&[0, 0, 0])), ok(&[]));
    assert_eq!(
        call(&mut instance, "init", &ints(&[0, 0, 1])),
        trap(Trap::OutOfBoundsTable)
    );
    assert_eq!(call(&mut instance, "drop_active", &[]), ok(&[]));
    assert_eq!(call(&mut instance, "drop_declarative", &[]), ok(&[]));
    assert_eq!(
        call(&mut instance, "init_expressions", &ints(&[0, 0, 3])),
        ok(&[])
    );
}

#[test]
fn element_segments_may_use_expressions_globals_and_offsets_from_globals() {
    let mut m = Module::new();
    add_constants(&mut m);
    m.table(6, None);
    m.export("t", 1, 0);
    let offset = m.global(I32, false, Code::new().i32(2));
    let fixed = m.global(FUNCREF, false, Code::new().ref_func(2));
    m.active_expressions(
        Code::new().global_get(offset),
        &[
            Code::new().global_get(fixed),
            Code::new().ref_null(),
            Code::new().ref_func(0),
        ],
    );
    m.export_func("g", &[], &[], &[], Code::new());
    let instance = Instance::new(&m.build()).unwrap();
    assert_eq!(
        entries(&instance, "t"),
        [None, None, Some(2), None, Some(0), None]
    );
}

#[test]
fn a_segment_outside_its_table_fails_instantiation_with_the_engines_message() {
    let mut m = Module::new();
    add_constants(&mut m);
    m.table(2, None);
    m.active_expressions(
        Code::new().i32(1),
        &[Code::new().ref_func(0), Code::new().ref_func(1)],
    );
    assert_eq!(
        Instance::new(&m.build()).err(),
        Some(InstantiateError::Segment(
            "Element is trying to set an out of bounds table index".to_string()
        ))
    );
}

// ----- externref -----

fn ext(handle: u32) -> Value {
    Value::ExternRef(Some(handle))
}

const EXT_NULL: Value = Value::ExternRef(None);

/// `externref` tables 0 (size 3, at most 8) and 1 (size 2), a mutable global,
/// and an export for each way to use them.
pub(super) fn extern_module() -> Vec<u8> {
    let mut m = Module::new();
    m.table_of(EXTERNREF, 3, Some(8));
    m.table_of(EXTERNREF, 2, None);
    m.export("t", 1, 0);
    m.export("u", 1, 1);
    let slot = m.global(EXTERNREF, true, Code::new().ref_null_extern());
    let fixed = m.global(EXTERNREF, false, Code::new().ref_null_extern());
    m.export("slot", 3, slot);
    m.export("fixed", 3, fixed);
    // 0: passive [null, null, global.get fixed]; 1: active at table 0 offset 1.
    m.passive_extern_expressions(&[
        Code::new().ref_null_extern(),
        Code::new().ref_null_extern(),
        Code::new().global_get(fixed),
    ]);
    m.active_extern_expressions(0, 1, &[Code::new().ref_null_extern()]);
    m.export_func("id", &[EXTERNREF], &[EXTERNREF], &[], Code::new().get(0));
    m.export_func(
        "is_null",
        &[EXTERNREF],
        &[I32],
        &[],
        Code::new().get(0).ref_is_null(),
    );
    m.export_func(
        "set",
        &[I32, EXTERNREF],
        &[],
        &[],
        Code::new().get(0).get(1).table_set(0),
    );
    m.export_func(
        "set_u",
        &[I32, EXTERNREF],
        &[],
        &[],
        Code::new().get(0).get(1).table_set(1),
    );
    m.export_func(
        "get",
        &[I32],
        &[EXTERNREF],
        &[],
        Code::new().get(0).table_get(0),
    );
    m.export_func(
        "grow",
        &[EXTERNREF, I32],
        &[I32],
        &[],
        Code::new().get(0).get(1).table_grow(0),
    );
    m.export_func(
        "fill",
        &[I32, EXTERNREF, I32],
        &[],
        &[],
        Code::new().get(0).get(1).get(2).table_fill(0),
    );
    m.export_func(
        "copy",
        &[I32, I32, I32],
        &[],
        &[],
        Code::new().get(0).get(1).get(2).table_copy(0, 0),
    );
    m.export_func(
        "copy_to",
        &[I32, I32, I32],
        &[],
        &[],
        Code::new().get(0).get(1).get(2).table_copy(1, 0),
    );
    m.export_func(
        "init",
        &[I32, I32, I32],
        &[],
        &[],
        Code::new().get(0).get(1).get(2).table_init(0, 0),
    );
    m.export_func("drop", &[], &[], &[], Code::new().elem_drop(0));
    m.export_func("size", &[], &[I32], &[], Code::new().table_size(0));
    m.export_func(
        "store",
        &[EXTERNREF],
        &[],
        &[],
        Code::new().get(0).global_set(slot),
    );
    m.export_func("load", &[], &[EXTERNREF], &[], Code::new().global_get(slot));
    m.export_func(
        "local",
        &[EXTERNREF],
        &[I32, EXTERNREF],
        &[(1, EXTERNREF)],
        Code::new().get(1).ref_is_null().get(0).raw(&[0x22, 1]),
    );
    m.export_func(
        "pick",
        &[I32, EXTERNREF, EXTERNREF],
        &[EXTERNREF],
        &[],
        Code::new().get(1).get(2).get(0).raw(&[0x1c, 1, EXTERNREF]),
    );
    m.export_func(
        "block",
        &[I32, EXTERNREF],
        &[EXTERNREF],
        &[],
        Code::new().block(
            &[EXTERNREF],
            Code::new()
                .get(1)
                .get(0)
                .br_if(0)
                .op(op::DROP)
                .ref_null_extern(),
        ),
    );
    m.build()
}

#[test]
fn externref_values_are_opaque_handles_that_move_like_funcrefs() {
    let mut instance = Instance::new(&extern_module()).unwrap();
    assert_eq!(call(&mut instance, "id", &[ext(0)]), ok(&[ext(0)]));
    assert_eq!(
        call(&mut instance, "id", &[ext(u32::MAX)]),
        ok(&[ext(u32::MAX)])
    );
    assert_eq!(call(&mut instance, "id", &[EXT_NULL]), ok(&[EXT_NULL]));
    // Handle zero is a value, not null.
    assert_eq!(
        call(&mut instance, "is_null", &[ext(0)]),
        ok(&[Value::I32(0)])
    );
    assert_eq!(
        call(&mut instance, "is_null", &[EXT_NULL]),
        ok(&[Value::I32(1)])
    );
    assert_eq!(call(&mut instance, "load", &[]), ok(&[EXT_NULL]));
    assert_eq!(call(&mut instance, "store", &[ext(9)]), ok(&[]));
    assert_eq!(call(&mut instance, "load", &[]), ok(&[ext(9)]));
    assert_eq!(instance.global("slot"), Some(ext(9)));
    assert_eq!(instance.global("fixed"), Some(EXT_NULL));
    assert_eq!(
        call(&mut instance, "local", &[ext(4)]),
        ok(&[Value::I32(1), ext(4)])
    );
    assert_eq!(
        call(&mut instance, "pick", &[Value::I32(1), ext(1), ext(2)]),
        ok(&[ext(1)])
    );
    assert_eq!(
        call(&mut instance, "pick", &[Value::I32(0), ext(1), ext(2)]),
        ok(&[ext(2)])
    );
    assert_eq!(
        call(&mut instance, "block", &[Value::I32(1), ext(3)]),
        ok(&[ext(3)])
    );
    assert_eq!(
        call(&mut instance, "block", &[Value::I32(0), ext(3)]),
        ok(&[EXT_NULL])
    );
    // A funcref where an externref is wanted is a type error.
    assert_eq!(
        call(&mut instance, "id", &[NULL]),
        Err(CallError::ArgumentType {
            index: 0,
            expected: ValueType::Ref(RefType::ExternRef),
            found: ValueType::Ref(RefType::FuncRef),
        })
    );
}

fn extern_entries(instance: &Instance, name: &str) -> Vec<Option<u32>> {
    (0..instance.table_size(name).unwrap())
        .map(|index| match instance.table_get(name, index).unwrap() {
            Value::ExternRef(entry) => entry,
            other => panic!("{other:?}"),
        })
        .collect()
}

#[test]
fn externref_tables_use_the_same_instructions() {
    let mut instance = Instance::new(&extern_module()).unwrap();
    assert_eq!(extern_entries(&instance, "t"), [None; 3]);
    assert_eq!(
        call(&mut instance, "set", &[Value::I32(1), ext(5)]),
        ok(&[])
    );
    assert_eq!(call(&mut instance, "get", &[Value::I32(1)]), ok(&[ext(5)]));
    assert_eq!(
        call(&mut instance, "set", &[Value::I32(3), ext(5)]),
        trap(Trap::OutOfBoundsTable)
    );
    assert_eq!(
        call(&mut instance, "grow", &[ext(7), Value::I32(2)]),
        ok(&[Value::I32(3)])
    );
    assert_eq!(
        extern_entries(&instance, "t"),
        [None, Some(5), None, Some(7), Some(7)]
    );
    assert_eq!(
        call(&mut instance, "grow", &[ext(1), Value::I32(4)]),
        ok(&[Value::I32(-1)])
    );
    assert_eq!(
        call(
            &mut instance,
            "fill",
            &[Value::I32(0), ext(2), Value::I32(2)]
        ),
        ok(&[])
    );
    assert_eq!(
        extern_entries(&instance, "t"),
        [Some(2), Some(2), None, Some(7), Some(7)]
    );
    assert_eq!(
        call(
            &mut instance,
            "copy",
            &[Value::I32(2), Value::I32(0), Value::I32(3)]
        ),
        ok(&[])
    );
    assert_eq!(
        extern_entries(&instance, "t"),
        [Some(2), Some(2), Some(2), Some(2), None]
    );
    assert_eq!(
        call(
            &mut instance,
            "copy_to",
            &[Value::I32(0), Value::I32(3), Value::I32(2)]
        ),
        ok(&[])
    );
    assert_eq!(extern_entries(&instance, "u"), [Some(2), None]);
    // The passive segment is all nulls: initialising from it clears entries.
    assert_eq!(
        call(
            &mut instance,
            "init",
            &[Value::I32(0), Value::I32(0), Value::I32(2)]
        ),
        ok(&[])
    );
    assert_eq!(extern_entries(&instance, "t")[..3], [None, None, Some(2)]);
    assert_eq!(call(&mut instance, "drop", &[]), ok(&[]));
    assert_eq!(
        call(
            &mut instance,
            "init",
            &[Value::I32(0), Value::I32(0), Value::I32(1)]
        ),
        trap(Trap::OutOfBoundsTable)
    );
    // An externref table cannot feed a funcref-typed call: that is a
    // validation error, not a runtime one.
    let mut m = Module::new();
    m.table_of(EXTERNREF, 1, None);
    let ty = m.ty(&[], &[]);
    m.export_func("f", &[], &[], &[], Code::new().i32(0).call_indirect(ty, 0));
    assert!(matches!(
        Instance::new(&m.build()),
        Err(InstantiateError::Invalid(_))
    ));
}

// ----- with imports -----

#[test]
fn imported_functions_are_references_too() {
    let mut m = Module::new();
    let ty = m.ty(&[I32], &[I32]);
    let host = m.import_func("env", "triple", ty);
    let own = m.func(ty, &[], Code::new().get(0).i32(1).op(op::I32_ADD));
    m.table(3, None);
    m.export("t", 1, 0);
    m.declarative_elements(&[host, own]);
    m.export_func(
        "install",
        &[],
        &[],
        &[],
        Code::new().i32(2).ref_func(host).table_set(0),
    );
    m.export_func(
        "dispatch",
        &[I32, I32],
        &[I32],
        &[],
        Code::new().get(1).get(0).call_indirect(ty, 0),
    );
    m.export_func("host", &[], &[FUNCREF], &[], Code::new().ref_func(host));
    let mut imports = Imports::new();
    imports.function(
        "env",
        "triple",
        HostFunction::new(&[ValueType::I32], &[ValueType::I32], |_, args| match args {
            [Value::I32(v)] => Ok(vec![Value::I32(v * 3)]),
            _ => Err(HostError::new("arguments")),
        }),
    );
    let mut instance = Instance::with_imports(&m.build(), imports).unwrap();
    assert_eq!(call(&mut instance, "host", &[]), ok(&[func(host)]));
    assert_eq!(call(&mut instance, "install", &[]), ok(&[]));
    assert_eq!(entries(&instance, "t"), [None, None, Some(host)]);
    assert_eq!(
        call(&mut instance, "dispatch", &ints(&[2, 7])),
        ok(&[Value::I32(21)])
    );
}

#[test]
fn imports_with_reference_types_stay_refused() {
    let mut m = Module::new();
    let ty = m.ty(&[FUNCREF], &[]);
    m.import_func("env", "f", ty);
    m.export_func("g", &[], &[], &[], Code::new());
    let mut imports = Imports::new();
    imports.function("env", "f", HostFunction::new(&[], &[], |_, _| Ok(vec![])));
    match Instance::with_imports(&m.build(), imports) {
        Err(InstantiateError::Unsupported(what)) => assert!(what.contains("reference"), "{what}"),
        other => panic!("{:?}", other.err()),
    }
}

// ----- robustness -----

#[test]
fn mutated_table_modules_are_survived() {
    let originals = [
        dispatch_module(),
        grow_module(2, Some(6)),
        bulk_module(),
        init_module(),
        extern_module(),
    ];
    let mut runs = 0;
    for original in originals {
        for position in 0..original.len() {
            for replacement in [
                0x00, 0x01, 0x02, 0x10, 0x25, 0x26, 0x70, 0xd0, 0xd2, 0xfc, 0xff,
            ] {
                if original[position] == replacement {
                    continue;
                }
                let mut bytes = original.clone();
                bytes[position] = replacement;
                let limits = Limits {
                    fuel: 1000,
                    max_table_entries: 64,
                    max_memory_pages: 2,
                    ..Limits::default()
                };
                if let Ok(mut instance) = Instance::with_limits(&bytes, limits) {
                    let names: Vec<String> =
                        instance.exports().map(|(n, _)| n.to_string()).collect();
                    for name in names {
                        let args: Option<Vec<Value>> = instance.function_type(&name).map(|t| {
                            t.params
                                .iter()
                                .map(|&p| {
                                    Value::from_bits(p, if p == ValueType::I32 { 2 } else { 0 })
                                        .unwrap_or(Value::I32(0))
                                })
                                .collect()
                        });
                        if let Some(args) = args {
                            let _ = instance.call(&name, &args);
                        }
                    }
                }
                runs += 1;
            }
        }
    }
    assert!(runs > 2000, "{runs}");
}
