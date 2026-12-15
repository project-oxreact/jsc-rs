// SPDX-License-Identifier: BSD-3-Clause
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in the
// repository's LICENSE file. This module adapts the start-position prefilter
// strategy of WebKit's Yarr JIT and pattern analysis to a pure-Rust planner.
// The adapted rules remain subject to the upstream terms reproduced below.
//
// Adapted from WebKit at revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//
//   Source/JavaScriptCore/yarr/YarrJIT.cpp
//   Source/JavaScriptCore/yarr/YarrPattern.cpp
//
// Copyright (C) 2009-2020 Apple Inc. All rights reserved.
// Copyright (C) 2009-2023 Apple Inc. All rights reserved.
// Copyright (C) 2009-2025 Apple Inc. All rights reserved.
// Copyright (C) 2021 Apple Inc. All rights reserved.
// Copyright (C) 2025 Apple Inc. All rights reserved.
// Copyright (C) 2012-2016 Apple Inc. All rights reserved.
// Copyright (C) 2012-2018 Apple Inc. All rights reserved.
// Copyright (C) 2010, 2013-2017 Apple Inc. All rights reserved.
// Copyright (C) 2010 Peter Varga (pvarga@inf.u-szeged.hu), University of Szeged
// Copyright (C) 2020 Alexey Shvayka <shvaikalesh@gmail.com>.
// Copyright (C) 2025 Tetsuharu Ohzeki <tetsuharu.ohzeki@gmail.com>.
// Copyright (C) 2019 Sony Interactive Entertainment Inc.
// Copyright (C) 2017 Yusuke Suzuki <utatane.tea@gmail.com>.
//
// Redistribution and use in source and binary forms, with or without
// modification, are permitted provided that the following conditions
// are met:
// 1. Redistributions of source code must retain the above copyright
//    notice, this list of conditions and the following disclaimer.
// 2. Redistributions in binary form must reproduce the above copyright
//    notice, this list of conditions and the following disclaimer in the
//    documentation and/or other materials provided with the distribution.
//
// THIS SOFTWARE IS PROVIDED BY APPLE INC. ``AS IS'' AND ANY
// EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
// IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
// PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL APPLE INC. OR CONTRIBUTORS
// BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR
// CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF
// SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR
// BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY,
// WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE
// OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN
// IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
//
// Original work: Copyright (c) 2026, jsc-rs contributors. Licensed under the
// BSD 3-Clause License in `LICENSE`.

//! Conservative start-position prefilters for the Yarr matcher.
//!
//! A prefilter may only reject a start position when no successful match could
//! begin there. It never changes capture selection or backtracking order: a
//! candidate that survives still runs the ordinary matcher.
//!
//! Plans are compiled from the parsed body. Literal prefixes and small
//! first-character sets are supported. Uncertain cases fall back to
//! [`Plan::None`] so the matcher still decides every position: Unicode and
//! Unicode Sets flags, ignore-case outside Latin-1, large or negated sets,
//! scoped modifiers, and anything whose first unit cannot be proved.
//!
//! The skip primitives are bounded by a caller-supplied work budget. They
//! charge one unit for every start position examined before a candidate. The
//! candidate itself is charged by the caller's matcher attempt, so each
//! position is counted exactly once.

use super::{
    Flags, Input, Node, PrefilterKind, canonicalize, canonically_equivalent, is_line_terminator,
    min_width,
};

/// Maximum number of units in a compiled first-character set.
const MAX_SET_UNITS: usize = 256;

/// A compiled start-position filter.
#[derive(Clone, Debug)]
pub(super) enum Plan {
    /// No safe filter; every position is a candidate.
    None,
    /// Every successful path needs a `^` position.
    Start { multiline: bool },
    /// Every successful path starts with this literal prefix.
    Literal {
        units: Vec<u16>,
        first: CandidateSet,
        ignore_case: bool,
    },
    /// Every successful path consumes one of these units first.
    First { set: CandidateSet },
}

