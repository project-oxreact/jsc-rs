// SPDX-License-Identifier: BSD-3-Clause
//! Realm-owned Date functions. The time slot belongs only to instances.

use super::*;
use crate::property::Descriptor;

const MEMBERS: &[&str] = &[
    "toString",
    "toISOString",
    "toDateString",
    "toTimeString",
    "toLocaleString",
    "toLocaleDateString",
    "toLocaleTimeString",
    "valueOf",
    "getTime",
    "getFullYear",
    "getUTCFullYear",
    "getMonth",
    "getUTCMonth",
    "getDate",
    "getUTCDate",
    "getDay",
    "getUTCDay",
    "getHours",
    "getUTCHours",
    "getMinutes",
    "getUTCMinutes",
    "getSeconds",
    "getUTCSeconds",
    "getMilliseconds",
    "getUTCMilliseconds",
    "getTimezoneOffset",
    "getYear",
    "setTime",
    "setMilliseconds",
    "setUTCMilliseconds",
    "setSeconds",
    "setUTCSeconds",
    "setMinutes",
    "setUTCMinutes",
    "setHours",
    "setUTCHours",
    "setDate",
    "setUTCDate",
    "setMonth",
    "setUTCMonth",
    "setFullYear",
    "setUTCFullYear",
    "setYear",
    "toJSON",
    "toUTCString",
    "toGMTString",
    "toTemporalInstant",
];

pub(super) fn arity(name: &str) -> u32 {
    match name {
        "UTC" => 7,
        "setHours" | "setUTCHours" => 4,
        "setFullYear" | "setUTCFullYear" | "setMinutes" | "setUTCMinutes" => 3,
        "setSeconds" | "setUTCSeconds" | "setMonth" | "setUTCMonth" => 2,
        "parse" | "toJSON" | "[Symbol.toPrimitive]" => 1,
        name if name.starts_with("set") => 1,
        _ => 0,
    }
}

fn method(name: &'static str) -> HostConstructor {
    HostConstructor::Builtin(BuiltinFrame::DateMethod(name, 0))
}

impl Realm {
    pub(super) fn install_date(
        self: &Rc<Self>,
        global: Value,
        object: Value,
        function: Value,
    ) -> Result<(Value, Value), ObjError> {
        let prototype = self.space.new_object(Some(object))?;
        let ctor = self.dynamic_intrinsic(function, "Date", HostConstructor::Date)?;
        let define = |owner, name: &str, value, mutable| {
            self.space.define_own_property(
                owner,
                &name.into(),
                &Descriptor::data(Some(value), Some(mutable), Some(false), Some(mutable)),
            )
        };
        define(global, "Date", ctor, true)?;
        define(ctor, "prototype", prototype, false)?;
        for name in ["parse", "UTC", "now"] {
            define(
                ctor,
                name,
                self.dynamic_intrinsic(function, name, method(name))?,
                true,
            )?;
        }
        let mut utc = None;
        for &name in MEMBERS {
            let f = if name == "toGMTString" {
                utc.expect("toUTCString precedes its alias")
            } else {
                self.dynamic_intrinsic(function, name, method(name))?
            };
            if name == "toUTCString" {
                utc = Some(f);
            }
            define(prototype, name, f, true)?;
        }
        define(prototype, "constructor", ctor, true)?;
        let name = "[Symbol.toPrimitive]";
        let primitive = self.dynamic_intrinsic(function, name, method(name))?;
        self.space.define_own_property(
            prototype,
            &self.well_known_key(WellKnown::ToPrimitive)?,
            &Descriptor::data(Some(primitive), Some(false), Some(false), Some(true)),
        )?;
        Ok((prototype, ctor))
    }
}

impl Runtime<'_> {
    pub(crate) fn create_date(&self, target: &R, prototype: &R, time: f64) -> Result<R, Error> {
        let parent = match prototype {
            R::Object(o) if o.is_proxy() => return Err(proxy::unsupported()),
            R::Object(o) => o.identity(),
            _ => self.realm.constructor_roots(target)?.date,
        };
        self.realm.collect()?;
        let id = self
            .realm
            .space
            .new_object(Some(parent))
            .map_err(|_| Error::Heap)?;
        let object = self.realm.root(id)?;
        object.set_date_value(time);
        Ok(R::Object(object))
    }
}

