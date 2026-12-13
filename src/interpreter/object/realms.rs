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
    current: Cell<usize>,
    suspended: RefCell<Vec<LocalState>>,
    pub(super) initializing: Cell<bool>,
    pub(super) roots: RefCell<Vec<Prototypes>>,
    owners: RefCell<HashMap<Value, usize>>,
}

#[derive(Default)]
struct LocalState {
    regexp: regex_legacy::LegacyRegExpState,
    random: Option<weak_random::WeakRandom>,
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
        self.globals
            .suspended
            .borrow_mut()
            .push(LocalState::default());
        let mut owners = self.globals.owners.borrow_mut();
        for &value in self.host_constructors.borrow().keys() {
            owners.entry(value).or_insert(index);
        }
        Ok(roots)
    }

    pub(in crate::interpreter) fn current_global(&self) -> usize {
        self.globals.current.get()
    }

    pub(in crate::interpreter) fn intrinsic_global(&self, object: &ObjectRef) -> Option<usize> {
        self.globals
            .owners
            .borrow()
            .get(&object.identity())
            .copied()
    }

    // The interpreter enters the callee before allocating its receiver,
    // arguments or promise. Each resume selects the saved activation again.
    pub(in crate::interpreter) fn enter_global(&self, index: usize) {
        let previous = self.globals.current.replace(index);
        if previous == index {
            return;
        }
        self.prototypes
            .set(Some(self.globals.roots.borrow()[index]));
        let mut states = self.globals.suspended.borrow_mut();
        states[previous] = LocalState {
            regexp: self.legacy_regexp.take(),
            random: self.weak_random.take(),
        };
        let next = std::mem::take(&mut states[index]);
        self.legacy_regexp.replace(next.regexp);
        self.weak_random.set(next.random);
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
