// SPDX-License-Identifier: BSD-3-Clause
//! A VM frame owns the JS roots and the one-shot Wasm continuation. No
//! interpreter calls back into the other interpreter on the native stack.

use super::jspi;
use super::*;
use wasm_exec::{Suspension, Turn, Value as W};

pub(in crate::interpreter) enum WasmStep {
    Done(R),
    Trace(R, R),
    Run(BuiltinFrame, R, Vec<R>),
    /// Leave the frame until the value is resolved, then resume it with the
    /// result.
    Await(R),
}

enum Phase {
    Caught,
    CaughtRef,
    Enter,
    Forward,
    Forwarded,
    Returned,
    Collected,
    Primitive,
    /// The function of a suspending import is running. Its result is awaited
    /// before it returns, or forwarded, as the import's.
    Suspending,
}

enum AccessOutcome {
    Call(ObjectRef),
    Resume(Vec<W>),
}

struct Caller {
    instance: ObjectRef,
    function: Rc<FunctionData>,
    call: Box<Suspension>,
}

pub(in crate::interpreter) struct Invocation {
    callers: Vec<Caller>,
    reserved: (usize, usize),
    pub(super) start_result: Option<R>,
    realm: Rc<Realm>,
    instance: ObjectRef,
    function: Rc<FunctionData>,
    phase: Phase,
    returning: Option<wasm_exec::Signature>,
    inputs: Vec<R>,
    converted: Vec<W>,
    // Positions of `inputs` that are non-null exception references.
    references: Vec<usize>,
    /// The stack lines of the functions of a call that trapped.
    trapped: Vec<String>,
    // A rethrow must use the original JS value, including its identity.
    caught: HashMap<(usize, usize, usize), R>,
    call: Option<Box<Suspension>>,
    pins: Vec<(u32, Value)>,
    roots: Vec<R>,
    /// The promise of the promising call this is.
    promise: Option<R>,
    /// Its frame is off the stack, so it counts for no depth.
    parked: bool,
}

impl Drop for Invocation {
    fn drop(&mut self) {
        self.release_stack();
        self.realm.extern_unpin(&self.pins);
        if !self.parked {
            self.leave();
        }
    }
}

impl Invocation {
    pub(in crate::interpreter) fn new(
        realm: &Rc<Realm>,
        cell: &ObjectRef,
        args: Vec<R>,
    ) -> Result<Box<Self>, Error> {
        let function = cell.wasm_function().ok_or(Error::Heap)?;
        let instance = realm.held(cell.0.id)?.object()?.clone();
        Self::enter(realm, instance, function, args)
    }

    pub(super) fn start(
        realm: &Rc<Realm>,
        result: R,
        index: u32,
        site: Site<'_>,
    ) -> Result<Box<Self>, Error> {
        let instance = result.object()?.clone();
        let Some(Slot::Instance(data)) = instance.wasm_slot() else {
            return Err(Error::Heap);
        };
        let signature = data
            .instance
            .try_borrow()
            .map_err(|_| Error::Heap)?
            .contract(index)
            .ok_or(Error::Heap)?;
        let function = Rc::new(FunctionData {
            signature,
            instance: data,
            index,
            params: vec![],
            results: vec![],
            wrapper: false,
        });
        let mut work = Self::enter(realm, instance, function, vec![]).map_err(|err| match err {
            Error::StackOverflow => Runtime::new(realm).wasm_trap(Trap::StackOverflow, site),
            _ => err,
        })?;
        work.start_result = Some(result);
        Ok(work)
    }

