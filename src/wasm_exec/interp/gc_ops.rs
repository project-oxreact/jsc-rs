// SPDX-License-Identifier: BSD-3-Clause
//! The instructions on structs and arrays that need nothing but the heap, and
//! the run-time type tests.

use std::rc::Rc;

use crate::wasm_exec::gc::{self, Access, I31, Object, Op};
use crate::wasm_exec::{NULL_REF, Trap};
use crate::wasm_module::GcHeap;
use crate::wasm_module::types::{self, Heap};

use super::{RefAccess, Request, State};

/// The bits `range` of a list of `length`, or `trap`.
pub(crate) fn range(
    length: usize,
    start: u32,
    count: u32,
    trap: Trap,
) -> Result<std::ops::Range<usize>, Trap> {
    let start = start as usize;
    match start.checked_add(count as usize) {
        Some(end) if end <= length => Ok(start..end),
        _ => Err(trap),
    }
}

/// A packed value as `get_s` or `get_u` reads it.
fn extend(bits: u64, access: Access, signed: bool) -> u64 {
    match (access, signed) {
        (Access::I8, true) => u64::from(bits as u8 as i8 as u32),
        (Access::I16, true) => u64::from(bits as u16 as i16 as u32),
        _ => bits,
    }
}

/// The bits of `value` that a field of this access keeps.
pub(crate) fn pack(value: u64, access: Access) -> u64 {
    match access {
        Access::I8 => value & 0xff,
        Access::I16 => value & 0xffff,
        _ => value,
    }
}

impl State {
    /// The object a reference slot names.
    pub(crate) fn object(&self, bits: u64, null: Trap) -> Result<Rc<Object>, Trap> {
        if bits == NULL_REF {
            return Err(null);
        }
        gc::handle(bits)
            .and_then(|handle| self.gc.get(handle))
            .ok_or(Trap::Inconsistent)
    }

    fn pop_u32(&mut self) -> Result<u32, Trap> {
        Ok(self.pop()? as u32)
    }

    /// The top `count` slots, removed from the stack in their order.
    fn pop_slots(&mut self, count: usize) -> Result<Vec<u64>, Trap> {
        let at = self
            .stack
            .len()
            .checked_sub(count)
            .ok_or(Trap::Inconsistent)?;
        Ok(self.stack.split_off(at))
    }

    /// The slots of an array of `count` copies of `element`, or a trap when
    /// the engine could not make it.
    fn array_slots(
        &mut self,
        layout: &gc::Layout,
        count: u32,
        element: &[u64],
    ) -> Result<Vec<u64>, Trap> {
        let size = layout.fields[0].1.element_bytes(layout.storage[0]) as u64;
        if u64::from(count) * size > gc::MAX_ARRAY_BYTES {
            return Err(Trap::BadArrayNew);
        }
        self.charge(count)?;
        let length = (count as usize)
            .checked_mul(element.len())
            .filter(|&length| length <= self.max_object_slots)
            .ok_or(Trap::OutOfMemory)?;
        let mut slots = Vec::new();
        slots
            .try_reserve_exact(length)
            .map_err(|_| Trap::OutOfMemory)?;
        if element.iter().all(|&bits| bits == 0) {
            slots.resize(length, 0);
        } else {
            for _ in 0..count {
                slots.extend_from_slice(element);
            }
        }
        Ok(slots)
    }

