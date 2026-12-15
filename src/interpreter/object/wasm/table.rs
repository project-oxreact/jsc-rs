// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in
// LICENSE.
//
// The argument checks, their order and their messages below are adapted from
// WebKit at revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//
//   Source/JavaScriptCore/wasm/js/WebAssemblyTableConstructor.cpp
//   Source/JavaScriptCore/wasm/js/WebAssemblyTablePrototype.cpp
//   Source/JavaScriptCore/wasm/js/JSWebAssemblyTable.cpp
//   Source/JavaScriptCore/wasm/js/JSWebAssemblyHelpers.h
//   Source/JavaScriptCore/wasm/WasmTable.cpp
//   Source/JavaScriptCore/wasm/WasmLimits.h
//
// They are covered by:
//
// Copyright (C) 2016-2021 Apple Inc. All rights reserved.
// Copyright (C) 2016-2023 Apple Inc. All rights reserved.
// Copyright (C) 2017-2024 Apple Inc. All rights reserved.
// Copyright (C) 2017 Apple Inc. All rights reserved.
//
// Redistribution and use in source and binary forms, with or without
// modification, are permitted provided that the following conditions
// are met:
// 1. Redistributions of source code must retain the above copyright
//    notice, this list of conditions and the following disclaimer.
// 2. Redistributions in binary form must reproduce the above copyright
//    notice, this list of conditions and the following disclaimer in the
//    documentation and/or other materials provided with the distribution.
//
// THIS SOFTWARE IS PROVIDED BY APPLE INC. ``AS IS'' AND ANY
// EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
// IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
// PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL APPLE INC. OR
// CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
// EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
// PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
// PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY
// OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
// (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
// OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

//! `WebAssembly.Table`: `new WebAssembly.Table(descriptor, value)`, `length`,
//! `get`, `set` and `grow`, over the executor's [`wasm_exec::Table`].
//!
//! A table object is a handle on the executor's table, which the instances
//! that import it share and which an instance that exports its own table
//! gives out, so both sides see each other's changes at once. A table of
//! `externref` holds any script value. The executor stores a handle for it
//! and nothing else, so the realm keeps the values in an [`ExternPool`] and
//! the cells of tables and instances tell the collector which ones their slots
//! hold. A value therefore lives exactly as long as some live table or
//! instance has its handle in a slot, however the handle got there (wasm code
//! moves them between tables and globals), and a table that holds an object
//! that holds the table is collected like any cycle. A handle is given back
//! once none does: the pool looks for the ones still held when enough new ones
//! have been made and after each collection, and a handle that a live slot
//! holds is never given back, so a handle names one value at a time. Reading
//! an entry hands out the
//! stored value itself, so objects keep their identity and primitives keep
//! their bits (`NaN`, `-0`, the same string, a `BigInt`, a `Symbol`), and
//! `undefined` is a value of its own, distinct from `null`, which is the
//! engine's null reference.
//!
//! The tables of one realm hold at most [`MAX_TABLE_ENTRIES`] entries when
//! they declare no maximum, or their own maximum when it is lower: the room
//! a table may grow into is reserved from the realm's buffer budget when it
//! is made, as a memory's is. A table the engine could make and this one
//! cannot (an initial size that does not fit in a buffer's worth of
//! entries, or growth past the reserved room) is refused as unsupported,
//! where the engine's own limit of ten million entries is its `RangeError`.
//!
//! A `funcref` table holds `null` or exported functions. The pool serves a table
//! the script made as it does an `externref` one: an entry is a handle on the
//! function object, of any instance, which reads back as that object. The table
//! an instance exports holds indices into its own functions, as the instance
//! runs them, so a function of that instance is written as its index and read
//! back as the object the instance gives it (see `wasm_function_cell`). A
//! function of another instance is given the next index past the instance's
//! own functions, or the one it has already as an import or an earlier entry
//! (see `wasm_foreign_index`): the instance keeps its object, so the table
//! hands out the very object it was given, `call_indirect` runs it in its own
//! instance on the caller's fuel, and a signature other than the call's is the
//! engine's trap. An instance holds at most `MAX_FOREIGN_FUNCTIONS` of them,
//! past which `set` and `grow` are refused as unsupported. Setting anything
//! that is not null or an exported function is the engine's `TypeError`.

use super::*;
use crate::wasm::Feature;
use crate::wasm_module::RefType;

/// The most entries the engine lets a table have (`Wasm::maxTableEntries`).
const ENGINE_TABLE_ENTRIES: u32 = 10_000_000;
/// The size of one slot, which is what a table's room is reserved by.
const SLOT_BYTES: usize = std::mem::size_of::<u64>();
/// How many handles are made at least before the pool looks for the ones in
/// use.
const SWEEP_FLOOR: usize = 4096;
/// The most handles in use at once, which a script that holds more distinct
/// values in its tables is refused at.
const MAX_HANDLES: usize = 1 << 17;

