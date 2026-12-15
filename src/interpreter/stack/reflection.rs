// SPDX-License-Identifier: BSD-3-Clause
//! Legacy Function.prototype.caller. See RetrieveCallerFunctionFunctor and
//! callerGetter in JavaScriptCore/runtime/FunctionPrototype.cpp.

use super::*;

impl<B> Activation<'_, B> {
    fn forwards_caller(&self) -> Result<bool, Error> {
        let Code::Eval(unit) = &self.block else {
            return Ok(false);
        };
        if self.request {
            return Ok(false);
        }
        Ok(match unit.2.builtin {
            Some(BuiltinFrame::FunctionCall | BuiltinFrame::ForwardBound { .. }) => true,
            Some(BuiltinFrame::ReflectConstruct { .. }) => self.direct_forwarder,
            Some(BuiltinFrame::FunctionApply) if self.direct_forwarder => true,
            // The apply builtin also invokes getters and coercion hooks while
            // reading its arguments list. Only the final call is transparent.
            Some(BuiltinFrame::ReflectApply | BuiltinFrame::FunctionApply) => {
                crate::bytecode::decode_at(&self.block.code.bytes, self.call_site)?
                    .opcode()
                    .name
                    == "op_call_varargs"
            }
            _ => false,
        })
    }
}

impl<B: Copy> Stack<'_, B> {
    pub(super) fn reflected_caller(
        &mut self,
        receiver: &RuntimeValue,
        realm: &Rc<Realm>,
    ) -> Result<RuntimeValue, Error> {
        let mut found = false;
        for &id in self.live.iter().rev() {
            let frame = self.frames[id].as_ref().ok_or(Error::Heap)?;
            let callee = &frame.registers[frame.block.locals + CALLEE];
            if !found {
                // An unmaterialized direct declaration may have acquired its
                // identity from a reference made *inside* this activation.
                // Match only the exact cell in its lexical owner's cache.
                found = callee == receiver
                    || (frame
                        .direct_callee
                        .zip(frame.parent)
                        .is_some_and(|(index, parent)| {
                            self.frames[parent.frame].as_ref().is_some_and(|owner| {
                                owner
                                    .declarations
                                    .iter()
                                    .any(|(key, value)| *key == index && value == receiver)
                            })
                        }));
                if found && frame.request {
                    // This activation was entered directly as a host request;
                    // hide any suspended JS activation beneath it.
                    break;
                }
                continue;
            }
            // Forwarders introduce no observable caller. A request entered
            // by a host, however, must never expose the suspended caller.
            if frame.forwards_caller()? {
                continue;
            }
            if frame.block.strict
                || frame.block.function_info.is_none()
                || matches!(
                    frame.block.kind,
                    FunctionKind::Generator { .. } | FunctionKind::Async { .. }
                )
            {
                break;
            }
            if let RuntimeValue::Object(function) = callee {
                if function.callback_info().is_some() {
                    return Ok(callee.clone());
                }
                break;
            }
            // Materialize a direct call only when observable. The existing
            // callback path captures its lexical environment and the normal
            // frame registers keep this exact object live across collection.
            let Some(index) = frame.direct_callee else {
                break;
            };
            let parent = frame.parent.ok_or(Error::Heap)?;
            let code = frame.block.clone();
            let declaration = code
                .function_info
                .as_ref()
                .is_some_and(|info| info.name.is_some());
            let previous = realm.current_global();
            realm.enter_global(frame.global);
            let value = self.callback(realm, index, parent, &code, declaration);
            realm.enter_global(previous);
            let value = value?;
            self.frame(id).registers[code.locals + CALLEE] = value.clone();
            return Ok(value);
        }
        Ok(Word::NULL.into())
    }
}
