// SPDX-License-Identifier: BSD-3-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from the typed array fast paths of WebKit revision
// 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/jit/JITPropertyAccess.cpp (`emitGenericContiguousPutByVal` and the
//     `JITGetByValGenerator` typed array cases),
//   Source/JavaScriptCore/runtime/JSGenericTypedArrayViewInlines.h
// See src/baseline/WEBKIT-LICENSES for complete original notices and terms.

//! Guarded element access for the Baseline tier.
//!
//! A compiled block hands `a[i]` and `a[i] = v` to the host at their property sites. For a typed
//! array view whose element is a Number these functions answer the access without the generic
//! property path, or say why they cannot, in which case the interpreter runs the instruction and
//! gives exactly the answer it always gave. The guards are the ones the native shell checks
//! before it touches memory: the base is a view, the key is an integer index, the element type
//! is numeric, and the index is inside the view *now* — a detached buffer, a buffer that shrank
//! below the view and a shared buffer that grew are all read from the live buffer on every
//! access, never from a copy taken earlier.
//!
//! Nothing here allocates a cell or calls script. A load produces a Number, so no collection can
//! run between the guard and the answer, and a store converts a Number the way the element type
//! converts it (`ToInt32` wrapping, clamping, rounding to the element width), so nothing
//! observable is skipped. Anything that would convert in script — an object, a string, a
//! boolean, `undefined` — is a miss.

pub(crate) use super::window::{BufferImage, MAX_SPARSE_BYTES, WindowView, window_view};
use super::{Slot, element_value};
use crate::buffers::ElementType;
use crate::interpreter::RuntimeValue as R;

/// The part of a view a site specializes on. A site that sees more than a few of these stops
/// specializing, as a polymorphic inline cache does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewKind {
    pub element: ElementType,
    /// The buffer is a `SharedArrayBuffer`.
    pub shared: bool,
    /// The buffer is resizable or growable, so the length can change under the view.
    pub resizable: bool,
}

/// Why a typed access was not answered here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypedMiss {
    /// The base is not a typed array view.
    NotView,
    /// BigInt elements are cells, not Numbers, and convert through `ToBigInt`.
    BigIntElement,
    /// The key is not an integer index below 2**32 - 1.
    Key,
    /// A stored value is not a Number.
    Value,
    /// The view's buffer is detached.
    Detached,
    /// The index is not inside the view, which is where a shrunk buffer leaves it.
    OutOfBounds,
    /// The realm does not give views the real accessors of the prototype chain.
    NoAccessors,
    /// The script replaced what the lookup of the member would find: an own property of the
    /// view or of a prototype in front of the accessor, a different accessor, or a chain that
    /// does not reach one.
    Shadowed,
}

/// The answer to a typed access.
#[derive(Debug)]
pub enum Typed<T> {
    Hit(T, ViewKind),
    Miss(TypedMiss),
}

/// The index a key names, for a number or a canonical decimal string of at most 32 bits.
fn index_of(key: &R) -> Option<u64> {
    if let Some(number) = key.as_scalar().and_then(|word| word.as_number()) {
        return (number >= 0.0 && number == number.trunc() && number < f64::from(u32::MAX))
            .then_some(number as u64);
    }
    let units = key.as_utf16()?;
    let (first, rest) = units.split_first()?;
    if units.len() > 10 || !(0x30..=0x39).contains(first) || (*first == 0x30 && !rest.is_empty()) {
        return None;
    }
    let mut index = 0u64;
    for &unit in units {
        if !(0x30..=0x39).contains(&unit) {
            return None;
        }
        index = index * 10 + u64::from(unit - 0x30);
    }
    (index < u64::from(u32::MAX)).then_some(index)
}

fn view_of(base: &R) -> Option<crate::buffers::TypedArray> {
    let R::Object(object) = base else {
        return None;
    };
    match object.typed_slot()? {
        Slot::View(view) => Some(view),
        _ => None,
    }
}

fn kind_of(view: &crate::buffers::TypedArray) -> ViewKind {
    let buffer = view.buffer();
    ViewKind {
        element: view.element_type(),
        shared: buffer.is_shared(),
        resizable: buffer.is_resizable() || buffer.max_byte_length().is_some(),
    }
}

/// Why `index` is not inside `view`.
fn outside(view: &crate::buffers::TypedArray) -> TypedMiss {
    if view.is_detached() {
        TypedMiss::Detached
    } else {
        TypedMiss::OutOfBounds
    }
}

/// The members of a view that its prototype's accessors answer with a Number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewMember {
    Length,
    ByteLength,
    ByteOffset,
}

