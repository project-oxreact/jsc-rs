// SPDX-License-Identifier: BSD-3-Clause
//! The per-shape memo of the last addition against the transition cache.

use super::*;

fn key(name: &str) -> PropertyKey {
    PropertyKey::string(name.encode_utf16().collect::<Vec<_>>())
}

#[test]
fn a_remembered_addition_answers_like_the_transition_cache() {
    let mut g = ShapeGraph::new();
    let root = g.root(None);
    let a = Attributes::NONE;
    let x = g.add_property(root, key("x"), a).unwrap();
    let y = g.add_property(root, key("y"), a).unwrap();
    // Alternate, so that each lookup replaces or hits the memo.
    for (name, first) in [("x", x), ("x", x), ("y", y), ("x", x), ("y", y), ("y", y)] {
        assert_eq!(g.add_property(root, key(name), a).unwrap(), first);
    }
    // The same key with other attributes is another transition.
    let data = Attributes::for_new(&Descriptor::data(
        Some(()),
        Some(false),
        Some(false),
        Some(false),
    ));
    let other = g.add_property(root, key("y"), data).unwrap();
    assert_ne!(other.shape, y.shape);
    assert_eq!(g.property(other.shape, &key("y")).unwrap().1, data);
    // A derived shape does not inherit its parent's memo.
    let moved = g.change_prototype(root, Some(PrototypeId(7))).unwrap();
    let fresh = g.add_property(moved.shape, key("y"), data).unwrap();
    assert_ne!(fresh.shape, other.shape);
    assert_eq!(
        g.add_property(x.shape, key("x"), a),
        Err(ShapeError::DuplicateProperty)
    );
}
