// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// WebKit Source/JavaScriptCore/API/JSObjectRef.{h,cpp}.
// See src/embedding/NOTICE for the original terms and paths.

use super::mutation::{Cost, LENGTH, data, edit, link};
use super::{
    Entry, Failure, Key, MAX_OBJECTS, Object, ObjectRef, OpaqueJSContext, Properties, PropertyKey,
    RuntimeValue, Slot, Snapshot, Value, ValueBits, Values, fresh_id, register_immediate,
};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Intrinsic {
    Object,
    Array,
    Date,
    RegExp,
}

/// Each context owns distinct data-only intrinsic prototypes. None point
/// into an interpreter realm, which only lives for one evaluation.
#[derive(Clone, Copy)]
pub(in crate::embedding::context) struct Prototypes {
    pub(super) object: usize,
    array: usize,
    pub(super) date: usize,
    pub(super) regexp: usize,
}

impl Prototypes {
    pub(in crate::embedding::context) fn create(values: &mut Values) -> Option<Self> {
        let roots = Self {
            object: fresh_id()?,
            array: fresh_id()?,
            date: fresh_id()?,
            regexp: fresh_id()?,
        };
        let object_props = Properties {
            intrinsic: Some(Intrinsic::Object),
            legacy_proto: true,
            ..Properties::default()
        };
        let mut array_props = roots.properties(false);
        array_props.intrinsic = Some(Intrinsic::Array);
        let mut date_props = roots.properties(false);
        date_props.intrinsic = Some(Intrinsic::Date);
        let mut regexp_props = roots.properties(false);
        regexp_props.intrinsic = Some(Intrinsic::RegExp);
        super::regexp::install_accessors(values, &mut regexp_props)?;
        let zero = register_immediate(values, ValueBits::from_u32(0)).ok()?;
        array_props.add(LENGTH, Slot::plain(zero));
        for (id, array, properties) in [
            (roots.object, false, object_props),
            (roots.array, true, array_props),
            (roots.date, false, date_props),
            (roots.regexp, false, regexp_props),
        ] {
            values.insert(
                id,
                Entry {
                    value: Value::Object(Arc::new(Object::Data {
                        id,
                        array,
                        properties: Box::new(properties),
                    })),
                    protections: 0,
                },
            );
        }
        Some(roots)
    }

    pub(super) fn properties(self, array: bool) -> Properties {
        Properties {
            prototype: Some(if array { self.array } else { self.object }),
            ..Properties::default()
        }
    }

    pub(super) fn snapshot_properties(
        self,
        prototype: Option<usize>,
        time: Option<f64>,
        frozen: bool,
    ) -> Properties {
        // The interpreter allocates a Date as an ordinary object with a
        // private time slot. Supply its missing Date.prototype at export.
        let prototype = if time.is_some() && prototype == Some(self.object) {
            Some(self.date)
        } else {
            prototype
        };
        Properties {
            prototype,
            date: time.map(crate::date_utc::UtcDate::new),
            frozen,
            ..Properties::default()
        }
    }

    // Shared defaults must not merge every unrelated object in a context
    // into one budget. Explicit references in data slots still count.
    pub(super) fn shared(self, id: usize) -> bool {
        id == self.object || id == self.array || id == self.date || id == self.regexp
    }

    pub(super) fn custom(self, prototype: Option<usize>) -> Option<usize> {
        prototype.filter(|&p| !self.shared(p))
    }
}

impl Snapshot {
    // Only alias pristine interpreter intrinsics to the shared context
    // objects. Importing a modified one would overwrite live C-side state.
    pub(super) fn intrinsic(
        &mut self,
        object: &ObjectRef,
        parent: Option<ObjectRef>,
        frozen: bool,
    ) -> Result<usize, Failure> {
        let keys = object.own_keys().map_err(|_| Failure::Execution)?;
        if frozen || keys.len() != 1 {
            return Err(Failure::Unsupported);
        }
        if object.is_array().map_err(|_| Failure::Execution)? {
            let parent = parent.ok_or(Failure::Unsupported)?;
            if keys[0] != PropertyKey::string(LENGTH)
                || !matches!(object.own_data(&keys[0]), Ok(RuntimeValue::Scalar(n)) if n.as_number() == Some(0.0))
                || self.object(parent)? != self.prototypes.object
            {
                return Err(Failure::Unsupported);
            }
            Ok(self.prototypes.array)
        } else if parent.is_none()
            && keys[0] == "__proto__".into()
            && object.own_data(&keys[0]).is_err()
        {
            Ok(self.prototypes.object)
        } else if let Some(parent) = parent
            && keys[0] == "constructor".into()
            && self.object(parent)? == self.prototypes.object
        {
            Ok(self.prototypes.regexp)
        } else {
            Err(Failure::Unsupported)
        }
    }
}

