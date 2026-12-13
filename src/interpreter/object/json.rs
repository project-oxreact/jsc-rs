// SPDX-License-Identifier: BSD-3-Clause
//! `JSON.parse` and `JSON.stringify` over the realm's object space.
//!
//! Parsing and serialization run on the [`json`](crate::json) module: the
//! event parser reports each value to a builder that creates heap objects, and
//! the writer renders the object graph the interpreter holds. Behaviour,
//! messages and limits were checked against `Source/JavaScriptCore/runtime/
//! JSONObject.cpp` in the pinned WebKit revision through the native shell. No
//! WebKit text is copied here, so only the repository BSD-3-Clause license
//! applies; the adapted parser and writer carry the upstream notices.
//!
//! # Gaps
//!
//! Script replacers are unsupported. A reviver or replacer
//! that is not a function or a property list is ignored, as
//! it is natively, and an array `replacer` selects the property names of
//! objects. Serialization supports the intrinsic Date `toJSON` but cannot
//! run script hooks or accessors. There is no support for
//! `JSON.rawJSON` or `JSON.isRawJSON`.
//!
//! # Bounds
//!
//! Parsing has no depth limit of its own, only the memory its objects take, as
//! natively. Serialization is iterative with a depth limit of
//! [`MAX_DEPTH`] (a `RangeError` like the native stack overflow), an output
//! limit of [`MAX_OUTPUT`] code units (`RangeError: Out of memory`, as natively
//! for an over-long result) and a step limit of [`MAX_STEPS`] that bounds the
//! work of shared structures and property lists.

use super::{ObjectRef, Realm, Site, typed};
use crate::buffers::TypedArray;
use crate::handles::Value;
use crate::interpreter::{Error, RuntimeValue as R, Word};
use crate::json::Writer;
use crate::json::events::{Failure, Leaf, Sink, parse_with};
use crate::objects::ObjError;
use crate::property::PropertyKey;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

/// The deepest nesting `JSON.stringify` serializes. Natively the limit is the
/// native stack, which holds between about 40 000 and 50 000 levels.
pub(crate) const MAX_DEPTH: usize = 40_000;

/// The longest result `JSON.stringify` builds, in UTF-16 code units.
pub(crate) const MAX_OUTPUT: usize = 1 << 26;

/// The longest text `JSON.parse` takes, in UTF-16 code units.
pub(crate) const MAX_INPUT: usize = 1 << 25;

/// The most values, members and listed property names one call visits.
pub(crate) const MAX_STEPS: usize = 1 << 27;

/// A function of the `JSON` object that a script can call directly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum JsonMethod {
    Parse,
    Revive,
    Next,
    Holder,
    Key,
    Enter,
    Leave,
    Context,
    AtRoot,
    Stringify,
    GapType,
    PropertyList,
}

mod walk;
use walk::Sources;
pub(super) use walk::Walk;

const UNDEFINED: R = R::Scalar(Word::UNDEFINED);

fn index_key(index: u32) -> PropertyKey {
    PropertyKey::from(index.to_string())
}

