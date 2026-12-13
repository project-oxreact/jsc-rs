// SPDX-License-Identifier: BSD-3-Clause
use super::*;
use crate::dfg::SpeculatedType;
use crate::interpreter::RuntimeValue;
use crate::values::ValueBits;
use std::rc::Rc;

fn int(value: i32) -> RuntimeValue {
    RuntimeValue::Scalar(ValueBits::from_i32(value))
}

fn number(value: f64) -> RuntimeValue {
    RuntimeValue::Scalar(ValueBits::from_number_purified(value))
}

fn text(value: &str) -> RuntimeValue {
    RuntimeValue::text(value)
}

fn range(begin: u16, end: u16) -> HeapRange {
    HeapRange::new(begin, end).unwrap()
}

#[test]
fn ranges_follow_the_original_subtype_and_overlap_rules() {
    let (a, b, c) = (range(0, 4), range(4, 8), range(2, 6));
    assert!(
        !a.overlaps(b) && !b.overlaps(a),
        "adjacent ranges do not overlap"
    );
    assert!(a.overlaps(c) && c.overlaps(b));
    assert!(a.is_subtype_of(a) && !a.is_strict_subtype_of(a));
    assert!(range(1, 3).is_strict_subtype_of(a));
    assert!(a.is_strict_subtype_of(HeapRange::top()));
    assert!(!c.is_subtype_of(a) && !a.is_subtype_of(c));
    let none = HeapRange::none();
    assert!(none.is_empty() && HeapRange::default() == none);
    assert!(!none.overlaps(HeapRange::top()) && !HeapRange::top().overlaps(none));
    assert!(!none.is_subtype_of(HeapRange::top()) && !none.is_subtype_of(none));
    assert!(range(7, 7).is_empty(), "equal ends name no heap");
    assert!(!range(7, 7).overlaps(a));
    assert!(HeapRange::top().is_top() && !a.is_top());
    assert_eq!(HeapRange::new(5, 4), Err(RangeError { begin: 5, end: 4 }));
}

#[test]
fn raw_representation_round_trips() {
    for r in [
        range(0, 4),
        HeapRange::top(),
        HeapRange::none(),
        range(65, 66),
    ] {
        assert_eq!(HeapRange::from_raw(r.raw()), r);
    }
    assert_eq!(range(3, 9).raw(), 3 | 9 << 16);
    assert_eq!(range(3, 9).to_string(), "0x3-0x9");
}

#[test]
fn heaps_are_numbered_depth_first_and_children_nest_in_parents() {
    let mut tree = AbstractHeapTree::new();
    let root = tree.add_root("DOM").unwrap();
    let node = tree.add_child(root, "Node").unwrap();
    let first = tree.add_child(node, "firstChild").unwrap();
    let last = tree.add_child(node, "lastChild").unwrap();
    let style = tree.add_child(root, "Style").unwrap();
    assert!(tree.is_root(root).unwrap() && !tree.is_root(node).unwrap());
    assert!(!tree.is_computed(node).unwrap());
    assert_eq!(tree.compute(root, 0).unwrap(), range(0, 3));
    assert_eq!(tree.range(first).unwrap(), Some(range(0, 1)));
    assert_eq!(tree.range(last).unwrap(), Some(range(1, 2)));
    assert_eq!(tree.range(node).unwrap(), Some(range(0, 2)));
    assert_eq!(tree.range(style).unwrap(), Some(range(2, 3)));
    assert!(range(0, 1).is_strict_subtype_of(range(0, 2)));
    assert!(!range(0, 2).overlaps(range(2, 3)));
    // A second root starts where the caller says.
    let other = tree.add_root("Other").unwrap();
    assert_eq!(tree.compute(other, 3).unwrap(), range(3, 4));
    assert_eq!(tree.compute(node, 0), Err(HeapTreeError::NotARoot));
    let foreign = AbstractHeapTree::new().add_root_for_tests();
    assert_eq!(tree.compute(foreign, 0), Err(HeapTreeError::UnknownHeap));
    // Adding a heap makes the numbering stale until the root is computed again.
    tree.add_child(style, "color").unwrap();
    assert!(!tree.is_computed(root).unwrap() && !tree.is_computed(style).unwrap());
    assert!(tree.is_computed(first).unwrap());
    assert_eq!(tree.compute(root, 0).unwrap(), range(0, 3));
}

