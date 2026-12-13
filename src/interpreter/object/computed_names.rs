// SPDX-License-Identifier: BSD-3-Clause
//! The names that functions take from a computed property key.
//!
//! `{[key]() {}}`, `{[key]: function () {}}` and the like name the function
//! after the key when the object is built, as `SetFunctionName` does, so the
//! `name` property is that of the key. The function has no name of its own, and
//! `Function.prototype.bind` does not read the property of a function whose
//! name is still the one `SetFunctionName` gave it: it uses the name the
//! function was made with (`JSFunction::canAssumeNameAndLengthAreOriginal` and
//! `originalName` in runtime/JSFunction.cpp, and `functionProtoFuncBind` in
//! runtime/FunctionPrototype.cpp at the pinned revision). That name is empty
//! for a method, a function expression or a class, and `get ` or `set ` for an
//! accessor. A name that a script has redefined since is read as usual.

use super::{Error, R, Realm, Runtime};

impl Realm {
    /// The name `SetFunctionName` gives a function for the property key `key`:
    /// the key for a string or a number, `[description]` for a symbol, and the
    /// empty string for a symbol without a description.
    pub(in crate::interpreter) fn function_name_for_key(key: &R) -> Result<R, Error> {
        match key {
            R::Symbol(symbol) => Ok(match symbol.symbol_description_string() {
                Some(description) => R::text("[").concat(&description)?.concat(&R::text("]"))?,
                None => R::text(""),
            }),
            key => Ok(key.to_js_string()),
        }
    }

    /// Records that the name of `function` came from the computed key `key`
    /// behind `prefix` (`get `, `set ` or nothing), after it was set.
    pub(in crate::interpreter) fn note_computed_name(
        &self,
        function: &R,
        key: &R,
        prefix: &R,
    ) -> Result<(), Error> {
        let id = function.object()?.identity();
        let set = prefix.concat(&Self::function_name_for_key(key)?)?;
        self.computed_names
            .borrow_mut()
            .insert(id, (set, prefix.clone()));
        Ok(())
    }

    /// The name `bind` takes from `target` when the `name` it read is `read`.
    pub(in crate::interpreter) fn bound_target_name(&self, target: &R, read: &R) -> R {
        let (Ok(object), R::String(units)) = (target.object(), read) else {
            return read.clone();
        };
        match self.computed_names.borrow().get(&object.identity()) {
            Some((R::String(set), original)) if set == units => original.clone(),
            _ => read.clone(),
        }
    }
}

impl Runtime<'_> {
    /// The host call that follows the naming of a function from a computed
    /// key: `args` are the function, the key and the prefix of its name.
    pub(crate) fn note_computed_name(&self, args: &[R]) -> Result<(), Error> {
        let [function, key, prefix] = args else {
            return Err(Error::Heap);
        };
        self.realm().note_computed_name(function, key, prefix)
    }
}
