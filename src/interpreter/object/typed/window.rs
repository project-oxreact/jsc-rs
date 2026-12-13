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
//! * imaged only in part, a range at a time, so a large view costs what the part its code
//!   touches costs, and a range is small, so a copy costs less than the handoffs it replaces.
//!
//! The image is the raw bytes, so a NaN payload, a signed zero or any other bit pattern that
//! generated code does not touch survives the round trip unchanged.

use super::Slot;
use crate::buffers::{ArrayBuffer, BlockShape, ElementType, TypedArray};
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
    // The BigInt elements are not converted in generated code.
    if element.is_bigint() {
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
    if end > buffer.byte_length() {
        return None;
    }
    Some(WindowView {
        buffer,
        element,
        byte_offset,
        length,
    })
}

/// The most bytes of one buffer a sparse image may stage. The runs of one are far fewer bytes
/// than the span they lie in, but each costs a copy of its own, so a sparse image is held to
/// less than a dense one.
pub(crate) const MAX_SPARSE_BYTES: usize = MAX_IMAGE_BYTES / 2;

/// A copy of a range of the bytes of one buffer, owned by the host, or of the runs of bytes of
/// one that a strided loop works on, one run after another.
#[derive(Debug)]
pub(crate) struct BufferImage {
    buffer: ArrayBuffer,
    /// The offset in the buffer of the first byte of the image, which for runs is the first
    /// byte of the first run.
    start: usize,
    bytes: Vec<u8>,
    /// The runs the bytes are of, or `None` for a range.
    runs: Option<BlockShape>,
}

impl BufferImage {
    /// Copies `length` bytes of `buffer` from `start`, or `None` when the range is not inside
    /// the buffer or is too large to image.
    pub(crate) fn read(buffer: &ArrayBuffer, start: usize, length: usize) -> Option<Self> {
        if length > MAX_IMAGE_BYTES || start.checked_add(length)? > buffer.byte_length() {
            return None;
        }
        let whole = TypedArray::new(buffer, ElementType::Uint8, 0, None).ok()?;
        let bytes = whole.raw_bytes(start, length)?;
        Some(Self {
            buffer: buffer.clone(),
            start,
            bytes,
            runs: None,
        })
    }

    /// Copies the runs of `shape` of `buffer`, one after another, or `None` when the shape is
    /// not one the buffer gives runs of or the copy is too large to image.
    #[allow(dead_code)] // Used by the typed windows of the baseline tier, which come after.
    pub(crate) fn read_runs(buffer: &ArrayBuffer, shape: BlockShape) -> Option<Self> {
        let bytes = buffer.read_blocks(shape, MAX_SPARSE_BYTES)?;
        Some(Self {
            buffer: buffer.clone(),
            start: shape.start,
            bytes,
            runs: Some(shape),
        })
    }

    /// An image of the runs of `shape` of `buffer` that is `bytes`, which the caller knows to be
    /// what the buffer holds there, as [`Self::adopt`] has it for a range. The shape must be the
    /// one the bytes were read for, and be good for the buffer.
    #[allow(dead_code)] // Used by the typed windows of the baseline tier, which come after.
    pub(crate) fn adopt_runs(
        buffer: &ArrayBuffer,
        shape: BlockShape,
        bytes: Vec<u8>,
    ) -> Option<Self> {
        (shape.width != 0
            && Some(bytes.len()) == shape.blocks.checked_mul(shape.width)
            && buffer.has_blocks(shape, MAX_SPARSE_BYTES))
        .then(|| Self {
            buffer: buffer.clone(),
            start: shape.start,
            bytes,
            runs: Some(shape),
        })
    }

    /// The runs the image is of, or `None` for an image of a range.
    #[allow(dead_code)] // Used by the typed windows of the baseline tier, which come after.
    pub(crate) fn runs(&self) -> Option<BlockShape> {
        self.runs
    }

    /// The buffer's epoch now, which says whether its bytes are still as they were when this
    /// number was last the same; see [`ArrayBuffer::mutation_epoch`].
    pub(crate) fn epoch(&self) -> Option<u64> {
        self.buffer.mutation_epoch()
    }

    /// An image of `buffer` that is `bytes` from `start`, which the caller knows to be what the
    /// buffer holds there: the bytes of an earlier image, taken back while the buffer's epoch
    /// has not changed.
    pub(crate) fn adopt(buffer: &ArrayBuffer, start: usize, bytes: Vec<u8>) -> Option<Self> {
        let end = start.checked_add(bytes.len())?;
        (bytes.len() <= MAX_IMAGE_BYTES && end <= buffer.byte_length()).then(|| Self {
            buffer: buffer.clone(),
            start,
            bytes,
            runs: None,
        })
    }

