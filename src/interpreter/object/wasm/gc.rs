// SPDX-License-Identifier: BSD-3-Clause
//! Structs and arrays as script objects, and the values script may give a
//! reference of the `any` hierarchy. The conversions follow
//! `internalizeExternref` and the property behaviour follows
//! `WebAssemblyGCObjectBase` of WebKit revision
//! 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
//!
//! An object is one cell, whose slot holds the fields. A reference to it is a
//! handle of the realm's pool, the same handle for as long as it is held, so
//! that `ref.eq` and script identity agree. What its fields refer to lives as
//! long as it does (an edge source of the collector), so cycles are collected.

use super::*;
use crate::wasm_exec::gc::{self, Layout, Object};
use crate::wasm_module::types::{self, Heap};
use crate::wasm_module::{GcHeap, ValType};

/// What one object is charged besides its slots.
const OBJECT_BYTES: usize = 64;

pub(super) fn reserved(object: &Object) -> usize {
    OBJECT_BYTES + object.slots.borrow().len() * std::mem::size_of::<u64>()
}

/// The `i31` a script number stands for: an integer in range, other than -0.
pub(super) fn small_integer(value: &R) -> Option<u32> {
    let number = value.as_scalar()?.as_number()?;
    let integer = number as i32;
    (f64::from(integer).to_bits() == number.to_bits() && (-(1 << 30)..1 << 30).contains(&integer))
        .then_some(gc::I31 | (integer as u32 & (gc::I31 - 1)))
}

/// What the engine says to a change of a struct or array from script.
pub(in crate::interpreter) mod gc_object {
    pub(in crate::interpreter) const SET: &str = "Cannot set property for WebAssembly GC object";
    pub(in crate::interpreter) const DEFINE: &str =
        "Cannot define property for WebAssembly GC object";
    pub(in crate::interpreter) const DELETE: &str =
        "Cannot delete property for WebAssembly GC object";
    pub(in crate::interpreter) const PREVENT: &str =
        "Cannot run preventExtensions operation on WebAssembly GC object";
    pub(in crate::interpreter) const PROTOTYPE: &str =
        "Cannot set prototype of WebAssembly GC object";
}

impl ObjectRef {
    pub(in crate::interpreter) fn is_wasm_gc(&self) -> bool {
        matches!(self.wasm_slot(), Some(Slot::Gc(_)))
    }

    /// Refuses a change of a struct or array with `message`.
    pub(in crate::interpreter) fn refuse_gc_object(
        &self,
        message: &'static str,
    ) -> Result<(), Error> {
        if self.is_wasm_gc() {
            self.0.realm.refuse("TypeError", message);
            return Err(Error::Property);
        }
        Ok(())
    }
}

impl Realm {
    /// The handle of a new struct or array of these slots, whose function
    /// references are already handles. `None` when the realm cannot hold it.
    pub(super) fn gc_new(
        self: &Rc<Self>,
        layout: Rc<Layout>,
        slots: Vec<u64>,
    ) -> Result<Option<u32>, Error> {
        let object = Object::new(layout, slots);
        let bytes = reserved(&object);
        if !self.reserve(bytes)? {
            return Ok(None);
        }
        let holds = object
            .layout
            .fields
            .iter()
            .any(|(_, access)| access.is_reference());
        let cell = match self.new_wasm_cell(Some(Slot::Gc(Rc::clone(&object))), None) {
            Ok(cell) => cell,
            Err(error) => {
                self.unreserve(bytes);
                return Err(error);
            }
        };
        self.space
            .prevent_extensions(cell.0.id)
            .map_err(|_| Error::Heap)?;
        if holds {
            self.space
                .set_edge_source(cell.0.id, self.wasm.externs.object_edges(object))
                .map_err(|_| Error::Heap)?;
        }
        self.extern_alloc(R::Object(cell))
    }

