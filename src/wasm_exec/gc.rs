// SPDX-License-Identifier: BSD-3-Clause
//! Structs and arrays. A reference to one is a reference slot holding a handle
//! of the realm, as an `externref` is, and the handle indexes [`Heap`]. A
//! function reference stored in a field is a handle too (of the function
//! object), so that it means the same in every instance; only the embedding
//! can turn it into an index of an instance.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::wasm_module::{Composite, Module, Storage, ValType};

use super::NULL_REF;

/// The handles from here on name no object: the low 31 bits are an `i31`.
pub(crate) const I31: u32 = 1 << 31;

/// The most bytes of fields one array may have (`maxArraySizeInBytes`).
pub(crate) const MAX_ARRAY_BYTES: u64 = 1 << 30;

/// The reference slot of the `i31` with the low 31 bits of `value`.
pub(crate) fn i31_slot(value: u32) -> u64 {
    u64::from(I31 | (value & (I31 - 1))) + 1
}

/// The handle in a non-null reference slot.
pub(crate) fn handle(bits: u64) -> Option<u32> {
    u32::try_from(bits.checked_sub(1)?).ok()
}

/// How a field or element is stored and accessed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Access {
    I8,
    I16,
    /// A number of one slot; the high half of a 32 bit one is zero.
    Word,
    /// A reference outside the function hierarchy.
    Ref,
    /// A function reference, which the slot holds by handle.
    Func,
    Vector,
}

impl Access {
    pub(crate) fn of(storage: Storage) -> Access {
        match storage {
            Storage::I8 => Access::I8,
            Storage::I16 => Access::I16,
            Storage::Value(ValType::V128) => Access::Vector,
            Storage::Value(ty) if ty.is_func() => Access::Func,
            Storage::Value(ty) if ty.is_ref() => Access::Ref,
            Storage::Value(_) => Access::Word,
        }
    }

    /// The slots one value takes, in an object and on the operand stack.
    pub(crate) fn slots(self) -> usize {
        match self {
            Access::Vector => 2,
            _ => 1,
        }
    }

    pub(crate) fn is_reference(self) -> bool {
        matches!(self, Access::Ref | Access::Func)
    }

    /// The bits of a numeric element read from a data segment.
    pub(crate) fn element_bytes(self, storage: Storage) -> usize {
        match self {
            Access::Vector => 16,
            _ => storage.bytes(),
        }
    }
}

/// What the objects of one struct or array type look like.
#[derive(Debug)]
pub(crate) struct Layout {
    /// The type's process-wide identity.
    pub id: u32,
    pub array: bool,
    /// Each field's first slot and access; an array has its element here.
    pub fields: Vec<(u32, Access)>,
    pub storage: Vec<Storage>,
    /// The slots of a struct, or of one element of an array.
    pub width: usize,
}

impl Layout {
    /// The layouts of the module's types, `None` for a function type.
    pub(crate) fn of(module: &Module<'_>) -> Vec<Option<Rc<Layout>>> {
        module
            .type_defs
            .iter()
            .zip(&module.type_ids)
            .map(|(definition, &id)| {
                let (array, storage) = match &definition.composite {
                    Composite::Func => return None,
                    Composite::Struct(fields) => {
                        (false, fields.iter().map(|field| field.storage).collect())
                    }
                    Composite::Array(element) => (true, vec![element.storage]),
                };
                let storage: Vec<Storage> = storage;
                let mut width = 0;
                let fields = storage
                    .iter()
                    .map(|&storage| {
                        let access = Access::of(storage);
                        let at = width;
                        width += access.slots();
                        (at as u32, access)
                    })
                    .collect();
                Some(Rc::new(Layout {
                    id,
                    array,
                    fields,
                    storage,
                    width,
                }))
            })
            .collect()
    }
}

#[derive(Debug)]
pub(crate) struct Object {
    pub layout: Rc<Layout>,
    pub slots: RefCell<Vec<u64>>,
    /// The handle under which [`Heap`] last listed this object.
    pub handle: Cell<u32>,
}

