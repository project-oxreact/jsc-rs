// SPDX-License-Identifier: BSD-3-Clause
//! Operations over heap-backed arrays. Elements reference cells via handles.
use super::*;
use std::collections::{BTreeMap, BTreeSet, HashSet};

// `join` walks the whole captured length, so cap both the number of visited
// indices and the flat UTF-16 output. Sparse structural methods inspect only
// present indices.
const MAX_JOIN_ELEMENTS: u32 = 1 << 20;
const MAX_JOIN_UNITS: usize = 1 << 24;

fn index_key(index: u32) -> PropertyKey {
    PropertyKey::from(index.to_string())
}

fn length_key() -> PropertyKey {
    PropertyKey::from("length")
}

impl ObjectRef {
    fn has_array_storage(&self) -> bool {
        self.0
            .realm
            .space
            .array_length(self.0.id)
            .ok()
            .flatten()
            .is_some()
    }

    fn array_length(&self) -> Result<u32, Error> {
        self.0
            .realm
            .space
            .array_length(self.0.id)
            .map_err(|_| Error::Property)?
            .ok_or(Error::Property)
    }

    fn array_get(&self, index: u32) -> Result<R, Error> {
        let value = self
            .0
            .realm
            .space
            .get(self.0.id, &index_key(index), self.0.id)
            .map_err(|_| Error::Property)?;
        self.0.realm.load(value)
    }

    fn array_put(&self, index: u32, value: R) -> Result<(), Error> {
        self.put(index_key(index), value, false)
    }

    fn array_delete(&self, index: u32) -> Result<(), Error> {
        let deleted = self
            .0
            .realm
            .space
            .delete(self.0.id, &index_key(index))
            .map_err(|_| Error::Property)?;
        if deleted {
            Ok(())
        } else {
            Err(Error::Property)
        }
    }

    fn array_set_length(&self, length: u32) -> Result<(), Error> {
        self.put(length_key(), Word::from_u32(length).into(), false)
    }

    fn array_indices(&self) -> Result<Vec<u32>, Error> {
        let keys = self
            .0
            .realm
            .space
            .own_keys(self.0.id)
            .map_err(|_| Error::Property)?;
        Ok(keys
            .into_iter()
            .filter_map(|key| key.array_index())
            .collect())
    }

    fn array_join_with(
        &self,
        separator: &[u16],
        visited: &mut HashSet<Value>,
        remaining: &mut u32,
    ) -> Result<R, Error> {
        if visited.len() >= 64 {
            return Err(Error::StackOverflow);
        }
        if !visited.insert(self.0.id) {
            return Err(Error::StackOverflow);
        }
        let length = self.array_length()?;
        *remaining = remaining.checked_sub(length).ok_or(Error::StringLimit)?;
        let comma = [u16::from(b',')];
        let mut output = Vec::new();
        for index in 0..length {
            if index != 0 {
                output.extend_from_slice(separator);
            }
            let value = self.array_get(index)?;
            let text = match &value {
                R::Object(object) if object.has_array_storage() => {
                    object.array_join_with(&comma, visited, remaining)?
                }
                _ if value.as_scalar().is_some_and(Word::is_undefined_or_null) => R::text(""),
                _ => value.to_js_string(),
            };
            if let Some(units) = text.as_utf16() {
                output.extend_from_slice(units);
            }
            if output.len() > MAX_JOIN_UNITS {
                return Err(Error::StringLimit);
            }
        }
        visited.remove(&self.0.id);
        Ok(R::String(Arc::from(output)))
    }
}

impl R {
    pub(crate) fn is_array(&self) -> bool {
        matches!(self, R::Object(object) if object.has_array_storage())
    }

    pub(crate) fn array_push(&self, args: &[R]) -> Result<R, Error> {
        let array = self.object()?;
        let length = array.array_length()?;
        let count = u32::try_from(args.len()).map_err(|_| Error::Property)?;
        let new_length = length.checked_add(count).ok_or(Error::Property)?;
        for (offset, value) in args.iter().enumerate() {
            let index = length + offset as u32;
            array.array_put(index, value.clone())?;
        }
        array.array_set_length(new_length)?;
        Ok(Word::from_u32(new_length).into())
    }

    pub(crate) fn array_pop(&self) -> Result<R, Error> {
        let array = self.object()?;
        let length = array.array_length()?;
        if length == 0 {
            array.array_set_length(0)?;
            return Ok(Word::UNDEFINED.into());
        }
        let index = length - 1;
        let value = array.array_get(index)?;
        array.array_delete(index)?;
        array.array_set_length(index)?;
        Ok(value)
    }

