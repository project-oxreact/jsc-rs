// SPDX-License-Identifier: BSD-3-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).

//! Minimal audited platform abstraction for strict W^X Linux x86-64 Baseline
//! execution.
//!
//! # Audit boundary
//!
//! * This private submodule is the **only** file in `src/baseline/` that uses
//!   `unsafe`; the crate-wide `unsafe_code = "deny"` lint remains in force.
//! * It accepts only [`VerifiedCode`], which is private to `src/baseline` and
//!   constructed exclusively by the Baseline block compiler from validated,
//!   compiler-owned [`crate::compiler::Script`] bytecode. No public API accepts
//!   user-supplied machine code bytes.
//! * Allocations follow strict W^X: pages are mapped `PROT_READ | PROT_WRITE`
//!   (`MAP_PRIVATE | MAP_ANONYMOUS`), filled with `0xCC` (`int3`) trap bytes,
//!   populated with the verified machine code, and transitioned permanently to
//!   `PROT_READ | PROT_EXEC` via `mprotect`. `PROT_WRITE | PROT_EXEC` (RWX) is
//!   never requested and mappings are never made writable again.
//! * Every `call` checks that `entry_offset` is one of the compiler-recorded
//!   valid entry points before invoking the System V AMD64 entry stub.
//! * All mappings are unmapped in [`Drop`].

#![cfg_attr(all(target_os = "linux", target_arch = "x86_64"), allow(unsafe_code))]

use std::fmt;
use std::mem::offset_of;

/// Hard upper bound on a single compiled Baseline block's machine code (1 MiB).
pub(super) const MAX_CODE_BYTES: usize = 1 << 20;

/// Exit status written into [`NativeFrameContext::exit_kind`].
pub(super) const EXIT_KIND_RETURN: u64 = 0;
pub(super) const EXIT_KIND_SLOW_EXIT: u64 = 1;
pub(super) const EXIT_KIND_BUDGET_EXCEEDED: u64 = 2;
pub(super) const EXIT_KIND_CALL_HANDOFF: u64 = 3;
pub(super) const EXIT_KIND_PROPERTY_HANDOFF: u64 = 4;
pub(super) const EXIT_KIND_SCOPE_HANDOFF: u64 = 5;

/// System V AMD64 context block passed in `rdi` to compiled Baseline functions.
#[repr(C)]
#[derive(Debug)]
pub(super) struct NativeFrameContext {
    pub locals_ptr: *mut u64,
    pub locals_len: usize,
    pub args_ptr: *const u64,
    pub args_len: usize,
    pub constants_ptr: *const u64,
    pub constants_len: usize,
    pub property_bases_ptr: *const u64,
    pub property_values_ptr: *const u64,
    pub property_hits: u64,
    pub property_log_cursor: *mut u64,
    pub property_log_end: *mut u64,
    pub remaining_budget: u64,
    pub exit_kind: u64,
    pub exit_pc: u64,
    pub exit_reason: u64,
    /// The table of typed array windows for this entry, or null when it has none.
    pub typed_ptr: *mut u64,
    pub inlined_calls: u64,
    /// Read-only per-cell descriptors parallel to the activation's non-scalar
    /// table: low 32 bits hold UTF-16 length, high 32 bits hold the kind
    /// (`1` flat string, `2` rope, `3..=7` pristine `String.prototype` builtins,
    /// `0` other).
    pub cells_ptr: *const u64,
    pub cells_len: usize,
    /// Read-only UTF-16 payload pointers (flat) or rope root indices parallel
    /// to `cells_ptr`.
    pub cell_data_ptr: *const u64,
    /// Read-only compact 16-byte rope DAG nodes (`[word0, word1]`) for ropes
    /// live in this activation, or null when no ropes were indexed.
    pub rope_nodes_ptr: *const u64,
    /// Read-only 64-entry direct-mapped cache of non-ASCII single-code-unit
    /// synthetic cells, or null when empty.
    pub utf16_cache_ptr: *const u64,
    /// Base non-scalar index for pre-allocated ASCII single-unit cells `0..128`.
    pub ascii_base: u64,
    /// Synthetic cell word for the shared empty string `""`, or `0` when unused.
    pub empty_string_word: u64,
    /// Pointer to `[u64; 5]` pristine `String.prototype` method handles
    /// (`charCodeAt`, `charAt`, `codePointAt`, `startsWith`, `endsWith`), or null.
    pub string_methods_ptr: *const u64,
    /// Verified current-realm `globalThis` word, or zero when unused.
    pub global_this_word: u64,
    /// Verified current-realm `Math` object word, or zero when unused.
    pub math_obj_word: u64,
    /// Verified `Math` method words indexed by intrinsic tag.
    pub math_methods_ptr: *const u64,
    /// Provenance bits for hoisted ancestor scope reads.
    pub global_scope_mask: u64,
    pub math_intrinsic_hits: u64,
    pub math_lookup_hits: u64,
    pub math_scope_hits: u64,
    pub math_scope_fallbacks: u64,
}

