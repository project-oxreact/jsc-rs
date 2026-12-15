// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit Source/JavaScriptCore/API/JSCallbackObject.h,
// JSCallbackObjectFunctions.h, JSClassRef.cpp, JSValueRef.cpp and
// JSObjectRef.cpp. See src/embedding/NOTICE.

use super::mutation::{Cost, NULL_CALLBACK, Slot, data, edit, link, payload_units};
use super::{Entry, MAX_OBJECTS, MAX_UNITS, Object, OpaqueJSContext, Value, Values, fresh_id};
use crate::embedding::context::{ValueBits, register_immediate};
use crate::embedding::ffi::{
    ClassHook, ClassSpec, DONT_DELETE, DONT_ENUM, Finalizer, JSObjectCallAsFunctionCallback,
    JSObjectInitializeCallback, READ_ONLY,
};
use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr;
use std::sync::{Arc, LazyLock, Mutex};

#[derive(Clone, Debug)]
pub(in crate::embedding) struct Class {
    id: usize,
    pub(in crate::embedding) automatic_prototype: bool,
    pub(in crate::embedding) spec: Arc<ClassSpec>,
}

impl Class {
    pub(super) fn identity(&self) -> usize {
        self.id
    }
}

// Uncached prototypes by their (Object.prototype, class) cache key.
type Staged = Vec<((usize, usize), usize)>;

// Keep the full lineage, derived first, independently
// of the external handle counts. Flat storage avoids recursive destruction.
pub(in crate::embedding) type ClassChain = Arc<[Class]>;

/// The callback which runs the static function `name`: that of the first of
/// `ancestors` which declares it with one.
pub(in crate::embedding) fn static_callback(
    ancestors: &[Class],
    name: &[u16],
) -> JSObjectCallAsFunctionCallback {
    ancestors
        .iter()
        .flat_map(|class| &class.spec.static_functions)
        .filter(|function| *function.name == *name)
        .find_map(|function| function.callback)
}

struct Retained {
    class: ClassChain,
    references: usize,
}

// Class handles are independent of any one group. The registry owns the
// caller's references. Each instance keeps the class alive independently.
static CLASSES: LazyLock<Mutex<HashMap<usize, Retained>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub(in crate::embedding) fn create(
    automatic_prototype: bool,
    parent: usize,
    spec: ClassSpec,
) -> Option<usize> {
    let mut classes = CLASSES.lock().ok()?;
    let id = fresh_id()?;
    let mut chain = vec![Class {
        id,
        automatic_prototype,
        spec: Arc::new(spec),
    }];
    if parent != 0 {
        let parent = &classes.get(&parent)?.class;
        if parent.len() >= MAX_OBJECTS {
            return None;
        }
        chain.extend_from_slice(parent);
    }
    classes.insert(
        id,
        Retained {
            class: chain.into(),
            references: 1,
        },
    );
    Some(id)
}

/// The chain behind a live class handle.
pub(in crate::embedding) fn chain_of(class: usize) -> Option<ClassChain> {
    Some(CLASSES.lock().ok()?.get(&class)?.class.clone())
}

pub(in crate::embedding) fn retain(id: usize) -> Option<usize> {
    let mut classes = CLASSES.lock().ok()?;
    let entry = classes.get_mut(&id)?;
    entry.references = entry.references.checked_add(1)?;
    Some(id)
}

pub(in crate::embedding) fn release(id: usize) {
    if let Ok(mut classes) = CLASSES.lock()
        && let Some(entry) = classes.get_mut(&id)
    {
        entry.references -= 1;
        if entry.references == 0 {
            classes.remove(&id);
        }
    }
}

// Only callback objects have these slots. Store group tokens, never Arc
// edges to values or extra JSValueProtect roots, even for self references.
#[derive(Clone, Debug)]
pub(super) struct PrivateProperties {
    // Native automatic prototypes have an internal class of their own.
    // They never match an externally created class.
    class: Option<ClassChain>,
    pub(super) entries: HashMap<Arc<[u16]>, usize>,
    // Once scripts see a proxy for an instance, the token of the plain
    // object behind it, and on that token the instance it stands behind.
    pub(super) target: Option<usize>,
    pub(super) instance: Option<usize>,
    // The static functions this object holds, with their class attributes.
    pub(super) functions: Vec<(Arc<[u16]>, u32)>,
}

