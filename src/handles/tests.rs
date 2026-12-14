// SPDX-License-Identifier: BSD-3-Clause
//! Tests for the VM session and its root handles.

use super::*;
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

#[derive(Debug, Default)]
struct Obj {
    label: u32,
    slots: Vec<Value>,
}

impl Trace for Obj {
    fn trace(&self, tracer: &mut Tracer<'_, Self>) {
        for &slot in &self.slots {
            slot.trace(tracer);
        }
    }
}

type TestVm = Vm<Obj>;

fn obj(vm: &TestVm, label: u32) -> Value {
    vm.alloc(Obj {
        label,
        slots: Vec::new(),
    })
    .unwrap()
}

fn link(vm: &TestVm, from: Value, to: Value) {
    vm.write(from, |o| o.slots.push(to)).unwrap();
}

fn alive(vm: &TestVm, value: Value) -> bool {
    vm.is_live(value).unwrap()
}

fn collect(vm: &TestVm) -> Collection {
    let report = vm.collect().unwrap();
    vm.verify().unwrap();
    report
}

#[test]
fn values_separate_scalars_from_cells() {
    let vm = TestVm::new();
    let cell = obj(&vm, 1);
    assert!(cell.is_cell() && cell.handle().is_some() && cell.bits().is_none());
    assert!(!Value::int32(3).is_cell() && Value::int32(3).bits().is_some());
    assert_eq!(Value::number(3.0), Value::int32(3));
    assert_eq!(
        Value::number(-0.0).bits().map(ValueBits::is_double),
        Some(true)
    );
    assert_eq!(
        Value::number(f64::from_bits(0xffff_0000_0000_0000))
            .bits()
            .map(ValueBits::is_double),
        Some(true)
    );

    for scalar in [
        ValueBits::UNDEFINED,
        ValueBits::NULL,
        ValueBits::TRUE,
        ValueBits::FALSE,
        ValueBits::from_i32(-5),
        ValueBits::from_number_purified(2.5),
    ] {
        assert_eq!(Value::from_bits(scalar), Ok(Value::Scalar(scalar)));
    }
    // Sentinels, cell-shaped words, callees and malformed words are not JS scalars.
    for bad in [
        ValueBits::EMPTY,
        ValueBits::DELETED,
        ValueBits::from_raw(0x0000_7f12_3456_7890),
        ValueBits::from_raw(0x3),
        ValueBits::from_raw(0xe),
        ValueBits::from_raw(0xfffe_0001_0000_0000),
    ] {
        assert_eq!(Value::from_bits(bad), Err(VmError::NotAScalar), "{bad:?}");
    }
}

#[test]
fn protect_follows_the_counted_set_rules() {
    let vm = TestVm::new();
    let cell = obj(&vm, 1);
    let scalar = Value::int32(7);

    // Scalars are ignored in both directions and change nothing.
    let before = vm.stats().unwrap();
    vm.protect(scalar).unwrap();
    assert!(!vm.unprotect(scalar).unwrap());
    assert_eq!(vm.protect_count(scalar).unwrap(), 0);
    assert_eq!(vm.stats().unwrap(), before);

    // Unprotecting something that was never protected is `false`, not an underflow.
    assert!(!vm.unprotect(cell).unwrap());
    assert_eq!(vm.protect_count(cell).unwrap(), 0);

    for expected in 1..=3 {
        vm.protect(cell).unwrap();
        assert_eq!(vm.protect_count(cell).unwrap(), expected);
        vm.verify().unwrap();
    }
    let stats = vm.stats().unwrap();
    assert_eq!(
        (
            stats.protected_cells,
            stats.protected_refs,
            stats.heap_roots
        ),
        (1, 3, 1)
    );
    assert_eq!(collect(&vm).freed_cells, 0);

    assert!(!vm.unprotect(cell).unwrap());
    assert!(!vm.unprotect(cell).unwrap());
    assert!(alive(&vm, cell));
    assert_eq!(
        collect(&vm).freed_cells,
        0,
        "one protect is still outstanding"
    );
    assert!(
        vm.unprotect(cell).unwrap(),
        "the last unprotect reports removal"
    );
    assert!(
        !vm.unprotect(cell).unwrap(),
        "an extra unprotect stays false"
    );
    assert_eq!(vm.protect_count(cell).unwrap(), 0);
    assert_eq!(vm.stats().unwrap().heap_roots, 0);

    assert_eq!(collect(&vm).freed_cells, 1);
    assert!(!alive(&vm, cell));
    assert_eq!(vm.protect(cell), Err(VmError::Stale));
    assert_eq!(vm.unprotect(cell), Err(VmError::Stale));
    assert_eq!(vm.protect_count(cell), Err(VmError::Stale));
}

#[test]
fn protected_object_count_matches_heap_accounting() {
    // Heap::protectedObjectCount counts protected cells once, plus every strong slot
    // whose cell is not protected. Scalars count nowhere.
    let vm = TestVm::new();
    let (a, b) = (obj(&vm, 1), obj(&vm, 2));
    let count = |vm: &TestVm| vm.stats().unwrap().protected_object_count;

    let s1 = Strong::new(&vm, Some(a)).unwrap();
    let s2 = Strong::new(&vm, Some(a)).unwrap();
    let _s3 = Strong::new(&vm, Some(b)).unwrap();
    let _scalar = Strong::new(&vm, Some(Value::int32(1))).unwrap();
    assert_eq!(count(&vm), 3, "two slots on a plus one on b");

    vm.protect(a).unwrap();
    assert_eq!(count(&vm), 2, "a is counted once through the protect set");
    vm.protect(a).unwrap();
    assert_eq!(count(&vm), 2);
    vm.unprotect(a).unwrap();
    vm.unprotect(a).unwrap();
    assert_eq!(count(&vm), 3);

    drop(s1);
    drop(s2);
    assert_eq!(count(&vm), 1);
    let stats = vm.stats().unwrap();
    assert_eq!(
        (stats.strong_slots, stats.strong_cells, stats.strong_scalars),
        (2, 1, 1)
    );
    vm.verify().unwrap();
}

