// SPDX-License-Identifier: BSD-3-Clause
//! Integrity levels (`Object.freeze`, `Object.seal` and their tests),
//! `Object.assign` and `EnumerableOwnProperties` for [`ObjectSpace`].
//!
//! The algorithms follow ECMAScript (`SetIntegrityLevel`, `TestIntegrityLevel`,
//! `Object.assign`, `EnumerableOwnProperties`) and the observable behaviour of
//! `Source/JavaScriptCore/runtime/ObjectConstructor.cpp` in the pinned WebKit
//! revision, checked against the native shell by the differential tests. No
//! WebKit text is copied, so only the repository BSD-3-Clause license applies.
//!
//! # Re-entry and rooting
//!
//! Freezing, sealing and testing never run user code: they take one pass over
//! the object's own keys inside a single heap access. Assignment and the
//! value/entry collectors do run user code, because they read through getters
//! and write through setters. They hold no heap borrow while doing so and re-read
//! each property's descriptor immediately before using it (so a getter that
//! deletes or hides a later key removes it from the result). The collectors
//! root every value they have gathered until they return, so a collection
//! inside a later getter cannot free an earlier result; `assign` roots its
//! target and sources, and each value it copies goes straight into the target.
//!
//! # Limits
//!
//! There are no primitive wrapper objects: a number or boolean `target` for
//! [`ObjectSpace::assign`] is [`ObjError::NotAnObject`], and as a source or an
//! enumeration subject it has no own properties. `null` and `undefined` are the
//! `TypeError`s `ToObject` throws.

use super::{Descriptor, ObjError, Object, ObjectSpace, Property, PropertyKey, SetRefusal, Value};

/// How far `SetIntegrityLevel` goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IntegrityLevel {
    /// Every own property becomes non-configurable.
    Sealed,
    /// Every own property becomes non-configurable and every data property
    /// non-writable.
    Frozen,
}

impl SetRefusal {
    pub(super) const fn message(self) -> &'static str {
        match self {
            Self::ReadOnly | Self::Silent => "Attempted to assign to readonly property.",
            Self::NotExtensible => {
                "Attempting to define property on object that is not extensible."
            }
            Self::ArrayLengthNotWritable => "Array length is not writable",
            Self::UnableToDelete => "Unable to delete property.",
        }
    }
}

impl Object {
    /// `SetIntegrityLevel` for an ordinary or array object. Nothing here can
    /// run user code, so the object stays consistent if a definition is
    /// refused: the keys before it keep their new attributes, as the
    /// specification's loop leaves them.
    pub(super) fn set_integrity(
        &mut self,
        level: IntegrityLevel,
        shapes: &mut crate::shapes::ShapeGraph,
    ) -> Result<(), ObjError> {
        self.extensible = false;
        for key in self.own_keys() {
            let Some(current) = self.get_own(&key) else {
                continue;
            };
            if self.module_namespace && key.as_string().is_some() && level == IntegrityLevel::Frozen
            {
                return Err(ObjError::TypeError("Cannot freeze module namespace"));
            }
            let descriptor = match (&current, level) {
                (Property::Data { .. }, IntegrityLevel::Frozen) => {
                    Descriptor::data(None, Some(false), None, Some(false))
                }
                _ => Descriptor::generic(None, Some(false)),
            };
            self.define_named(&key, &descriptor, shapes)?;
        }
        Ok(())
    }

    /// `TestIntegrityLevel`.
    pub(super) fn has_integrity(&self, level: IntegrityLevel) -> bool {
        if self.extensible {
            return false;
        }
        self.own_keys().iter().all(|key| match self.get_own(key) {
            // Its class reports a static function as configurable.
            _ if self.class_function(key).is_some() => false,
            None => true,
            Some(Property::Data {
                writable,
                configurable,
                ..
            }) => !configurable && (level == IntegrityLevel::Sealed || !writable),
            Some(Property::Accessor { configurable, .. }) => !configurable,
        })
    }
}