impl PrivateProperties {
    pub(super) fn class(&self) -> Option<&ClassChain> {
        self.class.as_ref()
    }

    /// The listed static values of this object's class chain.
    pub(super) fn static_names(&self) -> Vec<Arc<[u16]>> {
        self.class
            .iter()
            .flat_map(|chain| chain.iter())
            .flat_map(|class| &class.spec.static_values)
            .filter(|value| value.get.is_some() && value.attributes & DONT_ENUM == 0)
            .map(|value| Arc::from(&*value.name))
            .collect()
    }

    pub(super) fn enumerators(
        &self,
    ) -> impl Iterator<Item = crate::embedding::ffi::Enumerator> + '_ {
        self.class.iter().flat_map(|chain| {
            chain
                .iter()
                .filter_map(|class| class.spec.get_property_names)
        })
    }
}

impl OpaqueJSContext {
    /// The class chain of an instance, derived first. None for other objects,
    /// including the automatic prototypes.
    pub(in crate::embedding) fn class_chain(&self, object: usize) -> Option<ClassChain> {
        let values = self.values.lock().ok()?;
        data(values.get(&object))?.1.private.as_ref()?.class.clone()
    }

    /// A class instance, automatic prototype or C constructor, which converts
    /// as scripts do, through its prototype chain.
    pub(in crate::embedding) fn is_c_object(&self, object: usize) -> bool {
        self.values.lock().is_ok_and(|values| {
            data(values.get(&object))
                .is_some_and(|(_, p)| p.private.is_some() || p.constructor.is_some())
        })
    }

    pub(in crate::embedding) fn context_token(&self) -> usize {
        self.id
    }

    pub(in crate::embedding) fn cached_class_hook(&self, hook: ClassHook) -> Option<usize> {
        let values = self.values.lock().ok()?;
        values
            .class_hooks
            .get(&(self.prototypes.object, hook))
            .copied()
    }

    pub(in crate::embedding) fn cache_class_hook(
        &self,
        hook: ClassHook,
        token: usize,
    ) -> Result<(), super::Failure> {
        let mut values = self.values.lock().map_err(|_| super::Failure::Execution)?;
        values
            .class_hooks
            .insert((self.prototypes.object, hook), token);
        Ok(())
    }

    /// The object behind an instance's proxy.
    pub(super) fn proxy_target(&self, object: usize) -> Option<usize> {
        let values = self.values.lock().ok()?;
        data(values.get(&object))?.1.private.as_ref()?.target
    }

    /// The instance that a proxy trap's target argument stands for.
    pub(in crate::embedding) fn proxied_instance(&self, target: usize) -> usize {
        self.values
            .lock()
            .ok()
            .and_then(|values| data(values.get(&target))?.1.private.as_ref()?.instance)
            .unwrap_or(target)
    }

    /// Record the token of the object behind `instance`'s proxy.
    pub(super) fn publish_proxy_target(
        &self,
        values: &mut Values,
        instance: usize,
    ) -> Option<usize> {
        let target = fresh_id()?;
        self.register_objects([target])?;
        self.publish_class_object(values, target, None, None);
        edit(values, target)?.private.as_mut()?.instance = Some(instance);
        edit(values, instance)?.private.as_mut()?.target = Some(target);
        Some(target)
    }

    /// Publish the object that a global class's callbacks receive. It shares
    /// its private data with the global object, which has no class yet.
    pub(super) fn make_global_instance(&self, global: usize, chain: &ClassChain) -> Option<usize> {
        let mut values = self.values.lock().ok()?;
        let instance = fresh_id()?;
        self.register_private(&[(instance, ptr::null_mut())])?;
        self.publish_class_object(&mut values, instance, Some(chain.clone()), None);
        self.share_private(global, instance)?;
        Some(instance)
    }

