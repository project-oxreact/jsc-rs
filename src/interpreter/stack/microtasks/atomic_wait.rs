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

    // Return false when the next event is an ordinary shell timer.
    pub(super) fn wait_turn(&mut self, realm: &Rc<Realm>) -> Result<bool, Error> {
        let start = Instant::now();
        let timer_delay = self.timers.peek().map(|Reverse(t)| {
            if t.late {
                Duration::MAX
            } else {
                Duration::try_from_secs_f64((t.due - self.clock).max(0.0) / 1000.0)
                    .unwrap_or(Duration::MAX)
            }
        });
        let (index, value) = loop {
            // Finite waits still time out if the last buffer is collected.
            // An infinite wait on a dead allocation has no possible notifier.
            self.waits
                .retain(|w| w.deadline.is_some() || !w.ticket.abandoned());
            if self.waits.is_empty() {
                return Ok(true);
            }
            let serial = realm.wait_signal.snapshot();
            if let Some((i, _)) = self
                .waits
                .iter()
                .enumerate()
                .filter_map(|(i, w)| Some((i, w.ticket.order().filter(|n| *n <= serial)?)))
                .min_by_key(|&(_, order)| order)
            {
                break (i, "ok");
            }
            let next = self
                .waits
                .iter()
                .enumerate()
                .filter_map(|(i, w)| Some((i, w.deadline?)))
                .min_by_key(|&(_, deadline)| deadline);
            let now = Instant::now();
            if let Some((i, deadline)) = next
                && deadline <= now
            {
                if self.waits[i].ticket.cancel() {
                    break (i, "timed-out");
                }
                // Notification won the race. Recheck notification order.
                continue;
            }
            let elapsed = now.duration_since(start);
            if timer_delay.is_some_and(|delay| delay <= elapsed) {
                return Ok(false);
            }
            realm.agent.check_wait(0)?;
            if elapsed >= Duration::from_secs(1) {
                return Err(Error::Unsupported {
                    offset: 0,
                    opcode: "Atomics async wait limit",
                });
            }
            // A virtual timer competes with real notifications only while
            // an async wait is pending. Bound sleep even on cancellation.
            let mut delay = Duration::from_millis(5);
            if let Some((_, deadline)) = next {
                delay = delay.min(deadline.saturating_duration_since(now));
            }
            if let Some(timer) = timer_delay {
                delay = delay.min(timer.saturating_sub(elapsed));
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
