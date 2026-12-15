// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit Source/JavaScriptCore/API/JSBase.h, JSObjectRef.h
// and JSObjectRef.cpp. See src/embedding/NOTICE for the original terms.

use super::{JSContextRef, JSObjectRef, JSStringRef, OpaqueJSContext, values::copy_units};
use crate::api_string::OpaqueJSString;
use crate::embedding::context::{PropertyNames, fresh_id};
use std::collections::HashMap;
use std::ptr;
use std::sync::{Arc, LazyLock, Mutex};

pub type JSPropertyNameAccumulatorRef = *mut std::ffi::c_void;
pub type Enumerator = unsafe extern "C" fn(JSContextRef, JSObjectRef, JSPropertyNameAccumulatorRef);
pub type JSObjectGetPropertyNamesCallback = Option<Enumerator>;

type ExtraNames = HashMap<usize, Vec<Arc<[u16]>>>;

#[derive(Default)]
struct Accumulator {
    names: Vec<Arc<[u16]>>,
    seen: std::collections::HashSet<Arc<[u16]>>,
    units: usize,
    failed: bool,
}

thread_local! {
    // A nested JSObjectCopyPropertyNames must not overwrite the outer callback's state.
    static ACTIVE: std::cell::RefCell<HashMap<usize, Accumulator>> = std::cell::RefCell::default();
}

/// Add a copied UTF-16 key once, retaining the order of first occurrence.
///
/// # Safety
/// The caller must keep the non-null string and its character storage
/// immutable and live for this call. Use the accumulator only during its
/// callback, on the calling thread.
// SAFETY: Unique pinned JSObjectRef.h export.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSPropertyNameAccumulatorAddName(
    accumulator: JSPropertyNameAccumulatorRef,
    name: JSStringRef,
) {
    use crate::embedding::context::{MAX_PROPERTIES, MAX_UNITS};
    ACTIVE.with_borrow_mut(|active| {
        let Some(target) = active.get_mut(&accumulator.addr()) else {
            return;
        };
        // SAFETY: The caller supplies a valid JSStringRef for this borrow.
        let Some(key) = (unsafe { name.as_ref() }).and_then(|s| s.nullable_units()) else {
            return;
        };
        if target.failed || target.seen.contains(key) {
            return;
        }
        if target.seen.len() >= MAX_PROPERTIES || key.len() > MAX_UNITS - target.units {
            target.failed = true;
            return;
        }
        let copy: Arc<[u16]> = Arc::from(key);
        target.units += copy.len();
        target.seen.insert(copy.clone());
        target.names.push(copy);
    })
}

pub(in crate::embedding) fn enumerate(
    ctx: usize,
    callbacks: Vec<(usize, Enumerator)>,
) -> Option<ExtraNames> {
    let mut result = ExtraNames::new();
    if callbacks.is_empty() {
        return Some(result);
    }
    let token = fresh_id()?;
    ACTIVE.with_borrow_mut(|active| {
        if active.len() >= 64 {
            return None;
        }
        active.insert(token, Accumulator::default());
        Some(())
    })?;
    for (object, callback) in callbacks {
        // SAFETY: JSClassCreate requires callbacks to remain callable throughout
        // all instances' lifetimes. No group lock or TLS borrow spans the call.
        unsafe {
            callback(
                ptr::without_provenance(ctx),
                ptr::without_provenance_mut(object),
                ptr::without_provenance_mut(token),
            )
        };
        let failed = ACTIVE.with_borrow_mut(|active| {
            let acc = active.get_mut(&token).expect("active enumeration");
            result.entry(object).or_default().append(&mut acc.names);
            acc.failed
        });
        if failed {
            break;
        }
    }
    let finished = ACTIVE.with_borrow_mut(|active| active.remove(&token))?;
    (!finished.failed).then_some(result)
}

pub type JSPropertyNameArrayRef = *mut OpaqueJSPropertyNameArray;