pub(super) const NOT_A_TABLE: &str = "expected |this| value to be an instance of WebAssembly.Table";
pub(super) const MISMATCH: &str = "Argument value did not match the reference type";

/// A `WebAssembly.Table`: a handle on the executor's table, which the
/// instances that import or export it share.
pub(in crate::interpreter) struct TableData {
    pub(super) table: wasm_exec::Table,
    /// The bytes this object reserved from the realm: the room of a table the
    /// script made, none for the table of an instance, which the instance
    /// reserved and which the object keeps alive.
    pub(super) reserved: usize,
    /// The instance whose functions the entries of a `funcref` table name,
    /// when the instance made the table. A table the script made has none:
    /// its entries are handles of the pool, for exported functions of any
    /// instance.
    pub(super) owner: Option<Rc<InstanceData>>,
}

/// The value of each handle, `None` for a handle not in use. Not a root: the
/// cells of tables and instances report the values their slots hold when the
/// collector marks them (see [`ExternPool`]).
pub(in crate::interpreter) type PoolValues = Rc<RefCell<Vec<Option<Value>>>>;

/// The values behind the handles of `externref` slots, and of the slots of a
/// table of functions the script made.
///
/// The pool itself keeps nothing alive. A table or instance cell hands the
/// collector the values of the handles its slots hold, as an
/// [`crate::objects::EdgeSource`], so a value lives as long as some live table
/// or instance holds its handle, and an object that holds the table that holds
/// the object is collected like any cycle. The handles are given back by
/// [`Realm::extern_sweep`], which looks at the slots of the tables and
/// instances that are still alive.
#[derive(Default)]
pub(in crate::interpreter) struct ExternPool {
    values: PoolValues,
    /// The struct or array each handle of one names.
    heap: wasm_exec::gc::Heap,
    /// Handles whose value was given back, to be made again.
    free: RefCell<Vec<u32>>,
    /// The handles made since the pool last looked for the ones in use.
    fresh: Cell<usize>,
    /// How many handles that look found in use.
    scanned: Cell<usize>,
    /// The handles made during the call that is running, whose values no
    /// table holds yet: a collection that call causes must not take them,
    /// nor may a sweep give the handles back. The cells among them are
    /// protected until the call settles.
    pending: RefCell<Vec<(u32, Value)>>,
    /// A nested invocation can hold a second pin on the same handle.
    /// A count lets cancellation unwind in linear time in its own roots.
    pinned: RefCell<HashMap<u32, usize>>,
}

impl ExternPool {
    pub(super) fn heap(&self) -> wasm_exec::gc::Heap {
        self.heap.clone()
    }

    /// What the cell of a struct or array reports to the collector: the
    /// values its fields refer to.
    pub(super) fn object_edges(
        &self,
        object: Rc<wasm_exec::gc::Object>,
    ) -> crate::objects::EdgeSource {
        let values = Rc::clone(&self.values);
        Rc::new(move |visit| {
            let Ok(values) = values.try_borrow() else {
                return;
            };
            object.visit_handles(&mut |handle| {
                if let Some(Some(value)) = values.get(handle as usize) {
                    visit(*value);
                }
            });
        })
    }

    /// How many handles are in use or waiting to be found unused.
    fn held(&self) -> usize {
        self.values
            .borrow()
            .len()
            .saturating_sub(self.free.borrow().len())
    }

    /// What the cell of a table reports to the collector: the values of the
    /// handles in the table's slots.
    pub(super) fn table_edges(&self, table: wasm_exec::Table) -> crate::objects::EdgeSource {
        let values = Rc::clone(&self.values);
        Rc::new(move |visit| {
            let Ok(values) = values.try_borrow() else {
                return;
            };
            table.visit_handles(&mut |handle| {
                if let Some(Some(value)) = values.get(handle as usize) {
                    visit(*value);
                }
            });
        })
    }

    /// What the cell of an instance reports: the values in its tables and
    /// `externref` globals.
    pub(super) fn instance_edges(&self, data: Rc<InstanceData>) -> crate::objects::EdgeSource {
        let values = Rc::clone(&self.values);
        Rc::new(move |visit| {
            let (Ok(values), Ok(instance)) = (values.try_borrow(), data.instance.try_borrow())
            else {
                return;
            };
            instance.visit_externrefs(&mut |handle| {
                if let Some(Some(value)) = values.get(handle as usize) {
                    visit(*value);
                }
            });
        })
    }
}

