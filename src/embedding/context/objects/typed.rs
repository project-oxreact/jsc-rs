// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit Source/JavaScriptCore/API/JSTypedArray.cpp.
// See src/embedding/NOTICE for the original terms and paths.

use super::{
    Entry, Failure, MAX_OBJECTS, Object, ObjectRef, OpaqueJSContext, Property, PropertyKey,
    RuntimeValue, Snapshot, Value, Values, date, mutation, value,
};
use crate::buffers::{self, ElementType};
use crate::embedding::bigint;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

// Match the interpreter's per-buffer and total live storage limits. A group
// cannot collect individual cells, so also bound empty buffers and views.
const MAX_BUFFER_BYTES: usize = 1 << 24;
const MAX_GROUP_BYTES: usize = 1 << 27;

#[derive(Clone, Debug)]
pub(in crate::embedding) enum Typed {
    Buffer(Arc<Storage>),
    View(View),
}

#[derive(Clone, Copy, Debug)]
pub(in crate::embedding) struct View {
    pub buffer: usize,
    pub kind: ElementType,
    pub offset: usize,
    pub length: usize,
}

// One stable, naturally aligned allocation, including for empty buffers.
// Every supported element is aligned and fits entirely within one word.
// Atomic interior mutability permits a writable C pointer without creating
// any Rust references to mutable bytes. API access uses the group lock.
// Clients must synchronize raw access, which is non-atomic.
#[derive(Debug)]
pub(in crate::embedding) struct Storage {
    pub length: usize,
    words: Vec<AtomicU64>,
}

impl Storage {
    fn new(length: usize, initial: Option<&[u8]>) -> Result<Arc<Self>, Failure> {
        if length > MAX_BUFFER_BYTES {
            return Err(Failure::Execution);
        }
        let count = length.div_ceil(8).max(1);
        let mut words = Vec::new();
        words
            .try_reserve_exact(count)
            .map_err(|_| Failure::Execution)?;
        if let Some(bytes) = initial {
            for chunk in bytes.chunks(8) {
                let mut word = [0; 8];
                word[..chunk.len()].copy_from_slice(chunk);
                words.push(AtomicU64::new(u64::from_ne_bytes(word)));
            }
        }
        words.resize_with(count, || AtomicU64::new(0));
        Ok(Arc::new(Self { length, words }))
    }

    pub(in crate::embedding) fn base(&self) -> *mut std::ffi::c_void {
        // Derive provenance from the entire allocation, not just word zero.
        self.words.as_ptr().cast_mut().cast()
    }

    fn word(&self, address: usize) -> Result<&AtomicU64, Failure> {
        self.words.get(address / 8).ok_or(Failure::Execution)
    }
}

#[derive(Default)]
pub(super) struct Budget {
    bytes: usize,
    objects: usize,
}

impl Budget {
    pub(super) fn add(&mut self, typed: &Typed) -> Result<(), Failure> {
        self.objects += 1;
        if let Typed::Buffer(storage) = typed {
            self.bytes += storage.words.len() * 8;
        }
        self.check(0, 0)
    }

    fn check(&self, bytes: usize, objects: usize) -> Result<(), Failure> {
        if self.bytes + bytes > MAX_GROUP_BYTES || self.objects + objects > MAX_OBJECTS {
            return Err(Failure::Execution);
        }
        Ok(())
    }

    pub(super) fn totals(self, values: &Values) -> Result<(usize, usize), Failure> {
        self.check(values.buffer_bytes, values.typed_objects)?;
        Ok((
            values.buffer_bytes + self.bytes,
            values.typed_objects + self.objects,
        ))
    }
}

fn typed(entry: Option<&Entry>) -> Option<&Typed> {
    mutation::data(entry)?.1.typed.as_ref()
}

fn buffer(values: &Values, id: usize) -> Result<&Storage, Failure> {
    match typed(values.get(&id)) {
        Some(Typed::Buffer(bytes)) => Ok(bytes),
        _ => Err(Failure::Unsupported),
    }
}

