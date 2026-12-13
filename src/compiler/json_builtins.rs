// SPDX-License-Identifier: BSD-3-Clause
//! VM bytecode for the observable steps of JSON operations.
use crate::interpreter::{Error, JsonMethod, Runtime, RuntimeValue, Site};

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

use super::{BinaryOp, Word};
use crate::interpreter::{ObjectMethod, ReflectMethod};

impl Compiler<'_> {
    fn json_step(&mut self, method: JsonMethod, args: &[i32]) -> super::Result<i32> {
        self.emit_call(Callee::Host(Host::Json(method)), args, (0, 0), false)
    }

    // Capture the length or enumerable own string keys before visiting any
    // children. Both operations can invoke proxy traps and throw.
    fn json_keys(&mut self, value: i32) -> super::Result<i32> {
        let array = self.emit_call(Callee::Host(Host::IsArray), &[value], (0, 0), false)?;
        let object = self.out.new_label();
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(array)], object)?;
        let keys = self.array_like_length(value, (0, 0))?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(object)?;
        let names = self.object_with_proxy(ObjectMethod::Keys, &[value], (0, 0))?;
        self.mov(keys, names)?;
        self.out.bind(done)?;
        Ok(keys)
    }

    pub(super) fn json_parse_frame(&mut self, first: i32) -> super::Result<i32> {
        use JsonMethod::*;
        let reviver = first + 1;
        let text = self.string_argument(first, (0, 0))?;
        let callable = self.emit_call(Callee::Host(Host::IsCallable), &[reviver], (0, 0), false)?;
        let plain = self.out.new_label();
        let next = self.out.new_label();
        let leave = self.out.new_label();
        let invoke = self.out.new_label();
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(callable)], plain)?;
        let state = self.json_step(Revive, &[text])?;
        self.out.bind(next)?;
        let key = self.json_step(Next, &[state])?;
        self.out
            .branch(opcode("op_jundefined_or_null"), &[Register(key)], leave)?;
        let holder = self.json_step(Holder, &[state])?;
        let value = self.get_member((holder, key))?;
        let object = self.conversion_test("op_is_object", value)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(object)], invoke)?;
        let keys = self.json_keys(value)?;
        self.json_step(Enter, &[state, value, keys])?;
        self.out.branch(opcode("op_jmp"), &[], next)?;
        self.out.bind(leave)?;
        let child = self.json_step(Leave, &[state])?;
        self.mov(value, child)?;
        let parent = self.json_step(Holder, &[state])?;
        self.mov(holder, parent)?;
        let name = self.json_step(Key, &[state])?;
        self.mov(key, name)?;
        self.out.bind(invoke)?;
        let context = self.json_step(Context, &[state, value])?;
        let answer = self.emit_call_with_receiver(
            Callee::Register(reviver),
            &[key, value, context],
            (0, 0),
            false,
            Some(holder),
        )?;
        let root = self.json_step(AtRoot, &[state])?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(root)], done)?;
        self.json_write_back(holder, key, answer)?;
        self.out.branch(opcode("op_jmp"), &[], next)?;
        self.out.bind(plain)?;
        let parsed = self.json_step(Parse, &[text])?;
        self.mov(answer, parsed)?;
        self.out.bind(done)?;
        Ok(answer)
    }

    // Use the non-throwing internal methods. A false result is ignored, but
    // an exception from a proxy supplied by an earlier callback propagates.
    fn json_write_back(&mut self, holder: i32, key: i32, value: i32) -> super::Result<()> {
        let create = self.out.new_label();
        let done = self.out.new_label();
        let undefined = self.constant(Word::UNDEFINED)?;
        let remove = self.binary(BinaryOp::StrictEq, value, undefined, 0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(remove)], create)?;
        self.emit_call(
            Callee::Host(Host::Reflect(ReflectMethod::DeleteProperty)),
            &[holder, key],
            (0, 0),
            false,
        )?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(create)?;
        let null = self.constant(Word::NULL)?;
        let desc = self.emit_call(
            Callee::Host(Host::ObjectCreateTarget),
            &[null, undefined],
            (0, 0),
            false,
        )?;
        let yes = self.constant(Word::TRUE)?;
        for (field, v) in [
            ("value", value),
            ("writable", yes),
            ("enumerable", yes),
            ("configurable", yes),
        ] {
            let name = self.constant(RuntimeValue::text(field))?;
            self.set_member((desc, name), v, true)?;
        }
        self.emit_call(
            Callee::Host(Host::Reflect(ReflectMethod::DefineProperty)),
            &[holder, key, desc],
            (0, 0),
            false,
        )?;
        self.out.bind(done)?;
        Ok(())
    }
}