pub(super) enum Setter {
    Direct,
    Legacy,
}

pub(super) enum Field {
    Data(Slot),
    LegacyPrototype,
}

pub(super) fn legacy_name(key: &[u16]) -> bool {
    key.iter().copied().eq("__proto__".encode_utf16())
}

// Cycle prevention and lookup run under the same group lock. A chain can
// cross graph budgets at shared prototypes, even across global contexts.
// Keep the same finite traversal limit regardless of the number of globals.
pub(super) struct Chain<'a> {
    values: &'a Values,
    next: Option<usize>,
    remaining: usize,
}

impl<'a> Chain<'a> {
    pub(super) fn new(values: &'a Values, next: Option<usize>) -> Self {
        Self {
            values,
            next,
            remaining: 2 * MAX_OBJECTS + 2,
        }
    }

    pub(super) fn lookup(self, key: &[u16]) -> Result<Option<Field>, Failure> {
        self.lookup_key(Key::Name(key))
    }

    pub(super) fn lookup_key(self, key: Key<'_>) -> Result<Option<Field>, Failure> {
        for level in self {
            let (_, _, props) = level?;
            if let Some(slot) = key.slot(props) {
                return Ok(Some(Field::Data(slot)));
            }
            if props.legacy_proto && key.name().is_some_and(legacy_name) {
                return Ok(Some(Field::LegacyPrototype));
            }
        }
        Ok(None)
    }
}

impl<'a> Iterator for Chain<'a> {
    type Item = Result<(usize, bool, &'a Properties), Failure>;

    fn next(&mut self) -> Option<Self::Item> {
        let id = self.next.take()?;
        if self.remaining == 0 {
            return Some(Err(Failure::Execution));
        }
        self.remaining -= 1;
        let Some((array, props)) = data(self.values.get(&id)) else {
            return Some(Err(Failure::Unsupported));
        };
        self.next = props.prototype;
        Some(Ok((id, array, props)))
    }
}

impl OpaqueJSContext {
    pub(in crate::embedding) fn prototype(&self, owner: usize) -> Option<usize> {
        let mut values = self.values.lock().ok()?;
        match data(values.get(&owner))?.1.prototype {
            Some(id) => Some(id),
            None => register_immediate(&mut values, ValueBits::NULL).ok(),
        }
    }

    pub(in crate::embedding) fn set_prototype(
        &self,
        owner: usize,
        value: usize,
    ) -> Result<(), Failure> {
        let mut values = self.values.lock().map_err(|_| Failure::Execution)?;
        self.change_prototype(&mut values, owner, value, Setter::Direct)
    }

    pub(super) fn change_prototype(
        &self,
        values: &mut Values,
        owner: usize,
        value: usize,
        setter: Setter,
    ) -> Result<(), Failure> {
        let (_, props) = data(values.get(&owner)).ok_or(Failure::Unsupported)?;
        let parent = match values.get(&value).map(|e| &e.value) {
            None if value == 0 => None,
            Some(Value::Object(o)) if matches!(o.as_ref(), Object::Data { .. }) => Some(value),
            Some(Value::Exception(_) | Value::Object(_)) | None => {
                return Err(Failure::Unsupported);
            }
            // Only the direct C setter clears for non-null primitives.
            Some(Value::Null) => None,
            Some(_) if matches!(setter, Setter::Legacy) => return Ok(()),
            Some(_) => None,
        };
        if parent.is_some_and(|id| data(values.get(&id)).is_some_and(|(_, p)| p.typed.is_some())) {
            return Err(Failure::Unsupported);
        }
        if parent == props.prototype {
            return Ok(());
        }
        if props.intrinsic == Some(Intrinsic::Object) || props.frozen {
            return Err(Failure::Unsupported);
        }
        for level in Chain::new(values, parent) {
            if level?.0 == owner {
                return Err(Failure::Execution);
            }
        }

        // The caller can belong to a different global context, even after
        // the receiver's original context has gone away. Classify each
        // target from the group heap so the link accounting stays symmetric.
        let custom = |id: &usize| !data(values.get(id)).is_some_and(|(_, p)| p.intrinsic.is_some());
        let old = props.prototype.filter(custom);
        let new = parent.filter(custom);
        if let Some(target) = new {
            Cost::default().check(values, vec![owner, target], old.map(|id| (owner, id)))?;
        }
        edit(values, owner).ok_or(Failure::Unsupported)?.prototype = parent;
        if let Some(target) = old {
            link(values, owner, target, false);
        }
        if let Some(target) = new {
            link(values, owner, target, true);
        }
        Ok(())
    }
}
