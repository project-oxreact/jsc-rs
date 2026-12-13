// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit Source/JavaScriptCore/API/JSContextRef.{h,cpp}.
// See src/embedding/NOTICE for paths and original terms.

use super::{Values, fresh_id};
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::AtomicPtr;
use std::sync::{Arc, LazyLock, Mutex};

#[derive(Default)]
struct Registry {
    groups: HashMap<usize, OpaqueJSContextGroup>,
    // JSObjectGetPrivate and JSObjectSetPrivate have no context argument.
    // Index only callback objects by their globally unique, never reused IDs.
    // AtomicPtr is a thread-safe pointer container that preserves provenance.
    // The registry lock serializes access and retirement, including null slots.
    // Never dereference a pointer, convert it to an integer, or free its target.
    private: HashMap<usize, AtomicPtr<c_void>>,
}

static REGISTRY: LazyLock<Mutex<Registry>> = LazyLock::new(Mutex::default);

/// Private registry state. The C token is a unique ID, never its address.
/// A group can have contexts without an explicit retain, or vice versa.
pub struct OpaqueJSContextGroup {
    references: usize,
    members: usize,
    values: Arc<Mutex<Values>>,
    private_objects: Vec<usize>,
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
            private_objects: Vec::new(),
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

    // Called once for fresh IDs after all graph checks. Creation holds the
    // heap lock here, so no code holding REGISTRY may acquire a heap lock.
    // An in-flight context can outlive its membership. Recheck the group
    // under the same lock as final release before publishing any pointer.
    pub(super) fn register_private(id: usize, slots: &[(usize, *mut c_void)]) -> Option<()> {
        let mut registry = REGISTRY.lock().ok()?;
        let Registry { groups, private } = &mut *registry;
        let group = groups.get_mut(&id)?;
        for &(object, data) in slots {
            group.private_objects.push(object);
            private.insert(object, AtomicPtr::new(data));
        }
        Some(())
    }

    pub(in crate::embedding) fn get_private(object: usize) -> Option<*mut c_void> {
        let mut registry = REGISTRY.lock().ok()?;
        Some(*registry.private.get_mut(&object)?.get_mut())
    }

    pub(in crate::embedding) fn set_private(object: usize, data: *mut c_void) -> Option<()> {
        let mut registry = REGISTRY.lock().ok()?;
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
            for object in &retired.private_objects {
                registry.private.remove(object);
            }
            // A final release may drop the entire heap. Keep that work
            // outside the registry lock used by unrelated groups.
            drop(registry);
            drop(retired);
        }
    }
}
