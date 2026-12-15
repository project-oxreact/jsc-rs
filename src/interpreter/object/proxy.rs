// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause. Adapted from WebKit
// Source/JavaScriptCore/runtime/{ProxyObject,ProxyConstructor}.cpp.
// See ../WEBKIT-LICENSES.

//! Proxy operations on ordinary objects, arrays, collections, collection
//! constructors and methods, and script functions. A trap
//! suspends the property instruction just like a script accessor. Its return
//! is checked against the *current* target descriptor on the VM stack.

mod call;
mod constructor;
mod convert;
pub(super) use convert::runs_script;
mod descriptor;
mod invariants;
mod keys;
mod lookup;
mod meta;
mod receiver;
use descriptor::Define;
use keys::Keys;

use super::{
    ClosureTrace, Error, ObjError, ObjectRef, PropertyKey, R, ReflectMethod, Runtime, Site, Value,
    Word, builtins,
};
use crate::property::Property;

/// A nested proxy target is forwarded iteratively, never recursively. This
/// bounds the forward chain without changing ordinary property semantics.
pub(super) const MAX_PROXY_CHAIN: usize = 1 << 16;

pub(super) fn unsupported() -> Error {
    Error::Unsupported {
        offset: 0,
        opcode: "Proxy operation",
    }
}

/// The error of a forwarded read. A namespace's `[[GetOwnProperty]]` throws
/// while the export is uninitialized; anything else is the engine's failure.
pub(super) fn forwarded(realm: &super::Realm, error: ObjError) -> Error {
    match error {
        ObjError::UninitializedExport => {
            realm.refuse("ReferenceError", "Cannot access uninitialized variable.");
            Error::Property
        }
        ObjError::UnsupportedProxy => unsupported(),
        _ => Error::Heap,
    }
}

impl ObjectRef {
    pub(in crate::interpreter) fn is_revoker(&self) -> bool {
        self.0.realm.space.is_revoker(self.identity())
    }

    pub(in crate::interpreter) fn revoke(&self) -> Result<(), Error> {
        self.0
            .realm
            .space
            .revoke(self.identity())
            .map_err(|_| Error::Heap)
    }

    /// IsArray follows nested proxy targets without consulting the get trap.
    /// The proxy itself has no array storage for intrinsic fast paths to use.
    /// A revoked proxy in the chain reports the native message for its caller.
    pub(crate) fn proxy_is_array(&self) -> Result<bool, Error> {
        self.proxy_is_array_for(None)
    }

    /// IsArray called by `Array.isArray`, whose revocation TypeError names the
    /// callee rather than repeating the generic proxy message.
    pub(crate) fn proxy_is_array_with_revoked(&self, revoked: &'static str) -> Result<bool, Error> {
        self.proxy_is_array_for(Some(revoked))
    }

    fn proxy_is_array_for(&self, revoked: Option<&'static str>) -> Result<bool, Error> {
        let realm = &self.0.realm;
        let mut current = self.identity();
        for _ in 0..MAX_PROXY_CHAIN {
            let Some(slots) = realm.space.proxy_slots(current).map_err(|_| Error::Heap)? else {
                return realm
                    .space
                    .array_length(current)
                    .map(|length| length.is_some())
                    .map_err(|_| Error::Heap);
            };
            if slots.handler == Value::NULL {
                realm.refuse(
                    "TypeError",
                    revoked.unwrap_or(
                        "Proxy has already been revoked. No more operations are allowed to be performed on it",
                    ),
                );
                return Err(Error::Property);
            }
            current = slots.target;
        }
        Err(Error::StackOverflow)
    }

    pub(crate) fn check_proxy(&self) -> Result<(), Error> {
        self.live_slots().map(drop)
    }

    pub(super) fn live_slots(&self) -> Result<(Value, Value), Error> {
        let realm = &self.0.realm;
        match realm.space.live_proxy(self.identity()) {
            Ok(s) => Ok((s.target, s.handler)),
            Err(ObjError::TypeError(message)) => {
                realm.refuse("TypeError", message);
                Err(Error::Property)
            }
            _ => Err(Error::Heap),
        }
    }

