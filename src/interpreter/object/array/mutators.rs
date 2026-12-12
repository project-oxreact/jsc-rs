// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in
// LICENSE.
//
// This file adapts the Array.prototype.fill and Array.prototype.copyWithin
// algorithms from WebKit:
//
//   Source/JavaScriptCore/runtime/ArrayPrototype.cpp
//     arrayProtoFuncFill
//     arrayProtoFuncCopyWithin
//
// at WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
//
// The adapted portions remain under the GNU Lesser General Public License,
// version 2 or later, as stated in the notice below. The BSD 3-Clause license
// above applies to the original jsc-rs work in this file; it does not replace
// or override the WebKit license terms.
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

//! Bulk array mutations with a bounded amount of work.

use super::*;

// Bound the number of element writes/deletes performed by one call. Sparse
// ranges that select only a small slice stay cheap; huge selections fail
// before any mutation.
const MAX_MUTATION_WRITES: u64 = 1 << 20;

impl R {
    /// `Array.prototype.fill`: writes `value` over the selected range.
    ///
    /// Holes become present elements. Bounds use the same relative-index rules
    /// as the other array methods (`NaN` is zero, infinities clamp, negatives
    /// count from the end). Writes use `[[Set]]`, so accessors run and frozen or
    /// read-only elements throw after any earlier writes.
    pub(crate) fn array_fill(&self, args: &[R]) -> Result<R, Error> {
        let array = self.object()?;
        let length = array.array_length()?;
        let value = argument(args, 0);
        let start = clamped_start(args.get(1), length);
        let end = clamped_end(args.get(2), length);
        if start >= end {
            return Ok(R::Object(array.clone()));
        }
        let count = u64::from(end - start);
        if count > MAX_MUTATION_WRITES {
            return Err(Error::StringLimit);
        }
        for index in start..end {
            array.array_put(index, value.clone())?;
        }
        Ok(R::Object(array.clone()))
    }

    /// `Array.prototype.copyWithin`: copies the selected source range over the
    /// destination range.
    ///
    /// Present source elements are read and written; holes delete the
    /// destination element. Overlap is copied backwards when the destination
    /// starts inside the source, preserving the spec's observable ordering.
    pub(crate) fn array_copy_within(&self, args: &[R]) -> Result<R, Error> {
        let array = self.object()?;
        let length = array.array_length()?;
        let target = clamped_start(args.first(), length);
        let start = clamped_start(args.get(1), length);
        let end = clamped_end(args.get(2), length);
        if end <= start {
            return Ok(R::Object(array.clone()));
        }
        let count = (length - target.max(start)).min(end - start);
        if count == 0 {
            return Ok(R::Object(array.clone()));
        }
        if u64::from(count) > MAX_MUTATION_WRITES {
            return Err(Error::StringLimit);
        }

        let copy_one = |offset: u32| -> Result<(), Error> {
            let source = start + offset;
            let destination = target + offset;
            if array.has(index_key(source))? {
                let value = array.array_get(source)?;
                array.array_put(destination, value)
            } else {
                array.array_delete(destination)
            }
        };

        if start < target && target < start + count {
            for offset in (0..count).rev() {
                copy_one(offset)?;
            }
        } else {
            for offset in 0..count {
                copy_one(offset)?;
            }
        }
        Ok(R::Object(array.clone()))
    }
}
