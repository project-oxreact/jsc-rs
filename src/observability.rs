// SPDX-License-Identifier: BSD-3-Clause
//! Opt-in debugger, inspector, stack-location, GC, job, and offline
//! observability event recorder.
//!
//! All hot-path hooks check a single thread-local bitmask (`u8`) and return
//! immediately when no [`ObservabilityScope`] is active, adding zero allocation
//! or formatting overhead to default execution.

use crate::heap::{CollectionScope, Telemetry};
use core::fmt::Write as _;
use core::marker::PhantomData;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const MASK_DEBUGGER: u8 = 1 << 0;
const MASK_EXCEPTIONS: u8 = 1 << 1;
const MASK_GC: u8 = 1 << 2;
const MASK_JOBS: u8 = 1 << 3;

/// Debug hook kind matching WebKit `JSC::DebugHookType` (`Interpreter.h`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum DebugHook {
    WillExecuteProgram = 0,
    DidExecuteProgram = 1,
    DidEnterCallFrame = 2,
    DidReachDebuggerStatement = 3,
    WillLeaveCallFrame = 4,
    WillExecuteStatement = 5,
    WillExecuteExpression = 6,
    WillAwait = 7,
    DidAwait = 8,
}

impl DebugHook {
    /// Decodes a bytecode `DebugHookType` immediate (`0..=8`).
    #[must_use]
    pub const fn from_raw(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::WillExecuteProgram),
            1 => Some(Self::DidExecuteProgram),
            2 => Some(Self::DidEnterCallFrame),
            3 => Some(Self::DidReachDebuggerStatement),
            4 => Some(Self::WillLeaveCallFrame),
            5 => Some(Self::WillExecuteStatement),
            6 => Some(Self::WillExecuteExpression),
            7 => Some(Self::WillAwait),
            8 => Some(Self::DidAwait),
            _ => None,
        }
    }

    /// Stable WebKit hook name for offline JSONL attribution.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::WillExecuteProgram => "WillExecuteProgram",
            Self::DidExecuteProgram => "DidExecuteProgram",
            Self::DidEnterCallFrame => "DidEnterCallFrame",
            Self::DidReachDebuggerStatement => "DidReachDebuggerStatement",
            Self::WillLeaveCallFrame => "WillLeaveCallFrame",
            Self::WillExecuteStatement => "WillExecuteStatement",
            Self::WillExecuteExpression => "WillExecuteExpression",
            Self::WillAwait => "WillAwait",
            Self::DidAwait => "DidAwait",
        }
    }
}

/// Source location resolved from active bytecode frames.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StackLocation {
    pub source_url: String,
    pub line: usize,
    pub column: usize,
    pub function: String,
}

/// Structured offline observability event emitted during an active scope.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Debugger {
        hook: DebugHook,
        depth: usize,
        location: Option<StackLocation>,
    },
    Exception {
        caught: bool,
        depth: usize,
        description: String,
        location: Option<StackLocation>,
    },
    Gc {
        scope: CollectionScope,
        pause_ns: u64,
        live_cells: usize,
        live_bytes: usize,
        freed_cells: usize,
        freed_bytes: usize,
        weaks_cleared: usize,
        weak_refs_cleared: usize,
        ephemeron_marks: usize,
    },
    Job {
        kind: &'static str,
        queue_depth: usize,
    },
}

/// Categories and retention bound for an [`ObservabilityScope`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ObservabilityConfig {
    pub debugger: bool,
    pub exceptions: bool,
    pub gc: bool,
    pub jobs: bool,
    pub max_events: usize,
}

impl Default for ObservabilityConfig {
    fn default() -> Self {
        Self {
            debugger: true,
            exceptions: true,
            gc: true,
            jobs: true,
            max_events: 4_096,
        }
    }
}

impl ObservabilityConfig {
    const fn mask(self) -> u8 {
        let mut mask = 0;
        if self.debugger {
            mask |= MASK_DEBUGGER;
        }
        if self.exceptions {
            mask |= MASK_EXCEPTIONS;
        }
        if self.gc {
            mask |= MASK_GC;
        }
        if self.jobs {
            mask |= MASK_JOBS;
        }
        mask
    }
}

/// Captured bounded event stream and counters returned when a scope ends.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ObservabilityReport {
    pub events: Vec<Event>,
    pub dropped_events: u64,
    pub debugger_hits: u64,
    pub exception_events: u64,
    pub gc_events: u64,
    pub job_events: u64,
}

