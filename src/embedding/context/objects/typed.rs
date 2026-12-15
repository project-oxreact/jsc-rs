// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit Source/JavaScriptCore/API/JSTypedArray.cpp.
// Detached buffer diagnostic from runtime/JSArrayBufferView.cpp.
// See src/embedding/NOTICE for the original terms and paths.

use super::{
    Entry, Failure, MAX_OBJECTS, Object, ObjectRef, OpaqueJSContext, Property, PropertyKey,
    RuntimeValue, Snapshot, Value, Values, date, mutation, value,
};
use crate::buffers::{self, ElementType};
use crate::embedding::{Construction, ExternalBytes, bigint};
use buffers::host::{External, HostBuffer as Storage};
use std::sync::Arc;
#[cfg(test)]
use std::sync::atomic::Ordering;

// Match the interpreter's per-buffer and total live storage limits.
// Bound empty buffers and views as well as their backing allocations.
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
    // DataViews have a byte range but no integer-indexed elements.
    pub kind: Option<ElementType>,
    pub offset: usize,
    pub length: usize,
    pub tracking: bool,
}

const DETACHED: Construction = Construction::ThrowTypeError(
    "Underlying ArrayBuffer has been detached from the view or out-of-bounds",
);

// Registrations in one group may overlap without sharing a HostBuffer.
// VM workers do not hold the group lock when they access backing bytes.
// Serialize the actual pointer copies only, never a callback or a VM call.
static EXTERNAL_ACCESS: std::sync::Mutex<()> = std::sync::Mutex::new(());

impl External for ExternalBytes {
    fn base(&self) -> *mut std::ffi::c_void {
        self.base()
    }

    fn read(&mut self, offset: usize, out: &mut [u8]) {
        let _guard = EXTERNAL_ACCESS.lock().unwrap_or_else(|e| e.into_inner());
        self.read(offset, out).expect("checked host backing range");
    }

    fn write(&mut self, offset: usize, input: &[u8]) {
        let _guard = EXTERNAL_ACCESS.lock().unwrap_or_else(|e| e.into_inner());
        self.write(offset, input)
            .expect("checked host backing range");
    }
}

fn owned(length: usize, initial: Option<Vec<u8>>) -> Result<Arc<Storage>, Failure> {
    if length > MAX_BUFFER_BYTES {
        return Err(Failure::Execution);
    }
    let mut bytes = initial.unwrap_or_default();
    bytes
        .try_reserve_exact(length - bytes.len())
        .map_err(|_| Failure::Execution)?;
    bytes.resize(length, 0);
    Storage::owned(&mut bytes, None, false).ok_or(Failure::Execution)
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
            // Apply the same budget to external allocations, without
            // ever accessing the padding charged for accounting.
            self.bytes += storage.capacity.div_ceil(8).max(1) * 8;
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
    fn width(self) -> usize {
        self.kind.map_or(1, ElementType::size)
    }

    pub(in crate::embedding) fn byte_length(self) -> usize {
        self.length * self.width()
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
            kind: Some(kind),
            offset,
            length,
            tracking: false,
        })
    }
}

