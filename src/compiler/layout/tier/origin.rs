// SPDX-License-Identifier: BSD-3-Clause
use super::{BlockLayout, LinkError, LinkedSite, SourcePoint, charge};
use crate::compiler::ExpressionRange;
use std::cmp::Reverse;
use std::collections::BTreeMap;

// Sweep the nested operation ranges in bytecode order. The emitter appends
// children before parents, so ties enter the parent first.
pub(super) struct Origins<'b, 'a> {
    block: &'b BlockLayout<'a>,
    pending: Vec<&'a ExpressionRange>,
    active: Vec<&'a ExpressionRange>,
    lines: BTreeMap<usize, Vec<usize>>,
}

impl<'b, 'a> Origins<'b, 'a> {
    pub(super) fn new(block: &'b BlockLayout<'a>, work: &mut usize) -> Result<Self, LinkError> {
        let mut lines = BTreeMap::new();
        for src in &block.source {
            let text = block
                .source_text
                .get(src.units.clone())
                .ok_or(LinkError::Invalid(src.pc))?;
            if lines.contains_key(&src.units.start) {
                continue;
            }
            charge(work, text.len())?;
            let mut starts = vec![0];
            for (i, &c) in text.iter().enumerate() {
                if matches!(c, 10 | 0x2028 | 0x2029) || (c == 13 && text.get(i + 1) != Some(&10)) {
                    starts.push(i + 1);
                }
            }
            lines.insert(src.units.start, starts);
        }
        charge(work, block.ranges.len())?;
        let mut pending: Vec<_> = block.ranges.iter().collect();
        pending.sort_by_key(|r| (Reverse(r.bytecode.start), r.bytecode.end));
        Ok(Self {
            block,
            pending,
            active: Vec::new(),
            lines,
        })
    }

    pub(super) fn resolve(
        &mut self,
        site: &mut LinkedSite<'a>,
    ) -> Result<Option<SourcePoint>, LinkError> {
        let pc = site.pc.start;
        while self
            .active
            .last()
            .is_some_and(|r| r.bytecode.end as usize <= pc)
        {
            self.active.pop();
        }
        while let Some(r) = self.pending.pop_if(|r| r.bytecode.start as usize <= pc) {
            if r.bytecode.start as usize != pc
                || (r.bytecode.end as usize) < site.pc.end
                || self
                    .active
                    .last()
                    .is_some_and(|outer| outer.bytecode.end < r.bytecode.end)
            {
                return Err(LinkError::Invalid(pc));
            }
            self.active.push(r);
        }
        let source = &self.block.source;
        let Some(region) = source[..source.partition_point(|s| s.pc <= pc)].last() else {
            return Ok(None);
        };
        let base = region.units.start;
        // Explicit throwing spans take precedence over the enclosing AST.
        site.expression = site.expression.take().filter(|r| !r.is_empty());
        if let Some(op) = self.active.last() {
            let start = op.source.start as usize;
            let end = op.source.end as usize;
            if start < base || end > region.units.end || start > end {
                return Err(LinkError::Invalid(pc));
            }
            site.expression.get_or_insert(start - base..end - base);
            if site.position.is_none() {
                site.position = (op.divot as usize).checked_sub(base);
            }
        }
        let Some(offset) = site.position else {
            return Ok(None);
        };
        let lines = self.lines.get(&base).ok_or(LinkError::Invalid(pc))?;
        if offset > region.units.len() {
            return Err(LinkError::Invalid(pc));
        }
        let line = lines.partition_point(|&n| n <= offset);
        Ok(Some(SourcePoint {
            offset,
            line,
            column: offset - lines[line - 1] + 1,
        }))
    }
}
