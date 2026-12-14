// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit Source/JavaScriptCore/API/JSContextRef.{h,cpp}.
// See src/embedding/NOTICE for paths and original terms.

use super::{OpaqueJSContext, Values, fresh_id};
use crate::embedding::ffi::Finalizer;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::sync::atomic::AtomicPtr;
use std::sync::{Arc, LazyLock, Mutex};

#[derive(Default)]
struct Registry {
    groups: HashMap<usize, OpaqueJSContextGroup>,
    owners: HashMap<usize, usize>,
    realms: HashMap<usize, Realm>,
    // JSObjectGetPrivate and JSObjectSetPrivate have no context argument.
    // Index only callback objects by their globally unique, never reused IDs.
    // AtomicPtr is a thread-safe pointer container that preserves provenance.
    // The registry lock serializes access and retirement, including null slots.
    // Never dereference a pointer, convert it to an integer, or free its target.
    private: HashMap<usize, AtomicPtr<c_void>>,
    // Global objects with a class, to the instance holding their data.
    shared_private: HashMap<usize, usize>,
    // Instances whose class chain has a finalize callback still to run.
    finalizers: HashMap<usize, Finalizer>,
}

// Keep the creating realm until group teardown, without a Membership
// (which would keep the group alive). Only a reverse lookup issues a
// borrowed context handle independently of the explicit retain count.
struct Realm {
    context: Arc<OpaqueJSContext>,
    borrowed: bool,
    objects: HashSet<usize>,
    survivors: usize,
}

static REGISTRY: LazyLock<Mutex<Registry>> = LazyLock::new(Mutex::default);

/// Private registry state. The C token is a unique ID, never its address.
/// A group can have contexts without an explicit retain, or vice versa.
pub struct OpaqueJSContextGroup {
    references: usize,
    members: usize,
    values: Arc<Mutex<Values>>,
    realms: Vec<usize>,
    // Each evaluator that materializes the same symbol has a distinct VM
    // cell. Its group token survives until the last binding is retired.
    symbol_bindings: HashMap<usize, usize>,
}

/// One membership per registered context, independent of its retain count.
/// Dropping a failed creation or the final context reference ends membership.
/// In-flight operations keep the storage alive without keeping tokens valid.
pub(super) struct Membership(pub(super) usize);

impl Drop for Membership {
    fn drop(&mut self) {
        OpaqueJSContextGroup::decrement(self.0, |group| &mut group.members);
    }
}

impl OpaqueJSContextGroup {
    fn new(references: usize) -> Self {
        Self {
            references,
            members: 0,
            values: Arc::default(),
            realms: Vec::new(),
            symbol_bindings: HashMap::new(),
        }
    }

    pub(in crate::embedding) fn create() -> Option<usize> {
        let id = fresh_id()?;
        REGISTRY.lock().ok()?.groups.insert(id, Self::new(1));
        Some(id)
    }

    pub(super) fn join(id: usize) -> Option<(Membership, Arc<Mutex<Values>>)> {
        let mut registry = REGISTRY.lock().ok()?;
        let groups = &mut registry.groups;
        let id = if id == 0 {
            let id = fresh_id()?;
            groups.insert(id, Self::new(0));
            id
        } else {
            id
        };
        let group = groups.get_mut(&id)?;
        group.members = group.members.checked_add(1)?;
        Some((Membership(id), group.values.clone()))
    }

    pub(in crate::embedding) fn is_live(id: usize) -> bool {
        REGISTRY.lock().is_ok_and(|r| r.groups.contains_key(&id))
    }

    pub(in crate::embedding) fn retain(id: usize) -> Option<usize> {
        let mut registry = REGISTRY.lock().ok()?;
        let group = registry.groups.get_mut(&id)?;
        group.references = group.references.checked_add(1)?;
        Some(id)
    }

    pub(in crate::embedding) fn release(id: usize) {
        Self::decrement(id, |group| &mut group.references);
    }

    pub(super) fn owner_id(object: usize) -> Option<usize> {
        REGISTRY.lock().ok()?.owners.get(&object).copied()
    }

    pub(in crate::embedding) fn owner(object: usize) -> Option<usize> {
        let mut registry = REGISTRY.lock().ok()?;
        let id = *registry.owners.get(&object)?;
        registry.realms.get_mut(&id)?.borrowed = true;
        Some(id)
    }

    // Routing via a live value is not a public borrow of its context token.
    pub(super) fn realm(id: usize) -> Option<Arc<OpaqueJSContext>> {
        Some(REGISTRY.lock().ok()?.realms.get(&id)?.context.clone())
    }

    pub(super) fn borrowed(id: usize) -> Option<Arc<OpaqueJSContext>> {
        let registry = REGISTRY.lock().ok()?;
        let realm = registry.realms.get(&id)?;
        realm.borrowed.then(|| realm.context.clone())
    }

    pub(in crate::embedding) fn get_private(object: usize) -> Option<*mut c_void> {
        let mut registry = REGISTRY.lock().ok()?;
        let object = *registry.shared_private.get(&object).unwrap_or(&object);
        Some(*registry.private.get_mut(&object)?.get_mut())
    }

    pub(in crate::embedding) fn set_private(object: usize, data: *mut c_void) -> Option<()> {
        let mut registry = REGISTRY.lock().ok()?;
        let object = *registry.shared_private.get(&object).unwrap_or(&object);
        *registry.private.get_mut(&object)?.get_mut() = data;
        Some(())
    }

