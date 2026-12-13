// SPDX-License-Identifier: BSD-3-Clause
//! Private, register-owned traversal state. Only ordinary register values
//! (the holder, key, value and fresh context) are ever exposed to JavaScript.
//! The VM requests one step at a time and performs all observable operations.

use super::*;
use std::{cell::RefCell, collections::HashMap, ops::Range};

// Source records belong to the original edge in the tree. Matching only
// the value would incorrectly attribute source to moved or replaced trees.
pub(super) struct Sources {
    text: Arc<[u16]>,
    pub(super) root: Option<Range<usize>>,
    entries: HashMap<(Value, PropertyKey), Original>,
}

struct Original {
    value: R,
    range: Option<Range<usize>>,
}

impl Sources {
    pub(super) fn new(text: Arc<[u16]>) -> Self {
        Self {
            text,
            root: None,
            entries: HashMap::new(),
        }
    }

    pub(super) fn record(
        &mut self,
        id: Value,
        key: PropertyKey,
        value: R,
        range: Option<Range<usize>>,
    ) -> Result<(), Error> {
        self.entries.try_reserve(1).map_err(|_| Error::Heap)?;
        self.entries.insert((id, key), Original { value, range });
        Ok(())
    }
}

pub(in crate::interpreter::object) struct Walk {
    stack: Vec<Cursor>,
    sources: Sources,
}

struct Cursor {
    holder: ObjectRef,
    // A dense private Object.keys result, or the captured array length.
    keys: Option<ObjectRef>,
    length: u32,
    index: u32,
    key: R,
    original: bool,
}

impl Walk {
    fn current(&self) -> Result<&Cursor, Error> {
        self.stack.last().ok_or(Error::Heap)
    }

    fn next(&mut self) -> Result<R, Error> {
        let nested = self.stack.len() > 1;
        let frame = self.stack.last_mut().ok_or(Error::Heap)?;
        if frame.index == frame.length {
            return Ok(UNDEFINED);
        }
        if let Some(keys) = &frame.keys {
            frame.key = keys.array_get(frame.index)?;
        } else if nested {
            frame.key = R::text(&frame.index.to_string());
        }
        frame.index += 1;
        Ok(frame.key.clone())
    }

    fn original(&self, value: &R) -> Result<(bool, Option<Range<usize>>), Error> {
        if self.stack.len() == 1 {
            return Ok((true, self.sources.root.clone()));
        }
        let frame = self.current()?;
        if frame.original
            && let R::String(key) = &frame.key
            && let Some(item) = self
                .sources
                .entries
                .get(&(frame.holder.0.id, PropertyKey::string(key.as_ref())))
            && (super::super::builtins::same_value(&item.value, value)
                || (item.value.is_string_like() && item.value == *value))
        {
            return Ok((true, item.range.clone()));
        }
        Ok((false, None))
    }

    fn enter(&mut self, value: &R, keys: &R) -> Result<(), Error> {
        if self.stack.len() > MAX_DEPTH {
            return Err(Error::StackOverflow);
        }
        let R::Object(holder) = value else {
            return Err(Error::Heap);
        };
        let (keys, length) = match keys {
            R::Object(list) => (Some(list.clone()), list.array_length()?),
            R::Scalar(word) => {
                let length = word.as_number().ok_or(Error::Heap)?;
                if length > u32::MAX as f64 {
                    return Err(Error::StringLimit);
                }
                (None, length as u32)
            }
            _ => return Err(Error::Heap),
        };
        self.stack.push(Cursor {
            holder: holder.clone(),
            keys,
            length,
            index: 0,
            key: UNDEFINED,
            original: self.original(value)?.0,
        });
        Ok(())
    }
}

impl super::super::Runtime<'_> {
    fn json_record(&self, property: Option<(&str, R)>) -> Result<ObjectRef, Error> {
        let R::Object(object) = self.realm.create(None)? else {
            return Err(Error::Heap);
        };
        if let Some((name, value)) = property {
            let cell = self.realm.store(value)?;
            self.realm
                .space
                .create_data_property(object.0.id, &name.into(), cell)
                .map_err(|_| Error::Heap)?;
        }
        Ok(object)
    }

    pub(super) fn start_reviver(&self, result: R, sources: Sources) -> Result<R, Error> {
        let holder = self.json_record(Some(("", result)))?;
        let root = Cursor {
            holder,
            keys: None,
            length: 1,
            index: 0,
            key: R::text(""),
            original: true,
        };
        let mut token = self.json_record(None)?;
        Rc::get_mut(&mut token.0).ok_or(Error::Heap)?.json = Some(Box::new(RefCell::new(Walk {
            stack: vec![root],
            sources,
        })));
        Ok(R::Object(token))
    }

    pub(super) fn json_walk(
        &self,
        method: JsonMethod,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        let [R::Object(token), rest @ ..] = args else {
            return Err(Error::Heap);
        };
        let mut walk = token
            .0
            .json
            .as_ref()
            .ok_or(Error::Heap)?
            .try_borrow_mut()
            .map_err(|_| Error::Heap)?;
        match (method, rest) {
            (JsonMethod::Next, []) => walk.next(),
            (JsonMethod::Holder, []) => Ok(R::Object(walk.current()?.holder.clone())),
            (JsonMethod::Key, []) => Ok(walk.current()?.key.clone()),
            (JsonMethod::Enter, [value, keys]) => {
                walk.enter(value, keys)?;
                Ok(UNDEFINED)
            }
            (JsonMethod::Leave, []) => Ok(R::Object(walk.stack.pop().ok_or(Error::Heap)?.holder)),
            (JsonMethod::Context, [value]) => {
                let source = walk
                    .original(value)?
                    .1
                    .map(|range| ("source", R::String(Arc::from(&walk.sources.text[range]))));
                Ok(R::Object(self.json_record(source)?))
            }
            (JsonMethod::AtRoot, []) => Ok(Word::from_bool(walk.stack.len() == 1).into()),
            _ => Err(self.unsupported(site)),
        }
    }
}
