// SPDX-License-Identifier: BSD-3-Clause
//! Data and accessor property definitions and inspection of own descriptors.
//!
//! Descriptor conversion follows `ToPropertyDescriptor`: fields are read with
//! ordinary `HasProperty`/`Get` so inherited descriptor fields and getters are
//! observable, and writable/enumerable/configurable use `ToBoolean`. For
//! `Object.defineProperty` and `Reflect.defineProperty` the reads are lowered to
//! bytecode so a script getter resumes in its own VM frame; `to_descriptor`
//! remains the host conversion path for the descriptor-batch builtins. The
//! actual definition and array length rules live in `ObjectSpace` and
//! `crate::array`.
//!
//! A script getter or setter keeps its function identity in the accessor
//! property. The object model cannot see the interpreter's callback table, so
//! validated script callbacks are installed through
//! `ObjectSpace::define_own_property_validated`; reading or writing the property
//! then hands the callback back to the interpreter for a normal VM frame. Own
//! descriptor reads include a typed array's virtual indices as ordinary
//! writable, enumerable and configurable data properties.

use super::wasm::gc_object;
use super::{Runtime, Site};
use crate::array::Error as ArrayError;
use crate::interpreter::{Error, HOST_STRING_LIMIT, RuntimeValue as R, Word};
use crate::objects::{ObjError, Value};
use crate::property::{
    Descriptor, DescriptorError, DescriptorFields, Property, PropertyKey, TriState,
    to_property_descriptor,
};
use std::sync::Arc;

const UNDEFINED: R = R::Scalar(Word::UNDEFINED);

fn argument(args: &[R], index: usize) -> &R {
    args.get(index).unwrap_or(&UNDEFINED)
}

fn key(value: &R, site: Site<'_>) -> Result<PropertyKey, Error> {
    value.key().map_err(|_| Error::Unsupported {
        offset: site.offset,
        opcode: "op_call",
    })
}

pub(super) fn fail(runtime: &Runtime<'_>, error: ObjError, site: Site<'_>) -> Error {
    match error {
        ObjError::UninitializedExport(_) => runtime.fail(error, site),
        ObjError::Define(error) => runtime.throw_type_error(error.message(), site),
        ObjError::Descriptor(error) => runtime.throw_type_error(error.message(), site),
        ObjError::TypeError(message) => runtime.throw_type_error(message, site),
        ObjError::ReferenceError(message) => runtime.throw_error("ReferenceError", message, site),
        ObjError::Array(ArrayError::InvalidLength) => {
            runtime.throw_range_error("Invalid array length", site)
        }
        ObjError::Array(error) => runtime.throw_error(error.js_name(), &error.to_string(), site),
        ObjError::ScriptAccessor { .. }
        | ObjError::NotAnObject
        | ObjError::NotCallable
        | ObjError::ObjectToNumber => Error::Unsupported {
            offset: site.offset,
            opcode: "op_call",
        },
        ObjError::StackOverflow => Error::StackOverflow,
        _ => Error::Heap,
    }
}

fn descriptor_error(runtime: &Runtime<'_>, error: DescriptorError, site: Site<'_>) -> Error {
    runtime.throw_type_error(error.message(), site)
}

pub(super) fn to_descriptor(
    runtime: &Runtime<'_>,
    value: &R,
    site: Site<'_>,
) -> Result<Descriptor<Value>, Error> {
    let R::Object(object) = value else {
        return Err(descriptor_error(
            runtime,
            DescriptorError::NotAnObject,
            site,
        ));
    };
    let realm = runtime.realm();
    let space = &realm.space;

    let field = |name: &str| -> Result<Option<Value>, Error> {
        let key = PropertyKey::from(name);
        if !space
            .has_property(object.0.id, &key)
            .map_err(|error| fail(runtime, error, site))?
        {
            return Ok(None);
        }
        space
            .get(object.0.id, &key, object.0.id)
            .map(Some)
            .map_err(|error| fail(runtime, error, site))
    };

    let boolean = |name: &str| -> Result<TriState, Error> {
        match field(name)? {
            Some(value) => {
                let value = realm.load(value).map_err(|_| Error::Heap)?;
                Ok(Some(value.truthy()))
            }
            None => Ok(None),
        }
    };

    let enumerable = boolean("enumerable")?;
    let configurable = boolean("configurable")?;
    let value = field("value")?;
    let writable = boolean("writable")?;
    let get = field("get")?;
    let set = field("set")?;

    to_property_descriptor(
        Some(DescriptorFields {
            value,
            writable,
            enumerable,
            configurable,
            get,
            set,
        }),
        |value| *value == Value::UNDEFINED,
        |value| realm.load(*value).is_ok_and(|v| descriptor_callable(&v)),
    )
    .map_err(|error| descriptor_error(runtime, error, site))
}

fn descriptor_callable(value: &R) -> bool {
    // The accessor dispatcher also accepts bound functions and callable
    // proxies. Checking the script callback table alone rejects both.
    matches!(value, R::Object(f) if f.is_callable().unwrap_or(false))
}

/// Build a descriptor from the interleaved field values and presence flags
/// emitted by `ToPropertyDescriptor`, in the order enumerable, configurable,
/// value, writable, get, set.
fn descriptor_from_args(
    runtime: &Runtime<'_>,
    args: &[R],
    site: Site<'_>,
) -> Result<Descriptor<Value>, Error> {
    let present = |value_index: usize| -> bool { args.get(value_index + 1).is_some_and(R::truthy) };
    let boolean = |value_index: usize| -> TriState {
        present(value_index).then(|| args[value_index].truthy())
    };
    runtime.realm().collect()?;
    let stored = |value_index: usize| -> Result<Option<Value>, Error> {
        if !present(value_index) {
            return Ok(None);
        }
        runtime
            .realm()
            .store_with(args[value_index].clone(), false)
            .map(Some)
    };
    let enumerable = boolean(0);
    let configurable = boolean(2);
    let value = stored(4)?;
    let writable = boolean(6);
    let get = stored(8)?;
    let set = stored(10)?;
    let realm = runtime.realm();
    to_property_descriptor(
        Some(DescriptorFields {
            value,
            writable,
            enumerable,
            configurable,
            get,
            set,
        }),
        |value| *value == Value::UNDEFINED,
        |value| realm.load(*value).is_ok_and(|v| descriptor_callable(&v)),
    )
    .map_err(|error| descriptor_error(runtime, error, site))
}

