// SPDX-License-Identifier: BSD-3-Clause
//! Constructors whose argument conversions need a script frame.
use super::*;

pub(super) enum Target {
    Global(ValueType, bool),
    Initial(ObjectRef),
    Maximum(ObjectRef, u32),
    Grow(ObjectRef),
}

pub(in crate::interpreter) struct Construct {
    realm: Rc<Realm>,
    pub(super) global: usize,
    pub(super) prototype: Option<ObjectRef>,
    target: Target,
    input: Option<R>,
}

impl Runtime<'_> {
    pub(super) fn wasm_convert(&self, target: Target, input: R) -> Result<R, Error> {
        let realm = self.realm();
        let work = Construct {
            realm: Rc::clone(realm),
            global: realm.current_global(),
            prototype: None,
            target,
            input: Some(input),
        };
        realm
            .wasm
            .pending
            .replace(Some(WasmWork::Construct(Box::new(work))));
        Ok(UNDEFINED)
    }
}

impl Construct {
    pub(super) fn trace(&self, trace: &mut ClosureTrace<'_>) {
        if let Some(input) = &self.input {
            trace.register(input);
        }
        if let Some(proto) = &self.prototype {
            trace.register(&R::Object(proto.clone()));
        }
        if let Target::Initial(cell) | Target::Maximum(cell, _) | Target::Grow(cell) = &self.target
        {
            trace.register(&R::Object(cell.clone()));
        }
    }
    pub(super) fn advance(&mut self, value: R, site: Site<'_>) -> Result<WasmStep, Error> {
        let convert = |arg| {
            Ok(WasmStep::Run(
                BuiltinFrame::WasmPrimitive,
                UNDEFINED,
                vec![arg],
            ))
        };
        if let Some(initial) = self.input.take() {
            return convert(initial);
        }
        let runtime = Runtime::new(&self.realm);
        let result = match &self.target {
            Target::Global(ty, mutable) => {
                runtime.wasm_global_cell(global_argument(&value, *ty)?, *mutable)?
            }
            Target::Grow(memory) => runtime.wasm_memory_grow(memory, &[value], site)?,
            Target::Initial(descriptor) => runtime.memory_initial(descriptor, &value, site)?,
            Target::Maximum(descriptor, initial) => {
                runtime.memory_maximum(descriptor, *initial, &value, site)?
            }
        };
        if let Some(next) = self.realm.take_wasm_work() {
            let WasmWork::Construct(mut work) = next else {
                return Err(Error::Heap);
            };
            self.target = work.target;
            return convert(work.input.take().ok_or(Error::Heap)?);
        }
        if let Some(proto) = &self.prototype {
            self.realm
                .space
                .set_prototype_of(result.object()?.identity(), Some(proto.identity()))
                .map_err(|_| Error::Heap)?;
        }
        Ok(WasmStep::Done(result))
    }
}
