// SPDX-License-Identifier: BSD-3-Clause
//! The shell-only `describe(value)` diagnostic. It reports the engine's own
//! value representation without running the value's conversion hooks or
//! exposing host addresses.

use super::typed::Slot;
use super::*;

// The native shell truncates after five million units. This engine's host
// string bound is lower, so use the same truncation shape at that bound.
const TRUNCATE_AT: usize = crate::interpreter::HOST_STRING_LIMIT;
const TRUNCATE_TO: usize = 1_000;

fn push_ascii(out: &mut Vec<u16>, text: &str) {
    out.extend(text.encode_utf16());
}

fn push_number(out: &mut Vec<u16>, word: Word) {
    if word.is_int32() {
        push_ascii(out, &format!("Int32: {}", word.as_i32().unwrap_or(0)));
        return;
    }
    let Some(number) = word.as_double() else {
        push_ascii(out, "INVALID");
        return;
    };
    push_ascii(out, &format!("Double: {}, ", number.to_bits() as i64));
    if number.is_nan() {
        push_ascii(out, "nan");
    } else if number == f64::INFINITY {
        push_ascii(out, "inf");
    } else if number == f64::NEG_INFINITY {
        push_ascii(out, "-inf");
    } else {
        push_ascii(out, &format!("{number:.6}"));
    }
}

