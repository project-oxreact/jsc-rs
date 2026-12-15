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

mod active;
mod capacity;
pub(super) mod capture;
mod chain;
mod continuation;
pub(super) mod depth;
mod gc;
pub(crate) use gc::Frame as NativeFrame;
pub(super) use gc::{CELL_CALLABLE_BIT, CELL_OBJECT_BIT, FrameScratch, Incoming};
type Body = Result<CompiledBaselineBlock, CompileError>;
use super::VirtualRegister;
use super::function::PropertySite;
use super::function::{
    CallSiteKind, CompileError, CompiledBaselineBlock, EntryKind, ExecError,
    MAX_DYNAMIC_INLINE_TARGETS, NativeExecution, PropertyAccessKind, ScopeAccessKind,
    SlowExitReason, compile_baseline_candidate_in,
    compile_baseline_candidate_in_script_with_feedback,
};
use super::numeric::math::CpuFeatures;
use super::typed_memory::TypedSiteCache;
use crate::compiler::Script;
use crate::inline_cache::{AccessKind, PropertyInlineCache};
use crate::interpreter::typed_access::{
    Typed, TypedMiss, ViewMember, element_load, element_store, view_member_load,
};
use crate::interpreter::{
    self, BaselineHook, CALLEE, CallSiteInfo, ChainExecution, ChainLimits, FIRST_ARGUMENT,
    MaterializedChainFrame, ObservedCallCallee, Realm, RuntimeValue, ScopeAccess, ScopeIdentity,
};
use crate::objects::{ArrayReadOutcome, ArrayWritePlan};
use crate::property::{MAX_ARRAY_INDEX, PropertyKey, parse_array_index};
use crate::tier_profile::{GuardMissKind, HandoffKind, TierSession};
use crate::values::ValueBits;
pub(crate) use continuation::FrameLease;
pub use gc::RootStats;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

/// Inline cache state for a compiled Baseline `op_call` site (mirrors `JSC::CallLinkInfo`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CallSiteState {
    #[default]
    Unlinked,
    Monomorphic,
    Polymorphic,
    Megamorphic,
}

/// Inspectable per-call-site callee feedback and inline cache counters.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct CallSiteFeedback {
    pub state: CallSiteState,
    pub targets: Vec<usize>,
    pub hits: usize,
    pub polymorphic_hits: usize,
    pub misses: usize,
    pub invalidations: usize,
}

/// Inline cache state for a compiled Baseline property or array access site.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PropertySiteState {
    #[default]
    Unlinked,
    Monomorphic,
    Polymorphic,
    Megamorphic,
    Invalidated,
}

/// Inspectable per-property-site feedback and inline cache counters.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PropertySiteFeedback {
    pub kind: Option<PropertyAccessKind>,
    pub state: PropertySiteState,
    pub cases: usize,
    pub handoffs: usize,
    pub hits: usize,
    pub fast_hits: usize,
    pub misses: usize,
    pub invalidations: usize,
    pub array_hits: usize,
    pub array_misses: usize,
    pub array_invalidations: usize,
}

/// Why a compiled Baseline block was jettisoned back to the interpreter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JettisonReason {
    Explicit,
    ExcessiveSlowExits,
    ExcessiveCallInvalidations,
    ExcessivePropertyInvalidations,
    ExcessiveArrayInvalidations,
    ExcessiveScopeInvalidations,
}

/// Per-block Baseline transition, cache, invalidation, and recompilation counters.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct BlockTransitionCounters {
    pub generation: u32,
    pub compilations: usize,
    pub recompilations: usize,
    pub jettisons: usize,
    pub last_jettison: Option<JettisonReason>,
    pub entries: usize,
    pub osr_entries: usize,
    pub returns: usize,
    pub call_handoffs: usize,
    pub call_resumes: usize,
    pub direct_call_chain_entries: usize,
    pub direct_call_chain_returns: usize,
    pub direct_call_chain_deopts: usize,
    pub inlined_call_hits: usize,
    pub call_ic_hits: usize,
    pub call_ic_polymorphic_hits: usize,
    pub call_ic_misses: usize,
    pub call_ic_invalidations: usize,
    pub construct_ic_hits: usize,
    pub construct_ic_misses: usize,
    pub construct_ic_invalidations: usize,
    pub varargs_call_hits: usize,
    pub varargs_call_misses: usize,
    pub bound_call_hits: usize,
    pub bound_call_misses: usize,
    pub property_handoffs: usize,
    pub property_resumes: usize,
    pub property_cache_hits: usize,
    pub property_cache_misses: usize,
    pub property_cache_invalidations: usize,
    pub property_cache_fast_hits: usize,
    pub array_index_hits: usize,
    pub array_index_misses: usize,
    pub array_index_invalidations: usize,
    /// Primitive string `length` and index reads answered by the guarded host fast path.
    pub string_fast_hits: usize,
    pub scope_handoffs: usize,
    pub scope_resumes: usize,
    pub scope_cache_hits: usize,
    pub scope_cache_misses: usize,
    pub scope_cache_invalidations: usize,
    pub slow_exits: usize,
    pub slow_resumes: usize,
    pub abrupt_completions: usize,
    pub budget_exits: usize,
}

/// Execution and compilation counters recorded by an opt-in [`BaselineTier`] run.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct BaselineStats {
    /// Sealed numeric call batches, completed calls and precise child exits.
    pub active_windows: usize,
    pub graph_windows: usize,
    /// Effect scans of immutable bytecode, including negative proofs.
    pub graph_scans: usize,
    pub graph_returns: usize,
    /// Highest simultaneous active child count and live local + argument words.
    pub active_peak_depth: usize,
    pub active_peak_live_words: usize,
    /// Shadow descriptors recovered without staging full frame copies.
    pub shadow_frames: usize,
    pub shadow_local_words: usize,
    pub shadow_written_words: usize,
    /// Reusable scalar bank capacity, including private budget slots.
    pub active_storage_words: usize,
    /// Rust-side bank initialization, excluding native op_enter.
    pub active_initialized_words: usize,
    pub active_depth_exits: usize,
    pub active_quota_exits: usize,
    /// Successful new observations in the ordinary VM scope path.
    pub active_capture_refreshes: usize,
    /// Positional argument copies on ordinary and sealed chain transfers.
    /// Excludes receiver/header initialization, VM dispatch and deopt writes.
    pub chain_copy_words: usize,
    /// Positional slots already holding the exact incoming scalar bits.
    pub chain_reused_words: usize,
    /// Full scalar frame copies avoided on in-place descent and return.
    pub chain_avoided_words: usize,
    pub active_returns: usize,
    pub active_scope_reads: usize,
    pub active_side_exits: usize,
    /// Actual scalar stack growths. Capacity is included in root scratch bytes.
    pub active_stack_growths: usize,
    pub compiled_blocks: usize,
    pub refused_blocks: usize,
    /// Machine-code bytes emitted by successful Baseline compilations.
    pub emitted_code_bytes: usize,
    /// Cumulative nanoseconds spent compiling Baseline blocks (including refusals).
    pub compile_nanos: u64,
    /// Function indices in profile-weighted promotion order, and their weights.
    pub promotion_order: Vec<Option<usize>>,
    pub promotion_weights: Vec<u64>,
    pub promotion_weight: u64,
    pub jettisons: usize,
    pub recompilations: usize,
    pub native_entries: usize,
    pub native_osr_entries: usize,
    pub native_call_handoffs: usize,
    pub native_call_resumes: usize,
    pub direct_call_chain_entries: usize,
    pub direct_call_chain_returns: usize,
    pub direct_call_chain_deopts: usize,
    pub inlined_call_hits: usize,
    pub call_ic_hits: usize,
    pub call_ic_polymorphic_hits: usize,
    pub call_ic_misses: usize,
    pub call_ic_invalidations: usize,
    pub construct_ic_hits: usize,
    pub construct_ic_misses: usize,
    pub construct_ic_invalidations: usize,
    pub varargs_call_hits: usize,
    pub varargs_call_misses: usize,
    pub bound_call_hits: usize,
    pub bound_call_misses: usize,
    pub native_property_handoffs: usize,
    pub native_property_resumes: usize,
    pub property_cache_hits: usize,
    pub property_cache_misses: usize,
    pub property_cache_invalidations: usize,
    pub property_cache_fast_hits: usize,
    pub property_publication_sites: usize,
    pub property_publication_hits: usize,
    pub property_publication_misses: usize,
    pub property_publication_skips: usize,
    pub property_store_sites: usize,
    pub property_store_hits: usize,
    pub property_store_misses: usize,
    pub property_store_replays: usize,
    /// Coherent mutable property cell reads, stores, and dirty write-backs.
    pub property_cell_gets: usize,
    pub property_cell_stores: usize,
    pub property_cell_write_backs: usize,
    pub array_index_hits: usize,
    pub array_index_misses: usize,
    pub array_index_invalidations: usize,
    /// Primitive string `length` and index reads answered by the guarded host fast path.
    pub string_slice_handoffs: usize,
    pub string_concat_handoffs: usize,
    pub string_fast_misses: usize,
    pub string_fast_hits: usize,
    /// `op_to_property_key` conversions the host did without leaving the compiled block.
    pub property_key_conversions: usize,
    /// Typed array element loads and stores the host answered at `op_get_by_val` and
    /// `op_put_by_val` sites.
    pub typed_load_hits: usize,
    pub typed_store_hits: usize,
    /// `length`, `byteLength` and `byteOffset` reads of typed array views the host answered.
    pub typed_member_hits: usize,
    /// Typed array accesses left to the interpreter, and the sites whose guard stopped holding
    /// after they had answered (a detach, a shrink, a different view kind, a non-index key).
    pub typed_misses: usize,
    pub typed_invalidations: usize,
    /// Sites that met more view kinds than they hold and stopped specializing.
    pub typed_megamorphic_sites: usize,
    /// What typed array windows did in generated code: the loads, stores and member reads it
    /// answered without leaving, and the windows built, withheld and judged not worth it.
    pub typed_native: crate::baseline::NativeTypedStats,
    /// What native array reads did in generated code: the element and `length` reads it
    /// answered from copies without leaving, and the copies made, skipped and refused.
    pub array_native: crate::baseline::NativeArrayStats,
    pub native_scope_handoffs: usize,
    pub native_scope_resumes: usize,
    pub scope_cache_hits: usize,
    pub scope_cache_misses: usize,
    pub scope_cache_invalidations: usize,
    pub native_returns: usize,
    pub math_intrinsic_hits: usize,
    pub math_lookup_hits: usize,
    pub math_scope_hits: usize,
    pub math_scope_fallbacks: usize,
    pub slow_exits: usize,
    pub native_slow_resumes: usize,
    pub abrupt_completions: usize,
    pub budget_exits: usize,
    /// Typed host calls the run settled, in place or not.
    pub host_calls: crate::domjit::DirectStats,
    /// Handoffs of typed host functions that ran in place.
    pub host_call_fast_paths: usize,
    /// Handoffs of typed host functions that the normal dispatch took.
    pub host_call_declines: usize,
    pub last_slow_exit: Option<(Option<usize>, usize, SlowExitReason)>,
}

impl BaselineStats {
    /// Guarded string handoff hit rate (`0.0..=1.0`), or `1.0` when no string
    /// handoffs were recorded.
    #[must_use]
    pub fn string_guarded_hit_rate(&self) -> f64 {
        let total = self
            .string_fast_hits
            .saturating_add(self.string_fast_misses);
        if total == 0 {
            1.0
        } else {
            self.string_fast_hits as f64 / total as f64
        }
    }
}

/// Completion value and tiering statistics from [`execute_script_with_baseline`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BaselineRunResult {
    pub value: RuntimeValue,
    pub stats: BaselineStats,
}

