// SPDX-License-Identifier: BSD-3-Clause
//! The `Object` constructor's static functions over the realm's object space:
//! `keys`, `values`, `entries`, `assign`, `freeze`, `seal`, `preventExtensions`,
//! `isFrozen`, `isSealed`, `isExtensible`, `hasOwn`, `is`, `getPrototypeOf`,
//! `setPrototypeOf`, `defineProperty`, `defineProperties`,
//! `getOwnPropertyDescriptor`, `getOwnPropertyDescriptors`,
//! `getOwnPropertyNames` and `getOwnPropertySymbols`. `Object.fromEntries` and
//! `Object.groupBy` live in `from_entries.rs` and `group_by.rs` because their
//! loops run as bytecode. `Object.values`, `Object.entries` and `Object.assign`
//! are lowered to bytecode as well, so script getters and setters run in their
//! own VM frames; the host methods below remain their dispatch fallback.
//!
//! The behaviour, argument coercions and error messages were checked against
//! `Source/JavaScriptCore/runtime/ObjectConstructor.cpp` in the pinned WebKit
//! revision through the native shell. No WebKit text is copied, so only the
//! repository BSD-3-Clause license applies.
//!
//! # Limits
//!
//! Object.assign boxes Number, Boolean, String, Symbol and BigInt primitive
//! targets into the existing wrapper objects, but cannot box other primitive
//! targets. Typed array targets take their strict integer-indexed writes, and
//! both typed array sources and targets contribute or accept their virtual
//! indices plus any ordinary own properties the script added. A `DataView` or
//! `ArrayBuffer` reads and writes only its own expando properties, while its
//! layout accessors stay read-only. String subjects expose indexed properties
//! and length. Prototype objects lack general methods.

use super::wasm::gc_object;
use super::{ObjectRef, Realm};
use crate::interpreter::{Error, PrototypeKind, RuntimeValue as R, Word};
use crate::objects::{ObjError, Value};
use crate::property::{Descriptor, PropertyKey};
use crate::regexp::{Flags, parse_flags};
use std::rc::Rc;
use std::sync::Arc;

/// A function of the `Object` constructor that a script can call directly.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ObjectMethod {
    Create,
    Keys,
    Values,
    Entries,
    Assign,
    Freeze,
    Seal,
    PreventExtensions,
    IsFrozen,
    IsSealed,
    IsExtensible,
    HasOwn,
    Is,
    GetPrototypeOf,
    SetPrototypeOf,
    DefineProperty,
    DefineProperties,
    GetOwnPropertyDescriptor,
    GetOwnPropertyDescriptors,
    GetOwnPropertyNames,
    GetOwnPropertySymbols,
}

impl ObjectMethod {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Create => "create",
            Self::Keys => "keys",
            Self::Values => "values",
            Self::Entries => "entries",
            Self::Assign => "assign",
            Self::Freeze => "freeze",
            Self::Seal => "seal",
            Self::PreventExtensions => "preventExtensions",
            Self::IsFrozen => "isFrozen",
            Self::IsSealed => "isSealed",
            Self::IsExtensible => "isExtensible",
            Self::HasOwn => "hasOwn",
            Self::Is => "is",
            Self::GetPrototypeOf => "getPrototypeOf",
            Self::SetPrototypeOf => "setPrototypeOf",
            Self::DefineProperty => "defineProperty",
            Self::DefineProperties => "defineProperties",
            Self::GetOwnPropertyDescriptor => "getOwnPropertyDescriptor",
            Self::GetOwnPropertyDescriptors => "getOwnPropertyDescriptors",
            Self::GetOwnPropertyNames => "getOwnPropertyNames",
            Self::GetOwnPropertySymbols => "getOwnPropertySymbols",
        }
    }

    pub(crate) fn length(self) -> u32 {
        match self {
            Self::DefineProperty => 3,
            Self::Create
            | Self::Assign
            | Self::DefineProperties
            | Self::Is
            | Self::HasOwn
            | Self::SetPrototypeOf
            | Self::GetOwnPropertyDescriptor => 2,
            _ => 1,
        }
    }

    pub(crate) fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "create" => Self::Create,
            "keys" => Self::Keys,
            "values" => Self::Values,
            "entries" => Self::Entries,
            "assign" => Self::Assign,
            "freeze" => Self::Freeze,
            "seal" => Self::Seal,
            "preventExtensions" => Self::PreventExtensions,
            "isFrozen" => Self::IsFrozen,
            "isSealed" => Self::IsSealed,
            "isExtensible" => Self::IsExtensible,
            "hasOwn" => Self::HasOwn,
            "is" => Self::Is,
            "getPrototypeOf" => Self::GetPrototypeOf,
            "setPrototypeOf" => Self::SetPrototypeOf,
            "defineProperty" => Self::DefineProperty,
            "defineProperties" => Self::DefineProperties,
            "getOwnPropertyDescriptor" => Self::GetOwnPropertyDescriptor,
            "getOwnPropertyDescriptors" => Self::GetOwnPropertyDescriptors,
            "getOwnPropertyNames" => Self::GetOwnPropertyNames,
            "getOwnPropertySymbols" => Self::GetOwnPropertySymbols,
            _ => return None,
        })
    }
}

