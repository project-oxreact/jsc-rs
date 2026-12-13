// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
// Original Rust code is BSD-3-Clause. Ordering, bounds and conversion
// diagnostics follow WebKit Source/JavaScriptCore/runtime/ArrayPrototype.cpp
// (arrayProtoFuncSlice) and JSObject.cpp. See ../interpreter/object/array.rs,
// WEBKIT-LICENSES and the repository's COPYING.LIB for upstream terms.

//! Array.prototype.slice.call reads through the VM so property getters and
//! conversion hooks use the caller's exception handlers and execution budget.

use super::*;
use crate::interpreter::{Error as VmError, PrototypeKind, Runtime, Site, WellKnown};

#[derive(Clone, Copy)]
pub(super) enum Step {
    Receiver,
    DefaultNumber,
    Length,
    Start,
    End,
    Species,
    Count,
}

impl Step {
    pub(super) fn run(
        self,
        args: &[RuntimeValue],
        runtime: &Runtime<'_>,
        site: Site<'_>,
    ) -> std::result::Result<RuntimeValue, VmError> {
        let first = &args[0];
        let number = match self {
            Self::Receiver => {
                if first.as_scalar().is_some_and(Word::is_undefined_or_null) {
                    let text = String::from_utf16_lossy(site.text);
                    return Err(runtime.throw_type_error(
                        &format!("{first} is not an object (evaluating '{text}')"),
                        site,
                    ));
                }
                // The VM exposes string indices directly as UTF-16 code units.
                // Other primitives have no own length or indexed properties.
                return match first {
                    RuntimeValue::Scalar(w) if w.is_boolean() => {
                        runtime.prototype_object(PrototypeKind::Boolean)
                    }
                    RuntimeValue::Scalar(_) => runtime.prototype_object(PrototypeKind::Number),
                    RuntimeValue::BigInt(_) => runtime.prototype_object(PrototypeKind::BigInt),
                    RuntimeValue::Symbol(_) => runtime.prototype_object(PrototypeKind::Object),
                    _ => Ok(first.clone()),
                };
            }
            Self::DefaultNumber => {
                // A missing virtual Object.prototype.toString gives NaN.
                // An explicit, unusable override has exhausted both methods.
                if runtime.has_method(
                    first,
                    &RuntimeValue::text("toString"),
                    Some(PrototypeKind::Object),
                    site,
                )? {
                    return Err(runtime.throw_type_error("No default value", site));
                }
                // Array stringification can recursively join nested arrays
                // and execute getters. Do not perform it inside a host call.
                if first.is_array() {
                    return Err(VmError::Unsupported {
                        offset: site.offset,
                        opcode: "array slice conversion",
                    });
                }
                first.try_to_number()?
            }
            Self::Species => {
                if matches!(first, RuntimeValue::Object(o) if o.is_callback()) {
                    return Err(VmError::Unsupported {
                        offset: site.offset,
                        opcode: "array slice species",
                    });
                }
                return Err(runtime.throw_type_error(
                    "Species construction did not get a valid constructor",
                    site,
                ));
            }
            Self::Length => builtins::to_length(first.try_to_number()?),
            Self::Start | Self::End => {
                let length = args[1].try_to_number()?;
                if matches!(self, Self::End) && args[2].as_scalar().is_some_and(Word::is_undefined)
                {
                    length
                } else {
                    let n = builtins::to_integer_or_infinity(first.try_to_number()?);
                    if n < 0.0 {
                        (length + n).max(0.0)
                    } else {
                        n.min(length)
                    }
                }
            }
            Self::Count => {
                let count = (args[1].try_to_number()? - first.try_to_number()?).max(0.0);
                if count > f64::from(u32::MAX) {
                    return Err(
                        runtime.throw_range_error("Length exceeded the maximum array length", site)
                    );
                }
                count
            }
        };
        Ok(Word::from_number_purified(number).into())
    }
}