const SCOPE_CACHE_CAPACITY: usize = 4;
const MAX_POLYMORPHIC_CALL_VARIANTS: usize = 4;
const SMALL_INDEX_KEY_CACHE_LEN: usize = 1024;
const MAX_BLOCK_RECOMPILATIONS: usize = 2;
const JETTISON_COOLDOWN_ENTRIES: usize = 8;
const AUTO_JETTISON_SLOW_EXITS: usize = 32;
const AUTO_JETTISON_VM_HELPER_THRASH: usize = 16;
// Guarded literal fills avoid generic property dispatch but still leave
// native code. Give productive sites a longer, finite observation window
// before retiring a block that only cycles through VM helpers.
const GUARDED_FILL_WINDOW: usize = 128;
const AUTO_JETTISON_ZERO_WORK_HANDOFF_THRASH: usize = 3072;
const AUTO_JETTISON_LOW_YIELD_HANDOFF_THRASH: usize = 4096;
const AUTO_JETTISON_CALL_INVALIDATIONS: usize = 16;
const AUTO_JETTISON_PROPERTY_INVALIDATIONS: usize = 32;
const AUTO_JETTISON_ARRAY_INVALIDATIONS: usize = 16;
const AUTO_JETTISON_SCOPE_INVALIDATIONS: usize = 32;
const DYNAMIC_INLINE_SPECIALIZE_THRESHOLD: usize = 16;
const DYNAMIC_GUARD_MISS_JETTISON_THRESHOLD: usize = 4;

enum BlockSlot {
    Compiled {
        admission: active::Admission,
        recompilations: usize,
        slow_exits_since_compile: usize,
        vm_helper_exits_since_compile: usize,
        property_handoffs_since_compile: usize,
        call_handoffs_since_compile: usize,
        scope_handoffs_since_compile: usize,
        native_fast_work_since_compile: usize,
        guarded_fill_seen: bool,
        call_invalidations_since_compile: usize,
        property_invalidations_since_compile: usize,
        array_invalidations_since_compile: usize,
        scope_invalidations_since_compile: usize,
        dynamic_guard_misses: usize,
        pending_dynamic_despecialize: bool,
    },
    Refused,
    Jettisoned {
        #[allow(dead_code)]
        reason: JettisonReason,
        cooldown_remaining: usize,
        recompilations: usize,
    },
    Retired {
        #[allow(dead_code)]
        reason: JettisonReason,
    },
}

#[derive(Clone, Copy, Debug)]
struct ScopeCase {
    guard: Option<capture::Guard>,
    changed: bool,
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

struct CallVariantEntry {
    dependency: Option<super::capacity::CallDependency>,
    callee_index: usize,
    identity: Option<crate::handles::Value>,
    is_bound: bool,
    new_target_identity: Option<crate::handles::Value>,
    expected_prototype: Option<crate::handles::Value>,
}

#[derive(Default)]
struct CallLinkEntry {
    policy: depth::Policy,
    route: Option<super::function::active::Route>,
    state: CallSiteState,
    variants: Vec<CallVariantEntry>,
}

/// Opt-in Baseline compiler/executor session bound to one validated [`Script`].
pub struct BaselineTier<'a> {
    script: &'a Script,
    features: CpuFeatures,
    cache: HashMap<Option<usize>, BlockSlot>,
    resident: super::capacity::Cache<Option<usize>, Body>,
    attempts_left: usize,
    block_counters: BTreeMap<Option<usize>, BlockTransitionCounters>,
    call_links: HashMap<(Option<usize>, usize), CallLinkEntry>,
    call_feedback: BTreeMap<(Option<usize>, usize), CallSiteFeedback>,
    property_caches: HashMap<(Option<usize>, usize), PropertyInlineCache>,
    property_feedback: BTreeMap<(Option<usize>, usize), PropertySiteFeedback>,
    array_profiles: HashMap<(Option<usize>, usize), ArrayAccessProfile>,
    scope_caches: HashMap<(Option<usize>, usize), ScopeInlineCache>,
    small_index_keys: Vec<Option<Arc<[u16]>>>,
    dynamic_inline_disabled: BTreeSet<Option<usize>>,
    dynamic_inline_refused: BTreeSet<(Option<usize>, usize)>,
    stats: BaselineStats,
    typed_sites: HashMap<(Option<usize>, usize), TypedSiteCache>,
    host_calls: super::HostCalls,
    scratch: FrameScratch,
    active_calls: bool,
    recursion: super::function::active::Stack,
    graph: super::function::active::graph::Graph,
    session: Rc<TierSession>,
    roots: gc::Maps,
    recovery: super::deopt::Mode,
    writes: super::deopt::WriteStats,
    weak: super::weak::CodeRoots,
    pristine_string_methods: Option<[Option<RuntimeValue>; 10]>,
}

impl<'a> BaselineTier<'a> {
    /// Create a new opt-in Baseline session for `script` with an empty code cache.
    #[must_use]
    pub fn new(script: &'a Script) -> Self {
        Self::with_limits(script, Default::default())
    }

    /// Create a new opt-in Baseline session with explicit [`CpuFeatures`]
    /// (e.g. [`CpuFeatures::baseline_sse2_only`] to test CPU fallback paths).
    #[must_use]
    pub fn with_features(script: &'a Script, features: CpuFeatures) -> Self {
        let mut tier = Self::with_limits(script, Default::default());
        tier.features = features;
        tier
    }

    /// Limits cover all published versions, including jettisoned frames
    /// still in use. On pressure the interpreter remains the fallback.
    #[must_use]
    pub fn with_limits(script: &'a Script, limits: super::capacity::Limits) -> Self {
        let session = Rc::new(TierSession::new());
        session.set_script_functions(script.function_count());
        Self {
            script,
            features: CpuFeatures::detect(),
            session,
            cache: HashMap::new(),
            resident: super::capacity::Cache::new(limits),
            attempts_left: 0,
            block_counters: BTreeMap::new(),
            active_calls: true,
            recursion: Default::default(),
            graph: Default::default(),
            call_links: HashMap::new(),
            call_feedback: BTreeMap::new(),
            property_caches: HashMap::new(),
            property_feedback: BTreeMap::new(),
            array_profiles: HashMap::new(),
            scope_caches: HashMap::new(),
            small_index_keys: vec![None; SMALL_INDEX_KEY_CACHE_LEN],
            dynamic_inline_disabled: BTreeSet::new(),
            dynamic_inline_refused: BTreeSet::new(),
            stats: BaselineStats::default(),
            typed_sites: HashMap::new(),
            host_calls: Default::default(),
            scratch: Default::default(),
            roots: gc::Maps::default(),
            recovery: Default::default(),
            writes: Default::default(),
            weak: super::weak::CodeRoots::default(),
            pristine_string_methods: None,
        }
    }

    pub fn session(&self) -> Rc<TierSession> {
        Rc::clone(&self.session)
    }

    pub fn enable_profiling(&self) {
        self.session.enable_profiling();
    }