/// The C handle is a unique token, independent of the source context.
pub struct OpaqueJSPropertyNameArray {
    references: usize,
    names: PropertyNames,
    strings: HashMap<usize, Arc<OpaqueJSString>>,
}

static ARRAYS: LazyLock<Mutex<HashMap<usize, OpaqueJSPropertyNameArray>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

impl OpaqueJSPropertyNameArray {
    fn create(names: PropertyNames) -> Option<usize> {
        let id = fresh_id()?;
        ARRAYS.lock().ok()?.insert(
            id,
            Self {
                references: 1,
                names,
                strings: HashMap::new(),
            },
        );
        Some(id)
    }

    fn name(&mut self, index: usize) -> Option<JSStringRef> {
        use std::collections::hash_map::Entry;
        let string = match self.strings.entry(index) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                let units = self.names.get(index)?;
                let raw = copy_units(&units);
                // SAFETY: copy_units returns the one owned Arc::into_raw
                // reference created by this library's JSStringCreateWithCharacters.
                // Transfer it exactly once to the cache for automatic release.
                entry.insert(unsafe { Arc::from_raw(raw) })
            }
        };
        // A borrowed handle keeps the same address across cache growth.
        Some(Arc::as_ptr(string).cast_mut())
    }
}

/// Copy enumerable string keys in order from the receiver through its prototypes.
/// The caller owns one array reference, including for an empty result.
/// Invalid or foreign context and object tokens return null.
// SAFETY: This is the unique JSObjectRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub extern "C" fn JSObjectCopyPropertyNames(
    ctx: JSContextRef,
    object: JSObjectRef,
) -> JSPropertyNameArrayRef {
    let id = OpaqueJSContext::lookup(ctx.addr())
        .and_then(|ctx| ctx.property_names(object.addr()))
        .and_then(OpaqueJSPropertyNameArray::create);
    ptr::without_provenance_mut(id.unwrap_or_default())
}

/// Acquire an additional reference to the same array, or null on failure.
// SAFETY: This is the unique JSObjectRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub extern "C" fn JSPropertyNameArrayRetain(
    array: JSPropertyNameArrayRef,
) -> JSPropertyNameArrayRef {
    if let Ok(mut arrays) = ARRAYS.lock()
        && let Some(entry) = arrays.get_mut(&array.addr())
        && let Some(next) = entry.references.checked_add(1)
    {
        entry.references = next;
        return array;
    }
    ptr::null_mut()
}

/// Release one owned array reference.
///
/// # Safety
/// A live handle must represent one reference owned by the caller. Stop
/// using borrowed names before final release, or retain them independently.
// SAFETY: This is the unique JSObjectRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSPropertyNameArrayRelease(array: JSPropertyNameArrayRef) {
    let Ok(mut arrays) = ARRAYS.lock() else {
        return;
    };
    if let Some(entry) = arrays.get_mut(&array.addr()) {
        entry.references -= 1;
        if entry.references == 0 {
            let retired = arrays.remove(&array.addr());
            drop(arrays);
            drop(retired);
        }
    }
}

/// Return the number of names, or zero for an unknown handle.
// SAFETY: This is the unique JSObjectRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub extern "C" fn JSPropertyNameArrayGetCount(array: JSPropertyNameArrayRef) -> usize {
    ARRAYS
        .lock()
        .ok()
        .and_then(|arrays| arrays.get(&array.addr()).map(|a| a.names.len()))
        .unwrap_or(0)
}

