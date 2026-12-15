// SPDX-License-Identifier: BSD-3-Clause
//! Function objects whose behavior belongs to the embedder. The realm only
//! records which embedder function a cell stands for; the interpreter stops
//! at a call and the embedder supplies the answer. Nothing here runs host
//! code, so no borrow of the realm is held while the embedder works.

use super::accessor::NULL_CALLBACK;
use super::*;
use crate::buffers::host::ViewLayout;
use crate::objects::ClassFunction;
use crate::objects::Slots;
use crate::property::Descriptor;

impl Realm {
    /// A callable with `Function.prototype`, an own `length` and `name`, and
    /// no other property. `constructor` allows `new` and
    /// `Reflect.construct`; the embedder then makes the instance.
    #[allow(dead_code)] // Called by the persistent session.
    pub(crate) fn embedded_function(
        self: &Rc<Self>,
        id: u32,
        name: &[u16],
        length: f64,
        constructor: bool,
    ) -> Result<R, Error> {
        self.collect()?;
        let parent = self.prototypes()?.function_prototype;
        let function = self.vm_function(parent).map_err(|_| Error::Heap)?;
        // Root the cell before anything else can allocate or collect.
        let rooted = self.load(function)?;
        let label = self.store_with(R::String(name.into()), false)?;
        for (key, value) in [("length", Value::number(length)), ("name", label)] {
            self.space
                .define_own_property(
                    function,
                    &key.into(),
                    &Descriptor::data(Some(value), Some(false), Some(false), Some(true)),
                )
                .map_err(|_| Error::Heap)?;
        }
        // Function.prototype.toString prints the name the function was made
        // with.
        self.native_names
            .borrow_mut()
            .insert(function, StoredString::Flat(name.into()));
        self.host_constructors.borrow_mut().insert(
            function,
            HostConstructor::Embedded {
                id,
                constructor,
                callable: true,
            },
        );
        #[cfg(feature = "baseline-jit")]
        if let R::Object(obj) = &rooted {
            *self.last_embedded.borrow_mut() = Rc::downgrade(&obj.0);
        }
        Ok(rooted)
    }
}

impl Realm {
    /// Define a writable, configurable, non-enumerable data property of the
    /// global object, as the builtins are defined.
    pub(crate) fn define_global_builtin(
        self: &Rc<Self>,
        name: &[u16],
        value: &R,
    ) -> Result<(), Error> {
        self.collect()?;
        let global = self.prototypes()?.global;
        let value = self.store_with(value.clone(), true)?;
        let key = crate::property::PropertyKey::string(name);
        self.space
            .define_own_property(
                global,
                &key,
                &Descriptor::data(Some(value), Some(true), Some(false), Some(true)),
            )
            .map_err(|_| Error::Heap)
    }

    /// Define an enumerable, writable and configurable data property of the
    /// global object, as an embedder does with a plain property write.
    pub(crate) fn define_global_property(
        self: &Rc<Self>,
        name: &[u16],
        value: &R,
    ) -> Result<(), Error> {
        self.collect()?;
        let global = self.prototypes()?.global;
        let value = self.store_with(value.clone(), true)?;
        let key = crate::property::PropertyKey::string(name);
        self.space
            .define_own_property(
                global,
                &key,
                &Descriptor::data(Some(value), Some(true), Some(true), Some(true)),
            )
            .map_err(|_| Error::Heap)
    }
}

impl ObjectRef {
    /// The embedder function this object stands for.
    #[allow(dead_code)] // Used by the embedding layer.
    pub(crate) fn embedded_id(&self) -> Option<u32> {
        match self.host_constructor() {
            Some(HostConstructor::Embedded { id, .. }) => Some(id),
            _ => None,
        }
    }
}

impl ObjectRef {
    /// Keep the construct behavior of an embedded function and drop its call
    /// behavior, as for a `JSObjectMakeConstructor` object.
    pub(crate) fn embedding_uncallable(&self) {
        if let Some(HostConstructor::Embedded {
            id, constructor, ..
        }) = self.host_constructor()
        {
            self.0.realm.host_constructors.borrow_mut().insert(
                self.0.id,
                HostConstructor::Embedded {
                    id,
                    constructor,
                    callable: false,
                },
            );
        }
    }

