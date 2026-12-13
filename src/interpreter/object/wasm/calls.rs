// SPDX-License-Identifier: BSD-3-Clause
//! A VM frame owns the JS roots and the one-shot Wasm continuation. No
//! interpreter calls back into the other interpreter on the native stack.

use super::*;
use wasm_exec::{Suspension, Turn, Value as W};

pub(in crate::interpreter) enum WasmStep {
    Done(R),
    Run(BuiltinFrame, R, Vec<R>),
}

enum Phase {
    Enter,
    Forward,
    Forwarded,
    Returned,
    Collected,
    Primitive,
}

pub(in crate::interpreter) struct WasmWork {
    realm: Rc<Realm>,
    instance: ObjectRef,
    function: Rc<FunctionData>,
    phase: Phase,
    inputs: Vec<R>,
    converted: Vec<W>,
    call: Option<Box<Suspension>>,
    pins: Vec<(u32, Value)>,
    roots: Vec<R>,
}

impl Drop for WasmWork {
    fn drop(&mut self) {
        self.realm.extern_unpin(&self.pins);
        let depth = &self.realm.wasm.active;
        depth.set(depth.get() - 1);
    }
}

impl WasmWork {
    pub(in crate::interpreter) fn new(
        realm: &Rc<Realm>,
        cell: &ObjectRef,
        args: Vec<R>,
    ) -> Result<Box<Self>, Error> {
        let function = cell.wasm_function().ok_or(Error::Heap)?;
        let instance = realm.held(cell.0.id)?.object()?.clone();
        let depth = &realm.wasm.active;
        if depth.get() >= wasm_exec::MAX_HOST_DEPTH {
            return Err(Error::StackOverflow);
        }
        depth.set(depth.get() + 1);
        let phase = if function.wrapper {
            Phase::Forward
        } else {
            Phase::Enter
        };
        Ok(Box::new(Self {
            realm: Rc::clone(realm),
            instance,
            function,
            phase,
            inputs: args,
            converted: vec![],
            call: None,
            pins: vec![],
            roots: vec![],
        }))
    }

    pub(in crate::interpreter) fn global(&self) -> usize {
        self.function.instance.global
    }

    pub(in crate::interpreter) fn trace(&self, trace: &mut ClosureTrace<'_>) {
        trace.register(&R::Object(self.instance.clone()));
        for input in self.inputs.iter().chain(&self.roots) {
            trace.register(input);
        }
    }

    fn types(&self) -> &[ValueType] {
        match &self.call {
            Some(call) => &call.request.results,
            None => &self.function.params,
        }
    }

    pub(in crate::interpreter) fn advance(
        &mut self,
        value: R,
        site: Site<'_>,
    ) -> Result<WasmStep, Error> {
        let result = self.step(value, site);
        self.realm.extern_settle();
        result
    }

