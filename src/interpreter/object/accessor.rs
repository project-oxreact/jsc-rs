// SPDX-License-Identifier: BSD-3-Clause
//! ObjectSpace selects the first descriptor on the chain. Script bodies
//! run after lookup has released its heap borrows, in a normal VM frame.

use super::*;
use crate::property::Descriptor;

/// What the reference says of a static function without a callback.
pub(crate) const NULL_CALLBACK: &str =
    "Static function property defined with NULL callAsFunction callback.";

/// The holder, name and value of a class name a script has described.
pub(in crate::interpreter) type Replayed = (Value, PropertyKey, R);

impl Realm {
    // Both script accessors and VM builtins resume in the interpreter
    // after ObjectSpace has released all its heap borrows.
    pub(super) fn vm_function(&self, proto: Value) -> Result<Value, ObjError> {
        let cb = self.accessor_callback.get_or_init(|| {
            Rc::new(|_, call| {
                Err(ObjError::ScriptAccessor {
                    callee: call.callee,
                    receiver: call.this,
                    argument: call.args.first().copied(),
                })
            })
        });
        self.space
            .new_function_with_proto(Some(proto), Rc::clone(cb), vec![])
    }

    pub(super) fn accessor_function(self: &Rc<Self>, length: u32) -> Result<R, Error> {
        self.collect()?;
        let proto = self.prototypes()?.object;
        let id = self.vm_function(proto).map_err(|_| Error::Heap)?;
        let function = self.load(id)?;
        self.define_data(
            &function,
            R::text("length"),
            Word::from_u32(length).into(),
            crate::interpreter::FUNCTION_INFO_ATTRIBUTES,
            0,
        )?;
        Ok(function)
    }

    /// What the getter a script put in place of a class's static function
    /// answers, for a host operation which needs the value. The first request
    /// suspends the operation, which the VM runs again once the script has
    /// returned. `None` when `holder` has no such getter at `key`.
    pub(super) fn class_current(
        self: &Rc<Self>,
        holder: Value,
        key: &PropertyKey,
    ) -> Result<Option<R>, Error> {
        let mut replayed = self.class_replay.borrow_mut();
        if let Some(at) = replayed
            .iter()
            .position(|(object, name, _)| *object == holder && name == key)
        {
            return Ok(Some(replayed.remove(at).2));
        }
        drop(replayed);
        if self
            .space
            .class_missing(holder, key)
            .map_err(|_| Error::Heap)?
        {
            self.refuse("ReferenceError", NULL_CALLBACK);
            return Err(Error::Property);
        }
        let Some(getter) = self
            .space
            .class_getter(holder, key)
            .map_err(|_| Error::Heap)?
        else {
            return Ok(None);
        };
        let call = ObjError::ScriptAccessor {
            callee: getter,
            receiver: self.space.class_view(holder).map_err(|_| Error::Heap)?,
            argument: None,
        };
        let Error::Accessor(mut call) = self.accessor_call(call, true) else {
            return Err(Error::Heap);
        };
        call.replay = Some((holder, key.clone()));
        Err(Error::Accessor(call))
    }

    pub(super) fn accessor_call(self: &Rc<Self>, error: ObjError, reflect: bool) -> Error {
        let ObjError::ScriptAccessor {
            callee,
            receiver,
            argument,
        } = error
        else {
            unreachable!()
        };
        let (Ok(function), Ok(receiver), Ok(argument)) = (
            self.root(callee),
            self.load(receiver),
            argument.map(|id| self.load(id)).transpose(),
        ) else {
            return Error::Heap;
        };
        Error::Accessor(Box::new(crate::interpreter::AccessorCall {
            function,
            receiver,
            argument,
            reflect,
            proxy: None,
            replay: None,
        }))
    }

    pub(in crate::interpreter) fn define_accessor(
        self: &Rc<Self>,
        base: R,
        key: R,
        function: R,
        setter: bool,
        enumerable: bool,
        offset: usize,
    ) -> Result<(), Error> {
        let owner = base.object()?.identity();
        let accessor = function.object()?.identity();
        let property = key.key()?;
        let mut name = R::text(if setter { "set " } else { "get " });
        match &property {
            PropertyKey::String(units) => {
                name = name.concat(&R::String(units.as_slice().into()))?
            }
            PropertyKey::Symbol(_) => {
                if let R::Symbol(symbol) = key
                    && let Some(text) = symbol.symbol_description_string()
                {
                    name = name
                        .concat(&R::text("["))?
                        .concat(&text)?
                        .concat(&R::text("]"))?;
                }
            }
        }
        self.define_data(
            &function,
            R::text("name"),
            name,
            crate::interpreter::FUNCTION_INFO_ATTRIBUTES,
            offset,
        )?;
        // An absent half preserves an existing accessor but defaults to
        // undefined when replacing data. Only literal accessors enumerate.
        let descriptor = Descriptor::accessor(
            (!setter).then_some(accessor),
            setter.then_some(accessor),
            Some(enumerable),
            Some(true),
        );
        self.space
            .define_own_property(owner, &property, &descriptor)
            .map_err(|error| {
                define_property::fail(&Runtime::new(self), error, Site { offset, text: &[] })
            })
    }
}
