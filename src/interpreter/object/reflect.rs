// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause. Reflect.construct validation and
// diagnostics follow WebKit Source/JavaScriptCore/runtime/ReflectObject.cpp
// (reflectObjectConstruct). See ../WEBKIT-LICENSES.
//! The `Reflect` object's ordinary-object operations.
//!
//! Each function delegates to [`ObjectSpace`](crate::objects::ObjectSpace),
//! which already implements the ordinary internal methods. Operations that
//! return a boolean in JavaScript (`set`, `deleteProperty`, `setPrototypeOf`,
//! `preventExtensions`, `defineProperty`) return `false` for a refused
//! operation, while a non-object target, malformed descriptor or real
//! exception is thrown. Literal accessors run with the supplied receiver.

use super::define_property;
use super::wasm::gc_object;
use super::{ObjectRef, Runtime, Site};
use crate::interpreter::{Error, RuntimeValue as R, Word};
use crate::objects::Value;
use crate::property::PropertyKey;

/// A function of the `Reflect` object that a script can call directly.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ReflectMethod {
    Get,
    Has,
    Set,
    DeleteProperty,
    GetPrototypeOf,
    SetPrototypeOf,
    IsExtensible,
    PreventExtensions,
    OwnKeys,
    GetOwnPropertyDescriptor,
    DefineProperty,
}

impl ReflectMethod {
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "get" => Self::Get,
            "has" => Self::Has,
            "set" => Self::Set,
            "deleteProperty" => Self::DeleteProperty,
            "getPrototypeOf" => Self::GetPrototypeOf,
            "setPrototypeOf" => Self::SetPrototypeOf,
            "isExtensible" => Self::IsExtensible,
            "preventExtensions" => Self::PreventExtensions,
            "ownKeys" => Self::OwnKeys,
            "getOwnPropertyDescriptor" => Self::GetOwnPropertyDescriptor,
            "defineProperty" => Self::DefineProperty,
            _ => return None,
        })
    }

    pub(crate) fn length(self) -> u32 {
        match self {
            Self::GetPrototypeOf | Self::IsExtensible | Self::PreventExtensions | Self::OwnKeys => {
                1
            }
            Self::DefineProperty | Self::Set => 3,
            _ => 2,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Get => "get",
            Self::Has => "has",
            Self::Set => "set",
            Self::DeleteProperty => "deleteProperty",
            Self::GetPrototypeOf => "getPrototypeOf",
            Self::SetPrototypeOf => "setPrototypeOf",
            Self::IsExtensible => "isExtensible",
            Self::PreventExtensions => "preventExtensions",
            Self::OwnKeys => "ownKeys",
            Self::GetOwnPropertyDescriptor => "getOwnPropertyDescriptor",
            Self::DefineProperty => "defineProperty",
        }
    }
}

const UNDEFINED: R = R::Scalar(Word::UNDEFINED);

fn argument(args: &[R], index: usize) -> &R {
    args.get(index).unwrap_or(&UNDEFINED)
}

