// SPDX-License-Identifier: BSD-3-Clause
use super::*;
use crate::modules::{Turn, TurnError};

pub(crate) struct ModuleSession {
    vm: interpreter::Session<Builtin>,
    zone: date::Zone,
}

impl ModuleSession {
    pub(crate) fn new(
        script: Script,
        instructions: usize,
        jobs: usize,
    ) -> std::result::Result<Self, interpreter::Error> {
        let vm = interpreter::Session::new(
            script.main,
            script.functions,
            script.source,
            script.source_url,
            instructions,
            jobs,
        )?;
        Ok(Self {
            vm,
            zone: date::Zone::default(),
        })
    }

    pub(crate) fn resume(
        &mut self,
        limit: usize,
        mut print: impl FnMut(&[RuntimeValue]) -> std::result::Result<(), interpreter::Error>,
    ) -> std::result::Result<Turn, TurnError> {
        self.vm.resume(
            limit,
            Builtin {
                host: Host::Print,
                offset: 0,
                call: (0, 0),
                construct: false,
            },
            |builtin, args, runtime, source| {
                builtin.call(args, &mut print, runtime, source, &mut self.zone)
            },
        )
    }
}
