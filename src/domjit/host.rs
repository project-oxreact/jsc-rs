// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/domjit/DOMJITSignature.h
// See src/domjit/WEBKIT-LICENSES for complete original notices and terms.

use super::Signature;
use crate::interpreter::RuntimeValue;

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
}
