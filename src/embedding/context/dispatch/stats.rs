// SPDX-License-Identifier: BSD-3-Clause
//! Worker-local measurements for JSCRS_HOST_STATS. Times for a suspended
//! request exclude the gap between yielding and enqueuing its answer.

use super::{Failure, OpaqueJSContext, Persistent, RuntimeValue};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(in crate::embedding) struct ScriptStats {
    pub(super) calls: usize,
    pub(super) arguments: usize,
    pub(super) direct: usize,
    pub(super) direct_lookup: Duration,
    pub(super) direct_convert: Duration,
    pub(super) queue: Duration,
    pub(super) imports: Duration,
    pub(super) execution: Duration,
    pub(super) completion: Duration,
    pub(super) reserve: Duration,
    pub(super) steps: usize,
    pub(super) queued: Duration,
    pub(super) begins: usize,
    pub(super) startup: Duration,
    pub(super) resumes: usize,
    pub(super) resume: Duration,
    pub(super) throws: usize,
    pub(super) failures: usize,
    pub(super) yields: usize,
    pub(super) handles: Conversions,
    operations: usize,
    operation_queue: Duration,
}

#[derive(Default)]
pub(super) struct Conversions {
    pub(super) rooted: usize,
    pub(super) primitives: usize,
    promoted: usize,
    pub(super) exports: usize,
    cells: usize,
    export: Duration,
}

impl Conversions {
    // Count successful operand resolutions at the script boundary. A
    // promotion may recursively import other cells as part of the same graph.
    pub(super) fn import(
        &mut self,
        ctx: &OpaqueJSContext,
        session: &mut Persistent,
        id: usize,
        profile: bool,
    ) -> Result<RuntimeValue, Failure> {
        let rooted = profile && session.handles.roots.contains_key(&id);
        let value = ctx.import(session, id)?;
        if profile {
            if rooted {
                self.rooted += 1;
            } else if matches!(value, RuntimeValue::Object(_) | RuntimeValue::Symbol(_)) {
                self.promoted += 1;
            } else {
                self.primitives += 1;
            }
        }
        Ok(value)
    }

    pub(super) fn export(
        &mut self,
        ctx: &OpaqueJSContext,
        session: &mut Persistent,
        value: RuntimeValue,
        profile: bool,
    ) -> Result<usize, Failure> {
        let start = profile.then(Instant::now);
        let cell = matches!(value, RuntimeValue::Object(_) | RuntimeValue::Symbol(_));
        let id = ctx.export(session, value)?;
        if let Some(start) = start {
            self.export += start.elapsed();
            self.exports += 1;
            self.cells += usize::from(cell);
        }
        Ok(id)
    }
}

impl ScriptStats {
    pub(in crate::embedding) fn operation(&mut self, queued: Instant) {
        self.operations += 1;
        self.operation_queue += queued.elapsed();
    }

    pub(in crate::embedding) fn report(&self) {
        eprintln!(
            "jsc-rs calls={} arguments={} queue_ns={} import_ns={} execution_ns={} completion_ns={}",
            self.calls,
            self.arguments,
            self.queue.as_nanos(),
            self.imports.as_nanos(),
            self.execution.as_nanos(),
            self.completion.as_nanos()
        );
        eprintln!(
            "jsc-rs steps={} reserve_ns={} step_queue_ns={} begins={} begin_ns={} operations={} operation_queue_ns={}",
            self.steps,
            self.reserve.as_nanos(),
            self.queued.as_nanos(),
            self.begins,
            self.startup.as_nanos(),
            self.operations,
            self.operation_queue.as_nanos()
        );
        eprintln!(
            "jsc-rs direct={} fallback={} yields={} resumes={} resume_ns={} throws={} failures={}",
            self.direct,
            self.calls - self.direct,
            self.yields,
            self.resumes,
            self.resume.as_nanos(),
            self.throws,
            self.failures
        );
        eprintln!(
            "jsc-rs direct_lookup_ns={} direct_convert_ns={}",
            self.direct_lookup.as_nanos(),
            self.direct_convert.as_nanos()
        );
        let h = &self.handles;
        eprintln!(
            "jsc-rs root_hits={} primitive_imports={} promoted={} exports={} cell_exports={} export_ns={}",
            h.rooted,
            h.primitives,
            h.promoted,
            h.exports,
            h.cells,
            h.export.as_nanos()
        );
    }
}