    fn compile_profiled(
        &mut self,
        candidate: crate::compiler::BaselineCandidate<'_>,
        dynamic_callees: Option<&HashMap<usize, Vec<usize>>>,
    ) -> Result<CompiledBaselineBlock, CompileError> {
        let index = candidate.function_index();
        let start = Instant::now();
        let compiled = match dynamic_callees {
            Some(callees) => {
                compile_baseline_candidate_in_script_with_feedback(self.script, candidate, callees)
            }
            None => {
                compile_baseline_candidate_in(Some(self.script), candidate, self.features, None)
            }
        };
        let elapsed_nanos = u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX);
        self.stats.compile_nanos = self.stats.compile_nanos.saturating_add(elapsed_nanos);
        let compiled = compiled?;
        // A freshly compiled pure-leaf body is valid even when the callee's
        // own published entry is momentarily jettisoned: the planner reads the
        // current script bytecode, and these leaves have no effect boundary.
        let profile = self.session.profile();
        if profile.enabled() {
            profile.record_compile(index, elapsed_nanos, compiled.code_bytes().len());
        }
        Ok(compiled)
    }

    fn small_index_key(&mut self, index: usize) -> Arc<[u16]> {
        if let Some(cached) = &self.small_index_keys[index] {
            return Arc::clone(cached);
        }
        let encoded: Arc<[u16]> = index.to_string().encode_utf16().collect();
        self.small_index_keys[index] = Some(Arc::clone(&encoded));
        encoded
    }

    fn counters_mut(&mut self, block_id: Option<usize>) -> &mut BlockTransitionCounters {
        self.block_counters.entry(block_id).or_default()
    }

    /// Define a typed host function as a global of every run of this tier.
    ///
    /// A call from a compiled block that satisfies its signature runs the
    /// entry point at the handoff, without the VM's call dispatch. Any other
    /// call is an ordinary call: the checked entry point answers it, or it
    /// throws a TypeError. A function whose effects are unknown never runs in
    /// place. Scripts read it as `globalThis.<name>`, as the compiler only
    /// resolves names a script declares.
    pub fn install_host_function(&mut self, function: crate::domjit::HostFunction) {
        self.host_calls.functions.push(function);
    }

    /// Install a bounded scalar entry with an owner local to this tier.
    pub fn install_numeric_kernel(&mut self, kernel: crate::domjit::NumericKernel) {
        self.host_calls.kernels.push(kernel);
    }

    /// What one compiled call site has seen, by block (`None` is the script
    /// entry) and bytecode offset.
    #[must_use]
    pub fn call_cache(
        &self,
        function_index: Option<usize>,
        pc: usize,
    ) -> Option<&super::CallCache> {
        self.host_calls.site(function_index, pc)
    }

    /// What every call site's dispatch ways have done, summed; `peak_ways` is
    /// the largest of any one site.
    #[must_use]
    pub fn dispatch_stats(&self) -> crate::domjit::DispatchStats {
        self.host_calls.dispatch_stats()
    }

    /// Inspect [`Script::baseline_candidates`] and compile any hot candidate block
    /// not yet cached, returning the number of newly compiled native blocks.
    /// A batch considers at most MAX_ENTRIES hot blocks in script order.
    pub fn compile_hot_candidates(&mut self) -> usize {
        self.retire_revoked();
        let mut newly_compiled = 0usize;
        // Promote the most strongly profiled hot blocks first so the block
        // that triggered promotion reaches native code before colder ones.
        let mut candidates: Vec<_> = self.script.baseline_candidates().collect();
        candidates.sort_by_key(|candidate| std::cmp::Reverse(candidate.weight()));
        candidates.truncate(super::capacity::MAX_ENTRIES);
        for candidate in candidates {
            let id = candidate.function_index();
            if self.cache.contains_key(&id) {
                continue;
            }
            self.stats.promotion_order.push(id);
            self.stats.promotion_weights.push(candidate.weight());
            self.stats.promotion_weight = self
                .stats
                .promotion_weight
                .saturating_add(candidate.weight());
            if matches!(self.admit(candidate, None), Some(Ok(()))) {
                newly_compiled += 1;
            }
        }
        newly_compiled
    }

    /// Request compilation without waiting for warm-up. Invalid function
    /// indices, permanently retired blocks and capacity misses return None.
    pub fn compile_requested(
        &mut self,
        function_index: Option<usize>,
    ) -> Option<Result<(), CompileError>> {
        self.retire_revoked();
        match self.cache.get(&function_index) {
            Some(BlockSlot::Compiled { .. }) => Some(Ok(())),
            Some(BlockSlot::Refused) => Some(Err(self.refusal(function_index)?.clone())),
            Some(BlockSlot::Retired { .. }) => None,
            Some(BlockSlot::Jettisoned { .. }) => match self.recompile_block(function_index) {
                Ok(false) => None,
                other => Some(other.map(|_| ())),
            },
            None => {
                let candidate = self.script.baseline_candidate_for(function_index)?;
                self.admit(candidate, None)
            }
        }
    }

    /// Explicitly invalidate a block, deferring unmapping until the last lease drops,
    /// clearing its per-site inline/array/scope caches, and returning it to the interpreter.
    ///
    /// Returns `true` if a live compiled block was jettisoned.
    pub fn invalidate_block(
        &mut self,
        function_index: Option<usize>,
        reason: JettisonReason,
    ) -> bool {
        self.jettison_internal(function_index, reason, 0)
    }

    fn jettison_internal(
        &mut self,
        function_index: Option<usize>,
        reason: JettisonReason,
        cooldown: usize,
    ) -> bool {
        let Some(BlockSlot::Compiled { recompilations, .. }) = self.cache.get(&function_index)
        else {
            return false;
        };
        let recompilations = *recompilations;
        let next_slot = if recompilations >= MAX_BLOCK_RECOMPILATIONS {
            BlockSlot::Retired { reason }
        } else {
            BlockSlot::Jettisoned {
                reason,
                cooldown_remaining: cooldown,
                recompilations,
            }
        };
        self.cache.insert(function_index, next_slot);
        self.resident.remove(&function_index);
        self.forget_sites(function_index);
        self.retire_inliners(function_index, reason, cooldown);
        self.stats.jettisons += 1;
        let counters = self.counters_mut(function_index);
        counters.jettisons += 1;
        counters.last_jettison = Some(reason);
        true
    }

    fn credit_native_fast_work(&mut self, block_id: Option<usize>, amount: usize) {
        if amount == 0 {
            return;
        }
        if let Some(BlockSlot::Compiled {
            native_fast_work_since_compile,
            ..
        }) = self.cache.get_mut(&block_id)
        {
            *native_fast_work_since_compile = native_fast_work_since_compile.saturating_add(amount);
        }
    }

    fn maybe_jettison_handoff_thrash(&mut self, block_id: Option<usize>) {
        if self.session.is_requested(block_id)
            || !self.host_calls.functions.is_empty()
            || !self.host_calls.kernels.is_empty()
        {
            return;
        }
        let should_jettison = match self.cache.get(&block_id) {
            Some(BlockSlot::Compiled {
                property_handoffs_since_compile,
                call_handoffs_since_compile,
                scope_handoffs_since_compile,
                native_fast_work_since_compile,
                ..
            }) => {
                let total_handoffs = property_handoffs_since_compile
                    .saturating_add(*call_handoffs_since_compile)
                    .saturating_add(*scope_handoffs_since_compile);
                (*native_fast_work_since_compile == 0
                    && total_handoffs >= AUTO_JETTISON_ZERO_WORK_HANDOFF_THRASH)
                    || (total_handoffs >= AUTO_JETTISON_LOW_YIELD_HANDOFF_THRASH
                        && *native_fast_work_since_compile <= total_handoffs)
            }
            _ => false,
        };
        if should_jettison {
            self.jettison_internal(
                block_id,
                JettisonReason::ExcessiveSlowExits,
                JETTISON_COOLDOWN_ENTRIES,
            );
        }
    }

    fn forget_sites(&mut self, function_index: Option<usize>) {
        self.weak.forget(function_index);
        self.roots.forget(function_index);
        self.property_caches
            .retain(|(id, _), _| *id != function_index);
        self.property_feedback
            .retain(|(id, _), _| *id != function_index);
        self.typed_sites.retain(|(id, _), _| *id != function_index);
        self.array_profiles
            .retain(|(id, _), _| *id != function_index);
        self.scope_caches.retain(|(id, _), _| *id != function_index);
        self.call_links.retain(|(id, _), _| *id != function_index);
        self.call_feedback
            .retain(|(id, _), _| *id != function_index);

        // Mirror `CodeBlock::unlinkIncomingCalls`: unlink any compiled call site in another
        // block that was linked to this callee AND cascade-jettison any compiled caller that
        // transitively inlined this callee (even if the callee itself was never compiled standalone).
        if let Some(callee_idx) = function_index {
            let mut unlinked_callers: Vec<(Option<usize>, usize)> = Vec::new();
            for (&(caller_id, pc), link) in &mut self.call_links {
                if link.variants.iter().any(|v| v.callee_index == callee_idx) {
                    link.state = CallSiteState::Unlinked;
                    link.variants.clear();
                    unlinked_callers.push((caller_id, pc));
                }
            }
            for (caller_id, pc) in unlinked_callers {
                let is_construct_site = self
                    .compiled_block(caller_id)
                    .and_then(|block| block.call_site(pc))
                    .is_some_and(|site| {
                        matches!(
                            site.kind,
                            CallSiteKind::Construct | CallSiteKind::ConstructVarargs
                        )
                    });
                let fb = self.call_feedback.entry((caller_id, pc)).or_default();
                fb.state = CallSiteState::Unlinked;
                fb.targets.clear();
                fb.invalidations += 1;
                self.stats.call_ic_invalidations += 1;
                self.counters_mut(caller_id).call_ic_invalidations += 1;
                if is_construct_site {
                    self.stats.construct_ic_invalidations += 1;
                    self.counters_mut(caller_id).construct_ic_invalidations += 1;
                }
            }
        }
    }

    /// Recompile a previously jettisoned hot candidate block from current [`Script`] profiles.
    ///
    /// Returns `Ok(true)` if the block was recompiled, `Ok(false)` if it is not currently
    /// jettisoned or no hot candidate exists, or `Err(err)` if compilation was refused.
    pub fn recompile_block(&mut self, function_index: Option<usize>) -> Result<bool, CompileError> {
        let Some(BlockSlot::Jettisoned { recompilations, .. }) = self.cache.get(&function_index)
        else {
            return Ok(false);
        };
        let next_recomp = recompilations + 1;
        let Some(candidate) = self.script.hot_baseline_candidate(function_index) else {
            return Ok(false);
        };
        self.admit(candidate, Some(next_recomp))
            .transpose()
            .map(|result| result.is_some())
    }

    /// Recompile a hot block to inline newly observed monomorphic dynamic `op_call` sites
    /// guarded by zero-persistent-reference callee-identity checks.
    fn maybe_specialize_dynamic_inlines(&mut self, block_id: Option<usize>) {
        let should_despecialize = matches!(
            self.cache.get(&block_id),
            Some(BlockSlot::Compiled {
                pending_dynamic_despecialize: true,
                ..
            })
        );
        if should_despecialize {
            self.dynamic_inline_disabled.insert(block_id);
            self.jettison_internal(block_id, JettisonReason::ExcessiveCallInvalidations, 0);
            let _ = self.recompile_block(block_id);
            return;
        }
        // A specialization is optional. Keep the current publication when
        // a new version cannot coexist with its outstanding continuations.
        if self.attempts_left == 0
            || !self.resident.fits_without_eviction(Default::default())
            || self.dynamic_inline_disabled.contains(&block_id)
        {
            return;
        }
        let (old_slot_count, existing_recomp, existing_sites): (
            usize,
            usize,
            HashMap<usize, Vec<usize>>,
        ) = match self.cache.get(&block_id) {
            Some(BlockSlot::Compiled { recompilations, .. })
                if *recompilations < MAX_BLOCK_RECOMPILATIONS =>
            {
                let Some(block) = self.compiled_block(block_id) else {
                    return;
                };
                let mut sites: HashMap<usize, Vec<usize>> = HashMap::new();
                for slot in block.guarded_callee_slots() {
                    sites
                        .entry(slot.call_pc)
                        .or_default()
                        .push(slot.expected_callee_index);
                }
                for targets in sites.values_mut() {
                    targets.sort_unstable();
                    targets.dedup();
                }
                (block.guarded_callee_slots().len(), *recompilations, sites)
            }
            _ => return,
        };

        let mut dynamic_callees: HashMap<usize, Vec<usize>> = HashMap::new();
        let mut changed = false;
        for (&(caller_id, pc), link) in &self.call_links {
            if caller_id != block_id {
                continue;
            }
            if self.dynamic_inline_refused.contains(&(block_id, pc)) {
                continue;
            }
            let eligible = |variant: &CallVariantEntry| {
                !variant.is_bound
                    && variant.new_target_identity.is_none()
                    && Some(variant.callee_index) != block_id
                    && self.script.is_direct_chain_callee(variant.callee_index)
            };
            let mut targets: Vec<usize> = match link.state {
                CallSiteState::Monomorphic => {
                    let [variant] = link.variants.as_slice() else {
                        continue;
                    };
                    if !eligible(variant) {
                        continue;
                    }
                    vec![variant.callee_index]
                }
                CallSiteState::Polymorphic => {
                    if link.variants.is_empty()
                        || link.variants.len() > MAX_DYNAMIC_INLINE_TARGETS
                        || !link.variants.iter().all(eligible)
                    {
                        continue;
                    }
                    link.variants
                        .iter()
                        .map(|variant| variant.callee_index)
                        .collect()
                }
                CallSiteState::Unlinked | CallSiteState::Megamorphic => continue,
            };
            targets.sort_unstable();
            targets.dedup();
            if targets.is_empty() || targets.len() > MAX_DYNAMIC_INLINE_TARGETS {
                continue;
            }
            if self
                .script
                .block_call_target(block_id, pc)
                .is_some_and(|(_, static_idx)| static_idx.is_some())
            {
                continue;
            }
            // Recompile only when this site gains a new identity. Losing one keeps the
            // existing guarded body; repeated misses drive clean de-specialization.
            let adds_identity = existing_sites
                .get(&pc)
                .is_none_or(|existing| targets.iter().any(|t| !existing.contains(t)));
            if !adds_identity {
                continue;
            }
            let hits_ok = existing_sites.contains_key(&pc)
                || self
                    .call_feedback
                    .get(&(block_id, pc))
                    .is_some_and(|fb| fb.hits >= DYNAMIC_INLINE_SPECIALIZE_THRESHOLD);
            if !hits_ok {
                continue;
            }
            dynamic_callees.insert(pc, targets);
            changed = true;
        }
        if !changed {
            return;
        }
        let Some(candidate) = self
            .script
            .baseline_candidates()
            .into_iter()
            .find(|c| c.function_index() == block_id)
        else {
            return;
        };
        self.attempts_left -= 1;
        let Ok(compiled) = self.compile_profiled(candidate, Some(&dynamic_callees)) else {
            for &pc in dynamic_callees.keys() {
                self.dynamic_inline_refused.insert((block_id, pc));
            }
            return;
        };
        let accepted_pcs: BTreeSet<usize> = compiled
            .guarded_callee_slots()
            .iter()
            .map(|s| s.call_pc)
            .collect();
        for &pc in dynamic_callees.keys() {
            if !accepted_pcs.contains(&pc) {
                self.dynamic_inline_refused.insert((block_id, pc));
            }
        }
        if compiled.guarded_callee_slots().len() <= old_slot_count {
            return;
        }
        let next_recomp = existing_recomp + 1;
        let _ = self.admit_precompiled(candidate, Ok(compiled), Some(next_recomp), true);
    }

    /// Whether `function_index` is currently jettisoned and awaiting cooldown or recompilation.
    #[must_use]
    pub fn is_jettisoned(&self, function_index: Option<usize>) -> bool {
        matches!(
            self.cache.get(&function_index),
            Some(BlockSlot::Jettisoned { .. })
        )
    }

    /// Whether `function_index` reached the recompilation cap and retired to the interpreter.
    #[must_use]
    pub fn is_retired(&self, function_index: Option<usize>) -> bool {
        matches!(
            self.cache.get(&function_index),
            Some(BlockSlot::Retired { .. })
        )
    }

    /// Most recent jettison/retirement state for `function_index`, returning `(reason, retired)`.
    pub(crate) fn jettison_state(
        &self,
        function_index: Option<usize>,
    ) -> Option<(JettisonReason, bool)> {
        match self.cache.get(&function_index) {
            Some(BlockSlot::Jettisoned { reason, .. }) => Some((*reason, false)),
            Some(BlockSlot::Retired { reason }) => Some((*reason, true)),
            _ => None,
        }
    }

    /// Look up the compiled native block for `function_index` (`None` = script entry).
    #[must_use]
    pub fn compiled_block(&self, function_index: Option<usize>) -> Option<&CompiledBaselineBlock> {
        self.resident.get(&function_index)?.as_ref().ok()
    }

    /// Look up why `function_index` was refused compilation, if it was attempted and refused.
    #[must_use]
    pub fn refusal(&self, function_index: Option<usize>) -> Option<&CompileError> {
        self.resident.get(&function_index)?.as_ref().err()
    }

    /// Per-block transition, cache, invalidation, and recompilation counters for `function_index`.
    #[must_use]
    pub fn block_stats(&self, function_index: Option<usize>) -> Option<&BlockTransitionCounters> {
        self.block_counters.get(&function_index)
    }

    /// All recorded per-block transition counters in deterministic block order.
    #[must_use]
    pub const fn all_block_stats(&self) -> &BTreeMap<Option<usize>, BlockTransitionCounters> {
        &self.block_counters
    }

    /// Per-call-site callee feedback for `(function_index, pc)`.
    #[must_use]
    pub fn call_site_feedback(
        &self,
        function_index: Option<usize>,
        pc: usize,
    ) -> Option<&CallSiteFeedback> {
        self.call_feedback.get(&(function_index, pc))
    }

    /// All recorded per-call-site feedback snapshots in deterministic `(block_id, pc)` order.
    #[must_use]
    pub const fn all_call_site_feedback(
        &self,
    ) -> &BTreeMap<(Option<usize>, usize), CallSiteFeedback> {
        &self.call_feedback
    }

    /// Per-property-site cache feedback for `(function_index, pc)`.
    #[must_use]
    pub fn property_site_feedback(
        &self,
        function_index: Option<usize>,
        pc: usize,
    ) -> Option<&PropertySiteFeedback> {
        self.property_feedback.get(&(function_index, pc))
    }

    /// All recorded per-property-site feedback snapshots in deterministic `(block_id, pc)` order.
    #[must_use]
    pub const fn all_property_site_feedback(
        &self,
    ) -> &BTreeMap<(Option<usize>, usize), PropertySiteFeedback> {
        &self.property_feedback
    }

    /// Accumulated compilation and native execution statistics for this session.
    #[must_use]
    pub const fn stats(&self) -> &BaselineStats {
        &self.stats
    }

    /// Materialized root recovery and conservative fallback counts.
    #[must_use]
    pub const fn root_stats(&self) -> &RootStats {
        &self.roots.stats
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
        self.begin_session();
        let result = self.script.run_with_baseline(budget, print, self);
        self.finish_session();
        result
    }

    /// Start one VM run with the same bounded compilation budget as a manual
    /// Baseline session. Used by a composite hook that owns the single VM run.
    pub(crate) fn begin_session(&mut self) {
        // Each execution has a new realm. Guard identities are not
        // transferable, even when shapes or frame indices happen to match.
        // Count discarded guards here instead of waiting for a later
        // lookup to notice that its shape graph has changed.
        for ((id, _), cache) in self.property_caches.drain() {
            if cache.case_count() > 0 {
                self.stats.property_cache_invalidations += 1;
                self.block_counters
                    .entry(id)
                    .or_default()
                    .property_cache_invalidations += 1;
            }
        }
        for ((id, _), cache) in self.scope_caches.drain() {
            let count = cache.cases.len();
            self.stats.scope_cache_invalidations += count;
            self.block_counters
                .entry(id)
                .or_default()
                .scope_cache_invalidations += count;
        }
        // Only verified code-to-code dependencies cross realm boundaries.
        // Drop every object identity and all bound/construct variants.
        self.call_links.retain(|_, link| {
            if link.variants.is_empty()
                || !link.variants.iter().all(|v| {
                    !v.is_bound
                        && v.new_target_identity.is_none()
                        && v.dependency.as_ref().is_some_and(|edge| edge.is_valid())
                })
            {
                return false;
            }
            for v in &mut link.variants {
                v.identity = None;
            }
            true
        });
        self.typed_sites.clear();
        self.weak = Default::default();
        self.retire_revoked();
        self.attempts_left = self
            .resident
            .limits()
            .entries
            .saturating_mul(2)
            .clamp(32, super::capacity::MAX_ENTRIES);
    }

    /// Drop run-local weak state after the VM returns. Generated code and
    /// transition counters stay resident for the next run, matching a manual
    /// Baseline session.
    pub(crate) fn finish_session(&mut self) {
        self.weak = Default::default();
        self.retire_revoked();
    }
}

