// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//! DisplayNames follows runtime/IntlDisplayNames{,Constructor,Prototype}.cpp
//! at WebKit 6468bf53. The portable snapshot is used without system ICU.
use super::*;
use crate::intl;
#[cfg(not(feature = "system-icu"))]
use std::sync::LazyLock;

const TYPES: [&str; 6] = [
    "language",
    "region",
    "script",
    "currency",
    "calendar",
    "dateTimeField",
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Names {
    locale: &'static str,
    style: &'static str,
    kind: &'static str,
    fallback: &'static str,
    language_display: &'static str,
}

pub(super) struct Formatter {
    key: Names,
    #[cfg(feature = "system-icu")]
    live: icu::Display,
}

fn locales() -> &'static [String] {
    #[cfg(feature = "system-icu")]
    {
        duration::data::available()
    }
    #[cfg(not(feature = "system-icu"))]
    {
        &DATA.locales
    }
}

#[cfg(not(feature = "system-icu"))]
struct Data {
    locales: Vec<String>,
    names: HashMap<[&'static str; 4], &'static str>,
}

#[cfg(not(feature = "system-icu"))]
static DATA: LazyLock<Data> = LazyLock::new(|| {
    let mut locales: Vec<String> = Vec::new();
    let mut names = HashMap::new();
    for line in include_str!("display_names_data.tsv").lines() {
        let mut fields = line.splitn(5, '\t');
        let mut field = || fields.next().unwrap_or_default();
        let [locale, table, style, code, name] = [field(), field(), field(), field(), field()];
        if locales.last().is_none_or(|last| last != locale) {
            locales.push(locale.to_owned());
        }
        names.insert([locale, table, style, code], name);
    }
    Data { locales, names }
});

#[cfg(not(feature = "system-icu"))]
impl Names {
    fn entry(&self, table: &str, style: &str, code: &str) -> Option<&'static str> {
        DATA.names.get(&[self.locale, table, style, code]).copied()
    }

    /// Short and narrow names repeat the long name unless recorded.
    fn styled(&self, table: &str, code: &str) -> Option<&'static str> {
        self.entry(table, self.style, code)
            .or_else(|| self.entry(table, "long", code))
    }

    /// Standard language names repeat the dialect name unless recorded.
    fn direct(&self, code: &str) -> Option<&'static str> {
        let standard = (self.kind == "language" && self.language_display == "standard")
            .then_some("language-standard");
        let get = |table, style| self.entry(table, style, code);
        standard
            .and_then(|table| get(table, self.style))
            .or_else(|| get(self.kind, self.style))
            .or_else(|| standard.and_then(|table| get(table, "long")))
            .or_else(|| get(self.kind, "long"))
    }

    fn find(&self, code: &str) -> Option<String> {
        if self.kind != "language" {
            return self.direct(code).map(str::to_owned);
        }
        // Canonicalization writes the posix variant as a Unicode extension.
        let posix = code
            .strip_suffix("-u-va-posix")
            .map(|rest| format!("{rest}-posix"));
        let code = posix.as_deref().unwrap_or(code);
        match self.direct(code) {
            Some(name) => Some(name.to_owned()),
            None => self.composed(code),
        }
    }

    /// The name of a bare language. ICU names some codes that canonicalization
    /// keeps, such as `cmn`, as another language.
    fn language_name(&self, language: &str) -> Option<&'static str> {
        self.direct(language).or_else(|| {
            let target = DATA.names.get(&["en", "alias", "long", language])?;
            self.direct(target)
        })
    }

    fn subtag_name(&self, subtag: &str) -> Option<&'static str> {
        match subtag.len() {
            4 if subtag.starts_with(|c: char| c.is_ascii_alphabetic()) => {
                self.styled("script", subtag)
            }
            2 | 3 => self.styled("region", subtag),
            _ => self.styled("variant", subtag),
        }
    }

    /// ICU's `language (script, region, variant)` for an identifier with no
    /// name of its own. Any unnamed part, or a second variant, leaves the whole
    /// code unnamed.
    fn composed(&self, code: &str) -> Option<String> {
        let subtags: Vec<&str> = code.split('-').collect();
        let (language, parts) = subtags.split_first()?;
        let script = parts
            .first()
            .is_some_and(|s| s.len() == 4 && s.starts_with(|c: char| c.is_ascii_alphabetic()));
        let region = parts
            .get(usize::from(script))
            .is_some_and(|s| matches!(s.len(), 2 | 3));
        if parts.len() > usize::from(script) + usize::from(region) + 1 {
            return None;
        }
        let base = self.language_name(language)?;
        // A dialect entry for the language with a script or a region, not both,
        // stands for that pair before a variant.
        if self.language_display == "dialect"
            && script != region
            && let [part, rest @ ..] = parts
            && !rest.is_empty()
        {
            let pair = format!("{language}-{part}");
            if self.styled("substitute", &pair) == Some("1") {
                return self.join(self.direct(&pair)?, rest);
            }
        }
        self.join(base, parts)
    }

    fn join(&self, base: &str, parts: &[&str]) -> Option<String> {
        let names = parts
            .iter()
            .map(|subtag| self.subtag_name(subtag))
            .collect::<Option<Vec<_>>>()?;
        if names.is_empty() {
            return Some(base.to_owned());
        }
        let pattern = self.entry("pattern", "long", "name")?;
        let separator = self
            .entry("pattern", "long", "separator")?
            .strip_prefix("{0}")?
            .strip_suffix("{1}")?;
        // Parentheses inside a part become brackets of the pattern's width.
        let (open, close, open_to, close_to) = if pattern.contains('（') {
            ('（', '）', "［", "］")
        } else {
            ('(', ')', "[", "]")
        };
        let names = names
            .join(separator)
            .replace(open, open_to)
            .replace(close, close_to);
        Some(pattern.replacen("{0}", base, 1).replacen("{1}", &names, 1))
    }
}

