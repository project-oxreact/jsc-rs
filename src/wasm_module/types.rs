// SPDX-License-Identifier: BSD-3-Clause
//! Type definitions of the type section, the subtype relation on value types,
//! and the registry that gives structurally identical recursion groups one
//! identity. The rules follow `WasmSectionParser.cpp` and `WasmFormat.h` of
//! WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use super::ValType;
use crate::wasm::Reader;

/// A heap type of the garbage collection proposal that [`ValType`] has no
/// variant of its own for. A concrete index is a canonical type index of the
/// module.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GcHeap {
    Any,
    Eq,
    I31,
    Struct,
    Array,
    None,
    NoFunc,
    NoExtern,
    /// Only for `(ref noexn)`: [`ValType`] has variants for the other
    /// exception references.
    NoExn,
    StructType(u32),
    ArrayType(u32),
}

/// Every heap type, as the subtype relation sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Heap {
    Func,
    /// A concrete function type.
    FuncType(u32),
    Extern,
    Exn,
    NoExn,
    Gc(GcHeap),
}

/// A struct field's or array element's storage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Storage {
    I8,
    I16,
    Value(ValType),
}

impl Storage {
    /// The type of the operand that reads or writes it.
    pub fn unpacked(self) -> ValType {
        match self {
            Storage::I8 | Storage::I16 => ValType::I32,
            Storage::Value(ty) => ty,
        }
    }

    pub fn is_packed(self) -> bool {
        matches!(self, Storage::I8 | Storage::I16)
    }

    pub fn is_defaultable(self) -> bool {
        self.unpacked().is_defaultable()
    }

