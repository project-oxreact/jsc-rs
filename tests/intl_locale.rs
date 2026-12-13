// SPDX-License-Identifier: BSD-3-Clause
//! `Intl.getCanonicalLocales` through the public locale-list seam. This is not a script run;
//! it drives the same operations a realm frame would, including a `toString` that throws.

use jsc_rs::compiler::{Script, compile};
use jsc_rs::intl::{
    IntlNamespace, LocaleListError, LocaleListSource, MatcherResult, best_available_locale,
    canonicalize_language_tag, lookup_matcher,
};

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

fn lines(source: &str) -> Vec<String> {
    let mut out = Vec::new();
    script(source)
        .execute_value_with_output(1_000_000, |args| {
            out.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        })
        .unwrap();
    out
}

#[test]
fn intl_locale_constructs_and_brands_in_a_script() {
    let out = lines(
        r"let l = new Intl.Locale('EN-latn-us', { calendar: 'buddhist', numeric: true, language: 'fr' });
          print(l.toString(), l.baseName, l.language, l.script, l.region, l.calendar, l.numeric, l.numberingSystem);
          print(l instanceof Intl.Locale, Object.getPrototypeOf(l) === Intl.Locale.prototype,
                Intl.Locale.prototype.constructor === Intl.Locale, Intl.Locale.length);
          try { Intl.Locale('en') } catch (e) { print(e.name) }
          try { Intl.Locale.prototype.toString.call({}) } catch (e) { print(e.name, e.message) }
          try { new Intl.Locale('en-!') } catch (e) { print(e.name, e.message) }
          try { new Intl.Locale('en', { hourCycle: 'h25' }) } catch (e) { print(e.name, e.message) }
          class MyLocale extends Intl.Locale {}
          let m = new MyLocale('de-DE');
          print(m instanceof MyLocale, Object.getPrototypeOf(m) === MyLocale.prototype,
                m.toString());",
    );
    assert_eq!(
        out,
        [
            "fr-Latn-US-u-ca-buddhist-kn fr-Latn-US fr Latn US buddhist true undefined",
            "true true true 1",
            "TypeError",
            "TypeError Intl.Locale.prototype.toString called on value that's not a Locale",
            "RangeError invalid language tag",
            "RangeError hourCycle must be \"h11\", \"h12\", \"h23\", or \"h24\"",
            "true true de-DE",
        ]
    );
}

#[test]
fn intl_namespace_runs_get_canonical_locales_in_a_script() {
    let out = lines(
        r"print(typeof Intl, typeof Intl.getCanonicalLocales,
                 Intl.getCanonicalLocales('IW').join(','));
          print(Intl.getCanonicalLocales(['EN-us', 'en-US', 'iw']).join(','));
          print(Intl.getCanonicalLocales().length);
          let log = [];
          let list = { length: 2 };
          Object.defineProperty(list, 0, { get: function () { log.push('get0'); return 'fr'; } });
          Object.defineProperty(list, 1, { get: function () { log.push('get1'); return 'de'; } });
          print(Intl.getCanonicalLocales(list).join(','), log.join(','));
          try { Intl.getCanonicalLocales('en-!') } catch (e) { print(e.name, e.message) }
          try { Intl.getCanonicalLocales([1]) } catch (e) { print(e.name, e.message) }",
    );
    assert_eq!(
        out,
        [
            "object function he",
            "en-US,he",
            "0",
            "fr,de get0,get1",
            "RangeError invalid language tag: en-!",
            "TypeError locale value must be a string or object",
        ]
    );
}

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