impl ObjectRef {
    /// Check a method without running an accessor in a host-only path.
    fn date_builtin(&self, key: PropertyKey, name: &'static str) -> Result<bool, Error> {
        let Root { realm, id, .. } = &*self.0;
        let mut cursor = Some(*id);
        while let Some(cell) = cursor {
            match realm
                .space
                .get_own_property(cell, &key)
                .map_err(|_| Error::Heap)?
            {
                Some(Property::Data { value, .. }) => {
                    return Ok(matches!(
                        realm.host_constructors.borrow().get(&value), Some(f) if *f == method(name)
                    ));
                }
                Some(_) => return Ok(false),
                None => {
                    cursor = realm
                        .space
                        .get_prototype_of(cell)
                        .map_err(|_| Error::Heap)?
                }
            }
        }
        Ok(false)
    }

    fn date_conversion(&self, name: &'static str) -> Result<bool, Error> {
        let symbol = self
            .0
            .realm
            .well_known_key(WellKnown::ToPrimitive)
            .map_err(|_| Error::Heap)?;
        Ok(self.date_builtin(symbol, "[Symbol.toPrimitive]")?
            && self.date_builtin(name.into(), name)?)
    }

    pub(crate) fn can_format_date(&self) -> Result<bool, Error> {
        self.date_conversion("toString")
    }

    /// Numeric opcodes without a call frame may only read the slot when
    /// both steps of ToPrimitive would invoke the unmodified intrinsics.
    pub(in crate::interpreter) fn intrinsic_date_number(&self) -> Result<f64, Error> {
        if self.date_conversion("valueOf")? {
            return self.date_value().ok_or(Error::Heap);
        }
        Err(Error::Unsupported {
            offset: 0,
            opcode: "Date numeric conversion",
        })
    }

    /// The iterative JSON writer cannot enter script. Only use the slot
    /// when the observable calls all select the intrinsic implementations.
    pub(super) fn date_json(&self, hook: Value) -> Result<Option<R>, Error> {
        if self.0.realm.host_constructors.borrow().get(&hook) != Some(&method("toJSON")) {
            if matches!(self.0.realm.load(hook)?, R::Object(f) if f.is_callable()?) {
                return Err(Error::Unsupported {
                    offset: 0,
                    opcode: "Date toJSON",
                });
            }
            return Ok(None);
        }
        let time = self.intrinsic_date_number()?;
        if !time.is_finite() {
            return Ok(Some(Word::NULL.into()));
        }
        if !self.date_builtin("toISOString".into(), "toISOString")? {
            return Err(Error::Unsupported {
                offset: 0,
                opcode: "Date toISOString",
            });
        }
        let text = crate::date_utc::UtcDate::new(time)
            .to_iso_string()
            .map_err(|_| Error::Heap)?;
        Ok(Some(R::text(&text)))
    }

    /// C snapshots share a data-only prototype within each context. Never
    /// discard changes to the intrinsic properties during that translation.
    pub(crate) fn pristine_date_members(&self, keys: &[PropertyKey]) -> Result<bool, Error> {
        let symbol = self
            .0
            .realm
            .well_known_key(WellKnown::ToPrimitive)
            .map_err(|_| Error::Heap)?;
        if keys.len() != MEMBERS.len() + 2
            || !matches!(
                self.own_data_property(&symbol),
                Ok(DataProperty { value: R::Object(f), writable: false, enumerable: false, configurable: true })
                    if f.host_constructor() == Some(method("[Symbol.toPrimitive]"))
            )
        {
            return Ok(false);
        }
        for name in MEMBERS.iter().copied().chain(["constructor"]) {
            let Ok(DataProperty {
                value: R::Object(f),
                writable: true,
                enumerable: false,
                configurable: true,
            }) = self.own_data_property(&name.into())
            else {
                return Ok(false);
            };
            let kind = match name {
                "constructor" => HostConstructor::Date,
                "toGMTString" => method("toUTCString"),
                _ => method(name),
            };
            if f.host_constructor() != Some(kind) {
                return Ok(false);
            }
        }
        Ok(true)
    }
}
