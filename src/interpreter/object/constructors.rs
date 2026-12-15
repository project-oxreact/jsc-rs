// SPDX-License-Identifier: BSD-3-Clause
//! Ordinary script constructors. The function and its default prototype are
//! distinct heap objects. The writable property is independent of the code
//! block's immutable ability to construct. Behavior checked against
//! Source/JavaScriptCore/runtime/JSFunction.cpp and the pinned shell.

use super::*;
use crate::property::{Descriptor, Property};

/// A host function exposed as a first-class callable object.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum HostConstructor {
    Date,
    IntlLocale,
    IntlService(crate::intl::Service),
    IntlNumberFormat,
    IntlCollator,
    TemporalPartial(crate::temporal::partial_date::PartialKind),
    TemporalPlainDate,
    IntlDateTimeFormat,
    TemporalInstant,
    Temporal(crate::temporal::TemporalCtor),
    Iterator,
    WeakReference(WeakClass),
    Disposable(bool),
    Array,
    ArrayBuffer,
    SharedArrayBuffer,
    IsView,
    Builtin(BuiltinFrame),
    DataView,
    TypedArray(Option<crate::buffers::ElementType>),
    CreateGlobalObject,
    CreateRealm,
    Load,
    Object,
    Error(usize),
    Collection(CollectionConstructor),
    Eval,
    /// The internal script evaluation used by `$.evalScript`.
    EvalScript,
    Function,
    GeneratorFunction,
    AsyncFunction,
    AsyncGeneratorFunction,
    FunctionPrototype,
    RegExp,
    Proxy,
    ProxyRevocable,
    Number,
    Boolean,
    String,
    BigInt,
    /// A function of the `WebAssembly` namespace.
    Wasm(super::wasm::WasmFunction),
    /// A function the embedder implements. A call stops the interpreter and
    /// waits for the embedder's answer; see `HostCall`.
    #[allow(dead_code)] // Constructed through `Realm::embedded_function`.
    Embedded {
        id: u32,
        constructor: bool,
        /// False for a C constructor object, which only `new` reaches.
        callable: bool,
    },
}

impl HostConstructor {
    pub(in crate::interpreter) fn dynamic_function_prefix(self) -> Option<&'static str> {
        match self {
            Self::Function => Some("function"),
            Self::GeneratorFunction => Some("function*"),
            Self::AsyncFunction => Some("async function"),
            Self::AsyncGeneratorFunction => Some("async function*"),
            _ => None,
        }
    }
}

impl ObjectRef {
    // Jobs and accessor continuations cannot invoke dynamic constructors
    // through the synchronous host interface. Like bound functions they
    // need a register call with the original arguments and receiver.
    pub(in crate::interpreter) fn needs_call_forwarding(&self) -> bool {
        self.is_bound()
            || matches!(
                self.host_constructor(),
                Some(HostConstructor::Embedded { .. })
            )
            || self.host_constructor() == Some(HostConstructor::Load)
            || self
                .host_constructor()
                .and_then(HostConstructor::dynamic_function_prefix)
                .is_some()
    }

    pub(crate) fn is_array_constructor(&self) -> bool {
        self.host_constructor() == Some(HostConstructor::Array)
    }

    pub(super) fn is_boxing_constructor(&self) -> bool {
        matches!(
            self.host_constructor(),
            Some(HostConstructor::Number | HostConstructor::Boolean | HostConstructor::String)
        )
    }

    /// Whether this is the built-in `String` constructor.
    pub(crate) fn is_string_constructor(&self) -> bool {
        matches!(self.host_constructor(), Some(HostConstructor::String))
    }

    pub(crate) fn host_constructor(&self) -> Option<HostConstructor> {
        self.0
            .realm
            .host_constructors
            .borrow()
            .get(&self.0.id)
            .copied()
    }
}

