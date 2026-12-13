// SPDX-License-Identifier: BSD-3-Clause
//! Direct calls of `JSON.parse` and `JSON.stringify`.
//!
//! Like the `Object` functions beside it, a call is resolved at compile time
//! when `JSON` is the unshadowed global, and has its own host variant so that
//! no other dispatch table sees it. `JSON` is not a value: `typeof JSON`, a
//! binding to it, or any other member of it is not supported. The behaviour
//! lives in `interpreter::object`.

use crate::interpreter::{Error, JsonMethod, Runtime, RuntimeValue, Site};

/// The `JSON` function a call names, if it is one this engine implements.
pub(super) fn resolve(name: &str) -> Option<JsonMethod> {
    JsonMethod::from_name(name)
}

/// Runs `method`. `call` is the source text of the call expression and
/// `offset` the call instruction, from which an exception unwinds.
pub(super) fn call(
    method: JsonMethod,
    args: &[RuntimeValue],
    runtime: Runtime<'_>,
    offset: usize,
    call: &[u16],
) -> Result<RuntimeValue, Error> {
    runtime.json_method(method, args, Site { offset, text: call })
}

use super::{Callee, Compiler, Host, Register, Unsigned, conversion::Hint, opcode};

impl Compiler<'_> {
    /// Only boxed numbers and strings invoke conversion hooks. The replacer
    /// list must survive those hooks even if they mutate the original array.
    pub(super) fn prepare_json_gap(
        &mut self,
        inputs: &mut [i32],
        call: (usize, usize),
    ) -> super::Result<()> {
        let gap = inputs[2];
        let kind = self.emit_call(
            Callee::Host(Host::Json(JsonMethod::GapType)),
            &[gap],
            call,
            false,
        )?;
        let list = self.snapshot(inputs[1])?;
        let converted = self.snapshot(gap)?;
        let number = self.out.new_label();
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jundefined_or_null"), &[Register(kind)], done)?;
        let keys = self.emit_call(
            Callee::Host(Host::Json(JsonMethod::PropertyList)),
            &[list],
            call,
            false,
        )?;
        self.mov(list, keys)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(kind)], number)?;
        let primitive = self.primitive(gap, call, Hint::String)?;
        let text = self.emit_call(
            Callee::Host(Host::FunctionString),
            &[primitive],
            call,
            false,
        )?;
        self.mov(converted, text)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(number)?;
        let primitive = self.primitive(gap, call, Hint::Number)?;
        self.emit(
            "op_to_number",
            &[Register(converted), Register(primitive), Unsigned(0)],
        )?;
        self.out.bind(done)?;
        inputs[1] = list;
        inputs[2] = converted;
        Ok(())
    }
}
