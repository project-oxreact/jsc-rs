// SPDX-License-Identifier: BSD-3-Clause
//! ECMA-402 RelativeTimeFormat with realm-local immutable formatting data.
use super::*;
#[cfg(not(feature = "system-icu"))]
use std::sync::LazyLock;

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Key {
    locale: crate::intl::ResolvedLocale,
    style: String,
    numeric: String,
}

pub(super) struct Formatter {
    key: Key,
    #[cfg(feature = "system-icu")]
    live: icu::Relative,
    #[cfg(not(feature = "system-icu"))]
    decimal: number::Formatter,
}

#[cfg(not(feature = "system-icu"))]
type PatternKey<'a> = (&'a str, &'a str, &'a str, &'a str);
#[cfg(not(feature = "system-icu"))]
static PATTERNS: LazyLock<HashMap<PatternKey<'static>, &'static str>> = LazyLock::new(|| {
    include_str!("relative_data.tsv")
        .lines()
        .map(|line| {
            let mut fields = line.splitn(5, '\t');
            let [locale, style, unit, form, pattern] =
                std::array::from_fn(|_| fields.next().expect("relative time pattern field"));
            ((locale, style, unit, form), pattern)
        })
        .collect()
});

impl Realm {
    pub(super) fn install_relative_time_format(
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
                    crate::intl::Service::Relative,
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
        self.name_intrinsic(ctor, function, "RelativeTimeFormat", 0.)?;
        self.host_constructors.borrow_mut().insert(
            ctor,
            HostConstructor::IntlService(crate::intl::Service::Relative),
        );
        define(namespace, "RelativeTimeFormat", ctor, true)?;
        define(ctor, "prototype", prototype, false)?;
        self.define_tag(prototype, "Intl.RelativeTimeFormat")?;
        for name in ["format", "formatToParts", "resolvedOptions"] {
            define(prototype, name, method(name)?, true)?;
        }
        define(prototype, "constructor", ctor, true)?;
        Ok(prototype)
    }
}

impl Formatter {
    fn new(key: &Key) -> Option<Self> {
        Some(Self {
            key: key.clone(),
            #[cfg(feature = "system-icu")]
            live: icu::Relative::new(&key.locale, &key.style)?,
            #[cfg(not(feature = "system-icu"))]
            decimal: number::Formatter::decimal(&key.locale).ok()?,
        })
    }

    #[cfg(feature = "system-icu")]
    fn parts(&self, value: f64, unit: &str) -> Result<Vec<(&'static str, String)>, Error> {
        Ok(self
            .live
            .parts(value, unit, self.key.numeric == "always")
            .ok_or(Error::Heap)?
            .into_iter()
            .map(|part| (number::part_name(part.kind), part.value))
            .collect())
    }
    #[cfg(not(feature = "system-icu"))]
    fn pattern(&self, unit: &str, form: &str) -> Option<&'static str> {
        let locale = self.key.locale.data_locale.split("-u-").next()?;
        let language = locale.split('-').next()?;
        [locale, language].into_iter().find_map(|id| {
            PATTERNS
                .get(&(id, self.key.style.as_str(), unit, form))
                .copied()
        })
    }

    #[cfg(not(feature = "system-icu"))]
    fn parts(&self, value: f64, unit: &str) -> Result<Vec<(&'static str, String)>, Error> {
        if self.key.numeric == "auto"
            && value.fract() == 0.
            && value.abs() <= 3.
            && let Some(label) = self.pattern(unit, &(value as i32).to_string())
        {
            return Ok(vec![("literal", label.to_owned())]);
        }
        let (category, digits) = self.decimal.relative_parts(value.abs())?;
        let sign = if value.is_sign_negative() { '-' } else { '+' };
        let key = format!("{sign}{}", char::from(category));
        let pattern = self
            .pattern(unit, &key)
            .or_else(|| self.pattern(unit, &format!("{sign}x")))
            .ok_or(Error::Heap)?;
        let Some((before, after)) = pattern.split_once('@') else {
            return Ok(vec![("literal", pattern.to_owned())]);
        };
        let mut out = Vec::new();
        if !before.is_empty() {
            out.push(("literal", before.to_owned()))
        }
        out.extend(
            digits
                .into_iter()
                .map(|part| (number::part_name(part.kind), part.value)),
        );
        if !after.is_empty() {
            out.push(("literal", after.to_owned()))
        }
        Ok(out)
    }
}

