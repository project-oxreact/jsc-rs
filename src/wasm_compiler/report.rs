// SPDX-License-Identifier: BSD-3-Clause
//! What the tier did with each function of an instance: compiled it, refused
//! it and why, or has not been asked yet. A compiled function also lists the
//! instructions its blocks leave to the shared dispatcher and the blocks that
//! run in the portable evaluator for want of a native form.

use super::{Plan, Report};
use crate::wasm_exec::compile::{Func, Op};
use std::collections::BTreeMap;

/// Why a function stays interpreted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decline {
    /// More parameter, local and operand slots than a block passes on.
    Slots,
    /// More instructions than the tier lowers.
    Code,
    /// More branch table entries than the tier lowers.
    Targets,
    /// The function's signature is not one the instance can name.
    Signature,
    /// More blocks or values than the tier keeps for one function.
    Graph,
    /// The module's allowance of work or of values is spent.
    Budget,
    /// The dispatcher would do most of the work, so compiling would not pay.
    Steps,
    /// The instruction at this index has operands the tier cannot type.
    Instruction { pc: usize, name: String },
}

impl std::fmt::Display for Decline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Slots => f.write_str("slots"),
            Self::Code => f.write_str("code-size"),
            Self::Targets => f.write_str("branch-targets"),
            Self::Signature => f.write_str("signature"),
            Self::Graph => f.write_str("graph-size"),
            Self::Budget => f.write_str("module-budget"),
            Self::Steps => f.write_str("dispatcher-steps"),
            Self::Instruction { pc, name } => write!(f, "instruction:{name}@{pc}"),
        }
    }
}

/// What the tier holds for a function.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FunctionTier {
    /// Never hot enough to be looked at.
    Cold,
    /// Refused; it runs in the interpreter.
    Declined(Decline),
    Compiled {
        blocks: usize,
        /// Blocks with machine code.
        native: usize,
        /// The instructions that end a block and run in the dispatcher.
        steps: BTreeMap<String, usize>,
        /// Why blocks have no machine code: the first operation without a
        /// native form, or `allowance` when the module's share is used up.
        evaluated: BTreeMap<String, usize>,
    },
}

/// One function, by its index in the module's function space.
///
/// `tier` says what was emitted. Only `native_runs` and `evaluator_runs` say
/// that compiled code ran: each counts entries into a block, region or call
/// site, one of which may repeat a loop many times. Code that a caller's site
/// holds for its callee is counted with the caller.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FunctionReport {
    pub index: u32,
    pub instructions: usize,
    pub tier: FunctionTier,
    /// Calls of the function, in whatever tier they ran. The tier's profile
    /// counts these and the backedges, so both are 0 where it is off.
    pub calls: u64,
    /// Loop backedges taken, in whatever tier.
    pub backedges: u64,
    /// Entries into machine code.
    pub native_runs: u64,
    /// Entries into the portable evaluator, which runs blocks that have no
    /// machine code.
    pub evaluator_runs: u64,
    pub traps: u64,
}

impl std::fmt::Display for FunctionReport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "fn={} instructions={} calls={} backedges={} traps={} native-runs={} \
             evaluator-runs={} ",
            self.index,
            self.instructions,
            self.calls,
            self.backedges,
            self.traps,
            self.native_runs,
            self.evaluator_runs
        )?;
        let list = |map: &BTreeMap<String, usize>| {
            if map.is_empty() {
                return "-".to_string();
            }
            let items: Vec<_> = map.iter().map(|(k, n)| format!("{k}*{n}")).collect();
            items.join(",")
        };
        match &self.tier {
            FunctionTier::Cold => f.write_str("status=cold"),
            FunctionTier::Declined(why) => write!(f, "status=fallback reason={why}"),
            FunctionTier::Compiled {
                blocks,
                native,
                steps,
                evaluated,
            } => write!(
                f,
                "status=compiled blocks={blocks} native={native} steps={} evaluated={}",
                list(steps),
                list(evaluated)
            ),
        }
    }
}

/// The variant name of an instruction, with its own sub-opcode if it has one.
pub(super) fn name(op: Op) -> String {
    let debug = format!("{op:?}");
    match op {
        Op::Numeric(n) | Op::TruncSat(n) | Op::Wide(n) => {
            let head = debug.split('(').next().unwrap_or_default();
            format!("{head}:0x{n:02x}")
        }
        Op::Gc(inner) => {
            let inner = format!("{inner:?}");
            inner
                .split([' ', '{', '('])
                .next()
                .unwrap_or_default()
                .to_string()
        }
        _ => debug
            .split([' ', '{', '('])
            .next()
            .unwrap_or_default()
            .to_string(),
    }
}

fn compiled(plan: &Plan) -> FunctionTier {
    let mut steps = BTreeMap::new();
    let mut evaluated = BTreeMap::new();
    let mut native = 0;
    for (&pc, block) in &plan.blocks {
        if block.transfers.is_none() && !matches!(block.exit, Op::Return) {
            *steps.entry(name(block.exit)).or_insert(0) += 1;
        }
        if plan.is_native(pc) {
            native += 1;
        } else {
            *evaluated.entry(plan.evaluated_reason(pc)).or_insert(0) += 1;
        }
    }
    FunctionTier::Compiled {
        blocks: plan.blocks.len(),
        native,
        steps,
        evaluated,
    }
}

/// One row at a time, so that reporting a module of any size holds one row.
pub(crate) fn functions(
    funcs: &[Func],
    imported: usize,
) -> impl Iterator<Item = FunctionReport> + '_ {
    funcs.iter().enumerate().map(move |(i, f)| {
        let profile = f.profile().unwrap_or_default();
        let tier = match f.plan.borrow().as_ref() {
            Some(plan) => compiled(plan),
            None => match f.declined.borrow().as_ref() {
                Some(why) => FunctionTier::Declined(why.clone()),
                None => FunctionTier::Cold,
            },
        };
        let mut ran = Report::default();
        if let Some(plan) = f.plan.borrow().as_ref() {
            plan.tally(&mut ran);
        }
        FunctionReport {
            index: u32::try_from(imported + i).unwrap_or(u32::MAX),
            instructions: f.code.len(),
            tier,
            calls: profile.entries,
            backedges: profile.backedges,
            native_runs: ran.native_entries,
            evaluator_runs: ran.ir_entries,
            traps: profile.traps,
        }
    })
}
