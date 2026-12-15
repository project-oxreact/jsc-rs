// SPDX-License-Identifier: BSD-3-Clause
//! Issue opaque handles without ever borrowing memory at a caller-provided address.

use super::{Failure, RuntimeValue, Value, ValueBits};
use crate::compiler::SourceOrigin;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};

pub(super) mod dispatch;
mod group;
mod numbers;
mod objects;
pub use group::OpaqueJSContextGroup;
pub(super) use objects::{
    MAX_PROPERTIES, MAX_UNITS, Object, PropertyNames, SYMBOL_TO_STRING, constructor, function,
    private, typed,
};

// Reserve cell-shaped words outside the immediate scalar encodings. Never
// recycle an ID, even after the owning group has been released.
pub(super) fn fresh_id() -> Option<usize> {
    static NEXT: AtomicUsize = AtomicUsize::new(1 << 48);
    NEXT.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
        (n < (1 << 49)).then_some(n + 8)
    })
    .ok()
}

struct Retained {
    // Only explicit ownership contributes to the group's member count.
    _group: group::Membership,
    context: Arc<OpaqueJSContext>,
}

static CONTEXTS: LazyLock<Mutex<HashMap<usize, Retained>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// What one evaluation left in the context.
pub(super) enum Evaluated {
    Normal(usize),
    Thrown(usize),
    /// The script threw and the caller did not ask for the exception.
    Discarded,
}

struct Entry {
    value: Value,
    protections: usize,
}

// Buffer accounting and peer leases use the same group lock as publication.
#[derive(Default)]
struct Values {
    entries: HashMap<usize, Entry>,
    // (global's Object.prototype, class) -> automatic class prototype.
    class_prototypes: HashMap<(usize, usize), usize>,
    // The per-global proxy handler and functions of class instances.
    pub(super) class_hooks: HashMap<(usize, crate::embedding::ffi::ClassHook), usize>,
    buffer_bytes: usize,
    typed_objects: usize,
    // One lease per sibling VM wrapper, released by its collecting VM.
    peer_leases: HashMap<usize, usize>,
}

impl std::ops::Deref for Values {
    type Target = HashMap<usize, Entry>;
    fn deref(&self) -> &Self::Target {
        &self.entries
    }
}

impl std::ops::DerefMut for Values {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.entries
    }
}

fn register_immediate(values: &mut Values, word: ValueBits) -> Result<usize, Failure> {
    let value = Value::scalar(word).ok_or(Failure::Unsupported)?;
    let id = word.raw() as usize;
    values.entry(id).or_insert(Entry {
        value,
        protections: 0,
    });
    Ok(id)
}

/// Private storage for an opaque C context. The public token is an ID,
/// never the address of this allocation.
pub struct OpaqueJSContext {
    active: Arc<AtomicUsize>,
    local_function: AtomicUsize,
    id: usize,
    group_id: usize,
    global: OnceLock<usize>,
    values: Arc<Mutex<Values>>,
    name: Mutex<Option<Arc<[u16]>>>,
    // Created by the first evaluation. Dropped with the last reference.
    pub(super) evaluator: OnceLock<Option<super::evaluator::Evaluator>>,
    failures: [usize; 4],
    prototypes: objects::Prototypes,
}

impl OpaqueJSContext {
    #[cfg(test)]
    pub(super) fn create() -> Option<usize> {
        Self::create_in_group(0)
    }

    pub(super) fn create_in_group(group: usize) -> Option<usize> {
        let id = fresh_id()?;
        let (group, storage) = OpaqueJSContextGroup::join(group)?;
        let mut values = storage.lock().ok()?;
        let mut failures = [0; 4];
        for failure in &mut failures {
            let token = fresh_id()?;
            *failure = token;
            values.insert(
                token,
                Entry {
                    value: Value::Exception(token),
                    protections: 0,
                },
            );
        }
        let prototypes = objects::Prototypes::create(&mut values)?;
        drop(values);
        let context = Arc::new(Self {
            active: Arc::new(AtomicUsize::new(1)),
            local_function: AtomicUsize::new(0),
            id,
            group_id: group.0,
            global: OnceLock::new(),
            prototypes,
            values: storage,
            name: Mutex::default(),
            evaluator: OnceLock::new(),
            failures,
        });
        CONTEXTS.lock().ok()?.insert(
            id,
            Retained {
                _group: group,
                context,
            },
        );
        Some(id)
    }

    /// Evaluate in this context's persistent global environment. The result
    /// is stored as a handle of this context before it leaves the evaluator
    /// thread. A throw is stored only when `keep_thrown` asks for it.
    #[cfg(test)]
    pub(super) fn evaluate(
        self: &Arc<Self>,
        source: &[u16],
        keep_thrown: bool,
    ) -> Result<Evaluated, Failure> {
        self.evaluate_with_receiver(source, 0, SourceOrigin::default(), keep_thrown)
    }

    pub(super) fn evaluate_with_receiver(
        self: &Arc<Self>,
        source: &[u16],
        receiver: usize,
        origin: SourceOrigin,
        keep_thrown: bool,
    ) -> Result<Evaluated, Failure> {
        let receiver = Some(receiver).filter(|&id| id != 0 && self.global.get() != Some(&id));
        self.drive(
            dispatch::Action::Begin(source.to_vec(), receiver, origin),
            keep_thrown,
        )
    }

