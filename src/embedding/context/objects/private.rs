// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit Source/JavaScriptCore/API/JSCallbackObject.h,
// JSClassRef.cpp and JSObjectRef.cpp. See src/embedding/NOTICE.

use super::mutation::{Cost, data, edit, link, payload_units};
use super::{Entry, MAX_UNITS, Object, OpaqueJSContext, Properties, Value, Values, fresh_id};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

#[derive(Debug)]
struct Class {
    id: usize,
    automatic_prototype: bool,
}

struct Retained {
    class: Arc<Class>,
    references: usize,
}

// Class handles are independent of any one group. The registry owns the
// caller's references. Each instance keeps the class alive independently.
static CLASSES: LazyLock<Mutex<HashMap<usize, Retained>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub(in crate::embedding) fn create(automatic_prototype: bool) -> Option<usize> {
    let id = fresh_id()?;
    CLASSES.lock().ok()?.insert(
        id,
        Retained {
            class: Arc::new(Class {
                id,
                automatic_prototype,
            }),
            references: 1,
        },
    );
    Some(id)
}

pub(in crate::embedding) fn retain(id: usize) -> Option<usize> {
    let mut classes = CLASSES.lock().ok()?;
    let entry = classes.get_mut(&id)?;
    entry.references = entry.references.checked_add(1)?;
    Some(id)
}

pub(in crate::embedding) fn release(id: usize) {
    if let Ok(mut classes) = CLASSES.lock()
        && let Some(entry) = classes.get_mut(&id)
    {
        entry.references -= 1;
        if entry.references == 0 {
            classes.remove(&id);
        }
    }
}

// Only callback objects have these slots. Store group tokens, never Arc
// edges to values or extra JSValueProtect roots, even for self references.
#[derive(Clone, Debug)]
pub(super) struct PrivateProperties {
    _class: Arc<Class>,
    pub(super) entries: HashMap<Arc<[u16]>, usize>,
}

fn publish(values: &mut Values, id: usize, class: Arc<Class>, mut properties: Properties) {
    properties.private = Some(Box::new(PrivateProperties {
        _class: class,
        entries: HashMap::new(),
    }));
    let object = Object::Data {
        id,
        array: false,
        properties: Box::new(properties),
    };
    values.insert(
        id,
        Entry {
            value: Value::Object(Arc::new(object)),
            protections: 0,
        },
    );
}

impl OpaqueJSContext {
    pub(in crate::embedding) fn make_class_object(&self, class: usize) -> Option<usize> {
        let class = CLASSES.lock().ok()?.get(&class)?.class.clone();
        let mut values = self.values.lock().ok()?;
        let id = fresh_id()?;
        let mut props = self.prototypes.properties(false);
        if class.automatic_prototype {
            // An automatic prototype is itself a callback object, shared
            // per global. It has separate, non-inherited private storage.
            let key = (self.prototypes.object, class.id);
            let prototype = if let Some(&cached) = values.class_prototypes.get(&key) {
                Cost {
                    objects: 1,
                    ..Cost::default()
                }
                .check(&values, vec![cached], None)
                .ok()?;
                cached
            } else {
                let prototype = fresh_id()?;
                publish(
                    &mut values,
                    prototype,
                    class.clone(),
                    self.prototypes.properties(false),
                );
                values.class_prototypes.insert(key, prototype);
                prototype
            };
            props.prototype = Some(prototype);
            publish(&mut values, id, class, props);
            link(&mut values, id, prototype, true);
        } else {
            publish(&mut values, id, class, props);
        }
        Some(id)
    }

    pub(in crate::embedding) fn private_property(
        &self,
        owner: usize,
        key: &[u16],
    ) -> Option<usize> {
        let values = self.values.lock().ok()?;
        let (_, props) = data(values.get(&owner))?;
        props.private.as_ref()?.entries.get(key).copied()
    }

