// SPDX-License-Identifier: BSD-3-Clause
//! Array exotic object behaviour for [`Object`]: `[[DefineOwnProperty]]`
//! (`ArraySetLength` and index definition), `[[GetOwnProperty]]`, `[[Delete]]`
//! and `[[OwnPropertyKeys]]`.
//!
//! Elements and the length live in a [`crate::array::Array`], which already
//! models JavaScriptCore's sparse storage, `length` descriptor rules and
//! partial truncation. This module adds what that sparse container does not
//! know about: accessor elements, ordinary descriptor validation through
//! [`crate::property::validate_and_apply`], and conversion of a `length` value.
//! The behaviour follows ECMAScript 10.4.2 and `JSArray::defineOwnProperty` in
//! the pinned WebKit revision; no WebKit text is copied here.

use super::{ClassFunction, ObjError, Object, Value, same_value};
use crate::array::{Array, ElementAttributes, Error as ArrayError};
use crate::property::{
    DefineError, Descriptor, Property, PropertyKey, order_own_keys, validate_and_apply,
};
use crate::shapes::{Attributes, ShapeGraph};

/// An array element: a data value or an accessor pair. The writable attribute
/// is kept in [`ElementAttributes`] and is false for accessors.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Slot {
    Data(Value),
    Accessor { get: Value, set: Value },
}

pub(crate) type Elements = Array<Slot>;

fn length_key() -> PropertyKey {
    PropertyKey::from("length")
}

pub(super) fn is_length(key: &PropertyKey) -> bool {
    key.as_string()
        .is_some_and(|units| units.len() == 6 && units.iter().copied().eq("length".encode_utf16()))
}

fn property_attributes(property: &Property<Value>) -> Attributes {
    match property {
        Property::Data {
            writable,
            enumerable,
            configurable,
            ..
        } => Attributes::NONE
            .set(Attributes::READ_ONLY, !*writable)
            .set(Attributes::DONT_ENUM, !*enumerable)
            .set(Attributes::DONT_DELETE, !*configurable),
        Property::Accessor {
            enumerable,
            configurable,
            ..
        } => Attributes::NONE
            .set(Attributes::ACCESSOR, true)
            .set(Attributes::DONT_ENUM, !*enumerable)
            .set(Attributes::DONT_DELETE, !*configurable),
    }
}

fn property_of(slot: Slot, attributes: ElementAttributes) -> Property<Value> {
    match slot {
        Slot::Data(value) => Property::Data {
            value,
            writable: attributes.writable,
            enumerable: attributes.enumerable,
            configurable: attributes.configurable,
        },
        Slot::Accessor { get, set } => Property::Accessor {
            get,
            set,
            enumerable: attributes.enumerable,
            configurable: attributes.configurable,
        },
    }
}

fn slot_of(property: Property<Value>) -> (Slot, ElementAttributes) {
    match property {
        Property::Data {
            value,
            writable,
            enumerable,
            configurable,
        } => (
            Slot::Data(value),
            ElementAttributes {
                writable,
                enumerable,
                configurable,
            },
        ),
        Property::Accessor {
            get,
            set,
            enumerable,
            configurable,
        } => (
            Slot::Accessor { get, set },
            ElementAttributes {
                writable: false,
                enumerable,
                configurable,
            },
        ),
    }
}

/// `ToUint32(value)` checked against `ToNumber(value)`, as `ArraySetLength`
/// does. Only primitives can be converted without running user code; an
/// object value is [`ObjError::ObjectToNumber`].
fn to_array_length(value: Value) -> Result<u32, ObjError> {
    let number = match value {
        Value::Cell(_) => return Err(ObjError::ObjectToNumber),
        Value::Scalar(bits) => {
            if let Some(number) = bits.as_number() {
                number
            } else if let Some(flag) = bits.as_bool() {
                f64::from(u8::from(flag))
            } else if value == Value::NULL {
                0.0
            } else {
                f64::NAN
            }
        }
    };
    if number.fract() == 0.0 && (0.0..=f64::from(u32::MAX)).contains(&number) {
        Ok(number as u32)
    } else {
        Err(ObjError::Array(ArrayError::InvalidLength))
    }
}

