// SPDX-License-Identifier: BSD-3-Clause
//! Typed host functions that run in place. The call op asks the realm
//! before it stops the loop for the embedder: when the function has a
//! signature, its guard holds, its effects are known and nobody revoked it,
//! the entry point runs on the values at hand and the result lands in the
//! caller's register as for a script callee. The entry point gets values only,
//! so no borrow of the realm, the stack or the embedder is held while it runs
//! and it can neither re-enter nor allocate; everything else takes the
//! generic path.
//!
//! The realm numbers itself and its epoch so a call site's dispatch cache can
//! tell its entries are still about this realm and this state of it: the epoch
//! moves whenever a typed function is defined and whenever a collection could
//! have freed a cell an entry names.

use super::*;
use crate::domjit::{
    Call, ClassId, DirectStats, GuardFailure, HostEntry, HostFunction, NumericKernel, ResolvedHost,
    SlowPath,
};
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg_attr(not(feature = "baseline-jit"), allow(dead_code))]
static NEXT_SERIAL: AtomicU64 = AtomicU64::new(1);

enum Attempt {
    Ran(Direct),
    /// Not run in place, and why: `None` is unknown effects.
    Refused(Option<GuardFailure>),
    /// The embedder withdrew the function.
    Revoked,
}

/// How the realm settled a call.
pub(crate) enum Direct {
    /// The result, to be written to the destination.
    Value(R),
    /// A thrown value, to be raised at the call site.
    Thrown(R),
    /// Not run: the embedder's function answers.
    Generic,
}

/// Typed host functions for a one-shot run, and where to leave its counters.
#[derive(Default)]
pub(crate) struct HostSetup<'a> {
    pub(crate) functions: &'a [HostFunction],
    pub(crate) kernels: &'a [NumericKernel],
    pub(crate) stats: Option<&'a mut DirectStats>,
}

impl Realm {
    /// Define each function as a global, as the builtins are: writable,
    /// configurable and not enumerable. A one-shot run has no embedder to
    /// answer a failed guard, so those calls throw.
    pub(crate) fn install_typed_functions(
        self: &Rc<Self>,
        functions: &[HostFunction],
        kernels: &[NumericKernel],
    ) -> Result<(), Error> {
        for (id, host) in functions.iter().enumerate() {
            let id = u32::try_from(id).map_err(|_| Error::Heap)?;
            let function = self.typed_function(id, host, false)?;
            let name: Vec<u16> = host.name.encode_utf16().collect();
            self.define_global_builtin(&name, &function)?;
        }
        for (id, kernel) in (functions.len()..).zip(kernels) {
            let id = u32::try_from(id).map_err(|_| Error::Heap)?;
            let name: Vec<u16> = kernel.name.encode_utf16().collect();
            let resolved = kernel.resolve();
            let length = resolved.signature.arguments().len() as u32;
            let function = self.install_resolved(id, &name, length, resolved)?;
            self.define_global_builtin(&name, &function)?;
        }
        Ok(())
    }

    /// A callable for `host` that takes the direct path when it can. `id` is
    /// the embedder id its generic calls carry; `embedder_answers` says
    /// whether a failed guard leaves for the embedder (a persistent
    /// session) or throws (a one-shot run).
    pub(crate) fn typed_function(
        self: &Rc<Self>,
        id: u32,
        host: &HostFunction,
        embedder_answers: bool,
    ) -> Result<R, Error> {
        let name: Vec<u16> = host.name.encode_utf16().collect();
        self.install_resolved(
            id,
            &name,
            host.length,
            ResolvedHost::new(host, embedder_answers),
        )
    }

    fn install_resolved(
        self: &Rc<Self>,
        id: u32,
        name: &[u16],
        length: u32,
        resolved: ResolvedHost,
    ) -> Result<R, Error> {
        let function = self.embedded_function(id, name, f64::from(length), false)?;
        let resolved = Rc::new(resolved);
        if resolved.entry.is_scalar() {
            self.typed_cells
                .borrow_mut()
                .insert(function.object()?.identity(), resolved.clone());
        }
        self.direct_hosts.borrow_mut().insert(id, resolved);
        self.bump_epoch();
        Ok(function)
    }

    /// Tag an object with the embedder's class, which receiver guards compare.
    pub(crate) fn set_host_class(&self, object: &R, class: ClassId) -> Result<(), Error> {
        let object = object.object()?;
        self.host_classes
            .borrow_mut()
            .insert(object.identity(), class);
        Ok(())
    }

    fn host_class_of(&self, value: &R) -> Option<ClassId> {
        let object = value.object().ok()?;
        self.host_classes.borrow().get(&object.identity()).copied()
    }

