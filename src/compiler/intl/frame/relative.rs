// SPDX-License-Identifier: BSD-3-Clause
//! ECMA-402 RelativeTimeFormat. Keep each observable conversion in the VM.
use super::*;

impl Compiler<'_> {
    pub(in crate::compiler) fn intl_relative_construct(
        &mut self,
        construct: bool,
    ) -> Result<(i32, usize)> {
        if !construct {
            self.throw_error(
                "TypeError",
                "calling RelativeTimeFormat constructor without new is invalid",
            )?;
            return Ok((self.constant(Word::UNDEFINED)?, 0));
        }
        let target = FIRST_ARGUMENT as i32 - 1;
        let prototype = self.iterator_member(target, "prototype")?;
        let (locales, options) = self.intl_locales_and_options()?;
        let system = self.intl_option_text(options, "numberingSystem")?;
        self.intl_host(Host::IntlNumberMethod("numberingSystem"), &[system])?;
        let style = self.intl_option_text(options, "style")?;
        self.intl_host(
            Host::IntlService(crate::intl::Service::Relative, "style"),
            &[style],
        )?;
        let numeric = self.intl_option_text(options, "numeric")?;
        let result = self.intl_host(
            Host::IntlService(crate::intl::Service::Relative, "create"),
            &[target, prototype, locales, system, style, numeric],
        )?;
        Ok((result, 2))
    }

    pub(in crate::compiler) fn intl_relative_method(
        &mut self,
        name: &'static str,
    ) -> Result<(i32, usize)> {
        let first = FIRST_ARGUMENT as i32;
        let receiver = first - 1;
        let host = Host::IntlService(crate::intl::Service::Relative, name);
        if name == "supportedLocalesOf" {
            let (locales, _) = self.intl_locales_and_options()?;
            return Ok((self.intl_host(host, &[locales])?, 2));
        }
        let check = self.intl_host(host, &[receiver])?;
        if name == "resolvedOptions" {
            return Ok((check, 0));
        }
        let number = self.primitive(first, (0, 0), Hint::Number)?;
        let value = self.intl_host(
            Host::IntlService(crate::intl::Service::Relative, "number"),
            &[number],
        )?;
        let unit = self.primitive(first + 1, (0, 0), Hint::String)?;
        let text = self.intl_host(Host::ToStringValue, &[unit])?;
        Ok((self.intl_host(host, &[receiver, value, text])?, 2))
    }
}