/// A compact set of first UTF-16 code units.
#[derive(Clone, Debug)]
pub(super) enum CandidateSet {
    /// Small set, linear scan.
    Small(Vec<u16>),
    /// Every unit is Latin-1; a 256-bit table.
    Latin1([u64; 4]),
    /// Larger set, sorted for binary search.
    Sorted(Vec<u16>),
    /// Canonical units, including equivalence classes spanning two alphabets.
    Folded(Vec<u16>),
}

/// The result of asking a plan for its next candidate.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct Next {
    /// The next candidate position, or `None` when the scan is exhausted.
    pub(super) position: Option<usize>,
    /// Start positions examined before the candidate.
    pub(super) skipped: u64,
    /// The work budget ran out before a candidate was found.
    pub(super) exhausted: bool,
}

impl Next {
    fn candidate(position: usize, skipped: u64) -> Self {
        Self {
            position: Some(position),
            skipped,
            exhausted: false,
        }
    }

    fn none(skipped: u64, exhausted: bool) -> Self {
        Self {
            position: None,
            skipped,
            exhausted,
        }
    }
}

impl Plan {
    /// Compile a conservative prefilter for `body`.
    pub(super) fn compile(body: &Node, flags: Flags) -> Self {
        if requires_start(body) {
            return Self::Start {
                multiline: flags.multiline,
            };
        }
        // Unicode code-point matching and Unicode Sets need code-point
        // decoding and set semantics that this prefilter does not model.
        if flags.unicode || flags.unicode_sets {
            return Self::None;
        }
        if let Some(units) = literal_prefix(body, flags.ignore_case) {
            if let Some(first) = CandidateSet::build(&[u32::from(units[0])], flags.ignore_case) {
                return Self::Literal {
                    units,
                    first,
                    ignore_case: flags.ignore_case,
                };
            }
            return Self::None;
        }
        if let FirstAtoms::Units(units) = first_atoms(body)
            && let Some(set) = CandidateSet::build(&units, flags.ignore_case)
        {
            return Self::First { set };
        }
        Self::None
    }

    /// The public kind of this plan.
    pub(super) fn kind(&self) -> PrefilterKind {
        match self {
            Self::None => PrefilterKind::None,
            Self::Start { .. } => PrefilterKind::Start,
            Self::Literal { .. } => PrefilterKind::Literal,
            Self::First { .. } => PrefilterKind::First,
        }
    }

    /// Whether this plan can reject any position.
    pub(super) fn is_active(&self) -> bool {
        !matches!(self, Self::None)
    }

    /// Find the next candidate at or after `start` in a UTF-16 subject.
    ///
    /// `skipped` counts positions examined before the candidate. The caller
    /// charges the candidate itself when it runs the matcher.
    pub(super) fn next_candidate(
        &self,
        input: Input<'_>,
        start: usize,
        remaining: u64,
        sticky: bool,
    ) -> Next {
        if start > input.len() {
            return Next::none(0, false);
        }
        match self {
            Self::None => Next::candidate(start, 0),
            Self::Start { multiline } => next_start(input, start, remaining, sticky, *multiline),
            Self::Literal {
                units,
                first,
                ignore_case,
            } => next_literal(input, start, remaining, sticky, units, first, *ignore_case),
            Self::First { set } => next_first(input, start, remaining, sticky, set),
        }
    }

    /// Find the next candidate in a Latin-1 subject.
    ///
    /// This is the byte-sized counterpart of [`Self::next_candidate`]. It is
    /// used by callers that keep Latin-1 subjects as bytes instead of widening
    /// them to UTF-16 before searching.
    pub(super) fn next_candidate_latin1(
        &self,
        input: &[u8],
        start: usize,
        remaining: u64,
        sticky: bool,
    ) -> Next {
        if start > input.len() {
            return Next::none(0, false);
        }
        match self {
            Self::None => Next::candidate(start, 0),
            Self::Start { multiline } => {
                next_start_latin1(input, start, remaining, sticky, *multiline)
            }
            Self::Literal {
                units,
                first,
                ignore_case,
            } => next_literal_latin1(input, start, remaining, sticky, units, first, *ignore_case),
            Self::First { set } => next_first_latin1(input, start, remaining, sticky, set),
        }
    }
}

