// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause. Bound function behavior adapted
// from WebKit Source/JavaScriptCore/runtime/JSBoundFunction.cpp.
/*
 * Copyright (C) 2011-2024 Apple Inc. All rights reserved.
 *
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the following conditions
 * are met:
 * 1. Redistributions of source code must retain the above copyright
 *    notice, this list of conditions and the following disclaimer.
 * 2. Redistributions in binary form must reproduce the above copyright
 *    notice, this list of conditions and the following disclaimer in the
 *    documentation and/or other materials provided with the distribution.
 *
 * THIS SOFTWARE IS PROVIDED BY APPLE INC. ``AS IS'' AND ANY
 * EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
 * IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
 * PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL APPLE INC. OR
 * CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
 * EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
 * PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
 * PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY
 * OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
 * (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
 * OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
 */
use super::*;
use crate::property::Descriptor;

// Function objects already trace their captures through ObjectSpace. The
// lookup table is weak and holds only the same handles, never rooted values.
#[derive(Clone, Copy)]
pub(super) struct Bound {
    target: Value,
    receiver: Value,
    tail: Value,
    count: u32,
    pub(super) constructible: bool,
}
impl Realm {
    pub(super) fn install_bind(self: &Rc<Self>, function: Value) -> Result<(), ObjError> {
        for (name, method) in [
            ("toString", BuiltinFrame::FunctionToString),
            ("apply", BuiltinFrame::FunctionApply),
            ("call", BuiltinFrame::FunctionCall),
        ] {
            let id = self.dynamic_intrinsic(function, name, HostConstructor::Builtin(method))?;
            self.space.define_own_property(
                function,
                &name.into(),
                &Descriptor::data(Some(id), Some(true), Some(false), Some(true)),
            )?;
        }
        let bind = self.dynamic_intrinsic(
            function,
            "bind",
            HostConstructor::Builtin(BuiltinFrame::Bind),
        )?;
        let test = self.dynamic_intrinsic(
            function,
            "[Symbol.hasInstance]",
            HostConstructor::Builtin(BuiltinFrame::InstanceOf { ordinary: true }),
        )?;
        self.space.define_own_property(
            function,
            &self.well_known_key(WellKnown::HasInstance)?,
            &Descriptor::data(Some(test), Some(false), Some(false), Some(false)),
        )?;
        self.space.define_own_property(
            function,
            &"bind".into(),
            &Descriptor::data(Some(bind), Some(true), Some(false), Some(true)),
        )
    }
}
impl Runtime<'_> {
    pub(crate) fn bind_function(&self, args: &[R]) -> Result<R, Error> {
        let realm = self.realm();
        let [target, receiver, tail, length, name, proto] = args else {
            return Err(Error::Heap);
        };
        let count = tail.object()?.array_length()?;
        let length = length.as_scalar().and_then(Word::as_number).unwrap_or(0.);
        let length = (length.trunc() - f64::from(count)).max(0.);
        let prefix = R::text("bound ");
        let name = &realm.bound_target_name(target, name);
        let original = match name {
            R::String(s) => StoredString::Flat(s.clone()),
            R::Rope(s) => StoredString::Rope(s.clone()),
            _ => StoredString::Flat(Arc::default()),
        };
        let name = if name.is_string_like() {
            prefix.concat(name)?
        } else {
            prefix
        };
        realm.collect()?;
        let record = Bound {
            target: target.object()?.identity(),
            receiver: realm.store_with(receiver.clone(), false)?,
            tail: tail.object()?.identity(),
            count,
            constructible: target.object()?.is_constructor(),
        };
        let id = realm
            .space
            .new_function(
                Rc::new(|_, call| {
                    Err(ObjError::ScriptAccessor {
                        callee: call.callee,
                        receiver: call.this,
                        argument: call.args.first().copied(),
                    })
                }),
                vec![record.target, record.receiver, record.tail],
            )
            .map_err(|_| Error::Heap)?;
        let value = realm.load(id)?;
        realm
            .space
            .set_prototype_of(id, proto.object().ok().map(ObjectRef::identity))
            .map_err(|_| Error::Heap)?;
        realm.bound_functions.borrow_mut().insert(id, record);
        // JSC formats the captured target name, before this bind adds
        // its prefix. The public name property can later be redefined.
        realm.native_names.borrow_mut().insert(id, original);
        for (key, v) in [
            ("length", Word::from_number_purified(length).into()),
            ("name", name),
        ] {
            realm.define_data(
                &value,
                R::text(key),
                v,
                crate::interpreter::FUNCTION_INFO_ATTRIBUTES,
                0,
            )?;
        }
        Ok(value)
    }
}

