// SPDX-License-Identifier: BSD-3-Clause
//! ECMA-402 DurationFormat, backed by the Temporal, NumberFormat and ListFormat primitives.
pub(super) mod data;
mod render;
use super::*;
use crate::intl::DURATION_UNITS;
use std::cell::OnceCell;

impl Realm {
    pub(super) fn install_duration(
        self: &Rc<Self>,
        namespace: Value,
        object: Value,
        function: Value,
    ) -> Result<Value, ObjError> {
        let prototype = self.space.new_object(Some(object))?;
        let ctor = self.vm_function(function)?;
        let define = |owner: Value, name: &str, value: Value, mutable: bool| {
            self.space.define_own_property(
                owner,
                &name.into(),
                &Descriptor::data(Some(value), Some(mutable), Some(false), Some(mutable)),
            )
        };
        let method = |name| {
            self.dynamic_intrinsic(
                function,
                name,
                HostConstructor::Builtin(BuiltinFrame::IntlServiceMethod(
                    crate::intl::Service::Duration,
                    name,
                )),
            )
        };
        define(
            ctor,
            "supportedLocalesOf",
            method("supportedLocalesOf")?,
            true,
        )?;
        self.name_intrinsic(ctor, function, "DurationFormat", 0.)?;
        self.host_constructors.borrow_mut().insert(
            ctor,
            HostConstructor::IntlService(crate::intl::Service::Duration),
        );
        define(namespace, "DurationFormat", ctor, true)?;
        define(ctor, "prototype", prototype, false)?;
        self.define_tag(prototype, "Intl.DurationFormat")?;
        for name in ["format", "formatToParts", "resolvedOptions"] {
            define(prototype, name, method(name)?, true)?;
        }
        define(prototype, "constructor", ctor, true)?;
        Ok(prototype)
    }
}

#[derive(PartialEq, Eq)]
pub(super) struct Key {
    locale: crate::intl::ResolvedLocale,
    base: String,
    units: Vec<(String, String)>,
    digits: Option<u8>,
}
pub(super) struct Formatter {
    locale: String,
    data: data::Profile,
    system: String,
    base: String,
    units: Vec<Unit>,
    digits: Option<u8>,
}
struct Unit {
    style: String,
    display: String,
    number: OnceCell<crate::intl_number_format::ResolvedNumberFormat>,
}

fn numeric(style: &str) -> bool {
    matches!(style, "numeric" | "2-digit")
}
fn named(style: &str) -> bool {
    matches!(style, "short" | "long" | "narrow")
}

