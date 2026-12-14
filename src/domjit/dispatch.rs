// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/domjit/DOMJITSignature.h
// See src/domjit/WEBKIT-LICENSES for complete original notices and terms.

//! A host function as the interpreter resolves it, and the switch that
//! revokes it.

use super::{DirectFunction, HostFunction, ScalarFunction, Signature};
use crate::interpreter::RuntimeValue;
use crate::values::ValueBits;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// A trusted, bounded scalar operation with its executable owner. The
/// callback must be pure, must not enter the VM, and must not hold JS cells.
/// Register only compiled leaves with bounded work, never arbitrary loops.
#[derive(Clone, Debug)]
pub struct ScalarKernel {
    pub(crate) name: String,
    entry: KernelEntry,
}

/// The original number-only API remains available to numeric hosts.
pub type NumericKernel = ScalarKernel;

#[derive(Clone)]
enum KernelEntry {
    Predicate(Rc<dyn Fn(bool) -> bool>),
    BooleanPair(Rc<dyn Fn(bool, bool) -> bool>),
    Unary(Rc<dyn Fn(f64) -> f64>),
    Binary(Rc<dyn Fn(f64, f64) -> f64>),
}

impl std::fmt::Debug for KernelEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Predicate(_) => "Predicate",
            Self::BooleanPair(_) => "BooleanPair",
            Self::Unary(_) => "Unary",
            Self::Binary(_) => "Binary",
        })
    }
}

impl ScalarKernel {
    pub fn unary(name: impl Into<String>, call: impl Fn(f64) -> f64 + 'static) -> Self {
        Self {
            name: name.into(),
            entry: KernelEntry::Unary(Rc::new(call)),
        }
    }

    pub fn binary(name: impl Into<String>, call: impl Fn(f64, f64) -> f64 + 'static) -> Self {
        Self {
            name: name.into(),
            entry: KernelEntry::Binary(Rc::new(call)),
        }
    }

    pub fn predicate(name: impl Into<String>, call: impl Fn(bool) -> bool + 'static) -> Self {
        Self {
            name: name.into(),
            entry: KernelEntry::Predicate(Rc::new(call)),
        }
    }

    pub fn boolean_pair(
        name: impl Into<String>,
        call: impl Fn(bool, bool) -> bool + 'static,
    ) -> Self {
        Self {
            name: name.into(),
            entry: KernelEntry::BooleanPair(Rc::new(call)),
        }
    }

    pub(crate) fn resolve(&self) -> ResolvedHost {
        use crate::dfg::SpeculatedType as Type;
        let (arity, ty) = match self.entry {
            KernelEntry::Unary(_) => (1, Type::BYTECODE_NUMBER),
            KernelEntry::Binary(_) => (2, Type::BYTECODE_NUMBER),
            KernelEntry::Predicate(_) => (1, Type::BOOLEAN),
            KernelEntry::BooleanPair(_) => (2, Type::BOOLEAN),
        };
        let kind = super::spec::of(ty);
        let signature = Signature::new(
            super::Receiver::Any,
            &[kind; 2][..arity],
            kind,
            super::Effect::for_pure(),
        )
        .expect("fixed scalar signature");
        ResolvedHost {
            signature,
            entry: HostEntry::Kernel(self.clone()),
            slow: SlowPath::Reject,
            revocation: None,
        }
    }
}

/// Exactly one guarded entry is selected during resolution.
#[derive(Clone, Debug)]
pub enum HostEntry {
    Direct(DirectFunction),
    Scalar(ScalarFunction),
    Kernel(ScalarKernel),
}

impl HostEntry {
    pub(crate) fn is_scalar(&self) -> bool {
        !matches!(self, Self::Direct(_))
    }

    pub(crate) fn call_scalar(&self, args: &[ValueBits]) -> Result<ValueBits, RuntimeValue> {
        match self {
            Self::Direct(_) => unreachable!("non-scalar host"),
            Self::Scalar(call) => call(args),
            Self::Kernel(kernel) => {
                let number = |i: usize| args[i].as_number().expect("checked numeric signature");
                let boolean = |i: usize| args[i].as_bool().expect("checked boolean signature");
                Ok(match &kernel.entry {
                    KernelEntry::Unary(f) => ValueBits::from_number_purified(f(number(0))),
                    KernelEntry::Binary(f) => {
                        ValueBits::from_number_purified(f(number(0), number(1)))
                    }
                    KernelEntry::Predicate(f) => ValueBits::from_bool(f(boolean(0))),
                    KernelEntry::BooleanPair(f) => ValueBits::from_bool(f(boolean(0), boolean(1))),
                })
            }
        }
    }
}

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
    pub entry: HostEntry,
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
            entry: match host.scalar {
                Some(scalar) if host.signature.is_scalar() => HostEntry::Scalar(scalar),
                _ => HostEntry::Direct(host.fast),
            },
            slow,
            revocation: host.revocation.clone(),
        }
    }

    #[must_use]
    pub fn is_revoked(&self) -> bool {
        self.revocation.as_ref().is_some_and(Revocation::is_revoked)
    }
}
