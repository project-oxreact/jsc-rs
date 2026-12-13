// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/domjit/DOMJITSignature.h
// See src/domjit/WEBKIT-LICENSES for complete original notices and terms.

//! A host function as the interpreter resolves it, and the switch that
//! revokes it.

use super::{DirectFunction, HostFunction, ScalarFunction, Signature};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Where a call goes when its guard fails.
#[derive(Clone, Copy, Debug)]
pub enum SlowPath {
    /// The checked entry point answers.
    Entry(DirectFunction),
    /// The embedder's generic function answers, after the loop stops.
    Embedder,
    /// There is no embedder to ask: the call throws a TypeError.
    Reject,
}

/// A switch that withdraws a host function. Once revoked, no entry point runs
/// again, fast or checked: every call throws a TypeError, whichever thread
/// flipped the switch and whatever a dispatch cache remembers. It holds one
/// flag and nothing of any realm.
#[derive(Clone, Debug, Default)]
pub struct Revocation(Arc<AtomicBool>);

impl Revocation {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Withdraw the function. This cannot be undone.
    pub fn revoke(&self) {
        self.0.store(true, Ordering::Release);
    }

    #[must_use]
    pub fn is_revoked(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }

    /// Whether both handles control the same switch.
    #[must_use]
    pub fn same_switch(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// What a realm keeps for one embedder function, and what a dispatch cache
/// copies out of it: the validated signature, the entry points and the
/// switch. It holds no cell and no realm.
#[derive(Clone, Debug)]
pub struct ResolvedHost {
    pub signature: Signature,
    pub fast: DirectFunction,
    /// Set only for a scalar signature.
    pub scalar: Option<ScalarFunction>,
    pub slow: SlowPath,
    pub revocation: Option<Revocation>,
}

impl ResolvedHost {
    /// `embedder_answers` says whether a failed guard without a checked entry
    /// point goes to the embedder (a persistent session) or throws.
    #[must_use]
    pub fn new(host: &HostFunction, embedder_answers: bool) -> Self {
        let slow = match (host.slow, embedder_answers) {
            (Some(entry), _) => SlowPath::Entry(entry),
            (None, true) => SlowPath::Embedder,
            (None, false) => SlowPath::Reject,
        };
        Self {
            signature: host.signature,
            fast: host.fast,
            scalar: host.scalar.filter(|_| host.signature.is_scalar()),
            slow,
            revocation: host.revocation.clone(),
        }
    }

    #[must_use]
    pub fn is_revoked(&self) -> bool {
        self.revocation.as_ref().is_some_and(Revocation::is_revoked)
    }
}
