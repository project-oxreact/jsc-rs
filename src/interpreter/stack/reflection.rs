// SPDX-License-Identifier: BSD-3-Clause
//! Legacy Function.prototype.caller. See RetrieveCallerFunctionFunctor and
//! callerGetter in JavaScriptCore/runtime/FunctionPrototype.cpp.

use super::*;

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
                continue;
            }
            // Forwarders introduce no observable caller. A request entered
            // by a host, however, must never expose the suspended caller.
            if !frame.request && matches!(&frame.block, Code::Eval(unit) if unit.2.forwarding) {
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
