// SPDX-License-Identifier: BSD-3-Clause
//! See generate.js for the CLDR locale inventory, decimal symbols and digit sets.
use super::*;
use crate::intl::{self, LocaleData, LocaleMatcher, ResolveLocaleOptions};
use crate::intl_number_format::{Part, PartType};
use std::sync::LazyLock;

#[derive(Default)]
struct Data {
    locales: Vec<String>,
    rows: HashMap<&'static str, &'static str>,
    digits: HashMap<&'static str, &'static str>,
}
static DATA: LazyLock<Data> = LazyLock::new(|| {
    let mut data = Data::default();
    for line in include_str!("data.tsv").lines() {
        let mut fields = line.split('\t');
        match (fields.next(), fields.next(), fields.next()) {
            (Some("digits"), Some(key), Some(value)) => {
                data.digits.insert(key, value);
            }
            (Some("locale"), Some(key), Some(value)) => {
                data.locales.push(key.to_owned());
                data.rows.insert(key, value);
            }
            _ => {}
        }
    }
    data
});
pub(super) fn available() -> &'static [String] {
    &DATA.locales
}

struct Systems;
impl LocaleData for Systems {
    fn supported_values(&mut self, locale: &str, _: &str) -> Vec<String> {
        let default = DATA.rows[locale].split('|').next().unwrap_or("latn");
        std::iter::once(default)
            .chain(DATA.digits.keys().copied().filter(|s| *s != default))
            .map(str::to_owned)
            .collect()
    }
}

pub(super) struct Profile {
    pub base: String,
    pub source: String,
    pub separator: &'static str,
    digits: Option<&'static str>,
    decimal: char,
    group: char,
}

pub(super) fn resolve(
    locales: &[String],
    system: Option<String>,
) -> Result<(String, String, Profile), Error> {
    let mut options = ResolveLocaleOptions::new();
    if let Some(s) = system {
        options.set("nu", s)
    }
    let result = intl::resolve_locale(
        available(),
        locales,
        "en-US",
        LocaleMatcher::Lookup,
        &options,
        &["nu"],
        &mut Systems,
    );
    let system = result.extensions.into_iter().next().map(|pair| pair.1);
    let base = result.data_locale;
    let mut fields = DATA.rows[base.as_str()].split('|');
    let default = fields.next().ok_or(Error::Heap)?;
    let system = system.unwrap_or_else(|| default.to_owned());
    let separator = fields.next().ok_or(Error::Heap)?;
    let mut symbol = || {
        fields
            .next()
            .and_then(|s| u32::from_str_radix(s, 16).ok())
            .and_then(char::from_u32)
            .ok_or(Error::Heap)
    };
    let decimal = symbol()?;
    let group = symbol()?;
    let source = if matches!(system.as_str(), "arab" | "arabext") {
        "arab"
    } else {
        "latn"
    };
    let digits = DATA.digits.get(system.as_str()).copied();
    Ok((
        result.locale,
        system,
        Profile {
            base,
            source: source.to_owned(),
            separator,
            digits,
            decimal,
            group,
        },
    ))
}

impl Profile {
    pub fn localize(&self, part: &Part) -> String {
        match part.kind {
            PartType::Integer | PartType::Fraction => part
                .value
                .chars()
                .map(|c| {
                    let n = match c {
                        '0'..='9' => c as usize - '0' as usize,
                        '٠'..='٩' => c as usize - '٠' as usize,
                        _ => return c,
                    };
                    self.digits.and_then(|s| s.chars().nth(n)).unwrap_or(c)
                })
                .collect(),
            PartType::Decimal if self.source == "latn" => self.decimal.to_string(),
            PartType::Group if self.source == "latn" => self.group.to_string(),
            _ => part.value.clone(),
        }
    }
}
