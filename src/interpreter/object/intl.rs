// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//! Realm-owned Intl namespace, Locale, NumberFormat, ListFormat, Collator and DateTimeFormat.
//!
//! The namespace and the `Locale` constructor/prototype are installed per realm, so their
//! identity, `new.target` handling and branding are realm-local. The locale itself is a
//! [`crate::intl::Locale`] kept in a side table keyed by the object, like a Date's time slot;
//! the table is pruned with the heap. Behavior and messages follow WebKit's
//! `IntlObject.cpp`, `IntlLocale.cpp`, `IntlLocaleConstructor.cpp` and
//! `IntlLocalePrototype.cpp` at the pinned revision; the notices are in `src/intl.rs`.

mod cache;
use cache::Cache;
mod collator;
mod date;
mod display_names;
mod duration;
#[cfg(feature = "system-icu")]
mod icu;
mod list;
mod number;
mod plural;
mod relative;
#[cfg(feature = "system-icu")]
mod segmenter;
use super::*;
use crate::intl::{Locale, LocaleOptions};
use crate::property::Descriptor;
use std::rc::Rc;

/// Realm-owned branded slots. These tables do not root their keys.
#[derive(Default)]
pub(super) struct LocaleSlots {
    locales: RefCell<HashMap<Value, Rc<Locale>>>,
    durations: RefCell<HashMap<Value, Rc<duration::Formatter>>>,
    plurals: RefCell<HashMap<Value, Rc<plural::Rules>>>,
    relatives: RefCell<HashMap<Value, Rc<relative::Formatter>>>,
    lists: RefCell<HashMap<Value, list::Formatter>>,
    display_names: RefCell<HashMap<Value, Rc<display_names::Formatter>>>,
    plural_cache: Cache<plural::Key, plural::Rules>,
    relative_cache: Cache<relative::Key, relative::Formatter>,
    display_cache: Cache<display_names::Names, display_names::Formatter>,
    numbers: RefCell<HashMap<Value, Rc<number::Instance>>>,
    collators: RefCell<HashMap<Value, Rc<collator::Instance>>>,
    dates: RefCell<HashMap<Value, Rc<date::Formatter>>>,
    date_cache: RefCell<date::Cache>,
    duration_cache: Cache<duration::Key, duration::Formatter>,
    number_cache: Cache<number::Key, number::Formatter>,
    collator_cache: Cache<(String, crate::collator::Attributes), crate::collator::Collator>,
    #[cfg(feature = "system-icu")]
    segment_cache: Cache<segmenter::Settings, segmenter::Settings>,
    // Weak symbol identity per global. Live property keys trace their cells.
    legacy_symbols: RefCell<HashMap<usize, crate::property::SymbolId>>,
    #[cfg(feature = "system-icu")]
    segments: RefCell<HashMap<Value, segmenter::Slot>>,
}

fn retain_live<T>(slots: &mut HashMap<Value, T>, live: &mut impl FnMut(Value) -> bool) {
    slots.retain(|id, _| live(*id));
    // HashMap::retain visits empty buckets too. Reclaim a large peak after a
    // burst of temporary formatters or cursors, leaving room for normal allocation churn.
    let len = slots.len();
    if slots.capacity() > 64 && len < slots.capacity() / 4 {
        slots.shrink_to(len.saturating_mul(2));
    }
}

impl LocaleSlots {
    pub(super) fn get(&self, id: Value) -> Option<Rc<Locale>> {
        self.locales.borrow().get(&id).cloned()
    }

    pub(super) fn set(&self, id: Value, locale: Rc<Locale>) {
        self.locales.borrow_mut().insert(id, locale);
    }

    pub(super) fn retain(&self, mut live: impl FnMut(Value) -> bool) {
        retain_live(&mut self.collators.borrow_mut(), &mut live);
        retain_live(&mut self.durations.borrow_mut(), &mut live);
        retain_live(&mut self.plurals.borrow_mut(), &mut live);
        #[cfg(feature = "system-icu")]
        retain_live(&mut self.segments.borrow_mut(), &mut live);
        retain_live(&mut self.relatives.borrow_mut(), &mut live);
        retain_live(&mut self.lists.borrow_mut(), &mut live);
        retain_live(&mut self.display_names.borrow_mut(), &mut live);
        retain_live(&mut self.dates.borrow_mut(), &mut live);
        retain_live(&mut self.numbers.borrow_mut(), &mut live);
        retain_live(&mut self.locales.borrow_mut(), &mut live);
    }
}