impl ObservabilityReport {
    /// Renders events (plus an optional trailing GC telemetry summary) as
    /// newline-delimited JSON (JSONL) suitable for offline tooling.
    #[must_use]
    pub fn to_jsonl(&self, gc_telemetry: Option<&Telemetry>) -> String {
        let mut out = String::new();
        for event in &self.events {
            write_event_json(&mut out, event);
            out.push('\n');
        }
        let _ = write!(
            out,
            "{{\"kind\":\"summary\",\"recorded_events\":{},\"dropped_events\":{},\"debugger_hits\":{},\"exception_events\":{},\"gc_events\":{},\"job_events\":{}",
            self.events.len(),
            self.dropped_events,
            self.debugger_hits,
            self.exception_events,
            self.gc_events,
            self.job_events,
        );
        if let Some(t) = gc_telemetry {
            let _ = write!(
                out,
                ",\"gc_telemetry\":{{\"collections\":{},\"eden\":{},\"full\":{},\"pause_samples\":{},\"live_cells\":{},\"roots\":{},\"live_bytes\":{},\"peak_live_bytes\":{},\"allocated_bytes\":{},\"freed_bytes\":{},\"weaks_cleared\":{},\"weak_refs_cleared\":{},\"ephemeron_marks\":{},\"stale_edges\":{},\"pause_total_ns\":{},\"pause_p50_ns\":{},\"pause_p95_ns\":{},\"pause_p99_ns\":{},\"pause_max_ns\":{}}}",
                t.total_collections(),
                t.eden_collections,
                t.full_collections,
                t.pauses.count,
                t.live_cells,
                t.root_count,
                t.live_bytes,
                t.peak_live_bytes,
                t.total_allocated_bytes,
                t.total_freed_bytes,
                t.total_weaks_cleared,
                t.total_weak_refs_cleared,
                t.total_ephemeron_marks,
                t.total_stale_edges,
                t.pauses.total_ns,
                t.pauses.percentile_upper_ns(50.0),
                t.pauses.percentile_upper_ns(95.0),
                t.pauses.percentile_upper_ns(99.0),
                t.pauses.max_ns,
            );
        }
        out.push_str("}\n");
        out
    }
}

struct Sink {
    max_events: usize,
    report: ObservabilityReport,
}

impl Sink {
    fn new(max_events: usize) -> Self {
        Self {
            max_events,
            report: ObservabilityReport::default(),
        }
    }

    fn push(&mut self, event: Event) {
        match &event {
            Event::Debugger { .. } => {
                self.report.debugger_hits = self.report.debugger_hits.saturating_add(1);
            }
            Event::Exception { .. } => {
                self.report.exception_events = self.report.exception_events.saturating_add(1);
            }
            Event::Gc { .. } => {
                self.report.gc_events = self.report.gc_events.saturating_add(1);
            }
            Event::Job { .. } => {
                self.report.job_events = self.report.job_events.saturating_add(1);
            }
        }
        if self.report.events.len() < self.max_events {
            self.report.events.push(event);
        } else {
            self.report.dropped_events = self.report.dropped_events.saturating_add(1);
        }
    }
}

thread_local! {
    static ACTIVE_MASK: Cell<u8> = const { Cell::new(0) };
    static ACTIVE_SINK: RefCell<Option<Sink>> = const { RefCell::new(None) };
}

#[inline]
pub(crate) fn is_debugger_enabled() -> bool {
    ACTIVE_MASK
        .try_with(|m| (m.get() & MASK_DEBUGGER) != 0)
        .unwrap_or(false)
}

#[inline]
pub(crate) fn is_exceptions_enabled() -> bool {
    ACTIVE_MASK
        .try_with(|m| (m.get() & MASK_EXCEPTIONS) != 0)
        .unwrap_or(false)
}

#[inline]
pub(crate) fn is_gc_enabled() -> bool {
    ACTIVE_MASK
        .try_with(|m| (m.get() & MASK_GC) != 0)
        .unwrap_or(false)
}

#[inline]
pub(crate) fn is_jobs_enabled() -> bool {
    ACTIVE_MASK
        .try_with(|m| (m.get() & MASK_JOBS) != 0)
        .unwrap_or(false)
}

pub(crate) fn emit(event: Event) {
    let _ = ACTIVE_SINK.try_with(|sink| {
        if let Ok(mut slot) = sink.try_borrow_mut()
            && let Some(active) = slot.as_mut()
        {
            active.push(event);
        }
    });
}

/// Opt-in RAII scope capturing debugger, exception, GC, and job events on the
/// current thread. Nestable and unwind-safe.
pub struct ObservabilityScope {
    prev_mask: u8,
    prev_sink: Option<Sink>,
    finished: bool,
    _local: PhantomData<Rc<()>>,
}

impl ObservabilityScope {
    /// Enters an observability capture scope on the current thread.
    #[must_use]
    pub fn enter(config: ObservabilityConfig) -> Self {
        let prev_mask = ACTIVE_MASK.with(|m| m.replace(config.mask()));
        let prev_sink = ACTIVE_SINK.with(|sink| {
            sink.try_borrow_mut()
                .ok()
                .and_then(|mut slot| slot.replace(Sink::new(config.max_events)))
        });
        Self {
            prev_mask,
            prev_sink,
            finished: false,
            _local: PhantomData,
        }
    }

