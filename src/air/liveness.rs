// Adapted from WebKit Source/WTF/wtf/Liveness.h, Source/WTF/wtf/GraphOrdering.h,
// and Source/JavaScriptCore/b3/air/AirLiveness.h, AirLivenessAdapter.h,
// AirInstInlines.h, AirTmpInlines.h and AirCFG.h.
// See air/WEBKIT-LICENSES for the original notices and terms.
// Original jsc-rs contributions are BSD-3-Clause (see LICENSE).
// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause

//! Backward temporary liveness over a typed Air CFG.

use super::{Bank, Block, Boundary, Code, Inst, Role, Temperature, Tmp};
use std::collections::{BTreeMap, BTreeSet};

/// Largest procedure this solver will accept.
pub const MAX_BLOCKS: usize = 65_536;
/// Largest instruction list in one block.
pub const MAX_INSTS: usize = 65_536;
/// Mentions plus clobbers on one instruction.
pub const MAX_OPERANDS: usize = 4_096;
/// Highest temporary index in one bank. The index itself is legal.
pub const MAX_TMP_INDEX: u32 = 1_048_575;

/// 8 MiB of bits for one live-set matrix, as in WTF `Liveness`.
pub(super) const DENSE_MATRIX_BIT_BUDGET: u64 = 64 * 1024 * 1024;

const WORD_BITS: u32 = 64;
const REVISIT: u32 = 1 << 31;

/// Which matrix the fixed point uses. `Auto` picks sparse when
/// `blocks * indices` exceeds the dense storage limit of 67,108,864 bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Storage {
    #[default]
    Auto,
    Dense,
    Sparse,
}

/// Bank filter, cold-use cutoff and matrix choice.
///
/// `bank: None` is unified liveness: GP indices stay as they are and FP
/// indices follow the GP range, matching `Tmp::linearlyIndexed`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    pub bank: Option<Bank>,
    pub minimum_temperature: Temperature,
    pub storage: Storage,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            bank: None,
            minimum_temperature: Temperature::Cold,
            storage: Storage::Auto,
        }
    }
}

/// Why a procedure is not a legal liveness input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    BlockLimit {
        blocks: usize,
    },
    InstLimit {
        block: u32,
        insts: usize,
    },
    OperandLimit {
        block: u32,
        inst: u32,
        operands: usize,
    },
    SuccessorOutOfRange {
        block: u32,
        successor: u32,
    },
    DuplicateSuccessor {
        block: u32,
        successor: u32,
    },
    TmpIndexLimit {
        tmp: Tmp,
    },
    /// Early use with early def, or late use with late def, including clobbers.
    /// Air leaves those pairs undefined.
    ConflictingRole {
        block: u32,
        inst: u32,
        tmp: Tmp,
    },
    /// `Storage::Dense` was requested for a matrix past the bit budget.
    DenseBudget {
        bits: u64,
    },
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BlockLimit { blocks } => {
                write!(f, "{blocks} blocks exceeds the limit of {MAX_BLOCKS}")
            }
            Self::InstLimit { block, insts } => {
                write!(
                    f,
                    "block {block} has {insts} instructions, limit is {MAX_INSTS}"
                )
            }
            Self::OperandLimit {
                block,
                inst,
                operands,
            } => write!(
                f,
                "block {block} instruction {inst} has {operands} operands, limit is {MAX_OPERANDS}"
            ),
            Self::SuccessorOutOfRange { block, successor } => {
                write!(f, "block {block} successor {successor} is not a block")
            }
            Self::DuplicateSuccessor { block, successor } => {
                write!(f, "block {block} lists successor {successor} twice")
            }
            Self::TmpIndexLimit { tmp } => {
                write!(f, "{tmp} exceeds the temporary index limit")
            }
            Self::ConflictingRole { block, inst, tmp } => write!(
                f,
                "block {block} instruction {inst} uses and defines {tmp} in the same phase"
            ),
            Self::DenseBudget { bits } => {
                write!(f, "dense liveness matrix of {bits} bits exceeds the budget")
            }
        }
    }
}

impl std::error::Error for Error {}

/// Live-in, live-out and one [`Boundary`] per instruction edge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockLiveness {
    pub live_in: BTreeSet<Tmp>,
    pub live_out: BTreeSet<Tmp>,
    pub boundaries: Vec<Boundary>,
}

