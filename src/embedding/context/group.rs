// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit Source/JavaScriptCore/API/JSContextRef.{h,cpp}.
// See src/embedding/NOTICE for paths and original terms.

use super::{Values, fresh_id};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

static GROUPS: LazyLock<Mutex<HashMap<usize, OpaqueJSContextGroup>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Private registry state. The C token is a unique ID, never its address.
/// A group can have contexts without an explicit retain, or vice versa.
pub struct OpaqueJSContextGroup {
    references: usize,
    members: usize,
    values: Arc<Mutex<Values>>,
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
        }
    }

    pub(in crate::embedding) fn create() -> Option<usize> {
        let id = fresh_id()?;
        GROUPS.lock().ok()?.insert(id, Self::new(1));
        Some(id)
    }

    pub(super) fn join(id: usize) -> Option<(Membership, Arc<Mutex<Values>>)> {
        let mut groups = GROUPS.lock().ok()?;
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
        GROUPS.lock().is_ok_and(|groups| groups.contains_key(&id))
    }

    pub(in crate::embedding) fn retain(id: usize) -> Option<usize> {
        let mut groups = GROUPS.lock().ok()?;
        let group = groups.get_mut(&id)?;
        group.references = group.references.checked_add(1)?;
        Some(id)
    }

    pub(in crate::embedding) fn release(id: usize) {
        Self::decrement(id, |group| &mut group.references);
    }

    fn decrement(id: usize, counter: fn(&mut Self) -> &mut usize) {
        let Ok(mut groups) = GROUPS.lock() else {
            return;
        };
        let Some(group) = groups.get_mut(&id) else {
            return;
        };
        let count = counter(group);
        let Some(next) = count.checked_sub(1) else {
            return;
        };
        *count = next;
        if group.references == 0 && group.members == 0 {
            let retired = groups.remove(&id);
            // A final release may drop the entire heap. Keep that work
            // outside the registry lock used by unrelated groups.
            drop(groups);
            drop(retired);
        }
    }
}