    fn enter(
        realm: &Rc<Realm>,
        instance: ObjectRef,
        function: Rc<FunctionData>,
        args: Vec<R>,
    ) -> Result<Box<Self>, Error> {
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
            callers: vec![],
            reserved: (0, 0),
            start_result: None,
            instance,
            function,
            phase,
            returning: None,
            inputs: args,
            converted: vec![],
            references: vec![],
            caught: HashMap::new(),
            call: None,
            pins: vec![],
            roots: vec![],
            promise: None,
            parked: false,
            trapped: Vec::new(),
        }))
    }

    pub(super) fn stack_lines(&self) -> Result<Vec<String>, Error> {
        let running = self.call.as_ref().map(|call| (&self.function, call));
        let callers = self.callers.iter().rev();
        // A call that trapped is gone; what it was running is still listed.
        let mut lines = self.trapped.clone();
        for (function, call) in running
            .into_iter()
            .chain(callers.map(|caller| (&caller.function, &caller.call)))
        {
            let data = &function.instance;
            let instance = data.instance.try_borrow().map_err(|_| Error::Heap)?;
            lines.extend(
                call.functions(&instance)
                    .map(|index| data.names.line(index)),
            );
        }
        Ok(lines)
    }

    pub(super) fn promise_result(&mut self, promise: R) {
        self.promise = Some(promise);
        let promising = &self.realm.wasm.promising;
        promising.set(promising.get() + 1);
    }

    pub(super) fn promise(&self) -> Option<R> {
        self.promise.clone()
    }

    /// Stops counting this invocation as one on the stack.
    fn leave(&self) {
        let depth = &self.realm.wasm.active;
        depth.set(depth.get() - 1 - self.callers.len());
        if self.promise.is_some() {
            let promising = &self.realm.wasm.promising;
            promising.set(promising.get() - 1);
        }
    }

    /// Counts it again, when its frame is resumed.
    fn rejoin(&mut self) {
        if !self.parked {
            return;
        }
        self.parked = false;
        let depth = &self.realm.wasm.active;
        depth.set(depth.get() + 1 + self.callers.len());
        let promising = &self.realm.wasm.promising;
        promising.set(promising.get() + 1);
    }

    pub(in crate::interpreter) fn global(&self) -> usize {
        self.function.instance.global
    }

    pub(in crate::interpreter) fn trace(&self, trace: &mut ClosureTrace<'_>) {
        trace.register(&R::Object(self.instance.clone()));
        for value in self.caught.values() {
            trace.register(value);
        }
        for caller in &self.callers {
            trace.register(&R::Object(caller.instance.clone()));
        }
        if let Some(value) = &self.start_result {
            trace.register(value);
        }
        for input in self.inputs.iter().chain(&self.roots).chain(&self.promise) {
            trace.register(input);
        }
    }

    // Include the saved stack of every instance exactly once while the
    // VM owns control, including calls that are cancelled or throw.
    fn release_stack(&mut self) {
        let used = &self.realm.wasm.suspended;
        let (frames, slots) = used.get();
        used.set((frames - self.reserved.0, slots - self.reserved.1));
        self.reserved = (0, 0);
    }

    fn caller_usage(&self) -> (usize, usize) {
        self.callers
            .iter()
            .map(|c| c.call.usage())
            .fold((0, 0), |(a, b), (c, d)| (a + c, b + d))
    }

    fn pin_call(&mut self, call: &Suspension) -> Result<(), Error> {
        let realm = &self.realm;
        realm.extern_unpin(&self.pins);
        self.pins.clear();
        self.roots.clear();
        realm.pin_operands(
            call.possible_handles()
                .chain(self.callers.iter().flat_map(|c| c.call.possible_handles())),
            &mut self.pins,
            &mut self.roots,
        )?;
        Ok(())
    }

    fn decode(&self, value: W) -> Result<R, Error> {
        match value {
            W::ExternRef(Some(handle)) => self.realm.extern_value(handle),
            W::ExternRef(None) | W::FuncRef(None) => Ok(Word::NULL.into()),
            W::FuncRef(Some(index)) => self
                .realm
                .wasm_function_cell(&self.function.instance, &self.instance, index)
                .map(R::Object),
            other => Ok(js_value(other)),
        }
    }

    // A non-null function reference is an index in the originating
    // instance. Re-intern it on either crossing without copying JS values
    // into the executor or touching the numeric payloads.
    fn transfer(
        &self,
        values: &mut [W],
        target: &Rc<InstanceData>,
        instance: &ObjectRef,
        site: Site<'_>,
    ) -> Result<(), Error> {
        if !Rc::ptr_eq(&self.function.instance, target) {
            for value in values {
                if matches!(value, W::FuncRef(Some(_))) {
                    *value = Runtime::new(&self.realm).encode_function(
                        &self.decode(*value)?,
                        target,
                        instance,
                        site,
                    )?;
                }
            }
        }
        Ok(())
    }

    /// Imported function globals and tables can store host handles or indices of a
    /// different instance. Access the live table through its original cell.
    fn reference_access(
        &self,
        call: &mut Suspension,
        access: wasm_exec::RefAccess,
        site: Site<'_>,
    ) -> Result<AccessOutcome, Error> {
        use wasm_exec::RefAccess::*;
        let realm = &self.realm;
        let runtime = Runtime::new(realm);
        let data = &self.function.instance;
        match access {
            Allocate {
                layout,
                slots,
                functions,
            } => {
                let handle =
                    runtime.gc_allocate(data, &self.instance, layout, slots, &functions, site)?;
                return Ok(AccessOutcome::Resume(vec![W::ExternRef(Some(handle))]));
            }
            Load(bits) => {
                let handle = wasm_exec::gc::handle(bits).ok_or(Error::Heap)?;
                let value = realm.extern_value(handle)?;
                let value = runtime.encode_function(&value, data, &self.instance, site)?;
                return Ok(AccessOutcome::Resume(vec![value]));
            }
            Write {
                object,
                start,
                items,
            } => {
                runtime.gc_write(data, &self.instance, &object, start, items, site)?;
                return Ok(AccessOutcome::Resume(vec![]));
            }
            Notify {
                memory,
                address,
                count,
            } => {
                let waiters = data.instance.try_borrow().map_err(|_| Error::Heap)?;
                let woken = waiters.notify(memory, address, count);
                return Ok(AccessOutcome::Resume(vec![W::I32(woken)]));
            }
            Wait {
                memory,
                address,
                expected,
                wide,
                timeout,
            } => {
                let registration = {
                    let instance = data.instance.try_borrow().map_err(|_| Error::Heap)?;
                    instance
                        .register_wait(memory, address, expected, wide, timeout == 0)
                        .ok_or(Error::Heap)?
                };
                let outcome = runtime.wasm_wait(registration, timeout, site)?;
                return Ok(AccessOutcome::Resume(vec![W::I32(outcome)]));
            }
            _ => {}
        }
        let imported = |index: u32| {
            realm
                .held_at(self.instance.identity(), EDGE_TABLES + index as usize)?
                .ok_or(Error::Heap)?
                .object()
                .cloned()
        };
        let (access, cell) = match access {
            Global(write) => {
                let holder = realm
                    .held_at(self.instance.identity(), EDGE_GLOBALS)?
                    .ok_or(Error::Heap)?;
                let object = realm
                    .held_at(holder.object()?.identity(), call.request.slot as usize)?
                    .ok_or(Error::Heap)?;
                let cell = object.object()?;
                let data = cell.wasm_global_data().ok_or(Error::Heap)?;
                return Ok(AccessOutcome::Resume(if let Some(value) = write {
                    let encoded = realm
                        .global_reference(
                            data.owner.as_ref().map(|owner| (owner, cell)),
                            RefType::FuncRef,
                            &self.decode(value)?,
                        )?
                        .ok_or(Error::Heap)?;
                    data.global.set(encoded).map_err(|_| Error::Heap)?;
                    vec![]
                } else {
                    vec![runtime.encode_function(
                        &realm.global_js(cell, &data)?,
                        &self.function.instance,
                        &self.instance,
                        site,
                    )?]
                }));
            }
            Bulk {
                source,
                external,
                start,
                mut items,
            } => {
                let from = source.map(imported).transpose()?;
                let to = external.then(|| imported(call.request.slot)).transpose()?;
                runtime.translate_table_entries(
                    &self.function.instance,
                    &self.instance,
                    from.as_ref(),
                    to.as_ref(),
                    &mut items,
                    site,
                )?;
                call.publish_table(start, &items).map_err(|_| Error::Heap)?;
                return Ok(AccessOutcome::Resume(vec![]));
            }
            Allocate { .. } | Load(_) | Write { .. } | Notify { .. } | Wait { .. } => {
                return Err(Error::Heap);
            }
            other => (other, imported(call.request.slot)?),
        };
        let cell = &cell;
        let data = cell.wasm_table_data().ok_or(Error::Heap)?;
        let read = |index, trap| {
            let entry = data
                .table
                .get(index)
                .ok_or_else(|| runtime.wasm_trap(trap, site))?;
            realm.table_js(entry, cell, &data)
        };
        let encode = |value| {
            runtime.wasm_table_value(
                RefType::FuncRef,
                data.owner.as_ref().map(|owner| (owner, cell)),
                &self.decode(value)?,
                site,
            )
        };
        let bounds = || runtime.wasm_trap(Trap::OutOfBoundsTable, site);
        Ok(AccessOutcome::Resume(match access {
            Global(_)
            | Bulk { .. }
            | Allocate { .. }
            | Load(_)
            | Write { .. }
            | Notify { .. }
            | Wait { .. } => return Err(Error::Heap),
            Call { index, ty } => {
                let value = read(index, Trap::OutOfBoundsCallIndirect)?;
                let Some(function) = value.object().ok().and_then(ObjectRef::wasm_function) else {
                    return Err(runtime.wasm_trap(Trap::BadSignature, site));
                };
                let checked = {
                    let instance = self
                        .function
                        .instance
                        .instance
                        .try_borrow()
                        .map_err(|_| Error::Heap)?;
                    call.indirect(&instance, ty, &function.signature)
                };
                checked.map_err(|trap| runtime.wasm_trap(trap, site))?;
                return Ok(AccessOutcome::Call(value.object()?.clone()));
            }
            Get(index) => vec![Runtime::new(&self.realm).encode_function(
                &read(index, Trap::OutOfBoundsTable)?,
                &self.function.instance,
                &self.instance,
                site,
            )?],
            Set { index, value } => {
                if index >= data.table.len() {
                    return Err(bounds());
                }
                data.table
                    .set(index, encode(value)?)
                    .map_err(|_| bounds())?;
                vec![]
            }
            Grow { delta, value } => {
                let size = data
                    .table
                    .grow(delta, encode(value)?)
                    .map_or(-1, |n| n as i32);
                vec![W::I32(size)]
            }
            Fill {
                index,
                count,
                value,
            } => {
                let end = index
                    .checked_add(count)
                    .filter(|&end| end <= data.table.len())
                    .ok_or_else(bounds)?;
                if count != 0 {
                    let fill = encode(value)?;
                    for i in index..end {
                        data.table.set(i, fill).map_err(|_| bounds())?;
                    }
                }
                vec![]
            }
        }))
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
        self.rejoin();
        self.release_stack();
        let result = self.step(value, site);
        if matches!(result, Ok(WasmStep::Await(_))) {
            // What waits is off the stack and charges it nothing.
            self.leave();
            self.parked = true;
            self.realm.extern_settle();
            return result;
        }
        let (mut frames, mut slots) = self.caller_usage();
        if let Some(call) = &self.call {
            frames += call.usage().0;
            slots += call.usage().1;
        }
        self.reserved = (frames, slots);
        let used = &self.realm.wasm.suspended;
        used.set((used.get().0 + frames, used.get().1 + slots));
        self.realm.extern_settle();
        result
    }

    fn step(&mut self, value: R, site: Site<'_>) -> Result<WasmStep, Error> {
        let owner = Rc::clone(&self.realm);
        let realm = &owner;
        let runtime = Runtime::new(realm);
        if matches!(self.phase, Phase::Enter | Phase::Forward)
            && !self.function.signature.allows_js()
        {
            return Err(runtime.throw_type_error(wasm_exec::INVALID_JS_SIGNATURE, site));
        }
        match self.phase {
            Phase::Caught | Phase::CaughtRef => {}
            Phase::Forward => {
                self.phase = Phase::Forwarded;
                let args = std::mem::take(&mut self.inputs);
                let cell = realm.wasm_function_cell(
                    &self.function.instance,
                    &self.instance,
                    self.function.index,
                )?;
                return self.invoke(&cell, args, site);
            }
            Phase::Forwarded => return Ok(WasmStep::Done(value)),
            Phase::Suspending => {
                if self.promise.is_none() {
                    return Err(runtime.wasm_suspend_error(jspi::BETWEEN, site));
                }
                self.phase = Phase::Returned;
                return Ok(WasmStep::Await(value));
            }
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
            Phase::Enter => {}
        }
        while let Some(&ty) = self.types().get(self.converted.len()) {
            let input = self.inputs.get(self.converted.len()).unwrap_or(&UNDEFINED);
            if matches!(ty, ValueType::Ref(_)) && (self.call.is_none() || self.returning.is_some())
            {
                let signature = self.returning.as_ref().unwrap_or(&self.function.signature);
                runtime.check_reference(
                    signature,
                    self.returning.is_some(),
                    self.converted.len(),
                    input,
                    site,
                )?;
            }
            let converted = match ty {
                ValueType::Ref(RefType::ExternRef) => {
                    // A thrown JS null is a non-null exception reference.
                    let exception = matches!(self.phase, Phase::CaughtRef)
                        && self.converted.len() + 1 == self.inputs.len()
                        || self.references.contains(&self.converted.len());
                    let handle = if !exception && input.as_scalar().is_some_and(Word::is_null) {
                        None
                    } else {
                        Some(
                            realm
                                .extern_alloc(input.clone())?
                                .ok_or_else(|| runtime.wasm_out_of_memory(site))?,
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
                ValueType::Ref(RefType::FuncRef) => Runtime::new(&self.realm).encode_function(
                    input,
                    &self.function.instance,
                    &self.instance,
                    site,
                )?,
            };
            self.converted.push(converted);
        }
        self.returning = None;
        let mut args = std::mem::take(&mut self.converted);
        self.inputs.clear();
        self.references.clear();
        loop {
            realm.enter_global(self.global());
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
                    None => {
                        let (frames, slots) = realm.wasm.suspended.get();
                        let (parents, operands) = self.caller_usage();
                        instance.begin_bounded(
                            self.function.index,
                            &args,
                            fuel,
                            (frames + parents, slots + operands),
                        )
                    }
                };
                realm.wasm.fuel.set(Some(instance.fuel_left()));
                result.map_err(|error| match error {
                    CallError::Trap(trap) => {
                        let names = &self.function.instance.names;
                        let functions = instance.take_trapped();
                        self.trapped = functions.iter().map(|&i| names.line(i)).collect();
                        runtime.wasm_trap(trap, site)
                    }
                    _ => runtime.wasm_refuse(site),
                })?
            };
            match turn {
                Turn::Returned(mut values) => {
                    if let Some(parent) = self.callers.pop() {
                        realm.wasm.active.set(realm.wasm.active.get() - 1);
                        self.transfer(
                            &mut values,
                            &parent.function.instance,
                            &parent.instance,
                            site,
                        )?;
                        self.function = parent.function;
                        self.instance = parent.instance;
                        self.call = Some(parent.call);
                        args = values;
                        continue;
                    }
                    if let Some(result) = self.start_result.take() {
                        return Ok(WasmStep::Done(result));
                    }
                    let mut results = values
                        .into_iter()
                        .map(|v| self.decode(v))
                        .collect::<Result<Vec<_>, _>>()?;
                    return Ok(WasmStep::Done(match results.len() {
                        0 => UNDEFINED,
                        1 => results.pop().ok_or(Error::Heap)?,
                        _ => runtime.array(results)?,
                    }));
                }
                Turn::Import(mut call) => {
                    if call.request.raise.is_some() {
                        // The thrown operands have left the stack. Keep them
                        // pinned too until exception delivery has finished.
                        self.pin_call(&call)?;
                        let raise = call.request.raise.take().ok_or(Error::Heap)?;
                        let value = match raise {
                            wasm_exec::Raise::Reference(handle) => realm.extern_value(handle)?,
                            wasm_exec::Raise::Tag(index, bits) => {
                                let tag = self
                                    .function
                                    .instance
                                    .tags
                                    .get(index as usize)
                                    .ok_or(Error::Heap)?;
                                if bits.len() != tag.params.len() {
                                    return Err(Error::Heap);
                                }
                                let payload = bits
                                    .into_iter()
                                    .zip(&tag.params)
                                    .enumerate()
                                    .map(|(slot, (bits, &ty))| {
                                        let value = W::from_bits(ty, bits).ok_or(Error::Heap)?;
                                        let decoded = self.decode(value)?;
                                        // As natively, a foreign value held
                                        // by an exception reference is an
                                        // exception of the `JSTag`.
                                        if matches!(value, W::ExternRef(Some(_)))
                                            && tag.holds_exception(slot)
                                            && !runtime.is_wasm_exception(&decoded)
                                        {
                                            return runtime.js_exception(decoded);
                                        }
                                        Ok(decoded)
                                    })
                                    .collect::<Result<Vec<_>, _>>()?;
                                if tag.js {
                                    payload.into_iter().next().ok_or(Error::Heap)?
                                } else {
                                    R::Object(runtime.exception_cell(Rc::clone(tag), payload)?)
                                }
                            }
                            wasm_exec::Raise::Rethrow(target) => self
                                .caught
                                .get(&(self.callers.len(), call.depth(), target))
                                .cloned()
                                .ok_or(Error::Heap)?,
                        };
                        self.call = Some(call);
                        return Err(Error::Thrown {
                            offset: site.offset,
                            value,
                        });
                    }
                    if matches!(
                        call.request.access,
                        Some(
                            wasm_exec::RefAccess::Allocate { .. }
                                | wasm_exec::RefAccess::Write { .. }
                        )
                    ) {
                        // The operands keep their handles pinned; what was
                        // made for conversions before this may go, so that a
                        // loop that allocates can be collected.
                        self.pin_call(&call)?;
                        realm.extern_settle();
                    }
                    let cell = if let Some(access) = call.request.access.take() {
                        match self.reference_access(&mut call, access, site)? {
                            AccessOutcome::Resume(values) => {
                                self.call = Some(call);
                                args = values;
                                continue;
                            }
                            AccessOutcome::Call(cell) => cell,
                        }
                    } else {
                        realm.wasm_function_cell(
                            &self.function.instance,
                            &self.instance,
                            call.request.slot,
                        )?
                    };
                    let function = cell.wasm_function().ok_or(Error::Heap)?;
                    if !function.wrapper {
                        let depth = &realm.wasm.active;
                        // A root tail transfer has no language frame to
                        // resume. Reuse the current VM activation as well.
                        let replace = call.depth() == 0;
                        if !replace && depth.get() >= wasm_exec::MAX_HOST_DEPTH {
                            return Err(runtime.wasm_trap(Trap::StackOverflow, site));
                        }
                        let instance = realm.held(cell.0.id)?.object()?.clone();
                        args = std::mem::take(&mut call.request.args);
                        self.transfer(&mut args, &function.instance, &instance, site)?;
                        if replace {
                            self.caught
                                .retain(|&(owner, _, _), _| owner < self.callers.len());
                            self.instance = instance;
                            self.function = function;
                            continue;
                        }
                        self.callers.push(Caller {
                            call,
                            instance: std::mem::replace(&mut self.instance, instance),
                            function: std::mem::replace(&mut self.function, function),
                        });
                        depth.set(depth.get() + 1);
                        continue;
                    }
                    if !function.signature.allows_js() {
                        // This is a catchable JS boundary error. Keep the
                        // suspended call site without decoding any handles.
                        self.pin_call(&call)?;
                        self.call = Some(call);
                        return Err(runtime.throw_type_error(wasm_exec::INVALID_JS_SIGNATURE, site));
                    }
                    let args = call
                        .request
                        .args
                        .iter()
                        .copied()
                        .map(|v| self.decode(v))
                        .collect::<Result<Vec<_>, _>>()?;
                    self.pin_call(&call)?;
                    self.call = Some(call);
                    self.returning = Some(function.signature.clone());
                    self.phase = Phase::Returned;
                    return self.invoke(&cell, args, site);
                }
            }
        }
    }

    /// Search suspended Wasm callers, without entering script or restarting
    /// the import. Engine traps have no suspended import to unwind from.
    pub(in crate::interpreter) fn catch(&mut self, value: &R) -> Result<bool, Error> {
        if let R::Object(object) = value
            && self.realm.wasm.traps.borrow().contains(&object.identity())
        {
            return Ok(false);
        }
        let tag = match value.object().ok().and_then(ObjectRef::wasm_slot) {
            Some(Slot::Exception(tag)) => Some(tag),
            _ => None,
        };
        while let Some(mut call) = self.call.take() {
            let data = &self.function.instance;
            let handler = {
                let instance = data.instance.try_borrow().map_err(|_| Error::Heap)?;
                call.catch(&instance, |i| {
                    data.tags
                        .get(i as usize)
                        .is_some_and(|expected| match &tag {
                            Some(actual) => TagData::same(expected, actual),
                            None => expected.js,
                        })
                })
                .map_err(|_| Error::Heap)?
            };
            if let Some(handler) = handler {
                self.inputs.clear();
                self.references.clear();
                self.converted.clear();
                call.request.results.clear();
                if let Some(index) = handler.tag {
                    let matched = data.tags.get(index as usize).ok_or(Error::Heap)?;
                    call.request.results.clone_from(&matched.params);
                    if matched.js {
                        self.inputs.push(value.clone());
                    } else {
                        let array = self.realm.held(value.object()?.identity())?;
                        for i in 0..matched.params.len() {
                            let mut item = array.object()?.array_get(i as u32)?;
                            if matched.holds_exception(i)
                                && !item.as_scalar().is_some_and(Word::is_null)
                            {
                                self.references.push(i);
                                if let Some(value) =
                                    Runtime::new(&self.realm).js_exception_value(&item)?
                                {
                                    item = value;
                                }
                            }
                            self.inputs.push(item);
                        }
                    }
                }
                // Only arms containing a rethrow need a JS root. Sibling
                // arms reuse the same lexical slot on repeated transitions.
                if let Some(slot) = handler.slot {
                    let key = (self.callers.len(), call.depth(), slot);
                    self.caught.retain(|&saved, _| saved < key);
                    if self.caught.len() >= wasm_exec::Limits::default().max_call_depth {
                        return Err(Error::Unsupported {
                            offset: 0,
                            opcode: "wasm catch slots",
                        });
                    }
                    self.caught.insert(key, value.clone());
                }
                self.returning = None;
                self.phase = if handler.by_ref {
                    // Keep the original value after the payload, using the same
                    // rooted handle pool as externrefs across VM transitions.
                    self.inputs.push(value.clone());
                    call.request
                        .results
                        .push(ValueType::Ref(RefType::ExternRef));
                    Phase::CaughtRef
                } else {
                    Phase::Caught
                };
                self.call = Some(call);
                return Ok(true);
            }
            let Some(parent) = self.callers.pop() else {
                return Ok(false);
            };
            self.function = parent.function;
            self.instance = parent.instance;
            self.call = Some(parent.call);
            self.realm.wasm.active.set(self.realm.wasm.active.get() - 1);
        }
        Ok(false)
    }

    fn invoke(
        &mut self,
        wrapper: &ObjectRef,
        mut args: Vec<R>,
        site: Site<'_>,
    ) -> Result<WasmStep, Error> {
        let mut target = self.realm.held_at(wrapper.0.id, 1)?.ok_or(Error::Heap)?;
        if target.object().is_ok_and(ObjectRef::is_suspending_import) {
            // A binding reached through an export or a table has no Wasm
            // frame to leave.
            if self.realm.wasm.promising.get() == 0 || matches!(self.phase, Phase::Forwarded) {
                return Err(Runtime::new(&self.realm).wasm_suspend_error(jspi::OUTSIDE, site));
            }
            self.phase = Phase::Suspending;
            target = self
                .realm
                .held_at(target.object()?.identity(), 1)?
                .ok_or(Error::Heap)?;
        }
        args.insert(0, UNDEFINED);
        Ok(WasmStep::Run(
            BuiltinFrame::ForwardBound { construct: false },
            target,
            args,
        ))
    }
}

