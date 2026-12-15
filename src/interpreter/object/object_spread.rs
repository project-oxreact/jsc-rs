// SPDX-License-Identifier: BSD-3-Clause
//! Object literal spread: the key snapshot and per-key enumerable check for
//! ECMAScript `CopyDataProperties`. The value read is emitted as ordinary
//! bytecode, so a script getter resumes in its own VM frame and can mutate the
//! source or throw before the next key is considered.
//!
//! The behaviour follows the specification and the pinned JavaScriptCore
//! `globalFuncCopyDataProperties`, but no WebKit text is copied, so only the
//! repository BSD-3-Clause license applies.

use super::*;

fn unsupported(site: Site<'_>) -> Error {
    Error::Unsupported {
        offset: site.offset,
        opcode: "op_call",
    }
}

impl Runtime<'_> {
    /// Snapshot the source's own property names in `CopyDataProperties` order.
    /// Integer keys come first, then strings, then script-visible symbols.
    pub(crate) fn object_spread_keys(&self, source: &R, site: Site<'_>) -> Result<R, Error> {
        let mut keys = Vec::new();
        match source {
            R::Scalar(word) if word.is_undefined_or_null() => {}
            R::String(text) => {
                for index in 0..text.len() {
                    keys.push(R::text(&index.to_string()));
                }
            }
            R::Rope(_) => {
                let units = source.try_string_units(crate::interpreter::HOST_STRING_LIMIT)?;
                for index in 0..units.len() {
                    keys.push(R::text(&index.to_string()));
                }
            }
            R::Object(object) => {
                // A typed array's indexed elements are virtual own properties.
                if let Some(length) = object.typed_array_length() {
                    for index in 0..length {
                        keys.push(R::text(&index.to_string()));
                    }
                }
                let realm = self.realm();
                for key in
                    realm.script_keys(realm.space.own_keys(object.0.id).map_err(|_| Error::Heap)?)
                {
                    keys.push(match key {
                        PropertyKey::String(units) => R::String(units.into()),
                        PropertyKey::Symbol(id) => realm.symbol_value(id)?.ok_or(Error::Heap)?,
                    });
                }
            }
            R::Scalar(_) | R::BigInt(_) | R::Symbol(_) => {}
            R::RegExp { .. } => return Err(unsupported(site)),
        }
        self.array(keys)
    }

    /// Whether the snapshot key is still an enumerable own property when its
    /// turn arrives. Typed array indices are always enumerable while in range;
    /// the current view length is read again here, so a target setter that
    /// detaches the source or shrinks its resizable buffer skips later indices,
    /// while named and symbol keys remain ordinary own properties. Object
    /// spread and `Object.values`/`Object.entries` share this check.
    pub(crate) fn object_key_allowed(
        &self,
        source: &R,
        key: &R,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let key = key.key().map_err(|_| unsupported(site))?;
        let allowed = match source {
            R::String(_) | R::Rope(_) => true,
            R::Object(object) => {
                if let (Some(length), Some(index)) =
                    (object.typed_array_length(), key.array_index())
                {
                    u64::from(index) < length
                } else if object
                    .embedding_class_target()
                    .map(|target| self.realm().space.class_function(target.0.id, &key))
                    .transpose()
                    .map_err(|_| Error::Heap)?
                    .flatten()
                    .is_some_and(|function| !function.enumerable)
                {
                    // Asking for its descriptor would read the function.
                    false
                } else {
                    self.realm()
                        .space
                        .get_own_property(object.0.id, &key)
                        // An uninitialized namespace export throws here.
                        .map_err(|error| super::define_property::fail(self, error, site))?
                        .is_some_and(|property| property.enumerable())
                }
            }
            _ => false,
        };
        Ok(Word::from_bool(allowed).into())
    }
}