impl Runtime<'_> {
    pub(crate) fn error_string(&self, name: &R, message: &R) -> Result<R, Error> {
        // Concatenate code units directly to preserve unpaired surrogates.
        if name.string_len() == Some(0) {
            Ok(message.clone())
        } else if message.string_len() == Some(0) {
            Ok(name.clone())
        } else {
            name.concat(&R::text(": "))?.concat(message)
        }
    }

    pub(crate) fn suppress_error(&self, error: &R, prior: &R, offset: usize) -> Result<R, Error> {
        let realm = self.realm();
        let result = realm.error_object(SUPPRESSED_ERROR, None, None)?;
        for (key, value) in [("error", error), ("suppressed", prior)] {
            realm.define_data(
                &result,
                R::text(key),
                value.clone(),
                crate::interpreter::METHOD_ATTRIBUTES,
                offset,
            )?;
        }
        Ok(result)
    }

    pub(crate) fn allocate_error(
        &self,
        kind: usize,
        target: &R,
        prototype: &R,
    ) -> Result<R, Error> {
        let realm = self.realm();
        let proto = match prototype {
            R::Object(o) => o.identity(),
            _ => realm.constructor_roots(target)?.errors[kind],
        };
        realm.new_error(proto)
    }

    // The code and scope belong to the called constructor. Only the
    // default internal prototype comes from the realm of new.target.
    pub(crate) fn dynamic_prototype(
        &self,
        function: &R,
        target: &R,
        prototype: &R,
        asynchronous: bool,
        generator: bool,
    ) -> Result<R, Error> {
        let parent = match prototype {
            R::Object(o) => o.identity(),
            _ => {
                let roots = self.realm.constructor_roots(target)?;
                match (asynchronous, generator) {
                    (false, false) => roots.function_prototype,
                    (false, true) => roots.generator_function,
                    (true, false) => roots.async_function,
                    (true, true) => roots.async_generator_function,
                }
            }
        };
        // The fresh function has not escaped to script yet.
        if !self
            .realm
            .space
            .set_prototype_of(function.object()?.identity(), Some(parent))
            .map_err(|_| Error::Heap)?
        {
            return Err(Error::Heap);
        }
        Ok(function.clone())
    }

    pub(crate) fn derived_object(&self, target: &R, prototype: &R) -> Result<R, Error> {
        self.realm.collect()?;
        self.realm
            .receiver_from_prototype(prototype.clone(), target)
    }

    // Both targets are fresh and unreachable from the heritage expression.
    // Capture both prototype links before evaluating any computed method keys.
    pub(crate) fn class_heritage(
        &self,
        base: &R,
        constructor: &R,
        prototype: &R,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let parent = if base.as_scalar().is_some_and(Word::is_null) {
            None
        } else {
            // A proxy superclass needs its `prototype` read through VM frames,
            // which this host step cannot run.
            if matches!(base, R::Object(o) if o.proxy_callable(true)) {
                return Err(super::proxy::unsupported());
            }
            // Derived host constructors allocate their instance using new.target.
            let Some(function) = base.object().ok().filter(|o| {
                o.bound_constructor()
                    // Symbol has a throwing [[Construct]] entry. Heritage
                    // succeeds, and only invoking super() reaches that entry.
                    || matches!(o.collection_function(), Some((_, CollectionFunction::Symbol(SymbolMethod::Create))))
                    || o.is_array_constructor()
                    || o.host_constructor().and_then(HostConstructor::dynamic_function_prefix).is_some()
                    || matches!(
                        o.host_constructor(),
                        Some(
                            HostConstructor::Object
                                | HostConstructor::Error(_)
                                | HostConstructor::Collection(_)
                                | HostConstructor::WeakReference(_) | HostConstructor::Disposable(_)
                                | HostConstructor::Iterator
                                | HostConstructor::Date
                                | HostConstructor::RegExp
                                | HostConstructor::IntlLocale
                                | HostConstructor::IntlService(_)
                                | HostConstructor::IntlNumberFormat
                                | HostConstructor::IntlCollator
                                | HostConstructor::TemporalPartial(_)
                                | HostConstructor::TemporalPlainDate
                                | HostConstructor::IntlDateTimeFormat
                                | HostConstructor::TemporalInstant
                                | HostConstructor::Temporal(_)
                                | HostConstructor::SharedArrayBuffer
                                | HostConstructor::ArrayBuffer
                                | HostConstructor::TypedArray(_)
                                | HostConstructor::DataView
                        )
                    )
                    || matches!(o.host_constructor(), Some(HostConstructor::Wasm(f)) if f.is_constructor())
                    || matches!(
                        o.host_constructor(),
                        Some(HostConstructor::Embedded {
                            constructor: true,
                            ..
                        })
                    )
                    || o.is_promise_constructor()
                    || o.is_boxing_constructor()
                    || o.callback_info().is_some_and(|info| info.constructible)
            }) else {
                return Err(self.throw_type_error("The superclass is not a constructor.", site));
            };
            let parent = match base.get(&R::text("prototype"))? {
                R::Object(object) => Some(object.identity()),
                R::Scalar(word) if word.is_null() => None,
                _ => return Err(self.throw_type_error(
                    "The value of the superclass's prototype property is not an object or null.",
                    site,
                )),
            };
            if let Some(message) = self
                .realm
                .change_prototype(constructor.object()?.identity(), Some(function.identity()))
                .map_err(|e| self.fail(e, site))?
            {
                return Err(self.throw_type_error(message, site));
            }
            parent
        };
        if let Some(message) = self
            .realm
            .change_prototype(prototype.object()?.identity(), parent)
            .map_err(|e| self.fail(e, site))?
        {
            return Err(self.throw_type_error(message, site));
        }
        Ok(Word::UNDEFINED.into())
    }

    pub(crate) fn check_constructor_member(
        &self,
        base: &R,
        key: &R,
        site: Site<'_>,
    ) -> Result<R, Error> {
        if !base.as_scalar().is_some_and(Word::is_undefined_or_null)
            && key.key()? == PropertyKey::from("constructor")
            && !self.has_method(
                base,
                key,
                Some(crate::interpreter::PrototypeKind::Object),
                site,
            )?
        {
            return Err(Error::Unsupported {
                offset: site.offset,
                opcode: "native constructor",
            });
        }
        Ok(Word::UNDEFINED.into())
    }
}

