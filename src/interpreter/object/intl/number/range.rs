// SPDX-License-Identifier: BSD-3-Clause
//! Range endpoints share the rounded partitions of the single-value formatter.
//! Keep collapse decisions on typed affixes, never on matching numeric digits.

use super::*;
use RangeSource::{EndRange, Shared, StartRange};

fn numeric(part: &Part) -> bool {
    matches!(
        part.kind,
        PartType::Integer
            | PartType::Fraction
            | PartType::Nan
            | PartType::Infinity
            | PartType::ExponentInteger
    )
}

fn field(parts: &[Part]) -> Option<(usize, usize)> {
    Some((
        parts.iter().position(numeric)?,
        parts.iter().rposition(numeric)? + 1,
    ))
}

fn width(parts: &[Part]) -> usize {
    parts.iter().map(|p| p.value.chars().count()).sum()
}

fn append(out: &mut Vec<RangePart>, parts: impl IntoIterator<Item = Part>, source: RangeSource) {
    out.extend(parts.into_iter().map(|part| RangePart { part, source }));
}

impl Formatter {
    pub(super) fn range(&self, mut start: Vec<Part>, mut end: Vec<Part>) -> Vec<RangePart> {
        let symbols = &self.data.symbols;
        let mut result = Vec::new();
        if start == end {
            result.push(RangePart {
                source: Shared,
                part: Part {
                    kind: PartType::ApproximatelySign,
                    value: symbols.approximately_sign.clone(),
                },
            });
            append(&mut result, start, Shared);
            return result;
        }
        let mut suffix = Vec::new();
        if let (Some((start_first, start_after)), Some((end_first, end_after))) =
            (field(&start), field(&end))
        {
            let left = &start[..start_first];
            let right = &end[..end_first];
            let unit = self.resolved.style == Style::Unit;
            // Long units inflect for the whole interval. Prefer the plural
            // affix when the other endpoint displays singular one.
            let same_suffix = start[start_after..] == end[end_after..];
            let unit_suffix = unit
                && start[start_after..]
                    .iter()
                    .any(|p| p.kind == PartType::Unit)
                && end[end_after..].iter().any(|p| p.kind == PartType::Unit);
            // ICU collapses identical multi-character modifiers as a
            // whole. Unit names are separate from the sign modifier.
            let shared =
                same_suffix && left == right && width(left) + width(&start[start_after..]) > 1;
            let share_suffix = unit_suffix || shared;
            let share_prefix = if unit {
                left == right && width(left) > 1
            } else {
                shared
            };
            if share_suffix {
                let end_one = end[end_first..end_after].len() == 1
                    && end[end_first].value == symbols.digits[1];
                if unit_suffix && end_one {
                    suffix = start.split_off(start_after);
                    end.truncate(end_after);
                } else {
                    suffix = end.split_off(end_after);
                    start.truncate(start_after);
                }
            }
            if share_prefix {
                append(&mut result, start.drain(..start_first), Shared);
                end.drain(..end_first);
            }
        }
        let spaced = field(&start).is_none_or(|(a, b)| a != 0 || b != start.len())
            || field(&end).is_none_or(|(_, b)| b != end.len());
        let separator = &symbols.range_separator;
        let mut value = if spaced {
            format!(" {} ", separator.trim())
        } else {
            separator.clone()
        };
        // Adjacent literals form one field, attributed to its first
        // code unit (including direction marks before the end sign).
        let mut source = Shared;
        if let Some(literal) = start.pop_if(|p| p.kind == PartType::Literal) {
            value.insert_str(0, &literal.value);
            source = StartRange;
        }
        if end.first().is_some_and(|p| p.kind == PartType::Literal) {
            value.push_str(&end.remove(0).value);
        }
        append(&mut result, start, StartRange);
        result.push(RangePart {
            source,
            part: Part {
                kind: PartType::Literal,
                value,
            },
        });
        append(&mut result, end, EndRange);
        append(&mut result, suffix, Shared);
        result
    }
}