impl Runtime<'_> {
    // Validate both constructors before any observable access to the list.
    // The compiler forwards the checked newTarget to op_construct_varargs.
    pub(crate) fn reflect_construct_target(
        &self,
        args: &[R],
        construct: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        if construct {
            let message = match site.text.is_empty() {
                true => "function is not a constructor".to_owned(),
                false => format!(
                    "function is not a constructor (evaluating '{}')",
                    String::from_utf16_lossy(site.text)
                ),
            };
            return Err(self.throw_type_error(&message, site));
        }
        let check = |value: &R, message| {
            if let R::Object(object) = value {
                if object
                    .callback_info()
                    .is_some_and(|info| info.constructible)
                    || object.bound_constructor()
                    || object
                        .host_constructor()
                        .and_then(super::HostConstructor::dynamic_function_prefix)
                        .is_some()
                    || object.proxy_callable(true)
                    || object.host_constructor() == Some(super::HostConstructor::Proxy)
                    || matches!(
                        object.host_constructor(),
                        Some(super::HostConstructor::Embedded {
                            constructor: true,
                            ..
                        })
                    )
                {
                    return Ok(());
                }
                if matches!(
                    object.host_constructor(),
                    Some(
                        super::HostConstructor::Eval
                            | super::HostConstructor::EvalScript
                            | super::HostConstructor::Load
                            | super::HostConstructor::CreateGlobalObject
                            | super::HostConstructor::CreateRealm
                            | super::HostConstructor::Builtin(_)
                            | super::HostConstructor::IsView
                            | super::HostConstructor::FunctionPrototype
                    )
                ) || matches!(
                    object.host_constructor(),
                    Some(super::HostConstructor::Wasm(function)) if !function.is_constructor()
                ) {
                    return Err(self.throw_type_error(message, site));
                }
                // Symbol and BigInt have throwing construct entries. They
                // pass IsConstructor, so an invalid list or newTarget wins
                // before the eventual call to that entry.
                if object.host_constructor() == Some(super::HostConstructor::BigInt)
                    || matches!(
                        object.collection_function(),
                        Some((
                            _,
                            super::CollectionFunction::Symbol(super::SymbolMethod::Create)
                        ))
                    )
                    || object.is_array_constructor()
                    || matches!(
                        object.host_constructor(),
                        Some(
                            super::HostConstructor::Object
                                | super::HostConstructor::Error(_)
                                | super::HostConstructor::Collection(_)
                                | super::HostConstructor::Iterator
                                | super::HostConstructor::WeakReference(_)
                                | super::HostConstructor::Disposable(_)
                                | super::HostConstructor::SharedArrayBuffer
                                | super::HostConstructor::ArrayBuffer
                                | super::HostConstructor::Date
                                | super::HostConstructor::RegExp
                                | super::HostConstructor::IntlLocale
                                | super::HostConstructor::IntlService(_)
                                | super::HostConstructor::IntlNumberFormat
                                | super::HostConstructor::IntlDateTimeFormat
                                | super::HostConstructor::IntlCollator
                                | super::HostConstructor::TemporalPartial(_)
                                | super::HostConstructor::TemporalPlainDate
                                | super::HostConstructor::TemporalInstant
                                | super::HostConstructor::Temporal(_)
                                | super::HostConstructor::TypedArray(_)
                                | super::HostConstructor::DataView
                                | super::HostConstructor::Wasm(_)
                        )
                    )
                    || object.is_promise_constructor()
                    || object.is_boxing_constructor()
                {
                    return Ok(());
                }
            }
            Err(self.throw_type_error(message, site))
        };
        let target = argument(args, 0);
        check(
            target,
            "Reflect.construct requires the first argument be a constructor",
        )?;
        let new_target = if let Some(value) = args.get(2) {
            check(
                value,
                "Reflect.construct requires the third argument be a constructor if present",
            )?;
            value
        } else {
            target
        };
        if !matches!(argument(args, 1), R::Object(_)) {
            return Err(self.throw_type_error(
                "Reflect.construct requires the second argument be an object",
                site,
            ));
        }
        Ok(new_target.clone())
    }
}

impl Runtime<'_> {
    /// Reject invalid targets before a key hook can run.
    pub(crate) fn reflect_key_target(
        &self,
        method: ReflectMethod,
        value: &R,
        site: Site<'_>,
    ) -> Result<R, Error> {
        if method != ReflectMethod::GetOwnPropertyDescriptor || !matches!(value, R::RegExp { .. }) {
            target(self, value, method, site)?;
        }
        Ok(UNDEFINED)
    }
}

fn key(value: &R, site: Site<'_>) -> Result<PropertyKey, Error> {
    value.key().map_err(|_| Error::Unsupported {
        offset: site.offset,
        opcode: "op_call",
    })
}

fn target<'a>(
    runtime: &Runtime<'_>,
    value: &'a R,
    method: ReflectMethod,
    site: Site<'_>,
) -> Result<&'a ObjectRef, Error> {
    match value {
        R::Object(object) => Ok(object),
        _ => Err(runtime.throw_type_error(
            &format!(
                "Reflect.{} requires the first argument be an object",
                method.name()
            ),
            site,
        )),
    }
}

fn boolean(value: bool) -> R {
    Word::from_bool(value).into()
}