impl Object {
    /// Whether this is an array and `key` is its `length`.
    pub(super) fn is_array_length(&self, key: &PropertyKey) -> bool {
        self.array.is_some() && is_length(key)
    }

    /// `[[GetOwnProperty]]`.
    pub(super) fn get_own(&self, key: &PropertyKey) -> Option<Property<Value>> {
        let Some(elements) = &self.array else {
            return self.props.get(key).cloned();
        };
        if let Some(index) = key.array_index() {
            let slot = *elements.get(u64::from(index))?;
            let attributes = elements.attributes(u64::from(index))?;
            return Some(property_of(slot, attributes));
        }
        if is_length(key) {
            return Some(Property::Data {
                value: Value::number(f64::from(elements.length())),
                writable: elements.is_length_writable(),
                enumerable: false,
                configurable: false,
            });
        }
        self.props.get(key).cloned()
    }

    /// A present element for the indexed cache, with its current attributes.
    /// Returns `None` for a hole, an out-of-range index or a non-array.
    pub(super) fn cached_element(&self, index: u32) -> Option<Property<Value>> {
        let elements = self.array.as_ref()?;
        let slot = *elements.get(u64::from(index))?;
        let attributes = elements.attributes(u64::from(index))?;
        Some(property_of(slot, attributes))
    }

    /// Replaces a present writable data element. Accessors, read-only
    /// elements and holes are refused so the ordinary algorithm runs.
    pub(super) fn cached_element_put(&mut self, index: u32, value: Value) -> bool {
        let Some(elements) = self.array.as_mut() else {
            return false;
        };
        let Some(attributes) = elements.attributes(u64::from(index)) else {
            return false;
        };
        let Some(slot) = elements.get(u64::from(index)) else {
            return false;
        };
        if !attributes.writable || matches!(slot, Slot::Accessor { .. }) {
            return false;
        }
        elements.set(u64::from(index), Slot::Data(value)).is_ok()
    }

    /// `[[DefineOwnProperty]]`, after the caller has checked that the
    /// descriptor's values are live and its accessors callable.
    pub(super) fn define_own(
        &mut self,
        key: &PropertyKey,
        descriptor: &Descriptor<Value>,
        shapes: &mut ShapeGraph,
    ) -> Result<(), ObjError> {
        if self.array.is_some() {
            if let Some(index) = key.array_index() {
                return self.define_element(index, descriptor);
            }
            if is_length(key) {
                return self.define_length(descriptor);
            }
        }
        if self.holds_stand_in(key) {
            self.move_to_end(key, shapes)?;
        }
        let current = self.props.get(key);
        let applied = validate_and_apply(
            current,
            self.extensible,
            descriptor,
            &Value::UNDEFINED,
            same_value,
            |a, b| a == b,
        )?;
        // Validation cannot call user code or change the property table.
        self.hold_with_attributes(key, applied, current.map(property_attributes), shapes)
    }

    /// Store `property` at `key`, keeping the shape in step.
    pub(super) fn hold(
        &mut self,
        key: &PropertyKey,
        property: Property<Value>,
        shapes: &mut ShapeGraph,
    ) -> Result<(), ObjError> {
        self.hold_with_attributes(
            key,
            property,
            self.props.get(key).map(property_attributes),
            shapes,
        )
    }

