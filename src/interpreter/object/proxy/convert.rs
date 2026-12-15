// SPDX-License-Identifier: BSD-3-Clause
//! A trap result can itself be a proxy or have getters. The
//! `getOwnPropertyDescriptor` and `ownKeys` checks read such a result in a VM
//! frame first, and then validate the plain copy that frame made.

use super::{Error, Kind, ObjError, ObjectRef, R, Runtime, Site, Trap, Word};
use crate::interpreter::object::{CollectionFunction, HostConstructor, reflect_call};
use crate::interpreter::{ArrayBuiltin, BuiltinFrame, ReflectMethod};

const UNDEFINED: R = R::Scalar(Word::UNDEFINED);
const SITE: Site<'static> = Site {
    offset: 0,
    text: &[],
};

const FIELDS: [&str; 6] = [
    "enumerable",
    "configurable",
    "value",
    "writable",
    "get",
    "set",
];

/// What the frame leaves for the trap that waits for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Converted {
    /// `CreateListFromArrayLike` returns the array itself.
    List,
    /// `ToPropertyDescriptor` defines the property on a holder object.
    Descriptor,
}

/// Whether `object` or one of its prototypes is a proxy. The object space
/// reads nothing from such a prototype, so only a frame can.
fn inherits_proxy(object: &ObjectRef) -> bool {
    let space = &object.0.realm.space;
    let mut id = object.identity();
    loop {
        if matches!(space.proxy_slots(id), Ok(Some(_))) {
            return true;
        }
        match space.get_prototype_of(id) {
            Ok(Some(prototype)) => id = prototype,
            _ => return false,
        }
    }
}

/// Whether `Get(object, name)` needs a script frame.
pub(in crate::interpreter::object) fn runs_script(object: &ObjectRef, name: &str) -> bool {
    let space = &object.0.realm.space;
    let (id, key) = (object.identity(), name.into());
    let needs = |error: &ObjError| {
        matches!(
            error,
            ObjError::ScriptAccessor { .. } | ObjError::UnsupportedProxy
        )
    };
    inherits_proxy(object)
        || space.has_property(id, &key).is_err_and(|e| needs(&e))
        || space.get(id, &key, id).is_err_and(|e| needs(&e))
}

impl Trap {
    /// Whether the `ownKeys` result must be copied before it can be checked.
    /// `CreateListFromArrayLike` comes before the checks on the target.
    pub(super) fn needs_list(&self, result: &R) -> bool {
        matches!(self.kind, Kind::OwnKeys(_))
            && matches!(result, R::Object(list) if !list_is_plain(list))
    }

    /// Whether the descriptor result must be copied. `ToPropertyDescriptor`
    /// follows the target's own lookup, which `check_with` may have to repeat.
    pub(super) fn needs_descriptor(&self, result: &R) -> bool {
        let R::Object(object) = result else {
            return false;
        };
        matches!(self.kind, Kind::Descriptor(_) | Kind::Receiver { .. })
            && (object.is_proxy() || FIELDS.iter().any(|name| runs_script(object, name)))
    }

    /// The plain form of a descriptor trap result.
    pub(super) fn plain_descriptor(&self, result: R) -> Result<R, Error> {
        if !self.needs_descriptor(&result) {
            return Ok(result);
        }
        self.answer_or(|trap| trap.convert(result, Converted::Descriptor))
    }

    /// The value the waiting trap validates once the frame has returned.
    pub(super) fn converted(&self, result: R, how: Converted) -> super::Completion {
        match how {
            Converted::List => Ok(Ok(result)),
            Converted::Descriptor => {
                let runtime = Runtime::new(&self.target.0.realm);
                let args = [self.args[0].clone(), self.args[1].clone()];
                Ok(Ok(reflect_call(
                    ReflectMethod::GetOwnPropertyDescriptor,
                    &args,
                    &runtime,
                    SITE,
                )?))
            }
        }
    }

    /// Suspend this trap behind the frame that copies `result`.
    pub(super) fn convert(self, result: R, how: Converted) -> Result<Error, Error> {
        let realm = self.target.0.realm.clone();
        // Each conversion allocates a function and its argument. `result`,
        // the proxy and the target are rooted, so collect before doing so.
        realm.collect()?;
        let parent = realm.prototypes()?.function_prototype;
        let (name, frame) = match how {
            Converted::List => ("apply", BuiltinFrame::ReflectApply),
            Converted::Descriptor => (
                "defineProperty",
                BuiltinFrame::Reflect(ReflectMethod::DefineProperty),
            ),
        };
        let kind = HostConstructor::Builtin(frame);
        let function = realm
            .dynamic_intrinsic(parent, name, kind)
            .map_err(|_| Error::Heap)?;
        // The VM enters a function's own global before it activates it.
        realm.register_owner(function);
        let function = realm.root(function)?;
        let args = match how {
            Converted::List => {
                let kind = CollectionFunction::BuiltinFrame(BuiltinFrame::Array(ArrayBuiltin::Of));
                let of = realm
                    .function_value(parent, "of", 0, kind)
                    .map_err(|_| Error::Heap)?;
                realm.register_owner(of);
                vec![R::Object(realm.root(of)?), UNDEFINED, result]
            }
            Converted::Descriptor => {
                let holder = realm.space.new_object(None).map_err(|_| Error::Heap)?;
                let holder = R::Object(realm.root(holder)?);
                vec![holder, R::text("d"), result]
            }
        };
        let trap = Trap {
            proxy: self.proxy.clone(),
            target: self.target.clone(),
            kind: Kind::Convert(how),
            args,
            lookup: None,
            then: Some(Box::new(self)),
            checking: None,
            class: false,
        };
        Ok(trap.schedule(function, UNDEFINED, true))
    }
}

/// Whether the `ownKeys` checks can read this array-like without a frame. A
/// missing or unusable element ends the scan, as it ends the check.
fn list_is_plain(list: &ObjectRef) -> bool {
    if !list.ordinary_for_proxy() && !list.has_array_storage() {
        return false;
    }
    if runs_script(list, "length") {
        return false;
    }
    let get = |key: &str| list.get(&key.encode_utf16().collect::<Vec<_>>());
    let count = match get("length") {
        Ok(R::Object(_)) => return false,
        Ok(length) => length.try_to_number().map_or(0, |n| n as usize),
        Err(_) => return true,
    };
    for index in 0..count {
        let key = index.to_string();
        if runs_script(list, &key) {
            return false;
        }
        match get(&key) {
            Ok(item) if item.is_string_like() || matches!(item, R::Symbol(_)) => {}
            _ => return true,
        }
    }
    true
}