/// Where a builtin was called: the bytecode offset exceptions unwind from and
/// the source text of the call expression, which some messages quote.
#[derive(Clone, Copy)]
pub(crate) struct Site<'a> {
    pub offset: usize,
    pub text: &'a [u16],
}

/// What a builtin runs against. Created per host call by the interpreter.
pub(crate) struct Runtime<'a> {
    pub(super) realm: &'a Rc<Realm>,
}

impl<'a> Runtime<'a> {
    pub(in crate::interpreter) const fn new(realm: &'a Rc<Realm>) -> Self {
        Self { realm }
    }

    /// The Rust collector always sweeps synchronously. All shell requests
    /// return the surviving heap size in bytes, as in jsc.cpp.
    pub(crate) fn collect_garbage(
        &self,
        scope: crate::heap::CollectionScope,
    ) -> Result<usize, Error> {
        let vm = self.realm.space.vm();
        let (collection, deaths) = match scope {
            crate::heap::CollectionScope::Eden => vm.eden_deaths().map_err(|_| Error::Heap)?,
            crate::heap::CollectionScope::Full => (vm.collect().map_err(|_| Error::Heap)?, None),
        };
        self.realm.prune_after_collection(deaths.as_deref());
        Ok(collection.live_bytes)
    }

    pub(super) const fn realm(&self) -> &'a Rc<Realm> {
        self.realm
    }

    pub(crate) fn global_object_for(&self, value: &R) -> Result<R, Error> {
        self.realm.global_object_for(value)
    }

    pub(crate) fn eval_script_function_for_global(
        &self,
        value: &R,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let Some(eval) = self.realm.eval_script_function_for_global(value) else {
            return Err(self.throw_error(
                "Error",
                "Expected global to point to a global object",
                site,
            ));
        };
        self.realm.load(eval)
    }
}