    /// Performs an instruction that [`Op::needs_embedding`] names, up to the
    /// request the embedding finishes it with. `None` when nothing is left.
    pub(super) fn gc_request(&mut self, op: Op) -> Result<Option<Request>, Trap> {
        let allocate = |layout: Rc<gc::Layout>, slots: Vec<u64>| {
            let width = layout.width.max(1);
            let functions = if layout.array {
                if layout.fields[0].1 == Access::Func {
                    (0..slots.len()).collect()
                } else {
                    Vec::new()
                }
            } else {
                layout
                    .fields
                    .iter()
                    .filter(|(_, access)| *access == Access::Func)
                    .map(|&(at, _)| at as usize % width)
                    .collect()
            };
            Request::access(
                0,
                RefAccess::Allocate {
                    layout,
                    slots,
                    functions,
                },
            )
        };
        let write = |object, start, items| {
            Request::access(
                0,
                RefAccess::Write {
                    object,
                    start,
                    items,
                },
            )
        };
        Ok(Some(match op {
            Op::StructNew { ty, default } => {
                let layout = self.layout(ty)?;
                let slots = if default {
                    vec![NULL_REF; layout.width]
                } else {
                    let mut slots = self.pop_slots(layout.width)?;
                    for &(at, access) in &layout.fields {
                        slots[at as usize] = pack(slots[at as usize], access);
                    }
                    slots
                };
                allocate(layout, slots)
            }
            Op::ArrayNew { ty, default } => {
                let layout = self.layout(ty)?;
                let count = self.pop_u32()?;
                let element = if default {
                    vec![NULL_REF; layout.width]
                } else {
                    let mut element = self.pop_slots(layout.width)?;
                    element[0] = pack(element[0], layout.fields[0].1);
                    element
                };
                let slots = self.array_slots(&layout, count, &element)?;
                allocate(layout, slots)
            }
            Op::ArrayNewFixed { ty, count } => {
                let layout = self.layout(ty)?;
                let mut slots = self.pop_slots(count as usize * layout.width)?;
                let access = layout.fields[0].1;
                if matches!(access, Access::I8 | Access::I16) {
                    slots
                        .iter_mut()
                        .for_each(|slot| *slot = pack(*slot, access));
                }
                allocate(layout, slots)
            }
            Op::ArrayNewData { ty, segment } => {
                let count = self.pop_u32()?;
                let offset = self.pop_u32()?;
                let slots = self
                    .data_elements(ty, segment, offset, count)?
                    .ok_or(Trap::BadArrayNewInitData)?;
                self.charge(count)?;
                allocate(self.layout(ty)?, slots)
            }
            Op::ArrayNewElem { ty, segment } => {
                let count = self.pop_u32()?;
                let offset = self.pop_u32()?;
                let slots = {
                    let segments = self.elems.try_borrow().map_err(|_| Trap::Inconsistent)?;
                    let items = segments.get(segment as usize).ok_or(Trap::Inconsistent)?;
                    let part = range(items.len(), offset, count, Trap::BadArrayNewInitElem)?;
                    items[part].to_vec()
                };
                self.charge(count)?;
                allocate(self.layout(ty)?, slots)
            }
            Op::StructGet { field, .. } => {
                let bits = self.pop()?;
                let object = self.object(bits, Trap::NullAccess)?;
                let stored = *object
                    .slots
                    .borrow()
                    .get(field as usize)
                    .ok_or(Trap::Inconsistent)?;
                return Ok(self.load_function(stored));
            }
            Op::ArrayGet { .. } => {
                let index = self.pop_u32()?;
                let bits = self.pop()?;
                let object = self.object(bits, Trap::NullAccess)?;
                let at = range(object.len(), index, 1, Trap::OutOfBoundsArrayGet)?.start;
                let stored = object.slots.borrow()[at];
                return Ok(self.load_function(stored));
            }
            Op::StructSet { field, .. } => {
                let value = self.pop()?;
                let bits = self.pop()?;
                let object = self.object(bits, Trap::NullAccess)?;
                write(object, field as usize, vec![value])
            }
            Op::ArraySet { .. } => {
                let value = self.pop()?;
                let index = self.pop_u32()?;
                let bits = self.pop()?;
                let object = self.object(bits, Trap::NullAccess)?;
                let at = range(object.len(), index, 1, Trap::OutOfBoundsArraySet)?.start;
                write(object, at, vec![value])
            }
            Op::ArrayFill { .. } => {
                let count = self.pop_u32()?;
                let value = self.pop()?;
                let offset = self.pop_u32()?;
                let bits = self.pop()?;
                let object = self.object(bits, Trap::NullAccess)?;
                let part = range(object.len(), offset, count, Trap::OutOfBoundsArrayFill)?;
                self.charge(count)?;
                write(object, part.start, vec![value; count as usize])
            }
            Op::ArrayInitElem { segment, .. } => {
                let count = self.pop_u32()?;
                let source = self.pop_u32()?;
                let offset = self.pop_u32()?;
                let bits = self.pop()?;
                let object = self.object(bits, Trap::NullArrayInitElem)?;
                let segments = self.elems.try_borrow().map_err(|_| Trap::Inconsistent)?;
                let items = segments.get(segment as usize).ok_or(Trap::Inconsistent)?;
                let to = range(object.len(), offset, count, Trap::OutOfBoundsArrayInitElem)?;
                let from = range(items.len(), source, count, Trap::OutOfBoundsArrayInitElem)?;
                let items = items[from].to_vec();
                drop(segments);
                self.charge(count)?;
                write(object, to.start, items)
            }
            Op::ArrayCopy { .. } | Op::ArrayLen | Op::ArrayInitData { .. } => {
                return Err(Trap::Inconsistent);
            }
        }))
    }

