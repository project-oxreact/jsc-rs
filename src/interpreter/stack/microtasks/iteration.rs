// SPDX-License-Identifier: BSD-3-Clause
//! A synchronous iterator may run arbitrary script at each property access.
//! Resume on the VM's continuation stack, without draining the job queue or
//! recursively calling Rust. Each transition consumes the shared budget.

mod message;
use super::combinators::Combination;
use super::*;
use crate::interpreter::{
    AGGREGATE_ERROR, FIELD_ATTRIBUTES, METHOD_ATTRIBUTES, WellKnown, object::CollectionFunction,
};
use crate::objects::promise::Combinator;
use message::{Conversion, Hook};

pub(super) enum Phase {
    MessageMethod(Conversion),
    MessageResult(Conversion),
    Cause,
    ResolveMethod,
    Resolved,
    Then(R),
    Chained,
    ReturnMethod(R),
    Closed(R),
    Method,
    Iterator,
    Next,
    Result,
    Done(R),
    Entry(u32),
    Value,
}

pub(super) struct Iteration {
    combination: Option<Combination>,
    target: R,
    list: R,
    source: R,
    iterator: R,
    next: R,
    index: u32,
    cursor: Option<u32>,
}

fn intrinsic(value: &R) -> Option<CollectionFunction> {
    value.object().ok()?.collection_function().map(|(_, f)| f)
}

pub(super) fn put(realm: &Rc<Realm>, object: &R, key: R, value: R) -> Result<(), Error> {
    realm.define_data(object, key, value, FIELD_ATTRIBUTES, 0)
}

impl Iteration {
    pub(super) fn trace(&self, phase: &Phase, mark: &mut impl FnMut(&R)) {
        for v in [
            &self.target,
            &self.list,
            &self.source,
            &self.iterator,
            &self.next,
        ] {
            mark(v)
        }
        if let Phase::MessageMethod(conversion) | Phase::MessageResult(conversion) = phase {
            mark(&conversion.message);
            mark(&conversion.options);
        }
        if let Some(combination) = &self.combination {
            combination.trace(mark);
        }
        if let Phase::Done(result)
        | Phase::Then(result)
        | Phase::ReturnMethod(result)
        | Phase::Closed(result) = phase
        {
            mark(result)
        }
    }

    fn new(source: R, target: R, list: R) -> Box<Self> {
        Box::new(Self {
            combination: None,
            source,
            target,
            list,
            iterator: UNDEFINED,
            next: UNDEFINED,
            index: 0,
            cursor: None,
        })
    }

    pub(super) fn combine(
        tasks: &mut Tasks,
        realm: &Rc<Realm>,
        kind: Combinator,
        constructor: R,
        source: R,
        target: R,
        pair: [R; 2],
    ) -> Result<(), Error> {
        tasks.after.push(After::Return(target.clone()));
        let mut walk = Self::new(source, target, realm.create(Some(0))?);
        // GetPromiseResolve is observable once, before GetIterator.
        let method = constructor.get(&R::text("resolve"));
        walk.combination = Some(Combination::new(kind, constructor, pair, &walk.list)?);
        walk.read(tasks, realm, method, Phase::ResolveMethod)
    }

    pub(super) fn aggregate(tasks: &mut Tasks, realm: &Rc<Realm>, args: &[R]) -> Result<(), Error> {
        let walk = Self::new(
            argument(args, 0),
            realm.error_object(AGGREGATE_ERROR, None, None)?,
            realm.create(Some(0))?,
        );
        let message = argument(args, 1);
        let options = argument(args, 2);
        if message.as_scalar().is_some_and(Word::is_undefined) {
            return walk.cause(tasks, realm, options);
        }
        if matches!(message, R::Object(_)) {
            return walk.read_conversion(
                tasks,
                realm,
                Conversion {
                    message,
                    options,
                    hook: Hook::Primitive,
                },
            );
        }
        walk.message(tasks, realm, options, message)
    }

    fn cause(
        self: Box<Self>,
        tasks: &mut Tasks,
        realm: &Rc<Realm>,
        options: R,
    ) -> Result<(), Error> {
        if let R::Object(obj) = &options
            && obj.has("cause".into())?
        {
            return self.read(tasks, realm, options.get(&R::text("cause")), Phase::Cause);
        }
        self.open(tasks, realm)
    }

    fn open(self: Box<Self>, tasks: &mut Tasks, realm: &Rc<Realm>) -> Result<(), Error> {
        if let Some(word) = self.source.as_scalar().filter(|w| w.is_undefined_or_null()) {
            tasks.after.push(After::Iterate(self, Phase::Method));
            tasks.next = Some(Step::Nullish(word));
            return Ok(());
        }
        let key = Runtime::new(realm).well_known_symbol(WellKnown::Iterator)?;
        let method = self.source.get(&key);
        self.read(tasks, realm, method, Phase::Method)
    }

