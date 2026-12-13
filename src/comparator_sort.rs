// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause AND Python-2.0
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in
// LICENSE.
//
// This file adapts the stable sort that `Array.prototype.sort` and `toSorted` run with a
// comparator, from WebKit:
//
//   Source/JavaScriptCore/runtime/StableSort.h
//     arrayInsertionSort
//     extendAndNormalizeRun
//     gallopLeft
//     gallopRight
//     mergePowersortRuns
//     arrayStableSort (MergeStrategy::Galloping)
//
// at WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
//
// Those functions are covered by the following notices:
//
// Copyright (C) 2024-2026 Apple Inc. All rights reserved.
// Copyright (C) 2018-2026 the V8 project authors. All rights reserved.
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
// PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL APPLE INC. OR
// CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
// EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
// PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
// PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY
// OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
// (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
// OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
//
// Part of the upstream implementation, e.g. galloping merge, is derived from
// Python's TimSort:
//
// Copyright (c) 2001, 2002, 2003, 2004, 2005, 2006, 2007, 2008, 2009, 2010,
// 2011, 2012, 2013, 2014, 2015, 2016, 2017, 2018 Python Software Foundation;
// All Rights Reserved
//
// https://github.com/python/cpython/blob/master/Objects/listobject.c
// https://github.com/python/cpython/blob/master/Objects/listsort.txt
//
// The run merging order is Powersort, from Munro and Wild, "Nearly-Optimal
// Mergesorts: Fast, Practical Sorting Methods That Optimally Adapt to
// Existing Runs", Dagstuhl, 2018 (https://doi.org/10.4230/LIPIcs.ESA.2018.63).

//! The stable sort of an array with a comparator, as a coroutine.
//!
//! The comparator is script code, which the host cannot call, so the sort cannot call it
//! either. [`Sort`] is the algorithm turned inside out: [`Sort::advance`] runs until it
//! needs to know whether one element goes before another and returns [`Step::Compare`], and
//! the next call hands in the answer. The comparisons it asks for, and their order, are
//! those of `arrayStableSort<MergeStrategy::Galloping>`: runs are found and normalized,
//! short runs are extended by binary insertion sort to 64 elements, runs are merged in
//! Powersort order, and a merge gallops when one side keeps winning. A comparator that is
//! inconsistent therefore gets the same output as the pinned engine gives, and a comparator
//! with side effects sees the same calls.
//!
//! The sort is written once, in the order of the original, as an `async` function whose only
//! suspension point is the comparison. It is driven by hand with a waker that does nothing,
//! so nothing is spawned and no thread is involved. [`crate::typed_sort::Sorter`] is the same
//! algorithm for the plain merge of the typed arrays, written as an explicit state machine; the
//! run detection, the constants and the merge order are shared with it.
//!
//! The elements are positions (`u32`) in a list the caller keeps: the sort moves them and
//! never looks at what they stand for. It holds the positions and a working set of the same
//! size, and nothing else that grows with the input, apart from the stack of pending runs,
//! which has at most 65 entries.

use crate::typed_sort::{EXTEND_RUN_CUTOFF, FORCE_RUN_LENGTH, power};
pub use crate::typed_sort::{Step, goes_first};
use std::cell::Cell;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

/// `minGallopThreshold`: how many wins in a row make a merge gallop.
const MIN_GALLOP_THRESHOLD: usize = 7;

/// The most elements a sort holds, so that a position fits `u32` with room to spare.
pub const MAX_ELEMENTS: usize = 1 << 31;

/// What the coroutine and the driver pass to each other.
#[derive(Default)]
struct Link {
    /// The comparison the coroutine waits for.
    pending: Cell<Option<(u32, u32)>>,
    /// The answer to it.
    answer: Cell<Option<bool>>,
}

/// The suspension point: reports `Pending` once, and is ready with the answer on the next poll.
struct Ask<'a> {
    link: &'a Link,
    asked: bool,
}

impl Future for Ask<'_> {
    type Output = bool;

    fn poll(mut self: Pin<&mut Self>, _context: &mut Context<'_>) -> Poll<bool> {
        if self.asked {
            let answer = self.link.answer.take();
            // The driver answers before it polls again; a missing answer is its bug.
            Poll::Ready(answer.expect("an answer to the comparison"))
        } else {
            self.asked = true;
            Poll::Pending
        }
    }
}

