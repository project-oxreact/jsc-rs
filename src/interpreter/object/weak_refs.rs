// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause. Prototype layout and diagnostics
// adapted from JavaScriptCore. See ../WEAK-REF-LICENSES.

use super::*;
use crate::property::Descriptor;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum WeakClass {
    Ref,
}

impl WeakClass {
    fn name(self) -> &'static str {
        match self {
            Self::Ref => "WeakRef",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum WeakOp {
    Validate(WeakClass),
    Construct(WeakClass),
    Deref,
    Release,
}

impl WeakOp {
    pub(super) fn length(self) -> u32 {
        match self {
            Self::Deref | Self::Release => 0,
            _ => 1,
        }
    }
}

pub(super) fn weak_key(key: &R) -> Option<Value> {
    match key {
        R::Object(o) => Some(o.identity()),
        R::Symbol(s) if s.symbol_key().is_none() => Some(s.identity()),
        _ => None,
    }
}

impl Realm {
    pub(super) fn install_weak_reference(
        self: &Rc<Self>,
        global: Value,
        object: Value,
        function: Value,
        kind: WeakClass,
    ) -> Result<Value, ObjError> {
        let name = kind.name();
        let constructor =
            self.dynamic_intrinsic(function, name, HostConstructor::WeakReference(kind))?;
        let proto = self.space.new_object(Some(object))?;
        let define = |owner, key: &str, value, mutable| {
            self.space.define_own_property(
                owner,
                &key.into(),
                &Descriptor::data(Some(value), Some(mutable), Some(false), Some(mutable)),
            )
        };
        define(global, name, constructor, true)?;
        define(constructor, "prototype", proto, false)?;
        let methods: &[(&str, WeakOp)] = match kind {
            WeakClass::Ref => &[("deref", WeakOp::Deref)],
        };
        for &(key, op) in methods {
            let f = self.dynamic_intrinsic(
                function,
                key,
                HostConstructor::Builtin(BuiltinFrame::WeakReference(op)),
            )?;
            define(proto, key, f, true)?;
        }
        define(proto, "constructor", constructor, true)?;
        self.define_tag(proto, name)?;
        Ok(proto)
    }

    // One counted root per target across all globals, independent of whether
    // any particular WeakRef survives to the end of the checkpoint.
    fn keep_object(&self, target: Value) -> Result<(), Error> {
        let mut kept = self.kept_objects.borrow_mut();
        if !kept.contains(&target) {
            self.space.vm().protect(target).map_err(|_| Error::Heap)?;
            kept.insert(target);
        }
        Ok(())
    }

    pub(in crate::interpreter) fn clear_kept_objects(&self) -> Result<(), Error> {
        for value in self.kept_objects.borrow_mut().drain() {
            self.space.vm().unprotect(value).map_err(|_| Error::Heap)?;
        }
        Ok(())
    }
}

impl Runtime<'_> {
    pub(in crate::interpreter) fn weak_call_error(&self, kind: WeakClass, site: Site<'_>) -> Error {
        self.throw_type_error(
            &format!("calling {} constructor without new is invalid", kind.name()),
            site,
        )
    }

    pub(crate) fn weak_reference(
        &self,
        op: WeakOp,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        let realm = self.realm();
        match op {
            WeakOp::Release => realm.clear_kept_objects()?,
            WeakOp::Validate(WeakClass::Ref) => {
                if weak_key(&args[0]).is_none() {
                    return Err(self.throw_type_error(
                        "First argument to WeakRef should be an object or a non-registered symbol",
                        site,
                    ));
                }
            }
            WeakOp::Construct(kind) => {
                realm.collect()?;
                let proto = match &args[2] {
                    R::Object(o) if o.is_proxy() => return Err(super::proxy::unsupported()),
                    R::Object(o) => o.identity(),
                    _ => match kind {
                        WeakClass::Ref => realm.constructor_roots(&args[1])?.weak_ref,
                    },
                };
                let id = match kind {
                    WeakClass::Ref => {
                        let target = weak_key(&args[0]).ok_or(Error::Heap)?;
                        let id = realm
                            .space
                            .new_weak_ref(proto, target.handle().ok_or(Error::Heap)?)
                            .map_err(|_| Error::Heap)?;
                        realm.keep_object(target)?;
                        id
                    }
                };
                return realm.load(id);
            }
            WeakOp::Deref => {
                let R::Object(receiver) = &args[0] else {
                    return Err(
                        self.throw_type_error("Called WeakRef function on non-object", site)
                    );
                };
                let target = realm
                    .space
                    .weak_ref_target(receiver.identity())
                    .map_err(|_| Error::Heap)?
                    .ok_or_else(|| {
                        self.throw_type_error(
                            "Called WeakRef function on a non-WeakRef object",
                            site,
                        )
                    })?;
                if target.is_cell() {
                    realm.keep_object(target)?;
                }
                return realm.load(target);
            }
        }
        Ok(Word::UNDEFINED.into())
    }
}