    /// The bytes one element takes in a data segment, for numeric storage.
    pub fn bytes(self) -> usize {
        match self {
            Storage::I8 => 1,
            Storage::I16 => 2,
            Storage::Value(ValType::I32 | ValType::F32) => 4,
            Storage::Value(ValType::V128) => 16,
            Storage::Value(_) => 8,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Field {
    pub storage: Storage,
    pub mutable: bool,
}

/// What a type index defines. A function type's signature is in
/// [`super::Module::type_signatures`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Composite {
    Func,
    Struct(Vec<Field>),
    Array(Field),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeDef {
    pub composite: Composite,
    /// The declared supertype, as a canonical type index.
    pub supertype: Option<u32>,
    pub is_final: bool,
}

impl TypeDef {
    pub fn is_func(&self) -> bool {
        matches!(self.composite, Composite::Func)
    }

    pub fn fields(&self) -> Option<&[Field]> {
        match &self.composite {
            Composite::Struct(fields) => Some(fields),
            _ => None,
        }
    }

    pub fn element(&self) -> Option<Field> {
        match self.composite {
            Composite::Array(field) => Some(field),
            _ => None,
        }
    }
}

/// The deepest chain of supertypes a type may have (`maxSubtypeDepth`).
pub(crate) const MAX_SUBTYPE_DEPTH: usize = 63;

/// Whether the type at `sub` is `sup` or declares it, directly or not.
pub(crate) fn declares(mut sub: u32, sup: u32, types: &[TypeDef]) -> bool {
    // A supertype always has a smaller index, so this ends.
    loop {
        if sub == sup {
            return true;
        }
        match types.get(sub as usize).and_then(|ty| ty.supertype) {
            Some(parent) if parent < sub => sub = parent,
            _ => return false,
        }
    }
}

/// Whether every value of heap type `sub` is one of `sup`.
pub(crate) fn heap_matches(sub: Heap, sup: Heap, types: &[TypeDef]) -> bool {
    use GcHeap as G;
    use Heap::*;
    if sub == sup {
        return true;
    }
    match (sub, sup) {
        (FuncType(_), Func) => true,
        (FuncType(a), FuncType(b)) => declares(a, b, types),
        (Gc(G::NoFunc), Func | FuncType(_)) => true,
        (Gc(G::NoExtern), Extern) => true,
        (NoExn, Exn) => true,
        (Gc(sub), Gc(sup)) => {
            let internal = !matches!(sup, G::NoFunc | G::NoExtern | G::NoExn);
            match (sub, sup) {
                (G::None, _) => internal,
                (G::Eq | G::I31 | G::Struct | G::Array, G::Any) => true,
                (G::I31 | G::Struct | G::Array, G::Eq) => true,
                (G::StructType(_) | G::ArrayType(_), G::Any | G::Eq) => true,
                (G::StructType(_), G::Struct) | (G::ArrayType(_), G::Array) => true,
                (G::StructType(a), G::StructType(b)) | (G::ArrayType(a), G::ArrayType(b)) => {
                    declares(a, b, types)
                }
                _ => false,
            }
        }
        _ => false,
    }
}

/// The shorthand byte, as a signed 7 bit value, of an abstract heap type.
fn abstract_heap(code: i32) -> Option<Heap> {
    Some(match code {
        -12 => Heap::NoExn,
        -13 => Heap::Gc(GcHeap::NoFunc),
        -14 => Heap::Gc(GcHeap::NoExtern),
        -15 => Heap::Gc(GcHeap::None),
        -16 => Heap::Func,
        -17 => Heap::Extern,
        -18 => Heap::Gc(GcHeap::Any),
        -19 => Heap::Gc(GcHeap::Eq),
        -20 => Heap::Gc(GcHeap::I31),
        -21 => Heap::Gc(GcHeap::Struct),
        -22 => Heap::Gc(GcHeap::Array),
        -23 => Heap::Exn,
        _ => None?,
    })
}

/// Reads a heap type immediate (`parseHeapType`). `concrete` answers for a
/// type index, or `None` when the index may not be named here.
pub(crate) fn read_heap_type(
    reader: &mut Reader<'_>,
    concrete: impl FnOnce(u32) -> Option<Heap>,
) -> Option<Heap> {
    let code = reader.parse_var_int32()?;
    match u32::try_from(code) {
        Ok(index) => concrete(index),
        Err(_) => abstract_heap(code),
    }
}

/// Whether the signed 7 bit value `kind` begins a value type.
pub(crate) fn begins_value_type(kind: i8) -> bool {
    matches!(kind, -5..=-1 | -23..=-12 | -28 | -29)
}

/// Reads a value type (`parseValueType`). `v128` is not a type with SIMD
/// disabled.
pub(crate) fn read_value_type(
    reader: &mut Reader<'_>,
    concrete: impl FnOnce(u32) -> Option<Heap>,
) -> Option<ValType> {
    let kind = reader.parse_int7()?;
    Some(match kind {
        -1 => ValType::I32,
        -2 => ValType::I64,
        -3 => ValType::F32,
        -4 => ValType::F64,
        -5 if crate::wasm::simd_enabled() => ValType::V128,
        // `(ref null ...)` and `(ref ...)`, followed by a heap type.
        -28 | -29 => ValType::reference(kind == -29, read_heap_type(reader, concrete)?),
        _ => ValType::reference(true, abstract_heap(i32::from(kind))?),
    })
}

/// What a canonical identity is.
#[derive(Clone, Copy)]
struct Entry {
    parent: Option<u32>,
}

#[derive(Default)]
struct Registry {
    groups: HashMap<Vec<u64>, u32>,
    entries: Vec<Entry>,
}

static REGISTRY: Mutex<Option<Registry>> = Mutex::new(None);

fn registry() -> MutexGuard<'static, Option<Registry>> {
    // Every update leaves the registry whole.
    REGISTRY.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A supertype of a member of a group being interned.
#[derive(Clone, Copy)]
pub(crate) enum Parent {
    /// The member of the same group at this position.
    Member(u32),
    /// An identity interned earlier.
    Id(u32),
}

/// The identity of the first type of the recursion group that `key` spells;
/// the others follow it. Equal keys give equal identities, for the life of the
/// process.
pub(crate) fn intern(key: Vec<u64>, parents: &[Option<Parent>]) -> u32 {
    let mut guard = registry();
    let registry = guard.get_or_insert_with(Registry::default);
    if let Some(&base) = registry.groups.get(&key) {
        return base;
    }
    let base = registry.entries.len() as u32;
    for parent in parents {
        let parent = parent.map(|parent| match parent {
            Parent::Member(position) => base + position,
            Parent::Id(id) => id,
        });
        registry.entries.push(Entry { parent });
    }
    registry.groups.insert(key, base);
    base
}

/// Whether the type with identity `sub` is `sup` or a declared subtype of it.
pub(crate) fn is_subtype_id(mut sub: u32, sup: u32) -> bool {
    let guard = registry();
    loop {
        if sub == sup {
            return true;
        }
        match guard
            .as_ref()
            .and_then(|registry| registry.entries.get(sub as usize))
            .and_then(|entry| entry.parent)
        {
            Some(parent) => sub = parent,
            None => return false,
        }
    }
}

/// Appends a spelling of `ty` to a group key. `member` answers the position of
/// a type index within the group, or its identity outside it.
pub(crate) fn spell(key: &mut Vec<u64>, ty: ValType, member: &impl Fn(u32) -> (bool, u32)) {
    let code = |heap: Heap| match heap {
        Heap::Func => (0, None),
        Heap::FuncType(i) => (1, Some(i)),
        Heap::Extern => (2, None),
        Heap::Exn => (3, None),
        Heap::NoExn => (4, None),
        Heap::Gc(gc) => match gc {
            GcHeap::Any => (5, None),
            GcHeap::Eq => (6, None),
            GcHeap::I31 => (7, None),
            GcHeap::Struct => (8, None),
            GcHeap::Array => (9, None),
            GcHeap::None => (10, None),
            GcHeap::NoFunc => (11, None),
            GcHeap::NoExtern => (12, None),
            GcHeap::NoExn => (15, None),
            GcHeap::StructType(i) => (13, Some(i)),
            GcHeap::ArrayType(i) => (14, Some(i)),
        },
    };
    match ty.heap() {
        None => key.push(match ty {
            ValType::I32 => 1,
            ValType::I64 => 2,
            ValType::F32 => 3,
            ValType::F64 => 4,
            _ => 5,
        }),
        Some((nullable, heap)) => {
            let (heap, index) = code(heap);
            key.push(16 + 2 * heap + u64::from(nullable));
            if let Some(index) = index {
                let (inside, value) = member(index);
                key.push(u64::from(inside) << 32 | u64::from(value));
            }
        }
    }
}

/// Renames the type index of a concrete reference. Every other type is
/// itself.
pub(crate) fn rename(ty: ValType, name: impl Fn(u32) -> u32) -> ValType {
    let Some((nullable, heap)) = ty.heap() else {
        return ty;
    };
    let heap = match heap {
        Heap::FuncType(i) => Heap::FuncType(name(i)),
        Heap::Gc(GcHeap::StructType(i)) => Heap::Gc(GcHeap::StructType(name(i))),
        Heap::Gc(GcHeap::ArrayType(i)) => Heap::Gc(GcHeap::ArrayType(name(i))),
        heap => heap,
    };
    ValType::reference(nullable, heap)
}

/// [`heap_matches`] for heap types whose concrete indices are identities, so
/// that types of different modules compare.
pub(crate) fn global_heap_matches(sub: Heap, sup: Heap) -> bool {
    use GcHeap as G;
    match (sub, sup) {
        (Heap::FuncType(a), Heap::FuncType(b)) => is_subtype_id(a, b),
        (Heap::Gc(G::StructType(a)), Heap::Gc(G::StructType(b)))
        | (Heap::Gc(G::ArrayType(a)), Heap::Gc(G::ArrayType(b))) => is_subtype_id(a, b),
        // A concrete heap type and an abstract one, or two abstract ones,
        // consult no definitions.
        (sub, sup) => heap_matches(sub, sup, &[]),
    }
}

/// Whether every value of `sub` is one of `sup`, both naming identities.
pub(crate) fn global_matches(sub: ValType, sup: ValType) -> bool {
    match (sub.heap(), sup.heap()) {
        (Some((nullable, sub)), Some((accepts_null, sup))) => {
            (accepts_null || !nullable) && global_heap_matches(sub, sup)
        }
        _ => sub == sup,
    }
}
