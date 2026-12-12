// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in
// LICENSE.
//
// This file adapts Array.prototype.flat and its flattening walk from WebKit:
//
//   Source/JavaScriptCore/runtime/ArrayPrototype.cpp
//     arrayProtoFuncFlat
//     flattenIntoArray
//
// at WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
//
// The adapted portions remain under the GNU Lesser General Public License,
// version 2 or later. The BSD 3-Clause license above applies to the original
// jsc-rs work in this file; it does not replace or override the WebKit terms.
//
// ---------------------------------------------------------------------------
// Source/JavaScriptCore/runtime/ArrayPrototype.cpp
// ---------------------------------------------------------------------------
/*
 *  Copyright (C) 1999-2000 Harri Porten (porten@kde.org)
 *  Copyright (C) 2003-2024, 2026 Apple Inc. All rights reserved.
 *  Copyright (C) 2003 Peter Kelly (pmk@post.com)
 *  Copyright (C) 2006 Alexey Proskuryakov (ap@nypop.com)
 *
 *  This library is free software; you can redistribute it and/or
 *  modify it under the terms of the GNU Lesser General Public
 *  License as published by the Free Software Foundation; either
 *  version 2 of the License, or (at your option) any later version.
 *
 *  This library is distributed in the hope that it will be useful,
 *  but WITHOUT ANY WARRANTY; without even the implied warranty of
 *  MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
 *  Lesser General Public License for more details.
 *
 *  You should have received a copy of the GNU Lesser General Public
 *  License along with this library; if not, write to the Free Software
 *  Foundation, Inc., 51 Franklin Street, Fifth Floor, Boston, MA  02110-1301
 *  USA
 *
 */

//! Bounded `Array.prototype.flat` with an explicit traversal stack.
//!
//! Present indexes are read from the receiver and nested arrays in ascending
//! order, so holes are skipped and inherited indexed values participate.
//! Arrays encountered while the remaining depth is positive are descended
//! into; otherwise they are elements of the result. No Rust recursion is used.
//! Unbounded cycles fail like the native stack limit, while deep but finite
//! nesting is bounded by the same depth ceiling.

use super::copying::put_data;
use super::*;
use std::collections::HashSet;

// Bounded because flat builds a dense result and keeps one index frame per
// nested array.
const MAX_FLAT_ELEMENTS: usize = 1 << 20;
const MAX_FLAT_WORK: usize = 2 << 20;
const MAX_FLAT_DEPTH: usize = 1 << 15;

struct Frame {
    array: R,
    id: Value,
    indices: Vec<u32>,
    cursor: usize,
    depth: f64,
}

impl R {
    /// `Array.prototype.flat(depth)` using the default depth of one when the
    /// argument is omitted or undefined.
    pub(crate) fn array_flat(&self, args: &[R]) -> Result<R, Error> {
        let array = self.object()?;
        let depth = match args.first() {
            None => 1.0,
            Some(value) if is_undefined(value) => 1.0,
            Some(value) => {
                let depth = to_integer(value);
                if depth > 0.0 { depth } else { 0.0 }
            }
        };

        let values = flatten(array, depth)?;
        let length = u32::try_from(values.len()).map_err(|_| Error::StringLimit)?;
        let R::Object(result) = array.0.realm.create_dense_array(length)? else {
            unreachable!("array creation yields an object")
        };
        for (index, value) in values.into_iter().enumerate() {
            put_data(&result, index as u32, value)?;
        }
        Ok(R::Object(result))
    }

    /// Append one `flatMap` callback result to the dense result. Array results
    /// are flattened exactly one level; holes are skipped and inherited
    /// indexes are included.
    pub(crate) fn array_flat_map_append(&self, value: &R) -> Result<(), Error> {
        let result = self.object()?;
        let mut length = result.array_length()?;
        if value.is_array() {
            let child = value.object()?;
            let remaining = MAX_FLAT_ELEMENTS.saturating_sub(length as usize);
            let indices = present_indices_bounded(child, remaining)?;
            for index in indices {
                if length as usize >= MAX_FLAT_ELEMENTS {
                    return Err(Error::StringLimit);
                }
                let item = child.array_get(index)?;
                put_data(result, length, item)?;
                length = length.checked_add(1).ok_or(Error::StringLimit)?;
            }
        } else {
            if length as usize >= MAX_FLAT_ELEMENTS {
                return Err(Error::StringLimit);
            }
            put_data(result, length, value.clone())?;
        }
        Ok(())
    }
}

fn flatten(array: &ObjectRef, depth: f64) -> Result<Vec<R>, Error> {
    let mut work = 0usize;
    let mut result = Vec::new();
    let mut active = HashSet::new();
    let root_id = array.0.id;
    let root_indices = present_indices(array, &mut work)?;
    active.insert(root_id);
    let mut stack = vec![Frame {
        array: R::Object(array.clone()),
        id: root_id,
        indices: root_indices,
        cursor: 0,
        depth,
    }];

    while !stack.is_empty() {
        let top = stack.len() - 1;
        if stack[top].cursor >= stack[top].indices.len() {
            let id = stack.pop().expect("frame exists").id;
            active.remove(&id);
            continue;
        }

        let (value, depth) = {
            let frame = &mut stack[top];
            let index = frame.indices[frame.cursor];
            frame.cursor += 1;
            (frame.array.object()?.array_get(index)?, frame.depth)
        };

        if depth > 0.0 && value.is_array() {
            if stack.len() >= MAX_FLAT_DEPTH {
                return Err(Error::StackOverflow);
            }
            let child_depth = if depth.is_infinite() {
                depth
            } else {
                depth - 1.0
            };
            let child_id;
            let child_indices;
            {
                let child = value.object()?;
                child_id = child.0.id;
                // A repeated array on the active path can never finish when the
                // remaining depth is beyond the ceiling.
                if child_depth > MAX_FLAT_DEPTH as f64 && active.contains(&child_id) {
                    return Err(Error::StackOverflow);
                }
                child_indices = present_indices(child, &mut work)?;
            }
            active.insert(child_id);
            stack.push(Frame {
                array: value,
                id: child_id,
                indices: child_indices,
                cursor: 0,
                depth: child_depth,
            });
        } else {
            if result.len() >= MAX_FLAT_ELEMENTS {
                return Err(Error::StringLimit);
            }
            result.push(value);
        }
    }
    Ok(result)
}

fn present_indices(array: &ObjectRef, work: &mut usize) -> Result<Vec<u32>, Error> {
    let remaining = MAX_FLAT_WORK.saturating_sub(*work);
    let indices = present_indices_bounded(array, remaining)?;
    *work += indices.len();
    Ok(indices)
}

/// Present own and inherited indexes below the array length, failing before
/// allocating or returning more than `limit` entries.
fn present_indices_bounded(array: &ObjectRef, limit: usize) -> Result<Vec<u32>, Error> {
    let length = array.array_length()?;
    let own_count = array
        .0
        .realm
        .space
        .array_present_count(array.0.id)
        .map_err(|_| Error::Property)?
        .unwrap_or(0);
    if own_count > limit {
        return Err(Error::StringLimit);
    }
    let indices = if array.has_inherited_indexed_properties()? {
        array
            .array_indices_with_inherited_below(length)?
            .into_iter()
            .collect::<Vec<_>>()
    } else {
        array.array_indices()?
    };
    if indices.len() > limit {
        return Err(Error::StringLimit);
    }
    Ok(indices)
}