/// Runs a Reflect function over the shared object space.
pub(crate) fn call(
    method: ReflectMethod,
    args: &[R],
    runtime: &Runtime<'_>,
    site: Site<'_>,
) -> Result<R, Error> {
    if let R::Object(proxy) = argument(args, 0)
        && proxy.is_proxy()
    {
        return proxy.reflect_proxy(method, args, site);
    }
    if method == ReflectMethod::DefineProperty {
        return define_property::define_reflect(runtime, args, site);
    }
    if method == ReflectMethod::GetOwnPropertyDescriptor {
        // Reflect rejects primitive targets before converting the key. RegExp
        // values are objects with separate storage handled by get_own.
        let value = argument(args, 0);
        if !matches!(value, R::RegExp { .. }) {
            target(runtime, value, method, site)?;
        }
        return define_property::get_own(runtime, args, site);
    }
    if method == ReflectMethod::OwnKeys {
        let object = target(runtime, argument(args, 0), method, site)?;
        // The list of own properties of the namespace is shorter than the
        // engine's, as `Object.getOwnPropertyNames` refuses.
        if object.wasm_is_partial() {
            return Err(runtime.unsupported(site));
        }
        // The elements of a typed array come first, as for Object.getOwnPropertyNames.
        let keys = define_property::own_keys(runtime, argument(args, 0), site)?;
        return define_property::array_of_keys(runtime, &keys, site);
    }
    let object = target(runtime, argument(args, 0), method, site)?;
    let realm = runtime.realm();
    let space = &realm.space;
    let access_error = |error| match error {
        crate::objects::ObjError::UnsupportedProxy => super::proxy::unsupported(),
        crate::objects::ObjError::ScriptAccessor { .. } => realm.accessor_call(error, true),
        _ => define_property::fail(runtime, error, site),
    };
    match method {
        ReflectMethod::Get => {
            let property = key(argument(args, 1), site)?;
            if let Some(units) = property.as_string()
                && let Some(value) = object.typed_get(units)?
            {
                return Ok(value);
            }
            if let Some(proxy) = object.prototype_proxy_before(&property)? {
                let receiver = args.get(2).cloned();
                let receiver = receiver.unwrap_or_else(|| R::Object(object.clone()));
                return proxy.reflect_get_through(property, receiver);
            }
            let receiver = match args.get(2) {
                Some(value) => realm.store(value.clone()).map_err(|_| Error::Heap)?,
                None => object.0.id,
            };
            let value = space
                .get(object.0.id, &property, receiver)
                .map_err(access_error)?;
            realm.load(value).map_err(|_| Error::Heap)
        }
        ReflectMethod::Has => {
            let property = key(argument(args, 1), site)?;
            if let Some(proxy) = object.has_proxy(&property)? {
                return proxy.proxy_query(property, false, false, true);
            }
            let found = space
                .has_property(object.0.id, &property)
                .map_err(|error| define_property::fail(runtime, error, site))?;
            Ok(boolean(found))
        }
        ReflectMethod::Set => {
            if object.is_wasm_gc() {
                return Err(runtime.throw_type_error(gc_object::SET, site));
            }
            let property = key(argument(args, 1), site)?;
            // A namespace's [[Set]] is false without reading the binding,
            // which may be uninitialized or in an unevaluated module.
            if space
                .is_module_namespace(object.0.id)
                .map_err(|_| Error::Heap)?
            {
                return Ok(boolean(false));
            }
            let value_arg = argument(args, 2).clone();
            // The stored argument may still be an unrooted string cell.
            let receiver_arg = args
                .get(3)
                .cloned()
                .unwrap_or_else(|| R::Object(object.clone()));
            let primitive_receiver = super::Realm::value_is_primitive_receiver(&receiver_arg);
            let receiver = realm.store_with(receiver_arg, false)?;
            // Array length is the one indexed store whose ordinary value is
            // converted before the descriptor write. Primitive strings can be
            // converted without running user code; object hooks still need a
            // VM continuation and stay explicitly unsupported.
            let value_arg = if receiver == object.0.id
                && object.is_array().map_err(|_| Error::Heap)?
                && property == PropertyKey::from("length")
                && !matches!(value_arg, R::Object(_) | R::RegExp { .. })
            {
                R::Scalar(Word::from_number_purified(value_arg.try_to_number()?))
            } else {
                value_arg
            };
            let value = realm.store(value_arg).map_err(|_| Error::Heap)?;
            if receiver != object.0.id
                && let Some(outcome) =
                    realm.typed_set_with_receiver(object.0.id, &property, value, receiver)?
            {
                return Ok(boolean(outcome));
            }
            if receiver == object.0.id && object.typed_put(&property, &realm.load(value)?, false)? {
                return Ok(boolean(true));
            }
            if receiver == object.0.id
                && let Some(stored) = object.set_past_string_characters(&property, value, false)?
            {
                return Ok(boolean(stored));
            }
            if !object.is_typed()
                && (space.has_proxies()
                    || !object.is_array().map_err(|_| Error::Heap)? && !object.is_arguments())
                && space
                    .get_own_property(object.0.id, &property)
                    .map_err(|_| Error::Heap)?
                    .is_none()
            {
                let mut cursor = space
                    .get_prototype_of(object.0.id)
                    .map_err(|_| Error::Heap)?;
                while let Some(step) = cursor {
                    let R::Object(prototype) = realm.load(step)? else {
                        break;
                    };
                    if prototype.is_proxy() {
                        // Without a `set` trap the proxy forwards [[Set]] to
                        // its target with the original receiver. With a trap
                        // it must run through the suspendable proxy path.
                        let mut owner = prototype.clone();
                        let mut trapped = false;
                        loop {
                            if !owner.is_proxy() {
                                break;
                            }
                            let Some(slots) = realm
                                .space
                                .proxy_slots(owner.identity())
                                .map_err(|_| Error::Heap)?
                            else {
                                break;
                            };
                            if slots.handler == Value::NULL
                                || realm
                                    .space
                                    .has_property(slots.handler, &"set".into())
                                    .unwrap_or(true)
                            {
                                trapped = true;
                                break;
                            }
                            let R::Object(inner) = realm.load(slots.target)? else {
                                break;
                            };
                            owner = inner;
                        }
                        if !trapped {
                            return space
                                .set_with_receiver(
                                    owner.identity(),
                                    &property,
                                    value,
                                    receiver,
                                    primitive_receiver,
                                )
                                .map(boolean)
                                .map_err(access_error);
                        }
                        return prototype
                            .proxy_set_reflect_with_receiver(
                                property.clone(),
                                realm.load(value)?,
                                realm.load(receiver)?,
                                false,
                            )
                            .map(boolean);
                    }
                    // A namespace answers the store itself, without a read.
                    if space.is_module_namespace(step).map_err(|_| Error::Heap)?
                        || space
                            .get_own_property(step, &property)
                            .map_err(|_| Error::Heap)?
                            .is_some()
                    {
                        break;
                    }
                    cursor = space.get_prototype_of(step).map_err(|_| Error::Heap)?;
                }
            }
            match space.set_with_receiver(
                object.0.id,
                &property,
                value,
                receiver,
                primitive_receiver,
            ) {
                Err(crate::objects::ObjError::ProxyReceiver) => {
                    if primitive_receiver {
                        return Ok(boolean(false));
                    }
                    realm.root(receiver)?.receiver_write(
                        object.0.id,
                        property,
                        realm.load(value)?,
                        false,
                    )
                }
                other => Ok(boolean(other.map_err(access_error)?)),
            }
        }
        ReflectMethod::DeleteProperty => {
            if object.is_wasm_gc() {
                return Err(runtime.throw_type_error(gc_object::DELETE, site));
            }
            let property = key(argument(args, 1), site)?;
            let result = space
                .delete(object.0.id, &property)
                .map_err(|error| define_property::fail(runtime, error, site))?;
            Ok(boolean(result))
        }
        ReflectMethod::GetPrototypeOf => {
            let proto = space
                .get_prototype_of(object.0.id)
                .map_err(|error| define_property::fail(runtime, error, site))?;
            match proto {
                Some(proto) => realm.load(proto).map_err(|_| Error::Heap),
                None => Ok(Word::NULL.into()),
            }
        }
        ReflectMethod::SetPrototypeOf => {
            let proto = match argument(args, 1) {
                R::Object(proto) => Some(proto.0.id),
                R::Scalar(word) if word.is_null() => None,
                _ => {
                    return Err(runtime.throw_type_error(
                        "Reflect.setPrototypeOf requires the second argument be either an object or null",
                        site,
                    ));
                }
            };
            if object.is_wasm_gc() {
                return Ok(boolean(false));
            }
            // `Object.prototype` has an immutable prototype.
            let refusal = runtime
                .realm()
                .change_prototype(object.0.id, proto)
                .map_err(|error| define_property::fail(runtime, error, site))?;
            Ok(boolean(refusal.is_none()))
        }
        ReflectMethod::IsExtensible => {
            let result = space
                .is_extensible(object.0.id)
                .map_err(|error| define_property::fail(runtime, error, site))?;
            Ok(boolean(result))
        }
        ReflectMethod::PreventExtensions => {
            if object.is_wasm_gc() {
                return Err(runtime.throw_type_error(gc_object::PREVENT, site));
            }
            if object.typed_cannot_prevent_extensions() {
                return Ok(boolean(false));
            }
            let result = space
                .prevent_extensions(object.0.id)
                .map_err(|error| define_property::fail(runtime, error, site))?;
            Ok(boolean(result))
        }
        ReflectMethod::OwnKeys
        | ReflectMethod::GetOwnPropertyDescriptor
        | ReflectMethod::DefineProperty => unreachable!(),
    }
}

