// SPDX-License-Identifier: BSD-3-Clause
use super::*;
use crate::intl::{DURATION_UNITS, Service};

impl Compiler<'_> {
    pub(super) fn intl_duration_construct(&mut self) -> Result<(i32, usize)> {
        let first = FIRST_ARGUMENT as i32;
        let target = first - 1;
        let prototype = self.iterator_member(target, "prototype")?;
        let (locales, _) = self.intl_get_canonical_locales(first)?;
        let options = self.intl_host(Host::IntlService(Service::List, "options"), &[first + 1])?;
        let matcher = self.intl_option_text(options, "localeMatcher")?;
        self.intl_host(Host::IntlNumberMethod("localeMatcher"), &[matcher])?;
        let system = self.intl_option_text(options, "numberingSystem")?;
        self.intl_host(Host::IntlNumberMethod("numberingSystem"), &[system])?;
        let op = |name| Host::IntlService(Service::Duration, name);
        let style = self.intl_option_text(options, "style")?;
        let base = self.intl_host(op("style"), &[style])?;
        let mut args = vec![target, prototype, locales, system, base];
        let mut prev = self.constant(Word::UNDEFINED)?;
        for (i, unit) in DURATION_UNITS.iter().enumerate() {
            let index = self.constant(Word::from_u32(i as u32))?;
            let raw = self.intl_option_text(options, unit)?;
            let style = self.intl_host(op("unit"), &[base, prev, raw, index])?;
            let display = self.intl_option_text(options, &format!("{unit}Display"))?;
            let display =
                self.intl_host(op("display"), &[base, prev, raw, index, style, display])?;
            args.extend([style, display]);
            prev = style;
        }
        let raw = self.iterator_member(options, "fractionalDigits")?;
        args.push(self.primitive(raw, (0, 0), Hint::Number)?);
        Ok((self.intl_host(op("create"), &args)?, 2))
    }

    pub(super) fn intl_duration_method(&mut self, name: &'static str) -> Result<(i32, usize)> {
        let first = FIRST_ARGUMENT as i32;
        let receiver = first - 1;
        let host = Host::IntlService(Service::Duration, name);
        if name == "supportedLocalesOf" {
            let (locales, _) = self.intl_locales_and_options()?;
            return Ok((self.intl_host(host, &[locales])?, 2));
        }
        let check = self.intl_host(host, &[receiver])?;
        if name == "resolvedOptions" {
            return Ok((check, 0));
        }
        // The brand check must precede any access to the duration-like bag.
        let value = self.temporal_to_duration(first)?;
        Ok((self.intl_host(host, &[receiver, value])?, 1))
    }
}
