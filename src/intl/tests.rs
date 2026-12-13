// SPDX-License-Identifier: BSD-3-Clause
//! Tests for locale tags, locale lists and the lookup matcher. The fixtures are small and
//! local; the expected canonical forms were recorded from ICU 78.1's
//! `uloc_canonicalize`/`uloc_toLanguageTag`, which is what the pinned `IntlObject.cpp` calls.

use super::*;

fn canonical(tag: &str) -> String {
    canonicalize_language_tag(tag).unwrap_or_else(|| panic!("{tag} should be valid"))
}

#[test]
fn structural_validation_follows_the_unicode_grammar() {
    for tag in [
        "en",
        "en-US",
        "zh-Hant-TW",
        "de-CH-1901",
        "sl-rozaj-biske",
        "en-a-bbb-x-ccc",
        "en-u-ca-gregory",
        "en-t-zh-hans",
        "en-1234",
        "und-Latn",
        "en-u-0a",
    ] {
        assert!(is_structurally_valid_language_tag(tag), "{tag}");
        assert!(LanguageTag::parse(tag).is_some(), "{tag}");
    }
    let overlong = "a".repeat(MAX_LANGUAGE_TAG_BYTES + 1);
    for tag in [
        "",
        "e",
        "en-",
        "-en",
        "en--US",
        "en-1",
        "x-private",
        "en-US-1901-1901",
        "en-a-bbb-a-ccc",
        "en-u",
        "en-u-ca-",
        "en-u-a",
        "en-x",
        "en-x-",
        "en-a-1",
        "en-abcdefghi",
        "en-t",
        "en-t-a1",
        "en-u-ca-gregory-a",
        "en-u-ca-gregorian",
        "en-u-co-dictionary",
        "en-é",
        overlong.as_str(),
    ] {
        assert!(!is_structurally_valid_language_tag(tag), "{tag}");
        assert!(LanguageTag::parse(tag).is_none(), "{tag}");
    }
    assert!(is_unicode_locale_identifier_type("abc"));
    assert!(is_unicode_locale_identifier_type("abcd-efgh1234"));
    for value in ["", "ab", "abcdefghi", "abc-", "abc--def"] {
        assert!(!is_unicode_locale_identifier_type(value), "{value}");
    }
}

#[test]
fn case_and_deprecated_subtags_canonicalise() {
    assert_eq!(canonical("EN-latn-us"), "en-Latn-US");
    assert_eq!(canonical("zh-hant-tw"), "zh-Hant-TW");
    assert_eq!(canonical("de-de-1901"), "de-DE-1901");
    for (tag, expected) in [
        ("iw", "he"),
        ("in", "id"),
        ("ji", "yi"),
        ("jw", "jv"),
        ("mo", "ro"),
    ] {
        assert_eq!(canonical(tag), expected, "{tag}");
    }
    for (tag, expected) in [
        ("en-BU", "en-MM"),
        ("en-DD", "en-DE"),
        ("en-FX", "en-FR"),
        ("en-TP", "en-TL"),
        ("en-YD", "en-YE"),
        ("en-ZR", "en-CD"),
    ] {
        assert_eq!(canonical(tag), expected, "{tag}");
    }
    // ICU 78 does not rewrite these, so the bounded table does not either.
    for (tag, expected) in [
        ("tl", "tl"),
        ("sh", "sh"),
        ("no", "no"),
        ("en-Qaai", "en-Qaai"),
        ("en-heploc", "en-heploc"),
        ("en-polytoni", "en-polytoni"),
    ] {
        assert_eq!(canonical(tag), expected, "{tag}");
        assert!(LanguageTag::parse(tag).is_some(), "{tag}");
    }
    assert_eq!(LanguageTag::parse("iw").unwrap().language(), "iw");
    let mut parsed = LanguageTag::parse("iw").unwrap();
    parsed.canonicalize();
    assert_eq!(parsed.language(), "he");
}