#[test]
fn strong_slots_hold_cells_scalars_or_nothing() {
    let vm = TestVm::new();
    let cell = obj(&vm, 1);

    let mut empty = Strong::new(&vm, None).unwrap();
    assert!(!empty.is_set() && empty.get().is_none());
    assert_eq!(vm.stats().unwrap().strong_slots, 1);

    let scalar = Strong::new(&vm, Some(Value::TRUE)).unwrap();
    assert_eq!(scalar.get(), Some(Value::TRUE));
    let stats = vm.stats().unwrap();
    assert_eq!(
        (stats.strong_slots, stats.strong_scalars, stats.heap_roots),
        (2, 1, 0)
    );

    empty.set(cell).unwrap();
    assert_eq!(vm.stats().unwrap().heap_roots, 1);
    assert_eq!(collect(&vm).freed_cells, 0);
    assert_eq!(empty.get(), Some(cell));

    empty.clear();
    assert!(empty.get().is_none());
    assert_eq!(vm.stats().unwrap().strong_slots, 1);
    assert_eq!(collect(&vm).freed_cells, 1);
    // A cleared strong allocates a fresh slot on the next set, like Strong::set(vm, ...).
    empty.set(Value::int32(9)).unwrap();
    assert_eq!(empty.get(), Some(Value::int32(9)));
    assert_eq!(vm.stats().unwrap().strong_slots, 2);
    drop(scalar);
    drop(empty);
    assert_eq!(vm.stats().unwrap(), Stats { ..Stats::default() });
}

#[test]
fn strong_copies_swaps_and_reassignments_are_independent_slots() {
    let vm = TestVm::new();
    let (a, b) = (obj(&vm, 1), obj(&vm, 2));
    let mut first = Strong::new(&vm, Some(a)).unwrap();
    let second = first.try_clone().unwrap();
    assert_eq!(second.get(), Some(a));
    assert_eq!(vm.stats().unwrap().strong_slots, 2);
    assert_eq!(vm.stats().unwrap().heap_roots, 2);

    drop(first.try_clone().unwrap());
    first.clear();
    assert_eq!(
        collect(&vm).freed_cells,
        1,
        "only b is unreachable; a is still held by the copy"
    );
    assert!(alive(&vm, a) && !alive(&vm, b));
    assert!(
        first.try_clone().unwrap().get().is_none(),
        "copying a cleared strong is cleared"
    );

    let c = obj(&vm, 3);
    let mut third = Strong::new(&vm, Some(c)).unwrap();
    let mut fourth = second.try_clone().unwrap();
    third.swap(&mut fourth).unwrap();
    assert_eq!((third.get(), fourth.get()), (Some(a), Some(c)));

    // Reassigning releases the old root immediately.
    third.set(c).unwrap();
    drop(second);
    assert_eq!(collect(&vm).freed_cells, 1);
    assert!(!alive(&vm, a));
    vm.verify().unwrap();
}

#[test]
fn strong_survives_collection_and_drop_releases() {
    let vm = TestVm::new();
    let (a, b) = (obj(&vm, 1), obj(&vm, 2));
    link(&vm, a, b);
    link(&vm, b, a);
    let strong = Strong::new(&vm, Some(a)).unwrap();
    for _ in 0..3 {
        assert_eq!(collect(&vm).live_cells, 2);
    }
    assert_eq!(vm.read(b, |o| o.label).unwrap(), 2);
    drop(strong);
    assert_eq!(collect(&vm).freed_cells, 2);
    assert_eq!(vm.read(a, |o| o.label), Err(VmError::Stale));
}

#[test]
fn weak_never_roots_and_goes_absent_for_good() {
    let vm = TestVm::new();
    let cell = obj(&vm, 1);
    let weak = Weak::new(&vm, cell).unwrap();
    assert_eq!(weak.get().unwrap(), Some(cell));
    assert!(weak.was(cell) && !weak.was(Value::NULL));

    let strong = Strong::new(&vm, Some(cell)).unwrap();
    collect(&vm);
    assert_eq!(
        weak.get().unwrap(),
        Some(cell),
        "a strong slot keeps the target"
    );
    drop(strong);
    let report = collect(&vm);
    assert_eq!((report.freed_cells, report.weaks_cleared), (1, 1));
    assert_eq!(weak.get().unwrap(), None);
    assert!(weak.was(cell), "was() still remembers the old target");

    // The slot is reused for a new cell; the weak must not see it.
    let reused = obj(&vm, 2);
    assert_eq!(
        reused.handle().unwrap().index(),
        cell.handle().unwrap().index()
    );
    assert_eq!(weak.get().unwrap(), None);
    assert!(!weak.was(reused));
    collect(&vm);
    assert_eq!(weak.get().unwrap(), None);
}

#[test]
fn weak_set_clear_and_drop_manage_registrations() {
    let vm = TestVm::new();
    let (a, b) = (obj(&vm, 1), obj(&vm, 2));
    let keep = Strong::new(&vm, Some(a)).unwrap();
    assert_eq!(
        Weak::new(&vm, Value::int32(1)).err(),
        Some(VmError::NotACell)
    );

    let mut weak = Weak::empty(&vm);
    assert_eq!(weak.get().unwrap(), None);
    assert_eq!(vm.stats().unwrap().weaks, 0);
    weak.set(a).unwrap();
    assert_eq!(vm.stats().unwrap().weaks, 1);
    weak.set(b).unwrap();
    assert_eq!(
        vm.stats().unwrap().weaks,
        1,
        "set replaces the registration"
    );
    assert!(weak.was(b) && !weak.was(a));
    collect(&vm);
    assert_eq!(weak.get().unwrap(), None, "b was only weakly held");
    assert!(weak.set(Value::NULL).is_err());
    assert!(weak.was(b), "a failed set keeps the old target");

    weak.set(a).unwrap();
    assert_eq!(weak.get().unwrap(), Some(a));
    weak.clear();
    assert_eq!((weak.get().unwrap(), vm.stats().unwrap().weaks), (None, 0));
    let second = Weak::new(&vm, a).unwrap();
    drop(second);
    assert_eq!(vm.stats().unwrap().weaks, 0);
    drop(keep);
    vm.verify().unwrap();
}

#[test]
fn scopes_root_until_they_end_and_nest() {
    let vm = TestVm::new();
    let outer_cell;
    let stray = obj(&vm, 0);
    {
        let outer = vm.scope().unwrap();
        let a = outer
            .alloc(Obj {
                label: 1,
                slots: vec![],
            })
            .unwrap();
        outer_cell = a.value();
        assert_eq!(
            outer.root(Value::int32(5)).unwrap().value(),
            Value::int32(5)
        );
        assert_eq!(vm.stats().unwrap().scoped_scalars, 1);
        {
            let inner = vm.scope().unwrap();
            let b = inner
                .alloc(Obj {
                    label: 2,
                    slots: vec![],
                })
                .unwrap();
            link(&vm, a.value(), b.value());
            assert_eq!(vm.stats().unwrap().scopes, 2);
            assert_eq!((outer.len(), inner.len()), (2, 1));
            let report = collect(&vm);
            assert_eq!(report.freed_cells, 1, "only the stray cell is unrooted");
            assert!(!alive(&vm, stray));
        }
        // The inner scope's root is gone but the edge from the outer cell keeps b.
        assert_eq!(collect(&vm).freed_cells, 0);
        vm.write(a.value(), |o| o.slots.clear()).unwrap();
        assert_eq!(collect(&vm).freed_cells, 1);
        assert_eq!(vm.stats().unwrap().scopes, 1);
        assert!(alive(&vm, outer_cell));
    }
    assert_eq!(
        vm.stats().unwrap(),
        Stats {
            heap_cells: 1,
            ..Stats::default()
        }
    );
    assert_eq!(collect(&vm).freed_cells, 1);
    assert!(!alive(&vm, outer_cell));
    assert!(vm.scope().unwrap().is_empty());
}