impl Object {
    pub(crate) fn new(layout: Rc<Layout>, slots: Vec<u64>) -> Rc<Object> {
        Rc::new(Object {
            layout,
            slots: RefCell::new(slots),
            handle: Cell::new(u32::MAX),
        })
    }

    /// The elements of an array.
    pub(crate) fn len(&self) -> usize {
        self.slots.borrow().len() / self.layout.width.max(1)
    }

    /// The handles of the references the object holds.
    pub(crate) fn visit_handles(&self, visit: &mut dyn FnMut(u32)) {
        let Ok(slots) = self.slots.try_borrow() else {
            return;
        };
        let layout = &self.layout;
        let mut offer = |bits: u64| {
            if bits != NULL_REF
                && let Some(handle) = handle(bits)
                && handle < I31
            {
                visit(handle);
            }
        };
        if layout.array {
            if layout.fields[0].1.is_reference() {
                slots.iter().for_each(|&bits| offer(bits));
            }
        } else {
            for &(at, access) in &layout.fields {
                if access.is_reference()
                    && let Some(&bits) = slots.get(at as usize)
                {
                    offer(bits);
                }
            }
        }
    }
}

/// The objects of a realm by handle.
#[derive(Clone, Default, Debug)]
pub(crate) struct Heap(Rc<RefCell<Vec<Option<Rc<Object>>>>>);

impl Heap {
    pub(crate) fn get(&self, handle: u32) -> Option<Rc<Object>> {
        self.0.borrow().get(handle as usize)?.clone()
    }

    pub(crate) fn set(&self, handle: u32, object: Rc<Object>) {
        let mut objects = self.0.borrow_mut();
        let index = handle as usize;
        if index >= objects.len() {
            objects.resize(index + 1, None);
        }
        object.handle.set(handle);
        objects[index] = Some(object);
    }

    pub(crate) fn remove(&self, handle: u32) -> bool {
        self.0
            .borrow_mut()
            .get_mut(handle as usize)
            .and_then(Option::take)
            .is_some()
    }
}

/// An instruction on structs, arrays and the references of their hierarchy.
/// Type and segment operands index the running module.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Op {
    StructNew {
        ty: u32,
        default: bool,
    },
    StructGet {
        field: u32,
        access: Access,
        signed: bool,
    },
    StructSet {
        field: u32,
        access: Access,
    },
    ArrayNew {
        ty: u32,
        default: bool,
    },
    ArrayNewFixed {
        ty: u32,
        count: u32,
    },
    ArrayNewData {
        ty: u32,
        segment: u32,
    },
    ArrayNewElem {
        ty: u32,
        segment: u32,
    },
    ArrayGet {
        access: Access,
        signed: bool,
    },
    ArraySet {
        access: Access,
    },
    ArrayLen,
    ArrayFill {
        access: Access,
    },
    ArrayCopy {
        access: Access,
    },
    ArrayInitData {
        ty: u32,
        segment: u32,
    },
    ArrayInitElem {
        segment: u32,
        access: Access,
    },
}

impl Op {
    /// Whether only the embedding can perform it: it makes an object, or
    /// turns a stored function reference into one of this instance.
    pub(crate) fn needs_embedding(self) -> bool {
        match self {
            Op::StructNew { .. }
            | Op::ArrayNew { .. }
            | Op::ArrayNewFixed { .. }
            | Op::ArrayNewData { .. }
            | Op::ArrayNewElem { .. } => true,
            Op::StructGet { access, .. }
            | Op::StructSet { access, .. }
            | Op::ArrayGet { access, .. }
            | Op::ArraySet { access }
            | Op::ArrayFill { access }
            | Op::ArrayInitElem { access, .. } => access == Access::Func,
            // Copies handles, which mean the same everywhere.
            Op::ArrayCopy { .. } | Op::ArrayLen | Op::ArrayInitData { .. } => false,
        }
    }
}

/// One numeric element of a data segment, as the slots of an array element.
pub(crate) fn decode_element(bytes: &[u8], out: &mut Vec<u64>) {
    for chunk in bytes.chunks(8) {
        let mut word = [0; 8];
        word[..chunk.len()].copy_from_slice(chunk);
        out.push(u64::from_le_bytes(word));
    }
}
