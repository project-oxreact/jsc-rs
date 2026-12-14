// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//! Script-visible NumberFormat. The system-icu build shares ICU formatting
//! primitives with PluralRules and RelativeTimeFormat. Portable builds
//! use the bounded snapshots from number_data.js and number_patterns.js.
//!
//! Behavior follows WebKit runtime/IntlNumberFormat{,Constructor,Prototype}.cpp
//! and IntlNumberFormatInlines.h at 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
/*
 * Copyright (C) 2015 Andy VanWagoner (andy@vanwagoner.family)
 * Copyright (C) 2016 Sukolsak Sakshuwong (sukolsak@gmail.com)
 * Copyright (C) 2016-2023 Apple Inc. All rights reserved.
 * Copyright (C) 2026 Igalia S.L.
 * Copyright (C) 2020 Sony Interactive Entertainment Inc.
 *
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the following conditions
 * are met:
 * 1. Redistributions of source code must retain the above copyright
 *    notice, this list of conditions and the following disclaimer.
 * 2. Redistributions in binary form must reproduce the above copyright
 *    notice, this list of conditions and the following disclaimer in the
 *    documentation and/or other materials provided with the distribution.
 *
 * THIS SOFTWARE IS PROVIDED BY APPLE INC. AND ITS CONTRIBUTORS ``AS IS''
 * AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO,
 * THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
 * PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL APPLE INC. OR ITS CONTRIBUTORS
 * BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR
 * CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF
 * SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS
 * INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN
 * CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE)
 * ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF
 * THE POSSIBILITY OF SUCH DAMAGE.
 */

mod patterns;
pub(super) use patterns::duration_unit;
#[cfg(not(feature = "system-icu"))]
mod compound;
#[cfg(not(feature = "system-icu"))]
mod range;
use super::*;
use crate::intl;
#[cfg(not(feature = "system-icu"))]
use crate::intl::{LocaleMatcher, ResolveLocaleOptions};
use crate::intl_number_format::*;
use std::sync::LazyLock;

#[cfg(not(feature = "system-icu"))]
struct Data {
    locales: Vec<String>,
    rows: HashMap<&'static str, Vec<Symbols>>,
}

#[cfg(not(feature = "system-icu"))]
#[derive(Clone)]
struct Symbols {
    system: String,
    decimal_grouping: (usize, bool),
    percent_grouping: (usize, bool),
    symbols: NumberSymbols,
    minus: [String; 2],
    plus: [String; 2],
    percent: [String; 2],
    exponent: [String; 2],
}

#[cfg(not(feature = "system-icu"))]
fn decode(field: &str) -> String {
    field
        .split(',')
        .filter(|s| !s.is_empty())
        .map(|s| {
            let code = u32::from_str_radix(s, 16).expect("hex in number_data.tsv");
            char::from_u32(code).expect("Unicode scalar in number_data.tsv")
        })
        .collect()
}

#[cfg(not(feature = "system-icu"))]
static DATA: LazyLock<Data> = LazyLock::new(|| {
    let mut data = Data {
        locales: Vec::new(),
        rows: HashMap::new(),
    };
    for line in include_str!("number_data.tsv").lines() {
        // Field order matches number_data.js. The trailing dot protects empty fields.
        let [
            locale,
            system,
            group_size,
            group_four,
            percent_size,
            percent_four,
            decimal,
            group,
            minus,
            plus,
            percent,
            nan,
            infinity,
            separator,
            exponent_minus,
            digits,
            before_sign,
            after_sign,
            before_plus,
            after_plus,
            before_percent,
            after_percent,
            before_exponent,
            after_exponent,
            approximately,
            separator_range,
            ".",
        ]: [&str; 27] = line
            .split('\t')
            .collect::<Vec<_>>()
            .try_into()
            .expect("columns in number_data.tsv")
        else {
            panic!("missing end of row in number_data.tsv")
        };
        let rows = data.rows.entry(locale).or_default();
        if rows.is_empty() {
            data.locales.push(locale.to_owned());
        }
        let digits = decode(digits)
            .chars()
            .map(|c| c.to_string())
            .collect::<Vec<_>>()
            .try_into()
            .expect("ten digits in number_data.tsv");
        let grouping = |size: &str, four: &str| {
            let width = match size {
                "2" => 2,
                "3" => 3,
                _ => panic!("invalid group size"),
            };
            (width, four == "0")
        };
        rows.push(Symbols {
            system: system.into(),
            decimal_grouping: grouping(group_size, group_four),
            percent_grouping: grouping(percent_size, percent_four),
            symbols: NumberSymbols {
                decimal: decode(decimal),
                group: decode(group),
                minus_sign: decode(minus),
                plus_sign: decode(plus),
                percent_sign: decode(percent),
                nan: decode(nan),
                infinity: decode(infinity),
                exponent_separator: decode(separator),
                exponent_minus_sign: decode(exponent_minus),
                digits,
                approximately_sign: decode(approximately),
                range_separator: decode(separator_range),
            },
            minus: [decode(before_sign), decode(after_sign)],
            plus: [decode(before_plus), decode(after_plus)],
            percent: [decode(before_percent), decode(after_percent)],
            exponent: [decode(before_exponent), decode(after_exponent)],
        });
    }
    data
});

