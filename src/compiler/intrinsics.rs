// SPDX-License-Identifier: BSD-3-Clause
//! Shared bytecode for first-class builtins. Argument expressions finish in
//! the caller. Conversions run in the callee, using the same budget and
//! exception handlers as calls made by script.

use super::builtins::StringMethod;
use super::*;
use crate::interpreter::{
    BuiltinFrame, Error as VmError, ObjectPrototypeMethod, ScriptHost, TypedOp,
};
use conversion::Hint;

impl ScriptHost for Builtin {
    fn collection_scope(self) -> Option<crate::heap::CollectionScope> {
        if let Host::CollectGarbage(scope) = self.host {
            Some(scope)
        } else {
            None
        }
    }

    fn read_global(self) -> Option<(u32, bool, bool)> {
        if let Host::ReadGlobal {
            key,
            check_lexical,
            typeof_,
        } = self.host
        {
            Some((key, check_lexical, typeof_))
        } else {
            None
        }
    }

    fn missing_intrinsic(receiver: &RuntimeValue, key: &RuntimeValue) -> bool {
        builtins::missing_intrinsic(receiver, key)
    }

    fn deferred_observation(
        self,
        table: &crate::modules::DeferredMap,
        args: &[RuntimeValue],
    ) -> Option<usize> {
        use crate::interpreter::{
            ObjectMethod as O, ObjectPrototypeMethod as P, ReflectMethod as R,
        };
        let key = match self.host {
            Host::DefinePropertyFinish(_)
            | Host::DefinePropertiesCommitAt
            | Host::Object(O::GetOwnPropertyDescriptor | O::HasOwn | O::DefineProperty)
            | Host::ObjectPrototype(
                P::HasOwnProperty
                | P::PropertyIsEnumerable
                | P::LookupGetter
                | P::LookupSetter
                | P::DefineGetter
                | P::DefineSetter,
            )
            | Host::Reflect(
                R::Get
                | R::Has
                | R::DeleteProperty
                | R::GetOwnPropertyDescriptor
                | R::DefineProperty,
            ) => args.get(1),
            Host::Object(
                O::Keys
                | O::Values
                | O::Entries
                | O::GetOwnPropertyDescriptors
                | O::GetOwnPropertyNames
                | O::GetOwnPropertySymbols
                | O::Freeze
                | O::Seal
                | O::IsFrozen
                | O::IsSealed,
            )
            | Host::ObjectEnumerableKeys(_)
            | Host::ObjectSpreadKeys
            // A namespace given as a property list or as a descriptor.
            | Host::DefinePropertiesPlan
            | Host::DescriptorPrepare
            | Host::Reflect(R::OwnKeys) => None,
            _ => return None,
        };
        table.pending(args.first()?, key)
    }

    fn native_frame(self) -> Option<&'static str> {
        self.frame_name()
    }

    fn prints(self) -> bool {
        matches!(self.host, Host::Print)
    }

    fn caller_source_origin(self) -> bool {
        matches!(self.host, Host::CallerSourceOrigin)
    }

    fn jsc_stack(self) -> bool {
        matches!(self.host, Host::JscStack)
    }

    fn at_call_site(self, call: (usize, usize)) -> Self {
        Self { call, ..self }
    }

    fn compile_builtin(method: BuiltinFrame) -> std::result::Result<Block<Self>, VmError> {
        compile_frame(method).map_err(|_| VmError::Unsupported {
            offset: 0,
            opcode: "builtin bytecode limit",
        })
    }
}

fn compile_frame(method: BuiltinFrame) -> Result<Block<Builtin>> {
    let mut scopes = Vec::new();
    let mut functions = FunctionTable::default();
    let program = Program::default();
    let refs = arguments::references(&program);
    let names = block_functions::block_names(&program);
    let mut compiler = Compiler::new(&mut scopes, &mut functions, false, &refs, &names);
    compiler.strict = true;
    compiler.emit("op_enter", &[])?;
    let (value, parameters) = compiler.intrinsic(method)?;
    // Array.fromAsync always returns an object. Its constructor may have
    // produced a proxy, so run Get(result, "then") as an ordinary VM read.
    let async_result_then = if method == BuiltinFrame::Array(interpreter::ArrayBuiltin::FromAsync) {
        Some(compiler.iterator_member(value, "then")?)
    } else {
        None
    };
    compiler.emit("op_ret", &[Register(value)])?;
    // Async builtins get a realm-owned promise and suspend on the same
    // stack as script async functions. Their function objects stay native.
    let kind = if method.is_async() {
        FunctionKind::Async {
            name: None,
            length: 0,
            class_member: false,
        }
    } else {
        FunctionKind::Callable
    };
    let mut block = compiler.finish(parameters, kind)?;
    block.async_result_then = async_result_then;
    Ok(block)
}

