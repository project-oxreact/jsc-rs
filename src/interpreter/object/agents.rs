// SPDX-License-Identifier: BSD-3-Clause
//! One shell execution owns a group. Each thread compiles its own script
//! and creates its own realm. Only bounded data and join handles enter the
//! group. Never run JS, acquire a buffer guard or join while holding its lock.

use super::{Error, R, Runtime, Site, Word, typed::Slot};
use crate::buffers::{ArrayBuffer, SharedBacking};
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
const MAX_MESSAGES: usize = 16;
// Charge each broadcast once at maximum extent. An alias may survive
// dequeue and even the sender; the group allowance is never replenished.
const MAX_TRANSFERRED: usize = 32 * 1024 * 1024;
const WORKER_BUDGET: usize = 2_000_000;
const DEADLINE: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(crate) enum Method {
    Start,
    Broadcast,
    ReceiveBroadcast,
    Report,
    GetReport,
    Leaving,
    Sleep,
    MonotonicNow,
}

impl Method {
    pub(super) const ALL: &[Self] = &[
        Self::Start,
        Self::Broadcast,
        Self::ReceiveBroadcast,
        Self::Report,
        Self::Sleep,
        Self::GetReport,
        Self::Leaving,
        Self::MonotonicNow,
    ];

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Broadcast => "broadcast",
            Self::ReceiveBroadcast => "receiveBroadcast",
            Self::Report => "report",
            Self::GetReport => "getReport",
            Self::Leaving => "leaving",
            Self::Sleep => "sleep",
            Self::MonotonicNow => "monotonicNow",
        }
    }

    pub(super) fn length(self) -> u32 {
        match self {
            Self::Start | Self::Report | Self::Sleep | Self::Broadcast | Self::ReceiveBroadcast => {
                1
            }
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

// This is the entire cross-VM value boundary. No ObjectRef, VM-owned
// memory, symbol or scalar cell identifier can enter an inbox.
#[derive(Clone)]
enum Payload {
    Buffer(SharedBacking, usize),
    Scalar(Word),
    Text(Arc<[u16]>),
    Module(super::wasm::ModuleClone),
    /// The bytes of a shared `WebAssembly.Memory`, and what holding them
    /// costs the realm that receives them.
    Memory(crate::wasm_exec::SharedMemory, usize),
}

impl Payload {
    fn encode(value: &R, offset: usize) -> Result<Self, Error> {
        match value {
            R::Scalar(w) if w.is_number() || w.is_boolean() || w.is_undefined_or_null() => {
                return Ok(Self::Scalar(*w));
            }
            R::String(_) | R::Rope(_) => {
                return Ok(Self::Text(Arc::from(
                    value.try_string_units(MAX_TEXT)?.as_ref(),
                )));
            }
            R::Object(object) => {
                if let Some(Slot::Buffer { buffer, .. }) = object.typed_slot()
                    && let Some(bytes) = buffer.shared_backing()
                {
                    let cost = buffer
                        .max_byte_length()
                        .unwrap_or_else(|| buffer.byte_length());
                    return Ok(Self::Buffer(bytes, cost));
                }
            }
            _ => {}
        }
        Err(Error::Unsupported {
            offset,
            opcode: "agent broadcast payload",
        })
    }

    fn decode(self, runtime: &Runtime<'_>, offset: usize) -> Result<R, Error> {
        Ok(match self {
            Self::Scalar(w) => w.into(),
            Self::Text(text) => R::String(text),
            Self::Module(module) => runtime.wasm_module_from_clone(module, offset)?,
            Self::Memory(memory, cost) => runtime.wasm_memory_from_shared(&memory, cost, offset)?,
            Self::Buffer(bytes, cost) => {
                let realm = runtime.realm();
                if !realm.reserve(cost)? {
                    return Err(Error::Unsupported {
                        offset,
                        opcode: "agent buffer reservation",
                    });
                }
                R::Object(realm.new_buffer_object(ArrayBuffer::from_shared(bytes), cost)?)
            }
        })
    }
}

type Inbox = VecDeque<(Payload, i32)>;

#[derive(Default)]
struct State {
    // Slot zero is the initiating VM. Never reuse a departed agent's slot.
    inboxes: Vec<Option<Inbox>>,
    transferred: usize,
    live: usize,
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
        // A sleep is as long as asked, up to the group's deadline, which
        // ends the run if the sleep reaches it.
        let secs = (ms.max(0.0) / 1000.0).min(DEADLINE.as_secs_f64() + 1.0);
        let until = Instant::now() + Duration::from_secs_f64(secs);
        let mut state = self.lock();
        loop {
            self.check(&state, offset)?;
            if Instant::now() >= until {
                return Ok(());
            }
            state = self.wait(state, until);
        }
    }

    fn broadcast(
        &self,
        sender: usize,
        message: Payload,
        index: i32,
        offset: usize,
    ) -> Result<(), Error> {
        let mut state = self.lock();
        self.check(&state, offset)?;
        // Validate all destinations first. Overflow must not partially
        // publish a message or reorder concurrent broadcasts.
        for (id, inbox) in state.inboxes.iter().enumerate() {
            if id != sender && inbox.as_ref().is_some_and(|q| q.len() == MAX_MESSAGES) {
                return Err(Error::Unsupported {
                    offset,
                    opcode: "agent inbox limit",
                });
            }
        }
        if let Payload::Buffer(_, cost) | Payload::Memory(_, cost) = &message {
            if *cost > MAX_TRANSFERRED - state.transferred {
                return Err(Error::Unsupported {
                    offset,
                    opcode: "agent shared storage limit",
                });
            }
            state.transferred += cost;
        }
        for (id, inbox) in state.inboxes.iter_mut().enumerate() {
            if id != sender
                && let Some(queue) = inbox
            {
                queue.push_back((message.clone(), index));
            }
        }
        self.changed.notify_all();
        Ok(())
    }

    fn receive(&self, id: usize, offset: usize) -> Result<(Payload, i32), Error> {
        let mut state = self.lock();
        loop {
            self.check(&state, offset)?;
            if let Some(message) = state.inboxes[id].as_mut().ok_or(Error::Heap)?.pop_front() {
                return Ok(message);
            }
            state = self.wait(state, self.start + DEADLINE);
        }
    }

    fn spawn(self: &Arc<Self>, source: Vec<u16>, path: String, offset: usize) -> Result<(), Error> {
        let mut state = self.lock();
        self.check(&state, offset)?;
        let id = state.inboxes.len();
        if state.live == MAX_LIVE || id > MAX_STARTS {
            return Err(Error::Unsupported {
                offset,
                opcode: "agent worker limit",
            });
        }
        let group = self.clone();
        let worker = Agent {
            id,
            group: OnceCell::from(group.clone()),
            ..Agent::default()
        };
        // Keep registration and publication of the handle indivisible, even
        // when the new VM finishes before the spawning VM resumes.
        let handle = thread::Builder::new()
            .name("jsc-agent".into())
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                let result = std::panic::catch_unwind(move || {
                    run_worker(worker, &source, &path, WORKER_BUDGET)
                })
                .unwrap_or(Err(Failure::Refused("agent worker panicked")));
                let mut state = group.lock();
                state.live -= 1;
                state.inboxes[id] = None;
                if let Err(failure) = result {
                    group.fail(&mut state, failure);
                }
            })
            .map_err(|_| Error::Unsupported {
                offset,
                opcode: "agent thread creation",
            })?;
        state.live += 1;
        state.inboxes.push(Some(Inbox::new()));
        state.threads.push(handle);
        Ok(())
    }

    fn join(&self) -> Result<(), Error> {
        loop {
            let handle = self.lock().threads.pop();
            let Some(handle) = handle else {
                // A result or thrown object can retain the main realm. Drop
                // unread payloads here even when the realm stays alive.
                let mut state = self.lock();
                state.reports.clear();
                state.inboxes.clear();
                return self.check(&state, 0);
            };
            if handle.join().is_err() {
                self.fail(&mut self.lock(), Failure::Refused("agent worker panicked"));
            }
        }
    }
}

