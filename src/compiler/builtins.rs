// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
// Original Rust code is BSD-3-Clause. Builtin argument and result handling
// adapted from WebKit Source/JavaScriptCore/runtime/{StringPrototype,
// JSGlobalObjectFunctions,NumberConstructor}.cpp. See WEBKIT-LICENSES and
// the repository's COPYING.LIB.

//! Direct calls only. Resolve names and literal string keys at compile time
//! and check primitive string receivers at the call site. A different
//! receiver fails with Unsupported until the VM can throw a TypeError.
//! Replacement accepts primitive strings, without callbacks or RegExp.

use super::{Compiler, ExprId, ExprKind, Program, RuntimeValue, Word, parser::Property};
use crate::{interpreter::Error, number, numeric, string_replace, strings};
use std::sync::Arc;

#[derive(Clone, Copy)]
pub(super) struct Builtin {
    pub(super) host: Host,
    pub(super) offset: usize,
}

#[derive(Clone, Copy)]
pub(super) enum Host {
    Print,
    String,
    Number,
    Boolean,
    ParseInt,
    ParseFloat,
    IsNaN,
    IsFinite,
    NumberIsNaN,
    NumberIsFinite,
    NumberIsInteger,
    NumberIsSafeInteger,
    Math(Math),
    StringMethod(StringMethod),
    IsArray,
    ArrayMethod(ArrayMethod),
}

#[derive(Clone, Copy)]
pub(super) enum Math {
    Abs,
    Round,
    Floor,
    Ceil,
    Trunc,
    Sqrt,
    Sign,
    Max,
    Min,
    Imul,
    Pow,
    Clz32,
}

impl Math {
    fn apply_math(self, args: &[RuntimeValue]) -> Word {
        let mut numbers = args.iter().map(RuntimeValue::to_number);
        if matches!(self, Self::Max) {
            return Word::from_number_purified(numbers.fold(f64::NEG_INFINITY, numeric::max));
        }
        if matches!(self, Self::Min) {
            return Word::from_number_purified(numbers.fold(f64::INFINITY, numeric::min));
        }
        let x = numbers.next().unwrap_or(f64::NAN);
        Word::from_number_purified(match self {
            Self::Abs => x.abs(),
            Self::Round => numeric::round(x),
            Self::Floor => x.floor(),
            Self::Ceil => x.ceil(),
            Self::Trunc => x.trunc(),
            Self::Sqrt => x.sqrt(),
            Self::Sign => numeric::sign(x),
            Self::Pow => numeric::pow(x, numbers.next().unwrap_or(f64::NAN)),
            Self::Imul => numeric::to_int32(x)
                .wrapping_mul(numeric::to_int32(numbers.next().unwrap_or(f64::NAN)))
                as f64,
            Self::Clz32 => numeric::to_uint32(x).leading_zeros() as f64,
            Self::Max | Self::Min => unreachable!(),
        })
    }
}

#[derive(Clone, Copy)]
pub(super) enum ArrayMethod {
    Push,
    Pop,
    Shift,
    Unshift,
    Join,
    Reverse,
}

#[derive(Clone, Copy)]
pub(super) enum StringMethod {
    Identity,
    At,
    CharAt,
    CharCodeAt,
    CodePointAt,
    Slice,
    Substr,
    Substring,
    IndexOf,
    LastIndexOf,
    Includes,
    StartsWith,
    EndsWith,
    Trim,
    TrimStart,
    TrimEnd,
    IsWellFormed,
    ToWellFormed,
    Concat,
    Replace,
    ReplaceAll,
}