/// The reference writes `posix` as a Unicode extension only when it is the sole
/// variant.
fn keep_posix_variant(tag: String) -> String {
    let variant =
        |s: &str| s.len() > 4 || s.len() == 4 && s.starts_with(|c: char| c.is_ascii_digit());
    match tag.strip_suffix("-u-va-posix") {
        Some(rest) if rest.split('-').skip(1).any(variant) => format!("{rest}-posix"),
        _ => tag,
    }
}

/// Validate and canonicalize a code for its type. The message is the
/// RangeError of the reference.
fn canonical_code(kind: &str, code: &str) -> Result<String, &'static str> {
    let alpha = |length| code.len() == length && code.bytes().all(|b| b.is_ascii_alphabetic());
    match kind {
        "language" => (code.split('-').all(|subtag| subtag.len() > 1) && !code.contains('_'))
            .then(|| intl::canonicalize_language_tag(code))
            .flatten()
            .map(keep_posix_variant)
            .ok_or("argument is not a language id"),
        "region" => (alpha(2) || code.len() == 3 && code.bytes().all(|b| b.is_ascii_digit()))
            .then(|| code.to_ascii_uppercase())
            .ok_or("argument is not a region subtag"),
        "script" => alpha(4)
            .then(|| {
                let lower = code.to_ascii_lowercase();
                format!("{}{}", lower[..1].to_ascii_uppercase(), &lower[1..])
            })
            .ok_or("argument is not a script subtag"),
        "currency" => alpha(3)
            .then(|| code.to_ascii_uppercase())
            .ok_or("argument is not a well-formed currency code"),
        "calendar" => intl::is_unicode_locale_identifier_type(code)
            .then(|| match code.to_ascii_lowercase() {
                // ICU's name for the calendar that BCP 47 calls ethioaa.
                long if long == "ethiopic-amete-alem" => "ethioaa".to_owned(),
                lowered => lowered,
            })
            .ok_or("argument is not a calendar code"),
        _ => matches!(
            code,
            "era"
                | "year"
                | "quarter"
                | "month"
                | "weekOfYear"
                | "weekday"
                | "day"
                | "dayPeriod"
                | "hour"
                | "minute"
                | "second"
                | "timeZoneName"
        )
        .then(|| code.to_owned())
        .ok_or("argument is not a dateTimeField code"),
    }
}

impl Realm {
    pub(super) fn install_display_names(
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
                    crate::intl::Service::DisplayNames,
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
        self.name_intrinsic(ctor, function, "DisplayNames", 2.)?;
        self.host_constructors.borrow_mut().insert(
            ctor,
            HostConstructor::IntlService(crate::intl::Service::DisplayNames),
        );
        define(namespace, "DisplayNames", ctor, true)?;
        define(ctor, "prototype", prototype, false)?;
        self.define_tag(prototype, "Intl.DisplayNames")?;
        for name in ["of", "resolvedOptions"] {
            define(prototype, name, method(name)?, true)?;
        }
        define(prototype, "constructor", ctor, true)?;
        Ok(prototype)
    }
}

