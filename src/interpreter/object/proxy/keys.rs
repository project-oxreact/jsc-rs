// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit Source/JavaScriptCore/runtime/ProxyObject.cpp.
// See ../../WEBKIT-LICENSES.

use super::{Completion, Error, Kind, ObjectRef, PropertyKey, R, Runtime, Trap, unsupported};
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Keys {
    All,
    Names,
    Symbols,
}

impl ObjectRef {
    pub(crate) fn proxy_snapshot(&self, strings_only: bool) -> Result<R, Error> {
        self.proxy_keys(if strings_only { Keys::Names } else { Keys::All })
    }

    pub(super) fn proxy_keys(&self, keys: Keys) -> Result<R, Error> {
        let mut current = self.clone();
        for _ in 0..super::MAX_PROXY_CHAIN {
            let target = current.prepare(Kind::OwnKeys(keys), vec![], true)?;
            if !target.is_proxy() {
                return keys.filter(&target, target.visible_keys()?);
            }
            current = target;
        }
        Err(Error::StackOverflow)
    }

    pub(super) fn visible_keys(&self) -> Result<Vec<PropertyKey>, Error> {
        let mut keys = self.own_keys()?;
        if let Some(length) = self.typed_array_length() {
            let length = usize::try_from(length).unwrap_or(usize::MAX);
            for index in (0..length).rev() {
                keys.insert(0, PropertyKey::from(index.to_string()));
            }
        }
        Ok(self.0.realm.script_keys(keys))
    }
}

impl Keys {
    pub(super) fn filter(self, target: &ObjectRef, keys: Vec<PropertyKey>) -> Result<R, Error> {
        let realm = &target.0.realm;
        let mut values = Vec::new();
        for key in keys {
            let symbol = matches!(key, PropertyKey::Symbol(_));
            let keep = match self {
                Self::All => true,
                Self::Names => !symbol,
                Self::Symbols => symbol,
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
        // A C class lists its names whether or not the object can be extended.
        if self.is_class() {
            return Ok(Ok(keys.filter(&self.target, ordered)?));
        }
        // The list was converted before the target could run its own traps.
        if self.target.is_proxy() {
            let values = ordered
                .iter()
                .map(|key| self.target.key_value(key.clone()))
                .collect::<Result<Vec<_>, _>>()?;
            self.hold(Runtime::new(&self.target.0.realm).array(values)?);
        }
        let extensible = self.extensible()?;
        let space = &self.target.0.realm.space;
        let proxy = self.target.is_proxy();
        let keys_of_target = if proxy {
            self.target_keys()?
        } else {
            self.target.visible_keys()?
        };
        // A proxy target reports every descriptor before any check throws.
        let mut missing = Vec::new();
        for key in keys_of_target {
            let found = names.remove(&key);
            // A C class describes its static function as configurable, and
            // describing it runs a script's getter placed there.
            let named = !proxy
                && space
                    .class_function(self.target.identity(), &key)
                    .map_err(|_| Error::Heap)?
                    .is_some();
            if named {
                self.target
                    .0
                    .realm
                    .class_current(self.target.identity(), &key)?;
            }
            if found && !proxy {
                continue;
            }
            let configurable = if named {
                true
            } else if proxy {
                self.target_property(self.target.key_value(key.clone())?)?
                    .is_none_or(|p| p.configurable())
            } else {
                space
                    .get_own_property(self.target.identity(), &key)
                    .map_err(|error| super::forwarded(&self.target.0.realm, error))?
                    .ok_or(Error::Heap)?
                    .configurable()
            };
            if !found && (!configurable || !extensible) {
                missing.push((key, configurable));
            }
        }
        missing.sort_by_key(|(_, configurable)| *configurable);
        if let Some((key, configurable)) = missing.into_iter().next() {
            let name = match self.target.key_value(key)? {
                R::Symbol(s) => s.symbol_description()?.unwrap_or_default(),
                R::String(text) => text,
                _ => return Err(Error::Heap),
            };
            let prefix = if configurable {
                "non-extensible 'target' has configurable"
            } else {
                "'target' has the non-configurable"
            };
            return self.fail(&format!("Proxy object's {prefix} property '{}' that was not in the result from the 'ownKeys' trap",String::from_utf16_lossy(&name)));
        }
        if !extensible && !names.is_empty() {
            return self.fail("Proxy handler's 'ownKeys' method returned a key that was not present in its non-extensible target");
        }
        Ok(Ok(keys.filter(&self.target, ordered)?))
    }
}
