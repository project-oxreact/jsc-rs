// SPDX-License-Identifier: BSD-3-Clause
//! The interpreter realm and its roots stay on the evaluating thread. Edges
//! in the published graph are context tokens, so even cycles drop iteratively.

use super::{
    Entry, Failure, OpaqueJSContext, RuntimeValue, Value, ValueBits, Values, fresh_id,
    register_immediate,
};
use crate::{handles, interpreter::ObjectRef, property::PropertyKey};
use std::{collections::HashMap, sync::Arc};

mod json;
mod mutation;
use mutation::Slot;

const MAX_OBJECTS: usize = 4096;
pub(in crate::embedding) const MAX_PROPERTIES: usize = 16_384;
const MAX_UNITS: usize = 1 << 20;

/// Keep the order supplied by own_keys or the JSON parser. Hash iteration
/// cannot reproduce the creation order of non-index keys.
#[derive(Clone, Debug, Default)]
pub(in crate::embedding) struct Properties {
    ordered: Vec<Arc<[u16]>>,
    lookup: HashMap<Arc<[u16]>, Slot>,
    units: usize,
    // Count links in both directions to budget a whole connected graph.
    links: HashMap<usize, usize>,
}

#[derive(Clone, Debug)]
pub(in crate::embedding) enum Object {
    Data {
        id: usize,
        array: bool,
        properties: Properties,
    },
    Boxed(Value),
}

/// No references to objects or property values escape with the key list.
/// String wrappers have one virtual index per UTF-16 unit, even for a pair
/// of surrogates. Store just the count until a particular name is requested.
pub(in crate::embedding) enum PropertyNames {
    Keys(Vec<Arc<[u16]>>),
    Indices(usize),
}

impl PropertyNames {
    pub(in crate::embedding) fn len(&self) -> usize {
        match self {
            Self::Keys(keys) => keys.len(),
            Self::Indices(length) => *length,
        }
    }

    pub(in crate::embedding) fn get(&self, index: usize) -> Option<std::borrow::Cow<'_, [u16]>> {
        use std::borrow::Cow;
        match self {
            Self::Keys(keys) => Some(Cow::Borrowed(keys.get(index)?)),
            Self::Indices(length) if index < *length => {
                Some(Cow::Owned(index.to_string().encode_utf16().collect()))
            }
            Self::Indices(_) => None,
        }
    }
}

impl Object {
    pub(in crate::embedding) fn unbox(&self) -> Result<&Value, Failure> {
        match self {
            Self::Boxed(value) => Ok(value),
            Self::Data { .. } => Err(Failure::Unsupported),
        }
    }
}

// Never put this builder in a context. ObjectRef contains an Rc and a
// protected heap handle, both released before the C call returns.
#[derive(Default)]
struct Snapshot {
    ids: HashMap<handles::Value, usize>,
    pending: Vec<(usize, ObjectRef)>,
    entries: HashMap<usize, Value>,
    objects: usize,
    properties: usize,
    units: usize,
}

impl Snapshot {
    fn object(&mut self, object: ObjectRef) -> Result<usize, Failure> {
        // A Date's time value is not a property, so a snapshot would lose it.
        if object.date_value().is_some() || object.is_callback() {
            return Err(Failure::Unsupported);
        }
        let key = object.identity();
        if let Some(id) = self.ids.get(&key) {
            return Ok(*id);
        }
        let id = self.object_id()?;
        // Assign identity before visiting any children, including self.
        self.ids.insert(key, id);
        self.pending.push((id, object));
        Ok(id)
    }

    fn object_id(&mut self) -> Result<usize, Failure> {
        if self.objects >= MAX_OBJECTS {
            return Err(Failure::Execution);
        }
        self.objects += 1;
        fresh_id().ok_or(Failure::Execution)
    }

    fn insert(
        &mut self,
        properties: &mut Properties,
        key: Vec<u16>,
        id: usize,
    ) -> Result<(), Failure> {
        if self.properties >= MAX_PROPERTIES {
            return Err(Failure::Execution);
        }
        self.properties += 1;
        self.charge(key.len())?;
        let key: Arc<[u16]> = key.into();
        properties.units += key.len() + mutation::string_units(self.entries.get(&id));
        properties.lookup.insert(key.clone(), Slot::plain(id));
        properties.ordered.push(key);
        Ok(())
    }

    fn charge(&mut self, units: usize) -> Result<(), Failure> {
        if units > MAX_UNITS - self.units {
            return Err(Failure::Execution);
        }
        self.units += units;
        Ok(())
    }

