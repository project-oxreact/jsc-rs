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
        roots: &mut Prototypes,
    ) -> Result<(), ObjError> {
        if self.globals.shell.get() {
            self.install_constructors(roots)?;
            roots.buffers = Some(self.install_buffers(roots)?);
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

    // Direct calls can be statically lowered. Property reads through a
    // different global need actual function objects with stable identities.
    fn install_constructors(self: &Rc<Self>, roots: &Prototypes) -> Result<(), ObjError> {
        let define = |owner: Value, name: &str, value: Value, mutable: bool| {
            self.space.define_own_property(
                owner,
                &name.into(),
                &Descriptor::data(Some(value), Some(mutable), Some(false), Some(mutable)),
            )
        };
        for (name, prototype, kind) in [
            ("Object", roots.object, HostConstructor::Object),
            (
                "Map",
                roots.map,
                HostConstructor::Collection(CollectionKind::Map),
            ),
            (
                "Set",
                roots.set,
                HostConstructor::Collection(CollectionKind::Set),
            ),
        ] {
            let function = self.dynamic_intrinsic(roots.function_prototype, name, kind)?;
            define(roots.global, name, function, true)?;
            define(function, "prototype", prototype, false)?;
            define(prototype, "constructor", function, true)?;
            if kind == HostConstructor::Object {
                for key in [
                    "getPrototypeOf",
                    "setPrototypeOf",
                    "create",
                    "keys",
                    "getOwnPropertyNames",
                    "getOwnPropertySymbols",
                    "getOwnPropertyDescriptor",
                    "hasOwn",
                    "is",
                    "freeze",
                    "seal",
                    "preventExtensions",
                    "isFrozen",
                    "isSealed",
                    "isExtensible",
                ] {
                    let method = ObjectMethod::from_name(key).ok_or(ObjError::NotCallable)?;
                    let value = self.dynamic_intrinsic(
                        roots.function_prototype,
                        key,
                        HostConstructor::ObjectMethod(method),
                    )?;
                    define(function, key, value, true)?;
                }
            }
        }
        define(roots.global, "Symbol", roots.symbol, true)?;
        for (index, name) in ERROR_NAMES.into_iter().enumerate() {
            let constructor = roots.error_constructors[index];
            let parent = if index == 0 {
                roots.function_prototype
            } else {
                roots.error_constructors[0]
            };
            self.space.set_prototype_of(constructor, Some(parent))?;
            define(roots.global, name, constructor, true)?;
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
        for &value in self
            .host_constructors
            .borrow()
            .keys()
            .chain(self.collection_functions.borrow().keys())
        {
            if let std::collections::hash_map::Entry::Vacant(entry) = owners.entry(value) {
                entry.insert(index);
                if self.globals.shell.get()
                    && value != roots.function_prototype
                    // Some virtual methods do not yet implement their own
                    // name and length. Do not inherit the empty defaults.
                    && (value == roots.symbol || self.host_constructors.borrow().contains_key(&value))
                    && self
                        .space
                        .get_prototype_of(value)
                        .map_err(|_| Error::Heap)?
                        == Some(roots.object)
                {
                    self.space
                        .set_prototype_of(value, Some(roots.function_prototype))
                        .map_err(|_| Error::Heap)?;
                }
            }
        }
        for constructor in roots.error_constructors {
            owners.insert(constructor, index);
        }
        Ok(roots)
    }

    pub(super) fn register_owner(&self, id: Value) {
        let global = if self.globals.initializing.get() {
            self.globals.roots.borrow().len()
        } else {
            self.current_global()
        };
        self.globals.owners.borrow_mut().insert(id, global);
    }

    pub(super) fn prune_owners(&self) {
        let vm = self.space.vm();
        self.globals
            .owners
            .borrow_mut()
            .retain(|id, _| vm.is_live(*id).unwrap_or(true));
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

    // When new.target.prototype is not an object, GetPrototypeFromConstructor
    // falls back to the intrinsic in new.target's realm, even under Reflect.
    pub(super) fn constructor_roots(&self, target: &R) -> Result<Prototypes, Error> {
        let object = target.object()?;
        let owner = object
            .callback_info()
            .map(|c| c.global)
            .or_else(|| self.intrinsic_global(object))
            .ok_or(Error::Unsupported {
                offset: 0,
                opcode: "constructor realm",
            })?;
        Ok(self.globals.roots.borrow()[owner])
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