    pub(in crate::interpreter) fn is_uncallable_embedded(&self) -> bool {
        matches!(
            self.host_constructor(),
            Some(HostConstructor::Embedded {
                callable: false,
                ..
            })
        )
    }

    /// Mark a C class object: `instanceof` asks `hook`, the `@@toStringTag`
    /// property it now has is the class's own, and `unlisted` and `listed`
    /// name the static values which enumeration leaves out and reports.
    pub(crate) fn embedding_mark_class(
        &self,
        hook: &R,
        unlisted: &[&[u16]],
        listed: &[&[u16]],
    ) -> Result<(), Error> {
        let realm = &self.0.realm;
        let key = realm
            .well_known_key(super::symbols::WellKnown::ToStringTag)
            .map_err(|_| Error::Heap)?;
        let hook = realm.store(hook.clone())?;
        let names = [unlisted, listed].map(|names| {
            names
                .iter()
                .map(|name| PropertyKey::String(name.to_vec()))
                .collect()
        });
        realm
            .space
            .mark_class_object(self.0.id, hook, &key, names)
            .map_err(|_| Error::Heap)
    }

    /// What `instanceof` calls for a C class object on its right.
    pub(in crate::interpreter) fn class_hook(&self) -> Option<R> {
        let realm = &self.0.realm;
        let target = self.embedding_class_target();
        let id = target.as_ref().unwrap_or(self).0.id;
        let hook = realm.space.class_hook(id).ok()??;
        realm.load(hook).ok()
    }

    /// The instance behind the proxy of a C class. Its handler, which scripts
    /// cannot reach, carries a marker key.
    pub(in crate::interpreter) fn embedding_class_target(&self) -> Option<Self> {
        let realm = &self.0.realm;
        let slots = realm.space.proxy_slots(self.0.id).ok()??;
        realm
            .space
            .get_own_property(slots.handler, &"\0class".into())
            .ok()??;
        realm.root(slots.target).ok()
    }

    /// The object behind this one if it is a proxy whose handler has none of
    /// `traps`, unless it is a C class instance's proxy.
    fn without_traps(&self, traps: &[&str]) -> Result<Option<(Self, Slots)>, Error> {
        let realm = &self.0.realm;
        if self.embedding_class_target().is_some() {
            return Ok(None);
        }
        let Some(slots) = realm
            .space
            .proxy_slots(self.identity())
            .map_err(|_| Error::Heap)?
        else {
            return Ok(None);
        };
        // A revoked proxy, or a handler which is a proxy, keeps the
        // ordinary path.
        let missing = traps.iter().all(|&name| {
            realm
                .space
                .has_property(slots.handler, &name.into())
                .is_ok_and(|found| !found)
        });
        if !missing {
            return Ok(None);
        }
        let target = realm.root(slots.target).map_err(|_| Error::Heap)?;
        Ok(Some((target, slots)))
    }

    /// The object whose descriptors a proxy with neither an `ownKeys` nor a
    /// `getOwnPropertyDescriptor` trap answers with.
    pub(in crate::interpreter) fn embedding_listed_source(&self) -> Result<Self, Error> {
        let mut current = self.clone();
        for _ in 0..128 {
            match current.without_traps(&["ownKeys", "getOwnPropertyDescriptor"])? {
                Some((target, _)) => current = target,
                None => break,
            }
        }
        Ok(current)
    }

    /// The object whose class names a `for-in` over this one lists whatever
    /// their attributes, if this is a proxy which describes nothing itself.
    pub(in crate::interpreter) fn embedding_for_in_source(&self) -> Result<Option<Self>, Error> {
        let mut current = self.clone();
        for walked in 0..128 {
            let Some((target, _)) = current.without_traps(&["getOwnPropertyDescriptor"])? else {
                return Ok((walked > 0).then_some(current));
            };
            current
                .0
                .realm
                .space
                .note_absent_traps(current.identity(), crate::objects::GET_OWN_PROPERTY)
                .map_err(|_| Error::Heap)?;
            current = target;
        }
        Ok(Some(current))
    }

