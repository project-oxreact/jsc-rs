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
//! Boolean, String, Symbol and BigInt primitive targets use the existing
//! wrapper objects; other primitive targets remain unsupported. A typed
//! array target takes the strict integer-indexed path for canonical numeric
//! keys, which converts the value even for an out-of-bounds index and leaves
//! invalid indices as no own property. A `DataView` or `ArrayBuffer` target is
//! an ordinary object for expandos while its inherited layout accessors stay
//! read-only. A proxy target is not checked for revocation until its first
//! write, after that source key has been read, so a revoked target reports the
//! `TypeError` at the point the native algorithm reports it. Named and symbol
//! keys use the ordinary write path.

use super::wasm::gc_object;
use super::*;

impl Runtime<'_> {
    /// Validate the target before any source is processed and return it as the
    /// write receiver. Nullish targets throw, Number, Boolean, String, Symbol
    /// and BigInt primitives are boxed with the existing wrapper objects, typed
    /// arrays write their virtual elements, and typed objects such as a
    /// `DataView` or `ArrayBuffer` accept their own expandos while keeping
    /// their read-only layout accessors.
    pub(crate) fn object_assign_prepare(&self, target: &R, site: Site<'_>) -> Result<R, Error> {
        let R::Object(_) = target else {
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
                R::BigInt(value) => return self.box_bigint(value),
                _ => return Err(self.unsupported(site)),
            }
        };
        Ok(target.clone())
    }

    /// One `Object.assign` write: `Set(target, key, value, true)` through the
    /// same path as a strict assignment, including inherited and own accessors.
    /// A script setter becomes an accessor suspension with the target as its
    /// receiver; the setter's return value is discarded by the VM.
    ///
    /// A typed array handles canonical numeric keys itself. Its element
    /// conversion runs first, so a BigInt element rejects a Number and a Number
    /// element rejects a BigInt even when the index is out of bounds, and an
    /// invalid index then writes nothing. Named and symbol keys fall through to
    /// the ordinary store, where the read-only accessors keep their errors.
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
        self.object_assign_write_key(object, &key, value, site)
    }

    /// One `Object.assign` write with the key already converted to a property
    /// key. Shared by the lowered write and the host fallback. A proxy target
    /// runs its `set` trap and checks revocation here, through a VM suspendable
    /// host path.
    pub(crate) fn object_assign_write_key(
        &self,
        target: &ObjectRef,
        key: &PropertyKey,
        value: &R,
        site: Site<'_>,
    ) -> Result<(), Error> {
        if target.is_proxy() {
            // A live proxy runs its `set` trap. A revoked one throws the
            // revocation `TypeError` here, as its first write is also the
            // first operation the target sees after the source key is read.
            return target.proxy_set_reflect(key.clone(), value.clone(), true);
        }
        if target.is_wasm_gc() {
            return Err(self.throw_type_error(gc_object::SET, site));
        }
        if target.typed_put(key, value, true)? {
            return Ok(());
        }
        let value = self.realm.store(value.clone())?;
        if target
            .set_past_string_characters(key, value, true)?
            .is_some()
        {
            return Ok(());
        }
        match self.realm.space.assign_key(target.0.id, key, value) {
            Ok(()) => Ok(()),
            Err(error @ ObjError::ScriptAccessor { .. }) => {
                Err(self.realm.accessor_call(error, true))
            }
            Err(error) => Err(self.fail(error, site)),
        }
    }
}
