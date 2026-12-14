// SPDX-License-Identifier: BSD-3-Clause
//! Portable compound-unit patterns. See compound_data.js for the reversible
//! prefix/suffix factoring. Exceptions preserve irregular unit names.
use super::*;

struct Matrix {
    transpose: bool,
    prefixes: Vec<&'static str>,
    suffixes: Vec<&'static str>,
    overrides: HashMap<usize, &'static str>,
}

impl Matrix {
    fn pattern(&self, mut i: usize, mut j: usize) -> String {
        if self.transpose {
            std::mem::swap(&mut i, &mut j)
        }
        let key = i * self.prefixes.len() + j;
        self.overrides.get(&key).map_or_else(
            || format!("{}{}", self.prefixes[i], self.suffixes[j]),
            |s| s.to_string(),
        )
    }
}

struct Data {
    units: Vec<&'static str>,
    tables: Vec<Matrix>,
    locales: HashMap<(&'static str, &'static str), Vec<(&'static str, usize)>>,
}

static DATA: LazyLock<Data> = LazyLock::new(|| {
    let mut lines = include_str!("../compound_data.tsv").lines();
    let units: Vec<_> = lines.next().unwrap().split('\t').collect();
    let mut tables = Vec::new();
    let mut locales = HashMap::new();
    for row in lines {
        let mut fields = row.split('\t');
        let locale = fields.next().unwrap();
        if locale == "*" {
            let transpose = fields.next() == Some("1");
            let prefixes = fields.by_ref().take(units.len()).collect();
            let suffixes = fields.by_ref().take(units.len()).collect();
            let mut overrides = HashMap::new();
            while let Some(id) = fields.next() {
                overrides.insert(id.parse().unwrap(), fields.next().unwrap());
            }
            tables.push(Matrix {
                transpose,
                prefixes,
                suffixes,
                overrides,
            });
        } else {
            let style = fields.next().unwrap();
            let id = fields.next().unwrap();
            let index = fields.next().unwrap().parse().unwrap();
            locales
                .entry((locale, style))
                .or_insert_with(Vec::new)
                .push((id, index));
        }
    }
    Data {
        units,
        tables,
        locales,
    }
});

pub(super) fn pattern(locale: &str, style: &str, unit: &str) -> Option<String> {
    let (a, b) = unit.split_once("-per-")?;
    let index = |s: &str| DATA.units.iter().position(|u| *u == s);
    let (i, j) = (index(a)?, index(b)?);
    let forms = DATA.locales.get(&(locale, style))?;
    let mut out = String::new();
    for &(id, table) in forms {
        let pattern = DATA.tables[table].pattern(i, j);
        if id == "x" {
            out.insert_str(0, &pattern)
        } else {
            out.push(';');
            out.push_str(id);
            out.push_str(&pattern);
        }
    }
    Some(out)
}
