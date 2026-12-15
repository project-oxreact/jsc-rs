// SPDX-License-Identifier: BSD-3-Clause
//! The `wasm:js-string` builtins and imported string constants of the JS
//! string builtins proposal, and the compile options that ask for them.
//! Behaviour follows `WebAssemblyBuiltin.cpp` and
//! `WebAssemblyCompileOptions.cpp` of WebKit revision
//! 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
//!
//! A builtin is a host function the engine provides in place of the import
//! object, which is not read for it.

use super::*;
use crate::wasm_exec::gc;
use crate::wasm_module::types::{Composite, Storage};
use crate::wasm_module::{GcHeap, ValType};

/// The most code units of a module or builtin set name that are read.
const MAX_NAME_UNITS: usize = 4096;

/// The only builtin set.
const STRING_SET: &str = "wasm:js-string";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum StringBuiltin {
    Cast,
    Test,
    FromCharCodeArray,
    IntoCharCodeArray,
    FromCharCode,
    FromCodePoint,
    CharCodeAt,
    CodePointAt,
    Length,
    Concat,
    Substring,
    Equals,
    Compare,
}

/// What a parameter or result of a builtin's import must be.
#[derive(Clone, Copy)]
enum Expect {
    I32,
    /// Any `externref`.
    Extern,
    /// A non-null `externref`.
    RefExtern,
    /// `(ref null (array (mut i16)))`.
    Units,
}

impl StringBuiltin {
    pub(super) const ALL: [Self; 13] = [
        Self::Cast,
        Self::Test,
        Self::FromCharCodeArray,
        Self::IntoCharCodeArray,
        Self::FromCharCode,
        Self::FromCodePoint,
        Self::CharCodeAt,
        Self::CodePointAt,
        Self::Length,
        Self::Concat,
        Self::Substring,
        Self::Equals,
        Self::Compare,
    ];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Cast => "cast",
            Self::Test => "test",
            Self::FromCharCodeArray => "fromCharCodeArray",
            Self::IntoCharCodeArray => "intoCharCodeArray",
            Self::FromCharCode => "fromCharCode",
            Self::FromCodePoint => "fromCodePoint",
            Self::CharCodeAt => "charCodeAt",
            Self::CodePointAt => "codePointAt",
            Self::Length => "length",
            Self::Concat => "concat",
            Self::Substring => "substring",
            Self::Equals => "equals",
            Self::Compare => "compare",
        }
    }

    fn signature(self) -> (&'static [Expect], Expect) {
        use Expect::{Extern, I32, RefExtern, Units};
        match self {
            Self::Cast => (&[Extern], RefExtern),
            Self::Test | Self::Length => (&[Extern], I32),
            Self::FromCharCodeArray => (&[Units, I32, I32], RefExtern),
            Self::IntoCharCodeArray => (&[Extern, Units, I32], I32),
            Self::FromCharCode | Self::FromCodePoint => (&[I32], RefExtern),
            Self::CharCodeAt | Self::CodePointAt => (&[Extern, I32], I32),
            Self::Concat => (&[Extern, Extern], RefExtern),
            Self::Substring => (&[Extern, I32, I32], RefExtern),
            Self::Equals | Self::Compare => (&[Extern, Extern], I32),
        }
    }

    pub(super) fn params(self) -> u32 {
        self.signature().0.len() as u32
    }
}

/// What a compile call asked the engine to provide.
#[derive(Clone, Default)]
pub(super) struct CompileOptions {
    /// The module name whose imports are string constants.
    strings: Option<String>,
    /// The builtin sets, by qualified name.
    sets: Vec<String>,
}

impl CompileOptions {
    /// What a module that is imported is compiled with: the engine's
    /// `esmIntegrationDefaults`.
    pub(super) fn esm() -> Self {
        Self {
            strings: Some("wasm:js/string-constants".to_owned()),
            sets: vec![STRING_SET.to_owned()],
        }
    }

    /// The import the engine provides for `module` and `name`, if any.
    pub(super) fn provides(&self, module: &str, name: &str) -> Option<Provided> {
        if self.strings.as_deref() == Some(module) {
            return Some(Provided::Constant);
        }
        if module != STRING_SET || !self.sets.iter().any(|set| set == module) {
            return None;
        }
        StringBuiltin::ALL
            .into_iter()
            .find(|builtin| builtin.name() == name)
            .map(Provided::Builtin)
    }