/// Result of [`analyze`]. `storage` is the matrix that ran, never `Auto`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Liveness {
    pub blocks: Vec<BlockLiveness>,
    pub storage: Storage,
}

pub(super) fn prefers_sparse(blocks: u64, indices: u64) -> bool {
    blocks.saturating_mul(indices) > DENSE_MATRIX_BIT_BUDGET
}

/// Solve temporary liveness. Successor order does not affect the sets.
#[must_use = "liveness errors are returned, not logged"]
pub fn analyze(code: &Code, options: Options) -> Result<Liveness, Error> {
    let preds = validate(code)?;
    let space = Space::build(code, options.bank);
    let actions = build_actions(code, &space, options.minimum_temperature);
    let bits = (code.blocks.len() as u64).saturating_mul(u64::from(space.len()));
    let sparse = match options.storage {
        Storage::Sparse => true,
        Storage::Dense if prefers_sparse(code.blocks.len() as u64, u64::from(space.len())) => {
            return Err(Error::DenseBudget { bits });
        }
        Storage::Dense | Storage::Auto => {
            prefers_sparse(code.blocks.len() as u64, u64::from(space.len()))
        }
    };
    let solved = if sparse {
        solve_sparse(&actions, &preds)
    } else {
        solve_dense(code, &actions, &preds, space.len())
    };
    let storage = if sparse {
        Storage::Sparse
    } else {
        Storage::Dense
    };
    Ok(assemble(code, &space, &actions, &solved, storage))
}

pub(super) fn validate(code: &Code) -> Result<Vec<Vec<u32>>, Error> {
    if code.blocks.len() > MAX_BLOCKS {
        return Err(Error::BlockLimit {
            blocks: code.blocks.len(),
        });
    }
    let count = u32::try_from(code.blocks.len()).expect("block limit fits in u32");
    let mut preds = vec![Vec::new(); code.blocks.len()];
    for (block_index, block) in code.blocks.iter().enumerate() {
        let block_id = block_index as u32;
        if block.insts.len() > MAX_INSTS {
            return Err(Error::InstLimit {
                block: block_id,
                insts: block.insts.len(),
            });
        }
        let mut seen = BTreeSet::new();
        for &successor in &block.successors {
            if successor >= count {
                return Err(Error::SuccessorOutOfRange {
                    block: block_id,
                    successor,
                });
            }
            if !seen.insert(successor) {
                return Err(Error::DuplicateSuccessor {
                    block: block_id,
                    successor,
                });
            }
            preds[successor as usize].push(block_id);
        }
        for (inst_index, inst) in block.insts.iter().enumerate() {
            check_inst(block_id, inst_index as u32, inst)?;
        }
    }
    Ok(preds)
}

fn check_inst(block: u32, inst_index: u32, inst: &Inst) -> Result<(), Error> {
    let operands = inst.mentions.len() + inst.early_clobbers.len() + inst.late_clobbers.len();
    if operands > MAX_OPERANDS {
        return Err(Error::OperandLimit {
            block,
            inst: inst_index,
            operands,
        });
    }
    for mention in &inst.mentions {
        check_index(mention.tmp)?;
    }
    for &tmp in inst.early_clobbers.iter().chain(&inst.late_clobbers) {
        check_index(tmp)?;
    }
    conflicting_role(block, inst_index, inst)
}

fn check_index(tmp: Tmp) -> Result<(), Error> {
    if tmp.index > MAX_TMP_INDEX {
        Err(Error::TmpIndexLimit { tmp })
    } else {
        Ok(())
    }
}

