// SPDX-License-Identifier: BSD-3-Clause
//! Typed parallel copies for control edges. All sources are offsets in
//! the predecessor's immutable SSA results, never the destination frame.

use super::*;
type Layouts = BTreeMap<usize, (BlockId, Vec<Slot>)>;

pub(crate) struct Edge {
    pub action: Op,
    pub sources: Box<[usize]>,
}

pub(crate) struct Transfers {
    pub yes: Edge,
    pub no: Option<Edge>,
}

impl Transfers {
    pub(super) fn build(
        block: &Block,
        slots: usize,
        types: &[Slot],
        layouts: &Layouts,
        proc: &Procedure,
    ) -> Option<Option<Self>> {
        let fall = Op::Jump(block.next as u32);
        let (yes, no) = match block.exit {
            Op::Jump(_) | Op::Br(_) => (block.exit, None),
            Op::BrIf(b) => (Op::Br(b), Some(block.switch_miss.unwrap_or(fall))),
            Op::IfFalse(to) => (fall, Some(Op::Jump(to))),
            _ => return Some(None),
        };
        let first = proc.block_values(block.id).first()?.index();
        let edge = |action: Op| -> Option<Edge> {
            let mut positions: Vec<_> = (0..block.outputs.len()).collect();
            let target = match action {
                Op::Jump(to) => to,
                Op::Br(b) => {
                    if block.switch_miss.is_some() {
                        positions.pop()?;
                    }
                    let src = positions.len().checked_sub(b.keep as usize)?;
                    let dst = slots.checked_add(b.height as usize)?;
                    if dst > src {
                        return None;
                    }
                    positions.drain(dst..src);
                    b.target
                }
                _ => return None,
            };
            let (_, expected) = layouts.get(&(target as usize))?;
            if expected.len() != positions.len() {
                return None;
            }
            let mut sources = Vec::with_capacity(positions.len());
            for (index, ty) in positions.into_iter().zip(expected) {
                let value = *block.outputs.get(index)?;
                if types.get(index)? != ty || proc.value(value).ty() != ty.physical() {
                    return None;
                }
                sources.push(value.index().checked_sub(first)? as usize);
            }
            Some(Edge {
                action,
                sources: sources.into_boxed_slice(),
            })
        };
        Some(Some(Self {
            yes: edge(yes)?,
            no: match no {
                Some(action) => Some(edge(action)?),
                None => None,
            },
        }))
    }
}
