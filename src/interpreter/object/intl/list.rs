// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//! ListFormat follows runtime/IntlListFormat{,Constructor,Prototype}.cpp at
//! WebKit 6468bf53. Both build configurations use the same list_data.js snapshot.
/*
 * Copyright (C) 2020-2023 Apple Inc. All rights reserved.
 * Copyright (C) 2026 Igalia S.L.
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
use super::*;
use crate::intl;
use std::sync::LazyLock;

#[derive(Clone, Copy)]
pub(super) struct Formatter {
    locale: &'static str,
    kind: &'static str,
    style: &'static str,
    pair: &'static str,
    start: &'static str,
    middle: &'static str,
    end: &'static str,
    alt_pair: &'static str,
    alt_end: &'static str,
}

struct Data {
    locales: Vec<String>,
    patterns: HashMap<(&'static str, &'static str, &'static str), Formatter>,
}

static DATA: LazyLock<Data> = LazyLock::new(|| {
    let mut locales = Vec::new();
    let mut patterns = HashMap::new();
    for line in include_str!("list_data.tsv").lines() {
        let [
            locale,
            kind,
            style,
            pair,
            start,
            middle,
            end,
            alt_pair,
            alt_end,
            ".",
        ]: [&str; 10] = line.split('\t').collect::<Vec<_>>().try_into().unwrap()
        else {
            panic!("bad list_data.tsv record")
        };
        if kind == "conjunction" && style == "long" {
            locales.push(locale.to_owned());
        }
        patterns.insert(
            (locale, kind, style),
            Formatter {
                locale,
                kind,
                style,
                pair,
                start,
                middle,
                end,
                alt_pair,
                alt_end,
            },
        );
    }
    Data { locales, patterns }
});

impl Formatter {
    // ICU chooses contextual conjunctions from the start of the final item.
    fn alternate(&self, last: &[u16]) -> bool {
        if self.locale.starts_with("he") {
            return last
                .first()
                .is_none_or(|c| matches!(c, 0x0590..=0x05ff | 0xfb1d..=0xfb4f));
        }
        if !self.locale.starts_with("es") {
            return false;
        }
        let ascii = |i| {
            last.get(i)
                .and_then(|&c| u8::try_from(c).ok())
                .map(|c| c.to_ascii_lowercase())
        };
        if self.kind == "disjunction" {
            matches!(ascii(0), Some(b'o' | b'8'))
                || (ascii(0) == Some(b'h') && ascii(1) == Some(b'o'))
                || (ascii(0) == Some(b'1')
                    && ascii(1) == Some(b'1')
                    && (last.len() == 2 || ascii(2) == Some(b' ')))
        } else {
            ascii(0) == Some(b'i')
                || (ascii(0) == Some(b'h')
                    && ascii(1) == Some(b'i')
                    && !matches!(ascii(2), Some(b'a' | b'e')))
        }
    }

    pub(super) fn units(locale: &str, style: &str) -> Option<Self> {
        let locale = intl::lookup_matcher(&DATA.locales, &[locale.to_owned()], "en-US").locale;
        DATA.patterns
            .get(&(locale.as_str(), "unit", style))
            .copied()
    }

    pub(super) fn separator(&self, i: u32, len: u32, item: &[u16]) -> &'static str {
        if len == 2 {
            if self.alternate(item) {
                self.alt_pair
            } else {
                self.pair
            }
        } else if i == 1 {
            self.start
        } else if i + 1 == len {
            if self.alternate(item) {
                self.alt_end
            } else {
                self.end
            }
        } else {
            self.middle
        }
    }
}

impl Realm {
    pub(super) fn install_list_format(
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
                    crate::intl::Service::List,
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
        self.name_intrinsic(ctor, function, "ListFormat", 0.)?;
        self.host_constructors.borrow_mut().insert(
            ctor,
            HostConstructor::IntlService(crate::intl::Service::List),
        );
        define(namespace, "ListFormat", ctor, true)?;
        define(ctor, "prototype", prototype, false)?;
        self.define_tag(prototype, "Intl.ListFormat")?;
        for name in ["format", "formatToParts", "resolvedOptions"] {
            define(prototype, name, method(name)?, true)?;
        }
        define(prototype, "constructor", ctor, true)?;
        Ok(prototype)
    }
}

fn requested(array: &R) -> Result<Vec<String>, Error> {
    let array = array.object()?;
    (0..array.array_length()?)
        .map(|i| array.array_get(i)?.try_display(HOST_STRING_LIMIT))
        .collect()
}

fn option(value: &R, default: &str) -> Result<String, Error> {
    if value.as_scalar().is_some_and(Word::is_undefined) {
        Ok(default.to_owned())
    } else {
        value.try_display(HOST_STRING_LIMIT)
    }
}

impl Runtime<'_> {
    pub(crate) fn intl_list_format(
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
            "type" => {
                if !matches!(
                    option(first, "conjunction")?.as_str(),
                    "conjunction" | "disjunction" | "unit"
                ) {
                    return Err(self.throw_range_error(
                        "type must be either \"conjunction\", \"disjunction\", or \"unit\"",
                        site,
                    ));
                }
                Ok(first.clone())
            }
            "create" => {
                let kind = option(&args[3], "conjunction")?;
                let style = option(&args[4], "long")?;
                if !matches!(style.as_str(), "long" | "short" | "narrow") {
                    return Err(self.throw_range_error(
                        "style must be either \"long\", \"short\", or \"narrow\"",
                        site,
                    ));
                }
                let locale =
                    intl::lookup_matcher(&DATA.locales, &requested(&args[2])?, "en-US").locale;
                let formatter = DATA.patterns[&(locale.as_str(), kind.as_str(), style.as_str())];
                let parent = match &args[1] {
                    R::Object(o) => o.identity(),
                    _ => realm.constructor_roots(first)?.services.list,
                };
                realm.collect()?;
                let id = realm
                    .space
                    .new_object(Some(parent))
                    .map_err(|_| Error::Heap)?;
                realm.locales.lists.borrow_mut().insert(id, formatter);
                realm.load(id)
            }
            "supportedLocalesOf" => {
                let locales = intl::lookup_supported_locales(&DATA.locales, &requested(first)?);
                self.array(locales.iter().map(|s| R::text(s)).collect())
            }
            "append" => {
                if !args[1].is_string_like() {
                    return Err(self.throw_type_error(
                        "Iterable passed to ListFormat includes non String",
                        site,
                    ));
                }
                let index = first.object()?.array_length()?;
                realm.define_data(
                    first,
                    Word::from_u32(index).into(),
                    args[1].clone(),
                    crate::interpreter::FIELD_ATTRIBUTES,
                    site.offset,
                )?;
                Ok(Word::UNDEFINED.into())
            }
            _ => {
                let formatter = match first {
                    R::Object(o) => realm.locales.lists.borrow().get(&o.identity()).copied(),
                    _ => None,
                };
                let Some(formatter) = formatter else {
                    let message = format!(
                        "Intl.ListFormat.prototype.{name} called on value that's not a ListFormat"
                    );
                    return Err(self.throw_type_error(&message, site));
                };
                if name == "resolvedOptions" {
                    let result = realm.create(None)?;
                    for (field, text) in [
                        ("locale", formatter.locale),
                        ("type", formatter.kind),
                        ("style", formatter.style),
                    ] {
                        realm.define_data(
                            &result,
                            R::text(field),
                            R::text(text),
                            crate::interpreter::FIELD_ATTRIBUTES,
                            0,
                        )?;
                    }
                    return Ok(result);
                }
                // The first call checks branding before GetIterator can run.
                if args.len() == 1 {
                    return Ok(Word::UNDEFINED.into());
                }
                self.format_list(formatter, &args[1], name == "formatToParts")
            }
        }
    }

    fn list_part(&self, kind: &str, value: R) -> Result<R, Error> {
        let obj = self.realm().create(None)?;
        for (key, value) in [("type", R::text(kind)), ("value", value)] {
            self.realm().define_data(
                &obj,
                R::text(key),
                value,
                crate::interpreter::FIELD_ATTRIBUTES,
                0,
            )?;
        }
        Ok(obj)
    }

    fn format_list(&self, formatter: Formatter, items: &R, parts: bool) -> Result<R, Error> {
        let items = items.object()?;
        let len = items.array_length()?;
        let mut result = Vec::new();
        // Preserve lone surrogates. Empty elements have no field in ICU,
        // so separators on either side of them form a single literal.
        let mut units = Vec::new();
        for i in 0..len {
            let item = items.array_get(i)?;
            let text = item.try_string_units(HOST_STRING_LIMIT)?;
            if i != 0 {
                units.extend(formatter.separator(i, len, &text).encode_utf16())
            }
            if parts {
                if text.is_empty() {
                    continue;
                }
                if !units.is_empty() {
                    result.push(
                        self.list_part("literal", R::String(std::mem::take(&mut units).into()))?,
                    )
                }
                result.push(self.list_part("element", item)?);
            } else {
                if units.len() + text.len() > HOST_STRING_LIMIT {
                    return Err(Error::StringLimit);
                }
                units.extend_from_slice(&text);
            }
        }
        if !parts {
            return Ok(R::String(units.into()));
        }
        if !units.is_empty() {
            result.push(self.list_part("literal", R::String(units.into()))?)
        }
        self.array(result)
    }
}