    fn hold_with_attributes(
        &mut self,
        key: &PropertyKey,
        property: Property<Value>,
        previous: Option<Attributes>,
        shapes: &mut ShapeGraph,
    ) -> Result<(), ObjError> {
        let new_attrs = property_attributes(&property);
        if key.array_index().is_some() {
            self.has_indexed_props = true;
        }
        match previous {
            None => {
                let transition = shapes
                    .add_property_ref(self.shape, key, new_attrs)
                    .map_err(|_| ObjError::TypeError("shape transition failed"))?;
                self.shape = transition.shape;
                self.props
                    .insert_at(key.clone(), property, transition.offset as usize);
            }
            Some(old_attrs) if old_attrs == new_attrs => {
                self.props.update_existing(key, property);
            }
            Some(_) => {
                let transition = shapes
                    .change_attributes(self.shape, key, new_attrs)
                    .map_err(|_| ObjError::TypeError("shape attribute transition failed"))?;
                self.shape = transition.shape;
                self.props
                    .insert_at(key.clone(), property, transition.offset as usize);
            }
        }
        Ok(())
    }

    /// Whether `key` still holds the getter which stands in for a static
    /// function no one has read.
    fn holds_stand_in(&self, key: &PropertyKey) -> bool {
        let unread = self.class_function(key).and_then(|f| f.unread);
        matches!(
            (unread, self.props.get(key)),
            (Some([getter, _]), Some(Property::Accessor { get, .. })) if *get == getter
        )
    }

    pub(super) fn hidden_class_function(&self, key: &PropertyKey) -> Option<bool> {
        let function = self.class_function(key)?;
        Some(!function.enumerable && self.get_own(key).is_some_and(|p| p.enumerable()))
    }

    /// The reference adds a static function to its object when it is first
    /// read or written, which is where a listing of the object puts it.
    fn move_to_end(&mut self, key: &PropertyKey, shapes: &mut ShapeGraph) -> Result<(), ObjError> {
        let Some(property) = self.props.get(key).cloned() else {
            return Ok(());
        };
        if let Ok(transition) = shapes.remove_property(self.shape, key) {
            self.shape = transition.shape;
        }
        self.props.remove(key);
        self.hold(key, property, shapes)
    }

    /// A C class lists its static functions ahead of an object's other names,
    /// whenever they came to be held.
    pub(super) fn class_names_first(&self, keys: Vec<PropertyKey>) -> Vec<PropertyKey> {
        self.class_functions_first(keys, |_| true)
    }

    /// The order of the enumerable names: there a class lists only the static
    /// functions it does not hide, and the rest keep their places.
    pub(super) fn listed_keys(&self) -> Vec<PropertyKey> {
        self.class_functions_first(self.own_keys(), |function| function.enumerable)
    }

    fn class_functions_first(
        &self,
        mut keys: Vec<PropertyKey>,
        ahead: impl Fn(&ClassFunction) -> bool,
    ) -> Vec<PropertyKey> {
        let functions = self.private_fields.as_deref().map(|f| &f.class_functions);
        if let Some(functions) = functions.filter(|f| !f.is_empty()) {
            let at = |key: &PropertyKey| functions.iter().position(|f| f.key == *key && ahead(f));
            keys.sort_by_key(|key| at(key).unwrap_or(usize::MAX));
        }
        keys
    }

    pub(super) fn class_missing(&self, key: &PropertyKey) -> bool {
        self.class_function(key).is_some_and(|f| f.missing) && self.holds_stand_in(key)
    }

    /// See [`ObjectSpace::class_getter`](super::ObjectSpace::class_getter).
    pub(super) fn class_getter(&self, key: &PropertyKey) -> Option<Value> {
        self.class_function(key)?;
        match self.props.get(key) {
            Some(Property::Accessor { get, .. })
                if *get != Value::UNDEFINED && !self.holds_stand_in(key) =>
            {
                Some(*get)
            }
            _ => None,
        }
    }

    pub(super) fn class_function(&self, key: &PropertyKey) -> Option<&ClassFunction> {
        let fields = self.private_fields.as_deref()?;
        fields.class_functions.iter().find(|f| f.key == *key)
    }

    /// Whether `Object.keys` and `for-in` list `key`. They list a static
    /// function its class does not hide, though its descriptor says that it is
    /// not enumerable.
    pub(super) fn lists(&self, key: &PropertyKey) -> bool {
        self.class_function(key).is_some_and(|f| f.enumerable)
            || self.get_own(key).is_some_and(|p| p.enumerable())
    }

