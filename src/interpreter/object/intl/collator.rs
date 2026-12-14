// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//! Script-visible `Intl.Collator`, installed only when the build can collate.
//! Behavior follows WebKit `runtime/IntlCollator{,Constructor,Prototype}.cpp` at
//! 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b; the notices are in `src/intl.rs`.

use super::*;
use crate::collator::{self, Attributes, CaseFirst, Sensitivity};
use crate::intl::{self, LocaleData, LocaleMatcher, ResolveLocaleOptions};

struct Keywords {
    search: bool,
}

impl LocaleData for Keywords {
    fn supported_values(&mut self, locale: &str, key: &str) -> Vec<String> {
        let fixed: &[&str] = match key {
            // The first collation is the locale's default, spelled "".
            "co" => {
                let mut values = vec![String::new()];
                if !self.search {
                    values.extend(collator::collations(locale));
                }
                return values;
            }
            "kf" => &["false", "lower", "upper"],
            _ => &["false", "true"],
        };
        fixed.iter().map(|&s| s.to_owned()).collect()
    }
}

pub(super) struct Instance {
    locale: String,
    search: bool,
    collation: String,
    attributes: Attributes,
    ignore_punctuation: bool,
    collator: Rc<collator::Collator>,
    bound: Value,
}

fn undefined(value: &R) -> bool {
    value.as_scalar().is_some_and(Word::is_undefined)
}

fn text(value: &R) -> Result<Option<String>, Error> {
    if undefined(value) {
        Ok(None)
    } else {
        value.try_display(HOST_STRING_LIMIT).map(Some)
    }
}

fn units(value: &R) -> Vec<u16> {
    match value.as_utf16() {
        Some(units) => units.to_vec(),
        None => (0..value.string_len().unwrap_or(0))
            .filter_map(|i| value.code_unit_at(i))
            .collect(),
    }
}

