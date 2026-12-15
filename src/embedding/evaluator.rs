// SPDX-License-Identifier: BSD-3-Clause
//! Synchronized owner of a context's persistent realm. The realm is
//! single-threaded (`Rc` objects), while the context is shared between threads.
//! All realm operations execute directly on the calling thread under strict
//! mutual exclusion (`owner` + `state` mutexes), eliminating cross-thread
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
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};
use std::thread::ThreadId;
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

#[derive(Default)]
struct OwnerState {
    thread: Option<ThreadId>,
    depth: usize,
}

pub(super) struct Evaluator {
    state: Mutex<SessionState>,
    pub(super) profile: bool,
    // A suspended script may be resumed only after all its nested requests.
    // Callers on other threads wait here.
    owner: Mutex<OwnerState>,
    running: AtomicBool,
    available: Condvar,
    _slot: Slot,
}

struct Slot(&'static Pool);

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.active.fetch_sub(1, Ordering::AcqRel);
    }
}

struct RunningGuard<'a>(&'a Evaluator);

impl Drop for RunningGuard<'_> {
    fn drop(&mut self) {
        self.0.running.store(false, Ordering::Release);
    }
}

pub(super) struct Request<'a>(&'a Evaluator, std::marker::PhantomData<std::rc::Rc<()>>);

impl Request<'_> {
    pub(super) fn script(&self, script: Script) -> Result<Reply, Failure> {
        let _running = self.0.enter_running()?;
        let mut guard = self.0.state.lock().map_err(|_| Failure::Execution)?;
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
        let mut owner = self.0.owner.lock().unwrap_or_else(|e| e.into_inner());
        owner.depth = owner.depth.saturating_sub(1);
        if owner.depth == 0 {
            owner.thread = None;
            self.0.running.store(false, Ordering::Release);
            self.0.available.notify_one();
        }
    }
}

impl Evaluator {
    /// Reserve the realm across a sequence of steps. The owner mutex is
    /// released before running either JavaScript or an embedder callback.
    pub(super) fn request(&self) -> Result<Request<'_>, Failure> {
        let caller = std::thread::current().id();
        let owner = self.owner.lock().map_err(|_| Failure::Execution)?;
        let mut owner = self
            .available
            .wait_while(owner, |slot| slot.thread.is_some_and(|id| id != caller))
            .map_err(|_| Failure::Execution)?;
        if owner.thread == Some(caller) && self.running.load(Ordering::Acquire) {
            return Err(Failure::Unsupported);
        }
        owner.thread = Some(caller);
        owner.depth += 1;
        Ok(Request(self, std::marker::PhantomData))
    }

    fn enter_running(&self) -> Result<RunningGuard<'_>, Failure> {
        if self.running.swap(true, Ordering::AcqRel) {
            return Err(Failure::Unsupported);
        }
        Ok(RunningGuard(self))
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
            owner: Mutex::default(),
            running: AtomicBool::new(false),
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
        let _running = self.enter_running()?;
        let mut guard = self.state.lock().map_err(|_| Failure::Execution)?;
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