    /// Pushes a stored function reference, which only the embedding can turn
    /// into one of this instance unless it is null.
    fn load_function(&mut self, stored: u64) -> Option<Request> {
        if stored == NULL_REF {
            self.stack.push(NULL_REF);
            return None;
        }
        Some(Request::access(0, RefAccess::Load(stored)))
    }

    /// Performs an instruction that [`Op::needs_embedding`] does not name.
    pub(crate) fn gc_op(&mut self, op: Op) -> Result<(), Trap> {
        match op {
            Op::StructGet {
                field,
                access,
                signed,
            } => {
                let bits = self.pop()?;
                let object = self.object(bits, Trap::NullAccess)?;
                let slots = object.slots.borrow();
                let at = field as usize;
                let value = slots
                    .get(at..at + access.slots())
                    .ok_or(Trap::Inconsistent)?;
                if access == Access::Vector {
                    self.stack.extend_from_slice(value);
                } else {
                    self.stack.push(extend(value[0], access, signed));
                }
            }
            Op::StructSet { field, access } => {
                let at = field as usize;
                let mut value = [0; 2];
                for slot in value[..access.slots()].iter_mut().rev() {
                    *slot = self.pop()?;
                }
                let bits = self.pop()?;
                let object = self.object(bits, Trap::NullAccess)?;
                let mut slots = object.slots.borrow_mut();
                let target = slots
                    .get_mut(at..at + access.slots())
                    .ok_or(Trap::Inconsistent)?;
                value[0] = pack(value[0], access);
                target.copy_from_slice(&value[..access.slots()]);
            }
            Op::ArrayGet { access, signed } => {
                let index = self.pop_u32()?;
                let bits = self.pop()?;
                let object = self.object(bits, Trap::NullAccess)?;
                let at = range(object.len(), index, 1, Trap::OutOfBoundsArrayGet)?.start
                    * access.slots();
                let slots = object.slots.borrow();
                if access == Access::Vector {
                    self.stack.extend_from_slice(&slots[at..at + 2]);
                } else {
                    self.stack.push(extend(slots[at], access, signed));
                }
            }
            Op::ArraySet { access } => {
                let mut value = [0; 2];
                for slot in value[..access.slots()].iter_mut().rev() {
                    *slot = self.pop()?;
                }
                let index = self.pop_u32()?;
                let bits = self.pop()?;
                let object = self.object(bits, Trap::NullAccess)?;
                let at = range(object.len(), index, 1, Trap::OutOfBoundsArraySet)?.start
                    * access.slots();
                value[0] = pack(value[0], access);
                object.slots.borrow_mut()[at..at + access.slots()]
                    .copy_from_slice(&value[..access.slots()]);
            }
            Op::ArrayLen => {
                let bits = self.pop()?;
                let object = self.object(bits, Trap::NullAccess)?;
                self.stack.push(object.len() as u64);
            }
            Op::ArrayFill { access } => {
                let count = self.pop_u32()?;
                let mut value = [0; 2];
                for slot in value[..access.slots()].iter_mut().rev() {
                    *slot = self.pop()?;
                }
                let offset = self.pop_u32()?;
                let bits = self.pop()?;
                let object = self.object(bits, Trap::NullAccess)?;
                let part = range(object.len(), offset, count, Trap::OutOfBoundsArrayFill)?;
                let width = access.slots();
                value[0] = pack(value[0], access);
                for element in object.slots.borrow_mut()[part.start * width..part.end * width]
                    .chunks_exact_mut(width)
                {
                    element.copy_from_slice(&value[..width]);
                }
                self.charge(count)?;
            }
            Op::ArrayCopy { access } => {
                let count = self.pop_u32()?;
                let source_offset = self.pop_u32()?;
                let source_bits = self.pop()?;
                let offset = self.pop_u32()?;
                let bits = self.pop()?;
                let destination = self.object(bits, Trap::NullAccess)?;
                let source = self.object(source_bits, Trap::NullAccess)?;
                let to = range(destination.len(), offset, count, Trap::OutOfBoundsArrayCopy)?;
                let from = range(
                    source.len(),
                    source_offset,
                    count,
                    Trap::OutOfBoundsArrayCopy,
                )?;
                let width = access.slots();
                let from = from.start * width..from.end * width;
                if Rc::ptr_eq(&destination, &source) {
                    destination
                        .slots
                        .borrow_mut()
                        .copy_within(from, to.start * width);
                } else {
                    let source = source.slots.borrow();
                    destination.slots.borrow_mut()[to.start * width..to.end * width]
                        .copy_from_slice(&source[from]);
                }
                self.charge(count)?;
            }
            Op::ArrayInitData { ty, segment } => {
                let count = self.pop_u32()?;
                let source = self.pop_u32()?;
                let offset = self.pop_u32()?;
                let bits = self.pop()?;
                let object = self.object(bits, Trap::NullArrayInitData)?;
                let layout = self.layout(ty)?;
                let (_, access) = layout.fields[0];
                let elements = self.data_elements(ty, segment, source, count)?;
                let to = range(object.len(), offset, count, Trap::OutOfBoundsArrayInitData)?;
                let elements = elements.ok_or(Trap::OutOfBoundsArrayInitData)?;
                let width = access.slots();
                object.slots.borrow_mut()[to.start * width..to.end * width]
                    .copy_from_slice(&elements);
                self.charge(count)?;
            }
            Op::ArrayInitElem { segment, access } => {
                let count = self.pop_u32()?;
                let source = self.pop_u32()?;
                let offset = self.pop_u32()?;
                let bits = self.pop()?;
                let object = self.object(bits, Trap::NullArrayInitElem)?;
                let elems = Rc::clone(&self.elems);
                let segments = elems.try_borrow().map_err(|_| Trap::Inconsistent)?;
                let items = segments.get(segment as usize).ok_or(Trap::Inconsistent)?;
                let to = range(object.len(), offset, count, Trap::OutOfBoundsArrayInitElem)?;
                let from = range(items.len(), source, count, Trap::OutOfBoundsArrayInitElem)?;
                let width = access.slots();
                object.slots.borrow_mut()[to.start * width..to.end * width]
                    .copy_from_slice(&items[from]);
                drop(segments);
                self.charge(count)?;
            }
            Op::StructNew { .. }
            | Op::ArrayNew { .. }
            | Op::ArrayNewFixed { .. }
            | Op::ArrayNewData { .. }
            | Op::ArrayNewElem { .. } => return Err(Trap::Inconsistent),
        }
        Ok(())
    }