    // C NULL sets an empty JSValue, observably identical to deletion.
    // JavaScript null and undefined have distinct, nonzero group tokens.
    pub(in crate::embedding) fn set_private_property(
        &self,
        owner: usize,
        key: &[u16],
        input: usize,
    ) -> Option<()> {
        let mut values = self.values.lock().ok()?;
        let (_, props) = data(values.get(&owner))?;
        let entries = &props.private.as_ref()?.entries;
        let old = entries.get(key).copied();
        if old.unwrap_or(0) == input {
            return Some(());
        }

        // Validate both endpoints and the projected graph before editing
        // any slot, accounting, or edge. No prototype or public setter runs.
        let old_units = payload_units(old.and_then(|id| values.get(&id)).map(|e| &e.value));
        if input == 0 {
            let props = edit(&mut values, owner)?;
            props.private.as_mut()?.entries.remove(key)?;
            props.units -= key.len() + old_units;
        } else {
            let value = &values.get(&input)?.value;
            if key.len() > MAX_UNITS {
                return None;
            }
            let units = payload_units(Some(value)) + if old.is_none() { key.len() } else { 0 };
            Cost {
                properties: usize::from(old.is_none()),
                units,
                ..Cost::default()
            }
            .check(&values, vec![owner, input], old.map(|id| (owner, id)))
            .ok()?;
            let props = edit(&mut values, owner)?;
            let entries = &mut props.private.as_mut()?.entries;
            if let Some(slot) = entries.get_mut(key) {
                *slot = input;
            } else {
                entries.insert(Arc::from(key), input);
            }
            props.units = props.units - old_units + units;
            link(&mut values, owner, input, true);
        }
        if let Some(previous) = old {
            link(&mut values, owner, previous, false);
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::embedding::OpaqueJSContextGroup;

    #[test]
    fn private_cycles_follow_group_lifetime_without_protection_counts() {
        let class = create(true).unwrap();
        let weak_class = Arc::downgrade(&CLASSES.lock().unwrap()[&class].class);
        let group = OpaqueJSContextGroup::create().unwrap();
        let first = OpaqueJSContext::create_in_group(group).unwrap();
        let ctx = OpaqueJSContext::lookup(first).unwrap();
        let a = ctx.make_class_object(class).unwrap();
        let b = ctx.make_class_object(class).unwrap();
        release(class);
        assert!(retain(class).is_none());
        assert!(ctx.make_class_object(class).is_none());
        ctx.set_private_property(a, &[0], b).unwrap();
        ctx.set_private_property(b, &[0], a).unwrap();
        let weak_heap = Arc::downgrade(&ctx.values);
        drop(ctx);
        OpaqueJSContext::release(first);

        let next = OpaqueJSContext::create_in_group(group).unwrap();
        let peer = OpaqueJSContext::lookup(next).unwrap();
        assert_eq!(peer.private_property(a, &[0]), Some(b));
        assert_eq!(peer.private_property(b, &[0]), Some(a));
        let weak_owner = {
            let heap = peer.values.lock().unwrap();
            assert_eq!(heap[&a].protections, 0);
            assert_eq!(heap[&b].protections, 0);
            let Value::Object(owner) = &heap[&a].value else {
                unreachable!()
            };
            Arc::downgrade(owner)
        };
        OpaqueJSContextGroup::release(group);
        assert!(weak_class.upgrade().is_some());
        drop(peer);
        OpaqueJSContext::release(next);
        assert!(weak_heap.upgrade().is_none());
        assert!(weak_owner.upgrade().is_none());
        assert!(weak_class.upgrade().is_none());
    }

    #[test]
    fn rejected_writes_preserve_links_and_private_payload_budget() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let class = create(false).unwrap();
        let owner = ctx.make_class_object(class).unwrap();
        release(class);
        let child = ctx.make_object(None).unwrap();
        let text = ctx
            .allocate(Value::String(vec![0; MAX_UNITS / 32 - 1].into()))
            .unwrap();
        // Reuse one allocation to leave exactly one key and payload free.
        for i in 0..31 {
            ctx.set_private_property(owner, &[i], text).unwrap();
        }
        ctx.set_private_property(owner, &[31], child).unwrap();
        ctx.set_property(owner, &[31], child, 0).unwrap();
        assert!(ctx.set_private_property(owner, &[31], text).is_none());
        assert_eq!(ctx.private_property(owner, &[31]), Some(child));
        assert!(ctx.set_property(child, &[0], text, 0).is_err());
        ctx.delete_property(owner, &[31]).unwrap();
        // The private edge still connects the two objects.
        assert!(ctx.set_property(child, &[0], text, 0).is_err());
        ctx.set_private_property(owner, &[31], text).unwrap();
        ctx.set_property(child, &[0], text, 0).unwrap();
        assert!(ctx.set_private_property(owner, &[31], child).is_none());
        assert_eq!(ctx.private_property(owner, &[31]), Some(text));
        ctx.set_private_property(owner, &[31], 0).unwrap();
        ctx.set_property(owner, &[31], text, 0).unwrap();
        let heap = ctx.values.lock().unwrap();
        let (_, props) = data(heap.get(&owner)).unwrap();
        assert_eq!(props.units, MAX_UNITS);
        assert!(props.links.is_empty());
        drop(heap);
        OpaqueJSContext::release(id);
    }

    #[test]
    fn unsupported_receivers_and_foreign_tokens_do_not_publish_or_edit() {
        let id = OpaqueJSContext::create().unwrap();
        let other = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let foreign = OpaqueJSContext::lookup(other).unwrap();
        let class = create(true).unwrap();
        let a = ctx.make_class_object(class).unwrap();
        let b = foreign.make_class_object(class).unwrap();
        release(class);
        let plain = ctx.make_object(None).unwrap();
        let before = ctx.values.lock().unwrap().len();
        let Value::Object(original) = ctx.decode(a).unwrap() else {
            unreachable!()
        };
        for invalid in [0, plain, b, class, ctx.prototypes.object] {
            assert!(ctx.set_private_property(invalid, &[1], a).is_none());
            assert!(ctx.set_private_property(invalid, &[1], 0).is_none());
            assert!(ctx.private_property(invalid, &[1]).is_none());
        }
        assert!(ctx.set_private_property(a, &[1], b).is_none());
        assert!(ctx.set_private_property(a, &[1], class).is_none());
        assert!(ctx.set_private_property(a, &[1], 0).is_some());
        let Value::Object(current) = ctx.decode(a).unwrap() else {
            unreachable!()
        };
        assert!(Arc::ptr_eq(&original, &current));
        assert_eq!(ctx.values.lock().unwrap().len(), before);
        OpaqueJSContext::release(other);
        OpaqueJSContext::release(id);
    }
}
