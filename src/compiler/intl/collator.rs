// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//! `Intl.Collator` frames: locale, option and argument hooks run as VM code.

use crate::compiler::builtins::Host;
use crate::compiler::conversion::Hint;
use crate::compiler::*;
use crate::interpreter::{Callee, FIRST_ARGUMENT};

impl Compiler<'_> {
    fn collator_host(&mut self, name: &'static str, args: &[i32]) -> Result<i32> {
        self.emit_call(Callee::Host(Host::IntlCollator(name)), args, (0, 0), false)
    }

    fn collator_string(&mut self, value: i32) -> Result<i32> {
        let primitive = self.primitive(value, (0, 0), Hint::String)?;
        self.emit_call(
            Callee::Host(Host::ToStringValue),
            &[primitive],
            (0, 0),
            false,
        )
    }

    /// Canonical locales, then the options object, as `supportedLocalesOf` and
    /// the constructor both read them.
    fn collator_locales(&mut self, first: i32) -> Result<(i32, i32)> {
        let (locales, _) = self.intl_get_canonical_locales(first)?;
        let options = self.emit_call(
            Callee::Host(Host::IntlNumberMethod("options")),
            &[first + 1],
            (0, 0),
            false,
        )?;
        Ok((locales, options))
    }

    fn collator_locale_matcher(&mut self, options: i32) -> Result<()> {
        let matcher = self.intl_option_text(options, "localeMatcher")?;
        self.emit_call(
            Callee::Host(Host::IntlNumberMethod("localeMatcher")),
            &[matcher],
            (0, 0),
            false,
        )?;
        Ok(())
    }

    pub(in crate::compiler) fn intl_collator_construct(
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
        let result = self.create_collator(target, prototype, FIRST_ARGUMENT as i32)?;
        Ok((result, 2))
    }

    /// Convert both strings before observing locales or options, then use
    /// intrinsic Collator semantics even if script replaced Intl.Collator.
    pub(in crate::compiler) fn string_locale_compare_frame(&mut self) -> Result<(i32, usize)> {
        let first = FIRST_ARGUMENT as i32;
        let left = self.string_receiver_coerce(first - 1, (0, 0))?;
        let right = self.collator_string(first)?;
        let undefined = self.constant(Word::UNDEFINED)?;
        let collator = self.create_collator(undefined, undefined, first + 1)?;
        Ok((self.collator_host("compare", &[collator, left, right])?, 3))
    }

    fn create_collator(&mut self, target: i32, prototype: i32, first: i32) -> Result<i32> {
        let (locales, options) = self.collator_locales(first)?;
        let mut args = vec![target, prototype, locales];
        for name in [
            "usage",
            "collation",
            "numeric",
            "caseFirst",
            "sensitivity",
            "ignorePunctuation",
        ] {
            // localeMatcher is read between usage and collation.
            if name == "collation" {
                self.collator_locale_matcher(options)?;
            }
            args.push(if matches!(name, "numeric" | "ignorePunctuation") {
                let raw = self.iterator_member(options, name)?;
                self.collator_host("boolean", &[raw])?
            } else {
                let value = self.intl_option_text(options, name)?;
                self.collator_host(name, &[value])?
            });
        }
        self.collator_host("create", &args)
    }

    pub(in crate::compiler) fn intl_collator_method(
        &mut self,
        name: &'static str,
    ) -> Result<(i32, usize)> {
        let first = FIRST_ARGUMENT as i32;
        if name == "supportedLocalesOf" {
            let (locales, options) = self.collator_locales(first)?;
            self.collator_locale_matcher(options)?;
            return Ok((self.collator_host(name, &[locales])?, 2));
        }
        let receiver = first - 1;
        if name == "compare" {
            self.collator_host("brand", &[receiver])?;
            let x = self.collator_string(first)?;
            let y = self.collator_string(first + 1)?;
            return Ok((self.collator_host(name, &[receiver, x, y])?, 2));
        }
        Ok((self.collator_host(name, &[receiver])?, 0))
    }
}