#[derive(Default, Clone, Copy)]
struct PublicationOutcome {
    sites: usize,
    hits: usize,
    misses: usize,
    skips: usize,
    invalidations: usize,
    store_sites: usize,
    store_hits: usize,
    store_misses: usize,
}

impl BaselineTier<'_> {
    /// Reads the already validated own-slot values for every inlinable site
    /// against the current receiver and current site cache into `out` (reusing
    /// its allocation). Nothing is learned or mutated, and a site that no
    /// longer matches simply does not publish.
    #[allow(clippy::too_many_arguments)]
    fn fill_fast_property_publications(
        property_caches: &mut HashMap<(Option<usize>, usize), PropertyInlineCache>,
        weak: &mut super::weak::CodeRoots,
        watch: Option<super::capacity::Watchpoint>,
        block_id: Option<usize>,
        locals: &[RuntimeValue],
        arguments: &[RuntimeValue],
        compiled: &CompiledBaselineBlock,
        realm: &std::rc::Rc<Realm>,
        out: &mut Vec<Option<super::property_fast::FastPropertyPublication>>,
    ) -> PublicationOutcome {
        out.clear();
        let sites = compiled.fast_property_sites();
        let slots = compiled.fast_property_slot_count();
        if sites.is_empty() || slots == 0 {
            return PublicationOutcome::default();
        }
        let allow_proto_or_absent = !compiled.has_fast_property_stores();
        out.resize_with(slots, || None);
        let mut seen = [false; super::property_fast::MAX_FAST_PROPERTY_SITES];
        let mut outcome = PublicationOutcome::default();
        for site in sites {
            if site.index >= seen.len() || seen[site.index] {
                continue;
            }
            seen[site.index] = true;
            outcome.sites += 1;
            let Some((base_vreg, base)) = site.base_sources.iter().copied().find_map(|vreg| {
                let value = read_vreg(vreg, locals, arguments, &[])?;
                matches!(value, RuntimeValue::Object(_)).then_some((vreg, value))
            }) else {
                outcome.skips += 1;
                continue;
            };
            let Some(cache) = property_caches.get_mut(&(block_id, site.pc)) else {
                outcome.skips += 1;
                continue;
            };
            if let Some(key_id) = site.mutable_key_id {
                let RuntimeValue::Object(obj) = base else {
                    outcome.skips += 1;
                    continue;
                };
                if obj.has_array_storage() {
                    outcome.skips += 1;
                    continue;
                }
                if site.store.is_some() {
                    if cache.kind() != AccessKind::Put || cache.key() != &site.key {
                        outcome.skips += 1;
                        continue;
                    }
                    if cache.case_count() == 0 || cache.is_megamorphic() {
                        outcome.misses += 1;
                        continue;
                    }
                    let plan = realm.own_receiver_store_plan(base, cache).ok().flatten();
                    let value = if plan.is_some() {
                        realm.own_receiver_snapshot(base, cache).ok().flatten()
                    } else {
                        None
                    };
                    if let (Some(hit), Some(value)) = (plan, value) {
                        outcome.hits += 1;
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
                    } else {
                        outcome.misses += 1;
                    }
                } else {
                    if cache.kind() != AccessKind::Get || cache.key() != &site.key {
                        outcome.skips += 1;
                        continue;
                    }
                    if cache.case_count() == 0 || cache.is_megamorphic() {
                        outcome.misses += 1;
                        continue;
                    }
                    let value = realm.own_receiver_snapshot(base, cache).ok().flatten();
                    if let Some(value) = value {
                        outcome.hits += 1;
                        out[site.index] = Some(super::property_fast::FastPropertyPublication {
                            index: site.index,
                            base: base_vreg,
                            value,
                            store: None,
                            mutable_key_id: Some(key_id),
                        });
                    } else {
                        outcome.misses += 1;
                    }
                }
                continue;
            }
            if site.store.is_some() {
                outcome.store_sites += 1;
                if cache.kind() != AccessKind::Put || cache.key() != &site.key {
                    outcome.skips += 1;
                    continue;
                }
                if cache.case_count() == 0 || cache.is_megamorphic() {
                    outcome.misses += 1;
                    outcome.store_misses += 1;
                    continue;
                }
                let plan = realm.own_receiver_store_plan(base, cache).ok().flatten();
                if let Some(hit) = plan {
                    outcome.hits += 1;
                    outcome.store_hits += 1;
                    out[site.index] = Some(super::property_fast::FastPropertyPublication {
                        index: site.index,
                        base: base_vreg,
                        value: RuntimeValue::Scalar(crate::values::ValueBits::UNDEFINED),
                        store: Some(super::property_fast::FastStoreProof {
                            base: base.clone(),
                            hit,
                        }),
                        mutable_key_id: None,
                    });
                } else {
                    outcome.misses += 1;
                    outcome.store_misses += 1;
                }
                continue;
            }
            if cache.kind() != AccessKind::Get || cache.key() != &site.key {
                outcome.skips += 1;
                continue;
            }
            if cache.case_count() == 0 || cache.is_megamorphic() {
                outcome.misses += 1;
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
                        outcome.invalidations += 1;
                    }
                    (!invalidated).then_some(hit).flatten()
                });
            if let Some(value) = value {
                outcome.hits += 1;
                out[site.index] = Some(super::property_fast::FastPropertyPublication {
                    index: site.index,
                    base: base_vreg,
                    value,
                    store: None,
                    mutable_key_id: None,
                });
            } else {
                outcome.misses += 1;
            }
        }
        outcome
    }
}

