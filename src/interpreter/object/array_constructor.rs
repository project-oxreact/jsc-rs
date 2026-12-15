// SPDX-License-Identifier: BSD-3-Clause
//! The constructor is a realm root, independent of the global binding and
//! the writable constructor property on Array.prototype.

use super::*;
use crate::property::Descriptor;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ArrayBuiltin {
    ToString,
    Join,
    JoinElement,
    Slice,
    Splice,
    Concat,
    Push,
    Pop,
    Shift,
    Unshift,
    IndexOf,
    LastIndexOf,
    Includes,
    With,
    ToSpliced,
    ToLocaleString,
    At,
    Construct,
    From,
    FromAsync,
    Of,
    Sort,
    ToSorted,
    Reverse,
    ToReversed,
    Fill,
    CopyWithin,
    ForEach,
    Find,
    FindIndex,
    FindLast,
    FindLastIndex,
    Some,
    Every,
    Reduce,
    ReduceRight,
    Map,
    Filter,
    Flat,
    FlatMap,
    FlatInto,
    SortRead,
    SortWrite,
    SortClone,
}

impl Realm {
    pub(super) fn install_array_constructor(
        self: &Rc<Self>,
        global: Value,
        prototype: Value,
        function: Value,
    ) -> Result<Value, ObjError> {
        let constructor = self.space.new_object(Some(function))?;
        self.host_constructors
            .borrow_mut()
            .insert(constructor, HostConstructor::Array);
        let define = |owner, key: &str, value, writable, configurable| {
            self.space.define_own_property(
                owner,
                &key.into(),
                &Descriptor::data(Some(value), Some(writable), Some(false), Some(configurable)),
            )
        };
        for (name, method) in [
            ("from", ArrayBuiltin::From),
            ("fromAsync", ArrayBuiltin::FromAsync),
        ] {
            let value = self.function_value(
                function,
                name,
                1,
                CollectionFunction::BuiltinFrame(BuiltinFrame::Array(method)),
            )?;
            define(constructor, name, value, true, true)?;
        }
        let is_array = self.function_value(function, "isArray", 1, CollectionFunction::IsArray)?;
        define(constructor, "isArray", is_array, true, true)?;
        let of = self.function_value(
            function,
            "of",
            0,
            CollectionFunction::BuiltinFrame(BuiltinFrame::Array(ArrayBuiltin::Of)),
        )?;
        define(constructor, "of", of, true, true)?;
        define(constructor, "length", Value::int32(1), false, true)?;
        define(
            constructor,
            "name",
            self.prototype_string("Array")?,
            false,
            true,
        )?;
        define(constructor, "prototype", prototype, false, false)?;
        define(prototype, "constructor", constructor, true, true)?;
        define(global, "Array", constructor, true, true)?;

        self.install_species(constructor, function)?;
        Ok(constructor)
    }
}

impl Runtime<'_> {
    pub(in crate::interpreter) fn array_construct(
        &self,
        args: &[R],
        offset: usize,
        new_target: Option<&R>,
    ) -> Result<R, Error> {
        // GetPrototypeFromConstructor is observable even when validation of
        // the single numeric length will fail.
        let derived = self.realm.derived_prototype(new_target, |p| p.array)?;
        let result = self.construct_array(args, offset)?;
        self.apply_array_prototype(result, derived.as_ref())
    }

    /// A rest array already has the desired elements for all signatures
    /// except the single numeric length overload.
    pub(crate) fn array_from_rest(
        &self,
        prototype: &R,
        items: &R,
        new_target: &R,
        offset: usize,
    ) -> Result<R, Error> {
        let array = items.object()?;
        let result = if array.array_length()? == 1 {
            let value = array.array_get(0)?;
            if value.as_scalar().is_some_and(Word::is_number) {
                self.construct_array(&[value], offset)?
            } else {
                items.clone()
            }
        } else {
            items.clone()
        };
        // Without an object the default is newTarget's realm's, which a
        // revoked newTarget cannot name.
        let fallback = match (prototype, new_target) {
            (R::Object(_), _) | (_, R::Scalar(_)) => None,
            _ => Some(
                self.realm
                    .root(self.realm.constructor_roots(new_target)?.array)?,
            ),
        };
        self.apply_array_prototype(result, prototype.object().ok().or(fallback.as_ref()))
    }

    fn apply_array_prototype(&self, result: R, derived: Option<&ObjectRef>) -> Result<R, Error> {
        if let Some(prototype) = derived
            && prototype.identity() != self.realm.prototypes()?.array
        {
            let id = result.object()?.identity();
            if !self
                .realm
                .space
                .set_prototype_of(id, Some(prototype.identity()))
                .map_err(|_| Error::Heap)?
            {
                return Err(Error::Heap);
            }
        }
        Ok(result)
    }
}

