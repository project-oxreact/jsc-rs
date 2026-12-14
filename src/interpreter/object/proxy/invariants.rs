// SPDX-License-Identifier: BSD-3-Clause
//! Invariant checks ask the target for its own internal methods. When the
//! target is a proxy those run traps of their own, so a check can suspend.
//! Its answers are logged: on resume the check runs again from the start and
//! reads the log, without repeating any trap.

use super::descriptor::Snapshot;
use super::{ClosureTrace, Error, ObjError, PropertyKey, R, Runtime, Site, Trap, unsupported};
use crate::interpreter::object::{ReflectMethod as Reflect, reflect_call};
use crate::property::Property;
use std::cell::{Cell, RefCell};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Checking {
    /// The trap result being validated.
    result: RefCell<R>,
    answers: RefCell<Vec<R>>,
    next: Cell<usize>,
}

impl Checking {
    pub(super) fn trace(&self, trace: &mut ClosureTrace<'_>) {
        trace.register(&self.result.borrow());
        for answer in self.answers.borrow().iter() {
            trace.register(answer);
        }
    }
}

const SITE: Site<'static> = Site {
    offset: 0,
    text: &[],
};

impl Trap {
    /// `value` is the trap result on the first pass, and the answer to the
    /// pending question on a later one. Returns the trap result.
    pub(super) fn check_with(&mut self, value: R) -> R {
        if let Some(checking) = &self.checking {
            checking.answers.borrow_mut().push(value);
            checking.next.set(0);
            return checking.result.borrow().clone();
        }
        if self.target.is_proxy() || self.needs_descriptor(&value) {
            self.checking = Some(Box::new(Checking {
                result: RefCell::new(value.clone()),
                answers: RefCell::new(Vec::new()),
                next: Cell::new(0),
            }));
        }
        value
    }

    /// Replace the trap result that later passes validate.
    pub(super) fn hold(&self, result: R) {
        if let Some(checking) = &self.checking {
            *checking.result.borrow_mut() = result;
        }
    }

    /// The next answer that is already known, or the error that suspends the
    /// trap until `suspend` has produced it.
    pub(super) fn answer_or(
        &self,
        suspend: impl FnOnce(Self) -> Result<Error, Error>,
    ) -> Result<R, Error> {
        let checking = self.checking.as_ref().ok_or(Error::Heap)?;
        let index = checking.next.get();
        checking.next.set(index + 1);
        if let Some(answer) = checking.answers.borrow().get(index) {
            return Ok(answer.clone());
        }
        Err(suspend(self.clone())?)
    }

    fn ask(&self, method: Reflect, key: Option<R>) -> Result<R, Error> {
        let checking = self.checking.as_ref().ok_or(Error::Heap)?;
        let index = checking.next.get();
        checking.next.set(index + 1);
        if let Some(answer) = checking.answers.borrow().get(index) {
            return Ok(answer.clone());
        }
        let mut args = vec![R::Object(self.target.clone())];
        args.extend(key);
        match reflect_call(method, &args, &Runtime::new(&self.target.0.realm), SITE) {
            Ok(answer) => {
                checking.answers.borrow_mut().push(answer.clone());
                Ok(answer)
            }
            Err(Error::Accessor(call)) => {
                let reflect = call.reflect;
                Err(self.clone().wait(call, reflect))
            }
            Err(error) => Err(error),
        }
    }

    pub(super) fn extensible(&self) -> Result<bool, Error> {
        if self.target.is_proxy() {
            return Ok(self.ask(Reflect::IsExtensible, None)?.truthy());
        }
        self.target
            .0
            .realm
            .space
            .is_extensible(self.target.identity())
            .map_err(|error| match error {
                ObjError::UnsupportedProxy => unsupported(),
                _ => Error::Heap,
            })
    }

    pub(super) fn target_prototype(&self) -> Result<R, Error> {
        self.ask(Reflect::GetPrototypeOf, None)
    }

    pub(super) fn target_property(&self, key: R) -> Result<Option<Property<R>>, Error> {
        let result = self.ask(Reflect::GetOwnPropertyDescriptor, Some(key))?;
        if !matches!(result, R::Object(_)) {
            return Ok(None);
        }
        Snapshot::read(&self.target.0.realm, &result, SITE, true)
            .map(|snapshot| Some(snapshot.property()))
    }

    /// The target's `[[OwnPropertyKeys]]`. The answer is a fresh array that
    /// only this check reads.
    pub(super) fn target_keys(&self) -> Result<Vec<PropertyKey>, Error> {
        let R::Object(list) = self.ask(Reflect::OwnKeys, None)? else {
            return Err(Error::Heap);
        };
        let read = |key: &str| {
            list.get(&key.encode_utf16().collect::<Vec<_>>())
                .map_err(|_| unsupported())
        };
        let count = read("length")?.try_to_number()? as usize;
        (0..count)
            .map(|index| read(&index.to_string())?.key())
            .collect()
    }
}