impl View {
    pub(in crate::embedding) fn byte_length(self) -> usize {
        self.length * self.kind.size()
    }

    fn new(
        buffer: usize,
        size: usize,
        kind: ElementType,
        range: Option<(usize, usize)>,
    ) -> Result<Self, Failure> {
        let width = kind.size();
        // The whole-buffer C entry point drops a trailing partial element.
        let (offset, length) = range.unwrap_or((0, size / width));
        if !offset.is_multiple_of(width) || offset > size || length > (size - offset) / width {
            return Err(Failure::Execution);
        }
        Ok(Self {
            buffer,
            kind,
            offset,
            length,
        })
    }
}

impl Snapshot {
    pub(super) fn snapshot_typed(
        &mut self,
        object: &ObjectRef,
        keys: &mut Vec<PropertyKey>,
    ) -> Result<Option<Typed>, Failure> {
        if !object.is_typed() {
            return Ok(None);
        }
        if object.is_array_buffer() {
            let bytes = object.fixed_buffer_bytes().ok_or(Failure::Unsupported)?;
            return Ok(Some(Typed::Buffer(Storage::new(
                bytes.len(),
                Some(&bytes),
            )?)));
        }
        let (kind, offset, length, edge) =
            object.fixed_view_layout().ok_or(Failure::Unsupported)?;
        if kind == ElementType::Float16 {
            return Err(Failure::Unsupported);
        }
        let RuntimeValue::Object(parent) =
            object.own_data(&edge).map_err(|_| Failure::Unsupported)?
        else {
            return Err(Failure::Unsupported);
        };
        if !parent.is_array_buffer() {
            return Err(Failure::Unsupported);
        }
        keys.retain(|key| *key != edge);
        // The interpreter already checked this fixed layout. Following its
        // private edge through object() deduplicates all aliases and cycles.
        Ok(Some(Typed::View(View {
            buffer: self.object(parent)?,
            kind,
            offset,
            length,
        })))
    }

    fn insert_typed(&mut self, typed: Typed) -> Result<usize, Failure> {
        let id = self.object_id()?;
        let mut properties = self.prototypes.properties(false);
        properties.typed = Some(typed);
        let object = Object::Data {
            id,
            array: false,
            properties: Box::new(properties),
        };
        self.entries.insert(id, Value::Object(Arc::new(object)));
        Ok(id)
    }
}

impl OpaqueJSContext {
    pub(in crate::embedding) fn typed(&self, id: usize) -> Option<Typed> {
        typed(self.values.lock().ok()?.get(&id)).cloned()
    }

    pub(in crate::embedding) fn make_typed(
        &self,
        kind: ElementType,
        length: usize,
    ) -> Result<usize, Failure> {
        let size = length.checked_mul(kind.size()).ok_or(Failure::Execution)?;
        let mut graph = Snapshot::new(self.prototypes);
        let id = graph.insert_typed(Typed::Buffer(Storage::new(size, None)?))?;
        let root = graph.insert_typed(Typed::View(View::new(id, size, kind, None)?))?;
        self.publish(graph, root)
    }

    pub(in crate::embedding) fn make_view(
        &self,
        id: usize,
        kind: ElementType,
        range: Option<(usize, usize)>,
    ) -> Result<usize, Failure> {
        let Some(Typed::Buffer(storage)) = self.typed(id) else {
            return Err(Failure::Unsupported);
        };
        let mut graph = Snapshot::new(self.prototypes);
        let view = View::new(id, storage.length, kind, range)?;
        let root = graph.insert_typed(Typed::View(view))?;
        self.publish(graph, root)
    }
}

pub(super) enum Key {
    Metadata(Property),
    Index(View, Option<usize>),
}

