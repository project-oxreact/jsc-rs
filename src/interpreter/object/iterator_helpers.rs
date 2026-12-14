// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause. Iterator algorithms and diagnostics
// adapted from WebKit under the terms in src/compiler/ITERATOR-LICENSES.
use super::*;
use crate::{interpreter::WellKnown, property::Descriptor};

mod concat;
mod windows;
mod zip;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum IteratorBuiltin {
    Construct,
    From,
    Concat,
    Zip,
    ZipKeyed,
    Windows,
    Chunks,
    Includes,
    Join,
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
    Dispose,
    Getter { tag: bool },
    Setter { tag: bool },
}
impl IteratorBuiltin {
    pub(crate) fn length(self) -> u32 {
        match self {
            Self::Setter { .. }
            | Self::FlatMap
            | Self::Map
            | Self::Filter
            | Self::Take
            | Self::Drop
            | Self::From
            | Self::Zip
            | Self::ZipKeyed
            | Self::Windows
            | Self::Chunks
            | Self::Includes
            | Self::Join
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
    Prototype,
    Instance,
    Flattenable {
        reject_strings: bool,
    },
    Inner,
    InnerNext,
    SetInner,
    ClearInner,
    Wrap,
    AsyncWrap,
    SyncIterator,
    SyncNext,
    WrappedIterator,
    WrappedNext,
    CheckLimit(IteratorBuiltin),
    Lazy(IteratorBuiltin),
    Enter {
        closing: bool,
    },
    Is(IteratorBuiltin),
    Next,
    Callback,
    Index,
    Consume,
    Suspend,
    Complete,
    /// From the arrays of iterators, `next` methods and padding, and the mode.
    ZipCreate,
    ZipMode,
    ZipCount,
    ZipOpenCount,
    /// The iterator at an index, or null once it has finished.
    ZipIterator,
    ZipNext,
    ZipPadding,
    /// `openIters`, in the order in which closing walks it backwards.
    ZipOpen,
    /// Drop the iterator at an index after it finished or failed.
    ZipRetire,
    /// The yielded value: the array itself, or an object with the keys.
    ZipResult,
    /// From the open methods and iterables of `Iterator.concat`.
    ConcatCreate,
    /// The next open method, or undefined when none is left.
    ConcatMethod,
    /// The iterable that method belongs to. Advances past it.
    ConcatIterable,
    /// Classify the second argument of `includes`: a count, -1 or -2.
    IncludesSkip,
    /// Validate the size of `chunks`.
    ChunkCheck,
    /// Validate the size and the undersized mode.
    WindowCheck,
    WindowCreate,
    WindowPush,
    /// The undersized window left when the iterator ends, if wanted.
    WindowRest,
    WindowSpent,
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
    /// Returning a zip that never ran: finished to script, still closing.
    Closing,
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
    zip: Option<Box<zip::Zip>>,
    concat: Option<Box<concat::Concat>>,
    window: Option<Box<windows::Window>>,
}

pub(super) enum Slot {
    Done,
    Lazy(Helper),
    Wrapper { iterator: Value, next: Value },
    AsyncFromSync { iterator: Value, next: Value },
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
                if let Some(window) = &h.window {
                    window.visit(visit);
                }
                if let Some(zip) = &h.zip {
                    zip.visit(visit);
                }
                if let Some(concat) = &h.concat {
                    concat.visit(visit);
                }
            }
            Self::Wrapper { iterator, next } | Self::AsyncFromSync { iterator, next } => {
                visit(iterator);
                visit(next);
            }
        }
    }
}

impl Realm {
    pub(super) fn is_iterator_accessor(&self, id: Value) -> bool {
        matches!(
            self.host_constructors.borrow().get(&id),
            Some(HostConstructor::Builtin(BuiltinFrame::Iterator(
                IteratorBuiltin::Getter { .. } | IteratorBuiltin::Setter { .. }
            )))
        )
    }

