// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause. Adapted from WebKit 6468bf53e0a3
// bytecode/ExecutionCounter.{cpp,h}, bytecode/UnlinkedCodeBlock.cpp
// and runtime/OptionsList.h. See tiering/WEBKIT-LICENSES for notices.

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

/// Per-block interpreter feedback. Once a site is recorded the counter
/// stays at that checkpoint until a new compilation policy is installed.
#[derive(Debug)]
pub struct WarmUp {
    counter: Cell<ExecutionCounter>,
    first: Cell<Option<Opportunity>>,
}

impl Default for WarmUp {
    fn default() -> Self {
        // A newly compiled unlinked block has no optimization history.
        Self {
            counter: Cell::new(ExecutionCounter::new(Tier::Baseline, 500)),
            first: Cell::new(None),
        }
    }
}

impl WarmUp {
    pub fn points(&self) -> f64 {
        self.counter.get().count()
    }

    pub fn opportunity(&self) -> Option<Opportunity> {
        self.first.get()
    }

    pub(crate) fn observe(&self, event: Event, offset: usize) {
        if self.first.get().is_some() {
            return;
        }
        let mut counter = self.counter.get();
        let weight = match event {
            Event::Entry => 5,
            Event::Loop => 1,
            Event::Return => 10,
        };
        if counter.advance(weight) && counter.check(1.0) {
            self.first.set(Some(Opportunity { event, offset }));
        }
        self.counter.set(counter);
    }
}