impl Typed {
    pub(super) fn key(&self, key: &[u16]) -> Option<Key> {
        let named = |s: &str| key.iter().copied().eq(s.encode_utf16());
        let property = match self {
            Self::Buffer(storage) => {
                if named("byteLength") || named("maxByteLength") {
                    Property::Length(storage.length)
                } else if named("resizable") || named("detached") {
                    Property::Boolean(false)
                } else {
                    return None;
                }
            }
            Self::View(v) => {
                if let Some(i) = crate::property::parse_array_index(key) {
                    let i = i as usize;
                    return Some(Key::Index(*v, (i < v.length).then_some(i)));
                }
                if named("buffer") {
                    Property::Handle(v.buffer)
                } else if named("length") {
                    Property::Length(v.length)
                } else if named("byteLength") {
                    Property::Length(v.byte_length())
                } else if named("byteOffset") {
                    Property::Length(v.offset)
                } else if named("BYTES_PER_ELEMENT") {
                    Property::Length(v.kind.size())
                } else {
                    // Other canonical numeric names (-0, NaN, fractions,
                    // negative and oversized indices) never become expandos.
                    if named("-0")
                        || (key.len() <= 25
                            && named(&crate::number_format::to_string(crate::number::to_number(
                                key,
                            ))))
                    {
                        return Some(Key::Index(*v, None));
                    }
                    return None;
                }
            }
        };
        Some(Key::Metadata(property))
    }
}

impl View {
    fn address(self, index: usize) -> Result<(usize, std::ops::Range<usize>), Failure> {
        if index >= self.length {
            return Err(Failure::Execution);
        }
        let start = self.offset + index * self.kind.size();
        let within = start % 8;
        Ok((start, within..within + self.kind.size()))
    }

    pub(super) fn read(self, values: &Values, index: usize) -> Result<buffers::Value, Failure> {
        let (address, range) = self.address(index)?;
        let word = buffer(values, self.buffer)?
            .word(address)?
            .load(Ordering::Relaxed);
        let mut bytes = [0; 8];
        bytes[..self.kind.size()].copy_from_slice(&word.to_ne_bytes()[range]);
        Ok(buffers::Value::from_native_bytes(self.kind, bytes))
    }

    pub(super) fn write(
        self,
        values: &Values,
        index: Option<usize>,
        input: usize,
    ) -> Result<(), Failure> {
        // IntegerIndexedElementSet coerces even for an out-of-bounds index.
        let element = if self.kind.is_bigint() {
            let input = match value(values, input)? {
                Value::Object(object) => object.unbox()?,
                v => v,
            };
            let bits = match input {
                Value::Boolean(b) => u64::from(*b),
                Value::String(text) => bigint::low_bits(&bigint::parse(text)?)?,
                Value::BigInt(n) => bigint::low_bits(n)?,
                _ => return Err(Failure::Unsupported),
            };
            buffers::Value::BigUint64(bits)
        } else {
            buffers::Value::Number(date::number(values, input)?)
        };
        let Some(index) = index else { return Ok(()) };
        let (address, range) = self.address(index)?;
        let encoded = element
            .to_native_bytes(self.kind)
            .map_err(|_| Failure::Unsupported)?;
        let word = buffer(values, self.buffer)?.word(address)?;
        let mut bytes = word.load(Ordering::Relaxed).to_ne_bytes();
        bytes[range].copy_from_slice(&encoded[..self.kind.size()]);
        word.store(u64::from_ne_bytes(bytes), Ordering::Relaxed);
        Ok(())
    }
}

impl OpaqueJSContext {
    pub(super) fn element_handle(&self, element: buffers::Value) -> Option<usize> {
        use crate::bigint::BigInt;
        let n = match element {
            buffers::Value::Number(n) => {
                return self.immediate(crate::values::ValueBits::from_number_purified(n));
            }
            buffers::Value::BigInt64(n) => BigInt::from_i64(n),
            buffers::Value::BigUint64(n) => BigInt::from_u64(n),
        };
        self.allocate(Value::BigInt(Arc::new(n)))
    }
}