/// Borrow a name until the array's final release. Keep an array reference
/// alive while using the result, including during JSStringRetain. Unknown
/// handles and out-of-range indices return null.
// SAFETY: This is the unique JSObjectRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub extern "C" fn JSPropertyNameArrayGetNameAtIndex(
    array: JSPropertyNameArrayRef,
    index: usize,
) -> JSStringRef {
    ARRAYS
        .lock()
        .ok()
        .and_then(|mut arrays| arrays.get_mut(&array.addr())?.name(index))
        .unwrap_or(ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api_string::{JSStringRelease, JSStringRetain};
    use crate::embedding::Value;

    #[test]
    fn array_and_retained_string_have_independent_lifetimes() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let weak_context = Arc::downgrade(&ctx);
        let source = r#"{"a":1,"b":2}"#.encode_utf16().collect::<Vec<_>>();
        let object = ctx.parse_json(&source).unwrap();
        let names = JSObjectCopyPropertyNames(
            ptr::without_provenance(id),
            ptr::without_provenance_mut(object),
        );
        assert!(!names.is_null());
        let held = JSPropertyNameArrayRetain(names);
        assert_eq!(held, names);
        // SAFETY: Consume the create reference, leaving the retain intact.
        unsafe { JSPropertyNameArrayRelease(names) };
        drop(ctx);
        OpaqueJSContext::release(id);
        assert!(weak_context.upgrade().is_none());

        let a = JSPropertyNameArrayGetNameAtIndex(held, 0);
        let b = JSPropertyNameArrayGetNameAtIndex(held, 1);
        assert!(!a.is_null() && !b.is_null());
        let (weak_a, weak_b) = {
            let arrays = ARRAYS.lock().unwrap();
            let strings = &arrays[&held.addr()].strings;
            (Arc::downgrade(&strings[&0]), Arc::downgrade(&strings[&1]))
        };
        // SAFETY: The array owns the borrowed string throughout the retain.
        let owned = unsafe { JSStringRetain(a) };
        // SAFETY: Consume the remaining reference. No further borrows are used.
        unsafe { JSPropertyNameArrayRelease(held) };
        assert!(weak_b.upgrade().is_none());
        assert_eq!(weak_a.upgrade().unwrap().units(), &[u16::from(b'a')]);
        // SAFETY: Transfer the independently retained reference back once.
        unsafe { JSStringRelease(owned) };
        assert!(weak_a.upgrade().is_none());
        assert!(JSPropertyNameArrayRetain(held).is_null());
        assert!(JSPropertyNameArrayGetNameAtIndex(held, 0).is_null());
    }

    #[test]
    fn boxed_indices_are_lazy_and_shared_across_threads() {
        // The largest string the engine wraps: longer ones fail as in a script.
        const UNITS: usize = 1 << 14;
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let string = ctx
            .allocate(Value::String(vec![0xd800; UNITS].into()))
            .unwrap();
        let object = ctx.to_object(string).unwrap();
        let names = JSObjectCopyPropertyNames(
            ptr::without_provenance(id),
            ptr::without_provenance_mut(object),
        );
        assert_eq!(JSPropertyNameArrayGetCount(names), UNITS);
        assert!(JSPropertyNameArrayGetNameAtIndex(names, usize::MAX).is_null());
        let token = names.addr();
        drop(ctx);
        OpaqueJSContext::release(id);

        let workers: Vec<_> = (0..4)
            .map(|_| {
                std::thread::spawn(move || {
                    let array = JSPropertyNameArrayRetain(ptr::without_provenance_mut(token));
                    assert_eq!(array.addr(), token);
                    let name = JSPropertyNameArrayGetNameAtIndex(array, UNITS - 1);
                    // SAFETY: Each thread releases its own retain. The creating
                    // thread holds the array alive until all the workers join.
                    unsafe { JSPropertyNameArrayRelease(array) };
                    name.addr()
                })
            })
            .collect();
        let last = JSPropertyNameArrayGetNameAtIndex(names, UNITS - 1);
        for worker in workers {
            assert_eq!(worker.join().unwrap(), last.addr());
        }
        {
            let arrays = ARRAYS.lock().unwrap();
            let strings = &arrays[&token].strings;
            assert_eq!(strings.len(), 1);
            let last: Vec<u16> = (UNITS - 1).to_string().encode_utf16().collect();
            assert_eq!(strings[&(UNITS - 1)].units(), last.as_slice());
        }
        // SAFETY: No borrowed name is used after the last release.
        unsafe { JSPropertyNameArrayRelease(names) };
    }
}