    fn value(&mut self, value: RuntimeValue) -> Result<usize, Failure> {
        let (id, value) = match value {
            RuntimeValue::Object(child) => return self.object(child),
            RuntimeValue::Rope(r) => {
                self.charge(r.len())?;
                let units = r
                    .flatten(crate::interpreter::HOST_STRING_LIMIT)
                    .map_err(|_| Failure::Execution)?;
                (
                    fresh_id().ok_or(Failure::Execution)?,
                    Value::String(units.into()),
                )
            }
            RuntimeValue::String(text) => {
                self.charge(text.len())?;
                (fresh_id().ok_or(Failure::Execution)?, Value::String(text))
            }
            RuntimeValue::Scalar(word) => (
                word.raw() as usize,
                Value::scalar(word).ok_or(Failure::Unsupported)?,
            ),
            RuntimeValue::RegExp { .. } => return Err(Failure::Unsupported),
        };
        self.entries.insert(id, value);
        Ok(id)
    }

    fn visit(&mut self) -> Result<(), Failure> {
        while let Some((id, object)) = self.pending.pop() {
            let array = object.is_array().map_err(|_| Failure::Execution)?;
            // Enumerate present keys only. A sparse array may have length 2^32-1.
            let keys = object.own_keys().map_err(|_| Failure::Execution)?;
            if keys.len() > MAX_PROPERTIES - self.properties {
                return Err(Failure::Execution);
            }
            let mut properties = Properties::default();
            for key in keys {
                let value = object.own_data(&key).map_err(|_| Failure::Unsupported)?;
                let PropertyKey::String(units) = key else {
                    return Err(Failure::Unsupported);
                };
                let token = self.value(value)?;
                self.insert(&mut properties, units, token)?;
            }
            let data = Object::Data {
                id,
                array,
                properties,
            };
            self.entries.insert(id, Value::Object(Arc::new(data)));
        }
        Ok(())
    }
}

impl OpaqueJSContext {
    pub(in crate::embedding) fn property_names(&self, id: usize) -> Option<PropertyNames> {
        // decode holds a stable version while a concurrent writer uses
        // Arc::make_mut. Visit stored keys only, even for a sparse array.
        let object = match self.decode(id)? {
            Value::Object(object) => object,
            Value::Exception(_) => return Some(PropertyNames::Keys(Vec::new())),
            _ => return None,
        };
        match object.as_ref() {
            Object::Data {
                array, properties, ..
            } => {
                let mut keys = Vec::new();
                for key in &properties.ordered {
                    if *array && key.as_ref() == mutation::LENGTH {
                        continue;
                    }
                    if properties.lookup.get(key)?.enumerable() {
                        keys.push(key.clone());
                    }
                }
                Some(PropertyNames::Keys(keys))
            }
            Object::Boxed(Value::String(text)) => Some(PropertyNames::Indices(text.len())),
            Object::Boxed(_) => Some(PropertyNames::Keys(Vec::new())),
        }
    }

    pub(super) fn snapshot(&self, object: ObjectRef) -> Result<usize, Failure> {
        let mut graph = Snapshot::default();
        let root = graph.object(object)?;
        graph.visit()?;
        self.publish(graph, root)
    }

    fn publish(&self, graph: Snapshot, root: usize) -> Result<usize, Failure> {
        // Publish all nodes together, preserving existing immediate handles.
        let mut values = self.values.lock().map_err(|_| Failure::Execution)?;
        values
            .try_reserve(graph.entries.len())
            .map_err(|_| Failure::Execution)?;
        let mut edges = Vec::new();
        for (id, value) in graph.entries {
            if let Value::Object(object) = &value
                && let Object::Data { properties, .. } = object.as_ref()
            {
                edges.extend(properties.lookup.values().map(|slot| (id, slot.id)));
            }
            values.entry(id).or_insert(Entry {
                value,
                protections: 0,
            });
        }
        for (id, target) in edges {
            mutation::link(&mut values, id, target, true);
        }
        Ok(root)
    }

    pub(in crate::embedding) fn to_object(&self, id: usize) -> Result<usize, Failure> {
        match self.decode(id).ok_or(Failure::Unsupported)? {
            Value::Null | Value::Undefined => Err(Failure::Unsupported),
            Value::Object(_) | Value::Exception(_) => Ok(id),
            primitive => self
                .allocate(Value::Object(Arc::new(Object::Boxed(primitive))))
                .ok_or(Failure::Execution),
        }
    }