#[test]
fn releases_requested_while_the_vm_is_busy_are_deferred() {
    let vm = TestVm::new();
    let cell = obj(&vm, 1);
    let strong = Strong::new(&vm, Some(cell)).unwrap();
    let scope = vm.scope().unwrap();
    scope.root(cell).unwrap();
    assert_eq!(vm.stats().unwrap().heap_roots, 2);

    let result = vm.read(cell, |o| {
        // Re-entering is an error, not a panic, and dropping guards still works.
        assert_eq!(vm.alloc(Obj::default()).err(), Some(VmError::Busy));
        assert_eq!(vm.stats().err(), Some(VmError::Busy));
        drop(strong);
        drop(scope);
        o.label
    });
    assert_eq!(result, Ok(1));
    // The queued releases land on the next VM operation.
    assert_eq!(vm.stats().unwrap().heap_roots, 0);
    assert_eq!(collect(&vm).freed_cells, 1);
    assert_eq!(vm.stats().unwrap(), Stats::default());
}

#[test]
fn values_and_guards_from_another_vm_are_rejected() {
    let (one, two) = (TestVm::new(), TestVm::new());
    let mine = obj(&one, 1);
    let theirs = obj(&two, 2);

    assert_eq!(one.protect(theirs), Err(VmError::WrongVm));
    assert_eq!(one.unprotect(theirs), Err(VmError::WrongVm));
    assert_eq!(one.protect_count(theirs), Err(VmError::WrongVm));
    assert_eq!(one.read(theirs, |o| o.label), Err(VmError::WrongVm));
    assert_eq!(one.write(theirs, |o| o.label), Err(VmError::WrongVm));
    assert_eq!(one.is_live(theirs), Err(VmError::WrongVm));
    assert_eq!(one.throw(theirs).err(), Some(VmError::WrongVm));
    assert_eq!(
        Strong::new(&one, Some(theirs)).err(),
        Some(VmError::WrongVm)
    );
    assert_eq!(Weak::new(&one, theirs).err(), Some(VmError::WrongVm));
    let scope = one.scope().unwrap();
    assert_eq!(scope.root(theirs).err(), Some(VmError::WrongVm));

    let mut strong = Strong::new(&one, Some(mine)).unwrap();
    assert_eq!(strong.set(theirs), Err(VmError::WrongVm));
    assert_eq!(
        strong.get(),
        Some(mine),
        "a rejected set keeps the old value"
    );
    let mut other = Strong::new(&two, Some(theirs)).unwrap();
    assert_eq!(strong.swap(&mut other), Err(VmError::WrongVm));
    assert_eq!((strong.get(), other.get()), (Some(mine), Some(theirs)));
    let mut weak = Weak::new(&one, mine).unwrap();
    assert_eq!(weak.set(theirs), Err(VmError::WrongVm));
    assert!(weak.was(mine));

    // Scalars belong to nobody and work everywhere.
    assert!(two.protect(Value::int32(1)).is_ok());
    assert!(Strong::new(&two, Some(Value::UNDEFINED)).is_ok());
    assert_eq!(one.stats().unwrap().heap_roots, 1);
    assert_eq!(two.stats().unwrap().heap_roots, 1);
    one.verify().unwrap();
    two.verify().unwrap();
}

#[test]
fn a_pending_exception_is_a_root_and_blocks_calls() {
    let vm = TestVm::new();
    let error = obj(&vm, 7);
    assert!(!vm.has_exception().unwrap());
    let thrown = vm.throw(error).unwrap();
    assert!(vm.stats().unwrap().exception_pending);
    assert_eq!(vm.exception().unwrap(), Some(error));
    assert_eq!(vm.throw(Value::NULL).err(), Some(VmError::ExceptionPending));
    for _ in 0..2 {
        assert_eq!(
            collect(&vm).freed_cells,
            0,
            "the pending exception roots its value"
        );
    }

    // With an exception pending, a call returns early and never runs its body.
    let mut ran = false;
    let early = vm.call(|_| {
        ran = true;
        Ok(())
    });
    assert!(early.is_err() && !ran);
    assert_eq!(vm.depth(), 0);

    let caught = vm.catch(thrown).unwrap();
    assert_eq!(caught.get(), Some(error));
    assert!(!vm.has_exception().unwrap());
    assert_eq!(
        collect(&vm).freed_cells,
        0,
        "the catch strong keeps it alive"
    );
    drop(caught);
    assert_eq!(collect(&vm).freed_cells, 1);

    // Scalars can be thrown too; clearing unroots a cell exception.
    let token = vm.throw(Value::int32(3)).unwrap();
    assert_eq!(vm.catch(token).unwrap().get(), Some(Value::int32(3)));
    let second = obj(&vm, 8);
    let token = vm.throw(second).unwrap();
    vm.clear_exception().unwrap();
    assert!(vm.catch(token).unwrap().get().is_none(), "already cleared");
    assert_eq!(collect(&vm).freed_cells, 1);
    vm.verify().unwrap();
}