pub(super) fn primitive(values: &Values, id: usize) -> Result<Option<Value>, Failure> {
    let Some(typed) = typed(values.get(&id)) else {
        return Ok(None);
    };
    let to_string: Vec<_> = "toString".encode_utf16().collect();
    if super::Chain::new(values, Some(id))
        .lookup(&to_string)?
        .is_some()
    {
        return Err(Failure::Unsupported);
    }
    let mut text = String::new();
    match typed {
        Typed::Buffer(_) => text.push_str("[object ArrayBuffer]"),
        Typed::View(v) => {
            // The built-in toString dispatches through the receiver's join.
            // A shadowing property invalidates the element-joining fast path.
            let join: Vec<_> = "join".encode_utf16().collect();
            if super::Chain::new(values, Some(id)).lookup(&join)?.is_some() {
                return Err(Failure::Unsupported);
            }
            if v.length > 1 << 16 {
                return Err(Failure::Execution);
            }
            for index in 0..v.length {
                if index != 0 {
                    text.push(',');
                }
                let item = match v.read(values, index)? {
                    buffers::Value::Number(n) => crate::number_format::to_string(n),
                    buffers::Value::BigInt64(n) => n.to_string(),
                    buffers::Value::BigUint64(n) => n.to_string(),
                };
                text.push_str(&item);
            }
        }
    }
    Ok(Some(Value::String(text.encode_utf16().collect())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::embedding::{Completion, ValueBits, evaluate};

    fn key(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    fn backing(ctx: &OpaqueJSContext, view: usize) -> usize {
        ctx.get_property(view, &key("buffer")).unwrap()
    }

    #[test]
    fn view_ranges_and_group_limits_fail_atomically() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let peer = OpaqueJSContext::create_in_group(OpaqueJSContext::group(id).unwrap()).unwrap();
        let other = OpaqueJSContext::lookup(peer).unwrap();
        let bytes = ctx.make_typed(ElementType::Uint8, 15).unwrap();
        let b = backing(&ctx, bytes);
        let whole = other.make_view(b, ElementType::Int32, None).unwrap();
        assert_eq!(backing(&other, whole), b);
        let count = ctx.values.lock().unwrap().len();
        for range in [
            (0, usize::MAX),
            (1, 0),
            (16, 0),
            (12, 1),
            (usize::MAX - 3, 2),
        ] {
            assert_eq!(
                other.make_view(b, ElementType::Int32, Some(range)),
                Err(Failure::Execution)
            );
        }
        assert_eq!(
            ctx.make_view(bytes, ElementType::Int8, None),
            Err(Failure::Unsupported)
        );
        assert_eq!(
            ctx.make_typed(ElementType::Float64, usize::MAX),
            Err(Failure::Execution)
        );
        assert_eq!(
            ctx.make_typed(ElementType::Int8, MAX_BUFFER_BYTES + 1),
            Err(Failure::Execution)
        );
        {
            let mut values = ctx.values.lock().unwrap();
            assert_eq!(values.len(), count);
            assert_eq!(values.buffer_bytes, 16);
            assert_eq!(values.typed_objects, 3);
            // Simulate a full group without reserving 128 MiB in a test.
            values.buffer_bytes = MAX_GROUP_BYTES;
        }
        assert_eq!(
            other.make_typed(ElementType::Int8, 1),
            Err(Failure::Execution)
        );
        assert_eq!(ctx.values.lock().unwrap().len(), count);
        let alias = other.make_view(b, ElementType::Int8, None).unwrap();
        assert_eq!(backing(&other, alias), b);
        ctx.values.lock().unwrap().typed_objects = MAX_OBJECTS;
        assert_eq!(
            ctx.make_view(b, ElementType::Uint8, None),
            Err(Failure::Execution)
        );
        let values = other.values.lock().unwrap();
        assert_eq!(values.len(), count + 1);
        assert_eq!(values.buffer_bytes, MAX_GROUP_BYTES);
        drop(values);
        OpaqueJSContext::release(id);
        OpaqueJSContext::release(peer);
    }

    #[test]
    fn thrown_view_keeps_one_backing_after_realm_and_context_exit() {
        let id = OpaqueJSContext::create().unwrap();
        let peer = OpaqueJSContext::create_in_group(OpaqueJSContext::group(id).unwrap()).unwrap();
        let (view, weak) = std::thread::spawn(move || {
            let ctx = OpaqueJSContext::lookup(id).unwrap();
            let script = "let b=new ArrayBuffer(24); let v=new Uint32Array(b,8,2); b.view=v; v[1]=0x12345678; throw v";
            let Completion::Thrown(v) = evaluate(&key(script), 1000).unwrap() else {
                panic!("expected throw");
            };
            let view = ctx.store_result(v).unwrap();
            let b = backing(&ctx, view);
            let Some(Typed::Buffer(storage)) = ctx.typed(b) else {panic!("missing backing")};
            assert_eq!(ctx.protect(view, true), Some(1));
            OpaqueJSContext::release(id);
            (view, Arc::downgrade(&storage))
        }).join().unwrap();
        let ctx = OpaqueJSContext::lookup(peer).unwrap();
        let b = backing(&ctx, view);
        assert_eq!(ctx.get_property(b, &key("view")), Ok(view));
        let alias = ctx.make_view(b, ElementType::Uint8, None).unwrap();
        let number = |v, k| {
            ctx.to_number(ctx.get_property(v, &key(k)).unwrap())
                .unwrap()
        };
        assert_eq!(number(alias, "13"), 0x56 as f64);
        let byte = ctx.immediate(ValueBits::from_i32(255)).unwrap();
        ctx.set_property(alias, &key("13"), byte, 0).unwrap();
        assert_eq!(number(view, "1"), 0x1234ff78 as f64);
        assert_eq!(ctx.values.lock().unwrap().buffer_bytes, 24);
        assert!(weak.upgrade().is_some());
        drop(ctx);
        OpaqueJSContext::release(peer);
        assert!(weak.upgrade().is_none());
    }

    #[test]
    fn typed_index_rules_and_bigint_aliases() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let signed = ctx.make_typed(ElementType::BigInt64, 2).unwrap();
        let b = backing(&ctx, signed);
        let unsigned = ctx.make_view(b, ElementType::BigUint64, None).unwrap();
        let text = ctx
            .allocate(Value::String(key("18446744073709551615").into()))
            .unwrap();
        ctx.set_property(signed, &key("0"), text, 0).unwrap();
        let item = ctx.get_property(unsigned, &key("0")).unwrap();
        assert_eq!(ctx.to_uint64(item), Ok(u64::MAX));
        assert_eq!(
            ctx.to_number(ctx.get_property(signed, &key("0")).unwrap()),
            Ok(-1.0)
        );
        let number = ctx.immediate(ValueBits::from_i32(1)).unwrap();
        assert_eq!(
            ctx.set_property(signed, &key("0"), number, 0),
            Err(Failure::Unsupported)
        );
        for name in ["-0", "-1", "2", "1.25", "NaN", "Infinity", "4294967295"] {
            ctx.set_property(signed, &key(name), item, 0).unwrap();
            assert!(!ctx.has_property(signed, &key(name)));
            assert_eq!(ctx.delete_property(signed, &key(name)), Ok(true));
        }
        ctx.set_property(signed, &key("01"), number, 0).unwrap();
        assert_eq!(ctx.get_property(signed, &key("01")), Ok(number));
        assert_eq!(ctx.delete_property(signed, &key("0")), Ok(false));
        assert_eq!(ctx.stringify_json(signed, 0), Err(Failure::Unsupported));
        OpaqueJSContext::release(id);
    }

    #[test]
    fn failed_script_snapshot_publishes_no_backing() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let before = ctx.values.lock().unwrap().len();
        let Completion::Normal(v) = evaluate(
            &key("[new ArrayBuffer(8,{maxByteLength:16}),new Int16Array(4)]"),
            1000,
        )
        .unwrap() else {
            panic!("expected an array");
        };
        assert_eq!(ctx.store_result(v), Err(Failure::Unsupported));
        let values = ctx.values.lock().unwrap();
        assert_eq!(values.len(), before);
        assert_eq!((values.typed_objects, values.buffer_bytes), (0, 0));
        drop(values);
        OpaqueJSContext::release(id);
    }
}
