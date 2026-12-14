// SPDX-License-Identifier: BSD-3-Clause
//! Keep option getters and the two argument coercions in caller VM frames.
use super::*;
use crate::intl::Service;

impl Compiler<'_> {
    pub(super) fn intl_segmenter_construct(&mut self) -> Result<(i32, usize)> {
        let first = FIRST_ARGUMENT as i32;
        let target = first - 1;
        let prototype = self.iterator_member(target, "prototype")?;
        let (locales, _) = self.intl_get_canonical_locales(first)?;
        // GetOptionsObject rejects primitives, unlike supportedLocalesOf.
        let options = self.intl_host(Host::IntlService(Service::List, "options"), &[first + 1])?;
        let matcher = self.intl_option_text(options, "localeMatcher")?;
        self.intl_host(Host::IntlNumberMethod("localeMatcher"), &[matcher])?;
        let granularity = self.intl_option_text(options, "granularity")?;
        let result = self.intl_host(
            Host::IntlService(Service::Segmenter, "create"),
            &[target, prototype, locales, granularity],
        )?;
        Ok((result, 2))
    }

    pub(super) fn intl_segmenter_method(&mut self, name: &'static str) -> Result<(i32, usize)> {
        let first = FIRST_ARGUMENT as i32;
        let receiver = first - 1;
        let op = Host::IntlService(Service::Segmenter, name);
        if name == "supportedLocalesOf" {
            let (locales, _) = self.intl_locales_and_options()?;
            return Ok((self.intl_host(op, &[locales])?, 2));
        }
        let checked = self.intl_host(op, &[receiver])?;
        let value = match name {
            "segment" => {
                let primitive = self.primitive(first, (0, 0), Hint::String)?;
                self.intl_host(Host::ToStringValue, &[primitive])?
            }
            "containing" => self.primitive(first, (0, 0), Hint::Number)?,
            _ => return Ok((checked, 0)),
        };
        Ok((self.intl_host(op, &[receiver, value])?, 1))
    }
}
