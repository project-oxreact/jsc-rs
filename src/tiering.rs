// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause. Adapted from WebKit 6468bf53e0a3
// bytecode/ExecutionCounter.{cpp,h}, bytecode/UnlinkedCodeBlock.cpp
// bytecode/CodeBlock.cpp, llint/LLIntSlowPaths.cpp and runtime/OptionsList.h.
// See tiering/WEBKIT-LICENSES for the original notices and terms.

//! Execution thresholds for tiering. A checkpoint can trigger a new
//! countdown when executable memory pressure moves the target. The
//! interpreter records the first Baseline opportunity per compiled block.
//! It continues interpreting after that point.

use std::cell::Cell;

/// The checkpoint interval differs between interpreter and JIT code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    Baseline,
    Upper,
}

impl Tier {
    fn interval(self) -> i32 {
        match self {
            Self::Baseline => 1000,
            Self::Upper => 30_000,
        }
    }
}

/// Interpreter prologue, op_loop_hint and normal return, respectively.
/// The LLInt uses separate prologue and epilogue weights.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Entry,
    Loop,
    Return,
}

/// The first checkpoint at which this block became eligible for Baseline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opportunity {
    pub event: Event,
    /// Offset of the bytecode instruction in this block.
    pub offset: usize,
}

/// Countdown in the representation used by JSC's execution counter.
/// Only the slow path converts to floating point. The caller supplies
/// a pressure multiplier (one in the absence of an executable allocator).
#[derive(Clone, Copy, Debug)]
pub struct ExecutionCounter {
    counter: i32,
    total: f32,
    threshold: i32,
    tier: Tier,
}

impl ExecutionCounter {
    /// Start a counting period with a target in execution points.
    /// i32::MAX defers compilation indefinitely.
    pub fn new(tier: Tier, threshold: i32) -> Self {
        let mut result = Self {
            counter: 0,
            total: 0.0,
            threshold: threshold.max(0),
            tier,
        };
        result.schedule(1.0);
        result
    }

    /// Weighted count, including any overshoot at the last checkpoint.
    pub fn count(self) -> f64 {
        f64::from(self.total) + f64::from(self.counter)
    }

    /// Add execution points, returning true when a slow check is due.
    pub fn advance(&mut self, points: u32) -> bool {
        self.counter = self.counter.saturating_add_unsigned(points);
        self.counter >= 0
    }

    /// Recheck the target at a checkpoint, allowing half an interval of
    /// slack to prevent repeated rescheduling under rising memory pressure.
    /// A false result schedules the next check.
    pub fn check(&mut self, multiplier: f64) -> bool {
        let pressure = multiplier.max(1.0);
        let slack = f64::from(self.threshold.min(self.tier.interval())) / 2.0;
        if self.threshold != i32::MAX
            && self.count() >= pressure * f64::from(self.threshold) - slack
        {
            return true;
        }
        self.schedule(pressure);
        false
    }

    fn schedule(&mut self, pressure: f64) {
        if self.threshold == i32::MAX {
            self.total = 0.0;
            self.counter = i32::MIN;
            return;
        }
        let count = self.count();
        let remaining = f64::from(self.threshold) * pressure - count;
        let step = remaining.min(f64::from(self.tier.interval()));
        self.counter = (-step) as i32;
        self.total = (count + step) as f32;
    }
}

const BASELINE_WARM_UP: i32 = 500;
/// `Options::thresholdForOptimizeAfterWarmUp` at the pinned revision. The
/// optimizing tier counts from the same interpreter events as Baseline, so
/// it can choose a whole-function entry or a loop OSR entry from one counter.
const UPPER_WARM_UP: i32 = 1_000;
const SCALE_CALLS_AT: usize = 50_000;

/// Per-block interpreter feedback. Once a site is recorded the counter
/// stays at that checkpoint. Large blocks that run straight through need
/// more calls to justify compilation, but loops can still trigger it early.
/// The optimizing-tier counter runs independently and keeps counting after
/// the Baseline checkpoint.
#[derive(Debug)]
pub struct WarmUp {
    counter: Cell<ExecutionCounter>,
    first: Cell<Option<Opportunity>>,
    upper: Cell<ExecutionCounter>,
    upper_first: Cell<Option<Opportunity>>,
    call_threshold: f64,
}

impl Default for WarmUp {
    fn default() -> Self {
        // A newly compiled unlinked block has no optimization history.
        Self {
            counter: Cell::new(ExecutionCounter::new(Tier::Baseline, BASELINE_WARM_UP)),
            first: Cell::new(None),
            upper: Cell::new(ExecutionCounter::new(Tier::Upper, UPPER_WARM_UP)),
            upper_first: Cell::new(None),
            call_threshold: f64::from(BASELINE_WARM_UP),
        }
    }
}