/// The units of an error message that the pinned engine keeps:
/// `clampErrorMessage` in `defaultSourceAppender`.
const MAX_ERROR_MESSAGE_UNITS: usize = 2 * 1024;

const NOT_A_CONSTRUCTOR: &str = " is not a constructor";

/// `errorDescriptionForValue` as the strings it is made of, so that a long
/// one is never joined. See `errorDescriptionForValue`, `createError` and
/// `clampErrorMessage` in runtime/ExceptionHelpers.cpp at the pinned revision. A string is quoted. A symbol is `Symbol(description)`
/// when that is a string and plain `Symbol` when it is too long to be one.
fn error_description(value: &R) -> Vec<R> {
    match value {
        R::String(_) | R::Rope(_) => vec![R::text("\""), value.clone(), R::text("\"")],
        R::Symbol(symbol) if symbol.symbol_text_length().is_some() => {
            let mut parts = vec![R::text("Symbol(")];
            parts.extend(symbol.symbol_description_string());
            parts.push(R::text(")"));
            parts
        }
        R::Symbol(_) => vec![R::text("Symbol")],
        other => vec![R::text(&other.diagnostic_text())],
    }
}

/// The first `limit` units of the strings `parts` joined, read without
/// flattening more of a rope than that.
fn prefix_units(parts: &[R], limit: usize) -> Result<Vec<u16>, Error> {
    let mut units = Vec::new();
    for part in parts {
        let room = limit - units.len();
        match part {
            R::String(text) => units.extend_from_slice(&text[..text.len().min(room)]),
            R::Rope(rope) => {
                let head = rope.slice(0, rope.len().min(room)).ok_or(Error::Heap)?;
                units.extend(head.flatten(room).map_err(|_| Error::StringLimit)?);
            }
            _ => return Err(Error::Heap),
        }
        if units.len() == limit {
            break;
        }
    }
    Ok(units)
}