impl Runtime<'_> {
    /// Only use the synchronous descriptor converter when every observable
    /// field is ordinary data. Inherited fields, proxies and typed stores
    /// stay on the resumable path. A decline has no side effects.
    pub(crate) fn define_data_fields(
        &self,
        args: &[R],
        reflect: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let [R::Object(target), _, R::Object(desc)] = args else {
            return Ok(UNDEFINED);
        };
        if args[0].is_array() && key(&args[1], site)? == PropertyKey::from("length") {
            return Ok(UNDEFINED);
        }
        if !target.ordinary_for_proxy() || !desc.ordinary_for_proxy() {
            return Ok(UNDEFINED);
        }
        let realm = self.realm();
        let space = &realm.space;
        // Defining on a deferred namespace evaluates its module first, which
        // the frame does before `DefinePropertyFinish`.
        if space
            .is_module_namespace(target.identity())
            .map_err(|e| fail(self, e, site))?
        {
            return Ok(UNDEFINED);
        }
        let parent = space
            .get_prototype_of(desc.0.id)
            .map_err(|e| fail(self, e, site))?;
        if let Some(id) = parent
            && realm.prototypes.get().is_none_or(|p| p.object != id)
        {
            return Ok(UNDEFINED);
        }
        for name in [
            "enumerable",
            "configurable",
            "value",
            "writable",
            "get",
            "set",
        ] {
            let key = PropertyKey::from(name);
            match space
                .get_own_property(desc.0.id, &key)
                .map_err(|e| fail(self, e, site))?
            {
                Some(Property::Data { .. }) => (),
                None if !space
                    .has_property(desc.0.id, &key)
                    .map_err(|e| fail(self, e, site))? => {}
                _ => return Ok(UNDEFINED),
            }
        }
        if reflect {
            define_reflect(self, args, site)
        } else {
            define(self, args, site)
        }
    }

    /// Validate the target before the property key or descriptor is touched.
    pub(crate) fn define_property_target(
        &self,
        target: &R,
        descriptor: &R,
        reflect: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        // Expandos such as constructor and @@iterator are ordinary
        // descriptors. Canonical numeric keys need the exotic index path.
        let typed = |value: &R| matches!(value,R::Object(o) if o.is_typed());
        // A DataView's prototype accessors are ordinary own properties of the
        // instance when script defines them, so the target check only refuses
        // other typed objects' exotic paths. Typed array index rules are
        // applied by `define_one` after descriptor conversion.
        // A buffer whose members are prototype accessors takes ordinary
        // properties. Without those prototypes its cell answers for them.
        let bare_buffers = self.realm().prototypes()?.buffers.is_none();
        let target_refused = bare_buffers
            && matches!(target,R::Object(o)
                if o.is_typed() && !o.is_typed_array() && !o.is_data_view() && !o.is_shared_buffer());
        if !reflect && (typed(descriptor) || target_refused) {
            return Err(self.unsupported(site));
        }
        if matches!(target, R::Object(_)) {
            return Ok(target.clone());
        }
        let message = if reflect {
            "Reflect.defineProperty requires the first argument be an object"
        } else {
            "Properties can only be defined on Objects."
        };
        Err(self.throw_type_error(message, site))
    }

    /// `ToPropertyDescriptor`'s initial `Type(Desc) is Object` check.
    pub(crate) fn descriptor_prepare(&self, value: &R, site: Site<'_>) -> Result<R, Error> {
        match value {
            R::Object(_) => Ok(value.clone()),
            _ => Err(descriptor_error(self, DescriptorError::NotAnObject, site)),
        }
    }

    /// `HasProperty(Desc, field)` for one `ToPropertyDescriptor` field.
    pub(crate) fn descriptor_has_field(
        &self,
        descriptor: &R,
        name: &R,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let R::Object(object) = descriptor else {
            return Err(descriptor_error(self, DescriptorError::NotAnObject, site));
        };
        let key = name.key().map_err(|_| self.unsupported(site))?;
        if object.is_proxy() {
            return object.proxy_query(key, false, false, true);
        }
        if let Some(proxy) = object.has_proxy(&key)? {
            return proxy.proxy_query(key, false, false, true);
        }
        let found = self
            .realm()
            .space
            .has_property(object.0.id, &key)
            .map_err(|error| fail(self, error, site))?;
        Ok(Word::from_bool(found).into())
    }

    /// Validate the `get` field immediately after reading it, before `set` is
    /// read, matching `ToPropertyDescriptor`'s observable order.
    pub(crate) fn descriptor_check_getter(&self, value: &R, site: Site<'_>) -> Result<R, Error> {
        if value.as_scalar().is_some_and(Word::is_undefined) || descriptor_callable(value) {
            Ok(value.clone())
        } else {
            Err(self.throw_type_error(DescriptorError::GetterNotCallable.message(), site))
        }
    }

    /// Validate the `set` field immediately after reading it.
    pub(crate) fn descriptor_check_setter(&self, value: &R, site: Site<'_>) -> Result<R, Error> {
        if value.as_scalar().is_some_and(Word::is_undefined) || descriptor_callable(value) {
            Ok(value.clone())
        } else {
            Err(self.throw_type_error(DescriptorError::SetterNotCallable.message(), site))
        }
    }

    /// Validate the completed field record and perform the definition. Presence
    /// flags are interleaved with values after `target` and `key`.
    pub(crate) fn define_property_finish(
        &self,
        args: &[R],
        reflect: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let target = argument(args, 0);
        let R::Object(object) = target else {
            return Err(Error::Property);
        };
        let property = key(argument(args, 1), site)?;
        let fields = args.get(2..).unwrap_or_default();
        let descriptor = descriptor_from_args(self, fields, site)?;
        // Nothing else holds the descriptor's cells, and reaching a proxy's
        // target allocates.
        let root = |cell: Option<&Value>| match cell {
            Some(&cell @ Value::Cell(_)) => self.realm().root(cell).map(Some),
            _ => Ok(None),
        };
        let _roots = (
            root(descriptor.value())?,
            root(descriptor.getter())?,
            root(descriptor.setter())?,
        );
        let forwarded;
        let destination = if object.is_proxy() {
            forwarded = object.proxy_definition_target(property.clone(), &descriptor, reflect)?;
            &forwarded
        } else {
            object
        };
        let success = define_one(
            self,
            destination.0.id,
            &property,
            &descriptor,
            site,
            reflect,
        )?;
        Ok(if reflect {
            Word::from_bool(success).into()
        } else {
            target.clone()
        })
    }

    /// Whether the definition that `define_property_finish` would make stores an object value
    /// into a typed array element, which script has to convert first.
    pub(crate) fn typed_define_check(&self, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let R::Object(object) = argument(args, 0) else {
            return Ok(Word::from_bool(false).into());
        };
        if !object.is_typed_array() {
            return Ok(Word::from_bool(false).into());
        }
        let property = key(argument(args, 1), site)?;
        let descriptor = descriptor_from_args(self, args.get(2..).unwrap_or_default(), site)?;
        let found = self
            .realm()
            .typed_define_converts(object.0.id, &property, &descriptor)?;
        Ok(Word::from_bool(found).into())
    }

    /// `typed_define_check` for a key and the descriptor record `Object.defineProperties` made.
    pub(crate) fn typed_define_record_check(&self, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let (R::Object(object), R::Object(record)) = (argument(args, 0), argument(args, 2)) else {
            return Ok(Word::from_bool(false).into());
        };
        if !object.is_typed_array() {
            return Ok(Word::from_bool(false).into());
        }
        let property = key(argument(args, 1), site)?;
        let descriptor = descriptor_from_record(&self.realm().space, record.0.id)?;
        let found = self
            .realm()
            .typed_define_converts(object.0.id, &property, &descriptor)?;
        Ok(Word::from_bool(found).into())
    }

    /// Store the value that script converted for a typed array element definition, ignoring an
    /// index the conversion made invalid.
    pub(crate) fn typed_define_store(&self, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let R::Object(object) = argument(args, 0) else {
            return Err(Error::Property);
        };
        let property = key(argument(args, 1), site)?;
        if let Some(index) = property
            .as_string()
            .and_then(super::typed::canonical_numeric)
            .filter(|number| *number == number.trunc() && *number >= 0.0)
        {
            self.realm()
                .typed_store_element(object.0.id, index as u64, argument(args, 2))?;
        }
        Ok(Word::UNDEFINED.into())
    }

    /// Validate the target and property-list argument before any key is read.
    pub(crate) fn define_properties_target(
        &self,
        target: &R,
        properties: &R,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let bare_buffers = self.realm().prototypes()?.buffers.is_none();
        if matches!(properties, R::Object(object) if object.is_typed())
            || bare_buffers
                && matches!(target, R::Object(object) if object.is_typed() && !object.is_typed_array())
        {
            return Err(self.unsupported(site));
        }
        if matches!(target, R::Object(_)) {
            return Ok(target.clone());
        }
        Err(self.throw_type_error("Properties can only be defined on Objects.", site))
    }

    /// Validate `Object.create`'s prototype and make the fresh object before
    /// the property list is converted, matching the observable order.
    pub(crate) fn object_create_target(
        &self,
        proto: &R,
        properties: &R,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let proxy = |value: &R| matches!(value, R::Object(object) if object.is_proxy());
        if proxy(properties) {
            return Err(super::proxy::unsupported());
        }
        // A typed array is a valid prototype: the object space answers for its elements.
        if matches!(properties, R::Object(object) if object.is_typed()) {
            return Err(self.unsupported(site));
        }
        let proto = match proto {
            R::Object(object) => Some(object.0.id),
            R::Scalar(word) if word.is_null() => None,
            _ => {
                return Err(
                    self.throw_type_error("Object prototype may only be an Object or null.", site)
                );
            }
        };
        let realm = self.realm();
        realm.collect()?;
        let id = realm.space.new_object(proto).map_err(|_| Error::Heap)?;
        realm.load(id)
    }

    /// Build the key-list plan for `Object.defineProperties`. An ordinary data
    /// property list uses the fast shape: the enumerable own string and symbol
    /// keys are fixed at snapshot time. Objects with indexed storage, own
    /// accessors or an own `__proto__` use the slower shape: all own keys are
    /// listed and each is rechecked when its turn arrives. The flag selects
    /// which rule [`Runtime::define_properties_key_allowed`] applies.
    pub(crate) fn define_properties_plan(
        &self,
        properties: &R,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let realm = self.realm();
        let space = &realm.space;
        let (keys, recheck) = match properties {
            R::Object(object) => {
                let all = realm.script_keys(
                    space
                        .own_keys(object.0.id)
                        .map_err(|error| fail(self, error, site))?,
                );
                let mut enumerable = Vec::new();
                let mut accessor = false;
                let mut proto = false;
                for key in &all {
                    if *key == PropertyKey::from("__proto__") {
                        proto = true;
                    }
                    let property = space
                        .get_own_property(object.0.id, key)
                        .map_err(|error| fail(self, error, site))?;
                    if property.as_ref().is_some_and(Property::is_accessor) {
                        accessor = true;
                    }
                    if property.is_some_and(|property| property.enumerable()) {
                        enumerable.push(key.clone());
                    }
                }
                let fast = !object.is_array().map_err(|_| Error::Heap)? && !accessor && !proto;
                (if fast { enumerable } else { all }, !fast)
            }
            R::String(_) | R::Rope(_) => {
                if properties.string_len().unwrap_or(0) != 0 {
                    return Err(descriptor_error(self, DescriptorError::NotAnObject, site));
                }
                (Vec::new(), true)
            }
            R::Scalar(word) if word.is_undefined_or_null() => {
                return Err(self.throw_type_error(&not_object_message(properties, site), site));
            }
            R::Scalar(_) | R::BigInt(_) | R::Symbol(_) => (Vec::new(), true),
            R::RegExp { .. } => {
                return Err(Error::Unsupported {
                    offset: site.offset,
                    opcode: "op_call",
                });
            }
        };
        let keys = array_of_keys(self, &keys, site)?;
        self.array(vec![keys, Word::from_bool(recheck).into()])
    }

    /// Whether the key is still an enumerable own property when its turn
    /// arrives. Fast property-list shapes keep the snapshot decision; indexed,
    /// accessor or `__proto__` shapes recheck.
    pub(crate) fn define_properties_key_allowed(
        &self,
        properties: &R,
        key: &R,
        recheck: &R,
        site: Site<'_>,
    ) -> Result<R, Error> {
        if !recheck.truthy() {
            return Ok(Word::TRUE.into());
        }
        let R::Object(object) = properties else {
            return Ok(Word::FALSE.into());
        };
        let key_value = key.clone();
        let key = key.key().map_err(|_| self.unsupported(site))?;
        if object.is_proxy() {
            return object.proxy_enumerable(&[properties.clone(), key_value], site);
        }
        let enumerable = self
            .realm()
            .space
            .get_own_property(object.0.id, &key)
            .map_err(|error| fail(self, error, site))?
            .is_some_and(|property| property.enumerable());
        Ok(Word::from_bool(enumerable).into())
    }

    /// Convert one descriptor object and return an internal record array. The
    /// record is only read by [`Runtime::define_properties_commit`], after the
    /// whole first pass has succeeded.
    pub(crate) fn descriptor_record(&self, args: &[R], site: Site<'_>) -> Result<R, Error> {
        // Allocate and root the record before materializing any string or
        // BigInt cells. A collection in create() would otherwise reclaim those
        // temporary values before their first edge is installed below.
        let realm = self.realm();
        let space = &realm.space;
        let result = realm.create(Some(13))?;
        let descriptor = descriptor_from_args(self, args, site)?;
        let kind = if descriptor.is_accessor() {
            2
        } else if descriptor.is_data() {
            1
        } else {
            0
        };
        let R::Object(object) = &result else {
            unreachable!("array creation yields an object");
        };
        let boolean = |value: bool| Value::Scalar(Word::from_bool(value));
        let optional = |value: Option<bool>| value.map_or(Value::UNDEFINED, boolean);
        let record = [
            Value::Scalar(Word::from_u32(kind)),
            boolean(descriptor.value().is_some()),
            descriptor.value().cloned().unwrap_or(Value::UNDEFINED),
            boolean(descriptor.writable_state().is_some()),
            optional(descriptor.writable_state()),
            boolean(descriptor.enumerable_state().is_some()),
            optional(descriptor.enumerable_state()),
            boolean(descriptor.configurable_state().is_some()),
            optional(descriptor.configurable_state()),
            boolean(descriptor.getter().is_some()),
            descriptor.getter().cloned().unwrap_or(Value::UNDEFINED),
            boolean(descriptor.setter().is_some()),
            descriptor.setter().cloned().unwrap_or(Value::UNDEFINED),
        ];
        for (index, value) in record.into_iter().enumerate() {
            space
                .create_data_property(object.0.id, &PropertyKey::from(index.to_string()), value)
                .map_err(|error| fail(self, error, site))?;
        }
        Ok(result)
    }

    /// Define every converted descriptor in key order. The first pass has
    /// already validated all descriptors, so a failure here leaves the
    /// definitions made before it in place.
    pub(crate) fn define_properties_commit(
        &self,
        target: &R,
        keys: &R,
        records: &R,
        site: Site<'_>,
    ) -> Result<(), Error> {
        let R::Object(target) = target else {
            return Err(Error::Property);
        };
        let (R::Object(keys), R::Object(records)) = (keys, records) else {
            return Err(Error::Property);
        };
        let realm = self.realm();
        let space = &realm.space;
        let count = space
            .array_length(keys.0.id)
            .map_err(|_| Error::Heap)?
            .ok_or(Error::Heap)?;
        for index in 0..count {
            let index_key = PropertyKey::from(index.to_string());
            let Some(record) = space
                .get_own_property(records.0.id, &index_key)
                .map_err(|_| Error::Heap)?
                .and_then(|property| property.value().copied())
            else {
                continue;
            };
            let descriptor = descriptor_from_record(space, record)?;
            let property_value = space
                .get_own_property(keys.0.id, &index_key)
                .map_err(|_| Error::Heap)?
                .and_then(|property| property.value().copied())
                .ok_or(Error::Heap)?;
            let property = key(&realm.load(property_value)?, site)?;
            define_one(self, target.0.id, &property, &descriptor, site, false)?;
        }
        Ok(())
    }

    /// Define one recorded property during the deferred pass. A proxy target
    /// uses the same forwarding and trap path as `Object.defineProperty`.
    pub(crate) fn define_properties_commit_at(
        &self,
        target: &R,
        property: &R,
        record: &R,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let R::Object(object) = target else {
            return Err(Error::Property);
        };
        let property = key(property, site)?;
        let R::Object(record) = record else {
            return Err(Error::Heap);
        };
        let realm = self.realm();
        let descriptor = descriptor_from_record(&realm.space, record.0.id)?;
        let forwarded;
        let destination = if object.is_proxy() {
            forwarded = object.proxy_definition_target(property.clone(), &descriptor, false)?;
            &forwarded
        } else {
            object
        };
        define_one(self, destination.0.id, &property, &descriptor, site, false)?;
        Ok(Word::UNDEFINED.into())
    }
}