impl ViewMember {
    /// The member a property name selects.
    pub fn named(units: &[u16]) -> Option<Self> {
        match String::from_utf16(units).ok()?.as_str() {
            "length" => Some(Self::Length),
            "byteLength" => Some(Self::ByteLength),
            "byteOffset" => Some(Self::ByteOffset),
            _ => None,
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Length => "length",
            Self::ByteLength => "byteLength",
            Self::ByteOffset => "byteOffset",
        }
    }
}

/// The most prototypes a lookup of a view member walks before it gives up.
const MAX_CHAIN: usize = 8;

/// `base.length`, `base.byteLength` and `base.byteOffset` for a typed array view, answered when
/// the lookup would find the realm's own accessor: no own property of the view or of a prototype
/// in front of it has the name, and the first one that does is the accessor the realm installed.
/// The walk is made on every access, so a property the script defines afterwards, a prototype it
/// swaps or an accessor it redefines is seen by the next one, with nothing cached that could go
/// stale. The answer is what the accessor's own body gives, over the live buffer.
pub fn view_member_load(base: &R, member: ViewMember) -> Typed<R> {
    use crate::property::{Property, PropertyKey};
    let Some(view) = view_of(base) else {
        return Typed::Miss(TypedMiss::NotView);
    };
    // The members do not depend on the element type, so a site that reads them does not
    // specialize on it.
    let kind = ViewKind {
        element: ElementType::Uint8,
        ..kind_of(&view)
    };
    let R::Object(object) = base else {
        return Typed::Miss(TypedMiss::NotView);
    };
    let realm = &object.0.realm;
    if !realm
        .prototypes()
        .is_ok_and(|roots| roots.buffers.is_some())
    {
        return Typed::Miss(TypedMiss::NoAccessors);
    }
    let key = PropertyKey::string(member.name().encode_utf16().collect::<Vec<_>>());
    let mut cursor = object.0.id;
    for step in 0..=MAX_CHAIN {
        match realm.space.get_own_property(cursor, &key) {
            Ok(None) => {}
            Ok(Some(Property::Accessor { get, .. }))
                if step > 0 && realm.is_view_getter(get, member.name()) =>
            {
                return match realm.typed_getter(base, member.name()) {
                    Some(value) => Typed::Hit(value, kind),
                    None => Typed::Miss(TypedMiss::Shadowed),
                };
            }
            _ => return Typed::Miss(TypedMiss::Shadowed),
        }
        match realm.space.get_prototype_of(cursor) {
            Ok(Some(next)) => cursor = next,
            _ => return Typed::Miss(TypedMiss::Shadowed),
        }
    }
    Typed::Miss(TypedMiss::Shadowed)
}

impl crate::interpreter::Realm {
    /// Whether `function` is the accessor this realm installed for the view member `name`.
    fn is_view_getter(&self, function: crate::objects::Value, name: &str) -> bool {
        matches!(
            self.collection_functions.borrow().get(&function),
            Some((_, super::super::CollectionFunction::TypedGetter(installed))) if *installed == name
        )
    }
}

/// `base[key]` for a Number element of a typed array view.
pub fn element_load(base: &R, key: &R) -> Typed<R> {
    let Some(view) = view_of(base) else {
        return Typed::Miss(TypedMiss::NotView);
    };
    let kind = kind_of(&view);
    if kind.element.is_bigint() {
        return Typed::Miss(TypedMiss::BigIntElement);
    }
    let Some(index) = index_of(key) else {
        return Typed::Miss(TypedMiss::Key);
    };
    if index >= view.length() as u64 {
        return Typed::Miss(outside(&view));
    }
    Typed::Hit(element_value(&view, index), kind)
}

/// `base[key] = value` for a Number element of a typed array view and a Number value.
pub fn element_store(base: &R, key: &R, value: &R) -> Typed<()> {
    let Some(view) = view_of(base) else {
        return Typed::Miss(TypedMiss::NotView);
    };
    let kind = kind_of(&view);
    if kind.element.is_bigint() {
        return Typed::Miss(TypedMiss::BigIntElement);
    }
    let Some(index) = index_of(key) else {
        return Typed::Miss(TypedMiss::Key);
    };
    let Some(number) = value.as_scalar().and_then(|word| word.as_number()) else {
        return Typed::Miss(TypedMiss::Value);
    };
    if index >= view.length() as u64 {
        return Typed::Miss(outside(&view));
    }
    match view.set_number(index, number) {
        Ok(()) => Typed::Hit((), kind),
        Err(_) => Typed::Miss(TypedMiss::Value),
    }
}
