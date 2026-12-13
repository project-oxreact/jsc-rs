// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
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

use super::{RuntimeValue, Word};

/// Shell intrinsics when executing in the interpreter. Compiled tiers may
/// instead lower these calls as directives (for instance, a forced OSR exit).
#[derive(Clone, Copy)]
pub(super) enum Intrinsic {
    OsrExit,
    PredictInt32,
    IsFinalTier,
    IsInt32,
    IsPureNan,
    FiatInt52,
}

impl Intrinsic {
    pub(super) fn named(name: &str) -> Option<Self> {
        Some(match name {
            "OSRExit" => Self::OsrExit,
            "predictInt32" => Self::PredictInt32,
            "isFinalTier" => Self::IsFinalTier,
            "isInt32" => Self::IsInt32,
            "isPureNaN" => Self::IsPureNan,
            "fiatInt52" => Self::FiatInt52,
            _ => return None,
        })
    }

    pub(super) fn call(self, args: &[RuntimeValue]) -> RuntimeValue {
        let result = match self {
            Self::OsrExit | Self::PredictInt32 => Word::UNDEFINED,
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
            "OSRExit",
            "predictInt32",
            "isFinalTier",
            "isInt32",
            "isPureNaN",
            "fiatInt52",
        ] {
            let source: Vec<_> = format!("typeof {name} === 'undefined'")
                .encode_utf16()
                .collect();
            let script = compile_with_shell(&source, false).unwrap();
            assert_eq!(script.execute(100).unwrap().as_bool(), Some(true), "{name}");
        }
    }
}