#[test]
fn unicode_extensions_sort_deduplicate_and_alias() {
    assert_eq!(
        canonical("en-u-co-phonebk-ca-gregory"),
        "en-u-ca-gregory-co-phonebk"
    );
    assert_eq!(
        canonical("en-u-attr2-attr1-ca-gregory"),
        "en-u-attr1-attr2-ca-gregory"
    );
    assert_eq!(canonical("en-u-ca-islamicc"), "en-u-ca-islamic-civil");
    assert_eq!(canonical("en-u-ca-ethiopic-amete-alem"), "en-u-ca-ethioaa");
    assert_eq!(canonical("en-u-ks-primary"), "en-u-ks-level1");
    assert_eq!(canonical("en-u-kb-yes"), "en-u-kb");
    assert_eq!(canonical("en-u-ca-gregory-Latn"), "en-u-ca-gregory-latn");
    assert_eq!(canonical("en-u-kn-true"), "en-u-kn");
    assert_eq!(canonical("en-u-kn-false"), "en-u-kn-false");
    assert_eq!(canonical("en-u-ca-true"), "en-u-ca");
    assert_eq!(canonical("en-u-ca-gregory-true"), "en-u-ca-gregory");
    assert_eq!(canonical("en-u-ca-buddhist-ca-gregory"), "en-u-ca-buddhist");
    assert_eq!(canonical("en-u-aaa-aaa-bbb"), "en-u-aaa-bbb");
    assert_eq!(canonical("en-u-0a-true"), "en-u-0a");
}

#[test]
fn private_use_and_extensions_keep_their_order() {
    assert_eq!(canonical("en-x-FOO-Bar"), "en-x-foo-bar");
    assert_eq!(canonical("en-a-BBB"), "en-a-bbb");
    assert_eq!(canonical("en-t-ZH-HANS"), "en-t-zh-hans");
    // Extensions sort by singleton, private use last.
    assert_eq!(
        canonical("en-u-ca-buddhist-a-bbb"),
        "en-a-bbb-u-ca-buddhist"
    );
    assert_eq!(canonical("en-u-ca-buddhist-x-a"), "en-u-ca-buddhist-x-a");
    assert_eq!(canonical("en-US-POSIX"), "en-US-u-va-posix");
    assert_eq!(canonical("en-US-u-va-posix"), "en-US-u-va-posix");
    let parsed = LanguageTag::parse("en-US-POSIX").unwrap();
    assert_eq!(parsed.base_name(), "en-US-POSIX");
    assert_eq!(parsed.variants(), ["POSIX"]);
}

#[test]
fn a_plain_locale_list_is_canonicalised_and_deduplicated() {
    let mut source = Recording::default();
    source.set_items([Some("EN-us"), None, Some("en-US"), Some("iw"), Some("he")]);
    assert_eq!(
        canonicalize_locale_list(&mut source, V::Object),
        Ok(vec!["en-US".to_owned(), "he".to_owned()])
    );
    assert_eq!(
        source.log,
        [
            "length",
            "has 0",
            "get 0",
            "to_string 0",
            "has 1",
            "has 2",
            "get 2",
            "to_string 2",
            "has 3",
            "get 3",
            "to_string 3",
            "has 4",
            "get 4",
            "to_string 4",
        ]
    );
}

