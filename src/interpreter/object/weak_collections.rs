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
    GetOrInsert,
    GetOrInsertComputed,
}

impl WeakMethod {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Delete => "delete",
            Self::Get => "get",
            Self::Has => "has",
            Self::Set => "set",
            Self::Add => "add",
            Self::GetOrInsert => "getOrInsert",
            Self::GetOrInsertComputed => "getOrInsertComputed",
        }
    }

    pub(crate) fn length(self) -> u32 {
        match self {
            Self::Set | Self::GetOrInsert | Self::GetOrInsertComputed => 2,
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
            CollectionKind::Map => &[Delete, Get, Has, Set, GetOrInsert, GetOrInsertComputed],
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
                Set | Add | GetOrInsert | GetOrInsertComputed => Err(self.throw_type_error(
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
            // The computed method uses this operation as its preflight.
            // Validate in receiver, key, callback order even for a hit.
            // Bytecode invokes the callback only on a miss, then does a
            // fresh set because the callback can mutate the table.
            GetOrInsertComputed => {
                if !matches!(&args[2],R::Object(o) if o.is_callable()?) {
                    return Err(self.throw_type_error("WeakMap.prototype.getOrInsertComputed requires the callback argument to be callable.",site));
                }
                Ok(args[1].clone())
            }
            Set | Add | GetOrInsert => {
                if method == GetOrInsert
                    && let Some(value) = realm
                        .space
                        .weak_collection_get(table, key)
                        .map_err(|_| Error::Heap)?
                {
                    return realm.load(value);
                }
                let value = if method != Add {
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
                Ok(if method == GetOrInsert {
                    args[2].clone()
                } else {
                    args[0].clone()
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::heap::CollectionScope;

    // The VM walks closure environments separately from the heap. A
    // protected register in a retired frame isn't necessarily a live key.
    #[test]
    fn weak_keys_release_suspended_frames_only_after_discovery() {
        let realm = Rc::new(Realm::default());
        let proto = realm.prototypes().unwrap().weak_map;
        let table = realm
            .space
            .new_weak_collection(Some(proto), CollectionKind::Map)
            .unwrap();
        let map = realm.load(table).unwrap();
        let key = realm.new_symbol(None, None).unwrap();
        let R::Symbol(ref symbol) = key else {
            unreachable!()
        };
        let middle = realm.create(None).unwrap();
        let mid = middle.object().unwrap().identity();
        let generator = realm.create(None).unwrap();
        let id = generator.object().unwrap().identity();
        realm
            .generators
            .borrow_mut()
            .insert(id, GeneratorState::Suspended(42));
        let owner = realm.create(None).unwrap();
        realm
            .space
            .create_data_property(
                owner.object().unwrap().identity(),
                &PropertyKey::symbol(symbol.symbol_id().unwrap()),
                Value::TRUE,
            )
            .unwrap();
        realm
            .space
            .create_data_property(id, &"cycle".into(), owner.object().unwrap().identity())
            .unwrap();
        for (k, v) in [(symbol.identity(), mid), (mid, id)] {
            assert!(
                realm
                    .space
                    .weak_collection_set(table, k.handle().unwrap(), v)
                    .unwrap()
            );
        }
        drop(middle);
        drop(generator);

        let mut frames = Vec::new();
        let mut trace = ClosureTrace::new(&realm);
        trace.register(&map);
        trace.follow(&mut frames).unwrap();
        assert!(frames.is_empty());
        // A symbol used only as a property name is a strong edge too.
        trace.register(&owner);
        trace.follow(&mut frames).unwrap();
        assert_eq!(frames, [42]);
        // A key in a live register may precede its table.
        let mut reverse = ClosureTrace::new(&realm);
        frames.clear();
        reverse.register(&key);
        reverse.follow(&mut frames).unwrap();
        reverse.register(&map);
        reverse.follow(&mut frames).unwrap();
        assert_eq!(frames, [42]);

        let runtime = Runtime::new(&realm);
        drop(key);
        runtime.collect_garbage(CollectionScope::Full).unwrap();
        assert!(realm.space.vm().is_live(id).unwrap());
        drop(owner);
        runtime.collect_garbage(CollectionScope::Full).unwrap();
        assert!(realm.space.vm().is_live(table).unwrap());
        assert!(!realm.space.vm().is_live(id).unwrap());
        assert!(!realm.space.vm().is_live(mid).unwrap());
    }
}
