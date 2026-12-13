// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/dfg/DFGValidate.cpp
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! Structural and SSA graph validator for [`super::ir::SsaGraph`].
//!
//! Mirrors `DFGValidate.cpp` invariants after bytecode parsing and after every
//! rewrite pass in [`super::plan`]:
//! - Entry block `BlockId(0)` exists and is reachable;
//! - Block IDs match their arena indices and budgets are honored;
//! - Successor/predecessor edges are symmetric and match every reachable
//!   block's terminal instruction (`Jump`, `Branch`, `Return`, `Unreachable`);
//! - No terminator appears before the last node of a block, and every
//!   reachable block ends with a terminator;
//! - Every `NodeId` referenced by a block is in bounds, alive, owned by that
//!   block, and appears at most once across the entire graph;
//! - All `Phi` nodes sit at block head; all `Upsilon` nodes sit immediately
//!   before the block terminator;
//! - Every operand edge of an alive node in a reachable block points to an
//!   alive node whose defining block dominates the use (and strictly precedes
//!   the use when in the same block);
//! - Every `Upsilon` targets an alive `Phi` in a successor block, and every
//!   alive `Phi` in a reachable block receives an `Upsilon` from every
//!   reachable predecessor;
//! - Immediate-dominator metadata on blocks agrees with `graph.dominators`.

use super::dominators::NONE;
use super::ir::{BlockId, IrOp, NodeId, SsaGraph};
use std::fmt;

/// Structured validation failure returned by [`validate_ssa_graph`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValidationError {
    MissingEntry,
    UnreachableEntry,
    BlockIdMismatch {
        index: usize,
        id: BlockId,
    },
    NodeIdMismatch {
        index: usize,
        id: NodeId,
    },
    InvalidBlockRef {
        from: BlockId,
        target: BlockId,
    },
    AsymmetricEdge {
        from: BlockId,
        to: BlockId,
    },
    MissingTerminator {
        block: BlockId,
    },
    TerminatorNotLast {
        block: BlockId,
        node: NodeId,
    },
    SuccessorMismatch {
        block: BlockId,
        expected: Vec<BlockId>,
        actual: Vec<BlockId>,
    },
    InvalidNodeRef {
        block: BlockId,
        node: NodeId,
    },
    DeadNodeInBlock {
        block: BlockId,
        node: NodeId,
    },
    WrongBlockOwner {
        block: BlockId,
        node: NodeId,
        owner: BlockId,
    },
    DuplicateNodePlacement {
        node: NodeId,
        first_block: BlockId,
        second_block: BlockId,
    },
    PhiNotAtHead {
        block: BlockId,
        node: NodeId,
    },
    UpsilonOrderingViolation {
        block: BlockId,
        node: NodeId,
    },
    DeadEdgeTarget {
        user: NodeId,
        target: NodeId,
    },
    DominanceViolation {
        user_block: BlockId,
        user: NodeId,
        def_block: BlockId,
        def: NodeId,
    },
    OrphanUpsilon {
        block: BlockId,
        upsilon: NodeId,
        phi: NodeId,
    },
    MissingUpsilonForPredecessor {
        block: BlockId,
        phi: NodeId,
        predecessor: BlockId,
    },
    IdomMismatch {
        block: BlockId,
        recorded: Option<BlockId>,
        expected: Option<BlockId>,
    },
    BudgetExceeded {
        kind: &'static str,
        count: usize,
        limit: usize,
    },
}

