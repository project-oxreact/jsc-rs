// SPDX-License-Identifier: BSD-3-Clause
//! Shared result state for the four intrinsic Promise combinators.
//! Only the iteration holds register roots. Escaping callbacks reference
//! the promise and its hidden results through traced heap handles.

use super::*;
use crate::interpreter::{AGGREGATE_ERROR, METHOD_ATTRIBUTES};
use crate::objects::promise::{Combinator, Group};
use iteration::put;

pub(super) struct Combination {
    pub constructor: R,
    pub resolve: R,
    pub group: Rc<Group>,
    pair: Vec<R>,
}

impl Combination {
    pub fn new(
        realm: &Rc<Realm>,
        kind: Combinator,
        constructor: R,
        target: &R,
        list: &R,
    ) -> Result<Self, Error> {
        // An extra count belongs to the iterator. A synchronous then callback
        // cannot complete the list until we have seen the done result.
        let group = Rc::new(Group {
            kind,
            promise: target.object()?.identity(),
            list: list.object()?.identity(),
            remaining: Cell::new(1),
            settled: Rc::new(Cell::new(false)),
        });
        let pair = realm.resolvers(target, &group.settled)?;
        Ok(Self {
            constructor,
            resolve: UNDEFINED,
            group,
            pair,
        })
    }

    pub fn trace(&self, mark: &mut impl FnMut(&R)) {
        mark(&self.constructor);
        mark(&self.resolve);
        self.pair.iter().for_each(mark);
    }

    pub fn handlers(&self, realm: &Rc<Realm>, index: u32) -> Result<Vec<R>, Error> {
        let group = &self.group;
        if group.kind == Combinator::Race {
            return Ok(self.pair.clone());
        }
        group
            .remaining
            .set(group.remaining.get().checked_add(1).ok_or(Error::Heap)?);
        let called = Rc::new(Cell::new(false));
        let callback = |rejected| {
            realm.promise_callback(Function::Element {
                group: group.clone(),
                index,
                called: called.clone(),
                rejected,
            })
        };
        Ok(match group.kind {
            Combinator::All => vec![callback(false)?, self.pair[1].clone()],
            Combinator::Any => vec![self.pair[0].clone(), callback(true)?],
            Combinator::AllSettled => vec![callback(false)?, callback(true)?],
            Combinator::Race => unreachable!(),
        })
    }
}

impl Tasks {
    pub(super) fn element(
        &mut self,
        realm: &Rc<Realm>,
        group: &Group,
        index: u32,
        called: &Cell<bool>,
        rejected: bool,
        value: R,
    ) -> Result<(), Error> {
        // The two callbacks for an allSettled element share this guard. The
        // capability guard is separate and covers the entire result promise.
        if called.replace(true) || group.settled.get() {
            self.finish(Ok(UNDEFINED));
            return Ok(());
        }
        let item = if group.kind == Combinator::AllSettled {
            let record = realm.create(None)?;
            let (status, key) = if rejected {
                ("rejected", "reason")
            } else {
                ("fulfilled", "value")
            };
            put(realm, &record, R::text("status"), R::text(status))?;
            put(realm, &record, R::text(key), value)?;
            record
        } else {
            value
        };
        let list = realm.promise_value(group.list)?;
        put(realm, &list, Word::from_u32(index).into(), item)?;
        self.count_down(realm, group)
    }

    pub(super) fn count_down(&mut self, realm: &Rc<Realm>, group: &Group) -> Result<(), Error> {
        let remaining = group.remaining.get().checked_sub(1).ok_or(Error::Heap)?;
        group.remaining.set(remaining);
        if group.kind == Combinator::Race || remaining != 0 || group.settled.replace(true) {
            self.finish(Ok(UNDEFINED));
            return Ok(());
        }
        let list = realm.promise_value(group.list)?;
        let target = realm.promise_value(group.promise)?;
        if group.kind == Combinator::Any {
            let error = realm.error_object(AGGREGATE_ERROR, None, None)?;
            realm.define_data(&error, R::text("errors"), list, METHOD_ATTRIBUTES, 0)?;
            self.settle(realm, target, true, error)
        } else {
            self.resolve(realm, target, list)
        }
    }
}