    pub(crate) fn is_proxy(&self) -> bool {
        self.0
            .realm
            .space
            .proxy_slots(self.identity())
            .is_ok_and(|s| s.is_some())
    }

    pub(super) fn ordinary_for_proxy(&self) -> bool {
        !self.is_proxy()
            && !self.is_callback()
            && !self.has_array_storage()
            && !self.is_arguments()
            && !self.is_typed()
            && !self.is_wasm()
            && !self.is_regexp()
            && self.date_value().is_none()
            && !self.is_symbol_wrapper()
            && self.collection_kind().is_none()
            && !self.is_collection_iterator()
            && !self.is_array_iterator()
    }

    pub(super) fn proxy_get(&self, key: PropertyKey) -> Result<R, Error> {
        self.access(key, R::Object(self.clone()), None, false, false)
    }

    // CreateDataPropertyOrThrow defines all three attributes, even on
    // an existing key. Skip both the set trap and receiver descriptor query.
    pub(super) fn proxy_create_data_property(
        &self,
        key: PropertyKey,
        value: R,
    ) -> Result<(), Error> {
        self.define_write(self.key_value(key)?, value, None, Define::Object)
            .map(drop)
    }

    /// A `[[Get]]` on an ordinary object whose prototype chain reaches this
    /// proxy. The original object remains the receiver of accessors.
    pub(super) fn proxy_get_with_receiver(
        &self,
        key: PropertyKey,
        receiver: R,
    ) -> Result<R, Error> {
        self.access(key, receiver, None, false, false)
    }

    pub(super) fn proxy_set(&self, key: PropertyKey, value: R, strict: bool) -> Result<(), Error> {
        self.access(key, R::Object(self.clone()), Some(value), strict, false)
            .map(drop)
    }

    /// A `[[Set]]` on an ordinary object whose prototype chain reaches this
    /// proxy. The original receiver, not the proxy, runs the trap.
    pub(super) fn proxy_set_with_receiver(
        &self,
        key: PropertyKey,
        value: R,
        receiver: R,
        strict: bool,
    ) -> Result<(), Error> {
        self.access(key, receiver, Some(value), strict, false)
            .map(drop)
    }

    /// `Reflect.set` through an ordinary prototype chain that reaches this
    /// proxy. Returns the trap result instead of throwing for false.
    pub(super) fn proxy_set_reflect_with_receiver(
        &self,
        key: PropertyKey,
        value: R,
        receiver: R,
        strict: bool,
    ) -> Result<bool, Error> {
        self.access(key, receiver, Some(value), strict, true)
            .map(|result| result.truthy())
    }

    /// A `[[Set]]` from a host step such as `Object.assign`, which can suspend
    /// for a script trap the way a reflect operation does.
    pub(super) fn proxy_set_reflect(
        &self,
        key: PropertyKey,
        value: R,
        strict: bool,
    ) -> Result<(), Error> {
        self.access(key, R::Object(self.clone()), Some(value), strict, true)
            .map(drop)
    }

    pub(super) fn reflect_proxy(
        &self,
        method: ReflectMethod,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        match method {
            ReflectMethod::Has | ReflectMethod::DeleteProperty => {
                let key = args.get(1).unwrap_or(&R::Scalar(Word::UNDEFINED)).key()?;
                return self.proxy_query(key, method == ReflectMethod::DeleteProperty, false, true);
            }
            ReflectMethod::GetOwnPropertyDescriptor => {
                return self.proxy_descriptor(args, descriptor::Query::Descriptor, site);
            }
            ReflectMethod::DefineProperty => return self.proxy_define(args, false, site),
            ReflectMethod::OwnKeys => return self.proxy_keys(Keys::All),
            ReflectMethod::GetPrototypeOf
            | ReflectMethod::SetPrototypeOf
            | ReflectMethod::IsExtensible
            | ReflectMethod::PreventExtensions => return self.proxy_meta(method, args, None, site),
            _ => {}
        }
        let (write, index) = match method {
            ReflectMethod::Get => (None, 2),
            ReflectMethod::Set => (
                Some(args.get(2).cloned().unwrap_or(Word::UNDEFINED.into())),
                3,
            ),
            _ => return Err(unsupported()),
        };
        let key = args.get(1).unwrap_or(&R::Scalar(Word::UNDEFINED)).key()?;
        let receiver = args
            .get(index)
            .cloned()
            .unwrap_or_else(|| R::Object(self.clone()));
        self.access(key, receiver, write, false, true)
    }