    pub(crate) fn array_shift(&self) -> Result<R, Error> {
        let array = self.object()?;
        let length = array.array_length()?;
        if length == 0 {
            array.array_set_length(0)?;
            return Ok(Word::UNDEFINED.into());
        }

        let first = array.array_get(0)?;
        let present = array.array_indices()?.into_iter().collect::<BTreeSet<_>>();
        let mut sources = BTreeMap::new();
        for &index in &present {
            if index >= 1 {
                sources.insert(index, array.array_get(index)?);
            }
        }
        let mut destinations = BTreeSet::new();
        for &index in &present {
            if index + 1 < length {
                destinations.insert(index);
            }
        }
        for &index in sources.keys() {
            destinations.insert(index - 1);
        }
        for destination in destinations {
            if let Some(value) = sources.get(&(destination + 1)) {
                array.array_put(destination, value.clone())?;
            } else if present.contains(&destination) {
                array.array_delete(destination)?;
            }
        }
        if present.contains(&(length - 1)) {
            array.array_delete(length - 1)?;
        }
        array.array_set_length(length - 1)?;
        Ok(first)
    }

    pub(crate) fn array_unshift(&self, args: &[R]) -> Result<R, Error> {
        let array = self.object()?;
        let length = array.array_length()?;
        let count = u32::try_from(args.len()).map_err(|_| Error::Property)?;
        let new_length = length.checked_add(count).ok_or(Error::Property)?;
        if count != 0 {
            let present = array.array_indices()?.into_iter().collect::<BTreeSet<_>>();
            let mut sources = BTreeMap::new();
            for &index in &present {
                sources.insert(index, array.array_get(index)?);
            }
            let mut destinations = BTreeSet::new();
            for &index in &present {
                if index >= count {
                    destinations.insert(index);
                }
            }
            for &index in sources.keys() {
                destinations.insert(index + count);
            }
            for destination in destinations {
                let source = destination - count;
                if let Some(value) = sources.get(&source) {
                    array.array_put(destination, value.clone())?;
                } else if present.contains(&destination) {
                    array.array_delete(destination)?;
                }
            }
            for (index, value) in args.iter().enumerate() {
                array.array_put(index as u32, value.clone())?;
            }
        }
        array.array_set_length(new_length)?;
        Ok(Word::from_u32(new_length).into())
    }

    pub(crate) fn array_reverse(&self) -> Result<R, Error> {
        let array = self.object()?;
        let length = array.array_length()?;
        if length > 1 {
            let middle = length / 2;
            let present = array.array_indices()?.into_iter().collect::<BTreeSet<_>>();
            let mut pairs = BTreeSet::new();
            for &index in &present {
                let lower = if index < middle {
                    index
                } else {
                    length - 1 - index
                };
                if lower < middle {
                    pairs.insert(lower);
                }
            }
            for lower in pairs {
                let upper = length - 1 - lower;
                let lower_exists = present.contains(&lower);
                let upper_exists = present.contains(&upper);
                if !lower_exists && !upper_exists {
                    continue;
                }
                let lower_value = lower_exists.then(|| array.array_get(lower)).transpose()?;
                let upper_value = upper_exists.then(|| array.array_get(upper)).transpose()?;
                match (lower_value, upper_value) {
                    (Some(lower_value), Some(upper_value)) => {
                        array.array_put(lower, upper_value)?;
                        array.array_put(upper, lower_value)?;
                    }
                    (None, Some(upper_value)) => {
                        array.array_put(lower, upper_value)?;
                        array.array_delete(upper)?;
                    }
                    (Some(lower_value), None) => {
                        array.array_delete(lower)?;
                        array.array_put(upper, lower_value)?;
                    }
                    (None, None) => {}
                }
            }
        }
        Ok(R::Object(array.clone()))
    }

    pub(crate) fn array_join(&self, args: &[R]) -> Result<R, Error> {
        let array = self.object()?;
        let separator = match args.first() {
            None => ",".encode_utf16().collect::<Vec<_>>(),
            Some(R::Scalar(word)) if word.is_undefined() => ",".encode_utf16().collect::<Vec<_>>(),
            Some(value) => value
                .to_js_string()
                .as_utf16()
                .map(<[u16]>::to_vec)
                .unwrap_or_default(),
        };
        let mut visited = HashSet::new();
        let mut remaining = MAX_JOIN_ELEMENTS;
        array.array_join_with(&separator, &mut visited, &mut remaining)
    }
}
