// SPDX-License-Identifier: BSD-3-Clause
//! Tests of the functions of other instances in an instance's tables, and of
//! host functions that run an instance that is already running.

use std::cell::RefCell;
use std::rc::Rc;

use super::builder::{Code, I32, Module, VOID, op};
use super::table_tests::dispatch_module;
use super::*;

/// A shared host function that runs function `index` of `callee`, on the fuel
/// of its caller and with its traps, and is found again by `origin`.
fn via(callee: &Rc<Instance>, index: u32, origin: Origin) -> HostFunction {
    let ty = callee.function_type_at(index).unwrap().clone();
    let callee = Rc::clone(callee);
    HostFunction::shared(&ty.params, &ty.results, move |caller, args| {
        let (outcome, left) = callee.call_index_on(index, args, caller.fuel());
        caller.set_fuel(left);
        outcome.map_err(|error| match error {
            CallError::Trap(trap) => HostError::from_trap(trap),
            other => HostError::new(other.to_string()),
        })
    })
    .with_origin(origin)
}

fn provider() -> Rc<Instance> {
    let mut m = Module::new();
    m.export_func(
        "triple",
        &[I32],
        &[I32],
        &[],
        Code::new().get(0).i32(3).op(op::I32_MUL),
    );
    m.export_func(
        "add",
        &[I32, I32],
        &[I32],
        &[],
        Code::new().get(0).get(1).op(op::I32_ADD),
    );
    m.export_func(
        "spin",
        &[I32],
        &[I32],
        &[],
        Code::new().loop_(VOID, Code::new().br(0)).get(0),
    );
    m.export_func("boom", &[I32], &[I32], &[], Code::new().op(0x00).get(0));
    Rc::new(Instance::new(&m.build()).unwrap())
}

fn dispatcher() -> Instance {
    Instance::new(&dispatch_module()).unwrap()
}

fn dispatch(owner: &mut Instance, entry: i32, x: i32) -> Result<Vec<Value>, CallError> {
    owner.call("dispatch", &[Value::I32(entry), Value::I32(x)])
}

#[test]
fn a_table_dispatches_to_a_function_of_another_instance() {
    let provider = provider();
    let mut owner = dispatcher();
    let index = owner.add_function(via(&provider, 0, (1, 0))).unwrap();
    // Past the instance's own two functions.
    assert_eq!(index, 7);
    let table = owner.exported_table("t").unwrap();
    table.set(2, Value::FuncRef(Some(index))).unwrap();
    assert_eq!(dispatch(&mut owner, 2, 7), Ok(vec![Value::I32(21)]));
    // The table, `table.get` and the host see the same function.
    assert_eq!(
        owner.call("fetch", &[Value::I32(2)]),
        Ok(vec![Value::FuncRef(Some(index))])
    );
    assert_eq!(table.get(2), Some(Value::FuncRef(Some(index))));
    // The same origin is the same function, and an import of it is found too.
    assert_eq!(owner.add_function(via(&provider, 0, (1, 0))), Some(index));
    assert_eq!(owner.function_of((1, 0)), Some(index));
    assert_eq!(owner.function_of((1, 1)), None);
}

#[test]
fn a_foreign_function_of_another_signature_traps_like_any_other() {
    let provider = provider();
    let mut owner = dispatcher();
    let wrong = owner.add_function(via(&provider, 1, (1, 1))).unwrap();
    let table = owner.exported_table("t").unwrap();
    table.set(3, Value::FuncRef(Some(wrong))).unwrap();
    assert_eq!(
        dispatch(&mut owner, 3, 1),
        Err(CallError::Trap(Trap::BadSignature))
    );
    // A null entry traps the same way.
    assert_eq!(
        dispatch(&mut owner, 1, 5),
        Err(CallError::Trap(Trap::BadSignature))
    );
}

#[test]
fn a_trap_and_the_fuel_of_a_foreign_function_are_the_callers() {
    let provider = provider();
    let mut owner = dispatcher();
    let table = owner.exported_table("t").unwrap();
    for (position, function) in [2u32, 3].into_iter().enumerate() {
        let index = owner
            .add_function(via(&provider, function, (1, function)))
            .unwrap();
        table
            .set(position as u32, Value::FuncRef(Some(index)))
            .unwrap();
    }
    owner.set_fuel(10_000);
    // The endless one ends the caller's call with nothing left.
    assert_eq!(
        dispatch(&mut owner, 0, 1),
        Err(CallError::Trap(Trap::OutOfFuel))
    );
    assert_eq!(owner.fuel_left(), 0);
    owner.set_fuel(10_000);
    assert_eq!(
        dispatch(&mut owner, 1, 1),
        Err(CallError::Trap(Trap::Unreachable))
    );
    assert!(owner.fuel_left() > 0);
}

#[test]
fn the_functions_a_table_holds_are_bounded() {
    let provider = provider();
    let owner = dispatcher();
    for number in 0..MAX_FOREIGN_FUNCTIONS {
        assert!(
            owner
                .add_function(via(&provider, 0, (2, number as u32)))
                .is_some(),
            "{number}"
        );
    }
    assert_eq!(owner.add_function(via(&provider, 0, (3, 0))), None);
    // One it holds already is still found.
    assert!(owner.add_function(via(&provider, 0, (2, 5))).is_some());
}