#[test]
fn dumps_match_the_original_format() {
    let mut tree = AbstractHeapTree::new();
    let root = tree.add_root("Root").unwrap();
    let child = tree.add_child(root, "Child").unwrap();
    assert_eq!(tree.shallow_dump(child).unwrap(), "Child<none>");
    tree.compute(root, 5).unwrap();
    assert_eq!(tree.shallow_dump(child).unwrap(), "Child<0x5-0x6>");
    assert_eq!(tree.dump(child).unwrap(), "Child<0x5-0x6>->Root<0x5-0x6>");
    assert_eq!(
        tree.deep_dump(root).unwrap(),
        "Root<0x5-0x6>:\n    Child<0x5-0x6>\n"
    );
}

#[test]
fn heap_numbers_and_depth_are_bounded() {
    let mut tree = AbstractHeapTree::new();
    let root = tree.add_root("r").unwrap();
    tree.add_child(root, "a").unwrap();
    tree.add_child(root, "b").unwrap();
    assert_eq!(
        tree.compute(root, u16::MAX - 1),
        Err(HeapTreeError::TooManyHeaps)
    );
    assert_eq!(
        tree.compute(root, u16::MAX),
        Err(HeapTreeError::TooManyHeaps)
    );
    let mut deep = AbstractHeapTree::new();
    let mut parent = deep.add_root("0").unwrap();
    let top = parent;
    for level in 0..=AbstractHeapTree::MAX_DEPTH + 1 {
        parent = deep.add_child(parent, &level.to_string()).unwrap();
    }
    assert_eq!(deep.compute(top, 0), Err(HeapTreeError::TooDeep));
    assert_eq!(deep.deep_dump(top), Err(HeapTreeError::TooDeep));
}

#[test]
fn effects_say_what_may_move() {
    let dom = range(0, 4);
    let style = range(4, 8);
    let pure = Effect::for_pure();
    assert!(!pure.must_generate() && !pure.is_unknown());
    assert!(!pure.interferes_with(&Effect::for_write(dom)));
    assert!(Effect::default().is_unknown() && Effect::default().must_generate());
    let read = Effect::for_read(dom);
    let write = Effect::for_write(dom);
    assert!(!read.must_generate() && write.must_generate());
    assert!(write.interferes_with(&read) && read.interferes_with(&write));
    assert!(write.interferes_with(&write));
    assert!(!read.interferes_with(&read), "two reads commute");
    assert!(!write.interferes_with(&Effect::for_read(style)));
    assert!(Effect::for_write(HeapRange::top()).interferes_with(&read));
    let def = Effect::for_def(dom);
    assert_eq!(
        (def.reads, def.writes, def.def),
        (dom, HeapRange::none(), dom)
    );
    let both = Effect::for_def_read_write(style, dom, style);
    assert_eq!((both.reads, both.writes, both.def), (dom, style, style));
    assert!(Effect::for_read_write(dom, style).interferes_with(&Effect::for_read(style)));
}

fn adder() -> Signature {
    Signature::new(
        Receiver::Any,
        &[
            spec::of(SpeculatedType::INT32_ONLY),
            spec::of(SpeculatedType::INT32_ONLY),
        ],
        spec::of(SpeculatedType::BYTECODE_NUMBER),
        Effect::for_pure(),
    )
    .unwrap()
}

