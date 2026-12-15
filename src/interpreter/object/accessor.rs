// SPDX-License-Identifier: BSD-3-Clause
//! ObjectSpace selects the first descriptor on the chain. Script bodies
//! run after lookup has released its heap borrows, in a normal VM frame.

use super::*;
use crate::property::Descriptor;

impl Realm {
    // Both script accessors and VM builtins resume in the interpreter
    // after ObjectSpace has released all its heap borrows.
    pub(super) fn vm_function(&self, proto: Value) -> Result<Value, ObjError> {
        thread_local! {
            static ACCESSOR_CB: crate::objects::Callback = Rc::new(|_, call| {
                Err(ObjError::ScriptAccessor {
                    callee: call.callee,
                    receiver: call.this,
                    argument: call.args.first().copied(),
                })
            });
        }
        let cb = ACCESSOR_CB.with(Rc::clone);
        self.space.new_function_with_proto(Some(proto), cb, vec![])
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