    /// Takes the image's start and bytes, and lets go of the buffer.
    pub(crate) fn into_bytes(self) -> (usize, Vec<u8>) {
        (self.start, self.bytes)
    }

    /// Keeps only `start..end` of the image, which must lie inside it and not be empty. Returns
    /// whether it did.
    pub(crate) fn trim(&mut self, start: usize, end: usize) -> bool {
        if self.runs.is_some() {
            return false;
        }
        let image_end = self.start + self.bytes.len();
        if start >= end || start < self.start || end > image_end {
            return false;
        }
        self.bytes.truncate(end - self.start);
        self.bytes.drain(..start - self.start);
        self.start = start;
        true
    }

    /// Widens the image to `start..end`, which must contain it, reading from the buffer only
    /// the bytes the image did not have. Returns the number of bytes read, or `None`, leaving the
    /// image as it was, when the range is too large or not inside the buffer.
    pub(crate) fn widen(&mut self, start: usize, end: usize) -> Option<usize> {
        if self.runs.is_some() {
            return None;
        }
        let image_end = self.start + self.bytes.len();
        if start > self.start || end < image_end || end - start > MAX_IMAGE_BYTES {
            return None;
        }
        if end > self.buffer.byte_length() {
            return None;
        }
        let whole = TypedArray::new(&self.buffer, ElementType::Uint8, 0, None).ok()?;
        let mut widened = whole.raw_bytes(start, self.start - start)?;
        widened.extend_from_slice(&self.bytes);
        widened.extend_from_slice(&whole.raw_bytes(image_end, end - image_end)?);
        let read = (self.start - start) + (end - image_end);
        self.bytes = widened;
        self.start = start;
        Some(read)
    }

    /// The image's bytes, which generated code reads and writes through its address.
    pub(crate) fn bytes_mut(&mut self) -> &mut [u8] {
        &mut self.bytes
    }

    /// The number of bytes in the image.
    pub(crate) fn len(&self) -> usize {
        self.bytes.len()
    }

    /// The offset in the buffer of the image's first byte.
    pub(crate) fn start(&self) -> usize {
        self.start
    }