    // This is used only after an ordinary lookup missed. Walk the
    // concrete links without invoking any proxy traps a second time.
    pub(super) fn inherits_iterator(&self, id: Value) -> Result<bool, Error> {
        let globals = self.globals.roots.borrow();
        let mut link = Some(id);
        while let Some(current) = link {
            if globals.iter().any(|g| g.iterator_prototype == current) {
                return Ok(true);
            }
            link = self
                .space
                .get_prototype_of(current)
                .map_err(|_| Error::Heap)?;
        }
        Ok(false)
    }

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
        let identity = self
            .space
            .get(proto, &self.well_known_key(WellKnown::Iterator)?, proto)?;
        self.name_intrinsic(identity, function, "[Symbol.iterator]", 0.)?;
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
                            "SetterThatIgnoresPrototypeProperties was called on a home object.",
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
            // ObjectSpace handles inherited property reads and writes.
            // Extracted accessors are first-class calls, which may in
            // turn run a user setter or proxy trap in a VM frame.
            let tag = value != constructor;
            let name = if tag { "" } else { "constructor" };
            for (id, prefix, method) in [(get, "get", Getter { tag }), (set, "set", Setter { tag })]
            {
                self.name_intrinsic(
                    id,
                    function,
                    &format!("{prefix} {name}"),
                    f64::from(method.length()),
                )?;
                self.host_constructors
                    .borrow_mut()
                    .insert(id, HostConstructor::Builtin(BuiltinFrame::Iterator(method)));
            }
            self.space.define_own_property(
                proto,
                &key,
                &Descriptor::accessor(Some(get), Some(set), Some(false), Some(true)),
            )?;
        }
        for (owner, name, method) in [
            (constructor, "from", From),
            (constructor, "concat", Concat),
            (constructor, "zip", Zip),
            (constructor, "zipKeyed", ZipKeyed),
            (wrapper, "next", WrapperNext),
            (wrapper, "return", WrapperReturn),
            (proto, "toArray", ToArray),
            (proto, "forEach", ForEach),
            (proto, "some", SomeMatch),
            (proto, "every", Every),
            (proto, "find", Find),
            (proto, "reduce", Reduce),
            (proto, "map", Map),
            (proto, "filter", Filter),
            (proto, "take", Take),
            (proto, "drop", Drop),
            (proto, "flatMap", FlatMap),
            (proto, "chunks", Chunks),
            (proto, "windows", Windows),
            (proto, "includes", Includes),
            (proto, "join", Join),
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
        let dispose = self.dynamic_intrinsic(
            function,
            "[Symbol.dispose]",
            HostConstructor::Builtin(BuiltinFrame::Iterator(Dispose)),
        )?;
        self.space.define_own_property(
            proto,
            &self.well_known_key(WellKnown::Dispose)?,
            &Descriptor::data(Some(dispose), Some(true), Some(false), Some(true)),
        )?;
        Ok(Roots {
            constructor,
            wrapper,
            helper,
        })
    }

    pub(super) fn async_from_sync_prototype(
        self: &Rc<Self>,
        parent: Value,
        function: Value,
    ) -> Result<Value, ObjError> {
        use crate::interpreter::ResumeMode;
        let prototype = self.space.new_object(Some(parent))?;
        for (name, mode) in [
            ("next", ResumeMode::Next),
            ("return", ResumeMode::Return),
            ("throw", ResumeMode::Throw),
        ] {
            let method = self.dynamic_intrinsic(
                function,
                name,
                HostConstructor::Builtin(BuiltinFrame::AsyncFromSync(mode, false)),
            )?;
            self.space.define_own_property(
                prototype,
                &name.into(),
                &Descriptor::data(Some(method), Some(true), Some(false), Some(true)),
            )?;
        }
        Ok(prototype)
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
            Prototype => realm.load(roots.iterator_prototype),
            Constructor => realm.load(roots.iterator.constructor),
            Instance => {
                let proto = match args[0].object() {
                    Ok(object) => object.identity(),
                    Err(_) => match args.get(1) {
                        Some(target @ R::Object(_)) => {
                            realm.constructor_roots(target)?.iterator_prototype
                        }
                        _ => roots.iterator_prototype,
                    },
                };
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
            Wrap | AsyncWrap => {
                realm.collect()?;
                let iterator = realm.store_with(args[0].clone(), false)?;
                let next = realm.store_with(args[1].clone(), false)?;
                if op == AsyncWrap {
                    realm.iterator_object(
                        roots.async_from_sync,
                        Slot::AsyncFromSync { iterator, next },
                    )
                } else {
                    realm.iterator_object(roots.iterator.wrapper, Slot::Wrapper { iterator, next })
                }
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
                    zip: None,
                    concat: None,
                    window: None,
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
            ZipCreate => self.create_zip(args),
            ConcatCreate => self.create_concat(args),
            ConcatMethod | ConcatIterable => self.concat_op(op, args),
            IncludesSkip => self.includes_skip(&args[0]),
            ChunkCheck | WindowCheck | WindowCreate | WindowPush | WindowRest | WindowSpent => {
                self.window_op(op, args, site)
            }
            ZipMode | ZipCount | ZipOpenCount | ZipIterator | ZipNext | ZipPadding | ZipOpen
            | ZipRetire => self.zip_op(op, args, site),
            ZipResult => self.zip_result(args, site),
            SyncIterator | SyncNext => {
                let value = args[0]
                    .object()
                    .ok()
                    .and_then(|o| realm.iterator_slots.borrow().get(&o.identity()).cloned())
                    .and_then(|slot| match *slot.borrow() {
                        Slot::AsyncFromSync { iterator, next } => {
                            Some(if op == SyncNext { next } else { iterator })
                        }
                        _ => None,
                    });
                realm.load(value.ok_or_else(|| {
                    self.throw_type_error("Expected an Async-from-Sync Iterator", site)
                })?)
            }
            WrappedIterator | WrappedNext => {
                let slot = args[0]
                    .object()
                    .ok()
                    .and_then(|o| realm.iterator_slots.borrow().get(&o.identity()).cloned());
                let value = slot.and_then(|slot| match *slot.borrow() {
                    Slot::Wrapper { iterator, next } => Some(if op == WrappedIterator {
                        iterator
                    } else {
                        next
                    }),
                    _ => None,
                });
                let Some(value) = value else {
                    return Err(self.throw_type_error(
                        "%WrapForValidIteratorPrototype%.next requires that |this| be a WrapForValidIteratorPrototype object",
                        site,
                    ));
                };
                realm.load(value)
            }
        }
    }
}

