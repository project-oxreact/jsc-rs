// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in
// LICENSE.
//
// This file adapts the stable sort that `TypedArray.prototype.sort` runs with a
// comparator, from WebKit:
//
//   Source/JavaScriptCore/runtime/StableSort.h
//     coerceComparatorResultToBoolean
//     arrayInsertionSort
//     extendAndNormalizeRun
//     mergeRunsSimple
//     arrayStableSort (MergeStrategy::Simple)
//
// at WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
//
// Those functions are covered by the following notice:
//

// StableSort.h
/*
 * Copyright (C) 2024-2026 Apple Inc. All rights reserved.
 * Copyright (C) 2018-2026 the V8 project authors. All rights reserved.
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
 * THIS SOFTWARE IS PROVIDED BY APPLE INC. ``AS IS'' AND ANY
 * EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
 * IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
 * PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL APPLE INC. OR
 * CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
 * EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
 * PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
 * PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY
 * OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
 * (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
 * OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
 */
/*
 * Copyright (c) 2001, 2002, 2003, 2004, 2005, 2006, 2007, 2008, 2009, 2010,
 * 2011, 2012, 2013, 2014, 2015, 2016, 2017, 2018 Python Software Foundation;
 * All Rights Reserved
 *
 * Part of the implementation, e.g. galloping merge, is coming from Python's TimSort.
 *
 * https://github.com/python/cpython/blob/master/Objects/listobject.c
 *
 * Detailed analysis and a description of the algorithm can be found at:
 *
 * https://github.com/python/cpython/blob/master/Objects/listsort.txt
 */

// The run merging order is Powersort, from Munro and Wild, "Nearly-Optimal
// Mergesorts: Fast, Practical Sorting Methods That Optimally Adapt to
// Existing Runs", Dagstuhl, 2018 (https://doi.org/10.4230/LIPIcs.ESA.2018.63).

//! The stable sort of a typed array with a comparator, as a state machine.
//!
//! The comparator is script code, which the host cannot call, so the sort cannot call it
//! either. [`Sorter`] is the algorithm turned inside out: [`Sorter::advance`] runs until it
//! needs to know whether one element goes before another and returns [`Step::Compare`], and
//! the next call hands in the answer. The comparisons it asks for, and their order, are
//! those of `arrayStableSort<MergeStrategy::Simple>`: runs are found and normalized, short
//! runs are extended by binary insertion sort to 64 elements, and runs are merged in
//! Powersort order. A comparator that is inconsistent therefore gets the same output as the
//! pinned engine gives, not just a plausible one, and a comparator with side effects sees
//! the same calls.
//!
//! Elements are opaque, at most eight bytes wide. They are never interpreted here, so a NaN
//! keeps every bit it had. The sorter holds the elements and a working set of the same size
//! and nothing else that grows with the input, apart from the stack of pending runs, which
//! has at most 65 entries.

/// `extendRunCutoff`: a run shorter than this is extended by insertion sort.
pub(crate) const EXTEND_RUN_CUTOFF: usize = 8;
/// `forceRunLength`: how far insertion sort extends a short run.
pub(crate) const FORCE_RUN_LENGTH: usize = 64;

/// An element: its first `width` bytes, in the byte order of the view it came from.
pub type Item = [u8; 8];

/// What the sorter needs next.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Step {
    /// Call the comparator with [`Sorter::operands`] and pass its answer to the next
    /// [`Sorter::advance`].
    Compare,
    /// The elements are sorted.
    Done,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Which {
    First,
    Second,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Run {
    begin: usize,
    end: usize,
}

#[derive(Clone, Copy, Debug)]
struct Entry {
    run: Run,
    power: u32,
}

/// What follows an insertion sort.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Then {
    /// The whole input was sorted.
    Done,
    /// The run that was too short now ends at the end of what was sorted.
    Run(Which),
}

/// What follows a merge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Merged {
    /// Back to merging the pending runs that are weaker than `power`.
    Pending(u32),
    /// On to the runs that remain at the end.
    Last,
}

