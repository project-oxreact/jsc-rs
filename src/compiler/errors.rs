// SPDX-License-Identifier: BSD-3-Clause
//! Native errors run in their constructor's realm. Reading new.target.prototype,
//! converting the message and copying the cause may each reenter script.

use super::*;
use conversion::Hint;

impl Compiler<'_> {
    pub(super) fn error_frame(&mut self, kind: usize, construct: bool) -> Result<(i32, usize)> {
        let first = FIRST_ARGUMENT as i32;
        let target = if construct {
            first - 1
        } else {
            interpreter::CALLEE as i32
        };
        let prototype = self.iterator_member(target, "prototype")?;
        let error = self.emit_call(
            Callee::Host(Host::AllocateError(kind)),
            &[target, prototype],
            (0, 0),
            false,
        )?;
        let undefined = self.constant(Word::UNDEFINED)?;
        let options = first + 1;
        let skip = self.out.new_label();
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(first), Register(undefined)],
            skip,
        )?;
        let text = self.error_text(first)?;
        self.error_property(error, "message", text)?;
        self.out.bind(skip)?;

        let done = self.out.new_label();
        let object = self.conversion_test("op_is_object", options)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(object)], done)?;
        let key = self.constant(RuntimeValue::text("cause"))?;
        let has = self.emit_call(
            Callee::Host(Host::Reflect(interpreter::ReflectMethod::Has)),
            &[options, key],
            (0, 0),
            false,
        )?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(has)], done)?;
        let cause = self.get_member((options, key))?;
        self.define_data(error, key, cause, interpreter::METHOD_ATTRIBUTES)?;
        self.out.bind(done)?;
        Ok((error, 2))
    }

    fn error_property(&mut self, error: i32, name: &str, value: i32) -> Result<()> {
        let key = self.constant(RuntimeValue::text(name))?;
        self.define_data(error, key, value, interpreter::METHOD_ATTRIBUTES)
    }

    fn error_text(&mut self, input: i32) -> Result<i32> {
        let value = self.primitive(input, (0, 0), Hint::Join)?;
        self.emit_call(
            Callee::Host(Host::ToStringSymbolCheck),
            &[value],
            (0, 0),
            false,
        )?;
        self.emit_call(Callee::Host(Host::ToStringValue), &[value], (0, 0), false)
    }
}