impl CandidateSet {
    fn build(units: &[u32], ignore_case: bool) -> Option<Self> {
        let mut values = Vec::new();
        // A Latin-1 pattern can match a non-Latin-1 input (µ and Greek μ,
        // or ÿ and Ÿ). Fold the subject as well for these sets. For ASCII,
        // legacy Canonicalize excludes mappings from outside ASCII.
        let folded = ignore_case && units.iter().any(|&unit| unit >= 128);
        for &unit in units {
            let unit = u16::try_from(unit).ok()?;
            if folded {
                if unit > 0xff {
                    return None;
                }
                insert_unique(&mut values, canonicalize(u32::from(unit)) as u16);
            } else if ignore_case {
                insert_unique(&mut values, u16::from((unit as u8).to_ascii_uppercase()));
                insert_unique(&mut values, u16::from((unit as u8).to_ascii_lowercase()));
            } else {
                insert_unique(&mut values, unit);
            }
        }
        if values.is_empty() || values.len() > MAX_SET_UNITS {
            return None;
        }
        values.sort_unstable();
        if folded {
            Some(Self::Folded(values))
        } else if values.iter().all(|&value| value <= 0xFF) {
            let mut bits = [0u64; 4];
            for &value in &values {
                bits[value as usize / 64] |= 1 << (value as usize % 64);
            }
            Some(Self::Latin1(bits))
        } else if values.len() <= 16 {
            Some(Self::Small(values))
        } else {
            Some(Self::Sorted(values))
        }
    }

    fn contains(&self, unit: u16) -> bool {
        match self {
            Self::Small(values) => values.contains(&unit),
            Self::Latin1(bits) => {
                unit <= 0xFF && bits[unit as usize / 64] & (1 << (unit as usize % 64)) != 0
            }
            Self::Sorted(values) => values.binary_search(&unit).is_ok(),
            Self::Folded(values) => values
                .binary_search(&(canonicalize(u32::from(unit)) as u16))
                .is_ok(),
        }
    }

    fn contains_byte(&self, byte: u8) -> bool {
        self.contains(u16::from(byte))
    }
}

fn insert_unique(values: &mut Vec<u16>, value: u16) {
    if !values.contains(&value) {
        values.push(value);
    }
}

fn next_start(
    input: Input<'_>,
    start: usize,
    remaining: u64,
    sticky: bool,
    multiline: bool,
) -> Next {
    let is_line_start = |position: usize| {
        position == 0
            || (position <= input.len() && is_line_terminator(u32::from(input[position - 1])))
    };
    if sticky {
        if multiline {
            if is_line_start(start) {
                return Next::candidate(start, 0);
            }
        } else if start == 0 {
            return Next::candidate(0, 0);
        }
        return Next::none(0, false);
    }
    if !multiline {
        if start == 0 {
            return Next::candidate(0, 0);
        }
        return Next::none(0, false);
    }
    let mut position = start;
    let mut skipped = 0u64;
    loop {
        if is_line_start(position) {
            return Next::candidate(position, skipped);
        }
        if position >= input.len() {
            return Next::none(skipped, false);
        }
        if skipped >= remaining {
            return Next::none(skipped, true);
        }
        skipped += 1;
        position += 1;
    }
}

fn next_first(
    input: Input<'_>,
    start: usize,
    remaining: u64,
    sticky: bool,
    set: &CandidateSet,
) -> Next {
    if sticky {
        if start < input.len() && set.contains(input[start]) {
            return Next::candidate(start, 0);
        }
        return Next::none(0, false);
    }
    let available = input.len() - start;
    let limit = available.min(remaining.min(usize::MAX as u64) as usize);
    match input.find(start, start + limit, |unit| set.contains(unit)) {
        Some(found) => Next::candidate(found, (found - start) as u64),
        None => {
            let skipped = limit as u64;
            let exhausted = skipped >= remaining && start + limit < input.len();
            Next::none(skipped, exhausted)
        }
    }
}