#[test]
fn a_signature_holds_two_arguments_of_real_types() {
    let int32 = spec::of(SpeculatedType::INT32_ONLY);
    let none = Effect::for_pure();
    assert_eq!(
        Signature::new(Receiver::Any, &[int32; 3], int32, none),
        Err(SignatureError::TooManyArguments(3))
    );
    assert_eq!(
        Signature::new(Receiver::Any, &[], SpeculatedType::none(), none),
        Err(SignatureError::EmptyType)
    );
    assert_eq!(
        Signature::new(Receiver::Any, &[SpeculatedType::none()], int32, none),
        Err(SignatureError::EmptyType)
    );
    let signature = adder();
    assert_eq!(signature.arguments().len(), 2);
    assert!(signature.is_direct_eligible());
    let unknown = Signature::new(Receiver::Any, &[], int32, Effect::default()).unwrap();
    assert!(!unknown.is_direct_eligible());
    let getter = Signature::getter(ClassId(7), int32, Effect::for_read(range(0, 1))).unwrap();
    assert_eq!(getter.receiver(), Receiver::Class(ClassId(7)));
    assert!(getter.arguments().is_empty());
}

#[test]
fn the_guard_names_the_first_check_that_fails() {
    let signature = adder();
    let undefined = int(0);
    assert_eq!(signature.check(None, &undefined, &[int(1), int(2)]), Ok(()));
    assert_eq!(
        signature.check(None, &undefined, &[int(i32::MIN), int(0)]),
        Ok(())
    );
    assert_eq!(
        signature.check(None, &undefined, &[int(1)]),
        Err(GuardFailure::Arity {
            expected: 2,
            actual: 1
        })
    );
    assert_eq!(
        signature.check(None, &undefined, &[int(1), int(2), int(3)]),
        Err(GuardFailure::Arity {
            expected: 2,
            actual: 3
        })
    );
    assert_eq!(
        signature.check(None, &undefined, &[int(1), number(1.5)]),
        Err(GuardFailure::Argument(1))
    );
    assert_eq!(
        signature.check(None, &undefined, &[text("1"), int(1)]),
        Err(GuardFailure::Argument(0))
    );
    // A double that holds an integer is still a double to the guard.
    assert_eq!(
        signature.check(None, &undefined, &[number(1e10), int(1)]),
        Err(GuardFailure::Argument(0))
    );
}

#[test]
fn a_class_receiver_must_be_a_tagged_object() {
    let method = Signature::new(
        Receiver::Class(ClassId(3)),
        &[],
        spec::of(SpeculatedType::INT32_ONLY),
        Effect::for_read(range(0, 1)),
    )
    .unwrap();
    // A number is not an object, whatever tag a caller could invent for it.
    assert_eq!(
        method.check(Some(ClassId(3)), &int(1), &[]),
        Err(GuardFailure::Receiver)
    );
    assert_eq!(
        method.check(None, &int(1), &[]),
        Err(GuardFailure::Receiver)
    );
}

#[test]
fn results_are_checked_against_the_declared_type() {
    let signature = adder();
    assert_eq!(signature.check_result(&int(3)), Ok(()));
    assert_eq!(signature.check_result(&number(0.5)), Ok(()));
    assert_eq!(
        signature.check_result(&text("3")),
        Err(GuardFailure::Result)
    );
    assert_eq!(
        signature.check_result(&RuntimeValue::Scalar(ValueBits::from_bool(true))),
        Err(GuardFailure::Result)
    );
}

#[test]
fn values_have_their_most_specific_type() {
    let bits = |value: &RuntimeValue| speculate(value).bits();
    assert_eq!(bits(&int(0)), spec::BOOL_INT32);
    assert_eq!(bits(&int(1)), spec::BOOL_INT32);
    assert_eq!(bits(&int(2)), spec::NON_BOOL_INT32);
    assert_eq!(bits(&int(-1)), spec::NON_BOOL_INT32);
    assert_eq!(bits(&number(0.5)), SpeculatedType::NON_INT_AS_DOUBLE);
    assert_eq!(bits(&number(f64::NAN)), SpeculatedType::DOUBLE_PURE_NAN);
    assert_eq!(
        bits(&number(f64::INFINITY)),
        SpeculatedType::NON_INT_AS_DOUBLE
    );
    assert_eq!(
        bits(&RuntimeValue::Scalar(ValueBits::from_bool(false))),
        SpeculatedType::BOOLEAN
    );
    assert_eq!(
        bits(&RuntimeValue::Scalar(ValueBits::UNDEFINED)),
        SpeculatedType::OTHER
    );
    assert_eq!(
        bits(&RuntimeValue::Scalar(ValueBits::NULL)),
        SpeculatedType::OTHER
    );
    assert_eq!(bits(&text("s")), spec::STRING_FLAT);
    // Every kind is inside its family's union.
    assert!(SpeculatedType::from_bits(SpeculatedType::STRING).contains(spec::STRING_FLAT));
    assert!(
        SpeculatedType::from_bits(SpeculatedType::BYTECODE_NUMBER)
            .contains(SpeculatedType::NON_INT_AS_DOUBLE)
    );
    assert!(
        SpeculatedType::from_bits(spec::OBJECT)
            .contains(spec::FUNCTION | spec::ARRAY | spec::FINAL_OBJECT)
    );
    assert_eq!(spec::OBJECT & (1 << 3), 0);
}

