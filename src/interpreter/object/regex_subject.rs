// SPDX-License-Identifier: BSD-3-Clause
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in the
// repository's LICENSE file.

//! The string a `RegExp` match reads, and the strings it yields.
//!
//! [`HOST_STRING_LIMIT`] bounds what the host copies into one flat buffer. It
//! does not bound a script's strings, so a longer rope is searched through its
//! leaves, and a longer piece of it stays a rope.

use super::{Error, HOST_STRING_LIMIT, R, StoredString};
use crate::rope::Rope;
use crate::yarr::{Input, MAX_SEGMENTED_LENGTH, Segments};
use std::sync::Arc;

#[derive(Clone)]
pub(crate) enum Subject {
    Flat(Arc<[u16]>),
    /// Longer than [`HOST_STRING_LIMIT`].
    Long(Rope),
}

impl Default for Subject {
    fn default() -> Self {
        Self::Flat(Arc::default())
    }
}

impl From<Arc<[u16]>> for Subject {
    fn from(units: Arc<[u16]>) -> Self {
        Self::Flat(units)
    }
}

impl Subject {
    /// Every match result can share this immutable string, even when a script
    /// retains earlier ones.
    pub(crate) fn new(value: &R) -> Result<Self, Error> {
        match value {
            // A flat string already exists whatever its length.
            R::String(text) if text.len() <= MAX_SEGMENTED_LENGTH => Ok(Self::Flat(text.clone())),
            R::Rope(rope) if rope.len() > HOST_STRING_LIMIT => {
                if rope.len() > MAX_SEGMENTED_LENGTH {
                    return Err(Error::StringLimit);
                }
                Ok(Self::Long(rope.clone()))
            }
            _ => Ok(Self::Flat(
                value
                    .try_string_units(HOST_STRING_LIMIT)?
                    .into_owned()
                    .into(),
            )),
        }
    }

    pub(crate) fn len(&self) -> usize {
        match self {
            Self::Flat(units) => units.len(),
            Self::Long(rope) => rope.len(),
        }
    }

    /// Run `search` over this string without flattening it.
    pub(crate) fn with_input<T>(&self, search: impl FnOnce(Input<'_>) -> T) -> Result<T, Error> {
        match self {
            Self::Flat(units) => Ok(search(Input::Flat(units))),
            Self::Long(rope) => {
                let segments = Segments::new(rope.chunks()).ok_or(Error::StringLimit)?;
                Ok(search(Input::Segmented(&segments)))
            }
        }
    }

    /// The string itself.
    pub(crate) fn value(&self) -> R {
        match self {
            Self::Flat(units) => R::String(units.clone()),
            Self::Long(rope) => R::Rope(rope.clone()),
        }
    }

    /// The code units `start..end`: flat up to the cap, a rope beyond it.
    pub(crate) fn slice(&self, start: usize, end: usize) -> Result<R, Error> {
        let length = end.checked_sub(start).ok_or(Error::Heap)?;
        Ok(match self {
            Self::Flat(units) if length <= HOST_STRING_LIMIT => {
                R::String(units.get(start..end).ok_or(Error::Heap)?.into())
            }
            Self::Flat(units) => {
                R::Rope(Rope::from_shared_slice(units.clone(), start, end).ok_or(Error::Heap)?)
            }
            Self::Long(rope) => {
                let piece = rope.slice(start, end).ok_or(Error::Heap)?;
                if length <= HOST_STRING_LIMIT {
                    R::String(
                        piece
                            .flatten(HOST_STRING_LIMIT)
                            .map_err(|_| Error::Heap)?
                            .into(),
                    )
                } else {
                    R::Rope(piece)
                }
            }
        })
    }

    pub(super) fn stored(&self, start: usize, end: usize) -> Result<StoredString, Error> {
        Ok(match self.slice(start, end)? {
            R::Rope(rope) => StoredString::Rope(rope),
            R::String(units) => StoredString::Flat(units),
            _ => return Err(Error::Heap),
        })
    }
}