#[derive(Clone, Copy)]
pub(super) struct ServiceRoots {
    list: Value,
    plural: Value,
    duration: Value,
    relative: Value,
    display_names: Value,
    #[cfg(feature = "system-icu")]
    segmenter: segmenter::Roots,
}
impl ServiceRoots {
    pub(super) fn roots(self) -> impl Iterator<Item = Value> {
        let roots = [
            self.list,
            self.relative,
            self.plural,
            self.duration,
            self.display_names,
        ]
        .into_iter();
        #[cfg(feature = "system-icu")]
        let roots = roots.chain(self.segmenter.values());
        roots
    }
}

impl Runtime<'_> {
    pub(crate) fn intl_service(
        &self,
        service: crate::intl::Service,
        name: &str,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        match service {
            crate::intl::Service::List => self.intl_list_format(name, args, site),
            crate::intl::Service::Duration => self.intl_duration(name, args, site),
            crate::intl::Service::Plural => self.intl_plural(name, args, site),
            crate::intl::Service::Relative => self.intl_relative_time_format(name, args, site),
            crate::intl::Service::DisplayNames => self.intl_display_names(name, args, site),
            #[cfg(feature = "system-icu")]
            crate::intl::Service::Segmenter => self.intl_segmenter(name, args, site),
        }
    }
}

/// The realm roots the `Intl` namespace owns.
pub(super) struct IntlRoots {
    pub(super) namespace: Value,
    pub(super) collator: Value,
    pub(super) collator_compare: Value,
    pub(super) services: ServiceRoots,
    pub(super) number_format: Value,
    pub(super) number_format_target: Value,
    pub(super) date_time_format: Value,
    pub(super) date_time_format_target: Value,
    pub(super) locale_prototype: Value,
    pub(super) locale_constructor: Value,
}

