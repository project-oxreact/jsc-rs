// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause. Iterator algorithms and diagnostics
// adapted from WebKit under the terms in src/compiler/ITERATOR-LICENSES.
use super::*;
use crate::{interpreter::WellKnown, property::Descriptor};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum IteratorBuiltin {
    Construct,
    From,
    WrapperNext,
    WrapperReturn,
    ToArray,
    ForEach,
    Reduce,
    SomeMatch,
    Every,
    Find,
    Map,
    Filter,
    FlatMap,
    Take,
    Drop,
    HelperNext,
    HelperReturn,
}
impl IteratorBuiltin {
    pub(crate) fn length(self) -> u32 {
        match self {
            Self::FlatMap
            | Self::Map
            | Self::Filter
            | Self::Take
            | Self::Drop
            | Self::From
            | Self::ForEach
            | Self::Reduce
            | Self::SomeMatch
            | Self::Every
            | Self::Find => 1,
            _ => 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum IteratorOp {
    Constructor,
    Instance,
    Flattenable { reject_strings: bool },
    Inner,
    InnerNext,
    SetInner,
    ClearInner,
    Wrap,
    WrappedIterator,
    WrappedNext,
    CheckLimit(IteratorBuiltin),
    Lazy(IteratorBuiltin),
    Enter { closing: bool },
    Is(IteratorBuiltin),
    Next,
    Callback,
    Index,
    Consume,
    Suspend,
    Complete,
}

#[derive(Clone, Copy)]
pub(super) struct Roots {
    constructor: Value,
    wrapper: Value,
    helper: Value,
}
impl Roots {
    pub(super) fn values(self) -> [Value; 3] {
        [self.constructor, self.wrapper, self.helper]
    }
}

// Slots contain heap handles only. Their owner traces the outgoing edges,
// so even a callback that closes over its own iterator can be collected.
#[derive(Clone, Copy, PartialEq)]
enum State {
    Initial,
    Running,
    Suspended,
}

pub(super) struct Helper {
    kind: IteratorBuiltin,
    state: State,
    iterator: Value,
    next: Value,
    callback: Value,
    // The current callback index or the remaining take/drop count.
    count: f64,
    inner: Option<(Value, Value)>,
}

pub(super) enum Slot {
    Done,
    Lazy(Helper),
    Wrapper { iterator: Value, next: Value },
}
impl Slot {
    fn visit(&self, visit: &mut dyn FnMut(Value)) {
        match *self {
            Self::Done => {}
            Self::Lazy(ref h) => {
                visit(h.iterator);
                visit(h.next);
                visit(h.callback);
                if let Some((iter, next)) = h.inner {
                    visit(iter);
                    visit(next);
                }
            }
            Self::Wrapper { iterator, next } => {
                visit(iterator);
                visit(next);
            }
        }
    }
}

impl Realm {
    pub(super) fn install_iterator(
        self: &Rc<Self>,
        global: Value,
        proto: Value,
        function: Value,
    ) -> Result<Roots, ObjError> {
        use IteratorBuiltin::*;
        let constructor =
            self.dynamic_intrinsic(function, "Iterator", HostConstructor::Iterator)?;
        let wrapper = self.space.new_object(Some(proto))?;
        let helper = self.space.new_object(Some(proto))?;
        self.define_tag(helper, "Iterator Helper")?;
        let define = |owner, name: &str, v, mutable| {
            self.space.define_own_property(
                owner,
                &name.into(),
                &Descriptor::data(Some(v), Some(mutable), Some(false), Some(mutable)),
            )
        };
        define(global, "Iterator", constructor, true)?;
        define(constructor, "prototype", proto, false)?;
        for (owner, name, method) in [
            (constructor, "from", From),
            (wrapper, "next", WrapperNext),
            (wrapper, "return", WrapperReturn),
            (proto, "toArray", ToArray),
            (proto, "forEach", ForEach),
            (proto, "reduce", Reduce),
            (proto, "some", SomeMatch),
            (proto, "every", Every),
            (proto, "find", Find),
            (proto, "map", Map),
            (proto, "filter", Filter),
            (proto, "flatMap", FlatMap),
            (proto, "take", Take),
            (proto, "drop", Drop),
            (helper, "next", HelperNext),
            (helper, "return", HelperReturn),
        ] {
            let f = self.dynamic_intrinsic(
                function,
                name,
                HostConstructor::Builtin(BuiltinFrame::Iterator(method)),
            )?;
            define(owner, name, f, true)?;
        }
        for (key, value) in [
            (PropertyKey::from("constructor"), constructor),
            (
                self.well_known_key(WellKnown::ToStringTag)?,
                self.prototype_string("Iterator")?,
            ),
        ] {
            let get = self
                .space
                .new_function(Rc::new(|_, call| Ok(call.captures[0])), vec![value])?;
            let property = key.clone();
            let set = self.space.new_function(
                Rc::new(move |space, call| {
                    let receiver = call.this;
                    if receiver == call.captures[0] {
                        return Err(ObjError::TypeError(
                            "Cannot set property on Iterator.prototype",
                        ));
                    }
                    let v = call.args.first().copied().unwrap_or(Value::UNDEFINED);
                    let ok = if space.get_own_property(receiver, &property)?.is_some() {
                        space.set(receiver, &property, v, receiver)?
                    } else {
                        space.create_data_property(receiver, &property, v)?
                    };
                    if !ok {
                        return Err(ObjError::TypeError("Cannot set iterator property"));
                    }
                    Ok(Value::UNDEFINED)
                }),
                vec![proto],
            )?;
            self.space.define_own_property(
                proto,
                &key,
                &Descriptor::accessor(Some(get), Some(set), Some(false), Some(true)),
            )?;
        }
        Ok(Roots {
            constructor,
            wrapper,
            helper,
        })
    }

    // The caller collects before storing any values. In particular, a
    // non-callable next may be a string whose cell isn't rooted until here.
    fn iterator_object(self: &Rc<Self>, proto: Value, slot: Slot) -> Result<R, Error> {
        let id = self
            .space
            .new_object(Some(proto))
            .map_err(|_| Error::Heap)?;
        let slot = Rc::new(RefCell::new(slot));
        let edges = slot.clone();
        self.space
            .set_edge_source(id, Rc::new(move |visit| edges.borrow().visit(visit)))
            .map_err(|_| Error::Heap)?;
        self.iterator_slots.borrow_mut().insert(id, slot);
        self.load(id)
    }
}

impl Runtime<'_> {
    pub(crate) fn iterator_op(
        &self,
        op: IteratorOp,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        use IteratorOp::*;
        let realm = self.realm();
        let roots = realm.prototypes()?;
        match op {
            Constructor => realm.load(roots.iterator.constructor),
            Instance => {
                let proto = args[0]
                    .object()
                    .map_or(roots.iterator_prototype, ObjectRef::identity);
                realm.collect()?;
                let id = realm
                    .space
                    .new_object(Some(proto))
                    .map_err(|_| Error::Heap)?;
                realm.load(id)
            }
            Flattenable { reject_strings } => {
                if !matches!(args[0], R::Object(_)) && (reject_strings || !args[0].is_string_like())
                {
                    return Err(self.throw_type_error(if reject_strings{
                        "GetIteratorFlattenable expects its first argument to be an object"
                    }else{"GetIteratorFlattenable expects its first argument to be an object or a string"},site));
                }
                Ok(Word::UNDEFINED.into())
            }
            SetInner => {
                realm.collect()?;
                let inner = (
                    realm.store_with(args[1].clone(), false)?,
                    realm.store_with(args[2].clone(), false)?,
                );
                let slots = realm.iterator_slots.borrow();
                let slot = slots
                    .get(&args[0].object()?.identity())
                    .ok_or(Error::Heap)?;
                let Slot::Lazy(h) = &mut *slot.borrow_mut() else {
                    return Err(Error::Heap);
                };
                h.inner = Some(inner);
                Ok(Word::UNDEFINED.into())
            }
            Wrap => {
                realm.collect()?;
                let iterator = realm.store_with(args[0].clone(), false)?;
                let next = realm.store_with(args[1].clone(), false)?;
                realm.iterator_object(roots.iterator.wrapper, Slot::Wrapper { iterator, next })
            }
            CheckLimit(kind) => {
                let n = args[0].try_to_number()?;
                let method = if kind == IteratorBuiltin::Take {
                    "take"
                } else {
                    "drop"
                };
                if n.is_nan() || n.trunc() < 0. || (n.is_finite() && n > 9_007_199_254_740_991.) {
                    let reason = if n.is_nan() {
                        "must not be NaN."
                    } else {
                        "must be non-negative safe integer or +Infinity"
                    };
                    return Err(self.throw_range_error(
                        &format!("Iterator.prototype.{method} argument {reason}"),
                        site,
                    ));
                }
                Ok(Word::from_number_purified(n.trunc()).into())
            }
            Lazy(kind) => {
                realm.collect()?;
                let (count, callback) =
                    if matches!(kind, IteratorBuiltin::Take | IteratorBuiltin::Drop) {
                        (args[2].try_to_number()?, Value::UNDEFINED)
                    } else {
                        (0., realm.store_with(args[2].clone(), false)?)
                    };
                let h = Helper {
                    kind,
                    state: State::Initial,
                    inner: None,
                    iterator: realm.store_with(args[0].clone(), false)?,
                    next: realm.store_with(args[1].clone(), false)?,
                    callback,
                    count,
                };
                realm.iterator_object(roots.iterator.helper, Slot::Lazy(h))
            }
            Inner
            | InnerNext
            | ClearInner
            | Enter { .. }
            | Is(_)
            | Next
            | Callback
            | Index
            | Consume
            | Suspend
            | Complete => self.helper_state(op, args, site),
            WrappedIterator | WrappedNext => {
                let slot = args[0]
                    .object()
                    .ok()
                    .and_then(|o| realm.iterator_slots.borrow().get(&o.identity()).cloned());
                match slot.as_deref().map(RefCell::borrow).as_deref(){
                    Some(Slot::Wrapper{iterator,next})=>realm.load(if op==WrappedIterator{*iterator}else{*next}),
                    _=>Err(self.throw_type_error("%WrapForValidIteratorPrototype%.next requires that |this| be a WrapForValidIteratorPrototype object",site))
                }
            }
        }
    }
}

impl Runtime<'_> {
    fn helper_state(&self, op: IteratorOp, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let realm = self.realm();
        let slot = args[0]
            .object()
            .ok()
            .and_then(|o| realm.iterator_slots.borrow().get(&o.identity()).cloned());
        // Drop every borrow before allocating an exception or loading the
        // result. Both the slot owner and callback may be visited by GC.
        let result = match slot {
            Some(slot) => slot.borrow_mut().step(op),
            None => Err(INVALID_HELPER),
        };
        match result {
            Ok(v) => realm.load(v),
            Err(message) => Err(self.throw_type_error(message, site)),
        }
    }
}

const INVALID_HELPER: &str = "|this| should be an iterator helper";

impl Slot {
    fn step(&mut self, op: IteratorOp) -> Result<Value, &'static str> {
        use IteratorOp::*;
        let h = match self {
            Self::Wrapper { .. } => return Err(INVALID_HELPER),
            Self::Done => return Ok(Value::UNDEFINED),
            Self::Lazy(h) => h,
        };
        let boolean = |b| Value::Scalar(Word::from_bool(b));
        Ok(match op {
            Enter { closing } => {
                if h.state == State::Running {
                    return Err("Generator is executing");
                }
                let iterator = h.iterator;
                if closing && h.state == State::Initial {
                    // A return before the first next completes the helper
                    // before looking up the underlying return method.
                    *self = Self::Done;
                } else {
                    h.state = State::Running;
                }
                iterator
            }
            Inner => h.inner.map_or(Value::UNDEFINED, |pair| pair.0),
            InnerNext => h.inner.map_or(Value::UNDEFINED, |pair| pair.1),
            ClearInner => {
                h.inner = None;
                Value::UNDEFINED
            }
            Is(kind) => boolean(h.kind == kind),
            Next => h.next,
            Callback => h.callback,
            Index => {
                let index = h.count;
                h.count += 1.;
                Value::number(index)
            }
            Consume => {
                let remaining = h.count > 0.;
                if remaining {
                    h.count -= 1.;
                }
                boolean(remaining)
            }
            Suspend => {
                h.state = State::Suspended;
                Value::UNDEFINED
            }
            Complete => {
                *self = Self::Done;
                Value::UNDEFINED
            }
            _ => unreachable!(),
        })
    }
}
