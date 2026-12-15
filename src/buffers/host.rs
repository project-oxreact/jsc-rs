// SPDX-License-Identifier: BSD-3-Clause
//! A C handle and VM-local wrappers may refer to one ordinary ArrayBuffer.
//! Only the backing crosses threads. It is neither a SharedArrayBuffer nor
//! eligible for cached owned-buffer reads after its pointer escapes.
use super::*;
use std::ffi::c_void;

pub(crate) trait External: fmt::Debug + Send {
    fn base(&self) -> *mut c_void;
    fn read(&mut self, offset: usize, out: &mut [u8]);
    fn write(&mut self, offset: usize, input: &[u8]);
}

#[derive(Debug)]
enum Data {
    Owned(Vec<u8>),
    External(Box<dyn External>),
}

#[derive(Debug)]
struct State {
    data: Data,
    length: usize,
    detached: bool,
    pinned: bool,
}

#[derive(Debug)]
pub(crate) struct HostBuffer {
    state: Mutex<State>,
    pub(crate) maximum: Option<usize>,
    pub(crate) capacity: usize,
}

impl HostBuffer {
    pub(crate) fn owned(
        bytes: &mut Vec<u8>,
        maximum: Option<usize>,
        detached: bool,
    ) -> Option<Arc<Self>> {
        let length = bytes.len();
        let capacity = maximum.unwrap_or(length);
        // Reserve through maximum so resizing never relocates a C base.
        // Empty buffers also have a non-null, aligned base on this ABI.
        bytes
            .try_reserve_exact(capacity.max(1).checked_sub(length)?)
            .ok()?;
        if !bytes.as_ptr().addr().is_multiple_of(8) {
            return None;
        }
        Some(Arc::new(Self {
            state: Mutex::new(State {
                data: Data::Owned(std::mem::take(bytes)),
                length,
                detached,
                pinned: false,
            }),
            maximum,
            capacity,
        }))
    }

    pub(crate) fn external(bytes: Box<dyn External>, length: usize) -> Arc<Self> {
        let detached = bytes.base().is_null();
        Arc::new(Self {
            state: Mutex::new(State {
                data: Data::External(bytes),
                length,
                detached,
                pinned: false,
            }),
            maximum: None,
            capacity: length,
        })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn base(&self) -> *mut c_void {
        let mut state = self.lock();
        if state.detached {
            return std::ptr::null_mut();
        }
        state.pinned = true;
        match &mut state.data {
            Data::Owned(bytes) => bytes.as_mut_ptr().cast(),
            Data::External(bytes) => bytes.base(),
        }
    }

    pub(crate) fn length(&self) -> usize {
        self.lock().length
    }

    /// Whether the embedder holds a pointer into these bytes.
    pub(super) fn pinned(&self) -> bool {
        self.lock().pinned
    }

    pub(crate) fn detached(&self) -> bool {
        self.lock().detached
    }

    pub(super) fn resize(&self, length: usize) -> bool {
        let mut state = self.lock();
        if state.detached || length > self.capacity {
            return false;
        }
        let Data::Owned(bytes) = &mut state.data else {
            return false;
        };
        bytes.resize(length, 0);
        state.length = length;
        true
    }

    pub(super) fn detach(&self) -> bool {
        let mut state = self.lock();
        // JSTypedArray.cpp calls pinAndLock when returning a raw pointer.
        // A subsequent transfer then copies without detaching the source.
        if state.pinned {
            return false;
        }
        state.detached = true;
        state.length = 0;
        true
    }

    pub(crate) fn access(&self, range: Range<usize>, write: bool) -> Option<Access<'_>> {
        let mut state = self.lock();
        if state.detached || range.end > state.length || range.start > range.end {
            return None;
        }
        // Do not form Rust references into client allocations. The external
        // registration may be unaligned or overlap another registration.
        let mut scratch = Scratch::Inline([0; 8]);
        if let Data::External(bytes) = &mut state.data {
            if range.len() > 8 {
                scratch = Scratch::Bulk(vec![0; range.len()]);
            }
            bytes.read(range.start, &mut scratch.bytes_mut()[..range.len()]);
        }
        Some(Access {
            state,
            range,
            scratch,
            write,
        })
    }
}