fn conflicting_role(block: u32, inst_index: u32, inst: &Inst) -> Result<(), Error> {
    const EARLY_USE: u8 = 1;
    const EARLY_DEF: u8 = 2;
    const LATE_USE: u8 = 4;
    const LATE_DEF: u8 = 8;
    let mut flags: BTreeMap<Tmp, u8> = BTreeMap::new();
    let mut note = |tmp: Tmp, bits: u8| -> Result<(), Error> {
        let combined = flags.entry(tmp).or_insert(0);
        *combined |= bits;
        if *combined & EARLY_USE != 0 && *combined & EARLY_DEF != 0
            || *combined & LATE_USE != 0 && *combined & LATE_DEF != 0
        {
            return Err(Error::ConflictingRole {
                block,
                inst: inst_index,
                tmp,
            });
        }
        Ok(())
    };
    for mention in &inst.mentions {
        let mut bits = 0;
        if mention.role.is_early_use() {
            bits |= EARLY_USE;
        }
        if mention.role.is_early_def() {
            bits |= EARLY_DEF;
        }
        if mention.role.is_late_use() {
            bits |= LATE_USE;
        }
        if mention.role.is_late_def() {
            bits |= LATE_DEF;
        }
        note(mention.tmp, bits)?;
    }
    for &tmp in &inst.early_clobbers {
        note(tmp, EARLY_DEF)?;
    }
    for &tmp in &inst.late_clobbers {
        note(tmp, LATE_DEF)?;
    }
    Ok(())
}

struct Space {
    filter: Option<Bank>,
    gp_len: u32,
    fp_len: u32,
}

impl Space {
    fn build(code: &Code, filter: Option<Bank>) -> Self {
        let mut space = Self {
            filter,
            gp_len: 0,
            fp_len: 0,
        };
        for block in &code.blocks {
            for inst in &block.insts {
                for mention in &inst.mentions {
                    space.observe(mention.tmp);
                }
                for &tmp in inst.early_clobbers.iter().chain(&inst.late_clobbers) {
                    space.observe(tmp);
                }
            }
        }
        space
    }

    fn observe(&mut self, tmp: Tmp) {
        if self.filter.is_some_and(|bank| bank != tmp.bank) {
            return;
        }
        let len = tmp.index + 1;
        match tmp.bank {
            Bank::Gp => self.gp_len = self.gp_len.max(len),
            Bank::Fp => self.fp_len = self.fp_len.max(len),
        }
    }

    fn len(&self) -> u32 {
        match self.filter {
            Some(Bank::Gp) => self.gp_len,
            Some(Bank::Fp) => self.fp_len,
            None => self.gp_len + self.fp_len,
        }
    }

    fn index(&self, tmp: Tmp) -> Option<u32> {
        match (self.filter, tmp.bank) {
            (Some(Bank::Gp), Bank::Fp) | (Some(Bank::Fp), Bank::Gp) => None,
            (Some(Bank::Gp), Bank::Gp) | (None, Bank::Gp) | (Some(Bank::Fp), Bank::Fp) => {
                Some(tmp.index)
            }
            (None, Bank::Fp) => Some(self.gp_len + tmp.index),
        }
    }

    fn tmp(&self, index: u32) -> Tmp {
        match self.filter {
            Some(Bank::Gp) => Tmp::gp(index),
            Some(Bank::Fp) => Tmp::fp(index),
            None if index < self.gp_len => Tmp::gp(index),
            None => Tmp::fp(index - self.gp_len),
        }
    }
}

struct BlockActions {
    uses: Vec<BTreeSet<u32>>,
    defs: Vec<BTreeSet<u32>>,
}

fn build_actions(code: &Code, space: &Space, minimum: Temperature) -> Vec<BlockActions> {
    code.blocks
        .iter()
        .map(|block| actions_for(block, space, minimum))
        .collect()
}

fn actions_for(block: &Block, space: &Space, minimum: Temperature) -> BlockActions {
    let mut uses = vec![BTreeSet::new(); block.insts.len() + 1];
    let mut defs = vec![BTreeSet::new(); block.insts.len() + 1];
    for (inst_index, inst) in block.insts.iter().enumerate() {
        record_inst(inst, inst_index, space, minimum, &mut uses, &mut defs);
    }
    BlockActions { uses, defs }
}

fn record_inst(
    inst: &Inst,
    inst_index: usize,
    space: &Space,
    minimum: Temperature,
    uses: &mut [BTreeSet<u32>],
    defs: &mut [BTreeSet<u32>],
) {
    for mention in &inst.mentions {
        if !mention.role.accepts(minimum) {
            continue;
        }
        let Some(index) = space.index(mention.tmp) else {
            continue;
        };
        place_role(mention.role, index, inst_index, uses, defs);
    }
    for &tmp in &inst.early_clobbers {
        if let Some(index) = space.index(tmp) {
            defs[inst_index].insert(index);
        }
    }
    for &tmp in &inst.late_clobbers {
        if let Some(index) = space.index(tmp) {
            defs[inst_index + 1].insert(index);
        }
    }
}