    /// Counters of the calls this realm has settled.
    pub(crate) fn direct_stats(&self) -> DirectStats {
        *self.direct_stats.borrow()
    }

    fn count(&self, update: impl FnOnce(&mut DirectStats)) {
        update(&mut self.direct_stats.borrow_mut());
    }

    /// This realm's number, unique in the process.
    #[cfg_attr(not(feature = "baseline-jit"), allow(dead_code))]
    pub(crate) fn serial(&self) -> u64 {
        if self.direct_serial.get() == 0 {
            self.direct_serial
                .set(NEXT_SERIAL.fetch_add(1, Ordering::Relaxed));
        }
        self.direct_serial.get()
    }

    /// The state of the realm's host functions and cells that a cached
    /// resolution depends on.
    #[cfg_attr(not(feature = "baseline-jit"), allow(dead_code))]
    pub(crate) fn epoch(&self) -> u64 {
        self.direct_epoch.get()
    }

    pub(super) fn bump_epoch(&self) {
        self.direct_epoch.set(self.direct_epoch.get() + 1);
    }

    /// Drop the resolutions of functions whose cells a collection freed.
    pub(super) fn prune_direct_hosts(&self) {
        self.bump_epoch();
        let mut hosts = self.direct_hosts.borrow_mut();
        if hosts.is_empty() {
            return;
        }
        let alive: std::collections::HashSet<u32> = self
            .host_constructors
            .borrow()
            .values()
            .filter_map(|kind| match kind {
                HostConstructor::Embedded { id, .. } => Some(*id),
                _ => None,
            })
            .collect();
        hosts.retain(|id, _| alive.contains(id));
    }

    /// The resolution of embedder function `id`, if it is a typed host function.
    pub(crate) fn resolve_host(&self, id: u32) -> Option<Rc<ResolvedHost>> {
        self.direct_hosts.borrow().get(&id).cloned()
    }

    /// Settle a call of embedder function `id` in place if it has a
    /// signature and the call satisfies it.
    pub(crate) fn direct_call(
        self: &Rc<Self>,
        id: u32,
        receiver: &R,
        args: &[R],
    ) -> Result<Direct, Error> {
        let Some(host) = self.resolve_host(id) else {
            return Ok(Direct::Generic);
        };
        // The call left the instruction loop with its callee, receiver and
        // arguments copied out of the frame; the constructor table and the
        // descriptor table were each searched, and a class receiver adds a
        // third lookup.
        let class_lookup = matches!(host.signature.receiver(), crate::domjit::Receiver::Class(_));
        self.count(|s| {
            s.exits += 1;
            s.copies += 2 + args.len() as u64;
            s.allocations += u64::from(!args.is_empty());
            s.lookups += 2 + u64::from(class_lookup);
        });
        let call = Call {
            receiver,
            arguments: args,
        };
        match self.attempt(&host, &call)? {
            Attempt::Ran(settled) => Ok(settled),
            Attempt::Revoked => {
                self.count(|s| s.revoked_exits += 1);
                Ok(Direct::Thrown(self.exception(
                    "TypeError",
                    R::text("A host function was revoked"),
                )?))
            }
            Attempt::Refused(failure) => {
                if let Some(failure) = failure {
                    self.count(|s| match failure {
                        GuardFailure::Receiver => s.receiver_exits += 1,
                        GuardFailure::Arity { .. } => s.arity_exits += 1,
                        GuardFailure::Argument(_) => s.argument_exits += 1,
                        GuardFailure::Result => s.result_exits += 1,
                    });
                }
                self.slow_call(host.slow, &call)
            }
        }
    }

    /// Record work done to describe a call before it reached
    /// [`Self::direct_resolved`], by a caller that made its own lookups.
    #[cfg(feature = "baseline-jit")]
    pub(crate) fn note_call_work(&self, exits: u64, copies: u64, lookups: u64) {
        self.count(|s| {
            s.exits += exits;
            s.copies += copies;
            s.lookups += lookups;
        });
    }

    /// Whether any scalar typed function exists, so that the instruction loop
    /// need look for one.
    pub(crate) fn has_scalar_hosts(&self) -> bool {
        !self.typed_cells.borrow().is_empty()
    }