    /// Gives bytes `from..to` of the image back to the buffer, and no others, so that bytes
    /// the image holds only as a copy are never written. Returns whether the buffer took
    /// them: nothing may run between the copy and this call, so a `false` is a bug of this
    /// module, and the caller reports it.
    ///
    /// For an image of runs, the bytes are numbered as the image has them, one run after another,
    /// and every run any of them lies in is given back whole. That is every byte of those runs
    /// the image holds, which is what the buffer holds too: no run of an image lies where any
    /// other image of the same buffer does, and nothing else runs between the copy and this call.
    pub(crate) fn write_back(&mut self, from: usize, to: usize) -> bool {
        if from >= to {
            return true;
        }
        if let Some(shape) = self.runs {
            if to > self.bytes.len() || shape.width == 0 {
                return false;
            }
            let (first, last) = (from / shape.width, (to - 1) / shape.width);
            let Some(bytes) = self
                .bytes
                .get(first * shape.width..(last + 1) * shape.width)
            else {
                return false;
            };
            return self
                .buffer
                .write_blocks(shape, first, bytes, MAX_SPARSE_BYTES);
        }
        let Some(range) = self.bytes.get_mut(from..to) else {
            return false;
        };
        let Some(offset) = self.start.checked_add(from) else {
            return false;
        };
        let Ok(whole) = TypedArray::new(&self.buffer, ElementType::Uint8, 0, None) else {
            return false;
        };
        whole.write_view_bytes(offset, range)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_image_round_trips_every_bit_pattern_and_only_the_bytes_asked_for() {
        let buffer = ArrayBuffer::new(32);
        let floats = TypedArray::new(&buffer, ElementType::Float64, 0, None).unwrap();
        floats.set_number(0, f64::NAN).unwrap();
        floats.set_number(1, -0.0).unwrap();
        let bytes = TypedArray::new(&buffer, ElementType::Uint8, 0, None).unwrap();
        bytes.set_number(0, 7.0).unwrap();
        let before = bytes.raw_bytes(0, 32).unwrap();
        let mut image = BufferImage::read(&buffer, 8, 16).unwrap();
        assert_eq!((image.start(), image.len()), (8, 16));
        assert!(image.write_back(0, 16));
        assert_eq!(bytes.raw_bytes(0, 32).unwrap(), before);
        // Change the buffer behind the image: a write of bytes 4..8 of the image must leave
        // every other byte of the buffer as the buffer has it, not as the copy has it.
        bytes.set_number(8, 1.0).unwrap();
        bytes.set_number(20, 2.0).unwrap();
        image.bytes_mut()[5] = 0x80;
        assert!(image.write_back(4, 8));
        assert_eq!(bytes.raw_bytes(8, 1).unwrap(), vec![1]);
        assert_eq!(bytes.raw_bytes(13, 1).unwrap(), vec![0x80]);
        assert_eq!(bytes.raw_bytes(20, 1).unwrap(), vec![2]);
        assert!(image.write_back(5, 5));
        assert!(!image.write_back(0, 17));
    }

    #[test]
    fn an_image_taken_back_by_its_bytes_widens_by_reading_only_what_it_lacks() {
        let buffer = ArrayBuffer::new(64);
        let bytes = TypedArray::new(&buffer, ElementType::Uint8, 0, None).unwrap();
        for i in 0..64 {
            bytes.set_number(i, f64::from(i as u32)).unwrap();
        }
        let image = BufferImage::read(&buffer, 16, 16).unwrap();
        let epoch = image.epoch();
        assert!(epoch.is_some());
        let (start, kept) = image.into_bytes();
        assert_eq!((start, kept.len()), (16, 16));
        let mut again = BufferImage::adopt(&buffer, start, kept).unwrap();
        assert_eq!(again.epoch(), epoch);
        assert_eq!(again.widen(8, 40), Some(8 + 8));
        assert_eq!((again.start(), again.len()), (8, 32));
        let expected: Vec<u8> = (8..40).collect();
        assert_eq!(again.bytes_mut(), expected.as_slice());
        // Not a widening: a range that does not contain the image, or is not in the buffer.
        assert_eq!(again.widen(9, 40), None);
        assert_eq!(again.widen(8, 39), None);
        assert_eq!(again.widen(0, 65), None);
        assert_eq!(again.len(), 32);
        assert_eq!(again.widen(8, 40), Some(0));
        // Trimmed to the part a new range shares with it, then widened to that range, it holds
        // the bytes of the buffer there and has read only the part it lacked.
        assert!(again.trim(20, 30));
        assert_eq!((again.start(), again.len()), (20, 10));
        assert_eq!(again.widen(18, 36), Some(2 + 6));
        let expected: Vec<u8> = (18..36).collect();
        assert_eq!(again.bytes_mut(), expected.as_slice());
        assert!(!again.trim(18, 18) && !again.trim(10, 20) && !again.trim(20, 40));
        assert_eq!((again.start(), again.len()), (18, 18));
        assert_eq!(again.epoch(), epoch);
        // An image adopted over bytes that do not fit the buffer is refused.
        assert!(BufferImage::adopt(&buffer, 60, vec![0; 8]).is_none());
        assert!(BufferImage::adopt(&buffer, usize::MAX, vec![0; 2]).is_none());
        // Its epoch moves when anything writes the buffer, and so a holder of the old one knows.
        bytes.set_number(0, 9.0).unwrap();
        assert_ne!(again.epoch(), epoch);
    }

    #[test]
    fn a_range_outside_the_buffer_or_above_the_cap_has_no_image() {
        let buffer = ArrayBuffer::new(MAX_IMAGE_BYTES * 2);
        assert!(BufferImage::read(&buffer, 0, MAX_IMAGE_BYTES + 1).is_none());
        assert!(BufferImage::read(&buffer, 0, MAX_IMAGE_BYTES).is_some());
        assert!(BufferImage::read(&buffer, MAX_IMAGE_BYTES, MAX_IMAGE_BYTES).is_some());
        assert!(BufferImage::read(&buffer, MAX_IMAGE_BYTES + 1, MAX_IMAGE_BYTES).is_none());
        assert!(BufferImage::read(&buffer, usize::MAX, 2).is_none());
    }

    fn counting(buffer: &ArrayBuffer, length: usize) -> TypedArray {
        let bytes = TypedArray::new(buffer, ElementType::Uint8, 0, None).unwrap();
        for at in 0..length {
            bytes.set_number(at as u64, at as f64).unwrap();
        }
        bytes
    }

    fn runs(start: usize, pitch: usize, width: usize, blocks: usize) -> BlockShape {
        BlockShape {
            start,
            pitch,
            width,
            blocks,
        }
    }

    #[test]
    fn an_image_of_runs_holds_the_runs_one_after_another_and_gives_back_whole_runs_it_touched() {
        let buffer = ArrayBuffer::new(80);
        let bytes = counting(&buffer, 80);
        let shape = runs(8, 16, 8, 4);
        let mut image = BufferImage::read_runs(&buffer, shape).unwrap();
        assert_eq!(
            (image.start(), image.len(), image.runs()),
            (8, 32, Some(shape))
        );
        let expected: Vec<u8> = [8, 24, 40, 56].iter().flat_map(|&at| at..at + 8).collect();
        assert_eq!(image.bytes_mut(), expected.as_slice());
        // A store in the second run and the third, and a change of a byte of the fourth that is
        // not claimed: the buffer takes the two runs and not the fourth.
        image.bytes_mut()[9] = 0xAA;
        image.bytes_mut()[17] = 0xBB;
        image.bytes_mut()[30] = 0xCC;
        assert!(image.write_back(9, 18));
        let after = bytes.raw_bytes(0, 80).unwrap();
        assert_eq!(after[25], 0xAA);
        assert_eq!(after[41], 0xBB);
        assert_eq!(after[62], 62);
        // The bytes between the runs are not the image's, and are as they were.
        let between: Vec<u8> = (16..24).chain(32..40).chain(48..56).chain(64..80).collect();
        let kept: Vec<u8> = [
            &after[16..24],
            &after[32..40],
            &after[48..56],
            &after[64..80],
        ]
        .concat();
        assert_eq!(kept, between);
        // Bounds: a range past the image is the caller's bug and is refused, and so is a range
        // the buffer cannot take once it is detached.
        assert!(!image.write_back(0, 33));
        assert!(image.write_back(5, 5));
        buffer.detach();
        assert!(!image.write_back(0, 8));
    }

    #[test]
    fn an_image_of_runs_is_kept_only_for_its_own_shape_and_cannot_be_trimmed_or_widened() {
        let buffer = ArrayBuffer::new(80);
        let bytes = counting(&buffer, 80);
        let shape = runs(0, 20, 4, 4);
        let image = BufferImage::read_runs(&buffer, shape).unwrap();
        let epoch = image.epoch();
        assert!(epoch.is_some());
        let kept = image.runs();
        let (start, held) = image.into_bytes();
        assert_eq!((start, kept), (0, Some(shape)));
        let mut again = BufferImage::adopt_runs(&buffer, shape, held.clone()).unwrap();
        assert_eq!(again.epoch(), epoch);
        assert!(!again.trim(0, 4));
        assert_eq!(again.widen(0, 80), None);
        // Bytes that are not whole runs of the shape, and a shape the buffer does not give, are
        // not an image.
        assert!(BufferImage::adopt_runs(&buffer, shape, held[1..].to_vec()).is_none());
        assert!(BufferImage::adopt_runs(&buffer, runs(0, 20, 4, 5), vec![0; 20]).is_none());
        assert!(BufferImage::adopt_runs(&buffer, runs(0, 3, 4, 2), vec![0; 8]).is_none());
        assert!(BufferImage::adopt_runs(&buffer, runs(0, 4, 0, 2), Vec::new()).is_none());
        // A write to the buffer moves its epoch, so that the holder of the old one knows.
        bytes.set_number(1, 9.0).unwrap();
        assert_ne!(again.epoch(), epoch);
    }

    #[test]
    fn an_image_of_runs_is_capped_and_refused_for_a_buffer_that_does_not_give_runs() {
        let buffer = ArrayBuffer::new(MAX_IMAGE_BYTES * 4);
        // Staged bytes, not the span: 2048 runs of 8 is within, and one more byte is not.
        assert!(BufferImage::read_runs(&buffer, runs(0, 64, 8, MAX_SPARSE_BYTES / 8)).is_some());
        assert!(
            BufferImage::read_runs(&buffer, runs(0, 64, 8, MAX_SPARSE_BYTES / 8 + 1)).is_none()
        );
        assert!(BufferImage::read_runs(&buffer, runs(usize::MAX, 64, 8, 2)).is_none());
        assert!(BufferImage::read_runs(&buffer, runs(0, usize::MAX, 8, 2)).is_none());
        let growable = ArrayBuffer::new_resizable(64, 128).unwrap();
        assert!(BufferImage::read_runs(&growable, runs(0, 16, 8, 2)).is_none());
    }
}
