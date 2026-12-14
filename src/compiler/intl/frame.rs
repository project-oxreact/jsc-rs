// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//! `Intl` intrinsic frames use the caller's stack, budget and exception handlers.

mod display_names;
mod duration;
mod list;
mod plural;
mod relative;
#[cfg(feature = "system-icu")]
mod segmenter;

use crate::compiler::builtins::Host;
use crate::compiler::conversion::Hint;
use crate::compiler::*;
use crate::compiler::{Compiler, Register, RuntimeValue, Word, opcode};
use crate::interpreter::{Callee, FIRST_ARGUMENT};

impl Compiler<'_> {
    fn intl_host(&mut self, host: Host, args: &[i32]) -> Result<i32> {
        self.emit_call(Callee::Host(host), args, (0, 0), false)
    }

    /// Reads `Get(options, name)` and, when it is not undefined, `ToString`s it.
    pub(in crate::compiler) fn intl_option_text(
        &mut self,
        options: i32,
        name: &str,
    ) -> Result<i32> {
        let key = self.constant(RuntimeValue::text(name))?;
        let raw = self.get_member((options, key))?;
        let undefined = self.intl_host(Host::IsUndefined, &[raw])?;
        let result = self.local()?;
        self.mov(result, raw)?;
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(undefined)], done)?;
        let primitive = self.primitive(raw, (0, 0), Hint::String)?;
        let text = self.intl_host(Host::ToStringValue, &[primitive])?;
        self.mov(result, text)?;
        self.out.bind(done)?;
        Ok(result)
    }

    /// `Intl.getCanonicalLocales(locales)`.
    pub(in crate::compiler) fn intl_get_canonical_locales(
        &mut self,
        first: i32,
    ) -> Result<(i32, usize)> {
        let result = self.intl_host(Host::Array, &[])?;
        let zero = self.constant(Word::from_i32(0))?;
        let one = self.constant(Word::from_i32(1))?;
        let count = self.local()?;
        self.mov(count, zero)?;
        let done = self.out.new_label();

        // undefined is an empty list, before any conversion.
        let undefined = self.intl_host(Host::IsUndefined, &[first])?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(undefined)], done)?;

        // A string or Intl.Locale is one entry and never goes through ToObject.
        let single = self.intl_host(Host::IntlSingleLocale, &[first])?;
        let single_undefined = self.intl_host(Host::IsUndefined, &[single])?;
        let object_path = self.out.new_label();
        self.out.branch(
            opcode("op_jtrue"),
            &[Register(single_undefined)],
            object_path,
        )?;
        let canonical = self.intl_host(Host::IntlCanonicalize, &[single])?;
        self.set_member((result, zero), canonical, false)?;
        self.mov(count, one)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        // ToObject(locales), then ToLength(Get(locales, "length")).
        self.out.bind(object_path)?;
        let object = self.intl_host(Host::IntlToObject, &[first])?;
        let length_key = self.constant(RuntimeValue::text("length"))?;
        let raw_length = self.get_member((object, length_key))?;
        let primitive_length = self.primitive(raw_length, (0, 0), Hint::Number)?;
        let length = self.intl_host(Host::IntlListLength, &[primitive_length])?;

        let index = self.local()?;
        self.mov(index, zero)?;
        let next = self.out.new_label();
        let loop_head = self.out.new_label();
        self.out.bind(loop_head)?;
        let more = self.binary(BinaryOp::Lt, index, length, 0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(more)], done)?;

        // HasProperty(object, index): a hole is skipped.
        let present = self.local()?;
        self.emit(
            "op_in_by_val",
            &[Register(present), Register(object), Register(index)],
        )?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(present)], next)?;

        let value = self.get_member((object, index))?;
        let string_or_object = self.intl_host(Host::IntlIsStringOrObject, &[value])?;
        let invalid = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(string_or_object)], invalid)?;
        // An Intl.Locale element uses its internal string, never a shadowed toString.
        let is_locale = self.intl_host(Host::IntlIsLocale, &[value])?;
        let text = self.local()?;
        let to_string = self.out.new_label();
        let text_done = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_locale)], to_string)?;
        let internal = self.intl_host(Host::IntlSingleLocale, &[value])?;
        self.mov(text, internal)?;
        self.out.branch(opcode("op_jmp"), &[], text_done)?;
        self.out.bind(to_string)?;
        let primitive_value = self.primitive(value, (0, 0), Hint::String)?;
        let converted = self.intl_host(Host::ToStringValue, &[primitive_value])?;
        self.mov(text, converted)?;
        self.out.bind(text_done)?;
        let canonical = self.intl_host(Host::IntlCanonicalize, &[text])?;

        // Deduplicate against the entries already appended, in first-seen order.
        let seen = self.local()?;
        self.mov(seen, zero)?;
        let append = self.out.new_label();
        let scan = self.out.new_label();
        self.out.bind(scan)?;
        let more_seen = self.binary(BinaryOp::Lt, seen, count, 0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(more_seen)], append)?;
        let existing = self.get_member((result, seen))?;
        let equal = self.binary(BinaryOp::StrictEq, existing, canonical, 0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(equal)], next)?;
        self.emit("op_inc", &[Register(seen), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], scan)?;

        self.out.bind(append)?;
        self.set_member((result, count), canonical, false)?;
        self.emit("op_inc", &[Register(count), Unsigned(0)])?;

        self.out.bind(next)?;
        self.emit("op_inc", &[Register(index), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], loop_head)?;

        self.out.bind(invalid)?;
        self.throw_error("TypeError", "locale value must be a string or object")?;

        self.out.bind(done)?;
        Ok((result, 1))
    }

    /// `new Intl.Locale(tag, options)`.
    pub(in crate::compiler) fn intl_locale_construct(&mut self) -> Result<(i32, usize)> {
        let first = FIRST_ARGUMENT as i32;
        let target = first - 1;

        // The tag must be a string or an object before ToString may run.
        let is_string = self.intl_host(Host::IntlIsString, &[first])?;
        let is_object = self.intl_host(Host::IntlIsObject, &[first])?;
        let valid = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(is_string)], valid)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(is_object)], valid)?;
        self.throw_error(
            "TypeError",
            "First argument to Intl.Locale must be a string or an object",
        )?;
        self.out.bind(valid)?;

        // An Intl.Locale argument uses its internal string; anything else is ToString.
        let tag = self.local()?;
        let single = self.intl_host(Host::IntlSingleLocale, &[first])?;
        let single_undefined = self.intl_host(Host::IsUndefined, &[single])?;
        let string_path = self.out.new_label();
        let tag_done = self.out.new_label();
        self.out.branch(
            opcode("op_jtrue"),
            &[Register(single_undefined)],
            string_path,
        )?;
        self.mov(tag, single)?;
        self.out.branch(opcode("op_jmp"), &[], tag_done)?;
        self.out.bind(string_path)?;
        let primitive_tag = self.primitive(first, (0, 0), Hint::String)?;
        let text = self.intl_host(Host::ToStringValue, &[primitive_tag])?;
        self.mov(tag, text)?;
        self.out.bind(tag_done)?;

        let options = self.intl_host(Host::IntlNumberMethod("options"), &[first + 1])?;
        self.intl_host(Host::IntlLocaleGet("check tag"), &[tag])?;
        let mut args = vec![target, target, tag];
        for name in [
            "check language",
            "check script",
            "check region",
            "check variants",
            "check calendar",
            "check collation",
            "check firstDayOfWeek",
            "check hourCycle",
            "check caseFirst",
            "check numeric",
            "check numberingSystem",
        ] {
            let key = &name[6..];
            let value = if key == "numeric" {
                self.iterator_member(options, key)?
            } else {
                let value = self.intl_option_text(options, key)?;
                self.intl_host(Host::IntlLocaleGet(name), &[value])?
            };
            args.push(value);
        }
        args[1] = self.iterator_member(target, "prototype")?;
        let object = self.intl_host(Host::IntlLocaleCreate, &args)?;
        Ok((object, 2))
    }

    /// `Intl.Locale(...)` without `new`.
    pub(in crate::compiler) fn intl_locale_call(&mut self) -> Result<(i32, usize)> {
        self.throw_error(
            "TypeError",
            "Intl.Locale constructor can't be called without new",
        )?;
        Ok((self.constant(Word::UNDEFINED)?, 0))
    }

    /// One `Intl.Locale.prototype` method or getter; the host performs the brand check.
    pub(in crate::compiler) fn intl_locale_method(
        &mut self,
        name: &'static str,
        first: i32,
    ) -> Result<(i32, usize)> {
        if name == "supportedValuesOf" {
            let primitive = self.primitive(first, (0, 0), Hint::String)?;
            let text = self.intl_host(Host::ToStringValue, &[primitive])?;
            return Ok((self.intl_host(Host::IntlLocaleGet(name), &[text])?, 1));
        }
        let receiver = first - 1;
        let value = self.intl_host(Host::IntlLocaleGet(name), &[receiver])?;
        Ok((value, 0))
    }
}

