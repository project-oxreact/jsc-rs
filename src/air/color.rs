// Adapted from WebKit Source/JavaScriptCore/b3/air/AirAllocateRegistersByGreedy.cpp
// (physical registers are assigned before temporaries, a preferred register is
// tried before the rest of the palette, and a temporary that fits nowhere is
// spilled).
// See air/WEBKIT-LICENSES for the original notice and terms.
// Original jsc-rs contributions are BSD-3-Clause (see LICENSE).
// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause

//! Deterministic coloring of one Air bank.
//!
//! The interference graph says which temporaries cannot share a register.
//! Precolored registers are fixed first. Every other temporary, most
//! constrained first, takes its move partner's register when that register
//! is free, otherwise the first free entry of the palette. A temporary the
//! palette cannot hold is listed in [`Coloring::spills`]. Nothing is rewritten
//! and no spill code is inserted.

use super::{
    Bank, Code, InterferenceError, Options, Role, Storage, Temperature, Tmp, build_interference,
};
use std::collections::{BTreeMap, BTreeSet};

/// Registers the caller may offer as the allocatable palette.
pub const MAX_PALETTE: usize = 64;

/// Precolored temporaries accepted for one bank.
pub const MAX_PRECOLORED: usize = super::MAX_GRAPH_VERTICES;

/// One bank, the register priority order, and registers that are already taken.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColorOptions {
    pub bank: Bank,
    /// First entry is tried first, matching `regsInPriorityOrder`.
    pub palette: Vec<u32>,
    /// Physical registers and any other temporaries whose color is fixed.
    /// The color does not have to be in [`Self::palette`] (a pinned register).
    pub precolored: BTreeMap<Tmp, u32>,
    pub minimum_temperature: Temperature,
    pub storage: Storage,
}

impl Default for ColorOptions {
    fn default() -> Self {
        Self {
            bank: Bank::Gp,
            palette: Vec::new(),
            precolored: BTreeMap::new(),
            minimum_temperature: Temperature::Cold,
            storage: Storage::Auto,
        }
    }
}

/// Why a bank could not be colored. Spill is not an error; it is reported
/// on [`Coloring`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ColorError {
    Interference(InterferenceError),
    PaletteLimit {
        len: usize,
    },
    DuplicatePalette {
        register: u32,
    },
    RegisterLimit {
        register: u32,
    },
    PrecoloredLimit {
        count: usize,
    },
    PrecoloredBank {
        tmp: Tmp,
    },
    PrecoloredIndex {
        tmp: Tmp,
    },
    /// Two interfering precolored temporaries were given the same register.
    PrecoloredConflict {
        left: Tmp,
        right: Tmp,
        register: u32,
    },
}

impl std::fmt::Display for ColorError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Interference(error) => write!(f, "{error}"),
            Self::PaletteLimit { len } => {
                write!(f, "palette has {len} registers, limit is {MAX_PALETTE}")
            }
            Self::DuplicatePalette { register } => {
                write!(f, "palette lists register {register} twice")
            }
            Self::RegisterLimit { register } => {
                write!(f, "register {register} exceeds the temporary index limit")
            }
            Self::PrecoloredLimit { count } => {
                write!(
                    f,
                    "{count} precolored temporaries exceeds the limit of {MAX_PRECOLORED}"
                )
            }
            Self::PrecoloredBank { tmp } => {
                write!(f, "precolored {tmp} is not in the colored bank")
            }
            Self::PrecoloredIndex { tmp } => {
                write!(f, "precolored {tmp} exceeds the temporary index limit")
            }
            Self::PrecoloredConflict {
                left,
                right,
                register,
            } => write!(
                f,
                "precolored {left} and {right} interfere and both require register {register}"
            ),
        }
    }
}

impl std::error::Error for ColorError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Interference(error) => Some(error),
            _ => None,
        }
    }
}

/// Register assignment for one bank. `assignment` includes precolored
/// temporaries. `spills` are temporaries the palette could not hold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Coloring {
    pub bank: Bank,
    pub assignment: BTreeMap<Tmp, u32>,
    pub spills: BTreeSet<Tmp>,
}

impl Coloring {
    pub fn register(&self, tmp: Tmp) -> Option<u32> {
        self.assignment.get(&tmp).copied()
    }

