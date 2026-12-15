// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later AND BSD-2-Clause
// Interpreter semantics adapted from WebKit Source/JavaScriptCore/jsc.cpp.
// Original Rust is BSD-3-Clause. See COPYING.LIB for the original license.
/*
 *  Copyright (C) 1999-2000 Harri Porten (porten@kde.org)
 *  Copyright (C) 2004-2025 Apple Inc. All rights reserved.
 *  Copyright (C) 2006 Bjoern Graf (bjoern.graf@gmail.com)
 *
 *  This library is free software; you can redistribute it and/or
 *  modify it under the terms of the GNU Library General Public
 *  License as published by the Free Software Foundation; either
 *  version 2 of the License, or (at your option) any later version.
 *
 *  This library is distributed in the hope that it will be useful,
 *  but WITHOUT ANY WARRANTY; without even the implied warranty of
 *  MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
 *  Library General Public License for more details.
 *
 *  You should have received a copy of the GNU Library General Public License
 *  along with this library; see the file COPYING.LIB.  If not, write to
 *  the Free Software Foundation, Inc., 51 Franklin Street, Fifth Floor,
 *  Boston, MA 02110-1301, USA.
 *
 */

// WebKit Source/JavaScriptCore/runtime/TestRunnerUtils.cpp
/*
 * Copyright (C) 2013-2019 Apple Inc. All rights reserved.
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

use super::{RuntimeValue, Word};

/// Shell intrinsics when executing in the interpreter. Compiled tiers may
/// instead lower these calls as directives (for instance, a forced OSR exit).
#[derive(Clone, Copy)]
pub(super) enum Intrinsic {
    // Rust object storage needs no butterfly transition. Evaluate every
    // argument and leave Wasm GC cells untouched, just like the shell.
    EnsureArrayStorage,
    OsrExit,
    PredictInt32,
    IsFinalTier,
    NumberOfDfgCompiles,
    IsInt32,
    IsPureNan,
    FiatInt52,
    /// `version(...)`: the pinned shell has no version-specific handling.
    Version,
    /// `is32BitPlatform()`: this target is 64-bit.
    Is32BitPlatform,
    /// `platformSupportsSamplingProfiler()`: no OS sampler is exposed.
    PlatformSupportsSamplingProfiler,
    /// `reoptimizationRetryCount(fn)`: no tier reoptimization.
    ReoptimizationRetryCount,
    /// `totalCompileTime()`: no compiler timing is measured.
    TotalCompileTime,
}

impl Intrinsic {
    pub(super) fn named(name: &str) -> Option<Self> {
        Some(match name {
            "ensureArrayStorage" => Self::EnsureArrayStorage,
            "OSRExit" => Self::OsrExit,
            "predictInt32" => Self::PredictInt32,
            "numberOfDFGCompiles" => Self::NumberOfDfgCompiles,
            "isFinalTier" => Self::IsFinalTier,
            "isInt32" => Self::IsInt32,
            "isPureNaN" => Self::IsPureNan,
            "fiatInt52" => Self::FiatInt52,
            "version" => Self::Version,
            "is32BitPlatform" => Self::Is32BitPlatform,
            "platformSupportsSamplingProfiler" => Self::PlatformSupportsSamplingProfiler,
            "reoptimizationRetryCount" => Self::ReoptimizationRetryCount,
            "totalCompileTime" => Self::TotalCompileTime,
            _ => return None,
        })
    }

    pub(super) fn call(self, args: &[RuntimeValue]) -> RuntimeValue {
        let result = match self {
            Self::EnsureArrayStorage | Self::OsrExit | Self::PredictInt32 => Word::UNDEFINED,
            // The interpreter has no DFG code block for any function. A
            // missing argument differs from an explicit undefined value.
            Self::NumberOfDfgCompiles if args.is_empty() => Word::UNDEFINED,
            Self::NumberOfDfgCompiles => Word::from_i32(0),
            Self::IsFinalTier => Word::from_bool(false),
            Self::IsInt32 => Word::from_bool(
                args.iter()
                    .all(|v| v.as_scalar().is_some_and(Word::is_int32)),
            ),
            Self::IsPureNan => Word::from_bool(args.iter().all(|v| {
                v.as_scalar()
                    .and_then(Word::as_number)
                    .is_some_and(|x| x.is_nan() && !crate::values::is_impure_nan(x))
            })),
            Self::FiatInt52 => return args.first().cloned().unwrap_or(Word::UNDEFINED.into()),
            Self::Version => Word::UNDEFINED,
            Self::Is32BitPlatform | Self::PlatformSupportsSamplingProfiler => {
                Word::from_bool(false)
            }
            Self::ReoptimizationRetryCount if args.is_empty() => Word::UNDEFINED,
            Self::ReoptimizationRetryCount | Self::TotalCompileTime => Word::from_i32(0),
        };
        result.into()
    }
}

#[cfg(test)]
mod tests {
    use super::super::compile_with_shell;
    #[test]
    fn embedding_excludes_shell_intrinsics() {
        for name in [
            "gc",
            "fullGC",
            "edenGC",
            "describe",
            "isRope",
            "is8BitString",
            "hasCustomProperties",
            "gcHeapSize",
            "getRandomSeed",
            "setRandomSeed",
            "callerSourceOrigin",
            "jscStack",
            "createHeapBigInt",
            "isHeapBigInt",
            "transferArrayBuffer",
            "$",
            "numberOfDFGCompiles",
            "OSRExit",
            "predictInt32",
            "isFinalTier",
            "isInt32",
            "isPureNaN",
            "fiatInt52",
            "version",
            "is32BitPlatform",
            "platformSupportsSamplingProfiler",
            "reoptimizationRetryCount",
            "totalCompileTime",
        ] {
            let source: Vec<_> = format!("typeof {name} === 'undefined'")
                .encode_utf16()
                .collect();
            let script = compile_with_shell(&source, false).unwrap();
            assert_eq!(script.execute(100).unwrap().as_bool(), Some(true), "{name}");
        }
    }
}
