// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause. The names in Array.prototype's
// Symbol.unscopables are those of WebKit Source/JavaScriptCore/runtime/
// ArrayPrototype.cpp. See ../WEBKIT-LICENSES.
//! Per-realm roots for shared prototype identities. The heap traces ordinary
//! prototype links and accessor functions. No callback owns a strong realm.
//!
//! The prototypes carry the symbol-keyed members the standard gives them, as
//! real properties with the standard's attributes: `Symbol.toStringTag` on the
//! Map, Set and iterator prototypes, `Symbol.iterator` on the Map, Set, Array,
//! String and `%IteratorPrototype%` prototypes (the same function object as
//! `entries` or `values` where the standard says so), and
//! `Array.prototype[Symbol.unscopables]`. Iteration reads them back, so a
//! script that replaces one is seen (`iteration.rs`).
use super::regex_legacy::LegacyField;
use super::*;
use crate::interpreter::PrototypeKind;
use crate::interpreter::WellKnown;
use crate::objects::CollectionKind;
use crate::property::Descriptor;

const ARRAY_UNSCOPABLES: [&str; 16] = [
    "at",
    "copyWithin",
    "entries",
    "fill",
    "find",
    "findIndex",
    "findLast",
    "findLastIndex",
    "flat",
    "flatMap",
    "includes",
    "keys",
    "toReversed",
    "toSorted",
    "toSpliced",
    "values",
];

/// The array methods that run a callback over the elements and are functions of
/// `Array.prototype`, in the order of `Prototypes::array_iteration`.
const ITERATION_BUILTINS: [(&str, ArrayBuiltin); 13] = [
    ("forEach", ArrayBuiltin::ForEach),
    ("find", ArrayBuiltin::Find),
    ("findIndex", ArrayBuiltin::FindIndex),
    ("findLast", ArrayBuiltin::FindLast),
    ("findLastIndex", ArrayBuiltin::FindLastIndex),
    ("some", ArrayBuiltin::Some),
    ("every", ArrayBuiltin::Every),
    ("reduce", ArrayBuiltin::Reduce),
    ("reduceRight", ArrayBuiltin::ReduceRight),
    ("map", ArrayBuiltin::Map),
    ("filter", ArrayBuiltin::Filter),
    ("flat", ArrayBuiltin::Flat),
    ("flatMap", ArrayBuiltin::FlatMap),
];

#[derive(Clone, Copy)]
pub(super) struct Prototypes {
    pub(super) object: Value,
    pub(super) date: Value,
    date_constructor: Value,
    pub(super) intl: Value,
    pub(super) intl_locale: Value,
    intl_locale_constructor: Value,
    pub(super) collator: Value,
    pub(super) collator_compare: Value,
    pub(super) services: intl::ServiceRoots,
    pub(super) number_format: Value,
    pub(super) number_format_target: Value,
    pub(super) temporal_roots: temporal::TemporalRoots,
    pub(super) date_time_format: Value,
    pub(super) date_time_format_target: Value,
    object_constructor: Value,
    // Compare original identities when taking a data-only context snapshot.
    proto_accessors: (Value, Value),
    object_queries: [Value; 3],
    define_getter: Value,
    define_setter: Value,
    lookup_getter: Value,
    lookup_setter: Value,
    array_at: Value,
    array_slice: Value,
    array_splice: Value,
    array_concat: Value,
    pub(super) array_to_string: Value,
    array_join: Value,
    array_push: Value,
    array_pop: Value,
    array_shift: Value,
    array_unshift: Value,
    array_index_of: Value,
    array_last_index_of: Value,
    array_includes: Value,
    array_with: Value,
    array_to_spliced: Value,
    array_to_locale_string: Value,
    array_sort: Value,
    array_to_sorted: Value,
    array_reverse: Value,
    array_to_reversed: Value,
    array_fill: Value,
    array_copy_within: Value,
    /// The functions of `ITERATION_BUILTINS`, in that order.
    array_iteration: [Value; 13],
    reflect: Value,
    pub(super) global: Value,
    pub(super) script_lexicals: Option<Value>,
    pub(super) array: Value,
    pub(super) array_constructor: Value,
    pub(super) string: Value,
    pub(super) number: Value,
    pub(super) boolean: Value,
    pub(super) number_constructor: Value,
    boolean_constructor: Value,
    pub(super) string_constructor: Value,
    bigint_constructor: Value,
    pub(super) bigint: Value,
    collection_constructors: [Value; 4],
    pub(super) weak_map: Value,
    pub(super) weak_set: Value,
    pub(super) bigint_to_string: Value,
    pub(super) map: Value,
    pub(super) set: Value,
    pub(super) promise: Value,
    pub(super) promise_prototype: Value,
    pub(super) drain: Value,
    pub(super) print: Value,
    pub(super) regexp: Value,
    regexp_constructor: Value,
    pub(super) regexp_flags_getter: Value,
    eval: Value,
    /// Internal script-goal evaluator used by `$.evalScript`.
    eval_script: Value,
    function: Value,
    pub(super) async_from_sync: Value,
    pub(super) async_iterator: Value,
    pub(super) async_generator: Value,
    pub(super) async_function: Value,
    pub(super) async_generator_function: Value,
    pub(super) generator: Value,
    pub(super) generator_function: Value,
    pub(super) function_prototype: Value,
    pub(super) iterator_prototype: Value,
    pub(super) weak_ref: Value,
    pub(super) registry: Value,
    pub(super) disposable_prototypes: [Value; 2],
    pub(super) iterator: iterator_helpers::Roots,
    pub(super) map_iterator: Value,
    pub(super) set_iterator: Value,
    pub(super) array_iterator: Value,
    pub(super) array_values: Value,
    /// `%ThrowTypeError%`.
    pub(super) throw_type_error: Value,
    pub(super) typed_iterator_prototype: Value,
    pub(super) buffers: Option<typed::BufferPrototypes>,
    /// The prototypes of the `WebAssembly` constructors, where the global has
    /// the namespace.
    pub(super) wasm: Option<wasm::Roots>,
    pub(super) string_iterator: Value,
    pub(super) regexp_string_iterator: Value,
    pub(super) symbol: Value,
    /// `Symbol.prototype`, the prototype of every symbol and wrapper.
    pub(super) symbol_prototype: Value,
    pub(super) errors: [Value; super::ERROR_KIND_COUNT],
    pub(super) error_to_string: Value,
    pub(super) error_constructors: [Value; super::ERROR_KIND_COUNT],
    pub(super) object_root_shape: crate::shapes::ShapeId,
    pub(super) array_root_shape: crate::shapes::ShapeId,
}

impl Prototypes {
    /// The function of this realm that is the original of `builtin`, for the few that a call
    /// may run inline while the property it finds is that very function.
    pub(super) fn array_original(self, builtin: ArrayBuiltin) -> Option<Value> {
        match builtin {
            ArrayBuiltin::With => Some(self.array_with),
            ArrayBuiltin::ToSpliced => Some(self.array_to_spliced),
            ArrayBuiltin::Flat => Some(self.array_iteration[11]),
            ArrayBuiltin::FlatMap => Some(self.array_iteration[12]),
            _ => None,
        }
    }

    pub(super) fn array_mutator_original(self, builtin: ArrayBuiltin) -> Option<Value> {
        match builtin {
            ArrayBuiltin::Push => Some(self.array_push),
            ArrayBuiltin::Pop => Some(self.array_pop),
            ArrayBuiltin::Shift => Some(self.array_shift),
            ArrayBuiltin::Unshift => Some(self.array_unshift),
            _ => None,
        }
    }

    /// The internal script-goal evaluator of this global.
    pub(super) fn eval_script_function(self) -> Value {
        self.eval_script
    }

    pub(super) fn roots(self) -> impl Iterator<Item = Value> {
        [
            self.object,
            self.object_constructor,
            self.object_queries[0],
            self.object_queries[1],
            self.object_queries[2],
            self.define_getter,
            self.define_setter,
            self.date,
            self.date_constructor,
            self.intl,
            self.intl_locale,
            self.intl_locale_constructor,
            self.collator,
            self.collator_compare,
            self.number_format,
            self.number_format_target,
            self.date_time_format,
            self.date_time_format_target,
            self.lookup_getter,
            self.lookup_setter,
            self.reflect,
            self.global,
            self.array,
            self.array_constructor,
            self.string,
            self.number,
            self.boolean,
            self.number_constructor,
            self.boolean_constructor,
            self.string_constructor,
            self.bigint_constructor,
            self.bigint,
            self.bigint_to_string,
            self.map,
            self.set,
            self.promise,
            self.promise_prototype,
            self.drain,
            self.print,
            self.regexp,
            self.regexp_constructor,
            self.regexp_flags_getter,
            self.eval,
            self.eval_script,
            self.function,
            self.async_from_sync,
            self.async_iterator,
            self.async_generator,
            self.async_function,
            self.async_generator_function,
            self.generator,
            self.generator_function,
            self.function_prototype,
            self.iterator_prototype,
            self.map_iterator,
            self.set_iterator,
            self.array_iterator,
            self.array_values,
            self.throw_type_error,
            self.typed_iterator_prototype,
            self.string_iterator,
            self.regexp_string_iterator,
            self.symbol,
            self.symbol_prototype,
        ]
        .into_iter()
        .chain(self.services.roots())
        .chain(
            self.buffers
                .into_iter()
                .flat_map(typed::BufferPrototypes::roots),
        )
        .chain(self.script_lexicals)
        .chain(self.wasm.into_iter().flat_map(wasm::Roots::values))
        .chain([self.weak_ref, self.registry])
        .chain(self.disposable_prototypes)
        .chain(self.iterator.values())
        .chain(self.temporal_roots.values())
        .chain([self.weak_map, self.weak_set])
        .chain(self.collection_constructors)
        .chain(self.errors)
        .chain([self.error_to_string])
        .chain(self.error_constructors)
    }
}

impl Realm {
    pub(super) fn prototypes(self: &Rc<Self>) -> Result<Prototypes, Error> {
        if let Some(roots) = self.prototypes.get() {
            return Ok(roots);
        }
        let roots = self.build_global()?;
        self.prototypes.set(Some(roots));
        Ok(roots)
    }