impl Realm {
    pub(super) fn install_intl(
        self: &Rc<Self>,
        global: Value,
        object: Value,
        function: Value,
        _iterator: Value,
    ) -> Result<IntlRoots, ObjError> {
        let namespace = self.space.new_object(Some(object))?;
        self.space.make_cacheable_dictionary(namespace)?;
        let define = |owner: Value, name: &str, value: Value, mutable: bool| {
            self.space.define_own_property(
                owner,
                &name.into(),
                &Descriptor::data(Some(value), Some(mutable), Some(false), Some(mutable)),
            )
        };
        define(global, "Intl", namespace, true)?;

        let get_canonical_locales = self.dynamic_intrinsic(
            function,
            "getCanonicalLocales",
            HostConstructor::Builtin(BuiltinFrame::IntlGetCanonicalLocales),
        )?;
        define(
            namespace,
            "getCanonicalLocales",
            get_canonical_locales,
            true,
        )?;

        let supported = self.dynamic_intrinsic(
            function,
            "supportedValuesOf",
            HostConstructor::Builtin(BuiltinFrame::IntlLocaleMethod("supportedValuesOf")),
        )?;
        self.space.define_own_property(
            supported,
            &"length".into(),
            &Descriptor::data(Some(Value::number(1.)), None, None, None),
        )?;
        define(namespace, "supportedValuesOf", supported, true)?;
        self.define_tag(namespace, "Intl")?;
        let prototype = self.space.new_object(Some(object))?;
        self.space.make_cacheable_dictionary(prototype)?;
        self.define_tag(prototype, "Intl.Locale")?;
        let constructor =
            self.dynamic_intrinsic(function, "Locale", HostConstructor::IntlLocale)?;
        define(namespace, "Locale", constructor, true)?;
        define(constructor, "prototype", prototype, false)?;
        define(prototype, "constructor", constructor, true)?;

        for name in [
            "maximize",
            "minimize",
            "toString",
            "getCalendars",
            "getCollations",
            "getHourCycles",
            "getNumberingSystems",
            "getTimeZones",
            "getTextInfo",
            "getWeekInfo",
        ] {
            let method = self.dynamic_intrinsic(
                function,
                name,
                HostConstructor::Builtin(BuiltinFrame::IntlLocaleMethod(name)),
            )?;
            define(prototype, name, method, true)?;
        }
        for name in [
            "baseName",
            "language",
            "script",
            "region",
            "variants",
            "calendar",
            "collation",
            "firstDayOfWeek",
            "hourCycle",
            "caseFirst",
            "numeric",
            "numberingSystem",
        ] {
            let label = format!("get {name}");
            let getter = self.dynamic_intrinsic(
                function,
                &label,
                HostConstructor::Builtin(BuiltinFrame::IntlLocaleMethod(name)),
            )?;
            self.space.define_own_property(
                prototype,
                &name.into(),
                &Descriptor::accessor(Some(getter), None, Some(false), Some(true)),
            )?;
        }

        let number_format = self.space.new_object(Some(object))?;
        // The native constructor exposes its static method before length,
        // name and prototype in own-property order.
        let ctor = self.vm_function(function)?;
        let method = |name| {
            self.dynamic_intrinsic(
                function,
                name,
                HostConstructor::Builtin(BuiltinFrame::IntlNumberMethod(name)),
            )
        };
        define(
            ctor,
            "supportedLocalesOf",
            method("supportedLocalesOf")?,
            true,
        )?;
        self.name_intrinsic(ctor, function, "NumberFormat", 0.)?;
        self.host_constructors
            .borrow_mut()
            .insert(ctor, HostConstructor::IntlNumberFormat);
        define(namespace, "NumberFormat", ctor, true)?;
        define(ctor, "prototype", number_format, false)?;
        self.define_tag(number_format, "Intl.NumberFormat")?;
        self.space.define_own_property(
            number_format,
            &"format".into(),
            &Descriptor::accessor(Some(method("get format")?), None, Some(false), Some(true)),
        )?;
        for name in ["formatRange", "formatRangeToParts"] {
            let range = method(name)?;
            self.space.define_own_property(
                range,
                &"length".into(),
                &Descriptor::data(Some(Value::number(2.)), None, None, None),
            )?;
            define(number_format, name, range, true)?;
        }
        for name in ["formatToParts", "resolvedOptions"] {
            define(number_format, name, method(name)?, true)?;
        }
        define(number_format, "constructor", ctor, true)?;
        let list_format = self.install_list_format(namespace, object, function)?;
        let plural = self.install_plural(namespace, object, function)?;
        let relative_time_format =
            self.install_relative_time_format(namespace, object, function)?;
        let display_names = self.install_display_names(namespace, object, function)?;
        // Without ICU there is no constructor, and these roots are unused.
        let collator = self.space.new_object(Some(object))?;
        let ctor = self.vm_function(function)?;
        let collator_method = |name| {
            self.dynamic_intrinsic(
                function,
                name,
                HostConstructor::Builtin(BuiltinFrame::IntlCollatorMethod(name)),
            )
        };
        let collator_compare = collator_method("compare")?;
        if crate::collator::AVAILABLE {
            define(
                ctor,
                "supportedLocalesOf",
                collator_method("supportedLocalesOf")?,
                true,
            )?;
            self.name_intrinsic(ctor, function, "Collator", 0.)?;
            self.host_constructors
                .borrow_mut()
                .insert(ctor, HostConstructor::IntlCollator);
            define(namespace, "Collator", ctor, true)?;
            define(ctor, "prototype", collator, false)?;
            self.define_tag(collator, "Intl.Collator")?;
            self.space.define_own_property(
                collator,
                &"compare".into(),
                &Descriptor::accessor(
                    Some(collator_method("get compare")?),
                    None,
                    Some(false),
                    Some(true),
                ),
            )?;
            define(
                collator,
                "resolvedOptions",
                collator_method("resolvedOptions")?,
                true,
            )?;
            define(collator, "constructor", ctor, true)?;
        }

        let date_time_format = self.space.new_object(Some(object))?;
        let datetime_method = |name| {
            self.dynamic_intrinsic(
                function,
                name,
                HostConstructor::Builtin(BuiltinFrame::IntlDateTimeMethod(name)),
            )
        };
        let datetime = self.vm_function(function)?;
        define(
            datetime,
            "supportedLocalesOf",
            datetime_method("supportedLocalesOf")?,
            true,
        )?;
        self.name_intrinsic(datetime, function, "DateTimeFormat", 0.)?;
        self.host_constructors
            .borrow_mut()
            .insert(datetime, HostConstructor::IntlDateTimeFormat);
        define(namespace, "DateTimeFormat", datetime, true)?;
        define(datetime, "prototype", date_time_format, false)?;
        self.define_tag(date_time_format, "Intl.DateTimeFormat")?;
        self.space.define_own_property(
            date_time_format,
            &"format".into(),
            &Descriptor::accessor(
                Some(datetime_method("get format")?),
                None,
                Some(false),
                Some(true),
            ),
        )?;
        for name in ["formatRange", "formatRangeToParts"] {
            let method = datetime_method(name)?;
            self.space.define_own_property(
                method,
                &"length".into(),
                &Descriptor::data(Some(Value::number(2.)), None, None, None),
            )?;
            define(date_time_format, name, method, true)?;
        }
        define(
            date_time_format,
            "formatToParts",
            datetime_method("formatToParts")?,
            true,
        )?;
        define(
            date_time_format,
            "resolvedOptions",
            datetime_method("resolvedOptions")?,
            true,
        )?;
        define(date_time_format, "constructor", datetime, true)?;
        Ok(IntlRoots {
            collator,
            collator_compare,
            services: ServiceRoots {
                list: list_format,
                duration: self.install_duration(namespace, object, function)?,
                relative: relative_time_format,
                plural,
                display_names,
                #[cfg(feature = "system-icu")]
                segmenter: self.install_segmenter(namespace, object, function, _iterator)?,
            },
            number_format,
            number_format_target: method("")?,
            date_time_format,
            date_time_format_target: datetime_method("")?,
            namespace,
            locale_prototype: prototype,
            locale_constructor: constructor,
        })
    }
}