    /// The slots of `count` elements of data segment `segment` from byte
    /// `offset`, for the array type `ty`, or `None` when the segment is short.
    pub(crate) fn data_elements(
        &self,
        ty: u32,
        segment: u32,
        offset: u32,
        count: u32,
    ) -> Result<Option<Vec<u64>>, Trap> {
        let layout = self.layout(ty)?;
        let (_, access) = layout.fields[0];
        let size = access.element_bytes(layout.storage[0]);
        let segments = self.data.try_borrow().map_err(|_| Trap::Inconsistent)?;
        let data = segments.get(segment as usize).ok_or(Trap::Inconsistent)?;
        let Some(bytes) = u64::from(count)
            .checked_mul(size as u64)
            .and_then(|length| length.checked_add(u64::from(offset)))
            .filter(|&end| end <= data.len() as u64)
            .map(|end| &data[offset as usize..end as usize])
        else {
            return Ok(None);
        };
        let mut slots = Vec::new();
        slots
            .try_reserve_exact(count as usize * access.slots())
            .map_err(|_| Trap::OutOfFuel)?;
        for element in bytes.chunks_exact(size) {
            gc::decode_element(element, &mut slots);
        }
        Ok(Some(slots))
    }

    pub(crate) fn layout(&self, ty: u32) -> Result<Rc<gc::Layout>, Trap> {
        self.layouts
            .get(ty as usize)
            .and_then(Clone::clone)
            .ok_or(Trap::Inconsistent)
    }

    /// Whether the non-function reference in `bits` is a value of `heap`,
    /// whose concrete index is a type identity.
    pub(super) fn reference_is(&self, bits: u64, heap: Heap) -> Result<bool, Trap> {
        let Some(handle) = gc::handle(bits) else {
            return Ok(false);
        };
        Ok(match heap {
            Heap::Extern | Heap::Exn | Heap::Gc(GcHeap::Any) => true,
            Heap::Gc(heap) => {
                if handle >= I31 {
                    return Ok(matches!(heap, GcHeap::Eq | GcHeap::I31));
                }
                let Some(object) = self.gc.get(handle) else {
                    // A host value, which is only `any`.
                    return Ok(false);
                };
                let layout = &object.layout;
                match heap {
                    GcHeap::Eq => true,
                    GcHeap::Struct => !layout.array,
                    GcHeap::Array => layout.array,
                    GcHeap::StructType(id) | GcHeap::ArrayType(id) => {
                        types::is_subtype_id(layout.id, id)
                    }
                    _ => false,
                }
            }
            _ => false,
        })
    }

    /// Charges fuel for work on `count` elements.
    pub(crate) fn charge(&mut self, count: u32) -> Result<(), Trap> {
        self.fuel = self
            .fuel
            .checked_sub(u64::from(count / 64))
            .ok_or(Trap::OutOfFuel)?;
        Ok(())
    }
}
