// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit Source/JavaScriptCore/runtime/ProxyObject.cpp.
// Reflect.apply follows WebKit Source/JavaScriptCore/builtins/ReflectObject.js.
// See ../../WEBKIT-LICENSES.

use super::{Error, Kind, ObjectRef, R, Runtime, Site, Trap};
use crate::interpreter::object::{BuiltinFrame, CollectionFunction, HostConstructor};

impl ObjectRef {
    /// Only use the target for intrinsic lookup when no script can
    /// intercept that lookup. Never invoke a handler getter speculatively.
    pub(in crate::interpreter::object) fn untrapped(
        &self,
        name: &str,
    ) -> Result<Option<Self>, Error> {
        let (target, handler) = self.live_slots()?;
        let realm = &self.0.realm;
        if realm
            .space
            .has_property(handler, &name.into())
            .map_err(|_| Error::Heap)?
        {
            return Ok(None);
        }
        Ok(Some(realm.root(target)?))
    }

    /// Callability and constructibility are fixed at creation and survive
    /// revocation. Only dispatch consults the live handler.
    pub(in crate::interpreter) fn proxy_callable(&self, construct: bool) -> bool {
        let realm = &self.0.realm;
        let mut current = self.clone();
        loop {
            let Ok(Some(slots)) = realm.space.proxy_slots(current.identity()) else {
                return false;
            };
            let target = slots.target;
            if realm
                .bound_functions
                .borrow()
                .get(&target)
                .is_some_and(|b| !construct || b.constructible)
                || realm
                    .callbacks
                    .borrow()
                    .get(&target)
                    .is_some_and(|info| !construct || info.constructible)
                || realm
                    .host_constructors
                    .borrow()
                    .get(&target)
                    .is_some_and(|kind| {
                        matches!(
                            kind,
                            HostConstructor::Collection(_)
                                | HostConstructor::Object
                                | HostConstructor::Error(_)
                                | HostConstructor::WeakReference(_)
                                | HostConstructor::Disposable(_)
                        ) || kind.dynamic_function_prefix().is_some()
                            || !construct
                                && (kind.is_object_intrinsic()
                                    || matches!(
                                        kind,
                                        HostConstructor::Builtin(BuiltinFrame::Math(_))
                                    ))
                    })
                || (!construct
                    && matches!(
                        realm.collection_functions.borrow().get(&target),
                        Some((
                            _,
                            CollectionFunction::Method(_) | CollectionFunction::IsArray
                        ))
                    ))
            {
                return true;
            }
            let Ok(target) = realm.root(target) else {
                return false;
            };
            if !target.is_proxy() {
                return false;
            }
            current = target;
        }
    }

    pub(in crate::interpreter) fn proxy_call(
        &self,
        construct: bool,
        receiver: &R,
        args: &[R],
        budget: &mut usize,
        offset: usize,
    ) -> Result<ObjectRef, Error> {
        let mut current = self.clone();
        loop {
            current.check_proxy()?;
            *budget = budget
                .checked_sub(args.len())
                .ok_or(Error::BudgetExceeded(offset))?;
            let list = Runtime::new(&current.0.realm).array(args.to_vec())?;
            // A construct instruction carries newTarget in its receiver word.
            let target = if construct {
                current.prepare(Kind::Construct, vec![list, receiver.clone()], false)?
            } else {
                current.prepare(Kind::Apply, vec![receiver.clone(), list], false)?
            };
            if target.is_proxy() {
                current = target;
                continue;
            }
            if target.is_bound()
                || target.host_constructor().is_some()
                || target.collection_function().is_some()
            {
                // Use the same continuation as a trap getter returning undefined.
                let forward = Trap {
                    proxy: current,
                    target: target.clone(),
                    kind: Kind::Forward(construct),
                    args: args.to_vec(),
                    lookup: None,
                };
                return Err(forward.schedule(target, receiver.clone(), true));
            }
            return Ok(target);
        }
    }
}

impl Runtime<'_> {
    pub(crate) fn reflect_apply_target(
        &self,
        args: &[R],
        construct: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        if construct {
            return Err(self.throw_type_error("Reflect.apply is not a constructor", site));
        }
        let Some(R::Object(target)) = args
            .first()
            .filter(|v| matches!(v,R::Object(o) if o.is_callback()))
        else {
            return Err(self.throw_type_error(
                "Reflect.apply requires the first argument be a function",
                site,
            ));
        };
        if !matches!(args.get(2), Some(R::Object(_))) {
            return Err(self.throw_type_error(
                "Reflect.apply requires the third argument be an object",
                site,
            ));
        }
        Ok(R::Object(target.clone()))
    }
}
