// SPDX-License-Identifier: BSD-3-Clause
//! NewPromiseCapability runs a constructor synchronously, on the script
//! stack. An executor may escape that call, so it owns the two heap handles
//! and the continuation keeps the executor alive until construction ends.

use super::*;
use crate::objects::promise::Combinator;

pub(super) enum Purpose {
    Record,
    Then(R, R, R),
    Combine(Combinator, R, R),
    Settle(Outcome),
}

impl Purpose {
    pub(super) fn trace(&self, mark: &mut impl FnMut(&R)) {
        match self {
            Self::Record => {}
            Self::Then(source, fulfilled, rejected) => {
                mark(source);
                mark(fulfilled);
                mark(rejected);
            }
            Self::Combine(_, constructor, source) => {
                mark(constructor);
                mark(source);
            }
            Self::Settle(Ok(v) | Err(v)) => mark(v),
        }
    }
}

pub(super) fn intrinsic(value: &R) -> bool {
    matches!(
        value.object().ok().and_then(|o| o.promise_function()),
        Some(Function::Constructor)
    )
}

// Do not conflate a non-constructible callable (a catchable TypeError)
// with a real constructor whose host or proxy call path is unavailable.
pub(super) fn script_constructor(value: &R) -> Result<bool, Error> {
    let Ok(object) = value.object() else {
        return Ok(false);
    };
    if object.proxy_callable(true)
        || object.host_constructor().is_some_and(|kind| {
            !matches!(
                kind,
                HostConstructor::Eval
                    | HostConstructor::EvalScript
                    | HostConstructor::Load
                    | HostConstructor::CreateGlobalObject
                    | HostConstructor::CreateRealm
                    | HostConstructor::Builtin(_)
                    | HostConstructor::IsView
                    | HostConstructor::FunctionPrototype
                    | HostConstructor::ProxyRevocable
            )
        })
    {
        return Err(Error::Unsupported {
            offset: 0,
            opcode: "native or proxy promise capability constructor",
        });
    }
    Ok(object.bound_constructor()
        || object
            .callback_info()
            .is_some_and(|info| info.constructible))
}

impl Tasks {
    pub(super) fn static_result(
        &mut self,
        realm: &Rc<Realm>,
        constructor: R,
        result: Outcome,
    ) -> Result<(), Error> {
        // Avoid allocating resolving functions that cannot escape.
        if intrinsic(&constructor) {
            let target = realm.construct_promise(&constructor)?;
            self.after.push(After::Return(target.clone()));
            return self.complete(realm, After::Handler(target), result);
        }
        self.new_capability(realm, constructor, Purpose::Settle(result))
    }

    pub(super) fn new_capability(
        &mut self,
        realm: &Rc<Realm>,
        constructor: R,
        purpose: Purpose,
    ) -> Result<(), Error> {
        if intrinsic(&constructor) {
            let target = realm.construct_promise(&constructor)?;
            let pair = realm.resolvers(&target, &Rc::new(Cell::new(false)))?;
            return self.use_capability(realm, purpose, target, pair);
        }
        if !script_constructor(&constructor)? {
            return self.fail(realm, "argument is not a constructor");
        }
        let executor = realm.promise_callback(Function::CapabilityExecutor(Rc::new(Cell::new(
            [Value::UNDEFINED; 2],
        ))))?;
        self.after
            .push(After::Capability(executor.clone(), purpose));
        self.next = Some(Step::Call {
            function: constructor.clone(),
            receiver: constructor,
            args: vec![executor],
            construct: true,
        });
        Ok(())
    }

    pub(super) fn constructed(
        &mut self,
        realm: &Rc<Realm>,
        executor: R,
        purpose: Purpose,
        result: Outcome,
    ) -> Result<(), Error> {
        let target = match result {
            Ok(value) => value,
            Err(reason) => {
                self.finish(Err(reason));
                return Ok(());
            }
        };
        let Some(Function::CapabilityExecutor(slots)) = executor.object()?.promise_function()
        else {
            return Err(Error::Heap);
        };
        let [resolve, reject] = slots.get();
        let resolve = realm.promise_value(resolve)?;
        let reject = realm.promise_value(reject)?;
        if !callable(&resolve) {
            return self.fail(realm, "executor did not take a resolve function");
        }
        if !callable(&reject) {
            return self.fail(realm, "executor did not take a reject function");
        }
        self.use_capability(realm, purpose, target, [resolve, reject])
    }

    fn use_capability(
        &mut self,
        realm: &Rc<Realm>,
        purpose: Purpose,
        target: R,
        pair: [R; 2],
    ) -> Result<(), Error> {
        match purpose {
            Purpose::Combine(kind, constructor, source) => {
                return Iteration::combine(self, realm, kind, constructor, source, target, pair);
            }
            Purpose::Then(source, fulfilled, rejected) => {
                let pair = [pair[0].object()?.identity(), pair[1].object()?.identity()];
                return self.attach_then(realm, source, target, Some(pair), fulfilled, rejected);
            }
            Purpose::Record => {
                let record = realm.create(None)?;
                for (key, value) in ["resolve", "reject", "promise"]
                    .into_iter()
                    .zip(pair.into_iter().chain([target]))
                {
                    iteration::put(realm, &record, R::text(key), value)?;
                }
                self.finish(Ok(record));
            }
            Purpose::Settle(result) => {
                let handler = pair[usize::from(result.is_err())].clone();
                self.call(
                    handler,
                    UNDEFINED,
                    vec![result.unwrap_or_else(|v| v)],
                    After::Return(target),
                );
            }
        }
        Ok(())
    }
}
