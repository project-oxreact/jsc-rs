// SPDX-License-Identifier: BSD-3-Clause
//! Per-site history is advisory. A hint never replaces the current
//! publication, word, instruction or stack depth checks. Forgetting
//! a call link also forgets its history.

pub(in crate::baseline) const MAX_DEPTH: usize = 128;
pub(in crate::baseline) const MAX_WORDS: usize = 4096;

#[derive(Clone, Copy)]
pub(super) struct Policy {
    depth: u8,
    shallow: u8,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            depth: 32,
            shallow: 0,
        }
    }
}

impl Policy {
    pub(super) fn limit(self) -> usize {
        usize::from(self.depth)
    }
    pub(super) fn observe(&mut self, work: &Work, interrupted: bool) {
        if work.limited && work.depth == self.limit() {
            self.depth = self.depth.saturating_mul(2).min(MAX_DEPTH as u8);
            self.shallow = 0;
        } else if !interrupted && work.depth > 0 && work.depth * 2 <= self.limit() {
            self.shallow += 1;
            if self.shallow == 4 {
                self.depth = (self.depth / 2).max(16);
                self.shallow = 0;
            }
        } else {
            self.shallow = 0;
        }
    }
}

#[derive(Default)]
pub(in crate::baseline) struct Work {
    pub limit: usize,
    pub depth: usize,
    pub live: usize,
    pub cleared: usize,
    pub limited: bool,
    pub quota: bool,
}

impl Work {
    pub(super) fn publish(&self, s: &mut super::BaselineStats) {
        s.active_peak_depth = s.active_peak_depth.max(self.depth);
        s.active_peak_live_words = s.active_peak_live_words.max(self.live);
        s.active_initialized_words += self.cleared;
        s.active_depth_exits += usize::from(self.limited);
        s.active_quota_exits += usize::from(self.quota);
    }
}
