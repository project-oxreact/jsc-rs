// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause. The members of `BigInt.prototype`, the
// own properties of `BigInt` and the native error messages are adapted from
// WebKit Source/JavaScriptCore/runtime/BigIntPrototype.cpp and
// BigIntConstructor.cpp. See ../WEBKIT-LICENSES.
//! `BigInt` as an object: the constructor function, `BigInt.prototype`, and
//! the wrapper objects that `Object(1n)` and a sloppy function's `this` make.
//!
//! A wrapper is an ordinary extensible object whose prototype is
//! `BigInt.prototype` and that holds its BigInt in the one engine-private
//! property that also holds the primitive of the other wrappers. The
//! property is immutable and no script can name or list it. Unlike
//! `Number.prototype`, `BigInt.prototype` is not a wrapper, so calling its
//! members on it is a `TypeError`.
//!
//! The members are function values, called with the receiver of the call:
//! `thisBigIntValue` takes a BigInt or a wrapper of one and anything else is a
//! `TypeError` with the native message, before the radix is read. A wrapper
//! converts to its BigInt by the ordinary default rules, the same way the other
//! wrappers do (`primitive_objects.rs`).
//!
//! `BigInt` is callable as a conversion and is not a constructor: `new BigInt`
//! throws the native `TypeError` and is not enabled here.

use super::primitive_objects::{Primitive, PrimitiveMethod};
use super::{CollectionFunction, Error, HostConstructor, R, Realm, Runtime, Site};
use crate::bigint::BigInt;
use crate::handles::Value;
use crate::interpreter::bigint;
use crate::objects::ObjError;
use crate::property::{Descriptor, Property};
use std::rc::Rc;
use std::sync::Arc;

const THIS_ERROR: &str = "'this' value must be a BigInt or BigIntObject";

/// The function properties of `BigInt`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BigIntStatic {
    AsIntN,
    AsUintN,
}

impl Realm {
    /// A new wrapper object for the BigInt `value`.
    pub(super) fn box_bigint(self: &Rc<Self>, value: &Arc<BigInt>) -> Result<R, Error> {
        self.collect()?;
        let prototype = self.prototypes()?.bigint;
        let id = self
            .space
            .new_object(Some(prototype))
            .map_err(|_| Error::Heap)?;
        // Nothing is collected between the cell and the property that keeps it.
        let cell = self.store_with(R::BigInt(value.clone()), false)?;
        self.space
            .define_own_property(
                id,
                &self.wrapper_key(),
                &Descriptor::data(Some(cell), Some(false), Some(false), Some(false)),
            )
            .map_err(|_| Error::Heap)?;
        Ok(R::Object(self.root(id)?))
    }

    /// The BigInt inside the wrapper `id`, if `id` is one.
    pub(super) fn boxed_bigint(self: &Rc<Self>, id: Value) -> Option<R> {
        let key = self.wrapper_key.get()?;
        match self.space.get_own_property(id, key).ok()?? {
            Property::Data { value, .. } if self.bigints.borrow().contains_key(&value) => {
                self.load(value).ok()
            }
            _ => None,
        }
    }

    /// Defines `BigInt` and the members of `BigInt.prototype`, each group in
    /// the native order of its own properties.
    pub(super) fn init_bigint_objects(
        self: &Rc<Self>,
        object: Value,
        global: Value,
        (prototype, constructor): (Value, Value),
    ) -> Result<Value, ObjError> {
        let space = &self.space;
        let member = |owner: Value, name: &str, function: Value| {
            space.define_own_property(
                owner,
                &name.into(),
                &Descriptor::data(Some(function), Some(true), Some(false), Some(true)),
            )
        };
        space.set_prototype_of(constructor, Some(object))?;
        self.host_constructors
            .borrow_mut()
            .insert(constructor, HostConstructor::BigInt);
        for (name, function) in [
            ("asUintN", BigIntStatic::AsUintN),
            ("asIntN", BigIntStatic::AsIntN),
        ] {
            let value = self.numeric_function_value(
                object,
                name,
                2,
                CollectionFunction::BigIntStatic(function),
            )?;
            member(constructor, name, value)?;
        }
        let name = self.prototype_string("BigInt")?;
        for (owner, key, value, writable, configurable) in [
            (constructor, "length", Value::number(1.0), false, true),
            (constructor, "name", name, false, true),
            (constructor, "prototype", prototype, false, false),
        ] {
            space.define_own_property(
                owner,
                &key.into(),
                &Descriptor::data(Some(value), Some(writable), Some(false), Some(configurable)),
            )?;
        }
        let mut to_string = Value::UNDEFINED;
        for (name, method) in [
            ("toString", PrimitiveMethod::BigIntToString),
            ("toLocaleString", PrimitiveMethod::BigIntToLocaleString),
            ("valueOf", PrimitiveMethod::BigIntValueOf),
        ] {
            let function = self.numeric_function_value(
                object,
                name,
                0,
                CollectionFunction::PrimitivePrototype(method),
            )?;
            if method == PrimitiveMethod::BigIntToString {
                to_string = function;
            }
            member(prototype, name, function)?;
        }
        member(prototype, "constructor", constructor)?;
        member(global, "BigInt", constructor)?;
        Ok(to_string)
    }
}