impl Realm {
    pub(in crate::interpreter) fn parent(self: &Rc<Self>, value: &R) -> Result<R, Error> {
        let parent = self
            .space
            .get_prototype_of(value.object()?.identity())
            .map_err(|_| Error::Heap)?;
        self.load(parent.unwrap_or(Value::NULL))
    }

    pub(in crate::interpreter) fn super_property(
        self: &Rc<Self>,
        base: &R,
        receiver: R,
        key: &R,
    ) -> Result<R, Error> {
        // The base determines where lookup starts. Inherited accessors
        // (including Object.prototype.__proto__) see the original receiver.
        let base = base.object()?;
        let owner = base.identity();
        let key = key.key()?;
        // A proxy at or above the base answers through its trap.
        if self.space.has_proxies() {
            if base.is_proxy() {
                return base.access(key, receiver, None, false, false);
            }
            if let Some(proxy) = base.prototype_proxy_before(&key)? {
                return proxy.access(key, receiver, None, false, false);
            }
        }
        let receiver = self.store(receiver)?;
        let value = self
            .space
            .get(owner, &key, receiver)
            .map_err(|error| match error {
                ObjError::ScriptAccessor { .. } => self.accessor_call(error, false),
                ObjError::TypeError(message) => {
                    self.refuse("TypeError", message);
                    Error::Property
                }
                ObjError::ReferenceError(message) => {
                    self.refuse("ReferenceError", message);
                    Error::Property
                }
                ObjError::NotAnObject => Error::Property,
                _ => Error::Heap,
            })?;
        self.load(value)
    }

    pub(in crate::interpreter) fn define_data(
        self: &Rc<Self>,
        base: &R,
        key: R,
        value: R,
        attributes: u32,
        offset: usize,
    ) -> Result<(), Error> {
        use crate::interpreter::{
            FIELD_ATTRIBUTES, FUNCTION_INFO_ATTRIBUTES, METHOD_ATTRIBUTES, PROTOTYPE_ATTRIBUTES,
        };
        let (writable, enumerable, configurable) = match attributes {
            PROTOTYPE_ATTRIBUTES => (false, None, None),
            FUNCTION_INFO_ATTRIBUTES => (false, None, Some(true)),
            METHOD_ATTRIBUTES => (true, None, Some(true)),
            FIELD_ATTRIBUTES => (true, Some(true), Some(true)),
            crate::interpreter::GLOBAL_VAR_ATTRIBUTES => (true, Some(true), Some(false)),
            _ => {
                return Err(Error::Unsupported {
                    offset,
                    opcode: "op_define_data_property",
                });
            }
        };
        let value = self.store(value)?;
        let key_value = key;
        let key = key_value.key()?;
        if let R::Object(object) = base
            && object.is_proxy()
        {
            return object.proxy_define_field(
                key_value,
                value,
                writable,
                enumerable,
                configurable,
                Site { offset, text: &[] },
            );
        }
        let owner = base.object()?.identity();
        let result = if attributes == FUNCTION_INFO_ATTRIBUTES && key == PropertyKey::from("name") {
            self.space.set_function_name(owner, value)
        } else {
            let descriptor =
                Descriptor::data(Some(value), Some(writable), enumerable, configurable);
            self.space.define_own_property(owner, &key, &descriptor)
        };
        result.map_err(|error| {
            define_property::fail(&Runtime::new(self), error, Site { offset, text: &[] })
        })
    }

