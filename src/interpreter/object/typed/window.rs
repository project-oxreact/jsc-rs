// SPDX-License-Identifier: BSD-3-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from the typed array fast paths of WebKit revision
// 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/jit/JITPropertyAccess.cpp (`emitIntTypedArrayGetByVal`,
//     `emitFloatTypedArrayGetByVal` and the put counterparts),
//   Source/JavaScriptCore/runtime/JSGenericTypedArrayViewInlines.h
// See src/baseline/WEBKIT-LICENSES for complete original notices and terms.

//! The views and buffers that generated code may touch for the length of one native run.
//!
//! Machine code never receives a pointer into the engine's storage. For the duration of one
//! native run, the host copies the bytes of a fixed buffer into an image it owns and generated
//! code works on that image; every exit writes the image back before anything else can look at
//! the buffer. That is sound only because nothing a script can do runs while generated code
//! does, so this module admits exactly the buffers for which the copy is faithful:
//!
//! * not shared, not resizable and not detached, so no other thread and no other operation of
//!   the run can change length, contents or ownership;
//! * not the view of a WebAssembly memory, whose bytes belong to the instance;
//! * small, so a copy costs less than the handoffs it replaces.
//!
//! The image is the raw bytes, so a NaN payload, a signed zero or any other bit pattern that
//! generated code does not touch survives the round trip unchanged.

use super::Slot;
use crate::buffers::{ArrayBuffer, ElementType, TypedArray};
use crate::interpreter::RuntimeValue as R;

/// The most bytes of one buffer an image may hold.
pub(crate) const MAX_IMAGE_BYTES: usize = 1 << 15;

/// A view that generated code may touch, and where it lies in its buffer.
#[derive(Clone, Debug)]
pub(crate) struct WindowView {
    pub buffer: ArrayBuffer,
    pub element: ElementType,
    pub byte_offset: usize,
    pub length: usize,
}

impl WindowView {
    /// The bytes the elements occupy.
    pub(crate) fn byte_length(&self) -> usize {
        self.length * self.element.size()
    }
}

/// The view `base` is, when generated code may touch its elements.
pub(crate) fn window_view(base: &R) -> Option<WindowView> {
    let R::Object(object) = base else {
        return None;
    };
    let Slot::View(view) = object.typed_slot()? else {
        return None;
    };
    let element = view.element_type();
    // Float16 and the BigInt elements are not converted in generated code.
    if element.is_bigint() || element == ElementType::Float16 {
        return None;
    }
    let buffer = view.buffer();
    if buffer.is_shared()
        || buffer.is_resizable()
        || buffer.max_byte_length().is_some()
        || buffer.is_memory()
        || buffer.is_detached()
        || view.is_detached()
        || view.is_out_of_bounds()
    {
        return None;
    }
    let length = view.length();
    let byte_offset = view.byte_offset();
    let end = length
        .checked_mul(element.size())?
        .checked_add(byte_offset)?;
    if end > buffer.byte_length() || buffer.byte_length() > MAX_IMAGE_BYTES {
        return None;
    }
    Some(WindowView {
        buffer,
        element,
        byte_offset,
        length,
    })
}

/// A copy of the bytes of one buffer, owned by the host.
#[derive(Debug)]
pub(crate) struct BufferImage {
    buffer: ArrayBuffer,
    bytes: Vec<u8>,
}

impl BufferImage {
    /// Copies the bytes of `buffer`, or `None` when they cannot be copied whole.
    pub(crate) fn read(buffer: &ArrayBuffer) -> Option<Self> {
        let length = buffer.byte_length();
        if length > MAX_IMAGE_BYTES {
            return None;
        }
        let whole = TypedArray::new(buffer, ElementType::Uint8, 0, None).ok()?;
        let bytes = whole.raw_bytes(0, length)?;
        Some(Self {
            buffer: buffer.clone(),
            bytes,
        })
    }

    /// Whether this is the image of `buffer`.
    pub(crate) fn is_of(&self, buffer: &ArrayBuffer) -> bool {
        self.buffer.is_same_buffer(buffer)
    }

    /// The image's bytes, which generated code reads and writes through its address.
    pub(crate) fn bytes_mut(&mut self) -> &mut [u8] {
        &mut self.bytes
    }

    /// The number of bytes in the image.
    pub(crate) fn len(&self) -> usize {
        self.bytes.len()
    }

    /// Gives the bytes back to the buffer. A buffer that no longer takes them whole is a bug of
    /// this module, since nothing may run between the copy and this call, so it is reported.
    pub(crate) fn write_back(&mut self) -> bool {
        let Ok(whole) = TypedArray::new(&self.buffer, ElementType::Uint8, 0, None) else {
            return false;
        };
        whole.write_view_bytes(0, &mut self.bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_image_round_trips_every_bit_pattern() {
        let buffer = ArrayBuffer::new(16);
        let floats = TypedArray::new(&buffer, ElementType::Float64, 0, None).unwrap();
        floats.set_number(0, f64::NAN).unwrap();
        floats.set_number(1, -0.0).unwrap();
        let payload = TypedArray::new(&buffer, ElementType::Uint8, 0, None).unwrap();
        payload.set_number(0, 7.0).unwrap();
        let before = payload.raw_bytes(0, 16).unwrap();
        let mut image = BufferImage::read(&buffer).unwrap();
        assert!(image.is_of(&buffer));
        assert!(!image.is_of(&ArrayBuffer::new(16)));
        assert!(image.write_back());
        assert_eq!(payload.raw_bytes(0, 16).unwrap(), before);
        image.bytes_mut()[15] = 0x80;
        assert!(image.write_back());
        assert_eq!(payload.raw_bytes(15, 1).unwrap(), vec![0x80]);
        assert_eq!(image.len(), 16);
    }

    #[test]
    fn a_buffer_above_the_cap_has_no_image() {
        assert!(BufferImage::read(&ArrayBuffer::new(MAX_IMAGE_BYTES + 1)).is_none());
        assert!(BufferImage::read(&ArrayBuffer::new(MAX_IMAGE_BYTES)).is_some());
    }
}
