// SPDX-License-Identifier: BSD-3-Clause
//! Deliver waitAsync completions on the owner VM, outside the notifying
//! thread and after the current microtask checkpoint. The task owns the
//! registration so abandoning a run also unlinks its waiters.

use super::*;
use crate::interpreter::object::AsyncWait;
use std::time::{Duration, Instant};

const MAX_PENDING: usize = 256;

impl Tasks {
    pub(in crate::interpreter::stack) fn defer_wait(
        &mut self,
        wait: AsyncWait,
        offset: usize,
    ) -> Result<(), Error> {
        if self.waits.len() >= MAX_PENDING {
            return Err(Error::Unsupported {
                offset,
                opcode: "Atomics async waiter limit",
            });
        }
        self.waits.push(wait);
        Ok(())
    }

    // Deliver an already-notified async wait that was signaled before `cutoff`
    // without blocking, preserving FIFO host-task order relative to finalizers.
    pub(super) fn deliver_ready_wait_before(
        &mut self,
        realm: &Rc<Realm>,
        cutoff: u64,
    ) -> Result<bool, Error> {
        let serial = realm.wait_signal.snapshot().min(cutoff);
        let Some((index, _)) = self
            .waits
            .iter()
            .enumerate()
            .filter_map(|(i, w)| {
                let order = w.ticket.order().filter(|&n| n <= serial)?;
                (!w.ticket.timed_out()).then_some((i, order))
            })
            .min_by_key(|&(_, order)| order)
        else {
            return Ok(false);
        };
        let wait = self.waits.remove(index);
        realm.clear_kept_objects()?;
        self.after.push(After::Job);
        self.settle(realm, wait.promise, false, R::text("ok"))?;
        Ok(true)
    }

    // Return false when the next event is an ordinary shell timer.
    pub(super) fn wait_turn(&mut self, realm: &Rc<Realm>) -> Result<bool, Error> {
        let start = Instant::now();
        let timer = self.timers.peek().and_then(|Reverse(t)| t.wall_due);
        let (index, value) = loop {
            // Finite waits still time out if the last buffer is collected.
            // An infinite wait on a dead allocation has no possible notifier.
            self.waits
                .retain(|w| w.deadline.is_some() || !w.ticket.abandoned());
            if self.waits.is_empty() {
                return Ok(true);
            }
            // Run the whole batch of due timeouts before entering JS.
            // Otherwise the first reaction could notify an already expired
            // waiter. Timeouts on different addresses run by deadline.
            let now = Instant::now();
            let mut due = Vec::new();
            let mut next = timer;
            for (i, wait) in self.waits.iter().enumerate() {
                if let Some(deadline) = wait.deadline
                    && wait.ticket.order().is_none()
                {
                    if deadline <= now {
                        due.push((deadline, i));
                    } else {
                        next = Some(next.map_or(deadline, |t| t.min(deadline)));
                    }
                }
            }
            due.sort_unstable();
            for (_, i) in due {
                self.waits[i].ticket.expire();
            }
            let serial = realm.wait_signal.snapshot();
            if let Some((i, _)) = self
                .waits
                .iter()
                .enumerate()
                .filter_map(|(i, w)| Some((i, w.ticket.order().filter(|n| *n <= serial)?)))
                .min_by_key(|&(_, order)| order)
            {
                let wait = &self.waits[i];
                if !wait.ticket.timed_out() {
                    break (i, "ok");
                }
                if timer.is_some() && timer < wait.deadline {
                    return Ok(false);
                }
                break (i, "timed-out");
            }
            if timer.is_some_and(|t| t <= now) {
                return Ok(false);
            }
            realm.agent.check_wait(0)?;
            if now.duration_since(start) >= Duration::from_secs(1) {
                return Err(Error::Unsupported {
                    offset: 0,
                    opcode: "Atomics async wait limit",
                });
            }
            // A virtual timer competes with real notifications only while
            // an async wait is pending. Bound sleep even on cancellation.
            let mut delay = Duration::from_millis(5);
            if let Some(deadline) = next {
                delay = delay.min(deadline.saturating_duration_since(now));
            }
            realm.wait_signal.park(serial, delay);
        };
        let wait = self.waits.remove(index);
        realm.clear_kept_objects()?;
        self.after.push(After::Job);
        self.settle(realm, wait.promise, false, R::text(value))?;
        Ok(true)
    }
}