impl ExternPool {
    /// What the cell of a global reports to the collector: the value of the
    /// handle in it, if the global holds the host's handle (see
    /// [`wasm_exec::Global::visit_handle`]).
    pub(super) fn global_edges(&self, global: wasm_exec::Global) -> crate::objects::EdgeSource {
        let values = Rc::clone(&self.values);
        Rc::new(move |visit| {
            let Ok(values) = values.try_borrow() else {
                return;
            };
            global.visit_handle(&mut |handle| {
                if let Some(Some(value)) = values.get(handle as usize) {
                    visit(*value);
                }
            });
        })
    }
}

impl Realm {
    /// The index in the function index space of `owner`, the instance of the
    /// object `holder` (which holds the instance's object), of `function`,
    /// a function of another instance whose object is `object`: the import
    /// or earlier entry it already is, or a new one, which the owner keeps the
    /// object of, so that what holds the index hands out the very object it
    /// was given. `None` when the owner holds all the foreign functions it
    /// may.
    pub(super) fn foreign_index(
        self: &Rc<Self>,
        owner: &Rc<InstanceData>,
        holder: &ObjectRef,
        function: &Rc<FunctionData>,
        object: &ObjectRef,
    ) -> Result<Option<u32>, Error> {
        let R::Object(instance_cell) = self.held(holder.0.id)? else {
            return Ok(None);
        };
        self.foreign_function(owner, &instance_cell, function, object)
    }

    pub(super) fn foreign_function(
        self: &Rc<Self>,
        owner: &Rc<InstanceData>,
        instance_cell: &ObjectRef,
        function: &Rc<FunctionData>,
        object: &ObjectRef,
    ) -> Result<Option<u32>, Error> {
        let Ok(instance) = owner.instance.try_borrow() else {
            return Ok(None);
        };
        let origin = function.origin();
        if let Some(index) = instance.function_of(origin) {
            return Ok(Some(index));
        }
        let Some(index) = instance.add_function(function.host_function()) else {
            return Ok(None);
        };
        drop(instance);
        self.wasm_register_function(instance_cell, index, object)?;
        Ok(Some(index))
    }
}

/// The most entries a table of these limits may ever have here: its maximum
/// if that is below [`MAX_TABLE_ENTRIES`], else that, and never fewer than it
/// starts with.
pub(super) fn table_room(initial: u32, maximum: Option<u32>) -> u32 {
    wasm_exec::table_limit(initial, maximum, MAX_TABLE_ENTRIES)
}

impl Realm {
    /// A handle for `value`, or `None` when [`MAX_HANDLES`] are in use. It
    /// stays valid while a table or instance has it in a slot, and until the
    /// running call settles ([`Self::extern_settle`]).
    pub(super) fn extern_alloc(self: &Rc<Self>, value: R) -> Result<Option<u32>, Error> {
        // A number that is an `i31` needs no handle.
        if let Some(small) = super::gc::small_integer(&value) {
            return Ok(Some(small));
        }
        let pool = &self.wasm.externs;
        // A struct or array has one handle at a time.
        let object = match &value {
            R::Object(object) => match object.wasm_slot() {
                Some(Slot::Gc(object)) => Some(object),
                _ => None,
            },
            _ => None,
        };
        if let (Some(object), R::Object(cell)) = (&object, &value) {
            let handle = object.handle.get();
            let known = pool.values.borrow().get(handle as usize).copied().flatten();
            if known == Some(cell.identity()) {
                self.space
                    .vm()
                    .protect(cell.identity())
                    .map_err(|_| Error::Heap)?;
                pool.pending.borrow_mut().push((handle, cell.identity()));
                return Ok(Some(handle));
            }
        }
        if pool.fresh.get() >= SWEEP_FLOOR.max(pool.scanned.get()) || pool.held() >= MAX_HANDLES {
            self.extern_sweep();
        }
        if pool.held() >= MAX_HANDLES {
            return Ok(None);
        }
        // Storing may collect, which no borrow of the pool may be held across.
        let stored = self.store(value)?;
        let vm = self.space.vm();
        vm.protect(stored).map_err(|_| Error::Heap)?;
        let handle = match pool.free.borrow_mut().pop() {
            Some(handle) => {
                pool.values.borrow_mut()[handle as usize] = Some(stored);
                handle
            }
            None => {
                let mut values = pool.values.borrow_mut();
                let handle = u32::try_from(values.len()).map_err(|_| Error::Heap)?;
                values.push(Some(stored));
                handle
            }
        };
        if let Some(object) = object {
            pool.heap.set(handle, object);
        }
        pool.pending.borrow_mut().push((handle, stored));
        pool.fresh.set(pool.fresh.get() + 1);
        Ok(Some(handle))
    }