    /// `[[DefineOwnProperty]]`, as a script or the API asks for it. A static
    /// function's name has its own rule; a write to the property does not.
    pub(super) fn define_named(
        &mut self,
        key: &PropertyKey,
        descriptor: &Descriptor<Value>,
        shapes: &mut ShapeGraph,
    ) -> Result<(), ObjError> {
        match self.class_function(key).cloned() {
            Some(function) => self.define_class_function(&function, descriptor, shapes),
            None => self.define_own(key, descriptor, shapes),
        }
    }

    /// The current property of a static function is the class's: read-only, not
    /// enumerable and configurable, whatever the object holds. So nothing is
    /// refused, and the object holds what results even when it is frozen.
    fn define_class_function(
        &mut self,
        function: &ClassFunction,
        descriptor: &Descriptor<Value>,
        shapes: &mut ShapeGraph,
    ) -> Result<(), ObjError> {
        let key = &function.key;
        // Reading the current property gives the object its function.
        if let Some([_, value]) = function.unread
            && self.holds_stand_in(key)
        {
            let read = Property::Data {
                value,
                writable: !function.read_only,
                enumerable: function.enumerable,
                configurable: true,
            };
            self.move_to_end(key, shapes)?;
            self.hold(key, read, shapes)?;
        }
        let held = self.props.get(key).cloned();
        let current = match held {
            Some(Property::Data { value, .. }) => value,
            _ => Value::UNDEFINED,
        };
        let property = match *descriptor {
            // Nothing to change.
            Descriptor::Generic {
                enumerable: None,
                configurable: None,
            } => return Ok(()),
            Descriptor::Data {
                value: Some(value),
                writable,
                enumerable,
                configurable,
            } if matches!(held, Some(Property::Data { .. }))
                && same_value(&value, &current)
                && writable != Some(true)
                && enumerable != Some(true)
                && configurable != Some(false) =>
            {
                return Ok(());
            }
            Descriptor::Accessor {
                get,
                set,
                enumerable,
                configurable,
            } => Property::Accessor {
                get: get.unwrap_or(Value::UNDEFINED),
                set: set.unwrap_or(Value::UNDEFINED),
                enumerable: enumerable.unwrap_or(false),
                configurable: configurable.unwrap_or(true),
            },
            Descriptor::Data {
                value,
                writable,
                enumerable,
                configurable,
            } => Property::Data {
                value: value.unwrap_or(current),
                writable: writable.unwrap_or(false),
                enumerable: enumerable.unwrap_or(false),
                configurable: configurable.unwrap_or(true),
            },
            Descriptor::Generic {
                enumerable,
                configurable,
            } => {
                let enumerable = enumerable.unwrap_or(false);
                let configurable = configurable.unwrap_or(true);
                match held {
                    Some(Property::Accessor { get, set, .. }) => Property::Accessor {
                        get,
                        set,
                        enumerable,
                        configurable,
                    },
                    _ => Property::Data {
                        value: current,
                        writable: false,
                        enumerable,
                        configurable,
                    },
                }
            }
        };
        self.hold(key, property, shapes)
    }

    fn define_element(
        &mut self,
        index: u32,
        descriptor: &Descriptor<Value>,
    ) -> Result<(), ObjError> {
        let extensible = self.extensible;
        let elements = self.array.as_mut().expect("checked by the caller");
        // Reject a new highest index while the length is not writable.
        if index >= elements.length() && !elements.is_length_writable() {
            return Err(ObjError::Array(ArrayError::LengthNotWritable));
        }
        let current = elements
            .get(u64::from(index))
            .zip(elements.attributes(u64::from(index)))
            .map(|(slot, attributes)| property_of(*slot, attributes));
        let applied = validate_and_apply(
            current.as_ref(),
            extensible,
            descriptor,
            &Value::UNDEFINED,
            same_value,
            |a, b| a == b,
        )?;
        let (slot, attributes) = slot_of(applied);
        elements.store_element(u64::from(index), slot, attributes)?;
        Ok(())
    }