impl Runtime<'_> {
    pub(crate) fn intl_relative_time_format(
        &self,
        name: &str,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        let first = &args[0];
        let realm = self.realm();
        match name {
            "number" => return Ok(Word::from_number_purified(first.try_to_number()?).into()),
            "style" => {
                if !matches!(
                    number::text(first)?.as_deref(),
                    None | Some("long" | "short" | "narrow")
                ) {
                    return Err(self.throw_range_error("invalid relative time style", site));
                }
                return Ok(first.clone());
            }
            "create" => {
                let numeric = number::text(&args[5])?.unwrap_or_else(|| "always".into());
                if !matches!(numeric.as_str(), "auto" | "always") {
                    return Err(self.throw_range_error("invalid numeric option", site));
                }
                let style = number::text(&args[4])?.unwrap_or_else(|| "long".into());
                let locale =
                    number::Formatter::resolve(&number::list(&args[2])?, number::text(&args[3])?);
                let formatter = realm
                    .locales
                    .relative_cache
                    .resolve(
                        realm.current_global(),
                        Key {
                            locale,
                            style,
                            numeric,
                        },
                        |key| Formatter::new(key).ok_or(()),
                    )
                    .map_err(|_| {
                        self.throw_type_error("failed to initialize RelativeTimeFormat", site)
                    })?;
                let parent = match &args[1] {
                    R::Object(o) => o.identity(),
                    _ => realm.constructor_roots(first)?.services.relative,
                };
                realm.collect()?;
                let id = realm
                    .space
                    .new_object(Some(parent))
                    .map_err(|_| Error::Heap)?;
                realm.locales.relatives.borrow_mut().insert(id, formatter);
                return realm.load(id);
            }
            "supportedLocalesOf" => {
                let locales = number::supported(&number::list(first)?);
                return self.array(locales.iter().map(|l| R::text(l)).collect());
            }
            _ => {}
        }
        let formatter = match first {
            R::Object(o) => realm.locales.relatives.borrow().get(&o.identity()).cloned(),
            _ => None,
        }
        .ok_or_else(|| self.throw_type_error("expected an Intl.RelativeTimeFormat object", site))?;
        if name == "resolvedOptions" {
            let object = realm.create(None)?;
            for (key, val) in [
                ("locale", formatter.key.locale.locale.as_str()),
                ("style", &formatter.key.style),
                ("numeric", &formatter.key.numeric),
                ("numberingSystem", &formatter.key.locale.extensions[0].1),
            ] {
                self.number_field(&object, key, R::text(val))?;
            }
            return Ok(object);
        }
        if args.len() == 1 {
            return Ok(Word::UNDEFINED.into());
        }
        let value = args[1].try_to_number()?;
        if !value.is_finite() {
            return Err(self.throw_range_error("relative time value must be finite", site));
        }
        let text = args[2].try_display(HOST_STRING_LIMIT)?;
        let unit = text.strip_suffix('s').unwrap_or(&text);
        if !matches!(
            unit,
            "year" | "quarter" | "month" | "week" | "day" | "hour" | "minute" | "second"
        ) {
            return Err(self.throw_range_error("invalid relative time unit", site));
        }
        let parts = formatter.parts(value, unit)?;
        if name == "format" {
            return Ok(R::text(
                &parts.into_iter().map(|(_, text)| text).collect::<String>(),
            ));
        }
        let mut result = Vec::new();
        for (kind, text) in parts {
            let object = realm.create(None)?;
            self.number_field(&object, "type", R::text(kind))?;
            self.number_field(&object, "value", R::text(&text))?;
            if kind != "literal" {
                self.number_field(&object, "unit", R::text(unit))?
            }
            result.push(object);
        }
        self.array(result)
    }
}
