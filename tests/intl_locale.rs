// SPDX-License-Identifier: BSD-3-Clause
//! `Intl.getCanonicalLocales` through the public locale-list seam. This is not a script run;
//! it drives the same operations a realm frame would, including a `toString` that throws.

use jsc_rs::intl::{
    IntlNamespace, LocaleListError, LocaleListSource, MatcherResult, best_available_locale,
    canonicalize_language_tag, lookup_matcher,
};

#[derive(Clone, Debug, PartialEq, Eq)]
enum Value {
    Undefined,
    Object,
    String(&'static str),
    Number,
}

#[derive(Default)]
struct Source {
    items: Vec<Option<&'static str>>,
    trace: Vec<&'static str>,
    throw_on_to_string: bool,
}

impl LocaleListSource for Source {
    type Value = Value;
    type Object = ();

    fn is_undefined(&mut self, value: &Self::Value) -> bool {
        *value == Value::Undefined
    }

    fn single_locale(&mut self, value: &Self::Value) -> Option<String> {
        match value {
            Value::String(text) => Some((*text).to_owned()),
            _ => None,
        }
    }

    fn to_object(&mut self, value: Self::Value) -> Result<Self::Object, LocaleListError> {
        self.trace.push("to_object");
        if value == Value::Object {
            Ok(())
        } else {
            Err(LocaleListError::TypeError("not an object".to_owned()))
        }
    }

    fn length(&mut self, _: &Self::Object) -> Result<u64, LocaleListError> {
        self.trace.push("length");
        Ok(self.items.len() as u64)
    }

    fn has_index(&mut self, _: &Self::Object, index: u64) -> Result<bool, LocaleListError> {
        self.trace.push("has");
        Ok(self.items.get(index as usize).is_some_and(Option::is_some))
    }

    fn get_index(&mut self, _: &Self::Object, index: u64) -> Result<Self::Value, LocaleListError> {
        self.trace.push("get");
        Ok(match self.items.get(index as usize).copied().flatten() {
            Some(text) => Value::String(text),
            None => Value::Number,
        })
    }

    fn is_string_or_object(&mut self, value: &Self::Value) -> bool {
        matches!(value, Value::String(_) | Value::Object)
    }

    fn to_string(&mut self, value: Self::Value) -> Result<String, LocaleListError> {
        self.trace.push("to_string");
        if self.throw_on_to_string {
            return Err(LocaleListError::Host("user toString threw".to_owned()));
        }
        match value {
            Value::String(text) => Ok(text.to_owned()),
            _ => Err(LocaleListError::TypeError("not a string".to_owned())),
        }
    }
}

#[test]
fn canonical_locales_read_the_list_in_order_and_deduplicate() {
    let mut source = Source {
        items: vec![Some("EN-us"), None, Some("en-US"), Some("iw")],
        ..Source::default()
    };
    let result = IntlNamespace::new().get_canonical_locales(&mut source, Value::Object);
    assert_eq!(result, Ok(vec!["en-US".to_owned(), "he".to_owned()]));
    assert_eq!(
        source.trace,
        [
            "to_object",
            "length",
            "has",
            "get",
            "to_string",
            "has",
            "has",
            "get",
            "to_string",
            "has",
            "get",
            "to_string",
        ]
    );
}

#[test]
fn a_string_bypasses_the_object_walk_and_a_user_throw_is_kept() {
    let mut source = Source::default();
    assert_eq!(
        IntlNamespace::new().get_canonical_locales(&mut source, Value::String("IW")),
        Ok(vec!["he".to_owned()])
    );
    assert!(source.trace.is_empty(), "{:?}", source.trace);

    let mut source = Source {
        items: vec![Some("en")],
        throw_on_to_string: true,
        ..Source::default()
    };
    assert_eq!(
        IntlNamespace::new().get_canonical_locales(&mut source, Value::Object),
        Err(LocaleListError::Host("user toString threw".to_owned()))
    );
}

#[test]
fn matching_and_canonical_helpers_are_usable_from_outside() {
    assert_eq!(
        canonicalize_language_tag("zh-hant-tw").as_deref(),
        Some("zh-Hant-TW")
    );
    let available = vec!["en".to_owned(), "en-US".to_owned()];
    assert_eq!(
        best_available_locale("en-US-u-ca-gregory", |candidate| available
            .iter()
            .any(|entry| entry == candidate)),
        Some("en-US".to_owned())
    );
    assert_eq!(
        lookup_matcher(&available, &["en-US-u-ca-gregory".to_owned()], "en"),
        MatcherResult {
            locale: "en-US".to_owned(),
            extension: Some("-u-ca-gregory".to_owned()),
            extension_index: 5,
        }
    );
}