fn next_literal(
    input: Input<'_>,
    start: usize,
    remaining: u64,
    sticky: bool,
    units: &[u16],
    first: &CandidateSet,
    ignore_case: bool,
) -> Next {
    if units.is_empty() {
        return Next::candidate(start, 0);
    }
    if start + units.len() > input.len() {
        return Next::none(0, false);
    }
    if sticky {
        if literal_matches(input, start, units, ignore_case) {
            return Next::candidate(start, 0);
        }
        return Next::none(0, false);
    }
    let mut position = start;
    let mut skipped = 0u64;
    loop {
        if position + units.len() > input.len() {
            return Next::none(skipped, false);
        }
        let available = input.len() - position;
        let budget = remaining.saturating_sub(skipped);
        if budget == 0 {
            return Next::none(skipped, true);
        }
        let limit = available.min(budget.min(usize::MAX as u64) as usize);
        match input.find(position, position + limit, |unit| first.contains(unit)) {
            Some(found) => {
                skipped += (found - position) as u64;
                position = found;
                if literal_matches(input, position, units, ignore_case) {
                    return Next::candidate(position, skipped);
                }
                // The first unit matched but the rest of the literal did not.
                // Charge this position and continue from the next one.
                skipped += 1;
                position += 1;
            }
            None => {
                skipped += limit as u64;
                let scanned_end = position + limit;
                let exhausted = skipped >= remaining && scanned_end < input.len();
                return Next::none(skipped, exhausted);
            }
        }
    }
}

fn literal_matches(input: Input<'_>, start: usize, units: &[u16], ignore_case: bool) -> bool {
    if start + units.len() > input.len() {
        return false;
    }
    let matches = |actual: u16, expected: u16| {
        if ignore_case {
            canonically_equivalent(u32::from(actual), u32::from(expected), false)
        } else {
            actual == expected
        }
    };
    match input {
        Input::Flat(input) => input[start..start + units.len()]
            .iter()
            .zip(units)
            .all(|(&actual, &expected)| matches(actual, expected)),
        Input::Segmented(_) => units
            .iter()
            .enumerate()
            .all(|(offset, &expected)| matches(input[start + offset], expected)),
    }
}

fn next_start_latin1(
    input: &[u8],
    start: usize,
    remaining: u64,
    sticky: bool,
    multiline: bool,
) -> Next {
    let is_line_start = |position: usize| {
        position == 0
            || (position <= input.len() && is_line_terminator(u32::from(input[position - 1])))
    };
    if sticky {
        if multiline {
            if is_line_start(start) {
                return Next::candidate(start, 0);
            }
        } else if start == 0 {
            return Next::candidate(0, 0);
        }
        return Next::none(0, false);
    }
    if !multiline {
        if start == 0 {
            return Next::candidate(0, 0);
        }
        return Next::none(0, false);
    }
    let mut position = start;
    let mut skipped = 0u64;
    loop {
        if is_line_start(position) {
            return Next::candidate(position, skipped);
        }
        if position >= input.len() {
            return Next::none(skipped, false);
        }
        if skipped >= remaining {
            return Next::none(skipped, true);
        }
        skipped += 1;
        position += 1;
    }
}

fn next_first_latin1(
    input: &[u8],
    start: usize,
    remaining: u64,
    sticky: bool,
    set: &CandidateSet,
) -> Next {
    if sticky {
        if start < input.len() && set.contains_byte(input[start]) {
            return Next::candidate(start, 0);
        }
        return Next::none(0, false);
    }
    let available = input.len() - start;
    let limit = available.min(remaining.min(usize::MAX as u64) as usize);
    match input[start..start + limit]
        .iter()
        .position(|&byte| set.contains_byte(byte))
    {
        Some(offset) => Next::candidate(start + offset, offset as u64),
        None => {
            let skipped = limit as u64;
            let exhausted = skipped >= remaining && start + limit < input.len();
            Next::none(skipped, exhausted)
        }
    }
}