    pub fn spilled(&self, tmp: Tmp) -> bool {
        self.spills.contains(&tmp)
    }
}

/// Color `options.bank`. The other bank is ignored.
///
/// Most-constrained temporaries are colored first (higher interference
/// degree, then lower index) so the order is fixed for a given graph.
/// A coalescable move prefers the register already given to its partner,
/// including a pinned register that is not in the palette. There is no
/// eviction and no live-range split: the temporary is spilled instead.
///
/// ```
/// use jsc_rs::air::{Block, Code, ColorOptions, Inst, Mention, Role, Tmp, color};
/// let tmp = Tmp::gp(8);
/// let code = Code::new([Block::new(
///     [
///         Inst::mentions([Mention::new(tmp, Role::Def)]),
///         Inst::mentions([Mention::new(tmp, Role::Use)]),
///     ],
///     [],
/// )]);
/// let colored = color(
///     &code,
///     &ColorOptions {
///         palette: vec![3, 4],
///         ..ColorOptions::default()
///     },
/// )?;
/// assert_eq!(colored.register(tmp), Some(3));
/// assert!(colored.spills.is_empty());
/// # Ok::<(), jsc_rs::air::ColorError>(())
/// ```
#[must_use = "coloring errors are returned, not logged"]
pub fn color(code: &Code, options: &ColorOptions) -> Result<Coloring, ColorError> {
    validate_options(options)?;
    let interference = build_interference(
        code,
        Options {
            bank: Some(options.bank),
            minimum_temperature: options.minimum_temperature,
            storage: options.storage,
        },
    )
    .map_err(ColorError::Interference)?;
    let graph = match options.bank {
        Bank::Gp => interference.gp,
        Bank::Fp => interference.fp,
    };
    for (&tmp, &register) in &options.precolored {
        for neighbor in graph.neighbors(tmp) {
            if options.precolored.get(&neighbor).copied() == Some(register) {
                let (left, right) = if tmp < neighbor {
                    (tmp, neighbor)
                } else {
                    (neighbor, tmp)
                };
                return Err(ColorError::PrecoloredConflict {
                    left,
                    right,
                    register,
                });
            }
        }
    }

    let moves = move_pairs(code, options.bank);
    let (weights, loop_hot) = mention_weights(code, options.bank);
    let mut assignment = options.precolored.clone();
    let mut degree = BTreeMap::new();
    for &tmp in graph.vertices() {
        degree.insert(tmp, graph.neighbors(tmp).count());
    }
    let mut order: Vec<Tmp> = graph
        .vertices()
        .iter()
        .copied()
        .filter(|tmp| !assignment.contains_key(tmp))
        .collect();
    order.sort_by(|left, right| {
        loop_hot
            .contains(right)
            .cmp(&loop_hot.contains(left))
            .then_with(|| degree[right].cmp(&degree[left]))
            .then_with(|| {
                weights
                    .get(right)
                    .copied()
                    .unwrap_or(0)
                    .cmp(&weights.get(left).copied().unwrap_or(0))
            })
            .then(left.index.cmp(&right.index))
    });

    let pinned: BTreeSet<u32> = options.precolored.values().copied().collect();
    let in_palette: BTreeSet<u32> = options.palette.iter().copied().collect();
    let mut spills = BTreeSet::new();
    for tmp in order {
        let mut forbidden = BTreeSet::new();
        for neighbor in graph.neighbors(tmp) {
            if let Some(&register) = assignment.get(&neighbor) {
                forbidden.insert(register);
            }
        }
        let chosen = preferred_register(tmp, &moves, &assignment, &forbidden, &in_palette, &pinned)
            .or_else(|| {
                options
                    .palette
                    .iter()
                    .copied()
                    .find(|register| !forbidden.contains(register))
            });
        if let Some(register) = chosen {
            assignment.insert(tmp, register);
        } else {
            spills.insert(tmp);
        }
    }

    Ok(Coloring {
        bank: options.bank,
        assignment,
        spills,
    })
}

