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

    /// Fast global identifier read (`ScriptLexicals` -> `globalThis` prototype
    /// chain). Returns `Ok(None)` only when a `Proxy` is encountered in the
    /// global prototype chain so the caller can fall back to the full VM
    /// `HasProperty` + `Get` sequence.
    pub(crate) fn try_read_global(
        &self,
        name: &R,
        check_lexical: bool,
        typeof_: bool,
        site: Site<'_>,
    ) -> Result<Option<R>, Error> {
        if let R::String(units) = name {
            thread_local! {
                static KEY_SCRATCH: std::cell::RefCell<PropertyKey> =
                    const { std::cell::RefCell::new(PropertyKey::String(Vec::new())) };
            }
            return KEY_SCRATCH.with(|cell| {
                let Ok(mut scratch) = cell.try_borrow_mut() else {
                    return self.try_read_global_key(
                        name,
                        &name.key()?,
                        check_lexical,
                        typeof_,
                        site,
                    );
                };
                if let PropertyKey::String(buf) = &mut *scratch {
                    buf.clear();
                    buf.extend_from_slice(units);
                }
                self.try_read_global_key(name, &scratch, check_lexical, typeof_, site)
            });
        }
        let key = name.key()?;
        self.try_read_global_key(name, &key, check_lexical, typeof_, site)
    }

    fn try_read_global_key(
        &self,
        name: &R,
        key: &PropertyKey,
        check_lexical: bool,
        typeof_: bool,
        site: Site<'_>,
    ) -> Result<Option<R>, Error> {
        let roots = self.realm.prototypes()?;
        let space = &self.realm.space;
        if check_lexical
            && let Some(env) = roots.script_lexicals
            && let Some(p) = space.get_own_property(env, key).map_err(|_| Error::Heap)?
        {
            if p.value() == Some(&env) {
                return Err(self.throw_error(
                    "ReferenceError",
                    &format!("Cannot access '{name}' before initialization."),
                    site,
                ));
            }
            if let Some(&value) = p.value() {
                return self.realm.load(value).map(Some);
            }
        }
        let global = roots.global;
        // A C class of the global object stands in front of its properties,
        // except for the variables which scripts declared. The reference
        // reads those from their own storage.
        if self.realm.globals.view.get().is_some() {
            return match space
                .get_own_property(global, key)
                .map_err(|_| Error::Heap)?
            {
                Some(crate::property::Property::Data {
                    value,
                    configurable: false,
                    ..
                }) => self.realm.load(value).map(Some),
                _ => Ok(None),
            };
        }
        let mut current = Some(global);
        while let Some(obj) = current {
            if space.proxy_slots(obj).map_err(|_| Error::Heap)?.is_some() {
                return Ok(None);
            }
            if let Some(prop) = space.get_own_property(obj, key).map_err(|_| Error::Heap)? {
                return match prop {
                    crate::property::Property::Data { value, .. } => {
                        self.realm.load(value).map(Some)
                    }
                    crate::property::Property::Accessor { get, .. } => {
                        if get == Value::UNDEFINED {
                            Ok(Some(Word::UNDEFINED.into()))
                        } else {
                            Err(Error::Accessor(Box::new(
                                crate::interpreter::AccessorCall {
                                    function: self.realm.root(get)?,
                                    receiver: R::Object(self.realm.root(global)?),
                                    argument: None,
                                    reflect: true,
                                    proxy: None,
                                    replay: None,
                                },
                            )))
                        }
                    }
                };
            }
            current = space.get_prototype_of(obj).map_err(|_| Error::Heap)?;
        }
        if typeof_ {
            Ok(Some(Word::UNDEFINED.into()))
        } else {
            Err(self.throw_error(
                "ReferenceError",
                &format!("Can't find variable: {name}"),
                site,
            ))
        }
    }
}

#[cfg(feature = "baseline-jit")]
impl Realm {
    pub(in crate::interpreter) fn plain_global_host(
        self: &Rc<Self>,
        key: &PropertyKey,
        lexical: bool,
    ) -> Option<(u32, R)> {
        let roots = self.prototypes().ok()?;
        if lexical
            && let Some(env) = roots.script_lexicals
            && self.space.get_own_property(env, key).ok()?.is_some()
        {
            return None;
        }
        // A C global class can intercept a read even when the backing
        // global still owns the previous callback. Use normal dispatch
        // so each lookup observes the current hook and its side effects.
        if self.globals.view.get().is_some() {
            return None;
        }
        let value = self.space.get_own_property(roots.global, key).ok()??;
        let cell = *value.value()?;
        let HostConstructor::Embedded {
            id, callable: true, ..
        } = *self.host_constructors.borrow().get(&cell)?
        else {
            return None;
        };
        if self.resolve_host(id).is_some() {
            return None;
        }
        // C handles may already root this exact function. Borrow that
        // protection without extending its lifetime across requests.
        if let Some(root) = self.last_embedded.borrow().upgrade()
            && root.id == cell
        {
            return Some((id, R::Object(ObjectRef(root))));
        }
        Some((id, R::Object(self.root(cell).ok()?)))
    }
}