impl Runtime<'_> {
    /// Whether `Reflect.set` must convert an object value before an array
    /// length write. The compiler runs that ToNumber in the VM so valueOf and
    /// toString hooks and their side effects remain observable.
    pub(crate) fn reflect_set_needs_element(&self, args: &[R]) -> Result<R, Error> {
        let (Some(R::Object(target)), Some(key), Some(R::Object(_))) =
            (args.first(), args.get(1), args.get(2))
        else {
            return Ok(Word::FALSE.into());
        };
        let receiver = match args.get(3) {
            Some(R::Object(receiver)) => receiver,
            Some(_) => return Ok(Word::FALSE.into()),
            None => target,
        };
        Ok(Word::from_bool(target.reflect_set_converts(&key.key()?, receiver)?).into())
    }

    /// Whether `Reflect.set` writes an array `length` from an object value.
    pub(crate) fn reflect_set_needs_number(&self, args: &[R]) -> Result<R, Error> {
        let Some(R::Object(target)) = args.first() else {
            return Ok(Word::FALSE.into());
        };
        let mut current = target.clone();
        loop {
            if current.is_proxy() {
                let Some(slots) = self
                    .realm
                    .space
                    .proxy_slots(current.identity())
                    .map_err(|_| Error::Heap)?
                else {
                    break;
                };
                if slots.handler == Value::NULL {
                    return Ok(Word::FALSE.into());
                }
                if self
                    .realm
                    .space
                    .has_property(slots.handler, &"set".into())
                    .unwrap_or(true)
                {
                    return Ok(Word::FALSE.into());
                }
                let R::Object(inner) = self.realm.load(slots.target)? else {
                    return Ok(Word::FALSE.into());
                };
                current = inner;
                continue;
            }
            break;
        }
        if !current.is_array().map_err(|_| Error::Heap)? {
            return Ok(Word::FALSE.into());
        }
        let Some(key) = args.get(1).and_then(R::as_utf16) else {
            return Ok(Word::FALSE.into());
        };
        if !key.iter().copied().eq("length".encode_utf16()) {
            return Ok(Word::FALSE.into());
        }
        let mut receiver_is_target = match args.get(3) {
            None => true,
            Some(R::Object(receiver)) => receiver == target,
            Some(_) => false,
        };
        if !receiver_is_target {
            // The receiver may be a proxy whose own-definition path forwards
            // to the same array. Its defineProperty trap, when present, still
            // observes the original value, so only an untrapped chain counts.
            if let Some(R::Object(mut receiver)) = args.get(3).cloned() {
                loop {
                    if receiver == *target {
                        receiver_is_target = true;
                        break;
                    }
                    if !receiver.is_proxy() {
                        break;
                    }
                    let Some(slots) = self
                        .realm
                        .space
                        .proxy_slots(receiver.identity())
                        .map_err(|_| Error::Heap)?
                    else {
                        break;
                    };
                    if slots.handler == Value::NULL
                        || self
                            .realm
                            .space
                            .has_property(slots.handler, &"defineProperty".into())
                            .unwrap_or(true)
                    {
                        break;
                    }
                    let R::Object(inner) = self.realm.load(slots.target)? else {
                        break;
                    };
                    receiver = inner;
                }
            }
        }
        if !receiver_is_target {
            return Ok(Word::FALSE.into());
        }
        Ok(Word::from_bool(matches!(args.get(2), Some(R::Object(_) | R::RegExp { .. }))).into())
    }
}
