// SPDX-License-Identifier: BSD-3-Clause
//! Synchronized owner of a context's persistent realm. The realm is
//! single-threaded (`Rc` objects), while the context is shared between threads.
//! All realm operations execute directly on the calling thread under strict
//! mutual exclusion (owner reservation and state mutex), eliminating cross-thread
//! channel hops and kernel context switches while keeping all handles (`usize`
//! tokens) strictly isolated from the realm's internal `Rc` graph.
//! A reentrant call made while the realm is actively inside a step (as opposed
//! to cleanly yielded to a C callback) is refused instead of deadlocking.

use super::{
    Failure,
    context::dispatch::{Reply, Script, ScriptStats},
};
use crate::compiler::Persistent;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};

use std::time::Instant;

/// The most live evaluators allowed at once, across all contexts.
pub(super) const MAX_EVALUATORS: usize = 256;

/// A bound on live evaluators. Contexts share the process-wide one.
pub(super) struct Pool {
    active: AtomicUsize,
    max: usize,
}

impl Pool {
    pub(super) const fn new(max: usize) -> Self {
        Self {
            active: AtomicUsize::new(0),
            max,
        }
    }

    #[cfg(test)]
    pub(super) fn active(&self) -> usize {
        self.active.load(Ordering::Acquire)
    }
}

pub(super) static EVALUATORS: Pool = Pool::new(MAX_EVALUATORS);

struct SessionState {
    session: Option<Persistent>,
    stats: ScriptStats,
}

// SAFETY: Every `Rc`/`Weak`/`RefCell` inside `Persistent` is created inside
// `Evaluator::new_session()` and never escapes `SessionState` or enters any
// thread-local storage (all C handles are `usize` tokens in `Values`, and
// cross-context imports never share `Rc`s). `SessionState` is exclusively owned
// by `Evaluator::state: Mutex<SessionState>` and only accessed while the
// calling thread holds exclusive ownership via `Evaluator::owner`, so at most
// one thread ever observes or mutates any internal `Rc` at any point in time.
#[allow(
    unsafe_code,
    reason = "Persistent realm Rc graph is strictly isolated inside Mutex<SessionState> under Evaluator::owner"
)]
unsafe impl Send for SessionState {}

// Reservation tokens are thread-local and never reused. A Request cannot
// leave its thread. Only the thread owning the reservation can take state.
thread_local! {
    static THREAD: usize = {
        static NEXT:AtomicUsize=AtomicUsize::new(1);
        NEXT.fetch_update(Ordering::Relaxed,Ordering::Relaxed,|n|n.checked_add(1)).expect("thread token exhaustion")
    };
}

pub(super) struct Evaluator {
    state: Mutex<SessionState>,
    pub(super) profile: bool,
    // A suspended script may be resumed only after all its nested requests.
    // Callers on other threads wait here.
    owner: AtomicUsize,
    nested: AtomicUsize,
    waiters: AtomicUsize,
    parking: Mutex<()>,
    available: Condvar,
    _slot: Slot,
}

struct Slot(&'static Pool);

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.active.fetch_sub(1, Ordering::AcqRel);
    }
}

pub(super) struct Request<'a>(&'a Evaluator, std::marker::PhantomData<std::rc::Rc<()>>);

impl Request<'_> {
    pub(super) fn script(&self, script: Script<'_>) -> Result<Reply, Failure> {
        let mut guard = self.0.state.try_lock().map_err(|_| Failure::Unsupported)?;
        let SessionState { session, stats } = &mut *guard;
        catch_unwind(AssertUnwindSafe(|| {
            script.run(session.as_mut().ok_or(Failure::Execution)?, stats)
        }))
        .unwrap_or_else(|_| {
            *session = None;
            Err(Failure::Execution)
        })
    }
}