    pub(super) fn install_prototype(self: &Rc<Self>, function: Value) -> Result<(), Error> {
        let prototype = self.create(None)?;
        let prototype = prototype.object()?.identity();
        for (owner, key, value, configurable) in [
            (function, "prototype", prototype, false),
            (prototype, "constructor", function, true),
        ] {
            self.space
                .define_own_property(
                    owner,
                    &key.into(),
                    &Descriptor::data(Some(value), Some(true), Some(false), Some(configurable)),
                )
                .map_err(|_| Error::Heap)?;
        }
        Ok(())
    }

    pub(in crate::interpreter) fn construct_receiver(
        self: &Rc<Self>,
        target: &R,
    ) -> Result<R, Error> {
        self.collect()?;
        let value = self.read_property(target, &R::text("prototype"))?;
        self.receiver_from_prototype(value, target)
    }

    pub(in crate::interpreter) fn receiver_from_prototype(
        self: &Rc<Self>,
        value: R,
        target: &R,
    ) -> Result<R, Error> {
        let prototype = match value {
            R::Object(object) => object.identity(),
            _ => self.constructor_roots(target)?.object,
        };
        let id = self
            .space
            .new_object(Some(prototype))
            .map_err(|_| Error::Heap)?;
        Ok(R::Object(self.root(id)?))
    }

    /// Side-effect-free inspection of `new_target.prototype` for a guarded Baseline
    /// construct site (`runtime/FunctionRareData.h` / `ObjectAllocationProfile`).
    ///
    /// Returns a rooted prototype object when `new_target` is an ordinary non-Proxy
    /// object with an own data `"prototype"` property (resolving non-object data values
    /// to `new_target`'s realm `%Object.prototype%`), or `None` when a getter, proxy,
    /// deleted property, or exotic receiver requires full VM `construct_receiver`.
    #[cfg(feature = "baseline-jit")]
    pub(in crate::interpreter) fn inspect_construct_prototype(
        self: &Rc<Self>,
        new_target: &R,
    ) -> Result<Option<ObjectRef>, Error> {
        let R::Object(nt) = new_target else {
            return Ok(None);
        };
        if nt.is_proxy() || nt.is_wasm() {
            return Ok(None);
        }
        let own = match self
            .space
            .get_own_property(nt.identity(), &PropertyKey::from("prototype"))
        {
            Ok(own) => own,
            Err(_) => return Ok(None),
        };
        let Some(Property::Data { value, .. }) = own else {
            // Accessor getter or absent own `prototype` must take the full VM path.
            return Ok(None);
        };
        match self.load(value)? {
            R::Object(proto) if proto.is_proxy() => Ok(None),
            R::Object(proto) => Ok(Some(proto)),
            _ => match self.constructor_roots(new_target) {
                Ok(roots) => Ok(Some(self.root(roots.object)?)),
                Err(_) => Ok(None),
            },
        }
    }

    /// Allocate a fresh construct receiver whose `[[Prototype]]` is the already-rooted
    /// guarded `prototype` object.
    #[cfg(feature = "baseline-jit")]
    pub(in crate::interpreter) fn allocate_construct_receiver(
        self: &Rc<Self>,
        prototype: &ObjectRef,
    ) -> Result<R, Error> {
        self.collect()?;
        let id = self
            .space
            .new_object(Some(prototype.identity()))
            .map_err(|_| Error::Heap)?;
        Ok(R::Object(self.root(id)?))
    }

