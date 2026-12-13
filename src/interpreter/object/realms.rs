// SPDX-License-Identifier: BSD-3-Clause
//! All globals in one execution use the same object space and symbol registry.
//! The heap protects their intrinsic graphs until the execution is released.
//! Store handles here so a global referring to itself never owns the VM.
use super::*;
use crate::property::Descriptor;
use prototypes::Prototypes;

const MAX_GLOBALS: usize = 32;
const GLOBAL_COST: usize = 256;

#[derive(Default)]
pub(super) struct Globals {
    shell: Cell<bool>,
    pub(super) initializing: Cell<bool>,
    pub(super) roots: RefCell<Vec<Prototypes>>,
    owners: RefCell<HashMap<Value, usize>>,
}

impl Realm {
    pub(in crate::interpreter) fn enable_shell(&self, shell: bool) {
        self.globals.shell.set(shell);
    }

    pub(super) fn install_shell_globals(
        self: &Rc<Self>,
        roots: &Prototypes,
    ) -> Result<(), ObjError> {
        if self.globals.shell.get() {
            let name = "createGlobalObject";
            let function = self.dynamic_intrinsic(
                roots.function_prototype,
                name,
                HostConstructor::CreateGlobalObject,
            )?;
            for (key, value) in [
                (name, function),
                ("print", roots.print),
                ("drainMicrotasks", roots.drain),
            ] {
                self.space.define_own_property(
                    roots.global,
                    &key.into(),
                    &Descriptor::data(Some(value), Some(true), Some(false), Some(true)),
                )?;
            }
        }
        Ok(())
    }

    pub(super) fn build_global(self: &Rc<Self>) -> Result<Prototypes, Error> {
        self.globals.initializing.set(true);
        let result = self.init_prototypes();
        self.globals.initializing.set(false);
        let roots = result.map_err(|_| Error::Heap)?;
        let mut all = self.globals.roots.borrow_mut();
        let index = all.len();
        all.push(roots);
        let mut owners = self.globals.owners.borrow_mut();
        for &value in self.host_constructors.borrow().keys() {
            owners.entry(value).or_insert(index);
        }
        Ok(roots)
    }

    pub(in crate::interpreter) fn foreign_intrinsic(&self, value: &R) -> bool {
        value.object().is_ok_and(|object| {
            self.globals
                .owners
                .borrow()
                .get(&object.identity())
                .is_some_and(|&id| id != 0)
        })
    }

    pub(in crate::interpreter) fn create_global(
        self: &Rc<Self>,
        budget: &mut usize,
        offset: usize,
    ) -> Result<R, Error> {
        if !self.globals.shell.get() || self.globals.roots.borrow().len() >= MAX_GLOBALS {
            return Err(Error::Unsupported {
                offset,
                opcode: "shell global limit",
            });
        }
        *budget = budget
            .checked_sub(GLOBAL_COST)
            .ok_or(Error::BudgetExceeded(offset))?;
        self.collect()?;
        self.load(self.build_global()?.global)
    }
}