impl Compiler<'_> {
    pub(in crate::compiler) fn intl_locales_and_options(&mut self) -> Result<(i32, i32)> {
        let first = FIRST_ARGUMENT as i32;
        let (locales, _) = self.intl_get_canonical_locales(first)?;
        let options = self.intl_host(Host::IntlNumberMethod("options"), &[first + 1])?;
        let matcher = self.intl_option_text(options, "localeMatcher")?;
        self.intl_host(Host::IntlNumberMethod("localeMatcher"), &[matcher])?;
        Ok((locales, options))
    }

    pub(in crate::compiler) fn intl_number_call(&mut self) -> Result<(i32, usize)> {
        let (instance, length) = self.intl_number_construct(false)?;
        let receiver = FIRST_ARGUMENT as i32 - 1;
        Ok((
            self.intl_legacy(Host::IntlNumberMethod, receiver, Some(instance))?,
            length,
        ))
    }

    pub(in crate::compiler) fn intl_number_construct(
        &mut self,
        construct: bool,
    ) -> Result<(i32, usize)> {
        let target = if construct {
            FIRST_ARGUMENT as i32 - 1
        } else {
            self.constant(Word::UNDEFINED)?
        };
        let prototype = if construct {
            self.iterator_member(target, "prototype")?
        } else {
            target
        };
        let (locales, options) = self.intl_locales_and_options()?;
        let system = self.intl_option_text(options, "numberingSystem")?;
        self.intl_host(Host::IntlNumberMethod("numberingSystem"), &[system])?;
        let args = self.number_format_arguments(
            options,
            [target, prototype, locales, system],
            crate::intl::NumberService::Format,
        )?;
        Ok((self.intl_host(Host::IntlNumberCreate, &args)?, 2))
    }

    fn number_format_arguments(
        &mut self,
        options: i32,
        prefix: [i32; 4],
        service: crate::intl::NumberService,
    ) -> Result<Vec<i32>> {
        use crate::intl_number_format::{NUMBER_OPTIONS, OptionKey::*};
        let mut args = prefix.to_vec();
        let mut compact = self.constant(Word::UNDEFINED)?;
        let plural = service == crate::intl::NumberService::Plural;

        let mut digits = Vec::new();
        for &(key, name) in NUMBER_OPTIONS {
            // PluralRules shares SetNumberFormatDigitOptions and the formatter
            // argument layout, but has no currency, style, unit or sign getters.
            if plural {
                match key {
                    Style | Currency | CurrencyDisplay | CurrencySign | Unit | UnitDisplay
                    | UseGrouping | SignDisplay => {
                        args.push(self.constant(Word::UNDEFINED)?);
                        continue;
                    }
                    CompactDisplay => {
                        args.push(compact);
                        continue;
                    }
                    _ => {}
                }
            }
            let value = match key {
                MinimumFractionDigits
                | MaximumFractionDigits
                | MinimumSignificantDigits
                | MaximumSignificantDigits => {
                    let raw = self.iterator_member(options, name)?;
                    digits.push((args.len(), key));
                    args.push(raw);
                    continue;
                }
                MinimumIntegerDigits | RoundingIncrement => {
                    let raw = self.iterator_member(options, name)?;
                    self.primitive(raw, (0, 0), Hint::Number)?
                }
                UseGrouping => {
                    let raw = self.iterator_member(options, name)?;
                    let primitive = self.primitive(raw, (0, 0), Hint::String)?;
                    // Boolean shortcuts apply to the original value, before ToString.
                    args.push(self.intl_host(Host::IntlNumberOption(key), &[primitive, raw])?);
                    continue;
                }
                _ => self.intl_option_text(options, name)?,
            };
            let option = if matches!(key, Currency | Unit) {
                self.intl_host(Host::IntlNumberOption(key), &[value, args[4]])?
            } else {
                self.intl_host(Host::IntlNumberOption(key), &[value])?
            };
            args.push(option);
            if plural && key == Notation {
                let raw = self.intl_option_text(options, "compactDisplay")?;
                compact = self.intl_host(Host::IntlNumberOption(CompactDisplay), &[raw])?;
            }
            if key == TrailingZeroDisplay {
                // Digit getters precede rounding options. Conversion happens later,
                // significant digits first, skipping ignored fraction options.
                let need_fraction =
                    self.intl_host(Host::IntlNumberMethod("needFraction"), &args[4..])?;
                for &(index, digit) in digits[2..].iter().chain(&digits[..2]) {
                    let raw = args[index];
                    let result = self.local()?;
                    let undefined = self.constant(Word::UNDEFINED)?;
                    self.mov(result, undefined)?;
                    let skip = self.out.new_label();
                    if matches!(digit, MinimumFractionDigits | MaximumFractionDigits) {
                        self.out
                            .branch(opcode("op_jfalse"), &[Register(need_fraction)], skip)?;
                    }
                    let primitive = self.primitive(raw, (0, 0), Hint::Number)?;
                    // maximumSignificantDigits is checked against the converted
                    // minimum before any fraction value can run user code.
                    let number = if digit == MaximumSignificantDigits {
                        self.intl_host(
                            Host::IntlNumberOption(digit),
                            &[primitive, args[digits[2].0]],
                        )?
                    } else {
                        self.intl_host(Host::IntlNumberOption(digit), &[primitive])?
                    };
                    self.mov(result, number)?;
                    self.out.bind(skip)?;
                    args[index] = result;
                }
                self.intl_host(Host::IntlNumberMethod("validateDigits"), &args[4..])?;
            }
        }
        Ok(args)
    }

    pub(in crate::compiler) fn intl_number_method(
        &mut self,
        name: &'static str,
    ) -> Result<(i32, usize)> {
        let first = FIRST_ARGUMENT as i32;
        if name == "supportedLocalesOf" {
            let (locales, _) = self.intl_locales_and_options()?;
            return Ok((self.intl_host(Host::IntlNumberMethod(name), &[locales])?, 2));
        }
        let receiver = first - 1;
        let receiver = if matches!(name, "get format" | "resolvedOptions") {
            self.intl_legacy(Host::IntlNumberMethod, receiver, None)?
        } else {
            receiver
        };
        if matches!(name, "formatRange" | "formatRangeToParts") {
            // Both arguments must be present before either can run user code.
            let check = if name == "formatRange" {
                "checkRange"
            } else {
                "checkRangeParts"
            };
            self.intl_host(Host::IntlNumberMethod(check), &[receiver, first, first + 1])?;
            let start = self.primitive(first, (0, 0), Hint::Number)?;
            self.intl_host(Host::IntlNumberMethod("rangeStart"), &[start])?;
            let end = self.primitive(first + 1, (0, 0), Hint::Number)?;
            return Ok((
                self.intl_host(Host::IntlNumberMethod(name), &[receiver, start, end])?,
                2,
            ));
        }
        if matches!(name, "" | "formatToParts") {
            self.intl_host(Host::IntlNumberMethod("brand"), &[receiver])?;
            let numeric = self.primitive(first, (0, 0), Hint::Number)?;
            return Ok((
                self.intl_host(Host::IntlNumberMethod(name), &[receiver, numeric])?,
                1,
            ));
        }
        Ok((
            self.intl_host(Host::IntlNumberMethod(name), &[receiver])?,
            0,
        ))
    }
}