fn place_role(
    role: Role,
    index: u32,
    inst_index: usize,
    uses: &mut [BTreeSet<u32>],
    defs: &mut [BTreeSet<u32>],
) {
    if role.is_early_use() {
        uses[inst_index].insert(index);
    }
    if role.is_early_def() {
        defs[inst_index].insert(index);
    }
    if role.is_late_use() {
        uses[inst_index + 1].insert(index);
    }
    if role.is_late_def() {
        defs[inst_index + 1].insert(index);
    }
}

struct Solved {
    live_in: Vec<BTreeSet<u32>>,
    live_out: Vec<BTreeSet<u32>>,
}

fn solve_dense(code: &Code, actions: &[BlockActions], preds: &[Vec<u32>], indices: u32) -> Solved {
    let blocks = code.blocks.len();
    let words = words_for_bits(indices);
    let mut generated = vec![0u64; blocks * words];
    let mut kill = vec![0u64; blocks * words];
    let mut live_in = vec![0u64; blocks * words];
    let mut live_out = vec![0u64; blocks * words];
    for (block, action) in actions.iter().enumerate() {
        local_gen_kill(
            action,
            row_mut(&mut generated, block, words),
            row_mut(&mut kill, block, words),
            row_mut(&mut live_out, block, words),
        );
    }
    // Reverse postorder from block 0, then blocks the walk did not reach.
    // Popping the end visits successors before predecessors on the first pass.
    let mut worklist = reverse_postorder(code);
    let mut dirty = vec![true; blocks];
    while let Some(block) = worklist.pop() {
        let block = block as usize;
        dirty[block] = false;
        let changed = transfer_row(
            row_mut(&mut live_in, block, words),
            row(&live_out, block, words),
            row(&generated, block, words),
            row(&kill, block, words),
        );
        if !changed {
            continue;
        }
        let incoming = row(&live_in, block, words).to_vec();
        for &pred in &preds[block] {
            let pred = pred as usize;
            if or_row(row_mut(&mut live_out, pred, words), &incoming) && !dirty[pred] {
                dirty[pred] = true;
                worklist.push(pred as u32);
            }
        }
    }
    Solved {
        live_in: rows_to_sets(&live_in, blocks, words),
        live_out: rows_to_sets(&live_out, blocks, words),
    }
}

fn local_gen_kill(
    action: &BlockActions,
    generated: &mut [u64],
    kill: &mut [u64],
    live_out: &mut [u64],
) {
    let last = action.uses.len() - 1;
    for boundary in (0..action.uses.len()).rev() {
        if boundary == last {
            for &index in &action.uses[boundary] {
                set_bit(live_out, index);
            }
        } else {
            for &index in &action.uses[boundary] {
                set_bit(generated, index);
            }
        }
        for &index in &action.defs[boundary] {
            clear_bit(generated, index);
            set_bit(kill, index);
        }
    }
}

fn transfer_row(live_in: &mut [u64], live_out: &[u64], generated: &[u64], kill: &[u64]) -> bool {
    let mut changed = false;
    for index in 0..live_in.len() {
        let new = generated[index] | (live_out[index] & !kill[index]);
        changed |= new != live_in[index];
        live_in[index] = new;
    }
    changed
}

fn or_row(dest: &mut [u64], src: &[u64]) -> bool {
    let mut changed = false;
    for (dest, src) in dest.iter_mut().zip(src) {
        let new = *dest | *src;
        changed |= new != *dest;
        *dest = new;
    }
    changed
}

fn solve_sparse(actions: &[BlockActions], preds: &[Vec<u32>]) -> Solved {
    let blocks = actions.len();
    let mut head = vec![BTreeSet::new(); blocks];
    let mut tail: Vec<BTreeSet<u32>> = actions
        .iter()
        .map(|action| action.uses.last().cloned().unwrap_or_default())
        .collect();
    let mut dirty = vec![true; blocks];
    let mut worklist: Vec<usize> = (0..blocks).collect();
    while let Some(block) = worklist.pop() {
        dirty[block] = false;
        let mut work = tail[block].clone();
        for boundary in (0..actions[block].uses.len()).rev() {
            work.extend(&actions[block].uses[boundary]);
            for def in &actions[block].defs[boundary] {
                work.remove(def);
            }
        }
        let mut delta = Vec::new();
        for bit in work {
            if head[block].insert(bit) {
                delta.push(bit);
            }
        }
        if delta.is_empty() {
            continue;
        }
        for &pred in &preds[block] {
            let pred = pred as usize;
            let mut changed = false;
            for bit in &delta {
                changed |= tail[pred].insert(*bit);
            }
            if changed && !dirty[pred] {
                dirty[pred] = true;
                worklist.push(pred);
            }
        }
    }
    Solved {
        live_in: head,
        live_out: tail,
    }
}

