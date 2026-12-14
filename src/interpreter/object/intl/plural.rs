// SPDX-License-Identifier: BSD-3-Clause
//! ECMA-402 PluralRules. The portable CLDR snapshot is described in
//! plural_data.js and LICENSE-UNICODE. Live ICU uses the same digit options.
use super::*;

impl Realm {
    pub(super) fn install_plural(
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
                    crate::intl::Service::Plural,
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
        self.name_intrinsic(ctor, function, "PluralRules", 0.)?;
        self.host_constructors.borrow_mut().insert(
            ctor,
            HostConstructor::IntlService(crate::intl::Service::Plural),
        );
        define(namespace, "PluralRules", ctor, true)?;
        define(ctor, "prototype", prototype, false)?;
        self.define_tag(prototype, "Intl.PluralRules")?;
        for name in ["select", "selectRange", "resolvedOptions"] {
            define(prototype, name, method(name)?, true)?;
        }
        define(prototype, "constructor", ctor, true)?;
        Ok(prototype)
    }
}

// Rule availability is independent of localized decimal symbols. Manx and
// Slovenian use the same decimal digit rounding as the default formatter.
#[cfg(not(feature = "system-icu"))]
static LOCALES: std::sync::LazyLock<Vec<String>> = std::sync::LazyLock::new(|| {
    let mut locales = number::available_locales().to_vec();
    locales.extend(["gv", "gv-IM", "sl", "sl-SI"].map(String::from));
    locales
});

fn available() -> &'static [String] {
    #[cfg(feature = "system-icu")]
    {
        number::available_locales()
    }
    #[cfg(not(feature = "system-icu"))]
    {
        &LOCALES
    }
}

#[derive(PartialEq, Eq)]
pub(super) struct Key {
    locale: String,
    kind: &'static str,
    options: crate::intl_number_format::NumberFormatOptions,
}

pub(super) struct Rules {
    locale: String,
    decimal: number::Formatter,
    kind: &'static str,
    categories: String,
    #[cfg(feature = "system-icu")]
    live: icu::Plural,
    #[cfg(not(feature = "system-icu"))]
    ranges: &'static str,
}

impl Rules {
    fn locale(&self) -> &str {
        &self.locale
    }