    /// The identities of the original `Array.prototype.push` and `pop` of this realm.
    #[cfg(feature = "baseline-jit")]
    pub(super) fn array_mutator_originals(self: &Rc<Self>) -> Result<(Value, Value), Error> {
        let roots = self.prototypes()?;
        Ok((roots.array_push, roots.array_pop))
    }

    /// The realm's real prototype identity for an unshadowed global.
    pub(super) fn prototype_value(self: &Rc<Self>, kind: PrototypeKind) -> Result<R, Error> {
        let roots = self.prototypes()?;
        let id = match kind {
            PrototypeKind::Array => roots.array,
            PrototypeKind::TypedArray => roots.typed_iterator_prototype,
            PrototypeKind::Object => roots.object,
            PrototypeKind::Number => roots.number,
            PrototypeKind::String => roots.string,
            PrototypeKind::Boolean => roots.boolean,
            PrototypeKind::BigInt => roots.bigint,
            PrototypeKind::Map => roots.map,
            PrototypeKind::Set => roots.set,
            PrototypeKind::Date => roots.date,
            PrototypeKind::RegExp => roots.regexp,
            PrototypeKind::Error(kind) => roots.errors[kind],
        };
        self.load(id)
    }

    /// The realm's first-class `RegExp` constructor function.
    pub(in crate::interpreter) fn regexp_constructor_value(self: &Rc<Self>) -> Result<R, Error> {
        self.load(self.prototypes()?.regexp_constructor)
    }

    /// The `Number` function object.
    pub(super) fn number_constructor_value(self: &Rc<Self>) -> Result<R, Error> {
        self.load(self.prototypes()?.number_constructor)
    }

    /// The `BigInt` function object.
    pub(super) fn bigint_constructor_value(self: &Rc<Self>) -> Result<R, Error> {
        self.load(self.prototypes()?.bigint_constructor)
    }

    /// The `String` function object.
    pub(super) fn string_constructor_value(self: &Rc<Self>) -> Result<R, Error> {
        self.load(self.prototypes()?.string_constructor)
    }

    /// The `Boolean` function object.
    pub(super) fn boolean_constructor_value(self: &Rc<Self>) -> Result<R, Error> {
        self.load(self.prototypes()?.boolean_constructor)
    }

    /// The `Symbol` function object.
    pub(super) fn symbol_object(self: &Rc<Self>) -> Result<R, Error> {
        self.load(self.prototypes()?.symbol)
    }

    pub(crate) fn global_this(self: &Rc<Self>) -> Result<R, Error> {
        if let Some(view) = self.globals.view.get() {
            return self.load(view);
        }
        self.load(self.prototypes()?.global)
    }

    pub(super) fn dynamic_intrinsic(
        self: &Rc<Self>,
        parent: Value,
        name: &str,
        kind: HostConstructor,
    ) -> Result<Value, ObjError> {
        let function = if kind.is_object_intrinsic() {
            self.vm_function(parent)?
        } else {
            let cb = Rc::clone(
                self.not_callable_callback
                    .get_or_init(|| Rc::new(|_, _| Err(ObjError::NotCallable))),
            );
            self.space
                .new_function_with_proto(Some(parent), cb, vec![])?
        };
        let length = match kind {
            HostConstructor::Builtin(frame) => f64::from(frame.length()),
            HostConstructor::TemporalPartial(_) => 2.0,
            HostConstructor::Temporal(ctor) => ctor.length(),
            HostConstructor::Error(AGGREGATE_ERROR) => 2.0,
            HostConstructor::Error(SUPPRESSED_ERROR)
            | HostConstructor::TypedArray(Some(_))
            | HostConstructor::TemporalPlainDate => 3.0,
            HostConstructor::Date => 7.0,
            HostConstructor::IntlService(_)
            | HostConstructor::IntlNumberFormat
            | HostConstructor::IntlDateTimeFormat
            | HostConstructor::IntlCollator
            | HostConstructor::TypedArray(None)
            | HostConstructor::FunctionPrototype
            | HostConstructor::Disposable(_)
            | HostConstructor::Iterator
            | HostConstructor::Collection(_)
            | HostConstructor::CreateGlobalObject
            | HostConstructor::CreateRealm => 0.0,
            HostConstructor::Wasm(function) => f64::from(function.length()),
            _ => 1.0,
        };
        self.name_intrinsic_fields(function, name, length)?;
        self.host_constructors.borrow_mut().insert(function, kind);
        Ok(function)
    }

    pub(super) fn name_intrinsic(
        self: &Rc<Self>,
        function: Value,
        parent: Value,
        name: &str,
        length: f64,
    ) -> Result<(), ObjError> {
        self.space.set_prototype_of(function, Some(parent))?;
        self.name_intrinsic_fields(function, name, length)
    }

    fn name_intrinsic_fields(
        self: &Rc<Self>,
        function: Value,
        name: &str,
        length: f64,
    ) -> Result<(), ObjError> {
        thread_local! {
            static LENGTH_KEY: PropertyKey = PropertyKey::from("length");
            static NAME_KEY: PropertyKey = PropertyKey::from("name");
        }
        // Late intrinsics have no property pointing to them yet. Storing the
        // name can collect once the initial prototype graph is complete.
        let _function_root = if self.globals.initializing.get() {
            None
        } else {
            Some(self.root(function).map_err(|_| ObjError::NotAnObject)?)
        };
        let label = self
            .store(R::text(name))
            .map_err(|_| ObjError::NotAnObject)?;
        LENGTH_KEY.with(|key| {
            self.space.define_own_property(
                function,
                key,
                &Descriptor::data(
                    Some(Value::number(length)),
                    Some(false),
                    Some(false),
                    Some(true),
                ),
            )
        })?;
        NAME_KEY.with(|key| {
            self.space.define_own_property(
                function,
                key,
                &Descriptor::data(Some(label), Some(false), Some(false), Some(true)),
            )
        })?;
        Ok(())
    }

    pub(super) fn install_species(
        self: &Rc<Self>,
        constructor: Value,
        function: Value,
    ) -> Result<(), ObjError> {
        let getter = self
            .space
            .new_function(Rc::new(|_, call| Ok(call.this)), vec![])?;
        self.space.set_prototype_of(getter, Some(function))?;
        self.register_builtin(
            getter,
            "get [Symbol.species]",
            0,
            CollectionKind::Map,
            CollectionFunction::Identity,
        )?;
        self.space.define_own_property(
            constructor,
            &self.well_known_key(WellKnown::Species)?,
            &Descriptor::accessor(Some(getter), None, Some(false), Some(true)),
        )?;
        Ok(())
    }