    fn step(&mut self, value: R, site: Site<'_>) -> Result<WasmStep, Error> {
        let realm = &self.realm;
        let runtime = Runtime::new(realm);
        match self.phase {
            Phase::Forward => {
                self.phase = Phase::Forwarded;
                let args = std::mem::take(&mut self.inputs);
                return self.invoke(self.function.index, args);
            }
            Phase::Forwarded => return Ok(WasmStep::Done(value)),
            Phase::Returned => match self.types().len() {
                0 => {}
                1 => self.inputs.push(value),
                count => {
                    self.phase = Phase::Collected;
                    return Ok(WasmStep::Run(
                        BuiltinFrame::WasmResults,
                        UNDEFINED,
                        vec![value, Word::from_i32(count as i32 + 1).into()],
                    ));
                }
            },
            Phase::Collected => {
                let list = value.object()?;
                let count = list.array_length()?;
                if count as usize != self.types().len() {
                    return Err(runtime.throw_type_error(
                        "Incorrect number of values returned to Wasm from JS",
                        site,
                    ));
                }
                self.inputs = (0..count)
                    .map(|i| list.array_get(i))
                    .collect::<Result<_, _>>()?;
            }
            Phase::Primitive => {
                self.inputs[self.converted.len()] = value;
            }
            Phase::Enter => {
                if self
                    .function
                    .results
                    .iter()
                    .any(|ty| matches!(ty, ValueType::Ref(RefType::FuncRef)))
                {
                    return Err(runtime.wasm_refuse(site));
                }
            }
        }
        while let Some(&ty) = self.types().get(self.converted.len()) {
            let input = self.inputs.get(self.converted.len()).unwrap_or(&UNDEFINED);
            let converted = match ty {
                ValueType::Ref(RefType::ExternRef) => {
                    let handle = if input.as_scalar().is_some_and(Word::is_null) {
                        None
                    } else {
                        Some(
                            realm
                                .extern_alloc(input.clone())?
                                .ok_or_else(|| runtime.wasm_refuse(site))?,
                        )
                    };
                    W::ExternRef(handle)
                }
                ValueType::I32 | ValueType::I64 | ValueType::F32 | ValueType::F64 => {
                    if matches!(input, R::Object(_)) {
                        self.phase = Phase::Primitive;
                        self.pins.extend(realm.extern_pin());
                        return Ok(WasmStep::Run(
                            BuiltinFrame::WasmPrimitive,
                            UNDEFINED,
                            vec![input.clone()],
                        ));
                    }
                    global_argument(input, ty)?
                }
                _ => return Err(runtime.wasm_refuse(site)),
            };
            self.converted.push(converted);
        }
        let args = std::mem::take(&mut self.converted);
        self.inputs.clear();
        let turn = {
            let instance = self
                .function
                .instance
                .instance
                .try_borrow()
                .map_err(|_| Error::Heap)?;
            let fuel = realm.wasm.fuel();
            let result = match self.call.take() {
                Some(call) => instance.resume(*call, &args, fuel),
                None => instance.begin(self.function.index, &args, fuel),
            };
            realm.wasm.fuel.set(Some(instance.fuel_left()));
            result.map_err(|error| match error {
                CallError::Trap(trap) => runtime.wasm_trap(trap, site),
                _ => runtime.wasm_refuse(site),
            })?
        };
        let decode = |value: W| match value {
            W::ExternRef(Some(handle)) => realm.extern_value(handle),
            W::ExternRef(None) => Ok(Word::NULL.into()),
            W::FuncRef(_) => Err(runtime.wasm_refuse(site)),
            other => Ok(js_value(other)),
        };
        match turn {
            Turn::Returned(values) => {
                let mut results = values
                    .into_iter()
                    .map(decode)
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(WasmStep::Done(match results.len() {
                    0 => UNDEFINED,
                    1 => results.pop().ok_or(Error::Heap)?,
                    _ => runtime.array(results)?,
                }))
            }
            Turn::Import(call) => {
                let index = call.request.slot;
                let args = call
                    .request
                    .args
                    .iter()
                    .copied()
                    .map(decode)
                    .collect::<Result<Vec<_>, _>>()?;
                realm.extern_unpin(&self.pins);
                self.pins.clear();
                self.roots.clear();
                realm.pin_operands(call.possible_handles(), &mut self.pins, &mut self.roots)?;
                self.call = Some(call);
                self.phase = Phase::Returned;
                self.invoke(index, args)
            }
        }
    }

    fn invoke(&self, index: u32, mut args: Vec<R>) -> Result<WasmStep, Error> {
        let wrapper =
            self.realm
                .wasm_function_cell(&self.function.instance, &self.instance, index)?;
        let target = self.realm.held_at(wrapper.0.id, 1)?.ok_or(Error::Heap)?;
        args.insert(0, UNDEFINED);
        Ok(WasmStep::Run(
            BuiltinFrame::ForwardBound { construct: false },
            target,
            args,
        ))
    }
}
