// SPDX-License-Identifier: BSD-3-Clause
//! `Object.assign` target validation and ordered writes. The compiler emits
//! the source-key loops as bytecode, so source getters and target setters run
//! in ordinary VM frames. This module supplies the two host steps those loops
//! need; the write reuses `ObjectSpace::assign_key`, which carries
//! JavaScriptCore's refusal messages and invokes inherited setters with the
//! target as receiver.
//!
//! The behaviour follows `objectConstructorAssign` in the pinned
//! `Source/JavaScriptCore/runtime/ObjectConstructor.cpp`, but no WebKit text is
//! copied, so only the repository BSD-3-Clause license applies. Number,
//! Boolean, String and Symbol primitive targets use the existing wrapper
//! objects; BigInt and other primitive targets remain unsupported.

use super::*;

impl Runtime<'_> {
    /// Validate the target before any source is processed and return it as the
    /// write receiver. Nullish targets throw, Number, Boolean, String and
    /// Symbol primitives are boxed with the existing wrapper objects, and
    /// other primitive or typed targets remain unsupported.
    pub(crate) fn object_assign_prepare(&self, target: &R, site: Site<'_>) -> Result<R, Error> {
        let R::Object(object) = target else {
            match target {
                R::Scalar(word) if word.is_undefined_or_null() => {
                    return Err(self.throw_type_error(
                        "Object.assign requires that input parameter not be null or undefined",
                        site,
                    ));
                }
                R::Scalar(word) if word.is_number() || word.is_boolean() => {
                    return self.box_primitive(*word);
                }
                R::String(_) | R::Rope(_) => return self.box_string(target, site.offset),
                R::Symbol(symbol) => return symbol.to_wrapper(),
                _ => return Err(self.unsupported(site)),
            }
        };
        if object.is_typed() {
            return Err(self.unsupported(site));
        }
        Ok(target.clone())
    }

    /// One `Object.assign` write: `Set(target, key, value, true)` through the
    /// same path as a strict assignment, including inherited and own accessors.
    /// A script setter becomes an accessor suspension with the target as its
    /// receiver; the setter's return value is discarded by the VM.
    pub(crate) fn object_assign_write(
        &self,
        target: &R,
        key: &R,
        value: &R,
        site: Site<'_>,
    ) -> Result<(), Error> {
        let R::Object(object) = target else {
            return Err(Error::Property);
        };
        let key = key.key().map_err(|_| self.unsupported(site))?;
        let value = self.realm.store(value.clone())?;
        if object
            .set_past_string_characters(&key, value, true)?
            .is_some()
        {
            return Ok(());
        }
        match self.realm.space.assign_key(object.0.id, &key, value) {
            Ok(()) => Ok(()),
            Err(error @ ObjError::ScriptAccessor { .. }) => {
                Err(self.realm.accessor_call(error, true))
            }
            Err(error) => Err(self.fail(error, site)),
        }
    }
}
