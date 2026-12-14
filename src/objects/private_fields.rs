// SPDX-License-Identifier: BSD-3-Clause
//! Private storage is independent of ordinary property keys and descriptors.

use super::{DefineError, ObjError, ObjectSpace, Value};
use crate::property::{Property, PropertyKey};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct PrivateFields {
    slots: HashMap<Value, Value>,
    /// The `@@toStringTag` of a C class object, as `JSCallbackObject` answers
    /// it: its key and the class name. While the property still holds that
    /// name it is not listed, and deleting it restores the name.
    pub(super) class_tag: Option<(PropertyKey, Value)>,
    /// What `instanceof` calls for a C class object.
    class_hook: Option<Value>,
    pub(super) class_unlisted: Vec<PropertyKey>,
    /// The static functions of a C class which this object holds.
    pub(super) class_functions: Vec<ClassFunction>,
}

pub(super) struct ClassFunction {
    pub(super) key: PropertyKey,
    pub(super) dont_delete: bool,
    /// The getter which stands in for a read-only one until it is read.
    unread: Option<Value>,
}

impl PrivateFields {
    pub(super) fn estimated_size(&self) -> usize {
        size_of::<Self>() + self.slots.capacity() * size_of::<(Value, Value)>()
    }

    pub(super) fn visit_values(&self, visit: &mut impl FnMut(Value)) {
        for (&name, &value) in &self.slots {
            visit(name);
            visit(value);
        }
        if let Some((_, value)) = self.class_tag {
            visit(value);
        }
        if let Some(value) = self.class_hook {
            visit(value);
        }
        for value in self.class_functions.iter().filter_map(|f| f.unread) {
            visit(value);
        }
    }
}

impl ObjectSpace {
    /// Record a C class object: its `instanceof` hook, the data property at
    /// `key` as its own tag, and the names enumeration leaves out.
    pub(crate) fn mark_class_object(
        &self,
        object: Value,
        hook: Value,
        key: &PropertyKey,
        unlisted: Vec<PropertyKey>,
    ) -> Result<(), ObjError> {
        self.require_live(hook)?;
        self.vm.write(object, |o| {
            let tag = match o.get_own(key) {
                Some(Property::Data { value, .. }) => Some((key.clone(), value)),
                _ => None,
            };
            let fields = o.private_fields.get_or_insert_with(Default::default);
            fields.class_tag = tag;
            fields.class_hook = Some(hook);
            fields.class_unlisted = unlisted;
        })?;
        Ok(())
    }

    pub(crate) fn class_unlisted(
        &self,
        object: Value,
        key: &PropertyKey,
    ) -> Result<bool, ObjError> {
        Ok(self.vm.read(object, |o| {
            o.private_fields
                .as_ref()
                .is_some_and(|fields| fields.class_unlisted.contains(key))
        })?)
    }

    /// Record a static function that `object` holds at `key`.
    pub(crate) fn mark_class_function(
        &self,
        object: Value,
        key: PropertyKey,
        dont_delete: bool,
        unread: Option<Value>,
    ) -> Result<(), ObjError> {
        if let Some(getter) = unread {
            self.require_live(getter)?;
        }
        self.vm.write(object, |o| {
            let fields = o.private_fields.get_or_insert_with(Default::default);
            fields.class_functions.push(ClassFunction {
                key,
                dont_delete,
                unread,
            });
        })?;
        Ok(())
    }

    /// For a static function of a C class at `key`, the getter which stands in
    /// for it while unread.
    pub(crate) fn class_function(
        &self,
        object: Value,
        key: &PropertyKey,
    ) -> Result<Option<Option<Value>>, ObjError> {
        Ok(self.vm.read(object, |o| {
            let functions = &o.private_fields.as_ref()?.class_functions;
            functions.iter().find(|f| f.key == *key).map(|f| f.unread)
        })?)
    }

    pub(crate) fn class_hook(&self, object: Value) -> Result<Option<Value>, ObjError> {
        Ok(self
            .vm
            .read(object, |o| o.private_fields.as_ref()?.class_hook)?)
    }

    /// Private fields are own slots. An initialized undefined value is
    /// distinct from an absent slot, including during class initialization.
    pub(crate) fn private_field(
        &self,
        object: Value,
        name: Value,
    ) -> Result<Option<Value>, ObjError> {
        Ok(self.vm.read(object, |o| {
            o.private_fields.as_ref()?.slots.get(&name).copied()
        })?)
    }

    // Pinned JSObjectInlines.h checks extensibility only on definition.
    // Public integrity operations never change an existing private slot.
    pub(crate) fn put_private_field(
        &self,
        object: Value,
        name: Value,
        value: Value,
        define: bool,
    ) -> Result<(), ObjError> {
        self.require_live(name)?;
        self.require_live(value)?;
        self.vm.write(object, |o| {
            if define && !o.extensible {
                return Err(ObjError::Define(DefineError::NotExtensible));
            }
            match o
                .private_fields
                .as_mut()
                .and_then(|fields| fields.slots.get_mut(&name))
            {
                Some(_) if define => {
                    return Err(ObjError::TypeError(
                        "Cannot redefine existing private field",
                    ));
                }
                Some(slot) => *slot = value,
                None if define => {
                    o.private_fields
                        .get_or_insert_with(Default::default)
                        .slots
                        .insert(name, value);
                }
                None => return Err(ObjError::TypeError("Cannot access invalid private field")),
            }
            Ok(())
        })?
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{alive, collect, object};
    use super::*;

    #[test]
    fn private_edges_retain_names_and_values_and_release_cycles() {
        let space = ObjectSpace::new();
        let scope = space.vm().scope().unwrap();
        let owner = object(&space, &scope, None);
        let name = space.new_object(None).unwrap();
        let value = space.new_object(Some(owner)).unwrap();
        space.put_private_field(owner, name, value, true).unwrap();
        collect(&space);
        assert!(alive(&space, name) && alive(&space, value));
        assert_eq!(space.private_field(owner, name).unwrap(), Some(value));
        space.put_private_field(owner, name, owner, false).unwrap();
        collect(&space);
        assert!(alive(&space, name) && !alive(&space, value));
        drop(scope);
        collect(&space);
        assert!(!alive(&space, owner) && !alive(&space, name));
    }
}