impl Compiler<'_> {
    pub(super) fn builtin(&self, name: &str) -> Option<Host> {
        Some(match name {
            "print" if self.shell => Host::Print,
            "String" => Host::String,
            "Number" => Host::Number,
            "Boolean" => Host::Boolean,
            "parseInt" => Host::ParseInt,
            "parseFloat" => Host::ParseFloat,
            "isNaN" => Host::IsNaN,
            "isFinite" => Host::IsFinite,
            _ => return None,
        })
    }

    pub(super) fn method(&self, p: &Program, object: ExprId, property: &Property) -> Option<Host> {
        let literal;
        let key = match property {
            Property::Private(_) => return None,
            Property::Named(name) => name.as_str(),
            Property::Computed(id) => {
                let ExprKind::String(units) = &p.expr(*id).kind else {
                    return None;
                };
                literal = String::from_utf16(units).ok()?;
                &literal
            }
        };
        // Only unshadowed globals have statically known constructor methods.
        if let ExprKind::Identifier(name) = &p.expr(object).kind
            && self.binding(name).is_none()
        {
            match name.as_str() {
                "Array" if key == "isArray" => return Some(Host::IsArray),
                "Number" => {
                    return Some(match key {
                        "parseInt" => Host::ParseInt,
                        "parseFloat" => Host::ParseFloat,
                        "isNaN" => Host::NumberIsNaN,
                        "isFinite" => Host::NumberIsFinite,
                        "isInteger" => Host::NumberIsInteger,
                        "isSafeInteger" => Host::NumberIsSafeInteger,
                        _ => return None,
                    });
                }
                "Math" => {
                    return Some(Host::Math(match key {
                        "abs" => Math::Abs,
                        "round" => Math::Round,
                        "floor" => Math::Floor,
                        "ceil" => Math::Ceil,
                        "trunc" => Math::Trunc,
                        "sqrt" => Math::Sqrt,
                        "sign" => Math::Sign,
                        "max" => Math::Max,
                        "min" => Math::Min,
                        "pow" => Math::Pow,
                        "imul" => Math::Imul,
                        "clz32" => Math::Clz32,
                        _ => return None,
                    }));
                }
                _ => {}
            }
        }
        Some(Host::StringMethod(match key {
            "toString" | "valueOf" => StringMethod::Identity,
            "push" => return Some(Host::ArrayMethod(ArrayMethod::Push)),
            "pop" => return Some(Host::ArrayMethod(ArrayMethod::Pop)),
            "shift" => return Some(Host::ArrayMethod(ArrayMethod::Shift)),
            "unshift" => return Some(Host::ArrayMethod(ArrayMethod::Unshift)),
            "join" => return Some(Host::ArrayMethod(ArrayMethod::Join)),
            "reverse" => return Some(Host::ArrayMethod(ArrayMethod::Reverse)),
            "at" => StringMethod::At,
            "charAt" => StringMethod::CharAt,
            "charCodeAt" => StringMethod::CharCodeAt,
            "codePointAt" => StringMethod::CodePointAt,
            "slice" => StringMethod::Slice,
            "substr" => StringMethod::Substr,
            "substring" => StringMethod::Substring,
            "indexOf" => StringMethod::IndexOf,
            "lastIndexOf" => StringMethod::LastIndexOf,
            "includes" => StringMethod::Includes,
            "startsWith" => StringMethod::StartsWith,
            "endsWith" => StringMethod::EndsWith,
            "trim" => StringMethod::Trim,
            "trimStart" | "trimLeft" => StringMethod::TrimStart,
            "trimEnd" | "trimRight" => StringMethod::TrimEnd,
            "isWellFormed" => StringMethod::IsWellFormed,
            "toWellFormed" => StringMethod::ToWellFormed,
            "concat" => StringMethod::Concat,
            "replace" => StringMethod::Replace,
            "replaceAll" => StringMethod::ReplaceAll,
            _ => return None,
        }))
    }
}

fn argument(args: &[RuntimeValue], index: usize) -> &RuntimeValue {
    const UNDEFINED: RuntimeValue = RuntimeValue::Scalar(Word::UNDEFINED);
    args.get(index).unwrap_or(&UNDEFINED)
}

fn text(value: &RuntimeValue) -> Arc<[u16]> {
    let RuntimeValue::String(units) = value.to_js_string() else {
        unreachable!("ToString produces a string")
    };
    units
}

