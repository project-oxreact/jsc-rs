// SPDX-License-Identifier: BSD-3-Clause
//! Observable option reads and StringListFromIterable run in ordinary VM
//! frames so getters, iterator calls and IteratorClose can execute script.
use super::*;

impl Compiler<'_> {
    pub(in crate::compiler) fn intl_list_construct(
        &mut self,
        construct: bool,
    ) -> Result<(i32, usize)> {
        if !construct {
            self.throw_error(
                "TypeError",
                "calling ListFormat constructor without new is invalid",
            )?;
            return Ok((self.constant(Word::UNDEFINED)?, 0));
        }
        let first = FIRST_ARGUMENT as i32;
        let target = first - 1;
        let prototype = self.iterator_member(target, "prototype")?;
        let (locales, _) = self.intl_get_canonical_locales(first)?;
        let options = self.intl_host(
            Host::IntlService(crate::intl::Service::List, "options"),
            &[first + 1],
        )?;
        let matcher = self.intl_option_text(options, "localeMatcher")?;
        self.intl_host(Host::IntlNumberMethod("localeMatcher"), &[matcher])?;
        let kind = self.intl_option_text(options, "type")?;
        self.intl_host(
            Host::IntlService(crate::intl::Service::List, "type"),
            &[kind],
        )?;
        let style = self.intl_option_text(options, "style")?;
        let result = self.intl_host(
            Host::IntlService(crate::intl::Service::List, "create"),
            &[target, prototype, locales, kind, style],
        )?;
        Ok((result, 2))
    }

    pub(in crate::compiler) fn intl_list_method(
        &mut self,
        name: &'static str,
    ) -> Result<(i32, usize)> {
        let first = FIRST_ARGUMENT as i32;
        let receiver = first - 1;
        if name == "supportedLocalesOf" {
            // Unlike the constructor this uses ToObject on primitive options.
            let (locales, _) = self.intl_locales_and_options()?;
            return Ok((
                self.intl_host(
                    Host::IntlService(crate::intl::Service::List, name),
                    &[locales],
                )?,
                2,
            ));
        }
        if name == "resolvedOptions" {
            return Ok((
                self.intl_host(
                    Host::IntlService(crate::intl::Service::List, name),
                    &[receiver],
                )?,
                0,
            ));
        }
        self.intl_host(
            Host::IntlService(crate::intl::Service::List, name),
            &[receiver],
        )?;
        let list = self.intl_host(Host::Array, &[])?;
        let done = self.out.new_label();
        let undefined = self.intl_host(Host::IsUndefined, &[first])?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(undefined)], done)?;
        let iter = self.open_iterator(first, true)?;
        let step = self.out.new_label();
        self.out.bind(step)?;
        self.iterator_next(&iter)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(iter.done)], done)?;
        let guard = self.protect_iterator(None)?;
        self.intl_host(
            Host::IntlService(crate::intl::Service::List, "append"),
            &[list, iter.item],
        )?;
        self.finish_iterator(guard, &iter, step)?;
        self.out.bind(done)?;
        Ok((
            self.intl_host(
                Host::IntlService(crate::intl::Service::List, name),
                &[receiver, list],
            )?,
            1,
        ))
    }
}
