// Adapted from WebKit Source/JavaScriptCore/b3/air/AirAllocateStackByGraphColoring.cpp
// (interference build and coalescable-move exception), AirAllocateRegistersByGreedy.cpp
// (`mayBeCoalescable` move shape), and Source/WTF/wtf/InterferenceGraph.h
// (undirected edges, no self-edge, iterable adjacency).
// See air/WEBKIT-LICENSES for the original notices and terms.
// Original jsc-rs contributions are BSD-3-Clause (see LICENSE).
// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause

//! Bounded register interference over [`analyze`](super::analyze).
//!
//! Each bank is colored separately, matching Air's GP and FP allocations.
//! At a boundary, every def interferes with the other temporaries in that
//! boundary's live set, and every pair that passes through (live, but not
//! defined there) interferes. A coalescable move's destination is spared
//! its source, so the copy can share a register when nothing else overlaps.
//! Clobbers are defs, so a clobbered register interferes with whatever is
//! live at that early or late boundary.
//!
//! The vertex cap is WTF's `maxSizeForSmallInterferenceGraph`. Past it this
//! pass stops instead of allocating a quadratic bit matrix.

use super::{Bank, Code, Error, Inst, Options, Role, Tmp, analyze};
use std::collections::{BTreeMap, BTreeSet};

/// Distinct temporaries in one bank. WTF's small interference graph stops
/// being the right representation at this size (`maxSizeForSmallInterferenceGraph`).
pub const MAX_GRAPH_VERTICES: usize = 400;

/// Undirected edges stored for one bank.
pub const MAX_GRAPH_EDGES: usize = 65_536;

/// Why interference could not be built. Liveness failures are wrapped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InterferenceError {
    Liveness(Error),
    /// More distinct temporaries than [`MAX_GRAPH_VERTICES`].
    VertexLimit {
        bank: Bank,
        vertices: usize,
    },
    /// More undirected edges than [`MAX_GRAPH_EDGES`].
    EdgeLimit {
        bank: Bank,
        edges: usize,
    },
    /// `coalescable_move` was set on an instruction that is not a copy.
    CoalescableMove {
        block: u32,
        inst: u32,
    },
}

impl std::fmt::Display for InterferenceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Liveness(error) => write!(f, "{error}"),
            Self::VertexLimit { bank, vertices } => write!(
                f,
                "{bank:?} interference has {vertices} temporaries, limit is {MAX_GRAPH_VERTICES}"
            ),
            Self::EdgeLimit { bank, edges } => write!(
                f,
                "{bank:?} interference has {edges} edges, limit is {MAX_GRAPH_EDGES}"
            ),
            Self::CoalescableMove { block, inst } => write!(
                f,
                "block {block} instruction {inst} is not a coalescable move"
            ),
        }
    }
}

impl std::error::Error for InterferenceError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Liveness(error) => Some(error),
            _ => None,
        }
    }
}

/// Undirected interference for one bank. An edge means the two temporaries
/// cannot share a register. There is no self-edge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Graph {
    bank: Bank,
    vertices: BTreeSet<Tmp>,
    adjacent: BTreeMap<Tmp, BTreeSet<Tmp>>,
    edge_count: usize,
}

impl Graph {
    pub const fn bank(&self) -> Bank {
        self.bank
    }

    pub fn vertices(&self) -> &BTreeSet<Tmp> {
        &self.vertices
    }

    pub const fn edge_count(&self) -> usize {
        self.edge_count
    }

    /// Symmetric. Temporaries from the other bank do not interfere.
    pub fn contains(&self, left: Tmp, right: Tmp) -> bool {
        if left.bank != self.bank || right.bank != self.bank {
            return false;
        }
        self.adjacent
            .get(&left)
            .is_some_and(|neighbors| neighbors.contains(&right))
    }

    /// Temporaries that cannot share a register with `tmp`.
    pub fn neighbors(&self, tmp: Tmp) -> impl Iterator<Item = Tmp> + '_ {
        self.adjacent
            .get(&tmp)
            .into_iter()
            .flat_map(BTreeSet::iter)
            .copied()
    }

    /// Each undirected edge once, lower temporary first.
    pub fn edges(&self) -> impl Iterator<Item = (Tmp, Tmp)> + '_ {
        self.adjacent.iter().flat_map(|(tmp, neighbors)| {
            neighbors
                .iter()
                .filter(move |other| tmp < *other)
                .map(move |other| (*tmp, *other))
        })
    }

    fn empty(bank: Bank) -> Self {
        Self {
            bank,
            vertices: BTreeSet::new(),
            adjacent: BTreeMap::new(),
            edge_count: 0,
        }
    }
}

/// GP and FP graphs for one procedure. The bank not requested in `options`
/// is empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Interference {
    pub gp: Graph,
    pub fp: Graph,
}