#[test]
fn nested_calls_propagate_throws_and_track_depth() {
    let vm = TestVm::new();
    let trail = std::cell::RefCell::new(Vec::new());
    let outcome = vm.call(|vm| {
        trail.borrow_mut().push(("outer", vm.depth()));
        let value: Result<u32, Thrown> = vm.call(|vm| {
            trail.borrow_mut().push(("inner", vm.depth()));
            let error = vm.alloc(Obj::default()).unwrap();
            let thrown = vm.throw(error).unwrap();
            assert_eq!(
                vm.collect().unwrap().freed_cells,
                0,
                "unwinding keeps the exception alive"
            );
            Err(thrown)
        });
        // The inner call threw, so everything after it is skipped, like RETURN_IF_EXCEPTION.
        let value = value?;
        trail.borrow_mut().push(("unreachable", vm.depth()));
        Ok(value)
    });
    let thrown = outcome.unwrap_err();
    assert_eq!(*trail.borrow(), vec![("outer", 1), ("inner", 2)]);
    assert_eq!(vm.depth(), 0);
    let caught = vm.catch(thrown).unwrap();
    assert!(caught.get().is_some_and(Value::is_cell));
    assert_eq!(vm.call(|_| Ok(5)).unwrap(), 5);

    // Depth is restored even if a body panics.
    let result = catch_unwind(AssertUnwindSafe(|| {
        let _ = vm.call(|vm| -> Result<(), Thrown> {
            assert_eq!(vm.depth(), 1);
            panic!("boom");
        });
    }));
    assert!(result.is_err());
    assert_eq!(vm.depth(), 0);
}

#[test]
fn explicit_collection_inside_nested_owned_calls() {
    let vm = TestVm::new();
    let outer_scope = vm.scope().unwrap();
    let kept_outer = outer_scope
        .alloc(Obj {
            label: 1,
            slots: vec![],
        })
        .unwrap();
    let dropped_outer = obj(&vm, 2); // never rooted

    let result = vm.call(|vm| {
        let inner_scope = vm.scope().unwrap();
        let kept_inner = inner_scope
            .alloc(Obj {
                label: 3,
                slots: vec![],
            })
            .unwrap();
        let protected = obj(vm, 4);
        vm.protect(protected).unwrap();
        let unrooted = obj(vm, 5);

        let report = vm.collect().unwrap();
        assert_eq!(
            report.freed_cells, 2,
            "the two unrooted cells go, at depth 1"
        );
        assert!(!alive(vm, dropped_outer) && !alive(vm, unrooted));
        assert!(
            alive(vm, kept_outer.value()) && alive(vm, kept_inner.value()) && alive(vm, protected)
        );

        // A deeper call collects again with all of the enclosing roots intact.
        let depth = vm.call(|vm| {
            assert_eq!(vm.collect().unwrap().freed_cells, 0);
            Ok(vm.depth())
        })?;
        assert_eq!(depth, 2);
        let inner_value = kept_inner.value();
        drop(inner_scope);
        Ok((inner_value, protected))
    });
    let (inner_value, protected) = result.unwrap();
    // Outside the call the inner scope is gone; the protect count remains.
    assert_eq!(collect(&vm).freed_cells, 1);
    assert!(!alive(&vm, inner_value) && alive(&vm, protected) && alive(&vm, kept_outer.value()));
    assert!(vm.unprotect(protected).unwrap());
    drop(outer_scope);
    assert_eq!(collect(&vm).freed_cells, 2);
    assert_eq!(vm.stats().unwrap(), Stats::default());
}

#[test]
fn collect_if_needed_follows_the_heap_budget() {
    let vm = TestVm::with_config(Config {
        min_bytes_per_cycle: 1,
        growth_percent: 100,
    });
    assert!(vm.collect_if_needed().unwrap().is_none());
    obj(&vm, 1);
    let report = vm.collect_if_needed().unwrap().unwrap();
    assert_eq!(report.freed_cells, 1);
    assert!(vm.collect_if_needed().unwrap().is_none());
}

/// Outcomes recorded from the native shell (`release/bin/jsc`, WeakRef + `fullGC()` between
/// tasks) for the matching reference patterns: a JS variable plays a Strong slot, an array
/// entry plays one protect count, and a number plays a scalar that roots nothing.
const JSC_GOLDEN: &str = "strong_copy step0: o=alive\n\
protect_counts step0: o=alive\n\
scalar_holds_nothing step0: o=cleared\n\
weak_alone step0: o=cleared\n\
strong_cycle step0: a=alive b=alive\n\
strong_reassign step0: a=alive b=alive\n\
strong_copy step1: o=alive\n\
protect_counts step1: o=alive\n\
strong_cycle step1: a=cleared b=cleared\n\
strong_reassign step1: a=cleared b=alive\n\
strong_copy step2: o=cleared\n\
protect_counts step2: o=cleared\n\
strong_reassign step2: a=cleared b=cleared";

struct Case<'vm> {
    name: &'static str,
    weaks: Vec<(&'static str, Weak<'vm, Obj>)>,
    steps: Vec<Box<dyn FnMut() + 'vm>>,
}

fn state_line(case: &Case<'_>, step: usize) -> String {
    let states: Vec<String> = case
        .weaks
        .iter()
        .map(|(name, weak)| {
            let state = if weak.get().unwrap().is_some() {
                "alive"
            } else {
                "cleared"
            };
            format!("{name}={state}")
        })
        .collect();
    format!("{} step{step}: {}", case.name, states.join(" "))
}