#[test]
fn locale_list_handles_undefined_strings_and_errors() {
    let mut source = Recording::default();
    assert_eq!(
        canonicalize_locale_list(&mut source, V::Undefined),
        Ok(Vec::new())
    );
    assert_eq!(
        canonicalize_locale_list(&mut source, V::String("IW".to_owned())),
        Ok(vec!["he".to_owned()])
    );
    // A string bypasses length and index reads.
    assert!(source.log.is_empty(), "{:?}", source.log);

    source.set_items([Some("en"), Some("fr")]);
    source.push_number = true;
    assert_eq!(
        canonicalize_locale_list(&mut source, V::Object),
        Err(LocaleListError::TypeError(
            "locale value must be a string or object".to_owned()
        ))
    );
    // The number is reached at index 1, and its ToString is never attempted.
    assert_eq!(source.log.last().map(String::as_str), Some("get 1"));

    source = Recording::default();
    source.set_items([Some("en-!")]);
    assert_eq!(
        canonicalize_locale_list(&mut source, V::Object),
        Err(LocaleListError::RangeError(
            "invalid language tag: en-!".to_owned()
        ))
    );
    assert_eq!(source.log.last().map(String::as_str), Some("to_string 0"));

    source = Recording::default();
    source.set_length(Some(MAX_LOCALE_LIST_LENGTH + 1));
    assert_eq!(
        canonicalize_locale_list(&mut source, V::Object),
        Err(LocaleListError::RangeError(
            "locale list has too many entries".to_owned()
        ))
    );
    // The bound is applied before any index is read.
    assert_eq!(source.log, ["length"]);
}

#[test]
fn a_host_error_is_reported_unchanged() {
    let mut source = Recording::default();
    source.set_items([Some("en")]);
    source.fail_to_string = Some("thrown by toString".to_owned());
    assert_eq!(
        canonicalize_locale_list(&mut source, V::Object),
        Err(LocaleListError::Host("thrown by toString".to_owned()))
    );
}

#[test]
fn the_namespace_owns_the_same_operation() {
    let namespace = IntlNamespace::new();
    let mut source = Recording::default();
    assert_eq!(
        namespace.get_canonical_locales(&mut source, V::String("iw".to_owned())),
        Ok(vec!["he".to_owned()])
    );
    // Independent values, no shared state.
    let other = IntlNamespace::new();
    assert_eq!(namespace, other);
}

#[test]
fn locale_builds_canonical_tags_and_reads_its_getters() {
    let plain = Locale::from_tag("EN-latn-us").unwrap();
    assert_eq!(plain.to_string(), "en-Latn-US");
    assert_eq!(plain.base_name(), "en-Latn-US");
    assert_eq!(plain.language(), "en");
    assert_eq!(plain.script(), Some("Latn"));
    assert_eq!(plain.region(), Some("US"));
    assert_eq!(plain.variants(), None);
    assert_eq!(plain.calendar(), None);
    assert!(!plain.numeric());

    let options = LocaleOptions {
        calendar: Some("buddhist".to_owned()),
        numeric: Some(true),
        numbering_system: Some("arab".to_owned()),
        ..LocaleOptions::default()
    };
    let locale = Locale::new("en-US", options).unwrap();
    assert_eq!(locale.to_string(), "en-US-u-ca-buddhist-kn-nu-arab");
    assert_eq!(locale.calendar().as_deref(), Some("buddhist"));
    assert!(locale.numeric());
    assert_eq!(locale.numbering_system().as_deref(), Some("arab"));

    let options = LocaleOptions {
        numeric: Some(false),
        hour_cycle: Some("h12".to_owned()),
        case_first: Some("upper".to_owned()),
        collation: Some("phonebk".to_owned()),
        ..LocaleOptions::default()
    };
    let locale = Locale::new("de-DE", options).unwrap();
    assert_eq!(
        locale.to_string(),
        "de-DE-u-co-phonebk-hc-h12-kf-upper-kn-false"
    );
    assert!(!locale.numeric());
    assert_eq!(locale.hour_cycle().as_deref(), Some("h12"));
    assert_eq!(locale.case_first().as_deref(), Some("upper"));
    assert_eq!(locale.collation().as_deref(), Some("phonebk"));

    let options = LocaleOptions {
        language: Some("fr".to_owned()),
        script: Some("Latn".to_owned()),
        region: Some("CA".to_owned()),
        variants: Some("1901".to_owned()),
        ..LocaleOptions::default()
    };
    let locale = Locale::new("en-US", options).unwrap();
    assert_eq!(locale.to_string(), "fr-Latn-CA-1901");
    assert_eq!(locale.language(), "fr");
    assert_eq!(locale.script(), Some("Latn"));
    assert_eq!(locale.region(), Some("CA"));
    assert_eq!(locale.variants().as_deref(), Some("1901"));

    // An option replaces the same key already present in the tag.
    let options = LocaleOptions {
        calendar: Some("buddhist".to_owned()),
        ..LocaleOptions::default()
    };
    assert_eq!(
        Locale::new("en-u-ca-gregory", options).unwrap().to_string(),
        "en-u-ca-buddhist"
    );
}