/// The receiver of an operation after `ToObject`.
enum Subject<'a> {
    Object(&'a ObjectRef),
    /// A string primitive: its index properties and `length`.
    String(&'a Arc<[u16]>),
    /// A number or boolean, which has no own properties.
    Primitive,
}

const UNDEFINED: R = R::Scalar(Word::UNDEFINED);

fn is_nullish(value: &R) -> bool {
    value.as_scalar().is_some_and(Word::is_undefined_or_null)
}

fn index_key(index: usize) -> PropertyKey {
    PropertyKey::from(index.to_string())
}

impl Runtime<'_> {
    // Declaration instantiation checks all names before defining any.
    // Return whether the binding needs a fresh data descriptor. In
    // particular we must never invoke an old getter or setter here.
    pub(crate) fn global_declaration(
        &self,
        name: &R,
        function: bool,
        annex: bool,
        allow_lexical_shadow: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        if self.script_loader_enabled() && matches!(self.script_binding(name)?, R::Object(_)) {
            if annex || allow_lexical_shadow {
                return Ok(Word::FALSE.into());
            }
            return Err(self.throw_error(
                "SyntaxError",
                &format!("Can't create duplicate variable: '{name}'"),
                site,
            ));
        }
        let global = self.realm.prototypes()?.global;
        let space = &self.realm.space;
        let property = space
            .get_own_property(global, &name.key()?)
            .map_err(|_| Error::Heap)?;
        let define = match property {
            Some(_) if !function => false,
            Some(property) if property.configurable() => true,
            Some(property) if property.enumerable() && property.writable() == Some(true) => false,
            None if space.is_extensible(global).map_err(|_| Error::Heap)? => true,
            None if annex => false,
            _ => {
                let message = if function {
                    format!(
                        "Can't declare global function '{name}': property must be either configurable or both writable and enumerable"
                    )
                } else {
                    format!(
                        "Can't declare global variable '{name}': global object must be extensible"
                    )
                };
                return Err(self.throw_error("TypeError", &message, site));
            }
        };
        Ok(Word::from_bool(define).into())
    }

    pub(crate) fn finish_namespace(&self, value: &R, deferred: bool) -> Result<R, Error> {
        let id = value.object()?.0.id;
        let key = self
            .realm
            .well_known_key(super::WellKnown::ToStringTag)
            .map_err(|_| Error::Heap)?;
        let tag = self.realm.store(R::text(if deferred {
            "Deferred Module"
        } else {
            "Module"
        }))?;
        let descriptor =
            crate::property::Descriptor::data(Some(tag), Some(false), Some(false), Some(false));
        self.realm
            .space
            .define_own_property(id, &key, &descriptor)
            .map_err(|_| Error::Heap)?;
        self.realm
            .space
            .finish_module_namespace(id)
            .map_err(|_| Error::Heap)?;
        Ok(value.clone())
    }

    /// The realm's real prototype object for an unshadowed global.
    pub(crate) fn prototype_object(&self, kind: PrototypeKind) -> Result<R, Error> {
        self.realm.prototype_value(kind)
    }

    /// The `Symbol` function as a value.
    pub(crate) fn symbol_object(&self) -> Result<R, Error> {
        self.realm.symbol_object()
    }

    /// With a single numeric argument Array creates holes.
    pub(crate) fn construct_array(&self, args: &[R], offset: usize) -> Result<R, Error> {
        if let [R::Scalar(word)] = args
            && let Some(length) = word.as_number()
        {
            let size = length as u32;
            if f64::from(size) != length {
                return Err(self.throw(
                    "RangeError",
                    "Array length must be a positive integer of safe magnitude.",
                    Site { offset, text: &[] },
                ));
            }
            return self.realm.create(Some(size));
        }
        self.array(args.to_vec())
    }

    /// The stack selects the callee global before entering its bytecode.
    /// Use that realm's intrinsics even for foreign symbols and replaced
    /// global constructors. No user code runs while creating the wrapper.
    pub(in crate::interpreter) fn sloppy_receiver(
        &self,
        value: &R,
        offset: usize,
        budget: &mut usize,
    ) -> Result<R, Error> {
        if is_nullish(value) {
            return self.realm.global_this();
        }
        // One op pays for fixed-size receivers. String wrappers eagerly
        // create indexed descriptors, including each half of a surrogate
        // pair. Charge before flattening a rope or allocating heap cells.
        if let Some(length) = value.string_len() {
            *budget = budget
                .checked_sub(length)
                .ok_or(Error::BudgetExceeded(offset))?;
        }
        self.construct_object(Some(value), offset)
    }

    pub(crate) fn construct_object(&self, value: Option<&R>, offset: usize) -> Result<R, Error> {
        match value {
            None => self.realm.create(None),
            Some(value) if is_nullish(value) => self.realm.create(None),
            Some(value @ R::Object(_)) => Ok(value.clone()),
            Some(R::Symbol(symbol)) => self.realm.symbol_wrapper(symbol),
            Some(R::Scalar(word)) if word.is_number() || word.is_boolean() => {
                self.realm.box_scalar(*word, None)
            }
            Some(text @ (R::String(_) | R::Rope(_))) => self.realm.box_text(text, offset, None),
            Some(R::BigInt(value)) => self.realm.box_bigint(value),
            // Boxed primitive objects need their own internal slots.
            _ => Err(Error::Unsupported {
                offset,
                opcode: "op_call",
            }),
        }
    }

    pub(crate) fn construct_regex(
        &self,
        args: &[R],
        construct: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let undefined = R::Scalar(Word::UNDEFINED);
        let pattern = args.first().unwrap_or(&undefined);
        let flags_value = args.get(1).unwrap_or(&undefined);
        let flags_missing =
            args.len() < 2 || flags_value.as_scalar().is_some_and(Word::is_undefined);

        if let R::Object(object) = pattern
            && let Some((source, old_flags)) = object.regex_parts()
        {
            if flags_missing {
                // RegExp(re) may return re only if its constructor is
                // the function being called. A foreign RegExp needs a copy.
                if !construct
                    && let R::Object(constructor) =
                        object.get(&"constructor".encode_utf16().collect::<Vec<_>>())?
                    && let R::Object(current) = self.regexp_constructor()?
                    && constructor.identity() == current.identity()
                {
                    return Ok(pattern.clone());
                }
                return self.realm.create_regex(
                    &normalize_regex_source(source),
                    old_flags,
                    site.offset,
                );
            }
            let flags = self.regexp_flags(flags_value, site)?;
            return self
                .realm
                .create_regex(&normalize_regex_source(source), flags, site.offset);
        }

        let mut source = if args.is_empty() || pattern.as_scalar().is_some_and(Word::is_undefined) {
            Vec::new()
        } else {
            self.regexp_units(pattern, site)?
        };
        if source.is_empty() {
            source = "(?:)".encode_utf16().collect();
        }
        let flags = if flags_missing {
            Flags::EMPTY
        } else {
            self.regexp_flags(flags_value, site)?
        };
        self.realm.create_regex(&source, flags, site.offset)
    }

    pub(crate) fn regexp_constructor(&self) -> Result<R, Error> {
        self.realm().regexp_constructor_value()
    }

    pub(crate) fn check_split_method(&self, value: &R, site: Site<'_>) -> Result<R, Error> {
        if matches!(value, R::Object(object) if object.is_callback()) {
            return Ok(Word::UNDEFINED.into());
        }
        Err(self.throw_type_error("@@split method is not callable", site))
    }

    pub(crate) fn check_replace_method(&self, value: &R, site: Site<'_>) -> Result<R, Error> {
        if matches!(value, R::Object(object) if object.is_callback()) {
            return Ok(Word::UNDEFINED.into());
        }
        Err(self.throw_type_error("@@replace method is not callable", site))
    }

    pub(crate) fn has_global_flag(&self, value: &R) -> Result<R, Error> {
        let units = value.try_string_units(crate::interpreter::HOST_STRING_LIMIT)?;
        Ok(Word::from_bool(units.iter().any(|&unit| unit == u16::from(b'g'))).into())
    }

    pub(crate) fn check_symbol_method(&self, value: &R, site: Site<'_>) -> Result<R, Error> {
        if matches!(value, R::Object(object) if object.is_callback()) {
            return Ok(Word::UNDEFINED.into());
        }
        let description = match value {
            R::Object(object) if object.is_array().unwrap_or(false) => "Array".to_owned(),
            R::Object(_) => "Object".to_owned(),
            R::String(units) => format!("\"{}\"", String::from_utf16_lossy(units)),
            R::Rope(_) => format!("\"{}\"", value),
            _ => value.to_string(),
        };
        Err(self.throw_type_error(&format!("{description} is not a function"), site))
    }

    pub(crate) fn regexp_string(&self, value: &R, site: Site<'_>) -> Result<R, Error> {
        if value.is_symbol() {
            return Err(super::symbol_string_error());
        }
        if let Some(text) = value.intrinsic_string()? {
            return Ok(text);
        }
        // A user-defined conversion method has to run script code, which this
        // host path cannot enter. Refuse it instead of silently producing the
        // ordinary object tag. A valueOf alone is not read by ToString.
        if matches!(value, R::Object(object)
            if object.has_custom_to_string()?
                || object.has_to_primitive()?
                || (value.is_array()
                    && object.has(crate::property::PropertyKey::from("join"))?))
        {
            return Err(Error::Unsupported {
                offset: site.offset,
                opcode: "op_call",
            });
        }
        Ok(value.to_js_string())
    }

    fn regexp_flags(&self, value: &R, site: Site<'_>) -> Result<Flags, Error> {
        let text = self.regexp_string(value, site)?;
        let units = text.try_string_units(crate::interpreter::HOST_STRING_LIMIT)?;
        parse_flags(&units).ok_or_else(|| {
            self.throw_error(
                "SyntaxError",
                "Invalid flags supplied to RegExp constructor.",
                site,
            )
        })
    }

    fn regexp_units(&self, value: &R, site: Site<'_>) -> Result<Vec<u16>, Error> {
        let text = self.regexp_string(value, site)?;
        text.try_string_units(crate::interpreter::HOST_STRING_LIMIT)
            .map(|units| units.into_owned())
            .map_err(|_| self.unsupported(site))
    }

    /// A freeze or seal of an object which holds static functions of a C
    /// class. Where a script has put a getter in place of one, each reading
    /// of the current property calls it, and the property takes the answer.
    fn lock_class_names(
        &self,
        object: Value,
        method: ObjectMethod,
        site: Site<'_>,
    ) -> Result<(), Error> {
        let space = &self.realm.space;
        for key in self.class_function_keys(object, site)? {
            // A freeze reads the property before it defines it.
            let mut value = if method == ObjectMethod::Freeze {
                self.realm.class_current(object, &key)?
            } else {
                None
            };
            space
                .prevent_extensions(object)
                .map_err(|error| self.fail(error, site))?;
            if let Some(current) = self.realm.class_current(object, &key)? {
                value = Some(current);
            }
            if let Some(value) = value {
                let locked = Descriptor::data(
                    Some(self.realm.store(value)?),
                    Some(false),
                    Some(false),
                    Some(false),
                );
                space
                    .define_own_property(object, &key, &locked)
                    .map_err(|error| self.fail(error, site))?;
            }
        }
        Ok(())
    }

    /// `TestIntegrityLevel` stops at the first static function of a C class,
    /// which is configurable, after reading its descriptor.
    fn test_class_name(&self, object: Value, site: Site<'_>) -> Result<(), Error> {
        let space = &self.realm.space;
        if let Some(key) = self.class_function_keys(object, site)?.first()
            && !space
                .is_extensible(object)
                .map_err(|error| self.fail(error, site))?
        {
            self.realm.class_current(object, key)?;
        }
        Ok(())
    }

    fn class_function_keys(
        &self,
        object: Value,
        site: Site<'_>,
    ) -> Result<Vec<PropertyKey>, Error> {
        let space = &self.realm.space;
        if !space
            .has_class_functions(object)
            .map_err(|error| self.fail(error, site))?
        {
            return Ok(Vec::new());
        }
        let mut keys = space
            .own_keys(object)
            .map_err(|error| self.fail(error, site))?;
        let mut named = Vec::new();
        for key in keys.drain(..) {
            if space
                .class_function(object, &key)
                .map_err(|error| self.fail(error, site))?
                .is_some()
            {
                named.push(key);
            }
        }
        Ok(named)
    }

    /// Runs `method` on `args`. A JavaScript exception is
    /// [`Error::Thrown`] at the call's own offset, so a handler in the calling
    /// function can catch it.
    pub(crate) fn object_method(
        &self,
        method: ObjectMethod,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        let arg = |index: usize| args.get(index).unwrap_or(&UNDEFINED);
        if method != ObjectMethod::Is
            && let R::Object(proxy) = arg(0)
            && proxy.is_proxy()
        {
            return proxy.proxy_object_method(method, args, site);
        }
        // A proxy may be installed as another object's prototype.
        if method != ObjectMethod::Is
            && args.iter().enumerate().any(|(index, v)| {
                !(method == ObjectMethod::SetPrototypeOf && index == 1)
                    && matches!(v, R::Object(o) if o.is_proxy())
            })
        {
            return Err(self.unsupported(site));
        }
        // An ArrayBuffer or typed array has internal slots and virtual
        // elements that the property operations below do not see. Assign and
        // descriptor reads handle the supported virtual indices themselves.
        let typed_guard = match method {
            // A view with real prototype accessors can inherit a custom
            // iterator while retaining its integer-indexed own properties.
            ObjectMethod::SetPrototypeOf => self.realm.prototypes()?.buffers.is_none(),
            ObjectMethod::GetPrototypeOf => self.realm.prototypes()?.buffers.is_none(),
            ObjectMethod::Is
            | ObjectMethod::Assign
            | ObjectMethod::GetOwnPropertyDescriptor
            | ObjectMethod::GetOwnPropertyDescriptors
            // A view's virtual members are all indices.
            | ObjectMethod::GetOwnPropertySymbols => false,
            // The integrity levels and the existence of own elements are answered below for the
            // virtual elements of a view; the other objects' members are ordinary properties.
            ObjectMethod::Freeze
            | ObjectMethod::Seal
            | ObjectMethod::PreventExtensions
            | ObjectMethod::IsFrozen
            | ObjectMethod::IsSealed
            | ObjectMethod::IsExtensible
            | ObjectMethod::HasOwn
            | ObjectMethod::DefineProperty
            | ObjectMethod::DefineProperties
            | ObjectMethod::GetOwnPropertyNames => self.realm.prototypes()?.buffers.is_none(),
            // A DataView's accessor names are prototype accessors, so its own
            // keys are ordinary properties; the other typed objects' virtual
            // members are not own properties and stay refused.
            _ => true,
        };
        let typed_guard = typed_guard
            && !args
                .iter()
                .any(|value| matches!(value, R::Object(object) if object.is_data_view()));
        // With its members on the prototype, a buffer's own keys are ordinary
        // properties, like those of a shared one.
        let ordinary_buffers = self.realm.prototypes()?.buffers.is_some();
        if typed_guard
            && args.iter().any(|value| {
                matches!(value, R::Object(object)
                    if object.is_typed()
                        && !object.is_shared_buffer()
                        && !(ordinary_buffers && object.is_array_buffer()))
            })
        {
            return Err(self.unsupported(site));
        }
        // The prototype of a WebAssembly instance, memory, table or global is
        // its constructor's own, but that one lacks the members the cells
        // answer for themselves. Without the namespace (a global that is not
        // the shell's) every WebAssembly cell has `Object.prototype`.
        let proto_args = args.iter().filter_map(|value| match value {
            R::Object(object) => Some(object),
            _ => None,
        });
        let wasm_proto = match method {
            ObjectMethod::GetPrototypeOf => {
                let bare = self.realm.prototypes()?.wasm.is_none();
                proto_args
                    .clone()
                    .any(|object| bare && object.is_wasm_cell())
            }
            // The lists of own properties of the namespace and of the
            // prototypes are shorter than the engine's.
            ObjectMethod::GetOwnPropertyNames
            | ObjectMethod::GetOwnPropertyDescriptors
            | ObjectMethod::Keys
            | ObjectMethod::Values
            | ObjectMethod::Entries => proto_args.clone().any(|object| object.wasm_is_partial()),
            _ => false,
        };
        if wasm_proto {
            return Err(self.unsupported(site));
        }
        match method {
            ObjectMethod::Create => super::define_property::create(self, args, site),
            ObjectMethod::Keys => {
                let subject = self.subject_or_not_an_object(arg(0), site)?;
                self.array(self.own_enumerable_keys(&subject, site)?)
            }
            ObjectMethod::Values | ObjectMethod::Entries => {
                let message = if method == ObjectMethod::Values {
                    "Object.values requires that input parameter not be null or undefined"
                } else {
                    "Object.entries requires that input parameter not be null or undefined"
                };
                let subject = self.subject_or_requires(arg(0), message, site)?;
                let found = self.own_enumerable_values(&subject, site)?;
                if method == ObjectMethod::Values {
                    return self.array(found.into_iter().map(|(_, value)| value).collect());
                }
                let mut pairs = Vec::with_capacity(found.len());
                for (key, value) in found {
                    pairs.push(self.array(vec![key, value])?);
                }
                self.array(pairs)
            }
            ObjectMethod::Assign => self.assign(args, site),
            ObjectMethod::Freeze | ObjectMethod::Seal | ObjectMethod::PreventExtensions => {
                if let R::Object(object) = arg(0) {
                    let space = &self.realm.space;
                    let name = match method {
                        ObjectMethod::Freeze => "freeze",
                        ObjectMethod::Seal => "seal",
                        _ => "preventExtensions",
                    };
                    // A view that can change length cannot stop being extensible, and a freeze
                    // or seal of one that has elements fails on the first, which is a property
                    // that cannot be made non-configurable.
                    if object.is_wasm_gc() {
                        return Err(self.throw_type_error(gc_object::PREVENT, site));
                    }
                    if object.typed_cannot_prevent_extensions() {
                        return Err(self.throw_type_error(
                            &format!("Unable to prevent extension in Object.{name}"),
                            site,
                        ));
                    }
                    if method != ObjectMethod::PreventExtensions && object.typed_has_elements() {
                        // SetIntegrityLevel prevents extensions before it tries to redefine
                        // the first element. The failure leaves that change observable.
                        space
                            .prevent_extensions(object.0.id)
                            .map_err(|error| self.fail(error, site))?;
                        return Err(self.throw_type_error(
                            "Attempting to store non-configurable property on a typed array at index: 0",
                            site,
                        ));
                    }
                    if method != ObjectMethod::PreventExtensions {
                        self.lock_class_names(object.0.id, method, site)?;
                    }
                    match method {
                        ObjectMethod::Freeze => space.freeze(object.0.id).map(drop),
                        ObjectMethod::Seal => space.seal(object.0.id).map(drop),
                        _ => space.prevent_extensions(object.0.id).map(drop),
                    }
                    .map_err(|error| self.fail(error, site))?;
                }
                Ok(arg(0).clone())
            }
            ObjectMethod::IsFrozen | ObjectMethod::IsSealed | ObjectMethod::IsExtensible => {
                let result = match arg(0) {
                    // Elements are configurable, so a view that has one is neither.
                    R::Object(object)
                        if method != ObjectMethod::IsExtensible && object.typed_has_elements() =>
                    {
                        false
                    }
                    R::Object(object) => {
                        let space = &self.realm.space;
                        if method != ObjectMethod::IsExtensible {
                            self.test_class_name(object.0.id, site)?;
                        }
                        match method {
                            ObjectMethod::IsFrozen => space.is_frozen(object.0.id),
                            ObjectMethod::IsSealed => space.is_sealed(object.0.id),
                            _ => space.is_extensible(object.0.id),
                        }
                        .map_err(|error| self.fail(error, site))?
                    }
                    // Primitives are frozen and sealed, and cannot be extended.
                    _ => method != ObjectMethod::IsExtensible,
                };
                Ok(Word::from_bool(result).into())
            }
            ObjectMethod::HasOwn => {
                let subject = self.subject_or_not_an_object(arg(0), site)?;
                let key = arg(1).key().map_err(|_| self.unsupported(site))?;
                let found = match subject {
                    Subject::Object(object) => match object.typed_own_element(&key) {
                        Some(element) => element,
                        None => self
                            .realm
                            .space
                            .has_own_property(object.0.id, &key)
                            .map_err(|error| self.fail(error, site))?,
                    },
                    Subject::String(text) => {
                        key == PropertyKey::from("length")
                            || key.array_index().is_some_and(|n| (n as usize) < text.len())
                    }
                    Subject::Primitive => false,
                };
                Ok(Word::from_bool(found).into())
            }
            ObjectMethod::Is => Ok(Word::from_bool(try_same_value(arg(0), arg(1))?).into()),
            ObjectMethod::GetPrototypeOf => match self.subject_or_not_an_object(arg(0), site)? {
                Subject::Object(object) => {
                    match self
                        .realm
                        .space
                        .get_prototype_of(object.0.id)
                        .map_err(|error| self.fail(error, site))?
                    {
                        Some(proto) => self.realm.load(proto),
                        None => Ok(Word::NULL.into()),
                    }
                }
                _ => self.realm.load(self.realm.primitive_prototype(arg(0))?),
            },
            ObjectMethod::SetPrototypeOf => self.set_prototype_of(arg(0), arg(1), site),
            ObjectMethod::DefineProperty => super::define_property::define(self, args, site),
            ObjectMethod::DefineProperties => {
                super::define_property::define_properties(self, args, site)
            }
            ObjectMethod::GetOwnPropertyDescriptor => {
                super::define_property::get_own(self, args, site)
            }
            ObjectMethod::GetOwnPropertyDescriptors => {
                super::define_property::get_own_descriptors(self, args, site)
            }
            ObjectMethod::GetOwnPropertyNames => {
                super::define_property::get_own_names(self, args, site)
            }
            ObjectMethod::GetOwnPropertySymbols => {
                super::define_property::get_own_symbols(self, args, site)
            }
        }
    }

    pub(super) fn unsupported(&self, site: Site<'_>) -> Error {
        Error::Unsupported {
            offset: site.offset,
            opcode: "op_call",
        }
    }

    pub(super) fn throw(&self, name: &'static str, message: &str, site: Site<'_>) -> Error {
        match self.realm.exception(name, R::text(message)) {
            Ok(value) => Error::Thrown {
                offset: site.offset,
                value,
            },
            Err(error) => error,
        }
    }

    /// The Function constructor reports the parser's line on the error,
    /// even if stack collection is disabled. The stack itself still points
    /// to the constructor call. Eval uses the caller's position for both.
    pub(crate) fn throw_dynamic_syntax(
        &self,
        message: &str,
        line: Option<usize>,
        file: Option<&str>,
        offset: usize,
    ) -> Error {
        let error = self.throw("SyntaxError", message, Site { offset, text: &[] });
        if let (Some(line), Error::Thrown { value, .. }) = (line, &error)
            && let Err(failure) = self.realm.define_data(
                value,
                R::text("line"),
                Word::from_u32(line as u32).into(),
                crate::interpreter::METHOD_ATTRIBUTES,
                offset,
            )
        {
            return failure;
        }
        if let (Some(file), Error::Thrown { value, .. }) = (file, &error)
            && let Err(failure) = self.realm.define_data(
                value,
                R::text("sourceURL"),
                R::text(file),
                crate::interpreter::METHOD_ATTRIBUTES,
                offset,
            )
        {
            return failure;
        }
        error
    }

    /// Creates a catchable JavaScript exception carrying `name` and `message`.
    pub(crate) fn throw_error(&self, name: &'static str, message: &str, site: Site<'_>) -> Error {
        self.throw(name, message, site)
    }

    /// Creates a catchable `RangeError`.
    pub(crate) fn throw_range_error(&self, message: &str, site: Site<'_>) -> Error {
        self.throw_error("RangeError", message, site)
    }

    /// Creates a catchable `TypeError`.
    pub(crate) fn throw_type_error(&self, message: &str, site: Site<'_>) -> Error {
        self.throw_error("TypeError", message, site)
    }

    pub(crate) fn instance_not_callable(&self, site: Site<'_>) -> Error {
        self.realm.instance_not_callable(site)
    }

    pub(crate) fn instance_hook_not_callable(&self, site: Site<'_>) -> Error {
        self.realm.instance_hook_not_callable(site)
    }

    /// Translates a failure of the object space into the exception or error
    /// the interpreter reports.
    pub(super) fn fail(&self, error: ObjError, site: Site<'_>) -> Error {
        match error {
            ObjError::UninitializedExport => self.throw("ReferenceError", &error.to_string(), site),
            ObjError::TypeError(message) => self.throw("TypeError", message, site),
            ObjError::ReferenceError(message) => self.throw("ReferenceError", message, site),
            ObjError::Array(error) if error.js_name() == "RangeError" => {
                self.throw("RangeError", "Invalid array length", site)
            }
            ObjError::ProxyReceiver
            | ObjError::UnsupportedProxy
            | ObjError::ScriptAccessor { .. }
            | ObjError::NotAnObject
            | ObjError::NotCallable
            | ObjError::ObjectToNumber => self.unsupported(site),
            _ => Error::Heap,
        }
    }

    /// `ToObject` where JavaScriptCore words the failure as "X is not an object",
    /// quoting the call.
    fn subject_or_not_an_object<'v>(
        &self,
        value: &'v R,
        site: Site<'_>,
    ) -> Result<Subject<'v>, Error> {
        self.check_object_receiver(value, site)?;
        Ok(Self::subject(value))
    }

    /// `Object.hasOwn`'s `ToObject(target)` step, before `ToPropertyKey(key)`.
    pub(crate) fn object_has_own_target(&self, value: &R, site: Site<'_>) -> Result<R, Error> {
        self.check_object_receiver(value, site)?;
        Ok(UNDEFINED)
    }

    pub(super) fn check_object_receiver(&self, value: &R, site: Site<'_>) -> Result<(), Error> {
        if is_nullish(value) {
            let text = String::from_utf16_lossy(site.text);
            let message = format!("{value} is not an object (evaluating '{text}')");
            return Err(self.throw("TypeError", &message, site));
        }
        Ok(())
    }

    /// `ToObject` where JavaScriptCore throws a fixed message.
    fn subject_or_requires<'v>(
        &self,
        value: &'v R,
        message: &str,
        site: Site<'_>,
    ) -> Result<Subject<'v>, Error> {
        if is_nullish(value) {
            return Err(self.throw("TypeError", message, site));
        }
        Ok(Self::subject(value))
    }

    fn subject(value: &R) -> Subject<'_> {
        match value {
            R::Object(object) => Subject::Object(object),
            R::String(text) => Subject::String(text),
            R::Scalar(_) | R::BigInt(_) | R::Symbol(_) => Subject::Primitive,
            R::Rope(_) => unreachable!("host arguments are flattened before dispatch"),
            R::RegExp { .. } => unreachable!("regexp metadata is not a script value"),
        }
    }

    /// A new array holding `items`.
    pub(super) fn array(&self, items: Vec<R>) -> Result<R, Error> {
        let length = u32::try_from(items.len()).map_err(|_| Error::Heap)?;
        let array = self.realm.create(Some(length))?;
        let id = array.object()?.0.id;
        for (index, item) in items.into_iter().enumerate() {
            let cell = self.realm.store(item)?;
            let stored = self
                .realm
                .space
                .create_data_property(id, &index_key(index), cell);
            if !matches!(stored, Ok(true)) {
                return Err(Error::Heap);
            }
        }
        Ok(array)
    }

    /// The enumerable own string keys, as strings.
    fn own_enumerable_keys(&self, subject: &Subject<'_>, site: Site<'_>) -> Result<Vec<R>, Error> {
        Ok(match subject {
            Subject::Object(object) => self
                .realm
                .space
                .enumerable_own_keys(object.0.id)
                .map_err(|error| self.fail(error, site))?
                .into_iter()
                .map(|key| key_text(&key))
                .collect(),
            Subject::String(text) => (0..text.len())
                .map(|index| R::text(&index.to_string()))
                .collect(),
            Subject::Primitive => Vec::new(),
        })
    }

    /// The enumerable own string properties as key and value, reading values
    /// through getters. Every cell in the result is rooted by its `R`.
    fn own_enumerable_values(
        &self,
        subject: &Subject<'_>,
        site: Site<'_>,
    ) -> Result<Vec<(R, R)>, Error> {
        match subject {
            Subject::Object(object) => {
                let entries = self
                    .realm
                    .space
                    .enumerable_own_entries(object.0.id)
                    .map_err(|error| self.fail(error, site))?;
                // Nothing allocates between the call and these loads, so the
                // unrooted cells are still live; loading roots them.
                entries
                    .into_iter()
                    .map(|(key, value)| Ok((key_text(&key), self.realm.load(value)?)))
                    .collect()
            }
            Subject::String(text) => Ok(text
                .iter()
                .enumerate()
                .map(|(index, unit)| (R::text(&index.to_string()), R::String(Arc::from([*unit]))))
                .collect()),
            Subject::Primitive => Ok(Vec::new()),
        }
    }

    fn assign(&self, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let target = args.first().unwrap_or(&UNDEFINED);
        let target = self.object_assign_prepare(target, site)?;
        let R::Object(object) = &target else {
            return Err(Error::Property);
        };
        for source in args.iter().skip(1) {
            match source {
                R::Object(source) if source.is_typed_array() => {
                    self.assign_typed_array(&target, source, site)?;
                }
                R::Object(source) => self.assign_own_properties(object, source, site)?,
                R::String(text) => self.assign_string(object, text, site)?,
                R::Rope(_) => {
                    let units = source.try_string_units(crate::interpreter::HOST_STRING_LIMIT)?;
                    self.assign_string(object, &units, site)?;
                }
                R::Scalar(_) | R::BigInt(_) | R::Symbol(_) => {}
                R::RegExp { .. } => return Err(self.unsupported(site)),
            }
        }
        Ok(target)
    }

    fn assign_string(
        &self,
        target: &ObjectRef,
        units: &[u16],
        site: Site<'_>,
    ) -> Result<(), Error> {
        for (index, unit) in units.iter().enumerate() {
            let value = R::String(Arc::from([*unit]));
            self.object_assign_write_key(target, &index_key(index), &value, site)?;
        }
        Ok(())
    }

    /// The ordinary enumerable own properties of a source object, in key order.
    /// A typed array's virtual indices are handled before this by
    /// [`Self::assign_typed_array`].
    fn assign_own_properties(
        &self,
        target: &ObjectRef,
        source: &ObjectRef,
        site: Site<'_>,
    ) -> Result<(), Error> {
        let space = &self.realm.space;
        let keys = space
            .own_keys(source.0.id)
            .map_err(|error| self.fail(error, site))?;
        for key in keys {
            let enumerable = space
                .get_own_property(source.0.id, &key)
                .map_err(|error| self.fail(error, site))?
                .is_some_and(|property| property.enumerable());
            if !enumerable {
                continue;
            }
            let value = space
                .get(source.0.id, &key, source.0.id)
                .map_err(|error| self.fail(error, site))?;
            let value = self.realm.load(value)?;
            self.object_assign_write_key(target, &key, &value, site)?;
        }
        Ok(())
    }

    /// A typed array's own enumerable keys are its virtual indices, followed by
    /// any ordinary own properties the script added.
    fn assign_typed_array(
        &self,
        target: &R,
        source: &ObjectRef,
        site: Site<'_>,
    ) -> Result<(), Error> {
        let length = source.typed_array_length().ok_or(Error::Property)?;
        let R::Object(object) = target else {
            return Err(Error::Property);
        };
        for index in 0..length {
            // A target setter can detach the source or shrink its resizable
            // buffer. Re-read the current length so later indices are skipped
            // rather than read as `undefined`, as the lowered loop does.
            if index >= source.typed_array_length().ok_or(Error::Property)? {
                continue;
            }
            let key = PropertyKey::from(index.to_string());
            let value = source.typed_array_element(index)?;
            self.object_assign_write_key(object, &key, &value, site)?;
        }
        self.assign_own_properties(object, source, site)
    }

    fn set_prototype_of(&self, target: &R, proto: &R, site: Site<'_>) -> Result<R, Error> {
        if is_nullish(target) {
            return Err(self.throw(
                "TypeError",
                "Cannot set prototype of undefined or null",
                site,
            ));
        }
        let proto = match proto {
            R::Object(object) => Some(object.0.id),
            R::Scalar(word) if word.is_null() => None,
            _ => {
                return Err(self.throw(
                    "TypeError",
                    "Prototype value can only be an object or null",
                    site,
                ));
            }
        };
        let R::Object(object) = target else {
            return Ok(target.clone());
        };
        if let Some(message) = self
            .realm
            .change_prototype(object.0.id, proto)
            .map_err(|error| self.fail(error, site))?
        {
            return Err(self.throw("TypeError", message, site));
        }
        Ok(target.clone())
    }
}

