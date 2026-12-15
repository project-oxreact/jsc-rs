// SPDX-License-Identifier: BSD-3-Clause
//! A getter on the handler runs before trap invocation. Capture the handler
//! and target before calling it, even if it revokes the proxy. Never repeat
//! the lookup or walk a mutable handler again to recover the method.

use super::descriptor::{Define, Query};
use super::{Completion, Error, Kind, ObjectRef, R, Runtime, Site, Trap, Word, unsupported};
use crate::interpreter::AccessorCall;
use crate::interpreter::object::{ReflectMethod as Reflect, reflect_call};
use std::cell::Cell;

/// Each proxy handler adds a native `[[Get]]` below the lookup it serves.
const MAX_HANDLER_DEPTH: usize = 128;

thread_local! {
    static HANDLER_DEPTH: Cell<usize> = const { Cell::new(0) };
}

impl Trap {
    /// A handler that is itself a proxy runs its own `[[Get]]` for the trap
    /// method, which may suspend in a script frame before this trap resumes.
    pub(super) fn through_handler(
        mut self,
        handler: ObjectRef,
        name: &str,
        reflect: bool,
    ) -> Result<ObjectRef, Error> {
        let depth = HANDLER_DEPTH.get();
        if depth == MAX_HANDLER_DEPTH {
            return Err(Error::StackOverflow);
        }
        HANDLER_DEPTH.set(depth + 1);
        let method = handler.proxy_get_with_receiver(name.into(), R::Object(handler.clone()));
        HANDLER_DEPTH.set(depth);
        match method {
            Ok(method) if method.as_scalar().is_some_and(Word::is_undefined_or_null) => {
                Ok(self.target)
            }
            Ok(method) => Err(self.invoke(method, handler, reflect)),
            Err(Error::Accessor(call)) => {
                self.lookup = Some(handler);
                Err(self.wait(call, reflect))
            }
            Err(error) => Err(error),
        }
    }

    /// Queue this trap behind the script call its lookup suspended on. The
    /// outermost caller's destination kind still applies.
    pub(super) fn wait(self, mut call: Box<AccessorCall>, reflect: bool) -> Error {
        if let Some(first) = &mut call.proxy {
            first.last_mut().then = Some(Box::new(self));
        } else {
            call.proxy = Some(Box::new(Trap {
                proxy: self.proxy.clone(),
                lookup: None,
                target: self.target.clone(),
                kind: Kind::Resume,
                args: vec![],
                then: Some(Box::new(self)),
                checking: None,
                class: false,
            }));
        }
        call.reflect = reflect;
        Error::Accessor(call)
    }

    pub(super) fn resolved(
        &self,
        status: R,
        value: Option<R>,
        refusal: Option<&'static str>,
    ) -> Completion {
        if let Some(message) = refusal
            && !status.truthy()
        {
            return self.fail(message);
        }
        Ok(Ok(value.unwrap_or(status)))
    }

    /// Finish a forwarded operation now, or after the proxy target's trap.
    fn resolve_after(
        &self,
        status: Result<R, Error>,
        value: Option<R>,
        refusal: Option<&'static str>,
    ) -> Completion {
        match status {
            Ok(status) => self.resolved(status, value, refusal),
            Err(Error::Accessor(call)) => {
                let reflect = call.reflect;
                let rest = Trap {
                    proxy: self.proxy.clone(),
                    lookup: None,
                    target: self.target.clone(),
                    kind: Kind::Resolve {
                        value: value.map(Box::new),
                        refusal,
                    },
                    args: vec![],
                    then: None,
                    checking: None,
                    class: self.class,
                };
                Err(rest.wait(call, reflect))
            }
            Err(error) => Err(error),
        }
    }