    // A presence check must distinguish holes from stored undefined and
    // must not allocate a value for each character of a boxed string.
    fn property(&self, id: usize, key: &[u16]) -> Result<Option<Property>, Failure> {
        let object = match self.decode(id) {
            Some(Value::Object(object)) => object,
            Some(Value::Exception(_)) => return Ok(None),
            _ => return Err(Failure::Unsupported),
        };
        Ok(match object.as_ref() {
            Object::Data { properties, .. } => properties
                .lookup
                .get(key)
                .map(|slot| Property::Handle(slot.id)),
            Object::Boxed(Value::String(text)) => {
                if key.iter().copied().eq("length".encode_utf16()) {
                    Some(Property::Length(text.len()))
                } else {
                    crate::property::parse_array_index(key)
                        .and_then(|i| text.get(i as usize))
                        .copied()
                        .map(Property::Unit)
                }
            }
            Object::Boxed(_) => None,
        })
    }

    pub(in crate::embedding) fn has_property(&self, id: usize, key: &[u16]) -> bool {
        matches!(self.property(id, key), Ok(Some(_)))
    }

    pub(in crate::embedding) fn get_property(
        &self,
        id: usize,
        key: &[u16],
    ) -> Result<usize, Failure> {
        match self.property(id, key)? {
            Some(Property::Handle(token)) => Some(token),
            Some(Property::Unit(unit)) => self.allocate(Value::String(Arc::from([unit]))),
            Some(Property::Length(n)) => self.immediate(ValueBits::from_number_purified(n as f64)),
            None => self.immediate(ValueBits::UNDEFINED),
        }
        .ok_or(Failure::Execution)
    }
}

enum Property {
    Handle(usize),
    Unit(u16),
    Length(usize),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::embedding::{Completion, INSTRUCTION_BUDGET, evaluate};

    fn units(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    fn result(program: &str) -> RuntimeValue {
        let Completion::Normal(value) = evaluate(&units(program), INSTRUCTION_BUDGET).unwrap()
        else {
            panic!("unexpected throw");
        };
        value
    }

    #[test]
    fn graph_limits_fail_without_publishing_partial_values() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let existing = ctx.store_result(result("({x:1})")).unwrap();
        let count = ctx.values.lock().unwrap().len();
        for script in [
            format!("let a={{}}; for(let i=0;i<{MAX_OBJECTS};++i) a={{next:a}}; a"),
            // The array length is an additional own property.
            format!("let a=[]; for(let i=0;i<{MAX_PROPERTIES};++i) a[i]=i; a"),
            // The key also counts toward the UTF-16 limit.
            format!("let s='x'; while(s.length<{MAX_UNITS}) s+=s; ({{s}})"),
        ] {
            assert_eq!(
                ctx.store_result(result(&script)),
                Err(Failure::Execution),
                "{script}"
            );
            assert_eq!(ctx.values.lock().unwrap().len(), count);
            assert!(ctx.has_property(existing, &units("x")));
        }
        OpaqueJSContext::release(id);
    }

    #[test]
    fn cyclic_graph_survives_evaluator_thread_and_drops_with_context() {
        let id = OpaqueJSContext::create().unwrap();
        let root = std::thread::spawn(move || {
            let ctx = OpaqueJSContext::lookup(id).unwrap();
            ctx.store_result(result("let x={}; let a=[x,,x]; x.a=a; a"))
                .unwrap()
        })
        .join()
        .unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        assert_eq!(ctx.protect(root, true), Some(1));
        let child = ctx.get_property(root, &units("0")).unwrap();
        assert_eq!(ctx.get_property(root, &units("2")), Ok(child));
        assert_eq!(ctx.get_property(child, &units("a")), Ok(root));
        assert!(!ctx.has_property(root, &units("1")));
        let hole = ctx.get_property(root, &units("1")).unwrap();
        assert!(matches!(ctx.decode(hole), Some(Value::Undefined)));
        let weak = match ctx.decode(root).unwrap() {
            Value::Object(object) => Arc::downgrade(&object),
            _ => panic!("expected array"),
        };
        assert_eq!(ctx.protect(root, false), Some(0));
        let other_id = OpaqueJSContext::create().unwrap();
        let other = OpaqueJSContext::lookup(other_id).unwrap();
        for invalid in [root, child, usize::MAX, 0] {
            assert!(!other.has_property(invalid, &units("0")));
            assert_eq!(
                other.get_property(invalid, &units("0")),
                Err(Failure::Unsupported)
            );
            assert_eq!(other.to_object(invalid), Err(Failure::Unsupported));
        }
        drop(ctx);
        OpaqueJSContext::release(id);
        assert!(weak.upgrade().is_none());
        OpaqueJSContext::release(other_id);
    }

    #[test]
    fn invalid_inputs_and_failed_merges_never_publish_handles() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let count = ctx.values.lock().unwrap().len();
        let unissued_null = ValueBits::NULL.raw() as usize;
        assert_eq!(
            ctx.make_object(Some(&[0, unissued_null])),
            Err(Failure::Unsupported)
        );
        assert_eq!(ctx.values.lock().unwrap().len(), count);

