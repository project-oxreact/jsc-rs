// SPDX-License-Identifier: BSD-3-Clause
//! Issue opaque handles without ever borrowing memory at a caller-provided address.

use super::{Failure, RuntimeValue, Value, ValueBits};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

// Reserve cell-shaped words outside the immediate scalar encodings. Never
// recycle an ID, even after the owning context has been released.
fn fresh_id() -> Option<usize> {
    static NEXT: AtomicUsize = AtomicUsize::new(1 << 48);
    NEXT.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
        (n < (1 << 49)).then_some(n + 8)
    })
    .ok()
}

struct Retained {
    context: Arc<OpaqueJSContext>,
    references: usize,
}

static CONTEXTS: LazyLock<Mutex<HashMap<usize, Retained>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

struct Entry {
    value: Value,
    protections: usize,
}

/// Private storage for an opaque C context. The public token is an ID,
/// never the address of this allocation.
pub struct OpaqueJSContext {
    values: Mutex<HashMap<usize, Entry>>,
    failures: [usize; 4],
}

impl OpaqueJSContext {
    pub(super) fn create() -> Option<usize> {
        let id = fresh_id()?;
        let mut values = HashMap::new();
        let mut failures = [0; 4];
        for failure in [
            Failure::Syntax,
            Failure::Unsupported,
            Failure::Binding,
            Failure::Execution,
        ] {
            let token = fresh_id()?;
            failures[failure as usize] = token;
            values.insert(
                token,
                Entry {
                    value: Value::Exception(failure),
                    protections: 0,
                },
            );
        }
        let context = Arc::new(Self {
            values: Mutex::new(values),
            failures,
        });
        CONTEXTS.lock().ok()?.insert(
            id,
            Retained {
                context,
                references: 1,
            },
        );
        Some(id)
    }

    // An operation takes a temporary strong reference. Never hold the global
    // registry lock across a script execution, conversion or final drop.
    pub(super) fn lookup(id: usize) -> Option<Arc<Self>> {
        Some(CONTEXTS.lock().ok()?.get(&id)?.context.clone())
    }

    pub(super) fn retain(id: usize) -> Option<usize> {
        let mut contexts = CONTEXTS.lock().ok()?;
        let entry = contexts.get_mut(&id)?;
        entry.references = entry.references.checked_add(1)?;
        Some(id)
    }

    pub(super) fn release(id: usize) {
        let Ok(mut contexts) = CONTEXTS.lock() else {
            return;
        };
        if let Some(entry) = contexts.get_mut(&id) {
            entry.references -= 1;
            if entry.references == 0 {
                let retired = contexts.remove(&id);
                drop(contexts);
                drop(retired);
            }
        }
    }

    pub(super) fn exception(&self, failure: Failure) -> usize {
        self.failures[failure as usize]
    }

    /// Share the engine's UTF-16 storage without going through a Unicode
    /// scalar or C string conversion. Other non-scalar values, including
    /// objects, have no representation at this boundary.
    pub(super) fn store_primitive(&self, value: RuntimeValue) -> Result<usize, Failure> {
        if let RuntimeValue::Rope(rope) = value {
            let units = rope
                .flatten(crate::interpreter::HOST_STRING_LIMIT)
                .map_err(|_| Failure::Execution)?;
            self.allocate(Value::String(units.into()))
                .ok_or(Failure::Execution)
        } else if let RuntimeValue::String(units) = value {
            self.allocate(Value::String(units))
                .ok_or(Failure::Execution)
        } else {
            let word = value.as_scalar().ok_or(Failure::Unsupported)?;
            self.immediate(word).ok_or(Failure::Unsupported)
        }
    }

    pub(super) fn immediate(&self, word: ValueBits) -> Option<usize> {
        // Keep the ADDRESS64 encoding but require that this context actually
        // produced the word. A plausible NaN-box pattern is not authentication.
        let value = Value::scalar(word)?;
        let id = word.raw() as usize;
        self.values.lock().ok()?.entry(id).or_insert(Entry {
            value,
            protections: 0,
        });
        Some(id)
    }

    pub(super) fn allocate(&self, value: Value) -> Option<usize> {
        let id = fresh_id()?;
        self.values.lock().ok()?.insert(
            id,
            Entry {
                value,
                protections: 0,
            },
        );
        Some(id)
    }

    pub(super) fn decode(&self, id: usize) -> Option<Value> {
        // APICast.h treats a null JSValueRef as JavaScript null.
        if id == 0 {
            return Some(Value::Null);
        }
        Some(self.values.lock().ok()?.get(&id)?.value.clone())
    }

    pub(super) fn protect(&self, id: usize, add: bool) -> Option<usize> {
        let mut values = self.values.lock().ok()?;
        let entry = values.get_mut(&id)?;
        if matches!(
            entry.value,
            Value::String(_) | Value::Symbol(_) | Value::Exception(_)
        ) {
            entry.protections = if add {
                entry.protections.checked_add(1)?
            } else {
                entry.protections.checked_sub(1)?
            };
        }
        Some(entry.protections)
    }
}
