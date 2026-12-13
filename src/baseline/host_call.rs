// SPDX-License-Identifier: BSD-3-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/domjit/DOMJITSignature.h
// See src/domjit/WEBKIT-LICENSES for complete original notices and terms.

//! Settling a native `op_call` handoff of a typed host function.
//!
//! A compiled block leaves native code at every `op_call` and the VM resumes
//! it. For a host function with a [`Signature`] the callee, receiver and
//! arguments are already in the frame, so the VM hands them to
//! [`HostCalls::settle`], which checks the guard and runs the entry point right
//! at the handoff; the block then re-enters at the instruction after the
//! call. A call that cannot be settled here is left to the normal dispatch,
//! which sees the frame exactly as the handoff left it, so reentrant
//! embedder calls, exceptions and frame budgets behave as for any call.
//!
//! Each call site keeps a [`DispatchCache`] of the callees it has resolved,
//! and every call reuses one fixed [`Scratch`] for its receiver and
//! arguments.
//!
//! [`Signature`]: crate::domjit::Signature

use crate::domjit::{DispatchCache, DispatchStats, HostFunction, Scratch};
use crate::interpreter::{self, Direct, Realm, RuntimeValue};
use std::collections::HashMap;
use std::rc::Rc;

/// What the handoff came to.
#[derive(Debug)]
pub(crate) enum CallFast {
    /// The result, for the destination local. Resume after the call.
    Done(RuntimeValue),
    /// The entry point threw. Raise the value at the call site.
    Thrown(RuntimeValue),
    /// Not settled: the normal call dispatch takes the call.
    Declined,
}

/// What one call site has seen, for the stats and for a later tier.
#[derive(Debug, Default)]
pub struct CallCache {
    /// The embedder function id the site called last, if it called one.
    pub host: Option<u32>,
    /// Handoffs settled in place.
    pub settled: u64,
    /// Handoffs of a host function that the normal dispatch took.
    pub declined: u64,
    /// Handoffs whose callee was not a host function.
    pub other_callees: u64,
    /// Up to [`crate::domjit::WAYS`] resolved callees, valid for one realm
    /// and one epoch of it.
    dispatch: DispatchCache<u32>,
}

impl CallCache {
    /// What the site's dispatch ways have done.
    #[must_use]
    pub fn dispatch_stats(&self) -> &DispatchStats {
        self.dispatch.stats()
    }
}

/// The tier's typed host functions and the state of each call site.
#[derive(Default)]
pub(crate) struct HostCalls {
    pub(crate) functions: Vec<HostFunction>,
    pub(crate) kernels: Vec<crate::domjit::NumericKernel>,
    sites: HashMap<(Option<usize>, usize), CallCache>,
    scratch: Scratch,
}

impl HostCalls {
    pub(crate) fn site(&self, block: Option<usize>, pc: usize) -> Option<&CallCache> {
        self.sites.get(&(block, pc))
    }

    /// Handoffs settled in place and handoffs of host functions declined.
    pub(crate) fn totals(&self) -> (usize, usize) {
        let sum = |count: fn(&CallCache) -> u64| {
            usize::try_from(self.sites.values().map(count).sum::<u64>()).unwrap_or(usize::MAX)
        };
        (sum(|site| site.settled), sum(|site| site.declined))
    }

    pub(crate) fn dispatch_stats(&self) -> DispatchStats {
        let mut total = DispatchStats::default();
        for site in self.sites.values() {
            total.absorb(site.dispatch_stats());
        }
        total
    }

    /// Start a call: `receiver` and then each argument, in order.
    pub(crate) fn start(&mut self, receiver: RuntimeValue) {
        self.scratch.start(receiver);
    }

    /// `false`: more arguments than any signature holds.
    pub(crate) fn push(&mut self, argument: RuntimeValue) -> bool {
        self.scratch.push(argument)
    }

    /// Try to run the call begun with [`Self::start`] in place.
    ///
    /// Nothing is written unless the call completes. `callee` is the callee's
    /// embedder id, or `None` for a callee that is not an embedder function.
    pub(crate) fn settle(
        &mut self,
        block: Option<usize>,
        pc: usize,
        callee: Option<u32>,
        realm: &Rc<Realm>,
    ) -> Result<CallFast, interpreter::Error> {
        let cache = self.sites.entry((block, pc)).or_default();
        let Some(id) = callee else {
            self.scratch.clear();
            cache.other_callees += 1;
            return Ok(CallFast::Declined);
        };
        cache.host = Some(id);
        let (serial, epoch) = (realm.serial(), realm.epoch());
        let mut lookups = 1;
        let host = match cache.dispatch.lookup(serial, epoch, &id) {
            Some(known) => known.cloned(),
            None => {
                lookups += 1;
                let resolved = realm.resolve_host(id);
                cache.dispatch.fill(serial, epoch, id, resolved.clone());
                resolved
            }
        };
        let Some(host) = host else {
            self.scratch.clear();
            cache.other_callees += 1;
            return Ok(CallFast::Declined);
        };
        let copies = 1 + self.scratch.call().arguments.len() as u64;
        let settled = realm.direct_resolved(&host, &self.scratch.call());
        self.scratch.clear();
        let settled = settled?;
        if !matches!(settled, Direct::Generic) {
            realm.note_call_work(1, copies, lookups);
        }
        Ok(match settled {
            Direct::Value(value) => {
                cache.settled += 1;
                CallFast::Done(value)
            }
            Direct::Thrown(value) => {
                cache.settled += 1;
                CallFast::Thrown(value)
            }
            Direct::Generic => {
                cache.declined += 1;
                CallFast::Declined
            }
        })
    }

    /// A call that could not be described to a signature leaves the scratch
    /// empty and is counted as declined.
    pub(crate) fn abandon(&mut self, block: Option<usize>, pc: usize) {
        self.scratch.clear();
        self.sites.entry((block, pc)).or_default().declined += 1;
    }
}
