// SPDX-License-Identifier: BSD-3-Clause
//! Linked only into the diagnostic build. The shell emits one row per
//! observed (opcode, width, event) instead of logging millions of dispatches.
use super::{Instruction, Width};
use std::{cell::RefCell, collections::BTreeMap};

type Counts = BTreeMap<(u8, u8, usize, &'static str), u64>;

thread_local! {
    static ACTIVE: RefCell<Vec<(usize, u8, usize)>> = const { RefCell::new(Vec::new()) };
    static RAW: bool = std::env::var_os("TRACE_RAW").is_some();
    static COUNTS: RefCell<Counts> = const { RefCell::new(BTreeMap::new()) };
    static MIN: Width = match std::env::var("TRACE_WIDTH").as_deref() {
        Ok("16") => Width::Wide16,
        Ok("32") => Width::Wide32,
        _ => Width::Narrow,
    };
}

pub(crate) fn minimum(original: Width) -> Width {
    MIN.with(|&w| {
        if w as u8 > original as u8 {
            w
        } else {
            original
        }
    })
}

fn count(inst: Instruction<'_>, step: usize, event: &'static str) {
    // The trailing ret in a single-instruction frame is scaffolding.
    if RAW.with(|&raw| raw) && inst.offset() != 0 {
        return;
    }
    let key = (inst.opcode().id, 8 * inst.width() as u8, step, event);
    COUNTS.with_borrow_mut(|counts| *counts.entry(key).or_default() += 1);
}

pub(crate) fn record(inst: Instruction<'_>, event: &'static str) {
    if event == "emitted" {
        return count(inst, 0, event);
    }
    let entry = ACTIVE.with_borrow_mut(Vec::pop);
    assert_eq!(
        entry.map(|(pc, id, _)| (pc, id)),
        Some((inst.offset(), inst.opcode().id)),
        "an outcome must match an active instruction"
    );
    if let Some((_, _, index)) = entry {
        count(inst, index, event);
    }
}

pub(crate) fn step(inst: Instruction<'_>, index: usize) {
    ACTIVE.with_borrow_mut(|stack| {
        if index != 0 {
            assert_eq!(
                stack.pop(),
                Some((inst.offset(), inst.opcode().id, index - 1))
            );
        }
        stack.push((inst.offset(), inst.opcode().id, index));
    });
    count(inst, index, inst.opcode().checkpoint_names()[index]);
}

pub fn report() {
    ACTIVE.with_borrow(|stack| assert!(stack.is_empty()));
    COUNTS.with_borrow(|counts| {
        for ((op, width, index, event), n) in counts {
            eprintln!("{op}\t{width}\t{index}\t{event}\t{n}");
        }
    });
}