fn reverse_postorder(code: &Code) -> Vec<u32> {
    let count = code.blocks.len();
    if count == 0 {
        return Vec::new();
    }
    let mut visited = vec![false; count];
    let mut stack = vec![0u32];
    let mut order = Vec::new();
    while let Some(entry) = stack.pop() {
        if entry & REVISIT != 0 {
            order.push(entry & !REVISIT);
            continue;
        }
        if visited[entry as usize] {
            continue;
        }
        visited[entry as usize] = true;
        stack.push(entry | REVISIT);
        for &successor in &code.blocks[entry as usize].successors {
            if !visited[successor as usize] {
                stack.push(successor);
            }
        }
    }
    order.reverse();
    for index in 0..count as u32 {
        if !visited[index as usize] {
            visited[index as usize] = true;
            order.push(index);
        }
    }
    order
}

fn assemble(
    code: &Code,
    space: &Space,
    actions: &[BlockActions],
    solved: &Solved,
    storage: Storage,
) -> Liveness {
    let blocks = code
        .blocks
        .iter()
        .enumerate()
        .map(|(index, _block)| {
            assemble_block(
                space,
                &actions[index],
                &solved.live_in[index],
                &solved.live_out[index],
            )
        })
        .collect();
    Liveness { blocks, storage }
}

fn assemble_block(
    space: &Space,
    action: &BlockActions,
    live_in: &BTreeSet<u32>,
    live_out: &BTreeSet<u32>,
) -> BlockLiveness {
    let mut boundaries = Vec::with_capacity(action.uses.len());
    let mut live = map_set(space, live_out);
    for boundary in (0..action.uses.len()).rev() {
        if boundary + 1 < action.uses.len() {
            for def in &action.defs[boundary + 1] {
                live.remove(&space.tmp(*def));
            }
            for use_index in &action.uses[boundary] {
                live.insert(space.tmp(*use_index));
            }
        }
        boundaries.push(Boundary {
            uses: map_set(space, &action.uses[boundary]),
            defs: map_set(space, &action.defs[boundary]),
            live: live.clone(),
        });
    }
    boundaries.reverse();
    let live_out = boundaries
        .last()
        .map(|boundary| boundary.live.clone())
        .unwrap_or_default();
    BlockLiveness {
        live_in: map_set(space, live_in),
        live_out,
        boundaries,
    }
}

fn map_set(space: &Space, bits: &BTreeSet<u32>) -> BTreeSet<Tmp> {
    bits.iter().copied().map(|index| space.tmp(index)).collect()
}

fn words_for_bits(bits: u32) -> usize {
    (bits as usize).div_ceil(WORD_BITS as usize)
}

fn row(matrix: &[u64], block: usize, words: usize) -> &[u64] {
    let start = block * words;
    &matrix[start..start + words]
}

fn row_mut(matrix: &mut [u64], block: usize, words: usize) -> &mut [u64] {
    let start = block * words;
    &mut matrix[start..start + words]
}

fn set_bit(row: &mut [u64], index: u32) {
    row[(index / WORD_BITS) as usize] |= 1u64 << (index % WORD_BITS);
}

fn clear_bit(row: &mut [u64], index: u32) {
    row[(index / WORD_BITS) as usize] &= !(1u64 << (index % WORD_BITS));
}

fn rows_to_sets(matrix: &[u64], blocks: usize, words: usize) -> Vec<BTreeSet<u32>> {
    (0..blocks)
        .map(|block| {
            let mut set = BTreeSet::new();
            for (word_index, mut word) in row(matrix, block, words).iter().copied().enumerate() {
                while word != 0 {
                    let bit = word.trailing_zeros();
                    word &= word - 1;
                    set.insert((word_index as u32) * WORD_BITS + bit);
                }
            }
            set
        })
        .collect()
}