impl Runtime<'_> {
    /// `args` are the target, its prototype, the canonical locales and then the
    /// options in the order they were read.
    fn collator_create(&self, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let [
            target,
            prototype,
            locales,
            usage,
            collation,
            numeric,
            case_first,
            sensitivity,
            ignore,
        ] = args
        else {
            return Err(Error::Heap);
        };
        let realm = self.realm();
        let roots = realm.prototypes()?;
        let parent = match prototype {
            R::Object(o) if o.is_proxy() => return Err(proxy::unsupported()),
            R::Object(o) => o.identity(),
            _ if undefined(target) => roots.collator,
            _ => realm.constructor_roots(target)?.collator,
        };
        let search = text(usage)?.as_deref() == Some("search");
        let requested: Vec<String> = {
            let array = locales.object()?;
            (0..array.array_length()?)
                .map(|i| array.array_get(i)?.try_display(HOST_STRING_LIMIT))
                .collect::<Result<_, _>>()?
        };
        let mut options = ResolveLocaleOptions::new();
        if let Some(collation) = text(collation)? {
            options.set("co", collation);
        }
        if let Some(numeric) = numeric.as_scalar().and_then(Word::as_bool) {
            options.set("kn", if numeric { "true" } else { "false" });
        }
        if let Some(case_first) = text(case_first)? {
            options.set("kf", case_first);
        }
        let resolved = intl::resolve_locale(
            collator::available_locales(),
            &requested,
            "en-US",
            LocaleMatcher::Lookup,
            &options,
            &["co", "kf", "kn"],
            &mut Keywords { search },
        );
        let extension = |key: &str| {
            resolved
                .extensions
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.as_str())
        };
        let collation = extension("co").filter(|c| !c.is_empty());
        let attributes = Attributes {
            sensitivity: match text(sensitivity)?.as_deref() {
                Some("base") => Sensitivity::Base,
                Some("accent") => Sensitivity::Accent,
                Some("case") => Sensitivity::Case,
                _ => Sensitivity::Variant,
            },
            case_first: match extension("kf") {
                Some("upper") => CaseFirst::Upper,
                Some("lower") => CaseFirst::Lower,
                _ => CaseFirst::False,
            },
            numeric: extension("kn") == Some("true"),
            ignore_punctuation: ignore.as_scalar().and_then(Word::as_bool),
        };
        // ucol_setAttribute has no usage setting, so it travels in the locale.
        let data_locale = match (search, collation) {
            (true, _) => format!("{}-u-co-search", resolved.data_locale),
            (false, Some(collation)) => format!("{}-u-co-{collation}", resolved.data_locale),
            (false, None) => resolved.data_locale.clone(),
        };
        let collator = realm.locales.collator_cache.resolve(
            realm.current_global(),
            (data_locale, attributes),
            |(locale, opts)| {
                collator::Collator::open(locale, *opts)
                    .ok_or_else(|| self.throw_type_error("failed to initialize Collator", site))
            },
        )?;
        realm.collect()?;
        let id = realm
            .space
            .new_object(Some(parent))
            .map_err(|_| Error::Heap)?;
        let object = realm.load(id)?;
        let bound = self.bind_function(&[
            realm.load(roots.collator_compare)?,
            object.clone(),
            self.array(vec![])?,
            Word::from_i32(2).into(),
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
        // As for NumberFormat: the bound function traces its receiver, and this
        // edge traces the function so `compare` keeps its identity.
        let function = bound.object()?.identity();
        realm
            .space
            .set_edge_source(id, Rc::new(move |visit| visit(function)))
            .map_err(|_| Error::Heap)?;
        realm.locales.collators.borrow_mut().insert(
            id,
            Rc::new(Instance {
                locale: resolved.locale.clone(),
                search,
                collation: collation.unwrap_or("default").to_owned(),
                attributes,
                ignore_punctuation: collator.ignores_punctuation(),
                collator,
                bound: function,
            }),
        );
        Ok(object)
    }

    pub(crate) fn intl_collator_method(
        &self,
        name: &str,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        let first = &args[0];
        match name {
            "create" => self.collator_create(args, site),
            "usage" | "sensitivity" | "caseFirst" => {
                let (allowed, message): (&[&str], &str) = match name {
                    "usage" => (
                        &["sort", "search"],
                        "usage must be either \"sort\" or \"search\"",
                    ),
                    "caseFirst" => (
                        &["upper", "lower", "false"],
                        "caseFirst must be either \"upper\", \"lower\", or \"false\"",
                    ),
                    _ => (
                        &["base", "accent", "case", "variant"],
                        "sensitivity must be either \"base\", \"accent\", \"case\", or \"variant\"",
                    ),
                };
                match text(first)? {
                    Some(value) if !allowed.contains(&value.as_str()) => {
                        Err(self.throw_range_error(message, site))
                    }
                    _ => Ok(first.clone()),
                }
            }
            "collation" => {
                match text(first)? {
                    Some(value) if !intl::is_unicode_locale_identifier_type(&value) => Err(self
                        .throw_range_error("collation is not a well-formed collation value", site)),
                    _ => Ok(first.clone()),
                }
            }
            "boolean" if undefined(first) => Ok(first.clone()),
            "boolean" => Ok(Word::from_bool(first.truthy()).into()),
            "supportedLocalesOf" => {
                let array = first.object()?;
                let requested = (0..array.array_length()?)
                    .map(|i| array.array_get(i)?.try_display(HOST_STRING_LIMIT))
                    .collect::<Result<Vec<_>, _>>()?;
                let locales =
                    intl::lookup_supported_locales(collator::available_locales(), &requested);
                self.array(locales.iter().map(|s| R::text(s)).collect())
            }
            _ => {
                let instance = match first {
                    R::Object(o) => self
                        .realm()
                        .locales
                        .collators
                        .borrow()
                        .get(&o.identity())
                        .cloned(),
                    _ => None,
                };
                let Some(instance) = instance else {
                    let method = if name == "resolvedOptions" {
                        name
                    } else {
                        "compare"
                    };
                    let message = format!(
                        "Intl.Collator.prototype.{method} called on value that's not a Collator"
                    );
                    return Err(self.throw_type_error(&message, site));
                };
                match name {
                    "brand" => Ok(Word::UNDEFINED.into()),
                    "get compare" => self.realm().load(instance.bound),
                    "resolvedOptions" => self.collator_resolved(&instance),
                    _ => match instance
                        .collator
                        .compare(&units(&args[1]), &units(&args[2]))
                    {
                        Some(order) => Ok(Word::from_i32(order).into()),
                        None => Err(Error::StringLimit),
                    },
                }
            }
        }
    }

    fn collator_resolved(&self, instance: &Instance) -> Result<R, Error> {
        let object = self.realm().create(None)?;
        let attributes = instance.attributes;
        for (name, value) in [
            ("locale", R::text(&instance.locale)),
            (
                "usage",
                R::text(if instance.search { "search" } else { "sort" }),
            ),
            (
                "sensitivity",
                R::text(match attributes.sensitivity {
                    Sensitivity::Base => "base",
                    Sensitivity::Accent => "accent",
                    Sensitivity::Case => "case",
                    Sensitivity::Variant => "variant",
                }),
            ),
            (
                "ignorePunctuation",
                Word::from_bool(instance.ignore_punctuation).into(),
            ),
            ("collation", R::text(&instance.collation)),
            ("numeric", Word::from_bool(attributes.numeric).into()),
            (
                "caseFirst",
                R::text(match attributes.case_first {
                    CaseFirst::Upper => "upper",
                    CaseFirst::Lower => "lower",
                    CaseFirst::False => "false",
                }),
            ),
        ] {
            self.realm().define_data(
                &object,
                R::text(name),
                value,
                crate::interpreter::FIELD_ATTRIBUTES,
                0,
            )?;
        }
        Ok(object)
    }
}