    /// Make the global token an instance of the class in front of `instance`.
    pub(super) fn adopt_class(
        &self,
        global: usize,
        chain: &ClassChain,
        instance: usize,
    ) -> Option<()> {
        let mut values = self.values.lock().ok()?;
        edit(&mut values, global)?.private = Some(Box::new(PrivateProperties {
            class: Some(chain.clone()),
            entries: HashMap::new(),
            target: Some(instance),
            instance: None,
            functions: Vec::new(),
        }));
        Some(())
    }

    /// Where an object keeps its private properties: a global object with a
    /// class keeps them on its instance.
    fn private_owner(values: &Values, owner: usize) -> usize {
        data(values.get(&owner))
            .filter(|(_, props)| props.global)
            .and_then(|(_, props)| props.private.as_ref()?.target)
            .unwrap_or(owner)
    }

    /// Whether `receiver` is `object` itself, or the global object whose
    /// class instance `object` is.
    pub(in crate::embedding) fn stands_for(&self, receiver: usize, object: usize) -> bool {
        receiver == object
            || self
                .values
                .lock()
                .is_ok_and(|values| Self::private_owner(&values, receiver) == object)
    }

    /// Give a new object the static functions of the first class in
    /// `ancestors` as properties.
    fn define_static_functions(&self, owner: usize, ancestors: &[Class]) -> Option<()> {
        for function in &ancestors.first()?.spec.static_functions {
            // A declaration without a callback leaves the name to a parent's
            // function, if one has a callback.
            let callback = static_callback(ancestors, &function.name);
            let token = match callback {
                Some(_) => Some(self.make_function(Some(&function.name), callback).ok()?),
                None => None,
            };
            let mut values = self.values.lock().ok()?;
            let token = match token {
                Some(token) => token,
                None => register_immediate(&mut values, ValueBits::UNDEFINED).ok()?,
            };
            // The engine applies the other attributes as the reference does,
            // once the object is live.
            let slot = Slot::from_flags(token, function.attributes & DONT_ENUM).ok()?;
            let props = edit(&mut values, owner)?;
            if props.lookup.contains_key(&*function.name) {
                continue;
            }
            props.units += function.name.len();
            props.add(&function.name, slot);
            let mut flags = function.attributes & (READ_ONLY | DONT_ENUM | DONT_DELETE);
            if callback.is_none() {
                flags |= NULL_CALLBACK;
            }
            props
                .private
                .as_mut()?
                .functions
                .push((Arc::from(&*function.name), flags));
            link(&mut values, owner, token, true);
        }
        Some(())
    }

    /// Run the finalize callbacks of `chain` when `object` is retired.
    pub(in crate::embedding) fn register_class_finalizer(&self, object: usize, chain: &ClassChain) {
        let finalize = chain.iter().filter_map(|c| c.spec.finalize).collect();
        self.register_finalizer(Finalizer::new(object, finalize));
    }

    pub(in crate::embedding) fn is_object_of_class(&self, object: usize, class: usize) -> bool {
        let Ok(values) = self.values.lock() else {
            return false;
        };
        // Only the receiver's retained class chain matters. JavaScript can
        // replace the prototype without changing this identity.
        data(values.get(&object))
            .and_then(|(_, props)| props.private.as_ref()?.class.as_ref())
            .is_some_and(|chain| chain.iter().any(|entry| entry.id == class))
    }

    pub(in crate::embedding) fn make_class_object(
        &self,
        class: usize,
        initial: *mut c_void,
    ) -> Option<usize> {
        let chain = CLASSES.lock().ok()?.get(&class)?.class.clone();
        let mut values = self.values.lock().ok()?;
        let id = fresh_id()?;
        let mut slots = vec![(id, initial)];
        let (mut parent, pending) = self.stage_prototypes(&values, &chain, &mut slots)?;
        if slots.len() > MAX_OBJECTS {
            return None;
        }
        if let Some(cached) = parent {
            Cost {
                objects: slots.len(),
                ..Cost::default()
            }
            .check(&values, vec![cached], None)
            .ok()?;
        }
        self.register_private(&slots)?;
        let mut created = Vec::new();
        for (key, prototype) in pending.into_iter().rev() {
            values.class_prototypes.insert(key, prototype);
            self.publish_class_object(&mut values, prototype, None, parent);
            parent = Some(prototype);
            created.push((prototype, key.1));
        }
        let finalize: Vec<_> = chain.iter().filter_map(|c| c.spec.finalize).collect();
        self.publish_class_object(&mut values, id, Some(chain.clone()), parent);
        if crate::embedding::ffi::hooked(&chain) {
            self.publish_proxy_target(&mut values, id)?;
        }
        drop(values);
        self.register_finalizer(Finalizer::new(id, finalize));
        self.define_prototype_functions(&chain, &created)?;
        for (index, class) in chain.iter().enumerate() {
            if !class.automatic_prototype {
                self.define_static_functions(id, &chain[index..])?;
            }
        }
        Some(id)
    }

