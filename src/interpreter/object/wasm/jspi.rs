// SPDX-License-Identifier: BSD-3-Clause
//! JavaScript Promise integration: `WebAssembly.promising` and
//! `WebAssembly.Suspending`. Behaviour and messages follow
//! `WebAssemblyPromising.cpp` and `WebAssemblySuspending.cpp` of WebKit
//! revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
//!
//! A call of a promising function runs as the body of an async function does:
//! a frame of its own that settles a promise. A call of a suspending import
//! from it leaves that frame to await what the function returned, and resumes
//! it with the result. Only the Wasm frames of that one invocation may be
//! left, so no script frame is ever suspended.

use super::*;

/// A suspending import was reached with no promising call in progress.
pub(super) const OUTSIDE: &str = "Suspending function called outside of a promising() context";
/// Script is between the suspending import and the promising call.
pub(super) const BETWEEN: &str =
    "JavaScript frames found between WebAssembly.Suspending and WebAssembly.promising";

impl ObjectRef {
    /// Whether this is the function a `Suspending` import binding calls.
    pub(super) fn is_suspending_import(&self) -> bool {
        matches!(
            self.host_constructor(),
            Some(HostConstructor::Wasm(WasmFunction::SuspendingCall))
        )
    }
}

impl Runtime<'_> {
    pub(super) fn wasm_suspend_error(&self, message: &str, site: Site<'_>) -> Error {
        self.wasm_error("SuspendError", message, site)
    }

    /// A function object of `kind` that keeps `target`.
    fn wasm_bound_intrinsic(&self, kind: WasmFunction, target: &ObjectRef) -> Result<R, Error> {
        let realm = self.realm();
        let parent = realm.prototypes()?.function_prototype;
        let value = realm
            .dynamic_intrinsic(parent, kind.name(), HostConstructor::Wasm(kind))
            .map_err(|_| Error::Heap)?;
        let function = realm.load(value)?;
        realm.hold_at(function.object()?, target, 1)?;
        Ok(function)
    }

    /// The function that the binding of a `Suspending` import calls, when
    /// `value` is one.
    pub(super) fn wasm_suspending_import(&self, value: &R) -> Result<Option<R>, Error> {
        let R::Object(object) = value else {
            return Ok(None);
        };
        if !matches!(object.wasm_slot(), Some(Slot::Suspending)) {
            return Ok(None);
        }
        let wrapped = self
            .realm()
            .held_at(object.identity(), 0)?
            .ok_or(Error::Heap)?;
        self.wasm_bound_intrinsic(WasmFunction::SuspendingCall, wrapped.object()?)
            .map(Some)
    }

    /// `WebAssembly.promising`, `new WebAssembly.Suspending`, and the calls of
    /// the functions they make. `callee` is the function object called.
    pub(crate) fn wasm_promise_function(
        &self,
        function: WasmFunction,
        callee: &R,
        args: &[R],
        construct: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let first = args.first().unwrap_or(&UNDEFINED);
        match function {
            WasmFunction::Suspending => {
                self.requires_new_wasm("WebAssembly.Suspending", construct, site)?;
                if args.len() != 1 {
                    return Err(self.throw_type_error(
                        "new WebAssembly.Suspending() requires 1 argument",
                        site,
                    ));
                }
                let target = match first {
                    R::Object(target) if target.is_callable()? => target,
                    _ => {
                        return Err(self.throw_type_error("Argument 0 must be a function", site));
                    }
                };
                let realm = self.realm();
                let prototype = realm.prototypes()?.wasm.ok_or(Error::Heap)?.suspending;
                let cell = realm.new_wasm_cell(Some(Slot::Suspending), Some(prototype))?;
                realm.hold_at(&cell, target, 0)?;
                Ok(R::Object(cell))
            }
            WasmFunction::Promising => {
                self.wasm_not_constructor(construct, site)?;
                match first {
                    R::Object(target) if target.is_wasm_function() => {
                        self.wasm_bound_intrinsic(WasmFunction::Promised, target)
                    }
                    _ => Err(self.throw_type_error(
                        "Argument 0 must be a WebAssembly exported function",
                        site,
                    )),
                }
            }
            WasmFunction::Promised => {
                self.wasm_not_constructor(construct, site)?;
                let realm = self.realm();
                let target = realm
                    .held_at(callee.object()?.identity(), 1)?
                    .ok_or(Error::Heap)?;
                let promise = realm.new_promise()?;
                match WasmWork::new(realm, target.object()?, args.to_vec()) {
                    Ok(mut work) => {
                        work.promise_result(promise.clone());
                        realm.wasm.pending.replace(Some(work));
                    }
                    Err(Error::StackOverflow) => {
                        let reason = realm.exception(
                            "RangeError",
                            R::text("Maximum call stack size exceeded."),
                        )?;
                        realm.settle(&promise, true, reason)?;
                    }
                    Err(error) => return Err(error),
                }
                Ok(promise)
            }
            // Script reaches the binding only through a Wasm export, which
            // does not call it as a function.
            WasmFunction::SuspendingCall => Err(self.wasm_suspend_error(OUTSIDE, site)),
            _ => Err(self.wasm_refuse(site)),
        }
    }
}
