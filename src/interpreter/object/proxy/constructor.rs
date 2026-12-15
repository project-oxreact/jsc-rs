// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit Source/JavaScriptCore/runtime/ProxyConstructor.cpp.
// See ../../WEBKIT-LICENSES.

use super::{Error, ObjError, R, Runtime, Site, Value, Word};
use crate::interpreter::object::{HostConstructor, Realm};
use crate::property::Descriptor;
use std::rc::Rc;

impl Realm {
    pub(in crate::interpreter::object) fn install_proxy_constructor(
        self: &Rc<Self>,
        global: Value,
        object: Value,
    ) -> Result<(), ObjError> {
        let mut holder = global;
        for (name, kind) in [
            ("Proxy", HostConstructor::Proxy),
            ("revocable", HostConstructor::ProxyRevocable),
        ] {
            let function = self.space.new_object(Some(object))?;
            self.host_constructors.borrow_mut().insert(function, kind);
            for (key, value) in [
                ("length", Value::number(2.0)),
                ("name", self.prototype_string(name)?),
            ] {
                self.space.define_own_property(
                    function,
                    &key.into(),
                    &Descriptor::data(Some(value), Some(false), Some(false), Some(true)),
                )?;
            }
            self.space.define_own_property(
                holder,
                &name.into(),
                &Descriptor::data(Some(function), Some(true), Some(false), Some(true)),
            )?;
            holder = function;
        }
        Ok(())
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
            .set_prototype_of(
                revoke.object()?.identity(),
                Some(realm.prototypes()?.function_prototype),
            )
            .map_err(|_| Error::Heap)?;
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
        let supported = |object: &super::ObjectRef| {
            object.ordinary_for_proxy()
                || object.has_array_storage()
                || object.callback_info().is_some()
                || object.is_proxy()
                || object.is_wasm()
        };
        let collection_target = target.collection_kind().is_some()
            || matches!(
                target.host_constructor(),
                Some(HostConstructor::Collection(_))
            )
            || target.collection_function().is_some();
        let intrinsic_callable = target
            .host_constructor()
            .is_some_and(HostConstructor::proxy_callable_intrinsic);
        // Exotic objects can still forward ordinary properties; operations
        // that need their internal slots keep the target's own brand checks
        // and may refuse explicitly.
        let exotic_target = target.date_value().is_some()
            || target.is_regexp()
            || target.is_arguments()
            || target.is_symbol_wrapper()
            || target.is_array_buffer()
            || target.is_typed_view();
        // A Map, Set or array iterator's state is an internal slot, not a
        // forwarded property. Ordinary properties still forward, and the
        // iterator methods keep their brand check, so a proxy receiver is
        // rejected by `next` instead of being mistaken for the real iterator.
        let iterator_target = target.is_array_iterator() || target.is_collection_iterator();
        if !(supported(target)
            || collection_target
            || intrinsic_callable
            || exotic_target
            || iterator_target
            || target.is_wasm()
            || target.is_bound()
            || target.is_proxy())
            || !(supported(handler) || handler.host_constructor().is_some())
        {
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
