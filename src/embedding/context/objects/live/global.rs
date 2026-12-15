// SPDX-License-Identifier: BSD-3-Clause
//! Contexts whose global object has a C class (`JSGlobalContextCreate`).
//!
//! The engine's global object stays ordinary. A second token, the instance,
//! is what the class's callbacks receive and stands for that plain object. The
//! token `JSContextGetGlobalObject` returns behaves as a class instance in
//! front of it. Scripts see the global object through the same proxy as they
//! see an instance of a class which changes property operations.

use super::*;
use crate::embedding::context::private::{ClassChain, static_callback};
use crate::embedding::ffi::{ClassHook, DONT_DELETE, DONT_ENUM, READ_ONLY};
use crate::interpreter::WellKnown;

/// The values the engine takes from the context to set up its global object.
struct Setup {
    global: usize,
    instance: usize,
    prototype: Option<usize>,
    // Static functions of classes without an automatic prototype.
    functions: Vec<(Arc<[u16]>, u32, Option<usize>)>,
    name: Arc<[u16]>,
    unlisted: Vec<Vec<u16>>,
    listed: Vec<Vec<u16>>,
    has_instance: usize,
    to_primitive: Option<usize>,
    handler: usize,
}

impl OpaqueJSContext {
    /// Give the global object of a new context the class behind `chain`. The
    /// class's hooks must be prepared. Returns the instance token.
    pub(in crate::embedding) fn install_class_global(
        &self,
        chain: &ClassChain,
    ) -> Result<usize, Failure> {
        let global = self.global_object().ok_or(Failure::Execution)?;
        let derived = chain.first().ok_or(Failure::Execution)?;
        let prototype = self
            .class_prototype(derived.identity())
            .ok_or(Failure::Execution)?;
        let mut functions = Vec::new();
        for (index, class) in chain.iter().enumerate() {
            if class.automatic_prototype {
                continue;
            }
            for function in &class.spec.static_functions {
                if functions
                    .iter()
                    .any(|(name, ..): &(Arc<[u16]>, _, _)| **name == *function.name)
                {
                    continue;
                }
                let callback = static_callback(&chain[index..], &function.name);
                let token = match callback {
                    Some(_) => Some(self.make_function(Some(&function.name), callback)?),
                    None => None,
                };
                functions.push((Arc::from(&*function.name), function.attributes, token));
            }
        }
        let cached = |hook| self.cached_class_hook(hook).ok_or(Failure::Execution);
        let converts = chain.iter().any(|c| c.spec.convert_to_type.is_some());
        let name = Some(&*derived.spec.name)
            .filter(|name| !name.is_empty())
            .map_or_else(|| "CallbackObject".encode_utf16().collect(), Arc::from);
        let setup = Setup {
            global,
            instance: self
                .make_global_instance(global, chain)
                .ok_or(Failure::Execution)?,
            prototype,
            functions,
            name,
            unlisted: crate::embedding::ffi::unlisted(chain)
                .map(<[u16]>::to_vec)
                .collect(),
            listed: crate::embedding::ffi::listed(chain)
                .map(<[u16]>::to_vec)
                .collect(),
            has_instance: cached(ClassHook::HasInstance)?,
            to_primitive: converts
                .then(|| cached(ClassHook::ToPrimitive))
                .transpose()?,
            handler: cached(ClassHook::Handler)?,
        };
        let instance = setup.instance;
        self.on_object(self.id, global, move |ctx, session, object| {
            ctx.set_up_global(session, &object, setup)
        })?;
        self.adopt_class(global, chain, instance)
            .ok_or(Failure::Execution)?;
        Ok(instance)
    }

    fn set_up_global(
        &self,
        session: &mut Persistent,
        object: &ObjectRef,
        setup: Setup,
    ) -> Result<(), Failure> {
        if let Some(prototype) = setup.prototype {
            let RuntimeValue::Object(parent) = self.import(session, prototype)? else {
                return Err(Failure::Execution);
            };
            object
                .embedding_prototype(Some(&parent))
                .map_err(|_| Failure::Execution)?;
        }
        for (name, attributes, token) in setup.functions {
            let value = match token {
                Some(token) => self.import(session, token)?,
                None => ValueBits::UNDEFINED.into(),
            };
            let key = || PropertyKey::string(name.as_ref());
            object
                .embedding_define(key(), value, (true, attributes & DONT_ENUM == 0, true))
                .map_err(|_| Failure::Execution)?;
            object
                .embedding_class_function(
                    key(),
                    attributes & READ_ONLY != 0,
                    attributes & DONT_ENUM != 0,
                    attributes & DONT_DELETE != 0,
                    token.is_none(),
                )
                .map_err(|_| Failure::Execution)?;
        }
        let hidden = |symbol, value| {
            let key = object
                .embedding_well_known(symbol)
                .map_err(|_| Failure::Execution)?;
            object
                .embedding_define(key, value, (false, false, true))
                .map_err(|_| Failure::Execution)
        };
        hidden(WellKnown::ToStringTag, RuntimeValue::String(setup.name))?;
        let has_instance = self.import(session, setup.has_instance)?;
        let unlisted: Vec<&[u16]> = setup.unlisted.iter().map(Vec::as_slice).collect();
        let listed: Vec<&[u16]> = setup.listed.iter().map(Vec::as_slice).collect();
        object
            .embedding_mark_class(&has_instance, &unlisted, &listed)
            .map_err(|_| Failure::Execution)?;
        if let Some(token) = setup.to_primitive {
            hidden(WellKnown::ToPrimitive, self.import(session, token)?)?;
        }
        let RuntimeValue::Object(handler) = self.import(session, setup.handler)? else {
            return Err(Failure::Execution);
        };
        let RuntimeValue::Object(view) = object
            .embedding_proxy(&handler)
            .map_err(|_| Failure::Execution)?
        else {
            return Err(Failure::Execution);
        };
        // Handles: the instance stands for the plain object, and the global
        // token for what scripts see.
        self.bind(
            session,
            setup.instance,
            RuntimeValue::Object(object.clone()),
        );
        self.bind(session, setup.global, RuntimeValue::Object(view.clone()));
        object
            .embedding_global_view(&view)
            .map_err(|_| Failure::Execution)?;
        let mut values = self.values.lock().map_err(|_| Failure::Execution)?;
        mutation::edit(&mut values, setup.instance)
            .ok_or(Failure::Execution)?
            .live_owner = Some(self.id);
        Ok(())
    }
}