    #[cfg(not(feature = "system-icu"))]
    fn select(&self, value: &R) -> Result<&'static str, Error> {
        let (coefficient, exponent) = self.decimal.plural_coefficient(value)?;
        let Some(coefficient) = coefficient else {
            return Ok("other");
        };
        let locale = self.locale();
        let lang = locale.split('-').next().unwrap_or(locale);
        // Shift the decimal point without converting rounded decimal digits
        // back to a binary float. CLDR tests both visible zeros and integer
        // remainders, even for values beyond the exact integer range of f64.
        let (integer, fraction) = coefficient.split_once('.').unwrap_or((&coefficient, ""));
        let point = integer.len() as i32 + exponent;
        let mut i = 0u32;
        let mut fractional = false;
        for (index, digit) in integer.bytes().chain(fraction.bytes()).enumerate() {
            if (index as i32) < point {
                // Preserve exact small integers and the last six digits.
                i = retained_digits(i * 10 + u32::from(digit - b'0'));
            } else {
                fractional |= digit != b'0';
            }
        }
        let visible = fraction.len() as i32 > exponent;
        for _ in 0..(exponent - fraction.len() as i32) {
            i = retained_digits(i * 10);
        }
        // ICU evaluates the CLDR n operand as a double *after* formatting.
        // Retain the decimal operands for tests of i and visible fraction digits.
        let pair = if point >= 16 && (self.kind == "ordinal" || lang == "ar") {
            let n = format!("{coefficient}e{exponent}")
                .parse::<f64>()
                .map_err(|_| Error::Heap)?;
            (n.abs() % 100.) as u32
        } else {
            i % 100
        };
        let last = pair % 10;
        if self.kind == "ordinal" {
            if fractional {
                return Ok("other");
            }
            return Ok(match lang {
                "en" if last == 1 && pair != 11 => "one",
                "en" if last == 2 && pair != 12 => "two",
                "en" if last == 3 && pair != 13 => "few",
                "sv" if matches!(last, 1 | 2) && !matches!(pair, 11 | 12) => "one",
                "fr" if i == 1 => "one",
                "it" if matches!(i, 8 | 11 | 80 | 800) => "many",
                "hi" | "bn" if i == 1 => "one",
                "bn" if matches!(i, 5 | 7..=10) => "one",
                "hi" | "bn" if matches!(i, 2 | 3) => "two",
                "hi" | "bn" if i == 4 => "few",
                "hi" | "bn" if i == 6 => "many",
                _ => "other",
            });
        }
        let million =
            exponent >= 6 || (exponent == 0 && !visible && i != 0 && i.is_multiple_of(1_000_000));
        Ok(match lang {
            "fr" | "it" | "es" | "pt" if million => "many",
            "fr" if i <= 1 => "one",
            "pt" if locale != "pt-PT" && i <= 1 => "one",
            "en" | "de" | "nl" | "it" | "sv" | "pt" if i == 1 && !visible => "one",
            "es" if i == 1 && !fractional => "one",
            "hi" | "bn" | "fa" if i == 0 || (i == 1 && !fractional) => "one",
            "he" if (i == 1 && !visible) || (i == 0 && visible) => "one",
            "he" if i == 2 && !visible => "two",
            "gv" if visible => "many",
            "gv" if last == 1 => "one",
            "gv" if last == 2 => "two",
            "gv" if pair.is_multiple_of(20) => "few",
            "sl" if visible || matches!(pair, 3 | 4) => "few",
            "sl" if pair == 1 => "one",
            "sl" if pair == 2 => "two",
            "ar" if !fractional => match i {
                0 => "zero",
                1 => "one",
                2 => "two",
                _ if (3..=10).contains(&pair) => "few",
                _ if pair >= 11 => "many",
                _ => "other",
            },
            "ru" | "pl" if !visible => {
                if i == 1 || (lang == "ru" && last == 1 && pair != 11) {
                    "one"
                } else if (2..=4).contains(&last) && !(12..=14).contains(&pair) {
                    "few"
                } else {
                    "many"
                }
            }
            _ => "other",
        })
    }

    #[cfg(not(feature = "system-icu"))]
    fn range(&self, start: &str, end: &str) -> Result<&'static str, Error> {
        let categories = self.categories.split(',');
        let index = |key: &str| categories.clone().position(|s| s == key).ok_or(Error::Heap);
        let n = index(start)? * categories.clone().count() + index(end)?;
        self.ranges.split(',').nth(n).ok_or(Error::Heap)
    }
}

#[cfg(not(feature = "system-icu"))]
fn retained_digits(n: u32) -> u32 {
    if n < 1_000_000 {
        n
    } else {
        1_000_000 + n % 1_000_000
    }
}

