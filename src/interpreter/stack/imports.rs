// SPDX-License-Identifier: BSD-3-Clause
//! Dynamic modules append code to the existing VM just like eval. Their
//! instantiation frame has no caller scope and shares the realm and budget.
use super::*;
use crate::modules::{Error as LinkError, Evaluation, LoadError};

pub(super) fn synchronous_result(value: RuntimeValue) -> Result<RuntimeValue, Error> {
    match value.object()?.module_evaluation()? {
        Evaluation::Fulfilled(namespace) => Ok(namespace),
        Evaluation::Rejected(value) => Err(Error::Thrown { offset: 0, value }),
        Evaluation::Pending => Err(Error::Heap),
    }
}

impl<'a, B: Copy> Stack<'a, B> {
    pub(super) fn load_import(
        &mut self,
        main: &Block<B>,
        realm: &Rc<Realm>,
        dynamic: &mut dynamic::Dynamic<B>,
        functions: &mut Vec<Code<'a, B>>,
        available: &mut usize,
    ) -> Result<(), Error> {
        let (key, target) = self.tasks.loading.take().ok_or(Error::Heap)?;
        let (loader, parent) = match main.module_plan.as_deref() {
            // Only the defining script's global scope is visible, never
            // the local scope of the function requesting this import.
            Some(ModulePlan::Script(loader)) => (
                loader,
                Some(Link {
                    frame: 0,
                    version: self.frame(0).version,
                }),
            ),
            Some(ModulePlan::Graph {
                loader: Some(loader),
                ..
            }) => (loader, None),
            _ => return Err(Error::Heap),
        };
        let graph = self.tasks.modules.as_mut().ok_or(Error::Heap)?;
        let ordinary = key.strip_prefix('d').unwrap_or(&key);
        if let Some(regular) = key.strip_prefix('d') {
            if graph.registry.instances.contains_key(regular) {
                graph.install_phase(regular, &mut self.budget)?;
                return self.tasks.request_module(realm, key, target);
            }
            if let Some(reason) = graph
                .registry
                .failures
                .get(regular)
                .or_else(|| graph.registry.syntax_errors.get(regular))
                .cloned()
            {
                return self.tasks.settle(realm, target, true, reason);
            }
        }
        let loaded = match loader(ordinary, &graph.registry, functions.len(), &mut self.budget) {
            Ok(unit) => unit,
            Err(LoadError::Cached(reason)) => {
                graph
                    .registry
                    .failures
                    .insert(ordinary.into(), reason.clone());
                return self.tasks.settle(realm, target, true, reason);
            }
            Err(LoadError::Budget) => return Err(Error::BudgetExceeded(0)),
            Err(LoadError::Link(LinkError::Limit)) => {
                return Err(Error::Unsupported {
                    offset: 0,
                    opcode: "dynamic module graph limit",
                });
            }
            Err(LoadError::Link(LinkError::Compile { .. } | LinkError::AsyncRequired { .. })) => {
                return Err(Error::Unsupported {
                    offset: 0,
                    opcode: "dynamic module compilation",
                });
            }
            Err(LoadError::Link(error)) => {
                let class = match error {
                    LinkError::MissingModule { .. } => "Error",
                    LinkError::Wasm { class, .. } => class,
                    LinkError::InvalidSpecifier(_) | LinkError::UnsupportedRequest { .. } => {
                        "TypeError"
                    }
                    _ => "SyntaxError",
                };
                let message = match &error {
                    LinkError::Json { message, .. } | LinkError::Wasm { message, .. } => {
                        message.clone()
                    }
                    _ => error.to_string(),
                };
                let reason = realm.exception(class, RuntimeValue::text(&message))?;
                use crate::modules::ModuleType;
                let syntax_key = match &error {
                    LinkError::Json { module, .. } => Some(ModuleType::Json.key(module)),
                    LinkError::Parse { module, .. } => Some(ModuleType::JavaScript.key(module)),
                    _ => None,
                };
                if let Some(id) = syntax_key {
                    graph.registry.syntax_errors.insert(id, reason.clone());
                }
                // A missing entry is an arbitrary user-supplied key. Only
                // retain failures for IDs in the bounded source map.
                if !matches!(error, LinkError::MissingModule { referrer: None, .. }) {
                    graph
                        .registry
                        .failures
                        .insert(ordinary.into(), reason.clone());
                }
                return self.tasks.settle(realm, target, true, reason);
            }
        };
        let block = dynamic.install_import(loaded, functions, &mut self.budget)?;
        let frame = Activation::new(block, &[], *available, parent)?;
        *available -= frame.registers.len();
        self.tasks.installing = Some((key, target));
        self.push(frame);
        Ok(())
    }
}

impl<'a, B: Copy> Stack<'a, B> {
    pub(super) fn evaluate_deferred(
        &mut self,
        offset: usize,
        body: usize,
        functions: &[Code<'a, B>],
        realm: &Rc<Realm>,
        available: &mut usize,
    ) -> Result<(), Error> {
        let (chain, function) = match self.tasks.modules.as_mut().ok_or(Error::Heap)?.inline_body(
            body,
            realm,
            &mut self.budget,
        ) {
            Ok(pair) => pair,
            Err(Error::Thrown { value, .. }) => return self.raise(available, offset, value),
            Err(error) => return Err(error),
        };
        let id = *chain.last().ok_or(Error::Heap)?;
        let caller = self.last_mut().ok_or(Error::Heap)?;
        caller.pc = offset;
        caller.call_site = offset;
        caller.dst = Destination::Discard;
        let info = function.object()?.callback_info().ok_or(Error::Heap)?;
        let code = functions.get(info.index).ok_or(Error::Heap)?;
        realm.enter_global(self.frame(info.parent.frame).global);
        if let Some(mut child) =
            self.activate(code.clone(), &[], info.parent, None, realm, available)?
        {
            self.tasks
                .modules
                .as_mut()
                .ok_or(Error::Heap)?
                .begin_inline(id);
            child.deferred_body = Some(chain);
            child.registers[child.block.locals + CALLEE] = function;
            self.push(child);
        }
        Ok(())
    }
}
