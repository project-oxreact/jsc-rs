// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit Source/JavaScriptCore/runtime/ProxyObject.cpp.
// See ../../WEBKIT-LICENSES.

use super::{Completion, Error, Kind, ObjectRef, PropertyKey, R, Runtime, Trap, unsupported};
use crate::interpreter::object::ObjectMethod;
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Keys {
    All,
    Names,
    Symbols,
    Enumerable,
}

impl ObjectRef {
    pub(in crate::interpreter::object) fn proxy_object_method(
        &self,
        method: ObjectMethod,
    ) -> Result<R, Error> {
        self.proxy_keys(match method {
            ObjectMethod::Keys => Keys::Enumerable,
            ObjectMethod::GetOwnPropertyNames => Keys::Names,
            ObjectMethod::GetOwnPropertySymbols => Keys::Symbols,
            _ => return Err(unsupported()),
        })
    }

    pub(super) fn proxy_keys(&self, keys: Keys) -> Result<R, Error> {
        let target = self.prepare(Kind::OwnKeys(keys), vec![], true)?;
        self.check_filter(keys)?;
        keys.filter(&target, target.visible_keys()?)
    }

    fn check_filter(&self, keys: Keys) -> Result<(), Error> {
        if keys == Keys::Enumerable {
            let (_, handler) = self.live_slots()?;
            if self
                .0
                .realm
                .space
                .has_property(handler, &"getOwnPropertyDescriptor".into())
                .map_err(|_| Error::Heap)?
            {
                return Err(unsupported());
            }
        }
        Ok(())
    }

    fn visible_keys(&self) -> Result<Vec<PropertyKey>, Error> {
        Ok(self.0.realm.script_keys(self.own_keys()?))
    }
}

impl Keys {
    fn filter(self, target: &ObjectRef, keys: Vec<PropertyKey>) -> Result<R, Error> {
        let realm = &target.0.realm;
        let mut values = Vec::new();
        for key in keys {
            let symbol = matches!(key, PropertyKey::Symbol(_));
            let keep = match self {
                Self::All => true,
                Self::Names => !symbol,
                Self::Symbols => symbol,
                Self::Enumerable => {
                    !symbol
                        && realm
                            .space
                            .get_own_property(target.identity(), &key)
                            .map_err(|_| Error::Heap)?
                            .is_some_and(|p| p.enumerable())
                }
            };
            if keep {
                values.push(target.key_value(key)?);
            }
        }
        Runtime::new(realm).array(values)
    }
}

impl Trap {
    pub(super) fn finish_keys(
        &self,
        keys: Keys,
        result: R,
        budget: &mut usize,
        offset: usize,
    ) -> Completion {
        let R::Object(list) = result else {
            return self.fail("Proxy handler's 'ownKeys' method must return an object");
        };
        if !list.ordinary_for_proxy() && !list.has_array_storage() {
            return Err(unsupported());
        }
        // The result is array-like, not necessarily iterable. Reads requiring
        // another script frame need a continuation of their own.
        let read = |key: &str| {
            list.get(&key.encode_utf16().collect::<Vec<_>>())
                .map_err(|_| unsupported())
        };
        let length = read("length")?;
        if matches!(length, R::Object(_)) {
            return Err(unsupported());
        }
        let count = match length.try_to_number() {
            Ok(n) => n as usize,
            Err(Error::BigIntType(msg) | Error::SymbolType(msg)) => return self.fail(msg),
            Err(error) => return Err(error),
        };
        let mut names = HashSet::new();
        let mut ordered = Vec::new();
        for index in 0..count {
            *budget = budget.checked_sub(1).ok_or(Error::BudgetExceeded(offset))?;
            let item = read(&index.to_string())?;
            if !item.is_string_like() && !matches!(item, R::Symbol(_)) {
                return self.fail("Proxy handler's 'ownKeys' method must return an array-like object containing only Strings and Symbols");
            }
            let key = item.key()?;
            if !names.insert(key.clone()) {
                return self.fail(
                    "Proxy handler's 'ownKeys' trap result must not contain any duplicate names",
                );
            }
            ordered.push(key);
        }
        let extensible = self.extensible()?;
        let space = &self.target.0.realm.space;
        for key in self.target.visible_keys()? {
            if names.remove(&key) {
                continue;
            }
            let property = space
                .get_own_property(self.target.identity(), &key)
                .map_err(|_| Error::Heap)?
                .ok_or(Error::Heap)?;
            if !property.configurable() || !extensible {
                let name = match self.target.key_value(key)? {
                    R::Symbol(s) => s.symbol_description().unwrap_or_default(),
                    R::String(text) => text,
                    _ => return Err(Error::Heap),
                };
                let prefix = if property.configurable() {
                    "non-extensible 'target' has configurable"
                } else {
                    "'target' has the non-configurable"
                };
                return self.fail(&format!("Proxy object's {prefix} property '{}' that was not in the result from the 'ownKeys' trap",String::from_utf16_lossy(&name)));
            }
        }
        if !extensible && !names.is_empty() {
            return self.fail("Proxy handler's 'ownKeys' method returned a key that was not present in its non-extensible target");
        }
        // Object.keys reads descriptors after the trap, which may have
        // changed the handler or revoked the proxy.
        if ordered.iter().any(|key| key.as_string().is_some()) {
            match self.proxy.check_filter(keys) {
                Err(Error::Property) => return Ok(Err(self.target.0.realm.property_error()?)),
                result => result?,
            }
        }
        Ok(Ok(keys.filter(&self.target, ordered)?))
    }
}
