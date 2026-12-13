// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
// Original Rust code is BSD-3-Clause. Ordering, bounds and conversion
// diagnostics follow WebKit Source/JavaScriptCore/runtime/ArrayPrototype.cpp
// (arrayProtoFuncSlice) and JSObject.cpp. See ../interpreter/object/array.rs,
// WEBKIT-LICENSES and the repository's COPYING.LIB for upstream terms.

//! Conversion hooks use ordinary getter and call bytecode. Function
//! constructor coercion runs after all argument expressions have completed.
use super::*;
use interpreter::{PrototypeKind, WellKnown};

#[derive(Clone, Copy)]
pub(super) enum Hint {
    Number,
    /// The default hint of `+`: valueOf then toString, except for a Date,
    /// which reads it as the string hint.
    Default,
    /// The number hint of `<`, `<=`, `>`, `>=` and the arithmetic operators.
    /// It calls the hooks in the order of the number hint, but an object that
    /// has no number of its own ends as its text, as the default hint does,
    /// since two strings compare as strings and a text becomes a number
    /// afterwards.
    Compare,
    // Preserve the primitive for either ToBigInt or ToNumber.
    Element,
    String,
    /// String hint for `ToPropertyKey`, with the virtual object tag fallback
    /// that a property key needs.
    PropertyKey,
    Source,
    Specifier,
    Join,
    /// String hint for group keys. The virtual `toString` fallback is the
    /// `Object.prototype.toString` tag, as `ToPropertyKey` needs, without the
    /// function-source restriction of the plain string hint.
    GroupKey,
    /// Number hint for `ToBigInt`, whose fallback keeps an object's string
    /// form instead of converting it to a number.
    BigInt,
}