impl Runtime<'_> {
    /// Only bypass ArraySpeciesCreate when no observable lookup or
    /// conversion is skipped. In particular a subclass may inherit the
    /// standard species getter but it returns the subclass itself.
    pub(crate) fn plain_array_copy(&self, source: &ObjectRef) -> Result<bool, Error> {
        let roots = self.realm.prototypes()?;
        let space = &self.realm.space;
        let own = |object, key| {
            space
                .get_own_property(object, &key)
                .map_err(|_| Error::Heap)
        };
        if space
            .get_prototype_of(source.identity())
            .map_err(|_| Error::Heap)?
            != Some(roots.array)
            || own(source.identity(), "constructor".into())?.is_some()
            || own(roots.array, "constructor".into())?.and_then(|p| p.value().copied())
                != Some(roots.array_constructor)
        {
            return Ok(false);
        }
        let key = self
            .realm
            .well_known_key(WellKnown::Species)
            .map_err(|_| Error::Heap)?;
        let Some(getter) = own(roots.array_constructor, key)?.and_then(|p| p.getter().copied())
        else {
            return Ok(false);
        };
        Ok(matches!(
            self.realm.collection_functions.borrow().get(&getter),
            Some((_, CollectionFunction::Identity))
        ) && source.plain_search(None)?)
    }

    /// Whether a call of `push`, `pop`, `shift` or `unshift` on this array may skip the function
    /// of the property: the property that the call finds is the original function of a realm and
    /// the array is one that the host method handles exactly. Anything else, a replacement, an
    /// alias in another place, a proxy, a frozen array, a subclass with an indexed prototype, is
    /// called as the function value that it is.
    pub(crate) fn array_mutator_uses_function(
        &self,
        array: &ObjectRef,
        builtin: ArrayBuiltin,
    ) -> Result<bool, Error> {
        thread_local! {
            static PUSH_KEY: PropertyKey = PropertyKey::from("push");
            static POP_KEY: PropertyKey = PropertyKey::from("pop");
            static SHIFT_KEY: PropertyKey = PropertyKey::from("shift");
            static UNSHIFT_KEY: PropertyKey = PropertyKey::from("unshift");
        }
        let check = |key: &PropertyKey| -> Result<bool, Error> {
            let space = &self.realm.space;
            if builtin == ArrayBuiltin::Push
                && let Some(roots) = self.realm.prototypes.get()
                && let Some(orig) = roots.array_mutator_original(ArrayBuiltin::Push)
            {
                let headroom = u32::try_from(crate::interpreter::MAX_ARGUMENTS).unwrap_or(u32::MAX);
                if space
                    .is_plain_array_push_fast(
                        array.identity(),
                        key,
                        roots.array,
                        orig,
                        headroom,
                        |cell| self.realm.is_exotic_indexed_cell(cell),
                    )
                    .map_err(|_| Error::Property)?
                {
                    return Ok(false);
                }
            }
            let mut cursor = Some(array.identity());
            while let Some(step) = cursor {
                // A proxy on the chain must see the read.
                if space
                    .proxy_slots(step)
                    .map_err(|_| Error::Property)?
                    .is_some()
                {
                    return Ok(false);
                }
                if let Some(property) = space
                    .get_own_property(step, key)
                    .map_err(|_| Error::Property)?
                {
                    let original = match property.value() {
                        Some(&value) => {
                            let known_original = self
                                .realm
                                .prototypes
                                .get()
                                .and_then(|roots| roots.array_mutator_original(builtin))
                                .is_some_and(|orig| value == orig);
                            known_original
                                || matches!(
                                    self.realm.host_constructors.borrow().get(&value),
                                    Some(HostConstructor::Builtin(BuiltinFrame::Array(found)))
                                        if *found == builtin
                                )
                        }
                        None => false,
                    };
                    let plain = original
                        && match builtin {
                            ArrayBuiltin::Push => array.plain_push_pop(true)?,
                            ArrayBuiltin::Pop => array.plain_push_pop(false)?,
                            ArrayBuiltin::Shift => array.plain_shift_unshift(false)?,
                            _ => array.plain_shift_unshift(true)?,
                        };
                    return Ok(!plain);
                }
                cursor = space.get_prototype_of(step).map_err(|_| Error::Property)?;
            }
            Ok(true)
        };
        match builtin {
            ArrayBuiltin::Push => PUSH_KEY.with(check),
            ArrayBuiltin::Pop => POP_KEY.with(check),
            ArrayBuiltin::Shift => SHIFT_KEY.with(check),
            _ => UNSHIFT_KEY.with(check),
        }
    }

    /// Whether a call of `indexOf`, `lastIndexOf` or `includes` with one argument on this array
    /// may stay a host step: the property that the call finds is the original function of a
    /// realm and the array is an ordinary one, with only data elements and no indexed property on
    /// its prototypes, so that the search can run no script and reads nothing else.
    pub(crate) fn array_search_stays_host(
        &self,
        array: &ObjectRef,
        key: &R,
    ) -> Result<bool, Error> {
        let key = key.key()?;
        let builtin = [
            ("indexOf", ArrayBuiltin::IndexOf),
            ("lastIndexOf", ArrayBuiltin::LastIndexOf),
            ("includes", ArrayBuiltin::Includes),
            ("toLocaleString", ArrayBuiltin::ToLocaleString),
            ("with", ArrayBuiltin::With),
            ("toSpliced", ArrayBuiltin::ToSpliced),
            ("flat", ArrayBuiltin::Flat),
            ("flatMap", ArrayBuiltin::FlatMap),
        ]
        .into_iter()
        .find(|(name, _)| key == PropertyKey::from(*name))
        .map(|(_, builtin)| builtin);
        let Some(builtin) = builtin else {
            return Ok(false);
        };
        let space = &self.realm.space;
        let mut cursor = Some(array.identity());
        while let Some(step) = cursor {
            // A proxy on the chain must see the read.
            if space
                .proxy_slots(step)
                .map_err(|_| Error::Property)?
                .is_some()
            {
                return Ok(false);
            }
            if let Some(property) = space
                .get_own_property(step, &key)
                .map_err(|_| Error::Property)?
            {
                // `with`, `toSpliced`, `flat` and `flatMap` fall back to the function itself, so
                // it must be the one of this realm; the searches run the same code anywhere.
                let this_realm = self.realm.prototypes()?.array_original(builtin);
                let original = match property.value() {
                    Some(value) => match this_realm {
                        Some(function) => *value == function,
                        None => matches!(
                            self.realm.load(*value)?,
                            R::Object(function) if matches!(
                                function.host_constructor(),
                                Some(HostConstructor::Builtin(BuiltinFrame::Array(found)))
                                    if found == builtin
                            )
                        ),
                    },
                    None => false,
                };
                // A `flatMap` that runs inline also has the species of a plain array.
                let species = builtin != ArrayBuiltin::FlatMap || self.plain_array_copy(array)?;
                return Ok(original && species && array.plain_search_array()?);
            }
            cursor = space.get_prototype_of(step).map_err(|_| Error::Property)?;
        }
        Ok(false)
    }

    pub(crate) fn array_species_is_default(
        &self,
        species: &R,
        site: Site<'_>,
    ) -> Result<bool, Error> {
        // The `Array` of this realm is the default. The `Array` of another realm, named as the
        // species, is a constructor like any other and makes its own arrays.
        if let R::Object(o) = species
            && o.is_array_constructor()
        {
            return Ok(o.identity() == self.realm.prototypes()?.array_constructor);
        }
        if matches!(species, R::Object(o) if o.is_constructor()) {
            return Ok(false);
        }
        Err(self.throw_type_error("Species construction did not get a valid constructor", site))
    }

    /// Whether `constructor`, read from the receiver, is the `Array` of another realm, which
    /// `ArraySpeciesCreate` replaces with `undefined`: the array is then made in this realm.
    pub(crate) fn is_foreign_array_constructor(&self, constructor: &R) -> Result<bool, Error> {
        Ok(matches!(constructor, R::Object(o)
            if o.is_array_constructor()
                && o.identity() != self.realm.prototypes()?.array_constructor))
    }

    pub(crate) fn array_factory_constructor(&self, receiver: &R) -> Result<bool, Error> {
        let R::Object(o) = receiver else {
            return Ok(false);
        };
        // A foreign Array must allocate in the constructor's realm. Keep
        // this factory check independent of the species fast paths.
        if o.is_array_constructor() {
            return Ok(o.identity() != self.realm.prototypes()?.array_constructor);
        }
        Ok(self.custom_array_constructor(receiver)?
            || matches!(
                o.collection_function(),
                Some((_, CollectionFunction::Symbol(SymbolMethod::Create)))
            )
            || matches!(o.host_constructor(), Some(HostConstructor::Wasm(f)) if f.is_constructor())
            || matches!(
                o.host_constructor(),
                Some(
                    HostConstructor::Iterator
                        | HostConstructor::WeakReference(_)
                        | HostConstructor::Disposable(_)
                        | HostConstructor::ArrayBuffer
                        | HostConstructor::SharedArrayBuffer
                        | HostConstructor::DataView
                        | HostConstructor::TypedArray(_)
                        | HostConstructor::BigInt
                        | HostConstructor::Function
                        | HostConstructor::GeneratorFunction
                        | HostConstructor::AsyncFunction
                        | HostConstructor::AsyncGeneratorFunction
                        | HostConstructor::Proxy
                )
            ))
    }

    pub(crate) fn custom_array_constructor(&self, receiver: &R) -> Result<bool, Error> {
        if let R::Object(o) = receiver {
            if o.bound_constructor()
                || o.callback_info().is_some_and(|info| info.constructible)
                || o.is_promise_constructor()
                || o.is_boxing_constructor()
                || matches!(
                    o.host_constructor(),
                    Some(
                        HostConstructor::Error(_)
                            | HostConstructor::Date
                            | HostConstructor::Object
                            | HostConstructor::RegExp
                            | HostConstructor::Collection(_)
                    )
                )
            {
                return Ok(true);
            }
            return Ok(o.proxy_callable(true));
        }
        Ok(false)
    }
}
