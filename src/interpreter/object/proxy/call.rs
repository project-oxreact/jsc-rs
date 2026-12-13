// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit Source/JavaScriptCore/runtime/ProxyObject.cpp.
// Reflect.apply follows WebKit Source/JavaScriptCore/builtins/ReflectObject.js.
// See ../../WEBKIT-LICENSES.

use super::{Error, Kind, ObjectRef, R, Runtime, Site};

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
        let Ok(Some(slots)) = realm.space.proxy_slots(self.identity()) else {
            return false;
        };
        realm
            .callbacks
            .borrow()
            .get(&slots.target)
            .is_some_and(|info| !construct || info.constructible)
    }

    pub(in crate::interpreter) fn proxy_call(
        &self,
        construct: bool,
        receiver: &R,
        args: &[R],
        budget: &mut usize,
        offset: usize,
    ) -> Result<ObjectRef, Error> {
        self.check_proxy()?;
        *budget = budget
            .checked_sub(args.len())
            .ok_or(Error::BudgetExceeded(offset))?;
        let list = Runtime::new(&self.0.realm).array(args.to_vec())?;
        // A construct instruction carries newTarget in its receiver word.
        if construct {
            self.prepare(Kind::Construct, vec![list, receiver.clone()], false)
        } else {
            self.prepare(Kind::Apply, vec![receiver.clone(), list], false)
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