#[derive(Clone, Copy, Debug)]
enum State {
    Start,
    Done,
    // `extendAndNormalizeRun` from `begin`.
    ExtendStart {
        which: Which,
        begin: usize,
    },
    ExtendDirection {
        which: Which,
        begin: usize,
    },
    Descending {
        which: Which,
        begin: usize,
        end: usize,
    },
    DescendingAnswer {
        which: Which,
        begin: usize,
        end: usize,
    },
    Ascending {
        which: Which,
        begin: usize,
        end: usize,
    },
    AscendingAnswer {
        which: Which,
        begin: usize,
        end: usize,
    },
    // The run `begin..=end` is found; extend it by insertion sort if it is short.
    Extended {
        which: Which,
        begin: usize,
        end: usize,
    },
    // `arrayInsertionSort` over `len` elements from `base`; `i` is the one being inserted.
    Insert {
        base: usize,
        len: usize,
        i: usize,
        then: Then,
    },
    Search {
        base: usize,
        len: usize,
        i: usize,
        left: usize,
        right: usize,
        value: Item,
        then: Then,
    },
    SearchAnswer {
        base: usize,
        len: usize,
        i: usize,
        left: usize,
        right: usize,
        middle: usize,
        value: Item,
        then: Then,
    },
    // "See if we can extend the run any more."
    More {
        which: Which,
    },
    MoreAnswer {
        which: Which,
    },
    RunDone {
        which: Which,
    },
    MainLoop,
    MergePending {
        power: u32,
    },
    MergeLast,
    // `mergeRunsSimple` into the working set, then the copy back.
    Merge {
        left: usize,
        left_end: usize,
        right: usize,
        right_end: usize,
        dst: usize,
        start: usize,
        then: Merged,
    },
    MergeAnswer {
        left: usize,
        left_end: usize,
        right: usize,
        right_end: usize,
        dst: usize,
        start: usize,
        then: Merged,
    },
}

/// A stable sort in progress. See the module notes.
#[derive(Debug)]
pub struct Sorter {
    width: usize,
    length: usize,
    elements: Vec<u8>,
    working: Vec<u8>,
    stack: Vec<Entry>,
    run1: Run,
    run2: Run,
    state: State,
    pending: Option<(Item, Item)>,
}

/// `coerceComparatorResultToBoolean` after the comparator's result is a number: the first
/// element goes first only when the result is below zero, and NaN is not.
#[must_use]
pub fn goes_first(result: f64) -> bool {
    result < 0.0
}

/// `power` of `arrayStableSort` for an input of `n` elements: how deep in the merge tree the
/// boundary between the runs `left..middle` and `middle..=right` falls. A run with a smaller
/// power is merged later.
pub(crate) fn power(n: usize, left: usize, middle: usize, right: usize) -> u32 {
    let n = n as u128;
    let n1 = (middle - left) as u128;
    let n2 = (right - middle + 1) as u128;
    let a = ((left as u128) * 2 + n1) << 62;
    let b = ((middle as u128) * 2 + n2) << 62;
    let differing = (a / n) ^ (b / n);
    debug_assert!(differing >> 64 == 0);
    (differing as u64).leading_zeros()
}

impl Sorter {
    /// A sorter for the `width`-byte elements in `elements`, or `None` when the bytes are not
    /// a whole number of elements, `width` is not 1 to 8, or the working set cannot be had.
    #[must_use]
    pub fn new(width: usize, elements: Vec<u8>) -> Option<Self> {
        if !(1..=8).contains(&width) || !elements.len().is_multiple_of(width) {
            return None;
        }
        let mut working = Vec::new();
        working.try_reserve_exact(elements.len()).ok()?;
        working.resize(elements.len(), 0);
        let length = elements.len() / width;
        Some(Self {
            width,
            length,
            elements,
            working,
            stack: Vec::new(),
            run1: Run { begin: 0, end: 0 },
            run2: Run { begin: 0, end: 0 },
            state: State::Start,
            pending: None,
        })
    }

