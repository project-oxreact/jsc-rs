// SPDX-License-Identifier: BSD-3-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).

//! Opt-in Linux x86-64 Baseline execution tier over validated [`Script`] blocks.
//!
//! Default script execution (`Script::execute*`) remains purely interpreted.
//! Callers opt into Baseline compilation and execution via [`BaselineTier`] or
//! [`execute_script_with_baseline`], which consume [`Script::baseline_candidates`],
//! compile supported hot numeric blocks to strict-W^X x86-64 code, enter at
//! function entry (`pc == 0`) or hot-loop OSR (`op_loop_hint`), and fall back
//! to the interpreter when compilation is refused or a guard fails.

use super::VirtualRegister;
use super::function::{
    CompileError, CompiledBaselineBlock, EntryKind, ExecError, NativeExecution, PropertyAccessKind,
    ScopeAccessKind, SlowExitReason, compile_baseline_candidate,
};
use crate::compiler::Script;
use crate::inline_cache::{AccessKind, PropertyInlineCache};
use crate::interpreter::{self, BaselineHook, Realm, RuntimeValue, ScopeAccess, ScopeIdentity};
use crate::objects::{ArrayReadOutcome, ArrayWritePlan};
use crate::property::{MAX_ARRAY_INDEX, PropertyKey, parse_array_index};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

/// Execution and compilation counters recorded by an opt-in [`BaselineTier`] run.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct BaselineStats {
    pub compiled_blocks: usize,
    pub refused_blocks: usize,
    pub native_entries: usize,
    pub native_osr_entries: usize,
    pub native_call_handoffs: usize,
    pub native_call_resumes: usize,
    pub native_property_handoffs: usize,
    pub native_property_resumes: usize,
    pub property_cache_hits: usize,
    pub property_cache_misses: usize,
    pub property_cache_invalidations: usize,
    pub array_index_hits: usize,
    pub array_index_misses: usize,
    pub array_index_invalidations: usize,
    pub native_scope_handoffs: usize,
    pub native_scope_resumes: usize,
    pub scope_cache_hits: usize,
    pub scope_cache_misses: usize,
    pub scope_cache_invalidations: usize,
    pub native_returns: usize,
    pub slow_exits: usize,
    pub native_slow_resumes: usize,
    pub abrupt_completions: usize,
    pub budget_exits: usize,
    pub last_slow_exit: Option<(Option<usize>, usize, SlowExitReason)>,
}

/// Completion value and tiering statistics from [`execute_script_with_baseline`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BaselineRunResult {
    pub value: RuntimeValue,
    pub stats: BaselineStats,
}

const SCOPE_CACHE_CAPACITY: usize = 4;
const SMALL_INDEX_KEY_CACHE_LEN: usize = 1024;

#[derive(Clone, Copy, Debug)]
struct ScopeCase {
    parent: ScopeIdentity,
    owner: ScopeIdentity,
    slot_index: usize,
}

#[derive(Default, Debug)]
struct ScopeInlineCache {
    cases: Vec<ScopeCase>,
    megamorphic: bool,
}

#[derive(Default, Clone, Copy, Debug)]
struct ArrayAccessProfile {
    hits: usize,
    invalidated: bool,
}

/// Opt-in Baseline compiler/executor session bound to one validated [`Script`].
pub struct BaselineTier<'a> {
    script: &'a Script,
    cache: HashMap<Option<usize>, Result<CompiledBaselineBlock, CompileError>>,
    property_caches: HashMap<(Option<usize>, usize), PropertyInlineCache>,
    array_profiles: HashMap<(Option<usize>, usize), ArrayAccessProfile>,
    scope_caches: HashMap<(Option<usize>, usize), ScopeInlineCache>,
    small_index_keys: Vec<Option<Arc<[u16]>>>,
    stats: BaselineStats,
}

impl<'a> BaselineTier<'a> {
    /// Create a new opt-in Baseline session for `script` with an empty code cache.
    #[must_use]
    pub fn new(script: &'a Script) -> Self {
        Self {
            script,
            cache: HashMap::new(),
            property_caches: HashMap::new(),
            array_profiles: HashMap::new(),
            scope_caches: HashMap::new(),
            small_index_keys: vec![None; SMALL_INDEX_KEY_CACHE_LEN],
            stats: BaselineStats::default(),
        }
    }

