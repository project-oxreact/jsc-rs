// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause. Prototype layout and diagnostics
// adapted from JavaScriptCore. See ../WEAK-COLLECTION-LICENSES.

use super::*;
use crate::property::Descriptor;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum WeakMethod {
    Delete,
    Get,
    Has,
    Set,
    Add,
}

impl WeakMethod {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Delete => "delete",
            Self::Get => "get",
            Self::Has => "has",
            Self::Set => "set",
            Self::Add => "add",
        }
    }

    pub(crate) fn length(self) -> u32 {
        match self {
            Self::Set => 2,
            _ => 1,
        }
    }
}

impl Realm {
    pub(super) fn weak_prototype(
        self: &Rc<Self>,
        object: Value,
        function: Value,
        kind: CollectionKind,
    ) -> Result<Value, ObjError> {
        use WeakMethod::*;
        let proto = self.space.new_object(Some(object))?;
        let methods: &[WeakMethod] = match kind {
            CollectionKind::Map => &[Delete, Get, Has, Set],
            CollectionKind::Set => &[Delete, Has, Add],
        };
        for &method in methods {
            let name = method.name();
            let frame = BuiltinFrame::WeakMethod(kind, method);
            let f = self.dynamic_intrinsic(function, name, HostConstructor::Builtin(frame))?;
            self.space.define_own_property(
                proto,
                &name.into(),
                &Descriptor::data(Some(f), Some(true), Some(false), Some(true)),
            )?;
        }
        self.define_tag(proto, CollectionConstructor::Weak(kind).name())?;
        Ok(proto)
    }
}

impl Runtime<'_> {
    pub(crate) fn weak_method(
        &self,
        kind: CollectionKind,
        method: WeakMethod,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        use WeakMethod::*;
        let realm = self.realm();
        let name = CollectionConstructor::Weak(kind).name();
        let R::Object(receiver) = &args[0] else {
            return Err(
                self.throw_type_error(&format!("Called {name} function on non-object"), site)
            );
        };
        let table = receiver.identity();
        if realm
            .space
            .weak_collection_kind(table)
            .map_err(|_| Error::Heap)?
            != Some(kind)
        {
            return Err(self.throw_type_error(
                &format!("Called {name} function on a non-{name} object"),
                site,
            ));
        }
        // Local and well-known symbols have an identity but no registry key.
        // Neither brand nor key validation performs a property lookup.
        let key = match &args[1] {
            R::Object(o) => Some(o),
            R::Symbol(s) if s.symbol_key().is_none() => Some(s),
            _ => None,
        };
        let Some(key) = key else {
            return match method {
                Delete | Has => Ok(Word::FALSE.into()),
                Get => Ok(Word::UNDEFINED.into()),
                Set | Add => Err(self.throw_type_error(
                    match kind {
                        CollectionKind::Map => {
                            "WeakMap keys must be objects or non-registered symbols"
                        }
                        CollectionKind::Set => {
                            "WeakSet values must be objects or non-registered symbols"
                        }
                    },
                    site,
                )),
            };
        };
        let key = key.identity().handle().ok_or(Error::Heap)?;
        match method {
            Delete => {
                let removed = realm
                    .space
                    .weak_collection_delete(table, key)
                    .map_err(|_| Error::Heap)?;
                Ok(Word::from_bool(removed).into())
            }
            Get | Has => {
                let value = realm
                    .space
                    .weak_collection_get(table, key)
                    .map_err(|_| Error::Heap)?;
                if method == Has {
                    return Ok(Word::from_bool(value.is_some()).into());
                }
                realm.load(value.unwrap_or(Value::UNDEFINED))
            }
            Set | Add => {
                let value = if method == Set {
                    realm.store(args[2].clone())?
                } else {
                    Value::UNDEFINED
                };
                if !realm
                    .space
                    .weak_collection_set(table, key, value)
                    .map_err(|_| Error::Heap)?
                {
                    return Err(self.throw_range_error("Out of memory", site));
                }
                Ok(args[0].clone())
            }
        }
    }
}
