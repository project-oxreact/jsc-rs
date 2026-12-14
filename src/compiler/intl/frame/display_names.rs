// SPDX-License-Identifier: BSD-3-Clause
//! DisplayNames option reads and `of` argument conversion run in ordinary VM
//! frames, in the order of runtime/IntlDisplayNames.cpp.
use super::*;
use crate::intl::Service::DisplayNames;

impl Compiler<'_> {
    pub(in crate::compiler) fn intl_display_names_construct(
        &mut self,
        construct: bool,
    ) -> Result<(i32, usize)> {
        if !construct {
            self.throw_error(
                "TypeError",
                "calling DisplayNames constructor without new is invalid",
            )?;
            return Ok((self.constant(Word::UNDEFINED)?, 0));
        }
        let first = FIRST_ARGUMENT as i32;
        let target = first - 1;
        let prototype = self.iterator_member(target, "prototype")?;
        let (locales, _) = self.intl_get_canonical_locales(first)?;
        let options = self.intl_host(Host::IntlService(DisplayNames, "options"), &[first + 1])?;
        let matcher = self.intl_option_text(options, "localeMatcher")?;
        self.intl_host(Host::IntlNumberMethod("localeMatcher"), &[matcher])?;
        let mut values = vec![target, prototype, locales];
        for name in ["style", "type", "fallback", "languageDisplay"] {
            let value = self.intl_option_text(options, name)?;
            self.intl_host(Host::IntlService(DisplayNames, name), &[value])?;
            values.push(value);
        }
        let result = self.intl_host(Host::IntlService(DisplayNames, "create"), &values)?;
        Ok((result, 2))
    }

    pub(in crate::compiler) fn intl_display_names_method(
        &mut self,
        name: &'static str,
    ) -> Result<(i32, usize)> {
        let first = FIRST_ARGUMENT as i32;
        let receiver = first - 1;
        let host = Host::IntlService(DisplayNames, name);
        if name == "supportedLocalesOf" {
            let (locales, _) = self.intl_locales_and_options()?;
            return Ok((self.intl_host(host, &[locales])?, 2));
        }
        if name == "resolvedOptions" {
            return Ok((self.intl_host(host, &[receiver])?, 0));
        }
        // The brand check precedes the observable conversion of the code.
        self.intl_host(Host::IntlService(DisplayNames, "brand"), &[receiver])?;
        let primitive = self.primitive(first, (0, 0), Hint::String)?;
        let code = self.intl_host(Host::ToStringValue, &[primitive])?;
        Ok((self.intl_host(host, &[receiver, code])?, 1))
    }
}