    fn small_index_key(&mut self, index: usize) -> Arc<[u16]> {
        if let Some(cached) = &self.small_index_keys[index] {
            return Arc::clone(cached);
        }
        let encoded: Arc<[u16]> = index.to_string().encode_utf16().collect();
        self.small_index_keys[index] = Some(Arc::clone(&encoded));
        encoded
    }

    /// Inspect [`Script::baseline_candidates`] and compile any hot candidate block
    /// not yet cached, returning the number of newly compiled native blocks.
    pub fn compile_hot_candidates(&mut self) -> usize {
        let mut newly_compiled = 0usize;
        for candidate in self.script.baseline_candidates() {
            let id = candidate.function_index();
            if self.cache.contains_key(&id) {
                continue;
            }
            match compile_baseline_candidate(candidate) {
                Ok(compiled) => {
                    self.stats.compiled_blocks += 1;
                    newly_compiled += 1;
                    self.cache.insert(id, Ok(compiled));
                }
                Err(err) => {
                    self.stats.refused_blocks += 1;
                    self.cache.insert(id, Err(err));
                }
            }
        }
        newly_compiled
    }

    /// Look up the compiled native block for `function_index` (`None` = script entry).
    #[must_use]
    pub fn compiled_block(&self, function_index: Option<usize>) -> Option<&CompiledBaselineBlock> {
        self.cache
            .get(&function_index)
            .and_then(|r| r.as_ref().ok())
    }

    /// Look up why `function_index` was refused compilation, if it was attempted and refused.
    #[must_use]
    pub fn refusal(&self, function_index: Option<usize>) -> Option<&CompileError> {
        self.cache
            .get(&function_index)
            .and_then(|r| r.as_ref().err())
    }

    /// Accumulated compilation and native execution statistics for this session.
    #[must_use]
    pub const fn stats(&self) -> &BaselineStats {
        &self.stats
    }

    /// Execute `script` with opt-in Baseline promotion and interpreter fallback.
    pub fn execute_value(&mut self, budget: usize) -> Result<RuntimeValue, interpreter::Error> {
        self.execute_value_with_output(budget, |_| {})
    }

    /// Execute `script` with opt-in Baseline promotion, capturing `print(...)` output.
    pub fn execute_value_with_output(
        &mut self,
        budget: usize,
        mut print: impl FnMut(&[RuntimeValue]),
    ) -> Result<RuntimeValue, interpreter::Error> {
        self.execute_value_with_output_result(budget, |args| {
            print(args);
            Ok(())
        })
    }

    /// Execute `script` with opt-in Baseline promotion and a fallible `print(...)` sink.
    pub fn execute_value_with_output_result(
        &mut self,
        budget: usize,
        print: impl FnMut(&[RuntimeValue]) -> Result<(), interpreter::Error>,
    ) -> Result<RuntimeValue, interpreter::Error> {
        self.script.run_with_baseline(budget, print, self)
    }
}