    fn define_prototype_functions(
        &self,
        chain: &[Class],
        created: &[(usize, usize)],
    ) -> Option<()> {
        for &(prototype, id) in created {
            let index = chain.iter().position(|class| class.id == id)?;
            self.define_static_functions(prototype, &chain[index..=index])?;
        }
        Some(())
    }

    /// The `initialize` callbacks of an instance, base class first.
    pub(in crate::embedding) fn initializers(
        &self,
        object: usize,
    ) -> Vec<JSObjectInitializeCallback> {
        let Ok(values) = self.values.lock() else {
            return Vec::new();
        };
        data(values.get(&object))
            .and_then(|(_, props)| props.private.as_ref()?.class.as_ref())
            .map_or_else(Vec::new, |chain| {
                chain
                    .iter()
                    .rev()
                    .filter_map(|c| c.spec.initialize)
                    .collect()
            })
    }

    // Stage uncached prototypes before publishing anything. A class
    // without an automatic prototype ends prototype construction only,
    // leaving the full class chain available for identity queries.
    fn stage_prototypes(
        &self,
        values: &Values,
        chain: &[Class],
        slots: &mut Vec<(usize, *mut c_void)>,
    ) -> Option<(Option<usize>, Staged)> {
        let mut pending = Vec::new();
        for entry in chain.iter().take_while(|c| c.automatic_prototype) {
            let key = (self.prototypes.object, entry.id);
            if let Some(&cached) = values.class_prototypes.get(&key) {
                return Some((Some(cached), pending));
            }
            let prototype = fresh_id()?;
            pending.push((key, prototype));
            // Native JSC stores a per-global class context pointer here.
            // Represent it by a distinct opaque token, never a Rust address.
            slots.push((prototype, ptr::without_provenance_mut(fresh_id()?)));
        }
        Some((None, pending))
    }

    /// The prototype shared by this context's instances of `class`, creating
    /// it on first use. The inner value is empty for a class without one.
    pub(super) fn class_prototype(&self, class: usize) -> Option<Option<usize>> {
        let chain = CLASSES.lock().ok()?.get(&class)?.class.clone();
        let mut values = self.values.lock().ok()?;
        let mut slots = Vec::new();
        let (mut parent, pending) = self.stage_prototypes(&values, &chain, &mut slots)?;
        if slots.len() > MAX_OBJECTS {
            return None;
        }
        if !slots.is_empty() {
            if let Some(cached) = parent {
                Cost {
                    objects: slots.len(),
                    ..Cost::default()
                }
                .check(&values, vec![cached], None)
                .ok()?;
            }
            self.register_private(&slots)?;
            let mut created = Vec::new();
            for (key, prototype) in pending.into_iter().rev() {
                values.class_prototypes.insert(key, prototype);
                self.publish_class_object(&mut values, prototype, None, parent);
                parent = Some(prototype);
                created.push((prototype, key.1));
            }
            drop(values);
            self.define_prototype_functions(&chain, &created)?;
        }
        Some(parent)
    }

    fn publish_class_object(
        &self,
        values: &mut Values,
        id: usize,
        class: Option<ClassChain>,
        parent: Option<usize>,
    ) {
        let mut properties = self.prototypes.properties(false);
        if let Some(parent) = parent {
            properties.prototype = Some(parent);
        }
        properties.private = Some(Box::new(PrivateProperties {
            class,
            entries: HashMap::new(),
            target: None,
            instance: None,
            functions: Vec::new(),
        }));
        let object = Object::Data {
            id,
            array: false,
            properties: Box::new(properties),
        };
        values.insert(
            id,
            Entry {
                value: Value::Object(Arc::new(object)),
                protections: 0,
            },
        );
        if let Some(parent) = parent {
            link(values, id, parent, true);
        }
    }

