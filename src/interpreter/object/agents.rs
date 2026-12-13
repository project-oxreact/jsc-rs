// SPDX-License-Identifier: BSD-3-Clause
//! One shell execution owns a group. Each thread compiles its own script
//! and creates its own realm. Only bounded data and join handles enter the
//! group. Never run JS, acquire a buffer guard or join while holding its lock.

use super::{Error, R, Runtime, Site, Word};
use std::cell::{Cell, OnceCell};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const MAX_LIVE: usize = 4;
const MAX_STARTS: usize = 16;
const MAX_SOURCE: usize = 16 * 1024;
const MAX_TEXT: usize = 1024;
const MAX_REPORTS: usize = 64;
const WORKER_BUDGET: usize = 2_000_000;
const DEADLINE: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(crate) enum Method {
    Start,
    Report,
    GetReport,
    Leaving,
    Sleep,
    MonotonicNow,
}

impl Method {
    pub(super) const ALL: &[Self] = &[
        Self::Start,
        Self::Report,
        Self::Sleep,
        Self::GetReport,
        Self::Leaving,
        Self::MonotonicNow,
    ];

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Report => "report",
            Self::GetReport => "getReport",
            Self::Leaving => "leaving",
            Self::Sleep => "sleep",
            Self::MonotonicNow => "monotonicNow",
        }
    }

    pub(super) fn length(self) -> u32 {
        match self {
            Self::Start | Self::Report | Self::Sleep => 1,
            _ => 0,
        }
    }
}

#[derive(Clone, Copy)]
enum Failure {
    Budget,
    Refused(&'static str),
}

impl Failure {
    fn error(self, offset: usize) -> Error {
        match self {
            Self::Budget => Error::BudgetExceeded(offset),
            Self::Refused(opcode) => Error::Unsupported { offset, opcode },
        }
    }
}

#[derive(Default)]
struct State {
    live: usize,
    starts: usize,
    threads: Vec<JoinHandle<()>>,
    reports: VecDeque<Arc<[u16]>>,
    failure: Option<Failure>,
}

struct Group {
    start: Instant,
    state: Mutex<State>,
    changed: Condvar,
    stopped: AtomicBool,
}

impl Group {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn check(&self, state: &State, offset: usize) -> Result<(), Error> {
        if let Some(failure) = state.failure {
            return Err(failure.error(offset));
        }
        if self.start.elapsed() >= DEADLINE {
            return Err(Error::Unsupported {
                offset,
                opcode: "agent deadline",
            });
        }
        Ok(())
    }

    fn fail(&self, state: &mut State, failure: Failure) {
        state.failure.get_or_insert(failure);
        self.stopped.store(true, Ordering::Release);
        self.changed.notify_all();
    }

    fn wait<'a>(&self, state: MutexGuard<'a, State>, until: Instant) -> MutexGuard<'a, State> {
        let limit = until.min(self.start + DEADLINE);
        self.changed
            .wait_timeout(state, limit.saturating_duration_since(Instant::now()))
            .unwrap_or_else(|e| e.into_inner())
            .0
    }

    fn sleep(&self, ms: f64, offset: usize) -> Result<(), Error> {
        if ms > 1000.0 {
            return Err(Error::Unsupported {
                offset,
                opcode: "agent sleep limit",
            });
        }
        let until = Instant::now() + Duration::from_secs_f64(ms.max(0.0) / 1000.0);
        let mut state = self.lock();
        loop {
            self.check(&state, offset)?;
            if Instant::now() >= until {
                return Ok(());
            }
            state = self.wait(state, until);
        }
    }

    fn spawn(self: &Arc<Self>, source: Vec<u16>, path: String, offset: usize) -> Result<(), Error> {
        let mut state = self.lock();
        self.check(&state, offset)?;
        if state.live == MAX_LIVE || state.starts == MAX_STARTS {
            return Err(Error::Unsupported {
                offset,
                opcode: "agent worker limit",
            });
        }
        let group = self.clone();
        let worker = Agent {
            worker: true,
            group: OnceCell::from(group.clone()),
            ..Agent::default()
        };
        // Keep registration and publication of the handle indivisible, even
        // when the new VM finishes before the spawning VM resumes.
        let handle = thread::Builder::new()
            .name("jsc-agent".into())
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                let result = std::panic::catch_unwind(move || run_worker(worker, &source, &path))
                    .unwrap_or(Err(Failure::Refused("agent worker panicked")));
                let mut state = group.lock();
                state.live -= 1;
                if let Err(failure) = result {
                    group.fail(&mut state, failure);
                }
            })
            .map_err(|_| Error::Unsupported {
                offset,
                opcode: "agent thread creation",
            })?;
        state.live += 1;
        state.starts += 1;
        state.threads.push(handle);
        Ok(())
    }

    fn join(&self) -> Result<(), Error> {
        loop {
            let handle = self.lock().threads.pop();
            let Some(handle) = handle else {
                return self.check(&self.lock(), 0);
            };
            if handle.join().is_err() {
                self.fail(&mut self.lock(), Failure::Refused("agent worker panicked"));
            }
        }
    }
}