fn descriptor_from_record(
    space: &crate::objects::ObjectSpace,
    record: Value,
) -> Result<Descriptor<Value>, Error> {
    let slot = |index: usize| -> Result<Value, Error> {
        space
            .get_own_property(record, &PropertyKey::from(index.to_string()))
            .map_err(|_| Error::Heap)?
            .and_then(|property| property.value().copied())
            .ok_or(Error::Heap)
    };
    let flag = |index: usize| -> Result<bool, Error> {
        slot(index)?
            .bits()
            .and_then(Word::as_bool)
            .ok_or(Error::Heap)
    };
    let kind = slot(0)?.bits().and_then(Word::as_u32).ok_or(Error::Heap)?;
    let value = flag(1)?.then(|| slot(2)).transpose()?;
    let writable = flag(3)?.then(|| flag(4)).transpose()?;
    let enumerable = flag(5)?.then(|| flag(6)).transpose()?;
    let configurable = flag(7)?.then(|| flag(8)).transpose()?;
    let get = flag(9)?.then(|| slot(10)).transpose()?;
    let set = flag(11)?.then(|| slot(12)).transpose()?;
    Ok(match kind {
        0 => Descriptor::generic(enumerable, configurable),
        1 => Descriptor::data(value, writable, enumerable, configurable),
        2 => Descriptor::accessor(get, set, enumerable, configurable),
        _ => return Err(Error::Heap),
    })
}

