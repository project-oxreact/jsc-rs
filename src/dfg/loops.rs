// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/WTF/wtf/NaturalLoops.h (WTF::NaturalLoops / WTF::NaturalLoop)
//   Source/JavaScriptCore/dfg/{DFGNaturalLoops.h,DFGLoopPreHeaderCreationPhase.cpp}
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! Natural loop discovery over the DFG CFG using immediate dominators.
//!
//! Ports `WTF::NaturalLoops` (`WTF/wtf/NaturalLoops.h`): a back edge is an edge
//! `footer -> header` where `header` dominates `footer` (found via
//! [`super::Dominators`]); the loop body is the header plus every block that
//! can reach a footer without passing through the header (reverse worklist
//! from the footers). Loop parenting uses the inner-most/next-to-inner-most
//! mapping from the original, and a preheader is the single predecessor of a
//! header that is outside the loop — the block `DFGLoopPreHeaderCreationPhase`
//! creates before the header.

use super::cfg::Cfg;
use super::dominators::{Dominators, NONE};

/// Sentinel loop index (`UINT_MAX` in the original).
pub const NO_LOOP: usize = NONE;

/// One natural loop (`WTF::NaturalLoop`): header + body blocks, and the
/// outer/inner loop indices for nesting.
#[derive(Debug, Clone)]
pub struct NaturalLoop {
    /// Index of this loop in [`NaturalLoops::loops`].
    pub index: usize,
    /// The loop header block.
    pub header: usize,
    /// Body blocks including the header (unique, insertion order).
    body: Vec<usize>,
    /// Index of the immediately enclosing loop, `NO_LOOP` if outermost.
    pub outer: usize,
    /// Index of the immediately enclosed loop, `NO_LOOP` if innermost.
    pub inner: usize,
}

impl NaturalLoop {
    /// Number of blocks in the loop body (including the header).
    #[must_use]
    pub fn size(&self) -> usize {
        self.body.len()
    }

    /// `at(i)` / `operator[]`: the i-th body block.
    #[must_use]
    pub fn at(&self, i: usize) -> usize {
        self.body[i]
    }

    /// `contains(block)`: linear membership test (`NaturalLoop::contains`).
    #[must_use]
    pub fn contains(&self, block: usize) -> bool {
        self.body.contains(&block)
    }

    /// Body blocks in insertion order.
    #[must_use]
    pub fn body(&self) -> &[usize] {
        &self.body
    }

    /// Whether this is an outermost loop (`isOuterMostLoop`).
    #[must_use]
    pub fn is_outermost(&self) -> bool {
        self.outer == NO_LOOP
    }

    /// Whether this is an innermost loop (`isInnerMostLoop`).
    #[must_use]
    pub fn is_innermost(&self) -> bool {
        self.inner == NO_LOOP
    }
}

/// Natural loops of one CFG (`WTF::NaturalLoops`).
#[derive(Debug, Clone)]
pub struct NaturalLoops {
    loops: Vec<NaturalLoop>,
    /// Block -> [innermost loop index, next-to-innermost], `NO_LOOP` if none
    /// (`m_innerMostLoopIndices`, an `array<unsigned, 2>`).
    inner_most: Vec<[usize; 2]>,
}

impl NaturalLoops {
    /// Discover natural loops (`WTF::NaturalLoops` constructor) over `cfg`
    /// with dominators `dom`.
    #[must_use]
    pub fn new(cfg: &Cfg, dom: &Dominators) -> Self {
        let n = cfg.len();
        let mut loops: Vec<NaturalLoop> = Vec::new();

        // Step 1: find back edges footer -> header where header dominates
        // footer; group footers by header (reverse iteration like the
        // original's `for (blockIndex = numNodes; blockIndex--;)`).
        for header in (0..n).rev() {
            for &footer in cfg.blocks[header].predecessors.iter().rev() {
                if !dom.dominates(header, footer) {
                    continue;
                }
                match loops.iter_mut().find(|l| l.header == header) {
                    Some(existing) => existing.body.push(footer),
                    None => loops.push(NaturalLoop {
                        index: loops.len(),
                        header,
                        body: vec![footer],
                        outer: NO_LOOP,
                        inner: NO_LOOP,
                    }),
                }
            }
        }

        // Step 2: reverse worklist from each loop's footers to the header,
        // accumulating the body (the header itself is skipped as a worklist
        // stop).
        for loop_index in (0..loops.len()).rev() {
            let header = loops[loop_index].header;
            let mut seen = vec![false; n];
            let mut worklist: Vec<usize> = Vec::new();
            for &b in &loops[loop_index].body {
                seen[b] = true;
                worklist.push(b);
            }
            while let Some(block) = worklist.pop() {
                if block == header {
                    continue;
                }
                for &pred in &cfg.blocks[block].predecessors {
                    if seen[pred] {
                        continue;
                    }
                    loops[loop_index].body.push(pred);
                    worklist.push(pred);
                    seen[pred] = true;
                }
            }
            // The header is part of the body (asserted contained in the
            // original's NaturalLoop::contains).
            if !loops[loop_index].body.contains(&header) {
                loops[loop_index].body.push(header);
            }
        }

        // Reverse mapping: block -> two smallest (innermost-first) loops.
        // `insertIntoBoundedVector` semantics with a fixed capacity of 2: insert
        // keeping the vector sorted by increasing loop size, evicting the
        // largest once full.
        let mut inner_most = vec![[NO_LOOP; 2]; n];
        for loop_index in (0..loops.len()).rev() {
            let size = loops[loop_index].size();
            let body = loops[loop_index].body.clone();
            for block in body {
                let entry = &mut inner_most[block];
                let mut pos = 2;
                for (i, slot) in entry.iter().enumerate() {
                    if *slot == NO_LOOP {
                        pos = i;
                        break;
                    }
                    if size < loops[*slot].size() {
                        pos = i;
                        break;
                    }
                }
                if pos == 2 {
                    continue; // both slots occupied by smaller loops
                }
                // Shift larger entries right, dropping the overflow.
                let mut j = 1;
                while j > pos {
                    entry[j] = entry[j - 1];
                    j -= 1;
                }
                entry[pos] = loop_index;
            }
        }

        // Loop parenting from the header's two inner-most loops: a header
        // belongs to its own loop innermost, so outer = second entry.
        for loop_index in (0..loops.len()).rev() {
            let header = loops[loop_index].header;
            let outer = inner_most[header][1];
            loops[loop_index].outer = outer;
            if outer != NO_LOOP {
                loops[outer].inner = loop_index;
            }
        }

        Self { loops, inner_most }
    }