#[test]
fn locale_rejects_invalid_options_with_webkit_messages() {
    assert_eq!(
        Locale::from_tag("en-!").unwrap_err(),
        LocaleOptionError::InvalidTag
    );
    for (options, expected) in [
        (
            LocaleOptions {
                language: Some("e".to_owned()),
                ..LocaleOptions::default()
            },
            LocaleOptionError::InvalidLanguage,
        ),
        (
            LocaleOptions {
                script: Some("Lat".to_owned()),
                ..LocaleOptions::default()
            },
            LocaleOptionError::InvalidScript,
        ),
        (
            LocaleOptions {
                region: Some("USA".to_owned()),
                ..LocaleOptions::default()
            },
            LocaleOptionError::InvalidRegion,
        ),
        (
            LocaleOptions {
                variants: Some("1901-1901".to_owned()),
                ..LocaleOptions::default()
            },
            LocaleOptionError::InvalidVariants,
        ),
        (
            LocaleOptions {
                calendar: Some("ab".to_owned()),
                ..LocaleOptions::default()
            },
            LocaleOptionError::InvalidCalendar,
        ),
        (
            LocaleOptions {
                collation: Some("a".to_owned()),
                ..LocaleOptions::default()
            },
            LocaleOptionError::InvalidCollation,
        ),
        (
            LocaleOptions {
                hour_cycle: Some("h25".to_owned()),
                ..LocaleOptions::default()
            },
            LocaleOptionError::InvalidHourCycle,
        ),
        (
            LocaleOptions {
                case_first: Some("title".to_owned()),
                ..LocaleOptions::default()
            },
            LocaleOptionError::InvalidCaseFirst,
        ),
        (
            LocaleOptions {
                numbering_system: Some("a".to_owned()),
                ..LocaleOptions::default()
            },
            LocaleOptionError::InvalidNumberingSystem,
        ),
    ] {
        assert_eq!(
            Locale::new("en-US", options).unwrap_err(),
            expected,
            "{expected:?}"
        );
    }
    assert_eq!(
        LocaleOptionError::InvalidTag.message(),
        "invalid language tag"
    );
    assert_eq!(
        LocaleOptionError::InvalidHourCycle.message(),
        "hourCycle must be \"h11\", \"h12\", \"h23\", or \"h24\""
    );
}

#[test]
fn unicode_extension_components_and_supported_locales_match_webkit() {
    assert_eq!(
        unicode_extension_components("-u-attr1-attr2-ca-islamic-civil"),
        ["attr1", "attr2", "ca", "islamic-civil"]
    );
    assert_eq!(
        unicode_extension_components("-u-ca-gregory"),
        ["ca", "gregory"]
    );
    assert_eq!(unicode_extension_components("-u-kn"), ["kn"]);
    assert!(unicode_extension_components("-u").is_empty());

    let available = vec!["en".to_owned(), "fr".to_owned()];
    assert_eq!(
        lookup_supported_locales(
            &available,
            &["en-US".to_owned(), "de".to_owned(), "fr-u-ca-x".to_owned()]
        ),
        ["en-US", "fr-u-ca-x"]
    );
}

struct Table;

impl LocaleData for Table {
    fn supported_values(&mut self, locale: &str, key: &str) -> Vec<String> {
        match (locale, key) {
            ("en-US", "ca") => vec!["gregory".to_owned(), "buddhist".to_owned()],
            ("en-US", "kn") => vec!["false".to_owned(), "true".to_owned()],
            _ => Vec::new(),
        }
    }
}

