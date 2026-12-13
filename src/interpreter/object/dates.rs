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
    /// C snapshots share a data-only prototype within each context. Never
    /// discard changes to the intrinsic properties during that translation.
    pub(crate) fn pristine_date_members(&self, keys: &[PropertyKey]) -> Result<bool, Error> {
        if keys.len() != MEMBERS.len() + 1 {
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