/// ECMA-262 `ToLength`.
fn to_length(value: f64) -> f64 {
    if value.is_nan() {
        return 0.0;
    }
    value.trunc().clamp(0.0, 9_007_199_254_740_991.0)
}

fn argument(args: &[R], index: usize) -> R {
    args.get(index)
        .cloned()
        .unwrap_or(R::Scalar(Word::UNDEFINED))
}

impl Runtime<'_> {
    pub(crate) fn intl_is_string(&self, value: &R) -> bool {
        value.is_string_like()
    }

    pub(crate) fn intl_is_object(&self, value: &R) -> bool {
        matches!(value, R::Object(_) | R::RegExp { .. })
    }

    pub(crate) fn intl_is_string_or_object(&self, value: &R) -> bool {
        self.intl_is_string(value) || self.intl_is_object(value)
    }

    pub(crate) fn intl_is_locale(&self, value: &R) -> bool {
        matches!(value, R::Object(object) if self.realm.locales.get(object.identity()).is_some())
    }

    /// The string or `Intl.Locale` locale that `CanonicalizeLocaleList` handles as one entry.
    pub(crate) fn intl_single_locale(&self, value: &R) -> Result<Option<String>, Error> {
        if value.is_string_like() {
            let units = value.try_string_units(HOST_STRING_LIMIT)?;
            return Ok(Some(String::from_utf16_lossy(&units)));
        }
        if let R::Object(object) = value
            && let Some(locale) = self.realm.locales.get(object.identity())
        {
            return Ok(Some(locale.to_string()));
        }
        Ok(None)
    }

    /// `ToObject`, with the nullish TypeError that `Object(value)` does not throw.
    pub(crate) fn intl_to_object(&self, value: &R, site: Site<'_>) -> Result<R, Error> {
        match value {
            R::Object(_) | R::RegExp { .. } => Ok(value.clone()),
            R::Scalar(word) if word.is_undefined_or_null() => {
                Err(self.throw_type_error("Cannot convert undefined or null to object", site))
            }
            R::Scalar(word) if word.is_number() || word.is_boolean() => {
                self.realm.box_scalar(*word, None)
            }
            R::String(_) | R::Rope(_) => self.realm.box_text(value, site.offset, None),
            R::Symbol(symbol) => self.realm.symbol_wrapper(symbol),
            R::BigInt(bigint) => self.realm.box_bigint(bigint),
            R::Scalar(_) => Err(Error::Unsupported {
                offset: site.offset,
                opcode: "Intl ToObject",
            }),
        }
    }

    /// `ToLength(Get(object, "length"))` with the locale-list bound.
    pub(crate) fn intl_list_length(&self, value: &R, site: Site<'_>) -> Result<R, Error> {
        let length = to_length(value.try_to_number()?);
        if length > crate::intl::MAX_LOCALE_LIST_LENGTH as f64 {
            return Err(self.throw_range_error("locale list has too many entries", site));
        }
        Ok(Word::from_number_purified(length).into())
    }

    /// Canonicalizes a string locale, throwing the `Intl.getCanonicalLocales` RangeError.
    pub(crate) fn intl_canonicalize(&self, value: &R, site: Site<'_>) -> Result<R, Error> {
        let units = value.try_string_units(HOST_STRING_LIMIT)?;
        let tag = String::from_utf16_lossy(&units);
        match crate::intl::canonicalize_language_tag(&tag) {
            Some(canonical) => Ok(R::text(&canonical)),
            None => Err(self.throw_range_error(&format!("invalid language tag: {tag}"), site)),
        }
    }

    /// Allocates the branded `Intl.Locale` with the new target's prototype.
    fn create_intl_locale(
        &self,
        target: &R,
        prototype: &R,
        locale: Rc<Locale>,
    ) -> Result<R, Error> {
        let parent = match prototype {
            R::Object(object) => object.identity(),
            _ => self.realm.constructor_roots(target)?.intl_locale,
        };
        self.realm.collect()?;
        let id = self
            .realm
            .space
            .new_object(Some(parent))
            .map_err(|_| Error::Heap)?;
        self.realm.locales.set(id, locale);
        Ok(R::Object(self.realm.root(id)?))
    }

    /// `new Intl.Locale(tag, options)`: the frame already converted the tag and each string
    /// option; `args` is target, prototype, tag, then the options in constructor order.
    pub(crate) fn intl_locale_create(&self, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let target = argument(args, 0);
        let prototype = argument(args, 1);
        let tag = argument(args, 2);
        let units = tag.try_string_units(HOST_STRING_LIMIT)?;
        let tag = String::from_utf16_lossy(&units);
        let text = |index: usize| -> Result<Option<String>, Error> {
            let value = argument(args, index);
            if value.as_scalar().is_some_and(Word::is_undefined) {
                return Ok(None);
            }
            let units = value.try_string_units(HOST_STRING_LIMIT)?;
            Ok(Some(String::from_utf16_lossy(&units)))
        };
        let numeric_value = argument(args, 12);
        let numeric = if numeric_value.as_scalar().is_some_and(Word::is_undefined) {
            None
        } else {
            Some(numeric_value.truthy())
        };
        let options = LocaleOptions {
            language: text(3)?,
            script: text(4)?,
            region: text(5)?,
            variants: text(6)?,
            calendar: text(7)?,
            collation: text(8)?,
            first_day_of_week: text(9)?,
            hour_cycle: text(10)?,
            case_first: text(11)?,
            numeric,
            numbering_system: text(13)?,
        };
        let locale = Locale::new(&tag, options)
            .map_err(|error| self.throw_range_error(error.message(), site))?;
        self.create_intl_locale(&target, &prototype, Rc::new(locale))
    }

    /// One `Intl.Locale.prototype` getter or `toString`/`baseName`.
    pub(crate) fn intl_locale_get(
        &self,
        name: &str,
        receiver: &R,
        site: Site<'_>,
    ) -> Result<R, Error> {
        use crate::intl::services;
        if let Some(key) = name.strip_prefix("check ") {
            if receiver.as_scalar().is_some_and(Word::is_undefined) {
                return Ok(receiver.clone());
            }
            let value = receiver.try_display(HOST_STRING_LIMIT)?;
            let mut o = LocaleOptions::default();
            match key {
                "tag" => {
                    if !crate::intl::is_structurally_valid_language_tag(&value) {
                        return Err(self.throw_range_error("invalid language tag", site));
                    }
                }
                "language" => o.language = Some(value),
                "script" => o.script = Some(value),
                "region" => o.region = Some(value),
                "variants" => o.variants = Some(value),
                "calendar" => o.calendar = Some(value),
                "collation" => o.collation = Some(value),
                "firstDayOfWeek" => o.first_day_of_week = Some(value),
                "hourCycle" => o.hour_cycle = Some(value),
                "caseFirst" => o.case_first = Some(value),
                "numberingSystem" => o.numbering_system = Some(value),
                _ => unreachable!(),
            }
            o.validate()
                .map_err(|e| self.throw_range_error(e.message(), site))?;
            return Ok(receiver.clone());
        }
        if name == "supportedValuesOf" {
            let key = receiver.try_display(HOST_STRING_LIMIT)?;
            let values = services::supported_values(&key)
                .ok_or_else(|| self.throw_range_error(&format!("invalid key: {key}"), site))?;
            return self.array(values.into_iter().map(R::text).collect());
        }
        let locale = match receiver {
            R::Object(object) => self.realm.locales.get(object.identity()),
            _ => None,
        };
        let Some(locale) = locale else {
            return Err(self.throw_type_error(
                &format!("Intl.Locale.prototype.{name} called on value that's not a Locale"),
                site,
            ));
        };
        let option = |value: Option<String>| match value {
            Some(text) => R::text(&text),
            None => Word::UNDEFINED.into(),
        };
        let list = |preferred: Option<String>, values: &str| {
            if let Some(value) = preferred.filter(|v| !v.is_empty()) {
                return self.array(vec![R::text(&value)]);
            }
            self.array(
                values
                    .split(',')
                    .filter(|v| *v != "-")
                    .map(R::text)
                    .collect(),
            )
        };
        let info = |fields: Vec<(&str, R)>| -> Result<R, Error> {
            let object = self.realm.create(None)?;
            for (key, value) in fields {
                self.realm.define_data(
                    &object,
                    R::text(key),
                    value,
                    crate::interpreter::FIELD_ATTRIBUTES,
                    0,
                )?;
            }
            Ok(object)
        };
        Ok(match name {
            "maximize" | "minimize" => {
                let object = self
                    .realm
                    .create_with_prototype(self.realm.prototypes()?.intl_locale)?;
                self.realm.locales.set(
                    object.object()?.identity(),
                    Rc::new(locale.likely_subtags(name == "minimize")),
                );
                object
            }
            "getCalendars" => list(locale.calendar(), locale.defaults().calendars)?,
            "getCollations" => list(locale.collation(), locale.profile()[5])?,
            "getHourCycles" => {
                let preferred = locale.hour_cycle();
                if preferred.as_deref().is_none_or(str::is_empty)
                    && !locale.pattern_numbers_available()
                {
                    return Err(self.throw_type_error("invalid locale", site));
                }
                list(preferred, locale.defaults().clock)?
            }
            "getNumberingSystems" => list(locale.numbering_system(), locale.profile()[2])?,
            "getTimeZones" => match locale.region() {
                Some(code) => list(None, services::region(code).zones)?,
                None => Word::UNDEFINED.into(),
            },
            "getTextInfo" => info(vec![("direction", R::text(locale.profile()[6]))])?,
            "getWeekInfo" => {
                let defaults = locale.defaults();
                let day = locale
                    .first_day_of_week()
                    .and_then(|fw| services::DAYS.iter().position(|&d| d == fw))
                    .map_or(defaults.first, |n| n as i32 + 1);
                let weekend = self.array(
                    defaults
                        .weekend
                        .split(',')
                        .map(|d| Word::from_i32(d.parse().unwrap()).into())
                        .collect(),
                )?;
                info(vec![
                    ("firstDay", Word::from_i32(day).into()),
                    ("weekend", weekend),
                ])?
            }
            "firstDayOfWeek" => option(locale.first_day_of_week()),
            "toString" => R::text(&locale.to_string()),
            "baseName" => R::text(&locale.base_name()),
            "language" => R::text(locale.language()),
            "script" => option(locale.script().map(str::to_owned)),
            "region" => option(locale.region().map(str::to_owned)),
            "variants" => option(locale.variants()),
            "calendar" => option(locale.calendar()),
            "collation" => option(locale.collation()),
            "hourCycle" => option(locale.hour_cycle()),
            "caseFirst" => option(locale.case_first()),
            "numberingSystem" => option(locale.numbering_system()),
            "numeric" => Word::from_bool(locale.numeric()).into(),
            _ => {
                return Err(Error::Unsupported {
                    offset: site.offset,
                    opcode: "Intl.Locale method",
                });
            }
        })
    }
}
