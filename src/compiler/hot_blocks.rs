// SPDX-License-Identifier: BSD-3-Clause

use super::{Block, BlockView, Builtin, Script};
use crate::liveness::{self, Frame, Locals};
use crate::tiering::{Event, Opportunity};

/// A compiled block whose interpreter counter reached the Baseline threshold.
/// The checkpoint is fixed. Arithmetic profiles remain shared with the VM.
#[derive(Debug, Clone, Copy)]
pub struct BaselineCandidate<'a> {
    function_index: Option<usize>,
    block: BlockView<'a>,
    opportunity: Opportunity,
    weight: u64,
    has_handlers: bool,
    #[cfg(feature = "baseline-jit")]
    has_eval_sites: bool,
    #[cfg(feature = "baseline-jit")]
    unsupported_kind: Option<&'static str>,
}

/// A compiled block whose optimizing-tier counter selected a function entry
/// or a loop OSR site. Arithmetic profiles remain shared with the VM.
#[derive(Debug, Clone, Copy)]
pub struct DfgCandidate<'a> {
    function_index: Option<usize>,
    block: BlockView<'a>,
    opportunity: Opportunity,
}

/// A loop entry must never use a partial live set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoopLivenessError {
    ExceptionHandlers,
    Analysis(liveness::Error),
    InvalidLoopHint(usize),
}

impl Script {
    /// Recovery must include lexical captures independently of normal
    /// successors. Without exceptional edges, require a complete image.
    pub(crate) fn deopt_block(&self, id: Option<usize>) -> Option<(BlockView<'_>, &[usize], bool)> {
        let block = match id {
            None => &self.main,
            Some(i) => self.functions.get(i)?,
        };
        Some((
            BlockView::from_block(block),
            &block.captured,
            !block.handlers.is_empty() || !block.eval_sites.is_empty(),
        ))
    }

    /// Indexed counterpart for an executing block. A cache miss must not
    /// rescan unrelated functions. Keep the same hotness check as enumeration.
    #[cfg(feature = "baseline-jit")]
    pub(crate) fn hot_baseline_candidate(
        &self,
        id: Option<usize>,
    ) -> Option<BaselineCandidate<'_>> {
        let block = match id {
            None => &self.main,
            Some(i) => self.functions.get(i)?,
        };
        BaselineCandidate::new(id, block)
    }

    /// Indexed optimizing-tier counterpart for an executing block.
    #[cfg(feature = "dfg-tier")]
    pub(crate) fn hot_dfg_candidate(&self, id: Option<usize>) -> Option<DfgCandidate<'_>> {
        let block = match id {
            None => &self.main,
            Some(i) => self.functions.get(i)?,
        };
        DfgCandidate::new(id, block)
    }

    /// Visit hot blocks in script order, followed by nested function index order.
    /// Cold blocks incur no bytecode analysis or lowering.
    pub fn baseline_candidates(&self) -> impl Iterator<Item = BaselineCandidate<'_>> {
        std::iter::once((None, &self.main))
            .chain(
                self.functions
                    .iter()
                    .enumerate()
                    .map(|(i, block)| (Some(i), block)),
            )
            .filter_map(|(index, block)| BaselineCandidate::new(index, block))
    }

    /// A function-entry candidate even if the interpreter has not warmed it.
    /// Used by an explicit opt-in tiering request; compilation still validates
    /// every bytecode and may refuse the block.
    pub fn baseline_candidate_for(
        &self,
        function_index: Option<usize>,
    ) -> Option<BaselineCandidate<'_>> {
        let block = match function_index {
            None => &self.main,
            Some(index) => self.functions.get(index)?,
        };
        block.warm_up.request();
        Some(BaselineCandidate::forced(function_index, block))
    }

    /// Visit blocks selected by the optimizing-tier counter. Blocks with
    /// exception handlers or eval sites are excluded before graph construction
    /// because their control flow cannot be resumed precisely.
    pub fn dfg_candidates(&self) -> impl Iterator<Item = DfgCandidate<'_>> {
        std::iter::once((None, &self.main))
            .chain(
                self.functions
                    .iter()
                    .enumerate()
                    .map(|(i, block)| (Some(i), block)),
            )
            .filter_map(|(index, block)| DfgCandidate::new(index, block))
    }
}