    /// Ends a call that made handles: the values they hold are now in the
    /// slots of tables, which keep them, or are not wanted.
    pub(super) fn extern_settle(&self) {
        let pool = &self.wasm.externs;
        let pending = std::mem::take(&mut *pool.pending.borrow_mut());
        let vm = self.space.vm();
        for (_, value) in pending {
            let _ = vm.unprotect(value);
        }
    }

    /// Keeps the handles the running call made in use after the call settles,
    /// until [`Self::extern_unpin`] lets go of them.
    pub(super) fn extern_pin(&self) -> Vec<(u32, Value)> {
        let pool = &self.wasm.externs;
        let taken = pool.pending.borrow().clone();
        {
            let mut pinned = pool.pinned.borrow_mut();
            for &(handle, _) in &taken {
                *pinned.entry(handle).or_default() += 1;
            }
        }
        #[cfg(test)]
        super::tests::PINNED.with(|pinned| pinned.set(pinned.get() + taken.len()));
        // The protection of each stays with the pin: the pending list gives
        // up its claim without unprotecting.
        let vm = self.space.vm();
        for &(_, value) in &taken {
            let _ = vm.protect(value);
        }
        taken
    }

    /// An operand can outlive the last global or table slot that stored it.
    /// Pin only allocated handles and trace any callback's lexical parent.
    pub(super) fn pin_operands(
        self: &Rc<Self>,
        handles: impl Iterator<Item = u32>,
        pins: &mut Vec<(u32, Value)>,
        roots: &mut Vec<R>,
    ) -> Result<(), Error> {
        let pool = &self.wasm.externs;
        let mut seen = std::collections::HashSet::new();
        for handle in handles {
            let Some(value) = pool.values.borrow().get(handle as usize).copied().flatten() else {
                continue;
            };
            if !seen.insert(handle) {
                continue;
            }
            self.space.vm().protect(value).map_err(|_| Error::Heap)?;
            pins.push((handle, value));
            *pool.pinned.borrow_mut().entry(handle).or_default() += 1;
            #[cfg(test)]
            super::tests::PINNED.with(|n| n.set(n.get() + 1));
            roots.push(self.load(value)?);
        }
        Ok(())
    }

    /// Lets go of handles that [`Self::extern_pin`] kept.
    pub(super) fn extern_unpin(&self, pins: &[(u32, Value)]) {
        let pool = &self.wasm.externs;
        let vm = self.space.vm();
        for &(handle, value) in pins {
            let mut pinned = pool.pinned.borrow_mut();
            let Some(count) = pinned.get_mut(&handle) else {
                debug_assert!(false, "unbalanced externref pin");
                continue;
            };
            *count -= 1;
            if *count == 0 {
                pinned.remove(&handle);
            }
            drop(pinned);
            #[cfg(test)]
            super::tests::PINNED.with(|pinned| pinned.set(pinned.get() - 1));
            let _ = vm.unprotect(value);
        }
    }

    /// The value behind `handle`.
    pub(super) fn extern_value(self: &Rc<Self>, handle: u32) -> Result<R, Error> {
        if handle >= wasm_exec::gc::I31 {
            // Sign extends the 31 bits.
            let number = (handle << 1) as i32 >> 1;
            return Ok(Word::from_number_purified(f64::from(number)).into());
        }
        let value = self
            .wasm
            .externs
            .values
            .borrow()
            .get(handle as usize)
            .copied()
            .flatten();
        match value {
            Some(value) => self.load(value),
            None => Err(Error::Heap),
        }
    }

    /// Gives back the handles that no live table or instance has in a slot.
    /// A handle given back is never one a live slot holds, so a handle names
    /// one value at a time.
    pub(super) fn extern_sweep(&self) {
        let pool = &self.wasm.externs;
        let made = pool.values.borrow().len();
        if made == 0 {
            return;
        }
        let mut used = vec![false; made];
        let mut scanned = 0usize;
        for handle in pool
            .pending
            .borrow()
            .iter()
            .map(|&(handle, _)| handle)
            .chain(pool.pinned.borrow().keys().copied())
        {
            if let Some(used) = used.get_mut(handle as usize) {
                *used = true;
            }
        }
        let holders: Vec<(Value, Slot)> = self
            .wasm
            .slots
            .borrow()
            .iter()
            .filter(|(_, slot)| {
                matches!(
                    slot,
                    Slot::Table(_) | Slot::Instance(_) | Slot::Global(_) | Slot::Gc(_)
                )
            })
            .map(|(id, slot)| (*id, slot.clone()))
            .collect();
        let vm = self.space.vm();
        for (id, slot) in holders {
            if !vm.is_live(id).unwrap_or(true) {
                continue;
            }
            // Looking at an object costs as much as finding a handle.
            scanned += 1;
            let mut mark = |handle: u32| {
                scanned += 1;
                if let Some(used) = used.get_mut(handle as usize) {
                    *used = true;
                }
            };
            match slot {
                Slot::Table(table) => table.table.visit_handles(&mut mark),
                Slot::Global(global) => global.global.visit_handle(&mut mark),
                Slot::Gc(object) => object.visit_handles(&mut mark),
                Slot::Instance(instance) => match instance.instance.try_borrow() {
                    Ok(instance) => instance.visit_externrefs(&mut mark),
                    // Only while its code runs, which no script can be
                    // doing: keep everything rather than guess.
                    Err(_) => return,
                },
                _ => {}
            }
        }
        let mut values = pool.values.borrow_mut();
        let mut free = pool.free.borrow_mut();
        for (handle, value) in values.iter_mut().enumerate() {
            if !used[handle] && value.take().is_some() {
                pool.heap.remove(handle as u32);
                free.push(handle as u32);
            }
        }
        pool.fresh.set(0);
        pool.scanned.set(scanned);
    }