impl Compiler<'_> {
    /// `new Intl.DateTimeFormat(locales, options)` and a plain call. Options are
    /// read and converted in spec order before any object is allocated.
    pub(in crate::compiler) fn intl_datetime_construct(
        &mut self,
        construct: bool,
    ) -> Result<(i32, usize)> {
        let receiver = FIRST_ARGUMENT as i32 - 1;
        if construct {
            let prototype = self.iterator_member(receiver, "prototype")?;
            return self.datetime_options(receiver, prototype, None);
        }
        let empty = self.constant(Word::UNDEFINED)?;
        let (instance, length) = self.datetime_options(empty, empty, None)?;
        Ok((
            self.intl_legacy(Host::IntlDateTimeMethod, receiver, Some(instance))?,
            length,
        ))
    }

    // NumberFormat and DateTimeFormat legacy receivers use the intrinsic
    // prototype even if the global Intl binding or @@hasInstance changed.
    // Walk and fetch the symbol in the VM so Proxy traps can reenter.
    fn intl_legacy(
        &mut self,
        method: fn(&'static str) -> Host,
        receiver: i32,
        instance: Option<i32>,
    ) -> Result<i32> {
        use crate::interpreter::ReflectMethod;
        let result = self.snapshot(instance.unwrap_or(receiver))?;
        let done = self.out.new_label();
        let object = self.conversion_test("op_is_object", receiver)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(object)], done)?;
        if instance.is_none() {
            let branded = self.intl_host(method("isFormatter"), &[receiver])?;
            self.out
                .branch(opcode("op_jtrue"), &[Register(branded)], done)?;
        }
        let prototype = self.intl_host(method("prototype"), &[receiver])?;
        let current = self.snapshot(receiver)?;
        let walk = self.out.new_label();
        self.out.bind(walk)?;
        let parent = self.intl_host(Host::Reflect(ReflectMethod::GetPrototypeOf), &[current])?;
        self.mov(current, parent)?;
        self.out
            .branch(opcode("op_jundefined_or_null"), &[Register(current)], done)?;
        self.out.branch(
            opcode("op_jnstricteq"),
            &[Register(current), Register(prototype)],
            walk,
        )?;
        let symbol = self.intl_host(Host::IntlDateTimeMethod("legacySymbol"), &[receiver])?;
        if let Some(instance) = instance {
            self.intl_host(
                Host::IntlDateTimeMethod("chain"),
                &[receiver, symbol, instance],
            )?;
            self.mov(result, receiver)?;
        } else {
            let fallback = self.get_member((receiver, symbol))?;
            self.mov(result, fallback)?;
        }
        self.out.bind(done)?;
        Ok(result)
    }

    pub(in crate::compiler) fn datetime_options(
        &mut self,
        target: i32,
        prototype: i32,
        defaults: Option<crate::intl_date_time_format::DateDefaults>,
    ) -> Result<(i32, usize)> {
        let (locales, options) = self.intl_locales_and_options()?;
        let mut args = vec![target, prototype, locales];
        for name in crate::intl_date_time_format::OPTION_KEYS {
            let value = match name {
                "hour12" => {
                    args.push(self.iterator_member(options, name)?);
                    continue;
                }
                "fractionalSecondDigits" => {
                    let raw = self.iterator_member(options, name)?;
                    self.primitive(raw, (0, 0), Hint::Number)?
                }
                _ => self.intl_option_text(options, name)?,
            };
            // Validation can throw and must precede the next Get.
            args.push(self.intl_host(Host::IntlDateTimeMethod(name), &[value])?);
        }
        Ok((
            self.intl_host(Host::IntlDateTimeCreate(defaults), &args)?,
            2,
        ))
    }

    // Temporal slots must bypass ToPrimitive, including shadowed valueOf.
    // Ordinary inputs complete ToNumber before the next endpoint is touched.
    fn datetime_input(&mut self, input: i32) -> Result<i32> {
        let value = self.snapshot(input)?;
        let bypass = self.intl_host(Host::IntlDateTimeMethod("preserveInput"), &[input])?;
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(bypass)], done)?;
        let primitive = self.primitive(input, (0, 0), Hint::Number)?;
        let number = self.intl_host(Host::IntlDateTimeMethod("dateNumber"), &[primitive])?;
        self.mov(value, number)?;
        self.out.bind(done)?;
        Ok(value)
    }

    /// `Intl.DateTimeFormat.prototype.format`, `resolvedOptions` and
    /// `supportedLocalesOf`.
    pub(in crate::compiler) fn intl_datetime_method(
        &mut self,
        name: &'static str,
    ) -> Result<(i32, usize)> {
        let first = FIRST_ARGUMENT as i32;
        if name == "supportedLocalesOf" {
            let (locales, _) = self.intl_locales_and_options()?;
            return Ok((
                self.intl_host(Host::IntlDateTimeMethod(name), &[locales])?,
                2,
            ));
        }
        let receiver = first - 1;
        let receiver = if matches!(name, "get format" | "resolvedOptions") {
            self.intl_legacy(Host::IntlDateTimeMethod, receiver, None)?
        } else {
            receiver
        };
        if matches!(name, "formatRange" | "formatRangeToParts") {
            let check = if name == "formatRange" {
                "checkRange"
            } else {
                "checkRangeParts"
            };
            self.intl_host(
                Host::IntlDateTimeMethod(check),
                &[receiver, first, first + 1],
            )?;
            let number = self.datetime_input(first)?;
            let end = self.datetime_input(first + 1)?;
            return Ok((
                self.intl_host(Host::IntlDateTimeMethod(name), &[receiver, number, end])?,
                2,
            ));
        }
        if matches!(name, "" | "formatToParts") {
            self.intl_host(
                Host::IntlDateTimeMethod(if name.is_empty() {
                    "brand"
                } else {
                    "brandParts"
                }),
                &[receiver],
            )?;
            let value = self.datetime_input(first)?;
            return Ok((
                self.intl_host(Host::IntlDateTimeMethod(name), &[receiver, value])?,
                1,
            ));
        }
        Ok((
            self.intl_host(Host::IntlDateTimeMethod(name), &[receiver])?,
            0,
        ))
    }
}