#[test]
fn matches_native_shell_outcomes() {
    use std::cell::RefCell;
    let owner = TestVm::new();
    let vm = &owner;
    let slots: Rc<RefCell<HashMap<&'static str, Strong<'_, Obj>>>> = Rc::default();
    let mut cases: Vec<Case<'_>> = Vec::new();

    macro_rules! strong {
        ($key:expr, $value:expr) => {
            slots
                .borrow_mut()
                .insert($key, Strong::new(vm, $value).unwrap());
        };
    }
    let drop_slot = |key: &'static str| -> Box<dyn FnMut() + '_> {
        let slots = Rc::clone(&slots);
        Box::new(move || {
            slots.borrow_mut().remove(key);
        })
    };
    let noop = || -> Box<dyn FnMut() + '_> { Box::new(|| {}) };

    // strong_copy: two slots on one object.
    let o = obj(vm, 1);
    strong!("copy.s1", Some(o));
    let copy = slots.borrow()["copy.s1"].try_clone().unwrap();
    slots.borrow_mut().insert("copy.s2", copy);
    cases.push(Case {
        name: "strong_copy",
        weaks: vec![("o", Weak::new(vm, o).unwrap())],
        steps: vec![noop(), drop_slot("copy.s1"), drop_slot("copy.s2")],
    });

    // protect_counts: two protects, released one at a time.
    let o = obj(vm, 2);
    vm.protect(o).unwrap();
    vm.protect(o).unwrap();
    let unprotect: Box<dyn FnMut() + '_> = Box::new(move || {
        vm.unprotect(o).unwrap();
    });
    let unprotect_again: Box<dyn FnMut() + '_> = Box::new(move || {
        vm.unprotect(o).unwrap();
    });
    cases.push(Case {
        name: "protect_counts",
        weaks: vec![("o", Weak::new(vm, o).unwrap())],
        steps: vec![noop(), unprotect, unprotect_again],
    });

    // scalar_holds_nothing: scalar strongs and protects keep nothing alive.
    let o = obj(vm, 3);
    strong!("scalar.n", Some(Value::int32(42)));
    strong!("scalar.u", Some(Value::UNDEFINED));
    strong!("scalar.t", Some(Value::TRUE));
    vm.protect(Value::int32(42)).unwrap();
    cases.push(Case {
        name: "scalar_holds_nothing",
        weaks: vec![("o", Weak::new(vm, o).unwrap())],
        steps: vec![noop()],
    });

    // weak_alone.
    let o = obj(vm, 4);
    cases.push(Case {
        name: "weak_alone",
        weaks: vec![("o", Weak::new(vm, o).unwrap())],
        steps: vec![noop()],
    });

    // strong_cycle.
    let (a, b) = (obj(vm, 5), obj(vm, 6));
    link(vm, a, b);
    link(vm, b, a);
    strong!("cycle.s", Some(a));
    cases.push(Case {
        name: "strong_cycle",
        weaks: vec![
            ("a", Weak::new(vm, a).unwrap()),
            ("b", Weak::new(vm, b).unwrap()),
        ],
        steps: vec![noop(), drop_slot("cycle.s")],
    });

    // strong_reassign: one slot moves from a to b, then to a scalar.
    let (a, b) = (obj(vm, 7), obj(vm, 8));
    strong!("re.s", Some(a));
    strong!("re.keepB", Some(b));
    let to_b: Box<dyn FnMut() + '_> = {
        let slots = Rc::clone(&slots);
        Box::new(move || {
            let mut map = slots.borrow_mut();
            map.get_mut("re.s").unwrap().set(b).unwrap();
            map.remove("re.keepB");
        })
    };
    let to_scalar: Box<dyn FnMut() + '_> = {
        let slots = Rc::clone(&slots);
        Box::new(move || {
            slots
                .borrow_mut()
                .get_mut("re.s")
                .unwrap()
                .set(Value::int32(7))
                .unwrap()
        })
    };
    cases.push(Case {
        name: "strong_reassign",
        weaks: vec![
            ("a", Weak::new(vm, a).unwrap()),
            ("b", Weak::new(vm, b).unwrap()),
        ],
        steps: vec![noop(), to_b, to_scalar],
    });

    let mut lines: Vec<String> = Vec::new();
    let max_steps = cases.iter().map(|c| c.steps.len()).max().unwrap();
    for step in 0..max_steps {
        for case in &mut cases {
            if let Some(action) = case.steps.get_mut(step) {
                action();
            }
        }
        for _ in 0..2 {
            collect(vm);
        }
        for case in &cases {
            if step < case.steps.len() {
                lines.push(state_line(case, step));
            }
        }
    }
    assert_eq!(lines.join("\n"), JSC_GOLDEN);
    drop(cases);
    slots.borrow_mut().clear();
}

