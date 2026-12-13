// SPDX-License-Identifier: BSD-3-Clause
//! Private storage is independent of ordinary property keys and descriptors.

use super::{DefineError, ObjError, ObjectSpace, Value};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct PrivateFields {
    slots: HashMap<Value, Value>,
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
    }
}

impl ObjectSpace {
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
