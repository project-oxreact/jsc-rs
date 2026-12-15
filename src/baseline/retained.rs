// SPDX-License-Identifier: BSD-3-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).

//! Guarded Baseline execution support for retained persistent-session blocks.
//!
//! Shares [`CompiledBaselineBlock`], [`FrameScratch`], [`PropertyInlineCache`],
//! [`TypedSiteCache`], and weak-root [`super::capacity::Cache`] revocation with
//! [`super::BaselineTier`] without requiring a static [`crate::compiler::Script`].

use super::VirtualRegister;
use super::capacity::{Cache, Charge, Limits};
use super::function::{
    CompileError, CompiledBaselineBlock, EntryKind, ExecError, NativeExecution, PropertyAccessKind,
    SlowExitReason,
};
use super::runtime::{FrameScratch, Incoming};
use super::typed_memory::TypedSiteCache;
use crate::compiler::BlockView;
use crate::inline_cache::{AccessKind, PropertyInlineCache};
use crate::interpreter::typed_access::{
    Typed, ViewMember, element_load, element_store, view_member_load,
};
use crate::interpreter::{self, Realm, RuntimeValue};
use crate::objects::{ArrayReadOutcome, ArrayWritePlan};
use crate::property::{MAX_ARRAY_INDEX, PropertyKey, parse_array_index};
use crate::values::ValueBits;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

const SMALL_INDEX_KEY_CACHE_LEN: usize = 1024;
const MAX_SLOW_EXITS: usize = 32;
const MAX_VM_HELPER_THRASH: usize = 128;
const MAX_PROPERTY_INVALIDATIONS: usize = 32;
const MAX_ARRAY_INVALIDATIONS: usize = 16;

#[derive(Default, Clone, Copy)]
struct ArrayAccessProfile {
    hits: usize,
    invalidated: bool,
}

#[derive(Default)]
struct BlockHealth {
    slow_exits: usize,
    vm_helper_exits: usize,
    property_handoffs: usize,
    native_fast_work: usize,
    property_invalidations: usize,
    array_invalidations: usize,
    jettisoned: bool,
}

/// Session-local guarded Baseline executor for retained `Code::Eval` functions.
pub(crate) struct RetainedExecutor {
    resident: Cache<Option<usize>, CompiledBaselineBlock>,
    weak: super::weak::CodeRoots,
    property_caches: HashMap<(Option<usize>, usize), PropertyInlineCache>,
    array_profiles: HashMap<(Option<usize>, usize), ArrayAccessProfile>,
    typed_sites: HashMap<(Option<usize>, usize), TypedSiteCache>,
    health: HashMap<Option<usize>, BlockHealth>,
    small_index_keys: Vec<Option<Arc<[u16]>>>,
    scratch: FrameScratch,
}

impl RetainedExecutor {
    pub(crate) fn new() -> Self {
        Self {
            resident: Cache::new(Limits {
                entries: 64,
                executable_bytes: 4 << 20,
                metadata_bytes: 4 << 20,
            }),
            weak: super::weak::CodeRoots::default(),
            property_caches: HashMap::new(),
            array_profiles: HashMap::new(),
            typed_sites: HashMap::new(),
            health: HashMap::new(),
            small_index_keys: Vec::new(),
            scratch: FrameScratch::default(),
        }
    }

    pub(crate) fn install(&mut self, id: usize, compiled: CompiledBaselineBlock) -> bool {
        let key = Some(id);
        let charge = Charge {
            executable_bytes: compiled.mapped_code_len(),
            metadata_bytes: 1024,
        };
        self.resident.remove(&key);
        let Ok(evicted) = self.resident.admit(key, compiled, charge) else {
            return false;
        };
        for victim in evicted {
            self.weak.forget(victim);
            self.property_caches.retain(|(b, _), _| *b != victim);
            self.array_profiles.retain(|(b, _), _| *b != victim);
            self.typed_sites.retain(|(b, _), _| *b != victim);
            self.health.remove(&victim);
        }
        self.weak.forget(key);
        self.property_caches.retain(|(b, _), _| *b != key);
        self.array_profiles.retain(|(b, _), _| *b != key);
        self.typed_sites.retain(|(b, _), _| *b != key);
        self.health.insert(key, BlockHealth::default());
        true
    }