fn run_worker(worker: Agent, source: &[u16], path: &str) -> Result<(), Failure> {
    // No loader, module map, output sink or caller-owned values.
    let mut script = crate::compiler::compile(source)
        .map_err(|_| Failure::Refused("agent compilation failed"))?;
    script.set_source_url(path);
    match script.run_with_agent(
        WORKER_BUDGET,
        |_| {
            Err(Error::Unsupported {
                offset: 0,
                opcode: "agent worker output",
            })
        },
        worker,
    ) {
        Ok(_) => Ok(()),
        Err(Error::BudgetExceeded(_)) => Err(Failure::Budget),
        Err(Error::Thrown { .. }) => Err(Failure::Refused("uncaught agent exception")),
        Err(Error::Unsupported { opcode, .. }) => Err(Failure::Refused(opcode)),
        Err(_) => Err(Failure::Refused("agent execution failed")),
    }
}

#[derive(Default)]
pub(crate) struct Agent {
    group: OnceCell<Arc<Group>>,
    worker: bool,
    ticks: Cell<u8>,
}

impl Agent {
    fn group(&self) -> &Arc<Group> {
        self.group.get_or_init(|| {
            Arc::new(Group {
                start: Instant::now(),
                state: Mutex::default(),
                changed: Condvar::new(),
                stopped: AtomicBool::new(false),
            })
        })
    }

    // Check straight-line bytecode and tight loops as well as job turns.
    #[inline]
    pub(in crate::interpreter) fn poll(&self, offset: usize) -> Result<(), Error> {
        if let Some(group) = self.group.get() {
            let tick = self.ticks.get().wrapping_add(1);
            self.ticks.set(tick);
            if tick == 0
                && (group.stopped.load(Ordering::Acquire) || group.start.elapsed() >= DEADLINE)
            {
                return group.check(&group.lock(), offset);
            }
        }
        Ok(())
    }

    pub(in crate::interpreter) fn guard(&self) -> Guard<'_> {
        Guard((!self.worker).then_some(self))
    }
}

// The realm can outlive execution via an exception or a returned object.
// Tie shutdown to the run itself, including every early return and unwind.
pub(in crate::interpreter) struct Guard<'a>(Option<&'a Agent>);

impl Guard<'_> {
    pub(in crate::interpreter) fn finish(mut self) -> Result<(), Error> {
        if let Some(group) = self.0.take().and_then(|agent| agent.group.get()) {
            group.join()?;
        }
        Ok(())
    }
}

impl Drop for Guard<'_> {
    fn drop(&mut self) {
        if let Some(group) = self.0.and_then(|agent| agent.group.get()) {
            group.fail(&mut group.lock(), Failure::Refused("agent cancelled"));
            let _ = group.join();
        }
    }
}

impl Runtime<'_> {
    pub(crate) fn agent(&self, method: Method, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let group = self.realm().agent.group();
        let offset = site.offset;
        match method {
            Method::Start => {
                let source = args[0].try_string_units(MAX_SOURCE)?.into_owned();
                let path = if args[1].as_scalar().is_some_and(Word::is_undefined) {
                    "worker".to_owned()
                } else {
                    String::from_utf16_lossy(&args[1].try_string_units(MAX_TEXT)?)
                };
                group.spawn(source, path, offset)?;
            }
            Method::Report => {
                let text = args[0].try_string_units(MAX_TEXT)?;
                let mut state = group.lock();
                group.check(&state, offset)?;
                if state.reports.len() == MAX_REPORTS {
                    return Err(Error::Unsupported {
                        offset,
                        opcode: "agent report limit",
                    });
                }
                state.reports.push_back(Arc::from(text.as_ref()));
            }
            Method::GetReport => {
                let mut state = group.lock();
                group.check(&state, offset)?;
                return Ok(state
                    .reports
                    .pop_front()
                    .map(R::String)
                    .unwrap_or_else(|| Word::NULL.into()));
            }
            Method::Leaving => {}
            Method::Sleep => group.sleep(args[0].try_to_number()?, offset)?,
            Method::MonotonicNow => {
                return Ok(Word::from_number_purified(
                    group.start.elapsed().as_secs_f64() * 1000.0,
                )
                .into());
            }
        }
        Ok(Word::UNDEFINED.into())
    }
}
