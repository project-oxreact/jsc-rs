// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/dfg/{DFGOSRExit.cpp,DFGJITCode.cpp,DFGPlan.cpp}
//   Source/JavaScriptCore/jit/AssemblyHelpers.cpp
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! Multi-loop transfer plans over real bytecode loops. Each backedge header is
//! a stage; execution runs cold to the next header, captures precisely the
//! header's live values, and resumes at that label through the checked model.
//! This mirrors an OSR transfer without replaying earlier loop work.

use std::collections::BTreeMap;
use std::fmt;

use crate::compiler::Script;

use super::adapter::{ExitValue, Location};
use super::bytecode_loop::{
    BytecodeLoopError, LoweredBytecodeLoop, lower_bytecode_loop, lower_bytecode_loop_with_calls,
};
use super::call_registry::CallRegistry;
use super::call_sim::{CallError, CallNode, CallValue, Simulation, simulate};
use super::encode::EncodeError;
use super::exit::{Position, ValueId, ValueLocator};
use super::interval::{IntervalError, LoweredIntervalPlan};
use super::{BailoutKind, Machine, MachineError, RunOutcome};

/// One loop header in the lowered stream.
#[derive(Clone, Debug)]
pub struct LoopStage {
    pub header: u32,
    pub entry_pc: usize,
    pub bytecode_pc: u32,
    /// Live values at header entry and their allocator homes.
    pub live: BTreeMap<ValueId, Location>,
}

/// A plan that can execute a function with multiple bytecode loops and resume
/// at any loop header from its live values.
#[derive(Clone, Debug)]
pub struct LoopTransferPlan {
    pub plan: LoweredIntervalPlan,
    pub stages: Vec<LoopStage>,
    pub input_value: ValueId,
    pub compile_instructions: usize,
    pub compile_words: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TransferRun {
    pub result: ExitValue,
    pub values: BTreeMap<ValueId, ExitValue>,
    pub stages: usize,
    pub steps: usize,
    pub calls: usize,
    pub call_result: Option<CallValue>,
    pub compile_instructions: usize,
    pub compile_words: usize,
}

#[derive(Debug)]
pub enum TransferError {
    MissingFunction,
    NoStages,
    BudgetMismatch { stages: usize, budgets: usize },
    MissingInput(ValueId),
    MissingLive(ValueId),
    LocationKind { value: ValueId, location: Location },
    Bailed { stage: usize, kind: BailoutKind },
    EarlyExit(usize),
    Bytecode(BytecodeLoopError),
    Interval(IntervalError),
    Machine(MachineError),
    CallException(Option<Box<Simulation>>),
    Encode(EncodeError),
    Call(CallError),
}

impl fmt::Display for TransferError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingFunction => write!(f, "script has no function block"),
            Self::NoStages => write!(f, "function has no loop headers"),
            Self::BudgetMismatch { stages, budgets } => {
                write!(
                    f,
                    "{stages} loop stages need {stages} budgets, got {budgets}"
                )
            }
            Self::MissingInput(value) => write!(f, "input value {value} has no slot"),
            Self::MissingLive(value) => write!(f, "loop value {value} has no home"),
            Self::LocationKind { value, location } => {
                write!(f, "value {value} does not fit {location:?}")
            }
            Self::Bailed { stage, kind } => {
                write!(f, "stage {stage} bailed with {kind:?}")
            }
            Self::EarlyExit(stage) => write!(f, "stage {stage} ended before its loop header"),
            Self::Bytecode(error) => write!(f, "bytecode: {error}"),
            Self::Interval(error) => write!(f, "interval: {error}"),
            Self::Machine(error) => write!(f, "machine: {error}"),
            Self::CallException(_) => write!(f, "nested call raised an exception"),
            Self::Encode(error) => write!(f, "encode: {error:?}"),
            Self::Call(error) => write!(f, "call: {error}"),
        }
    }
}

impl std::error::Error for TransferError {}

impl From<BytecodeLoopError> for TransferError {
    fn from(error: BytecodeLoopError) -> Self {
        Self::Bytecode(error)
    }
}

impl From<IntervalError> for TransferError {
    fn from(error: IntervalError) -> Self {
        Self::Interval(error)
    }
}