pub(super) const CTX_LOCALS_PTR_OFFSET: i32 = offset_of!(NativeFrameContext, locals_ptr) as i32;
pub(super) const CTX_ARGS_PTR_OFFSET: i32 = offset_of!(NativeFrameContext, args_ptr) as i32;
pub(super) const CTX_CONSTANTS_PTR_OFFSET: i32 =
    offset_of!(NativeFrameContext, constants_ptr) as i32;
pub(super) const CTX_PROPERTY_BASES_PTR_OFFSET: i32 =
    offset_of!(NativeFrameContext, property_bases_ptr) as i32;
pub(super) const CTX_PROPERTY_VALUES_PTR_OFFSET: i32 =
    offset_of!(NativeFrameContext, property_values_ptr) as i32;
pub(super) const CTX_PROPERTY_HITS_OFFSET: i32 =
    offset_of!(NativeFrameContext, property_hits) as i32;
pub(super) const CTX_PROPERTY_LOG_CURSOR_OFFSET: i32 =
    offset_of!(NativeFrameContext, property_log_cursor) as i32;
pub(super) const CTX_PROPERTY_LOG_END_OFFSET: i32 =
    offset_of!(NativeFrameContext, property_log_end) as i32;
pub(super) const CTX_BUDGET_OFFSET: i32 = offset_of!(NativeFrameContext, remaining_budget) as i32;
pub(super) const CTX_EXIT_KIND_OFFSET: i32 = offset_of!(NativeFrameContext, exit_kind) as i32;
pub(super) const CTX_EXIT_PC_OFFSET: i32 = offset_of!(NativeFrameContext, exit_pc) as i32;
pub(super) const CTX_EXIT_REASON_OFFSET: i32 = offset_of!(NativeFrameContext, exit_reason) as i32;
pub(super) const CTX_TYPED_PTR_OFFSET: i32 = offset_of!(NativeFrameContext, typed_ptr) as i32;
pub(super) const CTX_INLINED_CALLS_OFFSET: i32 =
    offset_of!(NativeFrameContext, inlined_calls) as i32;
pub(super) const CTX_CELLS_PTR_OFFSET: i32 = offset_of!(NativeFrameContext, cells_ptr) as i32;
pub(super) const CTX_CELLS_LEN_OFFSET: i32 = offset_of!(NativeFrameContext, cells_len) as i32;
pub(super) const CTX_CELL_DATA_PTR_OFFSET: i32 =
    offset_of!(NativeFrameContext, cell_data_ptr) as i32;
pub(super) const CTX_ROPE_NODES_PTR_OFFSET: i32 =
    offset_of!(NativeFrameContext, rope_nodes_ptr) as i32;
pub(super) const CTX_UTF16_CACHE_PTR_OFFSET: i32 =
    offset_of!(NativeFrameContext, utf16_cache_ptr) as i32;
pub(super) const CTX_ASCII_BASE_OFFSET: i32 = offset_of!(NativeFrameContext, ascii_base) as i32;
pub(super) const CTX_EMPTY_STRING_WORD_OFFSET: i32 =
    offset_of!(NativeFrameContext, empty_string_word) as i32;
pub(super) const CTX_STRING_METHODS_PTR_OFFSET: i32 =
    offset_of!(NativeFrameContext, string_methods_ptr) as i32;
pub(super) const CTX_GLOBAL_THIS_OFFSET: i32 =
    offset_of!(NativeFrameContext, global_this_word) as i32;
pub(super) const CTX_MATH_OBJ_OFFSET: i32 = offset_of!(NativeFrameContext, math_obj_word) as i32;
pub(super) const CTX_MATH_METHODS_PTR_OFFSET: i32 =
    offset_of!(NativeFrameContext, math_methods_ptr) as i32;
pub(super) const CTX_GLOBAL_SCOPE_MASK_OFFSET: i32 =
    offset_of!(NativeFrameContext, global_scope_mask) as i32;