    pub(in crate::embedding) fn private_property(
        &self,
        owner: usize,
        key: &[u16],
    ) -> Option<usize> {
        let values = self.values.lock().ok()?;
        let owner = Self::private_owner(&values, owner);
        let (_, props) = data(values.get(&owner))?;
        props.private.as_ref()?.entries.get(key).copied()
    }

    // C NULL sets an empty JSValue, observably identical to deletion.
    // JavaScript null and undefined have distinct, nonzero group tokens.
    pub(in crate::embedding) fn set_private_property(
        &self,
        owner: usize,
        key: &[u16],
        input: usize,
    ) -> Option<()> {
        let mut values = self.values.lock().ok()?;
        let owner = Self::private_owner(&values, owner);
        let (_, props) = data(values.get(&owner))?;
        let entries = &props.private.as_ref()?.entries;
        let old = entries.get(key).copied();
        if old.unwrap_or(0) == input {
            return Some(());
        }

        // Validate both endpoints and the projected graph before editing
        // any slot, accounting, or edge. No prototype or public setter runs.
        let old_units = payload_units(old.and_then(|id| values.get(&id)).map(|e| &e.value));
        if input == 0 {
            let props = edit(&mut values, owner)?;
            props.private.as_mut()?.entries.remove(key)?;
            props.units -= key.len() + old_units;
        } else {
            let value = &values.get(&input)?.value;
            if key.len() > MAX_UNITS {
                return None;
            }
            let units = payload_units(Some(value)) + if old.is_none() { key.len() } else { 0 };
            Cost {
                properties: usize::from(old.is_none()),
                units,
                ..Cost::default()
            }
            .check(&values, vec![owner, input], old.map(|id| (owner, id)))
            .ok()?;
            let props = edit(&mut values, owner)?;
            let entries = &mut props.private.as_mut()?.entries;
            if let Some(slot) = entries.get_mut(key) {
                *slot = input;
            } else {
                entries.insert(Arc::from(key), input);
            }
            props.units = props.units - old_units + units;
            link(&mut values, owner, input, true);
        }
        if let Some(previous) = old {
            link(&mut values, owner, previous, false);
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::embedding::{JSObjectGetPrivate, JSObjectSetPrivate, OpaqueJSContextGroup};

    #[test]
    fn retained_class_identity_is_independent_of_prototypes_and_handles() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let base = create(true, 0, ClassSpec::default()).unwrap();
        let parent = create(false, base, ClassSpec::default()).unwrap();
        let child = create(true, parent, ClassSpec::default()).unwrap();
        release(base);
        release(parent);
        assert!(create(true, parent, ClassSpec::default()).is_none());
        let obj = ctx.make_class_object(child, ptr::null_mut()).unwrap();
        let proto = ctx.prototype(obj).unwrap();
        // NoAutomaticPrototype on the middle class cuts off the JS
        // prototype chain, while class membership still reaches the base.
        assert_eq!(ctx.prototype(proto), Some(ctx.prototypes.object));
        release(child);
        ctx.set_prototype(obj, 0).unwrap();
        for cls in [base, parent, child] {
            assert!(ctx.is_object_of_class(obj, cls));
            assert!(!ctx.is_object_of_class(proto, cls));
        }
        assert!(!ctx.is_object_of_class(obj, obj));
        assert!(ctx.make_class_object(child, ptr::null_mut()).is_none());
        OpaqueJSContext::release(id);
    }

    #[test]
    fn final_release_retires_data_even_with_a_live_heap_snapshot() {
        let group = OpaqueJSContextGroup::create().unwrap();
        let id = OpaqueJSContext::create_in_group(group).unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let class = create(true, 0, ClassSpec::default()).unwrap();
        let mut bytes = [0u8; 3];
        let initial = ptr::from_mut(&mut bytes[1]).cast();
        let obj = ctx.make_class_object(class, initial).unwrap();
        let proto = ctx.prototype(obj).unwrap();
        let internal = OpaqueJSContextGroup::get_private(proto).unwrap();
        assert!(!internal.is_null() && internal != initial);
        OpaqueJSContext::release(id);
        assert_eq!(OpaqueJSContextGroup::get_private(obj), Some(initial));
        OpaqueJSContextGroup::release(group);
        // ctx still keeps the heap allocated. Neither the old entries nor
        // an attempted late publication may expose a pointer through it.
        assert!(ctx.decode(obj).is_some());
        assert!(ctx.make_class_object(class, initial).is_none());
        let replacement = OpaqueJSContext::create().unwrap();
        let other = OpaqueJSContext::lookup(replacement).unwrap();
        let next = other.make_class_object(class, ptr::null_mut()).unwrap();
        for token in [obj, proto, id, group, class, 0] {
            let handle = ptr::without_provenance_mut(token);
            assert!(JSObjectGetPrivate(handle).is_null());
            assert!(!JSObjectSetPrivate(handle, initial));
        }
        assert_eq!(
            OpaqueJSContextGroup::get_private(next),
            Some(ptr::null_mut())
        );
        OpaqueJSContext::release(replacement);
        release(class);
    }

    #[test]
    fn concurrent_slots_and_group_retirement_are_serialized() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let class = create(false, 0, ClassSpec::default()).unwrap();
        let obj = ctx.make_class_object(class, ptr::null_mut()).unwrap();
        let bytes = [1u8, 2];
        let barrier = std::sync::Barrier::new(3);
        std::thread::scope(|scope| {
            for byte in &bytes {
                scope.spawn(|| {
                    let object = ptr::without_provenance_mut(obj);
                    let data = ptr::from_ref(byte).cast_mut().cast();
                    barrier.wait();
                    for _ in 0..32 {
                        assert!(JSObjectSetPrivate(object, data));
                        let current = JSObjectGetPrivate(object);
                        assert!(
                            bytes
                                .iter()
                                .any(|b| ptr::from_ref(b).cast_mut().cast() == current)
                        );
                        assert!(ctx.is_object_of_class(obj, class));
                    }
                });
            }
            barrier.wait();
        });
        // Either side can win this race. Once release finishes, even
        // an in-flight writer cannot restore the entry.
        std::thread::scope(|scope| {
            for byte in &bytes {
                scope.spawn(|| {
                    let object = ptr::without_provenance_mut(obj);
                    let data = ptr::from_ref(byte).cast_mut().cast();
                    barrier.wait();
                    let _ = JSObjectSetPrivate(object, data);
                });
            }
            barrier.wait();
            OpaqueJSContext::release(id);
        });
        let object = ptr::without_provenance_mut(obj);
        assert!(JSObjectGetPrivate(object).is_null());
        assert!(!JSObjectSetPrivate(object, ptr::null_mut()));
        release(class);
    }