impl BaselineTier<'_> {
    #[allow(clippy::too_many_arguments)]
    fn run_frame(
        &mut self,
        block_id: Option<usize>,
        entry: EntryKind,
        limits: ChainLimits,
        mut frame: NativeFrame<'_>,
        budget: usize,
        realm: Option<&Rc<Realm>>,
        global_scope_mask: u64,
        parked: &mut super::function::active::Exits,
    ) -> Option<Result<NativeExecution, ExecError>> {
        let prior = frame.pending.take();
        if self.resident.contains_key(&block_id) && self.resident.get(&block_id).is_none() {
            self.roots.stats.revoked_entries += 1;
            return None;
        }
        let fresh = matches!(entry, EntryKind::FunctionEntry | EntryKind::OsrLoop(_));
        if fresh {
            self.ensure(block_id);
        }
        // Handle jettison cooldown & automatic recompilation on fresh entry/OSR;
        // continuation resumes on a jettisoned/retired block fall back cleanly to the interpreter.
        if let Some(BlockSlot::Jettisoned {
            cooldown_remaining, ..
        }) = self.cache.get_mut(&block_id)
        {
            if matches!(entry, EntryKind::FunctionEntry | EntryKind::OsrLoop(_)) {
                if *cooldown_remaining > 0 {
                    *cooldown_remaining -= 1;
                    return None;
                }
                // A pinned retired caller can temporarily prevent admission.
                // Charge retries to the same bounded work as cold misses.
                if self.attempts_left == 0 {
                    return None;
                }
                self.attempts_left -= 1;
                if !matches!(self.recompile_block(block_id), Ok(true)) {
                    return None;
                }
            } else {
                return None;
            }
        }
        let lease = if fresh && prior.is_none() {
            self.compiled_block(block_id)?;
            self.resident.pin(&block_id)?
        } else {
            self.resume_frame(block_id, entry, prior?)?
        };
        let compiled = lease.enter()?.as_ref().ok()?;
        if !self.inline_valid(compiled) || !chain::fits(compiled, limits) {
            return None;
        }
        self.scratch.inlined = 0;
        match entry {
            EntryKind::FunctionEntry => {}
            EntryKind::OsrLoop(offset) => {
                if !compiled.has_osr_offset(offset) {
                    return None;
                }
            }
            EntryKind::CallResume(resume_pc) => {
                if !compiled.has_call_resume_offset(resume_pc) {
                    return None;
                }
            }
            EntryKind::PropertyResume(resume_pc) => {
                if !compiled.has_property_resume_offset(resume_pc) {
                    return None;
                }
            }
            EntryKind::ScopeResume(resume_pc) => {
                if !compiled.has_scope_resume_offset(resume_pc) {
                    return None;
                }
            }
            EntryKind::SlowResume(resume_pc) => {
                if !compiled.has_slow_resume_offset(resume_pc) {
                    return None;
                }
            }
        }
        let result = if let Some(done) = parked.pop_front() {
            if Some(done.id) != block_id
                || done.budget != budget
                || !matches!(entry, EntryKind::FunctionEntry)
                || done.version != lease.version()
                || done.nargs != frame.arguments.len()
                || done.bank.len() != frame.locals.len() + frame.arguments.len()
            {
                return Some(Err(ExecError::ChainTransfer));
            }
            self.restore_child(block_id, &mut frame, done)
        } else {
            // A straight-line single-site caller cannot call again after
            // this resume. Avoid rebuilding a batch just to return once.
            let profiling = self.session.profile().enabled();
            let osr_pre_start =
                (profiling && matches!(entry, EntryKind::OsrLoop(_))).then(Instant::now);
            self.scratch.profile_timings = profiling;
            self.scratch.native_hits = 0;
            self.scratch.store_replays = 0;
            self.scratch.property_cell_gets = 0;
            self.scratch.property_cell_stores = 0;
            self.scratch.property_cell_write_backs = 0;
            let outcome = if let Some(r) = realm {
                let watch = self.resident.watchpoint(&block_id);
                Self::fill_fast_property_publications(
                    &mut self.property_caches,
                    &mut self.weak,
                    watch,
                    block_id,
                    frame.locals,
                    frame.arguments,
                    compiled,
                    r,
                    &mut self.scratch.publications,
                )
            } else {
                self.scratch.publications.clear();
                PublicationOutcome::default()
            };
            let mut window = if matches!(entry, EntryKind::CallResume(_))
                && compiled.osr_bytecode_offset().is_none()
                && compiled.single_call().is_some()
            {
                None
            } else {
                self.window(block_id, &lease, &frame, limits)
            };
            let osr_pre_nanos = osr_pre_start.map_or(0, |start| {
                u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX)
            });
            self.scratch.math_intrinsic_hits = 0;
            self.scratch.math_lookup_hits = 0;
            self.scratch.math_scope_hits = 0;
            self.scratch.math_scope_fallbacks = 0;
            let result = self.dispatch_exit(
                compiled,
                block_id,
                entry,
                &mut frame,
                budget,
                realm,
                global_scope_mask,
                window.as_mut(),
            );
            if profiling {
                let profile = self.session.profile();
                if matches!(entry, EntryKind::OsrLoop(_)) {
                    profile.record_osr_entry_nanos(
                        block_id,
                        osr_pre_nanos.saturating_add(self.scratch.entry_setup_nanos),
                    );
                }
                profile.record_native_exec_nanos(block_id, self.scratch.native_call_nanos);
            }
            self.stats.math_intrinsic_hits = self.stats.math_intrinsic_hits.saturating_add(
                usize::try_from(self.scratch.math_intrinsic_hits).unwrap_or(usize::MAX),
            );
            self.stats.math_lookup_hits = self.stats.math_lookup_hits.saturating_add(
                usize::try_from(self.scratch.math_lookup_hits).unwrap_or(usize::MAX),
            );
            self.stats.math_scope_hits = self.stats.math_scope_hits.saturating_add(
                usize::try_from(self.scratch.math_scope_hits).unwrap_or(usize::MAX),
            );
            self.stats.math_scope_fallbacks = self.stats.math_scope_fallbacks.saturating_add(
                usize::try_from(self.scratch.math_scope_fallbacks).unwrap_or(usize::MAX),
            );
            self.stats.property_publication_sites += outcome.sites;
            self.stats.property_publication_hits += outcome.hits;
            self.stats.property_publication_misses += outcome.misses;
            self.stats.property_publication_skips += outcome.skips;
            if outcome.invalidations > 0 {
                self.stats.property_cache_invalidations += outcome.invalidations;
                self.counters_mut(block_id).property_cache_invalidations += outcome.invalidations;
            }
            self.stats.property_store_sites += outcome.store_sites;
            self.stats.property_store_hits += outcome.store_hits;
            self.stats.property_store_misses += outcome.store_misses;
            let store_replays = self.scratch.store_replays as usize;
            let cell_gets = self.scratch.property_cell_gets as usize;
            let cell_stores = self.scratch.property_cell_stores as usize;
            let cell_write_backs = self.scratch.property_cell_write_backs as usize;
            self.stats.property_store_replays += store_replays;
            self.stats.property_cell_gets += cell_gets;
            self.stats.property_cell_stores += cell_stores;
            self.stats.property_cell_write_backs += cell_write_backs;
            let native_hits = (self.scratch.native_hits as usize)
                .saturating_add(store_replays)
                .saturating_add(cell_gets)
                .saturating_add(cell_stores);
            if native_hits > 0 {
                self.stats.property_cache_hits += native_hits;
                self.stats.property_cache_fast_hits += native_hits;
                let counters = self.counters_mut(block_id);
                counters.property_cache_hits += native_hits;
                counters.property_cache_fast_hits += native_hits;
            }
            if let Some(active) = window {
                *parked = self.finish_window(block_id, active);
            }
            result
        };
        self.roots.stats.bridge_growths = self.scratch.growths;
        self.roots.stats.borrowed_inputs = self.scratch.borrowed_inputs;
        self.roots.stats.output_clones = self.scratch.output_clones;
        self.roots.stats.scratch_bytes =
            self.scratch.retained() + self.recursion.retained() + self.graph.bytes();
        let typed_stats = compiled.take_typed_stats();
        let array_stats = compiled.take_array_stats();
        let entry_fast_work = (self.scratch.native_hits as usize)
            .saturating_add(self.scratch.store_replays as usize)
            .saturating_add(self.scratch.property_cell_gets as usize)
            .saturating_add(self.scratch.property_cell_stores as usize)
            .saturating_add(self.scratch.inlined)
            .saturating_add(usize::try_from(self.scratch.math_intrinsic_hits).unwrap_or(usize::MAX))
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
        if entry_fast_work > 0
            && let Some(BlockSlot::Compiled {
                native_fast_work_since_compile,
                ..
            }) = self.cache.get_mut(&block_id)
        {
            *native_fast_work_since_compile =
                native_fast_work_since_compile.saturating_add(entry_fast_work);
        }
        self.stats.typed_native.absorb(typed_stats);
        if self.scratch.inlined != 0 {
            let n = self.scratch.inlined;
            self.stats.inlined_call_hits += n;
            self.counters_mut(block_id).inlined_call_hits += n;
        }
        self.stats.array_native.absorb(array_stats);
        if let Ok(exit) = &result {
            self.roots.exit(
                block_id,
                exit,
                &mut frame,
                &self.scratch,
                compiled.fast_base_locals(),
                compiled.fast_base_args(),
            );
        }
        match entry {
            EntryKind::FunctionEntry => {
                self.stats.native_entries += 1;
                self.session.profile().record_entry(block_id, false);
                self.counters_mut(block_id).entries += 1;
            }
            EntryKind::OsrLoop(_) => {
                self.stats.native_osr_entries += 1;
                self.session.profile().record_entry(block_id, true);
                self.counters_mut(block_id).osr_entries += 1;
            }
            EntryKind::CallResume(_) => {
                self.stats.native_call_resumes += 1;
                self.counters_mut(block_id).call_resumes += 1;
            }
            EntryKind::PropertyResume(_) => {
                self.stats.native_property_resumes += 1;
                self.counters_mut(block_id).property_resumes += 1;
            }
            EntryKind::ScopeResume(_) => {
                self.stats.native_scope_resumes += 1;
                self.counters_mut(block_id).scope_resumes += 1;
            }
            EntryKind::SlowResume(_) => {
                self.stats.native_slow_resumes += 1;
                self.counters_mut(block_id).slow_resumes += 1;
            }
        }
        match &result {
            Ok(NativeExecution::Return { .. }) => {
                self.stats.native_returns += 1;
                self.session.profile().record_return(block_id);
                self.counters_mut(block_id).returns += 1;
            }
            Ok(NativeExecution::CallHandoff { pc, .. }) => {
                self.stats.native_call_handoffs += 1;
                self.session
                    .profile()
                    .record_handoff(block_id, *pc, HandoffKind::Call);
                self.counters_mut(block_id).call_handoffs += 1;
                if let Some(BlockSlot::Compiled {
                    call_handoffs_since_compile,
                    ..
                }) = self.cache.get_mut(&block_id)
                {
                    *call_handoffs_since_compile = call_handoffs_since_compile.saturating_add(1);
                }
                self.maybe_jettison_handoff_thrash(block_id);
            }
            Ok(NativeExecution::PropertyHandoff { pc, kind, .. }) => {
                self.stats.native_property_handoffs += 1;
                self.session
                    .profile()
                    .record_handoff(block_id, *pc, HandoffKind::Property);
                self.counters_mut(block_id).property_handoffs += 1;
                let fb = self.property_feedback.entry((block_id, *pc)).or_default();
                fb.kind = Some(*kind);
                fb.handoffs += 1;
                if let Some(BlockSlot::Compiled {
                    property_handoffs_since_compile,
                    ..
                }) = self.cache.get_mut(&block_id)
                {
                    *property_handoffs_since_compile =
                        property_handoffs_since_compile.saturating_add(1);
                }
                self.maybe_jettison_handoff_thrash(block_id);
            }
            Ok(NativeExecution::ScopeHandoff { pc, .. }) => {
                self.stats.native_scope_handoffs += 1;
                self.session
                    .profile()
                    .record_handoff(block_id, *pc, HandoffKind::Scope);
                self.counters_mut(block_id).scope_handoffs += 1;
                if let Some(BlockSlot::Compiled {
                    scope_handoffs_since_compile,
                    ..
                }) = self.cache.get_mut(&block_id)
                {
                    *scope_handoffs_since_compile = scope_handoffs_since_compile.saturating_add(1);
                }
                self.maybe_jettison_handoff_thrash(block_id);
            }
            Ok(NativeExecution::SlowExit { pc, reason, .. }) => {
                self.stats.slow_exits += 1;
                self.session.profile().record_exit(block_id, *pc, *reason);
                self.session.profile().record_fallback(block_id);
                self.stats.last_slow_exit = Some((block_id, *pc, *reason));
                self.counters_mut(block_id).slow_exits += 1;
                if *reason == SlowExitReason::VmHelper {
                    if !self.session.is_requested(block_id)
                        && let Some(BlockSlot::Compiled {
                            vm_helper_exits_since_compile,
                            guarded_fill_seen,
                            property_handoffs_since_compile,
                            call_handoffs_since_compile,
                            native_fast_work_since_compile,
                            ..
                        }) = self.cache.get_mut(&block_id)
                    {
                        *vm_helper_exits_since_compile =
                            vm_helper_exits_since_compile.saturating_add(1);
                        let combined_handoffs = property_handoffs_since_compile
                            .saturating_add(*call_handoffs_since_compile);
                        let limit = if *guarded_fill_seen {
                            GUARDED_FILL_WINDOW
                        } else {
                            AUTO_JETTISON_VM_HELPER_THRASH
                        };
                        if *native_fast_work_since_compile == 0
                            && *vm_helper_exits_since_compile >= limit
                            && combined_handoffs >= *vm_helper_exits_since_compile
                        {
                            self.jettison_internal(
                                block_id,
                                JettisonReason::ExcessiveSlowExits,
                                JETTISON_COOLDOWN_ENTRIES,
                            );
                        }
                    }
                } else if !matches!(
                    reason,
                    SlowExitReason::Throw
                        | SlowExitReason::ThrowStaticError
                        | SlowExitReason::NonScalarPredicate
                ) && let Some(BlockSlot::Compiled {
                    slow_exits_since_compile,
                    ..
                }) = self.cache.get_mut(&block_id)
                {
                    *slow_exits_since_compile += 1;
                    if *slow_exits_since_compile >= AUTO_JETTISON_SLOW_EXITS {
                        self.jettison_internal(
                            block_id,
                            JettisonReason::ExcessiveSlowExits,
                            JETTISON_COOLDOWN_ENTRIES,
                        );
                    }
                }
            }
            Ok(NativeExecution::BudgetExceeded { .. }) => {
                self.stats.budget_exits += 1;
                self.session.profile().record_budget_exit(block_id);
                self.counters_mut(block_id).budget_exits += 1;
            }
            Err(_) => {}
        }
        let resume = match &result {
            Ok(NativeExecution::CallHandoff { resume_pc, .. }) => {
                Some(EntryKind::CallResume(*resume_pc))
            }
            Ok(NativeExecution::PropertyHandoff { resume_pc, .. }) => {
                Some(EntryKind::PropertyResume(*resume_pc))
            }
            Ok(NativeExecution::ScopeHandoff { resume_pc, .. }) => {
                Some(EntryKind::ScopeResume(*resume_pc))
            }
            Ok(NativeExecution::SlowExit { pc, .. }) => self
                .slow_resume_offset(block_id, *pc)
                .map(EntryKind::SlowResume),
            _ => None,
        };
        if let Some(resume) = resume {
            *frame.pending = Some(FrameLease::new(lease, resume));
        }
        Some(result)
    }
}