#[derive(PartialEq, Eq)]
pub(super) struct Key {
    locale: intl::ResolvedLocale,
    options: NumberFormatOptions,
}

// The bound function traces a particular JS receiver and must never
// be shared by two objects, even if their immutable data is identical.
pub(super) struct Instance {
    core: Rc<Formatter>,
    bound: Value,
}
pub(super) struct Formatter {
    locale: String,
    #[cfg(feature = "system-icu")]
    pub(super) live: icu::Number,
    #[cfg(feature = "system-icu")]
    system: String,
    #[cfg(not(feature = "system-icu"))]
    data: std::borrow::Cow<'static, Symbols>,
    #[cfg(not(feature = "system-icu"))]
    default_system: &'static str,
    resolved: ResolvedNumberFormat,
    #[cfg(not(feature = "system-icu"))]
    patterns: patterns::Patterns,
}

pub(super) fn available_locales() -> &'static [String] {
    #[cfg(not(feature = "system-icu"))]
    {
        &DATA.locales
    }
    #[cfg(feature = "system-icu")]
    {
        duration::data::available()
    }
}

pub(super) fn supported(locales: &[String]) -> Vec<String> {
    intl::lookup_supported_locales(available_locales(), locales)
}

impl Formatter {
    #[cfg(not(feature = "system-icu"))]
    pub(super) fn decimal(locale: &intl::ResolvedLocale) -> Result<Self, NumberFormatError> {
        Self::from_key(&Key {
            locale: locale.clone(),
            options: NumberFormatOptions::default(),
        })
    }
    pub(super) fn plural(
        locale: &str,
        options: &NumberFormatOptions,
    ) -> Result<Self, NumberFormatError> {
        let key = Key {
            locale: Self::resolve(&[locale.into()], None),
            options: options.clone(),
        };
        #[cfg(feature = "system-icu")]
        {
            Self::build(&key, true)
        }
        #[cfg(not(feature = "system-icu"))]
        {
            Self::from_key(&key)
        }
    }
    pub(super) fn resolve(locales: &[String], system: Option<String>) -> intl::ResolvedLocale {
        #[cfg(feature = "system-icu")]
        let mut locale = duration::data::resolve(locales, system);
        #[cfg(not(feature = "system-icu"))]
        let mut locale = {
            let mut request = ResolveLocaleOptions::new();
            if let Some(system) = system {
                request.set("nu", system);
            }
            intl::resolve_locale(
                &DATA.locales,
                locales,
                "en-US",
                LocaleMatcher::Lookup,
                &request,
                &["nu"],
                &mut duration::data::Systems,
            )
        };
        if locale.extensions.is_empty() {
            #[cfg(feature = "system-icu")]
            let default = duration::data::default_system(&locale.data_locale);
            #[cfg(not(feature = "system-icu"))]
            let default = DATA.rows[locale.data_locale.as_str()][0].system.as_str();
            locale.extensions.push(("nu".into(), default.into()));
        }
        locale
    }
    #[cfg(feature = "system-icu")]
    fn from_key(key: &Key) -> Result<Self, NumberFormatError> {
        Self::build(key, false)
    }
    #[cfg(feature = "system-icu")]
    fn build(key: &Key, plural: bool) -> Result<Self, NumberFormatError> {
        let resolved = patterns::resolve(&key.options)?;
        let live = icu::Number::new(&key.locale, &resolved, plural).ok_or(
            NumberFormatError::Type("failed to initialize number formatter"),
        )?;
        Ok(Self {
            locale: key.locale.locale.clone(),
            system: key.locale.extensions[0].1.clone(),
            resolved,
            live,
        })
    }