fn descriptor_object(
    runtime: &Runtime<'_>,
    value: R,
    writable: bool,
    enumerable: bool,
    configurable: bool,
    site: Site<'_>,
) -> Result<R, Error> {
    let fields = [
        ("value", value),
        ("writable", Word::from_bool(writable).into()),
    ];
    descriptor_fields(runtime, fields, enumerable, configurable, site)
}

fn descriptor_fields(
    runtime: &Runtime<'_>,
    fields: [(&str, R); 2],
    enumerable: bool,
    configurable: bool,
    site: Site<'_>,
) -> Result<R, Error> {
    let realm = runtime.realm();
    let result = realm.create(None)?;
    let object = result.object()?;
    for (name, value) in fields.into_iter().chain([
        ("enumerable", Word::from_bool(enumerable).into()),
        ("configurable", Word::from_bool(configurable).into()),
    ]) {
        let value = realm.store(value)?;
        let key = PropertyKey::from(name);
        realm
            .space
            .create_data_property(object.0.id, &key, value)
            .map_err(|error| fail(runtime, error, site))?;
    }
    Ok(result)
}

fn string_descriptor(
    runtime: &Runtime<'_>,
    units: &[u16],
    key: &PropertyKey,
    site: Site<'_>,
) -> Result<R, Error> {
    if *key == PropertyKey::from("length") {
        return descriptor_object(
            runtime,
            R::Scalar(Word::from_u32(units.len() as u32)),
            false,
            false,
            false,
            site,
        );
    }
    let Some(index) = key.array_index() else {
        return Ok(UNDEFINED);
    };
    let Some(&unit) = units.get(index as usize) else {
        return Ok(UNDEFINED);
    };
    descriptor_object(
        runtime,
        R::String(Arc::from([unit])),
        false,
        true,
        false,
        site,
    )
}