        let nodes = (0..MAX_OBJECTS)
            .map(|_| ctx.make_object(None).unwrap())
            .collect::<Vec<_>>();
        let count = ctx.values.lock().unwrap().len();
        assert_eq!(ctx.make_object(Some(&nodes)), Err(Failure::Execution));
        assert_eq!(ctx.values.lock().unwrap().len(), count);
        let array = ctx.make_object(Some(&nodes[1..])).unwrap();
        assert_eq!(
            ctx.set_property(nodes[1], &units("new"), nodes[0], 0),
            Err(Failure::Execution)
        );
        assert!(!ctx.has_property(nodes[1], &units("new")));
        // Replacing the last reference to one node makes room for another.
        ctx.set_property(array, &units("1"), nodes[0], 0).unwrap();
        assert_eq!(ctx.get_property(array, &units("1")), Ok(nodes[0]));
        OpaqueJSContext::release(id);
    }

    #[test]
    fn sparse_growth_respects_property_capacity_and_deletion_frees_it() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let one = ctx.immediate(ValueBits::from_i32(1)).unwrap();
        let array = ctx
            .make_object(Some(&vec![one; MAX_PROPERTIES - 1]))
            .unwrap();
        let length = || {
            let token = ctx.get_property(array, &units("length")).unwrap();
            ctx.decode(token).unwrap().number().unwrap()
        };
        let key = units("4294967294");
        assert_eq!(
            ctx.set_property(array, &key, one, 0),
            Err(Failure::Execution)
        );
        assert!(!ctx.has_property(array, &key));
        assert_eq!(length(), (MAX_PROPERTIES - 1) as f64);
        assert!(ctx.delete_property(array, &units("0")).unwrap());
        ctx.set_property(array, &key, one, 0).unwrap();
        assert_eq!(length(), f64::from(u32::MAX));
        ctx.set_property(array, &units("length"), 0, 0).unwrap();
        assert_eq!(length(), 0.0);
        assert_eq!(ctx.stringify_json(array, 0).unwrap().unwrap(), "[]");
        OpaqueJSContext::release(id);
    }

    #[test]
    fn alias_and_cycle_links_share_the_utf16_budget() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let root = ctx.store_result(result("let x={}; ({a:x,b:x})")).unwrap();
        let child = ctx.get_property(root, &units("a")).unwrap();
        let text = ctx
            .allocate(Value::String(vec![0; MAX_UNITS - 3].into()))
            .unwrap();
        ctx.set_property(child, &units("s"), text, 0).unwrap();
        assert_eq!(
            ctx.set_property(child, &units("c"), root, 0),
            Err(Failure::Execution)
        );
        assert!(ctx.delete_property(root, &units("a")).unwrap());
        ctx.set_property(child, &units("c"), root, 0).unwrap();
        assert_eq!(ctx.stringify_json(root, 0), Err(Failure::Execution));
        assert!(ctx.delete_property(child, &units("c")).unwrap());
        assert_eq!(
            ctx.set_property(root, &units("aa"), 0, 0),
            Err(Failure::Execution)
        );
        assert!(ctx.delete_property(root, &units("b")).unwrap());
        ctx.set_property(root, &units("aa"), 0, 0).unwrap();
        assert_eq!(
            ctx.stringify_json(root, 0).unwrap().unwrap(),
            r#"{"aa":null}"#
        );
        OpaqueJSContext::release(id);
    }

    #[test]
    fn concurrent_json_observes_consistent_aliases_and_stable_identity() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let obj = ctx.parse_json(&units(r#"{"x":0}"#)).unwrap();
        let old = ctx.decode(obj).unwrap();
        let pair = ctx.make_object(Some(&[obj, obj])).unwrap();
        let writer = ctx.clone();
        let thread = std::thread::spawn(move || {
            for i in 1..=300 {
                let v = writer.immediate(ValueBits::from_i32(i)).unwrap();
                writer.set_property(obj, &units("x"), v, 0).unwrap();
            }
        });
        for _ in 0..300 {
            let text = ctx.stringify_json(pair, 0).unwrap().unwrap();
            let pair = crate::json::parse_utf8(&text).unwrap();
            let items = pair.as_array().unwrap();
            assert_eq!(items[0], items[1]);
        }
        thread.join().unwrap();
        assert!(old.strict_equal(&ctx.decode(obj).unwrap()));
        assert_eq!(ctx.stringify_json(obj, 0).unwrap().unwrap(), r#"{"x":300}"#);
        OpaqueJSContext::release(id);
    }
}