impl Compiler<'_> {
    /// An argument of `print`: a typed array with a hook for its string form
    /// converts with the string hint as `String(value)` does, running each hook
    /// as an ordinary call. Any other value is left to the host, which
    /// formats it and throws for a symbol as it always did.
    pub(super) fn print_argument(
        &mut self,
        input: i32,
        before: &[i32],
        call: (usize, usize),
    ) -> Result<i32> {
        if input >= FIRST_CONSTANT_REGISTER {
            return Ok(input);
        }
        let result = self.snapshot(input)?;
        let hook = self.emit_call(Callee::Host(Host::PrintHook), &[input], call, false)?;
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(hook)], done)?;
        // The arguments before this one convert first. The host throws for a
        // symbol among them before any hook of this one runs.
        if !before.is_empty() {
            self.emit_call(Callee::Host(Host::PrintPrefix), before, call, false)?;
        }
        let text = self.string_argument(input, call)?;
        self.mov(result, text)?;
        self.out.bind(done)?;
        Ok(result)
    }

    /// `print(...)` through a function object: every argument converts left to
    /// right, then the host prints them.
    fn print_frame(
        &mut self,
        first: i32,
        count: usize,
        call: (usize, usize),
    ) -> Result<(i32, usize)> {
        let mut converted = Vec::with_capacity(count);
        for index in 0..count {
            let argument = self.print_argument(first + index as i32, &converted, call)?;
            converted.push(argument);
        }
        let value = self.emit_call(Callee::Host(Host::Print), &converted, call, false)?;
        Ok((value, count))
    }

    /// `DataView.prototype.get<Type>` and `set<Type>` with an object argument: `ToIndex` of the
    /// byte offset, then the value of a setter, then the byte order, each as the engine
    /// converts them, and the bounds and detach checks last.
    fn data_view_access_frame(
        &mut self,
        element: crate::buffers::ElementType,
        set: bool,
    ) -> Result<(i32, usize)> {
        let receiver = FIRST_ARGUMENT as i32 - 1;
        let first = FIRST_ARGUMENT as i32;
        let raw = self.primitive(first, (0, 0), Hint::Number)?;
        // A negative or too large index throws before the value converts.
        let index = self.typed_step(TypedOp::DataViewIndex, &[raw])?;
        let (inputs, count) = if set {
            let value = self.primitive(first + 1, (0, 0), Hint::Element)?;
            (vec![receiver, index, value, first + 2], 3)
        } else {
            (vec![receiver, index, first + 1], 2)
        };
        let result = self.typed_step(TypedOp::DataViewAccess(element, set), &inputs)?;
        Ok((result, count))
    }

    /// `TypedArray.prototype.set` for an array-like source. The target is the
    /// receiver, followed by the source and optional offset. The target length
    /// is captured after offset conversion and before the source length Get,
    /// then each source element is read and converted observable.
    fn typed_set_array_like_frame(&mut self) -> Result<(i32, usize)> {
        let target = FIRST_ARGUMENT as i32 - 1;
        let source = FIRST_ARGUMENT as i32;
        let raw_offset = source + 1;
        let offset = self.primitive(raw_offset, (0, 0), Hint::Number)?;
        let offset = self.typed_step(TypedOp::SetOffset, &[offset])?;
        let target_length = self.typed_step(TypedOp::Length { validate: true }, &[target])?;
        let length_key = self.constant(RuntimeValue::text("length"))?;
        let raw_length = self.get_member((source, length_key))?;
        let raw_length = self.primitive(raw_length, (0, 0), Hint::Number)?;
        let source_length = self.emit_call(
            Callee::Host(Host::ArrayIncludesLength),
            &[raw_length],
            (0, 0),
            false,
        )?;
        let end = self.binary(BinaryOp::Add, offset, source_length, 0)?;
        let too_long = self.binary(BinaryOp::Gt, end, target_length, 0)?;
        let in_range = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(too_long)], in_range)?;
        self.throw_error(
            "RangeError",
            "Range consisting of offset and length are out of bounds",
        )?;
        self.out.bind(in_range)?;
        let zero = self.constant(Word::from_i32(0))?;
        let index = self.snapshot(zero)?;
        let step = self.out.new_label();
        let done = self.out.new_label();
        self.out.bind(step)?;
        let more = self.binary(BinaryOp::Lt, index, source_length, 0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(more)], done)?;
        let value = self.get_member((source, index))?;
        let converted = self.primitive(value, (0, 0), Hint::Element)?;
        let destination = self.binary(BinaryOp::Add, offset, index, 0)?;
        let strict = self.strict;
        self.strict = true;
        let written = self.set_member((target, destination), converted, false);
        self.strict = strict;
        written?;
        self.emit("op_inc", &[Register(index), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], step)?;
        self.out.bind(done)?;
        let undefined = self.constant(Word::UNDEFINED)?;
        Ok((undefined, 2))
    }

    /// `__lookupGetter__` and `__lookupSetter__`. With a proxy on the chain
    /// each step runs `getOwnPropertyDescriptor` and `getPrototypeOf` here, so
    /// that their traps can.
    fn lookup_accessor_frame(
        &mut self,
        method: ObjectPrototypeMethod,
        half: ObjectPrototypeMethod,
        receiver: i32,
        key: i32,
        call: (usize, usize),
    ) -> Result<i32> {
        use crate::interpreter::ReflectMethod;
        let result = self.local()?;
        let plain = self.out.new_label();
        let done = self.out.new_label();
        let traps = self.emit_call(
            Callee::Host(Host::ObjectPrototype(
                ObjectPrototypeMethod::LookupNeedsTraps,
            )),
            &[receiver, key],
            call,
            false,
        )?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(traps)], plain)?;

        let cursor = self.local()?;
        self.mov(cursor, receiver)?;
        let step = self.out.new_label();
        let next = self.out.new_label();
        self.out.bind(step)?;
        let descriptor = self.emit_call(
            Callee::Host(Host::Reflect(ReflectMethod::GetOwnPropertyDescriptor)),
            &[cursor, key],
            call,
            false,
        )?;
        self.out.branch(
            opcode("op_jundefined_or_null"),
            &[Register(descriptor)],
            next,
        )?;
        let found = self.emit_call(
            Callee::Host(Host::ObjectPrototype(half)),
            &[descriptor],
            call,
            false,
        )?;
        self.mov(result, found)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(next)?;
        let prototype = self.emit_call(
            Callee::Host(Host::Reflect(ReflectMethod::GetPrototypeOf)),
            &[cursor],
            call,
            false,
        )?;
        self.mov(cursor, prototype)?;
        self.out
            .branch(opcode("op_jnundefined_or_null"), &[Register(cursor)], step)?;
        let undefined = self.constant(Word::UNDEFINED)?;
        self.mov(result, undefined)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        self.out.bind(plain)?;
        let answer = self.emit_call(
            Callee::Host(Host::ObjectPrototype(method)),
            &[receiver, key],
            call,
            false,
        )?;
        self.mov(result, answer)?;
        self.out.bind(done)?;
        Ok(result)
    }

    /// The options of a base64 function: each property is read here, so a
    /// getter runs, and checked before the next one is read. The register
    /// returned holds `undefined` or a plain record of the two values.
    fn uint8_options_frame(
        &mut self,
        function: crate::interpreter::Uint8Function,
        inputs: &[i32],
        options: i32,
        call: (usize, usize),
    ) -> Result<i32> {
        use crate::interpreter::{Uint8Function as F, Uint8Step as S};
        let step = |step| Callee::Host(Host::Uint8Option(function, step));
        let result = self.local()?;
        self.mov(result, options)?;
        let done = self.out.new_label();
        let present = self.emit_call(step(S::Check), inputs, call, false)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(present)], done)?;
        let second = if function == F::ToBase64 {
            "omitPadding"
        } else {
            "lastChunkHandling"
        };
        let mut values = [0; 2];
        for (slot, (name, check)) in [("alphabet", S::Alphabet), (second, S::Second)]
            .into_iter()
            .enumerate()
        {
            let key = self.constant(RuntimeValue::text(name))?;
            let value = self.get_member((options, key))?;
            values[slot] = self.emit_call(step(check), &[value], call, false)?;
        }
        let record = self.emit_call(step(S::Pack), &values, call, false)?;
        self.mov(result, record)?;
        self.out.bind(done)?;
        Ok(result)
    }

    /// `TypedArray.prototype.set` with a typed-array source and object offset.
    /// The offset converts first, then the target and source are validated and
    /// the range check uses their lengths at that point, before the overlap-safe
    /// typed copy.
    fn typed_set_typed_offset_frame(&mut self) -> Result<(i32, usize)> {
        let target = FIRST_ARGUMENT as i32 - 1;
        let source = FIRST_ARGUMENT as i32;
        let raw_offset = source + 1;
        let offset = self.primitive(raw_offset, (0, 0), Hint::Number)?;
        let offset = self.typed_step(TypedOp::SetOffset, &[offset])?;
        let target_length = self.typed_step(TypedOp::Length { validate: true }, &[target])?;
        let source_length = self.typed_step(TypedOp::Length { validate: true }, &[source])?;
        let end = self.binary(BinaryOp::Add, offset, source_length, 0)?;
        let too_long = self.binary(BinaryOp::Gt, end, target_length, 0)?;
        let in_range = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(too_long)], in_range)?;
        self.throw_error(
            "RangeError",
            "Range consisting of offset and length are out of bounds",
        )?;
        self.out.bind(in_range)?;
        self.typed_step(TypedOp::SetTyped, &[target, source, offset])?;
        let undefined = self.constant(Word::UNDEFINED)?;
        Ok((undefined, 2))
    }

    /// `TypedArray.prototype.fill` with an observable value or offset. The
    /// pinned order validates the target, captures its length, converts the
    /// value, then start and end, re-reads the live length, and fills without
    /// converting the value again.
    fn typed_fill_observable_frame(&mut self) -> Result<(i32, usize)> {
        use super::array_slice::Step;
        let target = FIRST_ARGUMENT as i32 - 1;
        let value = FIRST_ARGUMENT as i32;
        let raw_start = value + 1;
        let raw_end = value + 2;
        let length = self.typed_step(TypedOp::Length { validate: true }, &[target])?;
        let converted = self.primitive(value, (0, 0), Hint::Element)?;
        self.typed_step(TypedOp::FillValue, &[target, converted])?;
        let start = self.primitive(raw_start, (0, 0), Hint::Number)?;
        let start = self.slice_step(Step::Start, &[start, length], (0, 0))?;
        let end = self.primitive(raw_end, (0, 0), Hint::Number)?;
        let end = self.slice_step(Step::End, &[end, length, raw_end], (0, 0))?;
        let updated = self.typed_step(TypedOp::Length { validate: true }, &[target])?;
        let longer = self.binary(BinaryOp::Gt, end, updated, 0)?;
        let clamp = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(longer)], clamp)?;
        self.mov(end, updated)?;
        self.out.bind(clamp)?;
        let done = self.out.new_label();
        let more = self.binary(BinaryOp::Lt, start, end, 0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(more)], done)?;
        let index = self.snapshot(start)?;
        let step = self.out.new_label();
        self.out.bind(step)?;
        let more = self.binary(BinaryOp::Lt, index, end, 0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(more)], done)?;
        let strict = self.strict;
        self.strict = true;
        let written = self.set_member((target, index), converted, false);
        self.strict = strict;
        written?;
        self.emit("op_inc", &[Register(index), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], step)?;
        self.out.bind(done)?;
        Ok((target, 3))
    }

    /// `TypedArray.prototype.copyWithin` with observable offsets. The target
    /// is validated and its length captured before the three conversions; the
    /// live length is re-read by the overlap-safe copy.
    fn typed_copy_within_observable_frame(&mut self) -> Result<(i32, usize)> {
        use super::array_slice::Step;
        let target = FIRST_ARGUMENT as i32 - 1;
        let raw_target = FIRST_ARGUMENT as i32;
        let raw_start = raw_target + 1;
        let raw_end = raw_target + 2;
        let length = self.typed_step(TypedOp::Length { validate: true }, &[target])?;
        let to = self.primitive(raw_target, (0, 0), Hint::Number)?;
        let to = self.slice_step(Step::Start, &[to, length], (0, 0))?;
        let start = self.primitive(raw_start, (0, 0), Hint::Number)?;
        let start = self.slice_step(Step::Start, &[start, length], (0, 0))?;
        let end = self.primitive(raw_end, (0, 0), Hint::Number)?;
        let end = self.slice_step(Step::End, &[end, length, raw_end], (0, 0))?;
        self.typed_step(TypedOp::CopyWithinTyped, &[target, to, start, end, length])?;
        Ok((target, 3))
    }

    /// `%ArrayIteratorPrototype%.next` on a proxy or a target with getters.
    /// The index is read before the length, and advances before the element.
    fn array_next_frame(&mut self) -> Result<(i32, usize)> {
        use super::builtins::ArrayNextStep as Step;
        let iterator = FIRST_ARGUMENT as i32 - 1;
        let step = |step| Callee::Host(Host::ArrayNext(step));
        let undefined = self.constant(Word::UNDEFINED)?;
        let zero = self.constant(Word::from_i32(0))?;
        let one = self.constant(Word::from_i32(1))?;
        let two = self.constant(Word::from_i32(2))?;
        let value = self.snapshot(undefined)?;
        let done = self.constant(Word::TRUE)?;
        let finished = self.snapshot(done)?;
        let end = self.out.new_label();
        let close = self.out.new_label();
        let state = self.emit_call(step(Step::State), &[iterator], (0, 0), false)?;
        self.out
            .branch(opcode("op_jundefined_or_null"), &[Register(state)], end)?;
        let target = self.get_member((state, zero))?;
        let index = self.get_member((state, one))?;
        let kind = self.get_member((state, two))?;
        let name = self.constant(RuntimeValue::text("length"))?;
        let length = self.get_member((target, name))?;
        let primitive = self.primitive(length, (0, 0), Hint::Number)?;
        let number = self.emit_call(Callee::Host(Host::ToNumber), &[primitive], (0, 0), false)?;
        // `index < ToLength(number)`, which is false for NaN.
        let following = self.binary(BinaryOp::Add, index, one, 0)?;
        let inside = self.binary(BinaryOp::Ge, number, following, 0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(inside)], close)?;
        self.emit_call(step(Step::Advance), &[iterator], (0, 0), false)?;
        let no = self.constant(Word::FALSE)?;
        self.mov(finished, no)?;
        self.mov(value, index)?;
        let keys = self.binary(BinaryOp::StrictEq, kind, zero, 0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(keys)], end)?;
        let element = self.get_member((target, index))?;
        self.mov(value, element)?;
        let values = self.binary(BinaryOp::StrictEq, kind, one, 0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(values)], end)?;
        let entry = self.emit_call(step(Step::Entry), &[index, element], (0, 0), false)?;
        self.mov(value, entry)?;
        self.out.branch(opcode("op_jmp"), &[], end)?;
        self.out.bind(close)?;
        self.emit_call(step(Step::Close), &[iterator], (0, 0), false)?;
        self.out.bind(end)?;
        let result = self.emit_call(step(Step::Result), &[value, finished], (0, 0), false)?;
        Ok((result, 0))
    }

    /// `TypedArray.prototype.at` with an observable index. The view length is
    /// captured before conversion; a negative index is offset from that
    /// length, then the element is read through the live view bounds.
    fn typed_at_observable_frame(&mut self) -> Result<(i32, usize)> {
        let target = FIRST_ARGUMENT as i32 - 1;
        let raw = FIRST_ARGUMENT as i32;
        let length = self.typed_step(TypedOp::Length { validate: true }, &[target])?;
        let number = self.primitive(raw, (0, 0), Hint::Number)?;
        let index = self.local()?;
        let converted = self.typed_step(TypedOp::AtIndex, &[number])?;
        self.mov(index, converted)?;
        let zero = self.constant(Word::from_i32(0))?;
        let positive = self.out.new_label();
        let negative = self.binary(BinaryOp::Lt, index, zero, 0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(negative)], positive)?;
        let adjusted = self.binary(BinaryOp::Add, index, length, 0)?;
        self.mov(index, adjusted)?;
        self.out.bind(positive)?;
        let result = self.local()?;
        let miss = self.out.new_label();
        let done = self.out.new_label();
        let below = self.binary(BinaryOp::Lt, index, zero, 0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(below)], miss)?;
        let past = self.binary(BinaryOp::Ge, index, length, 0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(past)], miss)?;
        let value = self.get_member((target, index))?;
        self.mov(result, value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(miss)?;
        let undefined = self.constant(Word::UNDEFINED)?;
        self.mov(result, undefined)?;
        self.out.bind(done)?;
        Ok((result, 1))
    }

    /// `TypedArray.prototype.includes` with an observable fromIndex. The
    /// initial length is captured before conversion; an empty view returns
    /// false without converting it. The live element reads handle shrink and
    /// detach, and SameValueZero finds NaN and either zero.
    fn typed_includes_observable_frame(&mut self) -> Result<(i32, usize)> {
        use super::array_slice::Step;
        let target = FIRST_ARGUMENT as i32 - 1;
        let search = FIRST_ARGUMENT as i32;
        let raw_from = FIRST_ARGUMENT as i32 + 1;
        let length = self.typed_step(TypedOp::Length { validate: true }, &[target])?;
        let result = self.local()?;
        let false_value = self.constant(Word::from_bool(false))?;
        self.mov(result, false_value)?;
        let zero = self.constant(Word::from_i32(0))?;
        let done = self.out.new_label();
        let empty = self.binary(BinaryOp::StrictEq, length, zero, 0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(empty)], done)?;
        let from = self.primitive(raw_from, (0, 0), Hint::Number)?;
        let index = self.slice_step(Step::Start, &[from, length], (0, 0))?;
        let next = self.out.new_label();
        let found = self.out.new_label();
        self.out.bind(next)?;
        let more = self.binary(BinaryOp::Lt, index, length, 0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(more)], done)?;
        let value = self.get_member((target, index))?;
        let same = self.emit_call(
            Callee::Host(Host::SameValueZero),
            &[search, value],
            (0, 0),
            false,
        )?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(same)], found)?;
        self.emit("op_inc", &[Register(index), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], next)?;
        self.out.bind(found)?;
        let true_value = self.constant(Word::from_bool(true))?;
        self.mov(result, true_value)?;
        self.out.bind(done)?;
        Ok((result, 2))
    }

    /// `TypedArray.prototype.indexOf` with an observable fromIndex. An empty
    /// view returns -1 before conversion; the initial length clamps the index,
    /// and the live length trims the search. Elements compare with strict
    /// equality, so NaN never matches.
    fn typed_index_of_observable_frame(&mut self) -> Result<(i32, usize)> {
        use super::array_slice::Step;
        let target = FIRST_ARGUMENT as i32 - 1;
        let search = FIRST_ARGUMENT as i32;
        let raw_from = FIRST_ARGUMENT as i32 + 1;
        let length = self.typed_step(TypedOp::Length { validate: true }, &[target])?;
        let result = self.local()?;
        let not_found = self.constant(Word::from_i32(-1))?;
        self.mov(result, not_found)?;
        let zero = self.constant(Word::from_i32(0))?;
        let done = self.out.new_label();
        let empty = self.binary(BinaryOp::StrictEq, length, zero, 0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(empty)], done)?;
        let from = self.primitive(raw_from, (0, 0), Hint::Number)?;
        let index = self.slice_step(Step::Start, &[from, length], (0, 0))?;
        let live = self.typed_step(TypedOp::Length { validate: false }, &[target])?;
        let search_length = self.local()?;
        let keep = self.out.new_label();
        let shorter = self.binary(BinaryOp::Lt, live, length, 0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(shorter)], keep)?;
        self.mov(search_length, length)?;
        let bounded = self.out.new_label();
        self.out.branch(opcode("op_jmp"), &[], bounded)?;
        self.out.bind(keep)?;
        self.mov(search_length, live)?;
        self.out.bind(bounded)?;
        let next = self.out.new_label();
        let found = self.out.new_label();
        self.out.bind(next)?;
        let more = self.binary(BinaryOp::Lt, index, search_length, 0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(more)], done)?;
        let value = self.get_member((target, index))?;
        let equal = self.binary(BinaryOp::StrictEq, search, value, 0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(equal)], found)?;
        self.emit("op_inc", &[Register(index), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], next)?;
        self.out.bind(found)?;
        self.mov(result, index)?;
        self.out.bind(done)?;
        Ok((result, 2))
    }

    /// `TypedArray.prototype.lastIndexOf` with an observable fromIndex. An
    /// empty view returns -1 before conversion; a negative converted index is
    /// offset from the original length, then the live length bounds a backward
    /// strict-equality search.
    fn typed_last_index_of_observable_frame(&mut self) -> Result<(i32, usize)> {
        let target = FIRST_ARGUMENT as i32 - 1;
        let search = FIRST_ARGUMENT as i32;
        let raw_from = FIRST_ARGUMENT as i32 + 1;
        let length = self.typed_step(TypedOp::Length { validate: true }, &[target])?;
        let result = self.local()?;
        let not_found = self.constant(Word::from_i32(-1))?;
        self.mov(result, not_found)?;
        let zero = self.constant(Word::from_i32(0))?;
        let done = self.out.new_label();
        let empty = self.binary(BinaryOp::StrictEq, length, zero, 0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(empty)], done)?;
        let from = self.primitive(raw_from, (0, 0), Hint::Number)?;
        let index = self.local()?;
        let converted = self.typed_step(TypedOp::AtIndex, &[from])?;
        self.mov(index, converted)?;
        let positive = self.out.new_label();
        let below = self.binary(BinaryOp::Lt, index, zero, 0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(below)], positive)?;
        let adjusted = self.binary(BinaryOp::Add, index, length, 0)?;
        self.mov(index, adjusted)?;
        let still_below = self.binary(BinaryOp::Lt, index, zero, 0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(still_below)], done)?;
        self.out.bind(positive)?;
        let live = self.typed_step(TypedOp::Length { validate: false }, &[target])?;
        let live_empty = self.binary(BinaryOp::StrictEq, live, zero, 0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(live_empty)], done)?;
        let search_label = self.out.new_label();
        let in_live = self.binary(BinaryOp::Lt, index, live, 0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(in_live)], search_label)?;
        let one = self.constant(Word::from_i32(1))?;
        let last = self.binary(BinaryOp::Sub, live, one, 0)?;
        self.mov(index, last)?;
        self.out.bind(search_label)?;
        let next = self.out.new_label();
        let found = self.out.new_label();
        self.out.bind(next)?;
        let more = self.binary(BinaryOp::Ge, index, zero, 0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(more)], done)?;
        let value = self.get_member((target, index))?;
        let equal = self.binary(BinaryOp::StrictEq, search, value, 0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(equal)], found)?;
        self.emit("op_dec", &[Register(index), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], next)?;
        self.out.bind(found)?;
        self.mov(result, index)?;
        self.out.bind(done)?;
        Ok((result, 2))
    }

    /// `TypedArray.prototype.with` with an observable index or replacement.
    /// The original length is captured before either conversion; the index is
    /// resolved against it, the replacement is converted, and only then is the
    /// index validated against the live view.
    fn typed_with_observable_frame(&mut self) -> Result<(i32, usize)> {
        let target = FIRST_ARGUMENT as i32 - 1;
        let raw_index = FIRST_ARGUMENT as i32;
        let raw_value = raw_index + 1;
        let length = self.typed_step(TypedOp::Length { validate: true }, &[target])?;
        let number = self.primitive(raw_index, (0, 0), Hint::Number)?;
        let index = self.typed_step(TypedOp::AtIndex, &[number])?;
        let zero = self.constant(Word::from_i32(0))?;
        let positive = self.out.new_label();
        let negative = self.binary(BinaryOp::Lt, index, zero, 0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(negative)], positive)?;
        let adjusted = self.binary(BinaryOp::Add, index, length, 0)?;
        self.mov(index, adjusted)?;
        self.out.bind(positive)?;
        let value = self.primitive(raw_value, (0, 0), Hint::Element)?;
        self.typed_step(TypedOp::FillValue, &[target, value])?;
        let result = self.typed_step(TypedOp::WithCommit, &[target, index, value, length])?;
        Ok((result, 2))
    }

    /// `$.evalScript(source)`: convert the source first, then read the
    /// receiver's `global` property and call that global's original `eval`
    /// intrinsic. The indirect call runs global code in the target realm.
    fn dollar_eval_script_frame(&mut self) -> Result<(i32, usize)> {
        let receiver = FIRST_ARGUMENT as i32 - 1;
        let source = FIRST_ARGUMENT as i32;
        let primitive = self.primitive(source, (0, 0), Hint::Join)?;
        let text = self.local()?;
        self.emit("op_to_string", &[Register(text), Register(primitive)])?;
        let receiver = self.emit_call(
            Callee::Host(Host::DollarEvalScriptReceiver),
            &[receiver],
            (0, 0),
            false,
        )?;
        let key = self.constant(RuntimeValue::text("global"))?;
        let global = self.get_member((receiver, key))?;
        let eval = self.emit_call(
            Callee::Host(Host::DollarEvalFunction),
            &[global],
            (0, 0),
            false,
        )?;
        let result = self.emit_call(Callee::Register(eval), &[text], (0, 0), false)?;
        Ok((result, 1))
    }

    /// Slow typed element store: receiver is the base, then key, original
    /// value and the caller's strictness. The frame converts the object value,
    /// repeats the store, and returns the original right-hand side.
    fn typed_element_put_frame(&mut self) -> Result<(i32, usize)> {
        let base = FIRST_ARGUMENT as i32 - 1;
        let key = FIRST_ARGUMENT as i32;
        let value = key + 1;
        let strict = key + 2;
        let converted = self.primitive(value, (0, 0), Hint::Element)?;
        let sloppy = self.out.new_label();
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(strict)], sloppy)?;
        self.emit(
            "op_put_by_val",
            &[
                Register(base),
                Register(key),
                Register(converted),
                Unsigned(0),
            ],
        )?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(sloppy)?;
        self.emit(
            "op_put_by_val",
            &[
                Register(base),
                Register(key),
                Register(converted),
                Unsigned(1),
            ],
        )?;
        self.out.bind(done)?;
        Ok((value, 3))
    }

    fn source_text(&mut self, input: i32) -> Result<i32> {
        let primitive = self.primitive(input, (0, 0), Hint::Source)?;
        self.emit_call(
            Callee::Host(Host::FunctionString),
            &[primitive],
            (0, 0),
            false,
        )
    }

    fn intrinsic(&mut self, method: BuiltinFrame) -> Result<(i32, usize)> {
        use BuiltinFrame::*;
        let first = FIRST_ARGUMENT as i32;
        let call = (0, 0);
        let (host, inputs) = match method {
            CheckSourceSyntax(goal) => {
                let text = self.source_text(first)?;
                return Ok((
                    self.emit_call(Callee::CheckSourceSyntax(goal), &[text], call, false)?,
                    1,
                ));
            }
            RunString => {
                let text = self.source_text(first)?;
                let global = self.emit_call(Callee::RunStringGlobal, &[], call, false)?;
                let eval = self.emit_call(
                    Callee::Host(Host::DollarEvalFunction),
                    &[global],
                    call,
                    false,
                )?;
                // Run a script in this global, ignoring its completion value.
                self.emit_call(Callee::Register(eval), &[text], call, false)?;
                return Ok((global, 1));
            }
            LoadArguments => {
                let value = self.primitive(first, call, Hint::Source)?;
                let text =
                    self.emit_call(Callee::Host(Host::FunctionString), &[value], call, false)?;
                let target = self.snapshot(interpreter::CALLEE as i32)?;
                return Ok((
                    self.emit_call(Callee::Register(target), &[text, first + 1], call, false)?,
                    2,
                ));
            }
            FunctionArguments => return Ok((self.function_arguments()?, 0)),
            AsyncIteratorIdentity => return Ok((first - 1, 0)),
            AsyncFromSync(mode, supplied) => return self.adapt_sync_step(mode, supplied),
            AsyncDispose => return self.async_iterator_dispose(first - 1),
            Addition => {
                let left = self.primitive(first, call, Hint::Default)?;
                let right = self.primitive(first + 1, call, Hint::Default)?;
                return Ok((self.binary(BinaryOp::Add, left, right, 0)?, 2));
            }
            Less | LessEq | Greater | GreaterEq => {
                let left = self.primitive(first, call, Hint::Compare)?;
                let right = self.primitive(first + 1, call, Hint::Compare)?;
                let op = match method {
                    Less => BinaryOp::Lt,
                    LessEq => BinaryOp::Le,
                    Greater => BinaryOp::Gt,
                    _ => BinaryOp::Ge,
                };
                return Ok((self.binary(op, left, right, 0)?, 2));
            }
            Negate => {
                let value = self.primitive(first, call, Hint::Compare)?;
                let value = self.numeric(value)?;
                let result = self.local()?;
                self.emit(
                    "op_negate",
                    &[
                        Register(result),
                        Register(value),
                        Unsigned(0),
                        Unsigned(0x7e),
                    ],
                )?;
                return Ok((result, 1));
            }
            ToNumericForUpdate(increment) => {
                let value = self.primitive(first, call, Hint::Compare)?;
                let old = self.numeric(value)?;
                let step = self.snapshot(old)?;
                let name = if increment { "op_inc" } else { "op_dec" };
                self.emit(name, &[Register(step), Unsigned(0)])?;
                return Ok((old, 1));
            }
            ToNumeric => {
                let value = self.primitive(first, call, Hint::Compare)?;
                return Ok((self.numeric(value)?, 1));
            }
            BitNot => {
                let value = self.primitive(first, call, Hint::Compare)?;
                let value = self.numeric(value)?;
                let result = self.local()?;
                self.emit(
                    "op_bitnot",
                    &[Register(result), Register(value), Unsigned(0)],
                )?;
                return Ok((result, 1));
            }
            Subtract | Multiply | Divide | Remainder | Exponent | BitAnd | BitOr | BitXor
            | ShiftLeft | ShiftRight | UnsignedShiftRight => {
                // The pinned engine takes the number or BigInt (or the 32-bit
                // integer, for the bitwise family) of the left
                // operand before it converts the right one, so a symbol or a
                // text that is no number is read before the right hook runs.
                let left = self.primitive(first, call, Hint::Compare)?;
                let left = self.numeric(left)?;
                let right = self.primitive(first + 1, call, Hint::Compare)?;
                let right = self.numeric(right)?;
                let op = match method {
                    Subtract => BinaryOp::Sub,
                    Multiply => BinaryOp::Mul,
                    Divide => BinaryOp::Div,
                    Remainder => BinaryOp::Rem,
                    Exponent => BinaryOp::Pow,
                    BitAnd => BinaryOp::BitAnd,
                    BitOr => BinaryOp::BitOr,
                    BitXor => BinaryOp::BitXor,
                    ShiftLeft => BinaryOp::Shl,
                    ShiftRight => BinaryOp::Shr,
                    _ => BinaryOp::UShr,
                };
                return Ok((self.binary(op, left, right, 0)?, 2));
            }
            ToNumber => {
                let value = self.primitive(first, call, Hint::Number)?;
                let result = self.local()?;
                self.emit(
                    "op_to_number",
                    &[Register(result), Register(value), Unsigned(0)],
                )?;
                return Ok((result, 1));
            }
            Equal | NotEqual => {
                let left = self.primitive(first, call, Hint::Default)?;
                let right = self.primitive(first + 1, call, Hint::Default)?;
                let op = if method == Equal {
                    BinaryOp::Eq
                } else {
                    BinaryOp::Ne
                };
                return Ok((self.binary(op, left, right, 0)?, 2));
            }
            DataViewAccess(element, set) => return self.data_view_access_frame(element, set),
            Print(count) => return self.print_frame(first, usize::from(count), call),
            Substitution => {
                let value = self.primitive(first, call, Hint::Join)?;
                let text = self.local()?;
                self.emit("op_to_string", &[Register(text), Register(value)])?;
                return Ok((text, 1));
            }
            InstanceOf { ordinary } => return self.instance_frame(ordinary),
            ForwardBound { construct } => return self.forward_bound_frame(construct),
            RegExpToString => return Ok((self.regexp_to_string_generic(&[first - 1], call)?, 0)),
            ObjectHasOwnProperty | ObjectPropertyIsEnumerable => {
                let key_method = if method == ObjectHasOwnProperty {
                    ObjectPrototypeMethod::HasOwnProperty
                } else {
                    ObjectPrototypeMethod::PropertyIsEnumerable
                };
                return Ok((
                    self.borrowed_object_prototype_keyed(key_method, &[first - 1, first], call)?,
                    1,
                ));
            }
            ObjectIsPrototypeOf => {
                return Ok((self.borrowed_is_prototype_of(&[first - 1, first], call)?, 1));
            }
            ObjectToString => return Ok((self.borrowed_object_to_string(&[first - 1], call)?, 0)),
            ObjectGetProto => {
                let get = Host::Object(crate::interpreter::ObjectMethod::GetPrototypeOf);
                return Ok((
                    self.emit_call(Callee::Host(get), &[first - 1], call, false)?,
                    0,
                ));
            }
            GlobalRead(typeof_) => {
                let global = self.global_object()?;
                let has = self.local()?;
                self.emit(
                    "op_in_by_val",
                    &[Register(has), Register(global), Register(first)],
                )?;
                let found = self.out.new_label();
                let done = self.out.new_label();
                let result = self.local()?;
                self.out
                    .branch(opcode("op_jtrue"), &[Register(has)], found)?;
                if typeof_ {
                    let undef = self.constant(Word::UNDEFINED)?;
                    self.mov(result, undef)?;
                    self.out.branch(opcode("op_jmp"), &[], done)?;
                } else {
                    let prefix = self.constant(RuntimeValue::text("Can't find variable: "))?;
                    let msg = self.binary(BinaryOp::Add, prefix, first, 0)?;
                    let kind = interpreter::ERROR_NAMES
                        .iter()
                        .position(|n| *n == "ReferenceError")
                        .ok_or(Error::Limit)?;
                    self.emit(
                        "op_throw_static_error",
                        &[Register(msg), Unsigned(kind as u32)],
                    )?;
                }
                self.out.bind(found)?;
                let val = self.get_member((global, first))?;
                self.mov(result, val)?;
                self.out.bind(done)?;
                return Ok((result, 1));
            }
            ObjectSetProto => {
                // RequireObjectCoercible precedes the check for an invalid prototype.
                self.emit_call(
                    Callee::Host(Host::ObjectHasOwnTarget),
                    &[first - 1],
                    call,
                    false,
                )?;
                self.emit_call(
                    Callee::Host(Host::LiteralPrototype),
                    &[first - 1, first],
                    call,
                    false,
                )?;
                return Ok((self.constant(Word::UNDEFINED)?, 1));
            }
            ObjectToLocaleString => {
                // Invoke(this, "toString") observes a single Get, keeps the
                // original receiver and passes neither locales nor options.
                let receiver = first - 1;
                let key = self.constant(RuntimeValue::text("toString"))?;
                let method = self.get_member((receiver, key))?;
                let value = self.emit_call_with_receiver(
                    Callee::Register(method),
                    &[],
                    call,
                    false,
                    Some(receiver),
                )?;
                return Ok((value, 0));
            }
            ObjectValueOf => {
                // ToObject uses the callee's realm. Reject nullish receivers before
                // op_to_this, which otherwise substitutes the global object. Its
                // string boxing charges the shared budget before materialization.
                let receiver = first - 1;
                let valid = self.out.new_label();
                self.out.branch(
                    opcode("op_jnundefined_or_null"),
                    &[Register(receiver)],
                    valid,
                )?;
                self.emit_call(
                    Callee::Host(Host::ObjectHasOwnTarget),
                    &[receiver],
                    call,
                    false,
                )?;
                self.out.bind(valid)?;
                return Ok((self.sloppy_receiver(receiver)?, 0));
            }
            FunctionToString => (Host::FunctionToString, vec![first - 1]),
            FunctionCall => return self.forward_bound_frame(false),
            FunctionApply => {
                let value = self.forward_call(first - 1, &[first, first + 1], call, true)?;
                return Ok((value, 2));
            }
            Bind => return self.bind_frame(),
            Object(method) => return self.object_frame(method),
            Reflect(method) => return self.reflect_frame(method, false),
            ReflectWithReceiver(method) => return self.reflect_frame(method, true),
            ReflectApply => {
                let target = self.emit_call(
                    Callee::Host(Host::ReflectApply),
                    &[first, first + 1, first + 2],
                    call,
                    false,
                )?;
                let args = self.snapshot_arguments(first + 2, call)?;
                return Ok((
                    self.emit_varargs(
                        Callee::Register(target),
                        first + 1,
                        args,
                        call,
                        CallKind::Call,
                    )?,
                    3,
                ));
            }
            ReflectConstruct { explicit_target } => {
                let count = if explicit_target { 3 } else { 2 };
                let inputs = [first, first + 1, first + 2];
                let new_target = self.emit_call(
                    Callee::Host(Host::ReflectConstruct),
                    &inputs[..count],
                    call,
                    false,
                )?;
                let args = self.snapshot_arguments(first + 1, call)?;
                return Ok((
                    self.emit_varargs(
                        Callee::Register(first),
                        new_target,
                        args,
                        call,
                        CallKind::Construct,
                    )?,
                    count,
                ));
            }
            ObjectGroupBy => {
                return Ok((
                    self.group_by(GroupByKind::Object, &[first, first + 1], call)?,
                    2,
                ));
            }
            ObjectFromEntries => return Ok((self.object_from_entries(&[first], call)?, 1)),
            NativeError { kind, construct } => return self.error_frame(kind, construct),
            CaptureStackTrace => {
                return Ok((
                    self.emit_call(
                        Callee::CaptureStack { explicit: true },
                        &[first, first + 1],
                        call,
                        false,
                    )?,
                    2,
                ));
            }
            ErrorToString => return self.error_to_string(first - 1),
            IsError => (Host::IsError, vec![first]),
            ObjectValue => (Host::ObjectValue, vec![first]),
            DerivedObject => {
                let target = first - 1;
                let prototype = self.iterator_member(target, "prototype")?;
                return Ok((
                    self.emit_call(
                        Callee::Host(Host::DerivedObject),
                        &[target, prototype],
                        call,
                        false,
                    )?,
                    0,
                ));
            }
            Iterator(method) => return self.iterator_frame(method),
            WeakReference(op) => {
                use interpreter::WeakOp;
                let receiver = first - 1;
                let (args, parameters) = match op {
                    WeakOp::Construct(kind) => {
                        // Invalid targets fail before the observable newTarget.prototype Get.
                        self.emit_call(
                            Callee::Host(Host::WeakReference(WeakOp::Validate(kind))),
                            &[first],
                            call,
                            false,
                        )?;
                        let prototype = self.iterator_member(receiver, "prototype")?;
                        (vec![first, receiver, prototype], 1)
                    }
                    WeakOp::Deref => (vec![receiver], 0),
                    // register.length excludes its optional token.
                    WeakOp::Register => (vec![receiver, first, first + 1, first + 2], 3),
                    WeakOp::Unregister => (vec![receiver, first], 1),
                    WeakOp::Release => (vec![], 0),
                    WeakOp::Count { .. } => (vec![first], 1),
                    WeakOp::Validate(_) => unreachable!(),
                };
                return Ok((
                    self.emit_call(Callee::Host(Host::WeakReference(op)), &args, call, false)?,
                    parameters,
                ));
            }
            Disposable(asynchronous, method) => return self.disposable_frame(asynchronous, method),
            Array(method) => return self.array_frame(method),
            TypedFrom | TypedOf => return self.typed_static(method == TypedFrom),
            TypedPrototype(name, argc) => return self.typed_prototype(name, argc),
            TypedSetArrayLike => return self.typed_set_array_like_frame(),
            TypedSetTypedOffset => return self.typed_set_typed_offset_frame(),
            TypedFillObservable => return self.typed_fill_observable_frame(),
            TypedCopyWithinObservable => return self.typed_copy_within_observable_frame(),
            TypedAtObservable => return self.typed_at_observable_frame(),
            ArrayNextObservable => return self.array_next_frame(),
            TypedIncludesObservable => return self.typed_includes_observable_frame(),
            TypedIndexOfObservable => return self.typed_index_of_observable_frame(),
            TypedLastIndexOfObservable => {
                return self.typed_last_index_of_observable_frame();
            }
            TypedWithObservable => return self.typed_with_observable_frame(),
            TypedElementPut => return self.typed_element_put_frame(),
            DateConstruct(n) => return self.date_constructor(n),
            DateCall => return self.date_call(),
            DateMethod(name, n) => return self.date_method(name, n),
            IntlGetCanonicalLocales => {
                return self.intl_get_canonical_locales(FIRST_ARGUMENT as i32);
            }
            IntlCollatorConstruct(construct) => return self.intl_collator_construct(construct),
            IntlCollatorMethod(name) => return self.intl_collator_method(name),
            IntlServiceConstruct(service, construct) => {
                return self.intl_service_construct(service, construct);
            }
            IntlServiceMethod(service, name) => return self.intl_service_method(service, name),
            IntlNumberConstruct(false) => return self.intl_number_call(),
            IntlNumberConstruct(true) => return self.intl_number_construct(true),
            IntlNumberMethod(name) => return self.intl_number_method(name),
            IntlDateTimeConstruct(construct) => return self.intl_datetime_construct(construct),
            IntlDateTimeMethod(name) => return self.intl_datetime_method(name),
            IntlLocaleConstruct => return self.intl_locale_construct(),
            IntlLocaleCall => return self.intl_locale_call(),
            IntlLocaleMethod(name) => {
                return self.intl_locale_method(name, FIRST_ARGUMENT as i32);
            }
            TemporalPartial(kind, frame) => return self.temporal_partial(kind, frame),
            TemporalPlainDateConstruct(n) => return self.temporal_plain_date_construct(n),
            TemporalPlainDateCall => return self.temporal_plain_date_call(),
            TemporalPlainDateFrom => {
                return self.temporal_plain_date_from(FIRST_ARGUMENT as i32);
            }
            TemporalPlainDateCompare => {
                return self.temporal_plain_date_compare(FIRST_ARGUMENT as i32);
            }
            TemporalPlainDateMethod(name) => {
                return self.temporal_plain_date_method(name, FIRST_ARGUMENT as i32);
            }
            TemporalInstantConstruct => return self.temporal_instant_construct(),
            TemporalInstantCall => return self.temporal_instant_call(),
            TemporalInstantFrom => {
                return self.temporal_instant_from(FIRST_ARGUMENT as i32);
            }
            TemporalInstantFromEpochMilliseconds => {
                return self.temporal_instant_from_epoch_ms(FIRST_ARGUMENT as i32);
            }
            TemporalInstantFromEpochNanoseconds => {
                return self.temporal_instant_from_epoch_ns(FIRST_ARGUMENT as i32);
            }
            TemporalInstantCompare => {
                return self.temporal_instant_compare(FIRST_ARGUMENT as i32);
            }
            TemporalInstantMethod(name) => {
                return self.temporal_instant_method(name, FIRST_ARGUMENT as i32);
            }
            Temporal(frame) => return self.temporal_frame(frame, FIRST_ARGUMENT as i32),
            TypedConstruct => return Ok((self.typed_construct()?, 3)),
            DataViewConstruct(count) => return Ok((self.data_view_construct(count)?, 3)),
            MapGroupBy => {
                return Ok((
                    self.group_by(GroupByKind::Map, &[first, first + 1], call)?,
                    2,
                ));
            }
            MapGetOrInsertComputed
            | WeakMethod(_, interpreter::WeakMethod::GetOrInsertComputed) => {
                let weak = matches!(method, WeakMethod(..));
                return Ok((
                    self.map_get_or_insert_computed([first - 1, first, first + 1], call, weak)?,
                    2,
                ));
            }
            CollectionForEach(kind) => {
                let stop = self.out.new_label();
                self.collection_for_each(kind, &[first - 1, first, first + 1], call, stop)?;
                self.out.bind(stop)?;
                return Ok((self.constant(Word::UNDEFINED)?, 2));
            }
            SetUnion => return self.set_union(call),
            SetIntersection => return self.set_intersection(call),
            SetDifference => return self.set_difference(call),
            SetSymmetricDifference => return self.set_symmetric_difference(call),
            SetIsSubsetOf => return self.set_is_subset_of(call),
            SetIsSupersetOf => return self.set_is_superset_of(call),
            SetIsDisjointFrom => return self.set_is_disjoint_from(call),
            WeakMethod(kind, method) => {
                let n = method.length() as usize;
                let args = [first - 1, first, first + 1];
                return Ok((
                    self.emit_call(
                        Callee::Host(Host::WeakMethod(kind, method)),
                        &args[..=n],
                        call,
                        false,
                    )?,
                    n,
                ));
            }
            Collection(kind) => {
                return Ok((self.collection_from(kind, first - 1, first, call)?, 1));
            }
            SymbolCreate => return Ok((self.symbol_create(&[first], call)?, 1)),
            SymbolFor => return Ok((self.symbol_for(&[first], call)?, 1)),
            FromCharCode => return Ok((self.numeric_list(Host::StringFromCharCode)?, 0)),
            FromCodePoint => return Ok((self.numeric_list(Host::StringFromCodePoint)?, 0)),
            RegExp { construct } => {
                let form = if construct {
                    regex_protocol::RegExpForm::Construct
                } else {
                    regex_protocol::RegExpForm::Call
                };
                return Ok((self.regexp_constructor_frame(first, form)?, 2));
            }
            DerivedRegExp => {
                let form = regex_protocol::RegExpForm::Derived;
                return Ok((self.regexp_constructor_frame(first, form)?, 2));
            }
            RegExpFlagsGetter => {
                return Ok((self.regexp_flags_getter(&[first - 1], call)?, 0));
            }
            RegExpSplit => return Ok((self.regexp_split_frame(first)?, 2)),
            StringSplit => {
                return Ok((
                    self.string_pattern_frame(first, interpreter::WellKnown::Split)?,
                    2,
                ));
            }
            RegExpStringNext => return Ok((self.regexp_string_next_frame(first - 1)?, 0)),
            RegExpMatchAll => return Ok((self.regexp_match_all_frame(first)?, 1)),
            StringMatchAll => {
                return Ok((
                    self.string_pattern_frame(first, interpreter::WellKnown::MatchAll)?,
                    1,
                ));
            }
            RegExpMatch => return Ok((self.regexp_match_frame(first)?, 1)),
            StringMatch => {
                return Ok((
                    self.string_pattern_frame(first, interpreter::WellKnown::Match)?,
                    1,
                ));
            }
            RegExpSearch => return Ok((self.regexp_search_frame(first)?, 1)),
            StringSearch => {
                return Ok((
                    self.string_pattern_frame(first, interpreter::WellKnown::Search)?,
                    1,
                ));
            }
            RegExpReplace => return Ok((self.regexp_replace_frame(first)?, 2)),
            RegExpCompile => {
                let inputs = [first - 1, first, first + 1];
                return Ok((self.regexp_compile(&inputs, call)?, 2));
            }
            RegExpTest => return Ok((self.regexp_test(&[first - 1, first], call)?, 1)),
            Uint8(function) => {
                let mut inputs = [first - 1, first, first + 1];
                use crate::interpreter::Uint8Function as F;
                let options = match function {
                    F::FromBase64 | F::SetFromBase64 => Some(2),
                    F::ToBase64 => Some(1),
                    F::FromHex | F::SetFromHex | F::ToHex => None,
                };
                if let Some(position) = options {
                    inputs[position] =
                        self.uint8_options_frame(function, &inputs, inputs[position], call)?;
                }
                let host = Host::Uint8Call(function);
                return Ok((self.emit_call(Callee::Host(host), &inputs, call, false)?, 2));
            }
            RegExpExec => {
                let receiver = first - 1;
                self.emit_call(
                    Callee::Host(Host::RegExpExecReceiver),
                    &[receiver],
                    call,
                    false,
                )?;
                return Ok((self.builtin_exec_frame(first)?, 1));
            }
            BigInt => {
                let value = self.primitive(first, call, Hint::BigInt)?;
                return Ok((self.forward_intrinsic(first - 1, &[value], false)?, 1));
            }
            BigIntAsN { signed } => {
                let host = if signed {
                    Host::BigIntAsIntN
                } else {
                    Host::BigIntAsUintN
                };
                return Ok((self.bigint_as_n(host, &[first, first + 1], call)?, 2));
            }
            NumericLocaleString { bigint } => {
                // Unbox before consulting user locale getters. Construct the
                // intrinsic formatter even if global Intl has been replaced.
                let unbox = if bigint {
                    Host::BigIntReceiver
                } else {
                    Host::NumberReceiver
                };
                let value = self.emit_call(Callee::Host(unbox), &[first - 1], call, false)?;
                let (formatter, arity) = self.intl_number_construct(false)?;
                let text = self.emit_call(
                    Callee::Host(Host::IntlNumberMethod("")),
                    &[formatter, value],
                    call,
                    false,
                )?;
                return Ok((text, arity));
            }
            BigIntToString => {
                return Ok((self.bigint_to_string_call(&[first - 1, first], call)?, 1));
            }
            NumberToString | NumberToFixed | NumberToExponential | NumberToPrecision => {
                // Check the receiver before invoking a radix, digits or
                // precision conversion hook.
                let number = self.emit_call(
                    Callee::Host(Host::NumberReceiver),
                    &[first - 1],
                    call,
                    false,
                )?;
                let radix = self.numeric_input(first)?;
                return Ok((self.forward_intrinsic(number, &[radix], false)?, 1));
            }
            Number {
                construct,
                supplied,
            } => {
                // Convert the argument (ToNumeric) before reading newTarget.prototype,
                // preserving the 0-argument (+0) vs explicit-undefined (NaN) distinction.
                let value = if supplied {
                    let primitive = self.primitive(first, call, Hint::Number)?;
                    self.emit_call(Callee::Host(Host::NumberCoerce), &[primitive], call, false)?
                } else {
                    self.constant(Word::from_number_purified(0.0))?
                };
                if !construct {
                    return Ok((value, 1));
                }
                let new_target = first - 1;
                let prototype = self.iterator_member(new_target, "prototype")?;
                return Ok((
                    self.emit_call(
                        Callee::Host(Host::BoxNumber),
                        &[value, new_target, prototype],
                        call,
                        false,
                    )?,
                    1,
                ));
            }
            BooleanConstruct => {
                let new_target = first - 1;
                let prototype = self.iterator_member(new_target, "prototype")?;
                return Ok((
                    self.emit_call(
                        Callee::Host(Host::BoxBoolean),
                        &[first, new_target, prototype],
                        call,
                        false,
                    )?,
                    1,
                ));
            }
            String { construct } => {
                // A Symbol returned by an object's hook is an implicit
                // ToString and throws even for a plain String(...) call.
                let primitive = self.primitive(first, call, Hint::Join)?;
                let value = self.emit_call(
                    Callee::Host(Host::FunctionString),
                    &[primitive],
                    call,
                    false,
                )?;
                return Ok((self.forward_intrinsic(first - 1, &[value], construct)?, 1));
            }
            DerivedString { has_arg } => {
                let start_of_region = self.out.position();
                let target = first - 1;
                let text = if has_arg {
                    self.string_coerce(first, call)?
                } else {
                    self.constant(RuntimeValue::text(""))?
                };
                let prototype = self.iterator_member(target, "prototype")?;
                let result = self.emit_call(
                    Callee::Host(Host::DerivedString),
                    &[text, target, prototype],
                    call,
                    false,
                )?;
                self.native_frames
                    .push((start_of_region..self.out.position(), "String"));
                return Ok((result, usize::from(has_arg)));
            }
            StringRaw => return self.string_raw(first),
            StringReplace(all) => return Ok((self.string_replace_frame(first, all)?, 2)),
            StringAt => return self.string_at_frame(StringMethod::At),
            StringCharAt => return self.string_at_frame(StringMethod::CharAt),
            StringCharCodeAt => return self.string_at_frame(StringMethod::CharCodeAt),
            StringCodePointAt => return self.string_at_frame(StringMethod::CodePointAt),
            StringConcat(arity) => return self.string_concat_frame(arity),
            StringPadStart => return self.string_pad_frame(StringMethod::PadStart),
            StringPadEnd => return self.string_pad_frame(StringMethod::PadEnd),
            StringHtml(method) => return self.string_html_frame(method),
            StringRepeat => return self.string_repeat_frame(),
            StringSlice => return self.string_slice_frame(StringMethod::Slice),
            StringSubstring => return self.string_slice_frame(StringMethod::Substring),
            StringSubstr => return self.string_slice_frame(StringMethod::Substr),
            StringIndexOf => return self.string_search_frame(StringMethod::IndexOf),
            StringLastIndexOf => return self.string_search_frame(StringMethod::LastIndexOf),
            StringIncludes => return self.string_predicate_frame(StringMethod::Includes),
            StringStartsWith => return self.string_predicate_frame(StringMethod::StartsWith),
            StringEndsWith => return self.string_predicate_frame(StringMethod::EndsWith),
            StringTrim => return self.string_no_args_frame(StringMethod::Trim),
            StringTrimStart => return self.string_no_args_frame(StringMethod::TrimStart),
            StringTrimEnd => return self.string_no_args_frame(StringMethod::TrimEnd),
            StringIsWellFormed => return self.string_no_args_frame(StringMethod::IsWellFormed),
            StringToWellFormed => return self.string_no_args_frame(StringMethod::ToWellFormed),
            StringToLowerCase => return self.string_no_args_frame(StringMethod::ToLowerCase),
            StringToUpperCase => return self.string_no_args_frame(StringMethod::ToUpperCase),
            StringLocaleCompare => return self.string_locale_compare_frame(),
            StringLocaleCase(upper) => return self.string_locale_case_frame(upper),
            StringNormalize => return self.string_normalize_frame(),
            StringIterator => return self.string_iterator_frame(),
            ObjectDefineGetter | ObjectDefineSetter => {
                let (method, message) = if method == ObjectDefineGetter {
                    (ObjectPrototypeMethod::DefineGetter, "invalid getter usage")
                } else {
                    (ObjectPrototypeMethod::DefineSetter, "invalid setter usage")
                };
                let receiver = first - 1;
                let function = first + 1;
                // ToObject, then the callable check, then ToPropertyKey.
                self.emit_call(
                    Callee::Host(Host::ObjectHasOwnTarget),
                    &[receiver],
                    call,
                    false,
                )?;
                let callable =
                    self.emit_call(Callee::Host(Host::IsCallable), &[function], call, false)?;
                let valid = self.out.new_label();
                self.out
                    .branch(opcode("op_jtrue"), &[Register(callable)], valid)?;
                self.throw_error("TypeError", message)?;
                self.out.bind(valid)?;
                let key = self.property_key_with_hooks(first, call)?;
                self.emit_call(
                    Callee::Host(Host::ObjectPrototype(method)),
                    &[receiver, key, function],
                    call,
                    false,
                )?;
                // A trap's answer is not the method's.
                return Ok((self.constant(Word::UNDEFINED)?, 2));
            }
            ObjectLookupGetter | ObjectLookupSetter => {
                // ToObject runs before ToPropertyKey, so a nullish receiver
                // rejects without touching a key object's conversion hooks.
                let (method, half) = if method == ObjectLookupGetter {
                    (
                        ObjectPrototypeMethod::LookupGetter,
                        ObjectPrototypeMethod::DescriptorGetter,
                    )
                } else {
                    (
                        ObjectPrototypeMethod::LookupSetter,
                        ObjectPrototypeMethod::DescriptorSetter,
                    )
                };
                let receiver = first - 1;
                self.emit_call(
                    Callee::Host(Host::ObjectHasOwnTarget),
                    &[receiver],
                    call,
                    false,
                )?;
                let key = self.property_key_with_hooks(first, call)?;
                return Ok((
                    self.lookup_accessor_frame(method, half, receiver, key, call)?,
                    1,
                ));
            }
            WasmGet => return Ok((self.get_member((first, first + 1))?, 2)),
            WasmDrive => return Ok((first, 1)),
            WasmPrimitive => return Ok((self.primitive(first, call, Hint::Number)?, 1)),
            WasmString => return Ok((self.primitive(first, call, Hint::String)?, 1)),
            WasmResults | WasmTagTypes => {
                // Consume the iterator before coercion. Retain at most one
                // extra result to diagnose an incorrect count.
                let array = self.local()?;
                let zero = self.constant(Word::from_i32(0))?;
                self.emit("op_new_array_with_size", &[Register(array), Register(zero)])?;
                let index = self.snapshot(zero)?;
                // As the collections do, the engine's sequences refuse what
                // is not iterable with a bare "Type error".
                let iter =
                    self.open_sync_iterator(first, true, super::enumeration::Consumer::Collection)?;
                let step = self.out.new_label();
                let stop = self.out.new_label();
                self.out.bind(step)?;
                self.iterator_next(&iter)?;
                self.out
                    .branch(opcode("op_jtrue"), &[Register(iter.done)], stop)?;
                self.out.branch(
                    opcode("op_jstricteq"),
                    &[Register(index), Register(first + 1)],
                    step,
                )?;
                let item = if method == WasmTagTypes {
                    let ty = self.primitive(iter.item, call, Hint::String)?;
                    let text = self.local()?;
                    self.emit("op_to_string", &[Register(text), Register(ty)])?;
                    self.emit_call(
                        Callee::Host(Host::WasmReceiver(interpreter::WasmFunction::TagCheck)),
                        &[text],
                        call,
                        false,
                    )?
                } else {
                    iter.item
                };
                self.set_member((array, index), item, true)?;
                self.emit("op_inc", &[Register(index), Unsigned(0)])?;
                self.out.branch(opcode("op_jmp"), &[], step)?;
                self.out.bind(stop)?;
                return Ok((array, 2));
            }
            WasmCustomSections => {
                // The module is checked before the name's hooks can run. The
                // function is the one called, whatever the namespace names
                // now, so the steps run it directly with the receiver.
                let name = self.emit_call(
                    Callee::Host(Host::WasmReceiver(interpreter::WasmFunction::ModuleCheck)),
                    &[first - 1, first, first + 1],
                    call,
                    false,
                )?;
                let name = self.primitive(name, call, Hint::Join)?;
                (
                    Host::WasmReceiver(interpreter::WasmFunction::ModuleCustomSections),
                    vec![first - 1, first, name],
                )
            }
            WasmGlobalSet => {
                // The receiver is branded and the global checked for being
                // mutable before the value's hooks can run. A value for a
                // reference type is not converted.
                let kind = self.emit_call(
                    Callee::Host(Host::WasmReceiver(
                        interpreter::WasmFunction::GlobalSetCheck,
                    )),
                    &[first - 1, first],
                    call,
                    false,
                )?;
                let value = self.snapshot(first)?;
                let write = self.out.new_label();
                let zero = self.constant(Word::from_i32(0))?;
                self.out.branch(
                    opcode("op_jstricteq"),
                    &[Register(kind), Register(zero)],
                    write,
                )?;
                let primitive = self.primitive(first, call, Hint::Number)?;
                self.mov(value, primitive)?;
                self.out.bind(write)?;
                (
                    Host::WasmReceiver(interpreter::WasmFunction::GlobalSetValue),
                    vec![first - 1, value],
                )
            }
            Agent(method) => {
                use interpreter::AgentMethod::*;
                let inputs = match method {
                    Start | Report => {
                        let text = self.source_text(first)?;
                        if method == Start {
                            let path = self.snapshot(first + 1)?;
                            let done = self.out.new_label();
                            let undefined = self.constant(Word::UNDEFINED)?;
                            self.out.branch(
                                opcode("op_jstricteq"),
                                &[Register(path), Register(undefined)],
                                done,
                            )?;
                            let label = self.source_text(path)?;
                            self.mov(path, label)?;
                            self.out.bind(done)?;
                            vec![text, path]
                        } else {
                            vec![text]
                        }
                    }
                    Broadcast => vec![first, self.numeric_input(first + 1)?],
                    ReceiveBroadcast => {
                        let callback = self.snapshot(first)?;
                        let pair = self.emit_call(
                            Callee::Host(Host::Agent(method)),
                            &[callback],
                            call,
                            false,
                        )?;
                        let value = self.iterator_member(pair, "0")?;
                        let index = self.iterator_member(pair, "1")?;
                        let receiver = self.constant(Word::NULL)?;
                        let result = self.emit_call_with_receiver(
                            Callee::Register(callback),
                            &[value, index],
                            call,
                            false,
                            Some(receiver),
                        )?;
                        return Ok((result, 1));
                    }
                    Sleep => vec![self.numeric_input(first)?],
                    Leaving | GetReport | MonotonicNow => vec![],
                };
                (Host::Agent(method), inputs)
            }
            Atomic(method) => return self.atomic_frame(method, first),
            Buffer(method) => return self.buffer_frame(method, first),
            DollarGlobalObjectFor => {
                let args = self.local()?;
                self.emit("op_create_rest", &[Register(args), Unsigned(0)])?;
                return Ok((self.call_host_list(Host::DollarGlobalObjectFor, args)?, 0));
            }
            RawJson => {
                let text = self.primitive(first, call, Hint::Source)?;
                (Host::Json(interpreter::JsonMethod::Raw), vec![text])
            }
            IsRawJson => (Host::Json(interpreter::JsonMethod::IsRaw), vec![first]),
            JsonStringify => return Ok((self.json_stringify_frame(first)?, 3)),
            JsonParse => return Ok((self.json_parse_frame(first)?, 2)),
            DollarEvalScript => return self.dollar_eval_script_frame(),
            Global("noInline" | "neverInlineFunction" | "noDFG" | "noFTL") => {
                return Ok((self.constant(Word::UNDEFINED)?, 1));
            }
            Global(name) => {
                self.shell = true;
                let host = self.builtin(name).ok_or(Error::Unsupported {
                    offset: 0,
                    feature: "global intrinsic",
                })?;
                if matches!(
                    host,
                    Host::Shell(_) | Host::Describe | Host::TransferArrayBuffer
                ) {
                    let args = self.local()?;
                    self.emit("op_create_rest", &[Register(args), Unsigned(0)])?;
                    return Ok((self.call_host_list(host, args)?, 0));
                }
                if matches!(host, Host::Uri(_)) {
                    let text = self.string_argument(first, call)?;
                    (host, vec![text])
                } else {
                    (host, vec![first])
                }
            }
            IsNaN | IsFinite => (
                if method == IsNaN {
                    Host::IsNaN
                } else {
                    Host::IsFinite
                },
                vec![self.numeric_input(first)?],
            ),
            ParseInt | ParseFloat => {
                let input = self.primitive(first, call, Hint::Join)?;
                let text =
                    self.emit_call(Callee::Host(Host::FunctionString), &[input], call, false)?;
                if method == ParseInt {
                    (Host::ParseInt, vec![text, self.numeric_input(first + 1)?])
                } else {
                    (Host::ParseFloat, vec![text])
                }
            }
            Math("random") => (Host::MathRandom, vec![]),
            Math("sumPrecise") => return Ok((self.sum_precise(&[first], call)?, 1)),
            Math(name) => {
                let host = Host::Math(math_builtins::method(name).ok_or(Error::Unsupported {
                    offset: 0,
                    feature: "Math method",
                })?);
                if matches!(name, "hypot" | "min" | "max") {
                    return Ok((self.numeric_list(host)?, 0));
                }
                let mut inputs = vec![self.numeric_input(first)?];
                if matches!(name, "pow" | "atan2" | "imul") {
                    inputs.push(self.numeric_input(first + 1)?);
                }
                (host, inputs)
            }
        };
        Ok((
            self.emit_call(Callee::Host(host), &inputs, call, false)?,
            inputs.len(),
        ))
    }

    // The original callee and new.target stay rooted while hooks run.
    // Only primitive inputs are forwarded, so the native dispatch cannot
    // select the same conversion frame a second time.
    fn forward_intrinsic(&mut self, receiver: i32, inputs: &[i32], construct: bool) -> Result<i32> {
        let callee = self.snapshot(interpreter::CALLEE as i32)?;
        self.emit_call_with_receiver(
            Callee::Register(callee),
            inputs,
            (0, 0),
            construct,
            Some(receiver),
        )
    }

    // Complete ToNumber before accessing the next argument's conversion hooks.
    pub(super) fn numeric_input(&mut self, input: i32) -> Result<i32> {
        let primitive = self.primitive(input, (0, 0), Hint::Number)?;
        let result = self.local()?;
        self.emit(
            "op_to_number",
            &[Register(result), Register(primitive), Unsigned(0)],
        )?;
        Ok(result)
    }

    // One bounded bytecode loop and cache entry regardless of actual arity.
    fn numeric_list(&mut self, host: Host) -> Result<i32> {
        let args = self.local()?;
        self.emit("op_create_rest", &[Register(args), Unsigned(0)])?;
        let length = self.iterator_member(args, "length")?;
        let zero = self.constant(Word::from_i32(0))?;
        let index = self.snapshot(zero)?;
        let step = self.out.new_label();
        let done = self.out.new_label();
        // ToNumber of a Number does nothing, so a list of only Numbers needs
        // no conversion loop. The host step still validates each value in order.
        let numbers = self.emit_call(Callee::Host(Host::AllNumbers), &[args], (0, 0), false)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(numbers)], done)?;
        self.out.bind(step)?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(index), Register(length)],
            done,
        )?;
        let input = self.get_member((args, index))?;
        let value = self.numeric_input(input)?;
        if matches!(host, Host::StringFromCodePoint) {
            // Range validation must precede the next argument's hooks.
            self.emit_call(Callee::Host(host), &[value], (0, 0), false)?;
        }
        self.set_member((args, index), value, false)?;
        self.emit("op_inc", &[Register(index), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], step)?;
        self.out.bind(done)?;
        self.call_host_list(host, args)
    }

    fn call_host_list(&mut self, host: Host, args: i32) -> Result<i32> {
        let receiver = self.constant(Word::UNDEFINED)?;
        let builtin = Builtin {
            host,
            offset: 0,
            call: (0, 0),
            construct: false,
        };
        self.emit_varargs(
            Callee::Host(builtin),
            receiver,
            args,
            (0, 0),
            CallKind::Call,
        )
    }
}