impl From<EncodeError> for TransferError {
    fn from(error: EncodeError) -> Self {
        Self::Encode(error)
    }
}

impl From<MachineError> for TransferError {
    fn from(error: MachineError) -> Self {
        Self::Machine(error)
    }
}

impl From<CallError> for TransferError {
    fn from(error: CallError) -> Self {
        Self::Call(error)
    }
}

impl LoopTransferPlan {
    pub fn from_script(script: &Script) -> Result<Self, TransferError> {
        Self::from_script_with_calls(script, &CallRegistry::new())
    }

    pub fn from_script_with_calls(
        script: &Script,
        registry: &CallRegistry,
    ) -> Result<Self, TransferError> {
        Self::from_script_at(script, 0, registry)
    }

    /// Build a plan from a specific nested function block.
    pub fn from_script_at(
        script: &Script,
        function: usize,
        registry: &CallRegistry,
    ) -> Result<Self, TransferError> {
        let block = script
            .function_block(function)
            .ok_or(TransferError::MissingFunction)?;
        let lowered = if registry.is_empty() {
            lower_bytecode_loop(&block)?
        } else {
            lower_bytecode_loop_with_calls(&block, registry)?
        };
        let plan = LoweredIntervalPlan::compile(lowered.program.clone())?;
        let stages = build_stages(&lowered, &plan)?;
        if stages.is_empty() {
            return Err(TransferError::NoStages);
        }
        let input_value = *lowered
            .argument_values
            .get(&0)
            .ok_or(TransferError::NoStages)?;
        if !plan.input_slots.contains_key(&input_value) {
            return Err(TransferError::MissingInput(input_value));
        }
        let compile_instructions = plan
            .code
            .iter()
            .filter(|instruction| !matches!(instruction, super::Instruction::Label(_)))
            .count();
        let compile_words = plan.encode().map(|encoded| encoded.words.len())?;
        Ok(Self {
            plan,
            stages,
            input_value,
            compile_instructions,
            compile_words,
        })
    }

    /// Execute all stages with one step budget per loop segment.
    pub fn run(&self, input: i32, budgets: &[usize]) -> Result<TransferRun, TransferError> {
        let arguments = self.default_arguments(input);
        self.run_inner(&arguments, budgets, None, None)
    }

    /// Execute with explicit values for every input value, keyed by ValueId.
    pub fn run_arguments(
        &self,
        arguments: &BTreeMap<ValueId, i32>,
        budgets: &[usize],
    ) -> Result<TransferRun, TransferError> {
        self.run_inner(arguments, budgets, None, None)
    }

    /// Execute with explicit input values and a loop-local nested call graph.
    pub fn run_loop_arguments_with_calls(
        &self,
        arguments: &BTreeMap<ValueId, i32>,
        budgets: &[usize],
        call_graph: &BTreeMap<u32, CallNode>,
        call_fuel: usize,
    ) -> Result<TransferRun, TransferError> {
        self.run_inner(arguments, budgets, None, Some((call_graph, call_fuel)))
    }

    /// Execute the loop transfer with an opt-in nested call graph for calls
    /// inside the loops.
    pub fn run_with_loop_calls(
        &self,
        input: i32,
        budgets: &[usize],
        call_graph: &BTreeMap<u32, CallNode>,
        call_fuel: usize,
    ) -> Result<TransferRun, TransferError> {
        let arguments = self.default_arguments(input);
        self.run_inner(&arguments, budgets, None, Some((call_graph, call_fuel)))
    }

    /// Execute the loop transfer, then a nested bounded call chain representing
    /// host work attached to the transfer. The same budgets govern the model.
    pub fn run_with_calls(
        &self,
        input: i32,
        budgets: &[usize],
        call: &CallNode,
        call_fuel: usize,
    ) -> Result<TransferRun, TransferError> {
        let arguments = self.default_arguments(input);
        self.run_inner(&arguments, budgets, Some((call, call_fuel)), None)
    }

    fn default_arguments(&self, input: i32) -> BTreeMap<ValueId, i32> {
        self.plan
            .input_slots
            .keys()
            .map(|value| (*value, if *value == self.input_value { input } else { 0 }))
            .collect()
    }