    /// Exits the scope, restores any enclosing scope, and returns the report.
    #[must_use]
    pub fn finish(mut self) -> ObservabilityReport {
        self.finished = true;
        ACTIVE_MASK.with(|m| m.set(self.prev_mask));
        ACTIVE_SINK
            .with(|sink| {
                sink.try_borrow_mut()
                    .ok()
                    .and_then(|mut slot| std::mem::replace(&mut *slot, self.prev_sink.take()))
            })
            .map_or_else(ObservabilityReport::default, |s| s.report)
    }
}

impl Drop for ObservabilityScope {
    fn drop(&mut self) {
        if !self.finished {
            let _ = ACTIVE_MASK.try_with(|m| m.set(self.prev_mask));
            let _ = ACTIVE_SINK.try_with(|sink| {
                if let Ok(mut slot) = sink.try_borrow_mut() {
                    *slot = self.prev_sink.take();
                }
            });
        }
    }
}

fn push_json_str(out: &mut String, text: &str) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn push_location_json(out: &mut String, location: Option<&StackLocation>) {
    match location {
        Some(loc) => {
            out.push_str("{\"source_url\":");
            push_json_str(out, &loc.source_url);
            let _ = write!(
                out,
                ",\"line\":{},\"column\":{},\"function\":",
                loc.line, loc.column
            );
            push_json_str(out, &loc.function);
            out.push('}');
        }
        None => out.push_str("null"),
    }
}

fn write_event_json(out: &mut String, event: &Event) {
    match event {
        Event::Debugger {
            hook,
            depth,
            location,
        } => {
            let _ = write!(
                out,
                "{{\"kind\":\"debugger\",\"hook\":\"{}\",\"depth\":{},\"location\":",
                hook.as_str(),
                depth
            );
            push_location_json(out, location.as_ref());
            out.push('}');
        }
        Event::Exception {
            caught,
            depth,
            description,
            location,
        } => {
            let _ = write!(
                out,
                "{{\"kind\":\"exception\",\"caught\":{},\"depth\":{},\"description\":",
                caught, depth
            );
            push_json_str(out, description);
            out.push_str(",\"location\":");
            push_location_json(out, location.as_ref());
            out.push('}');
        }
        Event::Gc {
            scope,
            pause_ns,
            live_cells,
            live_bytes,
            freed_cells,
            freed_bytes,
            weaks_cleared,
            weak_refs_cleared,
            ephemeron_marks,
        } => {
            let scope_name = match scope {
                CollectionScope::Eden => "eden",
                CollectionScope::Full => "full",
            };
            let _ = write!(
                out,
                "{{\"kind\":\"gc\",\"scope\":\"{scope_name}\",\"pause_ns\":{pause_ns},\"live_cells\":{live_cells},\"live_bytes\":{live_bytes},\"freed_cells\":{freed_cells},\"freed_bytes\":{freed_bytes},\"weaks_cleared\":{weaks_cleared},\"weak_refs_cleared\":{weak_refs_cleared},\"ephemeron_marks\":{ephemeron_marks}}}"
            );
        }
        Event::Job { kind, queue_depth } => {
            let _ = write!(
                out,
                "{{\"kind\":\"job\",\"job_kind\":\"{kind}\",\"queue_depth\":{queue_depth}}}"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn observability_scope_nests_bounds_events_and_restores_on_unwind() {
        assert!(!is_debugger_enabled());
        assert!(!is_exceptions_enabled());
        assert!(!is_gc_enabled());
        assert!(!is_jobs_enabled());

        let outer = ObservabilityScope::enter(ObservabilityConfig {
            max_events: 2,
            ..ObservabilityConfig::default()
        });
        assert!(is_debugger_enabled());
        emit(Event::Job {
            kind: "reaction",
            queue_depth: 1,
        });

        let inner = ObservabilityScope::enter(ObservabilityConfig {
            debugger: true,
            exceptions: false,
            gc: false,
            jobs: false,
            max_events: 4,
        });
        assert!(is_debugger_enabled());
        assert!(!is_gc_enabled());
        emit(Event::Debugger {
            hook: DebugHook::DidReachDebuggerStatement,
            depth: 1,
            location: Some(StackLocation {
                source_url: "test.js".into(),
                line: 2,
                column: 5,
                function: "f".into(),
            }),
        });
        let inner_report = inner.finish();
        assert_eq!(inner_report.debugger_hits, 1);
        assert_eq!(inner_report.events.len(), 1);
        assert!(is_gc_enabled());

        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = ObservabilityScope::enter(ObservabilityConfig::default());
            panic!("unwind");
        }));
        assert!(unwound.is_err());
        assert!(is_debugger_enabled());

        emit(Event::Job {
            kind: "callback",
            queue_depth: 0,
        });
        emit(Event::Job {
            kind: "dropped",
            queue_depth: 0,
        });
        let report = outer.finish();
        assert!(!is_debugger_enabled());
        assert_eq!(report.job_events, 3);
        assert_eq!(report.events.len(), 2);
        assert_eq!(report.dropped_events, 1);
        let jsonl = report.to_jsonl(None);
        assert!(jsonl.contains("\"kind\":\"summary\""));
        assert!(jsonl.contains("\"dropped_events\":1"));
    }
}
