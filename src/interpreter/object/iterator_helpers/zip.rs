// SPDX-License-Identifier: BSD-3-Clause
//! Slots of an `Iterator.zip` helper. The algorithm runs as bytecode. Only
//! its iterator lists live here, traced through the owning helper.

use super::*;

pub(super) struct Zip {
    mode: f64,
    iterators: Vec<Option<Value>>,
    nexts: Vec<Value>,
    padding: Vec<Value>,
    open: Vec<Value>,
    /// The property keys of `zipKeyed`; absent for `zip`.
    keys: Option<Vec<Value>>,
}

impl Zip {
    pub(super) fn visit(&self, visit: &mut dyn FnMut(Value)) {
        let iterators = self.iterators.iter().flatten();
        for &value in iterators
            .chain(&self.nexts)
            .chain(&self.padding)
            .chain(&self.open)
            .chain(self.keys.iter().flatten())
        {
            visit(value);
        }
    }

    fn step(&mut self, op: IteratorOp, index: usize) -> Option<Value> {
        use IteratorOp::*;
        let count = |length: usize| Value::number(length as f64);
        Some(match op {
            ZipMode => Value::number(self.mode),
            ZipCount => count(self.iterators.len()),
            ZipOpenCount => count(self.open.len()),
            ZipIterator => (*self.iterators.get(index)?).unwrap_or(Value::NULL),
            ZipNext => *self.nexts.get(index)?,
            ZipPadding => *self.padding.get(index)?,
            ZipOpen => *self.open.get(index)?,
            ZipRetire => {
                if let Some(iterator) = self.iterators.get_mut(index)?.take()
                    && let Some(position) = self.open.iter().position(|&open| open == iterator)
                {
                    self.open.remove(position);
                }
                Value::UNDEFINED
            }
            _ => return None,
        })
    }
}

impl Runtime<'_> {
    pub(super) fn zip_op(&self, op: IteratorOp, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let realm = self.realm();
        let slot = args[0]
            .object()
            .ok()
            .and_then(|o| realm.iterator_slots.borrow().get(&o.identity()).cloned())
            .ok_or_else(|| self.throw_type_error(INVALID_HELPER, site))?;
        let index = match args.get(1) {
            Some(index) => index.try_to_number()? as usize,
            None => 0,
        };
        // Release the borrow before loading the result can collect.
        let value = match &mut *slot.borrow_mut() {
            Slot::Lazy(helper) => helper.zip.as_mut().and_then(|zip| zip.step(op, index)),
            _ => None,
        };
        realm.load(value.ok_or(Error::Heap)?)
    }

    /// `zipKeyed` yields a prototype-less object in key order; `zip` the
    /// array it was given. Defining on a fresh object is not observable.
    pub(super) fn zip_result(&self, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let realm = self.realm();
        let [owner, results] = args else {
            return Err(Error::Heap);
        };
        let slot = owner
            .object()
            .ok()
            .and_then(|o| realm.iterator_slots.borrow().get(&o.identity()).cloned())
            .ok_or_else(|| self.throw_type_error(INVALID_HELPER, site))?;
        let keys = match &*slot.borrow() {
            Slot::Lazy(Helper { zip: Some(zip), .. }) => zip.keys.clone(),
            _ => return Err(Error::Heap),
        };
        let Some(keys) = keys else {
            return Ok(results.clone());
        };
        realm.collect()?;
        let object = realm.space.new_object(None).map_err(|_| Error::Heap)?;
        let object = realm.load(object)?;
        let id = object.object()?.identity();
        let results = results.object()?;
        for (index, key) in (0..).zip(keys) {
            let key = realm.load(key)?.key().map_err(|_| Error::Heap)?;
            let value = realm.store(results.array_get(index)?)?;
            if !matches!(realm.space.create_data_property(id, &key, value), Ok(true)) {
                return Err(Error::Heap);
            }
        }
        Ok(object)
    }

    pub(super) fn create_zip(&self, args: &[R]) -> Result<R, Error> {
        let realm = self.realm();
        let [iterators, nexts, padding, mode, keys] = args else {
            return Err(Error::Heap);
        };
        let mode = mode.try_to_number()?;
        // The arrays stay in registers, so their elements survive this.
        realm.collect()?;
        let elements = |array: &R| -> Result<Vec<Value>, Error> {
            let array = array.object()?;
            (0..array.array_length_any()?)
                .map(|index| realm.store_with(array.array_get(index)?, false))
                .collect()
        };
        let iterators = elements(iterators)?;
        let keys = match keys {
            R::Object(_) => Some(elements(keys)?),
            _ => None,
        };
        let zip = Zip {
            keys,
            mode,
            open: iterators.clone(),
            iterators: iterators.into_iter().map(Some).collect(),
            nexts: elements(nexts)?,
            padding: elements(padding)?,
        };
        let helper = Helper {
            kind: IteratorBuiltin::Zip,
            state: State::Initial,
            // Any value but undefined, which resuming reads as finished.
            iterator: Value::Scalar(Word::TRUE),
            next: Value::UNDEFINED,
            callback: Value::UNDEFINED,
            count: 0.,
            inner: None,
            window: None,
            concat: None,
            zip: Some(Box::new(zip)),
        };
        realm.iterator_object(realm.prototypes()?.iterator.helper, Slot::Lazy(helper))
    }
}
