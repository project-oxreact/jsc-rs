// SPDX-License-Identifier: BSD-3-Clause
//! OSR exits resume before the failed instruction. The block index is
//! script-local and None denotes the script entry. No machine address or
//! continuation is a bytecode origin.

mod graph;
mod plan;
#[cfg(test)]
mod tests;
pub use plan::{
    Banks, Error, Input, Location, MAX_STEPS, Native, Outcome, Plan, Recipe, Recovery, Write,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Origin {
    pub function: Option<usize>,
    pub pc: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// Retain the original full writeback for comparison.
    Full,
    #[default]
    Live,
}

/// Dynamic counts for scalar locals on slow exits and VM handoffs.
/// Cell destinations are recovered separately to preserve root ownership.
/// Returns, failed entries and budget aborts do not count as resumptions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WriteStats {
    pub exits: usize,
    pub mapped: usize,
    pub written: usize,
    pub dead: usize,
    pub unchanged: usize,
    pub last: Option<Origin>,
}

impl WriteStats {
    #[must_use]
    pub fn considered(self) -> usize {
        self.written + self.dead + self.unchanged
    }
}