    pub(super) fn init_prototypes(self: &Rc<Self>) -> Result<Prototypes, ObjError> {
        let space = &self.space;
        self.well_known_cells()?;
        let object = space.new_object(None)?;
        space.make_cacheable_dictionary(object)?;
        let global = space.new_object(Some(object))?;
        space.make_cacheable_dictionary(global)?;
        space.define_own_property(
            global,
            &"globalThis".into(),
            &Descriptor::data(Some(global), Some(true), Some(false), Some(true)),
        )?;
        for (name, value) in [
            ("undefined", Value::UNDEFINED),
            ("NaN", Value::number(f64::NAN)),
            ("Infinity", Value::number(f64::INFINITY)),
        ] {
            space.define_own_property(
                global,
                &name.into(),
                &Descriptor::data(Some(value), Some(false), Some(false), Some(false)),
            )?;
        }
        self.install_proxy_constructor(global, object)?;
        let array = space.new_array(Some(object), 0)?;
        space.make_cacheable_dictionary(array)?;
        let string = space.new_object(Some(object))?;
        space.make_cacheable_dictionary(string)?;
        let number = space.new_object(Some(object))?;
        let boolean = space.new_object(Some(object))?;
        let number_constructor = self.vm_function(object)?;
        let boolean_constructor = self.vm_function(object)?;
        let string_constructor =
            space.new_function(Rc::new(|_, _| Err(ObjError::NotCallable)), vec![])?;
        self.init_string_objects(object, global, (string, string_constructor))?;
        self.init_primitive_objects(
            object,
            global,
            (number, number_constructor),
            (boolean, boolean_constructor),
        )?;
        let bigint = space.new_object(Some(object))?;
        let bigint_constructor = self.vm_function(object)?;
        let bigint_to_string =
            self.init_bigint_objects(object, global, (bigint, bigint_constructor))?;
        let function_prototype =
            self.dynamic_intrinsic(object, "", HostConstructor::FunctionPrototype)?;
        let error_to_string = self.dynamic_intrinsic(
            function_prototype,
            "toString",
            HostConstructor::Builtin(BuiltinFrame::ErrorToString),
        )?;
        let mut errors = [Value::NULL; super::ERROR_KIND_COUNT];
        let mut error_constructors = [Value::NULL; super::ERROR_KIND_COUNT];
        for (kind, name) in super::error_kinds().enumerate() {
            let prototype = if kind == 0 {
                space.new_object(Some(object))?
            } else {
                space.new_object(Some(errors[0]))?
            };
            if kind == 0 {
                space.define_own_property(
                    prototype,
                    &"toString".into(),
                    &Descriptor::data(Some(error_to_string), Some(true), Some(false), Some(true)),
                )?;
            }
            for (key, value) in [
                ("name", self.prototype_string(name)?),
                ("message", self.prototype_string("")?),
            ] {
                space.define_own_property(
                    prototype,
                    &key.into(),
                    &Descriptor::data(Some(value), Some(true), Some(false), Some(true)),
                )?;
            }
            let parent = if kind == 0 {
                function_prototype
            } else {
                error_constructors[0]
            };
            let constructor = self.dynamic_intrinsic(parent, name, HostConstructor::Error(kind))?;
            if is_error_global(name) {
                space.define_own_property(
                    global,
                    &name.into(),
                    &Descriptor::data(Some(constructor), Some(true), Some(false), Some(true)),
                )?;
            }
            space.define_own_property(
                constructor,
                &"prototype".into(),
                &Descriptor::data(Some(prototype), Some(false), Some(false), Some(false)),
            )?;
            if kind == 0 {
                space.define_own_property(
                    constructor,
                    &"stackTraceLimit".into(),
                    &Descriptor::data(Some(Value::int32(100)), Some(true), Some(true), Some(true)),
                )?;
                let capture = self.dynamic_intrinsic(
                    function_prototype,
                    "captureStackTrace",
                    HostConstructor::Builtin(BuiltinFrame::CaptureStackTrace),
                )?;
                space.define_own_property(
                    constructor,
                    &"captureStackTrace".into(),
                    &Descriptor::data(Some(capture), Some(true), Some(false), Some(true)),
                )?;
                let is_error = self.dynamic_intrinsic(
                    function_prototype,
                    "isError",
                    HostConstructor::Builtin(BuiltinFrame::IsError),
                )?;
                space.define_own_property(
                    constructor,
                    &"isError".into(),
                    &Descriptor::data(Some(is_error), Some(true), Some(false), Some(true)),
                )?;
            }
            space.define_own_property(
                prototype,
                &"constructor".into(),
                &Descriptor::data(Some(constructor), Some(true), Some(false), Some(true)),
            )?;
            errors[kind] = prototype;
            error_constructors[kind] = constructor;
        }
        self.define_tag(bigint, "BigInt")?;
        // A proxy receiver runs traps, so its access goes back to the VM frame
        // of the same function. Each body learns its own id once allocated.
        let getter_id = Rc::new(std::cell::Cell::new(Value::UNDEFINED));
        let setter_id = Rc::new(std::cell::Cell::new(Value::UNDEFINED));
        let own = getter_id.clone();
        let getter = space.new_function(
            Rc::new(move |space, call| {
                if space.proxy_slots(call.this)?.is_some() {
                    return Err(ObjError::ScriptAccessor {
                        callee: own.get(),
                        receiver: call.this,
                        argument: None,
                    });
                }
                Ok(space.get_prototype_of(call.this)?.unwrap_or(Value::NULL))
            }),
            vec![],
        )?;
        getter_id.set(getter);
        let own = setter_id.clone();
        let weak = Rc::downgrade(self);
        let setter = space.new_function(
            Rc::new(move |space, call| {
                let Some(&value) = call.args.first() else {
                    return Ok(Value::UNDEFINED);
                };
                if space.proxy_slots(call.this)?.is_some() {
                    return Err(ObjError::ScriptAccessor {
                        callee: own.get(),
                        receiver: call.this,
                        argument: Some(value),
                    });
                }
                let realm = weak.upgrade().ok_or(ObjError::NotAnObject)?;
                let proto = if value == Value::NULL {
                    None
                } else if value.is_cell() && !realm.strings.borrow().contains_key(&value) {
                    Some(value)
                } else {
                    return Ok(Value::UNDEFINED);
                };
                if let Some(reason) = realm.change_prototype(call.this, proto)? {
                    return Err(ObjError::TypeError(reason));
                }
                Ok(Value::UNDEFINED)
            }),
            vec![],
        )?;
        setter_id.set(setter);
        // Keep the object-space callbacks for ordinary inherited property
        // access. Extracted accessors also need callable VM frames so that
        // .call and .apply preserve primitive and nullish receivers.
        for (function, name, frame) in [
            (getter, "get __proto__", BuiltinFrame::ObjectGetProto),
            (setter, "set __proto__", BuiltinFrame::ObjectSetProto),
        ] {
            self.host_constructors
                .borrow_mut()
                .insert(function, HostConstructor::Builtin(frame));
            self.register_owner(function);
            space.set_prototype_of(function, Some(function_prototype))?;
            for (key, value) in [
                ("length", Value::number(0.0)),
                ("name", self.prototype_string(name)?),
            ] {
                space.define_own_property(
                    function,
                    &key.into(),
                    &Descriptor::data(Some(value), Some(false), Some(false), Some(true)),
                )?;
            }
        }
        space.define_own_property(
            object,
            &"__proto__".into(),
            &Descriptor::accessor(Some(getter), Some(setter), Some(false), Some(true)),
        )?;
        space.define_own_property(
            string,
            &"length".into(),
            &Descriptor::data(
                Some(Value::Scalar(Word::from_u32(0))),
                Some(false),
                Some(false),
                Some(false),
            ),
        )?;
        let map = space.new_object(Some(object))?;
        let set = space.new_object(Some(object))?;
        // %IteratorPrototype%, which the three kinds of iterator inherit.
        let iterator_prototype = space.new_object(Some(object))?;
        let identity = space.new_object(Some(object))?;
        self.collection_functions.borrow_mut().insert(
            identity,
            (CollectionKind::Map, CollectionFunction::Identity),
        );
        space.define_own_property(
            iterator_prototype,
            &self.well_known_key(WellKnown::Iterator)?,
            &Descriptor::data(Some(identity), Some(true), Some(false), Some(true)),
        )?;
        let map_iterator = space.new_object(Some(iterator_prototype))?;
        let set_iterator = space.new_object(Some(iterator_prototype))?;
        for (kind, collection, iterator) in [
            (CollectionKind::Map, map, map_iterator),
            (CollectionKind::Set, set, set_iterator),
        ] {
            self.install_collection_methods(collection, iterator, function_prototype, kind)?;
            self.define_tag(
                iterator,
                match kind {
                    CollectionKind::Map => "Map Iterator",
                    CollectionKind::Set => "Set Iterator",
                },
            )?;
        }
        // Typed views share a distinct values function with a receiver
        // brand check. Its identity survives shadowing on individual views.
        let typed_iterator_prototype = space.new_object(Some(object))?;
        let typed_values = space.new_object(Some(function_prototype))?;
        self.register_builtin(
            typed_values,
            "values",
            0,
            CollectionKind::Map,
            CollectionFunction::TypedValues,
        )?;
        for key in [
            PropertyKey::from("values"),
            self.well_known_key(WellKnown::Iterator)?,
        ] {
            space.define_own_property(
                typed_iterator_prototype,
                &key,
                &Descriptor::data(Some(typed_values), Some(true), Some(false), Some(true)),
            )?;
        }
        let array_iterator = space.new_object(Some(iterator_prototype))?;
        self.define_tag(array_iterator, "Array Iterator")?;
        let array_next =
            self.function_value(function_prototype, "next", 0, CollectionFunction::ArrayNext)?;
        space.define_own_property(
            array_iterator,
            &"next".into(),
            &Descriptor::data(Some(array_next), Some(true), Some(false), Some(true)),
        )?;
        let string_iterator_prototype = space.new_object(Some(iterator_prototype))?;
        self.define_tag(string_iterator_prototype, "String Iterator")?;
        let string_next = self.function_value(
            function_prototype,
            "next",
            0,
            CollectionFunction::StringNext,
        )?;
        space.define_own_property(
            string_iterator_prototype,
            &"next".into(),
            &Descriptor::data(Some(string_next), Some(true), Some(false), Some(true)),
        )?;
        let regexp_string_iterator = space.new_object(Some(iterator_prototype))?;
        let regexp_string_next = self.function_value(
            function_prototype,
            "next",
            0,
            CollectionFunction::RegExpStringNext,
        )?;
        space.define_own_property(
            regexp_string_iterator,
            &"next".into(),
            &Descriptor::data(
                Some(regexp_string_next),
                Some(true),
                Some(false),
                Some(true),
            ),
        )?;
        self.define_tag(regexp_string_iterator, "RegExp String Iterator")?;
        // `toString` and `join` are first-class builtins too. Script can read,
        // borrow and proxy them, and conversion of an array-like receiver goes
        // through the live `toString` and `join` it finds by [[Get]].
        let to_string = self.dynamic_intrinsic(
            function_prototype,
            "toString",
            HostConstructor::Builtin(BuiltinFrame::Array(ArrayBuiltin::ToString)),
        )?;
        space.define_own_property(
            array,
            &"toString".into(),
            &Descriptor::data(Some(to_string), Some(true), Some(false), Some(true)),
        )?;
        let join = self.dynamic_intrinsic(
            function_prototype,
            "join",
            HostConstructor::Builtin(BuiltinFrame::Array(ArrayBuiltin::Join)),
        )?;
        space.define_own_property(
            array,
            &"join".into(),
            &Descriptor::data(Some(join), Some(true), Some(false), Some(true)),
        )?;
        // `Array.prototype.at` is a first-class builtin so its length, call
        // and shadowing behavior match the pinned script builtin.
        let at = self.dynamic_intrinsic(
            function_prototype,
            "at",
            HostConstructor::Builtin(BuiltinFrame::Array(ArrayBuiltin::At)),
        )?;
        space.define_own_property(
            array,
            &"at".into(),
            &Descriptor::data(Some(at), Some(true), Some(false), Some(true)),
        )?;
        // `slice` is a function of `Array.prototype` like `at`: a call finds it by [[Get]] on
        // the receiver, and the same function is borrowed, bound and aliased by script.
        let slice = self.dynamic_intrinsic(
            function_prototype,
            "slice",
            HostConstructor::Builtin(BuiltinFrame::Array(ArrayBuiltin::Slice)),
        )?;
        space.define_own_property(
            array,
            &"slice".into(),
            &Descriptor::data(Some(slice), Some(true), Some(false), Some(true)),
        )?;
        // `splice` the same way.
        let splice = self.dynamic_intrinsic(
            function_prototype,
            "splice",
            HostConstructor::Builtin(BuiltinFrame::Array(ArrayBuiltin::Splice)),
        )?;
        space.define_own_property(
            array,
            &"splice".into(),
            &Descriptor::data(Some(splice), Some(true), Some(false), Some(true)),
        )?;
        // `concat` the same way.
        let concat = self.dynamic_intrinsic(
            function_prototype,
            "concat",
            HostConstructor::Builtin(BuiltinFrame::Array(ArrayBuiltin::Concat)),
        )?;
        space.define_own_property(
            array,
            &"concat".into(),
            &Descriptor::data(Some(concat), Some(true), Some(false), Some(true)),
        )?;
        // `push`, `pop`, `shift`, `unshift` and the searches the same way.
        let push = self.dynamic_intrinsic(
            function_prototype,
            "push",
            HostConstructor::Builtin(BuiltinFrame::Array(ArrayBuiltin::Push)),
        )?;
        space.define_own_property(
            array,
            &"push".into(),
            &Descriptor::data(Some(push), Some(true), Some(false), Some(true)),
        )?;
        let pop = self.dynamic_intrinsic(
            function_prototype,
            "pop",
            HostConstructor::Builtin(BuiltinFrame::Array(ArrayBuiltin::Pop)),
        )?;
        space.define_own_property(
            array,
            &"pop".into(),
            &Descriptor::data(Some(pop), Some(true), Some(false), Some(true)),
        )?;
        let shift = self.dynamic_intrinsic(
            function_prototype,
            "shift",
            HostConstructor::Builtin(BuiltinFrame::Array(ArrayBuiltin::Shift)),
        )?;
        space.define_own_property(
            array,
            &"shift".into(),
            &Descriptor::data(Some(shift), Some(true), Some(false), Some(true)),
        )?;
        let unshift = self.dynamic_intrinsic(
            function_prototype,
            "unshift",
            HostConstructor::Builtin(BuiltinFrame::Array(ArrayBuiltin::Unshift)),
        )?;
        space.define_own_property(
            array,
            &"unshift".into(),
            &Descriptor::data(Some(unshift), Some(true), Some(false), Some(true)),
        )?;
        let indexof = self.dynamic_intrinsic(
            function_prototype,
            "indexOf",
            HostConstructor::Builtin(BuiltinFrame::Array(ArrayBuiltin::IndexOf)),
        )?;
        space.define_own_property(
            array,
            &"indexOf".into(),
            &Descriptor::data(Some(indexof), Some(true), Some(false), Some(true)),
        )?;
        let lastindexof = self.dynamic_intrinsic(
            function_prototype,
            "lastIndexOf",
            HostConstructor::Builtin(BuiltinFrame::Array(ArrayBuiltin::LastIndexOf)),
        )?;
        space.define_own_property(
            array,
            &"lastIndexOf".into(),
            &Descriptor::data(Some(lastindexof), Some(true), Some(false), Some(true)),
        )?;
        let includes = self.dynamic_intrinsic(
            function_prototype,
            "includes",
            HostConstructor::Builtin(BuiltinFrame::Array(ArrayBuiltin::Includes)),
        )?;
        space.define_own_property(
            array,
            &"includes".into(),
            &Descriptor::data(Some(includes), Some(true), Some(false), Some(true)),
        )?;
        let with_ = self.dynamic_intrinsic(
            function_prototype,
            "with",
            HostConstructor::Builtin(BuiltinFrame::Array(ArrayBuiltin::With)),
        )?;
        space.define_own_property(
            array,
            &"with".into(),
            &Descriptor::data(Some(with_), Some(true), Some(false), Some(true)),
        )?;
        let to_spliced = self.dynamic_intrinsic(
            function_prototype,
            "toSpliced",
            HostConstructor::Builtin(BuiltinFrame::Array(ArrayBuiltin::ToSpliced)),
        )?;
        space.define_own_property(
            array,
            &"toSpliced".into(),
            &Descriptor::data(Some(to_spliced), Some(true), Some(false), Some(true)),
        )?;
        let to_locale_string = self.dynamic_intrinsic(
            function_prototype,
            "toLocaleString",
            HostConstructor::Builtin(BuiltinFrame::Array(ArrayBuiltin::ToLocaleString)),
        )?;
        space.define_own_property(
            array,
            &"toLocaleString".into(),
            &Descriptor::data(Some(to_locale_string), Some(true), Some(false), Some(true)),
        )?;
        // `sort` and `toSorted` are builtins of their own, so that they can be borrowed, called
        // and bound like any function, and found missing once deleted.
        let sort = self.dynamic_intrinsic(
            function_prototype,
            "sort",
            HostConstructor::Builtin(BuiltinFrame::Array(ArrayBuiltin::Sort)),
        )?;
        space.define_own_property(
            array,
            &"sort".into(),
            &Descriptor::data(Some(sort), Some(true), Some(false), Some(true)),
        )?;
        let to_sorted = self.dynamic_intrinsic(
            function_prototype,
            "toSorted",
            HostConstructor::Builtin(BuiltinFrame::Array(ArrayBuiltin::ToSorted)),
        )?;
        space.define_own_property(
            array,
            &"toSorted".into(),
            &Descriptor::data(Some(to_sorted), Some(true), Some(false), Some(true)),
        )?;
        // `reverse` and `toReversed` the same way. Both have length 0.
        let reverse = self.dynamic_intrinsic(
            function_prototype,
            "reverse",
            HostConstructor::Builtin(BuiltinFrame::Array(ArrayBuiltin::Reverse)),
        )?;
        space.define_own_property(
            array,
            &"reverse".into(),
            &Descriptor::data(Some(reverse), Some(true), Some(false), Some(true)),
        )?;
        let to_reversed = self.dynamic_intrinsic(
            function_prototype,
            "toReversed",
            HostConstructor::Builtin(BuiltinFrame::Array(ArrayBuiltin::ToReversed)),
        )?;
        space.define_own_property(
            array,
            &"toReversed".into(),
            &Descriptor::data(Some(to_reversed), Some(true), Some(false), Some(true)),
        )?;
        // `fill` (length 1) and `copyWithin` (length 2) the same way.
        let fill = self.dynamic_intrinsic(
            function_prototype,
            "fill",
            HostConstructor::Builtin(BuiltinFrame::Array(ArrayBuiltin::Fill)),
        )?;
        space.define_own_property(
            array,
            &"fill".into(),
            &Descriptor::data(Some(fill), Some(true), Some(false), Some(true)),
        )?;
        let copy_within = self.dynamic_intrinsic(
            function_prototype,
            "copyWithin",
            HostConstructor::Builtin(BuiltinFrame::Array(ArrayBuiltin::CopyWithin)),
        )?;
        space.define_own_property(
            array,
            &"copyWithin".into(),
            &Descriptor::data(Some(copy_within), Some(true), Some(false), Some(true)),
        )?;
        // `forEach`, `map`, `filter`, `some`, `every`, the `find` family and the folds, each of
        // length 1.
        let mut iteration = [Value::UNDEFINED; 13];
        for (slot, (name, builtin)) in iteration.iter_mut().zip(ITERATION_BUILTINS) {
            let function = self.dynamic_intrinsic(
                function_prototype,
                name,
                HostConstructor::Builtin(BuiltinFrame::Array(builtin)),
            )?;
            space.define_own_property(
                array,
                &name.into(),
                &Descriptor::data(Some(function), Some(true), Some(false), Some(true)),
            )?;
            *slot = function;
        }
        // The names a `with` statement must not capture from an array.
        let unscopables = space.new_object(None)?;
        for name in ARRAY_UNSCOPABLES {
            space.define_own_property(
                unscopables,
                &name.into(),
                &Descriptor::data(
                    Some(Value::Scalar(Word::TRUE)),
                    Some(true),
                    Some(true),
                    Some(true),
                ),
            )?;
        }
        space.define_own_property(
            array,
            &self.well_known_key(WellKnown::Unscopables)?,
            &Descriptor::data(Some(unscopables), Some(false), Some(false), Some(true)),
        )?;
        let string_iterator = self.function_value(
            function_prototype,
            "[Symbol.iterator]",
            0,
            CollectionFunction::StringIterator,
        )?;
        space.define_own_property(
            string,
            &self.well_known_key(WellKnown::Iterator)?,
            &Descriptor::data(Some(string_iterator), Some(true), Some(false), Some(true)),
        )?;
        // `Array.prototype.values` is also its `Symbol.iterator`.
        let mut array_values = None;
        for (name, method) in [
            ("values", IteratorMethod::Values),
            ("keys", IteratorMethod::Keys),
            ("entries", IteratorMethod::Entries),
        ] {
            let function = self.function_value(
                function_prototype,
                name,
                0,
                CollectionFunction::Array(method),
            )?;
            space.define_own_property(
                array,
                &name.into(),
                &Descriptor::data(Some(function), Some(true), Some(false), Some(true)),
            )?;
            if method == IteratorMethod::Values {
                array_values = array_values.or(Some(function));
            }
        }
        let regexp = space.new_object(Some(object))?;
        space.make_cacheable_dictionary(regexp)?;
        let regexp_constructor =
            space.new_function(Rc::new(|_, _| Err(ObjError::NotCallable)), vec![])?;
        space.set_prototype_of(regexp_constructor, Some(object))?;
        self.install_species(regexp_constructor, function_prototype)?;
        let regexp_name = self
            .store(R::text("RegExp"))
            .map_err(|_| ObjError::NotAnObject)?;
        self.host_constructors
            .borrow_mut()
            .insert(regexp_constructor, HostConstructor::RegExp);
        for (owner, key, value, writable, enumerable, configurable) in [
            (regexp_constructor, "prototype", regexp, false, false, false),
            (regexp, "constructor", regexp_constructor, true, false, true),
            (
                regexp_constructor,
                "length",
                Value::number(2.0),
                false,
                false,
                true,
            ),
            (regexp_constructor, "name", regexp_name, false, false, true),
            (global, "RegExp", regexp_constructor, true, false, true),
        ] {
            space.define_own_property(
                owner,
                &key.into(),
                &Descriptor::data(
                    Some(value),
                    Some(writable),
                    Some(enumerable),
                    Some(configurable),
                ),
            )?;
        }
        let weak = Rc::downgrade(self);
        for (name, flag, message) in super::regex::REGEXP_FLAG_ACCESSORS {
            let getter_weak = weak.clone();
            let getter = space.new_function(
                Rc::new(move |_space, call| {
                    let realm = getter_weak.upgrade().ok_or(ObjError::NotAnObject)?;
                    realm.regexp_proto_flag_getter(call.this, flag, message)
                }),
                vec![],
            )?;
            space.define_own_property(
                regexp,
                &name.into(),
                &Descriptor::accessor(Some(getter), None, Some(false), Some(true)),
            )?;
            self.name_intrinsic(getter, function_prototype, &format!("get {name}"), 0.)?;
            self.collection_functions.borrow_mut().insert(
                getter,
                (
                    CollectionKind::Map,
                    CollectionFunction::RegExpProtoFlag(flag, message),
                ),
            );
        }
        let getter_weak = weak.clone();
        let source_getter = space.new_function(
            Rc::new(move |_space, call| {
                let realm = getter_weak.upgrade().ok_or(ObjError::NotAnObject)?;
                realm.regexp_proto_source_getter(call.this)
            }),
            vec![],
        )?;
        space.define_own_property(
            regexp,
            &"source".into(),
            &Descriptor::accessor(Some(source_getter), None, Some(false), Some(true)),
        )?;
        self.name_intrinsic(source_getter, function_prototype, "get source", 0.)?;
        self.collection_functions.borrow_mut().insert(
            source_getter,
            (CollectionKind::Map, CollectionFunction::RegExpProtoSource),
        );
        let getter_weak = weak.clone();
        let flags_getter = space.new_function(
            Rc::new(move |_space, call| {
                let realm = getter_weak.upgrade().ok_or(ObjError::NotAnObject)?;
                realm.regexp_proto_flags_getter(call.this)
            }),
            vec![],
        )?;
        space.define_own_property(
            regexp,
            &"flags".into(),
            &Descriptor::accessor(Some(flags_getter), None, Some(false), Some(true)),
        )?;
        self.name_intrinsic(flags_getter, function_prototype, "get flags", 0.)?;
        self.collection_functions.borrow_mut().insert(
            flags_getter,
            (CollectionKind::Map, CollectionFunction::RegExpProtoFlags),
        );
        let owner = self.globals.roots.borrow().len();
        let register_legacy = |callee, setter| {
            self.register_owner(callee);
            self.collection_functions.borrow_mut().insert(
                callee,
                (
                    CollectionKind::Map,
                    CollectionFunction::RegExpLegacyAccessor { callee, setter },
                ),
            );
        };
        for (name, field, writable) in [
            ("input", Some(LegacyField::Input), true),
            ("$_", Some(LegacyField::Input), true),
            // `None` is `multiline`, which is not part of the match record.
            ("multiline", None, true),
            ("$*", None, true),
            ("lastMatch", Some(LegacyField::LastMatch), false),
            ("$&", Some(LegacyField::LastMatch), false),
            ("lastParen", Some(LegacyField::LastParen), false),
            ("$+", Some(LegacyField::LastParen), false),
            ("leftContext", Some(LegacyField::LeftContext), false),
            ("$`", Some(LegacyField::LeftContext), false),
            ("rightContext", Some(LegacyField::RightContext), false),
            ("$'", Some(LegacyField::RightContext), false),
            ("$1", Some(LegacyField::Capture(0)), false),
            ("$2", Some(LegacyField::Capture(1)), false),
            ("$3", Some(LegacyField::Capture(2)), false),
            ("$4", Some(LegacyField::Capture(3)), false),
            ("$5", Some(LegacyField::Capture(4)), false),
            ("$6", Some(LegacyField::Capture(5)), false),
            ("$7", Some(LegacyField::Capture(6)), false),
            ("$8", Some(LegacyField::Capture(7)), false),
            ("$9", Some(LegacyField::Capture(8)), false),
        ] {
            let Some(field) = field else {
                // Legacy `RegExp.multiline` is a constructor-only accessor. Its
                // receiver must be this realm's RegExp constructor, and the setter
                // stores ToBoolean of the value.
                let multiline_getter = {
                    let weak = weak.clone();
                    let constructor = regexp_constructor;
                    space.new_function(
                        Rc::new(move |_space, call| {
                            if call.this != constructor {
                                return Err(ObjError::TypeError(
                                    "RegExp.multiline getter require RegExp constructor as |this|",
                                ));
                            }
                            let realm = weak.upgrade().ok_or(ObjError::NotAnObject)?;
                            let caller = realm.current_global();
                            realm.enter_global(owner);
                            let value = Value::Scalar(Word::from_bool(realm.legacy_multiline()));
                            realm.enter_global(caller);
                            Ok(value)
                        }),
                        vec![],
                    )?
                };
                let multiline_setter = {
                    let weak = weak.clone();
                    let constructor = regexp_constructor;
                    space.new_function(
                        Rc::new(move |_space, call| {
                            if call.this != constructor {
                                return Err(ObjError::TypeError(
                                    "RegExp.multiline setters require RegExp constructor as |this|",
                                ));
                            }
                            let realm = weak.upgrade().ok_or(ObjError::NotAnObject)?;
                            let value = call.args.first().copied().unwrap_or(Value::UNDEFINED);
                            let value = realm.load(value).map_err(|_| ObjError::NotAnObject)?;
                            let caller = realm.current_global();
                            realm.enter_global(owner);
                            realm.set_legacy_multiline(value.truthy());
                            realm.enter_global(caller);
                            Ok(Value::UNDEFINED)
                        }),
                        vec![],
                    )?
                };
                self.name_intrinsic(
                    multiline_getter,
                    function_prototype,
                    &format!("get {name}"),
                    0.,
                )?;
                self.name_intrinsic(
                    multiline_setter,
                    function_prototype,
                    &format!("set {name}"),
                    1.,
                )?;
                register_legacy(multiline_getter, false);
                register_legacy(multiline_setter, true);
                space.define_own_property(
                    regexp_constructor,
                    &name.into(),
                    &Descriptor::accessor(
                        Some(multiline_getter),
                        Some(multiline_setter),
                        Some(false),
                        Some(true),
                    ),
                )?;
                continue;
            };
            let getter_weak = weak.clone();
            let getter = space.new_function(
                Rc::new(move |_space, call| {
                    if call.this != regexp_constructor {
                        return Err(ObjError::TypeError(match field {
                            LegacyField::Input => {
                                "RegExp.input getter requires RegExp constructor as |this|"
                            }
                            LegacyField::LastMatch => {
                                "RegExp.lastMatch getter require RegExp constructor as |this|"
                            }
                            LegacyField::LastParen => {
                                "RegExp.lastParen getter require RegExp constructor as |this|"
                            }
                            LegacyField::LeftContext => {
                                "RegExp.leftContext getter require RegExp constructor as |this|"
                            }
                            LegacyField::RightContext => {
                                "RegExp.rightContext getter require RegExp constructor as |this|"
                            }
                            LegacyField::Capture(_) => {
                                "RegExp.$N getters require RegExp constructor as |this|"
                            }
                        }));
                    }
                    let realm = getter_weak.upgrade().ok_or(ObjError::NotAnObject)?;
                    let caller = realm.current_global();
                    realm.enter_global(owner);
                    let value = realm.legacy_value(field);
                    realm.enter_global(caller);
                    value
                }),
                vec![],
            )?;
            let setter = if writable {
                let setter_weak = weak.clone();
                Some(space.new_function(
                    Rc::new(move |_space, call| {
                        if call.this != regexp_constructor {
                            return Err(ObjError::TypeError(
                                "RegExp.input setters require RegExp constructor as |this|",
                            ));
                        }
                        let realm = setter_weak.upgrade().ok_or(ObjError::NotAnObject)?;
                        let value = call.args.first().copied().unwrap_or(Value::UNDEFINED);
                        let value = realm.load(value).map_err(|_| ObjError::NotAnObject)?;
                        let text = value.to_js_string();
                        let units = text
                            .try_string_units(HOST_STRING_LIMIT)
                            .map_err(|_| ObjError::NotAnObject)?;
                        let caller = realm.current_global();
                        realm.enter_global(owner);
                        realm.set_legacy_input(units.into_owned());
                        realm.enter_global(caller);
                        Ok(Value::UNDEFINED)
                    }),
                    vec![],
                )?)
            } else {
                None
            };
            self.name_intrinsic(getter, function_prototype, &format!("get {name}"), 0.)?;
            register_legacy(getter, false);
            if let Some(setter) = setter {
                self.name_intrinsic(setter, function_prototype, &format!("set {name}"), 1.)?;
                register_legacy(setter, true);
            }
            space.define_own_property(
                regexp_constructor,
                &name.into(),
                &Descriptor::accessor(Some(getter), setter, Some(false), Some(true)),
            )?;
        }
        // `RegExp.escape` is a real static function value, not only a compiler
        // intrinsic, so it can be read, called through `.call` or `.apply`, and
        // inspected through property descriptors.
        let escape_name = self
            .store(R::text("escape"))
            .map_err(|_| ObjError::NotAnObject)?;
        let regexp_escape = space.new_object(Some(function_prototype))?;
        self.collection_functions.borrow_mut().insert(
            regexp_escape,
            (CollectionKind::Map, CollectionFunction::RegExpEscape),
        );
        space.define_own_property(
            regexp_escape,
            &"length".into(),
            &Descriptor::data(
                Some(Value::number(1.0)),
                Some(false),
                Some(false),
                Some(true),
            ),
        )?;
        space.define_own_property(
            regexp_escape,
            &"name".into(),
            &Descriptor::data(Some(escape_name), Some(false), Some(false), Some(true)),
        )?;
        space.define_own_property(
            regexp_constructor,
            &"escape".into(),
            &Descriptor::data(Some(regexp_escape), Some(true), Some(false), Some(true)),
        )?;
        space.define_own_property(
            array,
            &self.well_known_key(WellKnown::Iterator)?,
            &Descriptor::data(array_values, Some(true), Some(false), Some(true)),
        )?;
        self.install_bind(function_prototype)?;
        let throw_type_error = self.install_restricted_properties(function_prototype)?;
        let query = |name: &'static str, frame| -> Result<Value, ObjError> {
            let function =
                self.dynamic_intrinsic(function_prototype, name, HostConstructor::Builtin(frame))?;
            space.define_own_property(
                object,
                &name.into(),
                &Descriptor::data(Some(function), Some(true), Some(false), Some(true)),
            )?;
            Ok(function)
        };
        let object_queries = [
            query("hasOwnProperty", BuiltinFrame::ObjectHasOwnProperty)?,
            query(
                "propertyIsEnumerable",
                BuiltinFrame::ObjectPropertyIsEnumerable,
            )?,
            query("isPrototypeOf", BuiltinFrame::ObjectIsPrototypeOf)?,
        ];
        let define_getter = self.dynamic_intrinsic(
            function_prototype,
            "__defineGetter__",
            HostConstructor::Builtin(BuiltinFrame::ObjectDefineGetter),
        )?;
        space.define_own_property(
            object,
            &"__defineGetter__".into(),
            &Descriptor::data(Some(define_getter), Some(true), Some(false), Some(true)),
        )?;
        let define_setter = self.dynamic_intrinsic(
            function_prototype,
            "__defineSetter__",
            HostConstructor::Builtin(BuiltinFrame::ObjectDefineSetter),
        )?;
        space.define_own_property(
            object,
            &"__defineSetter__".into(),
            &Descriptor::data(Some(define_setter), Some(true), Some(false), Some(true)),
        )?;
        let lookup_getter = self.dynamic_intrinsic(
            function_prototype,
            "__lookupGetter__",
            HostConstructor::Builtin(BuiltinFrame::ObjectLookupGetter),
        )?;
        space.define_own_property(
            object,
            &"__lookupGetter__".into(),
            &Descriptor::data(Some(lookup_getter), Some(true), Some(false), Some(true)),
        )?;
        let lookup_setter = self.dynamic_intrinsic(
            function_prototype,
            "__lookupSetter__",
            HostConstructor::Builtin(BuiltinFrame::ObjectLookupSetter),
        )?;
        space.define_own_property(
            object,
            &"__lookupSetter__".into(),
            &Descriptor::data(Some(lookup_setter), Some(true), Some(false), Some(true)),
        )?;
        let string_raw = self.dynamic_intrinsic(
            function_prototype,
            "raw",
            HostConstructor::Builtin(BuiltinFrame::StringRaw),
        )?;
        space.define_own_property(
            string_constructor,
            &"raw".into(),
            &Descriptor::data(Some(string_raw), Some(true), Some(false), Some(true)),
        )?;
        // `String.prototype.at` is a host function in StringPrototype.cpp, so
        // expose the same first-class value for its length and borrowed calls.
        let string_at = self.dynamic_intrinsic(
            function_prototype,
            "at",
            HostConstructor::Builtin(BuiltinFrame::StringAt),
        )?;
        space.define_own_property(
            string,
            &"at".into(),
            &Descriptor::data(Some(string_at), Some(true), Some(false), Some(true)),
        )?;
        let string_concat = self.dynamic_intrinsic(
            function_prototype,
            "concat",
            HostConstructor::Builtin(BuiltinFrame::StringConcat(0)),
        )?;
        space.define_own_property(
            string,
            &"concat".into(),
            &Descriptor::data(Some(string_concat), Some(true), Some(false), Some(true)),
        )?;
        for (name, frame) in [
            ("charAt", BuiltinFrame::StringCharAt),
            ("charCodeAt", BuiltinFrame::StringCharCodeAt),
            ("codePointAt", BuiltinFrame::StringCodePointAt),
            ("padStart", BuiltinFrame::StringPadStart),
            ("padEnd", BuiltinFrame::StringPadEnd),
            ("repeat", BuiltinFrame::StringRepeat),
            ("slice", BuiltinFrame::StringSlice),
            ("substring", BuiltinFrame::StringSubstring),
            ("substr", BuiltinFrame::StringSubstr),
            ("indexOf", BuiltinFrame::StringIndexOf),
            ("lastIndexOf", BuiltinFrame::StringLastIndexOf),
            ("includes", BuiltinFrame::StringIncludes),
            ("startsWith", BuiltinFrame::StringStartsWith),
            ("endsWith", BuiltinFrame::StringEndsWith),
            ("trim", BuiltinFrame::StringTrim),
            ("isWellFormed", BuiltinFrame::StringIsWellFormed),
            ("toWellFormed", BuiltinFrame::StringToWellFormed),
            ("toLowerCase", BuiltinFrame::StringToLowerCase),
            ("toUpperCase", BuiltinFrame::StringToUpperCase),
            ("toLocaleLowerCase", BuiltinFrame::StringLocaleCase(false)),
            ("toLocaleUpperCase", BuiltinFrame::StringLocaleCase(true)),
            ("localeCompare", BuiltinFrame::StringLocaleCompare),
            ("normalize", BuiltinFrame::StringNormalize),
        ] {
            if frame == BuiltinFrame::StringLocaleCompare && !crate::collator::AVAILABLE {
                continue;
            }
            let method =
                self.dynamic_intrinsic(function_prototype, name, HostConstructor::Builtin(frame))?;
            space.define_own_property(
                string,
                &name.into(),
                &Descriptor::data(Some(method), Some(true), Some(false), Some(true)),
            )?;
        }
        for html in crate::strings::HtmlMethod::ALL {
            let method = self.dynamic_intrinsic(
                function_prototype,
                html.name(),
                HostConstructor::Builtin(BuiltinFrame::StringHtml(html)),
            )?;
            space.define_own_property(
                string,
                &html.name().into(),
                &Descriptor::data(Some(method), Some(true), Some(false), Some(true)),
            )?;
        }
        // Annex B requires trimLeft === trimStart and trimRight === trimEnd.
        for (name, alias, frame) in [
            ("trimStart", "trimLeft", BuiltinFrame::StringTrimStart),
            ("trimEnd", "trimRight", BuiltinFrame::StringTrimEnd),
        ] {
            let method =
                self.dynamic_intrinsic(function_prototype, name, HostConstructor::Builtin(frame))?;
            for prop in [name, alias] {
                space.define_own_property(
                    string,
                    &prop.into(),
                    &Descriptor::data(Some(method), Some(true), Some(false), Some(true)),
                )?;
            }
        }
        let symbol = self.function_value(
            function_prototype,
            "Symbol",
            0,
            CollectionFunction::Symbol(SymbolMethod::Create),
        )?;
        for kind in WellKnown::ALL {
            let cell = self.well_known_cells()?[kind as usize];
            space.define_own_property(
                symbol,
                &kind.name().into(),
                &Descriptor::data(Some(cell), Some(false), Some(false), Some(false)),
            )?;
        }
        for (name, method) in [("for", SymbolMethod::For), ("keyFor", SymbolMethod::KeyFor)] {
            let function = self.function_value(
                function_prototype,
                name,
                1,
                CollectionFunction::Symbol(method),
            )?;
            space.define_own_property(
                symbol,
                &name.into(),
                &Descriptor::data(Some(function), Some(true), Some(false), Some(true)),
            )?;
        }
        let symbol_prototype = space.new_object(Some(object))?;
        self.init_symbol_prototype(symbol_prototype, symbol, object, function_prototype)?;
        let weak_ref =
            self.install_weak_reference(global, object, function_prototype, WeakClass::Ref)?;
        let registry =
            self.install_weak_reference(global, object, function_prototype, WeakClass::Registry)?;
        let disposable_prototypes = [
            self.install_disposable(global, object, function_prototype, false)?,
            self.install_disposable(global, object, function_prototype, true)?,
        ];
        let iterator = self.install_iterator(global, iterator_prototype, function_prototype)?;
        let weak_map = self.weak_prototype(object, function_prototype, CollectionKind::Map)?;
        let weak_set = self.weak_prototype(object, function_prototype, CollectionKind::Set)?;
        let collection_constructors = [
            self.install_collection_constructor(
                global,
                map,
                function_prototype,
                CollectionConstructor::Strong(CollectionKind::Map),
            )?,
            self.install_collection_constructor(
                global,
                set,
                function_prototype,
                CollectionConstructor::Strong(CollectionKind::Set),
            )?,
            self.install_collection_constructor(
                global,
                weak_map,
                function_prototype,
                CollectionConstructor::Weak(CollectionKind::Map),
            )?,
            self.install_collection_constructor(
                global,
                weak_set,
                function_prototype,
                CollectionConstructor::Weak(CollectionKind::Set),
            )?,
        ];
        let array_constructor =
            self.install_array_constructor(global, array, function_prototype)?;
        let [promise, promise_prototype, drain, print] =
            self.promise_intrinsics(object, global, function_prototype)?;
        let function =
            self.dynamic_intrinsic(function_prototype, "Function", HostConstructor::Function)?;
        let eval = self.dynamic_intrinsic(function_prototype, "eval", HostConstructor::Eval)?;
        let eval_script = self.dynamic_intrinsic(
            function_prototype,
            "evalScript",
            HostConstructor::EvalScript,
        )?;
        for (owner, name, value) in [
            (global, "Function", function),
            (global, "eval", eval),
            (function_prototype, "constructor", function),
        ] {
            space.define_own_property(
                owner,
                &name.into(),
                &Descriptor::data(Some(value), Some(true), Some(false), Some(true)),
            )?;
        }
        space.define_own_property(
            function,
            &"prototype".into(),
            &Descriptor::data(
                Some(function_prototype),
                Some(false),
                Some(false),
                Some(false),
            ),
        )?;
        let (generator, generator_function) =
            self.generator_prototypes(iterator_prototype, function_prototype, false)?;
        let async_iterator = space.new_object(Some(object))?;
        for (symbol, name, method) in [
            (
                WellKnown::AsyncIterator,
                "[Symbol.asyncIterator]",
                BuiltinFrame::AsyncIteratorIdentity,
            ),
            (
                WellKnown::AsyncDispose,
                "[Symbol.asyncDispose]",
                BuiltinFrame::AsyncDispose,
            ),
        ] {
            let function =
                self.dynamic_intrinsic(function_prototype, name, HostConstructor::Builtin(method))?;
            space.define_own_property(
                async_iterator,
                &self.well_known_key(symbol)?,
                &Descriptor::data(Some(function), Some(true), Some(false), Some(true)),
            )?;
        }
        let async_from_sync = self.async_from_sync_prototype(async_iterator, function_prototype)?;
        let (async_generator, async_generator_function) =
            self.generator_prototypes(async_iterator, function_prototype, true)?;
        let async_function = space.new_object(Some(function_prototype))?;
        self.define_tag(async_function, "AsyncFunction")?;
        // These constructors are reached through each kind's prototype,
        // not global bindings. Each realm owns its native constructor.
        for (prototype, label, kind) in [
            (
                generator_function,
                "GeneratorFunction",
                HostConstructor::GeneratorFunction,
            ),
            (
                async_function,
                "AsyncFunction",
                HostConstructor::AsyncFunction,
            ),
            (
                async_generator_function,
                "AsyncGeneratorFunction",
                HostConstructor::AsyncGeneratorFunction,
            ),
        ] {
            let constructor = self.dynamic_intrinsic(function, label, kind)?;
            for (owner, key, value, configurable) in [
                (constructor, "prototype", prototype, false),
                (prototype, "constructor", constructor, true),
            ] {
                space.define_own_property(
                    owner,
                    &key.into(),
                    &Descriptor::data(Some(value), Some(false), Some(false), Some(configurable)),
                )?;
            }
        }
        let object_constructor = self.install_object(global, object, function_prototype)?;
        let reflect = self.install_reflect(global, object, function_prototype)?;
        let (date, date_constructor) = self.install_date(global, object, function_prototype)?;
        let intl = self.install_intl(global, object, function_prototype, iterator_prototype)?;
        let temporal = self.install_temporal(global, object, function_prototype)?;
        let object_root_shape = space.root_shape(Some(object))?;
        let array_root_shape = space.root_shape(Some(array))?;
        let mut roots = Prototypes {
            object_root_shape,
            array_root_shape,
            script_lexicals: None,
            date,
            date_constructor,
            intl: intl.namespace,
            intl_locale: intl.locale_prototype,
            intl_locale_constructor: intl.locale_constructor,
            collator: intl.collator,
            collator_compare: intl.collator_compare,
            services: intl.services,
            number_format: intl.number_format,
            number_format_target: intl.number_format_target,
            temporal_roots: temporal,
            date_time_format: intl.date_time_format,
            date_time_format_target: intl.date_time_format_target,
            proto_accessors: (getter, setter),
            object_queries,
            define_getter,
            define_setter,
            lookup_getter,
            lookup_setter,
            array_at: at,
            array_slice: slice,
            array_splice: splice,
            array_concat: concat,
            array_to_string: to_string,
            array_join: join,
            array_push: push,
            array_pop: pop,
            array_shift: shift,
            array_unshift: unshift,
            array_index_of: indexof,
            array_last_index_of: lastindexof,
            array_includes: includes,
            array_with: with_,
            array_to_spliced: to_spliced,
            array_to_locale_string: to_locale_string,
            array_sort: sort,
            array_to_sorted: to_sorted,
            array_reverse: reverse,
            array_to_reversed: to_reversed,
            array_fill: fill,
            array_copy_within: copy_within,
            array_iteration: iteration,
            reflect,
            object_constructor,
            weak_ref,
            registry,
            disposable_prototypes,
            iterator,
            collection_constructors,
            weak_map,
            weak_set,
            array_constructor,
            async_from_sync,
            async_iterator,
            async_generator,
            async_function,
            async_generator_function,
            generator,
            generator_function,
            promise,
            promise_prototype,
            drain,
            print,
            object,
            global,
            array,
            string,
            number,
            boolean,
            number_constructor,
            boolean_constructor,
            string_constructor,
            bigint_constructor,
            bigint,
            bigint_to_string,
            map,
            set,
            regexp,
            regexp_constructor,
            regexp_flags_getter: flags_getter,
            function,
            function_prototype,
            eval,
            eval_script,
            iterator_prototype,
            map_iterator,
            set_iterator,
            array_iterator,
            array_values: array_values.ok_or(ObjError::NotAnObject)?,
            throw_type_error,
            typed_iterator_prototype,
            buffers: None,
            wasm: None,
            string_iterator: string_iterator_prototype,
            regexp_string_iterator,
            errors,
            error_constructors,
            error_to_string,
            symbol,
            symbol_prototype,
        };
        self.install_shell_globals(&mut roots)?;
        for id in roots.roots() {
            space.vm().protect(id)?;
        }
        Ok(roots)
    }

    /// `holder[Symbol.toStringTag] = text`, as the standard defines it for the
    /// built-in prototypes: not writable, not enumerable, configurable.
    pub(super) fn define_tag(&self, holder: Value, text: &str) -> Result<(), ObjError> {
        let cell = self.space.new_object(None)?;
        self.strings
            .borrow_mut()
            .insert(cell, StoredString::Flat(text.encode_utf16().collect()));
        self.space.define_own_property(
            holder,
            &self.well_known_key(WellKnown::ToStringTag)?,
            &Descriptor::data(Some(cell), Some(false), Some(false), Some(true)),
        )?;
        Ok(())
    }

    pub(super) fn change_prototype(
        &self,
        id: Value,
        proto: Option<Value>,
    ) -> Result<Option<&'static str>, ObjError> {
        if self.wasm.is_gc_object(id) {
            return Ok(Some(gc_object::PROTOTYPE));
        }
        if proto.is_some() && self.globals.roots.borrow().iter().any(|p| p.object == id) {
            return Ok(Some("Cannot set prototype of immutable prototype object"));
        }
        if self.space.set_prototype_of(id, proto)? {
            Ok(None)
        } else if self.space.is_extensible(id)? {
            Ok(Some("cyclic __proto__ value"))
        } else {
            Ok(Some("Attempted to assign to readonly property."))
        }
    }

    pub(super) fn primitive_prototype(self: &Rc<Self>, value: &R) -> Result<Value, Error> {
        let roots = self.prototypes()?;
        match value {
            R::String(_) | R::Rope(_) => Ok(roots.string),
            R::Scalar(w) if w.is_boolean() => Ok(roots.boolean),
            R::Scalar(w) if w.is_number() => Ok(roots.number),
            R::BigInt(_) => Ok(roots.bigint),
            R::Symbol(_) => Ok(roots.symbol_prototype),
            _ => Err(Error::Property),
        }
    }

    /// Only an accessor can consume a primitive receiver. In particular
    /// the VM cells storing strings, BigInts and symbols are not objects on
    /// which OrdinarySet may create data properties.
    fn inherited_property(
        &self,
        prototype: Value,
        key: &PropertyKey,
    ) -> Result<Option<Property<Value>>, Error> {
        let mut cursor = Some(prototype);
        while let Some(id) = cursor {
            if let Some(property) = self
                .space
                .get_own_property(id, key)
                .map_err(|_| Error::Heap)?
            {
                return Ok(Some(property));
            }
            cursor = self.space.get_prototype_of(id).map_err(|_| Error::Heap)?;
        }
        Ok(None)
    }

    fn primitive_accessor(
        self: &Rc<Self>,
        callee: Value,
        base: &R,
        argument: Option<R>,
    ) -> Result<R, Error> {
        // Keep the original receiver through proxy traps and strict calls.
        // No collection may intervene between storing the temporary cells
        // and loading the rooted values for the VM call.
        let this = self.store(base.clone())?;
        let argument = argument
            .map(|arg| self.store_with(arg, false))
            .transpose()?;
        let result = self
            .space
            .call_accessor(callee, this, argument.as_slice())
            .map_err(|error| match error {
                ObjError::ScriptAccessor { .. } => self.accessor_call(error, false),
                ObjError::TypeError(message) => {
                    self.refuse("TypeError", message);
                    Error::Property
                }
                _ => Error::Heap,
            })?;
        self.load(result)
    }

    pub(super) fn read_primitive(self: &Rc<Self>, base: &R, key: &PropertyKey) -> Result<R, Error> {
        let prototype = self.primitive_prototype(base)?;
        match self.inherited_property(prototype, key)? {
            Some(Property::Data { value, .. }) => self.load(value),
            Some(Property::Accessor { get, .. }) if get != Value::UNDEFINED => {
                if get == self.prototypes()?.proto_accessors.0 {
                    return self.load(prototype);
                }
                self.primitive_accessor(get, base, None)
            }
            _ => Ok(Word::UNDEFINED.into()),
        }
    }

    pub(in crate::interpreter) fn put_primitive(
        self: &Rc<Self>,
        base: &R,
        key: &PropertyKey,
        value: R,
        strict: bool,
    ) -> Result<(), Error> {
        // JSCJSValue.cpp's putToPrimitive checks string length specially,
        // but even an in-range index can reach a prototype setter through
        // putToPrimitiveByIndex. Reads still prefer the string's own units.
        if !(base.is_string_like() && key == &PropertyKey::from("length"))
            && let Some(Property::Accessor { set, .. }) =
                self.inherited_property(self.primitive_prototype(base)?, key)?
            && set != Value::UNDEFINED
        {
            if set != self.prototypes()?.proto_accessors.1 {
                self.primitive_accessor(set, base, Some(value))?;
            }
            return Ok(());
        }
        if strict {
            self.refuse("TypeError", "Attempted to assign to readonly property.");
            return Err(Error::Property);
        }
        Ok(())
    }

    pub(crate) fn read_property(self: &Rc<Self>, base: &R, property: &R) -> Result<R, Error> {
        if let Some(fast) =
            crate::interpreter::string_fast_path::try_read_string_property(base, property)
        {
            return Ok(fast);
        }
        // A nullish base rejects the reference before ToPropertyKey.
        if base.as_scalar().is_some_and(Word::is_undefined_or_null) {
            return Err(Error::Property);
        }
        if let R::Object(object) = base
            && object.is_proxy()
        {
            return object.proxy_get(property.key()?);
        }
        if matches!(base, R::Object(_) | R::Symbol(_)) || matches!(property, R::Symbol(_)) {
            return base.get(property);
        }
        let own = base.get(property)?;
        if !own.as_scalar().is_some_and(Word::is_undefined) {
            return Ok(own);
        }
        self.read_primitive(base, &property.key()?)
    }

    /// Snapshot the ten hot `String.prototype` builtins (`charCodeAt`,
    /// `charAt`, `codePointAt`, `startsWith`, `endsWith`, `includes`,
    /// `indexOf`, `substring`, `substr`, `concat`) when each own property on
    /// the active global's `String.prototype` is still its pristine realm
    /// builtin data property. Any overridden, deleted, or accessor slot returns
    /// `None`, forcing Baseline native sites to fall back.
    #[cfg(feature = "baseline-jit")]
    pub(crate) fn pristine_string_methods(self: &Rc<Self>) -> [Option<R>; 10] {
        let Ok(roots) = self.prototypes() else {
            return std::array::from_fn(|_| None);
        };
        const SPECS: [(&str, u64); 10] = [
            ("charCodeAt", 3),
            ("charAt", 4),
            ("codePointAt", 5),
            ("startsWith", 6),
            ("endsWith", 7),
            ("includes", 8),
            ("indexOf", 9),
            ("substring", 10),
            ("substr", 11),
            ("concat", 12),
        ];
        let mut methods: [Option<R>; 10] = std::array::from_fn(|_| None);
        for (slot, (name, expected_kind)) in SPECS.iter().enumerate() {
            if let Ok(Some(Property::Data { value, .. })) =
                self.space.get_own_property(roots.string, &(*name).into())
                && let Ok(R::Object(object)) = self.load(value)
                && object.baseline_string_builtin_kind() == Some(*expected_kind)
            {
                methods[slot] = Some(R::Object(object));
            }
        }
        methods
    }
}