/// A string that equals the value of a read-only property is that value.
/// Strings are cells and `SameValue` compares cells, so without this a
/// redefinition with an equal string would be rejected as a change.
fn same_text_as_current(
    runtime: &Runtime<'_>,
    target: Value,
    property: &PropertyKey,
    descriptor: &Descriptor<Value>,
) -> Descriptor<Value> {
    let realm = runtime.realm();
    let Descriptor::Data {
        value: Some(new),
        writable,
        enumerable,
        configurable,
    } = descriptor
    else {
        return descriptor.clone();
    };
    let Ok(Some(Property::Data {
        value: old,
        writable: false,
        ..
    })) = realm.space.get_own_property(target, property)
    else {
        return descriptor.clone();
    };
    let units = |cell: Value| {
        let text = realm.load(cell).ok()?;
        let units = text
            .try_string_units(crate::interpreter::HOST_STRING_LIMIT)
            .ok()?;
        text.is_string_like().then(|| units.into_owned())
    };
    if old != *new && units(old).is_some() && units(old) == units(*new) {
        return Descriptor::Data {
            value: Some(old),
            writable: *writable,
            enumerable: *enumerable,
            configurable: *configurable,
        };
    }
    descriptor.clone()
}

/// The definition to apply where a class describes the name as `current`,
/// read-only, not enumerable and configurable; `None` if it changes nothing.
/// The object may hold a script's accessor there, which a definition that
/// gives no accessor replaces with that value.
fn class_definition(
    runtime: &Runtime<'_>,
    current: &R,
    descriptor: &Descriptor<Value>,
) -> Result<Option<Descriptor<Value>>, Error> {
    let realm = runtime.realm();
    let value = || realm.store(current.clone()).map(Some);
    Ok(match *descriptor {
        Descriptor::Generic {
            enumerable: None,
            configurable: None,
        } => None,
        Descriptor::Accessor { .. } => Some(descriptor.clone()),
        Descriptor::Data {
            value: Some(requested),
            writable,
            enumerable,
            configurable,
        } if writable != Some(true)
            && enumerable != Some(true)
            && configurable != Some(false)
            && realm.load(requested)? == *current =>
        {
            None
        }
        Descriptor::Data {
            value: requested,
            writable,
            enumerable,
            configurable,
        } => Some(Descriptor::Data {
            value: match requested {
                Some(requested) => Some(requested),
                None => value()?,
            },
            writable,
            enumerable,
            configurable,
        }),
        Descriptor::Generic {
            enumerable,
            configurable,
        } => Some(Descriptor::Data {
            value: value()?,
            writable: Some(false),
            enumerable,
            configurable,
        }),
    })
}