impl Runtime<'_> {
    fn duration_option(&self, name: &str, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let base = number::text(&args[0])?.unwrap_or_else(|| "short".into());
        if name == "style" {
            if !named(&base) && base != "digital" {
                return Err(self.throw_range_error("invalid DurationFormat style", site));
            }
            return Ok(R::text(&base));
        }
        let prev = number::text(&args[1])?.is_some_and(|s| numeric(&s));
        let raw = number::text(&args[2])?;
        let i = args[3].try_to_number()? as usize;
        let digital = base == "digital";
        if name == "unit" {
            let mut style = raw.as_deref().unwrap_or_else(|| {
                if prev || (digital && i >= 4) {
                    "numeric"
                } else if digital {
                    "short"
                } else {
                    &base
                }
            });
            if !(named(style)
                || (i >= 4 && style == "numeric")
                || ((4..=6).contains(&i) && style == "2-digit"))
            {
                return Err(self.throw_range_error("invalid duration unit style", site));
            }
            if prev && (i == 5 || i == 6) && numeric(style) {
                style = "2-digit"
            }
            return Ok(R::text(style));
        }
        let always = raw.is_some() || ((digital || prev) && (4..=6).contains(&i));
        let display = number::text(&args[5])?;
        let display = display
            .as_deref()
            .unwrap_or(if always { "always" } else { "auto" });
        if !matches!(display, "always" | "auto") {
            return Err(self.throw_range_error("invalid duration display", site));
        }
        if prev && !numeric(&args[4].try_display(HOST_STRING_LIMIT)?) {
            return Err(self.throw_range_error("style option is inconsistent", site));
        }
        Ok(R::text(display))
    }

    pub(super) fn duration_formatter(
        &self,
        args: &[R],
        site: Site<'_>,
    ) -> Result<Rc<Formatter>, Error> {
        let digits = match args.last().ok_or(Error::Heap)? {
            v if v.as_scalar().is_some_and(Word::is_undefined) => None,
            v => {
                let n = v.try_to_number()?;
                if !(0.0..=9.0).contains(&n) {
                    return Err(
                        self.throw_range_error("fractionalDigits must be between 0 and 9", site)
                    );
                }
                Some(n as u8)
            }
        };
        let base = args[2].try_display(HOST_STRING_LIMIT)?;
        let locale = data::resolve(&number::list(&args[0])?, number::text(&args[1])?);
        let mut units = Vec::with_capacity(DURATION_UNITS.len());
        for pair in args[3..args.len() - 1].as_chunks::<2>().0 {
            units.push((
                pair[0].try_display(HOST_STRING_LIMIT)?,
                pair[1].try_display(HOST_STRING_LIMIT)?,
            ));
        }
        let key = Key {
            locale,
            base,
            units,
            digits,
        };
        let realm = self.realm();
        realm
            .locales
            .duration_cache
            .resolve(realm.current_global(), key, |k| {
                let (system, data) = data::profile(&k.locale, &k.base)?;
                Ok(Formatter {
                    locale: k.locale.locale.clone(),
                    data,
                    system,
                    base: k.base.clone(),
                    units: k
                        .units
                        .iter()
                        .map(|(style, display)| Unit {
                            style: style.clone(),
                            display: display.clone(),
                            number: OnceCell::new(),
                        })
                        .collect(),
                    digits: k.digits,
                })
            })
    }

    fn create_duration_format(&self, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let formatter = self.duration_formatter(&args[2..], site)?;
        let realm = self.realm();
        let parent = match &args[1] {
            R::Object(o) => o.identity(),
            _ => realm.constructor_roots(&args[0])?.services.duration,
        };
        let object = realm.create_with_prototype(parent)?;
        realm
            .locales
            .durations
            .borrow_mut()
            .insert(object.object()?.identity(), formatter);
        Ok(object)
    }

    pub(super) fn intl_duration(&self, name: &str, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let realm = self.realm();
        let first = &args[0];
        match name {
            "supportedLocalesOf" => {
                let locales =
                    crate::intl::lookup_supported_locales(data::available(), &number::list(first)?);
                return self.array(locales.iter().map(|s| R::text(s)).collect());
            }
            "create" => return self.create_duration_format(args, site),
            "toLocaleString" => {
                let formatter = self.duration_formatter(&args[1..], site)?;
                return self.render_duration(&formatter, first, "format");
            }
            "style" | "unit" | "display" => return self.duration_option(name, args, site),
            _ => {}
        }
        let f = match first {
            R::Object(o) => realm.locales.durations.borrow().get(&o.identity()).cloned(),
            _ => None,
        }
        .ok_or_else(|| {
            self.throw_type_error(
                &format!("Intl.DurationFormat.prototype.{name} called on incompatible receiver"),
                site,
            )
        })?;
        if name == "resolvedOptions" {
            let obj = realm.create(None)?;
            let put = |k: &str, v: &str| self.number_field(&obj, k, R::text(v));
            put("locale", &f.locale)?;
            put("numberingSystem", &f.system)?;
            put("style", &f.base)?;
            for (unit, opt) in DURATION_UNITS.iter().zip(&f.units) {
                put(unit, &opt.style)?;
                put(&format!("{unit}Display"), &opt.display)?;
            }
            if let Some(digits) = f.digits {
                self.number_field(
                    &obj,
                    "fractionalDigits",
                    Word::from_u32(digits.into()).into(),
                )?
            }
            return Ok(obj);
        }
        if args.len() == 1 {
            return Ok(Word::UNDEFINED.into());
        }
        self.render_duration(&f, &args[1], name)
    }

    fn render_duration(&self, f: &Formatter, duration: &R, name: &str) -> Result<R, Error> {
        let realm = self.realm();
        let d = realm
            .temporal_slots
            .durations
            .get(duration.object()?.identity())
            .ok_or(Error::Heap)?;
        let parts = f.partition(d)?;
        if name == "format" {
            return Ok(R::text(
                &parts.into_iter().map(|p| p.value).collect::<String>(),
            ));
        }
        let mut items = Vec::new();
        for part in parts {
            let obj = realm.create(None)?;
            self.number_field(&obj, "type", R::text(part.kind))?;
            self.number_field(&obj, "value", R::text(&part.value))?;
            if let Some(unit) = part.unit {
                self.number_field(&obj, "unit", R::text(unit))?
            }
            items.push(obj)
        }
        self.array(items)
    }
}
