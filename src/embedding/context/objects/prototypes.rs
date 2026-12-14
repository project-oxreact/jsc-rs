// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// WebKit Source/JavaScriptCore/API/JSObjectRef.{h,cpp}.
// See src/embedding/NOTICE for the original terms and paths.

use super::mutation::{Cost, LENGTH, data, edit, link};
use super::{
    Entry, Failure, Key, MAX_OBJECTS, Object, ObjectRef, OpaqueJSContext, Properties, PropertyKey,
    RuntimeValue, Slot, Snapshot, Value, ValueBits, Values, fresh_id, register_immediate,
};
use crate::interpreter::{ERROR_KIND_COUNT, PrototypeKind, error_kinds};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Intrinsic {
    Object,
    Array,
    TypedArray,
    Function,
    Date,
    RegExp,
    Error,
}

/// Each context owns distinct data-only intrinsic prototypes. None point
/// into an interpreter realm, which only lives for one evaluation.
#[derive(Clone, Copy)]
pub(in crate::embedding::context) struct Prototypes {
    pub(super) object: usize,
    pub(super) array: usize,
    pub(super) typed_array: usize,
    pub(super) function: usize,
    pub(super) function_to_string: usize,
    pub(super) date: usize,
    pub(super) regexp: usize,
    errors: [usize; ERROR_KIND_COUNT],
}

impl Prototypes {
    pub(in crate::embedding::context) fn ids(self) -> impl Iterator<Item = usize> {
        [
            self.object,
            self.array,
            self.typed_array,
            self.function,
            self.function_to_string,
            self.date,
            self.regexp,
        ]
        .into_iter()
        .chain(self.errors)
    }

    pub(in crate::embedding::context) fn create(values: &mut Values) -> Option<Self> {
        let mut roots = Self {
            object: fresh_id()?,
            array: fresh_id()?,
            typed_array: fresh_id()?,
            function: fresh_id()?,
            function_to_string: fresh_id()?,
            date: fresh_id()?,
            regexp: fresh_id()?,
            errors: [0; ERROR_KIND_COUNT],
        };
        let object_props = Properties {
            intrinsic: Some(Intrinsic::Object),
            legacy_proto: true,
            ..Properties::default()
        };
        let mut array_props = roots.properties(false);
        array_props.intrinsic = Some(Intrinsic::Array);
        let mut typed_array_props = roots.properties(false);
        typed_array_props.intrinsic = Some(Intrinsic::TypedArray);
        let mut date_props = roots.properties(false);
        date_props.intrinsic = Some(Intrinsic::Date);
        let mut regexp_props = roots.properties(false);
        regexp_props.intrinsic = Some(Intrinsic::RegExp);
        super::regexp::install_accessors(values, &mut regexp_props)?;
        let zero = register_immediate(values, ValueBits::from_u32(0)).ok()?;
        array_props.add(LENGTH, Slot::plain(zero));
        let mut function_props = roots.properties(false);
        function_props.intrinsic = Some(Intrinsic::Function);
        let method = super::function::install_prototype(values, &mut function_props, zero, roots)?;
        for (id, array, properties) in [
            (roots.object, false, object_props),
            (roots.array, true, array_props),
            (roots.typed_array, false, typed_array_props),
            (roots.function, false, function_props),
            (roots.function_to_string, false, method),
            (roots.date, false, date_props),
            (roots.regexp, false, regexp_props),
        ] {
            Self::install(values, id, array, properties);
        }
        for (kind, name) in error_kinds().enumerate() {
            let id = fresh_id()?;
            roots.errors[kind] = id;
            let mut properties = Properties {
                intrinsic: Some(Intrinsic::Error),
                prototype: Some(roots.error_parent(kind)),
                ..Properties::default()
            };
            for (key, text) in [("name", name), ("message", "")] {
                let token = properties.prototype_string(values, text)?;
                properties.add(
                    &key.encode_utf16().collect::<Vec<_>>(),
                    Slot::data(token, true, false, true),
                );
            }
            Self::install(values, id, false, properties);
        }
        Some(roots)
    }

