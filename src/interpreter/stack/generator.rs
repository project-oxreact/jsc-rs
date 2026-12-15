// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause. Resume behavior adapted from WebKit
// Source/JavaScriptCore/builtins/GeneratorPrototype.js. See ../WEBKIT-LICENSES.

use super::*;
use crate::interpreter::ResumeMode;

pub(super) enum Suspension {
    Start,
    Yield { dst: i32, mode: i32 },
}

impl<B> Activation<'_, B> {
    pub(super) fn suspend(
        &mut self,
        realm: &Rc<Realm>,
        id: usize,
        point: u32,
        dst: i32,
        value: RuntimeValue,
    ) -> Result<RuntimeValue, Error> {
        let (iterator, result) = if point == 0 {
            let iterator = realm.generator(
                &self.registers[self.block.locals + CALLEE],
                self.block.kind.is_async_generator(),
            )?;
            self.suspension = Some(Suspension::Start);
            (iterator.clone(), iterator)
        } else {
            let mode = -i32::try_from(point).map_err(|_| Error::Heap)?;
            self.suspension = Some(Suspension::Yield { dst, mode });
            (
                self.generator.take().ok_or(Error::Heap)?,
                realm.iterator_result(value, false)?,
            )
        };
        iterator
            .object()?
            .set_generator_state(GeneratorState::Suspended(id));
        Ok(result)
    }
}

impl<B: Copy> Stack<'_, B> {
    pub(super) fn resume_generator(
        &mut self,
        method: ResumeMode,
        receiver: RuntimeValue,
        arg: RuntimeValue,
        realm: &Rc<Realm>,
        available: &mut usize,
    ) -> Result<(), Error> {
        let offset = self.last_mut().ok_or(Error::Heap)?.call_site;
        let state = receiver.object().ok().and_then(|obj| obj.generator_state());
        let state =
            if state.is_some() && receiver.object()?.async_generator_queue(|_| ())?.is_some() {
                None
            } else {
                state
            };
        match state {
            None | Some(GeneratorState::Executing) => {
                let message = if state.is_none() {
                    "|this| should be a generator"
                } else {
                    "Generator is executing"
                };
                let value = realm.exception("TypeError", RuntimeValue::text(message))?;
                return self.raise(available, offset, value);
            }
            Some(GeneratorState::Completed) => {}
            Some(GeneratorState::Suspended(id)) => {
                if self.live.len() > MAX_CALLS {
                    let error = realm.exception(
                        "RangeError",
                        RuntimeValue::text("Maximum call stack size exceeded."),
                    )?;
                    return self.raise(available, offset, error);
                }
                receiver
                    .object()?
                    .set_generator_state(GeneratorState::Executing);
                self.live.push(id);
                let frame = self.frame(id);
                frame.generator = Some(receiver);
                match frame.suspension.take().ok_or(Error::Heap)? {
                    Suspension::Start if method == ResumeMode::Next => return Ok(()),
                    // An abrupt resume before the first next bypasses even
                    // try/finally statements at the start of the body.
                    Suspension::Start => self.pop(available),
                    Suspension::Yield { dst, mode } => {
                        let (mut registers, _) = frame.frame();
                        registers.write(dst, arg)?;
                        return registers.write(mode, Word::from_i32(method as i32).into());
                    }
                }
            }
        }
        let result = match method {
            ResumeMode::Next => Word::UNDEFINED.into(),
            ResumeMode::Return => arg,
            ResumeMode::Throw => return self.raise(available, offset, arg),
        };
        self.last_mut()
            .ok_or(Error::Heap)?
            .receive(realm.iterator_result(result, true)?, realm)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropping_the_last_external_edge_releases_a_suspended_cycle() {
        let realm = Rc::<Realm>::default();
        let block = Block::<()> {
            code: crate::emitter::Emitter::new().finish().unwrap(),
            level: 0,
            locals: 2,
            captured: vec![],
            dead_temporaries: vec![],
            parameters: 0,
            kind: FunctionKind::default(),
            function_info: None,
            derived_this: None,
            async_result_then: None,
            global_eval: None,
            shell_eval: None,
            module_plan: None,
            module_sources: Vec::new(),
            deferred: None,
            strict: false,
            constants: vec![],
            handlers: vec![],
            environments: vec![],
            calls: HashMap::new(),
            method_keys: HashMap::new(),
            eval_sites: HashMap::new(),
            ranges: Vec::new(),
            expression_spans: HashMap::new(),
            locations: Vec::new(),
            native_frames: Vec::new(),
            templates: vec![],
            spread_sites: vec![],
            warm_up: Default::default(),
            arithmetic_profiles: vec![],
        };
        let frame = || Activation::new(Code::Script(&block), &[], MAX_STACK_WORDS, None).unwrap();
        let iterator = realm.create(None).unwrap();
        let mut caller = frame();
        let mut child = frame();
        caller.registers[0] = iterator.clone();
        child.registers[0] = iterator.clone();
        child.generator = Some(iterator.clone());
        child
            .suspend(&realm, 1, 2, -1, Word::UNDEFINED.into())
            .unwrap();
        let words = child.words();
        let mut stack = Stack {
            load_depth: 0,
            charged_reparse: false,
            property_cache: crate::interpreter::PropertyCacheSession::new(false, false),
            traces: error_trace::Sources::new(&[], "", false, realm.clone()),
            budget: 1000,
            builtins: HashMap::new(),
            frames: vec![Some(caller), Some(child)],
            live: vec![0, 1],
            free: vec![],
            free_registers: Vec::new(),
            #[cfg(feature = "baseline-jit")]
            next_activation_id: 2,
            #[cfg(feature = "baseline-jit")]
            retained: None,
            #[cfg(feature = "baseline-jit")]
            abrupt_events: Vec::new(),
            retired_words: 0,
            tasks: microtasks::Tasks::default(),
            completion: None,
            overflow: None,
            yielded: None,
            nested: 0,
        };
        let mut available = 0;
        stack.pop(&mut available);
        stack.reclaim(&realm, &mut available, None).unwrap();
        assert_eq!(available, 0);
        let object = iterator.object().unwrap();
        assert!(matches!(
            object.generator_state(),
            Some(GeneratorState::Suspended(1))
        ));

        // The dormant frame's own register is a protected heap handle.
        // It cannot keep the cycle alive once the caller loses its edge.
        stack.frame(0).registers[0] = Word::UNDEFINED.into();
        stack.reclaim(&realm, &mut available, None).unwrap();
        assert_eq!(available, words);
        assert_eq!(stack.free, [1]);
        stack.push(frame());
        assert_eq!(stack.live, [0, 1]);
        assert!(object.generator_state().is_none());
    }
}