#[test]
fn resolve_locale_applies_extensions_and_options() {
    let available = vec!["en-US".to_owned()];
    let mut table = Table;
    let keys = ["ca"];

    let from_extension = resolve_locale(
        &available,
        &["en-US-u-ca-buddhist".to_owned()],
        "en",
        LocaleMatcher::Lookup,
        &ResolveLocaleOptions::new(),
        &keys,
        &mut table,
    );
    assert_eq!(from_extension.locale, "en-US-u-ca-buddhist");
    assert_eq!(from_extension.data_locale, "en-US");
    assert_eq!(
        from_extension.extensions,
        [("ca".to_owned(), "buddhist".to_owned())]
    );

    let from_default_extension = resolve_locale(
        &available,
        &["en-US-u-ca-gregory".to_owned()],
        "en",
        LocaleMatcher::Lookup,
        &ResolveLocaleOptions::new(),
        &keys,
        &mut table,
    );
    assert_eq!(from_default_extension.locale, "en-US-u-ca-gregory");

    // An explicit option changes the resolved value but, as in WebKit, is not appended to the
    // locale string; the constructor receives it through the extensions.
    let mut options = ResolveLocaleOptions::new();
    options.set("ca", "buddhist");
    let from_option = resolve_locale(
        &available,
        &["en-US".to_owned()],
        "en",
        LocaleMatcher::Lookup,
        &options,
        &keys,
        &mut table,
    );
    assert_eq!(from_option.locale, "en-US");
    assert_eq!(
        from_option.extensions,
        [("ca".to_owned(), "buddhist".to_owned())]
    );

    // Null removes the extension the request carried.
    let mut options = ResolveLocaleOptions::new();
    options.remove("ca");
    let removed = resolve_locale(
        &available,
        &["en-US-u-ca-buddhist".to_owned()],
        "en",
        LocaleMatcher::Lookup,
        &options,
        &keys,
        &mut table,
    );
    assert_eq!(removed.locale, "en-US");
    assert_eq!(removed.extensions, [("ca".to_owned(), String::new())]);

    // A boolean-valued key with no type resolves to `true` and keeps the key only.
    let kn = ["kn"];
    let numeric = resolve_locale(
        &available,
        &["en-US-u-kn".to_owned()],
        "en",
        LocaleMatcher::BestFit,
        &ResolveLocaleOptions::new(),
        &kn,
        &mut table,
    );
    assert_eq!(numeric.locale, "en-US-u-kn");
    assert_eq!(numeric.extensions, [("kn".to_owned(), "true".to_owned())]);

    // No option and no extension skips the key entirely.
    let plain = resolve_locale(
        &available,
        &["en-US".to_owned()],
        "en",
        LocaleMatcher::Lookup,
        &ResolveLocaleOptions::new(),
        &keys,
        &mut table,
    );
    assert_eq!(plain.locale, "en-US");
    assert!(plain.extensions.is_empty());
}

#[test]
fn matching_removes_unicode_extensions_and_truncates() {
    assert_eq!(
        remove_unicode_locale_extension("en-US-u-ca-gregory-x-foo"),
        "en-US-x-foo"
    );
    assert_eq!(remove_unicode_locale_extension("en-u-ca-gregory"), "en");
    // A `u` after `x` is private use, not the Unicode extension.
    assert_eq!(remove_unicode_locale_extension("en-x-u-foo"), "en-x-u-foo");
    assert_eq!(
        remove_unicode_locale_extension("en-u-ca-gregory-co-phonebk-a-bbb"),
        "en-a-bbb"
    );

    let available = vec![
        "en".to_owned(),
        "en-US".to_owned(),
        "zh".to_owned(),
        "zh-Hant".to_owned(),
    ];
    assert_eq!(
        best_available_locale("zh-Hant-TW", |candidate| {
            available.iter().any(|entry| entry == candidate)
        }),
        Some("zh-Hant".to_owned())
    );
    assert_eq!(
        best_available_locale("en-u-ca-gregory", |candidate| {
            available.iter().any(|entry| entry == candidate)
        }),
        Some("en".to_owned())
    );
    assert_eq!(
        best_available_locale("de-AT", |candidate| available
            .iter()
            .any(|entry| entry == candidate)),
        None
    );

    let result = lookup_matcher(
        &available,
        &[
            "fr-u-ca-gregory".to_owned(),
            "en-US-u-ca-gregory".to_owned(),
        ],
        "en",
    );
    assert_eq!(result.locale, "en-US");
    assert_eq!(result.extension.as_deref(), Some("-u-ca-gregory"));
    assert_eq!(result.extension_index, 5);
    let fallback = lookup_matcher(&available, &["de-AT".to_owned()], "en");
    assert_eq!(
        fallback,
        MatcherResult {
            locale: "en".to_owned(),
            extension: None,
            extension_index: 0,
        }
    );
}