impl Snapshot<'_> {
    pub(super) fn snapshot_typed(
        &mut self,
        object: &ObjectRef,
        keys: &mut Vec<PropertyKey>,
    ) -> Result<Option<Typed>, Failure> {
        if !object.is_typed() {
            return Ok(None);
        }
        if self.live.is_some() {
            if object.is_array_buffer() {
                return object
                    .embedding_buffer()
                    .map(Typed::Buffer)
                    .map(Some)
                    .ok_or(Failure::Unsupported);
            }
            let (view, parent) = object.embedding_view().ok_or(Failure::Unsupported)?;
            return Ok(Some(Typed::View(View {
                buffer: self.object(parent)?,
                kind: view.kind,
                offset: view.offset,
                length: view.length.unwrap_or(0),
                tracking: view.length.is_none(),
            })));
        }
        if object.is_array_buffer() {
            let bytes = object.fixed_buffer_bytes().ok_or(Failure::Unsupported)?;
            return Ok(Some(Typed::Buffer(owned(bytes.len(), Some(bytes))?)));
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
            kind: Some(kind),
            offset,
            length,
            tracking: false,
        })))
    }

    fn insert_typed(&mut self, typed: Typed) -> Result<usize, Failure> {
        let id = self.object_id()?;
        let mut properties = self.prototypes.properties(false);
        if matches!(typed, Typed::View(_)) {
            properties.prototype = Some(self.prototypes.typed_array);
        }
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
        let values = self.values.lock().ok()?;
        match typed(values.get(&id))? {
            Typed::View(v) => Some(Typed::View(v.current(buffer(&values, v.buffer).ok()?))),
            b => Some(b.clone()),
        }
    }

    pub(in crate::embedding) fn make_typed(
        &self,
        kind: ElementType,
        length: usize,
    ) -> Result<usize, Failure> {
        let size = length
            .checked_mul(kind.size())
            .filter(|&size| size <= MAX_BUFFER_BYTES);
        let Some(size) = size else {
            return Err(self.range_error("Out of memory"));
        };
        self.publish_buffer(owned(size, None)?, Some(kind))
    }

    pub(in crate::embedding) fn make_external(
        &self,
        bytes: ExternalBytes,
        kind: Option<ElementType>,
    ) -> Result<Construction, Failure> {
        let length = bytes.length();
        if length > MAX_BUFFER_BYTES || (bytes.base().is_null() && length != 0) {
            return Err(Failure::Execution);
        }
        if bytes.base().is_null() && kind.is_some() {
            return Ok(DETACHED);
        }
        let storage = Storage::external(Box::new(bytes), length);
        self.publish_buffer(storage, kind).map(Construction::Object)
    }

    fn publish_buffer(
        &self,
        storage: Arc<Storage>,
        kind: Option<ElementType>,
    ) -> Result<usize, Failure> {
        let mut graph = Snapshot::new(self.prototypes);
        // Pin through publication. On failure the last Arc drops here,
        // after publish has released the heap and registry locks. On
        // success the group owns the backing and views carry only its ID.
        let id = graph.insert_typed(Typed::Buffer(storage.clone()))?;
        let root = match kind {
            Some(kind) => {
                graph.insert_typed(Typed::View(View::new(id, storage.length(), kind, None)?))?
            }
            None => id,
        };
        self.publish(graph, root)
    }

    pub(in crate::embedding) fn make_view(
        &self,
        id: usize,
        kind: ElementType,
        range: Option<(usize, usize)>,
    ) -> Result<Construction, Failure> {
        let Some(Typed::Buffer(storage)) = self.typed(id) else {
            // The reference names this entry point in both of its callers.
            return Ok(Construction::ThrowTypeError(
                "JSObjectMakeTypedArrayWithArrayBuffer expects buffer to be an Array Buffer object",
            ));
        };
        if storage.detached() {
            return Ok(DETACHED);
        }
        if let Some((offset, length)) = range {
            let (size, width) = (storage.length(), kind.size());
            // The reference looks past the end before it looks at alignment.
            if offset <= size && !offset.is_multiple_of(width) {
                return Err(self.range_error("Byte offset is not aligned"));
            }
            if offset > size || length > (size - offset) / width {
                return Err(self.range_error("Length out of range of buffer"));
            }
        }
        let mut graph = Snapshot::new(self.prototypes);
        let mut view = View::new(id, storage.length(), kind, range)?;
        view.tracking = range.is_none() && storage.maximum.is_some();
        let root = graph.insert_typed(Typed::View(view))?;
        self.publish(graph, root).map(Construction::Object)
    }
}

pub(super) enum Key {
    Metadata(Property),
    Index(View, Option<usize>),
}

impl Typed {
    pub(super) fn key_in(&self, values: &Values, key: &[u16]) -> Option<Key> {
        match self {
            Self::View(v) => Self::View(v.resolve(values)?).key(key),
            _ => self.key(key),
        }
    }