impl ObjectRef {
    /// Only intrinsic RegExp functions can be represented by a data-only
    /// snapshot of RegExp.prototype. Never invoke a replacement getter.
    pub(crate) fn pristine_regexp_method(&self, key: &PropertyKey) -> bool {
        let expected = if key == &PropertyKey::from("exec") {
            HostConstructor::Builtin(BuiltinFrame::RegExpExec)
        } else if key == &PropertyKey::from("compile") {
            HostConstructor::Builtin(BuiltinFrame::RegExpCompile)
        } else if key == &PropertyKey::from("test") {
            HostConstructor::Builtin(BuiltinFrame::RegExpTest)
        } else if self
            .0
            .realm
            .well_known_key(WellKnown::Replace)
            .is_ok_and(|symbol| symbol == *key)
        {
            HostConstructor::Builtin(BuiltinFrame::RegExpReplace)
        } else if self
            .0
            .realm
            .well_known_key(WellKnown::Search)
            .is_ok_and(|symbol| symbol == *key)
        {
            HostConstructor::Builtin(BuiltinFrame::RegExpSearch)
        } else if self
            .0
            .realm
            .well_known_key(WellKnown::Match)
            .is_ok_and(|symbol| symbol == *key)
        {
            HostConstructor::Builtin(BuiltinFrame::RegExpMatch)
        } else if self
            .0
            .realm
            .well_known_key(WellKnown::MatchAll)
            .is_ok_and(|symbol| symbol == *key)
        {
            HostConstructor::Builtin(BuiltinFrame::RegExpMatchAll)
        } else if self
            .0
            .realm
            .well_known_key(WellKnown::Split)
            .is_ok_and(|symbol| symbol == *key)
        {
            HostConstructor::Builtin(BuiltinFrame::RegExpSplit)
        } else if key == &PropertyKey::from("toString") {
            HostConstructor::Builtin(BuiltinFrame::RegExpToString)
        } else if key == &PropertyKey::from("constructor") {
            HostConstructor::RegExp
        } else {
            return false;
        };
        matches!(self.own_data_property(key), Ok(DataProperty {
            value: R::Object(function),
            writable: true,
            enumerable: false,
            configurable: true,
        }) if function.host_constructor() == Some(expected))
    }