impl BaselineHook for BaselineTier<'_> {
    fn try_execute(
        &mut self,
        block_id: Option<usize>,
        entry: EntryKind,
        locals: &mut [RuntimeValue],
        arguments: &[RuntimeValue],
        budget: usize,
    ) -> Option<Result<NativeExecution, ExecError>> {
        if !self.cache.contains_key(&block_id) {
            self.compile_hot_candidates();
        }
        let compiled = self.cache.get(&block_id)?.as_ref().ok()?;
        match entry {
            EntryKind::FunctionEntry => self.stats.native_entries += 1,
            EntryKind::OsrLoop(offset) => {
                if !compiled.has_osr_offset(offset) {
                    return None;
                }
                self.stats.native_osr_entries += 1;
            }
            EntryKind::CallResume(resume_pc) => {
                if !compiled.has_call_resume_offset(resume_pc) {
                    return None;
                }
                self.stats.native_call_resumes += 1;
            }
            EntryKind::PropertyResume(resume_pc) => {
                if !compiled.has_property_resume_offset(resume_pc) {
                    return None;
                }
                self.stats.native_property_resumes += 1;
            }
            EntryKind::ScopeResume(resume_pc) => {
                if !compiled.has_scope_resume_offset(resume_pc) {
                    return None;
                }
                self.stats.native_scope_resumes += 1;
            }
            EntryKind::SlowResume(resume_pc) => {
                if !compiled.has_slow_resume_offset(resume_pc) {
                    return None;
                }
                self.stats.native_slow_resumes += 1;
            }
        }
        let result = compiled.execute_activation_frame(entry, locals, arguments, budget);
        match &result {
            Ok(NativeExecution::Return { .. }) => self.stats.native_returns += 1,
            Ok(NativeExecution::CallHandoff { .. }) => self.stats.native_call_handoffs += 1,
            Ok(NativeExecution::PropertyHandoff { .. }) => {
                self.stats.native_property_handoffs += 1;
            }
            Ok(NativeExecution::ScopeHandoff { .. }) => {
                self.stats.native_scope_handoffs += 1;
            }
            Ok(NativeExecution::SlowExit { pc, reason, .. }) => {
                self.stats.slow_exits += 1;
                self.stats.last_slow_exit = Some((block_id, *pc, *reason));
            }
            Ok(NativeExecution::BudgetExceeded { .. }) => self.stats.budget_exits += 1,
            Err(_) => {}
        }
        Some(result)
    }

    fn try_property_fast_path(
        &mut self,
        block_id: Option<usize>,
        pc: usize,
        locals: &mut [RuntimeValue],
        arguments: &[RuntimeValue],
        constants: &[RuntimeValue],
        realm: &Rc<Realm>,
    ) -> Result<bool, interpreter::Error> {
        let Some(compiled) = self.cache.get(&block_id).and_then(|r| r.as_ref().ok()) else {
            return Ok(false);
        };
        let Some(&site) = compiled.property_site(pc) else {
            return Ok(false);
        };
        if site.kind == PropertyAccessKind::ToPropertyKey {
            let Some(dst) = site.dst_local else {
                return Ok(false);
            };
            let Some(value) = read_vreg(site.base, locals, arguments, constants) else {
                return Ok(false);
            };
            let converted = match value {
                RuntimeValue::Symbol(_) | RuntimeValue::String(_) => value.clone(),
                RuntimeValue::Scalar(word)
                    if word
                        .as_i32()
                        .is_some_and(|n| (0..SMALL_INDEX_KEY_CACHE_LEN as i32).contains(&n)) =>
                {
                    let idx = word.as_i32().unwrap_or(0) as usize;
                    RuntimeValue::String(self.small_index_key(idx))
                }
                _ if value.is_string_like() || value.as_scalar().is_some() || value.is_bigint() => {
                    value.to_js_string()
                }
                _ => return Ok(false),
            };
            if let Some(slot) = locals.get_mut(dst as usize) {
                *slot = converted;
                return Ok(true);
            }
            return Ok(false);
        }
        if site.direct {
            if site.kind == PropertyAccessKind::PutByValDirect
                && site
                    .key_vreg
                    .and_then(|vreg| read_vreg(vreg, locals, arguments, constants))
                    .and_then(extract_array_index)
                    .is_some()
            {
                self.stats.array_index_misses += 1;
            } else {
                self.stats.property_cache_misses += 1;
            }
            return Ok(false);
        }

        let Some(base) = read_vreg(site.base, locals, arguments, constants) else {
            return Ok(false);
        };

        // Guarded indexed array element fast path for `op_get_by_val` and `op_put_by_val`.
        if matches!(
            site.kind,
            PropertyAccessKind::GetByVal | PropertyAccessKind::PutByVal
        ) && let Some(key_val) = site
            .key_vreg
            .and_then(|vreg| read_vreg(vreg, locals, arguments, constants))
        {
            if let Some(index) = extract_array_index(key_val) {
                let profile = self.array_profiles.entry((block_id, pc)).or_default();
                if profile.invalidated {
                    self.stats.array_index_misses += 1;
                    return Ok(false);
                }
                match site.kind {
                    PropertyAccessKind::GetByVal => {
                        match realm.try_cached_array_get(base, index)? {
                            ArrayReadOutcome::Hit(raw) => {
                                let Some(dst) = site.dst_local else {
                                    self.stats.array_index_misses += 1;
                                    return Ok(false);
                                };
                                let value = realm.load_cached_value(raw)?;
                                if let Some(slot) = locals.get_mut(dst as usize) {
                                    *slot = value;
                                    profile.hits += 1;
                                    self.stats.array_index_hits += 1;
                                    return Ok(true);
                                }
                                self.stats.array_index_misses += 1;
                                return Ok(false);
                            }
                            ArrayReadOutcome::Hole => {
                                self.stats.array_index_misses += 1;
                                return Ok(false);
                            }
                            ArrayReadOutcome::NotArray => {
                                if profile.hits > 0 {
                                    profile.invalidated = true;
                                    self.stats.array_index_invalidations += 1;
                                }
                                self.stats.array_index_misses += 1;
                                return Ok(false);
                            }
                            ArrayReadOutcome::Invalidated => {
                                profile.invalidated = true;
                                self.stats.array_index_invalidations += 1;
                                self.stats.array_index_misses += 1;
                                return Ok(false);
                            }
                        }
                    }
                    PropertyAccessKind::PutByVal => {
                        let Some(value_vreg) = site.value_vreg else {
                            self.stats.array_index_misses += 1;
                            return Ok(false);
                        };
                        let Some(value) =
                            read_vreg(value_vreg, locals, arguments, constants).cloned()
                        else {
                            self.stats.array_index_misses += 1;
                            return Ok(false);
                        };
                        match realm.try_cached_array_put(base, index, value)? {
                            ArrayWritePlan::OverwriteWritable | ArrayWritePlan::AppendOrFill => {
                                profile.hits += 1;
                                self.stats.array_index_hits += 1;
                                return Ok(true);
                            }
                            ArrayWritePlan::Miss => {
                                self.stats.array_index_misses += 1;
                                return Ok(false);
                            }
                            ArrayWritePlan::NotArray => {
                                if profile.hits > 0 {
                                    profile.invalidated = true;
                                    self.stats.array_index_invalidations += 1;
                                }
                                self.stats.array_index_misses += 1;
                                return Ok(false);
                            }
                            ArrayWritePlan::Invalidated => {
                                profile.invalidated = true;
                                self.stats.array_index_invalidations += 1;
                                self.stats.array_index_misses += 1;
                                return Ok(false);
                            }
                        }
                    }
                    _ => unreachable!(),
                }
            }
            if site.kind == PropertyAccessKind::GetByVal
                && key_val.as_utf16().is_some_and(is_length_units)
                && let Some(len_val) = realm.try_cached_array_length(base)?
            {
                if let Some(dst) = site.dst_local
                    && let Some(slot) = locals.get_mut(dst as usize)
                {
                    *slot = len_val;
                    self.stats.property_cache_hits += 1;
                    return Ok(true);
                }
                return Ok(false);
            }
        }

        let Some(key_const_idx) = site.key_const_index else {
            self.stats.property_cache_misses += 1;
            return Ok(false);
        };
        let Some(key_units) = constants
            .get(key_const_idx as usize)
            .and_then(RuntimeValue::as_utf16)
        else {
            self.stats.property_cache_misses += 1;
            return Ok(false);
        };

        // Guarded `arr.length` fast path for `op_get_by_id` on ordinary arrays.
        if site.kind == PropertyAccessKind::GetById
            && is_length_units(key_units)
            && let Some(len_val) = realm.try_cached_array_length(base)?
        {
            if let Some(dst) = site.dst_local
                && let Some(slot) = locals.get_mut(dst as usize)
            {
                *slot = len_val;
                self.stats.property_cache_hits += 1;
                return Ok(true);
            }
            return Ok(false);
        }

        let access_kind = match site.kind {
            PropertyAccessKind::GetById | PropertyAccessKind::GetByVal => AccessKind::Get,
            PropertyAccessKind::PutById | PropertyAccessKind::PutByVal => AccessKind::Put,
            PropertyAccessKind::PutByValDirect
            | PropertyAccessKind::InByVal
            | PropertyAccessKind::ToPropertyKey => {
                self.stats.property_cache_misses += 1;
                return Ok(false);
            }
        };

        let cache = self
            .property_caches
            .entry((block_id, pc))
            .or_insert_with(|| {
                PropertyInlineCache::new(access_kind, PropertyKey::string(key_units))
            });

        match access_kind {
            AccessKind::Get => {
                let (hit, invalidated) = realm.try_cached_get(base, cache)?;
                if invalidated {
                    self.stats.property_cache_invalidations += 1;
                }
                if let Some(value) = hit {
                    let Some(dst) = site.dst_local else {
                        return Ok(false);
                    };
                    if let Some(slot) = locals.get_mut(dst as usize) {
                        *slot = value;
                        self.stats.property_cache_hits += 1;
                        return Ok(true);
                    }
                }
                self.stats.property_cache_misses += 1;
                Ok(false)
            }
            AccessKind::Put => {
                let Some(value_vreg) = site.value_vreg else {
                    return Ok(false);
                };
                let Some(value) = read_vreg(value_vreg, locals, arguments, constants).cloned()
                else {
                    return Ok(false);
                };
                let (wrote, invalidated) = realm.try_cached_put(base, value, cache)?;
                if invalidated {
                    self.stats.property_cache_invalidations += 1;
                }
                if wrote {
                    self.stats.property_cache_hits += 1;
                    Ok(true)
                } else {
                    self.stats.property_cache_misses += 1;
                    Ok(false)
                }
            }
            AccessKind::In => unreachable!(),
        }
    }

    fn try_scope_fast_path(
        &mut self,
        block_id: Option<usize>,
        pc: usize,
        scope: &mut dyn ScopeAccess,
    ) -> bool {
        let Some(compiled) = self.cache.get(&block_id).and_then(|r| r.as_ref().ok()) else {
            return false;
        };
        let Some(&site) = compiled.scope_site(pc) else {
            return false;
        };
        if !matches!(
            site.kind,
            ScopeAccessKind::GetFromScope | ScopeAccessKind::PutToScope
        ) || site.hops == 0
        {
            self.stats.scope_cache_misses += 1;
            return false;
        }
        let slot_index = site.slot_index as usize;
        let Some(parent) = scope.current_parent() else {
            self.stats.scope_cache_misses += 1;
            return false;
        };

        let cache = self.scope_caches.entry((block_id, pc)).or_default();
        if let Some(pos) = cache.cases.iter().position(|case| case.parent == parent) {
            let owner = cache.cases[pos].owner;
            if scope.is_direct_owner_valid(owner, slot_index) {
                let ok = match site.kind {
                    ScopeAccessKind::GetFromScope => {
                        let VirtualRegister::Local(dst) = site.local_vreg else {
                            self.stats.scope_cache_misses += 1;
                            return false;
                        };
                        scope.direct_get_scope(owner, slot_index, dst as usize)
                    }
                    ScopeAccessKind::PutToScope => {
                        let Some(val) = scope.read_active_vreg(site.local_vreg) else {
                            self.stats.scope_cache_misses += 1;
                            return false;
                        };
                        scope.direct_put_scope(owner, slot_index, val)
                    }
                    ScopeAccessKind::GetFromArguments | ScopeAccessKind::PutToArguments => {
                        unreachable!()
                    }
                };
                if ok {
                    self.stats.scope_cache_hits += 1;
                    return true;
                }
            }
            // Cached scope owner became dead, recycled, version-advanced, or saved:
            // invalidate and fall back cleanly to the VM interpreter.
            cache.cases.swap_remove(pos);
            self.stats.scope_cache_invalidations += 1;
            self.stats.scope_cache_misses += 1;
            return false;
        }

        if cache.megamorphic {
            self.stats.scope_cache_misses += 1;
            return false;
        }

        let before_prune = cache.cases.len();
        cache
            .cases
            .retain(|case| scope.is_direct_owner_valid(case.owner, case.slot_index));
        if cache.cases.len() < before_prune {
            self.stats.scope_cache_invalidations += 1;
        }

        let Some(owner) = scope.resolve_direct_owner(site.hops, slot_index) else {
            self.stats.scope_cache_misses += 1;
            return false;
        };

        if cache.cases.len() >= SCOPE_CACHE_CAPACITY {
            cache.cases.clear();
            cache.megamorphic = true;
            self.stats.scope_cache_invalidations += 1;
            self.stats.scope_cache_misses += 1;
            return false;
        }

        let ok = match site.kind {
            ScopeAccessKind::GetFromScope => {
                let VirtualRegister::Local(dst) = site.local_vreg else {
                    self.stats.scope_cache_misses += 1;
                    return false;
                };
                scope.direct_get_scope(owner, slot_index, dst as usize)
            }
            ScopeAccessKind::PutToScope => {
                let Some(val) = scope.read_active_vreg(site.local_vreg) else {
                    self.stats.scope_cache_misses += 1;
                    return false;
                };
                scope.direct_put_scope(owner, slot_index, val)
            }
            ScopeAccessKind::GetFromArguments | ScopeAccessKind::PutToArguments => unreachable!(),
        };
        if ok {
            cache.cases.push(ScopeCase {
                parent,
                owner,
                slot_index,
            });
            self.stats.scope_cache_hits += 1;
            true
        } else {
            self.stats.scope_cache_misses += 1;
            false
        }
    }

    fn slow_resume_offset(&self, block_id: Option<usize>, slow_pc: usize) -> Option<usize> {
        let compiled = self.cache.get(&block_id)?.as_ref().ok()?;
        compiled.slow_resume_offset(slow_pc)
    }

    fn on_abrupt_completion(&mut self, block_id: Option<usize>, _site: usize, _caught: bool) {
        if self.compiled_block(block_id).is_some() {
            self.stats.abrupt_completions += 1;
        }
    }
}