impl Compiler<'_> {
    // The original intrinsic stays in CALLEE even if a getter replaces the
    // global. Forward only strings so this call never needs another converter.
    pub(super) fn function_arguments(&mut self) -> Result<i32> {
        let args = self.local()?;
        self.emit("op_create_rest", &[Register(args), Unsigned(0)])?;
        let key = self.constant(RuntimeValue::text("length"))?;
        let length = self.get_member((args, key))?;
        let zero = self.constant(Word::from_i32(0))?;
        let index = self.snapshot(zero)?;
        let step = self.out.new_label();
        let done = self.out.new_label();
        self.out.bind(step)?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(index), Register(length)],
            done,
        )?;
        let input = self.get_member((args, index))?;
        let value = self.primitive(input, (0, 0), Hint::Source)?;
        let text = self.emit_call(Callee::Host(Host::FunctionString), &[value], (0, 0), false)?;
        self.set_member((args, index), text, false)?;
        self.emit("op_inc", &[Register(index), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], step)?;
        self.out.bind(done)?;
        let target = self.snapshot(interpreter::CALLEE as i32)?;
        let new_target = FIRST_ARGUMENT as i32 - 1;
        self.emit_varargs(
            Callee::Register(target),
            new_target,
            args,
            (0, 0),
            CallKind::Construct,
        )
    }

    // Both virtual methods perform observable property reads. In particular,
    // a tag getter can throw before the next argument is converted.
    fn source_default_string(&mut self, input: i32, call: (usize, usize)) -> Result<i32> {
        let ordinary = self.out.new_label();
        let done = self.out.new_label();
        let regexp = self.emit_call(
            Callee::Host(Host::InheritsRegExpPrototype),
            &[input],
            call,
            false,
        )?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(regexp)], ordinary)?;
        let result = self.regexp_to_string_generic(&[input], call)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(ordinary)?;
        let text = self.borrowed_object_to_string(&[input], call)?;
        self.mov(result, text)?;
        self.out.bind(done)?;
        Ok(result)
    }

    pub(super) fn conversion_test(&mut self, op: &str, value: i32) -> Result<i32> {
        let dst = self.local()?;
        self.emit(op, &[Register(dst), Register(value)])?;
        Ok(dst)
    }

    /// Call a `Symbol.toPrimitive` method that was read and is neither
    /// undefined nor null. A method that is not callable, or that returns an
    /// object, throws; otherwise the primitive is left in `result` and control
    /// continues at `done`.
    fn call_to_primitive(
        &mut self,
        input: i32,
        method: i32,
        label: &str,
        call: (usize, usize),
        result: i32,
        done: Label,
    ) -> Result<()> {
        let callable = self.conversion_test("op_is_callable", method)?;
        let invoke = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(callable)], invoke)?;
        self.throw_error(
            "TypeError",
            "Symbol.toPrimitive is not a function, undefined, or null",
        )?;
        self.out.bind(invoke)?;
        let hint_value = self.constant(RuntimeValue::text(label))?;
        let value = self.emit_call_with_receiver(
            Callee::Register(method),
            &[hint_value],
            call,
            false,
            Some(input),
        )?;
        self.mov(result, value)?;
        let object = self.conversion_test("op_is_object", result)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(object)], done)?;
        self.throw_error("TypeError", "Symbol.toPrimitive returned an object")
    }

    /// The operand of `String(x)` and `new String(x)`: an object converts with
    /// the string hint, each hook an ordinary call, and a symbol it yields
    /// throws. A symbol operand is not converted here, since `String(symbol)`
    /// describes it while `new String(symbol)` throws in the constructor.
    pub(super) fn string_argument(&mut self, input: i32, call: (usize, usize)) -> Result<i32> {
        if input >= FIRST_CONSTANT_REGISTER {
            return Ok(input);
        }
        let object = self.conversion_test("op_is_object", input)?;
        let primitive = self.primitive(input, call, Hint::Join)?;
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(object)], done)?;
        self.emit_call(
            Callee::Host(Host::ToStringSymbolCheck),
            &[primitive],
            call,
            false,
        )?;
        self.out.bind(done)?;
        Ok(primitive)
    }

    /// ToNumeric of a primitive: a BigInt stays, anything else is a number,
    /// and a symbol throws.
    pub(super) fn numeric(&mut self, input: i32) -> Result<i32> {
        let dst = self.local()?;
        self.emit(
            "op_to_numeric",
            &[Register(dst), Register(input), Unsigned(0)],
        )?;
        Ok(dst)
    }

    // ToPrimitive invokes each method in a VM frame.
    pub(super) fn primitive(
        &mut self,
        input: i32,
        call: (usize, usize),
        hint: Hint,
    ) -> Result<i32> {
        self.convert_primitive(input, call, hint, true)
    }

    // OrdinaryToPrimitive must not consult @@toPrimitive again.
    pub(super) fn ordinary_primitive(&mut self, input: i32, hint: Hint) -> Result<i32> {
        self.convert_primitive(input, (0, 0), hint, false)
    }

    fn convert_primitive(
        &mut self,
        input: i32,
        call: (usize, usize),
        hint: Hint,
        exotic: bool,
    ) -> Result<i32> {
        if input >= FIRST_CONSTANT_REGISTER {
            return Ok(input);
        }
        let result = self.snapshot(input)?;
        let done = self.out.new_label();
        let object = self.conversion_test("op_is_object", input)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(object)], done)?;
        if matches!(
            hint,
            Hint::Number | Hint::Element | Hint::Default | Hint::Compare
        ) {
            let value = self.emit_call(
                Callee::Host(Host::BorrowedSlice(array_slice::Step::WasmValue)),
                &[input],
                call,
                false,
            )?;
            self.mov(result, value)?;
            let object = self.conversion_test("op_is_object", result)?;
            self.out
                .branch(opcode("op_jfalse"), &[Register(object)], done)?;
        }
        let (label, methods) = match hint {
            Hint::Default => ("default", ["valueOf", "toString"]),
            Hint::Number | Hint::BigInt | Hint::Element | Hint::Compare => {
                ("number", ["valueOf", "toString"])
            }
            Hint::String
            | Hint::PropertyKey
            | Hint::Specifier
            | Hint::Source
            | Hint::Join
            | Hint::GroupKey => ("string", ["toString", "valueOf"]),
        };
        if exotic {
            let key = self.emit_call(
                Callee::Host(Host::WellKnownSymbol(WellKnown::ToPrimitive)),
                &[],
                call,
                false,
            )?;
            let method = self.get_member((input, key))?;
            let ordinary = self.out.new_label();
            self.out.branch(
                opcode("op_jundefined_or_null"),
                &[Register(method)],
                ordinary,
            )?;
            self.call_to_primitive(input, method, label, call, result, done)?;

            self.out.bind(ordinary)?;
        }
        let defaults = self.out.new_label();
        let to_string = self.out.new_label();
        if matches!(
            hint,
            Hint::Number | Hint::Element | Hint::Default | Hint::Compare
        ) {
            let typed = self.emit_call(
                Callee::Host(Host::BorrowedSlice(array_slice::Step::NativeDefault)),
                &[input],
                call,
                false,
            )?;
            self.out
                .branch(opcode("op_jtrue"), &[Register(typed)], defaults)?;
            self.out.branch(
                opcode("op_jundefined_or_null"),
                &[Register(typed)],
                to_string,
            )?;
        }
        for name in methods {
            if name == "toString" {
                self.out.bind(to_string)?;
            }
            let key = self.constant(RuntimeValue::text(name))?;
            let next = self.out.new_label();
            if name == "toString"
                && matches!(
                    hint,
                    Hint::Number
                        | Hint::Element
                        | Hint::Default
                        | Hint::Compare
                        | Hint::Join
                        | Hint::Source
                        | Hint::BigInt
                )
            {
                let ordinary = self.out.new_label();
                let virtual_array =
                    self.slice_step(array_slice::Step::ArrayString, &[input], call)?;
                self.out
                    .branch(opcode("op_jfalse"), &[Register(virtual_array)], ordinary)?;
                // The virtual array method may call a custom join or iterate
                // nested elements. A VM call keeps recursion off the Rust stack.
                let value = self.emit_call_with_receiver(
                    Callee::Array(interpreter::ArrayBuiltin::ToString),
                    &[],
                    call,
                    false,
                    Some(input),
                )?;
                self.mov(result, value)?;
                let object = self.conversion_test("op_is_object", result)?;
                self.out
                    .branch(opcode("op_jfalse"), &[Register(object)], done)?;
                self.out.branch(opcode("op_jmp"), &[], next)?;
                self.out.bind(ordinary)?;
            }
            if matches!(
                hint,
                Hint::String
                    | Hint::Source
                    | Hint::Join
                    | Hint::Default
                    | Hint::Compare
                    | Hint::PropertyKey
                    | Hint::Specifier
                    | Hint::GroupKey
            ) && name == "toString"
            {
                // A virtual default toString takes precedence over valueOf.
                let concrete = self.emit_call(
                    Callee::Host(Host::HasMethod {
                        home: Some(PrototypeKind::Object),
                        optional: false,
                    }),
                    &[key, input],
                    call,
                    false,
                )?;
                let read = self.out.new_label();
                self.out
                    .branch(opcode("op_jtrue"), &[Register(concrete)], read)?;
                if !matches!(hint, Hint::Source) {
                    self.virtual_function_tag(input, result, done, call)?;
                }
                let text = match hint {
                    Hint::Source => self.source_default_string(input, call)?,
                    Hint::Specifier | Hint::Join | Hint::Default | Hint::Compare => {
                        self.emit_call(Callee::Host(Host::ToStringValue), &[input], call, false)?
                    }
                    Hint::PropertyKey => {
                        self.emit_call(Callee::Host(Host::SymbolForDefault), &[input], call, false)?
                    }
                    Hint::GroupKey => {
                        let key = self.emit_call(
                            Callee::Host(Host::WellKnownSymbol(WellKnown::ToStringTag)),
                            &[],
                            call,
                            false,
                        )?;
                        let tag = self.get_member((input, key))?;
                        let text = self.emit_call(
                            Callee::Host(Host::ObjectPrototypeToString),
                            &[input, tag],
                            call,
                            false,
                        )?;
                        self.mov(result, text)?;
                        self.out.branch(opcode("op_jmp"), &[], done)?;
                    }
                    _ => {
                        self.emit_call(Callee::Host(Host::FunctionString), &[input], call, false)?
                    }
                };
                self.mov(result, text)?;
                self.out.branch(opcode("op_jmp"), &[], done)?;
                self.out.bind(read)?;
            }
            let method = self.get_member((input, key))?;
            let callable = self.conversion_test("op_is_callable", method)?;
            self.out
                .branch(opcode("op_jfalse"), &[Register(callable)], next)?;
            let value = self.emit_call_with_receiver(
                Callee::Register(method),
                &[],
                call,
                false,
                Some(input),
            )?;
            self.mov(result, value)?;
            let object = self.conversion_test("op_is_object", result)?;
            self.out
                .branch(opcode("op_jfalse"), &[Register(object)], done)?;
            self.out.bind(next)?;
        }
        match hint {
            Hint::Default | Hint::Compare => {
                self.throw_error("TypeError", "No default value")?;
                // An object that converts natively, such as a typed array,
                // gives its string form where the number hint gives a number.
                self.out.bind(defaults)?;
                let text =
                    self.emit_call(Callee::Host(Host::ToStringValue), &[input], call, false)?;
                self.mov(result, text)?;
                self.out.bind(done)?;
                return Ok(result);
            }
            _ => self.out.bind(defaults)?,
        }
        match hint {
            Hint::Default | Hint::Compare => unreachable!("handled above"),
            Hint::Element => {
                let value = self.typed_step(interpreter::TypedOp::ElementDefault, &[input])?;
                self.mov(result, value)?;
            }
            Hint::Number => {
                let value = self.emit_call(
                    Callee::Host(Host::BorrowedSlice(array_slice::Step::DefaultNumber)),
                    &[input],
                    call,
                    false,
                )?;
                self.mov(result, value)?;
            }
            Hint::BigInt => {
                let value = self.emit_call(
                    Callee::Host(Host::BigIntDefaultString),
                    &[input],
                    call,
                    false,
                )?;
                self.mov(result, value)?;
            }
            Hint::String
            | Hint::PropertyKey
            | Hint::Specifier
            | Hint::Source
            | Hint::Join
            | Hint::GroupKey => self.throw_error("TypeError", "No default value")?,
        }
        self.out.bind(done)?;
        Ok(result)
    }
}