    fn read(
        self: Box<Self>,
        tasks: &mut Tasks,
        realm: &Rc<Realm>,
        result: Result<R, Error>,
        phase: Phase,
    ) -> Result<(), Error> {
        let after = After::Iterate(self, phase);
        let outcome = match result {
            Ok(v) => Ok(v),
            Err(Error::Accessor(call)) => {
                tasks.call(R::Object(call.function), call.receiver, vec![], after);
                return Ok(());
            }
            Err(Error::Thrown { value, .. }) => Err(value),
            Err(Error::Property) => Err(realm.property_error()?),
            Err(e) => return Err(e),
        };
        tasks.after.push(after);
        tasks.finish(outcome);
        Ok(())
    }

    fn advance(mut self: Box<Self>, tasks: &mut Tasks, realm: &Rc<Realm>) -> Result<(), Error> {
        if let Some(cursor) = self.cursor {
            let item = match self.iterator.next_value(cursor, 0) {
                Ok(Some((next, item))) => {
                    self.cursor = Some(next);
                    Ok(item)
                }
                Ok(None) => return self.done(tasks, realm),
                Err(error) => {
                    self.cursor = Some(cursor + 1);
                    Err(error)
                }
            };
            return self.read(tasks, realm, item, Phase::Value);
        }
        if matches!(intrinsic(&self.next), Some(CollectionFunction::ArrayNext))
            && let Some((source, index, pair)) = self.iterator.object()?.array_iteration_read()?
        {
            let value = if matches!(source, R::Object(_)) {
                source.get(&Word::from_u32(index).into())
            } else {
                Ok(source)
            };
            return self.read(
                tasks,
                realm,
                value,
                if pair {
                    Phase::Entry(index)
                } else {
                    Phase::Value
                },
            );
        }
        tasks.call(
            self.next.clone(),
            self.iterator.clone(),
            vec![],
            After::Iterate(self, Phase::Result),
        );
        Ok(())
    }

    fn invalid(&self, tasks: &mut Tasks, realm: &Rc<Realm>, message: &str) -> Result<(), Error> {
        self.fail(tasks, realm.exception("TypeError", R::text(message))?)
    }

    fn fail(&self, tasks: &mut Tasks, reason: R) -> Result<(), Error> {
        if let Some(combination) = &self.combination {
            tasks.call(
                combination.reject(),
                UNDEFINED,
                vec![reason],
                After::Return(UNDEFINED),
            );
            return Ok(());
        }
        tasks.finish(Err(reason));
        Ok(())
    }

    fn done(&self, tasks: &mut Tasks, realm: &Rc<Realm>) -> Result<(), Error> {
        if let Some(combination) = &self.combination {
            // If the last callback runs here, its exception is still
            // inside the combinator and must go to the reject function.
            tasks.after.push(After::RejectOnError(combination.reject()));
            return tasks.count_down(realm, &combination.group);
        }
        realm.define_data(
            &self.target,
            R::text("errors"),
            self.list.clone(),
            METHOD_ATTRIBUTES,
            0,
        )?;
        tasks.finish(Ok(self.target.clone()));
        Ok(())
    }

    // IteratorClose is required for an abrupt completion while processing
    // an item. An exception from the iterator's own step just propagates.
    fn close(
        self: Box<Self>,
        tasks: &mut Tasks,
        realm: &Rc<Realm>,
        reason: R,
    ) -> Result<(), Error> {
        if self.cursor.is_some() {
            return self.fail(tasks, reason);
        }
        let method = self.iterator.get(&R::text("return"));
        self.read(tasks, realm, method, Phase::ReturnMethod(reason))
    }

