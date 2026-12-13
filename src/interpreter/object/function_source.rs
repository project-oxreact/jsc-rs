// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
// Original Rust code is BSD-3-Clause. Function source behavior adapted
// from WebKit Source/JavaScriptCore/runtime/FunctionPrototype.cpp.
/*
 *  Copyright (C) 1999-2001 Harri Porten (porten@kde.org)
 *  Copyright (C) 2003-2022 Apple Inc. All rights reserved.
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
 *  Foundation, Inc., 51 Franklin Street, Fifth Floor, Boston, MA  02110-1301  USA
 *
 */
use super::*;

impl Runtime<'_> {
    // The intrinsic checks its receiver without looking up name, prototype,
    // or conversion hooks. In particular a callable proxy must not run traps.
    pub(crate) fn function_to_string(&self, receiver: &R, site: Site<'_>) -> Result<R, Error> {
        if let R::Object(function) = receiver
            && function.is_callable()?
        {
            return function.function_text().ok_or(Error::Unsupported {
                offset: site.offset,
                opcode: "Function.prototype.toString",
            });
        }
        Err(self.throw_type_error("Type error", site))
    }
}

impl ObjectRef {
    pub(crate) fn script_function_text(&self) -> Option<R> {
        let index = self.callback_info()?.index;
        let sources = self.0.realm.function_sources.borrow();
        let source = sources.get(&index)?;
        let units = source.text.get(source.span.clone())?;
        (units.len() <= crate::interpreter::HOST_STRING_LIMIT).then(|| R::String(units.into()))
    }

    /// The native source form of `Symbol`, `Symbol.for` and `Symbol.keyFor`.
    fn symbol_function_text(&self) -> Option<R> {
        let (_, CollectionFunction::Symbol(method)) = self.collection_function()? else {
            return None;
        };
        let name = match method {
            SymbolMethod::Create => "Symbol",
            SymbolMethod::For => "for",
            SymbolMethod::KeyFor => "keyFor",
        };
        Some(R::text(&format!(
            "function {name}() {{\n    [native code]\n}}"
        )))
    }

    /// The text `Function.prototype.toString` and `ToString` give a function.
    pub(crate) fn function_text(&self) -> Option<R> {
        self.script_function_text()
            .or_else(|| self.symbol_function_text())
    }
}
