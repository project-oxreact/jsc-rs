// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in
// LICENSE.
//
// The argument checks, their order and their messages below, and which part
// of `compile` and `instantiate` happens in the call and which in a task, are
// adapted from WebKit at revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//
//   Source/JavaScriptCore/wasm/js/JSWebAssembly.cpp
//   Source/JavaScriptCore/runtime/DeferredWorkTimer.cpp
//
// They are covered by:
//
// Copyright (C) 2016-2021 Apple Inc. All rights reserved.
// Copyright (C) 2017-2024 Apple Inc. All rights reserved.
//
// Redistribution and use in source and binary forms, with or without
// modification, are permitted provided that the following conditions
// are met:
// 1. Redistributions of source code must retain the above copyright
//    notice, this list of conditions and the following disclaimer.
// 2. Redistributions in binary form must reproduce the above copyright
//    notice, this list of conditions and the following disclaimer in the
//    documentation and/or other materials provided with the distribution.
//
// THIS SOFTWARE IS PROVIDED BY APPLE INC. ``AS IS'' AND ANY
// EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
// IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
// PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL APPLE INC. OR
// CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
// EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
// PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
// PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY
// OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
// (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
// OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

//! `WebAssembly.compile` and `WebAssembly.instantiate`.
//!
//! Each call returns an intrinsic promise at once. What the engine does
//! before it hands the work to another thread happens in the call: the
//! checks of the arguments (a failure rejects the promise, which is already
//! rejected when the call returns), the copy of the bytes (so a later write to
//! the buffer changes nothing) and, for a module that is given, reading the
//! import object and linking it. The rest is a task of the event loop, which
//! runs when the microtasks have drained and is followed by a drain of its
//! own: validating and making the module, linking the imports of a module
//! that was given as bytes, applying the segments, running the start function
//! and resolving the promise. The first task that is ready runs first here;
//! the engine's compile threads can finish in any order.
//!
//! A request is held by the script's microtask machinery, which marks what
//! it names (the promise and the import object) for the collector, and is
//! bounded: [`MAX_DEFERRED`] requests at once, and the bytes of the pending
//! ones count against the realm's buffer budget.

use super::*;

/// The most `compile` and `instantiate` requests that may wait at once.
const MAX_DEFERRED: usize = 4096;

/// A call of `compile` or `instantiate` whose task has yet to run.
pub(in crate::interpreter) struct DeferredWasm {
    realm: Rc<Realm>,
    /// The global the call was made in, which the task runs in: what it
    /// makes (modules, instances, errors) belongs to it.
    global: usize,
    promise: R,
    /// What the request holds of the buffer budget for its bytes.
    reserved: usize,
    work: Work,
}

enum Work {
    /// Validate the bytes and resolve with a module.
    Compile(Vec<u8>, builtins::CompileOptions),
    /// Validate the bytes, make a module, link it to the import object and
    /// resolve with the module and its instance.
    Instantiate {
        bytes: Vec<u8>,
        imports: Option<ObjectRef>,
        options: builtins::CompileOptions,
    },
    /// An instance of a module the script gave, linked in the call: apply its
    /// segments, run its start function and resolve with it.
    Finish {
        module: Rc<ModuleData>,
        linking: Box<Linking>,
        /// The handles the linking made for plain values of reference
        /// imports, whose values no instance holds yet.
        pins: Vec<(u32, Value)>,
    },
    /// The work has been taken.
    Done,
}

impl Drop for DeferredWasm {
    fn drop(&mut self) {
        let realm = &self.realm;
        realm.unreserve(self.reserved);
        if let Work::Finish { linking, pins, .. } = &self.work {
            realm.unreserve(linking.reserved);
            realm.extern_unpin(pins);
        }
        let store = &realm.wasm;
        store.deferred_count.set(store.deferred_count.get() - 1);
    }
}

impl DeferredWasm {
    /// Marks what the request keeps alive.
    pub(in crate::interpreter) fn trace(&self, mark: &mut impl FnMut(&R)) {
        mark(&self.promise);
        if let Work::Finish { linking, .. } = &self.work {
            let offered = &linking.offered;
            for tag in &offered.tags {
                mark(&R::Object(tag.clone()));
            }
            for (_, target) in &offered.scripts {
                mark(&R::Object(target.clone()));
            }
            for target in &offered.functions {
                mark(&R::Object(target.cell.clone()));
            }
            for (_, cell) in &offered.held_functions {
                mark(&R::Object(cell.clone()));
            }
            for (_, cell) in &offered.globals {
                mark(&R::Object(cell.clone()));
            }
            for cell in offered.tables.iter().chain(&offered.memories) {
                mark(&R::Object(cell.clone()));
            }
        }
        if let Work::Instantiate {
            imports: Some(imports),
            ..
        } = &self.work
        {
            mark(&R::Object(imports.clone()));
        }
    }