#[test]
fn sweeping_rejects_reentry_and_commits_each_drop_before_unwind() {
    struct Probe {
        vm: std::rc::Weak<Vm<Probe>>,
        count: Rc<Cell<usize>>,
        fail: bool,
    }
    impl Trace for Probe {
        fn trace(&self, _: &mut Tracer<'_, Self>) {}
    }
    impl Drop for Probe {
        fn drop(&mut self) {
            if let Some(vm) = self.vm.upgrade() {
                assert_eq!(vm.collect(), Err(VmError::Busy));
                assert_eq!(vm.sweep_step(1), Err(VmError::Busy));
            }
            self.count.set(self.count.get() + 1);
            assert!(!self.fail, "deliberate drop panic");
        }
    }
    let count = Rc::new(Cell::new(0));
    {
        let vm = Rc::new(Vm::new());
        let alloc = |fail| {
            vm.alloc(Probe {
                vm: Rc::downgrade(&vm),
                count: count.clone(),
                fail,
            })
            .unwrap()
        };
        let exception = alloc(false);
        let _ = vm.throw(exception).unwrap();
        let dead = alloc(true);
        alloc(false);
        alloc(false);
        vm.begin_collection(crate::heap::CollectionScope::Full)
            .unwrap();
        assert_eq!(vm.protect(dead), Err(VmError::Stale));
        assert!(catch_unwind(AssertUnwindSafe(|| vm.finish_sweep())).is_err());
        vm.verify().unwrap();
        assert_eq!(vm.sweep_stats().unwrap().pending, 2);
        alloc(false); // already free
        alloc(false); // one assist
        assert_eq!(vm.sweep_stats().unwrap().assists, 1);
        assert_eq!(count.get(), 2);
        assert_eq!(vm.exception().unwrap(), Some(exception));
        assert_eq!(vm.finish_sweep().unwrap().cells, 1);
        vm.clear_exception().unwrap();
        assert_eq!(
            vm.begin_collection(crate::heap::CollectionScope::Full)
                .unwrap()
                .freed_cells,
            3
        );
        vm.verify().unwrap();
    }
    assert_eq!(count.get(), 6);
}

#[test]
fn dense_protect_rejects_stale_handles_before_and_after_slot_reuse() {
    let vm = TestVm::new();
    let old = obj(&vm, 1);
    let old_handle = old.handle().unwrap();
    vm.protect(old).unwrap();
    assert_eq!(vm.protect_count(old), Ok(1));
    assert_eq!(vm.unprotect(old), Ok(true));
    assert_eq!(collect(&vm).freed_cells, 1);

    // Stale handle before slot reuse.
    assert_eq!(vm.protect(old), Err(VmError::Stale));
    assert_eq!(vm.unprotect(old), Err(VmError::Stale));
    assert_eq!(vm.protect_count(old), Err(VmError::Stale));

    // Reuse the exact same slot index with a bumped generation.
    let reused = obj(&vm, 2);
    let reused_handle = reused.handle().unwrap();
    assert_eq!(reused_handle.index(), old_handle.index());
    assert_ne!(reused_handle.generation(), old_handle.generation());

    // Stale handle when reused slot is unprotected.
    assert_eq!(vm.protect(old), Err(VmError::Stale));
    assert_eq!(vm.unprotect(old), Err(VmError::Stale));
    assert_eq!(vm.protect_count(old), Err(VmError::Stale));
    assert_eq!(vm.protect_count(reused), Ok(0));

    // Stale handle when reused slot IS protected must never touch the live occupant.
    vm.protect(reused).unwrap();
    vm.protect(reused).unwrap();
    assert_eq!(vm.protect(old), Err(VmError::Stale));
    assert_eq!(vm.unprotect(old), Err(VmError::Stale));
    assert_eq!(vm.protect_count(old), Err(VmError::Stale));
    assert_eq!(vm.protect_count(reused), Ok(2));

    assert_eq!(vm.unprotect(reused), Ok(false));
    assert_eq!(vm.unprotect(reused), Ok(true));
    assert_eq!(collect(&vm).freed_cells, 1);
    assert_eq!(vm.stats().unwrap().heap_roots, 0);
    vm.verify().unwrap();
}

#[test]
fn dense_protect_rejects_identical_slot_and_generation_across_vms() {
    let vm1 = TestVm::new();
    let vm2 = TestVm::new();
    let a = obj(&vm1, 10);
    let b = obj(&vm2, 20);
    assert_eq!(a.handle().unwrap().index(), b.handle().unwrap().index());
    assert_eq!(
        a.handle().unwrap().generation(),
        b.handle().unwrap().generation()
    );

    vm1.protect(a).unwrap();
    vm1.protect(a).unwrap();
    assert_eq!(vm1.protect(b), Err(VmError::WrongVm));
    assert_eq!(vm1.unprotect(b), Err(VmError::WrongVm));
    assert_eq!(vm1.protect_count(b), Err(VmError::WrongVm));
    assert_eq!(vm1.write(b, |o| o.label = 99), Err(VmError::WrongVm));
    assert_eq!(vm2.protect(a), Err(VmError::WrongVm));
    assert_eq!(vm2.unprotect(a), Err(VmError::WrongVm));
    assert_eq!(vm2.protect_count(a), Err(VmError::WrongVm));

    // vm1's slot 0 entry and payload remain untouched.
    assert_eq!(vm1.protect_count(a), Ok(2));
    assert_eq!(vm1.read(a, |o| o.label), Ok(10));
    assert_eq!(vm2.protect_count(b), Ok(0));
    assert_eq!(vm2.read(b, |o| o.label), Ok(20));

    assert_eq!(vm1.unprotect(a), Ok(false));
    assert_eq!(vm1.unprotect(a), Ok(true));
    assert_eq!(collect(&vm1).freed_cells, 1);
    assert_eq!(collect(&vm2).freed_cells, 1);
    vm1.verify().unwrap();
    vm2.verify().unwrap();
}

#[test]
fn dense_protect_sparse_high_index_footprint_and_tail_reclamation() {
    // Niche optimization via NonZeroUsize keeps Option<Protected> equal to Protected.
    assert_eq!(size_of::<Option<Protected>>(), size_of::<Protected>());
    #[cfg(target_pointer_width = "64")]
    assert_eq!(size_of::<Option<Protected>>(), 24);

    let vm = TestVm::new();
    let low = obj(&vm, 1);
    vm.protect(low).unwrap();
    let mut high = low;
    for i in 1..4096u32 {
        high = obj(&vm, i);
    }
    assert_eq!(high.handle().unwrap().index(), 4095);
    vm.protect(high).unwrap();
    assert_eq!(collect(&vm).freed_cells, 4094);
    assert_eq!(vm.stats().unwrap().protected_cells, 2);
    assert_eq!(vm.state.borrow().protected.len(), 4096);
    vm.verify().unwrap();

    // Unprotecting releases the heap root immediately in O(1); tail compaction
    // is amortized to the next collection.
    assert_eq!(vm.unprotect(high), Ok(true));
    assert_eq!(vm.stats().unwrap().protected_cells, 1);
    assert_eq!(vm.stats().unwrap().heap_roots, 1);
    assert_eq!(vm.state.borrow().protected.len(), 4096);
    assert_eq!(collect(&vm).freed_cells, 1);
    {
        let st = vm.state.borrow();
        assert_eq!(st.protected.len(), 1);
        assert!(st.protected.capacity() <= 8);
    }
    assert!(alive(&vm, low));
    assert!(!alive(&vm, high));
    vm.verify().unwrap();

    // Releasing the final protected cell releases its root immediately and
    // reclaims the table to zero capacity on collection.
    assert_eq!(vm.unprotect(low), Ok(true));
    assert_eq!(vm.stats().unwrap().heap_roots, 0);
    assert_eq!(collect(&vm).freed_cells, 1);
    {
        let st = vm.state.borrow();
        assert!(st.protected.is_empty());
        assert_eq!(st.protected.capacity(), 0);
    }
    assert_eq!(vm.stats().unwrap().heap_roots, 0);
    vm.verify().unwrap();
}

#[test]
fn dense_protect_high_index_sparse_churn_avoids_tail_thrashing() {
    let vm = TestVm::new();
    let low = obj(&vm, 0);
    vm.protect(low).unwrap();
    for i in 1..=4096u32 {
        let _ = obj(&vm, i);
    }
    let tip = obj(&vm, 4097);
    assert_eq!(tip.handle().unwrap().index(), 4097);

    // First protect grows the table once to fit `tip`.
    vm.protect(tip).unwrap();
    assert_eq!(vm.unprotect(tip), Ok(true));
    let (stable_len, stable_cap, stable_ptr) = {
        let st = vm.state.borrow();
        (
            st.protected.len(),
            st.protected.capacity(),
            st.protected.as_ptr(),
        )
    };
    assert_eq!(stable_len, 4098);

    // Repeated protect/unprotect at a sparse high index must stay O(1): no
    // tail trimming, no resize, no reallocation, and prompt root release.
    for _ in 0..2000 {
        vm.protect(tip).unwrap();
        assert_eq!(vm.protect_count(tip), Ok(1));
        assert_eq!(vm.unprotect(tip), Ok(true));
        assert_eq!(vm.protect_count(tip), Ok(0));
    }
    assert_eq!(vm.stats().unwrap().heap_roots, 1);
    {
        let st = vm.state.borrow();
        assert_eq!(st.protected.len(), stable_len);
        assert_eq!(st.protected.capacity(), stable_cap);
        assert_eq!(st.protected.as_ptr(), stable_ptr);
    }
    vm.verify().unwrap();

    // Collection frees the gap + unrooted tip and compacts the sparse tail.
    assert_eq!(collect(&vm).freed_cells, 4097);
    assert_eq!(vm.protect(tip), Err(VmError::Stale));
    assert_eq!(vm.unprotect(tip), Err(VmError::Stale));
    {
        let st = vm.state.borrow();
        assert_eq!(st.protected.len(), 1);
        assert!(st.protected.capacity() <= 8);
    }

    // Reusing freed slots with bumped generations works cleanly after compaction.
    let reused = obj(&vm, 5000);
    vm.protect(reused).unwrap();
    assert_eq!(vm.protect_count(reused), Ok(1));
    assert_eq!(vm.unprotect(reused), Ok(true));
    assert_eq!(vm.unprotect(low), Ok(true));
    assert_eq!(collect(&vm).freed_cells, 2);
    {
        let st = vm.state.borrow();
        assert!(st.protected.is_empty());
        assert_eq!(st.protected.capacity(), 0);
    }
    assert_eq!(vm.stats().unwrap().heap_roots, 0);
    vm.verify().unwrap();
}

#[test]
fn deferred_releases_and_cost_reconciliation_survive_drop_during_unwind() {
    #[derive(Default)]
    struct Tracked {
        bytes: Vec<u8>,
    }
    impl Trace for Tracked {
        const TRACKED_COST: bool = true;
        fn trace(&self, _tracer: &mut Tracer<'_, Self>) {}
        fn cost(&self) -> usize {
            size_of::<Self>() + self.bytes.capacity()
        }
    }

    // 1. Guards dropped during unwind after vm.write releases its borrow.
    let vm = Vm::<Tracked>::new();
    let owner = vm.alloc(Tracked::default()).unwrap();
    let victim_strong = vm.alloc(Tracked::default()).unwrap();
    let victim_scoped = vm.alloc(Tracked::default()).unwrap();
    let victim_weak = vm.alloc(Tracked::default()).unwrap();
    vm.protect(owner).unwrap();
    let strong = Strong::new(&vm, Some(victim_strong)).unwrap();
    let scope = vm.scope().unwrap();
    scope.root(victim_scoped).unwrap();
    let weak = Weak::new(&vm, victim_weak).unwrap();
    assert_eq!(vm.stats().unwrap().heap_roots, 3);

    let panicked = catch_unwind(AssertUnwindSafe(|| {
        let _outer_strong = strong;
        let _outer_scope = scope;
        let _outer_weak = weak;
        let _ = vm.write(owner, |o| {
            o.bytes.reserve_exact(256);
            assert_eq!(vm.stats(), Err(VmError::Busy));
            panic!("simulated unwind during vm.write");
        });
    }));
    assert!(panicked.is_err());
    assert_eq!(vm.collect().unwrap().freed_cells, 3);
    vm.verify().unwrap();
    assert_eq!(vm.unprotect(owner), Ok(true));
    assert_eq!(vm.collect().unwrap().live_cells, 0);
    vm.verify().unwrap();

    // 2. Guards dropped *inside* a panicking vm.write closure (queued in deferred).
    let vm2 = Vm::<Tracked>::new();
    let owner2 = vm2.alloc(Tracked::default()).unwrap();
    let inner_strong_cell = vm2.alloc(Tracked::default()).unwrap();
    let inner_scope_cell = vm2.alloc(Tracked::default()).unwrap();
    let inner_weak_cell = vm2.alloc(Tracked::default()).unwrap();
    vm2.protect(owner2).unwrap();
    let inner_strong = Strong::new(&vm2, Some(inner_strong_cell)).unwrap();
    let inner_scope = vm2.scope().unwrap();
    inner_scope.root(inner_scope_cell).unwrap();
    let inner_weak = Weak::new(&vm2, inner_weak_cell).unwrap();
    let initial_bytes = vm2.telemetry().unwrap().live_bytes;

    let panicked2 = catch_unwind(AssertUnwindSafe(|| {
        let _ = vm2.write(owner2, |o| {
            // Mutate tracked payload capacity so pending_cost must reconcile after unwind.
            o.bytes.reserve_exact(512);
            // Dropping these inside vm.write defers all releases while state is borrowed.
            drop(inner_strong);
            drop(inner_scope);
            drop(inner_weak);
            panic!("unwind with queued deferred releases");
        });
    }));
    assert!(panicked2.is_err());
    assert!(vm2.has_deferred.get());

    // Next VM operation drains deferred releases and reconciles pending_cost cleanly.
    let stats = vm2.stats().unwrap();
    assert!(!vm2.has_deferred.get());
    assert_eq!(stats.scopes, 0);
    assert_eq!(stats.strong_slots, 0);
    assert_eq!(stats.weaks, 0);
    assert_eq!(stats.heap_roots, 1);
    assert!(vm2.telemetry().unwrap().live_bytes >= initial_bytes + 512);

    let report = vm2.collect().unwrap();
    assert_eq!(report.freed_cells, 3);
    assert_eq!(report.live_cells, 1);
    assert!(!vm2.is_live(inner_strong_cell).unwrap());
    assert!(!vm2.is_live(inner_scope_cell).unwrap());
    assert!(!vm2.is_live(inner_weak_cell).unwrap());
    assert!(vm2.is_live(owner2).unwrap());
    vm2.verify().unwrap();

    assert_eq!(vm2.unprotect(owner2), Ok(true));
    assert_eq!(vm2.collect().unwrap().live_cells, 0);
    assert_eq!(vm2.stats().unwrap().heap_roots, 0);
    vm2.verify().unwrap();
}

#[test]
fn deterministic_root_cleanup_and_bounded_pause_records_under_churn() {
    use crate::heap::{CollectionScope, PauseHistogram, TelemetryScope};

    // PauseHistogram is fixed-size with zero heap allocation regardless of collection count.
    assert_eq!(
        size_of::<PauseHistogram>(),
        4 * size_of::<u64>() + PauseHistogram::BUCKETS * size_of::<u64>()
    );

    const RETAINED: usize = 8;
    const WAVES: usize = 40;
    const ROUNDS_PER_WAVE: usize = 30;

    let scope = TelemetryScope::enter();
    let mut wave_live_cells = Vec::with_capacity(WAVES);
    let mut wave_live_bytes = Vec::with_capacity(WAVES);
    let mut wave_roots = Vec::with_capacity(WAVES);
    let mut total_expected_eden = 0u64;
    let mut total_expected_full = 0u64;

    {
        let vm = TestVm::with_config(Config {
            min_bytes_per_cycle: 4096,
            growth_percent: 50,
        });

        // Fixed retained working set pinned via mixed Strong + protect + RootLease.
        let mut retained_strong = Vec::new();
        let mut retained_protected = Vec::new();
        let mut retained_leases = Vec::new();
        for i in 0..RETAINED {
            let cell = obj(&vm, i as u32);
            match i % 3 {
                0 => retained_strong.push(Strong::new(&vm, Some(cell)).unwrap()),
                1 => {
                    vm.protect(cell).unwrap();
                    retained_protected.push(cell);
                }
                _ => retained_leases.push(vm.acquire_lease(cell).unwrap()),
            }
        }
        vm.collect().unwrap();
        total_expected_full += 1;

        let baseline = vm.telemetry().unwrap();
        assert_eq!(baseline.live_cells, RETAINED);
        assert_eq!(baseline.root_count, RETAINED);

        for wave in 0..WAVES {
            let mut weaks = Vec::new();
            for round in 0..ROUNDS_PER_WAVE {
                let s = vm.scope().unwrap();
                let a = obj(&vm, (wave * 1000 + round) as u32);
                let b = obj(&vm, (wave * 1000 + round + 1) as u32);
                let c = obj(&vm, (wave * 1000 + round + 2) as u32);
                s.root(a).unwrap();

                let mut strong = Strong::new(&vm, Some(b)).unwrap();
                let strong_copy = strong.try_clone().unwrap();
                vm.protect(c).unwrap();
                vm.protect(c).unwrap();

                let leases = vm
                    .acquire_leases(&[a, Value::int32(round as i32), b])
                    .unwrap();
                let mut resume = vm
                    .begin_resume((wave * 100 + round) as u64, &[c, a])
                    .unwrap();

                if round % 5 == 0 {
                    vm.collect_scope(CollectionScope::Eden).unwrap();
                    total_expected_eden += 1;
                }

                // Exercise both normal completion and thrown-exception unwind paths.
                if round % 7 == 0 {
                    let exc = obj(&vm, 999_999);
                    let thrown = vm.throw(exc).unwrap();
                    assert_eq!(vm.complete_resume(&mut resume, Err(thrown)), Ok(None));
                    assert_eq!(vm.exception().unwrap(), Some(exc));
                    vm.clear_exception().unwrap();
                } else {
                    let ret = vm.complete_resume(&mut resume, Ok(b)).unwrap().unwrap();
                    vm.release_lease(ret).unwrap();
                }

                assert_eq!(vm.release_leases(&leases).unwrap(), 2);
                assert_eq!(vm.unprotect(c), Ok(false));
                assert_eq!(vm.unprotect(c), Ok(true));
                assert_eq!(vm.unprotect(c), Ok(false));

                strong.set(Value::UNDEFINED).unwrap();
                drop(strong_copy);
                drop(strong);
                drop(s);

                weaks.push(Weak::new(&vm, a).unwrap());
                weaks.push(Weak::new(&vm, c).unwrap());
            }

            // End-of-wave Eden + Full collections must reclaim all wave garbage and dead weaks.
            vm.collect_scope(CollectionScope::Eden).unwrap();
            total_expected_eden += 1;
            vm.collect().unwrap();
            total_expected_full += 1;
            weaks.clear();
            vm.verify().unwrap();

            let t = vm.telemetry().unwrap();
            wave_live_cells.push(t.live_cells);
            wave_live_bytes.push(t.live_bytes);
            wave_roots.push(t.root_count);

            // Exact retained live-set stability across every wave (zero drift).
            assert_eq!(t.live_cells, RETAINED);
            assert_eq!(t.live_bytes, baseline.live_bytes);
            assert_eq!(t.root_count, RETAINED);
            assert_eq!(t.total_stale_edges, 0);
        }

        // Clean up every retained root and verify full reclamation to zero.
        retained_strong.clear();
        for cell in retained_protected {
            assert_eq!(vm.unprotect(cell), Ok(true));
        }
        for lease in retained_leases {
            vm.release_lease(lease).unwrap();
        }
        let final_report = vm.collect().unwrap();
        total_expected_full += 1;
        assert_eq!(final_report.live_cells, 0);
        assert_eq!(final_report.live_bytes, 0);
        vm.verify().unwrap();

        let stats = vm.stats().unwrap();
        assert_eq!(stats.depth, 0);
        assert_eq!(stats.scopes, 0);
        assert_eq!(stats.strong_slots, 0);
        assert_eq!(stats.strong_cells, 0);
        assert_eq!(stats.scoped_cells, 0);
        assert_eq!(stats.protected_cells, 0);
        assert_eq!(stats.protected_refs, 0);
        assert_eq!(stats.protected_object_count, 0);
        assert_eq!(stats.leased_cells, 0);
        assert_eq!(stats.active_resumes, 0);
        assert_eq!(stats.weaks, 0);
        assert!(!stats.exception_pending);
        assert_eq!(stats.heap_cells, 0);
        assert_eq!(stats.heap_roots, 0);
        assert!(vm.st().unwrap().protected.is_empty());
    }

    let captured = scope
        .finish()
        .expect("TelemetryScope captured dropped VM heap");
    let expected_total = total_expected_eden + total_expected_full;
    assert_eq!(captured.eden_collections, total_expected_eden);
    assert_eq!(captured.full_collections, total_expected_full);
    assert_eq!(captured.total_collections(), expected_total);
    assert_eq!(captured.live_cells, 0);
    assert_eq!(captured.live_bytes, 0);
    assert_eq!(captured.root_count, 0);
    assert_eq!(captured.total_stale_edges, 0);
    assert_eq!(captured.total_freed_cells, captured.total_allocated_cells);
    assert!(captured.total_weaks_cleared > 0);
    assert!(wave_live_cells.iter().all(|&c| c == RETAINED));
    assert!(wave_live_bytes.windows(2).all(|w| w[0] == w[1]));
    assert!(wave_roots.iter().all(|&r| r == RETAINED));

    // Strictly deterministic pause-record invariants without any wall-time assertions.
    assert_eq!(captured.pauses.count, expected_total);
    assert_eq!(captured.eden_pauses.count, total_expected_eden);
    assert_eq!(captured.full_pauses.count, total_expected_full);
    assert_eq!(
        captured.pauses.buckets.iter().sum::<u64>(),
        captured.pauses.count
    );
    assert_eq!(
        captured.eden_pauses.buckets.iter().sum::<u64>(),
        captured.eden_pauses.count
    );
    assert_eq!(
        captured.full_pauses.buckets.iter().sum::<u64>(),
        captured.full_pauses.count
    );
    assert_eq!(
        captured.eden_pauses.total_ns + captured.full_pauses.total_ns,
        captured.pauses.total_ns
    );
    assert!(captured.pauses.min_ns <= captured.pauses.mean_ns());
    assert!(captured.pauses.mean_ns() <= captured.pauses.max_ns);
    assert!(captured.pauses.max_ns <= captured.pauses.total_ns);
    let p50 = captured.pauses.percentile_upper_ns(50.0);
    let p95 = captured.pauses.percentile_upper_ns(95.0);
    let p99 = captured.pauses.percentile_upper_ns(99.0);
    assert!(p50 <= p95 && p95 <= p99 && p99 <= captured.pauses.max_ns);
}