    /// The number of elements.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.length
    }

    /// Whether there is nothing to sort.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.length == 0
    }

    /// The two elements to compare: the comparator is called with them in this order, and its
    /// answer is whether the first goes before the second.
    #[must_use]
    pub const fn operands(&self) -> Option<(Item, Item)> {
        self.pending
    }

    /// The elements, sorted once [`Step::Done`] was returned.
    #[must_use]
    pub fn elements(&self) -> &[u8] {
        &self.elements
    }

    /// The bytes the sorter has reserved, for the caller to account for.
    #[must_use]
    pub const fn reserved_bytes(&self) -> usize {
        self.elements.len() * 2
    }

    fn at(&self, index: usize) -> Item {
        let mut item = [0; 8];
        let start = index * self.width;
        item[..self.width].copy_from_slice(&self.elements[start..start + self.width]);
        item
    }

    fn put(bytes: &mut [u8], width: usize, index: usize, item: Item) {
        let start = index * width;
        bytes[start..start + width].copy_from_slice(&item[..width]);
    }

    fn ask(&mut self, left: Item, right: Item, next: State) -> Step {
        self.pending = Some((left, right));
        self.state = next;
        Step::Compare
    }

    fn run_mut(&mut self, which: Which) -> &mut Run {
        match which {
            Which::First => &mut self.run1,
            Which::Second => &mut self.run2,
        }
    }

    fn reverse(&mut self, begin: usize, end: usize) {
        let (mut low, mut high) = (begin, end);
        while low < high {
            let (a, b) = (self.at(low), self.at(high));
            Self::put(&mut self.elements, self.width, low, b);
            Self::put(&mut self.elements, self.width, high, a);
            low += 1;
            high -= 1;
        }
    }

    fn power(&self, left: usize, middle: usize, right: usize) -> u32 {
        power(self.length, left, middle, right)
    }

    /// Runs until the next comparison or the end. `answer` is the result of the comparison
    /// that the previous call asked for, and `None` for the first call.
    ///
    /// # Panics
    ///
    /// Panics when a comparison was asked for and `answer` is `None`, or when the sort is
    /// already done.
    pub fn advance(&mut self, answer: Option<bool>) -> Step {
        let mut answer = answer;
        loop {
            self.pending = None;
            match self.state {
                State::Done => return Step::Done,
                State::Start => self.start(),
                State::ExtendStart { which, begin } => {
                    if begin + 1 >= self.length {
                        self.state = State::Extended {
                            which,
                            begin,
                            end: begin,
                        };
                    } else {
                        let (next, current) = (self.at(begin + 1), self.at(begin));
                        return self.ask(next, current, State::ExtendDirection { which, begin });
                    }
                }
                State::ExtendDirection { which, begin } => {
                    // A run that starts descending needs a strict inequality to stay stable.
                    let descending = answer.take().expect("an answer");
                    self.state = if descending {
                        State::Descending {
                            which,
                            begin,
                            end: begin + 1,
                        }
                    } else {
                        State::Ascending {
                            which,
                            begin,
                            end: begin + 1,
                        }
                    };
                }
                State::Descending { which, begin, end } => {
                    if end + 1 < self.length {
                        let (next, current) = (self.at(end + 1), self.at(end));
                        return self.ask(
                            next,
                            current,
                            State::DescendingAnswer { which, begin, end },
                        );
                    }
                    self.reverse(begin, end);
                    self.state = State::Extended { which, begin, end };
                }
                State::DescendingAnswer { which, begin, end } => {
                    if answer.take().expect("an answer") {
                        self.state = State::Descending {
                            which,
                            begin,
                            end: end + 1,
                        };
                    } else {
                        self.reverse(begin, end);
                        self.state = State::Extended { which, begin, end };
                    }
                }
                State::Ascending { which, begin, end } => {
                    if end + 1 < self.length {
                        let (next, current) = (self.at(end + 1), self.at(end));
                        return self.ask(
                            next,
                            current,
                            State::AscendingAnswer { which, begin, end },
                        );
                    }
                    self.state = State::Extended { which, begin, end };
                }
                State::AscendingAnswer { which, begin, end } => {
                    self.state = if answer.take().expect("an answer") {
                        State::Extended { which, begin, end }
                    } else {
                        State::Ascending {
                            which,
                            begin,
                            end: end + 1,
                        }
                    };
                }
                State::Extended { which, begin, end } => {
                    *self.run_mut(which) = Run { begin, end };
                    self.state = if end - begin < EXTEND_RUN_CUTOFF {
                        // If the run is too short, insertion sort a bit.
                        let len = FORCE_RUN_LENGTH.min(self.length - begin);
                        State::Insert {
                            base: begin,
                            len,
                            i: end - begin + 1,
                            then: Then::Run(which),
                        }
                    } else {
                        State::More { which }
                    };
                }
                State::Insert { base, len, i, then } => self.insert(base, len, i, then),
                State::Search {
                    base,
                    len,
                    i,
                    left,
                    right,
                    value,
                    then,
                } => {
                    if left < right {
                        let middle = left + (right - left) / 2;
                        let target = self.at(base + middle);
                        return self.ask(
                            value,
                            target,
                            State::SearchAnswer {
                                base,
                                len,
                                i,
                                left,
                                right,
                                middle,
                                value,
                                then,
                            },
                        );
                    }
                    // Shift what is above the slot up by one and drop the value in.
                    let width = self.width;
                    self.elements.copy_within(
                        (base + left) * width..(base + i) * width,
                        (base + left + 1) * width,
                    );
                    Self::put(&mut self.elements, width, base + left, value);
                    self.state = State::Insert {
                        base,
                        len,
                        i: i + 1,
                        then,
                    };
                }
                State::SearchAnswer {
                    base,
                    len,
                    i,
                    left,
                    right,
                    middle,
                    value,
                    then,
                } => {
                    let (left, right) = if answer.take().expect("an answer") {
                        (left, middle)
                    } else {
                        (middle + 1, right)
                    };
                    self.state = State::Search {
                        base,
                        len,
                        i,
                        left,
                        right,
                        value,
                        then,
                    };
                }
                State::More { which } => {
                    let run = *self.run_mut(which);
                    if run.end + 1 < self.length {
                        let (next, current) = (self.at(run.end + 1), self.at(run.end));
                        return self.ask(next, current, State::MoreAnswer { which });
                    }
                    self.state = State::RunDone { which };
                }
                State::MoreAnswer { which } => {
                    if answer.take().expect("an answer") {
                        self.state = State::RunDone { which };
                    } else {
                        self.run_mut(which).end += 1;
                        self.state = State::More { which };
                    }
                }
                State::RunDone { which } => match which {
                    Which::First => self.state = State::MainLoop,
                    Which::Second => {
                        let power = self.power(self.run1.begin, self.run2.begin, self.run2.end);
                        self.state = State::MergePending { power };
                    }
                },
                State::MainLoop => {
                    if self.run1.end + 1 < self.length {
                        // Detect ascending or descending run, normalize to ascending.
                        self.state = State::ExtendStart {
                            which: Which::Second,
                            begin: self.run1.end + 1,
                        };
                    } else {
                        self.state = State::MergeLast;
                    }
                }
                State::MergePending { power } => match self.stack.last().copied() {
                    Some(entry) if entry.power > power => {
                        self.stack.pop();
                        self.state = self.begin_merge(entry.run, Merged::Pending(power));
                    }
                    _ => {
                        self.stack.push(Entry {
                            run: self.run1,
                            power,
                        });
                        self.run1 = self.run2;
                        self.state = State::MainLoop;
                    }
                },
                State::MergeLast => match self.stack.pop() {
                    Some(entry) => self.state = self.begin_merge(entry.run, Merged::Last),
                    None => self.state = State::Done,
                },
                State::Merge {
                    left,
                    left_end,
                    right,
                    right_end,
                    dst,
                    start,
                    then,
                } => {
                    if dst >= right_end {
                        self.finish_merge(start, then);
                    } else if right < right_end {
                        if left >= left_end {
                            let item = self.at(right);
                            Self::put(&mut self.working, self.width, dst, item);
                            self.state = State::Merge {
                                left,
                                left_end,
                                right: right + 1,
                                right_end,
                                dst: dst + 1,
                                start,
                                then,
                            };
                        } else {
                            let (from_right, from_left) = (self.at(right), self.at(left));
                            return self.ask(
                                from_right,
                                from_left,
                                State::MergeAnswer {
                                    left,
                                    left_end,
                                    right,
                                    right_end,
                                    dst,
                                    start,
                                    then,
                                },
                            );
                        }
                    } else {
                        let item = self.at(left);
                        Self::put(&mut self.working, self.width, dst, item);
                        self.state = State::Merge {
                            left: left + 1,
                            left_end,
                            right,
                            right_end,
                            dst: dst + 1,
                            start,
                            then,
                        };
                    }
                }
                State::MergeAnswer {
                    left,
                    left_end,
                    right,
                    right_end,
                    dst,
                    start,
                    then,
                } => {
                    let (left, right) = if answer.take().expect("an answer") {
                        let item = self.at(right);
                        Self::put(&mut self.working, self.width, dst, item);
                        (left, right + 1)
                    } else {
                        let item = self.at(left);
                        Self::put(&mut self.working, self.width, dst, item);
                        (left + 1, right)
                    };
                    self.state = State::Merge {
                        left,
                        left_end,
                        right,
                        right_end,
                        dst: dst + 1,
                        start,
                        then,
                    };
                }
            }
        }
    }

    fn start(&mut self) {
        if self.length == 0 {
            self.state = State::Done;
        } else if self.length < EXTEND_RUN_CUTOFF {
            // If the array is small, Powersort probably isn't worth it. Just insertion sort.
            self.state = State::Insert {
                base: 0,
                len: self.length,
                i: 1,
                then: Then::Done,
            };
        } else {
            self.state = State::ExtendStart {
                which: Which::First,
                begin: 0,
            };
        }
    }

    fn insert(&mut self, base: usize, len: usize, i: usize, then: Then) {
        if i >= len {
            self.state = match then {
                Then::Done => State::Done,
                Then::Run(which) => {
                    // The run now reaches as far as the insertion sort did.
                    let run = self.run_mut(which);
                    run.end = run.begin + len - 1;
                    State::More { which }
                }
            };
            return;
        }
        let value = self.at(base + i);
        self.state = State::Search {
            base,
            len,
            i,
            left: 0,
            right: i,
            value,
            then,
        };
    }

    fn begin_merge(&self, pending: Run, then: Merged) -> State {
        State::Merge {
            left: pending.begin,
            left_end: pending.end + 1,
            right: self.run1.begin,
            right_end: self.run1.end + 1,
            dst: pending.begin,
            start: pending.begin,
            then,
        }
    }

    fn finish_merge(&mut self, start: usize, then: Merged) {
        let end = self.run1.end + 1;
        let (from, to) = (start * self.width, end * self.width);
        self.elements[from..to].copy_from_slice(&self.working[from..to]);
        self.run1.begin = start;
        self.state = match then {
            Merged::Pending(power) => State::MergePending { power },
            Merged::Last => State::MergeLast,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The upstream algorithm written the way upstream writes it, with the comparator called
    /// directly, to check that the state machine asks the same questions in the same order.
    fn reference(values: &[u8], compare: &mut dyn FnMut(u8, u8) -> bool) -> Vec<u8> {
        let mut src = values.to_vec();
        let mut working = vec![0u8; src.len()];
        let n = src.len();
        if n == 0 {
            return src;
        }
        fn insertion(
            span: &mut [u8],
            compare: &mut dyn FnMut(u8, u8) -> bool,
            sorted_header: usize,
        ) {
            for i in sorted_header + 1..span.len() {
                let value = span[i];
                let (mut left, mut right) = (0, i);
                while left < right {
                    let middle = left + (right - left) / 2;
                    if !compare(value, span[middle]) {
                        left = middle + 1;
                    } else {
                        right = middle;
                    }
                }
                let mut t = value;
                for slot in &mut span[left..i] {
                    std::mem::swap(slot, &mut t);
                }
                span[i] = t;
            }
        }
        fn extend(span: &mut [u8], begin: usize, compare: &mut dyn FnMut(u8, u8) -> bool) -> usize {
            let mut end = begin;
            if end + 1 >= span.len() {
                return end;
            }
            if compare(span[end + 1], span[end]) {
                end += 1;
                while end + 1 < span.len() {
                    if !compare(span[end + 1], span[end]) {
                        break;
                    }
                    end += 1;
                }
                span[begin..=end].reverse();
            } else {
                end += 1;
                while end + 1 < span.len() {
                    if compare(span[end + 1], span[end]) {
                        break;
                    }
                    end += 1;
                }
            }
            end
        }
        if n < EXTEND_RUN_CUTOFF {
            insertion(&mut src, compare, 0);
            return src;
        }
        let power = |left: usize, middle: usize, right: usize| -> u32 {
            let n1 = (middle - left) as u128;
            let n2 = (right - middle + 1) as u128;
            let a = ((left as u128) * 2 + n1) << 62;
            let b = ((middle as u128) * 2 + n2) << 62;
            (((a / n as u128) ^ (b / n as u128)) as u64).leading_zeros()
        };
        let mut stack: Vec<(usize, usize, u32)> = Vec::new();
        let mut run1 = (0usize, extend(&mut src, 0, compare));
        let finish_run =
            |src: &mut Vec<u8>, run: &mut (usize, usize), c: &mut dyn FnMut(u8, u8) -> bool| {
                if run.1 - run.0 < EXTEND_RUN_CUTOFF {
                    let size = FORCE_RUN_LENGTH.min(n - run.0);
                    insertion(&mut src[run.0..run.0 + size], c, run.1 - run.0);
                    run.1 = run.0 + size - 1;
                }
                while run.1 + 1 < n {
                    if c(src[run.1 + 1], src[run.1]) {
                        break;
                    }
                    run.1 += 1;
                }
            };
        finish_run(&mut src, &mut run1, compare);
        let merge = |src: &mut Vec<u8>,
                     working: &mut Vec<u8>,
                     a: (usize, usize),
                     b: (usize, usize),
                     c: &mut dyn FnMut(u8, u8) -> bool| {
            let (mut left, left_end, mut right, right_end) = (a.0, a.1 + 1, b.0, b.1 + 1);
            for slot in &mut working[a.0..right_end] {
                if right < right_end {
                    if left >= left_end {
                        *slot = src[right];
                        right += 1;
                        continue;
                    }
                    if c(src[right], src[left]) {
                        *slot = src[right];
                        right += 1;
                        continue;
                    }
                }
                *slot = src[left];
                left += 1;
            }
            src[a.0..=b.1].copy_from_slice(&working[a.0..=b.1]);
        };
        while run1.1 + 1 < n {
            let mut run2 = (run1.1 + 1, 0);
            run2.1 = extend(&mut src, run2.0, compare);
            finish_run(&mut src, &mut run2, compare);
            let p = power(run1.0, run2.0, run2.1);
            while stack.last().is_some_and(|top| top.2 > p) {
                let top = stack.pop().unwrap();
                merge(&mut src, &mut working, (top.0, top.1), run1, compare);
                run1.0 = top.0;
            }
            stack.push((run1.0, run1.1, p));
            run1 = run2;
        }
        while let Some(top) = stack.pop() {
            merge(&mut src, &mut working, (top.0, top.1), run1, compare);
            run1.0 = top.0;
        }
        src
    }

    fn drive(values: &[u8], compare: &mut dyn FnMut(u8, u8) -> bool) -> Vec<u8> {
        let mut sorter = Sorter::new(1, values.to_vec()).unwrap();
        let mut answer = None;
        while sorter.advance(answer) == Step::Compare {
            let (left, right) = sorter.operands().unwrap();
            answer = Some(compare(left[0], right[0]));
        }
        sorter.elements().to_vec()
    }

    /// A small deterministic generator, so that the tests need no dependency.
    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            self.0 >> 33
        }
    }

    #[test]
    fn it_asks_what_the_reference_asks_in_the_same_order() {
        let mut random = Lcg(7);
        for length in (0..80).chain([127, 128, 129, 200, 255, 256]) {
            for modulus in [2, 5, 256] {
                for shape in 0..4 {
                    let values: Vec<u8> = (0..length)
                        .map(|i| match shape {
                            0 => (random.next() % modulus) as u8,
                            1 => (i as u64 % modulus) as u8,
                            2 => ((length - i) as u64 % modulus) as u8,
                            _ => ((i / 3) as u64 % modulus) as u8,
                        })
                        .collect();
                    let (mut seen_a, mut seen_b) = (Vec::new(), Vec::new());
                    let expected = reference(&values, &mut |a, b| {
                        seen_a.push((a, b));
                        a < b
                    });
                    let got = drive(&values, &mut |a, b| {
                        seen_b.push((a, b));
                        a < b
                    });
                    assert_eq!(got, expected, "{values:?}");
                    assert_eq!(seen_b, seen_a, "{values:?}");
                    let mut sorted = values.clone();
                    sorted.sort_unstable();
                    assert_eq!(got, sorted, "{values:?}");
                }
            }
        }
    }

    #[test]
    fn an_inconsistent_comparator_gets_the_same_answers_as_the_reference() {
        let mut random = Lcg(99);
        for length in [3, 9, 40, 70, 130, 300] {
            for round in 0..6 {
                let values: Vec<u8> = (0..length).map(|_| (random.next() % 50) as u8).collect();
                let mut verdicts = Vec::new();
                let mut calls = 0usize;
                let mut decide = |_: u8, _: u8| {
                    // The same pseudo-random verdict for the same call number in both runs.
                    calls += 1;
                    let mut state = Lcg((calls as u64) ^ (round * 1_000_003));
                    let verdict = state.next().is_multiple_of(3);
                    verdicts.push(verdict);
                    verdict
                };
                let expected = reference(&values, &mut decide);
                let first = std::mem::take(&mut verdicts);
                let mut calls = 0usize;
                let got = drive(&values, &mut |_, _| {
                    calls += 1;
                    let mut state = Lcg((calls as u64) ^ (round * 1_000_003));
                    state.next().is_multiple_of(3)
                });
                assert_eq!(got, expected);
                assert_eq!(calls, first.len());
            }
        }
    }

    #[test]
    fn wide_elements_keep_all_their_bytes() {
        let mut bytes = Vec::new();
        for value in [9u64, 3, u64::MAX, 0, 3] {
            bytes.extend_from_slice(&value.to_ne_bytes());
        }
        let mut sorter = Sorter::new(8, bytes).unwrap();
        let mut answer = None;
        while sorter.advance(answer) == Step::Compare {
            let (left, right) = sorter.operands().unwrap();
            answer = Some(u64::from_ne_bytes(left) < u64::from_ne_bytes(right));
        }
        let elements = sorter.elements();
        let sorted: Vec<u64> = (0..elements.len() / 8)
            .map(|index| u64::from_ne_bytes(elements[index * 8..index * 8 + 8].try_into().unwrap()))
            .collect();
        assert_eq!(sorted, [0, 3, 3, 9, u64::MAX]);
    }

    #[test]
    fn it_refuses_what_is_not_whole_elements() {
        assert!(Sorter::new(0, vec![]).is_none());
        assert!(Sorter::new(9, vec![0; 9]).is_none());
        assert!(Sorter::new(4, vec![0; 6]).is_none());
        assert!(Sorter::new(4, vec![]).unwrap().is_empty());
    }

    #[test]
    fn a_result_goes_first_only_below_zero() {
        assert!(goes_first(-1.0));
        assert!(goes_first(-0.5));
        assert!(!goes_first(0.0));
        assert!(!goes_first(-0.0));
        assert!(!goes_first(f64::NAN));
        assert!(!goes_first(3.0));
    }
}