    /// The engine's message for imports that do not suit the options.
    pub(super) fn check(&self, module: &wasm_module::Module<'_>) -> Option<String> {
        let mut seen: Vec<&str> = Vec::new();
        for set in &self.sets {
            if seen.contains(&set.as_str()) {
                return Some("the list of builtin set names contains duplicates".to_string());
            }
            seen.push(set);
        }
        let mut globals = 0;
        for import in &module.imports {
            let global = globals;
            globals += usize::from(matches!(import.desc, ImportDesc::Global(_)));
            let name = format!("{}:{}", import.module, import.name);
            match self.provides(import.module, import.name) {
                Some(Provided::Constant) => {
                    if !matches!(import.desc, ImportDesc::Global(_)) {
                        return Some(format!("imported string constant {name} is not a global"));
                    }
                    let fits = module.globals.get(global).is_some_and(|g| {
                        !g.ty.mutable
                            && matches!(
                                g.ty.precise,
                                ValType::ExternRef | ValType::NonNullExternRef
                            )
                    });
                    if !fits {
                        return Some(format!(
                            "imported string constant {name} is not an immutable external reference"
                        ));
                    }
                }
                Some(Provided::Builtin(builtin)) => {
                    let fits = matches!(import.desc, ImportDesc::Func(index)
                        if signature_fits(module, index, builtin));
                    if !fits {
                        return Some(format!("builtin import {name} has an unexpected signature"));
                    }
                }
                None => {}
            }
        }
        None
    }
}

/// An import the engine provides itself.
#[derive(Clone, Copy)]
pub(super) enum Provided {
    /// A string constant: the import's name.
    Constant,
    Builtin(StringBuiltin),
}

fn signature_fits(module: &wasm_module::Module<'_>, index: u32, builtin: StringBuiltin) -> bool {
    let Some(signature) = module.type_signatures.get(index as usize) else {
        return false;
    };
    let fits = |expected: Expect, actual: ValType| match expected {
        Expect::I32 => actual == ValType::I32,
        Expect::Extern => matches!(actual, ValType::ExternRef | ValType::NonNullExternRef),
        Expect::RefExtern => actual == ValType::NonNullExternRef,
        Expect::Units => match actual {
            ValType::Gc(true, GcHeap::ArrayType(index)) => {
                module.type_defs.get(index as usize).is_some_and(|ty| {
                    matches!(ty.composite, Composite::Array(field)
                        if field.mutable && field.storage == Storage::I16)
                })
            }
            _ => false,
        },
    };
    let (params, result) = builtin.signature();
    signature.params.len() == params.len()
        && signature.results.len() == 1
        && fits(result, signature.results[0])
        && params
            .iter()
            .zip(&signature.params)
            .all(|(&expected, &actual)| fits(expected, actual))
}