impl Compiler<'_> {
    // Only specialize a literal property chain rooted at the global Array.
    // Capture the decision before an argument can replace the method.
    pub(super) fn slice_shadow(
        &mut self,
        p: &Program,
        object: ExprId,
        depth: u16,
        call: (usize, usize),
    ) -> Result<Option<(i32, Label)>> {
        let ExprKind::Member {
            object: prototype,
            property: method,
            optional: false,
        } = &p.expr(object).kind
        else {
            return Ok(None);
        };
        let ExprKind::Member {
            object: base,
            property,
            optional: false,
        } = &p.expr(*prototype).kind
        else {
            return Ok(None);
        };
        if self.prototype_kind(p, *base, property) != Some(PrototypeKind::Array)
            || Self::spelled_key(p, method).as_deref() != Some("slice")
        {
            return Ok(None);
        }
        let (array, key) = self.member(p, object, depth)?;
        let shadow = self.emit_call(
            Callee::Host(Host::HasMethod {
                home: Some(PrototypeKind::Array),
                optional: false,
            }),
            &[key, array],
            call,
            false,
        )?;
        let args = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(shadow)], args)?;
        Ok(Some((shadow, args)))
    }

    pub(super) fn borrowed_slice(&mut self, inputs: &[i32], call: (usize, usize)) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let receiver = inputs.first().copied().unwrap_or(undefined);
        let source = self.slice_step(Step::Receiver, &[receiver], call)?;
        let key = self.constant(RuntimeValue::text("length"))?;
        let raw = self.get_member((source, key))?;
        let raw = self.slice_primitive(raw, call)?;
        let length = self.slice_step(Step::Length, &[raw], call)?;
        let zero = self.constant(Word::from_i32(0))?;
        let start = if let Some(&arg) = inputs.get(1) {
            let value = self.slice_primitive(arg, call)?;
            self.slice_step(Step::Start, &[value, length], call)?
        } else {
            self.snapshot(zero)?
        };
        let end = if let Some(&arg) = inputs.get(2) {
            // Only the original undefined selects the default end. An
            // object converting to undefined instead gives NaN, hence zero.
            let value = self.slice_primitive(arg, call)?;
            self.slice_step(Step::End, &[value, length, arg], call)?
        } else {
            length
        };
        self.check_slice_species(source, call)?;
        let count = self.slice_step(Step::Count, &[start, end], call)?;
        let result = self.local()?;
        self.emit(
            "op_new_array_with_size",
            &[Register(result), Register(count)],
        )?;

        // Check presence afresh at each index. Earlier getters may have
        // deleted a property, exposed an inherited one or added a new one.
        let object = self.slice_test("op_is_object", source)?;
        let out = self.snapshot(zero)?;
        let step = self.out.new_label();
        let read = self.out.new_label();
        let next = self.out.new_label();
        let done = self.out.new_label();
        self.out.bind(step)?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(out), Register(count)],
            done,
        )?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(object)], read)?;
        let present = self.local()?;
        self.emit(
            "op_in_by_val",
            &[Register(present), Register(source), Register(start)],
        )?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(present)], next)?;
        self.out.bind(read)?;
        let value = self.get_member((source, start))?;
        self.set_member((result, out), value, true)?;
        self.out.bind(next)?;
        self.emit("op_inc", &[Register(start), Unsigned(0)])?;
        self.emit("op_inc", &[Register(out), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], step)?;
        self.out.bind(done)?;
        Ok(result)
    }

    fn slice_step(&mut self, step: Step, args: &[i32], call: (usize, usize)) -> Result<i32> {
        self.emit_call(Callee::Host(Host::BorrowedSlice(step)), args, call, false)
    }

    fn slice_test(&mut self, op: &str, value: i32) -> Result<i32> {
        let dst = self.local()?;
        self.emit(op, &[Register(dst), Register(value)])?;
        Ok(dst)
    }

    // ToPrimitive with the number hint. Invoke each method in a VM frame.
    fn slice_primitive(&mut self, input: i32, call: (usize, usize)) -> Result<i32> {
        if input >= FIRST_CONSTANT_REGISTER {
            return Ok(input);
        }
        let result = self.snapshot(input)?;
        let done = self.out.new_label();
        let object = self.slice_test("op_is_object", input)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(object)], done)?;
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
        let callable = self.slice_test("op_is_callable", method)?;
        let invoke = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(callable)], invoke)?;
        self.throw_error(
            "TypeError",
            "Symbol.toPrimitive is not a function, undefined, or null",
        )?;
        self.out.bind(invoke)?;
        let hint = self.constant(RuntimeValue::text("number"))?;
        let value = self.emit_call_with_receiver(
            Callee::Register(method),
            &[hint],
            call,
            false,
            Some(input),
        )?;
        self.mov(result, value)?;
        let object = self.slice_test("op_is_object", result)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(object)], done)?;
        self.throw_error("TypeError", "Symbol.toPrimitive returned an object")?;

        self.out.bind(ordinary)?;
        for name in ["valueOf", "toString"] {
            let key = self.constant(RuntimeValue::text(name))?;
            let method = self.get_member((input, key))?;
            let next = self.out.new_label();
            let callable = self.slice_test("op_is_callable", method)?;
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
            let object = self.slice_test("op_is_object", result)?;
            self.out
                .branch(opcode("op_jfalse"), &[Register(object)], done)?;
            self.out.bind(next)?;
        }
        let value = self.slice_step(Step::DefaultNumber, &[input], call)?;
        self.mov(result, value)?;
        self.out.bind(done)?;
        Ok(result)
    }

    // Only arrays consult constructor and @@species. Run both getters
    // before allocating even an empty result. Custom construction is not
    // available on this path, so reject it instead of substituting Array.
    fn check_slice_species(&mut self, source: i32, call: (usize, usize)) -> Result<()> {
        let done = self.out.new_label();
        let array = self.emit_call(Callee::Host(Host::IsArray), &[source], call, false)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(array)], done)?;
        let key = self.constant(RuntimeValue::text("constructor"))?;
        let ctor = self.get_member((source, key))?;
        let undefined = self.constant(Word::UNDEFINED)?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(ctor), Register(undefined)],
            done,
        )?;
        let object = self.slice_test("op_is_object", ctor)?;
        let lookup = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(object)], lookup)?;
        self.throw_error(
            "TypeError",
            "Species construction did not get a valid constructor",
        )?;
        self.out.bind(lookup)?;
        let key = self.emit_call(
            Callee::Host(Host::WellKnownSymbol(WellKnown::Species)),
            &[],
            call,
            false,
        )?;
        let species = self.get_member((ctor, key))?;
        self.out
            .branch(opcode("op_jundefined_or_null"), &[Register(species)], done)?;
        self.slice_step(Step::Species, &[species], call)?;
        self.out.bind(done)?;
        Ok(())
    }
}