impl fmt::Display for ValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingEntry => write!(f, "graph has no entry block"),
            Self::UnreachableEntry => write!(f, "entry block 0 is not reachable"),
            Self::BlockIdMismatch { index, id } => {
                write!(f, "block at index {index} has mismatched id {}", id.0)
            }
            Self::NodeIdMismatch { index, id } => {
                write!(f, "node at index {index} has mismatched id {}", id.0)
            }
            Self::InvalidBlockRef { from, target } => {
                write!(
                    f,
                    "block {} references out-of-range block {}",
                    from.0, target.0
                )
            }
            Self::AsymmetricEdge { from, to } => {
                write!(f, "asymmetric CFG edge {} <-> {}", from.0, to.0)
            }
            Self::MissingTerminator { block } => {
                write!(f, "reachable block {} has no terminator", block.0)
            }
            Self::TerminatorNotLast { block, node } => {
                write!(
                    f,
                    "terminator node {} is not last in block {}",
                    node.0, block.0
                )
            }
            Self::SuccessorMismatch {
                block,
                expected,
                actual,
            } => write!(
                f,
                "block {} successors {actual:?} do not match terminator targets {expected:?}",
                block.0
            ),
            Self::InvalidNodeRef { block, node } => {
                write!(
                    f,
                    "block {} references out-of-range node {}",
                    block.0, node.0
                )
            }
            Self::DeadNodeInBlock { block, node } => {
                write!(f, "dead node {} still listed in block {}", node.0, block.0)
            }
            Self::WrongBlockOwner { block, node, owner } => write!(
                f,
                "node {} in block {} claims owner block {}",
                node.0, block.0, owner.0
            ),
            Self::DuplicateNodePlacement {
                node,
                first_block,
                second_block,
            } => write!(
                f,
                "node {} placed in both block {} and block {}",
                node.0, first_block.0, second_block.0
            ),
            Self::PhiNotAtHead { block, node } => {
                write!(f, "Phi node {} is not at head of block {}", node.0, block.0)
            }
            Self::UpsilonOrderingViolation { block, node } => write!(
                f,
                "non-Upsilon node {} appears after Upsilon in block {}",
                node.0, block.0
            ),
            Self::DeadEdgeTarget { user, target } => {
                write!(
                    f,
                    "alive node {} references dead/unplaced node {}",
                    user.0, target.0
                )
            }
            Self::DominanceViolation {
                user_block,
                user,
                def_block,
                def,
            } => write!(
                f,
                "node {} (block {}) uses node {} (block {}) which does not dominate it",
                user.0, user_block.0, def.0, def_block.0
            ),
            Self::OrphanUpsilon {
                block,
                upsilon,
                phi,
            } => write!(
                f,
                "Upsilon {} in block {} targets invalid/non-successor Phi {}",
                upsilon.0, block.0, phi.0
            ),
            Self::MissingUpsilonForPredecessor {
                block,
                phi,
                predecessor,
            } => write!(
                f,
                "Phi {} in block {} has no Upsilon from reachable predecessor {}",
                phi.0, block.0, predecessor.0
            ),
            Self::IdomMismatch {
                block,
                recorded,
                expected,
            } => write!(
                f,
                "block {} idom {recorded:?} disagrees with dominator tree {expected:?}",
                block.0
            ),
            Self::BudgetExceeded { kind, count, limit } => {
                write!(f, "{kind} count {count} exceeds budget {limit}")
            }
        }
    }
}

impl std::error::Error for ValidationError {}