    /// `Reflect.get` of a key which an object inherits through this proxy.
    pub(super) fn reflect_get_through(&self, key: PropertyKey, receiver: R) -> Result<R, Error> {
        self.access(key, receiver, None, false, true)
    }

    pub(in crate::interpreter::object) fn access(
        &self,
        key: PropertyKey,
        receiver: R,
        write: Option<R>,
        strict: bool,
        reflect: bool,
    ) -> Result<R, Error> {
        let key_value = self.key_value(key.clone())?;
        let mut current = self.clone();
        for _ in 0..MAX_PROXY_CHAIN {
            let mut args = vec![key_value.clone()];
            args.extend(write.iter().cloned());
            args.push(receiver.clone());
            let kind = if write.is_some() {
                Kind::Set(strict)
            } else {
                Kind::Get
            };
            let target = current.prepare(kind, args, reflect)?;
            if !target.is_proxy() {
                return target.forward_access(key, receiver, write, strict, reflect);
            }
            current = target;
        }
        Err(Error::StackOverflow)
    }

    fn forward_access(
        &self,
        key: PropertyKey,
        receiver: R,
        write: Option<R>,
        strict: bool,
        reflect: bool,
    ) -> Result<R, Error> {
        let target = self.identity();
        let realm = &self.0.realm;
        let space = &realm.space;
        let error = |error| match error {
            ObjError::ScriptAccessor { .. } => realm.accessor_call(error, reflect),
            ObjError::TypeError(message) => {
                realm.refuse("TypeError", message);
                Error::Property
            }
            ObjError::ReferenceError(message) => {
                realm.refuse("ReferenceError", message);
                Error::Property
            }
            ObjError::Array(e) if e.js_name() == "RangeError" => {
                realm.refuse("RangeError", "Invalid array length");
                Error::Property
            }
            ObjError::ObjectToNumber => unsupported(),
            error => forwarded(realm, error),
        };
        // String, symbol and BigInt values use cells too. Only a
        // setter can accept a primitive receiver, never a data write.
        if write.is_some() && !matches!(receiver, R::Object(_)) {
            let mut cursor = Some(target);
            loop {
                let Some(id) = cursor else {
                    return Ok(Word::FALSE.into());
                };
                match space.get_own_property(id, &key).map_err(error)? {
                    Some(Property::Accessor { .. }) => break,
                    Some(_) => return Ok(Word::FALSE.into()),
                    None => cursor = space.get_prototype_of(id).map_err(error)?,
                }
            }
        }
        // Converting a second primitive must not collect the first
        // temporary cell before the operation has consumed both.
        let primitive_receiver = !matches!(receiver, R::Object(_) | R::RegExp { .. });
        let this = realm.store(receiver)?;
        if let Some(input) = write {
            let value = realm.store_with(input, false)?;
            if self.is_typed_array() {
                let mut final_receiver = this;
                let mut trapped = false;
                loop {
                    let Some(slots) = space.proxy_slots(final_receiver).map_err(error)? else {
                        break;
                    };
                    if slots.handler == Value::NULL
                        || space
                            .has_property(slots.handler, &"defineProperty".into())
                            .unwrap_or(true)
                        || space
                            .has_property(slots.handler, &"getOwnPropertyDescriptor".into())
                            .unwrap_or(true)
                    {
                        trapped = true;
                        break;
                    }
                    final_receiver = slots.target;
                }
                if !trapped
                    && final_receiver == target
                    && self.typed_put(&key, &realm.load(value)?, strict)?
                {
                    return Ok(Word::TRUE.into());
                }
            }
            let outcome = if strict {
                space
                    .set_or_throw_with_receiver(target, &key, value, this, primitive_receiver)
                    .map(|()| true)
            } else {
                space.set_with_receiver(target, &key, value, this, primitive_receiver)
            };
            return match outcome {
                Err(ObjError::ProxyReceiver) => {
                    realm
                        .root(this)?
                        .receiver_write(target, key, realm.load(value)?, strict)
                }
                other => Ok(Word::from_bool(other.map_err(error)?).into()),
            };
        }
        if space.has_proxies()
            && let Some(proxy) = self.prototype_proxy_before(&key)?
        {
            return proxy.access(key, realm.load(this)?, None, false, reflect);
        }
        if let Some(units) = key.as_string()
            && self.is_typed_array()
            && super::typed::canonical_numeric(units).is_some()
            && let Some(value) = self.typed_get(units)?
        {
            return Ok(value);
        }
        realm.load(space.get(target, &key, this).map_err(error)?)
    }