    pub(crate) fn is_active(&self, id: usize) -> bool {
        let key = Some(id);
        !self.health.get(&key).is_some_and(|h| h.jettisoned) && self.resident.get(&key).is_some()
    }

    pub(crate) fn slow_resume_offset(&self, id: usize, slow_pc: usize) -> Option<usize> {
        let key = Some(id);
        if self.health.get(&key).is_some_and(|h| h.jettisoned) {
            return None;
        }
        self.resident.get(&key)?.slow_resume_offset(slow_pc)
    }

    pub(crate) fn has_osr_entry(&self, id: usize, pc: usize) -> bool {
        let key = Some(id);
        if self.health.get(&key).is_some_and(|h| h.jettisoned) {
            return false;
        }
        self.resident
            .get(&key)
            .is_some_and(|c| c.has_osr_offset(pc))
    }

    fn jettison(&mut self, key: Option<usize>) {
        if let Some(health) = self.health.get_mut(&key) {
            health.jettisoned = true;
        }
        self.resident.remove(&key);
        self.weak.forget(key);
        self.property_caches.retain(|(b, _), _| *b != key);
        self.array_profiles.retain(|(b, _), _| *b != key);
        self.typed_sites.retain(|(b, _), _| *b != key);
    }

    pub(crate) fn execute(
        &mut self,
        id: usize,
        entry: EntryKind,
        locals: &mut [RuntimeValue],
        arguments: &[RuntimeValue],
        realm: &Rc<Realm>,
        budget: usize,
    ) -> Option<Result<NativeExecution, ExecError>> {
        let key = Some(id);
        if self.health.get(&key).is_some_and(|h| h.jettisoned) {
            return None;
        }
        let lease = self.resident.pin(&key)?;
        let compiled = lease.enter()?;
        let watch = self.resident.watchpoint(&key);
        let pub_invalidations = fill_fast_property_publications(
            &mut self.property_caches,
            &mut self.weak,
            watch,
            key,
            locals,
            arguments,
            compiled,
            realm,
            &mut self.scratch.publications,
        );
        if pub_invalidations > 0
            && let Some(health) = self.health.get_mut(&key)
        {
            health.property_invalidations += pub_invalidations;
            if health.property_invalidations >= MAX_PROPERTY_INVALIDATIONS {
                self.jettison(key);
                return None;
            }
        }
        self.scratch.native_hits = 0;
        self.scratch.store_replays = 0;
        self.scratch.property_cell_gets = 0;
        self.scratch.property_cell_stores = 0;
        self.scratch.property_cell_write_backs = 0;
        self.scratch.inlined = 0;
        self.scratch.math_intrinsic_hits = 0;
        let result = compiled.execute_incoming_with_methods(
            entry,
            locals,
            Incoming::Direct(arguments),
            budget,
            &mut self.scratch,
            Some(realm),
            0,
            None,
            None,
        );
        let typed_stats = compiled.take_typed_stats();
        let array_stats = compiled.take_array_stats();
        let entry_fast_work = (self.scratch.native_hits as usize)
            .saturating_add(self.scratch.store_replays as usize)
            .saturating_add(self.scratch.property_cell_gets as usize)
            .saturating_add(self.scratch.property_cell_stores as usize)
            .saturating_add(typed_stats.loads)
            .saturating_add(typed_stats.stores)
            .saturating_add(typed_stats.members)
            .saturating_add(array_stats.gets)
            .saturating_add(array_stats.lengths)
            .saturating_add(array_stats.stores)
            .saturating_add(array_stats.appends)
            .saturating_add(array_stats.shrinks)
            .saturating_add(array_stats.pushes)
            .saturating_add(array_stats.pops);
        let mut should_jettison = false;
        if let Some(health) = self.health.get_mut(&key) {
            health.native_fast_work = health.native_fast_work.saturating_add(entry_fast_work);
            match &result {
                Ok(NativeExecution::PropertyHandoff { .. }) => {
                    health.property_handoffs += 1;
                }
                Ok(NativeExecution::SlowExit { reason, .. }) => {
                    if *reason == SlowExitReason::VmHelper {
                        health.vm_helper_exits += 1;
                        if health.vm_helper_exits >= MAX_VM_HELPER_THRASH
                            && health.native_fast_work == 0
                            && health.property_handoffs >= health.vm_helper_exits
                        {
                            should_jettison = true;
                        }
                    } else {
                        health.slow_exits += 1;
                        if health.slow_exits >= MAX_SLOW_EXITS {
                            should_jettison = true;
                        }
                    }
                }
                _ => {}
            }
        }
        if should_jettison {
            self.jettison(key);
        }
        Some(result)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn try_property_fast_path(
        &mut self,
        id: usize,
        pc: usize,
        locals: &mut [RuntimeValue],
        arguments: &[RuntimeValue],
        constants: &[RuntimeValue],
        realm: &Rc<Realm>,
    ) -> Result<bool, interpreter::Error> {
        let key = Some(id);
        if self.health.get(&key).is_some_and(|h| h.jettisoned) {
            return Ok(false);
        }
        let Some(lease) = self.resident.pin(&key) else {
            return Ok(false);
        };
        let Some(compiled) = lease.enter() else {
            return Ok(false);
        };
        if let Some(site) = compiled.string_sites.get(&pc) {
            use super::string_fast_path::try_string_handoff;
            if try_string_handoff(site, locals, arguments, constants).is_some() {
                if let Some(health) = self.health.get_mut(&key) {
                    health.native_fast_work = health.native_fast_work.saturating_add(2);
                }
                return Ok(true);
            }
            return Ok(false);
        }
        let Some(&site) = compiled.property_site(pc) else {
            return Ok(false);
        };
        if matches!(
            site.kind,
            PropertyAccessKind::GetByVal | PropertyAccessKind::PutByVal
        ) && self.try_typed_site(key, pc, site, locals, arguments, constants)
        {
            return Ok(true);
        }
        if site.kind == PropertyAccessKind::GetByVal
            && let (Some(dst), Some(key_vreg)) = (site.dst_local, site.key_vreg)
            && super::string_fast_path::try_string_read(
                dst, site.base, key_vreg, locals, arguments, constants,
            )
        {
            return Ok(true);
        }
        if site.kind == PropertyAccessKind::ToPropertyKey {
            let Some(dst) = site.dst_local else {
                return Ok(false);
            };
            let Some(value) = read_vreg(site.base, locals, arguments, constants) else {
                return Ok(false);
            };
            let converted = match value {
                RuntimeValue::String(units)
                    if site.index_only
                        && let Some(idx) =
                            parse_array_index(units).filter(|&idx| idx <= i32::MAX as u32) =>
                {
                    RuntimeValue::Scalar(ValueBits::from_i32(idx as i32))
                }
                RuntimeValue::Symbol(_) | RuntimeValue::String(_) => value.clone(),
                RuntimeValue::Scalar(word)
                    if site.index_only
                        && let Some(number) = word.as_number()
                        && number.is_finite()
                        && number.fract() == 0.0
                        && (0.0..=f64::from(i32::MAX)).contains(&number) =>
                {
                    RuntimeValue::Scalar(ValueBits::from_i32(number as i32))
                }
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
                && let Some(base) = read_vreg(site.base, locals, arguments, constants)
                && let Some(index) = site
                    .key_vreg
                    .and_then(|vreg| read_vreg(vreg, locals, arguments, constants))
                    .and_then(extract_array_index)
            {
                let profile = self.array_profiles.entry((key, pc)).or_default();
                if !profile.invalidated
                    && matches!(
                        realm.try_cached_array_get(base, index)?,
                        ArrayReadOutcome::Hole
                    )
                    && let Some(value) = site
                        .value_vreg
                        .and_then(|v| read_vreg(v, locals, arguments, constants))
                        .cloned()
                    && matches!(
                        realm.try_cached_array_put(base, index, value)?,
                        ArrayWritePlan::AppendOrFill
                    )
                {
                    profile.hits += 1;
                    return Ok(true);
                }
            }
            return Ok(false);
        }

        let Some(base) = read_vreg(site.base, locals, arguments, constants) else {
            return Ok(false);
        };

        if matches!(
            site.kind,
            PropertyAccessKind::GetByVal | PropertyAccessKind::PutByVal
        ) && let Some(key_val) = site
            .key_vreg
            .and_then(|vreg| read_vreg(vreg, locals, arguments, constants))
        {
            if let Some(index) = extract_array_index(key_val) {
                let profile = self.array_profiles.entry((key, pc)).or_default();
                if profile.invalidated {
                    return Ok(false);
                }
                let mut invalidated_now = false;
                let outcome = match site.kind {
                    PropertyAccessKind::GetByVal => {
                        match realm.try_cached_array_get(base, index)? {
                            ArrayReadOutcome::Hit(raw) => {
                                if let Some(dst) = site.dst_local {
                                    let value = realm.load_cached_value(raw)?;
                                    if let Some(slot) = locals.get_mut(dst as usize) {
                                        *slot = value;
                                        profile.hits += 1;
                                        true
                                    } else {
                                        false
                                    }
                                } else {
                                    false
                                }
                            }
                            ArrayReadOutcome::Hole => false,
                            ArrayReadOutcome::NotArray => {
                                if profile.hits > 0 {
                                    profile.invalidated = true;
                                    invalidated_now = true;
                                }
                                false
                            }
                            ArrayReadOutcome::Invalidated => {
                                profile.invalidated = true;
                                invalidated_now = true;
                                false
                            }
                        }
                    }
                    PropertyAccessKind::PutByVal => {
                        if let Some(value) = site
                            .value_vreg
                            .and_then(|v| read_vreg(v, locals, arguments, constants))
                            .cloned()
                        {
                            match realm.try_cached_array_put(base, index, value)? {
                                ArrayWritePlan::OverwriteWritable
                                | ArrayWritePlan::AppendOrFill => {
                                    profile.hits += 1;
                                    true
                                }
                                ArrayWritePlan::Miss => false,
                                ArrayWritePlan::NotArray => {
                                    if profile.hits > 0 {
                                        profile.invalidated = true;
                                        invalidated_now = true;
                                    }
                                    false
                                }
                                ArrayWritePlan::Invalidated => {
                                    profile.invalidated = true;
                                    invalidated_now = true;
                                    false
                                }
                            }
                        } else {
                            false
                        }
                    }
                    _ => unreachable!(),
                };
                if invalidated_now && let Some(health) = self.health.get_mut(&key) {
                    health.array_invalidations += 1;
                    if health.array_invalidations >= MAX_ARRAY_INVALIDATIONS {
                        self.jettison(key);
                    }
                }
                return Ok(outcome);
            }
            if site.kind == PropertyAccessKind::GetByVal
                && key_val.as_utf16().is_some_and(is_length_units)
                && let Some(len_val) = realm.try_cached_array_length(base)?
            {
                if let Some(dst) = site.dst_local
                    && let Some(slot) = locals.get_mut(dst as usize)
                {
                    *slot = len_val;
                    return Ok(true);
                }
                return Ok(false);
            }
        }

        let Some(key_const_idx) = site.key_const_index else {
            return Ok(false);
        };
        let Some(key_units) = constants
            .get(key_const_idx as usize)
            .and_then(RuntimeValue::as_utf16)
        else {
            return Ok(false);
        };
        if site.kind == PropertyAccessKind::GetById
            && is_length_units(key_units)
            && let Some(len_val) = realm.try_cached_array_length(base)?
        {
            if let Some(dst) = site.dst_local
                && let Some(slot) = locals.get_mut(dst as usize)
            {
                *slot = len_val;
                return Ok(true);
            }
            return Ok(false);
        }
        let access_kind = match site.kind {
            PropertyAccessKind::GetById | PropertyAccessKind::GetByVal => AccessKind::Get,
            PropertyAccessKind::PutById | PropertyAccessKind::PutByVal => AccessKind::Put,
            _ => return Ok(false),
        };
        let Some(watch) = self.resident.watchpoint(&key) else {
            return Ok(false);
        };
        let Some(roots) = self.weak.watch(key, &realm.baseline_roots, watch) else {
            return Ok(false);
        };
        let cache = self.property_caches.entry((key, pc)).or_insert_with(|| {
            PropertyInlineCache::new(access_kind, PropertyKey::string(key_units))
        });
        let (hit_ok, invalidated) = match access_kind {
            AccessKind::Get => {
                let (hit, invalidated) = realm.try_cached_get(base, cache, roots)?;
                let stored = if let Some(value) = hit
                    && let Some(dst) = site.dst_local
                    && let Some(slot) = locals.get_mut(dst as usize)
                {
                    *slot = value;
                    true
                } else {
                    false
                };
                (stored, invalidated)
            }
            AccessKind::Put => {
                let Some(value_vreg) = site.value_vreg else {
                    return Ok(false);
                };
                let Some(value) = read_vreg(value_vreg, locals, arguments, constants).cloned()
                else {
                    return Ok(false);
                };
                realm.try_cached_put(base, value, cache, roots)?
            }
            AccessKind::In => unreachable!(),
        };
        if invalidated && let Some(health) = self.health.get_mut(&key) {
            health.property_invalidations += 1;
            if health.property_invalidations >= MAX_PROPERTY_INVALIDATIONS {
                self.jettison(key);
            }
        }
        Ok(hit_ok)
    }

    fn small_index_key(&mut self, index: usize) -> Arc<[u16]> {
        if self.small_index_keys.len() <= index {
            self.small_index_keys.resize(index + 1, None);
        }
        if let Some(existing) = &self.small_index_keys[index] {
            return Arc::clone(existing);
        }
        let units: Arc<[u16]> = index.to_string().encode_utf16().collect::<Vec<_>>().into();
        self.small_index_keys[index] = Some(Arc::clone(&units));
        units
    }

    fn try_typed_site(
        &mut self,
        block_id: Option<usize>,
        pc: usize,
        site: super::function::PropertySite,
        locals: &mut [RuntimeValue],
        arguments: &[RuntimeValue],
        constants: &[RuntimeValue],
    ) -> bool {
        if site.direct {
            return false;
        }
        let (Some(base), Some(key)) = (
            read_vreg(site.base, locals, arguments, constants),
            site.key_vreg
                .and_then(|v| read_vreg(v, locals, arguments, constants)),
        ) else {
            return false;
        };
        let cache = self.typed_sites.entry((block_id, pc)).or_default();
        if cache.is_megamorphic() {
            return false;
        }
        if site.kind == PropertyAccessKind::GetByVal {
            let answer = match key.as_utf16().and_then(ViewMember::named) {
                Some(member) => view_member_load(base, member),
                None => element_load(base, key),
            };
            let _ = cache.record(&answer);
            if let Typed::Hit(value, _) = answer
                && let Some(dst) = site.dst_local
                && let Some(slot) = locals.get_mut(dst as usize)
            {
                *slot = value;
                return true;
            }
            return false;
        }
        if site.kind == PropertyAccessKind::PutByVal {
            let Some(value) = site
                .value_vreg
                .and_then(|v| read_vreg(v, locals, arguments, constants))
            else {
                return false;
            };
            let answer = element_store(base, key, value);
            let _ = cache.record(&answer);
            return matches!(answer, Typed::Hit(..));
        }
        false
    }
}

pub(crate) fn compile_retained_general(
    block: BlockView<'_>,
    osr_target: Option<usize>,
) -> Result<CompiledBaselineBlock, CompileError> {
    super::function::compile_retained_general(block, osr_target)
}

#[allow(clippy::too_many_arguments)]
fn fill_fast_property_publications(
    property_caches: &mut HashMap<(Option<usize>, usize), PropertyInlineCache>,
    weak: &mut super::weak::CodeRoots,
    watch: Option<super::capacity::Watchpoint>,
    block_id: Option<usize>,
    locals: &[RuntimeValue],
    arguments: &[RuntimeValue],
    compiled: &CompiledBaselineBlock,
    realm: &Rc<Realm>,
    out: &mut Vec<Option<super::property_fast::FastPropertyPublication>>,
) -> usize {
    out.clear();
    let sites = compiled.fast_property_sites();
    let slots = compiled.fast_property_slot_count();
    if sites.is_empty() || slots == 0 {
        return 0;
    }
    let allow_proto_or_absent = !compiled.has_fast_property_stores();
    out.resize_with(slots, || None);
    let mut seen = [false; super::property_fast::MAX_FAST_PROPERTY_SITES];
    let mut invalidations = 0usize;
    for site in sites {
        if site.index >= seen.len() || seen[site.index] {
            continue;
        }
        seen[site.index] = true;
        let Some((base_vreg, base)) = site.base_sources.iter().copied().find_map(|vreg| {
            let value = read_vreg(vreg, locals, arguments, &[])?;
            matches!(value, RuntimeValue::Object(_)).then_some((vreg, value))
        }) else {
            continue;
        };
        let Some(cache) = property_caches.get_mut(&(block_id, site.pc)) else {
            continue;
        };
        if let Some(key_id) = site.mutable_key_id {
            let RuntimeValue::Object(obj) = base else {
                continue;
            };
            if obj.has_array_storage() {
                continue;
            }
            if site.store.is_some() {
                if cache.kind() != AccessKind::Put
                    || cache.key() != &site.key
                    || cache.case_count() == 0
                    || cache.is_megamorphic()
                {
                    continue;
                }
                let plan = realm.own_receiver_store_plan(base, cache).ok().flatten();
                let value = if plan.is_some() {
                    realm.own_receiver_snapshot(base, cache).ok().flatten()
                } else {
                    None
                };
                if let (Some(hit), Some(value)) = (plan, value) {
                    out[site.index] = Some(super::property_fast::FastPropertyPublication {
                        index: site.index,
                        base: base_vreg,
                        value,
                        store: Some(super::property_fast::FastStoreProof {
                            base: base.clone(),
                            hit,
                        }),
                        mutable_key_id: Some(key_id),
                    });
                }
            } else {
                if cache.kind() != AccessKind::Get
                    || cache.key() != &site.key
                    || cache.case_count() == 0
                    || cache.is_megamorphic()
                {
                    continue;
                }
                if let Some(value) = realm.own_receiver_snapshot(base, cache).ok().flatten() {
                    out[site.index] = Some(super::property_fast::FastPropertyPublication {
                        index: site.index,
                        base: base_vreg,
                        value,
                        store: None,
                        mutable_key_id: Some(key_id),
                    });
                }
            }
            continue;
        }
        if site.store.is_some() {
            if cache.kind() != AccessKind::Put
                || cache.key() != &site.key
                || cache.case_count() == 0
                || cache.is_megamorphic()
            {
                continue;
            }
            if let Some(hit) = realm.own_receiver_store_plan(base, cache).ok().flatten() {
                out[site.index] = Some(super::property_fast::FastPropertyPublication {
                    index: site.index,
                    base: base_vreg,
                    value: RuntimeValue::Scalar(ValueBits::UNDEFINED),
                    store: Some(super::property_fast::FastStoreProof {
                        base: base.clone(),
                        hit,
                    }),
                    mutable_key_id: None,
                });
            }
            continue;
        }
        if cache.kind() != AccessKind::Get
            || cache.key() != &site.key
            || cache.case_count() == 0
            || cache.is_megamorphic()
        {
            continue;
        }
        let value = realm
            .own_receiver_snapshot(base, cache)
            .ok()
            .flatten()
            .or_else(|| {
                if !allow_proto_or_absent
                    || matches!(base, RuntimeValue::Object(obj) if obj.has_array_storage())
                    || !cache.has_prototype_or_absent_case()
                {
                    return None;
                }
                let watch = watch.clone()?;
                let roots = weak.watch(block_id, &realm.baseline_roots, watch)?;
                let (hit, invalidated) = realm.try_cached_get(base, cache, roots).ok()?;
                if invalidated {
                    invalidations += 1;
                }
                (!invalidated).then_some(hit).flatten()
            });
        if let Some(value) = value {
            out[site.index] = Some(super::property_fast::FastPropertyPublication {
                index: site.index,
                base: base_vreg,
                value,
                store: None,
                mutable_key_id: None,
            });
        }
    }
    invalidations
}

fn extract_array_index(value: &RuntimeValue) -> Option<u32> {
    match value {
        RuntimeValue::Scalar(word) => {
            if let Some(i) = word.as_i32() {
                return u32::try_from(i).ok();
            }
            let number = word.as_number()?;
            if !number.is_finite() || number.fract() != 0.0 || number < 0.0 {
                return None;
            }
            if number > f64::from(MAX_ARRAY_INDEX) {
                return None;
            }
            Some(number as u32)
        }
        RuntimeValue::String(units) => parse_array_index(units),
        _ => None,
    }
}

fn is_length_units(units: &[u16]) -> bool {
    const LENGTH: [u16; 6] = [
        b'l' as u16,
        b'e' as u16,
        b'n' as u16,
        b'g' as u16,
        b't' as u16,
        b'h' as u16,
    ];
    units == LENGTH
}

fn read_vreg<'a>(
    vreg: VirtualRegister,
    locals: &'a [RuntimeValue],
    arguments: &'a [RuntimeValue],
    constants: &'a [RuntimeValue],
) -> Option<&'a RuntimeValue> {
    match vreg {
        VirtualRegister::Local(index) => locals.get(index as usize),
        VirtualRegister::Argument(index) => arguments.get(index as usize),
        VirtualRegister::Constant(index) => constants.get(index as usize),
    }
}