fn key_text(key: &PropertyKey) -> R {
    R::String(Arc::from(key.as_string().unwrap_or_default()))
}

/// `SameValue`: like strict equality except that `NaN` equals itself and `+0`
/// differs from `-0`. Bounded for unshared ropes via `HOST_STRING_LIMIT`.
pub(super) fn try_same_value(a: &R, b: &R) -> Result<bool, Error> {
    if a.is_string_like() && b.is_string_like() {
        return a.eq_strings_bounded(b, crate::interpreter::HOST_STRING_LIMIT);
    }
    Ok(match (a, b) {
        (R::Scalar(a), R::Scalar(b)) => match (a.as_number(), b.as_number()) {
            (Some(x), Some(y)) => (x.is_nan() && y.is_nan()) || x.to_bits() == y.to_bits(),
            (None, None) => a == b,
            _ => false,
        },
        (R::BigInt(a), R::BigInt(b)) => a == b,
        (R::Object(a), R::Object(b)) | (R::Symbol(a), R::Symbol(b)) => a == b,
        _ => false,
    })
}

/// Non-fallible `SameValue` wrapper for contexts that cannot propagate
/// `Error::StringLimit`.
pub(super) fn same_value(a: &R, b: &R) -> bool {
    try_same_value(a, b).unwrap_or(false)
}

fn normalize_regex_source(source: Vec<u16>) -> Vec<u16> {
    if source.is_empty() {
        "(?:)".encode_utf16().collect()
    } else {
        source
    }
}