fn validate_options(options: &ColorOptions) -> Result<(), ColorError> {
    if options.palette.len() > MAX_PALETTE {
        return Err(ColorError::PaletteLimit {
            len: options.palette.len(),
        });
    }
    let mut seen = BTreeSet::new();
    for &register in &options.palette {
        if register > super::MAX_TMP_INDEX {
            return Err(ColorError::RegisterLimit { register });
        }
        if !seen.insert(register) {
            return Err(ColorError::DuplicatePalette { register });
        }
    }
    if options.precolored.len() > MAX_PRECOLORED {
        return Err(ColorError::PrecoloredLimit {
            count: options.precolored.len(),
        });
    }
    for (&tmp, &register) in &options.precolored {
        if tmp.bank != options.bank {
            return Err(ColorError::PrecoloredBank { tmp });
        }
        if tmp.index > super::MAX_TMP_INDEX {
            return Err(ColorError::PrecoloredIndex { tmp });
        }
        if register > super::MAX_TMP_INDEX {
            return Err(ColorError::RegisterLimit { register });
        }
    }
    Ok(())
}

fn move_pairs(code: &Code, bank: Bank) -> Vec<(Tmp, Tmp)> {
    let mut pairs = Vec::new();
    for block in &code.blocks {
        for inst in &block.insts {
            if !inst.coalescable_move {
                continue;
            }
            let mut src = None;
            let mut dst = None;
            for mention in &inst.mentions {
                match mention.role {
                    Role::Use if src.is_none() => src = Some(mention.tmp),
                    Role::Def | Role::ZDef if dst.is_none() => dst = Some(mention.tmp),
                    _ => {}
                }
            }
            let (Some(src), Some(dst)) = (src, dst) else {
                continue;
            };
            if src.bank == bank && dst.bank == bank && src != dst {
                pairs.push((src, dst));
            }
        }
    }
    pairs
}

fn mention_weights(code: &Code, bank: Bank) -> (BTreeMap<Tmp, usize>, BTreeSet<Tmp>) {
    // Blocks that are the target of a back-edge (pred >= target) carry a higher
    // spill penalty so loop-hot temporaries win registers over cold live-through ones.
    let mut loop_blocks = BTreeSet::new();
    for (block_idx, block) in code.blocks.iter().enumerate() {
        for &succ in &block.successors {
            if (succ as usize) <= block_idx {
                for id in (succ as usize)..=block_idx {
                    loop_blocks.insert(id);
                }
            }
        }
    }
    let mut weights = BTreeMap::new();
    let mut loop_hot = BTreeSet::new();
    for (block_idx, block) in code.blocks.iter().enumerate() {
        let in_loop = loop_blocks.contains(&block_idx);
        let block_weight = if in_loop { 8 } else { 1 };
        for inst in &block.insts {
            for mention in &inst.mentions {
                if mention.tmp.bank == bank {
                    *weights.entry(mention.tmp).or_insert(0) += block_weight;
                    if in_loop {
                        loop_hot.insert(mention.tmp);
                    }
                }
            }
        }
    }
    (weights, loop_hot)
}

fn preferred_register(
    tmp: Tmp,
    moves: &[(Tmp, Tmp)],
    assignment: &BTreeMap<Tmp, u32>,
    forbidden: &BTreeSet<u32>,
    in_palette: &BTreeSet<u32>,
    pinned: &BTreeSet<u32>,
) -> Option<u32> {
    let mut best: Option<(usize, usize, u32)> = None;
    let mut counts: BTreeMap<u32, (usize, usize)> = BTreeMap::new();
    for (order_idx, &(src, dst)) in moves.iter().enumerate() {
        let other = if src == tmp {
            dst
        } else if dst == tmp {
            src
        } else {
            continue;
        };
        let Some(&register) = assignment.get(&other) else {
            continue;
        };
        if forbidden.contains(&register) {
            continue;
        }
        if in_palette.contains(&register) || pinned.contains(&register) {
            let entry = counts.entry(register).or_insert((0, order_idx));
            entry.0 += 1;
        }
    }
    for (register, (count, first_seen)) in counts {
        let better = match best {
            None => true,
            Some((best_count, best_seen, _)) => {
                count > best_count || (count == best_count && first_seen < best_seen)
            }
        };
        if better {
            best = Some((count, first_seen, register));
        }
    }
    best.map(|(_, _, register)| register)
}