    pub(in crate::interpreter) fn not_constructor(
        self: &Rc<Self>,
        target: &R,
        source: &[u16],
        super_call: bool,
    ) -> Result<R, Error> {
        let text = if super_call && source.is_empty() {
            "super(...args)".into()
        } else {
            String::from_utf16_lossy(source)
        };
        // `createError` builds `<description> is not a constructor` first. A
        // description that fits but leaves no room for the rest is the
        // RangeError `Out of memory`, not the TypeError.
        let mut parts = error_description(target);
        let length: usize = parts.iter().filter_map(R::string_len).sum();
        if length + NOT_A_CONSTRUCTOR.len() > crate::rope::MAX_STRING_LENGTH {
            return self.exception("RangeError", R::text("Out of memory"));
        }
        parts.push(R::text(NOT_A_CONSTRUCTOR));
        // Only the first units of the message are kept, so no more than
        // those are ever read from a long description.
        let mut message = prefix_units(&parts, MAX_ERROR_MESSAGE_UNITS)?;
        // A call made from outside any script has no source text to name.
        if !text.is_empty() {
            message.extend(format!(" (evaluating '{text}')").encode_utf16());
        }
        self.exception("TypeError", R::String(message.into()))
    }

    /// Whether `instanceof` must observe a custom `Symbol.hasInstance` hook.
    /// The walk reads own properties without invoking an accessor. The ordinary
    /// hook installed on this realm's `Function.prototype` keeps the fast path.
    pub(in crate::interpreter) fn has_custom_instance_hook(
        self: &Rc<Self>,
        function: &ObjectRef,
    ) -> Result<bool, Error> {
        if function.class_hook().is_some() || function.is_uncallable_embedded() {
            return Ok(true);
        }
        let key = self
            .well_known_key(WellKnown::HasInstance)
            .map_err(|_| Error::Heap)?;
        let mut current = Some(function.0.id);
        while let Some(id) = current {
            // A proxy in the chain needs the frame for its observable lookups.
            if matches!(self.space.proxy_slots(id), Ok(Some(_))) {
                return Ok(true);
            }
            match self.space.get_own_property(id, &key) {
                Ok(Some(Property::Data { value, .. })) => {
                    return Ok(!matches!(
                        self.load(value),
                        Ok(R::Object(object))
                            if matches!(
                                object.host_constructor(),
                                Some(HostConstructor::Builtin(BuiltinFrame::InstanceOf {
                                    ordinary: true
                                }))
                            )
                    ));
                }
                Ok(Some(Property::Accessor { .. })) => return Ok(true),
                Ok(None) => match self.space.get_prototype_of(id) {
                    Ok(next) => current = next,
                    Err(_) => return Ok(true),
                },
                Err(_) => return Ok(true),
            }
        }
        Ok(false)
    }

    fn instance_error(self: &Rc<Self>, message: &str, site: Site<'_>) -> Error {
        match self.exception("TypeError", R::text(message)) {
            Ok(value) => Error::Thrown {
                offset: site.offset,
                value,
            },
            Err(error) => error,
        }
    }

    pub(crate) fn instance_not_callable(self: &Rc<Self>, site: Site<'_>) -> Error {
        let text = String::from_utf16_lossy(site.text);
        let rhs = instance_rhs(&text);
        self.instance_error(
            &format!("{rhs} is not a function. (evaluating '{text}')"),
            site,
        )
    }

    pub(crate) fn instance_hook_not_callable(self: &Rc<Self>, site: Site<'_>) -> Error {
        let text = String::from_utf16_lossy(site.text);
        let rhs = instance_rhs(&text);
        self.instance_error(
            &format!(
                "{rhs}[Symbol.hasInstance] is not a function, undefined, or null. (evaluating '{text}')"
            ),
            site,
        )
    }