    pub(super) fn resume(
        mut self: Box<Self>,
        tasks: &mut Tasks,
        realm: &Rc<Realm>,
        phase: Phase,
        result: Outcome,
    ) -> Result<(), Error> {
        // Preserve the original exception even if looking up or invoking
        // return also throws.
        match phase {
            Phase::ReturnMethod(reason) => {
                if let Ok(method) = result
                    && callable(&method)
                {
                    tasks.call(
                        method,
                        self.iterator.clone(),
                        vec![],
                        After::Iterate(self, Phase::Closed(reason)),
                    );
                    return Ok(());
                }
                return self.fail(tasks, reason);
            }
            Phase::Closed(reason) => return self.fail(tasks, reason),
            _ => {}
        }
        let value = match result {
            Ok(v) => v,
            Err(reason) if matches!(phase, Phase::Resolved | Phase::Then(_) | Phase::Chained) => {
                return self.close(tasks, realm, reason);
            }
            Err(reason) => return self.fail(tasks, reason),
        };
        match phase {
            Phase::Closed(_) | Phase::ReturnMethod(_) => unreachable!(),
            Phase::ResolveMethod => {
                if !callable(&value) {
                    return self.invalid(tasks, realm, "Promise resolve is not a function");
                }
                self.combination.as_mut().ok_or(Error::Heap)?.resolve = value;
                self.open(tasks, realm)
            }
            Phase::Resolved => {
                if let Some(word) = value.as_scalar().filter(|w| w.is_undefined_or_null()) {
                    tasks.after.push(After::Iterate(self, Phase::Resolved));
                    tasks.next = Some(Step::Nullish(word));
                    return Ok(());
                }
                let then = value.get(&R::text("then"));
                self.read(tasks, realm, then, Phase::Then(value))
            }
            Phase::Then(receiver) => {
                if !callable(&value) {
                    return self.close(
                        tasks,
                        realm,
                        realm.exception("TypeError", R::text("then is not a function"))?,
                    );
                }
                let handlers = self
                    .combination
                    .as_ref()
                    .ok_or(Error::Heap)?
                    .handlers(realm, self.index)?;
                self.index = self.index.checked_add(1).ok_or(Error::Heap)?;
                tasks.call(
                    value,
                    receiver,
                    handlers,
                    After::Iterate(self, Phase::Chained),
                );
                Ok(())
            }
            Phase::Chained => self.advance(tasks, realm),
            Phase::MessageMethod(conversion) => {
                self.invoke_conversion(tasks, realm, conversion, value)
            }
            Phase::MessageResult(conversion) => self.converted(tasks, realm, conversion, value),
            Phase::Cause => {
                realm.define_data(&self.target, R::text("cause"), value, METHOD_ATTRIBUTES, 0)?;
                self.open(tasks, realm)
            }
            Phase::Method => {
                if matches!(intrinsic(&value), Some(CollectionFunction::StringIterator))
                    && matches!(self.source, R::String(_) | R::Rope(_))
                    || (value.as_scalar().is_some_and(Word::is_undefined)
                        && matches!(&self.source,R::Object(o) if o.implicit_iterator()?))
                {
                    self.iterator = match realm.open_iteration(&self.source, 0, false) {
                        Ok(v) => v,
                        Err(Error::Thrown { value, .. }) => return self.fail(tasks, value),
                        Err(e) => return Err(e),
                    };
                    self.cursor = Some(0);
                    return self.advance(tasks, realm);
                }
                if !callable(&value) {
                    return self.invalid(tasks, realm, "Type error");
                }
                tasks.call(
                    value,
                    self.source.clone(),
                    vec![],
                    After::Iterate(self, Phase::Iterator),
                );
                Ok(())
            }
            Phase::Iterator => {
                if !matches!(value, R::Object(_)) {
                    return self.invalid(tasks, realm, "Type error");
                }
                let next = value.get(&R::text("next"));
                self.iterator = value;
                self.read(tasks, realm, next, Phase::Next)
            }
            Phase::Next => {
                if !callable(&value) {
                    return self.invalid(tasks, realm, "Type error");
                }
                self.next = value;
                self.advance(tasks, realm)
            }
            Phase::Result => {
                if !matches!(value, R::Object(_)) {
                    return self.invalid(
                        tasks,
                        realm,
                        "Iterator result interface is not an object.",
                    );
                }
                let done = value.get(&R::text("done"));
                self.read(tasks, realm, done, Phase::Done(value))
            }
            Phase::Done(result) => {
                if value.truthy() {
                    return self.done(tasks, realm);
                }
                self.read(tasks, realm, result.get(&R::text("value")), Phase::Value)
            }
            Phase::Entry(_) | Phase::Value => {
                let item = if let Phase::Entry(i) = phase {
                    let pair = realm.create(Some(2))?;
                    put(
                        realm,
                        &pair,
                        Word::from_u32(0).into(),
                        Word::from_u32(i).into(),
                    )?;
                    put(realm, &pair, Word::from_u32(1).into(), value)?;
                    pair
                } else {
                    value
                };
                if let Some(combination) = &self.combination {
                    tasks.call(
                        combination.resolve.clone(),
                        combination.constructor.clone(),
                        vec![item],
                        After::Iterate(self, Phase::Resolved),
                    );
                    return Ok(());
                }
                put(realm, &self.list, Word::from_u32(self.index).into(), item)?;
                self.index = self.index.checked_add(1).ok_or(Error::Heap)?;
                self.advance(tasks, realm)
            }
        }
    }
}