    /// The object whose keys `Object.keys` lists for this one. The reference
    /// forwards to a proxy's target, one level, only once the proxy has looked
    /// for both traps and found neither, which shows in the names a C class
    /// lists.
    pub(in crate::interpreter) fn embedding_keys_source(&self) -> Result<Self, Error> {
        let Some((target, _)) = self.without_traps(&["ownKeys", "getOwnPropertyDescriptor"])?
        else {
            return Ok(self.clone());
        };
        let realm = &self.0.realm;
        let known = realm
            .space
            .known_without_key_traps(self.identity(), realm.prototypes()?.object)
            .map_err(|_| Error::Heap)?;
        Ok(if known { target } else { self.clone() })
    }

    /// The key as a value, when reaching it from this object runs the trap
    /// of a proxy on the prototype chain.
    pub(crate) fn embedding_trapped_key(&self, key: &PropertyKey) -> Result<Option<R>, Error> {
        if self.prototype_proxy_before(key)?.is_none() {
            return Ok(None);
        }
        self.key_value(key.clone()).map(Some)
    }

    /// The object a chain of proxies wraps and the length of the chain, up to
    /// more than any stack trace lists.
    pub(in crate::interpreter) fn through_proxies(&self) -> (Self, usize) {
        let realm = &self.0.realm;
        let mut current = self.clone();
        let mut proxies = 0;
        while proxies < 128
            // A C class instance is the function itself, not a proxy of it.
            && current.embedding_class_target().is_none()
            && let Ok(Some(slots)) = realm.space.proxy_slots(current.identity())
            && let Ok(target) = realm.root(slots.target)
        {
            current = target;
            proxies += 1;
        }
        (current, proxies)
    }

    /// Show scripts `view` as `this` and `globalThis` in place of this
    /// global object. The caller keeps `view` alive for the realm's life.
    pub(crate) fn embedding_global_view(&self, view: &ObjectRef) -> Result<(), Error> {
        self.0.realm.globals.view.set(Some(view.identity()));
        self.embedding_define(
            PropertyKey::string("globalThis".encode_utf16().collect::<Vec<_>>().as_slice()),
            R::Object(view.clone()),
            (true, false, true),
        )
    }

    /// An ordinary forwarding proxy for a sibling context. Its target
    /// must never inherit this realm's Object.prototype.
    pub(crate) fn embedding_peer(&self, target: &ObjectRef) -> Result<R, Error> {
        let realm = &self.0.realm;
        realm.collect()?;
        let space = &realm.space;
        space
            .set_prototype_of(target.identity(), None)
            .map_err(|_| Error::Heap)?;
        realm.load(
            space
                .new_proxy(target.identity(), self.identity())
                .map_err(|_| Error::Heap)?,
        )
    }

    /// `new Proxy(self, handler)` without reading the global constructor.
    /// The proxy of a C class gets a handler of its own, which inherits the
    /// traps and names the proxy: the traps must know it from a script's
    /// proxy around it, which cannot cross into C.
    pub(crate) fn embedding_proxy(&self, handler: &ObjectRef) -> Result<R, Error> {
        let realm = &self.0.realm;
        realm.collect()?;
        let space = &realm.space;
        let own = space
            .new_object(Some(handler.identity()))
            .map_err(|_| Error::Heap)?;
        let proxy = space
            .new_proxy(self.identity(), own)
            .map_err(|_| Error::Heap)?;
        space
            .set_class_view(self.identity(), proxy)
            .map_err(|_| Error::Heap)?;
        for (name, value) in [("\0class", Value::TRUE), ("\0self", proxy)] {
            let descriptor = Descriptor::data(Some(value), None, None, None);
            space
                .define_own_property(own, &name.into(), &descriptor)
                .map_err(|_| Error::Heap)?;
        }
        realm.load(proxy)
    }

    /// The key of `Symbol.hasInstance`, `Symbol.toPrimitive` or
    /// `Symbol.toStringTag` in this object's realm.
    pub(crate) fn embedding_well_known(
        &self,
        kind: super::symbols::WellKnown,
    ) -> Result<PropertyKey, Error> {
        self.0.realm.well_known_key(kind).map_err(|_| Error::Heap)
    }
}