    /// `ArraySetLength`, in `JSArray::defineOwnProperty`'s order: convert the
    /// value (a `RangeError`), then reject a changed configurable, enumerable
    /// or kind, then let the sparse array apply value and writability.
    fn define_length(&mut self, descriptor: &Descriptor<Value>) -> Result<(), ObjError> {
        let elements = self.array.as_mut().expect("checked by the caller");
        let (value, writable, enumerable, configurable) = match descriptor {
            Descriptor::Generic {
                enumerable,
                configurable,
            } => (None, None, *enumerable, *configurable),
            Descriptor::Data {
                value,
                writable,
                enumerable,
                configurable,
            } => (*value, *writable, *enumerable, *configurable),
            Descriptor::Accessor {
                enumerable,
                configurable,
                ..
            } => {
                if *configurable == Some(true) {
                    return Err(ObjError::Array(ArrayError::LengthNotConfigurable));
                }
                if *enumerable == Some(true) {
                    return Err(ObjError::Array(ArrayError::LengthNotEnumerable));
                }
                return Err(ObjError::Define(DefineError::ChangeAccessMechanism));
            }
        };
        let value = value.map(to_array_length).transpose()?;
        elements.define_length(value.map(u64::from), writable, enumerable, configurable)?;
        Ok(())
    }

    /// `[[Delete]]`: `true` if the property is gone afterwards.
    pub(super) fn delete_own(&mut self, key: &PropertyKey, shapes: &mut ShapeGraph) -> bool {
        if let Some(elements) = &mut self.array {
            if let Some(index) = key.array_index() {
                // `Array::delete` refuses a non-configurable element.
                return !elements.has(u64::from(index)) || elements.delete(u64::from(index));
            }
            if is_length(key) {
                return false;
            }
        }
        // Deleting a static function of a C class only answers; the reference
        // goes on holding it.
        if let Some(function) = self.class_function(key) {
            return !function.dont_delete;
        }
        let class_name = self.class_tag(key);
        match self.props.get(key) {
            None => true,
            Some(property) if property.configurable() && class_name.is_some() => {
                // Only the tag's value and attributes change, never its slot.
                let tag = Descriptor::data(class_name, Some(true), Some(false), Some(true));
                self.define_own(key, &tag, shapes).is_ok()
            }
            Some(property) if property.configurable() => {
                if let Ok(transition) = shapes.remove_property(self.shape, key) {
                    self.shape = transition.shape;
                }
                self.props.remove(key);
                if self.has_indexed_props && key.array_index().is_some() {
                    self.has_indexed_props = self
                        .props
                        .iter()
                        .any(|(name, _)| name.array_index().is_some());
                }
                true
            }
            Some(_) => false,
        }
    }

    fn class_tag(&self, key: &PropertyKey) -> Option<Value> {
        let (tag, name) = self.private_fields.as_deref()?.class_tag.as_ref()?;
        (tag == key).then_some(*name)
    }

    /// `[[OwnPropertyKeys]]` in specification order.
    pub(super) fn own_keys(&self) -> Vec<PropertyKey> {
        let mut keys = Vec::new();
        if let Some(elements) = &self.array {
            keys.extend(
                elements
                    .iter()
                    .map(|(index, _)| PropertyKey::from(index.to_string())),
            );
            // `length` is created with the array, before any other string key.
            keys.push(length_key());
        }
        keys.extend(self.props.iter().map(|(key, _)| key.clone()));
        if let Some(fields) = &self.private_fields
            && let Some((tag, name)) = &fields.class_tag
            && matches!(self.props.get(tag), Some(Property::Data { value, .. }) if value == name)
        {
            keys.retain(|key| key != tag);
        }
        // Namespace strings were inserted in UTF-16 order, including indices.
        if !self.module_namespace {
            order_own_keys(&mut keys);
        }
        keys
    }
}