    fn run_inner(
        &self,
        arguments: &BTreeMap<ValueId, i32>,
        budgets: &[usize],
        call: Option<(&CallNode, usize)>,
        loop_calls: Option<(&BTreeMap<u32, CallNode>, usize)>,
    ) -> Result<TransferRun, TransferError> {
        if budgets.len() != self.stages.len() {
            return Err(TransferError::BudgetMismatch {
                stages: self.stages.len(),
                budgets: budgets.len(),
            });
        }
        let frame = self.plan.allocation.frame.len();
        let limit = frame + self.plan.input_slots.len();
        let mut machine = self.machine(limit, loop_calls);
        for (value, slot) in &self.plan.input_slots {
            let argument = arguments
                .get(value)
                .copied()
                .ok_or(TransferError::MissingInput(*value))?;
            machine.set_frame_u64(*slot, u64::from(argument as u32));
        }
        let mut steps = 0usize;
        let mut start = 0usize;
        for (index, budget) in budgets.iter().enumerate() {
            let next = self.stages.get(index + 1);
            let result = match next {
                Some(stage) => {
                    machine.run_until_label(&self.plan.code, start, stage.header, *budget)
                }
                None => machine.try_run_from(&self.plan.code, start, *budget),
            };
            let outcome = match result {
                Ok(outcome) => outcome,
                Err(MachineError::CallException) => {
                    return Err(TransferError::CallException(
                        machine.last_call.clone().map(Box::new),
                    ));
                }
                Err(error) => return Err(TransferError::Machine(error)),
            };
            steps += machine.steps;
            match outcome {
                RunOutcome::Bailed(kind) => {
                    return Err(TransferError::Bailed { stage: index, kind });
                }
                RunOutcome::Completed => {
                    if let Some(stage) = next
                        && machine.stopped_at != Some(stage.header)
                    {
                        return Err(TransferError::EarlyExit(index));
                    }
                }
            }
            let Some(next) = next else {
                let values = self.collect_results(&machine)?;
                let primary = *self
                    .plan
                    .result_values
                    .first()
                    .ok_or(TransferError::MissingLive(0))?;
                let result = *values
                    .get(&primary)
                    .ok_or(TransferError::MissingLive(primary))?;
                let (calls, call_result) = match call {
                    Some((node, fuel)) => {
                        let simulation: Simulation = simulate(node, fuel)?;
                        (simulation.calls, simulation.result)
                    }
                    None => (0, None),
                };
                return Ok(TransferRun {
                    result,
                    values,
                    stages: self.stages.len(),
                    steps,
                    calls,
                    call_result,
                    compile_instructions: self.compile_instructions,
                    compile_words: self.compile_words,
                });
            };
            let mut resumed = self.machine(limit, loop_calls);
            seed_live(&machine, &mut resumed, &next.live, &self.plan)?;
            machine = resumed;
            start = next.entry_pc;
        }
        Err(TransferError::NoStages)
    }

    fn machine(&self, limit: usize, calls: Option<(&BTreeMap<u32, CallNode>, usize)>) -> Machine {
        let mut machine = Machine::new();
        if let Some((graph, fuel)) = calls {
            machine = machine.with_calls(graph.clone(), fuel);
        }
        machine.ensure_frame(limit);
        machine.frame_limit = Some(limit);
        machine
    }

    fn collect_results(
        &self,
        machine: &Machine,
    ) -> Result<BTreeMap<ValueId, ExitValue>, TransferError> {
        let block = self
            .plan
            .program
            .blocks
            .get(self.plan.result_block)
            .ok_or(TransferError::EarlyExit(self.stages.len()))?;
        let position = Position {
            block: block.id,
            index: block.instructions.len() as u32,
        };
        let mut values = BTreeMap::new();
        for value in &self.plan.result_values {
            let kind = *self
                .plan
                .program
                .value_kinds
                .get(value)
                .ok_or(TransferError::MissingLive(*value))?;
            if let Some(location) = self.plan.allocation.location_at(*value, position) {
                values.insert(*value, read_value(machine, location, kind, *value)?);
            } else if let Some(remat) = self.plan.allocation.remat_at(*value, position) {
                values.insert(
                    *value,
                    remat.evaluate().ok_or(TransferError::MissingLive(*value))?,
                );
            }
        }
        Ok(values)
    }
}

