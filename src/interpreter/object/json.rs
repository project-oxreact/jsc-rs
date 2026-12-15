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
//! The VM performs observable property reads and callback calls. The plain
//! writer only inspects data descriptors. It can abandon an attempt at any
//! point without repeating script or consuming an observable iterator.
//!
//! # Bounds
//!
//! Parsing has no depth limit of its own, only the memory its objects take, as
//! natively. Serialization is iterative with a depth limit of
//! [`MAX_DEPTH`] (a `RangeError` like the native stack overflow), an output
//! limit of [`MAX_OUTPUT`] code units (`RangeError: Out of memory`, as natively
//! for an over-long result) and a step limit of [`MAX_STEPS`] that bounds the
//! work of shared structures in the plain writer. Callback walks, proxy
//! lookups and property list reads consume the execution instruction budget.
//! A reviver uses the same depth bound as the writer, even if a callback
//! introduces a cycle into the parsed tree.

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

/// The most values and members visited by a single plain serialization.
pub(crate) const MAX_STEPS: usize = 1 << 27;

/// Private operations requested by the four JSON builtin frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum JsonMethod {
    Parse,
    Revive,
    Raw,
    IsRaw,
    Next,
    Holder,
    Key,
    Enter,
    Leave,
    Context,
    AtRoot,
    Stringify,
    Array,
    GapType,
    PropertyList,
    EmptyList,
    ListItem,
    Begin,
    Hook,
    Emit,
    Finish,
}

#[cfg(test)]
mod rooting_tests;
mod walk;
use walk::Sources;
pub(super) use walk::Walk;

const UNDEFINED: R = R::Scalar(Word::UNDEFINED);

fn index_key(index: u32) -> PropertyKey {
    let mut key = PropertyKey::String(Vec::new());
    set_index(&mut key, index);
    key
}