fn next_literal_latin1(
    input: &[u8],
    start: usize,
    remaining: u64,
    sticky: bool,
    units: &[u16],
    first: &CandidateSet,
    ignore_case: bool,
) -> Next {
    if units.is_empty() {
        return Next::candidate(start, 0);
    }
    if start + units.len() > input.len() {
        return Next::none(0, false);
    }
    if sticky {
        if literal_matches_latin1(input, start, units, ignore_case) {
            return Next::candidate(start, 0);
        }
        return Next::none(0, false);
    }
    let mut position = start;
    let mut skipped = 0u64;
    loop {
        if position + units.len() > input.len() {
            return Next::none(skipped, false);
        }
        let available = input.len() - position;
        let budget = remaining.saturating_sub(skipped);
        if budget == 0 {
            return Next::none(skipped, true);
        }
        let limit = available.min(budget.min(usize::MAX as u64) as usize);
        match input[position..position + limit]
            .iter()
            .position(|&byte| first.contains_byte(byte))
        {
            Some(offset) => {
                skipped += offset as u64;
                position += offset;
                if literal_matches_latin1(input, position, units, ignore_case) {
                    return Next::candidate(position, skipped);
                }
                skipped += 1;
                position += 1;
            }
            None => {
                skipped += limit as u64;
                let scanned_end = position + limit;
                let exhausted = skipped >= remaining && scanned_end < input.len();
                return Next::none(skipped, exhausted);
            }
        }
    }
}

fn literal_matches_latin1(input: &[u8], start: usize, units: &[u16], ignore_case: bool) -> bool {
    let Some(window) = input.get(start..start + units.len()) else {
        return false;
    };
    if ignore_case {
        window.iter().zip(units).all(|(&actual, &expected)| {
            canonically_equivalent(u32::from(actual), u32::from(expected), false)
        })
    } else {
        window
            .iter()
            .zip(units)
            .all(|(&actual, &expected)| u16::from(actual) == expected)
    }
}

/// The first units a node can consume, for prefilter analysis.
enum FirstAtoms {
    Empty,
    Units(Vec<u32>),
    Unknown,
}

fn insert_first(units: &mut Vec<u32>, unit: u32) -> bool {
    if units.contains(&unit) {
        return true;
    }
    if units.len() >= MAX_SET_UNITS {
        return false;
    }
    units.push(unit);
    true
}