    #[cfg(not(feature = "system-icu"))]
    fn from_key(key: &Key) -> Result<Self, NumberFormatError> {
        let resolved = &key.locale;
        let rows = &DATA.rows[resolved.data_locale.as_str()];
        let system = &resolved.extensions[0].1;
        let data = if let Some(symbols) = rows.iter().find(|row| row.system == *system) {
            std::borrow::Cow::Borrowed(symbols)
        } else {
            // The generator verifies the remaining systems share every
            // non-digit field with latn. Expand only the requested mapping.
            let mut symbols = rows
                .iter()
                .find(|row| row.system == "latn")
                .unwrap()
                .clone();
            symbols.system.clone_from(system);
            symbols.symbols.digits = duration::data::digits(system)
                .map_err(|_| NumberFormatError::Unsupported("numbering system unavailable"))?;
            std::borrow::Cow::Owned(symbols)
        };
        let digits = patterns::resolve(&key.options)?;
        let patterns = patterns::Patterns::new(&resolved.data_locale, &digits)?;
        Ok(Self {
            locale: resolved.locale.clone(),
            default_system: &rows[0].system,
            data,
            resolved: digits,
            patterns,
        })
    }

    // Preserve exact decimal strings. Zero uses the binary64 path because
    // normalizing an all-zero coefficient would discard its sign.
    #[cfg(feature = "system-icu")]
    pub(super) fn input(&self, value: &R) -> Result<icu::Input, Error> {
        self.with_input(value, |input| {
            icu::Input::new(input).ok_or(Error::StringLimit)
        })
    }
    #[cfg(feature = "system-icu")]
    fn parts(&self, value: &R) -> Result<Vec<Part>, Error> {
        let value = self.input(value)?;
        Ok(self
            .live
            .parts(&value, None)
            .ok_or(Error::Heap)?
            .into_iter()
            .map(|p| p.part)
            .collect())
    }
    #[cfg(not(feature = "system-icu"))]
    pub(super) fn parts(&self, value: &R) -> Result<Vec<Part>, Error> {
        self.with_input(value, |input| self.partition(input))
    }