impl Builtin {
    pub(super) fn call(
        self,
        args: &[RuntimeValue],
        print: &mut impl FnMut(&[RuntimeValue]) -> Result<(), Error>,
    ) -> Result<RuntimeValue, Error> {
        // Host methods use slices. Never pass a rope into a conversion
        // that assumes flat string storage. Print has its own bounded sink.
        let mut flat;
        let args = if !matches!(self.host, Host::Print) && args.iter().any(RuntimeValue::is_rope) {
            flat = Vec::with_capacity(args.len());
            let mut remaining = crate::interpreter::HOST_STRING_LIMIT;
            for arg in args {
                if let RuntimeValue::Rope(rope) = arg {
                    let units = rope.flatten(remaining).map_err(|_| Error::StringLimit)?;
                    remaining -= units.len();
                    flat.push(RuntimeValue::String(units.into()));
                } else {
                    flat.push(arg.clone());
                }
            }
            &flat[..]
        } else {
            args
        };
        let first = argument(args, 0);
        // Unlike the globals, Number predicates never coerce the argument.
        let number_value = || first.as_scalar().and_then(Word::as_number);
        let result = match self.host {
            Host::Print => {
                print(args)?;
                Word::UNDEFINED
            }
            Host::String => {
                return Ok(args
                    .first()
                    .map_or_else(|| RuntimeValue::text(""), RuntimeValue::to_js_string));
            }
            Host::Number => {
                Word::from_number_purified(args.first().map_or(0.0, RuntimeValue::to_number))
            }
            Host::Boolean => Word::from_bool(first.truthy()),
            Host::Math(math) => math.apply_math(args),
            Host::ParseInt => {
                let input = text(first);
                let radix = numeric::to_int32(argument(args, 1).to_number());
                Word::from_number_purified(number::parse_int(&input, radix))
            }
            Host::ParseFloat => {
                // Numeric inputs round-trip through ToString except that -0
                // becomes "0". Avoid formatting and parsing them again.
                let n =
                    number_value().map_or_else(|| number::parse_float(&text(first)), |n| n + 0.0);
                Word::from_number_purified(n)
            }
            Host::IsNaN => Word::from_bool(first.to_number().is_nan()),
            Host::IsFinite => Word::from_bool(first.to_number().is_finite()),
            Host::NumberIsNaN => Word::from_bool(number_value().is_some_and(f64::is_nan)),
            Host::NumberIsFinite => Word::from_bool(number_value().is_some_and(f64::is_finite)),
            Host::NumberIsInteger => {
                Word::from_bool(number_value().is_some_and(numeric::is_integer))
            }
            Host::NumberIsSafeInteger => {
                Word::from_bool(number_value().is_some_and(numeric::is_safe_integer))
            }
            Host::IsArray => Word::from_bool(first.is_array()),
            Host::ArrayMethod(method) => {
                if !first.is_array() {
                    return Err(Error::Unsupported {
                        offset: self.offset,
                        opcode: "op_call",
                    });
                }
                return match method {
                    ArrayMethod::Push => first.array_push(&args[1..]),
                    ArrayMethod::Pop => first.array_pop(),
                    ArrayMethod::Shift => first.array_shift(),
                    ArrayMethod::Unshift => first.array_unshift(&args[1..]),
                    ArrayMethod::Join => first.array_join(&args[1..]),
                    ArrayMethod::Reverse => first.array_reverse(),
                };
            }
            Host::StringMethod(method) => {
                let RuntimeValue::String(receiver) = first else {
                    return Err(Error::Unsupported {
                        offset: self.offset,
                        opcode: "op_call",
                    });
                };
                return method.call(receiver, &args[1..]);
            }
        };
        Ok(result.into())
    }
}

// Match the flat string limit on bytecode addition. Check during expansion,
// since substitutions such as $' can produce quadratic output.
const MAX_UNITS: usize = 1 << 24;

