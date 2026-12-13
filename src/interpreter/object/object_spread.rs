// SPDX-License-Identifier: BSD-3-Clause
//! Object literal spread: ECMAScript `CopyDataProperties` over the supported
//! script values. The behaviour follows the specification and the pinned
//! JavaScriptCore `globalFuncCopyDataProperties`, but no WebKit text is copied,
//! so only the repository BSD-3-Clause license applies.
//!
//! The target is the fresh object literal under construction. Every copied
//! property is an own data property, so an own `__proto__` from the source does
//! not change the target's prototype. Sources are enumerated in ordinary own
//! key order (integer indices, strings, symbols), non-enumerable properties are
//! skipped, and each value is read only when its key is reached.

use super::*;
use std::sync::Arc;

fn unsupported(site: Site<'_>) -> Error {
    Error::Unsupported {
        offset: site.offset,
        opcode: "op_call",
    }
}

impl Runtime<'_> {
    /// `CopyDataProperties(target, source)`, without an exclusion list.
    pub(crate) fn copy_data_properties(
        &self,
        target: &R,
        source: &R,
        site: Site<'_>,
    ) -> Result<(), Error> {
        let R::Object(target) = target else {
            return Err(Error::Property);
        };
        match source {
            R::Scalar(word) if word.is_undefined_or_null() => Ok(()),
            R::String(text) => self.copy_string_properties(target, text),
            R::Rope(_) => {
                let units = source.try_string_units(crate::interpreter::HOST_STRING_LIMIT)?;
                self.copy_string_properties(target, &units)
            }
            R::Object(object) => {
                // A typed array's indexed elements are virtual own properties.
                if let Some(length) = object.typed_array_length() {
                    for index in 0..length {
                        target.put(
                            PropertyKey::from(index.to_string()),
                            object.typed_array_element(index)?,
                            true,
                            true,
                        )?;
                    }
                }
                self.realm()
                    .space
                    .copy_data_properties(target.0.id, object.0.id)
                    .map(|_| ())
                    .map_err(|error| self.fail(error, site))
            }
            R::Scalar(_) | R::BigInt(_) | R::Symbol(_) => Ok(()),
            R::RegExp { .. } => Err(unsupported(site)),
        }
    }

    fn copy_string_properties(&self, target: &ObjectRef, units: &[u16]) -> Result<(), Error> {
        for (index, unit) in units.iter().enumerate() {
            target.put(
                PropertyKey::from(index.to_string()),
                R::String(Arc::from([*unit])),
                true,
                true,
            )?;
        }
        Ok(())
    }
}