    /// Settle a call of a scalar typed function from the instruction loop,
    /// with the arguments as words and no value copied. `None` leaves the call
    /// to the general path, which settles and counts it: nothing is counted or
    /// run here unless the call completes in place.
    pub(crate) fn inline_scalar(
        self: &Rc<Self>,
        callee: &R,
        words: &[crate::values::ValueBits],
    ) -> Result<Option<Direct>, Error> {
        let R::Object(object) = callee else {
            return Ok(None);
        };
        let Some(host) = self.typed_cells.borrow().get(&object.identity()).cloned() else {
            return Ok(None);
        };
        if !host.entry.is_scalar() {
            return Ok(None);
        }
        if host.is_revoked() || host.signature.check_scalars(words).is_err() {
            return Ok(None);
        }
        Ok(Some(match host.entry.call_scalar(words) {
            Ok(word) if host.signature.check_scalar_result(word).is_ok() => {
                self.count(|s| {
                    s.direct += 1;
                    s.inline += 1;
                });
                Direct::Value(R::Scalar(word))
            }
            // The entry point has run, so the call cannot be left to the
            // general path: a result outside the signature is reported here.
            Ok(_) => {
                self.count(|s| {
                    s.result_exits += 1;
                    s.inline += 1;
                });
                let message = "A host function returned a value outside its signature";
                Direct::Thrown(self.exception("TypeError", R::text(message))?)
            }
            Err(thrown) => {
                self.count(|s| {
                    s.direct += 1;
                    s.thrown += 1;
                    s.inline += 1;
                });
                Direct::Thrown(thrown)
            }
        }))
    }

    /// Settle only a call that runs in place, with a resolution the caller
    /// already holds. A refused or revoked call is left to the ordinary call
    /// path, which settles and counts it.
    #[cfg(feature = "baseline-jit")]
    pub(crate) fn direct_resolved(
        self: &Rc<Self>,
        host: &ResolvedHost,
        call: &Call<'_>,
    ) -> Result<Direct, Error> {
        Ok(match self.attempt(host, call)? {
            Attempt::Ran(settled) => settled,
            Attempt::Refused(_) | Attempt::Revoked => Direct::Generic,
        })
    }

    /// The scalar form of a call: the arguments become words and nothing is
    /// cloned. An argument that is not a scalar fails its guard as it would
    /// on the general path.
    fn attempt_scalar(
        self: &Rc<Self>,
        host: &ResolvedHost,
        call: &Call<'_>,
    ) -> Result<Attempt, Error> {
        let mut words = [crate::values::ValueBits::UNDEFINED; crate::domjit::MAX_ARGUMENTS];
        if call.arguments.len() > words.len() {
            return Ok(Attempt::Refused(Some(GuardFailure::Arity {
                expected: host.signature.arguments().len(),
                actual: call.arguments.len(),
            })));
        }
        for (index, (slot, argument)) in words.iter_mut().zip(call.arguments).enumerate() {
            let R::Scalar(word) = argument else {
                return Ok(Attempt::Refused(Some(GuardFailure::Argument(index))));
            };
            *slot = *word;
        }
        let words = &words[..call.arguments.len()];
        if let Err(failure) = host.signature.check_scalars(words) {
            return Ok(Attempt::Refused(Some(failure)));
        }
        Ok(Attempt::Ran(match host.entry.call_scalar(words) {
            Ok(word) if host.signature.check_scalar_result(word).is_ok() => {
                self.count(|s| s.direct += 1);
                Direct::Value(R::Scalar(word))
            }
            Ok(_) => {
                self.count(|s| s.result_exits += 1);
                let message = "A host function returned a value outside its signature";
                Direct::Thrown(self.exception("TypeError", R::text(message))?)
            }
            Err(thrown) => {
                self.count(|s| {
                    s.direct += 1;
                    s.thrown += 1;
                });
                Direct::Thrown(thrown)
            }
        }))
    }

    /// Run the entry point if the function is not revoked, its effects are
    /// known and the guard holds.
    fn attempt(self: &Rc<Self>, host: &ResolvedHost, call: &Call<'_>) -> Result<Attempt, Error> {
        if host.is_revoked() {
            return Ok(Attempt::Revoked);
        }
        // A function whose effects are unknown is never called in place.
        if !host.signature.is_direct_eligible() {
            return Ok(Attempt::Refused(None));
        }
        let HostEntry::Direct(fast) = &host.entry else {
            return self.attempt_scalar(host, call);
        };
        // Only a class receiver needs the embedder's tag looked up.
        let class = match host.signature.receiver() {
            crate::domjit::Receiver::Class(_) => self.host_class_of(call.receiver),
            crate::domjit::Receiver::Any => None,
        };
        if let Err(failure) = host.signature.check(class, call.receiver, call.arguments) {
            return Ok(Attempt::Refused(Some(failure)));
        }
        Ok(Attempt::Ran(match fast(call) {
            Ok(value) => {
                if host.signature.check_result(&value).is_err() {
                    self.count(|s| s.result_exits += 1);
                    let message = "A host function returned a value outside its signature";
                    Direct::Thrown(self.exception("TypeError", R::text(message))?)
                } else {
                    self.count(|s| s.direct += 1);
                    Direct::Value(value)
                }
            }
            Err(thrown) => {
                self.count(|s| {
                    s.direct += 1;
                    s.thrown += 1;
                });
                Direct::Thrown(thrown)
            }
        }))
    }