pub(super) fn define_one(
    runtime: &Runtime<'_>,
    target: Value,
    property: &PropertyKey,
    descriptor: &Descriptor<Value>,
    site: Site<'_>,
    reflect: bool,
) -> Result<bool, Error> {
    if !reflect && runtime.realm().wasm.is_gc_object(target) {
        return Err(runtime.throw_type_error(gc_object::DEFINE, site));
    }
    let space = &runtime.realm().space;
    // A class whose name a script has given a getter measures a definition
    // against what the getter answers.
    let current = runtime.realm().class_current(target, property)?;
    let answered;
    let descriptor = match &current {
        None => descriptor,
        Some(current) => match class_definition(runtime, current, descriptor)? {
            Some(changed) => {
                answered = changed;
                &answered
            }
            None => return Ok(true),
        },
    };
    let mut severed = None;
    if runtime.realm().arguments.borrow().contains_key(&target) {
        let object = runtime.realm().root(target)?;
        severed = object
            .argument_severed_by(property, descriptor)?
            .map(|(index, value)| (object, index, value));
    }
    // A canonical numeric key of a typed array names an element, not a property of the object.
    if let Some(outcome) = runtime.realm().typed_define(target, property, descriptor)? {
        return match outcome {
            Ok(()) => Ok(true),
            Err(_) if reflect => Ok(false),
            Err(message) => Err(runtime.throw_type_error(&message, site)),
        };
    }
    // Equal string and BigInt primitives may have different heap handles.
    // Preserve the existing handle for a SameValue namespace redefinition.
    let normalized;
    let descriptor = if let Some(&requested @ Value::Cell(_)) = descriptor.value()
        && space
            .is_module_namespace(target)
            .map_err(|e| fail(runtime, e, site))?
        && let Some(Property::Data { value, .. }) = space
            .get_own_property(target, property)
            .map_err(|e| fail(runtime, e, site))?
        && runtime.realm().load(requested)? == runtime.realm().load(value)?
    {
        normalized = Descriptor::data(
            Some(value),
            descriptor.writable_state(),
            descriptor.enumerable_state(),
            descriptor.configurable_state(),
        );
        &normalized
    } else {
        descriptor
    };
    let result = if descriptor.is_accessor() {
        // ToPropertyDescriptor has already checked that each present half is
        // undefined or a callable script value, which ObjectSpace cannot see.
        space.define_own_property_validated(target, property, descriptor)
    } else {
        let descriptor = same_text_as_current(runtime, target, property, descriptor);
        space.define_own_property(target, property, &descriptor)
    };
    match result {
        Ok(()) => {
            if let Some((object, index, value)) = severed {
                object.sever_argument(index, value);
            }
            Ok(true)
        }
        Err(error) if reflect && error.is_rejection() => Ok(false),
        Err(error) => Err(fail(runtime, error, site)),
    }
}

pub(super) fn define(runtime: &Runtime<'_>, args: &[R], site: Site<'_>) -> Result<R, Error> {
    let target = argument(args, 0);
    let R::Object(object) = target else {
        return Err(runtime.throw_type_error("Properties can only be defined on Objects.", site));
    };
    let property = key(argument(args, 1), site)?;
    let descriptor = to_descriptor(runtime, argument(args, 2), site)?;
    define_one(runtime, object.0.id, &property, &descriptor, site, false)?;
    Ok(target.clone())
}

pub(super) fn own_keys(
    runtime: &Runtime<'_>,
    target: &R,
    site: Site<'_>,
) -> Result<Vec<PropertyKey>, Error> {
    match target {
        R::Object(object) => {
            let realm = runtime.realm();
            if let Some(super::arguments::Kind::Cloned(listed)) =
                realm.arguments.borrow().get(&object.0.id)
                && !listed.get()
            {
                realm
                    .space
                    .materialize_key(object.0.id, &"callee".into())
                    .map_err(|error| fail(runtime, error, site))?;
                listed.set(true);
            }
            let mut keys = realm.script_keys(
                realm
                    .space
                    .own_keys(object.0.id)
                    .map_err(|error| fail(runtime, error, site))?,
            );
            if let Some(length) = object.typed_array_length() {
                let mut indexed = Vec::with_capacity(
                    usize::try_from(length).map_err(|_| Error::Heap)? + keys.len(),
                );
                for index in 0..length {
                    indexed.push(PropertyKey::from(index.to_string()));
                }
                indexed.append(&mut keys);
                keys = indexed;
            }
            Ok(keys)
        }
        R::String(_) | R::Rope(_) => {
            let length = target.string_len().unwrap_or(0);
            if length > HOST_STRING_LIMIT {
                return Err(Error::StringLimit);
            }
            let mut keys = (0..length)
                .map(|index| PropertyKey::from(index.to_string()))
                .collect::<Vec<_>>();
            keys.push(PropertyKey::from("length"));
            Ok(keys)
        }
        R::Scalar(word) if word.is_undefined_or_null() => {
            Err(runtime.throw_type_error(&not_object_message(target, site), site))
        }
        R::Scalar(_) | R::BigInt(_) | R::Symbol(_) => Ok(Vec::new()),
        R::RegExp { .. } => Err(Error::Unsupported {
            offset: site.offset,
            opcode: "op_call",
        }),
    }
}