fn resolved(tag: i32) -> ResolvedHost {
    fn fast(_: &Call<'_>) -> Result<RuntimeValue, RuntimeValue> {
        Ok(RuntimeValue::Scalar(ValueBits::from_i32(0)))
    }
    ResolvedHost {
        signature: adder(),
        entry: HostEntry::Direct(fast),
        slow: SlowPath::Reject,
        revocation: (tag > 0).then(Revocation::new),
    }
}

#[test]
fn the_cache_matches_callee_realm_and_epoch_together() {
    let mut cache = DispatchCache::<u32>::new();
    assert!(cache.lookup(1, 1, &7).is_none());
    cache.fill(1, 1, 7, Some(Rc::new(resolved(0))));
    assert!(matches!(cache.lookup(1, 1, &7), Some(Some(_))));
    for (realm, epoch, key) in [(2, 1, 7), (1, 2, 7), (1, 1, 8)] {
        assert!(
            cache.lookup(realm, epoch, &key).is_none(),
            "{realm} {epoch} {key}"
        );
    }
    // A negative entry is a hit that says "not a host function".
    cache.fill(1, 1, 9, None);
    assert!(matches!(cache.lookup(1, 1, &9), Some(None)));
    let stats = *cache.stats();
    assert_eq!((stats.hits, stats.misses, stats.fills), (2, 4, 2));
}

#[test]
fn the_cache_is_bounded_and_replaces_the_oldest_way() {
    let mut cache = DispatchCache::<u32>::new();
    for key in 0..WAYS as u32 {
        cache.fill(1, 1, key, Some(Rc::new(resolved(0))));
    }
    assert_eq!(cache.len(), WAYS);
    assert_eq!(cache.stats().evictions, 0);
    cache.fill(1, 1, 100, Some(Rc::new(resolved(0))));
    assert_eq!(cache.len(), WAYS, "polymorphism is bounded");
    assert_eq!(cache.stats().evictions, 1);
    assert!(
        cache.lookup(1, 1, &0).is_none(),
        "the oldest way went first"
    );
    assert!(cache.lookup(1, 1, &100).is_some());
    cache.fill(1, 1, 101, None);
    assert!(cache.lookup(1, 1, &1).is_none(), "then the next oldest");
    assert_eq!(cache.stats().evictions, 2);
    assert_eq!(usize::from(cache.stats().peak_ways), WAYS);
}

#[test]
fn a_new_epoch_flushes_what_an_old_one_made() {
    let mut cache = DispatchCache::<u32>::new();
    cache.fill(1, 1, 1, Some(Rc::new(resolved(0))));
    cache.fill(1, 1, 2, Some(Rc::new(resolved(0))));
    cache.fill(1, 2, 3, Some(Rc::new(resolved(0))));
    assert_eq!(cache.len(), 1);
    assert_eq!(cache.stats().flushes, 2);
    assert_eq!(cache.stats().evictions, 0);
    cache.clear();
    assert!(cache.is_empty());
    assert_eq!(cache.stats().flushes, 3);
}

#[test]
fn counters_add_up() {
    let mut total = DispatchStats::default();
    let mut cache = DispatchCache::<u32>::new();
    cache.fill(1, 1, 1, None);
    assert!(cache.lookup(1, 1, &1).is_some());
    total.absorb(cache.stats());
    total.absorb(cache.stats());
    assert_eq!((total.hits, total.fills, total.peak_ways), (2, 2, 1));
}

