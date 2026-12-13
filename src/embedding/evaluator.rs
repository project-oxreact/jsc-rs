// SPDX-License-Identifier: BSD-3-Clause
//! One evaluator thread owns a context's realm. The realm is single-threaded
//! (`Rc` objects), the context is shared between threads, so the context
//! sends the evaluator closures and receives plain answers. Nothing from the
//! realm crosses the channel: completions become context handles on the
//! evaluator thread before they are returned. A caller holds no lock while it
//! waits. A call made from the evaluator thread itself cannot wait for itself;
//! it is refused instead of deadlocking.

use super::Failure;
use crate::compiler::Persistent;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread::{Builder, JoinHandle, ThreadId};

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

type Job = Box<dyn FnOnce(&mut Option<Persistent>) + Send>;

pub(super) struct Evaluator {
    sender: Option<mpsc::Sender<Job>>,
    worker: ThreadId,
    handle: Option<JoinHandle<()>>,
}

struct Slot(&'static Pool);

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.active.fetch_sub(1, Ordering::AcqRel);
    }
}

impl Evaluator {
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
        let handle = Builder::new()
            .name("jsc-rs-context".into())
            .stack_size(STACK_BYTES)
            .spawn(move || {
                let _slot = slot;
                // The realm is built here, on the thread that will own it.
                let mut session = catch_unwind(Persistent::new).ok().flatten();
                // The loop ends when the context drops its sender.
                for job in receiver {
                    job(&mut session);
                }
            })
            .ok()?;
        Some(Self {
            sender: Some(sender),
            worker: handle.thread().id(),
            handle: Some(handle),
        })
    }

    /// Run `action` on the evaluator thread and wait for its answer. A panic
    /// in the action discards the realm, since it may be half-updated.
    pub(super) fn call<R: Send + 'static>(
        &self,
        action: impl FnOnce(&mut Option<Persistent>) -> R + Send + 'static,
    ) -> Result<R, Failure> {
        if std::thread::current().id() == self.worker {
            return Err(Failure::Unsupported);
        }
        let (reply, answer) = mpsc::sync_channel(1);
        let job: Job = Box::new(move |session| {
            let result = catch_unwind(AssertUnwindSafe(|| action(session)));
            if result.is_err() {
                *session = None;
            }
            let _ = reply.send(result.ok());
        });
        self.sender
            .as_ref()
            .ok_or(Failure::Execution)?
            .send(job)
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