impl Runtime<'_> {
    fn describe_string(&self, out: &mut Vec<u16>, value: &R, site: Site<'_>) -> Result<(), Error> {
        let length = value.string_len().unwrap_or(0);
        let truncated = length > TRUNCATE_AT;
        let content = if truncated {
            let mut prefix = Vec::with_capacity(TRUNCATE_TO);
            for index in 0..TRUNCATE_TO {
                prefix.push(value.code_unit_at(index).unwrap_or(0));
            }
            prefix
        } else {
            value
                .try_string_units(length)
                .map_err(|_| self.throw_range_error("Out of memory.", site))?
                .into_owned()
        };
        let is_eight_bit = content.iter().all(|&unit| unit <= u16::from(u8::MAX));
        push_ascii(out, "String");
        if value.is_rope() {
            push_ascii(out, " (rope)");
        }
        push_ascii(
            out,
            &format!(",8Bit:({}),length:({length}): ", u8::from(is_eight_bit)),
        );
        out.extend_from_slice(&content);
        if truncated {
            push_ascii(
                out,
                &format!(
                    "...[{} characters not shown]",
                    length.saturating_sub(TRUNCATE_TO)
                ),
            );
        }
        Ok(())
    }

    fn describe_object_class(&self, object: &ObjectRef) -> Result<String, Error> {
        if let Some(slot) = object.typed_slot() {
            return Ok(match slot {
                Slot::View(view) => format!("{}Array", view.element_type().name()),
                Slot::Buffer { .. } => "ArrayBuffer".into(),
                Slot::DataView(_) => "DataView".into(),
                Slot::Sort { .. } => "Sort".into(),
            });
        }
        if object.is_proxy() {
            return Ok("Proxy".into());
        }
        if object.is_array()? {
            return Ok("Array".into());
        }
        if object.is_arguments() {
            return Ok("Arguments".into());
        }
        if object.date_value().is_some() {
            return Ok("Date".into());
        }
        if object.is_regexp() {
            return Ok("RegExp".into());
        }
        if object.is_error() {
            return Ok("Error".into());
        }
        if object.is_promise() {
            return Ok("Promise".into());
        }
        if let Ok(Some(kind)) = self.realm.space.weak_collection_kind(object.identity()) {
            return Ok(match kind {
                crate::objects::CollectionKind::Map => "WeakMap".into(),
                crate::objects::CollectionKind::Set => "WeakSet".into(),
            });
        }
        if let Some(kind) = object.collection_kind() {
            return Ok(match kind {
                crate::objects::CollectionKind::Map => "Map".into(),
                crate::objects::CollectionKind::Set => "Set".into(),
            });
        }
        if let Some((kind, _)) = object.boxed_value() {
            return Ok(match kind {
                super::primitive_objects::Primitive::Number => "Number".into(),
                super::primitive_objects::Primitive::Boolean => "Boolean".into(),
                super::primitive_objects::Primitive::String => "String".into(),
                super::primitive_objects::Primitive::BigInt => "BigInt".into(),
            });
        }
        if object.is_symbol_wrapper() {
            return Ok("Symbol".into());
        }
        if object.is_callback() || object.is_callable().unwrap_or(false) {
            if object.generator_method().is_some() {
                return Ok("GeneratorFunction".into());
            }
            return Ok("Function".into());
        }
        Ok("Object".into())
    }

    fn describe_object(
        &self,
        out: &mut Vec<u16>,
        object: &ObjectRef,
        site: Site<'_>,
    ) -> Result<(), Error> {
        let class = self.describe_object_class(object)?;
        push_ascii(out, "Object: ");
        push_ascii(out, &class);
        if class == "Array" {
            push_ascii(out, &format!(", length: {}", object.array_length()?));
        } else if let Some(slot) = object.typed_slot() {
            match slot {
                Slot::View(view) => push_ascii(out, &format!(", length: {}", view.length())),
                Slot::Buffer { buffer, .. } => {
                    push_ascii(out, &format!(", byteLength: {}", buffer.byte_length()));
                }
                Slot::DataView(_) | Slot::Sort { .. } => {}
            }
        }
        if matches!(class.as_str(), "Object" | "Error") {
            let keys = object.own_keys()?;
            let mut names = Vec::new();
            for key in keys {
                let Some(units) = key.as_string() else {
                    continue;
                };
                if names.is_empty() {
                    push_ascii(out, " {");
                } else {
                    push_ascii(out, ",");
                }
                let take = units.len().min(32);
                out.extend_from_slice(&units[..take]);
                if take < units.len() {
                    push_ascii(out, "...");
                }
                names.push(());
                if names.len() >= 8 {
                    break;
                }
            }
            if !names.is_empty() {
                push_ascii(out, "}");
            }
        }
        let _ = site;
        Ok(())
    }

    /// `isRope(value)`: whether a string is backed by a rope.
    pub(crate) fn is_rope(&self, value: Option<&R>) -> bool {
        matches!(value, Some(R::Rope(_)))
    }

    /// `is8BitString(value)`: whether a string's code units fit in one byte.
    pub(crate) fn is_8bit_string(&self, value: Option<&R>) -> bool {
        let Some(value) = value else {
            return false;
        };
        let Some(length) = value.string_len() else {
            return false;
        };
        if length > crate::interpreter::HOST_STRING_LIMIT {
            return false;
        }
        value
            .try_string_units(length)
            .is_ok_and(|units| units.iter().all(|&unit| unit <= u16::from(u8::MAX)))
    }

    /// `hasCustomProperties(value)`: whether an object has script-visible
    /// properties beyond its class's built-in indexed or named storage.
    /// Engine-private symbol slots are not observable and do not count.
    /// Built-in namespace objects compare against the members installed with
    /// them. The pinned shell tracks structure transitions instead, so other
    /// built-in prototypes without a baseline may still differ.
    pub(crate) fn has_custom_properties(&self, value: Option<&R>) -> Result<bool, Error> {
        let Some(R::Object(object)) = value else {
            return Ok(false);
        };
        // A proxy's structure is not a property transition, and an internal
        // probe must not run its traps.
        if object.is_proxy() {
            return Ok(false);
        }
        // Namespace objects install their members as class storage, not as
        // script transitions. Compare against that baseline; the global object
        // has no baseline and never reports custom properties.
        if let Some(baseline) = self.realm.globals.namespace_keys(object.identity()) {
            let Some(baseline) = baseline else {
                return Ok(false);
            };
            let keys = self.realm.script_keys(object.own_keys()?);
            return Ok(keys.iter().any(|key| !baseline.contains(key)));
        }
        if self
            .realm
            .space
            .is_module_namespace(object.identity())
            .map_err(|_| Error::Heap)?
        {
            return Ok(false);
        }
        let class = self.describe_object_class(object)?;
        let keys = self.realm.script_keys(object.own_keys()?);
        let indexed = object.is_array()?
            || object.is_arguments()
            || object.is_string_wrapper()
            || object.is_typed_view();
        // The arguments object starts with Symbol.iterator as one of its
        // built-in own properties. Changing its value is not a transition.
        let arguments_iterator = if object.is_arguments() {
            self.realm
                .well_known_key(crate::interpreter::WellKnown::Iterator)
                .ok()
        } else {
            None
        };
        let standard = |key: &PropertyKey| {
            if indexed && key.array_index().is_some() {
                return true;
            }
            if key.as_symbol().is_some() {
                return arguments_iterator.as_ref() == Some(key);
            }
            let Some(name) = key.as_string() else {
                return false;
            };
            match class.as_str() {
                "Array" | "String" => name == "length".encode_utf16().collect::<Vec<_>>(),
                "Arguments" => {
                    name == "length".encode_utf16().collect::<Vec<_>>()
                        || name == "callee".encode_utf16().collect::<Vec<_>>()
                }
                "Function" => matches!(
                    String::from_utf16_lossy(name).as_str(),
                    "length" | "name" | "prototype" | "arguments" | "caller"
                ),
                "RegExp" => name == "lastIndex".encode_utf16().collect::<Vec<_>>(),
                _ => false,
            }
        };
        Ok(keys.iter().any(|key| !standard(key)))
    }

    /// `optimizeNextInvocation(value)`: request the live Baseline session to
    /// compile this function before its next entry.
    pub(crate) fn optimize_next_invocation(&self, value: Option<&R>) -> Result<R, Error> {
        #[cfg(feature = "baseline-jit")]
        {
            let Some(index) = self.tier_function_index(value)? else {
                return Ok(Word::UNDEFINED.into());
            };
            if let Err(error) = self.realm.request_tier(Some(index)) {
                self.realm.tier_diagnostic(format!(
                    "optimizeNextInvocation({index}): {}",
                    error.message()
                ));
            }
        }
        #[cfg(not(feature = "baseline-jit"))]
        let _ = value;
        Ok(Word::UNDEFINED.into())
    }

    /// `noOSRExitFuzzing(value)`: the Baseline tier has no OSR exit fuzzing.
    pub(crate) fn no_osr_exit_fuzzing(&self, value: Option<&R>) -> Result<R, Error> {
        #[cfg(feature = "baseline-jit")]
        {
            if let Some(index) = self.tier_function_index(value)? {
                self.realm.tier_diagnostic(format!(
                    "noOSRExitFuzzing({index}): no OSR exit fuzzing in this Baseline tier"
                ));
            }
        }
        #[cfg(not(feature = "baseline-jit"))]
        let _ = value;
        Ok(Word::UNDEFINED.into())
    }

    #[cfg(feature = "baseline-jit")]
    fn tier_function_index(&self, value: Option<&R>) -> Result<Option<usize>, Error> {
        let Some(R::Object(object)) = value else {
            self.realm
                .tier_diagnostic("tiering request expects a script function");
            return Ok(None);
        };
        if object.is_bound() {
            self.realm.tier_diagnostic(
                "tiering request does not unwrap bound functions; pass the target function",
            );
            return Ok(None);
        }
        let Some(info) = object.callback_info() else {
            self.realm
                .tier_diagnostic("tiering request expects a script function");
            return Ok(None);
        };
        if info.global != self.realm.current_global() {
            self.realm
                .tier_diagnostic("tiering request function belongs to another realm");
            return Ok(None);
        }
        Ok(Some(info.index))
    }

    /// `gcHeapSize()`: live bytes from the most recent collection.
    pub(crate) fn heap_size(&self) -> Result<usize, Error> {
        self.realm
            .space
            .vm()
            .reported_heap_size()
            .map_err(|_| Error::Heap)
    }

    /// `getRandomSeed()`.
    pub(crate) fn get_random_seed(&self) -> u32 {
        self.random_seed()
    }

    /// `setRandomSeed(seed)`.
    pub(crate) fn set_random_seed_from_args(&self, args: &[R]) -> Result<R, Error> {
        let undefined: R = Word::UNDEFINED.into();
        let value = args.first().unwrap_or(&undefined);
        let number = value.try_to_number()?;
        self.set_random_seed(crate::numeric::to_uint32(number));
        Ok(Word::UNDEFINED.into())
    }

    /// `describe(value)`: the shell's diagnostic description.
    pub(crate) fn describe(&self, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let Some(value) = args.first() else {
            return Ok(Word::UNDEFINED.into());
        };
        let mut out = Vec::new();
        match value {
            R::Scalar(word) if word.is_undefined() => push_ascii(&mut out, "Undefined"),
            R::Scalar(word) if word.is_null() => push_ascii(&mut out, "Null"),
            R::Scalar(word) if word.is_true() => push_ascii(&mut out, "True"),
            R::Scalar(word) if word.is_false() => push_ascii(&mut out, "False"),
            R::Scalar(word) if word.is_number() => push_number(&mut out, *word),
            R::Scalar(_) => push_ascii(&mut out, "INVALID"),
            R::String(_) | R::Rope(_) => self.describe_string(&mut out, value, site)?,
            R::Symbol(symbol) => {
                push_ascii(&mut out, "Symbol");
                if let Some(description) = symbol.symbol_description_string()
                    && description.string_len().is_some_and(|length| length <= 64)
                    && let Ok(units) = description.try_string_units(64)
                {
                    push_ascii(&mut out, ": ");
                    out.extend_from_slice(&units);
                }
            }
            R::BigInt(big) => {
                let length = big.bit_length().div_ceil(64);
                push_ascii(
                    &mut out,
                    &format!(
                        "BigInt[heap-allocated]: length={length}, sign={}",
                        big.is_negative()
                    ),
                );
            }
            R::Object(object) => self.describe_object(&mut out, object, site)?,
            R::RegExp { .. } => push_ascii(&mut out, "RegExp"),
        }
        if out.len() > crate::rope::MAX_STRING_LENGTH {
            return Err(self.throw_range_error("Out of memory.", site));
        }
        Ok(R::String(out.into()))
    }
}