#[test]
fn revocation_is_one_switch_shared_by_its_handles() {
    let switch = Revocation::new();
    let copy = switch.clone();
    assert!(switch.same_switch(&copy) && !switch.same_switch(&Revocation::new()));
    assert!(!copy.is_revoked());
    switch.revoke();
    assert!(copy.is_revoked() && switch.is_revoked());
    let host = resolved(1);
    assert!(!host.is_revoked());
    host.revocation.as_ref().unwrap().revoke();
    assert!(host.is_revoked());
    assert!(!resolved(0).is_revoked());
}

#[test]
fn scratch_holds_a_bounded_call_and_forgets_it() {
    let mut scratch = Scratch::new();
    scratch.start(text("this"));
    assert!(scratch.push(int(1)) && scratch.push(int(2)));
    assert!(!scratch.push(int(3)), "a third argument fits no signature");
    let call = scratch.call();
    assert_eq!((call.receiver, call.arguments.len()), (&text("this"), 2));
    scratch.clear();
    assert!(scratch.call().arguments.is_empty());
    assert_eq!(
        scratch.call().receiver,
        &RuntimeValue::Scalar(ValueBits::UNDEFINED)
    );
    // Reused: the next call sees only its own values.
    scratch.start(int(5));
    assert!(scratch.push(int(6)));
    assert_eq!(scratch.call().arguments, &[int(6)]);
}

#[test]
fn admission_agrees_with_the_full_classification() {
    let types = [
        spec::of(SpeculatedType::INT32_ONLY),
        spec::of(SpeculatedType::BYTECODE_NUMBER),
        spec::of(SpeculatedType::STRING),
        spec::of(SpeculatedType::BOOLEAN),
        spec::of(SpeculatedType::MISC),
        spec::of(spec::OBJECT),
    ];
    let values = [
        int(0),
        int(5),
        number(1.5),
        number(f64::NAN),
        text("s"),
        RuntimeValue::Scalar(ValueBits::from_bool(true)),
        RuntimeValue::Scalar(ValueBits::NULL),
        RuntimeValue::Scalar(ValueBits::UNDEFINED),
    ];
    for allowed in types {
        for value in &values {
            assert_eq!(
                admits(allowed, value),
                allowed.contains(speculate(value).bits()),
                "{allowed:?} {value:?}"
            );
        }
    }
}

#[test]
fn only_receiverless_scalar_signatures_are_scalar() {
    let scalar = |args: &[SpeculatedType], result| {
        Signature::new(Receiver::Any, args, result, Effect::for_pure()).unwrap()
    };
    let int = spec::of(SpeculatedType::INT32_ONLY);
    let number = spec::of(SpeculatedType::BYTECODE_NUMBER);
    assert!(scalar(&[int, int], number).is_scalar());
    assert!(scalar(&[], spec::of(SpeculatedType::BOOLEAN)).is_scalar());
    assert!(!scalar(&[spec::of(SpeculatedType::STRING)], int).is_scalar());
    assert!(!scalar(&[int], spec::of(spec::OBJECT)).is_scalar());
    let getter = Signature::getter(ClassId(1), int, Effect::for_pure()).unwrap();
    assert!(!getter.is_scalar(), "a class receiver is an object");
}

#[test]
fn scalar_checks_agree_with_value_checks() {
    let sig = adder();
    let words = [ValueBits::from_i32(1), ValueBits::from_number_purified(1.5)];
    let values = [int(1), number(1.5)];
    assert_eq!(
        sig.check_scalars(&words).is_ok(),
        sig.check(None, &RuntimeValue::Scalar(ValueBits::UNDEFINED), &values)
            .is_ok()
    );
    assert_eq!(
        sig.check_scalars(&words[..1]),
        Err(GuardFailure::Arity {
            expected: 2,
            actual: 1
        })
    );
    assert_eq!(
        sig.check_scalar_result(ValueBits::from_number_purified(2.5))
            .is_ok(),
        sig.check_result(&number(2.5)).is_ok()
    );
}