impl<'a> DfgCandidate<'a> {
    fn new(function_index: Option<usize>, block: &'a Block<Builtin>) -> Option<Self> {
        let opportunity = block.warm_up.upper_opportunity()?;
        if !block.handlers.is_empty()
            || !block.eval_sites.is_empty()
            || block.module_plan.is_some()
            || super::dfg_unsupported_kind(&block.kind).is_some()
        {
            return None;
        }
        Some(Self {
            function_index,
            block: BlockView::from_block(block),
            opportunity,
        })
    }

    /// None identifies the script entry block.
    pub fn function_index(self) -> Option<usize> {
        self.function_index
    }

    pub fn block(self) -> BlockView<'a> {
        self.block
    }

    pub fn opportunity(self) -> Opportunity {
        self.opportunity
    }
}

impl<'a> BaselineCandidate<'a> {
    fn new(function_index: Option<usize>, block: &'a Block<Builtin>) -> Option<Self> {
        Some(Self::with_opportunity(
            function_index,
            block,
            block.warm_up.opportunity()?,
        ))
    }

    fn forced(function_index: Option<usize>, block: &'a Block<Builtin>) -> Self {
        Self::with_opportunity(
            function_index,
            block,
            Opportunity {
                event: Event::Entry,
                offset: 0,
            },
        )
    }

    fn with_opportunity(
        function_index: Option<usize>,
        block: &'a Block<Builtin>,
        opportunity: Opportunity,
    ) -> Self {
        let points = block.warm_up.points().max(0.0) as u64;
        let profile_activity = block
            .arithmetic_profiles
            .iter()
            .map(|profile| u64::from(profile.bits().count_ones()))
            .sum::<u64>();
        Self {
            function_index,
            block: BlockView::from_block(block),
            opportunity,
            weight: points.saturating_mul(16).saturating_add(profile_activity),
            has_handlers: !block.handlers.is_empty(),
            #[cfg(feature = "baseline-jit")]
            has_eval_sites: !block.eval_sites.is_empty(),
            #[cfg(feature = "baseline-jit")]
            unsupported_kind: super::unsupported_baseline_kind(&block.kind),
        }
    }

    /// None identifies the script entry block.
    pub fn function_index(self) -> Option<usize> {
        self.function_index
    }

    pub fn block(self) -> BlockView<'a> {
        self.block
    }

    pub fn opportunity(self) -> Opportunity {
        self.opportunity
    }

    /// Profile-weighted promotion score: observed execution points plus the
    /// arithmetic feedback collected by the block.
    pub fn weight(self) -> u64 {
        self.weight
    }

    #[cfg(feature = "baseline-jit")]
    pub(crate) fn has_handlers(self) -> bool {
        self.has_handlers
    }

    #[cfg(feature = "baseline-jit")]
    pub(crate) fn has_eval_sites(self) -> bool {
        self.has_eval_sites
    }

    #[cfg(feature = "baseline-jit")]
    pub(crate) fn unsupported_kind(self) -> Option<&'static str> {
        self.unsupported_kind
    }

    /// Locals needed just before the loop hint, excluding arguments and constants.
    /// Entry and return checkpoints do not request a loop transfer. An empty
    /// set at a loop is distinct from a failed analysis.
    pub fn loop_live_in(self) -> Result<Option<Locals>, LoopLivenessError> {
        if self.opportunity.event != Event::Loop {
            return Ok(None);
        }
        // The current control-flow graph contains only normal successors.
        if self.has_handlers {
            return Err(LoopLivenessError::ExceptionHandlers);
        }
        // The compiler numbers locals with nonnegative i32 indices and
        // op_enter initializes the entire frame, including temporaries.
        let count = self.block.locals() as u32;
        let frame = Frame {
            num_vars: count,
            num_callee_locals: count,
        };
        let analysis =
            liveness::analyze(self.block.bytecode(), frame).map_err(LoopLivenessError::Analysis)?;
        let offset = self.opportunity.offset;
        let point = analysis
            .at(offset)
            .filter(|p| p.operation.opcode.name == "op_loop_hint")
            .ok_or(LoopLivenessError::InvalidLoopHint(offset))?;
        Ok(Some(point.before_use))
    }
}