    /// A call that may not run in place: the checked entry point, the
    /// embedder or a TypeError answers it.
    fn slow_call(self: &Rc<Self>, slow: SlowPath, call: &Call<'_>) -> Result<Direct, Error> {
        match slow {
            SlowPath::Entry(entry) => {
                self.count(|s| s.slow += 1);
                Ok(match entry(call) {
                    Ok(value) => Direct::Value(value),
                    Err(thrown) => Direct::Thrown(thrown),
                })
            }
            SlowPath::Embedder => {
                self.count(|s| s.generic += 1);
                Ok(Direct::Generic)
            }
            SlowPath::Reject => {
                self.count(|s| s.slow += 1);
                let message =
                    "A host function was called with an unsupported receiver or arguments";
                Ok(Direct::Thrown(
                    self.exception("TypeError", R::text(message))?,
                ))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dfg::SpeculatedType;
    use crate::domjit::{Effect, Receiver, Signature, spec};
    use crate::values::ValueBits;
    use std::time::Instant;

    fn int(n: i32) -> R {
        R::Scalar(ValueBits::from_i32(n))
    }

    fn add(call: &Call<'_>) -> Result<R, R> {
        let n = |v: &R| v.as_scalar().and_then(|w| w.as_i32()).unwrap_or(0);
        Ok(R::Scalar(ValueBits::from_number_purified(
            f64::from(n(&call.arguments[0])) + f64::from(n(&call.arguments[1])),
        )))
    }

    fn scalar_add(words: &[ValueBits]) -> Result<ValueBits, R> {
        let n = |w: &ValueBits| w.as_i32().unwrap_or(0);
        Ok(ValueBits::from_number_purified(
            f64::from(n(&words[0])) + f64::from(n(&words[1])),
        ))
    }

    fn function(name: &str, scalar: bool) -> HostFunction {
        let int32 = spec::of(SpeculatedType::INT32_ONLY);
        HostFunction {
            name: name.to_owned(),
            length: 2,
            signature: Signature::new(
                Receiver::Any,
                &[int32, int32],
                spec::of(SpeculatedType::BYTECODE_NUMBER),
                Effect::for_pure(),
            )
            .unwrap(),
            fast: add,
            scalar: scalar.then_some(scalar_add as crate::domjit::ScalarFunction),
            slow: None,
            revocation: None,
        }
    }

    fn settle(realm: &Rc<Realm>, id: u32, a: i32, b: i32) -> R {
        match realm
            .direct_call(id, &int(0), &[int(a), int(b)])
            .unwrap_or(Direct::Generic)
        {
            Direct::Value(value) => value,
            Direct::Thrown(_) => panic!("thrown"),
            Direct::Generic => panic!("generic"),
        }
    }

    #[test]
    fn a_scalar_entry_and_a_value_entry_settle_the_same_answer() {
        let realm = Rc::new(Realm::with_agent(crate::interpreter::Agent::default()));
        realm
            .typed_function(1, &function("value", false), false)
            .unwrap();
        realm
            .typed_function(2, &function("scalar", true), false)
            .unwrap();
        for (a, b) in [(0, 0), (-5, 7), (i32::MAX, 1), (i32::MIN, -1)] {
            assert_eq!(settle(&realm, 1, a, b), settle(&realm, 2, a, b), "{a} {b}");
        }
        assert_eq!(realm.direct_stats().direct, 8);
    }

    /// Cost of the realm's direct path alone, without the interpreter around
    /// it. Run with `--release -- --ignored --nocapture`.
    #[test]
    #[ignore = "a measurement, not a check"]
    fn direct_layer_cost() {
        const CALLS: u32 = 2_000_000;
        let realm = Rc::new(Realm::with_agent(crate::interpreter::Agent::default()));
        realm
            .typed_function(1, &function("value", false), false)
            .unwrap();
        realm
            .typed_function(2, &function("scalar", true), false)
            .unwrap();
        for (name, id) in [("value", 1), ("scalar", 2)] {
            let mut best = f64::MAX;
            for _ in 0..5 {
                let start = Instant::now();
                let mut sum = 0.0;
                for i in 0..CALLS {
                    let result = settle(&realm, id, (i & 1023) as i32, (i & 7) as i32);
                    sum += result
                        .as_scalar()
                        .and_then(|w| w.as_number())
                        .unwrap_or(0.0);
                }
                assert!(sum > 0.0);
                best = best.min(start.elapsed().as_secs_f64());
            }
            println!(
                "direct {name:6} {:6.1} ns/call",
                best * 1e9 / f64::from(CALLS)
            );
        }
    }
}