    /// Whether `value` may be given to a reference of type `ty`, outside the
    /// function and exception hierarchies, whose concrete index is a type
    /// identity. Null is the caller's to decide.
    pub(super) fn gc_admits(self: &Rc<Self>, ty: ValType, value: &R) -> bool {
        let Some((nullable, heap)) = ty.heap() else {
            return false;
        };
        if value.as_scalar().is_some_and(Word::is_null) {
            return nullable;
        }
        let object = || match value {
            R::Object(object) => match object.wasm_slot() {
                Some(Slot::Gc(object)) => Some(object),
                _ => None,
            },
            _ => None,
        };
        match heap {
            Heap::Extern | Heap::Gc(GcHeap::Any) => true,
            Heap::Gc(GcHeap::Eq) => small_integer(value).is_some() || object().is_some(),
            Heap::Gc(GcHeap::I31) => small_integer(value).is_some(),
            Heap::Gc(GcHeap::Struct) => object().is_some_and(|o| !o.layout.array),
            Heap::Gc(GcHeap::Array) => object().is_some_and(|o| o.layout.array),
            Heap::Gc(GcHeap::StructType(id) | GcHeap::ArrayType(id)) => {
                object().is_some_and(|o| types::is_subtype_id(o.layout.id, id))
            }
            _ => false,
        }
    }

    /// Whether `value` may be stored in a global or table of the declared
    /// type `exact`, whose concrete index is a type identity. `None` leaves
    /// the slot type to say it all.
    pub(super) fn wasm_admits(self: &Rc<Self>, exact: Option<ValType>, value: &R) -> bool {
        let Some((ty, (nullable, heap))) = exact.and_then(|ty| Some((ty, ty.heap()?))) else {
            return true;
        };
        if !ty.is_func() {
            return self.gc_admits(ty, value);
        }
        if value.as_scalar().is_some_and(Word::is_null) {
            return nullable;
        }
        let R::Object(object) = value else {
            return false;
        };
        let Some(function) = object.wasm_function() else {
            return false;
        };
        match heap {
            Heap::Func => true,
            Heap::FuncType(id) => types::is_subtype_id(function.signature.id(), id),
            _ => false,
        }
    }

    /// The handle of the function object in a `funcref` slot of the instance,
    /// or the null slot.
    pub(super) fn gc_function(
        self: &Rc<Self>,
        data: &Rc<InstanceData>,
        instance: &ObjectRef,
        bits: u64,
    ) -> Result<Option<u64>, Error> {
        let Some(index) = gc::handle(bits) else {
            return Ok(Some(0));
        };
        let function = self.wasm_function_cell(data, instance, index)?;
        Ok(self
            .extern_alloc(R::Object(function))?
            .map(|handle| u64::from(handle) + 1))
    }
}

impl Runtime<'_> {
    /// The object `layout` describes, whose slots at `functions` are function
    /// references of the instance.
    pub(super) fn gc_allocate(
        &self,
        data: &Rc<InstanceData>,
        instance: &ObjectRef,
        layout: Rc<Layout>,
        mut slots: Vec<u64>,
        functions: &[usize],
        site: Site<'_>,
    ) -> Result<u32, Error> {
        let realm = self.realm();
        self.gc_intern(data, instance, &mut slots, functions.iter().copied(), site)?;
        realm
            .gc_new(layout, slots)?
            .ok_or_else(|| self.wasm_out_of_memory(site))
    }

    /// Turns the function references of the instance at `positions` of
    /// `slots` into handles.
    pub(super) fn gc_intern(
        &self,
        data: &Rc<InstanceData>,
        instance: &ObjectRef,
        slots: &mut [u64],
        positions: impl Iterator<Item = usize>,
        site: Site<'_>,
    ) -> Result<(), Error> {
        let mut known = HashMap::new();
        for position in positions {
            let slot = slots.get_mut(position).ok_or(Error::Heap)?;
            if let Some(&handle) = known.get(slot) {
                *slot = handle;
                continue;
            }
            let handle = self
                .realm()
                .gc_function(data, instance, *slot)?
                .ok_or_else(|| self.wasm_out_of_memory(site))?;
            known.insert(*slot, handle);
            *slot = handle;
        }
        Ok(())
    }

    /// Performs `items` into `object` from element `start` (for a struct, the
    /// slot `start`).
    pub(super) fn gc_write(
        &self,
        data: &Rc<InstanceData>,
        instance: &ObjectRef,
        object: &Object,
        start: usize,
        mut items: Vec<u64>,
        site: Site<'_>,
    ) -> Result<(), Error> {
        let count = items.len();
        self.gc_intern(data, instance, &mut items, 0..count, site)?;
        object
            .slots
            .borrow_mut()
            .get_mut(start..start + count)
            .ok_or(Error::Heap)?
            .copy_from_slice(&items);
        Ok(())
    }
}