impl ObjectRef {
    /// A callback's lexical links index a particular VM's frame table.
    pub(in crate::interpreter) fn belongs_to(&self, realm: &Rc<Realm>) -> bool {
        Rc::ptr_eq(&self.0.realm, realm)
    }
}

impl ObjectRef {
    /// Restore a weak embedding identity only if the original generation
    /// survived collection in this realm.
    pub(crate) fn live_cell(&self, id: Value) -> Result<Option<R>, Error> {
        let realm = &self.0.realm;
        if realm.space.vm().is_live(id).map_err(|_| Error::Heap)? {
            realm.load(id).map(Some)
        } else {
            Ok(None)
        }
    }

    pub(crate) fn embedding_object(&self, array: bool) -> Result<R, Error> {
        self.0.realm.create(array.then_some(0))
    }

    pub(crate) fn embedding_symbol(&self, text: Option<Arc<[u16]>>) -> Result<R, Error> {
        self.0.realm.new_symbol(text, None)
    }

    pub(crate) fn embedding_put(
        &self,
        key: PropertyKey,
        value: R,
        attributes: Option<(bool, bool, bool)>,
    ) -> Result<(), Error> {
        if let Some(attrs) = attributes
            && !self.has(key.clone())?
        {
            self.embedding_define(key, value, attrs)
        } else {
            self.put(key, value, false, false)
        }
    }

    /// Whether the object is closed to a new `key`, or a view asked for an
    /// index it does not have. The reference ignores a definition which is
    /// refused for either.
    pub(crate) fn embedding_refuses(&self, key: PropertyKey) -> Result<bool, Error> {
        if self.typed_array_length().is_some()
            && key
                .as_string()
                .is_some_and(|name| super::typed::canonical_numeric(name).is_some())
        {
            return Ok(!self.has(key)?);
        }
        let extensible = self.0.realm.space.is_extensible(self.0.id);
        Ok(!extensible.map_err(|_| Error::Heap)? && !self.has(key)?)
    }

    /// Treat the data property at `key` as a static function of a C class.
    ///
    /// The reference creates a static function on first read. Until then a
    /// write makes a new property, and only the class knows of a read-only one.
    /// Where that differs from a write of the property, a getter stands in.
    pub(crate) fn embedding_class_function(
        &self,
        key: PropertyKey,
        read_only: bool,
        dont_enum: bool,
        dont_delete: bool,
        missing: bool,
    ) -> Result<(), Error> {
        let space = &self.0.realm.space;
        let holder = self.0.id;
        let heap = |_| Error::Heap;
        let mut unread = None;
        if (read_only || dont_enum || missing)
            && let Some(Property::Data {
                value, enumerable, ..
            }) = space.get_own_property(holder, &key).map_err(heap)?
        {
            // get_own_property hides a marked name, and this one is not yet.
            let name = key.clone();
            let getter = space
                .new_function(
                    Rc::new(move |space, call| {
                        if missing {
                            return Err(ObjError::ReferenceError(NULL_CALLBACK));
                        }
                        let [holder, function] = [call.captures[0], call.captures[1]];
                        let read = Descriptor::data(
                            Some(function),
                            Some(!read_only),
                            Some(enumerable),
                            Some(true),
                        );
                        // A frozen holder keeps the getter.
                        let _ = space.write_own_property(holder, &name, &read);
                        Ok(function)
                    }),
                    vec![holder, value],
                )
                .map_err(heap)?;
            let property = Descriptor::Accessor {
                get: Some(getter),
                set: Some(Value::UNDEFINED),
                enumerable: Some(enumerable),
                configurable: Some(true),
            };
            space
                .define_own_property(holder, &key, &property)
                .map_err(heap)?;
            unread = Some([getter, value]);
        }
        let function = ClassFunction {
            key,
            read_only,
            enumerable: !dont_enum,
            dont_delete,
            unread,
            missing,
        };
        space.mark_class_function(holder, function).map_err(heap)
    }

    /// See [`ObjectSpace::hold_class_property`].
    pub(crate) fn embedding_hold_class_property(
        &self,
        key: PropertyKey,
        value: R,
        writable: bool,
        configurable: bool,
    ) -> Result<(), Error> {
        let realm = &self.0.realm;
        let value = realm.store(value)?;
        realm
            .space
            .hold_class_property(self.0.id, &key, value, writable, configurable)
            .map_err(|_| Error::Property)
    }