    pub(super) fn key_value(&self, key: PropertyKey) -> Result<R, Error> {
        match key {
            PropertyKey::String(s) => Ok(R::String(s.into())),
            PropertyKey::Symbol(s) => self.0.realm.symbol_value(s)?.ok_or_else(unsupported),
        }
    }

    pub(in crate::interpreter) fn proxy_query(
        &self,
        key: PropertyKey,
        delete: bool,
        strict: bool,
        reflect: bool,
    ) -> Result<R, Error> {
        let key_value = self.key_value(key.clone())?;
        let mut current = self.clone();
        for _ in 0..MAX_PROXY_CHAIN {
            let kind = if delete {
                Kind::Delete(strict)
            } else {
                Kind::Has
            };
            let target = current.prepare(kind, vec![key_value.clone()], reflect)?;
            if !target.is_proxy() {
                if !delete && let Some(next) = target.has_proxy(&key)? {
                    current = next;
                    continue;
                }
                let ok = if delete {
                    target.delete(key)?
                } else {
                    target.has(key)?
                };
                return Ok(Word::from_bool(ok).into());
            }
            current = target;
        }
        Err(Error::StackOverflow)
    }

    /// Return the forwarding target or suspend the caller for a script trap.
    fn prepare(&self, kind: Kind, args: Vec<R>, reflect: bool) -> Result<ObjectRef, Error> {
        self.prepare_for(self, kind, args, reflect)
    }

