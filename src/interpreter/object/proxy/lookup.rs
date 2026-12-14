// SPDX-License-Identifier: BSD-3-Clause
//! A getter on the handler runs before trap invocation. Capture the handler
//! and target before calling it, even if it revokes the proxy. Never repeat
//! the lookup or walk a mutable handler again to recover the method.

use super::descriptor::{Define, Query};
use super::{Completion, Error, Kind, ObjectRef, R, Runtime, Site, Trap, Word, unsupported};
use crate::interpreter::AccessorCall;
use crate::interpreter::object::{ReflectMethod as Reflect, reflect_call};

impl Trap {
    pub(super) fn invoke(self, method: R, handler: ObjectRef, reflect: bool) -> Error {
        match method {
            R::Object(f)
                if f.is_bound()
                    || f.callback_info().is_some()
                    || (f.is_proxy() && f.proxy_callable(false))
                    || f.host_constructor()
                        .is_some_and(|kind| kind.is_object_intrinsic())
                    || f.collection_function().is_some_and(|(_, cf)| {
                        matches!(
                            cf,
                            super::super::CollectionFunction::NumberStatic(_)
                                | super::super::CollectionFunction::BigIntStatic(_)
                        ) || matches!(
                            cf,
                            super::super::CollectionFunction::PrimitivePrototype(method)
                                if method.is_numeric()
                        )
                    }) =>
            {
                self.schedule(f, R::Object(handler), reflect)
            }
            R::Object(f) if f.is_callback() => unsupported(),
            _ => {
                self.target
                    .0
                    .realm
                    .refuse("TypeError", self.kind.method().1);
                Error::Property
            }
        }
    }

    pub(super) fn schedule(self, function: ObjectRef, receiver: R, reflect: bool) -> Error {
        let argument = match &self.kind {
            Kind::Set(_) => Some(self.args[1].clone()),
            Kind::Receiver { value, .. } => Some((**value).clone()),
            Kind::Define(Define::Write(_), _) => Some(self.args[1].clone()),
            _ => None,
        };
        Error::Accessor(Box::new(AccessorCall {
            function,
            receiver,
            argument,
            reflect,
            proxy: Some(Box::new(self)),
        }))
    }

    pub(in crate::interpreter) fn forwards_construct(&self) -> bool {
        self.kind == Kind::Forward(true)
    }

    pub(super) fn forward(mut self, budget: &mut usize, offset: usize) -> Completion {
        let realm = &self.target.0.realm;
        let runtime = Runtime::new(realm);
        let site = Site { offset, text: &[] };
        let reflect = |method| reflect_call(method, &self.arguments(), &runtime, site);
        let result = match self.kind {
            Kind::Get => self.target.forward_access(
                self.args[0].key()?,
                self.args[1].clone(),
                None,
                false,
                true,
            )?,
            Kind::Set(strict) => self.target.forward_access(
                self.args[0].key()?,
                self.args[2].clone(),
                Some(self.args[1].clone()),
                strict,
                true,
            )?,
            Kind::Has => reflect(Reflect::Has)?,
            Kind::Delete(strict) => {
                let ok = self.target.delete(self.args[0].key()?)?;
                if !ok && strict {
                    return self.fail("Unable to delete property.");
                }
                Word::from_bool(ok).into()
            }
            Kind::OwnKeys(keys) => keys.filter(&self.target, self.target.visible_keys()?)?,
            Kind::AccessDescriptor(ref check) => {
                return self.check_access(check, self.current(None)?);
            }
            Kind::Descriptor(Query::Descriptor) => reflect(Reflect::GetOwnPropertyDescriptor)?,
            Kind::Descriptor(query) | Kind::ClassQuery(query) => {
                let prop = realm
                    .space
                    .get_own_property(self.target.identity(), &self.args[0].key()?)
                    .map_err(|_| Error::Heap)?;
                Word::from_bool(prop.is_some_and(|p| query == Query::Has || p.enumerable())).into()
            }
            Kind::Receiver { ref value, strict } => {
                let prop = realm
                    .space
                    .get_own_property(self.target.identity(), &self.args[0].key()?)
                    .map_err(|_| Error::Heap)?;
                self.proxy.define_write(
                    self.args[0].clone(),
                    (**value).clone(),
                    prop.map(|p| p.writable() == Some(true)),
                    Define::Write(strict),
                )?
            }
            Kind::Define(mode, _) => {
                let status = reflect(Reflect::DefineProperty)?;
                if !status.truthy() && mode != Define::Reflect && mode != Define::Write(false) {
                    return self.fail("Attempted to assign to readonly property.");
                }
                if mode == Define::Object {
                    R::Object(self.proxy.clone())
                } else {
                    status
                }
            }
            Kind::DefineNested {
                mode,
                result: ref outer,
                ..
            } => {
                let status = reflect(Reflect::DefineProperty)?;
                if !status.truthy() && mode != Define::Reflect && mode != Define::Write(false) {
                    return self.fail("Attempted to assign to readonly property.");
                }
                if mode == Define::Object {
                    (**outer).clone()
                } else {
                    status
                }
            }
            Kind::GetPrototype => reflect(Reflect::GetPrototypeOf)?,
            Kind::IsExtensible => reflect(Reflect::IsExtensible)?,
            Kind::SetPrototype { object, ref result } => {
                let outer = result.as_deref().cloned();
                if matches!(&self.args[0],R::Object(obj) if obj.is_proxy()) {
                    return Err(unsupported());
                }
                let status = reflect(Reflect::SetPrototypeOf)?;
                if object {
                    if !status.truthy() {
                        return self.fail("Cannot set prototype of a non-extensible object");
                    }
                    outer.unwrap_or_else(|| R::Object(self.proxy.clone()))
                } else {
                    status
                }
            }
            Kind::PreventExtensions { object, ref result } => {
                let outer = result.as_deref().cloned();
                let status = reflect(Reflect::PreventExtensions)?;
                if object {
                    if !status.truthy() {
                        return self.fail("Cannot set prototype of a non-extensible object");
                    }
                    outer.unwrap_or_else(|| R::Object(self.proxy.clone()))
                } else {
                    status
                }
            }
            Kind::Apply | Kind::Construct => {
                let construct = self.kind == Kind::Construct;
                let (list, receiver) = if construct { (0, 1) } else { (1, 0) };
                let receiver = self.args[receiver].clone();
                self.args = realm.apply_arguments(self.args[list].clone(), offset, budget)?;
                self.kind = Kind::Forward(construct);
                let target = self.target.clone();
                return Err(self.schedule(target, receiver, true));
            }
            Kind::Forward(_) => return Err(Error::Heap),
            Kind::DescriptorExtensible(_) => return Err(unsupported()),
        };
        Ok(Ok(result))
    }
}
