// SPDX-License-Identifier: BSD-3-Clause
//! Suspended generators link to activation indices. The VM traces these edges
//! from reachable objects, so a frame can contain its own iterator.
use super::*;
use crate::objects::promise::{AsyncGenerator, Function, Request, Slot};
use crate::{interpreter::ResumeMode, property::Descriptor};

#[derive(Clone, Copy)]
pub(in crate::interpreter) enum GeneratorState {
    Suspended(usize),
    Executing,
    Completed,
}

impl Realm {
    pub(super) fn generator_prototypes(
        self: &Rc<Self>,
        iterator: Value,
        function: Value,
        is_async: bool,
    ) -> Result<(Value, Value), ObjError> {
        let prototype = self.space.new_object(Some(iterator))?;
        let generator_function = self.space.new_object(Some(function))?;
        self.define_tag(
            prototype,
            if is_async {
                "AsyncGenerator"
            } else {
                "Generator"
            },
        )?;
        self.define_tag(
            generator_function,
            if is_async {
                "AsyncGeneratorFunction"
            } else {
                "GeneratorFunction"
            },
        )?;
        let define = |owner, key: &str, value, writable| {
            self.space.define_own_property(
                owner,
                &key.into(),
                &Descriptor::data(Some(value), Some(writable), Some(false), Some(true)),
            )
        };
        define(prototype, "constructor", generator_function, false)?;
        define(generator_function, "prototype", prototype, false)?;
        for (name, mode) in [
            ("next", ResumeMode::Next),
            ("return", ResumeMode::Return),
            ("throw", ResumeMode::Throw),
        ] {
            let method = self.space.new_object(Some(function))?;
            define(method, "length", Value::Scalar(Word::from_u32(1)), false)?;
            define(method, "name", self.prototype_string(name)?, false)?;
            define(prototype, name, method, true)?;
            if is_async {
                self.space.vm().write(method, |obj| {
                    obj.promise = Some(Box::new(Slot::Function(Function::AsyncGenerator(mode))))
                })?;
            } else {
                self.generator_methods.borrow_mut().insert(method, mode);
            }
        }
        Ok((prototype, generator_function))
    }

    pub(super) fn install_generator_prototype(
        self: &Rc<Self>,
        function: Value,
        is_async: bool,
    ) -> Result<(), Error> {
        let prototype = self.create_with_prototype(self.generator_prototype(is_async)?)?;
        self.space
            .define_own_property(
                function,
                &"prototype".into(),
                &Descriptor::data(
                    Some(prototype.object()?.identity()),
                    Some(true),
                    Some(false),
                    Some(false),
                ),
            )
            .map_err(|_| Error::Heap)?;
        Ok(())
    }

    fn generator_prototype(self: &Rc<Self>, is_async: bool) -> Result<Value, Error> {
        let roots = self.prototypes()?;
        Ok(if is_async {
            roots.async_generator
        } else {
            roots.generator
        })
    }

    pub(in crate::interpreter) fn generator(
        self: &Rc<Self>,
        callee: &R,
        is_async: bool,
    ) -> Result<R, Error> {
        let prototype = match callee.get(&R::text("prototype"))? {
            R::Object(obj) => obj.identity(),
            _ => self.generator_prototype(is_async)?,
        };
        let result = self.create_with_prototype(prototype)?;
        if is_async {
            self.space
                .vm()
                .write(result.object()?.identity(), |o| {
                    o.promise = Some(Box::new(Slot::AsyncGenerator(AsyncGenerator::default())))
                })
                .map_err(|_| Error::Heap)?;
        }
        Ok(result)
    }

    pub(in crate::interpreter) fn iterator_result(
        self: &Rc<Self>,
        value: R,
        done: bool,
    ) -> Result<R, Error> {
        let result = self.create(None)?;
        let object = result.object()?;
        object.put("value".into(), value, true, true)?;
        object.put("done".into(), Word::from_bool(done).into(), true, true)?;
        Ok(result)
    }

    // Drop stale indices before any frame slot can be reused, independently
    // of when the heap next sweeps unreachable objects.
    pub(in crate::interpreter) fn sweep_generators(&self, marked: &[bool]) {
        self.generators
            .borrow_mut()
            .retain(|_, state| !matches!(state,GeneratorState::Suspended(id) if !marked[*id]));
    }
}

impl ObjectRef {
    // Only generator instances and generator-valued iterator methods
    // opt into the script path. Do not invoke getters while choosing a
    // path or silently accept unrelated custom iterator protocols.
    pub(crate) fn generator_iterable(&self) -> Result<bool, Error> {
        if self.generator_state().is_some() {
            return Ok(true);
        }
        let realm = &self.0.realm;
        let key = realm
            .well_known_key(WellKnown::Iterator)
            .map_err(|_| Error::Heap)?;
        let mut current = Some(self.identity());
        while let Some(id) = current {
            if let Some(property) = realm
                .space
                .get_own_property(id, &key)
                .map_err(|_| Error::Heap)?
            {
                return Ok(
                    matches!(property,Property::Data{value,..} if realm.callbacks.borrow().get(&value).is_some_and(|info|info.generator)),
                );
            }
            current = realm.space.get_prototype_of(id).map_err(|_| Error::Heap)?;
        }
        Ok(false)
    }

    // Only heap handles cross the boundary into the queue. In particular,
    // a queued value may itself refer to the iterator or its active frame.
    pub(in crate::interpreter) fn async_generator_queue<T>(
        &self,
        f: impl FnOnce(&mut AsyncGenerator) -> T,
    ) -> Result<Option<T>, Error> {
        self.0
            .realm
            .space
            .vm()
            .write(self.identity(), |o| match o.promise.as_deref_mut() {
                Some(Slot::AsyncGenerator(state)) => Some(f(state)),
                _ => None,
            })
            .map_err(|_| Error::Heap)
    }

    pub(in crate::interpreter) fn enqueue_request(
        &self,
        request: Request,
    ) -> Result<Option<bool>, Error> {
        self.async_generator_queue(|state| {
            state.requests.push_back(request);
            !std::mem::replace(&mut state.busy, true)
        })
    }
    pub(in crate::interpreter) fn generator_method(&self) -> Option<ResumeMode> {
        self.0
            .realm
            .generator_methods
            .borrow()
            .get(&self.0.id)
            .copied()
    }
    pub(in crate::interpreter) fn generator_state(&self) -> Option<GeneratorState> {
        self.0.realm.generators.borrow().get(&self.0.id).copied()
    }
    pub(in crate::interpreter) fn set_generator_state(&self, state: GeneratorState) {
        self.0
            .realm
            .generators
            .borrow_mut()
            .insert(self.0.id, state);
    }
}
