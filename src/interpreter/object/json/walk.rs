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
    mode: Mode,
}

enum Mode {
    Revive(Sources),
    Serialize(Output),
}

struct Output {
    writer: Writer,
    active: HashSet<Value>,
    omitted: bool,
}

struct Cursor {
    holder: ObjectRef,
    // A dense private Object.keys result, or the captured array length.
    keys: Option<ObjectRef>,
    length: u32,
    index: u32,
    key: R,
    original: bool,
    wrote: bool,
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
        let Mode::Revive(sources) = &self.mode else {
            return Ok((false, None));
        };
        if self.stack.len() == 1 {
            return Ok((true, sources.root.clone()));
        }
        let frame = self.current()?;
        if frame.original
            && let R::String(key) = &frame.key
            && let Some(item) = sources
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
        if let Mode::Serialize(output) = &mut self.mode {
            if keys.is_none() {
                output.writer.begin_array()
            } else {
                output.writer.begin_object()
            }
        }
        self.stack.push(Cursor {
            wrote: false,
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
        self.start_walk(result, Mode::Revive(sources))
    }

    pub(super) fn start_output(&self, result: R, gap: &R) -> Result<R, Error> {
        self.start_walk(
            result,
            Mode::Serialize(Output {
                writer: Writer::new(&Self::json_gap(gap), MAX_OUTPUT),
                active: HashSet::new(),
                omitted: false,
            }),
        )
    }

    fn start_walk(&self, result: R, mode: Mode) -> Result<R, Error> {
        let holder = self.json_record(Some(("", result)))?;
        let root = Cursor {
            holder,
            keys: None,
            length: 1,
            index: 0,
            key: R::text(""),
            original: true,
            wrote: false,
        };
        let mut token = self.json_record(None)?;
        Rc::get_mut(&mut token.0).ok_or(Error::Heap)?.json = Some(Box::new(RefCell::new(Walk {
            stack: vec![root],
            mode,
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
                walk.enter(value, keys).map_err(|error| match error {
                    // A proxy can report a length outside the array index
                    // range. JSC throws before attempting the first Get.
                    Error::StringLimit => self.throw("RangeError", "Out of memory", site),
                    other => other,
                })?;
                Ok(UNDEFINED)
            }
            (JsonMethod::Leave, []) => {
                let frame = walk.stack.pop().ok_or(Error::Heap)?;
                if let Mode::Serialize(output) = &mut walk.mode {
                    output.active.remove(&frame.holder.0.id);
                    if frame.keys.is_none() {
                        output.writer.end_array(!frame.wrote)
                    } else {
                        output.writer.end_object(!frame.wrote)
                    }
                    if output.writer.exceeded() {
                        return Err(self.throw("RangeError", "Out of memory", site));
                    }
                }
                Ok(R::Object(frame.holder))
            }
            (JsonMethod::Emit, [v]) => {
                let Walk {
                    mode: Mode::Serialize(output),
                    stack,
                } = &mut *walk
                else {
                    return Err(Error::Heap);
                };
                let root = stack.len() == 1;
                let holder = stack.last_mut().ok_or(Error::Heap)?;
                let descend = output.write(v, holder, root, self, site)?;
                Ok(Word::from_bool(descend).into())
            }
            (JsonMethod::Finish, []) => {
                let Mode::Serialize(output) = &mut walk.mode else {
                    return Err(Error::Heap);
                };
                let writer = std::mem::replace(&mut output.writer, Writer::new(&[], 0));
                if output.omitted {
                    Ok(UNDEFINED)
                } else {
                    Ok(R::String(writer.finish().into()))
                }
            }
            (JsonMethod::Context, [value]) => {
                let Mode::Revive(sources) = &walk.mode else {
                    return Err(Error::Heap);
                };
                let source = walk
                    .original(value)?
                    .1
                    .map(|range| ("source", R::String(Arc::from(&sources.text[range]))));
                Ok(R::Object(self.json_record(source)?))
            }
            (JsonMethod::AtRoot, []) => Ok(Word::from_bool(walk.stack.len() == 1).into()),
            _ => Err(self.unsupported(site)),
        }
    }
}

impl Output {
    // Return true only when bytecode must collect keys and descend.
    // Delay the separator until after the replacer can omit the member.
    fn write(
        &mut self,
        input: &R,
        holder: &mut Cursor,
        root: bool,
        runtime: &super::super::Runtime<'_>,
        site: Site<'_>,
    ) -> Result<bool, Error> {
        let value = match input {
            R::Object(o) if o.is_callable()? => UNDEFINED,
            R::Object(o) => o.boxed_value().map_or_else(|| input.clone(), |(_, v)| v),
            _ => input.clone(),
        };
        let omit =
            matches!(value, R::Symbol(_)) || value.as_scalar().is_some_and(Word::is_undefined);
        if omit && (root || holder.keys.is_some()) {
            self.omitted |= root;
            return Ok(false);
        }
        let w = &mut self.writer;
        if !root {
            w.member(!holder.wrote);
            holder.wrote = true;
            if holder.keys.is_some() {
                w.key(&holder.key.try_string_units(MAX_OUTPUT)?);
            }
        }
        let mut descend = false;
        match value {
            R::Symbol(_) => w.null(),
            R::Scalar(word) => {
                if let Some(n) = word.as_number() {
                    w.number(n)
                } else if let Some(b) = word.as_bool() {
                    w.boolean(b)
                } else {
                    w.null()
                }
            }
            R::String(_) | R::Rope(_) => w.string(&value.try_string_units(MAX_OUTPUT)?),
            R::BigInt(_) => {
                return Err(
                    runtime.throw_type_error("JSON.stringify cannot serialize BigInt.", site)
                );
            }
            R::Object(o) => {
                if let Some(text) = runtime.realm.raw_json.borrow().get(&o.0.id) {
                    if text.len() > w.remaining() {
                        return Err(runtime.throw("RangeError", "Out of memory", site));
                    }
                    w.raw(text);
                    return Ok(false);
                }
                if !self.active.insert(o.0.id) {
                    return Err(runtime.throw_type_error(
                        "JSON.stringify cannot serialize cyclic structures.",
                        site,
                    ));
                }
                descend = true;
            }
            R::RegExp { .. } => return Err(runtime.unsupported(site)),
        }
        if w.exceeded() {
            return Err(runtime.throw("RangeError", "Out of memory", site));
        }
        Ok(descend)
    }
}
