// SPDX-License-Identifier: BSD-3-Clause
//! The restricted `caller` and `arguments` properties, and `%ThrowTypeError%`.
//! Follows `FunctionPrototype.cpp` and `JSGlobalObject.cpp`.

use super::*;
use crate::property::Descriptor;

const RESTRICTED: &str = "'arguments', 'callee', and 'caller' cannot be accessed in this context.";

impl Realm {
    // An accessor which resumes in the VM, so the receiver check can consult
    // realm tables and throw this global's TypeError.
    fn restricted_function(
        self: &Rc<Self>,
        function_prototype: Value,
        name: &str,
        length: u32,
        function: CollectionFunction,
    ) -> Result<Value, ObjError> {
        let id = self.vm_function(function_prototype)?;
        self.register_owner(id);
        self.register_builtin(id, name, length, CollectionKind::Map, function)
    }

    /// Define the `Function.prototype` accessors and return the one frozen
    /// thrower that every unmapped arguments object of this global shares.
    pub(super) fn install_restricted_properties(
        self: &Rc<Self>,
        function_prototype: Value,
    ) -> Result<Value, ObjError> {
        for (key, getter_name, setter_name) in [
            ("arguments", "get arguments", "set arguments"),
            ("caller", "get caller", "set caller"),
        ] {
            let access = |setter| CollectionFunction::FunctionReflection { key, setter };
            let getter =
                self.restricted_function(function_prototype, getter_name, 0, access(false))?;
            let setter =
                self.restricted_function(function_prototype, setter_name, 1, access(true))?;
            self.space.define_own_property(
                function_prototype,
                &key.into(),
                &Descriptor::accessor(Some(getter), Some(setter), Some(false), Some(true)),
            )?;
        }
        let thrower = self.restricted_function(
            function_prototype,
            "",
            0,
            CollectionFunction::ThrowTypeError,
        )?;
        for key in ["length", "name"] {
            self.space.define_own_property(
                thrower,
                &key.into(),
                &Descriptor::Generic {
                    enumerable: None,
                    configurable: Some(false),
                },
            )?;
        }
        self.space.prevent_extensions(thrower)?;
        Ok(thrower)
    }
}

impl Runtime<'_> {
    pub(super) fn throw_restricted(&self, site: Site<'_>) -> Error {
        self.throw_type_error(RESTRICTED, site)
    }

    /// Only a sloppy ordinary script function has these legacy properties.
    /// The setters accept this receiver and do nothing. Only the caller
    /// getter needs the stack walk. Arguments materialization is separate.
    pub(super) fn function_reflection(
        &self,
        receiver: &R,
        key: &str,
        setter: bool,
        site: Site<'_>,
        caller: impl FnOnce() -> Result<R, Error>,
    ) -> Result<R, Error> {
        let legacy = matches!(receiver, R::Object(function)
            if function.callback_info().is_some_and(|info| info.legacy_reflection));
        if !legacy {
            return Err(self.throw_restricted(site));
        }
        if setter {
            return Ok(Word::UNDEFINED.into());
        }
        if key == "caller" {
            return caller();
        }
        Err(Error::Unsupported {
            offset: site.offset,
            opcode: "function property",
        })
    }
}