    #[test]
    fn private_cycles_follow_group_lifetime_without_protection_counts() {
        let class = create(true, 0, ClassSpec::default()).unwrap();
        let weak_class = Arc::downgrade(&CLASSES.lock().unwrap()[&class].class);
        let group = OpaqueJSContextGroup::create().unwrap();
        let first = OpaqueJSContext::create_in_group(group).unwrap();
        let ctx = OpaqueJSContext::lookup(first).unwrap();
        let a = ctx.make_class_object(class, ptr::null_mut()).unwrap();
        let b = ctx.make_class_object(class, ptr::null_mut()).unwrap();
        release(class);
        assert!(retain(class).is_none());
        assert!(ctx.make_class_object(class, ptr::null_mut()).is_none());
        ctx.set_private_property(a, &[0], b).unwrap();
        ctx.set_private_property(b, &[0], a).unwrap();
        let weak_heap = Arc::downgrade(&ctx.values);
        drop(ctx);
        OpaqueJSContext::release(first);

        let next = OpaqueJSContext::create_in_group(group).unwrap();
        let peer = OpaqueJSContext::lookup(next).unwrap();
        assert_eq!(peer.private_property(a, &[0]), Some(b));
        assert_eq!(peer.private_property(b, &[0]), Some(a));
        let weak_owner = {
            let heap = peer.values.lock().unwrap();
            assert_eq!(heap[&a].protections, 0);
            assert_eq!(heap[&b].protections, 0);
            let Value::Object(owner) = &heap[&a].value else {
                unreachable!()
            };
            Arc::downgrade(owner)
        };
        OpaqueJSContextGroup::release(group);
        assert!(weak_class.upgrade().is_some());
        drop(peer);
        OpaqueJSContext::release(next);
        assert!(weak_heap.upgrade().is_none());
        assert!(weak_owner.upgrade().is_none());
        assert!(weak_class.upgrade().is_none());
    }