    /// Number of loops (`numLoops`).
    #[must_use]
    pub fn len(&self) -> usize {
        self.loops.len()
    }

    /// Whether there are no loops.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.loops.is_empty()
    }

    /// `loop(i)`.
    #[must_use]
    pub fn loop_at(&self, i: usize) -> &NaturalLoop {
        &self.loops[i]
    }

    /// All loops, in index order.
    #[must_use]
    pub fn loops(&self) -> &[NaturalLoop] {
        &self.loops
    }

    /// `innerMostLoopOf(block)`: the innermost loop containing `block`.
    #[must_use]
    pub fn innermost_loop_of(&self, block: usize) -> Option<&NaturalLoop> {
        let i = self.inner_most.get(block).copied().unwrap_or([NO_LOOP; 2])[0];
        (i != NO_LOOP).then(|| &self.loops[i])
    }

    /// `headerOf(block)`: the loop whose header is `block`, if any.
    #[must_use]
    pub fn header_of(&self, block: usize) -> Option<&NaturalLoop> {
        let l = self.innermost_loop_of(block)?;
        (l.header == block).then_some(l)
    }

    /// `loopsOf(block)`: all loops containing `block`, innermost first.
    #[must_use]
    pub fn loops_of(&self, block: usize) -> Vec<&NaturalLoop> {
        let mut out = Vec::new();
        let mut cur = self.innermost_loop_of(block);
        while let Some(l) = cur {
            out.push(l);
            cur = if l.outer == NO_LOOP {
                None
            } else {
                Some(&self.loops[l.outer])
            };
        }
        out
    }

    /// `loopDepth(block)`.
    #[must_use]
    pub fn loop_depth(&self, block: usize) -> usize {
        self.loops_of(block).len()
    }

    /// `belongsTo(block, candidate)`: O(loop depth) membership via the
    /// innermost chain, with the small-loop direct scan the original uses.
    #[must_use]
    pub fn belongs_to(&self, block: usize, candidate: &NaturalLoop) -> bool {
        if candidate.size() < 4 {
            return candidate.contains(block);
        }
        self.loops_of(block)
            .iter()
            .any(|l| l.index == candidate.index)
    }

    /// Back edges of a loop: edges `footer -> header` with the header
    /// dominating the footer. `dom` is needed for the dominance test.
    #[must_use]
    pub fn backedges(&self, cfg: &Cfg, dom: &Dominators, loop_index: usize) -> Vec<usize> {
        let header = self.loops[loop_index].header;
        cfg.blocks[header]
            .predecessors
            .iter()
            .copied()
            .filter(|&footer| dom.dominates(header, footer))
            .collect()
    }

    /// The loop's preheader: the unique predecessor of the header that lies
    /// outside the loop body (`DFGLoopPreHeaderCreationPhase` creates exactly
    /// one such block per loop). `None` when there is no outside predecessor
    /// or there is more than one.
    #[must_use]
    pub fn preheader(&self, cfg: &Cfg, loop_index: usize) -> Option<usize> {
        let l = &self.loops[loop_index];
        let outside: Vec<usize> = cfg.blocks[l.header]
            .predecessors
            .iter()
            .copied()
            .filter(|&p| !l.contains(p))
            .collect();
        (outside.len() == 1).then_some(outside[0])
    }
}
