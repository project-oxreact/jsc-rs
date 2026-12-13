// SPDX-License-Identifier: BSD-3-Clause
//! Deterministic, read-only compiler output. Only offsets, values and
//! virtual source labels cross this boundary. No execution handles or
//! profile samples survive a relink.
use super::*;
use std::{collections::BTreeMap, ops::Range};

/// Source and instruction ranges are half-open. Children precede parents.
/// Constant expressions that emit no instructions have no PC range.
#[derive(Debug, PartialEq, Eq)]
pub struct ExpressionRange {
    pub bytecode: Range<u32>,
    pub source: Range<u32>,
    pub divot: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub struct HandlerLayout {
    pub protected: Range<usize>,
    pub temporaries: Range<usize>,
    pub target: usize,
    pub binding: i32,
}

#[derive(Debug, PartialEq, Eq)]
pub struct SourceRegion<'a> {
    pub pc: usize,
    pub id: &'a str,
    pub units: Range<usize>,
}

/// PC and operand offsets are bytes. Text offsets refer to UTF-16 units of
/// the complete program, including the relocated units of a module graph.
#[derive(Debug, PartialEq, Eq)]
pub struct BlockLayout<'a> {
    pub bytes: &'a [u8],
    pub out_of_line: &'a BTreeMap<usize, i32>,
    pub metadata_counts: &'a [u32],
    pub profiles: usize,
    pub constants: usize,
    pub level: u32,
    pub strict: bool,
    pub locals: usize,
    pub parameters: usize,
    pub captured: &'a [usize],
    pub environments: &'a [Vec<i32>],
    pub handlers: Vec<HandlerLayout>,
    pub eval_sites: Vec<usize>,
    pub source: Vec<SourceRegion<'a>>,
    pub function: Option<Range<usize>>,
    pub locations: &'a [(usize, usize)],
    pub ranges: &'a [ExpressionRange],
    pub expressions: Vec<(usize, Range<usize>)>,
}

impl Script {
    /// Entry block followed by nested functions in stable slot order.
    /// Includes instruction bytes and branch side tables, without addresses
    /// or mutable tiering state. Inspecting a layout does not run any code.
    pub fn layout(&self) -> Vec<BlockLayout<'_>> {
        self.layout_with(&self.functions)
    }
    pub(super) fn layout_with<'a>(
        &'a self,
        functions: &'a [Block<Builtin>],
    ) -> Vec<BlockLayout<'a>> {
        std::iter::once(&self.main)
            .chain(functions)
            .map(|block| {
                let mut expressions: Vec<_> = block
                    .expression_spans
                    .iter()
                    .map(|(&pc, &(a, b))| (pc, a..b))
                    .collect();
                expressions.sort_unstable_by_key(|e| e.0);
                let mut eval_sites: Vec<_> = block.eval_sites.keys().copied().collect();
                eval_sites.sort_unstable();
                let source = if block.module_sources.is_empty() {
                    vec![SourceRegion {
                        pc: 0,
                        id: &self.source_url,
                        units: 0..self.source.len(),
                    }]
                } else {
                    block
                        .module_sources
                        .iter()
                        .map(|(pc, m)| SourceRegion {
                            pc: *pc,
                            id: &m.id,
                            units: m.range.clone(),
                        })
                        .collect()
                };
                BlockLayout {
                    bytes: &block.code.bytes,
                    out_of_line: &block.code.out_of_line,
                    metadata_counts: &block.code.metadata_counts,
                    profiles: block.arithmetic_profiles.len(),
                    constants: block.constants.len(),
                    level: block.level,
                    strict: block.strict,
                    locals: block.locals,
                    parameters: block.parameters,
                    captured: &block.captured,
                    environments: &block.environments,
                    handlers: block
                        .handlers
                        .iter()
                        .map(|h| HandlerLayout {
                            protected: h.range.clone(),
                            temporaries: h.temporaries.clone(),
                            target: h.target,
                            binding: h.binding,
                        })
                        .collect(),
                    eval_sites,
                    source,
                    function: block.function_info.as_ref().map(|f| f.span.clone()),
                    locations: &block.locations,
                    ranges: &block.ranges,
                    expressions,
                }
            })
            .collect()
    }
}

impl crate::modules::AsyncGraph {
    /// Inspect the compiled graph, including top-level await bodies, without
    /// evaluating a dependency or changing the scheduling of any job.
    pub fn layout(&self) -> Vec<BlockLayout<'_>> {
        self.0.layout()
    }
}
