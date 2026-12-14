// SPDX-License-Identifier: BSD-3-Clause
//! Observable operations in the ECMA-402 PluralRules constructor and methods.
use super::*;
use crate::intl::Service::Plural;

impl Compiler<'_> {
    pub(in crate::compiler) fn intl_plural_construct(
        &mut self,
        construct: bool,
    ) -> Result<(i32, usize)> {
        if !construct {
            self.throw_error("TypeError", "Intl.PluralRules must be constructed with new")?;
            return Ok((self.constant(Word::UNDEFINED)?, 0));
        }
        let target = FIRST_ARGUMENT as i32 - 1;
        let prototype = self.iterator_member(target, "prototype")?;
        let (locales, options) = self.intl_locales_and_options()?;
        let kind = self.intl_option_text(options, "type")?;
        self.intl_host(Host::IntlService(Plural, "type"), &[kind])?;
        let args = self.number_format_arguments(
            options,
            [target, prototype, locales, kind],
            crate::intl::NumberService::Plural,
        )?;
        Ok((
            self.intl_host(Host::IntlService(Plural, "create"), &args)?,
            2,
        ))
    }

    pub(in crate::compiler) fn intl_plural_method(
        &mut self,
        name: &'static str,
    ) -> Result<(i32, usize)> {
        let first = FIRST_ARGUMENT as i32;
        let receiver = first - 1;
        let host = Host::IntlService(Plural, name);
        if name == "supportedLocalesOf" {
            let (locales, _) = self.intl_locales_and_options()?;
            return Ok((self.intl_host(host, &[locales])?, 2));
        }
        if name == "resolvedOptions" {
            return Ok((self.intl_host(host, &[receiver])?, 0));
        }
        // Both missing arguments and the receiver are checked before conversion.
        let range = name == "selectRange";
        if range {
            self.intl_host(
                Host::IntlService(Plural, "checkRange"),
                &[receiver, first, first + 1],
            )?;
        } else {
            self.intl_host(Host::IntlService(Plural, "check"), &[receiver])?;
        }
        let mut args = vec![receiver];
        let count = if range { 2 } else { 1 };
        for i in 0..count {
            let value = self.primitive(first + i, (0, 0), Hint::Number)?;
            if range && i == 0 {
                self.intl_host(Host::IntlNumberMethod("rangeStart"), &[value])?;
            }
            args.push(value);
        }
        Ok((self.intl_host(host, &args)?, count as usize))
    }
}