const fn is_nullish(value: Value) -> bool {
    matches!(value, Value::Scalar(bits) if bits.is_undefined_or_null())
}

fn assign_refusal_message(key: &PropertyKey, refusal: SetRefusal) -> &'static str {
    // JavaScriptCore's indexed assignment path reports a plain read-only
    // target rather than the ordinary not-extensible message.
    if key.array_index().is_some() && refusal == SetRefusal::NotExtensible {
        SetRefusal::ReadOnly.message()
    } else {
        refusal.message()
    }
}

impl ObjectSpace {
    /// `SetIntegrityLevel(object, level)`: prevents extensions, then makes
    /// every own property non-configurable (and, when frozen, every data
    /// property non-writable). Array elements and `length` are included, so a
    /// frozen array has a non-writable `length`.
    pub fn set_integrity_level(
        &self,
        object: Value,
        level: IntegrityLevel,
    ) -> Result<(), ObjError> {
        self.object(object)?;
        self.read_exports(object, level)?;
        self.vm.write(object, |o| {
            let mut shapes = self.shapes.borrow_mut();
            o.set_integrity(level, &mut shapes)
        })?
    }

    /// A namespace's `[[GetOwnProperty]]` throws while the export is
    /// uninitialized. Freezing ends at the first export, which is writable;
    /// sealing reads every one.
    fn read_exports(&self, object: Value, level: IntegrityLevel) -> Result<(), ObjError> {
        if !self.is_module_namespace(object)? {
            return Ok(());
        }
        for key in self.own_keys(object)? {
            if key.as_string().is_none() {
                break;
            }
            self.get_own_property(object, &key)?;
            if level == IntegrityLevel::Frozen {
                break;
            }
        }
        Ok(())
    }

    /// `TestIntegrityLevel(object, level)`.
    pub fn test_integrity_level(
        &self,
        object: Value,
        level: IntegrityLevel,
    ) -> Result<bool, ObjError> {
        self.object(object)?;
        self.read_exports(object, level)?;
        Ok(self.vm.read(object, |o| o.has_integrity(level))?)
    }

    /// `Object.freeze(value)`: returns `value`, which is left alone unless it is
    /// an object.
    pub fn freeze(&self, value: Value) -> Result<Value, ObjError> {
        if value.is_cell() {
            self.set_integrity_level(value, IntegrityLevel::Frozen)?;
        }
        Ok(value)
    }

    /// `Object.seal(value)`: returns `value`, which is left alone unless it is
    /// an object.
    pub fn seal(&self, value: Value) -> Result<Value, ObjError> {
        if value.is_cell() {
            self.set_integrity_level(value, IntegrityLevel::Sealed)?;
        }
        Ok(value)
    }

    /// `Object.isFrozen(value)`: a non-object is frozen.
    pub fn is_frozen(&self, value: Value) -> Result<bool, ObjError> {
        if value.is_cell() {
            self.test_integrity_level(value, IntegrityLevel::Frozen)
        } else {
            Ok(true)
        }
    }

    /// `Object.isSealed(value)`: a non-object is sealed.
    pub fn is_sealed(&self, value: Value) -> Result<bool, ObjError> {
        if value.is_cell() {
            self.test_integrity_level(value, IntegrityLevel::Sealed)
        } else {
            Ok(true)
        }
    }

    /// `ToObject` for the algorithms below: `None` for a primitive, which has no
    /// own properties here, and a `TypeError` for `null` and `undefined`.
    fn enumeration_subject(
        &self,
        value: Value,
        message: &'static str,
    ) -> Result<Option<Value>, ObjError> {
        if is_nullish(value) {
            Err(ObjError::TypeError(message))
        } else if value.is_cell() {
            self.object(value)?;
            Ok(Some(value))
        } else {
            Ok(None)
        }
    }