    pub(super) fn error(&self, name: &str) -> Result<usize, Failure> {
        let kind = error_kinds()
            .position(|n| n == name)
            .ok_or(Failure::Execution)?;
        Ok(self.errors[kind])
    }

    pub(super) fn error_index(&self, id: Option<usize>) -> Option<usize> {
        let id = id?;
        self.errors.iter().position(|&token| token == id)
    }

    pub(super) fn error_prototype(&self, index: usize) -> usize {
        self.errors[index]
    }

    fn error_parent(&self, kind: usize) -> usize {
        if kind == 0 {
            self.object
        } else {
            self.errors[0]
        }
    }

    fn install(values: &mut Values, id: usize, array: bool, properties: Properties) {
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
        Properties {
            prototype,
            date: time.map(|ms| super::InternalSlot::Detached(crate::date_utc::UtcDate::new(ms))),
            frozen,
            ..Properties::default()
        }
    }

    // Shared defaults must not merge every unrelated object in a context
    // into one budget. Explicit references in data slots still count.
    pub(super) fn shared(self, id: usize) -> bool {
        id == self.object
            || id == self.array
            || id == self.function
            || id == self.function_to_string
            || id == self.date
            || id == self.regexp
            || self.errors.contains(&id)
    }

    pub(super) fn custom(self, prototype: Option<usize>) -> Option<usize> {
        prototype.filter(|&p| !self.shared(p))
    }
}

impl Properties {
    pub(super) fn prototype_string(&mut self, values: &mut Values, text: &str) -> Option<usize> {
        let id = fresh_id()?;
        let units: Arc<[u16]> = text.encode_utf16().collect();
        self.units += units.len();
        values.insert(
            id,
            Entry {
                value: Value::String(units),
                protections: 0,
            },
        );
        Some(id)
    }
}

impl Snapshot<'_> {
    // Only alias pristine interpreter intrinsics to the shared context
    // objects. Importing a modified one would overwrite live C-side state.
    pub(super) fn intrinsic(
        &mut self,
        object: &ObjectRef,
        kind: PrototypeKind,
        parent: Option<ObjectRef>,
        frozen: bool,
    ) -> Result<usize, Failure> {
        if frozen {
            return Err(Failure::Unsupported);
        }
        let keys = object.own_keys().map_err(|_| Failure::Execution)?;
        let parent = parent.map(|p| self.object(p)).transpose()?;
        match kind {
            PrototypeKind::Object
                if parent.is_none()
                    && object.pristine_object_members(&keys).map_err(|_| Failure::Execution)? =>
            {
                Ok(self.prototypes.object)
            }
            PrototypeKind::Array
                if parent == Some(self.prototypes.object)
                    && object.pristine_array_members(&keys).map_err(|_| Failure::Execution)?
                    && object.own_data_property(&PropertyKey::string(LENGTH)).is_ok_and(|p|
                        p.writable && !p.enumerable && !p.configurable && matches!(p.value, RuntimeValue::Scalar(n) if n.as_number() == Some(0.0))) =>
            {
                Ok(self.prototypes.array)
            }
            PrototypeKind::TypedArray
                if parent == Some(self.prototypes.object)
                    && object.pristine_typed_members(&keys).map_err(|_| Failure::Execution)? =>
            {
                Ok(self.prototypes.typed_array)
            }
            PrototypeKind::Date
                if parent == Some(self.prototypes.object)
                    && object.pristine_date_members(&keys).map_err(|_| Failure::Execution)? =>
            {
                Ok(self.prototypes.date)
            }
            PrototypeKind::RegExp
                if parent == Some(self.prototypes.object)
                    && pristine_regexp_prototype(object, &keys)? =>
            {
                Ok(self.prototypes.regexp)
            }
            PrototypeKind::Error(index) => {
                if parent != Some(self.prototypes.error_parent(index)) {
                    return Err(Failure::Unsupported);
                }
                check_error_prototype(object, &keys, index)?;
                Ok(self.prototypes.errors[index])
            }
            _ => Err(Failure::Unsupported),
        }
    }
}