    /// The script value of an entry of `table`, the object `cell`: the
    /// value behind a handle, or the function object of an index of the
    /// instance that owns the table.
    pub(super) fn table_js(
        self: &Rc<Self>,
        entry: wasm_exec::Value,
        cell: &ObjectRef,
        table: &TableData,
    ) -> Result<R, Error> {
        match (entry, &table.owner) {
            (wasm_exec::Value::ExternRef(Some(handle)), _)
            | (wasm_exec::Value::FuncRef(Some(handle)), None) => self.extern_value(handle),
            (wasm_exec::Value::FuncRef(Some(index)), Some(owner)) => {
                let R::Object(instance_cell) = self.held(cell.0.id)? else {
                    return Err(Error::Heap);
                };
                let function = self.wasm_function_cell(owner, &instance_cell, index)?;
                Ok(R::Object(function))
            }
            (wasm_exec::Value::ExternRef(None) | wasm_exec::Value::FuncRef(None), _) => {
                Ok(R::Scalar(Word::NULL))
            }
            _ => Err(Error::Heap),
        }
    }
}

impl ObjectRef {
    pub(super) fn wasm_table_data(&self) -> Option<Rc<TableData>> {
        match self.wasm_slot()? {
            Slot::Table(table) => Some(table),
            _ => None,
        }
    }

    /// Whether this is a `WebAssembly.Table`.
    pub(crate) fn is_wasm_table(&self) -> bool {
        matches!(self.wasm_slot(), Some(Slot::Table(_)))
    }
}

/// Which method of `WebAssembly.Table.prototype` a call names.
#[derive(Clone, Copy, PartialEq, Eq)]
enum TableMethod {
    Get,
    Set,
    Grow,
}