fn extract_array_index(value: &RuntimeValue) -> Option<u32> {
    match value {
        RuntimeValue::Scalar(word) => {
            if let Some(index) = word.get_u32() {
                (index <= MAX_ARRAY_INDEX).then_some(index)
            } else if let Some(number) = word.as_number() {
                if number.is_finite()
                    && number.fract() == 0.0
                    && (0.0..=f64::from(MAX_ARRAY_INDEX)).contains(&number)
                {
                    // `-0.0` converts to `"0"` -> array index `0` in ToPropertyKey.
                    Some(number as u32)
                } else {
                    None
                }
            } else {
                None
            }
        }
        RuntimeValue::String(units) => parse_array_index(units),
        _ => None,
    }
}

fn is_length_units(units: &[u16]) -> bool {
    units.len() == 6 && units.iter().copied().eq("length".encode_utf16())
}

fn read_vreg<'a>(
    vreg: VirtualRegister,
    locals: &'a [RuntimeValue],
    arguments: &'a [RuntimeValue],
    constants: &'a [RuntimeValue],
) -> Option<&'a RuntimeValue> {
    match vreg {
        VirtualRegister::Local(index) => locals.get(index as usize),
        VirtualRegister::Argument(offset) => arguments.get(offset as usize),
        VirtualRegister::Constant(index) => constants.get(index as usize),
    }
}

/// Opt-in convenience helper: execute `script` with the Linux x86-64 Baseline tier
/// enabled for hot integer blocks, falling back transparently to the interpreter.
pub fn execute_script_with_baseline(
    script: &Script,
    budget: usize,
) -> Result<BaselineRunResult, interpreter::Error> {
    let mut tier = BaselineTier::new(script);
    let value = tier.execute_value(budget)?;
    Ok(BaselineRunResult {
        value,
        stats: tier.stats,
    })
}

/// Like [`execute_script_with_baseline`], forwarding `print(...)` calls to `print`.
pub fn execute_script_with_baseline_and_output(
    script: &Script,
    budget: usize,
    print: impl FnMut(&[RuntimeValue]),
) -> Result<BaselineRunResult, interpreter::Error> {
    let mut tier = BaselineTier::new(script);
    let value = tier.execute_value_with_output(budget, print)?;
    Ok(BaselineRunResult {
        value,
        stats: tier.stats,
    })
}
