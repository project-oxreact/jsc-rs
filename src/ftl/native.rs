// SPDX-License-Identifier: BSD-3-Clause
//! Native compilation is opt-in. Only an immutable Script function can
//! provide the frame layout, bytecode charge points and typed B3 input.
//! The compiled object owns all metadata required to retry a guard.
use super::*;
use crate::{
    baseline::{PlatformError, ftl_x86::Image},
    bytecode::decode_at,
    compiler::{BlockView, Script},
};

#[derive(Debug)]
pub enum NativeError {
    MissingFunction,
    Handlers,
    Eval,
    FunctionKind(&'static str),
    UnsupportedControl,
    Lowering(Error),
    Platform(PlatformError),
    CodeSize,
    InvalidPlan,
    InvalidExit,
    Arity,
    MissingOsr(usize),
    OsrLocal(usize),
}
impl From<Error> for NativeError {
    fn from(error: Error) -> Self {
        Self::Lowering(error)
    }
}
impl From<PlatformError> for NativeError {
    fn from(error: PlatformError) -> Self {
        Self::Platform(error)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Completion {
    Return(Scalar),
    Exit(Snapshot),
    Guard(usize),
    Budget { pc: usize },
    Cancelled,
}
#[derive(Debug, PartialEq, Eq)]
pub struct NativeRun {
    pub completion: Completion,
    /// Actual calls into sealed code, including any backedge resumptions.
    pub entries: usize,
    pub backedges: usize,
    /// Bytecode instructions committed, excluding the instruction to retry.
    pub steps: usize,
    pub remaining: usize,
}

/// The VM tests for exhaustion before every opcode, including a
/// profiling hint whose cost is refunded before its successor.
#[derive(Clone, Copy)]
pub(crate) struct Step {
    pub(crate) pc: u32,
    pub(crate) consumes: bool,
}

/// Private proof of provenance. An arbitrary Procedure or BlockView
/// cannot be used to construct a native entry point.
pub(crate) struct Checked {
    pub(crate) inline_moves: bool,
    pub(crate) observed: Vec<Option<i32>>,
    code: Lowered,
    charges: Vec<Vec<Step>>,
}
impl Checked {
    pub(crate) fn into_program(self) -> Lowered {
        self.code
    }
    pub(crate) fn program(&self) -> &Lowered {
        &self.code
    }
    pub(crate) fn charges(&self, id: ValueId) -> &[Step] {
        &self.charges[id.index() as usize]
    }
    #[cfg(feature = "dfg-tier")]
    pub(super) fn from_transfer_charges(
        code: Lowered,
        charges: Vec<Vec<Step>>,
    ) -> Result<Self, NativeError> {
        let p = code.procedure();
        if charges.len() != p.len() {
            return Err(NativeError::InvalidPlan);
        }
        for block in p.blocks() {
            let mut count = 0usize;
            for &id in p.block_values(block) {
                let (n, _) = code.origin(id).ok_or(NativeError::InvalidPlan)?;
                if code.source.phis.contains_key(&n) && !charges[id.index() as usize].is_empty() {
                    return Err(NativeError::InvalidPlan);
                }
                count += charges[id.index() as usize].len();
            }
            if count == 0 {
                return Err(NativeError::InvalidPlan);
            }
        }
        Ok(Self {
            inline_moves: false,
            code,
            charges,
            observed: Vec::new(),
        })
    }
    fn new(
        view: BlockView<'_>,
        code: Lowered,
        imports: bool,
        spec: Specialization<'_>,
    ) -> Result<Self, NativeError> {
        let p = code.procedure();
        let mut charges = vec![Vec::new(); p.len()];
        for (body, block) in code.source.blocks.iter().zip(p.blocks()) {
            if imports && block.index() == 0 {
                // The synthetic import block moves guarded values only.
                continue;
            }
            let mut next = body.origin.offset;
            let mut count = 0;
            for &id in p.block_values(block) {
                let (n, origin) = code.origin(id).ok_or(NativeError::InvalidPlan)?;
                // Header arguments are parallel copies, not bytecode operations.
                if code.source.phis.contains_key(&n) {
                    continue;
                }
                while next <= origin.offset {
                    let ins = decode_at(&view.bytecode().bytes, next)
                        .map_err(|_| NativeError::InvalidPlan)?;
                    if spec.uncharged.binary_search(&next).is_ok() {
                        if !matches!(ins.opcode().name, "op_mov" | "op_jmp") {
                            return Err(NativeError::InvalidPlan);
                        }
                        next = ins.next_offset();
                        continue;
                    }
                    charges[id.index() as usize].push(Step {
                        pc: next as u32,
                        consumes: ins.opcode().name != "op_loop_hint",
                    });
                    count += 1;
                    next = ins.next_offset();
                }
            }
            if count == 0 {
                return Err(NativeError::InvalidPlan);
            }
        }
        let observed = spec
            .observed
            .iter()
            .map(|v| v.as_scalar().and_then(|x| x.as_i32()))
            .collect();
        Ok(Self {
            code,
            charges,
            inline_moves: spec.inline.is_some() && !spec.control,
            observed,
        })
    }
}

/// Maximum number of backedges between cancellation checks.
pub const POLL_INTERVAL: usize = 64;

pub struct NativeFunction {
    index: usize,
    image: Image,
}
/// Compile a function with exact parameter guards. Reject the entire
/// function before mapping if any reachable operation is unsupported.
pub fn compile_function(
    script: &Script,
    index: usize,
    signature: &[Rep],
    stop: &AtomicBool,
) -> Result<NativeFunction, NativeError> {
    compile_version(script, index, signature, stop, Specialization::default())
}

#[derive(Default, Clone, Copy)]
pub(super) struct Specialization<'a> {
    pub(super) widen: Option<usize>,
    pub(super) control: bool,
    pub(super) inline: Option<&'a inline::Map>,
    pub(super) uncharged: &'a [usize],
    pub(super) observed: &'a [RuntimeValue],
}
pub(super) fn compile_version(
    script: &Script,
    index: usize,
    signature: &[Rep],
    stop: &AtomicBool,
    spec: Specialization<'_>,
) -> Result<NativeFunction, NativeError> {
    poll(stop)?;
    let view = eligible_view(script, index)?;
    let plan = prepare_typed_block(view, signature, stop)?;
    seal(view, index, plan, stop, spec, false)
}
pub(super) fn eligible_view(script: &Script, index: usize) -> Result<BlockView<'_>, NativeError> {
    let view = script
        .function_block(index)
        .ok_or(NativeError::MissingFunction)?;
    if script.block_has_handlers(Some(index)) {
        return Err(NativeError::Handlers);
    }
    if script.block_has_eval_sites(Some(index)) {
        return Err(NativeError::Eval);
    }
    if let Some(kind) = script.block_unsupported_kind(Some(index)) {
        return Err(NativeError::FunctionKind(kind));
    }
    Ok(view)
}
pub(super) fn seal(
    view: BlockView<'_>,
    index: usize,
    mut plan: Eligible,
    stop: &AtomicBool,
    spec: Specialization<'_>,
    imports: bool,
) -> Result<NativeFunction, NativeError> {
    if let Some(id) = spec.widen {
        let source = &mut plan.0;
        if source.reps.get(id) != Some(&Rep::Int32) || !widenable(source.nodes[id].kind) {
            return Err(NativeError::InvalidPlan);
        }
        source.reps[id] = Rep::Double;
        source.resolve_joins(stop, true)?;
    }
    let mut code = plan.emit_with_checks(stop, true)?;
    if let Some(map) = spec.inline {
        map.trim(view, &mut code)?;
    }
    let plan = Checked::new(view, code, imports, spec)?;
    let image = Image::compile(plan, stop)?;
    poll(stop)?;
    Ok(NativeFunction { index, image })
}
fn widenable(kind: K) -> bool {
    matches!(
        kind,
        K::ValueAdd | K::ValueSub | K::ValueMul | K::ValueDiv | K::ValueMod | K::ValueNegate
    )
}

impl NativeFunction {
    #[cfg(feature = "dfg-tier")]
    pub(super) fn from_checked_image(index: usize, image: Image) -> Self {
        Self { index, image }
    }
    pub(super) fn accepts_range(&self, args: &[RuntimeValue]) -> bool {
        self.image.accepts_range(args)
    }
    pub fn has_range_guard(&self) -> bool {
        self.image.has_range_guard()
    }
    pub(super) fn widening_site(&self, id: usize) -> bool {
        let source = &self.lowered().source;
        source.reps.get(id) == Some(&Rep::Int32) && widenable(source.nodes[id].kind)
    }
    pub(super) fn avoided_checks(&self) -> usize {
        self.image.avoided_checks()
    }
    pub(super) fn avoided_moves(&self) -> (usize, usize) {
        self.image.avoided_moves()
    }
    pub fn index(&self) -> usize {
        self.index
    }
    pub fn lowered(&self) -> &Lowered {
        self.image.program()
    }
    /// Static x86 instructions across the full sealed image, including
    /// guard failures, backedge resumptions and cold exit stubs.
    pub fn instruction_count(&self) -> usize {
        self.image.instructions
    }
    /// Eight-byte scratch words per activation.
    pub fn scratch_slots(&self) -> usize {
        self.image.scratch_slots()
    }
    /// Arithmetic instructions moved out of loop bodies in this image.
    pub fn hoisted_arithmetic(&self) -> usize {
        self.image.hoisted()
    }
    /// Checked induction operations replaced by proven updates.
    pub fn proved_updates(&self) -> usize {
        self.image.proved()
    }
    pub fn code_size(&self) -> usize {
        self.image.size()
    }
    /// Execute with a bytecode budget. No partial local state is exposed on
    /// argument rejection or cancellation. Runtime references stay in Rust.
    pub fn run(
        &self,
        args: &[RuntimeValue],
        fuel: usize,
        stop: &AtomicBool,
    ) -> Result<NativeRun, NativeError> {
        self.run_batched(args, fuel, || {
            stop.load(std::sync::atomic::Ordering::Acquire)
        })
    }
    /// Enter after the VM has observed the hint at `pc`. The local
    /// slice uses the original bytecode frame layout. Dead slots are
    /// ignored and every live slot must match the compiled representation.
    pub fn run_osr(
        &self,
        pc: usize,
        locals: &[RuntimeValue],
        args: &[RuntimeValue],
        fuel: usize,
        stop: &AtomicBool,
    ) -> Result<NativeRun, NativeError> {
        self.image
            .run(args, Some((pc, locals)), fuel, POLL_INTERVAL, || {
                stop.load(std::sync::atomic::Ordering::Acquire)
            })
    }
    /// Run direct machine-code loops, polling every POLL_INTERVAL
    /// backedges, including transitions between nested loops.
    pub fn run_batched(
        &self,
        args: &[RuntimeValue],
        fuel: usize,
        cancelled: impl FnMut() -> bool,
    ) -> Result<NativeRun, NativeError> {
        self.image.run(args, None, fuel, POLL_INTERVAL, cancelled)
    }
    /// Poll only in Rust, before the first entry and after each backward
    /// edge. The callback has no access to the native scratch frame.
    pub fn run_with_poll(
        &self,
        args: &[RuntimeValue],
        fuel: usize,
        cancelled: impl FnMut() -> bool,
    ) -> Result<NativeRun, NativeError> {
        self.image.run(args, None, fuel, 1, cancelled)
    }
}

impl Lowered {
    pub(crate) fn recover_native(
        &self,
        index: usize,
        slots: &[u64],
        base: usize,
        locations: &[usize],
    ) -> Result<Snapshot, NativeError> {
        let site = *self.sites.get(index).ok_or(NativeError::InvalidExit)?;
        // A recovered value can alias the immutable normalized argument
        // bank immediately following the ordinary scratch words.
        let regs = &slots[base..];
        let args = regs[..self.signature().len()]
            .iter()
            .zip(self.signature())
            .map(|(&x, rep)| rep.decode(x).map_err(|_| NativeError::InvalidExit))
            .collect::<Result<Vec<_>, _>>()?;
        self.snapshot(site, args, |id| slots[locations[id.index() as usize]])
            .map_err(|_| NativeError::InvalidExit)
    }
}