    // Detached scripts use virtual conversions. The shell and persistent C
    // sessions install actual methods, whose deletion must reject a snapshot.
    pub(crate) fn uses_virtual_conversions(&self) -> bool {
        let globals = &self.0.realm.globals;
        !globals.shell.get() && !globals.session.get()
    }

    pub(crate) fn pristine_object_members(&self, keys: &[PropertyKey]) -> Result<bool, Error> {
        let realm = &self.0.realm;
        let roots = realm.prototypes()?;
        let virtual_methods = self.uses_virtual_conversions();
        if keys.len() != if virtual_methods { 9 } else { 12 } {
            return Ok(false);
        }
        let proto = realm
            .space
            .get_own_property(self.0.id, &"__proto__".into())
            .map_err(|_| Error::Heap)?;
        let constructor = realm
            .space
            .get_own_property(self.0.id, &"constructor".into())
            .map_err(|_| Error::Heap)?;
        let function = |key: &PropertyKey, expected: Value| {
            matches!(self.own_data_property(key), Ok(DataProperty {
                value: R::Object(f),
                writable: true,
                enumerable: false,
                configurable: true,
            }) if f.identity() == expected)
        };
        let builtin = |name: &str, frame: BuiltinFrame| {
            matches!(self.own_data_property(&PropertyKey::from(name)), Ok(DataProperty {
                value: R::Object(f),
                writable: true,
                enumerable: false,
                configurable: true,
            }) if f.host_constructor() == Some(HostConstructor::Builtin(frame)))
        };
        let conversions = virtual_methods
            || (builtin("toString", BuiltinFrame::ObjectToString)
                && builtin("valueOf", BuiltinFrame::ObjectValueOf)
                && builtin("toLocaleString", BuiltinFrame::ObjectToLocaleString));
        Ok(conversions
            && matches!(proto, Some(crate::property::Property::Accessor {
            get, set, enumerable: false, configurable: true
        }) if (get,set) == roots.proto_accessors)
            && matches!(constructor, Some(crate::property::Property::Data {
            value, writable: true, enumerable: false, configurable: true
        }) if value == roots.object_constructor)
            && function(
                &PropertyKey::from("hasOwnProperty"),
                roots.object_queries[0],
            )
            && function(
                &PropertyKey::from("propertyIsEnumerable"),
                roots.object_queries[1],
            )
            && function(&PropertyKey::from("isPrototypeOf"), roots.object_queries[2])
            && function(&PropertyKey::from("__defineGetter__"), roots.define_getter)
            && function(&PropertyKey::from("__defineSetter__"), roots.define_setter)
            && function(&PropertyKey::from("__lookupGetter__"), roots.lookup_getter)
            && function(&PropertyKey::from("__lookupSetter__"), roots.lookup_setter))
    }