    pub(in crate::interpreter) fn instance_of(
        self: &Rc<Self>,
        value: &R,
        constructor: &R,
        offset: usize,
        source: &[u16],
        budget: &mut usize,
    ) -> Result<Option<bool>, Error> {
        let fail = |message: &str| {
            Err(Error::Thrown {
                offset,
                value: self.exception("TypeError", R::text(message))?,
            })
        };
        let R::Object(function) = constructor else {
            return fail("Right hand side of instanceof is not an object");
        };
        // With no get trap, both @@hasInstance and prototype lookups
        // forward. Intercepted lookups need their own continuation.
        let forwarded;
        let constructor = if function.is_proxy() {
            forwarded = match function.untrapped("get") {
                Ok(Some(target)) => R::Object(target),
                Ok(None) => return Err(super::proxy::unsupported()),
                Err(Error::Property) => {
                    return Err(Error::Thrown {
                        offset,
                        value: self.property_error()?,
                    });
                }
                Err(error) => return Err(error),
            };
            &forwarded
        } else {
            constructor
        };
        let function = constructor.object()?;
        // A non-proxy `Symbol.hasInstance` hook enters the instance frame, so
        // only a proxy whose lookup cannot be forwarded reaches this refusal.
        let has_instance = self
            .well_known_key(WellKnown::HasInstance)
            .map_err(|_| Error::Heap)?;
        if function.has(has_instance.clone())?
            && !matches!(function.get_symbol(&has_instance),Ok(R::Object(method)) if matches!(method.host_constructor(),Some(HostConstructor::Builtin(BuiltinFrame::InstanceOf{ordinary:true}))))
        {
            return Err(Error::Unsupported {
                offset,
                opcode: "Symbol.hasInstance",
            });
        }
        if !function.is_callback() {
            let text = String::from_utf16_lossy(source);
            let rhs = instance_rhs(&text);
            return fail(&format!("{rhs} is not a function. (evaluating '{text}')"));
        }
        // OrdinaryHasInstance rejects a primitive LHS before reading the
        // prototype, even for a callable without a default prototype.
        let R::Object(object) = value else {
            return Ok(Some(false));
        };
        if function.host_constructor() == Some(HostConstructor::Function)
            && object.is_callback()
            && !object.is_proxy()
            && !object.is_bound()
            && object.callback_info().is_none()
            && !object.is_wasm_function()
            && object.generator_method().is_none()
            && self.intrinsic_global(object).is_none()
            && object.promise_function().is_none()
            && !matches!(
                object.collection_function(),
                Some((
                    _,
                    CollectionFunction::BuiltinFrame(_)
                        | CollectionFunction::IsArray
                        | CollectionFunction::Identity
                ))
            )
            && !matches!(
                object.host_constructor(),
                Some(
                    HostConstructor::Array
                        | HostConstructor::Function
                        | HostConstructor::GeneratorFunction
                        | HostConstructor::AsyncFunction
                        | HostConstructor::AsyncGeneratorFunction
                        | HostConstructor::Eval
                        | HostConstructor::EvalScript
                        | HostConstructor::Load
                        | HostConstructor::FunctionPrototype
                        | HostConstructor::Embedded { .. }
                )
            )
        {
            // A virtual host function does not yet have its JavaScript
            // function prototype chain in this object space.
            return Err(Error::Unsupported {
                offset,
                opcode: "host function prototype",
            });
        }
        let R::Object(prototype) = constructor.get(&R::text("prototype"))? else {
            return fail("instanceof called on an object with an invalid prototype property.");
        };
        let mut current = object.identity();
        loop {
            *budget = budget.checked_sub(1).ok_or(Error::BudgetExceeded(offset))?;
            let parent = match self.space.get_prototype_of(current) {
                Ok(Some(parent)) => parent,
                Ok(None) => return Ok(Some(false)),
                // The ordinary prefix had no side effects. Restart in the VM
                // frame so a proxy at *any* depth can run getPrototypeOf.
                Err(crate::objects::ObjError::UnsupportedProxy) => return Ok(None),
                Err(_) => return Err(Error::Heap),
            };
            if parent == prototype.identity() {
                return Ok(Some(true));
            }
            current = parent;
        }
    }
}

/// The right-hand expression text used by `instanceof` diagnostics.
fn instance_rhs(text: &str) -> &str {
    text.rsplit_once("instanceof")
        .map_or("Value", |(_, rhs)| rhs.trim())
}