impl Drop for Request<'_> {
    fn drop(&mut self) {
        if self.0.nested.load(Ordering::Relaxed) != 0 {
            self.0.nested.fetch_sub(1, Ordering::Relaxed);
            return;
        }
        self.0.owner.store(0, Ordering::SeqCst);
        // Either this sees the waiter or the waiter sees a free owner
        // before going to sleep. Parking serializes the check with wakeup.
        if self.0.waiters.load(Ordering::SeqCst) != 0 {
            let _guard = self.0.parking.lock().unwrap_or_else(|e| e.into_inner());
            self.0.available.notify_one();
        }
    }
}

impl Evaluator {
    pub(super) fn request(&self) -> Result<Request<'_>, Failure> {
        let caller = THREAD.try_with(|id| *id).map_err(|_| Failure::Execution)?;
        match self
            .owner
            .compare_exchange(0, caller, Ordering::SeqCst, Ordering::Relaxed)
        {
            Ok(_) => {}
            Err(current) if current == caller => {
                // A yield drops the state lock. Reentry in the middle of
                // a VM operation instead refuses without blocking.
                drop(self.state.try_lock().map_err(|_| Failure::Unsupported)?);
                self.nested.fetch_add(1, Ordering::Relaxed);
            }
            Err(_) => self.reserve_contended(caller),
        }
        Ok(Request(self, std::marker::PhantomData))
    }

    #[cold]
    fn reserve_contended(&self, caller: usize) {
        let mut guard = self.parking.lock().unwrap_or_else(|e| e.into_inner());
        self.waiters.fetch_add(1, Ordering::SeqCst);
        while self
            .owner
            .compare_exchange(0, caller, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            guard = self
                .available
                .wait(guard)
                .unwrap_or_else(|e| e.into_inner());
        }
        self.waiters.fetch_sub(1, Ordering::SeqCst);
    }

    #[inline(never)]
    fn new_session() -> Option<Persistent> {
        catch_unwind(|| {
            let session = Persistent::new()?;
            #[cfg(not(feature = "system-icu"))]
            let session =
                session.with_date_formatter(super::context::OpaqueJSContext::portable_date_text);
            let super::RuntimeValue::Object(global) = session.global_this().ok()? else {
                return None;
            };
            global.install_embedding_conversions().ok()?;
            Some(session)
        })
        .ok()
        .flatten()
    }

    pub(super) fn spawn() -> Option<Self> {
        Self::spawn_in(&EVALUATORS)
    }

    pub(super) fn spawn_in(pool: &'static Pool) -> Option<Self> {
        pool.active
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                (n < pool.max).then_some(n + 1)
            })
            .ok()?;
        let slot = Slot(pool);
        let profile = std::env::var_os("JSCRS_HOST_STATS").is_some();
        let session = Self::new_session();
        Some(Self {
            state: Mutex::new(SessionState {
                session,
                stats: ScriptStats::default(),
            }),
            profile,
            owner: AtomicUsize::new(0),
            nested: AtomicUsize::new(0),
            waiters: AtomicUsize::new(0),
            parking: Mutex::new(()),
            available: Condvar::new(),
            _slot: slot,
        })
    }

    /// Run `action` with exclusive access to the realm and return its answer.
    /// A panic in the action discards the realm, since it may be half-updated.
    pub(super) fn call<R: Send + 'static>(
        &self,
        action: impl FnOnce(&mut Option<Persistent>) -> R + Send + 'static,
    ) -> Result<R, Failure> {
        let _request = self.request()?;
        let queued = self.profile.then(Instant::now);
        let mut guard = self.state.try_lock().map_err(|_| Failure::Unsupported)?;
        if let Some(queued) = queued {
            guard.stats.operation(queued);
        }
        let result = catch_unwind(AssertUnwindSafe(|| action(&mut guard.session)));
        match result {
            Ok(value) => Ok(value),
            Err(_) => {
                guard.session = None;
                Err(Failure::Execution)
            }
        }
    }
}

impl Drop for Evaluator {
    fn drop(&mut self) {
        if self.profile
            && let Ok(guard) = self.state.get_mut()
        {
            guard.stats.report();
            if let Some(session) = guard.session.as_ref() {
                let (entries, hits) = session.operator_stats();
                eprintln!("jsc-rs operator_entries={entries} operator_hits={hits}");
            }
        }
    }
}