    /// Only the two unmodified aliases of the typed values function can
    /// be represented by the context's data-only typed array prototype.
    pub(crate) fn pristine_typed_members(&self, keys: &[PropertyKey]) -> Result<bool, Error> {
        if keys.len() != 2 {
            return Ok(false);
        }
        let iterator = self
            .0
            .realm
            .well_known_key(WellKnown::Iterator)
            .map_err(|_| Error::Heap)?;
        let mut identity = None;
        for key in [PropertyKey::from("values"), iterator] {
            let Ok(DataProperty {
                value: R::Object(f),
                writable: true,
                enumerable: false,
                configurable: true,
            }) = self.own_data_property(&key)
            else {
                return Ok(false);
            };
            if !matches!(
                f.collection_function(),
                Some((_, CollectionFunction::TypedValues))
            ) || identity
                .replace(f.identity())
                .is_some_and(|old| old != f.identity())
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Array snapshots omit built-in methods, the constructor and symbol members.
    /// Reject a missing or modified member before sharing the context prototype.
    pub(crate) fn pristine_array_members(&self, keys: &[PropertyKey]) -> Result<bool, Error> {
        let realm = &self.0.realm;
        let function = |key: &PropertyKey, expected: CollectionFunction| {
            matches!(self.own_data_property(key), Ok(DataProperty {
                value: R::Object(f), writable: true, enumerable: false, configurable: true,
            }) if matches!(f.collection_function(), Some((_, found)) if found == expected))
        };
        let iterator = realm
            .well_known_key(WellKnown::Iterator)
            .map_err(|_| Error::Heap)?;
        let unscopables = realm
            .well_known_key(WellKnown::Unscopables)
            .map_err(|_| Error::Heap)?;
        let (to_string, join) = {
            let roots = realm.prototypes()?;
            (roots.array_to_string, roots.array_join)
        };
        let (
            at,
            slice,
            splice,
            concat,
            push,
            pop,
            shift,
            unshift,
            index_of,
            last_index_of,
            includes,
            with_,
            to_spliced,
            to_locale_string,
        ) = {
            let roots = realm.prototypes()?;
            (
                roots.array_at,
                roots.array_slice,
                roots.array_splice,
                roots.array_concat,
                roots.array_push,
                roots.array_pop,
                roots.array_shift,
                roots.array_unshift,
                roots.array_index_of,
                roots.array_last_index_of,
                roots.array_includes,
                roots.array_with,
                roots.array_to_spliced,
                roots.array_to_locale_string,
            )
        };
        let (sort, to_sorted, reverse, to_reversed, fill, copy_within, iteration) = {
            let roots = realm.prototypes()?;
            (
                roots.array_sort,
                roots.array_to_sorted,
                roots.array_reverse,
                roots.array_to_reversed,
                roots.array_fill,
                roots.array_copy_within,
                roots.array_iteration,
            )
        };
        let methods = [
            ("at", at),
            ("slice", slice),
            ("splice", splice),
            ("concat", concat),
            ("toString", to_string),
            ("join", join),
            ("push", push),
            ("pop", pop),
            ("shift", shift),
            ("unshift", unshift),
            ("indexOf", index_of),
            ("lastIndexOf", last_index_of),
            ("includes", includes),
            ("with", with_),
            ("toSpliced", to_spliced),
            ("toLocaleString", to_locale_string),
            ("sort", sort),
            ("toSorted", to_sorted),
            ("reverse", reverse),
            ("toReversed", to_reversed),
            ("fill", fill),
            ("copyWithin", copy_within),
        ];
        // Also count length, constructor, the two symbols and three iterator methods.
        if keys.len() != methods.len() + ITERATION_BUILTINS.len() + 7 {
            return Ok(false);
        }
        let untouched = |key: &PropertyKey| -> bool {
            for &(name, expected) in &methods {
                if key == &PropertyKey::from(name) {
                    return matches!(self.own_data_property(key), Ok(DataProperty {
                        value: R::Object(f), writable: true, enumerable: false, configurable: true
                    }) if f.identity() == expected);
                }
            }
            for ((name, _), expected) in ITERATION_BUILTINS.into_iter().zip(iteration) {
                if key == &PropertyKey::from(name) {
                    return matches!(self.own_data_property(key), Ok(DataProperty {
                        value: R::Object(f), writable: true, enumerable: false, configurable: true
                    }) if f.identity() == expected);
                }
            }
            if key == &PropertyKey::from("constructor") {
                return matches!(self.own_data_property(key), Ok(DataProperty {
                    value: R::Object(f), writable:true, enumerable:false, configurable:true,
                }) if f.is_array_constructor());
            }
            if key == &iterator {
                return function(key, CollectionFunction::Array(IteratorMethod::Values));
            }
            if key == &unscopables {
                return matches!(self.own_data_property(key), Ok(DataProperty {
                    value: R::Object(list), writable: false, enumerable: false, configurable: true,
                }) if matches!(list.prototype_info(), Ok((None, None, false)))
                    && list.own_keys().is_ok_and(|names| names.len() == ARRAY_UNSCOPABLES.len())
                    && ARRAY_UNSCOPABLES.into_iter().all(|name| matches!(
                        list.own_data_property(&name.into()),
                        Ok(DataProperty { value: R::Scalar(word), writable: true,
                            enumerable: true, configurable: true }) if word == Word::TRUE
                    )));
            }
            [
                ("values", IteratorMethod::Values),
                ("keys", IteratorMethod::Keys),
                ("entries", IteratorMethod::Entries),
            ]
            .into_iter()
            .any(|(name, method)| {
                key == &PropertyKey::from(name) && function(key, CollectionFunction::Array(method))
            })
        };
        Ok(keys
            .iter()
            .all(|key| key == &PropertyKey::from("length") || untouched(key)))
    }
}