fn first_atoms(node: &Node) -> FirstAtoms {
    match node {
        Node::Char(expected) => FirstAtoms::Units(vec![*expected]),
        Node::Class(class) => {
            if class.negated {
                return FirstAtoms::Unknown;
            }
            let mut units = Vec::new();
            for &(lo, hi) in &class.ranges {
                if hi > u16::MAX as u32 {
                    return FirstAtoms::Unknown;
                }
                for unit in lo..=hi {
                    if !insert_first(&mut units, unit) {
                        return FirstAtoms::Unknown;
                    }
                }
            }
            if units.is_empty() {
                FirstAtoms::Unknown
            } else {
                FirstAtoms::Units(units)
            }
        }
        Node::Empty
        | Node::Start
        | Node::End
        | Node::WordBoundary(_)
        | Node::Lookahead { .. }
        | Node::Lookbehind { .. } => FirstAtoms::Empty,
        Node::Group { body, .. } | Node::CaptureChain { body, .. } => first_atoms(body),
        Node::Alt(alternatives) => {
            let mut units = Vec::new();
            let mut saw_empty = false;
            for alternative in alternatives {
                match first_atoms(alternative) {
                    FirstAtoms::Units(more) => {
                        if saw_empty {
                            return FirstAtoms::Unknown;
                        }
                        for unit in more {
                            if !insert_first(&mut units, unit) {
                                return FirstAtoms::Unknown;
                            }
                        }
                    }
                    FirstAtoms::Empty => saw_empty = true,
                    FirstAtoms::Unknown => return FirstAtoms::Unknown,
                }
            }
            if units.is_empty() {
                FirstAtoms::Empty
            } else if saw_empty {
                FirstAtoms::Unknown
            } else {
                FirstAtoms::Units(units)
            }
        }
        Node::Concat(nodes) => {
            let mut optional = Vec::new();
            for node in nodes {
                match first_atoms(node) {
                    FirstAtoms::Empty => continue,
                    FirstAtoms::Units(units) => {
                        if optional.is_empty() {
                            return FirstAtoms::Units(units);
                        }
                        let mut combined = optional;
                        for unit in units {
                            if !insert_first(&mut combined, unit) {
                                return FirstAtoms::Unknown;
                            }
                        }
                        return FirstAtoms::Units(combined);
                    }
                    FirstAtoms::Unknown => {
                        // A repeat that can match empty does not itself
                        // require a first unit. Its body's first units are
                        // optional, and the following node supplies the
                        // required set. If the whole concat can match empty,
                        // the final Empty result disables the filter.
                        if let Node::Repeat(repeat) = node {
                            if repeat.max == 0 {
                                continue;
                            }
                            if repeat.min == 0 {
                                match first_atoms(&repeat.body) {
                                    FirstAtoms::Units(units) => {
                                        for unit in units {
                                            if !insert_first(&mut optional, unit) {
                                                return FirstAtoms::Unknown;
                                            }
                                        }
                                        continue;
                                    }
                                    FirstAtoms::Empty => continue,
                                    FirstAtoms::Unknown => return FirstAtoms::Unknown,
                                }
                            }
                        }
                        return FirstAtoms::Unknown;
                    }
                }
            }
            FirstAtoms::Empty
        }
        Node::Repeat(repeat) if repeat.min > 0 => {
            if min_width(&repeat.body) == 0 {
                FirstAtoms::Unknown
            } else {
                first_atoms(&repeat.body)
            }
        }
        Node::Repeat(_) | Node::NestedRepeats { .. } | Node::ScopedModifiers { .. } => {
            FirstAtoms::Unknown
        }
        Node::Any | Node::BackRef(_) | Node::NamedBackRefs(_) => FirstAtoms::Unknown,
        Node::NamedBackReference { .. } => {
            unreachable!("named backreference resolved before matching")
        }
    }
}

fn literal_prefix(node: &Node, ignore_case: bool) -> Option<Vec<u16>> {
    let mut units = Vec::new();
    collect_prefix(node, ignore_case, &mut units);
    (units.len() >= 2).then_some(units)
}

/// Collect the leading literal units. Returns `false` when the prefix stops.
fn collect_prefix(node: &Node, ignore_case: bool, units: &mut Vec<u16>) -> bool {
    match node {
        Node::Char(ch) => {
            if *ch > u16::MAX as u32 || (ignore_case && *ch > 0xFF) {
                return false;
            }
            units.push(*ch as u16);
            true
        }
        Node::Empty | Node::Start => true,
        Node::Group { body, .. } | Node::CaptureChain { body, .. } => {
            collect_prefix(body, ignore_case, units)
        }
        Node::Concat(nodes) => {
            for node in nodes {
                if !collect_prefix(node, ignore_case, units) {
                    return false;
                }
            }
            true
        }
        _ => false,
    }
}

fn always_zero_width(node: &Node) -> bool {
    match node {
        Node::Empty
        | Node::Start
        | Node::End
        | Node::WordBoundary(_)
        | Node::Lookahead { .. }
        | Node::Lookbehind { .. } => true,
        Node::Group { body, .. } | Node::CaptureChain { body, .. } => always_zero_width(body),
        Node::ScopedModifiers { body, .. } => always_zero_width(body),
        Node::Repeat(repeat) => repeat.max == 0 || always_zero_width(&repeat.body),
        _ => false,
    }
}

