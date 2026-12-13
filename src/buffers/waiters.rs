// SPDX-License-Identifier: BSD-3-Clause
//! Each shared allocation has one bounded FIFO. Within it, waiters are
//! identified by byte offset, independently of view type and wrapper.
//! A queue lock may enclose a scalar read, never a call into the VM.
//! No code holds the byte lock while acquiring the queue lock.

use super::{AtomicAction, Storage, TypedArray, Value};
use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, Weak};
use std::time::{Duration, Instant};

const MAX_WAITERS: usize = 1024;

#[derive(Default, Debug)]
pub(crate) struct WaitList {
    queue: Mutex<VecDeque<Arc<Entry>>>,
    changed: Condvar,
}

#[derive(Debug)]
struct Entry {
    address: usize,
    notified: OnceLock<Instant>,
}

pub(crate) struct WaitTicket {
    list: Weak<WaitList>,
    entry: Arc<Entry>,
}

pub(crate) enum Registration {
    NotEqual,
    TimedOut,
    Full,
    Queued(WaitTicket),
}

impl WaitList {
    fn lock(&self) -> MutexGuard<'_, VecDeque<Arc<Entry>>> {
        self.queue.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn size(&self, address: usize) -> usize {
        self.lock()
            .iter()
            .filter(|entry| entry.address == address)
            .count()
    }

    pub(crate) fn notify(&self, address: usize, count: usize) -> usize {
        let mut queue = self.lock();
        let mut notified = 0;
        queue.retain(|entry| {
            if entry.address != address || notified == count {
                return true;
            }
            entry.notified.get_or_init(Instant::now);
            notified += 1;
            false
        });
        if notified != 0 {
            self.changed.notify_all();
        }
        notified
    }
}

impl TypedArray {
    pub(crate) fn wait_location(&self, index: usize) -> Option<(Arc<WaitList>, usize)> {
        let inner = self.buffer.borrow();
        let list = match &inner.data {
            Storage::Shared(data) => data.waiters.clone(),
            Storage::Memory { memory, .. } => memory.waiters.clone()?,
            Storage::Owned(_) => return None,
        };
        let offset = self
            .byte_offset
            .checked_add(index.checked_mul(self.element.size())?)?;
        Some((list, offset))
    }

    pub(crate) fn register_wait(
        &self,
        index: usize,
        expected: u64,
        zero: bool,
    ) -> Option<Registration> {
        let (list, address) = self.wait_location(index)?;
        // Notification cannot slip between the comparison and enqueue.
        let mut queue = list.lock();
        let bits = match self.atomic_access(index, AtomicAction::Load)? {
            Value::BigInt64(n) => n as u64,
            Value::Number(n) => n as i32 as u32 as u64,
            _ => return None,
        };
        Some(if bits != expected {
            Registration::NotEqual
        } else if zero {
            Registration::TimedOut
        } else if queue.len() >= MAX_WAITERS {
            Registration::Full
        } else {
            let entry = Arc::new(Entry {
                address,
                notified: OnceLock::new(),
            });
            queue.push_back(entry.clone());
            Registration::Queued(WaitTicket {
                list: Arc::downgrade(&list),
                entry,
            })
        })
    }
}

impl WaitTicket {
    pub(crate) fn wait_for(&self, duration: Duration) -> bool {
        if let Some(list) = self.list.upgrade() {
            let queue = list.lock();
            let _result = list
                .changed
                .wait_timeout_while(queue, duration, |_| self.entry.notified.get().is_none())
                .unwrap_or_else(|e| e.into_inner());
        }
        self.entry.notified.get().is_some()
    }

    // Removal and notify compete for the same lock. If notification
    // already won, even a concurrent timeout must report success.
    pub(crate) fn cancel(&self) -> bool {
        if let Some(list) = self.list.upgrade() {
            let mut queue = list.lock();
            if self.entry.notified.get().is_some() {
                return false;
            }
            queue.retain(|candidate| !Arc::ptr_eq(candidate, &self.entry));
        }
        self.entry.notified.get().is_none()
    }
}

impl Drop for WaitTicket {
    fn drop(&mut self) {
        self.cancel();
    }
}
