// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit Source/JavaScriptCore/runtime/ProxyObject.cpp.
// See ../../WEBKIT-LICENSES.

use super::{
    Completion, Error, Keys, Kind, ObjError, ObjectRef, R, Runtime, Site, Trap, Word, unsupported,
};
use crate::interpreter::object::{ObjectMethod as Object, ReflectMethod as Reflect, reflect_call};

fn prototype(value: &R) -> bool {
    matches!(value, R::Object(_)) || value.as_scalar().is_some_and(Word::is_null)
}

impl ObjectRef {
    pub(in crate::interpreter::object) fn proxy_object_method(
        &self,
        method: Object,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        let op = match method {
            Object::HasOwn | Object::GetOwnPropertyDescriptor => {
                return self.proxy_descriptor(
                    args,
                    if method == Object::HasOwn {
                        super::descriptor::Query::Has
                    } else {
                        super::descriptor::Query::Descriptor
                    },
                    site,
                );
            }
            Object::DefineProperty => return self.proxy_define(args, true, site),
            Object::GetOwnPropertyNames => return self.proxy_keys(Keys::Names),
            Object::GetOwnPropertySymbols => return self.proxy_keys(Keys::Symbols),
            Object::GetPrototypeOf => Reflect::GetPrototypeOf,
            Object::SetPrototypeOf => Reflect::SetPrototypeOf,
            Object::IsExtensible => Reflect::IsExtensible,
            Object::PreventExtensions => Reflect::PreventExtensions,
            _ => return Err(unsupported()),
        };
        self.proxy_meta(op, args, Some(method), site)
    }

    pub(super) fn proxy_meta(
        &self,
        op: Reflect,
        args: &[R],
        object: Option<Object>,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let runtime = Runtime::new(&self.0.realm);
        if op == Reflect::GetPrototypeOf {
            let mut current = self.clone();
            for _ in 0..super::MAX_PROXY_CHAIN {
                let target = current.prepare(Kind::GetPrototype, vec![], true)?;
                if !target.is_proxy() {
                    let forwarded = [R::Object(target)];
                    return if let Some(method) = object {
                        runtime.object_method(method, &forwarded, site)
                    } else {
                        reflect_call(op, &forwarded, &runtime, site)
                    };
                }
                current = target;
            }
            return Err(Error::StackOverflow);
        }
        if op == Reflect::SetPrototypeOf {
            let Some(proto) = args.get(1).filter(|v| prototype(v)) else {
                return Err(runtime.throw_type_error(if object.is_some(){"Prototype value can only be an object or null"}else{"Reflect.setPrototypeOf requires the second argument be either an object or null"},site));
            };
            // Installing another proxy on an ordinary prototype chain needs
            // proxy dispatch inside the ordinary lookup loop.
            if matches!(proto,R::Object(o) if o.is_proxy()) {
                return Err(unsupported());
            }
            let outer = object.map(|_| R::Object(self.clone()));
            let mut current = self.clone();
            for _ in 0..super::MAX_PROXY_CHAIN {
                let kind = Kind::SetPrototype {
                    object: object.is_some(),
                    result: outer.clone().map(Box::new),
                };
                let target = current.prepare(kind, vec![proto.clone()], true)?;
                if !target.is_proxy() {
                    let forwarded = [R::Object(target), proto.clone()];
                    return if let Some(method) = object {
                        runtime.object_method(method, &forwarded, site)?;
                        Ok(outer.unwrap_or_else(|| R::Object(self.clone())))
                    } else {
                        reflect_call(op, &forwarded, &runtime, site)
                    };
                }
                current = target;
            }
            return Err(Error::StackOverflow);
        }
        if op == Reflect::IsExtensible {
            let mut current = self.clone();
            for _ in 0..super::MAX_PROXY_CHAIN {
                let target = current.prepare(Kind::IsExtensible, vec![], true)?;
                if !target.is_proxy() {
                    let forwarded = [R::Object(target)];
                    return if let Some(method) = object {
                        runtime.object_method(method, &forwarded, site)
                    } else {
                        reflect_call(op, &forwarded, &runtime, site)
                    };
                }
                current = target;
            }
            return Err(Error::StackOverflow);
        }
        if op == Reflect::PreventExtensions {
            let outer = object.map(|_| R::Object(self.clone()));
            let mut current = self.clone();
            for _ in 0..super::MAX_PROXY_CHAIN {
                let kind = Kind::PreventExtensions {
                    object: object.is_some(),
                    result: outer.clone().map(Box::new),
                };
                let target = current.prepare(kind, vec![], true)?;
                if !target.is_proxy() {
                    let forwarded = [R::Object(target)];
                    return if let Some(method) = object {
                        runtime.object_method(method, &forwarded, site)?;
                        Ok(outer.unwrap_or_else(|| R::Object(self.clone())))
                    } else {
                        reflect_call(op, &forwarded, &runtime, site)
                    };
                }
                current = target;
            }
            return Err(Error::StackOverflow);
        }
        Err(unsupported())
    }
}

