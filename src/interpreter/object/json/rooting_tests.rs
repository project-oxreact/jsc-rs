// SPDX-License-Identifier: BSD-3-Clause
//! The parser's cached string cells across forced full collections. The parse
//! events are fed by hand, so each collection lands between two known events.

use super::*;
use crate::interpreter::object::Runtime;

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn builder(realm: &Rc<Realm>) -> Builder<'_> {
    Builder {
        realm,
        open: Vec::new(),
        result: None,
        sources: None,
        range: None,
        keys: Vec::new(),
        strings: Vec::new(),
        cells: Vec::new(),
        index: PropertyKey::String(Vec::new()),
    }
}

/// A full collection, then enough new strings to take over any freed slot.
fn collect_and_refill(realm: &Rc<Realm>) {
    realm.space.vm().collect().unwrap();
    realm.prune();
    for _ in 0..64 {
        realm.store(R::String(units("filler").into())).unwrap();
    }
}

fn heap_cells(realm: &Rc<Realm>) -> usize {
    realm.space.vm().collect().unwrap();
    realm.prune();
    realm.space.vm().stats().unwrap().heap_cells
}

fn holds(realm: &Rc<Realm>, cell: Value) -> bool {
    matches!(realm.load(cell), Ok(R::String(text)) if *text == *units("ghost"))
}

/// `[{"a":"ghost","a":0}`: the cell's only member is overwritten at once.
fn orphan(builder: &mut Builder<'_>) -> Value {
    builder.begin_array().unwrap();
    builder.begin_object().unwrap();
    builder.key(&units("a")).unwrap();
    builder.leaf(Leaf::String(&units("ghost"))).unwrap();
    let cell = builder.cells[0].1.identity();
    builder.key(&units("a")).unwrap();
    builder.leaf(Leaf::Number(0.0)).unwrap();
    builder.end_object().unwrap();
    cell
}

#[test]
fn a_cached_cell_outlives_its_overwritten_member_and_dies_with_the_result() {
    let realm = Rc::new(Realm::default());
    realm.prototypes().unwrap();
    let baseline = heap_cells(&realm);
    // Twice: nothing of the first parse may serve or hinder the second.
    for _ in 0..2 {
        let mut parse = builder(&realm);
        let cell = orphan(&mut parse);
        collect_and_refill(&realm);
        assert!(holds(&realm, cell), "freed while cached");

        parse.leaf(Leaf::String(&units("ghost"))).unwrap();
        assert_eq!(parse.cells.len(), 1);
        parse.end_array().unwrap();
        let result = parse.result.take().unwrap();
        drop(parse);
        collect_and_refill(&realm);
        let R::Object(array) = &result else { panic!() };
        let reused = Runtime::new(&realm)
            .json_data(array.identity(), &index_key(1))
            .unwrap();
        assert_eq!(reused, Some(cell));
        assert!(holds(&realm, cell), "freed while the result holds it");

        drop(result);
        assert_eq!(heap_cells(&realm), baseline);
        assert!(!holds(&realm, cell), "kept after the result was dropped");
    }
}

/// The control: the same events with the cache's root released. The collection
/// must then free the cell, or the test above would prove nothing.
#[test]
fn without_the_cache_root_the_same_collection_frees_the_cell() {
    let realm = Rc::new(Realm::default());
    realm.prototypes().unwrap();
    let mut parse = builder(&realm);
    let cell = orphan(&mut parse);
    parse.cells.clear();
    collect_and_refill(&realm);
    assert!(!holds(&realm, cell));
}

#[test]
fn a_later_parse_shares_nothing_with_a_live_earlier_result() {
    let realm = Rc::new(Realm::default());
    realm.prototypes().unwrap();
    let baseline = heap_cells(&realm);
    let parse_one = || {
        let mut parse = builder(&realm);
        let cell = orphan(&mut parse);
        parse.leaf(Leaf::String(&units("ghost"))).unwrap();
        collect_and_refill(&realm);
        parse.end_array().unwrap();
        (parse.result.take().unwrap(), cell)
    };
    let (first, first_cell) = parse_one();
    let (second, second_cell) = parse_one();
    assert_ne!(first_cell, second_cell);
    assert!(holds(&realm, first_cell) && holds(&realm, second_cell));
    drop(first);
    collect_and_refill(&realm);
    assert!(!holds(&realm, first_cell));
    assert!(holds(&realm, second_cell));
    drop(second);
    assert_eq!(heap_cells(&realm), baseline);
}