    /// See [`ObjectSpace::note_class_claimed`].
    pub(crate) fn embedding_note_claimed(&self, key: PropertyKey) -> Result<(), Error> {
        self.0
            .realm
            .space
            .note_class_claimed(self.0.id, key)
            .map_err(|_| Error::Heap)
    }

    pub(crate) fn embedding_delete(&self, key: PropertyKey) -> Result<bool, Error> {
        self.delete(key)
    }

    pub(crate) fn embedding_prototype(&self, parent: Option<&ObjectRef>) -> Result<bool, Error> {
        self.0
            .realm
            .space
            .set_prototype_of(self.0.id, parent.map(Self::identity))
            .map_err(|_| Error::Property)
    }
}

impl ObjectRef {
    pub(crate) fn embedding_get(&self, key: PropertyKey) -> Result<R, Error> {
        match key {
            PropertyKey::String(name) => self.get(&name),
            PropertyKey::Symbol(_) => self.get_symbol(&key),
        }
    }

    pub(crate) fn embedding_keys(&self) -> Result<Vec<PropertyKey>, Error> {
        self.0
            .realm
            .space
            .keys(self.0.id)
            .map_err(|_| Error::Property)
    }

    pub(crate) fn embedding_parent(&self) -> Result<Option<Self>, Error> {
        let realm = &self.0.realm;
        realm
            .space
            .get_prototype_of(self.0.id)
            .map_err(|_| Error::Property)?
            .map(|id| realm.root(id))
            .transpose()
    }

    pub(crate) fn embedding_defaults(&self) -> Result<[Self; 3], Error> {
        let realm = &self.0.realm;
        let p = realm.prototypes()?;
        Ok([
            realm.root(p.object)?,
            realm.root(p.array)?,
            realm.root(p.function_prototype)?,
        ])
    }

    pub(crate) fn embedding_define(
        &self,
        key: PropertyKey,
        value: R,
        (writable, enumerable, configurable): (bool, bool, bool),
    ) -> Result<(), Error> {
        let realm = &self.0.realm;
        let value = realm.store(value)?;
        let descriptor = Descriptor::data(
            Some(value),
            Some(writable),
            Some(enumerable),
            Some(configurable),
        );
        // This stores the object's state, which a C class does not answer for.
        realm
            .space
            .write_own_property(self.0.id, &key, &descriptor)
            .map_err(|_| Error::Property)
    }
}

impl ObjectRef {
    /// Persistent realms install per-element prototypes and shared accessors,
    /// unlike the minimal interpreter used for standalone snapshots.
    pub(crate) fn embedding_buffer_intrinsic(&self) -> bool {
        self.0.realm.prototypes.get().is_some_and(|p| {
            p.buffers.is_some_and(|buffers| {
                self.0.id == p.typed_iterator_prototype || buffers.roots().any(|id| id == self.0.id)
            })
        })
    }
}

impl crate::interpreter::AccessorCall {
    /// Object-space lookup has finished. Only ordinary accessor calls can
    /// run as independent requests. Proxy traps require a continuation.
    pub(crate) fn embedding_call(self) -> Result<(R, R, Option<R>), Error> {
        if self.proxy.is_some() || self.reflect {
            return Err(Error::Property);
        }
        Ok((R::Object(self.function), self.receiver, self.argument))
    }
}

impl ObjectRef {
    /// The API calls the intrinsic even if script replaced globalThis.JSON.
    /// The private callee never becomes a property visible to script.
    pub(crate) fn embedding_stringify(&self) -> Result<R, Error> {
        self.embedding_intrinsic(BuiltinFrame::JsonStringify)
    }

    /// `Reflect.construct`, whatever a script has made of the global.
    pub(crate) fn embedding_reflect_construct(&self) -> Result<R, Error> {
        self.embedding_intrinsic(BuiltinFrame::ReflectConstruct {
            explicit_target: false,
        })
    }