fn run_worker(worker: Agent, source: &[u16], path: &str, budget: usize) -> Result<(), Failure> {
    // No loader, module map, output sink or caller-owned values.
    let mut script = crate::compiler::compile(source)
        .map_err(|_| Failure::Refused("agent compilation failed"))?;
    script.set_source_url(path);
    match script.run_with_agent(
        budget,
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

// A polling worker can spend its entire instruction budget spinning while
// a producer is descheduled. Back off only on an unchanged shared location.
// The handle is an identity tag, never dereferenced or kept alive as a root.
#[derive(Clone, Copy, PartialEq)]
struct Observation {
    view: super::Value,
    index: usize,
    value: crate::buffers::Value,
}

#[derive(Default)]
struct Spin {
    last: Cell<Option<Observation>>,
    repeats: Cell<u16>,
}

impl Spin {
    const INTERVAL: u16 = 32;
    const MAX_STREAK: u16 = 2048;

    fn observe(&self, next: Observation) -> Option<Duration> {
        if self.last.replace(Some(next)) != Some(next) {
            self.repeats.set(0);
            return None;
        }
        let n = self.repeats.get().saturating_add(1);
        // Short spins never park. After that, pause once per interval,
        // from 32 microseconds up to 512, even after the counter saturates.
        self.repeats.set(if n == Self::MAX_STREAK {
            n - Self::INTERVAL
        } else {
            n
        });
        if n < 128 || !n.is_multiple_of(Self::INTERVAL) {
            return None;
        }
        Some(Duration::from_micros(u64::from(n / 4)))
    }
}

#[derive(Default)]
pub(crate) struct Agent {
    spin: Spin,
    group: OnceCell<Arc<Group>>,
    id: usize,
    ticks: Cell<u8>,
}

impl Agent {
    pub(super) fn shared_load(
        &self,
        view: super::Value,
        index: usize,
        value: crate::buffers::Value,
    ) {
        if self.id != 0
            && let Some(delay) = self.spin.observe(Observation { view, index, value })
        {
            // No backing-store access, group lock or wait queue is held.
            thread::sleep(delay);
        }
    }

    fn group(&self) -> &Arc<Group> {
        self.group.get_or_init(|| {
            Arc::new(Group {
                start: Instant::now(),
                state: Mutex::new(State {
                    inboxes: vec![Some(Inbox::new())],
                    ..State::default()
                }),
                changed: Condvar::new(),
                stopped: AtomicBool::new(false),
            })
        })
    }

    // Also establish an aggregate deadline for otherwise standalone waits.
    pub(in crate::interpreter) fn check_wait(&self, offset: usize) -> Result<(), Error> {
        let group = self.group();
        group.check(&group.lock(), offset)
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
        Guard((self.id == 0).then_some(self))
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
        match self.agent_call(method, args, site) {
            // The host's own bounds on what agents can hold are errors a
            // script can catch, as the bounds of the Wasm pools are.
            Err(Error::Unsupported {
                opcode:
                    "agent worker limit"
                    | "agent inbox limit"
                    | "agent shared storage limit"
                    | "agent report limit"
                    | "agent buffer reservation",
                ..
            })
            // A script or a report over what an agent takes.
            | Err(Error::StringLimit) => Err(self.wasm_out_of_memory(site)),
            other => other,
        }
    }

    fn agent_call(&self, method: Method, args: &[R], site: Site<'_>) -> Result<R, Error> {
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
            Method::Broadcast => {
                let index = crate::numeric::to_int32(args[1].try_to_number()?);
                let payload = match (
                    self.wasm_module_clone(&args[0]),
                    self.wasm_memory_clone(&args[0]),
                ) {
                    (Some(module), _) => Payload::Module(module),
                    (None, Some((memory, cost))) => Payload::Memory(memory, cost),
                    // What the engine's structured clone refuses: a function,
                    // a symbol, and every other WebAssembly object (an instance, a
                    // table, a global, a tag, an exception, a memory that is
                    // not shared).
                    (None, None)
                        if matches!(&args[0], R::Symbol(_))
                            || matches!(&args[0], R::Object(o) if o.is_wasm() || o.is_callable()?) =>
                    {
                        return Err(self.throw_type_error("Value could not be cloned.", site));
                    }
                    (None, None) => Payload::encode(&args[0], offset)?,
                };
                group.broadcast(self.realm().agent.id, payload, index, offset)?;
            }
            Method::ReceiveBroadcast => {
                if !matches!(&args[0], R::Object(o) if o.is_callable()?) {
                    return Err(self.throw_error("Error", "Expected callback", site));
                }
                let (payload, index) = group.receive(self.realm().agent.id, offset)?;
                let value = payload.decode(self, offset)?;
                // Publish both values to a rooted, private argument pair.
                // The builtin frame then invokes the callback in this VM.
                let pair = self.realm().create_dense_array(2)?;
                pair.object()?.put("0".into(), value, true, true)?;
                pair.object()?
                    .put("1".into(), Word::from_i32(index).into(), true, true)?;
                return Ok(pair);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polling_backoff_is_bounded_and_resets_on_progress() {
        let spin = Spin::default();
        let mut obs = Observation {
            view: super::super::Value::UNDEFINED,
            index: 3,
            value: crate::buffers::Value::Number(42.),
        };
        for _ in 0..128 {
            assert_eq!(spin.observe(obs), None);
        }
        assert_eq!(spin.observe(obs), Some(Duration::from_micros(32)));
        for _ in 128..Spin::MAX_STREAK {
            spin.observe(obs);
        }
        for _ in 1..Spin::INTERVAL {
            assert_eq!(spin.observe(obs), None);
        }
        assert_eq!(spin.observe(obs), Some(Duration::from_micros(512)));
        obs.value = crate::buffers::Value::Number(43.);
        assert_eq!(spin.observe(obs), None);
        assert_eq!(spin.repeats.get(), 0);
        spin.observe(obs);
        obs.index += 1;
        assert_eq!(spin.observe(obs), None);
        assert_eq!(spin.repeats.get(), 0);
    }

    #[test]
    fn deadline_applies_to_blocked_calls_and_bytecode() {
        let mut agent = Agent::default();
        agent.group();
        let group = Arc::get_mut(agent.group.get_mut().unwrap()).unwrap();
        group.start -= DEADLINE;
        agent.ticks.set(u8::MAX);
        for result in [
            agent.group().sleep(0.0, 7),
            agent.group().receive(0, 7).map(|_| ()),
            agent.check_wait(7),
            agent.poll(7),
        ] {
            assert!(matches!(
                result,
                Err(Error::Unsupported {
                    offset: 7,
                    opcode: "agent deadline"
                })
            ));
        }
    }

    #[test]
    fn worker_jobs_run_on_the_worker_budget() {
        let source: Vec<_> = "Promise.resolve().then(()=>{for(let i=0;i<16;i++)$.agent.report(i)})"
            .encode_utf16()
            .collect();
        assert!(matches!(
            run_worker(Agent::default(), &source, "worker", 160),
            Err(Failure::Budget)
        ));
        assert!(run_worker(Agent::default(), &source, "worker", 50_000).is_ok());
    }

    #[test]
    fn inbox_overflow_does_not_publish_a_partial_broadcast() {
        let agent = Agent::default();
        let group = agent.group();
        let message = Payload::Scalar(Word::TRUE);
        {
            let mut state = group.lock();
            state.inboxes.push(Some(Inbox::new()));
            state.inboxes.push(Some(
                (0..MAX_MESSAGES).map(|_| (message.clone(), 1)).collect(),
            ));
        }
        assert!(matches!(
            group.broadcast(0, message, 2, 0),
            Err(Error::Unsupported {
                opcode: "agent inbox limit",
                ..
            })
        ));
        let state = group.lock();
        assert!(state.inboxes[1].as_ref().unwrap().is_empty());
    }

    #[test]
    fn unwinding_a_run_joins_every_receiver_and_releases_queues() {
        let main = Agent::default();
        let group = main.group();
        {
            let _guard = main.guard();
            let source = "$.agent.receiveBroadcast(()=>{})";
            for _ in 0..2 {
                group
                    .spawn(source.encode_utf16().collect(), "worker".into(), 0)
                    .unwrap();
            }
            group.lock().reports.push_back(Arc::from([1]));
        }
        let state = group.lock();
        assert_eq!(state.live, 0);
        assert!(state.threads.is_empty() && state.inboxes.is_empty() && state.reports.is_empty());
        assert!(matches!(
            state.failure,
            Some(Failure::Refused("agent cancelled"))
        ));
    }
}
