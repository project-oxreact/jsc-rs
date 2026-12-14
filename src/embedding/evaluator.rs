// SPDX-License-Identifier: BSD-3-Clause
//! One evaluator thread owns a context's realm. The realm is single-threaded
//! (`Rc` objects), the context is shared between threads, so the context
//! sends the evaluator closures and receives plain answers. Nothing from the
//! realm crosses the channel: completions become context handles on the
//! evaluator thread before they are returned. No heap or registry lock spans
//! the wait. A call made from the evaluator thread itself cannot wait for itself;
//! it is refused instead of deadlocking.

use super::{
    Failure,
    context::dispatch::{Reply, Script, ScriptStats},
};
use crate::compiler::Persistent;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, mpsc};
use std::thread::{Builder, JoinHandle, ThreadId};
use std::time::Instant;

/// The most evaluator threads alive at once, across all contexts.
pub(super) const MAX_EVALUATORS: usize = 256;
/// Interpreter and parser recursion runs on this thread, not on the caller's.
const STACK_BYTES: usize = 16 << 20;

/// A bound on live evaluator threads. Contexts share the process-wide one.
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

type Operation = Box<dyn FnOnce(&mut Option<Persistent>) + Send>;

enum Job {
    Operation(Operation, Option<Instant>),
    Script(Script),
}

pub(super) struct Evaluator {
    sender: Option<mpsc::Sender<Job>>,
    worker: ThreadId,
    // Exactly one script step can be outstanding. A host request has
    // consumed its reply before any nested call can acquire the receiver.
    answers: Mutex<mpsc::Receiver<Result<Reply, Failure>>>,
    pub(super) profile: bool,
    // A suspended script may be resumed only after all its nested requests.
    // Callers on other threads wait here, never on the worker's channel.
    owner: Mutex<Option<(ThreadId, usize)>>,
    available: Condvar,
    handle: Option<JoinHandle<()>>,
}

struct Slot(&'static Pool);

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.active.fetch_sub(1, Ordering::AcqRel);
    }
}

pub(super) struct Request<'a>(&'a Evaluator, std::marker::PhantomData<std::rc::Rc<()>>);

impl Request<'_> {
    pub(super) fn script(&self, script: Script) -> Result<Reply, Failure> {
        let answers = self.0.answers.lock().map_err(|_| Failure::Execution)?;
        self.0
            .sender
            .as_ref()
            .ok_or(Failure::Execution)?
            .send(Job::Script(script))
            .map_err(|_| Failure::Execution)?;
        answers.recv().map_err(|_| Failure::Execution)?
    }
}

impl Drop for Request<'_> {
    fn drop(&mut self) {
        let mut owner = self.0.owner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, depth)) = owner.as_mut() {
            *depth -= 1;
            if *depth == 0 {
                *owner = None;
                self.0.available.notify_one();
            }
        }
    }
}

impl Evaluator {
    /// Reserve the realm across a sequence of jobs. The mutex is released
    /// before running either JavaScript or an embedder callback.
    pub(super) fn request(&self) -> Result<Request<'_>, Failure> {
        let caller = std::thread::current().id();
        if caller == self.worker {
            return Err(Failure::Unsupported);
        }
        let owner = self.owner.lock().map_err(|_| Failure::Execution)?;
        let mut owner = self
            .available
            .wait_while(owner, |slot| slot.is_some_and(|(id, _)| id != caller))
            .map_err(|_| Failure::Execution)?;
        owner.get_or_insert((caller, 0)).1 += 1;
        Ok(Request(self, std::marker::PhantomData))
    }

    // Build the realm on its owner thread. Keep the large VM state and
    // its initialization temporaries out of the dispatch loop's stack
    // frame. All operations borrow this one slot, including on reentry.
    #[inline(never)]
    fn new_session() -> Box<Option<Persistent>> {
        Box::new(
            catch_unwind(|| {
                let session = Persistent::new()?;
                #[cfg(not(feature = "system-icu"))]
                let session = session
                    .with_date_formatter(super::context::OpaqueJSContext::portable_date_text);
                let super::RuntimeValue::Object(global) = session.global_this().ok()? else {
                    return None;
                };
                global.install_embedding_conversions().ok()?;
                Some(session)
            })
            .ok()
            .flatten(),
        )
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
        let (sender, receiver) = mpsc::channel::<Job>();
        let (answer, answers) = mpsc::sync_channel(1);
        let profile = std::env::var_os("JSCRS_HOST_STATS").is_some();
        let handle = Builder::new()
            .name("jsc-rs-context".into())
            .stack_size(STACK_BYTES)
            .spawn(move || {
                let _slot = slot;
                let mut session = Self::new_session();
                // The loop ends when the context drops its sender.
                let mut stats = ScriptStats::default();
                for job in receiver {
                    match job {
                        Job::Operation(run, queued) => {
                            if let Some(queued) = queued {
                                stats.operation(queued);
                            }
                            run(&mut session);
                        }
                        Job::Script(script) => {
                            let reply = catch_unwind(AssertUnwindSafe(|| {
                                script.run(
                                    session.as_mut().as_mut().ok_or(Failure::Execution)?,
                                    &mut stats,
                                )
                            }))
                            .unwrap_or_else(|_| {
                                *session = None;
                                Err(Failure::Execution)
                            });
                            if answer.send(reply).is_err() {
                                break;
                            }
                        }
                    }
                }
                if profile {
                    stats.report();
                    if let Some(session) = session.as_ref() {
                        let (entries, hits) = session.operator_stats();
                        eprintln!("jsc-rs operator_entries={entries} operator_hits={hits}");
                    }
                }
            })
            .ok()?;
        Some(Self {
            sender: Some(sender),
            worker: handle.thread().id(),
            answers: Mutex::new(answers),
            profile,
            owner: Mutex::default(),
            available: Condvar::new(),
            handle: Some(handle),
        })
    }

    /// Run `action` on the evaluator thread and wait for its answer. A panic
    /// in the action discards the realm, since it may be half-updated.
    pub(super) fn call<R: Send + 'static>(
        &self,
        action: impl FnOnce(&mut Option<Persistent>) -> R + Send + 'static,
    ) -> Result<R, Failure> {
        let _request = self.request()?;
        let (reply, answer) = mpsc::sync_channel(1);
        let job: Operation = Box::new(move |session| {
            let result = catch_unwind(AssertUnwindSafe(|| action(session)));
            if result.is_err() {
                *session = None;
            }
            let _ = reply.send(result.ok());
        });
        self.sender
            .as_ref()
            .ok_or(Failure::Execution)?
            .send(Job::Operation(job, self.profile.then(Instant::now)))
            .map_err(|_| Failure::Execution)?;
        answer
            .recv()
            .map_err(|_| Failure::Execution)?
            .ok_or(Failure::Execution)
    }
}

impl Drop for Evaluator {
    fn drop(&mut self) {
        // Closing the channel ends the loop once the current job returns.
        drop(self.sender.take());
        if let Some(handle) = self.handle.take()
            && std::thread::current().id() != self.worker
        {
            let _ = handle.join();
        }
    }
}