/// Validate every structural, CFG, dominance, and SSA invariant on `graph`.
pub fn validate_ssa_graph(graph: &SsaGraph) -> Result<(), ValidationError> {
    if graph.blocks.is_empty() {
        return Err(ValidationError::MissingEntry);
    }
    if graph.blocks.len() > graph.budget.max_blocks {
        return Err(ValidationError::BudgetExceeded {
            kind: "blocks",
            count: graph.blocks.len(),
            limit: graph.budget.max_blocks,
        });
    }
    if graph.nodes.len() > graph.budget.max_nodes {
        return Err(ValidationError::BudgetExceeded {
            kind: "nodes",
            count: graph.nodes.len(),
            limit: graph.budget.max_nodes,
        });
    }
    if !graph.blocks[0].reachable {
        return Err(ValidationError::UnreachableEntry);
    }

    let n_blocks = graph.blocks.len();
    let n_nodes = graph.nodes.len();

    // 1. Arena ID consistency.
    for (i, b) in graph.blocks.iter().enumerate() {
        if b.id != BlockId(i as u32) {
            return Err(ValidationError::BlockIdMismatch { index: i, id: b.id });
        }
    }
    for (i, n) in graph.nodes.iter().enumerate() {
        if n.id != NodeId(i as u32) {
            return Err(ValidationError::NodeIdMismatch { index: i, id: n.id });
        }
    }

    // 2. Block edge bounds, symmetry, and dominator metadata agreement.
    for b in &graph.blocks {
        let raw_idom = graph.dominators.idom(b.id.index());
        let expected_idom = if raw_idom == NONE {
            None
        } else {
            Some(BlockId(raw_idom as u32))
        };
        if b.idom != expected_idom {
            return Err(ValidationError::IdomMismatch {
                block: b.id,
                recorded: b.idom,
                expected: expected_idom,
            });
        }
        for &s in &b.successors {
            if s.index() >= n_blocks {
                return Err(ValidationError::InvalidBlockRef {
                    from: b.id,
                    target: s,
                });
            }
            if !graph.blocks[s.index()].predecessors.contains(&b.id) {
                return Err(ValidationError::AsymmetricEdge { from: b.id, to: s });
            }
        }
        for &p in &b.predecessors {
            if p.index() >= n_blocks {
                return Err(ValidationError::InvalidBlockRef {
                    from: b.id,
                    target: p,
                });
            }
            if !graph.blocks[p.index()].successors.contains(&b.id) {
                return Err(ValidationError::AsymmetricEdge { from: p, to: b.id });
            }
        }
    }

    // 3. Node placement, uniqueness, Phi-at-head, Upsilon-before-terminator,
    //    and terminator-to-successor matching.
    let mut placement: Vec<Option<(BlockId, usize)>> = vec![None; n_nodes];
    for b in &graph.blocks {
        if b.reachable && b.nodes.is_empty() {
            return Err(ValidationError::MissingTerminator { block: b.id });
        }
        let mut seen_non_phi = false;
        let mut seen_upsilon = false;
        let last_pos = b.nodes.len().saturating_sub(1);
        for (pos, &nid) in b.nodes.iter().enumerate() {
            if nid.index() >= n_nodes {
                return Err(ValidationError::InvalidNodeRef {
                    block: b.id,
                    node: nid,
                });
            }
            let node = &graph.nodes[nid.index()];
            if !node.alive {
                return Err(ValidationError::DeadNodeInBlock {
                    block: b.id,
                    node: nid,
                });
            }
            if node.block != b.id {
                return Err(ValidationError::WrongBlockOwner {
                    block: b.id,
                    node: nid,
                    owner: node.block,
                });
            }
            if let Some((first_block, _)) = placement[nid.index()] {
                return Err(ValidationError::DuplicateNodePlacement {
                    node: nid,
                    first_block,
                    second_block: b.id,
                });
            }
            placement[nid.index()] = Some((b.id, pos));

            let is_phi = matches!(node.op, IrOp::Phi { .. });
            let is_upsilon = matches!(node.op, IrOp::Upsilon { .. });
            let is_term = node.op.is_terminal();

            if is_phi {
                if seen_non_phi {
                    return Err(ValidationError::PhiNotAtHead {
                        block: b.id,
                        node: nid,
                    });
                }
            } else {
                seen_non_phi = true;
            }
            if is_upsilon {
                seen_upsilon = true;
            } else if seen_upsilon && !is_term {
                return Err(ValidationError::UpsilonOrderingViolation {
                    block: b.id,
                    node: nid,
                });
            }
            if is_term && pos != last_pos {
                return Err(ValidationError::TerminatorNotLast {
                    block: b.id,
                    node: nid,
                });
            }
        }

        if b.reachable {
            let term_id = *b.nodes.last().unwrap();
            let term = &graph.nodes[term_id.index()];
            if !term.op.is_terminal() {
                return Err(ValidationError::MissingTerminator { block: b.id });
            }
            let mut expected = Vec::new();
            match &term.op {
                IrOp::Jump { target } => {
                    if target.index() >= n_blocks {
                        return Err(ValidationError::InvalidBlockRef {
                            from: b.id,
                            target: *target,
                        });
                    }
                    expected.push(*target);
                }
                IrOp::Branch {
                    taken, not_taken, ..
                } => {
                    if taken.index() >= n_blocks {
                        return Err(ValidationError::InvalidBlockRef {
                            from: b.id,
                            target: *taken,
                        });
                    }
                    if not_taken.index() >= n_blocks {
                        return Err(ValidationError::InvalidBlockRef {
                            from: b.id,
                            target: *not_taken,
                        });
                    }
                    expected.push(*taken);
                    if not_taken != taken {
                        expected.push(*not_taken);
                    }
                }
                IrOp::Return(_)
                | IrOp::Throw(_)
                | IrOp::ThrowStaticError { .. }
                | IrOp::Unreachable => {}
                _ => unreachable!(),
            }
            expected.sort_unstable();
            expected.dedup();
            let mut actual = b.successors.clone();
            actual.sort_unstable();
            actual.dedup();
            if actual != expected {
                return Err(ValidationError::SuccessorMismatch {
                    block: b.id,
                    expected,
                    actual,
                });
            }
        }
    }

    // 4. SSA dominance of every edge use in reachable blocks, and Phi/Upsilon
    //    correspondence across all reachable predecessors.
    for b in &graph.blocks {
        if !b.reachable {
            continue;
        }
        for (pos, &nid) in b.nodes.iter().enumerate() {
            let node = &graph.nodes[nid.index()];
            let mut edge_err = None;
            node.op.for_each_edge(|edge| {
                if edge_err.is_some() {
                    return;
                }
                let tid = edge.node;
                if tid.index() >= n_nodes {
                    edge_err = Some(ValidationError::InvalidNodeRef {
                        block: b.id,
                        node: tid,
                    });
                    return;
                }
                let Some((def_block, def_pos)) = placement[tid.index()] else {
                    edge_err = Some(ValidationError::DeadEdgeTarget {
                        user: nid,
                        target: tid,
                    });
                    return;
                };
                if !graph.blocks[def_block.index()].reachable {
                    edge_err = Some(ValidationError::DominanceViolation {
                        user_block: b.id,
                        user: nid,
                        def_block,
                        def: tid,
                    });
                    return;
                }
                if def_block == b.id {
                    if def_pos >= pos {
                        edge_err = Some(ValidationError::DominanceViolation {
                            user_block: b.id,
                            user: nid,
                            def_block,
                            def: tid,
                        });
                    }
                } else if !graph.dominators.dominates(def_block.index(), b.id.index()) {
                    edge_err = Some(ValidationError::DominanceViolation {
                        user_block: b.id,
                        user: nid,
                        def_block,
                        def: tid,
                    });
                }
            });
            if let Some(err) = edge_err {
                return Err(err);
            }

            // Upsilon must target an alive Phi in a successor of b.
            if let IrOp::Upsilon { phi, .. } = node.op {
                if phi.index() >= n_nodes {
                    return Err(ValidationError::OrphanUpsilon {
                        block: b.id,
                        upsilon: nid,
                        phi,
                    });
                }
                let Some((phi_block, _)) = placement[phi.index()] else {
                    return Err(ValidationError::OrphanUpsilon {
                        block: b.id,
                        upsilon: nid,
                        phi,
                    });
                };
                if !matches!(graph.nodes[phi.index()].op, IrOp::Phi { .. })
                    || !b.successors.contains(&phi_block)
                {
                    return Err(ValidationError::OrphanUpsilon {
                        block: b.id,
                        upsilon: nid,
                        phi,
                    });
                }
            }

            // Every alive Phi must receive an Upsilon from every reachable predecessor.
            if matches!(node.op, IrOp::Phi { .. }) {
                for &pred in &b.predecessors {
                    if !graph.blocks[pred.index()].reachable {
                        continue;
                    }
                    let has_upsilon = graph.blocks[pred.index()].nodes.iter().any(|&uid| {
                        matches!(
                            graph.nodes[uid.index()].op,
                            IrOp::Upsilon { phi, .. } if phi == nid
                        )
                    });
                    if !has_upsilon {
                        return Err(ValidationError::MissingUpsilonForPredecessor {
                            block: b.id,
                            phi: nid,
                            predecessor: pred,
                        });
                    }
                }
            }
        }
    }

    Ok(())
}