impl Trap {
    pub(super) fn finish_meta(&self, result: R) -> Completion {
        let success = result.truthy();
        let mutator = |object: bool, outer: Option<&R>| {
            Ok(Ok(if object {
                outer
                    .cloned()
                    .unwrap_or_else(|| R::Object(self.proxy.clone()))
            } else {
                Word::from_bool(success).into()
            }))
        };
        match self.kind {
            Kind::IsExtensible => {
                if self.extensible()? != success {
                    return self.fail(if success {
                        "Proxy object's 'isExtensible' trap returned true when the target is non-extensible. It should have returned false"
                    }else{
                        "Proxy object's 'isExtensible' trap returned false when the target is extensible. It should have returned true"
                    });
                }
                Ok(Ok(Word::from_bool(success).into()))
            }
            Kind::PreventExtensions { object, ref result } => {
                if success && self.extensible()? {
                    return self.fail("Proxy's 'preventExtensions' trap returned true even though its target is extensible. It should have returned false");
                }
                if !success && object {
                    return self.fail("Unable to prevent extension in Object.preventExtensions");
                }
                mutator(object, result.as_deref())
            }
            Kind::GetPrototype => {
                if !prototype(&result) {
                    return self.fail("Proxy handler's 'getPrototypeOf' trap should either return an object or null");
                }
                if !self.extensible()? && !self.same_prototype(&result)? {
                    return self.fail("Proxy's 'getPrototypeOf' trap for a non-extensible target should return the same value as the target's prototype");
                }
                Ok(Ok(result))
            }
            Kind::SetPrototype { object, ref result } => {
                if !success && object {
                    return self.fail("Proxy 'setPrototypeOf' returned false indicating it could not set the prototype value. The operation was expected to succeed");
                }
                if success && !self.extensible()? && !self.same_prototype(&self.args[0])? {
                    return self.fail("Proxy 'setPrototypeOf' trap returned true when its target is non-extensible and the new prototype value is not the same as the current prototype value. It should have returned false");
                }
                Ok(Ok(if object {
                    result
                        .as_deref()
                        .cloned()
                        .unwrap_or_else(|| R::Object(self.proxy.clone()))
                } else {
                    Word::from_bool(success).into()
                }))
            }
            _ => Err(unsupported()),
        }
    }

    fn same_prototype(&self, value: &R) -> Result<bool, Error> {
        if self.target.is_proxy() {
            let proto = self.target_prototype()?;
            return Ok(proto.object().ok().map(ObjectRef::identity)
                == value.object().ok().map(ObjectRef::identity));
        }
        let proto = self
            .target
            .0
            .realm
            .space
            .get_prototype_of(self.target.identity())
            .map_err(|error| match error {
                ObjError::UnsupportedProxy => unsupported(),
                _ => Error::Heap,
            })?;
        Ok(proto == value.object().ok().map(ObjectRef::identity))
    }
}
