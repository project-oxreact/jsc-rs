// SPDX-License-Identifier: BSD-3-Clause
//! Capacity policy for the opt-in tier. Code is charged by the mapping
//! range, not the shorter instruction stream. Metadata is a deterministic
//! reservation for owned storage, not allocator RSS. Constant contents
//! shared with the script and transient compiler scratch are excluded.
//! Reserve future per-site cache growth before admission. This budget
//! excludes the session's separately bounded transition history (at most
//! MAX_ENTRIES distinct compiled blocks, including permanent retirement),
//! reusable frame scratch and the fixed small-index key table. The sealed
//! compiler may briefly own one candidate mapping outside this pool.

use super::{BaselineTier, BlockSlot, Body, SCOPE_CACHE_CAPACITY, ScopeCase};
use crate::baseline::capacity::{Charge, Stats};
use crate::baseline::safepoint::FramePlan;
use crate::bytecode::instructions;
use crate::compiler::{BaselineCandidate, BlockView};
use crate::inline_cache::{DEFAULT_POLYMORPHIC_CAPACITY, PrototypeGuard};

const MAX_BYTECODE: usize = 64 * 1024;
const ENTRY_BYTES: usize = size_of::<Body>() + 512;
const MIN_RX: usize = 4096; // The supported Linux x86-64 backend maps whole pages.

fn charge(body: &Body, block: BlockView<'_>, plan: Option<&FramePlan>) -> Charge {
    let mut cost = Charge {
        metadata_bytes: ENTRY_BYTES,
        ..Default::default()
    };
    let Ok(code) = body else { return cost };
    let (start, end) = code.mapping_range();
    cost.executable_bytes = end - start;
    // Keep room for the growable inspection copy, valid entry offsets,
    // constant slots and the allocation holding each safepoint bitmap.
    // Only scalar bits and synthetic constant indices can be shared.
    // Reserve the Rc counters and payload even before a first hit.
    let mut bytes = ENTRY_BYTES
        + size_of::<super::active::Admission>()
        + 2 * size_of::<usize>()
        + code.constants_len_for_admission() * size_of::<u64>()
        + 2 * code.code_bytes().len()
        + size_of_val(code.inlined_callees())
        + size_of_val(block.constants())
        + plan.map_or(0, FramePlan::metadata_bytes);
    let mut properties = false;
    // Compilation validated every instruction and bounded the input.
    for op in instructions(&block.bytecode().bytes) {
        let op = op.expect("compiled instruction");
        // The integrated backend can emit multiple OSR and slow entries
        // independently of a site's other caches.
        if code.has_osr_offset(op.offset()) {
            bytes = bytes.saturating_add(512);
        }
        if code.slow_resume_offset(op.offset()).is_some() {
            bytes = bytes.saturating_add(1024);
        }
        if let Some(site) = code.property_site(op.offset()) {
            // The resume and access maps have separate tree nodes.
            // Include array profiles, typed guards and a potential key.
            bytes = bytes.saturating_add(
                2048 + size_of::<super::TypedSiteCache>()
                    + 512 * crate::baseline::typed_memory::MAX_KINDS,
            );
            if let Some(key) = site.key_const_index
                && let Some(units) = block
                    .constants()
                    .get(key as usize)
                    .and_then(|v| v.as_utf16())
            {
                properties = true;
                bytes = bytes.saturating_add(size_of_val(units)).saturating_add(
                    512 + DEFAULT_POLYMORPHIC_CAPACITY
                        * (128
                            + crate::baseline::weak::MAX_PROTOTYPES * size_of::<PrototypeGuard>()),
                );
            }
        } else if code.scope_site(op.offset()).is_some() {
            bytes = bytes.saturating_add(1536 + SCOPE_CACHE_CAPACITY * size_of::<ScopeCase>());
        } else if code.call_site(op.offset()).is_some() {
            // Call/construct (including varargs), feedback and link variants.
            bytes = bytes.saturating_add(
                2048 + size_of::<super::depth::Policy>()
                    + size_of::<Option<crate::baseline::function::active::Route>>()
                    + super::MAX_POLYMORPHIC_CALL_VARIANTS
                        * (size_of::<super::CallVariantEntry>() + size_of::<usize>()),
            );
        }
    }
    if properties {
        bytes = bytes.saturating_add(
            512 + crate::baseline::weak::MAX_DEPENDENCIES * size_of::<crate::heap::Handle>(),
        );
    }
    cost.metadata_bytes = bytes;
    cost
}