    #[test]
    fn rejected_writes_preserve_links_and_private_payload_budget() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let class = create(false, 0, ClassSpec::default()).unwrap();
        let owner = ctx.make_class_object(class, ptr::null_mut()).unwrap();
        release(class);
        let child = ctx.make_object(None).unwrap();
        let text = ctx
            .allocate(Value::String(vec![0; MAX_UNITS / 32 - 1].into()))
            .unwrap();
        // Reuse one allocation to leave exactly one key and payload free.
        for i in 0..31 {
            ctx.set_private_property(owner, &[i], text).unwrap();
        }
        ctx.set_private_property(owner, &[31], child).unwrap();
        ctx.set_property(owner, &[31], child, 0).unwrap();
        assert!(ctx.set_private_property(owner, &[31], text).is_none());
        assert_eq!(ctx.private_property(owner, &[31]), Some(child));
        assert!(ctx.set_property(child, &[0], text, 0).is_err());
        ctx.delete_property(owner, &[31]).unwrap();
        // The private edge still connects the two objects.
        assert!(ctx.set_property(child, &[0], text, 0).is_err());
        ctx.set_private_property(owner, &[31], text).unwrap();
        ctx.set_property(child, &[0], text, 0).unwrap();
        assert!(ctx.set_private_property(owner, &[31], child).is_none());
        assert_eq!(ctx.private_property(owner, &[31]), Some(text));
        ctx.set_private_property(owner, &[31], 0).unwrap();
        ctx.set_property(owner, &[31], text, 0).unwrap();
        let heap = ctx.values.lock().unwrap();
        let (_, props) = data(heap.get(&owner)).unwrap();
        assert_eq!(props.units, MAX_UNITS);
        assert!(props.links.is_empty());
        drop(heap);
        OpaqueJSContext::release(id);
    }

    #[test]
    fn unsupported_receivers_and_foreign_tokens_do_not_publish_or_edit() {
        let id = OpaqueJSContext::create().unwrap();
        let other = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let foreign = OpaqueJSContext::lookup(other).unwrap();
        let class = create(true, 0, ClassSpec::default()).unwrap();
        let a = ctx.make_class_object(class, ptr::null_mut()).unwrap();
        let b = foreign.make_class_object(class, ptr::null_mut()).unwrap();
        release(class);
        let plain = ctx.make_object(None).unwrap();
        let before = ctx.values.lock().unwrap().len();
        let Value::Object(original) = ctx.decode(a).unwrap() else {
            unreachable!()
        };
        for invalid in [0, plain, b, class, ctx.prototypes.object] {
            assert!(ctx.set_private_property(invalid, &[1], a).is_none());
            assert!(ctx.set_private_property(invalid, &[1], 0).is_none());
            assert!(ctx.private_property(invalid, &[1]).is_none());
        }
        assert!(ctx.set_private_property(a, &[1], b).is_none());
        assert!(ctx.set_private_property(a, &[1], class).is_none());
        assert!(ctx.set_private_property(a, &[1], 0).is_some());
        let Value::Object(current) = ctx.decode(a).unwrap() else {
            unreachable!()
        };
        assert!(Arc::ptr_eq(&original, &current));
        assert_eq!(ctx.values.lock().unwrap().len(), before);
        OpaqueJSContext::release(other);
        OpaqueJSContext::release(id);
    }
}
