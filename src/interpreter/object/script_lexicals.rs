// SPDX-License-Identifier: BSD-3-Clause
//! Loaded scripts extend a realm's declarative environment. Its null-prototype
//! storage is a protected heap root, never a property of globalThis. The
//! environment itself is an unforgeable TDZ marker until initialization.
use super::*;
use crate::property::Descriptor;

impl Runtime<'_> {
    pub(crate) fn script_loader_enabled(&self) -> bool {
        // The shell always has a global script lexical environment, even
        // when no file loader is available. File access remains controlled
        // separately by `loadable`.
        self.realm.globals.shell.get() || self.realm.globals.session.get()
    }

    fn environment(&self) -> Result<Value, Error> {
        self.realm.prototypes()?.script_lexicals.ok_or(Error::Heap)
    }

    /// Probe without running script. A missing binding, TDZ, accessor or
    /// nullish value takes the full reference path, including diagnostics.
    pub(crate) fn script_data(&self, name: &R, lexicals: bool) -> Result<R, Error> {
        let key = name.key()?;
        let own = |id| {
            self.realm
                .space
                .get_own_property(id, &key)
                .map_err(|_| Error::Heap)
        };
        // Match resolve_reference: only a loadable script consults
        // declarative bindings left by earlier scripts. In a standalone
        // shell script lexical slots have already shadowed this lookup.
        if lexicals {
            let env = self.environment()?;
            if let Some(p) = own(env)? {
                return match p.value() {
                    Some(value) if *value != env => self.realm.load(*value),
                    _ => Ok(Word::UNDEFINED.into()),
                };
            }
        }
        match own(self.realm.prototypes()?.global)?.and_then(|p| p.value().copied()) {
            Some(value) => self.realm.load(value),
            None => Ok(Word::UNDEFINED.into()),
        }
    }

    pub(crate) fn script_binding(&self, name: &R) -> Result<R, Error> {
        let env = self.environment()?;
        if self
            .realm
            .space
            .get_own_property(env, &name.key()?)
            .map_err(|_| Error::Heap)?
            .is_some()
        {
            return self.realm.load(env);
        }
        Ok(Word::UNDEFINED.into())
    }

    /// Declarations are checked before the script starts, so an embedder
    /// sees no source position on these errors.
    fn throw_declaration_error(&self, message: &str, site: Site<'_>) -> Error {
        let error = self.throw_error("SyntaxError", message, site);
        if self.realm.globals.located.get() {
            while self.realm.pending_trace().is_some() {}
        }
        error
    }

    pub(crate) fn validate_lexical(
        &self,
        name: &R,
        conflict: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let key = name.key()?;
        let roots = self.realm.prototypes()?;
        let existing = |id| {
            self.realm
                .space
                .get_own_property(id, &key)
                .map_err(|_| Error::Heap)
        };
        if conflict || existing(self.environment()?)?.is_some() {
            return Err(self.throw_declaration_error(
                &format!("Can't create duplicate variable: '{name}'"),
                site,
            ));
        }
        if existing(roots.global)?.is_some_and(|p| !p.configurable()) {
            return Err(self.throw_declaration_error(
                &format!(
                    "Can't create duplicate variable that shadows a global property: '{name}'"
                ),
                site,
            ));
        }
        Ok(Word::UNDEFINED.into())
    }

    pub(crate) fn define_lexical(
        &self,
        name: &R,
        init: Option<&R>,
        mutable: bool,
    ) -> Result<R, Error> {
        let env = self.environment()?;
        let value = match init {
            Some(value) => self.realm.store(value.clone())?,
            None => env,
        };
        let descriptor = Descriptor::data(Some(value), Some(mutable), Some(false), Some(false));
        self.realm
            .space
            .define_own_property(env, &name.key()?, &descriptor)
            .map_err(|_| Error::Heap)?;
        Ok(Word::UNDEFINED.into())
    }

    pub(crate) fn check_script_binding(
        &self,
        object: &R,
        name: &R,
        write: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let env = self.environment()?;
        if object.object()?.0.id == env {
            let p = self
                .realm
                .space
                .get_own_property(env, &name.key()?)
                .map_err(|_| Error::Heap)?
                .ok_or(Error::Heap)?;
            if p.value() == Some(&env) {
                return Err(self.throw_error(
                    "ReferenceError",
                    &format!("Cannot access '{name}' before initialization."),
                    site,
                ));
            }
            if write && p.writable() == Some(false) {
                return Err(
                    self.throw_type_error("Attempted to assign to readonly property.", site)
                );
            }
        }
        Ok(Word::UNDEFINED.into())
    }
}