    /// `Object.keys(value)`: the enumerable own string keys.
    ///
    /// JavaScriptCore's own message for `null` and `undefined` names the call
    /// site; the one here is a fixed text for the caller to replace.
    pub fn enumerable_own_keys(&self, value: Value) -> Result<Vec<PropertyKey>, ObjError> {
        let Some(object) = self.enumeration_subject(
            value,
            "Object.keys requires that input parameter not be null or undefined",
        )?
        else {
            return Ok(Vec::new());
        };
        self.enumerate(object, false)
            .map(|found| found.into_iter().map(|(key, _)| key).collect())
    }

    /// `Object.values(value)`: reads each enumerable own string property, through
    /// its getter if it has one. The result is unrooted.
    pub fn enumerable_own_values(&self, value: Value) -> Result<Vec<Value>, ObjError> {
        let Some(object) = self.enumeration_subject(
            value,
            "Object.values requires that input parameter not be null or undefined",
        )?
        else {
            return Ok(Vec::new());
        };
        self.enumerate(object, true)
            .map(|found| found.into_iter().filter_map(|(_, value)| value).collect())
    }

    /// `Object.entries(value)`: like [`ObjectSpace::enumerable_own_values`] with
    /// each key alongside its value. The result is unrooted.
    pub fn enumerable_own_entries(
        &self,
        value: Value,
    ) -> Result<Vec<(PropertyKey, Value)>, ObjError> {
        let Some(object) = self.enumeration_subject(
            value,
            "Object.entries requires that input parameter not be null or undefined",
        )?
        else {
            return Ok(Vec::new());
        };
        self.enumerate(object, true).map(|found| {
            found
                .into_iter()
                .filter_map(|(key, value)| value.map(|value| (key, value)))
                .collect()
        })
    }

    /// `EnumerableOwnProperties`: the keys are a snapshot, but each property is
    /// looked up again just before it is used, so one that a getter removed or
    /// hid is skipped and one it added is not visited.
    fn enumerate(
        &self,
        object: Value,
        read_values: bool,
    ) -> Result<Vec<(PropertyKey, Option<Value>)>, ObjError> {
        let scope = self.vm.scope()?;
        scope.root(object)?;
        let mut found = Vec::new();
        let keys = if read_values {
            self.own_keys(object)?
        } else {
            self.listed_order(object)?
        };
        for key in keys {
            if key.as_string().is_none() {
                continue;
            }
            let enumerable = if read_values {
                self.get_own_property(object, &key)?
                    .is_some_and(|property| property.enumerable())
            } else {
                self.lists_own_property(object, &key)?
            };
            if !enumerable {
                continue;
            }
            if read_values {
                let value = self.get(object, &key, object)?;
                scope.root(value)?;
                found.push((key, Some(value)));
            } else {
                found.push((key, None));
            }
        }
        Ok(found)
    }

    /// `[[Set]]` as a strict-mode assignment performs it: a refused write is a
    /// [`ObjError::TypeError`] with JavaScriptCore's message ("Attempted to
    /// assign to readonly property.", "Attempting to define property on object
    /// that is not extensible.", "Array length is not writable" or "Unable to
    /// delete property."). An invalid array length stays an
    /// [`ObjError::Array`] range error, which also throws in sloppy mode.
    pub fn set_or_throw(
        &self,
        object: Value,
        key: &PropertyKey,
        value: Value,
        receiver: Value,
    ) -> Result<(), ObjError> {
        self.set_or_throw_with_receiver(object, key, value, receiver, false)
    }

    /// `[[Set]]` of a strict-mode assignment, preserving a primitive receiver.
    pub fn set_or_throw_with_receiver(
        &self,
        object: Value,
        key: &PropertyKey,
        value: Value,
        receiver: Value,
        primitive_receiver: bool,
    ) -> Result<(), ObjError> {
        match self.set_detailed(object, key, value, receiver, primitive_receiver)? {
            Ok(()) | Err(SetRefusal::Silent) => Ok(()),
            Err(refusal) => Err(ObjError::TypeError(refusal.message())),
        }
    }