/// The accepted values of one option, with the default for undefined.
fn choice(value: &R, allowed: &[&'static str]) -> Result<Option<&'static str>, Error> {
    if value.as_scalar().is_some_and(Word::is_undefined) {
        return Ok(allowed.first().copied());
    }
    let text = value.try_display(HOST_STRING_LIMIT)?;
    Ok(allowed.iter().copied().find(|&a| a == text))
}

impl Runtime<'_> {
    fn display_names_option(
        &self,
        name: &str,
        value: &R,
        site: Site<'_>,
    ) -> Result<&'static str, Error> {
        let (allowed, message): (&[&'static str], &str) = match name {
            "style" => (
                &["long", "short", "narrow"],
                "style must be either \"narrow\", \"short\", or \"long\"",
            ),
            "type" => (
                &TYPES,
                "type must be either \"language\", \"region\", \"script\", \"currency\", \"calendar\", or \"dateTimeField\"",
            ),
            "fallback" => (
                &["code", "none"],
                "fallback must be either \"code\" or \"none\"",
            ),
            _ => (
                &["dialect", "standard"],
                "languageDisplay must be either \"dialect\" or \"standard\"",
            ),
        };
        if name == "type" && value.as_scalar().is_some_and(Word::is_undefined) {
            return Err(self.throw_type_error("type must not be undefined", site));
        }
        match choice(value, allowed)? {
            Some(chosen) => Ok(chosen),
            None => Err(self.throw_range_error(message, site)),
        }
    }

    pub(crate) fn intl_display_names(
        &self,
        name: &str,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        let first = &args[0];
        let realm = self.realm();
        match name {
            "options" => {
                if !self.intl_is_object(first) && !first.as_scalar().is_some_and(Word::is_undefined)
                {
                    return Err(self
                        .throw_type_error("options argument is not an object or undefined", site));
                }
                self.intl_number_method("options", args, site)
            }
            "style" | "type" | "fallback" | "languageDisplay" => {
                self.display_names_option(name, first, site)?;
                Ok(first.clone())
            }
            "create" => {
                let requested = args[2].object()?;
                let requested = (0..requested.array_length()?)
                    .map(|i| requested.array_get(i)?.try_display(HOST_STRING_LIMIT))
                    .collect::<Result<Vec<_>, _>>()?;
                let matched = intl::lookup_matcher(locales(), &requested, "en-US").locale;
                let locale = locales()
                    .iter()
                    .find(|l| **l == matched)
                    .ok_or(Error::Property)?;
                let names = Names {
                    locale,
                    style: self.display_names_option("style", &args[3], site)?,
                    kind: self.display_names_option("type", &args[4], site)?,
                    fallback: self.display_names_option("fallback", &args[5], site)?,
                    language_display: self.display_names_option(
                        "languageDisplay",
                        &args[6],
                        site,
                    )?,
                };
                let names =
                    realm
                        .locales
                        .display_cache
                        .resolve(realm.current_global(), names, |k| {
                            Ok::<_, Error>(Formatter {
                                key: *k,
                                #[cfg(feature = "system-icu")]
                                live: icu::Display::new(
                                    k.locale,
                                    k.kind,
                                    k.style,
                                    k.language_display == "dialect",
                                )
                                .ok_or_else(|| {
                                    self.throw_type_error("failed to initialize DisplayNames", site)
                                })?,
                            })
                        })?;
                let parent = match &args[1] {
                    R::Object(o) => o.identity(),
                    _ => realm.constructor_roots(first)?.services.display_names,
                };
                realm.collect()?;
                let id = realm
                    .space
                    .new_object(Some(parent))
                    .map_err(|_| Error::Heap)?;
                realm.locales.display_names.borrow_mut().insert(id, names);
                realm.load(id)
            }
            "supportedLocalesOf" => {
                let requested = first.object()?;
                let requested = (0..requested.array_length()?)
                    .map(|i| requested.array_get(i)?.try_display(HOST_STRING_LIMIT))
                    .collect::<Result<Vec<_>, _>>()?;
                let locales = intl::lookup_supported_locales(locales(), &requested);
                self.array(locales.iter().map(|s| R::text(s)).collect())
            }
            _ => {
                let names = match first {
                    R::Object(o) => realm
                        .locales
                        .display_names
                        .borrow()
                        .get(&o.identity())
                        .cloned(),
                    _ => None,
                };
                let method = if name == "brand" { "of" } else { name };
                let Some(formatter) = names else {
                    let message = format!(
                        "Intl.DisplayNames.prototype.{method} called on value that's not a DisplayNames"
                    );
                    return Err(self.throw_type_error(&message, site));
                };
                let names = formatter.key;
                match name {
                    "resolvedOptions" => self.display_names_resolved(names),
                    "of" => {
                        let code = args[1].try_display(HOST_STRING_LIMIT)?;
                        let code = canonical_code(names.kind, &code)
                            .map_err(|message| self.throw_range_error(message, site))?;
                        #[cfg(feature = "system-icu")]
                        let found = formatter.live.find(&code).map_err(|_| {
                            self.throw_type_error("Failed to query a display name.", site)
                        })?;
                        #[cfg(not(feature = "system-icu"))]
                        let found = names.find(&code);
                        Ok(match found {
                            Some(name) => R::text(&name),
                            None if names.fallback == "none" => Word::UNDEFINED.into(),
                            None => R::text(&code),
                        })
                    }
                    _ => Ok(Word::UNDEFINED.into()),
                }
            }
        }
    }

    fn display_names_resolved(&self, names: Names) -> Result<R, Error> {
        let result = self.realm().create(None)?;
        let display = (names.kind == "language").then_some(names.language_display);
        for (field, text) in [
            ("locale", Some(names.locale)),
            ("style", Some(names.style)),
            ("type", Some(names.kind)),
            ("fallback", Some(names.fallback)),
            ("languageDisplay", display),
        ] {
            if let Some(text) = text {
                self.realm().define_data(
                    &result,
                    R::text(field),
                    R::text(text),
                    crate::interpreter::FIELD_ATTRIBUTES,
                    0,
                )?;
            }
        }
        Ok(result)
    }
}
