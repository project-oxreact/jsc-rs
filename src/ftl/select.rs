// SPDX-License-Identifier: BSD-3-Clause
//! Bounded, script-local version families. Compile only on a warm VM
//! opportunity. An arithmetic retry can change future specialization,
//! never the in-flight activation or its exit map.
use super::*;
use crate::compiler::Script;

pub(super) const MAX_PLANS: usize = 32;
const MAX_VERSIONS: usize = 4;
const MAX_ATTEMPTS: usize = 8;
pub(super) const MAX_BYTES: usize = 4 << 20;
const EXIT_LIMIT: usize = 8;

type Run = Result<NativeRun, NativeError>;
struct Variant {
    signature: Box<[Rep]>,
    result: Result<NativeFunction, NativeError>,
    streak: Option<(usize, usize)>,
    widened: bool,
}
#[derive(Default)]
pub(super) struct Versions {
    // Most recently used last. A failed version stays negative even
    // after its executable neighbors are evicted.
    cases: Vec<Variant>,
    attempts: usize,
    blocked: bool,
}
impl Versions {
    fn compiled(&self) -> Option<&NativeFunction> {
        self.cases.iter().rev().find_map(|v| v.result.as_ref().ok())
    }
    fn refusal(&self) -> Option<&NativeError> {
        self.cases.iter().find_map(|v| v.result.as_ref().err())
    }
    fn is_blocked(&self) -> bool {
        self.blocked
    }
    fn retire(&mut self, at: usize, stats: &mut Stats) {
        if let Ok(f) = self.cases.remove(at).result {
            stats.retired += 1;
            stats.resident_bytes -= f.code_size();
        }
    }

    pub(super) fn run(
        &mut self,
        args: &[RuntimeValue],
        stats: &mut Stats,
        compile: impl FnOnce(&[Rep], native::Specialization<'_>) -> Result<NativeFunction, NativeError>,
        execute: impl FnOnce(&NativeFunction) -> Run,
    ) -> Option<Run> {
        if self.blocked {
            return None;
        }
        let mut types = [Rep::Int32; b3::GPR_COUNT as usize];
        let signature = types.get_mut(..args.len())?;
        for (r, v) in signature.iter_mut().zip(args) {
            *r = match v.as_scalar() {
                Some(w) if w.is_boolean() => Rep::Boolean,
                Some(w) if w.is_double() => Rep::Double,
                Some(w) if w.is_int32() && w.is_well_formed() => Rep::Int32,
                // Only the machine guard sees a non-number. It cannot
                // coerce or commit, and this tag cannot evict a version.
                _ => return self.compiled().map(execute),
            };
        }
        let mut spec = native::Specialization {
            widen: None,
            observed: args,
            ..Default::default()
        };
        if let Some(pos) = self
            .cases
            .iter()
            .position(|v| v.signature.as_ref() == signature)
        {
            stats.cache_hits += 1;
            let v = &self.cases[pos];
            let f = v.result.as_ref().ok()?;
            if !f.accepts_range(args) {
                // The old image has not run. Retry once with ordinary
                // checked arithmetic for all subsequent ranges.
                stats.range_retries += 1;
                spec.observed = &[];
                self.retire(pos, stats);
            } else if let Some((node, n)) = v.streak
                && n >= EXIT_LIMIT
            {
                if v.widened || !f.widening_site(node) {
                    return None;
                }
                spec.widen = Some(node);
                spec.observed = &[];
                self.retire(pos, stats);
            } else {
                let variant = self.cases.remove(pos);
                self.cases.push(variant);
                return self.execute(execute);
            }
        }
        if self.attempts >= MAX_ATTEMPTS
            || stats.compiled + stats.refused + stats.inline_refusals >= MAX_PLANS
            || stats.code_bytes >= MAX_BYTES
        {
            stats.version_limit = stats.version_limit.saturating_add(1);
            return None;
        }
        self.attempts += 1;
        let compile_start = std::time::Instant::now();
        let result = compile(signature, spec).and_then(|f| {
            if f.code_size() > MAX_BYTES - stats.code_bytes {
                Err(NativeError::CodeSize)
            } else {
                Ok(f)
            }
        });
        stats.compile_nanos = stats
            .compile_nanos
            .saturating_add(u64::try_from(compile_start.elapsed().as_nanos()).unwrap_or(u64::MAX));
        match &result {
            Ok(f) => {
                if self.cases.iter().filter(|v| v.result.is_ok()).count() >= MAX_VERSIONS {
                    let oldest = self.cases.iter().position(|v| v.result.is_ok())?;
                    self.retire(oldest, stats);
                }
                stats.compiled += 1;
                stats.range_versions += usize::from(f.has_range_guard());
                stats.widened += usize::from(spec.widen.is_some());
                stats.code_bytes += f.code_size();
                stats.resident_bytes += f.code_size();
            }
            Err(e) => {
                stats.refused += 1;
                // These failures depend only on the immutable bytecode (or on a
                // zero-parameter function where no alternate signature exists).
                self.blocked = matches!(
                    e,
                    NativeError::Handlers
                        | NativeError::Eval
                        | NativeError::FunctionKind(_)
                        | NativeError::UnsupportedControl
                        | NativeError::Lowering(Error::Bytecode(..) | Error::Cfg(_))
                ) || (signature.is_empty()
                    && matches!(
                        e,
                        NativeError::Lowering(Error::Unsupported(..) | Error::Representation(_))
                    ));
            }
        }
        self.cases.push(Variant {
            signature: signature.into(),
            result,
            streak: None,
            widened: spec.widen.is_some(),
        });
        self.execute(execute)
    }
    fn execute(&mut self, run: impl FnOnce(&NativeFunction) -> Run) -> Option<Run> {
        let version = self.cases.last_mut()?;
        let result = run(version.result.as_ref().ok()?);
        match &result.as_ref().ok().map(|r| &r.completion) {
            Some(Completion::Exit(snapshot)) => {
                let node = snapshot.site().node;
                let count = version
                    .streak
                    .filter(|(id, _)| *id == node)
                    .map_or(1, |(_, n)| n + 1);
                version.streak = Some((node, count));
            }
            Some(Completion::Return(_)) => version.streak = None,
            _ => (),
        }
        Some(result)
    }
}

#[derive(Default)]
pub(super) struct Cache {
    entries: HashMap<usize, Versions>,
}
impl Cache {
    pub(super) fn compiled(&self, index: usize) -> Option<&NativeFunction> {
        self.entries.get(&index)?.compiled()
    }
    pub(super) fn refusal(&self, index: usize) -> Option<&NativeError> {
        self.entries.get(&index)?.refusal()
    }
    pub(super) fn is_blocked(&self, index: usize) -> bool {
        self.entries.get(&index).is_some_and(Versions::is_blocked)
    }
    pub(super) fn run(
        &mut self,
        script: &Script,
        index: usize,
        args: &[RuntimeValue],
        stats: &mut Stats,
        execute: impl FnOnce(&NativeFunction) -> Run,
    ) -> Option<Run> {
        if self.entries.len() >= MAX_PLANS && !self.entries.contains_key(&index) {
            return None;
        }
        self.entries.entry(index).or_default().run(
            args,
            stats,
            |sig, spec| native::compile_version(script, index, sig, &ACTIVE, spec),
            execute,
        )
    }
}
