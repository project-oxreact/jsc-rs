// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause. Intrinsic layout and diagnostics
// adapted from JavaScriptCore. See ../../compiler/DISPOSABLE-LICENSES.

use super::*;
use crate::{interpreter::WellKnown, property::Descriptor};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum StackMethod {
    Construct,
    Adopt,
    Defer,
    Dispose,
    Disposed,
    Move,
    Use,
}

impl StackMethod {
    pub(crate) fn length(self) -> u32 {
        match self {
            Self::Adopt => 2,
            Self::Use | Self::Defer => 1,
            _ => 0,
        }
    }

    pub(crate) fn name(self, asynchronous: bool) -> &'static str {
        match self {
            Self::Construct if asynchronous => "AsyncDisposableStack",
            Self::Construct => "DisposableStack",
            Self::Adopt => "adopt",
            Self::Defer => "defer",
            Self::Dispose if asynchronous => "disposeAsync",
            Self::Dispose => "dispose",
            Self::Disposed => "get disposed",
            Self::Move => "move",
            Self::Use => "use",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum StackOp {
    Access(bool, StackMethod),
    Push { adopt: bool },
    Nonempty,
    Receiver,
    Method,
    Adopt,
    Pop,
}

#[derive(Clone, Copy)]
pub(super) struct Record {
    value: Value,
    method: Value,
    fallback: bool,
    adopt: bool,
}

// A capability has a separate identity. In particular, a use() getter
// can move the stack while its original capability is in a VM register.
// Both objects trace heap handles only, including cycles via callbacks.
pub(super) enum Slot {
    Owner {
        asynchronous: bool,
        capability: Rc<Cell<Option<Value>>>,
    },
    Records(Rc<RefCell<Vec<Record>>>),
}

impl Realm {
    pub(super) fn install_disposable(
        self: &Rc<Self>,
        global: Value,
        object: Value,
        function: Value,
        asynchronous: bool,
    ) -> Result<Value, ObjError> {
        use StackMethod::*;
        let name = Construct.name(asynchronous);
        let constructor =
            self.dynamic_intrinsic(function, name, HostConstructor::Disposable(asynchronous))?;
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
        let last = if asynchronous {
            [Move, Use]
        } else {
            [Use, Move]
        };
        for method in [Adopt, Defer, Dispose, Disposed].into_iter().chain(last) {
            let key = method.name(asynchronous);
            let f = self.dynamic_intrinsic(
                function,
                key,
                HostConstructor::Builtin(BuiltinFrame::Disposable(asynchronous, method)),
            )?;
            if method == Disposed {
                self.space.define_own_property(
                    proto,
                    &"disposed".into(),
                    &Descriptor::accessor(Some(f), None, Some(false), Some(true)),
                )?;
            } else {
                define(proto, key, f, true)?;
            }
            if method == Dispose {
                let symbol = if asynchronous {
                    WellKnown::AsyncDispose
                } else {
                    WellKnown::Dispose
                };
                self.space.define_own_property(
                    proto,
                    &self.well_known_key(symbol)?,
                    &Descriptor::data(Some(f), Some(true), Some(false), Some(true)),
                )?;
            }
        }
        define(proto, "constructor", constructor, true)?;
        self.define_tag(proto, name)?;
        Ok(proto)
    }

    fn capability(&self) -> Result<Value, Error> {
        let id = self.space.new_object(None).map_err(|_| Error::Heap)?;
        let records = Rc::new(RefCell::new(Vec::<Record>::new()));
        let edges = records.clone();
        self.space
            .set_edge_source(
                id,
                Rc::new(move |visit| {
                    for r in edges.borrow().iter() {
                        visit(r.value);
                        visit(r.method);
                    }
                }),
            )
            .map_err(|_| Error::Heap)?;
        self.disposable_slots
            .borrow_mut()
            .insert(id, Slot::Records(records));
        Ok(id)
    }

    fn disposable(
        self: &Rc<Self>,
        proto: Value,
        asynchronous: bool,
        records: Value,
    ) -> Result<R, Error> {
        let id = self
            .space
            .new_object(Some(proto))
            .map_err(|_| Error::Heap)?;
        let capability = Rc::new(Cell::new(Some(records)));
        let edges = capability.clone();
        self.space
            .set_edge_source(
                id,
                Rc::new(move |visit| {
                    if let Some(records) = edges.get() {
                        visit(records);
                    }
                }),
            )
            .map_err(|_| Error::Heap)?;
        self.disposable_slots.borrow_mut().insert(
            id,
            Slot::Owner {
                asynchronous,
                capability,
            },
        );
        self.load(id)
    }
}

impl Runtime<'_> {
    pub(in crate::interpreter) fn stack_call_error(
        &self,
        asynchronous: bool,
        site: Site<'_>,
    ) -> Error {
        let name = StackMethod::Construct.name(asynchronous);
        self.throw_type_error(
            &format!("calling {name} constructor without new is invalid"),
            site,
        )
    }

    pub(crate) fn stack_op(&self, op: StackOp, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let realm = self.realm();
        let owner = &args[0];
        if let StackOp::Access(asynchronous, method) = op {
            return self.stack_access(asynchronous, method, args, site);
        }
        let records = match realm
            .disposable_slots
            .borrow()
            .get(&owner.object()?.identity())
        {
            Some(Slot::Records(records)) => records.clone(),
            _ => return Err(Error::Property),
        };
        if let StackOp::Push { adopt } = op {
            realm.collect()?;
            let value = realm.store_with(args[1].clone(), false)?;
            let method = realm.store_with(args[2].clone(), false)?;
            let fallback = args[3].as_scalar() == Some(Word::TRUE);
            records.borrow_mut().push(Record {
                value,
                method,
                fallback,
                adopt,
            });
            return Ok(Word::UNDEFINED.into());
        }
        if op == StackOp::Nonempty {
            return Ok(Word::from_bool(!records.borrow().is_empty()).into());
        }
        let record = *records.borrow().last().ok_or(Error::Property)?;
        match op {
            StackOp::Receiver => realm.load(record.value),
            StackOp::Method => realm.load(record.method),
            StackOp::Adopt => Ok(Word::from_bool(record.adopt).into()),
            StackOp::Pop => {
                records.borrow_mut().pop();
                Ok(Word::from_bool(record.fallback).into())
            }
            _ => unreachable!(),
        }
    }

    fn stack_access(
        &self,
        asynchronous: bool,
        method: StackMethod,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        use StackMethod::*;
        let realm = self.realm();
        let owner = &args[0];
        if method == Construct {
            realm.collect()?;
            let prototype = match &args[1] {
                R::Object(o) if o.is_proxy() => return Err(super::proxy::unsupported()),
                R::Object(o) => o.identity(),
                _ => realm.constructor_roots(owner)?.disposable_prototypes[asynchronous as usize],
            };
            return realm.disposable(prototype, asynchronous, realm.capability()?);
        }
        let slot = owner.object().ok().and_then(|o| {
            match realm.disposable_slots.borrow().get(&o.identity()) {
                Some(Slot::Owner {
                    asynchronous: brand,
                    capability,
                }) if *brand == asynchronous => Some(capability.clone()),
                _ => None,
            }
        });
        let class = Construct.name(asynchronous);
        let name = if method == Disposed {
            "disposed getter"
        } else {
            method.name(asynchronous)
        };
        let Some(slot) = slot else {
            // Both native disposed getters use the same receiver spelling.
            let required = if method == Disposed {
                "DisposableStack"
            } else {
                class
            };
            return Err(self.throw_type_error(
                &format!("{class}.prototype.{name} requires that |this| be a {required} object"),
                site,
            ));
        };
        if method == Disposed {
            return Ok(Word::from_bool(slot.get().is_none()).into());
        }
        let Some(id) = slot.get() else {
            if method == Dispose {
                return Ok(Word::UNDEFINED.into());
            }
            return Err(self.throw_error(
                "ReferenceError",
                &format!(
                    "{class}.prototype.{name} requires that |this| be a pending {class} object"
                ),
                site,
            ));
        };
        if method == Move {
            realm.collect()?;
            let proto = realm.prototypes()?.disposable_prototypes[asynchronous as usize];
            let new_owner = realm.disposable(proto, asynchronous, id)?;
            slot.set(None);
            return Ok(new_owner);
        }
        let result = realm.load(id)?;
        if method == Dispose {
            slot.set(None);
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::heap::CollectionScope;
    #[test]
    fn resource_edges_live_only_as_long_as_the_owner() {
        let realm = Rc::new(Realm::default());
        let proto = realm.prototypes().unwrap().disposable_prototypes[0];
        let runtime = Runtime::new(&realm);
        let records = realm.capability().unwrap();
        let stack = realm.disposable(proto, false, records).unwrap();
        let id = stack.object().unwrap().identity();
        let resource = realm.create(None).unwrap();
        let target = resource.object().unwrap().identity();
        // Simulate a callback retaining the owner through the resource.
        realm
            .space
            .create_data_property(target, &"owner".into(), id)
            .unwrap();
        runtime
            .stack_op(
                StackOp::Push { adopt: false },
                &[
                    realm.load(records).unwrap(),
                    resource,
                    stack.clone(),
                    Word::FALSE.into(),
                ],
                Site {
                    offset: 0,
                    text: &[],
                },
            )
            .unwrap();
        runtime.collect_garbage(CollectionScope::Full).unwrap();
        assert!(realm.space.vm().is_live(target).unwrap());
        drop(stack);
        runtime.collect_garbage(CollectionScope::Full).unwrap();
        for value in [target, id, records] {
            assert!(!realm.disposable_slots.borrow().contains_key(&value));
            assert!(!realm.space.vm().is_live(value).unwrap_or(false));
        }
    }
}