impl R {
    /// The BigInt of a BigInt or of a wrapper, for `thisBigIntValue`.
    fn this_bigint(&self) -> Option<Arc<BigInt>> {
        match self {
            R::BigInt(value) => Some(value.clone()),
            R::Object(object) => match object.boxed_value()? {
                (Primitive::BigInt, R::BigInt(value)) => Some(value),
                _ => None,
            },
            _ => None,
        }
    }
}

/// The decimal digits of `text` grouped by thousands, as `en-US` writes a
/// BigInt. A BigInt has no fraction to round.
fn locale_text(value: &BigInt) -> String {
    let digits = value.abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + 1);
    if value.is_negative() {
        out.push('-');
    }
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

impl Runtime<'_> {
    /// A member of `BigInt.prototype`.
    pub(crate) fn bigint_method(
        &self,
        method: PrimitiveMethod,
        receiver: &R,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        let Some(value) = receiver.this_bigint() else {
            return Err(self.throw_type_error(THIS_ERROR, site));
        };
        match method {
            PrimitiveMethod::BigIntValueOf => Ok(R::BigInt(value)),
            PrimitiveMethod::BigIntToString => {
                // The radix converts like any argument, and an ordinary
                // object would need its script `valueOf`.
                if let Some(R::Object(radix)) = args.first()
                    && radix.ordinary_primitive()?.is_none()
                {
                    return Err(Error::Unsupported {
                        offset: site.offset,
                        opcode: "op_call",
                    });
                }
                let text = bigint::to_string_radix(&value, args.first())
                    .map_err(|error| self.thrown(error, site))?;
                Ok(R::text(&text))
            }
            PrimitiveMethod::BigIntToLocaleString => {
                // Only the default locale and options have data here; arguments
                // beyond `(locales, options)` are ignored by the specification.
                if args.iter().take(2).any(|argument| {
                    argument.as_scalar() != Some(crate::interpreter::Word::UNDEFINED)
                }) {
                    return Err(Error::Unsupported {
                        offset: site.offset,
                        opcode: "op_call",
                    });
                }
                Ok(R::text(&locale_text(&value)))
            }
            _ => unreachable!("not a BigInt member"),
        }
    }

    /// The fallback when ordinary conversion finds no callable `valueOf` or
    /// `toString` for ToBigInt: the object's intrinsic string form, a Date's
    /// number form, or the native "No default value" error.
    pub(crate) fn bigint_default_string(&self, value: &R, site: Site<'_>) -> Result<R, Error> {
        if self.has_method(
            value,
            &R::text("toString"),
            Some(crate::interpreter::PrototypeKind::Object),
            site,
        )? {
            return Err(self.throw_type_error("No default value", site));
        }
        let object = match value {
            R::Object(object) => object,
            _ => return self.regexp_string(value, site),
        };
        if object.is_array()? || object.is_proxy() {
            return Err(self.throw_type_error("No default value", site));
        }
        if let Some(time) = object.date_value() {
            return Ok(R::Scalar(crate::interpreter::Word::from_number_purified(
                time,
            )));
        }
        let realm = self.realm();
        let object_prototype = realm.prototypes()?.object;
        let mut cursor = Some(object.0.id);
        let mut has_object_prototype = false;
        while let Some(step) = cursor {
            if step == object_prototype {
                has_object_prototype = true;
                break;
            }
            cursor = realm
                .space
                .get_prototype_of(step)
                .map_err(|_| Error::Heap)?;
        }
        if !has_object_prototype {
            return Err(self.throw_type_error("No default value", site));
        }
        Ok(value
            .intrinsic_string()?
            .unwrap_or_else(|| value.to_js_string()))
    }

    /// Validate `BigInt.prototype.toString`'s receiver before its radix is
    /// converted.
    pub(crate) fn check_bigint_receiver(&self, receiver: &R, site: Site<'_>) -> Result<R, Error> {
        if receiver.this_bigint().is_some() {
            return Ok(R::Scalar(crate::interpreter::Word::UNDEFINED));
        }
        Err(self.throw_type_error(THIS_ERROR, site))
    }

    /// Whether `value` is the realm's primordial `BigInt.prototype.toString`.
    pub(crate) fn is_primordial_bigint_to_string(&self, value: &R) -> Result<bool, Error> {
        let R::Object(object) = value else {
            return Ok(false);
        };
        Ok(object.identity() == self.realm().prototypes()?.bigint_to_string)
    }

    /// `BigInt.asIntN` and `BigInt.asUintN` as function values.
    pub(crate) fn bigint_static(
        &self,
        method: BigIntStatic,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        let undefined = R::Scalar(crate::interpreter::Word::UNDEFINED);
        let result = || {
            let bits = bigint::to_index(args.first().unwrap_or(&undefined))?;
            let value = bigint::to_bigint(args.get(1).unwrap_or(&undefined))?;
            let signed = method == BigIntStatic::AsIntN;
            bigint::as_int_n(bits, &value, signed)
        };
        result()
            .map(bigint::make)
            .map_err(|error| self.thrown(error, site))
    }

    /// `BigInt(value)` reached through the function object.
    pub(crate) fn construct_bigint(&self, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let undefined = R::Scalar(crate::interpreter::Word::UNDEFINED);
        bigint::convert(args.first().unwrap_or(&undefined))
            .map(bigint::make)
            .map_err(|error| self.thrown(error, site))
    }

    /// A BigInt error as the exception a script can catch.
    fn thrown(&self, error: Error, site: Site<'_>) -> Error {
        match error {
            Error::BigIntType(message) | Error::SymbolType(message) => {
                self.throw("TypeError", message, site)
            }
            Error::BigIntRange(message) => self.throw_range_error(message, site),
            Error::BigIntSyntax(message) => self.throw("SyntaxError", message, site),
            other => other,
        }
    }

    /// `ToObject` of a BigInt.
    pub(crate) fn box_bigint(&self, value: &Arc<BigInt>) -> Result<R, Error> {
        self.realm().box_bigint(value)
    }

    /// The `BigInt` function object.
    pub(crate) fn bigint_object(&self) -> Result<R, Error> {
        self.realm().bigint_constructor_value()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compiler::compile;

    fn run(source: &str) -> String {
        compile(&source.encode_utf16().collect::<Vec<_>>())
            .unwrap_or_else(|e| panic!("{source}\n{e:?}"))
            .execute_value(50_000_000)
            .unwrap_or_else(|e| panic!("{source}\n{e:?}"))
            .to_string()
    }

    #[test]
    fn a_wrapper_keeps_its_bigint_alive_and_dies_with_it() {
        let realm = Rc::new(Realm::default());
        let value = Arc::new(BigInt::from_i64(1 << 40));
        let wrapper = realm.box_bigint(&value).unwrap();
        drop(value);
        realm.space.vm().collect().unwrap();
        realm.prune();
        let R::Object(object) = &wrapper else {
            panic!("a wrapper is an object")
        };
        assert_eq!(
            object.boxed_primitive().unwrap().unwrap().to_string(),
            "1099511627776"
        );
        let held = realm.bigints.borrow().len();
        assert!(held >= 1);
        drop(wrapper);
        realm.space.vm().collect().unwrap();
        realm.prune();
        assert_eq!(realm.bigints.borrow().len(), held - 1);
    }

    #[test]
    fn wrappers_of_bigints_are_collected_when_dropped() {
        // A bounded loop of short-lived wrappers must not keep the heap growing.
        let source = "var total = 0n; for (var i = 0; i < 2000; i++) { \
            var w = Object(BigInt(i) * 3n); total += w.valueOf() % 2n; } total";
        assert_eq!(run(source), "1000");
    }

    #[test]
    fn the_prototype_is_not_a_wrapper() {
        assert_eq!(
            run(
                "var r = []; for (var f of [BigInt.prototype.valueOf, BigInt.prototype.toString]) { \
                 try { f.call(BigInt.prototype); } catch (e) { r.push(e.name + ': ' + e.message); } } r.join('|')"
            ),
            "TypeError: 'this' value must be a BigInt or BigIntObject|\
             TypeError: 'this' value must be a BigInt or BigIntObject"
        );
    }

    #[test]
    fn digits_group_by_thousands() {
        let text = |value: i64| locale_text(&BigInt::from_i64(value));
        assert_eq!(text(0), "0");
        assert_eq!(text(999), "999");
        assert_eq!(text(1000), "1,000");
        assert_eq!(text(-1000), "-1,000");
        assert_eq!(text(-123_456), "-123,456");
        assert_eq!(text(1_234_567), "1,234,567");
    }
}