/// Rewrites a string `key` as the name of `index`, reusing its buffer.
fn set_index(key: &mut PropertyKey, mut index: u32) {
    let PropertyKey::String(units) = key else {
        return;
    };
    units.clear();
    units.reserve(10);
    loop {
        units.push(u16::from(b'0') + (index % 10) as u16);
        index /= 10;
        if index == 0 {
            break;
        }
    }
    units.reverse();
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
        match method {
            JsonMethod::Raw => self.raw_json(arg(0), site),
            JsonMethod::IsRaw => {
                let branded = matches!(arg(0), R::Object(o)
                    if self.realm.raw_json.borrow().contains_key(&o.identity()));
                Ok(Word::from_bool(branded).into())
            }
            JsonMethod::Array => {
                let mut item = arg(0).clone();
                while let R::Object(ref proxy) = item
                    && proxy.is_proxy()
                {
                    let slots = self
                        .realm
                        .space
                        .live_proxy(proxy.identity())
                        .map_err(|error| match error {
                            ObjError::TypeError(_) => self.throw_type_error(
                                "Array.isArray cannot be called on a Proxy that has been revoked",
                                site,
                            ),
                            _ => Error::Heap,
                        })?;
                    item = self.realm.load(slots.target)?;
                }
                Ok(Word::from_bool(item.is_array()).into())
            }
            JsonMethod::EmptyList => self.array(Vec::new()),
            JsonMethod::ListItem => Ok(Word::from_bool(match arg(0) {
                R::Object(o) => {
                    o.is_string_wrapper()
                        || self
                            .realm
                            .boxed_scalar(o.identity())
                            .is_some_and(|w| w.is_number())
                }
                other => other.is_string_like() || other.as_scalar().is_some_and(|w| w.is_number()),
            })
            .into()),
            JsonMethod::Hook => {
                Ok(Word::from_bool(arg(0).is_object_like() || arg(0).is_bigint()).into())
            }
            JsonMethod::Begin => self.start_output(arg(0).clone(), arg(1)),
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
                // The VM has already read and converted each candidate once.
                let R::Object(list) = arg(0) else {
                    return Err(Error::Heap);
                };
                let mut seen = HashSet::new();
                let mut names = Vec::new();
                for i in 0..list.array_length()? {
                    let value = list.array_get(i)?;
                    if seen.insert(value.try_string_units(MAX_OUTPUT)?.into_owned()) {
                        names.push(value);
                    }
                }
                self.array(names)
            }
            JsonMethod::Parse => self.json_parse(arg(0), false, site),
            JsonMethod::Revive => self.json_parse(arg(0), true, site),
            JsonMethod::Emit
            | JsonMethod::Finish
            | JsonMethod::Next
            | JsonMethod::Holder
            | JsonMethod::Key
            | JsonMethod::Enter
            | JsonMethod::Leave
            | JsonMethod::Context
            | JsonMethod::AtRoot => self.json_walk(method, args, site),
            JsonMethod::Stringify => self.json_stringify(arg(0), arg(1), site),
        }
    }

    fn raw_json(&self, input: &R, site: Site<'_>) -> Result<R, Error> {
        let text = self.json_text(input)?;
        let syntax = |message: &str| self.throw("SyntaxError", message, site);
        let Some(&first) = text.first() else {
            return Err(syntax("JSON.rawJSON cannot accept empty string"));
        };
        for (position, unit) in [("starting", first), ("ending", text[text.len() - 1])] {
            if matches!(unit, 9 | 10 | 13 | 32) {
                return Err(syntax(&format!(
                    "JSON.rawJSON cannot accept string {position} with '{}'",
                    char::from(unit as u8)
                )));
            }
        }
        crate::json::events::validate_primitive(&text).map_err(|message| syntax(&message))?;
        let space = &self.realm.space;
        let id = space.new_object(None).map_err(|_| Error::Heap)?;
        let object = self.realm.root(id)?;
        let token = self.realm.store(R::String(text.clone()))?;
        space
            .create_data_property(id, &"rawJSON".into(), token)
            .map_err(|_| Error::Heap)?;
        space.freeze(id).map_err(|_| Error::Heap)?;
        self.realm.raw_json.borrow_mut().insert(id, text);
        Ok(R::Object(object))
    }

    /// The builtin frame already ran ToPrimitive with a string hint.
    /// Flatten only after checking the JSON input bound.
    fn json_text(&self, value: &R) -> Result<Arc<[u16]>, Error> {
        let text = match value {
            R::Symbol(_) => return Err(super::symbol_string_error()),
            R::Object(_) | R::RegExp { .. } => return Err(Error::Heap),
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
            keys: Vec::new(),
            strings: Vec::new(),
            cells: Vec::new(),
            index: PropertyKey::String(Vec::new()),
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
    /// Member names and string values already made by this parse, so that a
    /// repeated one allocates nothing. Both are bounded, and only short text
    /// is kept, so that a lookup stays cheap.
    keys: Vec<PropertyKey>,
    strings: Vec<Arc<[u16]>>,
    /// The cell already stored for a shared string. Each is rooted until the
    /// parse ends, since a repeated member can drop its last other reference.
    cells: Vec<(Arc<[u16]>, ObjectRef)>,
    /// The name of the array element being defined, rewritten for each one.
    index: PropertyKey,
}

const SHARED_ENTRIES: usize = 16;
const SHARED_UNITS: usize = 32;

/// The name of the member whose value is next.
enum Name {
    Shared(usize),
    Own(PropertyKey),
}

/// A container being built: the next index of an array, or the name of the
/// member whose value is next.
struct Open {
    object: ObjectRef,
    length: u32,
    key: Option<Name>,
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
        let id = parent.object.0.id;
        if parent.key.is_none() && self.sources.is_none() {
            let index = parent.length;
            parent.length += 1;
            let cell = store(self.realm, &self.strings, &mut self.cells, value)?;
            if self
                .realm
                .space
                .commit_fast_array_write(id, index, cell)
                .map_err(|_| Error::Heap)?
            {
                return Ok(());
            }
            set_index(&mut self.index, index);
            return match self.realm.space.create_data_property(id, &self.index, cell) {
                Ok(true) => Ok(()),
                Ok(false) | Err(ObjError::TypeError(_)) => Err(Error::Property),
                Err(_) => Err(Error::Heap),
            };
        }
        let own;
        let key = match parent.key.take() {
            Some(Name::Shared(index)) => self.keys.get(index).ok_or(Error::Heap)?,
            Some(Name::Own(name)) => {
                own = name;
                &own
            }
            None => {
                set_index(&mut self.index, parent.length);
                parent.length += 1;
                &self.index
            }
        };
        if let Some(sources) = &mut self.sources {
            sources.record(id, key.clone(), value.clone(), self.range.take())?;
        }
        let cell = store(self.realm, &self.strings, &mut self.cells, value)?;
        // CreateDataProperty: an own data property, replacing a duplicate key
        // in place and never running a setter.
        match self.realm.space.create_data_property(id, key, cell) {
            Ok(true) => Ok(()),
            Ok(false) | Err(ObjError::TypeError(_)) => Err(Error::Property),
            Err(_) => Err(Error::Heap),
        }
    }

    fn shared_string(&mut self, units: &[u16]) -> Arc<[u16]> {
        if let Some(known) = self.strings.iter().find(|known| ***known == *units) {
            return known.clone();
        }
        let made: Arc<[u16]> = Arc::from(units);
        if self.strings.len() < SHARED_ENTRIES && units.len() <= SHARED_UNITS {
            self.strings.push(made.clone());
        }
        made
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

/// Stores `value`, reusing the cell of a shared string. A string cell is
/// immutable and script cannot observe its identity.
fn store(
    realm: &Rc<Realm>,
    strings: &[Arc<[u16]>],
    cells: &mut Vec<(Arc<[u16]>, ObjectRef)>,
    value: R,
) -> Result<Value, Error> {
    let R::String(text) = &value else {
        return realm.store(value);
    };
    if let Some((_, cell)) = cells.iter().find(|(known, _)| Arc::ptr_eq(known, text)) {
        return Ok(cell.identity());
    }
    let shared = strings.iter().any(|known| Arc::ptr_eq(known, text));
    let text = shared.then(|| text.clone());
    let cell = realm.store(value)?;
    if let Some(text) = text {
        // Nothing allocates between the store and this root.
        cells.push((text, realm.root(cell)?));
    }
    Ok(cell)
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
            Leaf::String(units) => R::String(self.shared_string(units)),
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
        let found = self
            .keys
            .iter()
            .position(|known| matches!(known, PropertyKey::String(units) if units == key));
        let name = match found {
            Some(index) => Name::Shared(index),
            None if self.keys.len() < SHARED_ENTRIES && key.len() <= SHARED_UNITS => {
                self.keys.push(PropertyKey::string(key));
                Name::Shared(self.keys.len() - 1)
            }
            None => Name::Own(PropertyKey::string(key)),
        };
        self.open.last_mut().ok_or(Error::Heap)?.key = Some(name);
        Ok(())
    }

    fn end_object(&mut self) -> Result<(), Error> {
        self.end()
    }
}

/// A value the serializer is about to write.
enum Node {
    Observable,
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

// Typed elements are streamed before ordinary enumerable string keys.
struct Members {
    view: Option<TypedArray>,
    keys: Vec<PropertyKey>,
}

impl Members {
    fn len(&self) -> usize {
        self.keys.len() + self.view.as_ref().map_or(0, TypedArray::length)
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
            cell if realm.symbol_id(cell).is_some() => Node::Undefined,
            cell if realm
                .space
                .proxy_slots(cell)
                .map_err(|_| Error::Heap)?
                .is_some()
                || realm.bigints.borrow().contains_key(&cell)
                || realm.is_wasm_function_cell(cell)
                || realm.is_boxed(cell)
                // Listing a deferred namespace evaluates its module.
                || realm
                    .space
                    .is_module_namespace(cell)
                    .map_err(|_| Error::Heap)? =>
            {
                Node::Observable
            }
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

    fn json_root(&self, value: &R) -> Result<Node, Error> {
        Ok(match value {
            R::Object(object) => self.json_node(object.0.id)?,
            R::String(text) => Node::String(text.clone()),
            R::Rope(_) => {
                let units = value.try_string_units(MAX_OUTPUT)?;
                Node::String(units.into_owned().into())
            }
            R::Scalar(word) => self.json_node(Value::Scalar(*word))?,
            R::BigInt(_) => Node::Observable,
            R::Symbol(_) => Node::Undefined,
            R::RegExp { .. } => Node::Observable,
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

    // None requests VM lookup. Never run a getter or proxy trap while
    // deciding whether it is safe to finish on the plain path.
    fn json_data(&self, mut id: Value, key: &PropertyKey) -> Result<Option<Value>, Error> {
        let space = &self.realm.space;
        for _ in 0..MAX_DEPTH {
            if space.proxy_slots(id).map_err(|_| Error::Heap)?.is_some() {
                return Ok(None);
            }
            if let Some(property) = space.get_own_property(id, key).map_err(|_| Error::Heap)? {
                return Ok(property.value().copied());
            }
            let Some(parent) = space.get_prototype_of(id).map_err(|_| Error::Heap)? else {
                return Ok(Some(Value::Scalar(Word::UNDEFINED)));
            };
            id = parent;
        }
        Ok(None)
    }

    // A successful stringify returns only a string or undefined. Null
    // privately signals the bytecode to restart with observable operations.
    fn json_stringify(&self, value: &R, space: &R, site: Site<'_>) -> Result<R, Error> {
        let mut writer = Writer::new(&Self::json_gap(space), MAX_OUTPUT);
        let out_of_memory = || self.throw("RangeError", "Out of memory", site);
        let work_limit =
            || self.throw("RangeError", "JSON.stringify exceeded the work limit", site);
        let realm = self.realm;

        let mut frames: Vec<Frame> = Vec::new();
        // The containers being written, to refuse a cycle.
        let mut active: HashSet<Value> = HashSet::new();
        let mut steps = 0_usize;
        let mut index_scratch = PropertyKey::String(Vec::new());
        thread_local! {
            static TO_JSON: PropertyKey = PropertyKey::from("toJSON");
        }
        let mut pending = Some(self.json_root(value)?);
        // The value that the loop below starts or resumes at.
        loop {
            if let Some(node) = pending.take() {
                steps += 1;
                if steps > MAX_STEPS {
                    return Err(work_limit());
                }
                match node {
                    Node::Observable => return Ok(Word::NULL.into()),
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
                        if let Some(text) = realm.raw_json.borrow().get(&id) {
                            if text.len() > writer.remaining() {
                                return Err(out_of_memory());
                            }
                            writer.raw(text);
                            continue;
                        }
                        let has_to_json = TO_JSON.with(|key| self.json_data(id, key))?
                            != Some(Value::Scalar(Word::UNDEFINED));
                        if has_to_json || realm.root(id)?.is_callable()? {
                            return Ok(Word::NULL.into());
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
                            // The size lower bound cannot preempt an earlier
                            // thrown getter, hook, BigInt or cycle. Only fail
                            // early for a simple sparse array of scalar data.
                            if length as usize > writer.remaining() / 2 {
                                if !realm.root(id)?.plain_arguments()? {
                                    return Ok(Word::NULL.into());
                                }
                                let indices = realm
                                    .space
                                    .array_own_indices(id)
                                    .map_err(|_| Error::Heap)?
                                    .ok_or(Error::Heap)?;
                                for i in indices {
                                    if !matches!(
                                        self.json_data(id, &index_key(i))?,
                                        Some(Value::Scalar(_))
                                    ) {
                                        return Ok(Word::NULL.into());
                                    }
                                }
                                return Err(out_of_memory());
                            }
                            writer.begin_array();
                            frames.push(Frame::Array {
                                id,
                                length,
                                next: 0,
                            });
                        } else {
                            let members = Members {
                                view: realm.typed.view(id),
                                keys: realm
                                    .space
                                    .enumerable_own_keys(id)
                                    .map_err(|error| self.fail(error, site))?,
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
                        let cell = match realm
                            .space
                            .cached_array_element(*id, index)
                            .map_err(|_| Error::Heap)?
                        {
                            Some(crate::property::Property::Data { value, .. }) => value,
                            _ => {
                                set_index(&mut index_scratch, index);
                                let Some(cell) = self.json_data(*id, &index_scratch)? else {
                                    return Ok(Word::NULL.into());
                                };
                                cell
                            }
                        };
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
                        if let Some(view) = &members.view
                            && at < view.length()
                        {
                            let element = typed::element_value(view, at as u64);
                            let node = self.json_root(&element)?;
                            if !matches!(node, Node::Undefined) {
                                let name: Vec<u16> = at.to_string().encode_utf16().collect();
                                writer.member(!*wrote);
                                *wrote = true;
                                writer.key(&name);
                                pending = Some(node);
                            }
                        } else {
                            let start = members.view.as_ref().map_or(0, TypedArray::length);
                            let key = &members.keys[at - start];
                            let Some(cell) = self.json_data(*id, key)? else {
                                return Ok(Word::NULL.into());
                            };
                            let node = self.json_node(cell)?;
                            // A member whose value is undefined is left out.
                            if let (Some(name), false) =
                                (key.as_string(), matches!(node, Node::Undefined))
                            {
                                writer.member(!*wrote);
                                *wrote = true;
                                writer.key(name);
                                pending = Some(node);
                            }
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