impl Runtime<'_> {
    /// The text of a descriptor field the engine runs `ToString` on, or
    /// `None` when it is a plain object, whose text is no type name.
    pub(super) fn wasm_table_text(
        &self,
        value: &R,
        site: Site<'_>,
    ) -> Result<Option<String>, Error> {
        if let R::Symbol(_) = value {
            return Err(self.throw_type_error("Cannot convert a symbol to a string", site));
        }
        self.wasm_type_text(value)
    }

    /// `ToWebAssemblyValue` for a `funcref`: `None` for null, the exported
    /// function for a function of an instance, and the engine's `TypeError`
    /// with `message` for anything else.
    pub(super) fn wasm_func_value(
        &self,
        value: &R,
        site: Site<'_>,
        message: &str,
    ) -> Result<Option<Rc<FunctionData>>, Error> {
        if value.as_scalar().is_some_and(Word::is_null) {
            return Ok(None);
        }
        if let R::Object(object) = value
            && let Some(function) = object.wasm_function()
        {
            return Ok(Some(function));
        }
        Err(self.throw_type_error(message, site))
    }

    /// `ToWebAssemblyValue` of `value` for the entries of a table of
    /// `element` whose functions belong to `owner`, if the table is an
    /// instance's, with the table's own object. A new handle is made for a
    /// value of an `externref` table that is not null, and for a function of a
    /// table the script made. A function of another instance is added to the
    /// owner, which gives it the next index past its own functions.
    pub(super) fn wasm_table_value(
        &self,
        element: RefType,
        owner: Option<(&Rc<InstanceData>, &ObjectRef)>,
        value: &R,
        site: Site<'_>,
    ) -> Result<wasm_exec::Value, Error> {
        match element {
            RefType::FuncRef => {
                let Some(function) = self.wasm_func_value(value, site, MISMATCH)? else {
                    return Ok(wasm_exec::Value::FuncRef(None));
                };
                match owner {
                    Some((owner, _)) if Rc::ptr_eq(&function.instance, owner) => {
                        Ok(wasm_exec::Value::FuncRef(Some(function.index)))
                    }
                    Some((owner, table)) => {
                        let index =
                            self.wasm_foreign_index(owner, table, &function, value, site)?;
                        Ok(wasm_exec::Value::FuncRef(Some(index)))
                    }
                    None => match self.realm().extern_alloc(value.clone())? {
                        Some(handle) => Ok(wasm_exec::Value::FuncRef(Some(handle))),
                        None => Err(self.wasm_out_of_memory(site)),
                    },
                }
            }
            RefType::ExternRef if value.as_scalar().is_some_and(Word::is_null) => {
                Ok(wasm_exec::Value::ExternRef(None))
            }
            RefType::ExternRef => match self.realm().extern_alloc(value.clone())? {
                Some(handle) => Ok(wasm_exec::Value::ExternRef(Some(handle))),
                None => Err(self.wasm_out_of_memory(site)),
            },
        }
    }

    /// The index in the function index space of `owner`, the instance of the
    /// table object `table`, of `function`, a function of another instance
    /// (`object` is its object): the import or earlier entry it already is, or
    /// a new one, which the owner keeps the object of, so the table hands out
    /// the very object it was given. Refused as unsupported when the owner
    /// holds all the foreign functions it may.
    fn wasm_foreign_index(
        &self,
        owner: &Rc<InstanceData>,
        table: &ObjectRef,
        function: &Rc<FunctionData>,
        object: &R,
        site: Site<'_>,
    ) -> Result<u32, Error> {
        let R::Object(cell) = object else {
            return Err(self.wasm_refuse(site));
        };
        match self.realm().foreign_index(owner, table, function, cell)? {
            Some(index) => Ok(index),
            None => Err(self.wasm_out_of_memory(site)),
        }
    }

    /// The value a table of `element` is given when the call names none:
    /// `null` for a `funcref`, `undefined` for an `externref`.
    fn wasm_table_default(
        &self,
        element: RefType,
        site: Site<'_>,
    ) -> Result<wasm_exec::Value, Error> {
        match element {
            RefType::FuncRef => Ok(wasm_exec::Value::FuncRef(None)),
            RefType::ExternRef => self.wasm_table_value(element, None, &UNDEFINED, site),
        }
    }

    /// The default of an existing table, which is null where the element
    /// type is narrower than its slot type.
    fn wasm_table_default_of(
        &self,
        table: &wasm_exec::Table,
        site: Site<'_>,
    ) -> Result<wasm_exec::Value, Error> {
        if table.exact().is_some() && table.element() == RefType::ExternRef {
            return Ok(wasm_exec::Value::ExternRef(None));
        }
        self.wasm_table_default(table.element(), site)
    }

    /// `new WebAssembly.Table(descriptor, value)`.
    pub(crate) fn construct_wasm_table(
        &self,
        args: &[R],
        construct: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let result = self.construct_wasm_table_inner(args, construct, site);
        self.realm().extern_settle();
        result
    }

    fn construct_wasm_table_inner(
        &self,
        args: &[R],
        construct: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        self.requires_new_wasm("WebAssembly.Table", construct, site)?;
        let R::Object(descriptor) = args.first().unwrap_or(&UNDEFINED) else {
            return Err(self.throw_type_error(
                "WebAssembly.Table expects its first argument to be an object",
                site,
            ));
        };
        let field = |name: &'static str| self.wasm_field(descriptor, name);
        let is_undefined = |value: &R| value.as_scalar().is_some_and(Word::is_undefined);
        // The engine reads the fields in this order, so a getter sees it.
        let mut wide = false;
        let address = field("address")?;
        if !is_undefined(&address) {
            let address = self.wasm_textual("address text", &address)?;
            match self.wasm_table_text(&address, site)?.as_deref() {
                Some("i32") => {}
                Some("i64") if Feature::Memory64.enabled() => wide = true,
                Some("i64") => {
                    return Err(self.throw_type_error(
                        "WebAssembly.Table 'address' of 'i64' requires Memory64 to be enabled",
                        site,
                    ));
                }
                _ => {
                    return Err(self.throw_type_error(
                        "WebAssembly.Table 'address' must be a string of value 'i32' or 'i64'",
                        site,
                    ));
                }
            }
        }
        let element = self.wasm_textual("element text", &field("element")?)?;
        let element = match self.wasm_table_text(&element, site)?.as_deref() {
            Some("funcref" | "anyfunc") => RefType::FuncRef,
            Some("externref") => RefType::ExternRef,
            _ => {
                return Err(self.throw_type_error(
                    "WebAssembly.Table expects its 'element' field to be the string 'funcref' or 'externref'",
                    site,
                ));
            }
        };
        let initial = field("initial")?;
        let minimum = field("minimum")?;
        if !is_undefined(&initial) && !is_undefined(&minimum) {
            return Err(self.throw_type_error(
                "WebAssembly.Table 'initial' and 'minimum' options are specified at the same time",
                site,
            ));
        }
        let size = if is_undefined(&minimum) {
            initial
        } else {
            minimum
        };
        let size = self.wasm_numeric("size", &size)?;
        let initial = self.wasm_address(&size, wide, site)?;
        if initial > u64::from(ENGINE_TABLE_ENTRIES) {
            return Err(self.throw_range_error(
                &format!(
                    "WebAssembly.Table 'initial' value is above the upper bound {ENGINE_TABLE_ENTRIES}"
                ),
                site,
            ));
        }
        let initial = initial as u32;
        let maximum = field("maximum")?;
        let mut reflected_maximum = None;
        let mut declared_maximum = None;
        if !is_undefined(&maximum) {
            let maximum = self.wasm_numeric("limit", &maximum)?;
            let value = self.wasm_address(&maximum, wide, site)?;
            reflected_maximum = Some(value);
            let value = u32::try_from(value).unwrap_or(u32::MAX);
            if initial > value {
                return Err(self.throw_range_error(
                    "'maximum' property must be greater than or equal to the 'initial' property",
                    site,
                ));
            }
            declared_maximum = Some(value);
        }
        // What the entries are set to: the second argument if there is one.
        let given = args.get(1);
        if element == RefType::FuncRef
            && let Some(value) = given
        {
            self.wasm_func_value(
                value,
                site,
                "WebAssembly.Table.prototype.constructor expects the second argument to be null or an instance of WebAssembly.Function",
            )?;
        }
        // The room the table may grow into is reserved up front, as a
        // memory's is; a table this engine could not hold is refused.
        let room = table_room(initial, declared_maximum);
        let reserved = room as usize * SLOT_BYTES;
        let realm = self.realm();
        if !realm.reserve(reserved)? {
            return Err(self.wasm_out_of_memory(site));
        }
        let build = || {
            self.wasm_charge(16 + u64::from(initial) / 8, site)?;
            let init = match given {
                Some(value) => self.wasm_table_value(element, None, value, site)?,
                None => self.wasm_table_default(element, site)?,
            };
            let mut table = wasm_exec::Table::new(element, initial, declared_maximum, room, init)
                .map_err(|_| self.wasm_out_of_memory(site))?;
            table.is_64 = wide;
            table.reflected_maximum = reflected_maximum;
            Ok(table)
        };
        let table = match build() {
            Ok(table) => table,
            Err(error) => {
                realm.unreserve(reserved);
                return Err(error);
            }
        };
        let edges = realm.wasm.externs.table_edges(table.clone());
        let slot = Slot::Table(Rc::new(TableData {
            table,
            reserved,
            owner: None,
        }));
        let roots = realm.prototypes()?;
        let cell = realm
            .new_wasm_cell(
                Some(slot),
                Some(roots.wasm_prototype(super::namespace::CellKind::Table)),
            )
            .inspect_err(|_| realm.unreserve(reserved))?;
        realm
            .space
            .set_edge_source(cell.0.id, edges)
            .map_err(|_| Error::Heap)?;
        Ok(R::Object(cell))
    }

    /// The members of `WebAssembly.Table.prototype`, called with `this` as
    /// the receiver. Every one of them brands the receiver first, in the
    /// engine's words.
    pub(crate) fn wasm_table_function(
        &self,
        function: WasmFunction,
        this: &R,
        args: &[R],
        construct: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        self.wasm_not_constructor(construct, site)?;
        let Some(receiver) = this.object().ok().filter(|object| object.is_wasm_table()) else {
            return Err(self.throw_type_error(NOT_A_TABLE, site));
        };
        let method = match function {
            WasmFunction::TableLength => {
                let table = receiver.wasm_table_data().ok_or(Error::Heap)?;
                return Ok(address_value(table.table.len().into(), table.table.is_64));
            }
            WasmFunction::TableGet => TableMethod::Get,
            WasmFunction::TableSet => TableMethod::Set,
            WasmFunction::TableGrow => TableMethod::Grow,
            _ => return Err(self.wasm_refuse(site)),
        };
        self.wasm_table_method(method, receiver, args, site)
    }

    fn wasm_table_method(
        &self,
        method: TableMethod,
        receiver: &ObjectRef,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        let result = self.wasm_table_call(method, receiver, args, site);
        self.realm().extern_settle();
        result
    }

    fn wasm_table_call(
        &self,
        method: TableMethod,
        receiver: &ObjectRef,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        let Some(data) = receiver.wasm_table_data() else {
            return Err(self.throw_type_error(NOT_A_TABLE, site));
        };
        let table = &data.table;
        let wide = table.is_64;
        let realm = self.realm();
        let first = args.first().unwrap_or(&UNDEFINED);
        let length = table.len();
        // Script sees the length of an exception table and no element of it.
        let opaque = table
            .exact()
            .is_some_and(crate::wasm_module::ValType::is_exception);
        let refused = |name: &str| {
            let message = format!("Table.{name} cannot handle exnref table");
            self.throw_type_error(&message, site)
        };
        let entry_value = |value: &R| {
            if !table.nullable() && value.as_scalar().is_some_and(Word::is_null) {
                return Err(self.throw_type_error(MISMATCH, site));
            }
            if !realm.wasm_admits(table.exact(), value) {
                return Err(self.throw_type_error(MISMATCH, site));
            }
            // Check before assigning a foreign index or mutating the table.
            if let Some(expected) = table.contract()
                && let Some(function) = self.wasm_func_value(value, site, MISMATCH)?
                && !expected.matches(&function.signature)
            {
                return Err(self.throw_type_error(MISMATCH, site));
            }
            self.wasm_table_value(
                table.element(),
                data.owner.as_ref().map(|owner| (owner, receiver)),
                value,
                site,
            )
        };
        match method {
            TableMethod::Get => {
                let first = self.wasm_numeric("index", first)?;
                let index = self.wasm_address(&first, wide, site)?;
                let index = u32::try_from(index).unwrap_or(u32::MAX);
                if index >= length {
                    return Err(self.throw_range_error(
                        "WebAssembly.Table.prototype.get expects an integer less than the length of the table",
                        site,
                    ));
                }
                if opaque {
                    return Err(refused("get"));
                }
                let entry = table.get(index).ok_or(Error::Heap)?;
                realm.table_js(entry, receiver, &data)
            }
            TableMethod::Set => {
                let first = self.wasm_numeric("index", first)?;
                let index = self.wasm_address(&first, wide, site)?;
                let index = u32::try_from(index).unwrap_or(u32::MAX);
                if index >= length {
                    return Err(self.throw_range_error(
                        "WebAssembly.Table.prototype.set expects an integer less than the length of the table",
                        site,
                    ));
                }
                if opaque {
                    return Err(refused("set"));
                }
                let value = match args.get(1) {
                    Some(value) => entry_value(value)?,
                    None if !table.nullable()=>return Err(self.throw_type_error("WebAssembly.Table.prototype.set requires the second argument for non-defaultable table type",site)),
                    None => self.wasm_table_default_of(table, site)?,
                };
                table.set(index, value).map_err(|_| Error::Heap)?;
                Ok(UNDEFINED)
            }
            TableMethod::Grow => {
                let first = self.wasm_numeric("delta", first)?;
                let delta = self.wasm_address(&first, wide, site)?;
                let delta = u32::try_from(delta).unwrap_or(u32::MAX);
                let fill = match args.get(1) {
                    Some(value) if opaque => {
                        if !value.as_scalar().is_some_and(Word::is_null) {
                            return Err(refused("grow"));
                        }
                        wasm_exec::Value::ExternRef(None)
                    }
                    Some(value) => entry_value(value)?,
                    None if !table.nullable()=>return Err(self.throw_type_error("WebAssembly.Table.prototype.grow requires the second argument for non-defaultable table type",site)),
                    None => self.wasm_table_default_of(table, site)?,
                };
                // The engine's ceiling is the table's own maximum or its own
                // limit; this one's room is what was reserved.
                let wanted = u64::from(length) + u64::from(delta);
                let ceiling = table.maximum().map_or(ENGINE_TABLE_ENTRIES, |maximum| {
                    maximum.min(ENGINE_TABLE_ENTRIES)
                });
                if wanted > u64::from(ceiling) {
                    return Err(self.throw_range_error(
                        "WebAssembly.Table.prototype.grow could not grow the table",
                        site,
                    ));
                }
                if wanted > u64::from(table.limit()) {
                    return Err(self.throw_range_error(
                        "WebAssembly.Table.prototype.grow could not grow the table",
                        site,
                    ));
                }
                self.wasm_charge(u64::from(delta) / 8, site)?;
                let Ok(old) = table.grow(delta, fill) else {
                    return Err(self.throw_range_error(
                        "WebAssembly.Table.prototype.grow could not grow the table",
                        site,
                    ));
                };
                Ok(address_value(old.into(), wide))
            }
        }
    }
}