fn requires_start(node: &Node) -> bool {
    match node {
        Node::Start => true,
        Node::Concat(nodes) => {
            for node in nodes {
                if requires_start(node) {
                    return true;
                }
                if !always_zero_width(node) {
                    return false;
                }
            }
            false
        }
        Node::Alt(alternatives) => {
            !alternatives.is_empty() && alternatives.iter().all(requires_start)
        }
        Node::Group { body, .. } | Node::CaptureChain { body, .. } => requires_start(body),
        Node::ScopedModifiers {
            multiline, body, ..
        } => multiline.is_none() && requires_start(body),
        Node::Repeat(repeat) => repeat.min > 0 && requires_start(&repeat.body),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Flags, Input, Regex};
    use super::*;

    fn make_plan(pattern: &str, flags: &str) -> Plan {
        let regex = Regex::new(pattern, flags).expect("pattern compiles");
        regex.program.prefilter.clone()
    }

    fn units(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    fn next(plan: &Plan, input: &str, start: usize, remaining: u64) -> Next {
        plan.next_candidate(Input::Flat(&units(input)), start, remaining, false)
    }

    #[test]
    fn literal_prefixes_find_the_full_sequence() {
        let plan = make_plan("abc", "");
        assert_eq!(plan.kind(), PrefilterKind::Literal);
        assert_eq!(next(&plan, "xxabc", 0, 100), Next::candidate(2, 2));
        // The first unit matches twice, but only the full prefix is a
        // candidate, so the failed positions are charged as skipped.
        assert_eq!(next(&plan, "abxabc", 0, 100), Next::candidate(3, 3));
        // Once fewer than three units remain the literal cannot fit, so the
        // scan stops early instead of examining impossible starts.
        assert_eq!(next(&plan, "xxabx", 0, 100), Next::none(3, false));
    }

    #[test]
    fn anchored_starts_do_not_scan() {
        let plan = make_plan("^abc", "");
        assert_eq!(plan.kind(), PrefilterKind::Start);
        assert_eq!(next(&plan, "abc", 0, 100), Next::candidate(0, 0));
        assert_eq!(next(&plan, "xabc", 1, 100), Next::none(0, false));
    }

    #[test]
    fn multiline_starts_skip_to_line_boundaries() {
        let plan = make_plan("^abc", "m");
        assert_eq!(plan.kind(), PrefilterKind::Start);
        assert_eq!(next(&plan, "x\nabc", 1, 100), Next::candidate(2, 1));
        assert_eq!(next(&plan, "xxxx", 1, 2), Next::none(2, true));
    }

    #[test]
    fn first_sets_cover_chars_classes_and_alternation() {
        for pattern in ["a|b", "[ab]c", "(?:a|b)c"] {
            let plan = make_plan(pattern, "");
            assert_eq!(plan.kind(), PrefilterKind::First, "{pattern}");
            assert_eq!(
                next(&plan, "xxb", 0, 100),
                Next::candidate(2, 2),
                "{pattern}"
            );
        }
        let repeated = make_plan("a{2}", "");
        assert_eq!(repeated.kind(), PrefilterKind::First);
        assert_eq!(next(&repeated, "xxa", 0, 100), Next::candidate(2, 2));
        let negated = make_plan("[^a]", "");
        assert_eq!(negated.kind(), PrefilterKind::None);
    }

    #[test]
    fn ignore_case_expands_latin1_sets() {
        let plan = make_plan("abc", "i");
        assert_eq!(plan.kind(), PrefilterKind::Literal);
        assert_eq!(next(&plan, "xxABC", 0, 100), Next::candidate(2, 2));

        for (pattern, input) in [("µ", "xμ"), ("µa", "xΜA"), ("ÿ|a", "xŸ")] {
            let plan = make_plan(pattern, "i");
            assert_eq!(
                next(&plan, input, 0, 100),
                Next::candidate(1, 1),
                "{pattern}"
            );
        }

        let plan = make_plan("é", "i");
        assert_eq!(plan.kind(), PrefilterKind::First);
        assert_eq!(next(&plan, "xÉ", 0, 100), Next::candidate(1, 1));
    }

    #[test]
    fn optional_and_unbounded_first_atoms_are_conservative() {
        for pattern in ["a*b", "a?b", "a{0,3}b", "(?:a|b)*c"] {
            let plan = make_plan(pattern, "");
            assert_eq!(plan.kind(), PrefilterKind::First, "{pattern}");
            assert_eq!(
                next(&plan, "xxb", 0, 100),
                Next::candidate(2, 2),
                "{pattern}"
            );
        }
        let plan = make_plan("a*b", "");
        assert_eq!(next(&plan, "xxc", 0, 100), Next::none(3, false));

        for pattern in ["a*", "a*b*", "a?", "a{0,2}"] {
            assert_eq!(
                make_plan(pattern, "").kind(),
                PrefilterKind::None,
                "{pattern}"
            );
        }
    }

    #[test]
    fn unicode_and_uncertain_flags_fall_back() {
        assert_eq!(make_plan("abc", "u").kind(), PrefilterKind::None);
        assert_eq!(make_plan("abc", "v").kind(), PrefilterKind::None);
        assert_eq!(make_plan("Ω", "i").kind(), PrefilterKind::None);
        assert_eq!(make_plan("a|", "").kind(), PrefilterKind::None);
        assert_eq!(make_plan("(?i:a)b", "").kind(), PrefilterKind::None);
        assert_eq!(make_plan("a*b", "").kind(), PrefilterKind::First);
        assert_eq!(make_plan("(?:a|)*b", "").kind(), PrefilterKind::None);
    }

    #[test]
    fn sticky_plans_do_not_scan() {
        let plan = make_plan("a|b", "");
        let input = units("xb");
        assert_eq!(
            plan.next_candidate(Input::Flat(&input), 0, 100, true),
            Next::none(0, false)
        );
        assert_eq!(
            plan.next_candidate(Input::Flat(&input), 1, 100, true),
            Next::candidate(1, 0)
        );
    }

    #[test]
    fn scans_are_bounded_by_the_work_budget() {
        let plan = make_plan("a|b", "");
        assert_eq!(next(&plan, "xxxx", 0, 2), Next::none(2, true));
        // Finding the candidate at position two needs two skipped units plus
        // one unit left for the matcher attempt.
        assert_eq!(next(&plan, "xxbx", 0, 2), Next::none(2, true));
        assert_eq!(next(&plan, "xxbx", 0, 3), Next::candidate(2, 2));
    }

    #[test]
    fn latin1_skip_matches_the_utf16_skip() {
        let plan = make_plan("abc", "");
        assert_eq!(
            plan.next_candidate_latin1(b"xxabc", 0, 100, false),
            Next::candidate(2, 2)
        );
        assert_eq!(
            plan.next_candidate_latin1(b"xxabx", 0, 100, false),
            Next::none(3, false)
        );

        let plan = make_plan("a|b", "");
        assert_eq!(
            plan.next_candidate_latin1(b"xxb", 0, 100, false),
            Next::candidate(2, 2)
        );

        let plan = make_plan("^abc", "m");
        assert_eq!(
            plan.next_candidate_latin1(b"x\nabc", 1, 100, false),
            Next::candidate(2, 1)
        );
    }

    #[test]
    fn escaped_literals_use_the_resolved_units() {
        let plan = make_plan(r"\x61bc", "");
        assert_eq!(plan.kind(), PrefilterKind::Literal);
        assert_eq!(next(&plan, "xxabc", 0, 100), Next::candidate(2, 2));
    }

    #[test]
    fn plan_metadata_is_stable() {
        assert!(!Flags::default().unicode);
        assert_eq!(make_plan("abc", "").kind(), PrefilterKind::Literal);
        assert_eq!(make_plan("a", "").kind(), PrefilterKind::First);
        assert_eq!(make_plan("^a", "").kind(), PrefilterKind::Start);
    }
}
