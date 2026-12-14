// SPDX-License-Identifier: BSD-3-Clause
//! Observable Promise chaining. A species lookup or then getter can call
//! script. Keep their continuations on the VM and the callbacks they expose
//! in traced heap slots.

use super::*;
use crate::interpreter::WellKnown;

pub(super) enum Chain {
    Then(R, R),
    Finally(R),
}

impl Chain {
    pub(super) fn trace(&self, mark: &mut impl FnMut(&R)) {
        match self {
            Self::Then(a, b) => {
                mark(a);
                mark(b);
            }
            Self::Finally(f) => mark(f),
        }
    }
}

pub(super) enum Chaining {
    Species(R, Chain),
    Invoke(R, Vec<R>),
    Dispatch(R, R),
    Cleaned(R, Outcome),
    Restore(Outcome),
}

impl Chaining {
    pub(super) fn trace(&self, mark: &mut impl FnMut(&R)) {
        match self {
            Self::Species(source, chain) => {
                mark(source);
                chain.trace(mark);
            }
            Self::Invoke(source, args) => {
                mark(source);
                args.iter().for_each(mark);
            }
            Self::Dispatch(a, b) | Self::Cleaned(a, Ok(b) | Err(b)) => {
                mark(a);
                mark(b);
            }
            Self::Restore(Ok(v) | Err(v)) => mark(v),
        }
    }
}

impl Tasks {
    pub(super) fn chain(
        &mut self,
        realm: &Rc<Realm>,
        source: R,
        chain: Chain,
    ) -> Result<(), Error> {
        if !matches!(source, R::Object(_)) && matches!(chain, Chain::Finally(_)) {
            return self.fail(realm, "|this| is not an object");
        }
        if matches!(chain, Chain::Then(..)) && !source.object().is_ok_and(|o| o.is_promise()) {
            return self.fail(realm, "|this| is not a Promise");
        }
        if let Chain::Finally(callback) = &chain
            && realm.plain_promise(&source)?
        {
            let child = realm.new_promise()?;
            let target = child.object()?.identity();
            let reaction = if callable(callback) {
                Reaction::Finally {
                    target,
                    callback: handler_id(callback),
                }
            } else {
                Reaction::Forward(target)
            };
            self.attach(realm, source, reaction)?;
            self.finish(Ok(child));
            return Ok(());
        }
        self.constructor(realm, source, ConstructorUse::Chain(chain))
    }

    pub(super) fn species(
        &mut self,
        realm: &Rc<Realm>,
        source: R,
        chain: Chain,
        constructor: R,
    ) -> Result<(), Error> {
        let after = After::Chaining(Chaining::Species(source, chain));
        if constructor.as_scalar().is_some_and(Word::is_undefined) {
            return self.complete(realm, after, Ok(UNDEFINED));
        }
        if !matches!(constructor, R::Object(_)) {
            return self.fail(realm, "|this|.constructor is not an Object or undefined");
        }
        let key = Runtime::new(realm).well_known_symbol(WellKnown::Species)?;
        self.read_property(realm, realm.read_property(&constructor, &key), after)
    }

    pub(super) fn attach_then(
        &mut self,
        realm: &Rc<Realm>,
        source: R,
        target: R,
        pair: Option<[Value; 2]>,
        fulfilled: R,
        rejected: R,
    ) -> Result<(), Error> {
        let combinator = matches!(
            self.after.as_slice(),
            [.., After::Iterate(_, Phase::Chained)]
                | [
                    ..,
                    After::Iterate(_, Phase::Chained),
                    After::RestoreGlobal(_)
                ]
        );
        let reaction = Reaction::Then {
            combinator,
            target: target.object()?.identity(),
            pair,
            fulfilled: handler_id(&fulfilled),
            rejected: handler_id(&rejected),
        };
        self.attach(realm, source, reaction)?;
        self.finish(Ok(target));
        Ok(())
    }

    pub(super) fn invoke_then(
        &mut self,
        realm: &Rc<Realm>,
        source: R,
        args: Vec<R>,
    ) -> Result<(), Error> {
        if !matches!(source, R::Object(_)) {
            return self.fail(realm, "|this| is not an object");
        }
        let then = realm.read_property(&source, &R::text("then"));
        self.read_property(realm, then, After::Chaining(Chaining::Invoke(source, args)))
    }

    pub(super) fn chaining(
        &mut self,
        realm: &Rc<Realm>,
        action: Chaining,
        result: Outcome,
    ) -> Result<(), Error> {
        if let Chaining::Dispatch(resolve, reject) = action {
            let (f, value) = match result {
                Ok(v) => (resolve, v),
                Err(e) => (reject, e),
            };
            self.call(f, UNDEFINED, vec![value], After::Return(UNDEFINED));
            return Ok(());
        }
        let value = match result {
            Ok(value) => value,
            Err(reason) => {
                self.finish(Err(reason));
                return Ok(());
            }
        };
        match action {
            Chaining::Dispatch(..) => unreachable!(),
            Chaining::Species(source, chain) => {
                let constructor = if value.as_scalar().is_some_and(Word::is_undefined_or_null) {
                    Runtime::new(realm).promise_constructor()?
                } else {
                    value
                };
                let intrinsic = capability::intrinsic(&constructor);
                if !intrinsic && !capability::script_constructor(&constructor)? {
                    return self.fail(
                        realm,
                        "|this|.constructor[Symbol.species] is not a constructor",
                    );
                }
                match chain {
                    Chain::Then(a, b) if intrinsic => self.attach_then(
                        realm,
                        source,
                        realm.construct_promise(&constructor)?,
                        None,
                        a,
                        b,
                    ),
                    Chain::Then(a, b) => {
                        self.new_capability(realm, constructor, Purpose::Then(source, a, b))
                    }
                    Chain::Finally(callback) => {
                        let args = if callable(&callback) {
                            let constructor = constructor.object()?.identity();
                            let callback = handler_id(&callback);
                            let wrap = |rejected| {
                                realm.promise_callback(Function::Cleanup {
                                    constructor,
                                    callback,
                                    rejected,
                                })
                            };
                            vec![wrap(false)?, wrap(true)?]
                        } else {
                            vec![callback.clone(), callback]
                        };
                        self.invoke_then(realm, source, args)
                    }
                }
            }
            Chaining::Invoke(receiver, args) => {
                if !callable(&value) {
                    return self.fail(realm, "|this|.then is not a function");
                }
                self.next = Some(Step::Call {
                    function: value,
                    receiver,
                    args: CallArgs::from_vec(args),
                    construct: false,
                });
                Ok(())
            }
            Chaining::Cleaned(constructor, original) => {
                // PromiseResolve uses the captured constructor directly. It
                // does not read that constructor's public resolve method.
                self.after
                    .push(After::Chaining(Chaining::Restore(original)));
                self.intrinsic(realm, Function::Resolve, constructor, &[value], false)
            }
            Chaining::Restore(original) => {
                let rejected = original.is_err();
                let result = realm.promise_result(original.unwrap_or_else(|v| v))?;
                let thunk = realm.promise_callback(Function::Restore { result, rejected })?;
                self.invoke_then(realm, value, vec![thunk, UNDEFINED])
            }
        }
    }
}