impl Runtime<'_> {
    pub(crate) fn intl_plural(&self, name: &str, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let realm = self.realm();
        let first = &args[0];
        match name {
            "type" => {
                if !matches!(
                    number::text(first)?.as_deref(),
                    None | Some("cardinal" | "ordinal")
                ) {
                    return Err(self.throw_range_error("invalid plural rule type", site));
                }
                return Ok(Word::UNDEFINED.into());
            }
            "supportedLocalesOf" => {
                let locales =
                    crate::intl::lookup_supported_locales(available(), &number::list(first)?);
                return self.array(locales.iter().map(|v| R::text(v)).collect());
            }
            "create" => {
                let kind = if number::text(&args[3])?.as_deref() == Some("ordinal") {
                    "ordinal"
                } else {
                    "cardinal"
                };
                let locale =
                    crate::intl::lookup_matcher(available(), &number::list(&args[2])?, "en-US")
                        .locale;
                let options = self.number_options(&args[4..], site)?;
                let rules = realm.locales.plural_cache.resolve(
                    realm.current_global(),
                    Key {
                        locale,
                        kind,
                        options,
                    },
                    |key| {
                        let locale = key.locale.clone();
                        let kind = key.kind;
                        let decimal =
                            number::Formatter::plural(&locale, &key.options).map_err(|_| {
                                self.throw_range_error("invalid plural rules options", site)
                            })?;
                        #[cfg(feature = "system-icu")]
                        let (live, categories) = icu::Plural::new(&locale, kind == "ordinal")
                            .ok_or_else(|| {
                                self.throw_type_error("failed to initialize PluralRules", site)
                            })?;
                        #[cfg(not(feature = "system-icu"))]
                        let (categories, ranges) = {
                            let key = if locale == "pt-PT" {
                                locale.as_str()
                            } else {
                                locale.split('-').next().ok_or(Error::Heap)?
                            };
                            include_str!("plural_data.tsv")
                                .lines()
                                .find_map(|line| {
                                    let mut fields = line.split('\t');
                                    if fields.next()? != key || fields.next()? != kind {
                                        return None;
                                    }
                                    Some((fields.next()?, fields.next()?))
                                })
                                .ok_or(Error::Heap)?
                        };
                        Ok::<_, Error>(Rules {
                            locale,
                            decimal,
                            kind,
                            #[cfg(feature = "system-icu")]
                            live,
                            #[cfg(feature = "system-icu")]
                            categories,
                            #[cfg(not(feature = "system-icu"))]
                            categories: categories.into(),
                            #[cfg(not(feature = "system-icu"))]
                            ranges,
                        })
                    },
                )?;
                let parent = match &args[1] {
                    R::Object(o) => o.identity(),
                    _ => realm.constructor_roots(first)?.services.plural,
                };
                realm.collect()?;
                let id = realm
                    .space
                    .new_object(Some(parent))
                    .map_err(|_| Error::Heap)?;
                realm.locales.plurals.borrow_mut().insert(id, rules);
                return realm.load(id);
            }
            _ => {}
        }
        let rule = match first {
            R::Object(obj) => realm.locales.plurals.borrow().get(&obj.identity()).cloned(),
            _ => None,
        }
        .ok_or_else(|| self.throw_type_error("expected an Intl.PluralRules object", site))?;
        match name {
            "resolvedOptions" => {
                let obj = realm.create(None)?;
                self.number_field(&obj, "locale", R::text(rule.locale()))?;
                self.number_field(&obj, "type", R::text(rule.kind))?;
                self.notation_fields(&obj, &rule.decimal)?;
                self.digit_fields(&obj, &rule.decimal)?;
                let categories = self.array(rule.categories.split(',').map(R::text).collect())?;
                self.number_field(&obj, "pluralCategories", categories)?;
                self.rounding_fields(&obj, &rule.decimal)?;
                Ok(obj)
            }
            "checkRange"
                if args[1..]
                    .iter()
                    .any(|v| v.as_scalar().is_some_and(Word::is_undefined)) =>
            {
                Err(self.throw_type_error("selectRange requires two arguments", site))
            }
            "check" | "checkRange" => Ok(Word::UNDEFINED.into()),
            #[cfg(feature = "system-icu")]
            "select" | "selectRange" => {
                let a = rule.decimal.input(&args[1])?;
                let b = if name == "selectRange" {
                    let b = rule.decimal.input(&args[2])?;
                    if a.value.is_nan() || b.value.is_nan() {
                        return Err(self.throw_range_error("invalid plural range", site));
                    }
                    Some(b)
                } else {
                    None
                };
                let category = rule
                    .live
                    .select(&rule.decimal.live, &a, b.as_ref())
                    .ok_or_else(|| self.throw_type_error("failed to select plural rule", site))?;
                Ok(R::text(&category))
            }
            #[cfg(not(feature = "system-icu"))]
            "select" => Ok(R::text(rule.select(&args[1])?)),
            #[cfg(not(feature = "system-icu"))]
            "selectRange" => {
                let a = &args[1];
                let b = &args[2];
                let nan = |v: &R| -> Result<bool, Error> {
                    Ok(!v.is_bigint() && v.try_to_number()?.is_nan())
                };
                let invalid_start = nan(a)?;
                if nan(b)? || invalid_start {
                    return Err(self.throw_range_error("invalid plural range", site));
                }
                Ok(R::text(rule.range(rule.select(a)?, rule.select(b)?)?))
            }
            _ => Err(Error::Heap),
        }
    }
}