impl BaselineHook for BaselineTier<'_> {
    fn math_global_scope_slots(
        &self,
        block_id: Option<usize>,
    ) -> &[(u32, usize, super::ScopeProvenance)] {
        self.compiled_block(block_id)
            .map_or(&[], CompiledBaselineBlock::math_global_scope_slots)
    }

    fn host_functions(&self) -> Vec<crate::domjit::HostFunction> {
        self.host_calls.functions.clone()
    }

    fn numeric_kernels(&self) -> Vec<crate::domjit::NumericKernel> {
        self.host_calls.kernels.clone()
    }

    fn record_direct_stats(&mut self, stats: crate::domjit::DirectStats) {
        self.stats.host_calls = stats;
        let (settled, declined) = self.host_calls.totals();
        self.stats.host_call_fast_paths = settled;
        self.stats.host_call_declines = declined;
    }

    fn host_calls(&mut self) -> Option<&mut super::HostCalls> {
        Some(&mut self.host_calls)
    }

    fn bind_script_call(
        &mut self,
        caller: Option<usize>,
        resume: usize,
        index: usize,
        lease: &mut FrameLease,
    ) {
        self.guard_resolved_target(caller, resume, index, lease);
    }

    fn try_execute_chained(
        &mut self,
        block_id: Option<usize>,
        entry: EntryKind,
        frame: NativeFrame<'_>,
        budget: usize,
        limits: ChainLimits,
        realm: Option<&Rc<Realm>>,
        global_scope_mask: u64,
    ) -> Option<Result<ChainExecution, ExecError>> {
        // Specialize freshly gained dynamic callee identities on a clean root
        // entry only. A suspended pin is never replaced mid-continuation.
        // Explicitly requested blocks keep their published version so code
        // watchpoints and the active-window path remain stable; only hot
        // blocks are re-specialized.
        if entry == EntryKind::FunctionEntry
            && frame.pending.is_none()
            && !self.session.is_requested(block_id)
        {
            self.maybe_specialize_dynamic_inlines(block_id);
        }
        self.dispatch_chain(
            block_id,
            entry,
            frame,
            budget,
            limits,
            realm,
            global_scope_mask,
        )
    }
    fn observe_ineligible(&mut self, id: Option<usize>) {
        self.record_static_refusal(id);
    }

    fn tier_session(&self) -> Option<Rc<TierSession>> {
        Some(self.session())
    }

    fn call_site_info(&self, block_id: Option<usize>, pc: usize) -> Option<CallSiteInfo> {
        let site = self.compiled_block(block_id)?.call_site(pc)?;
        Some(CallSiteInfo {
            kind: site.kind,
            dst_local: site.dst_local,
            callee_raw_reg: site.callee_raw_reg,
            arg_count_including_this: site.arg_count_including_this,
            this_local: site.this_local,
            receiver_raw_reg: site.receiver_raw_reg,
            args_raw_reg: site.args_raw_reg,
            resume_pc: site.resume_pc,
        })
    }

    fn try_call_fast_path(
        &mut self,
        block_id: Option<usize>,
        pc: usize,
        observed: ObservedCallCallee,
    ) -> bool {
        let Some(site_kind) = self
            .compiled_block(block_id)
            .and_then(|block| block.call_site(pc))
            .map(|site| site.kind)
        else {
            return false;
        };
        let is_construct_site = matches!(
            site_kind,
            CallSiteKind::Construct | CallSiteKind::ConstructVarargs
        );
        let is_varargs_site = matches!(
            site_kind,
            CallSiteKind::CallVarargs | CallSiteKind::ConstructVarargs
        );
        let is_bound_obs = matches!(
            observed,
            ObservedCallCallee::BoundScript { .. }
                | ObservedCallCallee::BoundConstructScript { .. }
                | ObservedCallCallee::BoundUnsupported
        );
        if observed == ObservedCallCallee::VarargsSlowPath {
            let fb = self.call_feedback.entry((block_id, pc)).or_default();
            fb.misses += 1;
            self.stats.call_ic_misses += 1;
            self.counters_mut(block_id).call_ic_misses += 1;
            if is_construct_site {
                self.stats.construct_ic_misses += 1;
                self.counters_mut(block_id).construct_ic_misses += 1;
            }
            if is_varargs_site {
                self.stats.varargs_call_misses += 1;
                self.counters_mut(block_id).varargs_call_misses += 1;
            }
            return false;
        }
        let mut hit = false;
        let mut polymorphic_hit = false;
        let mut invalidated_now = false;
        let (new_state, new_targets) = {
            let link = self.call_links.entry((block_id, pc)).or_default();
            match observed {
                ObservedCallCallee::VarargsSlowPath => unreachable!(),
                ObservedCallCallee::Unsupported
                | ObservedCallCallee::BoundUnsupported
                | ObservedCallCallee::ConstructPrototypeInvalidated => {
                    if matches!(
                        link.state,
                        CallSiteState::Monomorphic | CallSiteState::Polymorphic
                    ) {
                        link.state = CallSiteState::Unlinked;
                        link.variants.clear();
                        invalidated_now = true;
                    }
                }
                ObservedCallCallee::DirectScript { callee_index }
                | ObservedCallCallee::ClosureScript { callee_index, .. }
                | ObservedCallCallee::BoundScript { callee_index, .. } => {
                    let (observed_id, is_bound) = match observed {
                        ObservedCallCallee::ClosureScript { identity, .. } => {
                            (Some(identity), false)
                        }
                        ObservedCallCallee::BoundScript { bound_identity, .. } => {
                            (Some(bound_identity), true)
                        }
                        _ => (None, false),
                    };
                    match link.state {
                        CallSiteState::Unlinked => {
                            // Cold link: record monomorphic callee feedback and let the VM
                            // perform the first invocation (mirrors `operationLinkCall`).
                            link.state = CallSiteState::Monomorphic;
                            link.variants.clear();
                            link.variants.push(CallVariantEntry {
                                dependency: None,
                                callee_index,
                                identity: observed_id,
                                is_bound,
                                new_target_identity: None,
                                expected_prototype: None,
                            });
                        }
                        CallSiteState::Monomorphic => {
                            if let Some(variant) = link.variants.first_mut()
                                && variant.callee_index == callee_index
                                && variant.is_bound == is_bound
                                && variant.new_target_identity.is_none()
                            {
                                if variant.identity.is_some() && variant.identity != observed_id {
                                    // Multiple closure or bound instances of the same target
                                    // script function share one monomorphic `callee_index` guard.
                                    variant.identity = None;
                                }
                                hit = true;
                            } else {
                                // Promote from monomorphic to guarded polymorphic dispatch
                                // (mirrors `PolymorphicCallStubRoutine` variant expansion).
                                link.state = CallSiteState::Polymorphic;
                                link.variants.push(CallVariantEntry {
                                    dependency: None,
                                    callee_index,
                                    identity: observed_id,
                                    is_bound,
                                    new_target_identity: None,
                                    expected_prototype: None,
                                });
                            }
                        }
                        CallSiteState::Polymorphic => {
                            if let Some(variant) = link.variants.iter_mut().find(|v| {
                                v.callee_index == callee_index
                                    && v.is_bound == is_bound
                                    && v.new_target_identity.is_none()
                            }) {
                                if variant.identity.is_some() && variant.identity != observed_id {
                                    variant.identity = None;
                                }
                                hit = true;
                                polymorphic_hit = true;
                            } else if link.variants.len() < MAX_POLYMORPHIC_CALL_VARIANTS {
                                link.variants.push(CallVariantEntry {
                                    dependency: None,
                                    callee_index,
                                    identity: observed_id,
                                    is_bound,
                                    new_target_identity: None,
                                    expected_prototype: None,
                                });
                            } else {
                                // Exceeded polymorphic variant cap: transition to Megamorphic
                                // and fall back cleanly to the VM call dispatcher.
                                link.state = CallSiteState::Megamorphic;
                                link.variants.clear();
                                invalidated_now = true;
                            }
                        }
                        CallSiteState::Megamorphic => {}
                    }
                }
                ObservedCallCallee::ConstructScript {
                    callee_index,
                    callee_identity,
                    new_target_identity,
                    prototype_identity,
                }
                | ObservedCallCallee::BoundConstructScript {
                    callee_index,
                    bound_identity: callee_identity,
                    new_target_identity,
                    prototype_identity,
                } => {
                    let is_bound =
                        matches!(observed, ObservedCallCallee::BoundConstructScript { .. });
                    match link.state {
                        CallSiteState::Unlinked => {
                            link.state = CallSiteState::Monomorphic;
                            link.variants.clear();
                            link.variants.push(CallVariantEntry {
                                dependency: None,
                                callee_index,
                                identity: Some(callee_identity),
                                is_bound,
                                new_target_identity: Some(new_target_identity),
                                expected_prototype: Some(prototype_identity),
                            });
                        }
                        CallSiteState::Monomorphic => {
                            if let Some(variant) = link.variants.first_mut()
                                && variant.callee_index == callee_index
                                && variant.is_bound == is_bound
                                && variant.new_target_identity == Some(new_target_identity)
                            {
                                if variant.expected_prototype == Some(prototype_identity) {
                                    if variant.identity.is_some()
                                        && variant.identity != Some(callee_identity)
                                    {
                                        variant.identity = None;
                                    }
                                    hit = true;
                                } else {
                                    // Prototype watch/guard fired: `new.target.prototype` mutated.
                                    link.state = CallSiteState::Unlinked;
                                    link.variants.clear();
                                    invalidated_now = true;
                                }
                            } else {
                                link.state = CallSiteState::Polymorphic;
                                link.variants.push(CallVariantEntry {
                                    dependency: None,
                                    callee_index,
                                    identity: Some(callee_identity),
                                    is_bound,
                                    new_target_identity: Some(new_target_identity),
                                    expected_prototype: Some(prototype_identity),
                                });
                            }
                        }
                        CallSiteState::Polymorphic => {
                            if let Some(variant) = link.variants.iter_mut().find(|v| {
                                v.callee_index == callee_index
                                    && v.is_bound == is_bound
                                    && v.new_target_identity == Some(new_target_identity)
                            }) {
                                if variant.expected_prototype == Some(prototype_identity) {
                                    if variant.identity.is_some()
                                        && variant.identity != Some(callee_identity)
                                    {
                                        variant.identity = None;
                                    }
                                    hit = true;
                                    polymorphic_hit = true;
                                } else {
                                    link.state = CallSiteState::Unlinked;
                                    link.variants.clear();
                                    invalidated_now = true;
                                }
                            } else if link.variants.len() < MAX_POLYMORPHIC_CALL_VARIANTS {
                                link.variants.push(CallVariantEntry {
                                    dependency: None,
                                    callee_index,
                                    identity: Some(callee_identity),
                                    is_bound,
                                    new_target_identity: Some(new_target_identity),
                                    expected_prototype: Some(prototype_identity),
                                });
                            } else {
                                link.state = CallSiteState::Megamorphic;
                                link.variants.clear();
                                invalidated_now = true;
                            }
                        }
                        CallSiteState::Megamorphic => {}
                    }
                }
            }
            (
                link.state,
                link.variants.iter().map(|v| v.callee_index).collect(),
            )
        };

        let fb = self.call_feedback.entry((block_id, pc)).or_default();
        fb.state = new_state;
        fb.targets = new_targets;
        if invalidated_now {
            fb.invalidations += 1;
        }
        if hit {
            fb.hits += 1;
            if polymorphic_hit {
                fb.polymorphic_hits += 1;
            }
        } else {
            fb.misses += 1;
        }

        // Track callee-identity guard misses on monomorphically specialized dynamic inline sites.
        // Defer de-specialization until the next FunctionEntry so any in-flight CallHandoff
        // continuation resumes cleanly without dropping a live CallResume.
        let target_matches = self.compiled_block(block_id).is_some_and(|block| {
            block
                .guarded_callee_slots()
                .iter()
                .filter(|slot| slot.call_pc == pc)
                .any(|slot| {
                    matches!(
                        observed,
                        ObservedCallCallee::DirectScript { callee_index }
                            | ObservedCallCallee::ClosureScript { callee_index, .. }
                            if callee_index == slot.expected_callee_index
                    )
                })
        });
        let has_guarded_site = self
            .compiled_block(block_id)
            .is_some_and(|block| block.guarded_callee_slots().iter().any(|s| s.call_pc == pc));
        if has_guarded_site
            && !target_matches
            && let Some(BlockSlot::Compiled {
                dynamic_guard_misses,
                pending_dynamic_despecialize,
                ..
            }) = self.cache.get_mut(&block_id)
        {
            *dynamic_guard_misses += 1;
            if *dynamic_guard_misses >= DYNAMIC_GUARD_MISS_JETTISON_THRESHOLD {
                *pending_dynamic_despecialize = true;
            }
        }

        if invalidated_now {
            self.stats.call_ic_invalidations += 1;
            self.counters_mut(block_id).call_ic_invalidations += 1;
            if is_construct_site {
                self.stats.construct_ic_invalidations += 1;
                self.counters_mut(block_id).construct_ic_invalidations += 1;
            }
            if let Some(BlockSlot::Compiled {
                call_invalidations_since_compile,
                ..
            }) = self.cache.get_mut(&block_id)
            {
                *call_invalidations_since_compile += 1;
                if *call_invalidations_since_compile >= AUTO_JETTISON_CALL_INVALIDATIONS {
                    self.jettison_internal(
                        block_id,
                        JettisonReason::ExcessiveCallInvalidations,
                        JETTISON_COOLDOWN_ENTRIES,
                    );
                }
            }
        }
        if hit {
            self.stats.call_ic_hits += 1;
            self.counters_mut(block_id).call_ic_hits += 1;
            if is_construct_site {
                self.stats.construct_ic_hits += 1;
                self.counters_mut(block_id).construct_ic_hits += 1;
            }
            if is_varargs_site {
                self.stats.varargs_call_hits += 1;
                self.counters_mut(block_id).varargs_call_hits += 1;
            }
            if is_bound_obs {
                self.stats.bound_call_hits += 1;
                self.counters_mut(block_id).bound_call_hits += 1;
            }
            if polymorphic_hit {
                self.stats.call_ic_polymorphic_hits += 1;
                self.counters_mut(block_id).call_ic_polymorphic_hits += 1;
            }
            true
        } else {
            self.stats.call_ic_misses += 1;
            self.counters_mut(block_id).call_ic_misses += 1;
            self.session
                .profile()
                .record_guard_miss(block_id, pc, GuardMissKind::Call);
            self.session.profile().record_fallback(block_id);
            if is_construct_site {
                self.stats.construct_ic_misses += 1;
                self.counters_mut(block_id).construct_ic_misses += 1;
            }
            if is_varargs_site {
                self.stats.varargs_call_misses += 1;
                self.counters_mut(block_id).varargs_call_misses += 1;
            }
            if is_bound_obs {
                self.stats.bound_call_misses += 1;
                self.counters_mut(block_id).bound_call_misses += 1;
            }
            false
        }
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
        let helper_start = self.session.profile().enabled().then(Instant::now);
        let outcome = (|| -> Result<bool, interpreter::Error> {
            let Some(compiled) = self.compiled_block(block_id) else {
                return Ok(false);
            };
            if let Some(site) = compiled.string_sites.get(&pc) {
                use super::string_fast_path::{StringHandoffKind, try_string_handoff};
                match try_string_handoff(site, locals, arguments, constants) {
                    Some(StringHandoffKind::Slice) => self.stats.string_slice_handoffs += 1,
                    Some(StringHandoffKind::Concat) => self.stats.string_concat_handoffs += 1,
                    None => {
                        self.stats.string_fast_misses += 1;
                        return Ok(false);
                    }
                }
                self.stats.string_fast_hits += 1;
                self.credit_native_fast_work(block_id, 2);
                return Ok(true);
            }
            let Some(&site) = compiled.property_site(pc) else {
                return Ok(false);
            };
            if matches!(
                site.kind,
                PropertyAccessKind::GetByVal | PropertyAccessKind::PutByVal
            ) && self.try_typed_site(block_id, pc, site, locals, arguments, constants)
            {
                return Ok(true);
            }
            if site.kind == PropertyAccessKind::GetByVal
                && let (Some(dst), Some(key_vreg)) = (site.dst_local, site.key_vreg)
                && super::string_fast_path::try_string_read(
                    dst, site.base, key_vreg, locals, arguments, constants,
                )
            {
                self.stats.string_fast_hits += 1;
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
                        // Canonical non-negative integer index strings (`"0"`, `"2"`, `"4"`, ...)
                        // have the exact same `ToPropertyKey` semantics as `Int32(idx)`, so keeping
                        // them unboxed on index-only sites lets native ArrayPlan / TypedPlan answer
                        // the following `op_get_by_val` / `op_put_by_val` directly without a handoff.
                        // Non-canonical strings (`"-0"`, `"01"`, `"-1"`, `"1.5"`, `"NaN"`, ...) return
                        // `None` from `parse_array_index` and stay strings.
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
                        // Includes `-0.0` (which converts to `"0"` == `Int32(0)`).
                        RuntimeValue::Scalar(ValueBits::from_i32(number as i32))
                    }
                    RuntimeValue::Scalar(word)
                        if word.as_i32().is_some_and(|n| {
                            (0..SMALL_INDEX_KEY_CACHE_LEN as i32).contains(&n)
                        }) =>
                    {
                        let idx = word.as_i32().unwrap_or(0) as usize;
                        RuntimeValue::String(self.small_index_key(idx))
                    }
                    _ if value.is_string_like()
                        || value.as_scalar().is_some()
                        || value.is_bigint() =>
                    {
                        value.to_js_string()
                    }
                    _ => return Ok(false),
                };
                if let Some(slot) = locals.get_mut(dst as usize) {
                    *slot = converted;
                    self.stats.property_key_conversions += 1;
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
                    let profile = self.array_profiles.entry((block_id, pc)).or_default();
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
                        if let Some(BlockSlot::Compiled {
                            guarded_fill_seen, ..
                        }) = self.cache.get_mut(&block_id)
                        {
                            *guarded_fill_seen = true;
                        }
                        let fb = self.property_feedback.entry((block_id, pc)).or_default();
                        fb.kind = Some(site.kind);
                        fb.state = PropertySiteState::Monomorphic;
                        fb.array_hits += 1;
                        self.stats.array_index_hits += 1;
                        self.counters_mut(block_id).array_index_hits += 1;
                        return Ok(true);
                    }
                    let fb = self.property_feedback.entry((block_id, pc)).or_default();
                    fb.kind = Some(site.kind);
                    fb.array_misses += 1;
                    self.stats.array_index_misses += 1;
                    self.counters_mut(block_id).array_index_misses += 1;
                    self.session
                        .profile()
                        .record_guard_miss(block_id, pc, GuardMissKind::Array);
                    return Ok(false);
                }
                let fb = self.property_feedback.entry((block_id, pc)).or_default();
                fb.kind = Some(site.kind);
                fb.misses += 1;
                self.stats.property_cache_misses += 1;
                self.counters_mut(block_id).property_cache_misses += 1;
                self.session
                    .profile()
                    .record_guard_miss(block_id, pc, GuardMissKind::Property);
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
                        let fb = self.property_feedback.entry((block_id, pc)).or_default();
                        fb.kind = Some(site.kind);
                        fb.state = PropertySiteState::Invalidated;
                        fb.array_misses += 1;
                        self.stats.array_index_misses += 1;
                        self.counters_mut(block_id).array_index_misses += 1;
                        self.session.profile().record_guard_miss(
                            block_id,
                            pc,
                            GuardMissKind::Array,
                        );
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
                    if invalidated_now {
                        let fb = self.property_feedback.entry((block_id, pc)).or_default();
                        fb.kind = Some(site.kind);
                        fb.state = PropertySiteState::Invalidated;
                        fb.array_invalidations += 1;
                        self.stats.array_index_invalidations += 1;
                        self.counters_mut(block_id).array_index_invalidations += 1;
                        if let Some(BlockSlot::Compiled {
                            array_invalidations_since_compile,
                            ..
                        }) = self.cache.get_mut(&block_id)
                        {
                            *array_invalidations_since_compile += 1;
                            if *array_invalidations_since_compile
                                >= AUTO_JETTISON_ARRAY_INVALIDATIONS
                            {
                                self.jettison_internal(
                                    block_id,
                                    JettisonReason::ExcessiveArrayInvalidations,
                                    JETTISON_COOLDOWN_ENTRIES,
                                );
                            }
                        }
                    }
                    if outcome {
                        let fb = self.property_feedback.entry((block_id, pc)).or_default();
                        fb.kind = Some(site.kind);
                        fb.state = PropertySiteState::Monomorphic;
                        fb.array_hits += 1;
                        self.stats.array_index_hits += 1;
                        self.counters_mut(block_id).array_index_hits += 1;
                        return Ok(true);
                    }
                    let fb = self.property_feedback.entry((block_id, pc)).or_default();
                    fb.kind = Some(site.kind);
                    fb.array_misses += 1;
                    self.stats.array_index_misses += 1;
                    self.counters_mut(block_id).array_index_misses += 1;
                    self.session
                        .profile()
                        .record_guard_miss(block_id, pc, GuardMissKind::Array);
                    return Ok(false);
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
                        self.counters_mut(block_id).property_cache_hits += 1;
                        return Ok(true);
                    }
                    return Ok(false);
                }
            }

            let Some(key_const_idx) = site.key_const_index else {
                self.stats.property_cache_misses += 1;
                self.counters_mut(block_id).property_cache_misses += 1;
                self.session
                    .profile()
                    .record_guard_miss(block_id, pc, GuardMissKind::Property);
                return Ok(false);
            };
            let Some(key_units) = constants
                .get(key_const_idx as usize)
                .and_then(RuntimeValue::as_utf16)
            else {
                self.stats.property_cache_misses += 1;
                self.counters_mut(block_id).property_cache_misses += 1;
                self.session
                    .profile()
                    .record_guard_miss(block_id, pc, GuardMissKind::Property);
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
                    self.counters_mut(block_id).property_cache_hits += 1;
                    return Ok(true);
                }
                return Ok(false);
            }

            let access_kind = match site.kind {
                PropertyAccessKind::GetById | PropertyAccessKind::GetByVal => AccessKind::Get,
                PropertyAccessKind::PutById | PropertyAccessKind::PutByVal => AccessKind::Put,
                PropertyAccessKind::PutByValDirect
                | PropertyAccessKind::InByVal
                | PropertyAccessKind::StringMaterialization
                | PropertyAccessKind::ToPropertyKey => {
                    self.stats.property_cache_misses += 1;
                    self.counters_mut(block_id).property_cache_misses += 1;
                    return Ok(false);
                }
            };

            let Some(watch) = self.resident.watchpoint(&block_id) else {
                return Ok(false);
            };
            let Some(roots) = self.weak.watch(block_id, &realm.baseline_roots, watch) else {
                self.roots.stats.uncached_sites += 1;
                return Ok(false);
            };
            let cache = self
                .property_caches
                .entry((block_id, pc))
                .or_insert_with(|| {
                    PropertyInlineCache::new(access_kind, PropertyKey::string(key_units))
                });

            let fast_before = cache.fast_hits();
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
            let fast_hits = cache.fast_hits().saturating_sub(fast_before) as usize;
            let case_count = cache.case_count();
            let site_state = if cache.is_megamorphic() {
                PropertySiteState::Megamorphic
            } else if case_count == 0 {
                PropertySiteState::Unlinked
            } else if case_count == 1 {
                PropertySiteState::Monomorphic
            } else {
                PropertySiteState::Polymorphic
            };
            self.stats.property_cache_fast_hits += fast_hits;
            {
                let fb = self.property_feedback.entry((block_id, pc)).or_default();
                fb.kind = Some(site.kind);
                fb.state = site_state;
                fb.cases = case_count;
                fb.fast_hits += fast_hits;
                if invalidated {
                    fb.invalidations += 1;
                }
                if hit_ok {
                    fb.hits += 1;
                } else {
                    fb.misses += 1;
                }
            }

            if invalidated {
                self.stats.property_cache_invalidations += 1;
                self.counters_mut(block_id).property_cache_invalidations += 1;
                if let Some(BlockSlot::Compiled {
                    property_invalidations_since_compile,
                    ..
                }) = self.cache.get_mut(&block_id)
                {
                    *property_invalidations_since_compile += 1;
                    if *property_invalidations_since_compile >= AUTO_JETTISON_PROPERTY_INVALIDATIONS
                    {
                        self.jettison_internal(
                            block_id,
                            JettisonReason::ExcessivePropertyInvalidations,
                            JETTISON_COOLDOWN_ENTRIES,
                        );
                    }
                }
            }
            if hit_ok {
                self.stats.property_cache_hits += 1;
                self.counters_mut(block_id).property_cache_hits += 1;
                Ok(true)
            } else {
                self.stats.property_cache_misses += 1;
                self.counters_mut(block_id).property_cache_misses += 1;
                self.session
                    .profile()
                    .record_guard_miss(block_id, pc, GuardMissKind::Property);
                Ok(false)
            }
        })();
        if let Some(start) = helper_start {
            let profile = self.session.profile();
            profile.record_helper_nanos(
                block_id,
                u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX),
            );
            if matches!(outcome, Ok(false)) {
                profile.record_fallback(block_id);
            }
        }
        outcome
    }

    fn try_scope_fast_path(
        &mut self,
        block_id: Option<usize>,
        pc: usize,
        scope: &mut dyn ScopeAccess,
    ) -> bool {
        let helper_start = self.session.profile().enabled().then(Instant::now);
        let hit = (|| -> bool {
            let Some(compiled) = self.compiled_block(block_id) else {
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
                self.counters_mut(block_id).scope_cache_misses += 1;
                return false;
            }
            let slot_index = site.slot_index as usize;
            let Some(parent) = scope.current_parent() else {
                self.stats.scope_cache_misses += 1;
                self.counters_mut(block_id).scope_cache_misses += 1;
                return false;
            };

            let mut invalidated_count = 0usize;
            let mut hit = false;
            {
                let cache = self.scope_caches.entry((block_id, pc)).or_default();
                if let Some(pos) = cache.cases.iter().position(|case| case.parent == parent) {
                    let owner = cache.cases[pos].owner;
                    if scope.is_direct_owner_valid(owner, slot_index) {
                        hit = match site.kind {
                            ScopeAccessKind::GetFromScope => {
                                if let VirtualRegister::Local(dst) = site.local_vreg {
                                    scope.direct_get_scope(owner, slot_index, dst as usize)
                                } else {
                                    false
                                }
                            }
                            ScopeAccessKind::PutToScope => scope
                                .read_active_vreg(site.local_vreg)
                                .is_some_and(|val| scope.direct_put_scope(owner, slot_index, val)),
                            ScopeAccessKind::GetFromArguments | ScopeAccessKind::PutToArguments => {
                                unreachable!()
                            }
                        };
                    }
                    if !hit {
                        cache.cases.swap_remove(pos);
                        invalidated_count += 1;
                    }
                } else if !cache.megamorphic {
                    let before_prune = cache.cases.len();
                    cache
                        .cases
                        .retain(|case| scope.is_direct_owner_valid(case.owner, case.slot_index));
                    if cache.cases.len() < before_prune {
                        invalidated_count += 1;
                    }
                    if let Some(owner) = scope.resolve_direct_owner(site.hops, slot_index) {
                        if cache.cases.len() >= SCOPE_CACHE_CAPACITY {
                            cache.cases.clear();
                            cache.megamorphic = true;
                            invalidated_count += 1;
                        } else {
                            hit = match site.kind {
                                ScopeAccessKind::GetFromScope => {
                                    if let VirtualRegister::Local(dst) = site.local_vreg {
                                        scope.direct_get_scope(owner, slot_index, dst as usize)
                                    } else {
                                        false
                                    }
                                }
                                ScopeAccessKind::PutToScope => {
                                    scope.read_active_vreg(site.local_vreg).is_some_and(|val| {
                                        scope.direct_put_scope(owner, slot_index, val)
                                    })
                                }
                                ScopeAccessKind::GetFromArguments
                                | ScopeAccessKind::PutToArguments => {
                                    unreachable!()
                                }
                            };
                            if hit {
                                cache.cases.push(ScopeCase {
                                    guard: None,
                                    changed: false,
                                    parent,
                                    owner,
                                    slot_index,
                                });
                            }
                        }
                    }
                }
            }

            if invalidated_count > 0 {
                self.stats.scope_cache_invalidations += invalidated_count;
                self.counters_mut(block_id).scope_cache_invalidations += invalidated_count;
                if let Some(BlockSlot::Compiled {
                    scope_invalidations_since_compile,
                    ..
                }) = self.cache.get_mut(&block_id)
                {
                    *scope_invalidations_since_compile += invalidated_count;
                    if *scope_invalidations_since_compile >= AUTO_JETTISON_SCOPE_INVALIDATIONS {
                        self.jettison_internal(
                            block_id,
                            JettisonReason::ExcessiveScopeInvalidations,
                            JETTISON_COOLDOWN_ENTRIES,
                        );
                    }
                }
            }
            if hit {
                if site.kind == ScopeAccessKind::GetFromScope && site.hops == 1 && self.active_calls
                {
                    self.sample_input(block_id, pc, parent, scope, site.local_vreg);
                }
                self.stats.scope_cache_hits += 1;
                self.counters_mut(block_id).scope_cache_hits += 1;
                true
            } else {
                self.stats.scope_cache_misses += 1;
                self.counters_mut(block_id).scope_cache_misses += 1;
                false
            }
        })();
        if let Some(start) = helper_start {
            let profile = self.session.profile();
            profile.record_helper_nanos(
                block_id,
                u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX),
            );
            if !hit {
                profile.record_guard_miss(block_id, pc, GuardMissKind::Scope);
                profile.record_fallback(block_id);
            }
        }
        hit
    }

    fn slow_resume_offset(&self, block_id: Option<usize>, slow_pc: usize) -> Option<usize> {
        self.compiled_block(block_id)?.slow_resume_offset(slow_pc)
    }

    fn on_abrupt_completion(&mut self, block_id: Option<usize>, _site: usize, _caught: bool) {
        if self.compiled_block(block_id).is_some() {
            self.stats.abrupt_completions += 1;
            self.counters_mut(block_id).abrupt_completions += 1;
        }
    }

    fn needs_string_methods(&mut self, block_id: Option<usize>) -> bool {
        self.compiled_block(block_id)
            .is_none_or(CompiledBaselineBlock::needs_string_methods)
    }

    fn set_pristine_string_methods(&mut self, methods: [Option<RuntimeValue>; 10]) {
        self.pristine_string_methods = Some(methods);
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

impl BaselineTier<'_> {
    /// A typed array element load or store, answered here when the base is a view whose element
    /// is a Number and the key and value are the plain numbers or index strings the guards
    /// accept. `false` leaves the instruction to the generic site paths and the interpreter.
    fn try_typed_site(
        &mut self,
        block_id: Option<usize>,
        pc: usize,
        site: PropertySite,
        locals: &mut [RuntimeValue],
        arguments: &[RuntimeValue],
        constants: &[RuntimeValue],
    ) -> bool {
        let (Some(base), Some(key)) = (
            read_vreg(site.base, locals, arguments, constants),
            site.key_vreg
                .and_then(|key| read_vreg(key, locals, arguments, constants)),
        ) else {
            return false;
        };
        let cache = self.typed_sites.entry((block_id, pc)).or_default();
        if cache.is_megamorphic() {
            return false;
        }
        let member = site.kind == PropertyAccessKind::GetByVal
            && key.as_utf16().and_then(ViewMember::named).is_some();
        let (recorded, touched, answer) = if site.kind == PropertyAccessKind::GetByVal {
            let answer = match key.as_utf16().and_then(ViewMember::named) {
                Some(member) => view_member_load(base, member),
                None => element_load(base, key),
            };
            let touched = !matches!(answer, Typed::Miss(TypedMiss::NotView));
            let recorded = cache.record(&answer);
            let value = match answer {
                Typed::Hit(value, _) => Some(value),
                Typed::Miss(..) => None,
            };
            (recorded, touched, value)
        } else {
            let Some(value) = site
                .value_vreg
                .and_then(|value| read_vreg(value, locals, arguments, constants))
            else {
                return false;
            };
            let answer = element_store(base, key, value);
            let touched = !matches!(answer, Typed::Miss(TypedMiss::NotView));
            let recorded = cache.record(&answer);
            let value = matches!(answer, Typed::Hit(..))
                .then_some(RuntimeValue::Scalar(ValueBits::UNDEFINED));
            (recorded, touched, value)
        };
        if recorded.invalidated {
            self.stats.typed_invalidations += 1;
        }
        if recorded.went_megamorphic {
            self.stats.typed_megamorphic_sites += 1;
        }
        let Some(value) = answer else {
            if touched {
                self.stats.typed_misses += 1;
                self.session
                    .profile()
                    .record_guard_miss(block_id, pc, GuardMissKind::Typed);
            }
            return false;
        };
        if site.kind == PropertyAccessKind::GetByVal {
            let Some(slot) = site.dst_local.and_then(|dst| locals.get_mut(dst as usize)) else {
                return false;
            };
            *slot = value;
            if member {
                self.stats.typed_member_hits += 1;
            } else {
                self.stats.typed_load_hits += 1;
            }
        } else {
            self.stats.typed_store_hits += 1;
        }
        true
    }
}