    /// A `Reflect` method, which runs the traps of a script's `Proxy`.
    pub(crate) fn embedding_reflect(
        &self,
        method: crate::interpreter::ReflectMethod,
    ) -> Result<R, Error> {
        self.embedding_intrinsic(BuiltinFrame::Reflect(method))
    }

    pub(crate) fn embedding_regexp_constructor(&self) -> Result<R, Error> {
        self.0.realm.regexp_constructor_value()
    }

    /// `ToObject` of a primitive which is not nullish.
    pub(crate) fn embedding_box(&self, value: &R) -> Result<R, Error> {
        let realm = &self.0.realm;
        match value {
            R::Scalar(word) if word.is_number() || word.is_boolean() => {
                realm.box_scalar(*word, None)
            }
            R::String(_) | R::Rope(_) => realm.box_text(value, 0, None),
            R::Symbol(symbol) => symbol.to_wrapper(),
            R::BigInt(value) => realm.box_bigint(value),
            _ => Err(Error::Heap),
        }
    }

    fn embedding_intrinsic(&self, builtin: BuiltinFrame) -> Result<R, Error> {
        let realm = &self.0.realm;
        realm.collect()?;
        let function = realm
            .vm_function(realm.prototypes()?.function_prototype)
            .map_err(|_| Error::Heap)?;
        realm
            .host_constructors
            .borrow_mut()
            .insert(function, HostConstructor::Builtin(builtin));
        realm.load(function)
    }
}

impl ObjectRef {
    pub(crate) fn embedding_buffer(&self) -> Option<Arc<crate::buffers::host::HostBuffer>> {
        let typed::Slot::Buffer { buffer, .. } = self.typed_slot()? else {
            return None;
        };
        buffer.host_backing()
    }

    pub(crate) fn embedding_view(&self) -> Option<(ViewLayout, ObjectRef)> {
        let view = match self.typed_slot()? {
            typed::Slot::View(view) => ViewLayout {
                kind: Some(view.element_type()),
                offset: view.byte_offset_raw(),
                length: (!view.is_auto_length()).then_some(view.length_raw()),
            },
            typed::Slot::DataView(view) => ViewLayout {
                kind: None,
                offset: view.byte_offset_raw(),
                length: (!view.is_auto_length()).then_some(view.byte_length_raw()),
            },
            _ => return None,
        };
        let R::Object(parent) = self.0.realm.buffer_object_of(self.identity()).ok()? else {
            return None;
        };
        Some((view, parent))
    }

    pub(crate) fn embedding_new_buffer(
        &self,
        host: Arc<crate::buffers::host::HostBuffer>,
    ) -> Result<R, Error> {
        let realm = &self.0.realm;
        let size = host.capacity;
        if !realm.reserve(size)? {
            return Err(Error::Heap);
        }
        realm
            .new_buffer_object(crate::buffers::ArrayBuffer::from_host(host), size)
            .map(R::Object)
    }

    pub(crate) fn embedding_new_view(
        &self,
        kind: Option<crate::buffers::ElementType>,
        offset: usize,
        length: Option<usize>,
    ) -> Result<R, Error> {
        let Some(typed::Slot::Buffer { buffer, .. }) = self.typed_slot() else {
            return Err(Error::Property);
        };
        let layout = ViewLayout {
            kind,
            offset,
            length,
        };
        let slot = match kind {
            Some(element) => {
                typed::Slot::View(layout.typed(&buffer, element).ok_or(Error::Property)?)
            }
            None => typed::Slot::DataView(layout.data_view(&buffer).ok_or(Error::Property)?),
        };
        self.0.realm.new_view_cell(self, slot)
    }
}

impl ObjectRef {
    pub(crate) fn embedding_new_date(&self, time: f64) -> Result<R, Error> {
        let realm = &self.0.realm;
        let result = realm.create_with_prototype(realm.prototypes()?.date)?;
        result.object()?.set_date_value(time);
        Ok(result)
    }

    pub(crate) fn embedding_new_regexp(
        &self,
        source: &[u16],
        flags: crate::regexp::Flags,
    ) -> Result<R, Error> {
        self.0.realm.create_regex(source, flags, 0)
    }

    pub(crate) fn embedding_new_error(&self, kind: usize) -> Result<R, Error> {
        self.0.realm.error_object(kind, None, None)
    }
}
