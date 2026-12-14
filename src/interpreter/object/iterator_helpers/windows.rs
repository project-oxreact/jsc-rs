// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause. Semantics and diagnostics adapted from
// WebKit builtins/JSIteratorPrototype.js; see src/compiler/ITERATOR-LICENSES.
//! The sliding buffer behind `Iterator.prototype.windows`. It lives in the
//! helper's traced slot; script only ever sees copies of it.
use super::*;
use std::collections::VecDeque;

pub(super) struct Window {
    size: usize,
    /// `chunks`: a full buffer is yielded and emptied instead of slid.
    chunked: bool,
    partial: bool,
    /// An undersized window was yielded after the underlying iterator ended.
    spent: bool,
    items: VecDeque<Value>,
}

impl Window {
    pub(super) fn visit(&self, visit: &mut dyn FnMut(Value)) {
        self.items.iter().copied().for_each(visit);
    }
}

impl Runtime<'_> {
    pub(super) fn window_op(&self, op: IteratorOp, args: &[R], site: Site<'_>) -> Result<R, Error> {
        use IteratorOp::*;
        let realm = self.realm();
        if op == WindowCheck || op == ChunkCheck {
            let method = if op == ChunkCheck {
                "chunks"
            } else {
                "windows"
            };
            let size = args[0].as_scalar().and_then(Word::as_number);
            // Infinity is not integral, although its remainder is NaN.
            let Some(size) = size.filter(|n| n % 1. == 0.) else {
                return Err(self.throw_type_error(
                    &format!("Iterator.prototype.{method} requires that first argument be an integral Number."),
                    site,
                ));
            };
            if !(1. ..=4_294_967_295.).contains(&size) {
                return Err(self.throw_range_error(
                    &format!("Iterator.prototype.{method} requires that first argument be between 1 and 2**32 - 1."),
                    site,
                ));
            }
            if op == ChunkCheck {
                return Ok(Word::UNDEFINED.into());
            }
            let undersized = &args[1];
            if !undersized.as_scalar().is_some_and(Word::is_undefined)
                && !(undersized.is_string_like()
                    && matches!(
                        undersized.try_display(HOST_STRING_LIMIT)?.as_str(),
                        "only-full" | "allow-partial"
                    ))
            {
                return Err(self.throw_type_error(
                    "Iterator.prototype.windows requires that second argument be \"only-full\" or \"allow-partial\".",
                    site,
                ));
            }
            return Ok(Word::UNDEFINED.into());
        }
        if op == WindowCreate {
            realm.collect()?;
            let window = Window {
                chunked: args[3].as_scalar().and_then(Word::as_bool) == Some(true),
                size: args[2].try_to_number()? as usize,
                partial: args[3].is_string_like()
                    && args[3].try_display(HOST_STRING_LIMIT)? == "allow-partial",
                spent: false,
                items: VecDeque::new(),
            };
            let helper = Helper {
                kind: IteratorBuiltin::Windows,
                state: State::Initial,
                iterator: realm.store_with(args[0].clone(), false)?,
                next: realm.store_with(args[1].clone(), false)?,
                callback: Value::UNDEFINED,
                count: 0.,
                inner: None,
                zip: None,
                concat: None,
                window: Some(Box::new(window)),
            };
            // Both kinds resume through the same step.
            let proto = realm.prototypes()?.iterator.helper;
            return realm.iterator_object(proto, Slot::Lazy(helper));
        }
        let slot = args[0]
            .object()
            .ok()
            .and_then(|o| realm.iterator_slots.borrow().get(&o.identity()).cloned())
            .ok_or(Error::Heap)?;
        let item = if op == WindowPush {
            realm.collect()?;
            Some(realm.store_with(args[1].clone(), false)?)
        } else {
            None
        };
        // Copy the handles out and release the slot before allocating.
        let mut emptied = false;
        let copy: Vec<Value> = {
            let mut slot = slot.borrow_mut();
            let window = match &mut *slot {
                Slot::Lazy(Helper {
                    window: Some(window),
                    ..
                }) => window,
                // A finished helper has nothing left to close.
                _ => return Ok(Word::from_bool(false).into()),
            };
            match op {
                WindowSpent => return Ok(Word::from_bool(window.spent).into()),
                WindowPush => {
                    if window.items.len() == window.size {
                        window.items.pop_front();
                    }
                    window.items.extend(item);
                    if window.items.len() < window.size {
                        return Ok(Word::UNDEFINED.into());
                    }
                }
                _ => {
                    let short = !window.items.is_empty() && window.items.len() < window.size;
                    if !((window.partial || window.chunked) && short) {
                        return Ok(Word::UNDEFINED.into());
                    }
                    window.spent = true;
                }
            }
            let items = window.items.iter().copied().collect();
            // A yielded chunk is not revisited. The values stay rooted by
            // the registers and the loads below, which precede allocation.
            if window.chunked && op == WindowPush {
                emptied = true;
            }
            items
        };
        let values = copy
            .into_iter()
            .map(|value| realm.load(value))
            .collect::<Result<Vec<_>, _>>()?;
        if emptied
            && let Slot::Lazy(Helper {
                window: Some(window),
                ..
            }) = &mut *slot.borrow_mut()
        {
            window.items.clear();
        }
        self.array(values)
    }
}