/// `f()` calls the import `h` and answers `h() * 10 + counter`, and `g()`
/// counts and answers the counter, over one global.
fn reentrant_module() -> Vec<u8> {
    let mut m = Module::new();
    let h_type = m.ty(&[], &[I32]);
    let h = m.import_func("env", "h", h_type);
    let counter = m.global(I32, true, Code::new().i32(0));
    m.export_func(
        "g",
        &[],
        &[I32],
        &[],
        Code::new()
            .global_get(counter)
            .i32(1)
            .op(op::I32_ADD)
            .global_set(counter)
            .global_get(counter),
    );
    m.export_func(
        "f",
        &[],
        &[I32],
        &[],
        Code::new()
            .call(h)
            .i32(10)
            .op(op::I32_MUL)
            .global_get(counter)
            .op(op::I32_ADD),
    );
    m.build()
}

type Slot = Rc<RefCell<Option<Rc<Instance>>>>;

/// An instance of `reentrant_module` whose `h` runs function `target` of
/// itself.
fn reentrant(target: &'static str) -> (Rc<Instance>, Slot) {
    let slot: Slot = Rc::new(RefCell::new(None));
    let inner = Rc::clone(&slot);
    let h = HostFunction::shared(&[], &[ValueType::I32], move |caller, args| {
        let me = inner.borrow().clone().unwrap();
        let index = me
            .exports()
            .position(|(name, _)| name == target)
            .and_then(|_| me.function_index(target))
            .unwrap();
        let (outcome, left) = me.call_index_on(index, args, caller.fuel());
        caller.set_fuel(left);
        outcome.map_err(|error| match error {
            CallError::Trap(trap) => HostError::from_trap(trap),
            other => HostError::new(other.to_string()),
        })
    });
    let mut imports = Imports::new();
    imports.function("env", "h", h);
    let me = Rc::new(Instance::with_imports(&reentrant_module(), imports).unwrap());
    *slot.borrow_mut() = Some(Rc::clone(&me));
    (me, slot)
}

#[test]
fn a_host_function_can_run_the_instance_that_called_it() {
    let (me, slot) = reentrant("g");
    // f -> h -> g: the inner activation counts the one global the outer sees.
    assert_eq!(
        me.call_index_on(2, &[], u64::MAX).0,
        Ok(vec![Value::I32(11)])
    );
    assert_eq!(
        me.call_index_on(2, &[], u64::MAX).0,
        Ok(vec![Value::I32(22)])
    );
    // Break the cycle the test built.
    slot.borrow_mut().take();
}

#[test]
fn mutual_recursion_through_hosts_ends_in_a_stack_overflow() {
    // f -> h -> f -> h ... only the nesting bound ends it, and does so on a
    // native stack far smaller than a thread usually has.
    let outcome = std::thread::Builder::new()
        .stack_size(512 * 1024)
        .spawn(|| {
            let (me, slot) = reentrant("f");
            let outcome = me.call_index_on(2, &[], u64::MAX).0;
            slot.borrow_mut().take();
            outcome
        })
        .unwrap()
        .join()
        .unwrap();
    assert_eq!(outcome, Err(CallError::Trap(Trap::StackOverflow)));
}

#[test]
fn recursion_below_the_bound_through_hosts_returns() {
    // The bound is on how many host calls run at once, not on how many are
    // made: a chain of nested calls well under it returns, and so does one
    // after an overflow has unwound.
    let (me, slot) = reentrant("g");
    for _ in 0..MAX_HOST_DEPTH * 2 {
        assert!(me.call_index_on(2, &[], u64::MAX).0.is_ok());
    }
    slot.borrow_mut().take();
}

#[test]
fn b3_rechecks_mutable_table_targets_across_instances() {
    let mut other = provider();
    let mut owner = dispatcher();
    Rc::get_mut(&mut other).unwrap().enable_b3();
    assert_eq!(owner.enable_b3().safepoints, 1);
    let table = owner.exported_table("t").unwrap();
    let good = owner.add_function(via(&other, 0, (1, 0))).unwrap();
    let wrong = owner.add_function(via(&other, 1, (1, 1))).unwrap();
    let spin = owner.add_function(via(&other, 2, (1, 2))).unwrap();
    owner.set_fuel(5);
    for (target, result) in [
        (Some(good), Ok(vec![Value::I32(21)])),
        (Some(wrong), Err(CallError::Trap(Trap::BadSignature))),
        (None, Err(CallError::Trap(Trap::BadSignature))),
        (Some(spin), Err(CallError::Trap(Trap::OutOfFuel))),
        (Some(0), Ok(vec![Value::I32(8)])),
    ] {
        table.set(2, Value::FuncRef(target)).unwrap();
        assert_eq!(dispatch(&mut owner, 2, 7), result);
        if target == Some(spin) {
            assert_eq!(owner.fuel_left(), 0);
        }
    }
    assert_eq!(owner.b3_report().ir_entries, 8);
    assert!(other.b3_report().ir_entries > 1);
}