// ---------------------------------------------------------------------------
// A recording LocaleListSource: no VM, but the same operations in the same order.
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
enum V {
    Undefined,
    Object,
    String(String),
    Number,
}

#[derive(Default)]
struct Recording {
    log: Vec<String>,
    items: Vec<Option<String>>,
    /// When set, `length` reports this instead of `items.len()`.
    length: Option<u64>,
    /// When set, the element at `push_number` index is a number instead of a string.
    push_number: bool,
    fail_to_string: Option<String>,
}

impl Recording {
    fn set_items<const N: usize>(&mut self, items: [Option<&str>; N]) {
        self.items = items
            .into_iter()
            .map(|item| item.map(str::to_owned))
            .collect();
    }

    fn set_length(&mut self, length: Option<u64>) {
        self.length = length;
    }
}

impl LocaleListSource for Recording {
    type Value = V;
    type Object = ();

    fn is_undefined(&mut self, value: &Self::Value) -> bool {
        *value == V::Undefined
    }

    fn single_locale(&mut self, value: &Self::Value) -> Option<String> {
        match value {
            V::String(text) => Some(text.clone()),
            _ => None,
        }
    }

    fn to_object(&mut self, value: Self::Value) -> Result<Self::Object, LocaleListError> {
        if value == V::Object {
            Ok(())
        } else {
            Err(LocaleListError::TypeError("not an object".to_owned()))
        }
    }

    fn length(&mut self, _: &Self::Object) -> Result<u64, LocaleListError> {
        self.log.push("length".to_owned());
        Ok(self
            .length
            .unwrap_or_else(|| u64::try_from(self.items.len()).unwrap_or(0)))
    }

    fn has_index(&mut self, _: &Self::Object, index: u64) -> Result<bool, LocaleListError> {
        self.log.push(format!("has {index}"));
        Ok(usize::try_from(index)
            .ok()
            .and_then(|index| self.items.get(index))
            .is_some_and(Option::is_some))
    }

    fn get_index(&mut self, _: &Self::Object, index: u64) -> Result<Self::Value, LocaleListError> {
        self.log.push(format!("get {index}"));
        if self.push_number && index == 1 {
            return Ok(V::Number);
        }
        Ok(usize::try_from(index)
            .ok()
            .and_then(|index| self.items.get(index))
            .and_then(Clone::clone)
            .map_or(V::Undefined, V::String))
    }

    fn is_string_or_object(&mut self, value: &Self::Value) -> bool {
        matches!(value, V::String(_) | V::Object)
    }

    fn to_string(&mut self, value: Self::Value) -> Result<String, LocaleListError> {
        let index = self
            .log
            .last()
            .and_then(|entry| entry.strip_prefix("get "))
            .unwrap_or("?")
            .to_owned();
        self.log.push(format!("to_string {index}"));
        if let Some(error) = &self.fail_to_string {
            return Err(LocaleListError::Host(error.clone()));
        }
        match value {
            V::String(text) => Ok(text),
            _ => Err(LocaleListError::TypeError("not a string".to_owned())),
        }
    }
}