impl WarmUp {
    // The emitter has validated the stream. WebKit computes bytecodeCost
    // in opcode and operand slots. Wide prefixes and operand padding never
    // contribute, so the encoded length gives a cheap upper bound.
    pub(crate) fn for_bytecode(bytes: &[u8]) -> Self {
        let mut state = Self::default();
        if bytes.len() >= SCALE_CALLS_AT {
            let cost: usize = crate::bytecode::instructions(bytes)
                .map(|inst| {
                    1 + inst
                        .expect("validated compiler bytecode")
                        .opcode()
                        .operands
                        .len()
                })
                .sum();
            if cost >= SCALE_CALLS_AT {
                let scale = 0.825914 + 0.061504 * (cost as f64 + 1.02406).sqrt();
                state.call_threshold *= scale;
            }
        }
        state
    }

    pub fn points(&self) -> f64 {
        self.counter.get().count()
    }

    /// Record an explicit opt-in tiering request as an entry opportunity.
    /// Compilation still validates the block and may refuse it.
    pub(crate) fn request(&self) {
        if self.first.get().is_none() {
            self.first.set(Some(Opportunity {
                event: Event::Entry,
                offset: 0,
            }));
        }
    }

    pub fn opportunity(&self) -> Option<Opportunity> {
        self.first.get()
    }

    /// Optimizing-tier execution points, counted independently after the
    /// Baseline checkpoint.
    pub fn upper_points(&self) -> f64 {
        self.upper.get().count()
    }

    /// First event at which this block reached the optimizing-tier threshold.
    pub fn upper_opportunity(&self) -> Option<Opportunity> {
        self.upper_first.get()
    }

    pub(crate) fn observe(&self, event: Event, offset: usize) {
        let weight = match event {
            Event::Entry => 5,
            Event::Loop => 1,
            Event::Return => 10,
        };
        if self.first.get().is_none() {
            let mut counter = self.counter.get();
            if counter.advance(weight)
                && counter.check(1.0)
                && (event == Event::Loop || counter.count() >= self.call_threshold)
            {
                self.first.set(Some(Opportunity { event, offset }));
            }
            self.counter.set(counter);
        }
        if self.upper_first.get().is_none() {
            let mut upper = self.upper.get();
            if upper.advance(weight)
                && upper.check(1.0)
                && (event == Event::Loop || upper.count() >= self.call_threshold)
            {
                self.upper_first.set(Some(Opportunity { event, offset }));
            }
            self.upper.set(upper);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bytecode::{OPCODES, WIDE16};

    #[test]
    fn call_threshold_uses_operand_slots_and_exempts_loops() {
        let nop = OPCODES.iter().find(|op| op.name == "op_nop").unwrap().id;
        let small = WarmUp::for_bytecode(&vec![nop; SCALE_CALLS_AT - 1]);
        let wide = WarmUp::for_bytecode(&[WIDE16, nop].repeat(SCALE_CALLS_AT / 2));
        let big = WarmUp::for_bytecode(&vec![nop; SCALE_CALLS_AT]);
        let looping = WarmUp::for_bytecode(&vec![nop; SCALE_CALLS_AT]);
        for state in [&small, &wide, &big, &looping] {
            for _ in 0..34 {
                state.observe(Event::Entry, 0);
                state.observe(Event::Return, 1);
            }
        }
        assert!(small.opportunity().is_some());
        assert!(wide.opportunity().is_some());
        assert_eq!(big.opportunity(), None);
        assert_eq!(looping.points(), 510.0);
        looping.observe(Event::Loop, 10);
        assert_eq!(
            looping.opportunity(),
            Some(Opportunity {
                event: Event::Loop,
                offset: 10
            })
        );
        // A block costing 50,000 slots crosses 7,289.38 points on return 486.
        for _ in 34..485 {
            big.observe(Event::Entry, 0);
            big.observe(Event::Return, 1);
            assert!(big.opportunity().is_none());
        }
        big.observe(Event::Entry, 0);
        big.observe(Event::Return, 1);
        assert_eq!(big.opportunity().unwrap().event, Event::Return);
        assert_eq!(big.points(), 7290.0);
    }

    #[test]
    fn upper_counter_selects_a_loop_or_entry_after_baseline() {
        let nop = OPCODES.iter().find(|op| op.name == "op_nop").unwrap().id;
        let state = WarmUp::for_bytecode(&[nop; 8]);
        // Baseline fires at 500 points; the upper counter keeps going.
        for i in 0..34 {
            state.observe(Event::Entry, i);
            state.observe(Event::Return, i + 1);
        }
        assert!(state.opportunity().is_some());
        assert_eq!(state.upper_opportunity(), None);
        assert_eq!(state.upper_points(), 510.0);

        let loop_offset = 40;
        for _ in 0..500 {
            state.observe(Event::Loop, loop_offset);
        }
        assert_eq!(
            state.upper_opportunity(),
            Some(Opportunity {
                event: Event::Loop,
                offset: loop_offset
            })
        );
        assert!(state.upper_points() >= 1_000.0);
    }
}