    pub(super) fn group(id: usize) -> Option<usize> {
        Some(Self::lookup(id)?.group_id)
    }

    // An operation takes a temporary strong reference. Never hold the global
    // registry lock across a script execution, conversion or final drop.
    pub(super) fn lookup(id: usize) -> Option<Arc<Self>> {
        if let Some(ctx) = Self::recent(id) {
            return Some(ctx);
        }
        let active = CONTEXTS.lock().ok()?.get(&id).map(|e| e.context.clone());
        if let Some(ctx) = &active {
            Self::remember_context(ctx);
        }
        active.or_else(|| OpaqueJSContextGroup::borrowed(id))
    }

    pub(super) fn retain(id: usize) -> Option<usize> {
        let mut contexts = CONTEXTS.lock().ok()?;
        if let Some(entry) = contexts.get_mut(&id) {
            entry.context.pin()?;
        } else {
            // A context borrowed through a surviving object can become a
            // group member again. Joining rechecks liveness against teardown.
            let context = OpaqueJSContextGroup::borrowed(id)?;
            let Some((group, _)) = OpaqueJSContextGroup::join(context.group_id) else {
                // Teardown won the race. This temporary context may now
                // own the last heap reference and run external deallocators.
                drop(contexts);
                return None;
            };
            context.active.store(1, Ordering::Release);
            contexts.insert(
                id,
                Retained {
                    _group: group,
                    context,
                },
            );
        }
        Some(id)
    }

    // A callback may release its own creator or reenter on another thread.
    // Only an already active membership can be pinned without the registry.
    // Transitions to and from zero are serialized by CONTEXTS.
    pub(in crate::embedding) fn pin(&self) -> Option<()> {
        self.active
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                if n == 0 { None } else { n.checked_add(1) }
            })
            .ok()
            .map(drop)
    }
    pub(in crate::embedding) fn unpin(&self) {
        if self
            .active
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                if n > 1 { Some(n - 1) } else { None }
            })
            .is_err()
        {
            Self::release(self.id);
        }
    }

    pub(super) fn release(id: usize) {
        let Ok(mut contexts) = CONTEXTS.lock() else {
            return;
        };
        if let Some(entry) = contexts.get_mut(&id)
            && entry.context.active.fetch_sub(1, Ordering::AcqRel) == 1
        {
            let retired = contexts.remove(&id);
            drop(contexts);
            drop(retired);
        }
    }

    pub(super) fn name(&self) -> Option<Arc<[u16]>> {
        self.name.lock().ok()?.clone()
    }

    pub(super) fn set_name(&self, name: Option<Arc<[u16]>>) {
        if let Ok(mut current) = self.name.lock() {
            *current = name;
        }
    }

    pub(super) fn exception(&self, failure: Failure) -> usize {
        if let Failure::Thrown(id) = failure {
            return id;
        }
        let markers = [
            Failure::Syntax,
            Failure::Unsupported,
            Failure::Binding,
            Failure::Execution,
        ];
        // Opaque exception markers are also issued as C objects.
        self.register_objects(std::iter::empty())
            .and_then(|()| markers.iter().position(|&kind| kind == failure))
            .map_or(0, |index| self.failures[index])
    }

    /// Share immutable strings and BigInts and detach objects from the local realm.
    pub(super) fn store_result(&self, value: RuntimeValue) -> Result<usize, Failure> {
        match value {
            RuntimeValue::String(units) => self
                .allocate(Value::String(units))
                .ok_or(Failure::Execution),
            RuntimeValue::Scalar(word) => self.immediate(word).ok_or(Failure::Unsupported),
            RuntimeValue::Object(object) => self.snapshot(object),
            RuntimeValue::Rope(r) => {
                let units = r
                    .flatten(crate::interpreter::HOST_STRING_LIMIT)
                    .map_err(|_| Failure::Execution)?;
                self.allocate(Value::String(units.into()))
                    .ok_or(Failure::Execution)
            }
            RuntimeValue::BigInt(n) => self.allocate(Value::BigInt(n)).ok_or(Failure::Execution),
            RuntimeValue::Symbol(_) | RuntimeValue::RegExp { .. } => Err(Failure::Unsupported),
        }
    }

    pub(super) fn immediate(&self, word: ValueBits) -> Option<usize> {
        // Keep the ADDRESS64 encoding but require that this group actually
        // produced the word. A plausible NaN-box pattern is not authentication.
        let id = word.raw() as usize;
        if word.is_number() && Self::issued_number(self.id, id).is_some() {
            return Some(id);
        }
        let mut values = self.values.lock().ok()?;
        let id = register_immediate(&mut values, word).ok()?;
        if word.is_number() {
            self.remember_number(id)
        }
        Some(id)
    }

    pub(super) fn try_immediate_number(&self, id: usize) -> Option<f64> {
        let values = self.values.lock().ok()?;
        match values.get(&id)?.value {
            Value::Number(n) => Some(n),
            _ => None,
        }
    }

    pub(super) fn allocate(&self, value: Value) -> Option<usize> {
        let id = fresh_id()?;
        let mut values = self.values.lock().ok()?;
        if matches!(value, Value::Object(_)) {
            self.register_objects([id])?;
        }
        values.insert(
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
            Value::String(_)
                | Value::Symbol(_)
                | Value::BigInt(_)
                | Value::Object(_)
                | Value::Exception(_)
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