impl Runtime<'_> {
    pub(super) fn check_reference(
        &self,
        signature: &wasm_exec::Signature,
        result: bool,
        index: usize,
        input: &R,
        site: Site<'_>,
    ) -> Result<(), Error> {
        let expected = signature.slot(result, index).ok_or(Error::Heap)?;
        // A struct or array reference, or one of their abstract types.
        if matches!(expected, wasm_module::ValType::Gc(..)) && !expected.is_func() {
            if !self.realm().gc_admits(expected, input) {
                let message = if result && input.as_scalar().is_some_and(Word::is_null) {
                    wasm_exec::NULL_HOST_RESULT
                } else {
                    MISMATCH
                };
                return Err(self.throw_type_error(message, site));
            }
            return Ok(());
        }
        if input.as_scalar().is_some_and(Word::is_null) {
            if !expected.is_nullable() {
                let message = if result {
                    wasm_exec::NULL_HOST_RESULT
                } else if expected.is_func() {
                    MISMATCH
                } else {
                    "Non-null Externref cannot be null"
                };
                return Err(self.throw_type_error(message, site));
            }
        } else if expected.is_func() {
            let target = self
                .wasm_func_value(input, site, MISMATCH)?
                .ok_or(Error::Heap)?;
            if !signature.accepts(expected, &target.signature) {
                return Err(self.throw_type_error(MISMATCH, site));
            }
        }

        Ok(())
    }

    pub(super) fn encode_function(
        &self,
        value: &R,
        destination: &Rc<InstanceData>,
        instance: &ObjectRef,
        site: Site<'_>,
    ) -> Result<W, Error> {
        let Some(function) = self.wasm_func_value(value, site, MISMATCH)? else {
            return Ok(W::FuncRef(None));
        };
        let index = if Rc::ptr_eq(destination, &function.instance) {
            function.index
        } else {
            self.realm()
                .foreign_function(destination, instance, &function, value.object()?)?
                .ok_or_else(|| self.wasm_out_of_memory(site))?
        };
        Ok(W::FuncRef(Some(index)))
    }

    /// None denotes the local function space. Cache only for this copy,
    /// while neither table can be changed by script.
    pub(super) fn translate_table_entries(
        &self,
        data: &Rc<InstanceData>,
        instance: &ObjectRef,
        source: Option<&ObjectRef>,
        destination: Option<&ObjectRef>,
        items: &mut [u64],
        site: Site<'_>,
    ) -> Result<(), Error> {
        let table = |cell: &ObjectRef| cell.wasm_table_data().ok_or(Error::Heap);
        let from = source.map(table).transpose()?;
        let to = destination.map(table).transpose()?;
        let mut known = HashMap::new();
        for bits in items {
            if *bits == wasm_exec::NULL_REF {
                continue;
            }
            if let Some(&index) = known.get(bits) {
                *bits = index;
                continue;
            }
            let index = u32::try_from(*bits - 1).map_err(|_| Error::Heap)?;
            let value = if let Some((cell, table)) = source.zip(from.as_ref()) {
                self.realm()
                    .table_js(W::FuncRef(Some(index)), cell, table)?
            } else {
                R::Object(self.realm().wasm_function_cell(data, instance, index)?)
            };
            let entry = if let Some((cell, table)) = destination.zip(to.as_ref()) {
                self.wasm_table_value(
                    RefType::FuncRef,
                    table.owner.as_ref().map(|owner| (owner, cell)),
                    &value,
                    site,
                )?
            } else {
                self.encode_function(&value, data, instance, site)?
            };
            known.insert(*bits, entry.bits());
            *bits = entry.bits();
        }
        Ok(())
    }
}