    /// Does the work of the task: the promise, and how it is to be settled.
    /// An error that is not the script's own ends the run.
    pub(in crate::interpreter) fn run(mut self) -> Result<(R, Result<R, R>), Error> {
        let realm = Rc::clone(&self.realm);
        let runtime = Runtime::new(&realm);
        let site = Site {
            offset: 0,
            text: &[],
        };
        let work = std::mem::replace(&mut self.work, Work::Done);
        realm.unreserve(std::mem::take(&mut self.reserved));
        let previous = realm.current_global();
        realm.enter_global(self.global);
        let result = match work {
            Work::Compile(bytes, options) => runtime
                .wasm_compile_module(bytes, options, site)
                .map(R::Object),
            Work::Instantiate {
                bytes,
                imports,
                options,
            } => {
                let result = runtime.wasm_instantiate_bytes(bytes, options, imports.as_ref(), site);
                // What it made is held by its instance now, or not wanted.
                realm.extern_settle();
                result
            }
            Work::Finish {
                module,
                linking,
                pins,
            } => {
                let result = runtime.wasm_complete(&module, *linking, site);
                realm.extern_unpin(&pins);
                result
            }
            Work::Done => {
                realm.enter_global(previous);
                return Err(Error::Heap);
            }
        };
        let outcome = match result {
            Ok(value) => Ok(Ok(value)),
            Err(error) => runtime.wasm_reason(error, site).map(Err),
        };
        realm.enter_global(previous);
        Ok((self.promise.clone(), outcome?))
    }
}

impl Realm {
    /// The request the last host call made, if it made one.
    pub(in crate::interpreter) fn wasm_take_deferred(&self) -> Option<Box<DeferredWasm>> {
        self.wasm.deferred.take()
    }
}