impl BaselineTier<'_> {
    /// Includes pinned resident mappings. Metadata is reserved up front.
    #[must_use]
    pub fn capacity_stats(&self) -> Stats {
        self.resident.stats()
    }

    /// A revocable signal for this specific compiled version. It neither
    /// pins code nor requires a tier borrow when fired from a slow call.
    #[must_use]
    pub fn code_watchpoint(
        &self,
        id: Option<usize>,
    ) -> Option<crate::baseline::capacity::Watchpoint> {
        self.compiled_block(id)?;
        self.resident.watchpoint(&id)
    }

    pub(super) fn retire_revoked(&mut self) {
        for id in self.resident.revoked_keys() {
            self.retire_inliners(id, super::JettisonReason::Explicit, 0);
            self.cache.remove(&id);
            self.resident.remove(&id);
            self.forget_sites(id);
            self.roots.stats.invalidated_blocks += 1;
        }
    }

    /// Use the existing hot-candidate decision. On a miss admit only
    /// the requested block, so enumeration cannot immediately evict it.
    pub(super) fn ensure(&mut self, id: Option<usize>) {
        if self.cache.contains_key(&id) || self.attempts_left == 0 {
            return;
        }
        self.attempts_left -= 1;
        let candidate = if self.session.is_requested(id) {
            self.script.baseline_candidate_for(id)
        } else {
            self.script.hot_baseline_candidate(id)
        };
        if let Some(candidate) = candidate {
            self.admit(candidate, None);
        }
    }

    /// Previously, batching all hot candidates recorded refusals even for
    /// statically ineligible functions. Keep those diagnostics on demand.
    /// A temporary frame constraint alone must never blacklist a block.
    pub(super) fn record_static_refusal(&mut self, id: Option<usize>) {
        if self.cache.contains_key(&id) || self.attempts_left == 0 {
            return;
        }
        if !self.resident.fits_without_eviction(Charge {
            executable_bytes: 0,
            metadata_bytes: ENTRY_BYTES,
        }) {
            return;
        }
        let Some(candidate) = self.script.hot_baseline_candidate(id) else {
            return;
        };
        if candidate.has_eval_sites() || candidate.unsupported_kind().is_some() {
            self.attempts_left -= 1;
            self.admit(candidate, None);
        }
    }

    /// The integrated policy retains transition counters and permanent
    /// retirement independently of resident code. Bound that history too.
    /// A capacity miss leaves both cooldown and recompile counts intact.
    pub(super) fn admit(
        &mut self,
        candidate: BaselineCandidate<'_>,
        recompile: Option<usize>,
    ) -> Option<Result<(), super::CompileError>> {
        let body = self.compile_profiled(candidate, None);
        self.admit_precompiled(candidate, body, recompile, false)
    }

    /// Publish an already compiled body through the same capacity, roots and
    /// transition bookkeeping as [`Self::admit`]. Used when the inliner
    /// recompiles a block for newly observed dynamic callee identities.
    pub(super) fn admit_precompiled(
        &mut self,
        candidate: BaselineCandidate<'_>,
        body: Result<super::CompiledBaselineBlock, super::CompileError>,
        recompile: Option<usize>,
        replace: bool,
    ) -> Option<Result<(), super::CompileError>> {
        let id = candidate.function_index();
        let block = candidate.block();
        if self.resident.contains_key(&id) != replace
            || (self.block_counters.len() >= crate::baseline::capacity::MAX_ENTRIES
                && !self.block_counters.contains_key(&id))
            || block.bytecode().bytes.len() > MAX_BYTECODE
            || !self.resident.can_admit(Charge {
                executable_bytes: MIN_RX,
                metadata_bytes: ENTRY_BYTES.saturating_add(size_of_val(block.constants())),
            })
        {
            return None;
        }
        // Drain revoked publications before selecting any capacity
        // victim so a discarded key cannot hide a pending invalidation.
        self.retire_revoked();
        // Handler targets are not normal successors in the safepoint CFG.
        // Keep every materialized slot for these now-compilable blocks.
        let plan = if body.is_ok() && !candidate.has_handlers() {
            self.roots.prepare(block)
        } else {
            None
        };
        let emitted_bytes = body
            .as_ref()
            .ok()
            .map_or(0, |block| block.mapped_code_len());
        let cost = charge(&body, block, plan.as_ref());
        let result = body.as_ref().map(|_| ()).map_err(Clone::clone);
        if result.is_err() && !self.resident.fits_without_eviction(cost) {
            return Some(result);
        }
        if replace {
            // Charge the entire second version before dropping the old one.
            // Revocation during admission must not resurrect a retired block.
            if result.is_err()
                || !self.resident.contains_key(&id)
                || !self.resident.fits_without_eviction(cost)
            {
                return None;
            }
            self.resident.remove(&id);
            self.cache.remove(&id);
        }
        let evicted = self.resident.admit(id, body, cost).ok()?;
        for victim in evicted {
            self.cache.remove(&victim);
            self.forget_sites(victim);
        }
        self.roots.install(id, plan);
        if result.is_err() {
            self.stats.refused_blocks += 1;
            self.cache.insert(id, BlockSlot::Refused);
        } else {
            if recompile.is_some() {
                self.stats.recompilations += 1;
            } else {
                self.stats.compiled_blocks += 1;
                self.stats.emitted_code_bytes =
                    self.stats.emitted_code_bytes.saturating_add(emitted_bytes);
            }
            let counters = self.counters_mut(id);
            counters.generation = counters.generation.saturating_add(1);
            counters.compilations += 1;
            // Capacity eviction is not a policy jettison and must never
            // reset the bounded lifetime recompilation count.
            if let Some(count) = recompile {
                counters.recompilations = count;
            }
            let recompilations = counters.recompilations;
            self.cache.insert(
                id,
                BlockSlot::Compiled {
                    admission: Default::default(),
                    recompilations,
                    slow_exits_since_compile: 0,
                    vm_helper_exits_since_compile: 0,
                    property_handoffs_since_compile: 0,
                    call_handoffs_since_compile: 0,
                    scope_handoffs_since_compile: 0,
                    native_fast_work_since_compile: 0,
                    guarded_fill_seen: false,
                    call_invalidations_since_compile: 0,
                    property_invalidations_since_compile: 0,
                    array_invalidations_since_compile: 0,
                    scope_invalidations_since_compile: 0,
                    dynamic_guard_misses: 0,
                    pending_dynamic_despecialize: false,
                },
            );
        }
        Some(result)
    }
}