fn not_object_message(target: &R, site: Site<'_>) -> String {
    format!(
        "{target} is not an object (evaluating '{}')",
        String::from_utf16_lossy(site.text)
    )
}

fn own_descriptor(
    runtime: &Runtime<'_>,
    target: &R,
    property: &PropertyKey,
    site: Site<'_>,
) -> Result<R, Error> {
    let realm = runtime.realm();
    match target {
        R::Object(object) => {
            if let (Some(length), Some(index)) =
                (object.typed_array_length(), property.array_index())
            {
                if u64::from(index) >= length {
                    return Ok(UNDEFINED);
                }
                let value = object.typed_array_element(u64::from(index))?;
                return descriptor_object(runtime, value, true, true, true, site);
            }
            let Some(found) = realm
                .space
                .get_own_property(object.0.id, property)
                .map_err(|error| fail(runtime, error, site))?
            else {
                return Ok(UNDEFINED);
            };
            // A static function of a C class is described as its class has it,
            // whatever the property itself allows.
            if realm
                .space
                .class_function(object.0.id, property)
                .map_err(|error| fail(runtime, error, site))?
                .is_some()
            {
                // Where a script has put a getter in place of the function,
                // the getter's answer is the value.
                let value = match realm.class_current(object.0.id, property)? {
                    Some(value) => value,
                    None => {
                        let value = realm
                            .space
                            .get(object.0.id, property, object.0.id)
                            .map_err(|error| fail(runtime, error, site))?;
                        realm.load(value).map_err(|_| Error::Heap)?
                    }
                };
                return descriptor_object(runtime, value, false, false, true, site);
            }
            match found {
                Property::Data {
                    value,
                    writable,
                    enumerable,
                    configurable,
                } => descriptor_object(
                    runtime,
                    realm.load(value).map_err(|_| Error::Heap)?,
                    writable,
                    enumerable,
                    configurable,
                    site,
                ),
                Property::Accessor {
                    get,
                    set,
                    enumerable,
                    configurable,
                } => {
                    // Script callbacks, VM intrinsics and native callable
                    // hooks such as __proto__ are real function values.
                    // Internal cells that are not callable stay unexposed.
                    let callbacks = realm.callbacks.borrow();
                    let host_constructors = realm.host_constructors.borrow();
                    let collections = realm.collection_functions.borrow();
                    for id in [get, set] {
                        if id == Value::UNDEFINED {
                            continue;
                        }
                        if !callbacks.contains_key(&id)
                            && !host_constructors
                                .get(&id)
                                .is_some_and(|kind| kind.is_object_intrinsic())
                            && !realm.bound_functions.borrow().contains_key(&id)
                            && !collections.contains_key(&id)
                            && !realm.root(id)?.proxy_callable(false)
                            && !realm.is_iterator_accessor(id)
                            && !realm.space.is_callable(id).map_err(|_| Error::Heap)?
                        {
                            return Err(Error::Unsupported {
                                offset: site.offset,
                                opcode: "op_call",
                            });
                        }
                    }
                    drop(callbacks);
                    drop(host_constructors);
                    drop(collections);
                    descriptor_fields(
                        runtime,
                        [("get", realm.load(get)?), ("set", realm.load(set)?)],
                        enumerable,
                        configurable,
                        site,
                    )
                }
            }
        }
        R::String(_) | R::Rope(_) => {
            let units = target.try_string_units(HOST_STRING_LIMIT)?;
            string_descriptor(runtime, &units, property, site)
        }
        R::Scalar(word) if word.is_undefined_or_null() => {
            Err(runtime.throw_type_error(&not_object_message(target, site), site))
        }
        R::Scalar(_) | R::BigInt(_) | R::Symbol(_) => Ok(UNDEFINED),
        R::RegExp { .. } => Err(Error::Unsupported {
            offset: site.offset,
            opcode: "op_call",
        }),
    }
}

pub(super) fn get_own(runtime: &Runtime<'_>, args: &[R], site: Site<'_>) -> Result<R, Error> {
    let property = key(argument(args, 1), site)?;
    own_descriptor(runtime, argument(args, 0), &property, site)
}

fn collect_descriptors(
    runtime: &Runtime<'_>,
    properties: &R,
    site: Site<'_>,
) -> Result<Vec<(PropertyKey, Descriptor<Value>)>, Error> {
    let R::Object(object) = properties else {
        if properties
            .as_scalar()
            .is_some_and(Word::is_undefined_or_null)
        {
            return Err(runtime.throw_type_error(&not_object_message(properties, site), site));
        }
        if let R::String(_) | R::Rope(_) = properties
            && properties.string_len().unwrap_or(0) != 0
        {
            return Err(descriptor_error(
                runtime,
                DescriptorError::NotAnObject,
                site,
            ));
        }
        return Ok(Vec::new());
    };
    let realm = runtime.realm();
    // Every enumerable own key, symbols after the strings.
    let mut keys = Vec::new();
    for key in realm.script_keys(
        realm
            .space
            .own_keys(object.0.id)
            .map_err(|error| fail(runtime, error, site))?,
    ) {
        let enumerable = realm
            .space
            .get_own_property(object.0.id, &key)
            .map_err(|error| fail(runtime, error, site))?
            .is_some_and(|property| property.enumerable());
        if enumerable {
            keys.push(key);
        }
    }
    let mut descriptors = Vec::with_capacity(keys.len());
    for property in keys {
        let raw = realm
            .space
            .get(object.0.id, &property, object.0.id)
            .map_err(|error| fail(runtime, error, site))?;
        let value = realm.load(raw).map_err(|_| Error::Heap)?;
        let descriptor = to_descriptor(runtime, &value, site)?;
        if matches!(descriptor, Descriptor::Accessor { .. }) {
            return Err(Error::Unsupported {
                offset: site.offset,
                opcode: "op_call",
            });
        }
        descriptors.push((property, descriptor));
    }
    Ok(descriptors)
}

