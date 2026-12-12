// SPDX-License-Identifier: BSD-3-Clause
//! `Object.defineProperty` and `Object.getOwnPropertyDescriptor` for own data
//! descriptors.
//!
//! Descriptor conversion follows `ToPropertyDescriptor`: fields are read with
//! ordinary `HasProperty`/`Get` so inherited descriptor fields and getters are
//! observable, and writable/enumerable/configurable use `ToBoolean`. The actual
//! definition and array length rules live in `ObjectSpace` and `crate::array`.
//!
//! Accessor descriptors are not supported yet. A valid accessor descriptor and
//! an accessor own property are rejected explicitly instead of being silently
//! treated as data properties. Invalid descriptor shapes still throw the
//! JavaScriptCore `TypeError` for that shape.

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

fn fail(runtime: &Runtime<'_>, error: ObjError, site: Site<'_>) -> Error {
    match error {
        ObjError::Define(error) => runtime.throw_type_error(error.message(), site),
        ObjError::Descriptor(error) => runtime.throw_type_error(error.message(), site),
        ObjError::TypeError(message) => runtime.throw_type_error(message, site),
        ObjError::Array(ArrayError::InvalidLength) => {
            runtime.throw_range_error("Invalid array length", site)
        }
        ObjError::Array(error) => runtime.throw_error(error.js_name(), &error.to_string(), site),
        ObjError::NotAnObject | ObjError::NotCallable | ObjError::ObjectToNumber => {
            Error::Unsupported {
                offset: site.offset,
                opcode: "op_call",
            }
        }
        ObjError::StackOverflow => Error::StackOverflow,
        _ => Error::Heap,
    }
}

fn descriptor_error(runtime: &Runtime<'_>, error: DescriptorError, site: Site<'_>) -> Error {
    runtime.throw_type_error(error.message(), site)
}

fn to_descriptor(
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
        |value| space.is_callable(*value).unwrap_or(false),
    )
    .map_err(|error| descriptor_error(runtime, error, site))
}

fn descriptor_object(
    runtime: &Runtime<'_>,
    value: R,
    writable: bool,
    enumerable: bool,
    configurable: bool,
    site: Site<'_>,
) -> Result<R, Error> {
    let realm = runtime.realm();
    let result = realm.create(None)?;
    let R::Object(object) = &result else {
        unreachable!("object creation yields an object")
    };
    let value = realm.store(value).map_err(|_| Error::Heap)?;
    for (name, value) in [
        ("value", value),
        ("writable", Value::Scalar(Word::from_bool(writable))),
        ("enumerable", Value::Scalar(Word::from_bool(enumerable))),
        ("configurable", Value::Scalar(Word::from_bool(configurable))),
    ] {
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

pub(super) fn define(runtime: &Runtime<'_>, args: &[R], site: Site<'_>) -> Result<R, Error> {
    let target = argument(args, 0);
    let R::Object(object) = target else {
        return Err(runtime.throw_type_error("Properties can only be defined on Objects.", site));
    };
    let property = key(argument(args, 1), site)?;
    let descriptor = to_descriptor(runtime, argument(args, 2), site)?;
    match descriptor {
        Descriptor::Accessor { .. } => Err(Error::Unsupported {
            offset: site.offset,
            opcode: "op_call",
        }),
        descriptor => {
            runtime
                .realm()
                .space
                .define_own_property(object.0.id, &property, &descriptor)
                .map_err(|error| fail(runtime, error, site))?;
            Ok(target.clone())
        }
    }
}

pub(super) fn get_own(runtime: &Runtime<'_>, args: &[R], site: Site<'_>) -> Result<R, Error> {
    let target = argument(args, 0);
    let property = key(argument(args, 1), site)?;
    let realm = runtime.realm();
    match target {
        R::Object(object) => {
            let Some(found) = realm
                .space
                .get_own_property(object.0.id, &property)
                .map_err(|error| fail(runtime, error, site))?
            else {
                return Ok(UNDEFINED);
            };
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
                Property::Accessor { .. } => Err(Error::Unsupported {
                    offset: site.offset,
                    opcode: "op_call",
                }),
            }
        }
        R::String(_) | R::Rope(_) => {
            let units = target.try_string_units(HOST_STRING_LIMIT)?;
            string_descriptor(runtime, &units, &property, site)
        }
        R::Scalar(word) if word.is_undefined_or_null() => {
            let text = String::from_utf16_lossy(site.text);
            let message = format!("{target} is not an object (evaluating '{text}')");
            Err(runtime.throw_type_error(&message, site))
        }
        R::Scalar(_) => Ok(UNDEFINED),
        R::RegExp { .. } => Err(Error::Unsupported {
            offset: site.offset,
            opcode: "op_call",
        }),
    }
}
