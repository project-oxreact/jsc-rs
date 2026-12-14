// SPDX-License-Identifier: BSD-3-Clause
//! Script promises remain in the realm. Only the notification log and the
//! candidates for the next checkpoint are owned by the host session.

use super::*;
use crate::jobs::RejectionOperation::{Handle, Reject};
use crate::modules::{Evaluation, RejectionEvent, RejectionKind};

#[derive(Default)]
pub(in crate::interpreter::stack) struct Tracker {
    candidates: Vec<R>,
    events: Vec<RejectionEvent>,
}

impl Tracker {
    pub(super) fn trace(&self, mark: &mut impl FnMut(&R)) {
        self.candidates.iter().for_each(&mut *mark);
        for event in &self.events {
            mark(&event.promise);
            mark(&event.reason);
        }
    }

    fn record(&mut self, promise: &R, kind: RejectionKind) -> Result<(), Error> {
        let Evaluation::Rejected(reason) = promise.object()?.module_evaluation()? else {
            return Err(Error::Heap);
        };
        self.events.push(RejectionEvent {
            kind,
            promise: promise.clone(),
            reason,
        });
        Ok(())
    }

    pub(in crate::interpreter::stack) fn reject(&mut self, promise: &R) -> Result<(), Error> {
        self.candidates.push(promise.clone());
        self.record(promise, RejectionKind::Tracker(Reject))
    }

    pub(super) fn handle(&mut self, promise: &R) -> Result<(), Error> {
        self.record(promise, RejectionKind::Tracker(Handle))
    }
}

impl Tasks {
    pub(in crate::interpreter::stack) fn take_events(&mut self) -> Vec<RejectionEvent> {
        self.tracker
            .as_mut()
            .map_or_else(Vec::new, |t| std::mem::take(&mut t.events))
    }

    pub(in crate::interpreter::stack) fn notify_at_checkpoint(
        &mut self,
        realm: &Realm,
    ) -> Result<(), Error> {
        if self.queue.is_empty()
            && let Some(tracker) = &mut self.tracker
        {
            for promise in std::mem::take(&mut tracker.candidates) {
                if realm.is_unhandled(&promise)? {
                    tracker.record(&promise, RejectionKind::Unhandled)?;
                }
            }
        }
        Ok(())
    }
}