fn pristine_regexp_prototype(object: &ObjectRef, keys: &[PropertyKey]) -> Result<bool, Failure> {
    // The eight flag accessors, source, flags, constructor, compile, exec, test,
    // and five symbol methods. Detached scripts use a virtual toString.
    let has_to_string = !object.uses_virtual_conversions();
    if keys.len() != 19 + usize::from(has_to_string)
        || keys.contains(&PropertyKey::from("toString")) != has_to_string
    {
        return Ok(false);
    }
    for key in keys {
        if key.as_string().is_none()
            || key == &PropertyKey::from("constructor")
            || key == &PropertyKey::from("compile")
            || key == &PropertyKey::from("exec")
            || key == &PropertyKey::from("test")
            || key == &PropertyKey::from("toString")
        {
            if !object.pristine_regexp_method(key) {
                return Ok(false);
            }
        } else {
            let Some(name) = key.as_string() else {
                return Ok(false);
            };
            if !super::regexp::is_accessor(name) {
                return Ok(false);
            }
            // The accessor must still be an accessor, not a data replacement.
            if object.own_data_property(key).is_ok() {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

fn check_error_prototype(
    object: &ObjectRef,
    keys: &[PropertyKey],
    index: usize,
) -> Result<(), Failure> {
    let read = |key| {
        let property = object
            .own_data_property(key)
            .map_err(|_| Failure::Unsupported)?;
        if !property.writable || property.enumerable || !property.configurable {
            return Err(Failure::Unsupported);
        }
        Ok(property.value)
    };
    let keys = if index == 0 {
        let Some((key, rest)) = keys.split_first() else {
            return Err(Failure::Unsupported);
        };
        if *key != "toString".into()
            || !object.pristine_error_member("toString", index, &read(key)?)
        {
            return Err(Failure::Unsupported);
        }
        rest
    } else {
        keys
    };
    if keys != ["name".into(), "message".into(), "constructor".into()] {
        return Err(Failure::Unsupported);
    }
    if read(&keys[0])? != RuntimeValue::text(error_kinds().nth(index).ok_or(Failure::Unsupported)?)
        || read(&keys[1])? != RuntimeValue::text("")
        || !object.pristine_error_member("constructor", index, &read(&keys[2])?)
    {
        return Err(Failure::Unsupported);
    }
    Ok(())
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
    pub(in crate::embedding) fn is_global(&self, object: usize) -> bool {
        self.global.get() == Some(&object)
    }

    pub(in crate::embedding) fn global_object(&self) -> Option<usize> {
        if let Some(&id) = self.global.get() {
            return Some(id);
        }
        // Serialize initialization with the group's object publication.
        // A peer has its own cache and its own Object.prototype.
        let mut values = self.values.lock().ok()?;
        if let Some(&id) = self.global.get() {
            return Some(id);
        }
        let id = fresh_id()?;
        let mut props = self.prototypes.properties(false);
        props.global = true;
        props.live_owner = Some(self.id);
        props.add(
            &"globalThis".encode_utf16().collect::<Vec<_>>(),
            Slot::data(id, true, false, true),
        );
        for (name, value) in [
            ("undefined", ValueBits::UNDEFINED),
            ("NaN", ValueBits::from_number_purified(f64::NAN)),
            ("Infinity", ValueBits::from_number_purified(f64::INFINITY)),
        ] {
            let token = register_immediate(&mut values, value).ok()?;
            props.add(
                &name.encode_utf16().collect::<Vec<_>>(),
                Slot::data(token, false, false, false),
            );
        }
        self.register_objects([id])?;
        Prototypes::install(&mut values, id, false, props);
        self.global.set(id).ok()?;
        Some(id)
    }

    pub(in crate::embedding) fn prototype(&self, owner: usize) -> Option<usize> {
        if let Some(realm) = self.live_owner(owner) {
            return self.live_prototype(realm, owner).ok();
        }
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
        // Only the evaluator sees what a C class instance supplies, so its
        // heir joins the instance's realm.
        let heir_of = || self.class_chain(value).and_then(|_| self.live_owner(value));
        if let Some(realm) = self.live_owner(owner).or_else(heir_of) {
            return self.live_set_prototype(realm, owner, value);
        }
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
        if props.global || props.intrinsic == Some(Intrinsic::Object) || props.frozen {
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