fn build_stages(
    lowered: &LoweredBytecodeLoop,
    plan: &LoweredIntervalPlan,
) -> Result<Vec<LoopStage>, TransferError> {
    let mut stages = Vec::new();
    for (real, block) in lowered.cfg.blocks.iter().enumerate() {
        let header = match lowered.block_map[real] {
            Some(header) => header,
            None => continue,
        };
        let is_header = block
            .predecessors
            .iter()
            .any(|predecessor| *predecessor > real);
        if !is_header
            || stages
                .iter()
                .any(|stage: &LoopStage| stage.header == header)
        {
            continue;
        }
        let entry_pc = plan
            .code
            .iter()
            .position(
                |instruction| matches!(instruction, super::Instruction::Label(id) if *id == header),
            )
            .ok_or(TransferError::MissingLive(0))?;
        let position = Position {
            block: header,
            index: 0,
        };
        let numeric = &plan.program.blocks[header as usize];
        let mut live = BTreeMap::new();
        for value in &plan.liveness.live_in[header as usize] {
            let location = plan
                .allocation
                .location_at(*value, position)
                .ok_or(TransferError::MissingLive(*value))?;
            live.insert(*value, location);
        }
        for phi in &numeric.phis {
            let location = plan
                .allocation
                .location_at(phi.dst, position)
                .ok_or(TransferError::MissingLive(phi.dst))?;
            live.insert(phi.dst, location);
        }
        stages.push(LoopStage {
            header,
            entry_pc,
            bytecode_pc: block.bytes.start as u32,
            live,
        });
    }
    stages.sort_by_key(|stage| stage.bytecode_pc);
    Ok(stages)
}

fn seed_live(
    from: &Machine,
    to: &mut Machine,
    live: &BTreeMap<ValueId, Location>,
    plan: &LoweredIntervalPlan,
) -> Result<(), TransferError> {
    for (value, location) in live {
        let kind = *plan
            .program
            .value_kinds
            .get(value)
            .ok_or(TransferError::MissingLive(*value))?;
        let computed = read_value(from, *location, kind, *value)?;
        set_location(to, *location, computed, *value)?;
    }
    Ok(())
}

fn read_value(
    machine: &Machine,
    location: Location,
    kind: super::adapter::NumericKind,
    value: ValueId,
) -> Result<ExitValue, TransferError> {
    Ok(match (location, kind) {
        (Location::Gpr(register), super::adapter::NumericKind::Int32) => {
            ExitValue::Int32(machine.u64(register) as u32 as i32)
        }
        (Location::Gpr(register), super::adapter::NumericKind::Int52) => {
            ExitValue::Int52(machine.u64(register) as i64)
        }
        (Location::Fpr(register), super::adapter::NumericKind::Double) => {
            ExitValue::Double(machine.f64(register))
        }
        (Location::Frame(slot), super::adapter::NumericKind::Int32) => {
            ExitValue::Int32(machine.frame_u64(slot) as u32 as i32)
        }
        (Location::Frame(slot), super::adapter::NumericKind::Int52) => {
            ExitValue::Int52(machine.frame_u64(slot) as i64)
        }
        (Location::Frame(slot), super::adapter::NumericKind::Double) => {
            ExitValue::Double(machine.frame_f64(slot))
        }
        _ => return Err(TransferError::LocationKind { value, location }),
    })
}

fn set_location(
    machine: &mut Machine,
    location: Location,
    value: ExitValue,
    id: ValueId,
) -> Result<(), TransferError> {
    match (location, value) {
        (Location::Gpr(register), ExitValue::Int32(value)) => {
            machine.set_u64(register, u64::from(value as u32));
        }
        (Location::Gpr(register), ExitValue::Int52(value)) => {
            machine.set_u64(register, value as u64);
        }
        (Location::Fpr(register), ExitValue::Double(value)) => machine.set_f64(register, value),
        (Location::Frame(slot), ExitValue::Int32(value)) => {
            machine.set_frame_u64(slot, u64::from(value as u32));
        }
        (Location::Frame(slot), ExitValue::Int52(value)) => {
            machine.set_frame_u64(slot, value as u64);
        }
        (Location::Frame(slot), ExitValue::Double(value)) => machine.set_frame_f64(slot, value),
        _ => {
            return Err(TransferError::LocationKind {
                value: id,
                location,
            });
        }
    }
    Ok(())
}
