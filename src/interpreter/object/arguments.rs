// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause. Adapted from WebKit
// Source/JavaScriptCore/runtime/DirectArguments.cpp (createByCopying,
// unmapArgument) and ClonedArguments.cpp. See ../WEBKIT-LICENSES.

use super::*;
use crate::property::Descriptor;
use std::rc::Weak;

// The activation alone owns the mapping. A heap object may outlive its
// call, and a detached parameter can itself refer to that same object.
// A weak lookup by heap identity handles aliases without creating cycles.
pub(super) enum Kind {
    Cloned,
    Direct(Weak<Mapping>),
}

pub(super) struct Mapping {
    formals: usize,
    supplied: usize,
    detached: RefCell<HashMap<u32, R>>,
}

#[derive(Default)]
pub(in crate::interpreter) struct CallArguments {
    pub(in crate::interpreter) actual: usize,
    formals: usize,
    mapping: Option<Rc<Mapping>>,
}

impl CallArguments {
    pub(in crate::interpreter) fn visit_detached(&self, visit: impl FnMut(&R)) {
        if let Some(mapping) = &self.mapping {
            mapping.detached.borrow().values().for_each(visit);
        }
    }

    pub(in crate::interpreter) fn new(actual: usize, formals: usize) -> Self {
        Self {
            actual,
            formals,
            mapping: None,
        }
    }

    pub(in crate::interpreter) fn create(
        &mut self,
        realm: &Rc<Realm>,
        values: impl Iterator<Item = R>,
        direct: bool,
    ) -> Result<R, Error> {
        let length = u32::try_from(self.actual).map_err(|_| Error::StackOverflow)?;
        let value = realm.create(None)?;
        let object = value.object()?;
        for (i, arg) in values.enumerate() {
            object.put(i.to_string().into(), arg, true, true)?;
        }
        // Ordinary property, independently writable and non-enumerable.
        let desc = Descriptor::data(
            Some(Value::Scalar(Word::from_u32(length))),
            Some(true),
            Some(false),
            Some(true),
        );
        realm
            .space
            .define_own_property(object.identity(), &"length".into(), &desc)
            .map_err(|_| Error::Heap)?;
        // Install a real non-enumerable descriptor so inherited access,
        // Object.assign, integrity operations and own-key checks agree.
        // Sloppy callee would expose a function value, which the direct
        // call VM cannot represent. Reject that operation through aliases too.
        const RESTRICTED: &str =
            "'arguments', 'callee', and 'caller' cannot be accessed in this context.";
        let accessor = realm
            .space
            .new_function(
                Rc::new(move |_, _| {
                    Err(if direct {
                        ObjError::NotCallable
                    } else {
                        ObjError::TypeError(RESTRICTED)
                    })
                }),
                vec![],
            )
            .map_err(|_| Error::Heap)?;
        let callee =
            Descriptor::accessor(Some(accessor), Some(accessor), Some(false), Some(direct));
        realm
            .space
            .define_own_property(object.identity(), &"callee".into(), &callee)
            .map_err(|_| Error::Heap)?;
        // The arguments object has its own %Array.prototype.values%,
        // independent of later replacements on Array.prototype.
        let iterator = realm
            .well_known_key(WellKnown::Iterator)
            .map_err(|_| Error::Heap)?;
        let values = realm.prototypes()?.array_values;
        realm
            .space
            .define_own_property(
                object.identity(),
                &iterator,
                &Descriptor::data(Some(values), Some(true), Some(false), Some(true)),
            )
            .map_err(|_| Error::Heap)?;
        let kind = if direct {
            let mapping = Rc::new(Mapping {
                formals: self.formals,
                supplied: self.actual.min(self.formals),
                detached: RefCell::default(),
            });
            let weak = Rc::downgrade(&mapping);
            self.mapping = Some(mapping);
            Kind::Direct(weak)
        } else {
            Kind::Cloned
        };
        realm.arguments.borrow_mut().insert(object.identity(), kind);
        Ok(value)
    }
}

impl ObjectRef {
    // Resolve through the private object's identity rather than the caller.
    // A nested function may have its own independent mapping at the same time.
    fn mapping(&self, index: u32) -> Option<Rc<Mapping>> {
        match self.0.realm.arguments.borrow().get(&self.identity()) {
            Some(Kind::Direct(weak)) => weak.upgrade().filter(|m| (index as usize) < m.formals),
            _ => None,
        }
    }

    pub(in crate::interpreter) fn load_argument(&self, index: u32) -> Result<R, Error> {
        let m = self.mapping(index).ok_or(Error::Property)?;
        if let Some(value) = m.detached.borrow().get(&index) {
            return Ok(value.clone());
        }
        if index as usize >= m.supplied {
            return Ok(Word::UNDEFINED.into());
        }
        self.own_data(&index.to_string().into())
    }

    pub(in crate::interpreter) fn store_argument(&self, index: u32, value: R) -> Result<(), Error> {
        let m = self.mapping(index).ok_or(Error::Property)?;
        if index as usize >= m.supplied || m.detached.borrow().contains_key(&index) {
            m.detached.borrow_mut().insert(index, value);
            return Ok(());
        }
        let key = index.to_string().into();
        // Object.freeze leaves the last mapped value in the property. Only
        // the first subsequent formal write needs separate storage.
        let property = self
            .0
            .realm
            .space
            .get_own_property(self.identity(), &key)
            .map_err(|_| Error::Heap)?
            .ok_or(Error::Property)?;
        if property.writable() == Some(false) {
            m.detached.borrow_mut().insert(index, value);
            return Ok(());
        }
        self.put(key, value, false, true)
    }

    // Only a successful deletion severs aliasing. Recreating an index later
    // must not reconnect it, even through a different heap root.
    pub(super) fn before_argument_delete(&self, key: &PropertyKey) -> Result<(), Error> {
        if key
            .as_string()
            .is_some_and(|name| name.iter().copied().eq("callee".encode_utf16()))
            && matches!(
                self.0.realm.arguments.borrow().get(&self.identity()),
                Some(Kind::Direct(_))
            )
        {
            return Err(Error::Unsupported {
                offset: 0,
                opcode: "arguments.callee",
            });
        }
        if let Some(index) = key.array_index()
            && let Some(m) = self.mapping(index)
            && (index as usize) < m.supplied
            && !m.detached.borrow().contains_key(&index)
        {
            let property = self
                .0
                .realm
                .space
                .get_own_property(self.identity(), key)
                .map_err(|_| Error::Heap)?
                .ok_or(Error::Property)?;
            if property.configurable() {
                let value = self
                    .0
                    .realm
                    .load(*property.value().ok_or(Error::Property)?)?;
                m.detached.borrow_mut().insert(index, value);
            }
        }
        Ok(())
    }

    pub(super) fn is_arguments(&self) -> bool {
        self.0
            .realm
            .arguments
            .borrow()
            .contains_key(&self.identity())
    }

    // Intrinsic arguments iteration uses a live length like array iteration.
    // The VM cursor is u32. Reject lengths requiring wider indices or
    // user-defined coercions instead of silently truncating the iteration.
    pub(super) fn arguments_length(&self, offset: usize) -> Result<u32, Error> {
        let value = self.get(&"length".encode_utf16().collect::<Vec<_>>())?;
        let length = value.try_to_number()?.trunc();
        if matches!(value, R::Object(_)) || length > u32::MAX as f64 {
            return Err(Error::Unsupported {
                offset,
                opcode: "arguments iterator length",
            });
        }
        Ok(length as u32)
    }
}