    pub(super) fn key(&self, key: &[u16]) -> Option<Key> {
        let named = |s: &str| key.iter().copied().eq(s.encode_utf16());
        let property = match self {
            Self::Buffer(storage) => {
                if named("byteLength") || named("maxByteLength") {
                    Property::Length(storage.length())
                } else if named("detached") {
                    Property::Boolean(storage.detached())
                } else if named("resizable") {
                    Property::Boolean(false)
                } else {
                    return None;
                }
            }
            Self::View(v) => {
                v.kind?;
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
                    Property::Length(v.width())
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
    pub(super) fn resolve(self, values: &Values) -> Option<Self> {
        Some(self.current(buffer(values, self.buffer).ok()?))
    }

    fn current(mut self, backing: &Storage) -> Self {
        let size = backing.length();
        let available = size.saturating_sub(self.offset) / self.width();
        if backing.detached() || self.offset > size || (!self.tracking && self.length > available) {
            self.offset = 0;
            self.length = 0;
        } else if self.tracking {
            self.length = available;
        }
        self
    }

    fn range(self, index: usize) -> Result<std::ops::Range<usize>, Failure> {
        if index >= self.length {
            return Err(Failure::Execution);
        }
        let start = self.offset + index * self.width();
        Ok(start..start + self.width())
    }

    pub(super) fn read(self, values: &Values, index: usize) -> Result<buffers::Value, Failure> {
        let storage = buffer(values, self.buffer)?;
        let mut bytes = [0; 8];
        let range = self.current(storage).range(index)?;
        bytes[..self.width()]
            .copy_from_slice(&storage.access(range, false).ok_or(Failure::Execution)?);
        Ok(buffers::Value::from_native_bytes(
            self.kind.ok_or(Failure::Unsupported)?,
            bytes,
        ))
    }

    pub(super) fn write(
        self,
        values: &Values,
        index: Option<usize>,
        input: usize,
    ) -> Result<(), Failure> {
        // IntegerIndexedElementSet coerces even for an out-of-bounds index.
        let kind = self.kind.ok_or(Failure::Unsupported)?;
        let element = if kind.is_bigint() {
            let input = value(values, input)?;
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
        let storage = buffer(values, self.buffer)?;
        let Ok(range) = self.current(storage).range(index) else {
            return Ok(());
        };
        let encoded = element
            .to_native_bytes(kind)
            .map_err(|_| Failure::Unsupported)?;
        let input = &encoded[..self.width()];
        storage
            .access(range, true)
            .ok_or(Failure::Execution)?
            .copy_from_slice(input);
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
        Typed::View(v) if v.kind.is_none() => text.push_str("[object DataView]"),
        Typed::View(v) => {
            // The built-in toString dispatches through the receiver's join.
            // A shadowing property invalidates the element-joining fast path.
            let join: Vec<_> = "join".encode_utf16().collect();
            if super::Chain::new(values, Some(id)).lookup(&join)?.is_some() {
                return Err(Failure::Unsupported);
            }
            let v = v.current(buffer(values, v.buffer)?);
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

    fn view_handle(result: Result<Construction, Failure>) -> usize {
        let Construction::Object(handle) = result.unwrap() else {
            panic!("unexpected detached buffer")
        };
        handle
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
        let whole = view_handle(other.make_view(b, ElementType::Int32, None));
        assert_eq!(backing(&other, whole), b);
        // The reference throws a RangeError, so each failure hands back an
        // exception, which is not a typed array or buffer.
        for range in [
            (0, usize::MAX),
            (1, 0),
            (16, 0),
            (12, 1),
            (usize::MAX - 3, 2),
        ] {
            let failed = other.make_view(b, ElementType::Int32, Some(range));
            assert!(matches!(failed, Err(Failure::Thrown(_))), "{range:?}");
        }
        // The entry point throws this TypeError itself, with its own name.
        assert!(matches!(
            ctx.make_view(bytes, ElementType::Int8, None),
            Ok(Construction::ThrowTypeError(_))
        ));
        for length in [usize::MAX, MAX_BUFFER_BYTES + 1] {
            let failed = ctx.make_typed(ElementType::Float64, length);
            assert!(matches!(failed, Err(Failure::Thrown(_))));
        }
        let count = ctx.values.lock().unwrap().len();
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
        let alias = view_handle(other.make_view(b, ElementType::Int8, None));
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
    fn failed_external_publication_releases_once_outside_heap_lock() {
        use std::{ffi::c_void, sync::atomic::AtomicUsize};
        static CALLBACKS: AtomicUsize = AtomicUsize::new(0);

        extern "C" fn reenter(_: *mut c_void, token: *mut c_void) {
            // These operations require both registries and the same heap.
            if let Some(ctx) = OpaqueJSContext::lookup(token.addr())
                && ctx.make_object(None).is_ok()
            {
                CALLBACKS.fetch_add(1, Ordering::Relaxed);
            }
        }

        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let before = {
            let mut values = ctx.values.lock().unwrap();
            values.typed_objects = MAX_OBJECTS;
            values.len()
        };
        let bytes = ExternalBytes::detached_for_test(reenter, id);
        assert_eq!(ctx.make_external(bytes, None), Err(Failure::Execution));
        assert_eq!(CALLBACKS.load(Ordering::Relaxed), 1);
        {
            let values = ctx.values.lock().unwrap();
            assert_eq!(values.len(), before + 1); // only reenter's ordinary object
            assert_eq!(
                (values.typed_objects, values.buffer_bytes),
                (MAX_OBJECTS, 0)
            );
        }
        drop(ctx);
        OpaqueJSContext::release(id);
        assert_eq!(CALLBACKS.load(Ordering::Relaxed), 1);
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
        let alias = view_handle(ctx.make_view(b, ElementType::Uint8, None));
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
        let unsigned = view_handle(ctx.make_view(b, ElementType::BigUint64, None));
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
    fn typed_prototypes_keep_identity_and_reject_replaced_methods() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let store = |source: &str| {
            let Completion::Normal(value) = evaluate(&key(source), 2000).unwrap() else {
                panic!("unexpected throw for {source}");
            };
            ctx.store_result(value)
        };
        let view = store("new Uint8Array(2)").unwrap();
        let prototype = store("Reflect.getPrototypeOf(new Int32Array(1))").unwrap();
        assert_eq!(ctx.prototype(view), Some(prototype));
        assert_ne!(ctx.prototype(backing(&ctx, view)), Some(prototype));
        let before = ctx.values.lock().unwrap().len();
        for source in [
            "let a=new Uint8Array(2); Reflect.getPrototypeOf(a).values=1; a",
            "let a=new Uint8Array(2); delete Reflect.getPrototypeOf(a)[Symbol.iterator]; a",
            "let a=new Uint8Array(2); Reflect.getPrototypeOf(a).extra=1; a",
        ] {
            assert_eq!(store(source), Err(Failure::Unsupported), "{source}");
        }
        assert_eq!(ctx.values.lock().unwrap().len(), before);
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
