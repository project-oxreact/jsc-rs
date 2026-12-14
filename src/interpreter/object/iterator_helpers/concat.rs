// SPDX-License-Identifier: BSD-3-Clause
//! Slots of an `Iterator.concat` helper. The algorithm runs as bytecode.
//! Only the pending iterables and their open methods live here, traced
//! through the owning helper.

use super::*;

pub(super) struct Concat {
    methods: Vec<Value>,
    iterables: Vec<Value>,
    position: usize,
}

impl Concat {
    pub(super) fn visit(&self, visit: &mut dyn FnMut(Value)) {
        // Entries already opened are no longer reachable through the helper.
        let pending = self.methods.iter().zip(&self.iterables).skip(self.position);
        for (&method, &iterable) in pending {
            visit(method);
            visit(iterable);
        }
    }
}

impl Runtime<'_> {
    pub(super) fn create_concat(&self, args: &[R]) -> Result<R, Error> {
        let realm = self.realm();
        let [methods, iterables] = args else {
            return Err(Error::Heap);
        };
        // The arrays stay in registers, so their elements survive this.
        realm.collect()?;
        let count = methods.object()?.array_length_any()?;
        let elements = |array: &R| -> Result<Vec<Value>, Error> {
            let array = array.object()?;
            (0..count)
                .map(|index| realm.store_with(array.array_get(index)?, false))
                .collect()
        };
        let concat = Concat {
            methods: elements(methods)?,
            iterables: elements(iterables)?,
            position: 0,
        };
        let helper = Helper {
            kind: IteratorBuiltin::Concat,
            state: State::Initial,
            // Any value but undefined, which resuming reads as finished.
            iterator: Value::Scalar(Word::TRUE),
            next: Value::UNDEFINED,
            callback: Value::UNDEFINED,
            count: 0.,
            inner: None,
            window: None,
            zip: None,
            concat: Some(Box::new(concat)),
        };
        realm.iterator_object(realm.prototypes()?.iterator.helper, Slot::Lazy(helper))
    }

    pub(super) fn concat_op(&self, op: IteratorOp, args: &[R]) -> Result<R, Error> {
        let realm = self.realm();
        let slot = args[0]
            .object()
            .ok()
            .and_then(|o| realm.iterator_slots.borrow().get(&o.identity()).cloned())
            .ok_or(Error::Heap)?;
        // Release the borrow before loading the result can collect.
        let value = match &mut *slot.borrow_mut() {
            Slot::Lazy(Helper {
                concat: Some(concat),
                ..
            }) => {
                if op == IteratorOp::ConcatMethod {
                    concat.methods.get(concat.position).copied()
                } else {
                    let iterable = concat.iterables.get(concat.position).copied();
                    concat.position += 1;
                    iterable
                }
            }
            _ => return Err(Error::Heap),
        };
        realm.load(value.unwrap_or(Value::UNDEFINED))
    }
}