/// Whether the element `left` goes before `right`: `comparator(left, right)` of the original.
async fn before(link: &Link, left: u32, right: u32) -> bool {
    link.pending.set(Some((left, right)));
    Ask { link, asked: false }.await
}

/// A stable sort in progress. See the module notes.
pub struct Sort {
    link: Rc<Link>,
    future: Option<Pin<Box<dyn Future<Output = Vec<u32>>>>>,
    sorted: Vec<u32>,
    length: usize,
    waiting: bool,
}

impl std::fmt::Debug for Sort {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Sort")
            .field("length", &self.length)
            .field("waiting", &self.waiting)
            .field("done", &self.future.is_none())
            .finish()
    }
}

impl Sort {
    /// A sort of the positions `0..length`, or `None` when `length` is above
    /// [`MAX_ELEMENTS`] or the positions and the working set cannot be had.
    #[must_use]
    pub fn new(length: usize) -> Option<Self> {
        if length > MAX_ELEMENTS {
            return None;
        }
        let mut elements = Vec::new();
        elements.try_reserve_exact(length).ok()?;
        elements.extend(0..length as u32);
        let mut working = Vec::new();
        working.try_reserve_exact(length).ok()?;
        working.resize(length, 0);
        let link = Rc::new(Link::default());
        let future = Box::pin(run(Rc::clone(&link), elements, working));
        Some(Self {
            link,
            future: Some(future),
            sorted: Vec::new(),
            length,
            waiting: false,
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

    /// The two positions to compare: the comparator is called with what they stand for, in
    /// this order, and its answer is whether the first goes before the second.
    #[must_use]
    pub fn operands(&self) -> Option<(u32, u32)> {
        if self.waiting {
            self.link.pending.get()
        } else {
            None
        }
    }

    /// The positions in sorted order, once [`Step::Done`] was returned.
    #[must_use]
    pub fn sorted(&self) -> &[u32] {
        &self.sorted
    }

    /// The bytes the sort has reserved, for the caller to account for.
    #[must_use]
    pub const fn reserved_bytes(&self) -> usize {
        self.length * 2 * size_of::<u32>()
    }

    /// Runs until the next comparison or the end. `answer` is the result of the comparison
    /// that the previous call asked for, and `None` for the first call.
    ///
    /// # Panics
    ///
    /// Panics when a comparison was asked for and `answer` is `None`.
    pub fn advance(&mut self, answer: Option<bool>) -> Step {
        let Some(future) = self.future.as_mut() else {
            return Step::Done;
        };
        if self.waiting {
            self.link.answer.set(Some(answer.expect("an answer")));
        }
        self.link.pending.set(None);
        let mut context = Context::from_waker(Waker::noop());
        match future.as_mut().poll(&mut context) {
            Poll::Pending => {
                self.waiting = true;
                Step::Compare
            }
            Poll::Ready(sorted) => {
                self.waiting = false;
                self.sorted = sorted;
                self.future = None;
                Step::Done
            }
        }
    }
}

async fn run(link: Rc<Link>, mut elements: Vec<u32>, mut working: Vec<u32>) -> Vec<u32> {
    stable_sort(&link, &mut elements, &mut working).await;
    elements
}

#[derive(Clone, Copy)]
struct Run {
    begin: usize,
    end: usize,
}

#[derive(Clone, Copy)]
struct Entry {
    run: Run,
    power: u32,
}

/// `arrayInsertionSort`: binary insertion sort of `span`, whose first `sorted_header + 1`
/// elements are already in order.
async fn insertion_sort(link: &Link, span: &mut [u32], sorted_header: usize) {
    for i in (sorted_header + 1)..span.len() {
        let value = span[i];
        // [left, right)
        let (mut left, mut right) = (0, i);
        while left < right {
            let middle = left + (right - left) / 2;
            if before(link, value, span[middle]).await {
                right = middle;
            } else {
                left = middle + 1;
            }
        }
        span.copy_within(left..i, left + 1);
        span[left] = value;
    }
}

/// `extendAndNormalizeRun`: the end (inclusive) of the ascending or strictly descending run
/// that starts at `begin`, which is reversed when it descends.
async fn extend_and_normalize_run(link: &Link, span: &mut [u32], begin: usize) -> usize {
    let mut end = begin;
    if end + 1 >= span.len() {
        return end;
    }
    // A run that starts descending needs a strict inequality to stay stable.
    if before(link, span[end + 1], span[end]).await {
        end += 1;
        while end + 1 < span.len() {
            if !before(link, span[end + 1], span[end]).await {
                break;
            }
            end += 1;
        }
        span[begin..=end].reverse();
    } else {
        end += 1;
        while end + 1 < span.len() {
            if before(link, span[end + 1], span[end]).await {
                break;
            }
            end += 1;
        }
    }
    end
}

/// The run that starts at `begin` of `arrayStableSort`: found and normalized, extended by
/// insertion sort when it is short, and then extended as far as it stays in order. Returns its
/// end (inclusive).
async fn next_run(link: &Link, span: &mut [u32], begin: usize) -> usize {
    let mut end = extend_and_normalize_run(link, span, begin).await;
    if end - begin < EXTEND_RUN_CUTOFF {
        // If the run is too short, insertion sort a bit.
        let size = FORCE_RUN_LENGTH.min(span.len() - begin);
        insertion_sort(link, &mut span[begin..begin + size], end - begin).await;
        end = begin + size - 1;
    }
    // See if we can extend the run any more.
    while end + 1 < span.len() {
        if before(link, span[end + 1], span[end]).await {
            break;
        }
        end += 1;
    }
    end
}

/// `gallopLeft`: the leftmost position in `base` where `key` can be inserted, before the
/// elements equal to it. Returns `k` in `[0, base.len()]` such that `base[k-1] < key <=
/// base[k]`. `hint` is where the exponential search starts.
async fn gallop_left(link: &Link, key: u32, base: &[u32], hint: usize) -> usize {
    let length = base.len();
    debug_assert!(hint < length);
    let mut last_offset: usize = 0;
    let mut offset: usize = 1;

    // base[hint] < key => gallop right
    if before(link, base[hint], key).await {
        // Gallop right: a[hint] < key, so search in (hint, length).
        let max_offset = length - hint;
        while offset < max_offset {
            if !before(link, base[hint + offset], key).await {
                break;
            }
            last_offset = offset;
            let next_offset = (offset << 1).wrapping_add(1);
            offset = if next_offset > offset {
                next_offset.min(max_offset)
            } else {
                max_offset
            };
        }
        last_offset += hint;
        offset += hint;
    } else {
        // Gallop left: a[hint] >= key, so search in [0, hint).
        let max_offset = hint + 1;
        while offset < max_offset {
            if before(link, base[hint - offset], key).await {
                break;
            }
            last_offset = offset;
            let next_offset = (offset << 1).wrapping_add(1);
            offset = if next_offset > offset {
                next_offset.min(max_offset)
            } else {
                max_offset
            };
        }
        let previous = last_offset;
        // The offsets can reach `hint + 1`: the position before the start wraps, and is
        // brought back by the increment below.
        last_offset = hint.wrapping_sub(offset);
        offset = hint - previous;
    }

    // Now base[last_offset] < key <= base[offset], binary search in (last_offset, offset].
    last_offset = last_offset.wrapping_add(1);
    while last_offset < offset {
        let middle = last_offset + ((offset - last_offset) >> 1);
        if before(link, base[middle], key).await {
            last_offset = middle + 1;
        } else {
            offset = middle;
        }
    }
    offset
}

/// `gallopRight`: the rightmost position in `base` where `key` can be inserted, after the
/// elements equal to it. Returns `k` in `[0, base.len()]` such that `base[k-1] <= key <
/// base[k]`.
async fn gallop_right(link: &Link, key: u32, base: &[u32], hint: usize) -> usize {
    let length = base.len();
    debug_assert!(hint < length);
    let mut last_offset: usize = 0;
    let mut offset: usize = 1;

    // key < base[hint] => gallop left
    if before(link, key, base[hint]).await {
        // Gallop left: key < a[hint], so search in [0, hint).
        let max_offset = hint + 1;
        while offset < max_offset {
            if !before(link, key, base[hint - offset]).await {
                break;
            }
            last_offset = offset;
            let next_offset = (offset << 1).wrapping_add(1);
            offset = if next_offset > offset {
                next_offset.min(max_offset)
            } else {
                max_offset
            };
        }
        // Translate back to positive offsets from base.
        let previous = last_offset;
        last_offset = hint.wrapping_sub(offset);
        offset = hint - previous;
    } else {
        // Gallop right: key >= a[hint], so search in (hint, length).
        let max_offset = length - hint;
        while offset < max_offset {
            if before(link, key, base[hint + offset]).await {
                break;
            }
            last_offset = offset;
            let next_offset = (offset << 1).wrapping_add(1);
            offset = if next_offset > offset {
                next_offset.min(max_offset)
            } else {
                max_offset
            };
        }
        // Translate to absolute offsets.
        last_offset += hint;
        offset += hint;
    }

    // Now base[last_offset] <= key < base[offset], binary search in (last_offset, offset].
    last_offset = last_offset.wrapping_add(1);
    while last_offset < offset {
        let middle = last_offset + ((offset - last_offset) >> 1);
        if before(link, key, base[middle]).await {
            offset = middle;
        } else {
            last_offset = middle + 1;
        }
    }
    offset
}

/// The two runs `index1..end1` and `index2..end2` of `src`, adjacent, merged into `dst`.
struct Runs {
    index1: usize,
    end1: usize,
    index2: usize,
    end2: usize,
}

/// `mergePowersortRuns`: a merge that trims what is already in place, then alternates
/// between a linear merge and galloping while one side keeps winning. `min_gallop` carries
/// over from one merge to the next.
async fn merge_runs(link: &Link, dst: &mut [u32], src: &[u32], runs: Runs, min_gallop: &mut usize) {
    let Runs {
        index1,
        end1,
        index2,
        end2,
    } = runs;
    debug_assert!(end1 <= index2);
    debug_assert!(end2 <= src.len());
    let mut left_length = end1 - index1;
    let mut right_length = end2 - index2;

    // Either run is empty. Just copy entire two consecutive runs into destination.
    if left_length == 0 || right_length == 0 {
        dst[index1..end2].copy_from_slice(&src[index1..end2]);
        return;
    }

    // Pre-merge trim: skip leading elements of left that are already in place. If the right
    // run's first element can be inserted into skip_left position, [index1, skip_left) are
    // lower than any of the right run's elements, so copy them to the lowest area.
    let skip_left = gallop_right(link, src[index2], &src[index1..index1 + left_length], 0).await;
    dst[index1..index1 + skip_left].copy_from_slice(&src[index1..index1 + skip_left]);
    let mut left = index1 + skip_left;
    left_length -= skip_left;
    if left_length == 0 {
        // All of left is <= first element of right; just copy right.
        dst[index2..index2 + right_length].copy_from_slice(&src[index2..index2 + right_length]);
        return;
    }

    // Pre-merge trim: skip trailing elements of right that are already in place. If the left
    // run's last element can be inserted into a position, the elements after it in the right
    // run belong in the highest area.
    let skip_right = right_length
        - gallop_left(
            link,
            src[end1 - 1],
            &src[index2..index2 + right_length],
            right_length - 1,
        )
        .await;
    dst[end2 - skip_right..end2].copy_from_slice(&src[end2 - skip_right..end2]);
    let right_end = end2 - skip_right;
    right_length -= skip_right;
    if right_length == 0 {
        // All of right is >= last element of left; just copy left.
        dst[left..left + left_length].copy_from_slice(&src[left..left + left_length]);
        return;
    }

    // Merge with galloping mode. After the trim, the ranges are [left, left_end) and
    // [right, right_end).
    let left_end = end1;
    let mut right = index2;
    let mut at = left;
    let mut left_wins;
    let mut right_wins;

    'finish: {
        loop {
            // Linear merge until one side wins `min_gallop` times consecutively.
            left_wins = 0;
            right_wins = 0;
            while left_wins < *min_gallop && right_wins < *min_gallop {
                if right < right_end && left < left_end {
                    if before(link, src[right], src[left]).await {
                        dst[at] = src[right];
                        at += 1;
                        right += 1;
                        right_wins += 1;
                        left_wins = 0;
                    } else {
                        dst[at] = src[left];
                        at += 1;
                        left += 1;
                        left_wins += 1;
                        right_wins = 0;
                    }
                } else {
                    // One side of run gets exhausted. Let's just copy the rest.
                    break 'finish;
                }
            }

            // Galloping mode: one side is winning consistently. Increase min_gallop to make it
            // harder to re-enter galloping (penalize leaving).
            *min_gallop += 1;

            loop {
                // Decrease min_gallop while galloping is productive.
                if *min_gallop > 1 {
                    *min_gallop -= 1;
                }

                if left >= left_end || right >= right_end {
                    break 'finish;
                }

                // Gallop in left run for right's current element.
                {
                    let k = gallop_right(link, src[right], &src[left..left_end], 0).await;
                    left_wins = k;
                    if k > 0 {
                        // k elements in the left are lower than right elements. Just copy them.
                        dst[at..at + k].copy_from_slice(&src[left..left + k]);
                        at += k;
                        left += k;
                    }
                    dst[at] = src[right];
                    at += 1;
                    right += 1;

                    if left >= left_end || right >= right_end {
                        break 'finish;
                    }
                }

                // Gallop in right run for left's current element.
                {
                    let k = gallop_left(link, src[left], &src[right..right_end], 0).await;
                    right_wins = k;
                    if k > 0 {
                        // k elements in the right are lower than left elements. Just copy them.
                        dst[at..at + k].copy_from_slice(&src[right..right + k]);
                        at += k;
                        right += k;
                    }
                    dst[at] = src[left];
                    at += 1;
                    left += 1;

                    if left >= left_end || right >= right_end {
                        break 'finish;
                    }
                }

                if left_wins < MIN_GALLOP_THRESHOLD && right_wins < MIN_GALLOP_THRESHOLD {
                    break;
                }
            }

            // Leaving galloping mode; penalize.
            *min_gallop += 1;
        }
    }

    // Copy remaining elements.
    let rest = left_end - left;
    dst[at..at + rest].copy_from_slice(&src[left..left_end]);
    at += rest;
    let rest = right_end - right;
    dst[at..at + rest].copy_from_slice(&src[right..right_end]);
}

/// `arrayStableSort<MergeStrategy::Galloping>` of `src`, with `working` as the merge target.
async fn stable_sort(link: &Link, src: &mut [u32], working: &mut [u32]) {
    let count = src.len();
    if count == 0 {
        return;
    }

    // If the array is small, Powersort probably isn't worth it. Just insertion sort.
    if count < EXTEND_RUN_CUTOFF {
        insertion_sort(link, src, 0).await;
        return;
    }

    // floor(lg(n)) + 1 entries at most.
    let mut stack: Vec<Entry> = Vec::with_capacity(usize::BITS as usize + 1);
    let mut min_gallop = MIN_GALLOP_THRESHOLD;

    let mut run1 = Run { begin: 0, end: 0 };
    run1.end = next_run(link, src, run1.begin).await;

    while run1.end + 1 < count {
        let begin = run1.end + 1;
        let end = next_run(link, src, begin).await;
        let run2 = Run { begin, end };

        let p = power(count, run1.begin, run2.begin, run2.end);
        while let Some(top) = stack.last()
            && top.power > p
        {
            let range = top.run;
            stack.pop();
            debug_assert_eq!(range.end + 1, run1.begin);
            merge_and_copy_back(link, src, working, range, run1, &mut min_gallop).await;
            run1.begin = range.begin;
        }

        stack.push(Entry {
            run: run1,
            power: p,
        });
        run1 = run2;
    }

    while let Some(entry) = stack.pop() {
        let range = entry.run;
        debug_assert_eq!(range.end + 1, run1.begin);
        merge_and_copy_back(link, src, working, range, run1, &mut min_gallop).await;
        run1.begin = range.begin;
    }
}

/// Merges `range` and the run after it into `working`, and copies the result back into `src`.
async fn merge_and_copy_back(
    link: &Link,
    src: &mut [u32],
    working: &mut [u32],
    range: Run,
    after: Run,
    min_gallop: &mut usize,
) {
    merge_runs(
        link,
        working,
        src,
        Runs {
            index1: range.begin,
            end1: range.end + 1,
            index2: after.begin,
            end2: after.end + 1,
        },
        min_gallop,
    )
    .await;
    let (begin, end) = (range.begin, after.end + 1);
    src[begin..end].copy_from_slice(&working[begin..end]);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Drives a sort over `keys` with `less`, and returns the order and the comparisons made.
    fn drive(keys: &[i64], mut less: impl FnMut(i64, i64) -> bool) -> (Vec<u32>, Vec<(u32, u32)>) {
        let mut sort = Sort::new(keys.len()).expect("a sort");
        let mut asked = Vec::new();
        let mut answer = None;
        loop {
            match sort.advance(answer) {
                Step::Done => return (sort.sorted().to_vec(), asked),
                Step::Compare => {
                    let (a, b) = sort.operands().expect("operands");
                    asked.push((a, b));
                    answer = Some(less(keys[a as usize], keys[b as usize]));
                }
            }
        }
    }

    struct Random(u64);

    impl Random {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
    }

    /// Inputs with long runs, interleaved blocks and many equal keys, which are what make a
    /// merge gallop.
    fn patterns(seed: u64) -> Vec<Vec<i64>> {
        let mut random = Random(seed);
        let mut all = Vec::new();
        for size in [0usize, 1, 2, 3, 7, 8, 9, 63, 64, 65, 100, 255, 1000, 3000] {
            all.push((0..size as i64).collect());
            all.push((0..size as i64).rev().collect());
            all.push((0..size).map(|_| (random.next() % 5) as i64).collect());
            all.push((0..size).map(|_| (random.next() % 1000) as i64).collect());
            // Blocks of 40 that interleave: the runs are long and win in turn.
            all.push(
                (0..size as i64)
                    .map(|i| (i % 80 / 40) * 1000 + i / 80)
                    .collect(),
            );
            // Two long ascending runs, one of them offset into the other.
            all.push(
                (0..size as i64)
                    .map(|i| {
                        if i < size as i64 / 2 {
                            i * 2
                        } else {
                            (i - size as i64 / 2) * 2 + 1
                        }
                    })
                    .collect(),
            );
        }
        all
    }

    #[test]
    fn sorts_stably_by_a_consistent_comparator() {
        for keys in patterns(0x9e37_79b9_7f4a_7c15) {
            // Sort by the key divided by three, so that unequal positions tie.
            let (order, _) = drive(&keys, |a, b| a / 3 < b / 3);
            let mut expected: Vec<u32> = (0..keys.len() as u32).collect();
            expected.sort_by_key(|&index| keys[index as usize] / 3);
            assert_eq!(order, expected, "{} elements", keys.len());
        }
    }

    #[test]
    fn a_sorted_input_costs_one_comparison_per_neighbour() {
        let keys: Vec<i64> = (0..500).collect();
        let (order, asked) = drive(&keys, |a, b| a < b);
        assert_eq!(order, (0..500).collect::<Vec<u32>>());
        assert_eq!(asked.len(), 499);
        assert!(asked.iter().all(|&(a, b)| a == b + 1));
    }

    #[test]
    fn a_short_input_is_only_insertion_sorted() {
        // Seven elements: a binary insertion sort, which compares the new element with the
        // middle of what is sorted first.
        let keys = [5, 4, 3, 2, 1, 0, 9];
        let (order, asked) = drive(&keys, |a, b| a < b);
        assert_eq!(order, [5, 4, 3, 2, 1, 0, 6]);
        assert_eq!(asked[0], (1, 0));
        assert_eq!(asked[1], (2, 0));
        assert_eq!(asked[2], (2, 1));
    }

    #[test]
    fn an_inconsistent_comparator_gets_a_permutation_and_does_not_panic() {
        for (seed, keys) in patterns(0x2545_f491_4f6c_dd1d).into_iter().enumerate() {
            let mut random = Random(seed as u64 * 7919 + 1);
            let (order, _) = drive(&keys, |_, _| random.next().is_multiple_of(3));
            let mut seen = order.clone();
            seen.sort_unstable();
            assert_eq!(seen, (0..keys.len() as u32).collect::<Vec<u32>>());
        }
    }

    #[test]
    fn the_same_answers_give_the_same_comparisons() {
        let keys: Vec<i64> = patterns(7).remove(40);
        let first = drive(&keys, |a, b| a < b);
        let second = drive(&keys, |a, b| a < b);
        assert_eq!(first, second);
    }

    #[test]
    fn merging_one_side_that_keeps_winning_gallops() {
        // Two ascending runs of 300. The right run's first 200 elements all go before the
        // left run, and its last 100 after it. Finding the runs takes 599 comparisons, and a
        // merge that did not gallop would take about 200 more.
        let mut keys: Vec<i64> = (1000..1300).collect();
        keys.extend(0..200);
        keys.extend(2000..2100);
        let (order, asked) = drive(&keys, |a, b| a < b);
        let mut expected: Vec<u32> = (0..keys.len() as u32).collect();
        expected.sort_by_key(|&index| keys[index as usize]);
        assert_eq!(order, expected);
        assert!(
            (599..699).contains(&asked.len()),
            "{} comparisons",
            asked.len()
        );
    }

    #[test]
    fn refuses_a_length_it_cannot_hold() {
        assert!(Sort::new(MAX_ELEMENTS + 1).is_none());
        assert_eq!(Sort::new(10).map(|sort| sort.reserved_bytes()), Some(80));
        assert!(Sort::new(0).is_some_and(|sort| sort.is_empty()));
    }
}
