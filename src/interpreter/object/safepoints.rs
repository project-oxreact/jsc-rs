// SPDX-License-Identifier: BSD-3-Clause
//! Check the portable spill contract against real realm protections.

use super::*;
use crate::baseline::safepoint::{Layout, RootMap, Slot};
use crate::heap::CollectionScope;

#[test]
fn saved_object_and_symbol_are_the_only_roots_across_collection() {
    let realm = Rc::new(Realm::default());
    let runtime = Runtime::new(&realm);
    let vm = realm.space.vm();
    let object = realm.create(None).unwrap();
    let dead = realm.create(None).unwrap();
    let symbol = realm.new_symbol(None, None).unwrap();
    let object_id = object.object().unwrap().identity();
    let dead_id = dead.object().unwrap().identity();
    let R::Symbol(s) = &symbol else { panic!() };
    let symbol_id = s.identity();
    let map = RootMap::new(
        Layout::new(1, 1, 2).unwrap(),
        &[Slot::Saved(0), Slot::Saved(1)],
    )
    .unwrap();
    let spill = map
        .save(&[dead], &[Word::UNDEFINED.into()], &[object, symbol])
        .unwrap();
    for scope in [CollectionScope::Eden, CollectionScope::Full] {
        runtime.collect_garbage(scope).unwrap();
        assert!(vm.is_live(object_id).unwrap() && vm.is_live(symbol_id).unwrap());
        assert!(!vm.is_live(dead_id).unwrap());
    }
    {
        let mut saved = [R::text("stale"), R::text("stale")];
        spill
            .restore(
                &mut [Word::UNDEFINED.into()],
                &mut [Word::UNDEFINED.into()],
                &mut saved,
            )
            .unwrap();
        assert_eq!(saved[0].object().unwrap().identity(), object_id);
        assert!(matches!(&saved[1],R::Symbol(s) if s.identity()==symbol_id));
    }
    runtime.collect_garbage(CollectionScope::Full).unwrap();
    assert!(!vm.is_live(object_id).unwrap() && !vm.is_live(symbol_id).unwrap());
    vm.verify().unwrap();
}