impl Runtime<'_> {
    // `includes` validates its count without converting it.
    fn includes_skip(&self, value: &R) -> Result<R, Error> {
        let number = value.as_scalar().and_then(Word::as_number);
        let code = match number {
            Some(n) if n == f64::INFINITY => n,
            Some(n) if n == f64::NEG_INFINITY => -2.,
            Some(n) if n % 1. != 0. => -1.,
            Some(n) if !(0. ..=9_007_199_254_740_991.).contains(&n) => -2.,
            Some(n) => n,
            None => -1.,
        };
        Ok(Word::from_number_purified(code).into())
    }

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
            Self::Wrapper { .. } | Self::AsyncFromSync { .. } => return Err(INVALID_HELPER),
            Self::Done => return Ok(Value::UNDEFINED),
            Self::Lazy(h) => h,
        };
        let boolean = |b| Value::Scalar(Word::from_bool(b));
        Ok(match op {
            Enter { closing } => {
                if h.state == State::Running {
                    return Err("Generator is executing");
                }
                if h.state == State::Closing {
                    return Ok(Value::UNDEFINED);
                }
                let iterator = h.iterator;
                if closing && h.state == State::Initial && h.concat.is_some() {
                    // Nothing is open, so there is nothing to close.
                    *self = Self::Done;
                    return Ok(Value::UNDEFINED);
                } else if closing && h.state == State::Initial && h.zip.is_some() {
                    h.state = State::Closing;
                } else if closing && h.state == State::Initial {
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
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{heap::CollectionScope, interpreter::ResumeMode};

    #[test]
    fn async_from_sync_prototypes_and_edges() {
        let realm = Rc::new(Realm::default());
        let roots = realm.prototypes().unwrap();
        let foreign = realm.build_global().unwrap();
        assert_ne!(roots.async_from_sync, foreign.async_from_sync);
        for p in [roots, foreign] {
            for child in [p.async_generator, p.async_from_sync] {
                assert_eq!(
                    realm.space.get_prototype_of(child).unwrap(),
                    Some(p.async_iterator)
                );
            }
            let proto = realm.root(p.async_from_sync).unwrap();
            for (name, mode) in [
                ("next", ResumeMode::Next),
                ("return", ResumeMode::Return),
                ("throw", ResumeMode::Throw),
            ] {
                let prop = proto.own_data_property(&name.into()).unwrap();
                assert!(prop.configurable && prop.writable && !prop.enumerable);
                assert_eq!(
                    prop.value.object().unwrap().host_constructor(),
                    Some(HostConstructor::Builtin(BuiltinFrame::AsyncFromSync(
                        mode, false
                    )))
                );
            }
        }
        let runtime = Runtime::new(&realm);
        let op = |step, args: &[R]| {
            runtime
                .iterator_op(
                    step,
                    args,
                    Site {
                        offset: 0,
                        text: &[],
                    },
                )
                .unwrap()
        };
        let it = realm.create(None).unwrap();
        let original = it.object().unwrap().identity();
        let wrapped = op(IteratorOp::AsyncWrap, &[it, R::text("cached")]);
        let id = wrapped.object().unwrap().identity();
        runtime.collect_garbage(CollectionScope::Full).unwrap();
        assert_eq!(
            op(IteratorOp::SyncIterator, std::slice::from_ref(&wrapped))
                .object()
                .unwrap()
                .identity(),
            original
        );
        assert_eq!(op(IteratorOp::SyncNext, &[wrapped]).to_string(), "cached");
        runtime.collect_garbage(CollectionScope::Full).unwrap();
        assert!(!realm.iterator_slots.borrow().contains_key(&id));
        assert!(!realm.space.vm().is_live(original).unwrap_or(false));
    }
}
