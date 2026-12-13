// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/domjit/DOMJITSignature.h
// See src/domjit/WEBKIT-LICENSES for complete original notices and terms.

use super::Signature;
use crate::interpreter::RuntimeValue;
use crate::values::ValueBits;

/// A call as a direct entry point sees it: values only. The entry point has
/// no handle to the realm, so it cannot run script, allocate cells or call
/// back into the embedder.
#[derive(Clone, Copy)]
pub struct Call<'a> {
    pub receiver: &'a RuntimeValue,
    pub arguments: &'a [RuntimeValue],
}

/// An entry point. `Err` is a thrown value, raised at the call site.
pub type DirectFunction = fn(&Call<'_>) -> Result<RuntimeValue, RuntimeValue>;

/// An entry point for a scalar signature ([`Signature::is_scalar`]): the
/// arguments arrive as bare words and the result leaves as one, so a call
/// clones and classifies no value. `Err` is a thrown value.
pub type ScalarFunction = fn(&[ValueBits]) -> Result<ValueBits, RuntimeValue>;

/// A host function the interpreter may call in place.
#[derive(Clone)]
pub struct HostFunction {
    /// The `name` property.
    pub name: String,
    /// The `length` property.
    pub length: u32,
    pub signature: Signature,
    /// `functionWithoutTypeCheck`: runs only after the signature's guard held.
    pub fast: DirectFunction,
    /// The same function for a scalar signature. It is used instead of `fast`
    /// when the signature is scalar, and ignored when it is not.
    pub scalar: Option<ScalarFunction>,
    /// The checked entry point, for a call that fails the guard. It decides
    /// what an unsupported receiver or argument means, usually by throwing.
    /// Without one, the call goes to the embedder's generic function.
    pub slow: Option<DirectFunction>,
    /// Withdraws the function: after [`Revocation::revoke`] every call throws.
    pub revocation: Option<super::Revocation>,
}

/// What happened to the calls of one realm to typed host functions.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct DirectStats {
    /// Calls that passed the guard and ran the entry point in place.
    pub direct: u64,
    /// Direct calls whose entry point threw.
    pub thrown: u64,
    /// Guard failures by the check that failed.
    pub receiver_exits: u64,
    pub arity_exits: u64,
    pub argument_exits: u64,
    /// Entry points that returned a value outside the declared result type.
    pub result_exits: u64,
    /// Calls refused because the function was revoked.
    pub revoked_exits: u64,
    /// Guard failures answered by the checked entry point.
    pub slow: u64,
    /// Guard failures, or unknown effects, that left for the embedder.
    pub generic: u64,
    /// Work the calls cost, in units of the work itself, so that a path
    /// that avoids it can be shown to. Each counts only calls that reached a
    /// typed function.
    ///
    /// Calls that left the instruction loop and came back.
    pub exits: u64,
    /// Values copied to describe the calls: callee, receiver and arguments.
    pub copies: u64,
    /// Buffers allocated to carry the arguments.
    pub allocations: u64,
    /// Table lookups made to find the callee's descriptor.
    pub lookups: u64,
    /// Calls settled without leaving the instruction loop.
    pub inline: u64,
}