    /// Run this proxy's trap on behalf of `outer`, which reached it because
    /// its own handler had none. Validation may define on `outer`.
    fn prepare_for(
        &self,
        outer: &Self,
        kind: Kind,
        args: Vec<R>,
        reflect: bool,
    ) -> Result<ObjectRef, Error> {
        let (target, handler) = self.live_slots()?;
        let realm = &self.0.realm;
        let mut trap = Trap {
            proxy: outer.clone(),
            target: realm.root(target)?,
            kind,
            args,
            lookup: None,
            then: None,
            checking: None,
            class: self.embedding_class_target().is_some(),
        };
        let (name, _) = trap.kind.method();
        if realm.space.proxy_slots(handler).is_ok_and(|s| s.is_some()) {
            return trap.through_handler(realm.root(handler)?, name, reflect);
        }
        match realm.space.get(handler, &name.into(), handler) {
            Ok(Value::UNDEFINED | Value::NULL) => {
                let absent = match name {
                    "ownKeys" => crate::objects::OWN_KEYS,
                    "getOwnPropertyDescriptor" => crate::objects::GET_OWN_PROPERTY,
                    _ => 0,
                };
                if absent != 0 {
                    realm
                        .space
                        .note_absent_traps(self.identity(), absent)
                        .map_err(|_| Error::Heap)?;
                }
                Ok(trap.target)
            }
            Ok(method) => Err(trap.invoke(realm.load(method)?, realm.root(handler)?, reflect)),
            Err(ObjError::ScriptAccessor { callee, .. }) => {
                let handler = realm.root(handler)?;
                trap.lookup = Some(handler.clone());
                Err(trap.schedule(realm.root(callee)?, R::Object(handler), reflect))
            }
            _ => Err(unsupported()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Kind {
    Get,
    Set(bool),
    Has,
    Apply,
    Construct,
    Forward(bool),
    /// A handler proxy forwarded the trap lookup to a script getter. Its
    /// result resumes the waiting trap.
    Resume,
    /// The frame that copies a trap result which only script can read.
    Convert(convert::Converted),
    /// What a forwarded operation still owes its caller once the proxy
    /// target's trap completes: a throw on refusal, or another result.
    Resolve {
        value: Option<Box<R>>,
        refusal: Option<&'static str>,
    },
    Delete(bool),
    OwnKeys(Keys),
    Descriptor(descriptor::Query),
    /// Whether the class of a C object has a property, for a query which
    /// needs no value.
    ClassQuery(descriptor::Query),
    Define(descriptor::Define, Box<descriptor::Snapshot>),
    /// A define forwarded through a proxy whose own trap was absent. The
    /// result is the outermost proxy for Object.defineProperty.
    DefineNested {
        mode: descriptor::Define,
        desc: Box<descriptor::Snapshot>,
        result: Box<R>,
    },
    Receiver {
        value: Box<R>,
        strict: bool,
    },
    GetPrototype,
    SetPrototype {
        object: bool,
        /// The outermost proxy for an Object.setPrototypeOf call forwarded
        /// through nested proxies.
        result: Option<Box<R>>,
    },
    IsExtensible,
    PreventExtensions {
        object: bool,
        /// The outermost proxy for a forwarded Object.preventExtensions.
        result: Option<Box<R>>,
    },
}

impl Kind {
    fn method(&self) -> (&'static str, &'static str) {
        macro_rules! trap {
            ($name:literal) => {
                (
                    $name,
                    concat!(
                        "'",
                        $name,
                        "' property of a Proxy's handler should be callable"
                    ),
                )
            };
        }
        match self {
            Self::ClassQuery(_) => trap!("\0query"),
            Self::Descriptor(_) | Self::Receiver { .. } => {
                trap!("getOwnPropertyDescriptor")
            }
            Self::Define(..) | Self::DefineNested { .. } => trap!("defineProperty"),
            Self::Get => trap!("get"),
            Self::Set(_) => trap!("set"),
            Self::Apply => trap!("apply"),
            Self::Forward(_) | Self::Resume | Self::Resolve { .. } | Self::Convert(_) => {
                unreachable!("a forwarded call has no trap name")
            }
            Self::Construct => trap!("construct"),
            Self::Has => trap!("has"),
            Self::Delete(_) => trap!("deleteProperty"),
            Self::OwnKeys(_) => trap!("ownKeys"),
            Self::GetPrototype => trap!("getPrototypeOf"),
            Self::SetPrototype { .. } => trap!("setPrototypeOf"),
            Self::IsExtensible => trap!("isExtensible"),
            Self::PreventExtensions { .. } => trap!("preventExtensions"),
        }
    }
}

/// Retain independent values because trap parameters can be reassigned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::interpreter) struct Trap {
    proxy: ObjectRef,
    lookup: Option<ObjectRef>,
    target: ObjectRef,
    kind: Kind,
    args: Vec<R>,
    /// A trap waiting for this one's completion: a lookup on a proxy
    /// handler, or an invariant check on a proxy target.
    then: Option<Box<Trap>>,
    /// Set while validating against a proxy target.
    checking: Option<Box<invariants::Checking>>,
    /// The trap belongs to the proxy of a C class object, which `proxy` may
    /// only forward to.
    class: bool,
}

type Completion = Result<Result<R, R>, Error>;

impl Trap {
    pub(in crate::interpreter) fn arguments(&self) -> Vec<R> {
        if self.lookup.is_some() || self.kind == Kind::Resume {
            return vec![];
        }
        if matches!(self.kind, Kind::Forward(_) | Kind::Convert(_)) {
            return self.args.clone();
        }
        std::iter::once(R::Object(self.target.clone()))
            .chain(self.args.iter().cloned())
            .collect()
    }

    pub(in crate::interpreter) fn trace(&self, trace: &mut ClosureTrace<'_>) {
        match self.kind {
            Kind::Define(_, ref desc) | Kind::DefineNested { ref desc, .. } => desc.trace(trace),
            _ => {}
        }
        if let Kind::Resolve {
            value: Some(ref value),
            ..
        } = self.kind
        {
            trace.register(value);
        }
        if let Kind::Receiver { ref value, .. } = self.kind {
            trace.register(value);
        }
        if let Some(handler) = &self.lookup {
            trace.register(&R::Object(handler.clone()));
        }
        trace.register(&R::Object(self.proxy.clone()));
        trace.register(&R::Object(self.target.clone()));
        for value in &self.args {
            trace.register(value);
        }
        if let Some(waiting) = &self.then {
            waiting.trace(trace);
        }
        if let Some(checking) = &self.checking {
            checking.trace(trace);
        }
    }

    /// The trap that receives the final completion of this chain.
    fn last_mut(&mut self) -> &mut Trap {
        match self.then {
            Some(ref mut waiting) => waiting.last_mut(),
            None => self,
        }
    }

    fn fail(&self, msg: &str) -> Completion {
        Ok(Err(self
            .target
            .0
            .realm
            .exception("TypeError", R::text(msg))?))
    }

    // The inner result is the normal or throwing completion consumed by
    // op_ret. The outer result carries failures of the interpreter itself.
    pub(in crate::interpreter) fn finish(
        mut self,
        result: R,
        budget: &mut usize,
        offset: usize,
    ) -> Completion {
        let Some(waiting) = self.then.take() else {
            return self.complete(result, budget, offset);
        };
        match self.complete(result, budget, offset) {
            Ok(Ok(method)) => waiting.finish(method, budget, offset),
            Err(Error::Accessor(call)) => {
                let reflect = call.reflect;
                Err(waiting.wait(call, reflect))
            }
            other => other,
        }
    }

    /// Whether checking this trap's result may describe a static function of
    /// a C class, which runs a script's getter placed there.
    pub(in crate::interpreter) fn describes_class_names(&self) -> bool {
        let space = &self.target.0.realm.space;
        let mut target = self.target.identity();
        for _ in 0..MAX_PROXY_CHAIN {
            match space.proxy_slots(target) {
                Ok(Some(slots)) => target = slots.target,
                _ => break,
            }
        }
        space.has_class_functions(target).unwrap_or(false)
    }

    fn complete(mut self, result: R, budget: &mut usize, offset: usize) -> Completion {
        if let Some(handler) = self.lookup.take() {
            if result.as_scalar().is_some_and(Word::is_undefined_or_null) {
                return self.forward(budget, offset);
            }
            return Err(self.invoke(result, handler, true));
        }
        if let Kind::Convert(how) = self.kind {
            return self.converted(result, how);
        }
        if self.checking.is_none() && self.needs_list(&result) {
            return Err(self.convert(result, convert::Converted::List)?);
        }
        let result = self.check_with(result);
        self.validate(result, budget, offset)
    }

    fn validate(&self, result: R, budget: &mut usize, offset: usize) -> Completion {
        match self.kind {
            Kind::Forward(_) | Kind::Apply | Kind::Resume | Kind::Convert(_) => {
                return Ok(Ok(result));
            }
            Kind::Resolve {
                ref value, refusal, ..
            } => return self.resolved(result, value.as_deref().cloned(), refusal),
            Kind::Construct => {
                return if matches!(result, R::Object(_)) {
                    Ok(Ok(result))
                } else {
                    self.fail("Result from Proxy handler's 'construct' method should be an object")
                };
            }
            Kind::Receiver { ref value, strict } => {
                return self.finish_receiver(result, value, strict);
            }
            Kind::Descriptor(query) => return self.finish_descriptor(result, query),
            Kind::ClassQuery(query) => return self.finish_class_query(&result, query),
            Kind::Define(object, ref desc) => {
                return self.finish_define(result, object, desc, None);
            }
            Kind::DefineNested {
                mode,
                ref desc,
                result: ref outer,
            } => {
                return self.finish_define(result, mode, desc, Some(outer.as_ref()));
            }
            Kind::OwnKeys(keys) => return self.finish_keys(keys, result, budget, offset),
            Kind::GetPrototype
            | Kind::SetPrototype { .. }
            | Kind::IsExtensible
            | Kind::PreventExtensions { .. } => return self.finish_meta(result),
            _ => {}
        }
        let write = matches!(self.kind, Kind::Set(_)).then(|| &self.args[1]);
        let realm = &self.target.0.realm;
        let fail = |msg: &str| Ok(Err(realm.exception("TypeError", R::text(msg))?));
        // A C class object answers for itself, as the reference's callback
        // object does, so none of the invariants below apply to it.
        let class = self.is_class();
        if write.is_some() && !result.truthy() {
            // The reference refuses a write to a read-only class property in
            // silence, even in strict code. The handler answers 0 for that.
            if class && result.as_scalar().is_some_and(|w| w.as_number().is_some()) {
                return Ok(Ok(Word::FALSE.into()));
            }
            if self.kind == Kind::Set(true) && class {
                return fail("Attempted to assign to readonly property.");
            }
            if self.kind == Kind::Set(true) {
                let key = match &self.args[0] {
                    R::Symbol(symbol) => symbol.symbol_description()?.unwrap_or_default(),
                    R::String(text) => text.clone(),
                    _ => return Err(Error::Heap),
                };
                return fail(&format!(
                    "Proxy object's 'set' trap returned falsy value for property '{}'",
                    String::from_utf16_lossy(&key)
                ));
            }
            return Ok(Ok(Word::FALSE.into()));
        }
        if matches!(self.kind, Kind::Has | Kind::Delete(_)) {
            let success = result.truthy();
            let delete = self.kind != Kind::Has;
            if !success && self.kind == Kind::Delete(true) {
                return fail("Unable to delete property.");
            }
            if delete != success || class {
                return Ok(Ok(Word::from_bool(success).into()));
            }
            if let Some(property) = self.current()? {
                if !property.configurable() {
                    return fail(if delete {
                        "Proxy handler's 'deleteProperty' method should return false when the target's property is not configurable"
                    } else {
                        "Proxy 'has' must return 'true' for non-configurable properties"
                    });
                }
                if !self.extensible()? {
                    return fail(if delete {
                        "Proxy handler's 'deleteProperty' method should return false when the target has property and is not extensible"
                    } else {
                        "Proxy 'has' must return 'true' for a non-extensible 'target' object with a configurable property"
                    });
                }
            }
            return Ok(Ok(Word::from_bool(success).into()));
        }
        let own = if class { None } else { self.current()? };
        self.check_access(&result, write, own)
    }

    /// Whether this is a trap of a C class object.
    fn is_class(&self) -> bool {
        self.class
    }

    fn check_access(&self, result: &R, write: Option<&R>, own: Option<Property<R>>) -> Completion {
        let fail = |msg: &str| self.fail(msg);
        match own {
            Some(Property::Data {
                value,
                writable: false,
                configurable: false,
                ..
            }) => {
                let actual = write.unwrap_or(result);
                let expected = value;
                if !(builtins::same_value(&expected, actual)
                    || (expected.is_string_like() && expected == *actual))
                {
                    return fail(if write.is_some() {
                        "Proxy handler's 'set' on a non-configurable and non-writable property on 'target' should either return false or be the same value already on the 'target'"
                    } else {
                        "Proxy handler's 'get' result of a non-configurable and non-writable property should be the same value as the target's property"
                    });
                }
            }
            Some(Property::Accessor {
                get,
                set,
                configurable: false,
                ..
            }) => {
                if write.is_some() && set.as_scalar().is_some_and(Word::is_undefined) {
                    return fail(
                        "Proxy handler's 'set' method on a non-configurable accessor property without a setter should return false",
                    );
                }
                if write.is_none()
                    && get.as_scalar().is_some_and(Word::is_undefined)
                    && !result.as_scalar().is_some_and(Word::is_undefined)
                {
                    return fail(
                        "Proxy handler's 'get' result of a non-configurable accessor property without a getter should be undefined",
                    );
                }
            }
            _ => {}
        }
        Ok(Ok(if write.is_some() {
            Word::TRUE.into()
        } else {
            result.clone()
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxy_edges_reach_both_captured_environments() {
        let source = "function target(n){return {get x(){return n}}}
                      function handler(m){return {get(t,k){return t[k]+m}}}
                      new Proxy(target(1), handler(2))";
        let script = crate::compiler::compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
        let value = script.execute_value(1_000).unwrap();
        let realm = &value.object().unwrap().0.realm;
        realm.space.vm().collect().unwrap();
        let mut trace = ClosureTrace::new(realm);
        trace.register(&value);
        let mut frames = vec![];
        trace.follow(&mut frames).unwrap();
        assert_eq!(frames.len(), 2);
        assert_ne!(frames[0], frames[1]);
    }
}