impl super::Runtime<'_> {
    /// Runs `method` on `args`. Exceptions are [`Error::Thrown`] at the call.
    pub(crate) fn json_method(
        &self,
        method: JsonMethod,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        let arg = |index: usize| args.get(index).unwrap_or(&UNDEFINED);
        if method == JsonMethod::Stringify
            && matches!(arg(1), R::Object(object) if object.is_callback())
        {
            return Err(Error::Unsupported {
                offset: site.offset,
                opcode: "op_call",
            });
        }
        match method {
            // These two internal calls let the compiler run a boxed gap's
            // conversion hooks on the VM stack after collecting the names.
            JsonMethod::GapType => match arg(0) {
                R::Object(o) if o.wrapped_text().is_some() => Ok(Word::TRUE.into()),
                R::Object(o)
                    if self
                        .realm
                        .boxed_scalar(o.identity())
                        .is_some_and(|w| w.is_number()) =>
                {
                    Ok(Word::FALSE.into())
                }
                _ => Ok(UNDEFINED),
            },
            JsonMethod::PropertyList => {
                if matches!(arg(0), R::Object(o) if o.is_callback()) {
                    return Err(self.unsupported(site));
                }
                match self.json_property_list(arg(0), site)? {
                    None => Ok(UNDEFINED),
                    Some(names) => self.array(
                        names
                            .iter()
                            .map(|name| R::String(name.as_slice().into()))
                            .collect(),
                    ),
                }
            }
            JsonMethod::Parse => self.json_parse(arg(0), false, site),
            JsonMethod::Revive => self.json_parse(arg(0), true, site),
            JsonMethod::Next
            | JsonMethod::Holder
            | JsonMethod::Key
            | JsonMethod::Enter
            | JsonMethod::Leave
            | JsonMethod::Context
            | JsonMethod::AtRoot => self.json_walk(method, args, site),
            JsonMethod::Stringify => self.json_stringify(arg(0), arg(1), arg(2), site),
        }
    }

    /// `ToString` of the text argument.
    fn json_text(&self, value: &R) -> Result<Arc<[u16]>, Error> {
        let text = match value {
            // An array stringifies by joining its elements.
            R::Object(object) if object.is_array()? => value.array_join(&[])?,
            R::Symbol(_) => return Err(super::symbol_string_error()),
            R::Object(_) => match value.intrinsic_string()? {
                Some(text) => text,
                None => value.to_js_string(),
            },
            other => other.to_js_string(),
        };
        match text {
            R::String(units) if units.len() <= MAX_INPUT => Ok(units),
            other => Ok(other.try_string_units(MAX_INPUT)?.into_owned().into()),
        }
    }

    fn json_parse(&self, text: &R, revive: bool, site: Site<'_>) -> Result<R, Error> {
        let text = self.json_text(text)?;
        let mut builder = Builder {
            realm: self.realm,
            open: Vec::new(),
            result: None,
            sources: revive.then(|| Sources::new(text.clone())),
            range: None,
        };
        match parse_with(&text, &mut builder) {
            Ok(()) => {
                let result = builder.result.ok_or(Error::Heap)?;
                match builder.sources {
                    Some(sources) => self.start_reviver(result, sources),
                    None => Ok(result),
                }
            }
            Err(Failure::Syntax(message)) => Err(self.throw("SyntaxError", &message, site)),
            Err(Failure::Sink(error)) => Err(error),
        }
    }
}

/// Creates heap objects from parse events. Every open container is rooted by
/// its [`ObjectRef`], and a finished one is reachable from its parent before
/// its own root is dropped.
struct Builder<'a> {
    realm: &'a Rc<Realm>,
    open: Vec<Open>,
    result: Option<R>,
    sources: Option<Sources>,
    range: Option<std::ops::Range<usize>>,
}

/// A container being built: the next index of an array, or the name of the
/// member whose value is next.
struct Open {
    object: ObjectRef,
    length: u32,
    key: Option<Vec<u16>>,
}

impl Builder<'_> {
    fn put(&mut self, value: R) -> Result<(), Error> {
        let Some(parent) = self.open.last_mut() else {
            if let Some(sources) = &mut self.sources {
                sources.root = self.range.take();
            }
            self.result = Some(value);
            return Ok(());
        };
        let key = match parent.key.take() {
            Some(name) => PropertyKey::string(name),
            None => {
                let index = parent.length;
                parent.length += 1;
                index_key(index)
            }
        };
        let id = parent.object.0.id;
        if let Some(sources) = &mut self.sources {
            sources.record(id, key.clone(), value.clone(), self.range.take())?;
        }
        let cell = self.realm.store(value)?;
        // CreateDataProperty: an own data property, replacing a duplicate key
        // in place and never running a setter.
        match self.realm.space.create_data_property(id, &key, cell) {
            Ok(true) => Ok(()),
            Ok(false) | Err(ObjError::TypeError(_)) => Err(Error::Property),
            Err(_) => Err(Error::Heap),
        }
    }

    fn begin(&mut self, array: bool) -> Result<(), Error> {
        let created = self.realm.create(array.then_some(0))?;
        let R::Object(object) = created else {
            return Err(Error::Heap);
        };
        self.open.push(Open {
            object,
            length: 0,
            key: None,
        });
        Ok(())
    }

    fn end(&mut self) -> Result<(), Error> {
        let finished = self.open.pop().ok_or(Error::Heap)?;
        self.put(R::Object(finished.object))
    }
}

impl Sink for Builder<'_> {
    type Error = Error;

    fn source_range(&mut self, range: std::ops::Range<usize>) {
        if self.sources.is_some() {
            self.range = Some(range);
        }
    }

    fn leaf(&mut self, leaf: Leaf<'_>) -> Result<(), Error> {
        let value = match leaf {
            Leaf::Null => Word::NULL.into(),
            Leaf::Bool(value) => Word::from_bool(value).into(),
            Leaf::Number(value) => Word::from_number_purified(value).into(),
            Leaf::String(units) => R::String(Arc::from(units)),
        };
        self.put(value)
    }

    fn begin_array(&mut self) -> Result<(), Error> {
        self.begin(true)
    }

    fn end_array(&mut self) -> Result<(), Error> {
        self.end()
    }

    fn begin_object(&mut self) -> Result<(), Error> {
        self.begin(false)
    }

    fn key(&mut self, key: &[u16]) -> Result<(), Error> {
        self.open.last_mut().ok_or(Error::Heap)?.key = Some(key.to_vec());
        Ok(())
    }

    fn end_object(&mut self) -> Result<(), Error> {
        self.end()
    }
}

