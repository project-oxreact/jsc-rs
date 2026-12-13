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

use super::{BinaryOp, Word};
use crate::interpreter::{ObjectMethod, ReflectMethod};

impl Compiler<'_> {
    fn json_step(&mut self, method: JsonMethod, args: &[i32]) -> super::Result<i32> {
        self.emit_call(Callee::Host(Host::Json(method)), args, (0, 0), false)
    }

    // Capture the length or enumerable own string keys before visiting any
    // children. Both operations can invoke proxy traps and throw.
    fn json_keys(&mut self, value: i32, list: Option<i32>) -> super::Result<i32> {
        let array = self.json_step(JsonMethod::Array, &[value])?;
        let object = self.out.new_label();
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(array)], object)?;
        let keys = self.array_like_length(value, (0, 0))?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(object)?;
        if let Some(list) = list {
            self.mov(keys, list)?;
            self.out
                .branch(opcode("op_jnundefined_or_null"), &[Register(list)], done)?;
        }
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
        let keys = self.json_keys(value, None)?;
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

impl Compiler<'_> {
    // The list is captured before space is converted. Only string and number
    // primitives and wrappers participate. Convert before deduplication.
    fn json_list(&mut self, replacer: i32, callable: i32) -> super::Result<i32> {
        use JsonMethod::*;
        let undef = self.constant(Word::UNDEFINED)?;
        let result = self.snapshot(undef)?;
        let step = self.out.new_label();
        let skip = self.out.new_label();
        let finish = self.out.new_label();
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(callable)], done)?;
        let array = self.json_step(Array, &[replacer])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(array)], done)?;
        let length = self.array_like_length(replacer, (0, 0))?;
        let list = self.json_step(EmptyList, &[])?;
        let zero = self.constant(Word::from_i32(0))?;
        let index = self.snapshot(zero)?;
        let count = self.snapshot(zero)?;
        self.out.bind(step)?;
        let more = self.binary(BinaryOp::Lt, index, length, 0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(more)], finish)?;
        let item = self.get_member((replacer, index))?;
        let allowed = self.json_step(ListItem, &[item])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(allowed)], skip)?;
        let primitive = self.string_argument(item, (0, 0))?;
        let name = self.local()?;
        self.emit("op_to_string", &[Register(name), Register(primitive)])?;
        self.set_member((list, count), name, true)?;
        self.emit("op_inc", &[Register(count), Unsigned(0)])?;
        self.out.bind(skip)?;
        self.emit("op_inc", &[Register(index), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], step)?;
        self.out.bind(finish)?;
        let unique = self.json_step(PropertyList, &[list])?;
        self.mov(result, unique)?;
        self.out.bind(done)?;
        Ok(result)
    }

    // Space and post-replacer values both perform observable coercion
    // only for boxed strings and numbers.
    fn json_unbox(&mut self, value: i32) -> super::Result<i32> {
        let kind = self.json_step(JsonMethod::GapType, &[value])?;
        let result = self.snapshot(value)?;
        let number = self.out.new_label();
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jundefined_or_null"), &[Register(kind)], done)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(kind)], number)?;
        let primitive = self.string_argument(value, (0, 0))?;
        self.emit("op_to_string", &[Register(result), Register(primitive)])?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(number)?;
        let primitive = self.primitive(value, (0, 0), Hint::Number)?;
        self.emit(
            "op_to_number",
            &[Register(result), Register(primitive), Unsigned(0)],
        )?;
        self.out.bind(done)?;
        Ok(result)
    }

    pub(super) fn json_stringify_frame(&mut self, first: i32) -> super::Result<i32> {
        use JsonMethod::*;
        let replacer = first + 1;
        let callable =
            self.emit_call(Callee::Host(Host::IsCallable), &[replacer], (0, 0), false)?;
        let list = self.json_list(replacer, callable)?;
        let gap = self.json_unbox(first + 2)?;
        let slow = self.out.new_label();
        let next = self.out.new_label();
        let close = self.out.new_label();
        let replace = self.out.new_label();
        let write = self.out.new_label();
        let finish = self.out.new_label();
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(callable)], slow)?;
        self.out
            .branch(opcode("op_jnundefined_or_null"), &[Register(list)], slow)?;
        let result = self.json_step(Stringify, &[first, gap])?;
        let null = self.constant(Word::NULL)?;
        let retry = self.binary(BinaryOp::StrictEq, result, null, 0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(retry)], done)?;
        self.out.bind(slow)?;
        let state = self.json_step(Begin, &[first, gap])?;
        self.out.bind(next)?;
        let key = self.json_step(Next, &[state])?;
        self.out
            .branch(opcode("op_jundefined_or_null"), &[Register(key)], close)?;
        let holder = self.json_step(Holder, &[state])?;
        let value = self.get_member((holder, key))?;
        let check = self.json_step(Hook, &[value])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(check)], replace)?;
        let hook = self.iterator_member(value, "toJSON")?;
        let valid = self.emit_call(Callee::Host(Host::IsCallable), &[hook], (0, 0), false)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(valid)], replace)?;
        let converted = self.emit_call_with_receiver(
            Callee::Register(hook),
            &[key],
            (0, 0),
            false,
            Some(value),
        )?;
        self.mov(value, converted)?;
        self.out.bind(replace)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(callable)], write)?;
        let replaced = self.emit_call_with_receiver(
            Callee::Register(replacer),
            &[key, value],
            (0, 0),
            false,
            Some(holder),
        )?;
        self.mov(value, replaced)?;
        self.out.bind(write)?;
        let value = self.json_unbox(value)?;
        let descend = self.json_step(Emit, &[state, value])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(descend)], next)?;
        let keys = self.json_keys(value, Some(list))?;
        self.json_step(Enter, &[state, value, keys])?;
        self.out.branch(opcode("op_jmp"), &[], next)?;
        self.out.bind(close)?;
        let root = self.json_step(AtRoot, &[state])?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(root)], finish)?;
        self.json_step(Leave, &[state])?;
        self.out.branch(opcode("op_jmp"), &[], next)?;
        self.out.bind(finish)?;
        let text = self.json_step(Finish, &[state])?;
        self.mov(result, text)?;
        self.out.bind(done)?;
        Ok(result)
    }
}