pub(super) const CTX_MATH_HITS_OFFSET: i32 =
    offset_of!(NativeFrameContext, math_intrinsic_hits) as i32;
pub(super) const CTX_MATH_LOOKUP_HITS_OFFSET: i32 =
    offset_of!(NativeFrameContext, math_lookup_hits) as i32;
pub(super) const CTX_MATH_SCOPE_HITS_OFFSET: i32 =
    offset_of!(NativeFrameContext, math_scope_hits) as i32;
pub(super) const CTX_MATH_SCOPE_FALLBACKS_OFFSET: i32 =
    offset_of!(NativeFrameContext, math_scope_fallbacks) as i32;

/// Sealed machine-code package constructible only inside `src/baseline`.
pub(super) struct VerifiedCode {
    bytes: Vec<u8>,
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    valid_entries: Vec<usize>,
}

impl VerifiedCode {
    pub(super) fn from_compiler(bytes: Vec<u8>, valid_entries: Vec<usize>) -> Self {
        #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
        let _ = valid_entries;
        Self {
            bytes,
            #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
            valid_entries,
        }
    }

    pub(super) fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

/// Errors returned by strict W^X mapping or invocation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlatformError {
    UnsupportedPlatform,
    EmptyCode,
    CodeTooLarge { size: usize, limit: usize },
    InvalidEntryPoint(usize),
    MapFailed,
    ProtectFailed,
}

impl fmt::Display for PlatformError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::UnsupportedPlatform => {
                f.write_str("native Baseline execution requires Linux x86-64")
            }
            Self::EmptyCode => f.write_str("cannot map empty machine-code buffer"),
            Self::CodeTooLarge { size, limit } => {
                write!(f, "machine-code size {size} exceeds limit {limit}")
            }
            Self::InvalidEntryPoint(offset) => {
                write!(f, "entry offset {offset:#x} is not a verified entry point")
            }
            Self::MapFailed => f.write_str("anonymous RW mmap failed"),
            Self::ProtectFailed => f.write_str("W^X mprotect(PROT_READ | PROT_EXEC) failed"),
        }
    }
}

impl std::error::Error for PlatformError {}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod imp {
    use super::{MAX_CODE_BYTES, NativeFrameContext, PlatformError, VerifiedCode};
    use std::ffi::{c_int, c_long, c_void};
    use std::ptr::{self, NonNull};

    const PROT_READ: c_int = 0x1;
    const PROT_WRITE: c_int = 0x2;
    const PROT_EXEC: c_int = 0x4;
    const MAP_PRIVATE: c_int = 0x02;
    const MAP_ANONYMOUS: c_int = 0x20;
    const SC_PAGESIZE: c_int = 30;
    const INT3_TRAP: u8 = 0xcc;

    unsafe extern "C" {
        fn mmap(
            addr: *mut c_void,
            length: usize,
            prot: c_int,
            flags: c_int,
            fd: c_int,
            offset: isize,
        ) -> *mut c_void;
        fn mprotect(addr: *mut c_void, len: usize, prot: c_int) -> c_int;
        fn munmap(addr: *mut c_void, length: usize) -> c_int;
        fn sysconf(name: c_int) -> c_long;
    }

    fn page_size() -> usize {
        // SAFETY: `sysconf(_SC_PAGESIZE)` is a thread-safe POSIX query with no pointer inputs.
        let raw = unsafe { sysconf(SC_PAGESIZE) };
        if raw > 0 {
            let size = raw as usize;
            if size.is_power_of_two() {
                return size;
            }
        }
        4096
    }

    fn round_up_to_page(len: usize) -> Option<usize> {
        let page = page_size();
        let mask = page - 1;
        len.checked_add(mask).map(|n| n & !mask)
    }

    /// Immutable, strict-W^X (`PROT_READ | PROT_EXEC`) Linux x86-64 code page(s).
    pub(in super::super) struct ExecutableBuffer {
        ptr: NonNull<u8>,
        alloc_len: usize,
        code_len: usize,
        valid_entries: Vec<usize>,
    }