/// Build both banks from per-bank liveness.
///
/// `options.bank` selects one bank. `options.minimum_temperature` drops
/// colder uses, so those uses do not keep a value live or create an edge.
/// `options.storage` is forwarded to liveness. A coalescable move is an
/// early [`Role::Use`] and a late [`Role::Def`] or [`Role::ZDef`] of one
/// bank, with no clobber. Callers insert [`Inst::pad`](super::Inst::pad)
/// when a late use must stay ordered ahead of the next early def.
///
/// ```
/// use jsc_rs::air::{
///     Block, Code, Inst, Mention, Options, Role, Tmp, build_interference,
/// };
/// let src = Tmp::gp(1);
/// let dst = Tmp::gp(2);
/// let code = Code::new([Block::new(
///     [
///         Inst::coalescable_move(src, dst),
///         Inst::mentions([Mention::new(src, Role::Use)]),
///         Inst::mentions([Mention::new(dst, Role::Use)]),
///     ],
///     [],
/// )]);
/// let graph = build_interference(&code, Options::default())?;
/// assert!(!graph.gp.contains(src, dst));
/// # Ok::<(), jsc_rs::air::InterferenceError>(())
/// ```
#[must_use = "interference errors are returned, not logged"]
pub fn build_interference(
    code: &Code,
    options: Options,
) -> Result<Interference, InterferenceError> {
    let moves = coalesce_sites(code)?;
    let gp = match options.bank {
        Some(Bank::Fp) => Graph::empty(Bank::Gp),
        Some(Bank::Gp) | None => build_bank(code, options, Bank::Gp, &moves)?,
    };
    let fp = match options.bank {
        Some(Bank::Gp) => Graph::empty(Bank::Fp),
        Some(Bank::Fp) | None => build_bank(code, options, Bank::Fp, &moves)?,
    };
    Ok(Interference { gp, fp })
}

/// Late-def boundary of each coalescable move, per block.
struct MoveSite {
    boundary: usize,
    src: Tmp,
    dst: Tmp,
}

fn coalesce_sites(code: &Code) -> Result<Vec<Vec<MoveSite>>, InterferenceError> {
    code.blocks
        .iter()
        .enumerate()
        .map(|(block_index, block)| {
            let mut sites = Vec::new();
            for (inst_index, inst) in block.insts.iter().enumerate() {
                if !inst.coalescable_move {
                    continue;
                }
                let (src, dst) = move_pair(block_index as u32, inst_index as u32, inst)?;
                sites.push(MoveSite {
                    boundary: inst_index + 1,
                    src,
                    dst,
                });
            }
            Ok(sites)
        })
        .collect()
}

/// Air `mayBeCoalescable`: a two-temporary copy, source early-use, destination late-def.
fn move_pair(block: u32, inst: u32, instruction: &Inst) -> Result<(Tmp, Tmp), InterferenceError> {
    let reject = InterferenceError::CoalescableMove { block, inst };
    if !instruction.early_clobbers.is_empty()
        || !instruction.late_clobbers.is_empty()
        || instruction.mentions.len() != 2
    {
        return Err(reject);
    }
    let mut src = None;
    let mut dst = None;
    for mention in &instruction.mentions {
        match mention.role {
            Role::Use if src.is_none() => src = Some(mention.tmp),
            Role::Def | Role::ZDef if dst.is_none() => dst = Some(mention.tmp),
            _ => return Err(reject),
        }
    }
    let (Some(src), Some(dst)) = (src, dst) else {
        return Err(reject);
    };
    if src.bank != dst.bank {
        return Err(reject);
    }
    Ok((src, dst))
}

fn build_bank(
    code: &Code,
    options: Options,
    bank: Bank,
    moves: &[Vec<MoveSite>],
) -> Result<Graph, InterferenceError> {
    let mut bank_options = options;
    bank_options.bank = Some(bank);
    let live = analyze(code, bank_options).map_err(InterferenceError::Liveness)?;
    let mut vertices = BTreeSet::new();
    for block in &live.blocks {
        for boundary in &block.boundaries {
            vertices.extend(&boundary.live);
            vertices.extend(&boundary.defs);
        }
    }
    if vertices.len() > MAX_GRAPH_VERTICES {
        return Err(InterferenceError::VertexLimit {
            bank,
            vertices: vertices.len(),
        });
    }
    let mut graph = Graph::empty(bank);
    graph.vertices = vertices;
    for (block_index, block) in live.blocks.iter().enumerate() {
        let mut spared_at = vec![None; block.boundaries.len()];
        for site in &moves[block_index] {
            if site.src.bank == bank && site.boundary < spared_at.len() {
                spared_at[site.boundary] = Some((site.src, site.dst));
            }
        }
        for (boundary_index, boundary) in block.boundaries.iter().enumerate() {
            let spared = spared_at[boundary_index];
            let pass: Vec<Tmp> = boundary
                .live
                .iter()
                .copied()
                .filter(|tmp| !boundary.defs.contains(tmp))
                .collect();
            for (index, &tmp) in pass.iter().enumerate() {
                for &other in &pass[index + 1..] {
                    add_edge(&mut graph, tmp, other)?;
                }
            }
            for &def in &boundary.defs {
                let skip = spared.and_then(|(src, dst)| (dst == def).then_some(src));
                for &other in &boundary.live {
                    if other == def || skip == Some(other) {
                        continue;
                    }
                    add_edge(&mut graph, def, other)?;
                }
            }
        }
    }
    Ok(graph)
}

fn add_edge(graph: &mut Graph, left: Tmp, right: Tmp) -> Result<(), InterferenceError> {
    if left == right {
        return Ok(());
    }
    let (low, high) = if left < right {
        (left, right)
    } else {
        (right, left)
    };
    if !graph.adjacent.entry(low).or_default().insert(high) {
        return Ok(());
    }
    graph.adjacent.entry(high).or_default().insert(low);
    graph.edge_count += 1;
    if graph.edge_count > MAX_GRAPH_EDGES {
        return Err(InterferenceError::EdgeLimit {
            bank: graph.bank,
            edges: graph.edge_count,
        });
    }
    Ok(())
}