impl Runtime<'_> {
    /// The options of a compile call, read in the engine's order.
    pub(super) fn wasm_options_read(
        &self,
        options: Option<&ObjectRef>,
        site: Site<'_>,
    ) -> Result<CompileOptions, Error> {
        let mut read = CompileOptions::default();
        // Switched off, the engine does not look at the options.
        let Some(object) = options.filter(|_| Feature::JsStringBuiltins.enabled()) else {
            return Ok(read);
        };
        let strings = self.wasm_field(object, "importedStringConstants")?;
        match &strings {
            R::String(_) | R::Rope(_) => {
                let units = self.wasm_text_units(&strings, MAX_NAME_UNITS, site)?;
                read.strings = Some(String::from_utf16_lossy(&units));
            }
            value if value.as_scalar().is_some_and(Word::is_undefined) => {}
            _ => {
                return Err(self.throw_type_error(
                    "importedStringConstants option value must be a string",
                    site,
                ));
            }
        }
        let builtins = self.wasm_field(object, "builtins")?;
        if matches!(builtins, R::Object(_)) {
            let list = self.wasm_listed("builtin list", &builtins)?;
            let list = list.object()?;
            let length = list.get(&units("length"))?;
            let length = typed_number(&length)? as usize;
            for index in 0..length {
                let entry = list.get(&units(&index.to_string()))?;
                if !matches!(entry, R::String(_) | R::Rope(_)) {
                    return Err(
                        self.throw_type_error("builtins list option values must be strings", site)
                    );
                }
                let entry = self.wasm_text_units(&entry, MAX_NAME_UNITS, site)?;
                read.sets
                    .push(format!("wasm:{}", String::from_utf16_lossy(&entry)));
            }
        }
        Ok(read)
    }

    /// The value of an import the engine provides.
    pub(super) fn wasm_provided(&self, provided: Provided, name: &str) -> Result<R, Error> {
        Ok(match provided {
            Provided::Constant => R::text(name),
            Provided::Builtin(builtin) => {
                let roots = self.realm().prototypes()?;
                let functions = roots.wasm.ok_or(Error::Heap)?.strings;
                let at = StringBuiltin::ALL.iter().position(|&b| b == builtin);
                let value = at.and_then(|at| functions.get(at)).ok_or(Error::Heap)?;
                self.realm().load(*value)?
            }
        })
    }

    /// The array of code units `value` refers to.
    fn wasm_units(&self, value: &R) -> Option<Rc<gc::Object>> {
        let R::Object(object) = value else {
            return None;
        };
        match object.wasm_slot() {
            Some(Slot::Gc(array))
                if array.layout.array && array.layout.storage.first() == Some(&Storage::I16) =>
            {
                Some(array)
            }
            _ => None,
        }
    }

    /// A call of a `wasm:js-string` builtin. Its failures are traps.
    pub(super) fn wasm_string_builtin(
        &self,
        builtin: StringBuiltin,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        use StringBuiltin as B;
        let illegal = || self.wasm_trap_message("Illegal argument", site);
        let arg = |index: usize| args.get(index).unwrap_or(&UNDEFINED);
        let string = |index: usize| match arg(index) {
            value @ (R::String(_) | R::Rope(_)) => Ok(value),
            _ => Err(illegal()),
        };
        let units = |index: usize| -> Result<_, Error> {
            self.wasm_text_units(string(index)?, MAX_BUFFER_BYTES / 2, site)
        };
        let int = |index: usize| -> Result<i32, Error> {
            Ok(crate::numeric::to_int32(typed_number(arg(index))?))
        };
        let number = |value: i32| -> R { Word::from_i32(value).into() };
        let text = |units: Vec<u16>| R::String(units.into());
        let is_null = |index: usize| arg(index).as_scalar().is_some_and(Word::is_null);
        let is_string = |index: usize| matches!(arg(index), R::String(_) | R::Rope(_));
        Ok(match builtin {
            B::Cast => string(0)?.clone(),
            B::Test => number(i32::from(is_string(0))),
            B::Length => {
                let length = string(0)?.string_len().ok_or(Error::Heap)?;
                number(i32::try_from(length).map_err(|_| Error::StringLimit)?)
            }
            B::Concat => {
                let left = string(0)?;
                left.concat(string(1)?)?
            }
            B::Substring => {
                let units = units(0)?;
                let clamp = |v: i32| usize::try_from(v).unwrap_or(0).min(units.len());
                let end = clamp(int(2)?);
                let start = clamp(int(1)?).min(end);
                self.wasm_charge((end - start) as u64 / 8, site)?;
                text(units[start..end].to_vec())
            }
            B::CharCodeAt | B::CodePointAt => {
                let units = units(0)?;
                let index = usize::try_from(int(1)?).map_err(|_| illegal())?;
                let first = *units.get(index).ok_or_else(illegal)?;
                let point = match (builtin, units.get(index + 1)) {
                    (B::CodePointAt, Some(&second))
                        if (0xd800..0xdc00).contains(&first)
                            && (0xdc00..0xe000).contains(&second) =>
                    {
                        0x10000 + (u32::from(first - 0xd800) << 10) + u32::from(second - 0xdc00)
                    }
                    _ => u32::from(first),
                };
                number(point as i32)
            }
            B::FromCharCode => text(vec![int(0)? as u16]),
            B::FromCodePoint => {
                let point = int(0)? as u32;
                match point {
                    0..=0xffff => text(vec![point as u16]),
                    0x10000..=0x10ffff => {
                        let rest = point - 0x10000;
                        text(vec![
                            0xd800 + (rest >> 10) as u16,
                            0xdc00 + (rest & 0x3ff) as u16,
                        ])
                    }
                    _ => return Err(illegal()),
                }
            }
            B::Equals => {
                let both = (is_string(0) || is_null(0)) && (is_string(1) || is_null(1));
                if !both {
                    return Err(illegal());
                }
                number(i32::from(match (is_null(0), is_null(1)) {
                    (false, false) => *units(0)? == *units(1)?,
                    (left, right) => left && right,
                }))
            }
            B::Compare => {
                let (left, right) = (units(0)?, units(1)?);
                let points = |units: &[u16]| {
                    char::decode_utf16(units.iter().copied())
                        .map(|c| c.map_or_else(|e| u32::from(e.unpaired_surrogate()), u32::from))
                        .collect::<Vec<_>>()
                };
                number(points(&left).cmp(&points(&right)) as i32)
            }
            B::FromCharCodeArray => {
                let array = self.wasm_units(arg(0)).ok_or_else(illegal)?;
                let start = usize::try_from(int(1)?).map_err(|_| illegal())?;
                let end = usize::try_from(int(2)?).map_err(|_| illegal())?;
                let slots = array.slots.borrow();
                let part = slots.get(start..end).ok_or_else(illegal)?;
                self.wasm_charge(part.len() as u64 / 8, site)?;
                text(part.iter().map(|&slot| slot as u16).collect())
            }
            B::IntoCharCodeArray => {
                let array = self.wasm_units(arg(1)).ok_or_else(illegal)?;
                let units = units(0)?;
                let start = usize::try_from(int(2)?).map_err(|_| illegal())?;
                let mut slots = array.slots.borrow_mut();
                let part = slots
                    .get_mut(start..)
                    .and_then(|rest| rest.get_mut(..units.len()))
                    .ok_or_else(illegal)?;
                for (slot, &unit) in part.iter_mut().zip(units.iter()) {
                    *slot = u64::from(unit);
                }
                number(i32::try_from(units.len()).map_err(|_| Error::StringLimit)?)
            }
        })
    }
}