    /// Keep this trap pending when its function is a proxy: the result of
    /// that proxy's `apply` trap is this trap's result.
    pub(in crate::interpreter) fn queue(
        self,
        next: Box<AccessorCall>,
        reflect: bool,
    ) -> Box<AccessorCall> {
        match self.wait(next, reflect) {
            Error::Accessor(call) => call,
            _ => unreachable!("waiting keeps the accessor call"),
        }
    }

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
            replay: None,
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
        // The target may be a proxy, which runs its own traps.
        let nested = self.target.is_proxy();
        let access = |key, receiver, write, strict| {
            if nested {
                self.target.access(key, receiver, write, strict, true)
            } else {
                self.target
                    .forward_access(key, receiver, write, strict, true)
            }
        };
        let result = match self.kind {
            Kind::Get => access(self.args[0].key()?, self.args[1].clone(), None, false)?,
            Kind::Set(strict) => access(
                self.args[0].key()?,
                self.args[2].clone(),
                Some(self.args[1].clone()),
                strict,
            )?,
            Kind::Has => reflect(Reflect::Has)?,
            Kind::Delete(strict) => {
                let key = self.args[0].key()?;
                let status = if nested {
                    self.target.proxy_query(key, true, false, true)
                } else {
                    self.target.delete(key).map(|ok| Word::from_bool(ok).into())
                };
                let refusal = strict.then_some("Unable to delete property.");
                return self.resolve_after(status, None, refusal);
            }
            Kind::OwnKeys(keys) if nested => self.target.proxy_keys(keys)?,
            Kind::OwnKeys(keys) => keys.filter(&self.target, self.target.visible_keys()?)?,
            Kind::Descriptor(Query::Descriptor) => reflect(Reflect::GetOwnPropertyDescriptor)?,
            Kind::Descriptor(query) if nested => self.target.proxy_descriptor(
                &[R::Object(self.target.clone()), self.args[0].clone()],
                query,
                site,
            )?,
            Kind::Descriptor(query) | Kind::ClassQuery(query) => {
                let prop = realm
                    .space
                    .get_own_property(self.target.identity(), &self.args[0].key()?)
                    .map_err(|error| super::forwarded(realm, error))?;
                Word::from_bool(prop.is_some_and(|p| query == Query::Has || p.enumerable())).into()
            }
            Kind::Receiver { ref value, strict } => {
                let target = if nested {
                    self.proxy.resolve(&self.target, &self.kind, &self.args)?
                } else {
                    self.target.clone()
                };
                let prop = realm
                    .space
                    .get_own_property(target.identity(), &self.args[0].key()?)
                    .map_err(|_| Error::Heap)?;
                self.proxy.define_write(
                    self.args[0].clone(),
                    (**value).clone(),
                    prop.map(|p| p.writable() == Some(true)),
                    Define::Write(strict),
                )?
            }
            Kind::Define(mode, _) => {
                let refusal = (mode != Define::Reflect && mode != Define::Write(false))
                    .then_some("Attempted to assign to readonly property.");
                let value = (mode == Define::Object).then(|| R::Object(self.proxy.clone()));
                return self.resolve_after(reflect(Reflect::DefineProperty), value, refusal);
            }
            Kind::DefineNested {
                mode,
                result: ref outer,
                ..
            } => {
                let refusal = (mode != Define::Reflect && mode != Define::Write(false))
                    .then_some("Attempted to assign to readonly property.");
                let value = (mode == Define::Object).then(|| (**outer).clone());
                return self.resolve_after(reflect(Reflect::DefineProperty), value, refusal);
            }
            Kind::GetPrototype => reflect(Reflect::GetPrototypeOf)?,
            Kind::IsExtensible => reflect(Reflect::IsExtensible)?,
            Kind::SetPrototype { object, ref result } => {
                let outer = result.as_deref().cloned();
                let refusal = object.then_some("Cannot set prototype of a non-extensible object");
                let value = object.then(|| outer.unwrap_or_else(|| R::Object(self.proxy.clone())));
                return self.resolve_after(reflect(Reflect::SetPrototypeOf), value, refusal);
            }
            Kind::PreventExtensions { object, ref result } => {
                let outer = result.as_deref().cloned();
                let refusal = object.then_some("Cannot set prototype of a non-extensible object");
                let value = object.then(|| outer.unwrap_or_else(|| R::Object(self.proxy.clone())));
                return self.resolve_after(reflect(Reflect::PreventExtensions), value, refusal);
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
            Kind::Forward(_) | Kind::Resume | Kind::Resolve { .. } | Kind::Convert(_) => {
                return Err(Error::Heap);
            }
        };
        Ok(Ok(result))
    }
}
