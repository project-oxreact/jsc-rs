// SPDX-License-Identifier: BSD-3-Clause
//! A synchronous iterator may run arbitrary script at each property access.
//! Resume on the VM's continuation stack, without draining the job queue or
//! recursively calling Rust. Each transition consumes the shared budget.

use super::*;
use crate::interpreter::{
    AGGREGATE_ERROR, FIELD_ATTRIBUTES, METHOD_ATTRIBUTES, WellKnown, object::CollectionFunction,
};

pub(super) enum Phase {
    Cause,
    Method,
    Iterator,
    Next,
    Result,
    Done(R),
    Entry(u32),
    Value,
}

pub(super) struct Iteration {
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
        if let Phase::Done(result) = phase {
            mark(result)
        }
    }

    pub(super) fn aggregate(tasks: &mut Tasks, realm: &Rc<Realm>, args: &[R]) -> Result<(), Error> {
        let message = match argument(args, 1) {
            R::Scalar(w) if w.is_undefined() => None,
            R::Symbol(_) => return tasks.fail(realm, "Cannot convert a symbol to a string"),
            value => Some(value.to_js_string()),
        };
        let target = realm.error_object(AGGREGATE_ERROR, message, None)?;
        let walk = Box::new(Self {
            target,
            list: realm.create(Some(0))?,
            source: argument(args, 0),
            iterator: UNDEFINED,
            next: UNDEFINED,
            index: 0,
            cursor: None,
        });
        if let Some(options @ R::Object(obj)) = args.get(2)
            && obj.has("cause".into())?
        {
            return walk.read(tasks, realm, options.get(&R::text("cause")), Phase::Cause);
        }
        walk.open(tasks, realm)
    }

    fn open(self: Box<Self>, tasks: &mut Tasks, realm: &Rc<Realm>) -> Result<(), Error> {
        if self
            .source
            .as_scalar()
            .is_some_and(Word::is_undefined_or_null)
        {
            return self.invalid(tasks, realm, "Type error");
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
        tasks.finish(Err(reason));
        Ok(())
    }

    fn done(&self, tasks: &mut Tasks, realm: &Rc<Realm>) -> Result<(), Error> {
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

    pub(super) fn resume(
        mut self: Box<Self>,
        tasks: &mut Tasks,
        realm: &Rc<Realm>,
        phase: Phase,
        result: Outcome,
    ) -> Result<(), Error> {
        let value = match result {
            Ok(v) => v,
            Err(reason) => return self.fail(tasks, reason),
        };
        match phase {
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
                put(realm, &self.list, Word::from_u32(self.index).into(), item)?;
                self.index = self.index.checked_add(1).ok_or(Error::Heap)?;
                self.advance(tasks, realm)
            }
        }
    }
}