    fn with_input<T>(
        &self,
        value: &R,
        apply: impl FnOnce(NumberInput<'_>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let text;
        let digits;
        let radix_integer;
        let numeric = if value.is_bigint() {
            text = value.try_display(HOST_STRING_LIMIT)?;
            NumberInput::BigIntDecimal(&text)
        } else {
            let n = value.try_to_number()?;
            #[cfg(feature = "system-icu")]
            if !value.is_string_like() {
                return apply(NumberInput::Number(n));
            }
            // ICU rounds the shortest decimal representation of a double.
            text = if value.is_string_like() {
                value.try_display(HOST_STRING_LIMIT)?
            } else {
                crate::number_format::to_string(n)
            };
            let trimmed = text.trim_matches(|c: char| {
                u16::try_from(c as u32).is_ok_and(crate::strings::is_ecmascript_whitespace)
            });
            let unsigned = trimmed.trim_start_matches(['+', '-']);
            let (base, power) = unsigned.split_once(['e', 'E']).unwrap_or((unsigned, "0"));
            let (integer, fraction) = base.split_once('.').unwrap_or((base, ""));
            digits = format!("{integer}{fraction}");
            // Non-decimal integer strings are exact even beyond 2^53.
            if matches!(
                trimmed.as_bytes(),
                [b'0', b'b' | b'B' | b'x' | b'X' | b'o' | b'O', ..]
            ) && let Ok(integer) = crate::bigint::BigInt::parse(trimmed)
            {
                radix_integer = integer.to_string();
                NumberInput::BigIntDecimal(&radix_integer)
            } else if n.is_finite()
                && digits.bytes().any(|b| b != b'0')
                && digits.bytes().all(|b| b.is_ascii_digit())
                && let Ok(power) = power.parse::<i32>()
                && let Some(exponent) = power.checked_sub(fraction.len() as i32)
                && exponent.unsigned_abs() <= MAX_ABS_EXPONENT as u32
            {
                NumberInput::ExactDecimal {
                    negative: n.is_sign_negative(),
                    digits: &digits,
                    exponent,
                }
            } else {
                NumberInput::Number(n)
            }
        };
        apply(numeric)
    }
}

fn undefined(value: &R) -> bool {
    value.as_scalar().is_some_and(Word::is_undefined)
}

pub(super) fn text(value: &R) -> Result<Option<String>, Error> {
    if undefined(value) {
        Ok(None)
    } else {
        value.try_display(HOST_STRING_LIMIT).map(Some)
    }
}

pub(super) fn list(array: &R) -> Result<Vec<String>, Error> {
    let array = array.object()?;
    (0..array.array_length()?)
        .map(|i| array.array_get(i)?.try_display(HOST_STRING_LIMIT))
        .collect()
}

#[derive(Default)]
struct Options(Vec<(OptionKey, OptionValue)>);
impl Options {
    fn add(&mut self, key: OptionKey, value: &R) -> Result<(), Error> {
        if undefined(value) {
            return Ok(());
        }
        let option = if let Some(b) = value.as_scalar().and_then(Word::as_bool) {
            OptionValue::Boolean(b)
        } else if let Some(n) = value.as_scalar().and_then(Word::as_number) {
            OptionValue::Integer(n as i64)
        } else {
            OptionValue::String(value.try_display(HOST_STRING_LIMIT)?)
        };
        self.0.push((key, option));
        Ok(())
    }
}

impl OptionSource for Options {
    fn get(&mut self, key: OptionKey) -> Result<Option<OptionValue>, NumberFormatError> {
        Ok(self
            .0
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v.clone()))
    }
}