impl Runtime<'_> {
    /// The value an exception makes a promise reject with. What is not one
    /// ends the run; so does a getter of the script's, which there is no
    /// activation to run in.
    fn wasm_reason(&self, error: Error, site: Site<'_>) -> Result<R, Error> {
        match error {
            Error::Thrown { value, .. } => Ok(value),
            Error::Property => self.realm().property_error(),
            Error::Accessor(_) => Err(self.wasm_refuse(site)),
            other => Err(other),
        }
    }

    /// `promise`, rejected for `error`.
    fn wasm_rejected(&self, promise: R, error: Error, site: Site<'_>) -> Result<R, Error> {
        let reason = self.wasm_reason(error, site)?;
        self.realm().settle(&promise, true, reason)?;
        Ok(promise)
    }

    /// The promise of the call being run, which is the one it began with if
    /// it has had to wait.
    fn wasm_promise(&self) -> Result<R, Error> {
        if let Some(promise) = self.wasm_known("promise") {
            return Ok(promise);
        }
        let promise = self.realm().new_promise()?;
        let fields = &self.realm().wasm.fields;
        fields.borrow_mut().push(("promise", promise.clone()));
        Ok(promise)
    }

    /// Leaves `work` to the event loop and returns `promise`.
    fn wasm_defer(&self, promise: R, work: Work, site: Site<'_>) -> Result<R, Error> {
        let realm = self.realm();
        let reserved = match &work {
            Work::Compile(bytes, _) | Work::Instantiate { bytes, .. } => bytes.len(),
            _ => 0,
        };
        if realm.wasm.deferred_count.get() >= MAX_DEFERRED
            || reserved > MAX_MODULE_BYTES
            || !realm.reserve(reserved)?
        {
            // What a linked module holds goes back with the request.
            if let Work::Finish { linking, pins, .. } = &work {
                realm.unreserve(linking.reserved);
                realm.extern_unpin(pins);
            }
            return Err(self.wasm_out_of_memory(site));
        }
        realm
            .wasm
            .deferred_count
            .set(realm.wasm.deferred_count.get() + 1);
        let request = DeferredWasm {
            realm: Rc::clone(realm),
            global: realm.current_global(),
            promise: promise.clone(),
            reserved,
            work,
        };
        if realm
            .wasm
            .deferred
            .replace(Some(Box::new(request)))
            .is_some()
        {
            return Err(Error::Heap);
        }
        Ok(promise)
    }

    /// `WebAssembly.compile(bytes, options)`.
    pub(crate) fn wasm_compile(
        &self,
        args: &[R],
        construct: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        self.wasm_not_constructor(construct, site)?;
        let promise = self.wasm_promise()?;
        let options = matches!(args.get(1), Some(R::Object(_)));
        let first = args.first().unwrap_or(&UNDEFINED);
        let checked = self
            .wasm_kept_source(first, options, site)
            .and_then(|bytes| {
                let options = self.wasm_options(args, "compile", site)?;
                Ok((bytes, options))
            });
        match checked {
            Ok((bytes, options)) => self.wasm_defer(promise, Work::Compile(bytes, options), site),
            Err(error) => self.wasm_rejected(promise, error, site),
        }
    }

    /// `WebAssembly.instantiate(bytes or module, imports, options)`.
    pub(crate) fn wasm_instantiate_call(
        &self,
        args: &[R],
        construct: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        self.wasm_not_constructor(construct, site)?;
        let promise = self.wasm_promise()?;
        let result = match self.wasm_instantiate_request(promise.clone(), args, site) {
            Ok(result) => Ok(result),
            Err(error) => self.wasm_rejected(promise, error, site),
        };
        // What the call made for the plain values of its imports is pinned
        // by the request if it keeps any, and not wanted otherwise.
        self.realm().extern_settle();
        result
    }

    /// The checks of the arguments of `instantiate`, in the engine's order,
    /// and for a module the linking of its imports.
    fn wasm_instantiate_request(&self, promise: R, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let imports = match args.get(1) {
            None => None,
            Some(value) if value.as_scalar().is_some_and(Word::is_undefined) => None,
            Some(R::Object(object)) => Some(object.clone()),
            Some(_) => {
                return Err(self.wasm_error(
                    "TypeError",
                    "second argument to WebAssembly.instantiate must be undefined or an Object",
                    site,
                ));
            }
        };
        let options = self.wasm_options_object(args, 2, "third", "instantiate", site)?;
        let first = args.first().unwrap_or(&UNDEFINED);
        if let R::Object(object) = first
            && let Some(Slot::Module(module)) = object.wasm_slot()
        {
            // A module is not compiled, so the options are not read.
            return self.wasm_read_imports(module, imports, Destination::Deferred(promise), site);
        }
        // The options are read before the bytes are, as the engine does.
        let options = self.wasm_options_read(options.as_ref(), site)?;
        let bytes = self.wasm_source(first, site)?;
        self.wasm_defer(
            promise,
            Work::Instantiate {
                bytes,
                imports,
                options,
            },
            site,
        )
    }

    pub(super) fn wasm_queue_linked(
        &self,
        promise: R,
        module: Rc<ModuleData>,
        linking: Linking,
        pins: Vec<(u32, Value)>,
        site: Site<'_>,
    ) -> Result<R, Error> {
        self.wasm_defer(
            promise,
            Work::Finish {
                module,
                linking: Box::new(linking),
                pins,
            },
            site,
        )
    }

    /// Validates `bytes` and makes a module of them.
    pub(super) fn wasm_compile_module(
        &self,
        bytes: Vec<u8>,
        options: builtins::CompileOptions,
        site: Site<'_>,
    ) -> Result<ObjectRef, Error> {
        if let Some(message) = self.wasm_check(&bytes, site)? {
            return Err(self.wasm_error("CompileError", &message, site));
        }
        let parsed = wasm_module::parse(&bytes).map_err(|_| Error::Heap)?;
        if let Some(message) = options.check(&parsed) {
            return Err(self.wasm_error("CompileError", &message, site));
        }
        drop(parsed);
        self.wasm_new_module(bytes, options, site)
    }

    /// The `{ module, instance }` that `instantiate` resolves with.
    fn wasm_instantiate_bytes(
        &self,
        bytes: Vec<u8>,
        options: builtins::CompileOptions,
        imports: Option<&ObjectRef>,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let module = self.wasm_compile_module(bytes, options, site)?;
        let Some(Slot::Module(data)) = module.wasm_slot() else {
            return Err(Error::Heap);
        };
        self.wasm_read_imports(data, imports.cloned(), Destination::Bytes(module), site)
    }

    pub(super) fn wasm_pair(&self, module: &ObjectRef, instance: R) -> Result<R, Error> {
        let realm = self.realm();
        let result = realm.create(None)?;
        let id = result.object()?.0.id;
        for (name, value) in [
            ("module", module.0.id),
            ("instance", instance.object()?.0.id),
        ] {
            if !matches!(
                realm
                    .space
                    .create_data_property(id, &PropertyKey::from(name), value),
                Ok(true)
            ) {
                return Err(Error::Heap);
            }
        }
        if let Some(WasmWork::Call(work)) = realm.wasm.pending.borrow_mut().as_mut() {
            work.start_result = Some(result.clone());
        }
        Ok(result)
    }
}