/// A value the serializer is about to write.
enum Node {
    Undefined,
    Null,
    Bool(bool),
    Number(f64),
    String(Arc<[u16]>),
    Object { id: Value, array: bool },
}

/// A container being written.
enum Frame {
    Array {
        id: Value,
        length: u32,
        next: u32,
    },
    Object {
        id: Value,
        members: Members,
        next: usize,
        wrote: bool,
    },
}

/// The members an object writes: its own enumerable string keys, or the names
/// an array `replacer` listed.
enum Members {
    // Indexed elements live in the view's backing buffer. Stream them before
    // ordinary properties so a large view needs no auxiliary vector of keys.
    Own {
        view: Option<TypedArray>,
        entries: Vec<(PropertyKey, Value)>,
    },
    Listed(Rc<[Vec<u16>]>),
}

impl Members {
    fn len(&self) -> usize {
        match self {
            Self::Own { view, entries } => {
                entries.len() + view.as_ref().map_or(0, TypedArray::length)
            }
            Self::Listed(names) => names.len(),
        }
    }
}

impl super::Runtime<'_> {
    fn json_node(&self, cell: Value) -> Result<Node, Error> {
        let realm = self.realm;
        Ok(match cell {
            Value::Scalar(word) => match (word.as_number(), word.as_bool()) {
                (Some(number), _) => Node::Number(number),
                (_, Some(value)) => Node::Bool(value),
                _ if word.is_null() => Node::Null,
                _ => Node::Undefined,
            },
            cell if realm
                .space
                .proxy_slots(cell)
                .map_err(|_| Error::Heap)?
                .is_some() =>
            {
                return Err(super::proxy::unsupported());
            }
            cell if realm.callbacks.borrow().contains_key(&cell)
                || realm.host_constructors.borrow().contains_key(&cell)
                || realm.is_wasm_function_cell(cell)
                || realm.symbol_id(cell).is_some() =>
            {
                Node::Undefined
            }
            // A BigInt has no JSON form.
            cell if realm.bigints.borrow().contains_key(&cell) => {
                return Err(self.json_bigint_error(realm.prototypes()?.bigint)?);
            }
            // A Number or Boolean wrapper is written as the value it holds.
            cell if realm.is_boxed(cell) => match realm.root(cell)?.boxed_primitive()? {
                Some(R::BigInt(_)) => return Err(self.json_bigint_error(cell)?),
                Some(R::Scalar(word)) => return self.json_node(Value::Scalar(word)),
                Some(R::String(text)) => Node::String(text),
                Some(rope @ R::Rope(_)) => {
                    Node::String(rope.try_string_units(MAX_OUTPUT)?.into_owned().into())
                }
                _ => return Err(Error::Heap),
            },
            cell => match realm.strings.borrow().get(&cell) {
                Some(super::StoredString::Flat(text)) => Node::String(text.clone()),
                Some(super::StoredString::Rope(rope)) => Node::String(
                    rope.flatten(MAX_OUTPUT)
                        .map_err(|_| Error::StringLimit)?
                        .into(),
                ),
                None => Node::Object {
                    id: cell,
                    array: realm
                        .space
                        .array_length(cell)
                        .map_err(|_| Error::Heap)?
                        .is_some(),
                },
            },
        })
    }

    /// What a BigInt written from `start` stops with. A `toJSON` the BigInt
    /// can reach would run first, and running it needs a script call.
    fn json_bigint_error(&self, start: Value) -> Result<Error, Error> {
        let reaches_hook = self
            .realm
            .space
            .has_property(start, &PropertyKey::from("toJSON"))
            .map_err(|_| Error::Heap)?;
        Ok(if reaches_hook {
            Error::Unsupported {
                offset: 0,
                opcode: "toJSON",
            }
        } else {
            Error::BigIntType("JSON.stringify cannot serialize BigInt.")
        })
    }

    fn json_root(&self, value: &R) -> Result<Node, Error> {
        Ok(match value {
            R::Object(object) => self.json_node(object.0.id)?,
            R::String(text) => Node::String(text.clone()),
            R::Rope(_) => {
                let units = value.try_string_units(MAX_OUTPUT)?;
                Node::String(units.into_owned().into())
            }
            R::Scalar(word) => self.json_node(Value::Scalar(*word))?,
            R::BigInt(_) => return Err(self.json_bigint_error(self.realm.prototypes()?.bigint)?),
            R::Symbol(_) => Node::Undefined,
            R::RegExp { .. } => return Err(Error::Heap),
        })
    }

    /// The indentation `space` asks for: a number of spaces, at most ten, or
    /// the first ten code units of a string. Anything else means none.
    fn json_gap(space: &R) -> Vec<u16> {
        match space {
            R::Scalar(word) => match word.as_number() {
                Some(number) => {
                    let count = number.trunc().clamp(0.0, writer_gap_limit() as f64) as usize;
                    vec![0x20; count]
                }
                None => Vec::new(),
            },
            R::String(text) => text[..text.len().min(writer_gap_limit())].to_vec(),
            R::Rope(_) => value_prefix(space),
            R::Object(_) | R::BigInt(_) | R::Symbol(_) | R::RegExp { .. } => Vec::new(),
        }
    }

    /// The property names an array `replacer` lists: its strings and numbers,
    /// once each and in order. Other elements, and a replacer that is not an
    /// array, select nothing and leave serialization unfiltered.
    fn json_property_list(
        &self,
        replacer: &R,
        site: Site<'_>,
    ) -> Result<Option<Rc<[Vec<u16>]>>, Error> {
        let R::Object(object) = replacer else {
            return Ok(None);
        };
        let space = &self.realm.space;
        let id = object.0.id;
        if object.is_proxy() {
            if matches!(space.live_proxy(id), Err(ObjError::TypeError(_))) {
                return Err(self.throw_type_error(
                    "Array.isArray cannot be called on a Proxy that has been revoked",
                    site,
                ));
            }
            // Reading a proxied array must go through its get traps.
            if object.proxy_is_array()? {
                return Err(self.unsupported(site));
            }
            return Ok(None);
        }
        let Some(length) = space.array_length(id).map_err(|_| Error::Heap)? else {
            return Ok(None);
        };
        let mut seen = HashSet::new();
        let mut names = Vec::new();
        for index in 0..length {
            if index as usize >= MAX_STEPS || names.len() >= MAX_STEPS {
                return Err(self.throw(
                    "RangeError",
                    "JSON.stringify property list is too long",
                    site,
                ));
            }
            let cell = space
                .get(id, &index_key(index), id)
                .map_err(|_| Error::Heap)?;
            let name: Vec<u16> = match self.json_node(cell)? {
                Node::String(text) => text.to_vec(),
                Node::Number(number) => crate::number_format::to_string(number)
                    .encode_utf16()
                    .collect(),
                _ => continue,
            };
            if seen.insert(name.clone()) {
                names.push(name);
            }
        }
        Ok(Some(names.into()))
    }

    fn json_stringify(
        &self,
        value: &R,
        replacer: &R,
        space: &R,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let list = self.json_property_list(replacer, site)?;
        let mut writer = Writer::new(&Self::json_gap(space), MAX_OUTPUT);
        let out_of_memory = || self.throw("RangeError", "Out of memory", site);
        let work_limit =
            || self.throw("RangeError", "JSON.stringify exceeded the work limit", site);
        let realm = self.realm;

        let mut frames: Vec<Frame> = Vec::new();
        // The containers being written, to refuse a cycle.
        let mut active: HashSet<Value> = HashSet::new();
        let mut steps = 0_usize;
        let to_json = PropertyKey::from("toJSON");
        let mut pending = Some(self.json_root(value)?);
        // The value that the loop below starts or resumes at.
        loop {
            if let Some(node) = pending.take() {
                steps += 1;
                if steps > MAX_STEPS {
                    return Err(work_limit());
                }
                match node {
                    Node::Undefined => {
                        // A lone undefined is the result; inside an array it is
                        // `null`, and an object never asks for it.
                        if frames.is_empty() {
                            return Ok(UNDEFINED);
                        }
                        writer.null();
                    }
                    Node::Null => writer.null(),
                    Node::Bool(value) => writer.boolean(value),
                    Node::Number(number) => writer.number(number),
                    Node::String(text) => writer.string(&text),
                    Node::Object { id, array } => {
                        // JSON serialization cannot re-enter script. Reject
                        // a callable hook instead of serializing past it.
                        let date = realm.dates.get(id).is_some();
                        if date || !realm.callbacks.borrow().is_empty() {
                            let hook = realm
                                .space
                                .get(id, &to_json, id)
                                .map_err(|e| self.fail(e, site))?;
                            if date && let Some(result) = realm.root(id)?.date_json(hook)? {
                                pending = Some(self.json_root(&result)?);
                                continue;
                            }
                            if realm.callbacks.borrow().contains_key(&hook) {
                                return Err(Error::Unsupported {
                                    offset: site.offset,
                                    opcode: "op_call",
                                });
                            }
                        }
                        if frames.len() >= MAX_DEPTH {
                            return Err(Error::StackOverflow);
                        }
                        if !active.insert(id) {
                            return Err(self.throw(
                                "TypeError",
                                "JSON.stringify cannot serialize cyclic structures.",
                                site,
                            ));
                        }
                        if array {
                            let length = realm
                                .space
                                .array_length(id)
                                .map_err(|_| Error::Heap)?
                                .ok_or(Error::Heap)?;
                            // Every element writes a code unit and a comma.
                            if length as usize > writer.remaining() / 2 {
                                return Err(out_of_memory());
                            }
                            writer.begin_array();
                            frames.push(Frame::Array {
                                id,
                                length,
                                next: 0,
                            });
                        } else {
                            let members = match &list {
                                Some(names) => Members::Listed(names.clone()),
                                None => Members::Own {
                                    view: realm.typed.view(id),
                                    entries: realm
                                        .space
                                        .enumerable_own_entries(id)
                                        .map_err(|error| self.fail(error, site))?,
                                },
                            };
                            steps += members.len();
                            if steps > MAX_STEPS {
                                return Err(work_limit());
                            }
                            writer.begin_object();
                            frames.push(Frame::Object {
                                id,
                                members,
                                next: 0,
                                wrote: false,
                            });
                        }
                    }
                }
                if writer.exceeded() {
                    return Err(out_of_memory());
                }
                continue;
            }
            let Some(frame) = frames.last_mut() else {
                break;
            };
            match frame {
                Frame::Array { id, length, next } => {
                    if *next == *length {
                        let empty = *length == 0;
                        active.remove(id);
                        writer.end_array(empty);
                        frames.pop();
                    } else {
                        let index = *next;
                        *next += 1;
                        writer.member(index == 0);
                        let cell = realm
                            .space
                            .get(*id, &index_key(index), *id)
                            .map_err(|error| self.fail(error, site))?;
                        pending = Some(self.json_node(cell)?);
                    }
                }
                Frame::Object {
                    id,
                    members,
                    next,
                    wrote,
                } => {
                    if *next == members.len() {
                        let empty = !*wrote;
                        active.remove(id);
                        writer.end_object(empty);
                        frames.pop();
                    } else {
                        let at = *next;
                        *next += 1;
                        let (name, node) = match members {
                            Members::Own {
                                view: Some(view), ..
                            } if at < view.length() => {
                                let element = typed::element_value(view, at as u64);
                                (
                                    Some(at.to_string().encode_utf16().collect()),
                                    self.json_root(&element)?,
                                )
                            }
                            Members::Own { view, entries } => {
                                let start = view.as_ref().map_or(0, TypedArray::length);
                                let (key, cell) = &entries[at - start];
                                (key.as_string().map(<[u16]>::to_vec), self.json_node(*cell)?)
                            }
                            Members::Listed(names) => {
                                let name = &names[at];
                                let node = if let Some(index) = typed::canonical_numeric(name)
                                    && let Some(view) = realm.typed.view(*id)
                                {
                                    let Some(index) = typed::valid_index(index, view.length())
                                    else {
                                        continue;
                                    };
                                    self.json_root(&typed::element_value(&view, index))?
                                } else {
                                    let cell = realm
                                        .space
                                        .get(*id, &PropertyKey::string(name.clone()), *id)
                                        .map_err(|error| self.fail(error, site))?;
                                    self.json_node(cell)?
                                };
                                (Some(name.clone()), node)
                            }
                        };
                        // A member whose value is undefined is left out.
                        if let (Some(name), false) = (name, matches!(node, Node::Undefined)) {
                            writer.member(!*wrote);
                            *wrote = true;
                            writer.key(&name);
                            pending = Some(node);
                        }
                    }
                }
            }
            if writer.exceeded() {
                return Err(out_of_memory());
            }
        }
        let units = writer.finish();
        Ok(R::String(units.into()))
    }
}

/// The longest gap, shared with the writer.
const fn writer_gap_limit() -> usize {
    crate::json::MAX_GAP
}

/// The first ten code units of a rope `space`.
fn value_prefix(space: &R) -> Vec<u16> {
    (0..writer_gap_limit())
        .map_while(|index| space.code_unit_at(index))
        .collect()
}