    fn decrement(id: usize, counter: fn(&mut Self) -> &mut usize) {
        let Ok(mut registry) = REGISTRY.lock() else {
            return;
        };
        let Some(group) = registry.groups.get_mut(&id) else {
            return;
        };
        let count = counter(group);
        let Some(next) = count.checked_sub(1) else {
            return;
        };
        *count = next;
        if group.references == 0 && group.members == 0 {
            let retired = registry.groups.remove(&id).expect("registered group");
            let mut contexts = Vec::new();
            let mut objects = Vec::new();
            let mut finalizers = Vec::new();
            for id in &retired.realms {
                if let Some(realm) = registry.realms.remove(id) {
                    contexts.push(realm.context);
                    for object in realm.objects {
                        registry.owners.remove(&object);
                        finalizers.extend(registry.finalizers.remove(&object));
                        objects.push(object);
                    }
                }
            }
            // A final release may drop the entire heap. Keep that work
            // outside the registry lock used by unrelated groups.
            drop(registry);
            // Finalize callbacks still read the private data of any object.
            Finalizer::run_all(finalizers);
            if let Ok(mut registry) = REGISTRY.lock() {
                for object in objects {
                    registry.private.remove(&object);
                    registry.shared_private.remove(&object);
                }
            }
            drop(contexts);
            drop(retired);
        }
    }
}

impl OpaqueJSContext {
    // Called at publication under the heap lock. Register fresh objects
    // only, never edges to preexisting objects from another context. The
    // first publication also exposes the realm's preallocated intrinsics.
    // Lock order is heap, contexts, registry. Never acquire a heap lock
    // from either registry.
    pub(super) fn register_objects(&self, objects: impl IntoIterator<Item = usize>) -> Option<()> {
        self.register(objects, &[])
    }

    pub(super) fn register_private(&self, slots: &[(usize, *mut c_void)]) -> Option<()> {
        self.register(slots.iter().map(|&(id, _)| id), slots)
    }

    fn register(
        &self,
        objects: impl IntoIterator<Item = usize>,
        slots: &[(usize, *mut c_void)],
    ) -> Option<()> {
        let context = OpaqueJSContextGroup::realm(self.id).or_else(|| Self::lookup(self.id))?;
        let mut registry = REGISTRY.lock().ok()?;
        let Registry {
            groups,
            owners,
            realms,
            ..
        } = &mut *registry;
        let group = groups.get_mut(&self.group_id)?;
        let realm = realms.entry(self.id).or_insert_with(|| {
            group.realms.push(self.id);
            let objects: HashSet<_> = self.prototypes.ids().chain(self.failures).collect();
            for &token in &objects {
                owners.insert(token, self.id);
            }
            Realm {
                context,
                borrowed: false,
                survivors: 0,
                objects,
            }
        });
        for object in objects {
            owners.insert(object, self.id);
            realm.objects.insert(object);
        }
        for &(object, data) in slots {
            registry.private.insert(object, AtomicPtr::new(data));
        }
        Some(())
    }
}

impl OpaqueJSContext {
    pub(super) fn share_private(&self, object: usize, holder: usize) -> Option<()> {
        let mut registry = REGISTRY.lock().ok()?;
        registry.shared_private.insert(object, holder);
        Some(())
    }

    pub(super) fn bind_symbol(&self, id: usize) {
        if let Ok(mut registry) = REGISTRY.lock()
            && let Some(group) = registry.groups.get_mut(&self.group_id)
        {
            *group.symbol_bindings.entry(id).or_default() += 1;
        }
    }

    pub(super) fn last_live_count(&self) -> Option<usize> {
        Some(REGISTRY.lock().ok()?.realms.get(&self.id)?.survivors)
    }

    pub(super) fn register_finalizer(&self, finalizer: Option<Finalizer>) {
        if let Some(finalizer) = finalizer
            && let Ok(mut registry) = REGISTRY.lock()
        {
            registry.finalizers.insert(finalizer.object(), finalizer);
        }
    }

    /// Returns the finalizers of the dead objects, for the caller to run
    /// once it holds no lock.
    pub(super) fn retire_objects(
        &self,
        dead: &mut HashSet<usize>,
        survivors: usize,
    ) -> Vec<Finalizer> {
        let mut finalizers = Vec::new();
        let Ok(mut registry) = REGISTRY.lock() else {
            return finalizers;
        };
        if let Some(group) = registry.groups.get_mut(&self.group_id) {
            dead.retain(|id| {
                let Some(count) = group.symbol_bindings.get_mut(id) else {
                    return true;
                };
                *count -= 1;
                if *count != 0 {
                    return false;
                }
                group.symbol_bindings.remove(id);
                true
            });
        }
        if let Some(realm) = registry.realms.get_mut(&self.id) {
            realm.survivors = survivors;
        }
        // The context that created a C object may differ from the one
        // that first promoted it into a VM.
        for id in dead.iter() {
            finalizers.extend(registry.finalizers.remove(id));
            if let Some(creator) = registry.owners.remove(id)
                && let Some(realm) = registry.realms.get_mut(&creator)
            {
                realm.objects.remove(id);
            }
        }
        finalizers
    }
}