impl Runtime<'_> {
    fn format_error(&self, e: NumberFormatError, site: Site<'_>) -> Error {
        match e {
            NumberFormatError::Type(message) => self.throw_type_error(message, site),
            _ => self.throw_range_error(&e.to_string(), site),
        }
    }

    pub(super) fn number_options(
        &self,
        args: &[R],
        site: Site<'_>,
    ) -> Result<NumberFormatOptions, Error> {
        let mut source = Options::default();
        for (&(key, _), value) in NUMBER_OPTIONS.iter().zip(args) {
            source.add(key, value)?;
        }
        NumberFormatOptions::from_source(&mut source).map_err(|e| self.format_error(e, site))
    }

    pub(crate) fn intl_number_option(
        &self,
        key: OptionKey,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        use OptionKey::*;
        let value = &args[0];
        if undefined(value) && (key != UseGrouping || undefined(&args[1])) {
            if matches!(key, Currency | Unit)
                && text(&args[1])?.as_deref()
                    == Some(if key == Currency { "currency" } else { "unit" })
            {
                return Err(self.throw_type_error(
                    if key == Currency {
                        "currency must be a string"
                    } else {
                        "unit must be a string"
                    },
                    site,
                ));
            }
            return Ok(value.clone());
        }
        let converted = match key {
            MinimumIntegerDigits
            | MinimumSignificantDigits
            | MaximumSignificantDigits
            | MinimumFractionDigits
            | MaximumFractionDigits
            | RoundingIncrement => {
                let (min, max) = match key {
                    RoundingIncrement => (1., 5000.),
                    MinimumFractionDigits | MaximumFractionDigits => (0., 100.),
                    MaximumSignificantDigits => (
                        args[1].as_scalar().and_then(Word::as_number).unwrap_or(1.),
                        21.,
                    ),
                    _ => (1., 21.),
                };
                let number = value.try_to_number()?;
                if !(min..=max).contains(&number) {
                    let name = NUMBER_OPTIONS.iter().find(|(k, _)| *k == key).unwrap().1;
                    return Err(self.throw_range_error(&format!("{name} is out of range"), site));
                }
                Word::from_number_purified(number.floor()).into()
            }
            Currency => {
                let code = value.try_display(HOST_STRING_LIMIT)?;
                if code.len() != 3 || !code.bytes().all(|b| b.is_ascii_alphabetic()) {
                    return Err(
                        self.throw_range_error("currency is not a well-formed currency code", site)
                    );
                }
                value.clone()
            }
            CurrencyDisplay
                if matches!(text(value)?.as_deref(), Some("never" | "formalSymbol")) =>
            {
                return Err(self.throw_range_error(
                    "currencyDisplay must be either \"code\", \"symbol\", or \"name\"",
                    site,
                ));
            }
            Unit => {
                // Intl.supportedValuesOf("unit") on the pinned shell. The pure
                // core uses ICU type-subtype identifiers rather than JS names.
                const UNITS: &str = "acre bit byte celsius centimeter day degree fahrenheit fluid-ounce foot gallon \
                    gigabit gigabyte gram hectare hour inch kilobit kilobyte kilogram kilometer \
                    liter megabit megabyte meter microsecond mile mile-scandinavian milliliter \
                    millimeter millisecond minute month nanosecond ounce percent petabyte pound \
                    second stone terabit terabyte week yard year";
                let unit = value.try_display(HOST_STRING_LIMIT)?;
                let simple = |name: &str| UNITS.split_ascii_whitespace().any(|u| u == name);
                let valid = match unit.split_once("-per-") {
                    Some((a, b)) => simple(a) && simple(b),
                    None => simple(&unit),
                };
                if !valid {
                    return Err(
                        self.throw_range_error("unit is not a well-formed unit identifier", site)
                    );
                }
                if text(&args[1])?.as_deref() != Some("unit") {
                    return Ok(Word::UNDEFINED.into());
                }
                value.clone()
            }
            UseGrouping if !args[1].truthy() => Word::from_bool(false).into(),
            UseGrouping if args[1].as_scalar().is_some_and(Word::is_boolean) => value.clone(),
            UseGrouping => {
                let group = value.try_display(HOST_STRING_LIMIT)?;
                if matches!(group.as_str(), "true" | "false") {
                    return Ok(Word::UNDEFINED.into());
                }
                R::text(&group)
            }
            _ => value.clone(),
        };
        // Reuse the core parser to reject bad enum values before the next Get.
        let mut source = Options::default();
        source.add(key, &converted)?;
        NumberFormatOptions::from_source(&mut source).map_err(|e| self.format_error(e, site))?;
        Ok(converted)
    }

    pub(crate) fn intl_number_create(&self, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let realm = self.realm();
        let roots = realm.prototypes()?;
        let parent = match &args[1] {
            R::Object(o) if o.is_proxy() => return Err(proxy::unsupported()),
            R::Object(o) => o.identity(),
            _ if undefined(&args[0]) => roots.number_format,
            _ => realm.constructor_roots(&args[0])?.number_format,
        };
        let options = self.number_options(&args[4..], site)?;
        realm.collect()?;
        let id = realm
            .space
            .new_object(Some(parent))
            .map_err(|_| Error::Heap)?;
        let object = realm.load(id)?;
        let bound = self.bind_function(&[
            realm.load(roots.number_format_target)?,
            object.clone(),
            self.array(vec![])?,
            Word::from_i32(1).into(),
            R::text(""),
            realm.load(roots.function_prototype)?,
        ])?;
        realm.define_data(
            &bound,
            R::text("name"),
            R::text(""),
            crate::interpreter::FUNCTION_INFO_ATTRIBUTES,
            0,
        )?;
        // The bound function already traces its receiver. Trace the reverse
        // edge too so repeated format reads preserve identity across GC.
        let function = bound.object()?.identity();
        let key = Key {
            locale: Formatter::resolve(&list(&args[2])?, text(&args[3])?),
            options,
        };
        let core = realm
            .locales
            .number_cache
            .resolve(realm.current_global(), key, Formatter::from_key)
            .map_err(|e| self.format_error(e, site))?;
        let formatter = Instance {
            core,
            bound: function,
        };
        realm
            .space
            .set_edge_source(id, Rc::new(move |visit| visit(function)))
            .map_err(|_| Error::Heap)?;
        realm
            .locales
            .numbers
            .borrow_mut()
            .insert(id, Rc::new(formatter));
        Ok(object)
    }

    pub(crate) fn intl_number_method(
        &self,
        name: &str,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        let first = &args[0];
        match name {
            "prototype" => self.realm.load(self.realm.prototypes()?.number_format),
            "isFormatter" => {
                let branded = matches!(first, R::Object(o) if self.realm.locales.numbers.borrow().contains_key(&o.identity()));
                Ok(Word::from_bool(branded).into())
            }
            "rangeStart" => {
                // ToNumber(Symbol) throws before ToPrimitive(end). NaN is
                // checked only after both arguments have been converted.
                if first.is_symbol() {
                    return Err(symbol_number_error());
                }
                Ok(Word::UNDEFINED.into())
            }
            "options" if undefined(first) => {
                // Absent options must not consult Object.prototype.
                let realm = self.realm();
                realm.collect()?;
                realm.load(realm.space.new_object(None).map_err(|_| Error::Heap)?)
            }
            "options" => self.intl_to_object(first, site),
            "localeMatcher" => {
                if !matches!(text(first)?.as_deref(), None | Some("lookup" | "best fit")) {
                    return Err(self.throw_range_error(
                        "localeMatcher must be either \"lookup\" or \"best fit\"",
                        site,
                    ));
                }
                Ok(first.clone())
            }
            "numberingSystem" => {
                if let Some(system) = text(first)?
                    && !intl::is_unicode_locale_identifier_type(&system)
                {
                    return Err(self.throw_range_error(
                        "numberingSystem is not a well-formed numbering system value",
                        site,
                    ));
                }
                Ok(first.clone())
            }
            "needFraction" => {
                // Raw digit values may have observable coercions. Only test for presence.
                let mut significant = false;
                let mut auto = true;
                for (&(key, _), value) in NUMBER_OPTIONS.iter().zip(args) {
                    match key {
                        OptionKey::MinimumSignificantDigits
                        | OptionKey::MaximumSignificantDigits => significant |= !undefined(value),
                        OptionKey::RoundingPriority => {
                            auto = matches!(text(value)?.as_deref(), None | Some("auto"))
                        }
                        _ => {}
                    }
                }
                Ok(Word::from_bool(!auto || !significant).into())
            }
            "validateDigits" => {
                let options = self.number_options(args, site)?;
                patterns::resolve(&options).map_err(|e| self.format_error(e, site))?;
                Ok(Word::UNDEFINED.into())
            }
            "supportedLocalesOf" => {
                let locales = intl::lookup_supported_locales(available_locales(), &list(first)?);
                self.array(locales.iter().map(|s| R::text(s)).collect())
            }
            _ => {
                let formatter = match first {
                    R::Object(o) => self
                        .realm()
                        .locales
                        .numbers
                        .borrow()
                        .get(&o.identity())
                        .cloned(),
                    _ => None,
                };
                let Some(formatter) = formatter else {
                    let method = match name {
                        "brand" => "formatToParts",
                        "checkRange" => "formatRange",
                        "checkRangeParts" => "formatRangeToParts",
                        "get format" | "" => "format",
                        _ => name,
                    };
                    let message = format!(
                        "Intl.NumberFormat.prototype.{method} called on value that's not a NumberFormat"
                    );
                    return Err(self.throw_type_error(&message, site));
                };
                let instance = formatter;
                let formatter = &instance.core;
                match name {
                    "brand" => Ok(Word::UNDEFINED.into()),
                    "get format" => self.realm().load(instance.bound),
                    "resolvedOptions" => self.number_resolved(formatter),
                    "" => Ok(R::text(
                        &formatter
                            .parts(&args[1])?
                            .into_iter()
                            .map(|p| p.value)
                            .collect::<String>(),
                    )),
                    "formatToParts" => self.number_parts_array(
                        formatter.parts(&args[1])?.into_iter().map(|p| (p, None)),
                    ),
                    "checkRange" | "checkRangeParts" => {
                        if undefined(&args[1]) || undefined(&args[2]) {
                            return Err(self.throw_type_error("start or end is undefined", site));
                        }
                        Ok(Word::UNDEFINED.into())
                    }
                    "formatRange" | "formatRangeToParts" => {
                        #[cfg(feature = "system-icu")]
                        let parts = {
                            let start = formatter.input(&args[1])?;
                            let end = formatter.input(&args[2])?;
                            if start.value.is_nan() || end.value.is_nan() {
                                return Err(
                                    self.throw_range_error("Passed numbers are out of range", site)
                                );
                            }
                            formatter.live.parts(&start, Some(&end)).ok_or_else(|| {
                                self.throw_type_error("failed to format a range", site)
                            })?
                        };
                        #[cfg(not(feature = "system-icu"))]
                        let parts = {
                            let start = formatter.parts(&args[1])?;
                            let end = formatter.parts(&args[2])?;
                            if start.iter().chain(&end).any(|p| p.kind == PartType::Nan) {
                                return Err(
                                    self.throw_range_error("Passed numbers are out of range", site)
                                );
                            }
                            formatter.range(start, end)
                        };
                        if name == "formatRange" {
                            Ok(R::text(
                                &parts.into_iter().map(|p| p.part.value).collect::<String>(),
                            ))
                        } else {
                            self.number_parts_array(
                                parts.into_iter().map(|p| (p.part, Some(p.source))),
                            )
                        }
                    }
                    _ => Err(Error::Unsupported {
                        offset: site.offset,
                        opcode: "Intl.NumberFormat method",
                    }),
                }
            }
        }
    }

    fn number_parts_array(
        &self,
        parts: impl ExactSizeIterator<Item = (Part, Option<RangeSource>)>,
    ) -> Result<R, Error> {
        let mut items = Vec::with_capacity(parts.len());
        for (part, source) in parts {
            let item = self.realm().create(None)?;
            self.number_field(&item, "type", R::text(part_name(part.kind)))?;
            self.number_field(&item, "value", R::text(&part.value))?;
            if let Some(source) = source {
                self.number_field(
                    &item,
                    "source",
                    R::text(match source {
                        RangeSource::StartRange => "startRange",
                        RangeSource::EndRange => "endRange",
                        RangeSource::Shared => "shared",
                    }),
                )?;
            }
            items.push(item);
        }
        self.array(items)
    }

    pub(super) fn number_field(&self, object: &R, name: &str, value: R) -> Result<(), Error> {
        self.realm().define_data(
            object,
            R::text(name),
            value,
            crate::interpreter::FIELD_ATTRIBUTES,
            0,
        )
    }

    fn number_resolved(&self, formatter: &Formatter) -> Result<R, Error> {
        let object = self.realm().create(None)?;
        let put = |name, value| self.number_field(&object, name, value);

        let r = &formatter.resolved;
        put("locale", R::text(&formatter.locale))?;
        #[cfg(feature = "system-icu")]
        let system = &formatter.system;
        #[cfg(not(feature = "system-icu"))]
        let system = &formatter.data.system;
        put("numberingSystem", R::text(system))?;
        put(
            "style",
            R::text(match r.style {
                Style::Decimal => "decimal",
                Style::Percent => "percent",
                Style::Unit => "unit",
                Style::Currency => "currency",
            }),
        )?;
        if let Some(currency) = &r.currency {
            put("currency", R::text(currency))?;
            put(
                "currencyDisplay",
                R::text(match r.currency_display {
                    CurrencyDisplay::Code => "code",
                    CurrencyDisplay::Symbol => "symbol",
                    CurrencyDisplay::NarrowSymbol => "narrowSymbol",
                    CurrencyDisplay::Name => "name",
                    CurrencyDisplay::FormalSymbol => "formalSymbol",
                    CurrencyDisplay::Never => "never",
                }),
            )?;
            put(
                "currencySign",
                R::text(match r.currency_sign {
                    CurrencySign::Standard => "standard",
                    CurrencySign::Accounting => "accounting",
                }),
            )?;
        }
        if let Some(unit) = &r.unit {
            put("unit", R::text(unit))?;
            put(
                "unitDisplay",
                R::text(patterns::unit_display(r.unit_display)),
            )?;
        }
        self.digit_fields(&object, formatter)?;
        put(
            "useGrouping",
            match r.use_grouping {
                UseGrouping::False => Word::from_bool(false).into(),
                UseGrouping::Auto => R::text("auto"),
                UseGrouping::Always => R::text("always"),
                UseGrouping::Min2 => R::text("min2"),
            },
        )?;
        self.notation_fields(&object, formatter)?;
        put(
            "signDisplay",
            R::text(match r.sign_display {
                SignDisplay::Auto => "auto",
                SignDisplay::Always => "always",
                SignDisplay::Negative => "negative",
                SignDisplay::Never => "never",
                SignDisplay::ExceptZero => "exceptZero",
            }),
        )?;
        self.rounding_fields(&object, formatter)?;
        Ok(object)
    }
    pub(super) fn digit_fields(&self, object: &R, formatter: &Formatter) -> Result<(), Error> {
        let put = |name, value| self.number_field(object, name, value);
        let r = &formatter.resolved;
        let integer = |n: u8| Word::from_i32(n.into()).into();
        put("minimumIntegerDigits", integer(r.minimum_integer_digits))?;
        if r.rounding_type != RoundingType::SignificantDigits {
            put("minimumFractionDigits", integer(r.minimum_fraction_digits))?;
            put("maximumFractionDigits", integer(r.maximum_fraction_digits))?;
        }
        if r.rounding_type != RoundingType::FractionDigits {
            put(
                "minimumSignificantDigits",
                integer(r.minimum_significant_digits),
            )?;
            put(
                "maximumSignificantDigits",
                integer(r.maximum_significant_digits),
            )?;
        }
        Ok(())
    }
    pub(super) fn notation_fields(&self, object: &R, formatter: &Formatter) -> Result<(), Error> {
        let put = |name, value| self.number_field(object, name, value);
        let r = &formatter.resolved;
        put(
            "notation",
            R::text(match r.notation {
                Notation::Standard => "standard",
                Notation::Scientific => "scientific",
                Notation::Engineering => "engineering",
                Notation::Compact => "compact",
            }),
        )?;
        if r.notation == Notation::Compact {
            put(
                "compactDisplay",
                R::text(patterns::compact_display(r.compact_display)),
            )?;
        }
        Ok(())
    }
    pub(super) fn rounding_fields(&self, object: &R, formatter: &Formatter) -> Result<(), Error> {
        let put = |name, value| self.number_field(object, name, value);
        let r = &formatter.resolved;
        put(
            "roundingIncrement",
            Word::from_i32(r.rounding_increment as i32).into(),
        )?;
        put(
            "roundingMode",
            R::text(match r.rounding_mode {
                RoundingMode::Ceil => "ceil",
                RoundingMode::Floor => "floor",
                RoundingMode::Expand => "expand",
                RoundingMode::Trunc => "trunc",
                RoundingMode::HalfCeil => "halfCeil",
                RoundingMode::HalfFloor => "halfFloor",
                RoundingMode::HalfExpand => "halfExpand",
                RoundingMode::HalfTrunc => "halfTrunc",
                RoundingMode::HalfEven => "halfEven",
            }),
        )?;
        put(
            "roundingPriority",
            R::text(match r.rounding_type {
                RoundingType::MorePrecision => "morePrecision",
                RoundingType::LessPrecision => "lessPrecision",
                RoundingType::FractionDigits | RoundingType::SignificantDigits => "auto",
            }),
        )?;
        put(
            "trailingZeroDisplay",
            R::text(match r.trailing_zero_display {
                TrailingZeroDisplay::Auto => "auto",
                TrailingZeroDisplay::StripIfInteger => "stripIfInteger",
            }),
        )?;
        Ok(())
    }
}

pub(super) fn part_name(kind: PartType) -> &'static str {
    match kind {
        PartType::Integer => "integer",
        PartType::Group => "group",
        PartType::Decimal => "decimal",
        PartType::Fraction => "fraction",
        PartType::PlusSign => "plusSign",
        PartType::MinusSign => "minusSign",
        PartType::PercentSign => "percentSign",
        PartType::ExponentSeparator => "exponentSeparator",
        PartType::ExponentMinusSign => "exponentMinusSign",
        PartType::ExponentInteger => "exponentInteger",
        PartType::ApproximatelySign => "approximatelySign",
        PartType::Literal => "literal",
        PartType::Currency => "currency",
        PartType::Unit => "unit",
        PartType::Compact => "compact",
        PartType::Nan => "nan",
        PartType::Infinity => "infinity",
    }
}
