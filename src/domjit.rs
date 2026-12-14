// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/domjit/{DOMJITAbstractHeap.cpp,DOMJITAbstractHeap.h,
//     DOMJITCallDOMGetterSnippet.h,DOMJITEffect.h,DOMJITGetterSetter.h,
//     DOMJITHeapRange.cpp,DOMJITHeapRange.h,DOMJITSignature.h}
//   Source/WTF/wtf/MathExtras.h
// See src/domjit/WEBKIT-LICENSES for complete original notices and terms.

//! Typed host signatures and effect ranges for calls into the embedder
//! (`domjit/`).
//!
//! In JavaScriptCore an embedder describes a host function to the optimizing
//! tiers with a [`Signature`]: the class its receiver must have, a speculated
//! type for each argument and for the result, and an [`Effect`] that says
//! which abstract heaps the function reads and writes. A [`HeapRange`] is one
//! span of the abstract-heap tree that an [`AbstractHeapTree`] assigns. The
//! tier may then call the function directly after checking the receiver and
//! argument types, and may reorder or drop calls whose effects allow it.
//!
//! This module is the data model and the checks, with no interpreter state:
//!
//! - [`HeapRange`], [`AbstractHeapTree`] and [`Effect`] are the effect model.
//!   Ranges follow the original rules: an empty range interferes with
//!   nothing, a range is a subtype of the ranges that contain it, and
//!   [`HeapRange::top`] stands for everything.
//! - [`Signature`] holds at most [`MAX_ARGUMENTS`] arguments, as the original
//!   does, and [`Signature::check`] is the guard that runs before a direct
//!   call. A failed guard names what failed ([`GuardFailure`]) so that the
//!   caller records an exit and takes the generic path.
//! - [`HostFunction`] pairs a signature with the entry point that skips the
//!   checks (`functionWithoutTypeCheck`) and an optional checked entry point.
//!
//! Resolving a call by hand each time costs more than the call, so a call
//! site keeps a small cache of what it has resolved:
//!
//! - [`DispatchCache`] holds up to [`WAYS`] [`ResolvedHost`] copies, one per
//!   callee, each valid for one realm and one epoch of it. A fifth callee
//!   replaces the oldest, a realm or epoch change drops what the old one
//!   made, and a callee that is not a host function is remembered as such.
//!   An entry holds a signature, two function pointers and a [`Revocation`]
//!   handle: no cell and no realm, so a cache never keeps anything alive.
//! - [`Revocation`] is a shared switch. Once flipped, every call of the
//!   function throws, whatever a cache remembers, and the checked entry point
//!   is no way around it.
//! - [`Scratch`] holds a receiver and up to two arguments in fixed storage for
//!   a call that fits a signature, and drops them when cleared.
//! - [`admits`] answers the guard's questions without classifying a value
//!   further than the answer needs.
//!
//! Direct calls are safe by construction: an entry point is a plain function
//! of its receiver and arguments. It cannot reach the realm, run script or
//! re-enter the embedder, so no borrow of the interpreter is held across it
//! and nothing it returns is unrooted. A function that needs any of those
//! declares an effect that covers the whole heap and takes the generic path.

mod cache;
mod dispatch;
mod effect;
mod heap;
mod host;
mod scratch;
mod signature;

pub use cache::{DispatchCache, DispatchStats, WAYS};
pub use dispatch::{HostEntry, NumericKernel, ResolvedHost, Revocation, ScalarKernel, SlowPath};
pub use effect::Effect;
pub use heap::{AbstractHeapTree, HeapId, HeapRange, HeapTreeError, RangeError};
pub use host::{Call, DirectFunction, DirectStats, HostFunction, ScalarFunction};
pub use scratch::Scratch;
pub use signature::{
    ClassId, GuardFailure, MAX_ARGUMENTS, Receiver, Signature, SignatureError, admits, speculate,
};

/// Speculated type bits for values that are objects, as `SpecObject` is.
pub mod spec {
    use crate::dfg::SpeculatedType;

    /// `SpecFinalObject`.
    pub const FINAL_OBJECT: u64 = 1 << 0;
    /// `SpecArray`.
    pub const ARRAY: u64 = 1 << 1;
    /// `SpecFunction`.
    pub const FUNCTION: u64 = 1 << 2;
    /// `SpecObjectOther`: an object that is none of the kinds above.
    pub const OBJECT_OTHER: u64 = 1 << 31;
    /// Every object kind (`SpecObject`): bits 0 to 31 except the unused bit 3.
    pub const OBJECT: u64 = 0xFFFF_FFF7;
    /// `SpecBoolInt32`.
    pub const BOOL_INT32: u64 = 1 << 37;
    /// `SpecNonBoolInt32`.
    pub const NON_BOOL_INT32: u64 = 1 << 38;
    /// `SpecStringResolvedVar`: a flat string.
    pub const STRING_FLAT: u64 = 1 << 33;
    /// `SpecStringUnresolvedVar`: a rope not yet flattened.
    pub const STRING_ROPE: u64 = 1 << 34;

    /// A type from raw bits.
    #[must_use]
    pub const fn of(bits: u64) -> SpeculatedType {
        SpeculatedType::from_bits(bits)
    }
}

#[cfg(test)]
mod tests;