impl Compiler<'_> {
    pub(in crate::compiler) fn intl_service_construct(
        &mut self,
        service: crate::intl::Service,
        construct: bool,
    ) -> Result<(i32, usize)> {
        match service {
            crate::intl::Service::List => self.intl_list_construct(construct),
            crate::intl::Service::Duration if construct => self.intl_duration_construct(),
            crate::intl::Service::Duration => {
                self.throw_error(
                    "TypeError",
                    "Intl.DurationFormat must be constructed with new",
                )?;
                Ok((self.constant(Word::UNDEFINED)?, 0))
            }
            crate::intl::Service::Plural if construct => self.intl_plural_construct(),
            crate::intl::Service::Plural => {
                self.throw_error("TypeError", "Intl.PluralRules must be constructed with new")?;
                Ok((self.constant(Word::UNDEFINED)?, 0))
            }
            crate::intl::Service::Relative => self.intl_relative_construct(construct),
            crate::intl::Service::DisplayNames if construct => self.intl_display_names_construct(),
            crate::intl::Service::DisplayNames => self.intl_display_names_call(),
            #[cfg(feature = "system-icu")]
            crate::intl::Service::Segmenter if construct => self.intl_segmenter_construct(),
            #[cfg(feature = "system-icu")]
            crate::intl::Service::Segmenter => {
                self.throw_error(
                    "TypeError",
                    "calling Segmenter constructor without new is invalid",
                )?;
                Ok((self.constant(Word::UNDEFINED)?, 0))
            }
        }
    }

    pub(in crate::compiler) fn intl_service_method(
        &mut self,
        service: crate::intl::Service,
        name: &'static str,
    ) -> Result<(i32, usize)> {
        match service {
            crate::intl::Service::List => self.intl_list_method(name),
            crate::intl::Service::Duration => self.intl_duration_method(name),
            crate::intl::Service::Plural => self.intl_plural_method(name),
            crate::intl::Service::Relative => self.intl_relative_method(name),
            crate::intl::Service::DisplayNames => self.intl_display_names_method(name),
            #[cfg(feature = "system-icu")]
            crate::intl::Service::Segmenter => self.intl_segmenter_method(name),
        }
    }
}