    /// `[[Set]]` of a strict-mode assignment to the object itself: as [`Self::set_or_throw`],
    /// except that an index the object cannot add reports JavaScriptCore's read-only message,
    /// as its indexed assignment path does, and a named key the not-extensible one.
    pub fn assign_or_throw(
        &self,
        object: Value,
        key: &PropertyKey,
        value: Value,
        receiver: Value,
    ) -> Result<(), ObjError> {
        self.assign_or_throw_with_receiver(object, key, value, receiver, false)
    }

    /// `[[Set]]` of a strict-mode assignment, preserving a primitive receiver.
    pub fn assign_or_throw_with_receiver(
        &self,
        object: Value,
        key: &PropertyKey,
        value: Value,
        receiver: Value,
        primitive_receiver: bool,
    ) -> Result<(), ObjError> {
        match self.set_detailed(object, key, value, receiver, primitive_receiver)? {
            Ok(()) | Err(SetRefusal::Silent) => Ok(()),
            Err(refusal) => Err(ObjError::TypeError(assign_refusal_message(key, refusal))),
        }
    }

    /// `CopyDataProperties(target, source)` for an object literal spread.
    /// Every enumerable own string or symbol key becomes an own data property,
    /// reading each value only when its key is reached. There is no exclusion
    /// list for object spread.
    pub fn copy_data_properties(&self, target: Value, source: Value) -> Result<Value, ObjError> {
        self.object(target)?;
        self.object(source)?;
        let scope = self.vm.scope()?;
        scope.root(target)?;
        scope.root(source)?;
        for key in self.own_keys(source)? {
            let Some(property) = self.get_own_property(source, &key)? else {
                continue;
            };
            if !property.enumerable() {
                continue;
            }
            let value = self.get(source, &key, source)?;
            if !self.create_data_property(target, &key, value)? {
                return Err(ObjError::TypeError(SetRefusal::NotExtensible.message()));
            }
        }
        Ok(target)
    }

    /// One `Object.assign` write. Indexed keys use JavaScriptCore's
    /// readonly message when the target is not extensible.
    pub fn assign_key(
        &self,
        target: Value,
        key: &PropertyKey,
        value: Value,
    ) -> Result<(), ObjError> {
        match self.set_detailed(target, key, value, target, false)? {
            Ok(()) | Err(SetRefusal::Silent) => Ok(()),
            Err(refusal) => Err(ObjError::TypeError(assign_refusal_message(key, refusal))),
        }
    }

    /// `Object.assign(target, ...sources)`: copies each source's enumerable own
    /// properties, strings and symbols, onto `target` with `[[Set]]`, reading
    /// through getters and writing through setters. Sources that are
    /// `null`, `undefined` or primitives contribute nothing. Returns `target`.
    ///
    /// A refused write is a [`ObjError::TypeError`] with JavaScriptCore's
    /// message, and the writes made before it stay. A getter or setter that
    /// throws leaves the exception pending and the earlier writes in place.
    pub fn assign(&self, target: Value, sources: &[Value]) -> Result<Value, ObjError> {
        if is_nullish(target) {
            return Err(ObjError::TypeError(
                "Object.assign requires that input parameter not be null or undefined",
            ));
        }
        self.object(target)?;
        let scope = self.vm.scope()?;
        scope.root(target)?;
        for source in sources {
            scope.root(*source)?;
        }
        for &source in sources {
            // `null`, `undefined` and primitives have no own properties here.
            if !source.is_cell() {
                continue;
            }
            for key in self.own_keys(source)? {
                match self.get_own_property(source, &key)? {
                    Some(property) if property.enumerable() => {}
                    _ => continue,
                }
                // Nothing runs between the getter's return and the setter or
                // definition below, and a setter roots its own arguments, so the
                // value needs no root of its own.
                let value = self.get(source, &key, source)?;
                self.assign_key(target, &key, value)?;
            }
        }
        Ok(target)
    }
}