impl StringMethod {
    fn call(self, s: &Arc<[u16]>, args: &[RuntimeValue]) -> Result<RuntimeValue, Error> {
        let first = argument(args, 0);
        let index = || first.to_number();
        // Explicit undefined has the same default as omission. NaN can
        // select a different bound and must reach the UTF-16 algorithms.
        let position = || {
            args.get(1)
                .filter(|v| v.as_scalar() != Some(Word::UNDEFINED))
                .map(RuntimeValue::to_number)
        };
        let string = |units: Vec<u16>| RuntimeValue::String(units.into());
        let unit = |u: u16| RuntimeValue::String([u].into());
        let boolean = |b| RuntimeValue::Scalar(Word::from_bool(b));
        let number = |n| RuntimeValue::Scalar(Word::from_number_purified(n));
        let found = |i: Option<usize>| number(i.map_or(-1.0, |n| n as f64));
        Ok(match self {
            Self::Identity => RuntimeValue::String(s.clone()),
            Self::At => strings::at(s, index()).map_or(Word::UNDEFINED.into(), unit),
            Self::CharAt => {
                strings::char_at(s, index()).map_or_else(|| RuntimeValue::text(""), unit)
            }
            Self::CharCodeAt => {
                number(strings::char_code_at(s, index()).map_or(f64::NAN, f64::from))
            }
            Self::CodePointAt => strings::code_point_at(s, index())
                .map_or(Word::UNDEFINED.into(), |n| Word::from_u32(n).into()),
            Self::Slice => string(strings::slice(s, index(), position())),
            Self::Substr => string(strings::substr(s, index(), position())),
            Self::Substring => string(strings::substring(s, index(), position())),
            Self::IndexOf => found(strings::index_of(s, &text(first), position())),
            Self::LastIndexOf => found(strings::last_index_of(s, &text(first), position())),
            Self::Includes => boolean(strings::includes(s, &text(first), position())),
            Self::StartsWith => boolean(strings::starts_with(s, &text(first), position())),
            Self::EndsWith => boolean(strings::ends_with(s, &text(first), position())),
            Self::Trim => string(strings::trim(s)),
            Self::TrimStart => string(strings::trim_start(s)),
            Self::TrimEnd => string(strings::trim_end(s)),
            Self::IsWellFormed => boolean(strings::is_well_formed(s)),
            Self::ToWellFormed => string(strings::to_well_formed(s)),
            Self::Concat => {
                let mut result = Vec::new();
                for units in std::iter::once(s.clone()).chain(args.iter().map(text)) {
                    if units.len() > MAX_UNITS - result.len() {
                        return Err(Error::StringLimit);
                    }
                    result
                        .try_reserve(units.len())
                        .map_err(|_| Error::StringLimit)?;
                    result.extend_from_slice(&units);
                }
                string(result)
            }
            Self::Replace | Self::ReplaceAll => {
                let replace = if matches!(self, Self::Replace) {
                    string_replace::replace_with_limit
                } else {
                    string_replace::replace_all_with_limit
                };
                string(
                    replace(s, &text(first), &text(argument(args, 1)), MAX_UNITS)
                        .map_err(|_| Error::StringLimit)?,
                )
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::compiler::compile_with_shell;

    #[test]
    fn builtin_calls_are_available_without_shell_globals() {
        let source =
            "let s=' 2a '; Number.isInteger(parseInt(s.trim(),16)) && typeof print === 'undefined'";
        let script = compile_with_shell(&source.encode_utf16().collect::<Vec<_>>(), false).unwrap();
        assert_eq!(script.execute(100).unwrap().as_bool(), Some(true));
    }
}

#[cfg(test)]
mod array_tests {
    use crate::{compiler::compile, interpreter};

    fn run(source: &str) -> Vec<String> {
        let script = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
        let mut lines = Vec::new();
        script
            .execute_value_with_output(100_000, |args| {
                lines.push(
                    args.iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(" "),
                );
            })
            .unwrap();
        lines
    }

    #[test]
    fn direct_array_methods_preserve_holes_and_argument_order() {
        let lines = run(r#"
            let a=[1,,3];
            print(Array.isArray(a), Array.isArray({}), Array.isArray(null), Array.isArray("x"));
            print(a.length, a.join("-"), a.join(""));
            print(a.push(4,5), a.length, a.join(","));
            print(a.pop(), a.length, a.join(","));
            print(a.shift(), a.length, a.join(","));
            print(a.unshift(9,8), a.length, a.join(","));
            print(a.reverse()===a, a.length, a.join(","));
            let b=[1,,,4]; b.reverse(); print(b.length, 1 in b, 2 in b, b.join(","));
            let n=0; print([n++,2].push(n++,n++), n);
            let nested=[[1,2],[3]]; print(nested.join("|"));
            "#);
        assert_eq!(
            lines,
            [
                "true false false false",
                "3 1--3 13",
                "5 5 1,,3,4,5",
                "5 4 1,,3,4",
                "1 3 ,3,4",
                "5 5 9,8,,3,4",
                "true 5 4,3,,8,9",
                "4 false false 4,,,1",
                "4 3",
                "1,2|3",
            ]
        );
    }

    #[test]
    fn sparse_structural_methods_do_not_walk_the_missing_prefix() {
        let lines = run(r#"
            let a=[];
            a.length=1000000000;
            a[999999999]=1;
            a.shift();
            print(a.length, a[999999998]);
            a.unshift(7);
            print(a.length, a[0], a[999999999]);
            a.reverse();
            print(a.length, a[0], a[999999999]);
            "#);
        assert_eq!(lines, ["999999999 1", "1000000000 7 1", "1000000000 1 7",]);
    }

    #[test]
    fn join_rejects_arrays_beyond_the_work_limit() {
        let script = compile(
            &"let a=[]; a.length=1048577; a.join();"
                .encode_utf16()
                .collect::<Vec<_>>(),
        )
        .unwrap();
        assert!(matches!(
            script.execute_value(10_000),
            Err(interpreter::Error::StringLimit)
        ));
    }
}
