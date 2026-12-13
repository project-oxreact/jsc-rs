// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause. Adapted from WebKit
// Source/JavaScriptCore/runtime/{ProxyObject,ProxyConstructor}.cpp.
// See ../WEBKIT-LICENSES.

//! Direct construction and [[Get]] / [[Set]] for ordinary targets. A trap
//! suspends the property instruction just like a script accessor. Its return
//! is checked against the *current* target descriptor on the VM stack.

use super::{
    ClosureTrace, Error, ObjError, ObjectRef, PropertyKey, R, ReflectMethod, Runtime, Site, Value,
    Word, builtins,
};
use crate::interpreter::AccessorCall;
use crate::property::Property;

pub(super) fn unsupported() -> Error {
    Error::Unsupported {
        offset: 0,
        opcode: "Proxy operation",
    }
}

impl Runtime<'_> {
    pub(crate) fn revocable_proxy(&self, args: &[R], site: Site<'_>) -> Result<R, Error> {
        if args.len() < 2 {
            return Err(self.throw_type_error(
                "Proxy.revocable needs to be called with two arguments: the target and the handler",
                site,
            ));
        }
        let proxy = self.construct_proxy(args, true, site)?;
        let realm = self.realm();
        let revoke = realm.create(None)?;
        realm
            .space
            .install_revoker(revoke.object()?.identity(), proxy.object()?.identity())
            .map_err(|_| Error::Heap)?;
        for (key, value) in [("length", Word::from_u32(0).into()), ("name", R::text(""))] {
            realm.define_data(
                &revoke,
                R::text(key),
                value,
                crate::interpreter::FUNCTION_INFO_ATTRIBUTES,
                site.offset,
            )?;
        }
        let pair = realm.create(None)?;
        pair.object()?.put("proxy".into(), proxy, true, true)?;
        pair.object()?.put("revoke".into(), revoke, true, true)?;
        Ok(pair)
    }

    pub(crate) fn construct_proxy(
        &self,
        args: &[R],
        construct: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        if !construct {
            return Err(
                self.throw_type_error("calling Proxy constructor without new is invalid", site)
            );
        }
        let Some(R::Object(target)) = args.first() else {
            return Err(self.throw_type_error("A Proxy's 'target' should be an Object", site));
        };
        let Some(R::Object(handler)) = args.get(1) else {
            return Err(self.throw_type_error("A Proxy's 'handler' should be an Object", site));
        };
        if !target.ordinary_for_proxy() || !handler.ordinary_for_proxy() {
            return Err(self.unsupported(site));
        }
        let realm = self.realm();
        realm.collect()?;
        let proxy = realm
            .space
            .new_proxy(target.identity(), handler.identity())
            .map_err(|e| self.fail(e, site))?;
        realm.load(proxy)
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

    pub(crate) fn check_proxy(&self) -> Result<(), Error> {
        self.live_slots().map(drop)
    }

    fn live_slots(&self) -> Result<(Value, Value), Error> {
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

    fn ordinary_for_proxy(&self) -> bool {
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

    pub(super) fn proxy_set(&self, key: PropertyKey, value: R, strict: bool) -> Result<(), Error> {
        self.access(key, R::Object(self.clone()), Some(value), strict, false)
            .map(drop)
    }

    pub(super) fn reflect_proxy(&self, method: ReflectMethod, args: &[R]) -> Result<R, Error> {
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

    fn access(
        &self,
        key: PropertyKey,
        receiver: R,
        write: Option<R>,
        strict: bool,
        reflect: bool,
    ) -> Result<R, Error> {
        let realm = &self.0.realm;
        let space = &realm.space;
        let (target, handler) = self.live_slots()?;
        let name = if write.is_some() { "set" } else { "get" };
        // Look up the method anew, including inherited data properties.
        // Suspending an accessor on the handler would require a second
        // continuation before the trap itself, outside this slice.
        let method = space
            .get(handler, &name.into(), handler)
            .map_err(|_| unsupported())?;
        if method == Value::UNDEFINED || method == Value::NULL {
            let error = |error| match error {
                ObjError::ScriptAccessor { .. } => realm.accessor_call(error, reflect),
                ObjError::TypeError(message) => {
                    realm.refuse("TypeError", message);
                    Error::Property
                }
                ObjError::UnsupportedProxy => unsupported(),
                _ => Error::Heap,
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
            let this = realm.store(receiver)?;
            if let Some(input) = write {
                let value = realm.store_with(input, false)?;
                let ok = if strict {
                    space
                        .set_or_throw(target, &key, value, this)
                        .map_err(error)?;
                    true
                } else {
                    space.set(target, &key, value, this).map_err(error)?
                };
                return Ok(Word::from_bool(ok).into());
            }
            return realm.load(space.get(target, &key, this).map_err(error)?);
        }
        let function = match realm.load(method)? {
            R::Object(object) if object.callback_info().is_some() => object,
            R::Object(object) if object.is_callback() => return Err(unsupported()),
            _ => {
                realm.refuse(
                    "TypeError",
                    if write.is_some() {
                        "'set' property of a Proxy's handler should be callable"
                    } else {
                        "'get' property of a Proxy's handler should be callable"
                    },
                );
                return Err(Error::Property);
            }
        };
        let key = match key {
            PropertyKey::String(s) => R::String(s.into()),
            PropertyKey::Symbol(s) => realm.symbol_value(s)?.ok_or_else(unsupported)?,
        };
        let trap = Trap {
            target: realm.root(target)?,
            key,
            receiver,
            write: write.clone(),
            strict,
        };
        Err(Error::Accessor(Box::new(AccessorCall {
            function,
            receiver: realm.load(handler)?,
            argument: write,
            reflect,
            proxy: Some(Box::new(trap)),
        })))
    }
}

/// Retain independent values because trap parameters can be reassigned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::interpreter) struct Trap {
    target: ObjectRef,
    key: R,
    receiver: R,
    write: Option<R>,
    strict: bool,
}

impl Trap {
    pub(in crate::interpreter) fn arguments(&self) -> Vec<R> {
        let mut args = vec![R::Object(self.target.clone()), self.key.clone()];
        args.extend(self.write.iter().cloned());
        args.push(self.receiver.clone());
        args
    }

    pub(in crate::interpreter) fn trace(&self, trace: &mut ClosureTrace<'_>) {
        trace.register(&R::Object(self.target.clone()));
        trace.register(&self.receiver);
        if let Some(value) = &self.write {
            trace.register(value);
        }
    }

    // The inner result is the normal or throwing completion consumed by
    // op_ret. The outer result carries failures of the interpreter itself.
    pub(in crate::interpreter) fn finish(&self, result: R) -> Result<Result<R, R>, Error> {
        let realm = &self.target.0.realm;
        let fail = |msg: &str| Ok(Err(realm.exception("TypeError", R::text(msg))?));
        if self.write.is_some() && !result.truthy() {
            if self.strict {
                let key = match &self.key {
                    R::Symbol(symbol) => symbol.symbol_description().unwrap_or_default(),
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
        let own = realm
            .space
            .get_own_property(self.target.identity(), &self.key.key()?)
            .map_err(|_| Error::Heap)?;
        match own {
            Some(Property::Data {
                value,
                writable: false,
                configurable: false,
                ..
            }) => {
                let actual = self.write.as_ref().unwrap_or(&result);
                let expected = realm.load(value)?;
                if !(builtins::same_value(&expected, actual)
                    || (expected.is_string_like() && expected == *actual))
                {
                    return fail(if self.write.is_some() {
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
                if self.write.is_some() && set == Value::UNDEFINED {
                    return fail(
                        "Proxy handler's 'set' method on a non-configurable accessor property without a setter should return false",
                    );
                }
                if self.write.is_none()
                    && get == Value::UNDEFINED
                    && !result.as_scalar().is_some_and(Word::is_undefined)
                {
                    return fail(
                        "Proxy handler's 'get' result of a non-configurable accessor property without a getter should be undefined",
                    );
                }
            }
            _ => {}
        }
        Ok(Ok(if self.write.is_some() {
            Word::TRUE.into()
        } else {
            result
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