    impl ExecutableBuffer {
        pub(in super::super) fn map(code: &VerifiedCode) -> Result<Self, PlatformError> {
            let bytes = &code.bytes;
            if bytes.is_empty() {
                return Err(PlatformError::EmptyCode);
            }
            if bytes.len() > MAX_CODE_BYTES {
                return Err(PlatformError::CodeTooLarge {
                    size: bytes.len(),
                    limit: MAX_CODE_BYTES,
                });
            }
            if code.valid_entries.is_empty() {
                return Err(PlatformError::InvalidEntryPoint(0));
            }
            for &entry in &code.valid_entries {
                if entry >= bytes.len() {
                    return Err(PlatformError::InvalidEntryPoint(entry));
                }
            }

            let alloc_len = round_up_to_page(bytes.len()).ok_or(PlatformError::CodeTooLarge {
                size: bytes.len(),
                limit: MAX_CODE_BYTES,
            })?;

            // SAFETY: Anonymous private RW mapping (never EXEC on creation).
            let raw = unsafe {
                mmap(
                    ptr::null_mut(),
                    alloc_len,
                    PROT_READ | PROT_WRITE,
                    MAP_PRIVATE | MAP_ANONYMOUS,
                    -1,
                    0,
                )
            };
            let map_failed = !0usize as *mut c_void;
            if raw.is_null() || raw == map_failed {
                return Err(PlatformError::MapFailed);
            }
            let ptr = NonNull::new(raw.cast::<u8>()).ok_or(PlatformError::MapFailed)?;

            // SAFETY: `ptr` owns `alloc_len` writable bytes (`bytes.len() <= alloc_len`).
            // Fill the full page range with `int3` traps before copying verified code.
            unsafe {
                ptr::write_bytes(ptr.as_ptr(), INT3_TRAP, alloc_len);
                ptr::copy_nonoverlapping(bytes.as_ptr(), ptr.as_ptr(), bytes.len());
            }

            // SAFETY: Transition permanently from RW to RX (strict W^X). On failure,
            // immediately release the mapping before returning an error.
            let rc = unsafe {
                mprotect(
                    ptr.as_ptr().cast::<c_void>(),
                    alloc_len,
                    PROT_READ | PROT_EXEC,
                )
            };
            if rc != 0 {
                let _ = unsafe { munmap(ptr.as_ptr().cast::<c_void>(), alloc_len) };
                return Err(PlatformError::ProtectFailed);
            }

            Ok(Self {
                ptr,
                alloc_len,
                code_len: bytes.len(),
                valid_entries: code.valid_entries.clone(),
            })
        }

        pub(in super::super) fn call(
            &self,
            entry_offset: usize,
            ctx: &mut NativeFrameContext,
        ) -> Result<u64, PlatformError> {
            if entry_offset >= self.code_len || !self.valid_entries.contains(&entry_offset) {
                return Err(PlatformError::InvalidEntryPoint(entry_offset));
            }
            // SAFETY: `entry_offset` is a compiler-verified System V AMD64 entry stub inside
            // `[ptr, ptr + code_len)`, mapped `PROT_READ | PROT_EXEC`, which preserves all
            // callee-saved registers and reads/writes only within the slices provided in `ctx`.
            unsafe {
                let entry_ptr = self.ptr.as_ptr().add(entry_offset);
                let func: unsafe extern "C" fn(*mut NativeFrameContext) -> u64 =
                    std::mem::transmute(entry_ptr);
                Ok(func(ptr::from_mut(ctx)))
            }
        }

        pub(in super::super) fn mapping_range(&self) -> (usize, usize) {
            let start = self.ptr.as_ptr() as usize;
            (start, start + self.alloc_len)
        }

        pub(in super::super) fn code_len(&self) -> usize {
            self.code_len
        }
    }

    impl Drop for ExecutableBuffer {
        fn drop(&mut self) {
            // SAFETY: `self.ptr` and `self.alloc_len` came directly from `mmap` and have not
            // been unmapped previously.
            unsafe {
                let _ = munmap(self.ptr.as_ptr().cast::<c_void>(), self.alloc_len);
            }
        }
    }
}

#[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
mod imp {
    use super::{NativeFrameContext, PlatformError, VerifiedCode};

    pub(in super::super) struct ExecutableBuffer;

    impl ExecutableBuffer {
        pub(in super::super) fn map(_code: &VerifiedCode) -> Result<Self, PlatformError> {
            Err(PlatformError::UnsupportedPlatform)
        }

        pub(in super::super) fn call(
            &self,
            _entry_offset: usize,
            _ctx: &mut NativeFrameContext,
        ) -> Result<u64, PlatformError> {
            Err(PlatformError::UnsupportedPlatform)
        }

        pub(in super::super) fn mapping_range(&self) -> (usize, usize) {
            (0, 0)
        }

        pub(in super::super) fn code_len(&self) -> usize {
            0
        }
    }
}

pub(super) use imp::ExecutableBuffer;
