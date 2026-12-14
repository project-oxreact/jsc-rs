// SPDX-License-Identifier: BSD-3-Clause
//! Deterministic, read-only compiler output. Only offsets, values and
//! virtual source labels cross this boundary. No execution handles or
//! profile samples survive a relink.
use super::*;
use std::{collections::BTreeMap, ops::Range};
mod tier;
pub use tier::{LinkError, SourcePoint, TierMap, TierSite};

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
    /// At or beyond each byte PC the VM can release these local slots.
    /// Captured slots are excluded by the collector, even after lexical exit.
    pub dead_temporaries: &'a [(usize, Range<usize>)],
    pub captured: &'a [usize],
    pub environments: &'a [Vec<i32>],
    pub handlers: Vec<HandlerLayout>,
    pub eval_sites: Vec<usize>,
    pub source: Vec<SourceRegion<'a>>,
    pub function: Option<Range<usize>>,
    pub locations: &'a [(usize, usize)],
    pub ranges: &'a [ExpressionRange],
    pub expressions: Vec<(usize, Range<usize>)>,
    /// Register callees need a live slot. Symbolic host and direct targets
    /// instead use a placeholder register in the instruction encoding.
    pub register_calls: Vec<usize>,
    pub return_inputs: [Option<i32>; 2],
    pub generator: bool,
    pub async_generator: bool,
    pub source_text: &'a [u16],
}

/// One decoded site in a linked block. Byte PCs are local to the block.
/// Text offsets are UTF-16 units relative to the named source.
#[derive(Debug, PartialEq, Eq)]
pub struct LinkedSite<'a> {
    pub pc: Range<usize>,
    pub opcode: &'static crate::bytecode::Opcode,
    pub width: crate::bytecode::Width,
    pub branch_target: Option<usize>,
    pub source_id: Option<&'a str>,
    pub position: Option<usize>,
    pub expression: Option<Range<usize>>,
}

impl<'a> BlockLayout<'a> {
    /// Resolve side-table jumps and source relocations before handing code
    /// to another tier. Synthetic instructions can lack a source position.
    pub fn linked_sites(
        &self,
    ) -> std::result::Result<Vec<LinkedSite<'a>>, crate::bytecode::DecodeError> {
        use crate::bytecode::{instructions, validate_branches};
        let lookup = |pc| self.out_of_line.get(&pc).copied();
        validate_branches(self.bytes, lookup)?;
        instructions(self.bytes)
            .map(|decoded| {
                let op = decoded?;
                let pc = op.offset();
                let origin = self.source[..self.source.partition_point(|s| s.pc <= pc)].last();
                let position = self.locations
                    [..self.locations.partition_point(|&(start, _)| start <= pc)]
                    .last()
                    .and_then(|&(start, offset)| {
                        let src = origin?;
                        (start >= src.pc && offset <= src.units.end)
                            .then(|| offset.checked_sub(src.units.start))
                            .flatten()
                    });
                let expression = self
                    .expressions
                    .binary_search_by_key(&pc, |e| e.0)
                    .ok()
                    .and_then(|i| {
                        let src = origin?;
                        let range = &self.expressions[i].1;
                        (range.start >= src.units.start && range.end <= src.units.end)
                            .then(|| range.start - src.units.start..range.end - src.units.start)
                    });
                Ok(LinkedSite {
                    pc: pc..op.next_offset(),
                    opcode: op.opcode(),
                    width: op.width(),
                    branch_target: op.branch_target(lookup)?,
                    source_id: origin.map(|s| s.id),
                    position,
                    expression,
                })
            })
            .collect()
    }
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
                let mut register_calls: Vec<_> = block
                    .calls
                    .iter()
                    .filter_map(|(&pc, (_, target))| {
                        matches!(target, Callee::Register(_)).then_some(pc)
                    })
                    .collect();
                register_calls.sort_unstable();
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
                    dead_temporaries: &block.dead_temporaries,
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
                    register_calls,
                    return_inputs: [block.derived_this, block.async_result_then],
                    generator: matches!(block.kind, FunctionKind::Generator { .. }),
                    async_generator: matches!(
                        block.kind,
                        FunctionKind::Generator { is_async: true, .. }
                    ),
                    source_text: &self.source,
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