impl ObjectRef {
    /// `IsConstructor` for a function object.
    pub(crate) fn is_constructor(&self) -> bool {
        self.bound_constructor()
            || self.callback_info().is_some_and(|c| c.constructible)
            || self.proxy_callable(true)
            || self.is_promise_constructor()
            || matches!(
                self.collection_function(),
                Some((_, CollectionFunction::Symbol(SymbolMethod::Create)))
            )
            || matches!(
                self.host_constructor(),
                Some(
                    HostConstructor::Iterator
                        | HostConstructor::WeakReference(_)
                        | HostConstructor::Disposable(_)
                        | HostConstructor::Array
                        | HostConstructor::ArrayBuffer
                        | HostConstructor::Date
                        | HostConstructor::TemporalPartial(_)
                        | HostConstructor::TemporalPlainDate
                        | HostConstructor::TemporalInstant
                        | HostConstructor::Temporal(_)
                        | HostConstructor::SharedArrayBuffer
                        | HostConstructor::DataView
                        | HostConstructor::TypedArray(_)
                        | HostConstructor::Error(_)
                        | HostConstructor::Object
                        | HostConstructor::Collection(_)
                        | HostConstructor::Function
                        | HostConstructor::GeneratorFunction
                        | HostConstructor::AsyncFunction
                        | HostConstructor::AsyncGeneratorFunction
                        | HostConstructor::RegExp
                        | HostConstructor::Proxy
                        | HostConstructor::Number
                        | HostConstructor::Boolean
                        | HostConstructor::String
                        | HostConstructor::BigInt
                        | HostConstructor::Embedded {
                            constructor: true,
                            ..
                        }
                )
            )
    }
    pub(in crate::interpreter) fn bound_constructor(&self) -> bool {
        self.0
            .realm
            .bound_functions
            .borrow()
            .get(&self.identity())
            .is_some_and(|b| b.constructible)
    }
    pub(super) fn bound_target(&self) -> Option<Value> {
        self.0
            .realm
            .bound_functions
            .borrow()
            .get(&self.identity())
            .map(|b| b.target)
    }
    pub(in crate::interpreter) fn is_bound(&self) -> bool {
        self.0
            .realm
            .bound_functions
            .borrow()
            .contains_key(&self.identity())
    }
}

#[cfg(feature = "baseline-jit")]
pub(in crate::interpreter) struct ResolvedBoundCall {
    pub target: R,
    pub receiver: R,
    pub prefix_args: Vec<R>,
    pub extra_budget: usize,
}

#[cfg(feature = "baseline-jit")]
const MAX_FAST_BOUND_DEPTH: usize = 16;

impl Realm {
    /// Side-effect-free inspection of a single or chained `Function.prototype.bind`
    /// target for Baseline guarded bound-call and bound-construct fast paths
    /// (`runtime/JSBoundFunction.cpp`).
    ///
    /// Mirrors [`Self::expand_bound`] without mutating the caller budget: validates
    /// `bound_constructor` when constructing, enforces `MAX_ARGUMENTS` and exact
    /// per-link `1 + count` budget headroom, resolves the innermost bound `this`
    /// (for calls) or `new.target` substitution (for constructs), and prepends bound
    /// argument prefixes in exact ECMA-262 order. Returns `Ok(None)` whenever VM
    /// dispatch is required (non-constructible bound target, deep chain, argument
    /// overflow, or insufficient budget).
    #[cfg(feature = "baseline-jit")]
    pub(in crate::interpreter) fn inspect_bound_chain(
        self: &Rc<Self>,
        bound_obj: &ObjectRef,
        initial_receiver: &R,
        construct: bool,
        call_arg_count: usize,
        available_budget: usize,
    ) -> Result<Option<ResolvedBoundCall>, Error> {
        if construct && !bound_obj.bound_constructor() {
            return Ok(None);
        }
        let mut current = R::Object(bound_obj.clone());
        let mut receiver = initial_receiver.clone();
        let mut prefixes = Vec::new();
        let mut total_args = call_arg_count;
        let mut extra_budget = 0usize;
        let mut depth = 0usize;

        while let R::Object(f) = &current {
            let record = self.bound_functions.borrow().get(&f.identity()).copied();
            let Some(bound) = record else { break };
            depth += 1;
            if depth > MAX_FAST_BOUND_DEPTH {
                return Ok(None);
            }
            if construct && !bound.constructible {
                return Ok(None);
            }
            let Some(link_cost) = 1usize.checked_add(bound.count as usize) else {
                return Ok(None);
            };
            let Some(next_budget) = extra_budget.checked_add(link_cost) else {
                return Ok(None);
            };
            if next_budget > available_budget {
                return Ok(None);
            }
            extra_budget = next_budget;

            let Some(next_total) = total_args
                .checked_add(bound.count as usize)
                .filter(|&n| n <= crate::interpreter::MAX_ARGUMENTS)
            else {
                return Ok(None);
            };
            total_args = next_total;

            if bound.count != 0 {
                prefixes.push((self.root(bound.tail)?, bound.count));
            }
            if !construct {
                receiver = self.load(bound.receiver)?;
            } else if receiver
                .object()
                .is_ok_and(|o| o.identity() == f.identity())
            {
                receiver = self.load(bound.target)?;
            }
            current = self.load(bound.target)?;
        }

        if depth == 0 {
            return Ok(None);
        }

        let mut prefix_args = Vec::with_capacity(total_args - call_arg_count);
        for (tail, count) in prefixes.into_iter().rev() {
            for index in 0..count {
                prefix_args.push(tail.array_get(index)?);
            }
        }

        Ok(Some(ResolvedBoundCall {
            target: current,
            receiver,
            prefix_args,
            extra_budget,
        }))
    }

