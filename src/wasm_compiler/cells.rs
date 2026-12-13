// SPDX-License-Identifier: BSD-3-Clause
//! Resolve at most two numeric global cells against the current activation.
//! Slot numbers alone enter code. Import aliases fall back before entry.
use super::*;
use std::rc::Rc;
#[derive(Default)]
pub(super) struct Cells([Option<(usize, bool)>; 2]);
pub(super) struct Publication<'a> {
    slots: [Option<&'a Cell<u64>>; 2],
    base: usize,
}
impl Cells {
    pub(super) fn is_empty(&self) -> bool {
        self.0[0].is_none()
    }
    pub(super) fn include(&mut self, op: Op) -> Option<usize> {
        let (Op::GlobalGet(i, ty) | Op::GlobalSet(i, ty)) = op else {
            return None;
        };
        if matches!(ty, crate::wasm_module::ValueType::Ref(_)) {
            return None;
        }
        let store = matches!(op, Op::GlobalSet(..));
        for (slot, item) in self.0.iter_mut().enumerate() {
            match item {
                Some((index, writes)) if *index == i as usize => *writes |= store,
                None => *item = Some((i as usize, store)),
                _ => continue,
            }
            return Some(slot);
        }
        None
    }
    pub(super) fn stage<'a>(
        &self,
        globals: &'a [Rc<Cell<u64>>],
        words: &mut [u64],
        base: usize,
    ) -> Option<Publication<'a>> {
        let mut slots = [None; 2];
        let mut first = None;
        for (n, &binding) in self.0.iter().enumerate() {
            let Some((index, write)) = binding else { break };
            let cell = globals.get(index)?;
            if first.is_some_and(|old| Rc::ptr_eq(old, cell)) {
                return None;
            }
            first = Some(cell);
            *words.get_mut(base + n)? = cell.get();
            if write {
                slots[n] = Some(cell.as_ref());
            }
        }
        Some(Publication { slots, base })
    }
}
impl Publication<'_> {
    pub(super) fn commit(self, words: &[u64]) {
        for (n, slot) in self.slots.into_iter().enumerate() {
            if let Some(cell) = slot {
                cell.set(words[self.base + n]);
            }
        }
    }
}
impl Linker {
    pub(super) fn global_edge(
        &mut self,
        word: usize,
        b: &Block,
        mut values: Vec<usize>,
        slots: usize,
        blocks: &BTreeMap<usize, Block>,
    ) -> Option<()> {
        if slots >= word || word >= self.scratch {
            return None;
        }
        let disp = i32::try_from(word.checked_mul(8)?).ok()?;
        match b.exit {
            Op::GlobalGet(..) => {
                self.enc.movq_mr(disp, R9, Rax);
                self.enc.movq_rm(Rax, (slots * 8) as i32, R9);
                values.push(slots);
            }
            Op::GlobalSet(..) => {
                let from = values.pop()?;
                if from >= slots {
                    return None;
                }
                self.enc.movq_mr((from * 8) as i32, R9, Rax);
                self.enc.movq_rm(Rax, disp, R9);
            }
            _ => return None,
        }
        self.edge(
            &Edge {
                action: Op::Jump(b.next.try_into().ok()?),
                sources: values.into_boxed_slice(),
            },
            b.next,
            slots + 1,
            blocks,
        )
    }
}
