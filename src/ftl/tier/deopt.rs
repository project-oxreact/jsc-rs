// SPDX-License-Identifier: BSD-3-Clause
//! The FTL snapshot is already decoded and validated by the native ABI.
//! Index by script function and exact pre-op PC, never machine addresses.
//! Keep only immutable recipes across exits. No spilled value can keep a
//! previous realm alive or escape cancellation.

use super::{MAX_LOCALS, RuntimeValue, Scalar, Script, Snapshot};
use crate::baseline::deopt::{Input, Mode, Native, Origin, Plan, WriteStats};
use std::collections::HashMap;

const MAX_EXIT_MAPS: usize = 32;

#[derive(Default)]
pub(super) struct Exits<'a> {
    pub(super) counts: WriteStats,
    pub(super) mode: Mode,
    plans: HashMap<(usize, usize), Option<Plan<'a>>>,
    spills: Vec<Native>,
}

impl<'a> Exits<'a> {
    pub(super) fn restore(
        &mut self,
        script: &'a Script,
        index: usize,
        snapshot: &Snapshot,
        locals: &mut [RuntimeValue],
    ) {
        let origin = Origin {
            function: Some(index),
            pc: snapshot.site().origin.offset,
        };
        let key = (index, origin.pc);
        let saved = snapshot.saved();
        self.counts.exits += 1;
        self.counts.last = Some(origin);
        if self.mode == Mode::Live && saved.len() <= MAX_LOCALS {
            if self.plans.len() < MAX_EXIT_MAPS {
                self.plans
                    .entry(key)
                    .or_insert_with(|| Plan::for_spills(script, origin).ok());
            }
            if let Some(Some(plan)) = self.plans.get(&key) {
                self.spills.clear();
                for w in plan.writes() {
                    let Some((_, v)) = saved[w.local] else {
                        break;
                    };
                    self.spills.push(match v {
                        Scalar::Int32(n) => Native::Int32(n),
                        Scalar::Boolean(b) => Native::Boolean(b),
                        Scalar::Double(bits) => Native::Double(f64::from_bits(bits)),
                    });
                }
                let input = Input {
                    origin,
                    registers: &[],
                    spills: &self.spills,
                    arguments: &[],
                    receiver: None,
                };
                // A missing spill fails the exact shape check before commit.
                if let Ok(out) = plan.apply(&input, locals) {
                    self.counts.mapped += 1;
                    self.counts.written += out.written;
                    self.counts.unchanged += out.unchanged;
                    self.counts.dead += saved.iter().flatten().count() - plan.writes().len();
                    return;
                }
            }
        }
        // Original verified native stack map, including dead definitions.
        for (local, saved) in locals.iter_mut().zip(saved) {
            if let Some((_, value)) = saved {
                *local = RuntimeValue::Scalar(value.boxed());
                self.counts.written += 1;
            }
        }
    }
}