    // Walk from the outermost binding to the original target. Prefixes
    // are appended in reverse group order, never by recursive calls or
    // repeated insertions at the front of the actual argument list.
    pub(in crate::interpreter) fn expand_bound(
        self: &Rc<Self>,
        function: &mut R,
        receiver: &mut R,
        args: &mut Vec<R>,
        construct: bool,
        budget: &mut usize,
        offset: usize,
    ) -> Result<(), Error> {
        let mut prefixes = Vec::new();
        let mut total = args.len();
        while let R::Object(f) = function {
            let record = self.bound_functions.borrow().get(&f.identity()).copied();
            let Some(bound) = record else { break };
            *budget = budget
                .checked_sub(1 + bound.count as usize)
                .ok_or(Error::BudgetExceeded(offset))?;
            total = total
                .checked_add(bound.count as usize)
                .filter(|&n| n <= crate::interpreter::MAX_ARGUMENTS)
                .ok_or(Error::StackOverflow)?;
            if bound.count != 0 {
                prefixes.push((self.root(bound.tail)?, bound.count));
            }
            if !construct {
                *receiver = self.load(bound.receiver)?;
            } else if receiver
                .object()
                .is_ok_and(|o| o.identity() == f.identity())
            {
                *receiver = self.load(bound.target)?;
            }
            *function = self.load(bound.target)?;
        }
        // These native constructors currently allocate in their own
        // realm without consulting new.target. Binding must not silently
        // drop a distinct constructor supplied through Reflect.construct.
        if construct
            && let R::Object(target) = function
            && receiver.object()?.identity() != target.identity()
            && matches!(
                target.host_constructor(),
                Some(HostConstructor::DataView | HostConstructor::RegExp)
            )
        {
            return Err(Error::Unsupported {
                offset,
                opcode: "Reflect.construct native constructor",
            });
        }
        if !prefixes.is_empty() {
            let mut joined = Vec::with_capacity(total);
            for (tail, count) in prefixes.into_iter().rev() {
                for index in 0..count {
                    joined.push(tail.array_get(index)?);
                }
            }
            joined.append(args);
            *args = joined;
        }
        Ok(())
    }
}

impl Runtime<'_> {
    pub(crate) fn bound_target(&self, target: &R) -> Result<R, Error> {
        match target.object().ok().and_then(ObjectRef::bound_target) {
            Some(id) => self.realm().load(id),
            None => Ok(Word::UNDEFINED.into()),
        }
    }
    /// What `instanceof` consults for a C object on its right: the class hook
    /// to call, `true` to walk the `prototype` chain of an object that is not
    /// callable, or `undefined` for the ordinary rules.
    pub(crate) fn class_instance_hook(&self, value: &R) -> R {
        let Ok(object) = value.object() else {
            return Word::UNDEFINED.into();
        };
        match object.class_hook() {
            Some(hook) => hook,
            None if object.is_uncallable_embedded() => Word::TRUE.into(),
            None => Word::UNDEFINED.into(),
        }
    }

    pub(crate) fn ordinary_instance_method(&self, value: &R) -> bool {
        matches!(
            value.object().ok().and_then(ObjectRef::host_constructor),
            Some(HostConstructor::Builtin(BuiltinFrame::InstanceOf {
                ordinary: true
            }))
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interpreter::MAX_ARGUMENTS;

    #[test]
    fn bound_prefix_overflow_and_cycle_collection() {
        let realm = Rc::<Realm>::default();
        let runtime = Runtime::new(&realm);
        let function = realm
            .load(realm.prototypes().unwrap().function_prototype)
            .unwrap();
        let object = realm.create(None).unwrap();
        let mut bound = runtime
            .bind_function(&[
                function.clone(),
                object.clone(),
                // A sparse array models the limit without populating a large
                // list. Expansion must fail before reading any prefix element.
                realm.create(Some(MAX_ARGUMENTS as u32)).unwrap(),
                Word::from_u32(0).into(),
                R::text(""),
                function,
            ])
            .unwrap();
        object
            .object()
            .unwrap()
            .put("cycle".into(), bound.clone(), true, true)
            .unwrap();
        drop(object);
        realm.space.vm().collect().unwrap();
        realm.prune();
        let mut budget = MAX_ARGUMENTS + 2;
        let mut receiver = Word::UNDEFINED.into();
        let mut args = vec![Word::TRUE.into()];
        assert!(matches!(
            realm.expand_bound(&mut bound, &mut receiver, &mut args, false, &mut budget, 0),
            Err(Error::StackOverflow)
        ));
        assert_eq!(args.len(), 1);
        drop(bound);
        realm.space.vm().collect().unwrap();
        realm.prune();
        assert!(realm.bound_functions.borrow().is_empty());
    }
}