enum Scratch {
    Inline([u8; 8]),
    Bulk(Vec<u8>),
}

impl Scratch {
    fn bytes_mut(&mut self) -> &mut [u8] {
        match self {
            Self::Inline(b) => b,
            Self::Bulk(b) => b,
        }
    }
}

pub(crate) struct Access<'a> {
    state: MutexGuard<'a, State>,
    range: Range<usize>,
    scratch: Scratch,
    write: bool,
}

impl Deref for Access<'_> {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match &self.state.data {
            Data::Owned(bytes) => &bytes[self.range.clone()],
            Data::External(_) => match &self.scratch {
                Scratch::Inline(bytes) => &bytes[..self.range.len()],
                Scratch::Bulk(bytes) => bytes,
            },
        }
    }
}

impl DerefMut for Access<'_> {
    fn deref_mut(&mut self) -> &mut [u8] {
        match &mut self.state.data {
            Data::Owned(bytes) => &mut bytes[self.range.clone()],
            Data::External(_) => &mut self.scratch.bytes_mut()[..self.range.len()],
        }
    }
}

impl Drop for Access<'_> {
    fn drop(&mut self) {
        if self.write
            && let Data::External(bytes) = &mut self.state.data
        {
            bytes.write(
                self.range.start,
                &self.scratch.bytes_mut()[..self.range.len()],
            );
        }
    }
}

impl ArrayBuffer {
    pub(crate) fn host_backing(&self) -> Option<Arc<HostBuffer>> {
        let mut inner = self.inner.borrow_mut();
        match &inner.data {
            Storage::Host(host) => return Some(host.clone()),
            Storage::Owned(_) if !inner.of_memory => (),
            _ => return None,
        }
        let maximum = inner.max_byte_length;
        let detached = inner.detached;
        let Storage::Owned(bytes) = &mut inner.data else {
            return None;
        };
        // Do not change the VM's bytes on a failed promotion.
        let host = HostBuffer::owned(bytes, maximum, detached)?;
        inner.data = Storage::Host(host.clone());
        Some(host)
    }

    pub(crate) fn from_host(host: Arc<HostBuffer>) -> Self {
        Self {
            inner: SharedBuffer::new(BufferInner {
                max_byte_length: host.maximum,
                detached: host.detached(),
                data: Storage::Host(host),
                of_memory: false,
            }),
        }
    }
}

/// Layout of a previously validated view. The buffer may have shrunk
/// since construction. A new wrapper must keep the original bounds so
/// that growth can restore the view in every realm.
pub(crate) struct ViewLayout {
    pub(crate) kind: Option<ElementType>,
    pub(crate) offset: usize,
    pub(crate) length: Option<usize>,
}

impl ViewLayout {
    fn validate(&self, buffer: &ArrayBuffer, width: usize) -> Option<()> {
        let inner = buffer.inner.borrow();
        if inner.detached {
            return Some(());
        }
        let bound = inner.max_byte_length.unwrap_or_else(|| inner.data.len());
        let available = bound.checked_sub(self.offset)? / width;
        if !self.offset.is_multiple_of(width)
            || self.length.is_some_and(|n| n > available)
            || (self.length.is_none() && inner.max_byte_length.is_none())
        {
            return None;
        }
        Some(())
    }

    pub(crate) fn typed(&self, buffer: &ArrayBuffer, element: ElementType) -> Option<TypedArray> {
        self.validate(buffer, element.size())?;
        Some(TypedArray {
            buffer: buffer.inner.clone(),
            element,
            byte_offset: self.offset,
            length: self.length,
        })
    }

    pub(crate) fn data_view(&self, buffer: &ArrayBuffer) -> Option<DataView> {
        self.validate(buffer, 1)?;
        Some(DataView {
            buffer: buffer.inner.clone(),
            byte_offset: self.offset,
            byte_length: self.length,
        })
    }
}
