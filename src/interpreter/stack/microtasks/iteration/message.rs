// SPDX-License-Identifier: BSD-3-Clause
//! AggregateError runs ToString(message) before Get(options, "cause").
//! Retain the receiver and options while a conversion getter or call runs.

use super::*;

pub(in super::super) struct Conversion {
    pub(super) message: R,
    pub(super) options: R,
    pub(super) hook: Hook,
}

#[derive(Clone, Copy)]
pub(super) enum Hook {
    Primitive,
    ToString,
    ValueOf,
}

impl Iteration {
    pub(super) fn read_conversion(
        self: Box<Self>,
        tasks: &mut Tasks,
        realm: &Rc<Realm>,
        state: Conversion,
    ) -> Result<(), Error> {
        let runtime = Runtime::new(realm);
        let obj = state.message.object()?;
        let key = match state.hook {
            Hook::Primitive => runtime.well_known_symbol(WellKnown::ToPrimitive)?,
            Hook::ToString => {
                // Object.prototype.toString is a virtual method in this VM.
                if !obj.has("toString".into())? && runtime.inherits_object_prototype(obj)? {
                    let text = match state.message.intrinsic_string() {
                        Ok(Some(text)) => text,
                        Ok(None) => state.message.to_js_string(),
                        Err(Error::SymbolType(message)) => return tasks.fail(realm, message),
                        Err(e) => return Err(e),
                    };
                    return self.message(tasks, realm, state.options, text);
                }
                R::text("toString")
            }
            Hook::ValueOf => R::text("valueOf"),
        };
        let method = state.message.get(&key);
        self.read(tasks, realm, method, Phase::MessageMethod(state))
    }

    pub(super) fn invoke_conversion(
        self: Box<Self>,
        tasks: &mut Tasks,
        realm: &Rc<Realm>,
        state: Conversion,
        method: R,
    ) -> Result<(), Error> {
        if !callable(&method) {
            if matches!(state.hook, Hook::Primitive)
                && !method.as_scalar().is_some_and(Word::is_undefined_or_null)
            {
                return tasks.fail(
                    realm,
                    "Symbol.toPrimitive is not a function, undefined, or null",
                );
            }
            return self.next_hook(tasks, realm, state);
        }
        let args = if matches!(state.hook, Hook::Primitive) {
            vec![R::text("string")]
        } else {
            vec![]
        };
        tasks.call(
            method,
            state.message.clone(),
            args,
            After::Iterate(self, Phase::MessageResult(state)),
        );
        Ok(())
    }

    pub(super) fn converted(
        self: Box<Self>,
        tasks: &mut Tasks,
        realm: &Rc<Realm>,
        state: Conversion,
        value: R,
    ) -> Result<(), Error> {
        if matches!(value, R::Object(_)) {
            if matches!(state.hook, Hook::Primitive) {
                return tasks.fail(realm, "Symbol.toPrimitive returned an object");
            }
            return self.next_hook(tasks, realm, state);
        }
        self.message(tasks, realm, state.options, value)
    }

    fn next_hook(
        self: Box<Self>,
        tasks: &mut Tasks,
        realm: &Rc<Realm>,
        mut state: Conversion,
    ) -> Result<(), Error> {
        state.hook = match state.hook {
            Hook::Primitive => Hook::ToString,
            Hook::ToString => Hook::ValueOf,
            Hook::ValueOf => return tasks.fail(realm, "No default value"),
        };
        self.read_conversion(tasks, realm, state)
    }

    pub(super) fn message(
        self: Box<Self>,
        tasks: &mut Tasks,
        realm: &Rc<Realm>,
        options: R,
        value: R,
    ) -> Result<(), Error> {
        if value.is_symbol() {
            return tasks.fail(realm, "Cannot convert a symbol to a string");
        }
        realm.define_data(
            &self.target,
            R::text("message"),
            value.to_js_string(),
            METHOD_ATTRIBUTES,
            0,
        )?;
        self.cause(tasks, realm, options)
    }
}