pub(super) fn define_properties(
    runtime: &Runtime<'_>,
    args: &[R],
    site: Site<'_>,
) -> Result<R, Error> {
    let target = argument(args, 0);
    let R::Object(object) = target else {
        return Err(runtime.throw_type_error("Properties can only be defined on Objects.", site));
    };
    let descriptors = collect_descriptors(runtime, argument(args, 1), site)?;
    for (property, descriptor) in descriptors {
        let descriptor = same_text_as_current(runtime, object.0.id, &property, &descriptor);
        runtime
            .realm()
            .space
            .define_own_property(object.0.id, &property, &descriptor)
            .map_err(|error| fail(runtime, error, site))?;
    }
    Ok(target.clone())
}

pub(super) fn create(runtime: &Runtime<'_>, args: &[R], site: Site<'_>) -> Result<R, Error> {
    let proto = match argument(args, 0) {
        R::Object(object) => Some(object.0.id),
        R::Scalar(word) if word.is_null() => None,
        _ => {
            return Err(
                runtime.throw_type_error("Object prototype may only be an Object or null.", site)
            );
        }
    };
    let descriptors = if argument(args, 1)
        .as_scalar()
        .is_some_and(Word::is_undefined)
    {
        None
    } else {
        Some(collect_descriptors(runtime, argument(args, 1), site)?)
    };

    let realm = runtime.realm();
    realm.collect()?;
    let id = realm.space.new_object(proto).map_err(|_| Error::Heap)?;
    let object = realm.load(id)?;
    if let Some(descriptors) = descriptors {
        let R::Object(result) = &object else {
            unreachable!("object creation yields an object");
        };
        for (property, descriptor) in descriptors {
            realm
                .space
                .define_own_property(result.0.id, &property, &descriptor)
                .map_err(|error| fail(runtime, error, site))?;
        }
    }
    Ok(object)
}

pub(super) fn get_own_names(runtime: &Runtime<'_>, args: &[R], site: Site<'_>) -> Result<R, Error> {
    let keys = own_keys(runtime, argument(args, 0), site)?
        .into_iter()
        .filter(|key| key.as_string().is_some())
        .collect::<Vec<_>>();
    array_of_keys(runtime, &keys, site)
}

/// `Object.getOwnPropertySymbols`.
pub(super) fn get_own_symbols(
    runtime: &Runtime<'_>,
    args: &[R],
    site: Site<'_>,
) -> Result<R, Error> {
    let keys = own_keys(runtime, argument(args, 0), site)?
        .into_iter()
        .filter(|key| key.as_symbol().is_some())
        .collect::<Vec<_>>();
    array_of_keys(runtime, &keys, site)
}

pub(super) fn get_own_descriptors(
    runtime: &Runtime<'_>,
    args: &[R],
    site: Site<'_>,
) -> Result<R, Error> {
    let target = argument(args, 0);
    let keys = own_keys(runtime, target, site)?;
    let realm = runtime.realm();
    let result = realm.create(None)?;
    let R::Object(object) = &result else {
        unreachable!("object creation yields an object");
    };
    for property in keys {
        let descriptor = own_descriptor(runtime, target, &property, site)?;
        let value = realm.store(descriptor).map_err(|_| Error::Heap)?;
        realm
            .space
            .create_data_property(object.0.id, &property, value)
            .map_err(|error| fail(runtime, error, site))?;
    }
    Ok(result)
}

pub(super) fn define_reflect(
    runtime: &Runtime<'_>,
    args: &[R],
    site: Site<'_>,
) -> Result<R, Error> {
    let target = argument(args, 0);
    let R::Object(object) = target else {
        return Err(runtime.throw_type_error(
            "Reflect.defineProperty requires the first argument be an object",
            site,
        ));
    };
    let property = key(argument(args, 1), site)?;
    let descriptor = to_descriptor(runtime, argument(args, 2), site)?;
    let success = define_one(runtime, object.0.id, &property, &descriptor, site, true)?;
    Ok(Word::from_bool(success).into())
}

pub(super) fn array_of_keys(
    runtime: &Runtime<'_>,
    keys: &[PropertyKey],
    site: Site<'_>,
) -> Result<R, Error> {
    let length = u32::try_from(keys.len()).map_err(|_| Error::Heap)?;
    let realm = runtime.realm();
    let result = realm.create(Some(length))?;
    let R::Object(object) = &result else {
        unreachable!("array creation yields an object")
    };
    for (index, key) in keys.iter().enumerate() {
        let item = match key {
            PropertyKey::String(text) => R::String(Arc::from(&text[..])),
            PropertyKey::Symbol(id) => realm.symbol_value(*id)?.ok_or(Error::Heap)?,
        };
        let value = realm.store(item).map_err(|_| Error::Heap)?;
        realm
            .space
            .create_data_property(object.0.id, &PropertyKey::from(index.to_string()), value)
            .map_err(|error| fail(runtime, error, site))?;
    }
    Ok(result)
}
