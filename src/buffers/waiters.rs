// SPDX-License-Identifier: BSD-3-Clause
//! Each shared allocation has one bounded FIFO. Within it, waiters are
//! identified by byte offset, independently of view type and wrapper.
//! A queue lock may enclose a scalar read, never a call into the VM.
//! No code holds the byte lock while acquiring the queue lock.

use super::{AtomicAction, Storage, TypedArray, Value};
use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, Weak};
use std::time::Duration;

const MAX_WAITERS: usize = 1024;

#[derive(Default, Debug)]
pub(crate) struct WaitList {
    queue: Mutex<VecDeque<Arc<Entry>>>,
    changed: Condvar,
}

// One signal per VM, shared only as a wakeup token. The serial orders
// notifications even when the VM is asleep on several different buffers.
#[derive(Default, Debug)]
pub(crate) struct WaitSignal {
    serial: Mutex<u64>,
    changed: Condvar,
}

impl WaitSignal {
    pub(crate) fn snapshot(&self) -> u64 {
        *self.serial.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn park(&self, snapshot: u64, duration: Duration) {
        let serial = self.serial.lock().unwrap_or_else(|e| e.into_inner());
        let _result = self
            .changed
            .wait_timeout_while(serial, duration, |n| *n == snapshot)
            .unwrap_or_else(|e| e.into_inner());
    }
}

#[derive(Debug)]
struct Entry {
    address: usize,
    signal: Option<Arc<WaitSignal>>,
    notified: OnceLock<u64>,
}

impl Entry {
    fn notify(&self) {
        if let Some(signal) = &self.signal {
            let mut serial = signal.serial.lock().unwrap_or_else(|e| e.into_inner());
            *serial += 1;
            self.notified.get_or_init(|| *serial);
            signal.changed.notify_one();
        } else {
            self.notified.get_or_init(|| 0);
        }
    }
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
            entry.notify();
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
        signal: Option<Arc<WaitSignal>>,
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
                signal,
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
    pub(crate) fn order(&self) -> Option<u64> {
        self.entry.notified.get().copied()
    }

    pub(crate) fn abandoned(&self) -> bool {
        self.list.strong_count() == 0 && self.order().is_none()
    }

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
