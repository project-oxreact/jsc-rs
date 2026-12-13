// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
// Original Rust code is BSD-3-Clause. Ordering, bounds and conversion
// diagnostics follow WebKit Source/JavaScriptCore/runtime/ArrayPrototype.cpp
// (arrayProtoFuncSlice) and JSObject.cpp. See ../interpreter/object/array.rs,
// WEBKIT-LICENSES and the repository's COPYING.LIB for upstream terms.

//! Array.prototype.slice.call reads through the VM so property getters and
//! conversion hooks use the caller's exception handlers and execution budget.

use super::conversion::Hint;
use super::*;
use crate::interpreter::{Error as VmError, PrototypeKind, Runtime, Site, WellKnown};

#[derive(Clone, Copy)]
pub(super) enum Step {
    Receiver,
    DefaultNumber,
    ArrayString,
    NativeDefault,
    WasmValue,
    Length,
    Start,
    End,
    Species,
    ForeignArray,
    PlainRange,
    PlainSplice,
    PlainConcat,
    PlainPush,
    PlainPop,
    PlainShift,
    PlainUnshift,
    RealArray,
    ConcatReceiver,
    BoxReceiver,
    SpliceReceiver,
    WritableLength,
    CopyWithinReceiver,
    FillReceiver,
    DeleteCount,
    Count,
    WithIndex,
    Depth,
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
            Self::BoxReceiver => {
                if first.as_scalar().is_some_and(Word::is_undefined_or_null) {
                    return Err(runtime.throw_type_error("Array method requires an object", site));
                }
                return runtime.construct_object(Some(first), site.offset);
            }
            Self::SpliceReceiver => {
                if first.as_scalar().is_some_and(Word::is_undefined_or_null) {
                    let text = String::from_utf16_lossy(site.text);
                    return Err(runtime.throw_type_error(
                        &format!("{first} is not an object (evaluating '{text}')"),
                        site,
                    ));
                }
                return runtime.construct_object(Some(first), site.offset);
            }
            // A builtin that writes `length` reports a refusal with the read-only message, where
            // an assignment in a script says that the array length is not writable.
            Self::WritableLength => {
                if let RuntimeValue::Object(object) = first
                    && !object.is_proxy()
                    && let Ok(length) = object.own_data_property(&"length".into())
                    && !length.writable
                {
                    return Err(
                        runtime.throw_type_error("Attempted to assign to readonly property.", site)
                    );
                }
                return Ok(Word::UNDEFINED.into());
            }
            Self::CopyWithinReceiver => {
                if first.as_scalar().is_some_and(Word::is_undefined_or_null) {
                    return Err(runtime.throw_type_error(
                        "Array.prototype.copyWithin requires that |this| not be null or undefined",
                        site,
                    ));
                }
                if matches!(first, RuntimeValue::Object(_)) {
                    return Ok(first.clone());
                }
                return runtime.construct_object(Some(first), site.offset);
            }
            Self::FillReceiver => {
                if first.as_scalar().is_some_and(Word::is_undefined_or_null) {
                    return Err(runtime.throw_type_error(
                        "Array.prototype.fill requires that |this| not be null or undefined",
                        site,
                    ));
                }
                if matches!(first, RuntimeValue::Object(_)) {
                    return Ok(first.clone());
                }
                return runtime.construct_object(Some(first), site.offset);
            }
            Self::DeleteCount => builtins::to_integer_or_infinity(first.try_to_number()?)
                .max(0.0)
                .min(args[1].try_to_number()?),
            Self::ArrayString => {
                // A concrete override (even undefined) shadows the virtual
                // Array.prototype.toString. Never fetch an accessor here.
                let is_array = match first {
                    RuntimeValue::Object(proxy) if proxy.is_proxy() => proxy.proxy_is_array()?,
                    _ => first.is_array(),
                };
                return Ok(Word::from_bool(
                    is_array
                        && !runtime.has_method(
                            first,
                            &RuntimeValue::text("toString"),
                            Some(PrototypeKind::Array),
                            site,
                        )?,
                )
                .into());
            }
            // Shell views and buffers have a real toString and may inherit conversion
            // hooks. An absent virtual Object.prototype.valueOf just returns
            // the object, so undefined here skips straight to toString.
            Self::NativeDefault => {
                return Ok(Word::from_bool(match first {
                    RuntimeValue::Object(o) if o.has_typed_intrinsics() => {
                        if !runtime.has_method(
                            first,
                            &RuntimeValue::text("valueOf"),
                            Some(PrototypeKind::Object),
                            site,
                        )? {
                            return Ok(Word::UNDEFINED.into());
                        }
                        false
                    }
                    RuntimeValue::Object(o) if o.is_typed() => {
                        !o.defines_method("valueOf")? && !o.defines_method("toString")?
                    }
                    _ => false,
                })
                .into());
            }
            // A WebAssembly.Global whose conversion methods are the engine's
            // converts as the value it holds, a BigInt for an i64 global,
            // without the calls. Anything else gives itself back, and the
            // conversion calls the methods it finds.
            Self::WasmValue => {
                return match first {
                    RuntimeValue::Object(o)
                        if o.is_wasm_global() && o.wasm_global_intact(true)? =>
                    {
                        Ok(o.wasm_primitive()?.unwrap_or_else(|| first.clone()))
                    }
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
                // An array reaching this point exhausted both methods.
                if first.is_array()
                    || matches!(first, RuntimeValue::Object(o) if o.has_view_intrinsics())
                {
                    return Err(runtime.throw_type_error("No default value", site));
                }
                // The proxy has no native conversion slots of its own. Its
                // observable methods have already run with the proxy as this.
                if matches!(first, RuntimeValue::Object(o) if o.is_proxy()) {
                    f64::NAN
                } else {
                    first.try_to_number()?
                }
            }
            Self::Species => {
                return Ok(Word::from_bool(runtime.array_species_is_default(first, site)?).into());
            }
            Self::ForeignArray => {
                return Ok(Word::from_bool(runtime.is_foreign_array_constructor(first)?).into());
            }
            // The array the host concatenation copies as the pinned engine does, with nothing
            // that can run script while it reads: the arguments are in a rest array.
            Self::PlainConcat => {
                return Ok(Word::from_bool(super::array_concat::plain(args, runtime)?).into());
            }
            // `push` of a plain array with the arguments in a rest array, the new length being
            // one that an array can have.
            Self::PlainPush => {
                let plain = if let RuntimeValue::Object(array) = first
                    && array.is_array()?
                    && let RuntimeValue::Object(rest) = &args[1]
                {
                    array
                        .array_length()?
                        .checked_add(rest.array_length()?)
                        .is_some()
                        && array.plain_push_pop(true)?
                } else {
                    false
                };
                return Ok(Word::from_bool(plain).into());
            }
            Self::PlainPop => {
                let plain = matches!(first, RuntimeValue::Object(array)
                    if array.is_array()? && array.plain_push_pop(false)?);
                return Ok(Word::from_bool(plain).into());
            }
            Self::PlainShift => {
                let plain = matches!(first, RuntimeValue::Object(array)
                    if array.is_array()? && array.plain_shift_unshift(false)?);
                return Ok(Word::from_bool(plain).into());
            }
            // `unshift` of a plain array with the arguments in a rest array.
            Self::PlainUnshift => {
                let plain = if let RuntimeValue::Object(array) = first
                    && array.is_array()?
                    && let RuntimeValue::Object(rest) = &args[1]
                {
                    array
                        .array_length()?
                        .checked_add(rest.array_length()?)
                        .is_some()
                        && array.plain_shift_unshift(true)?
                } else {
                    false
                };
                return Ok(Word::from_bool(plain).into());
            }
            // An array object itself, not a proxy of one.
            Self::RealArray => {
                return Ok(Word::from_bool(first.is_array()).into());
            }
            Self::ConcatReceiver => {
                if first.as_scalar().is_some_and(Word::is_undefined_or_null) {
                    return Err(runtime.throw_type_error(
                        "Array.prototype.concat requires that |this| not be null or undefined",
                        site,
                    ));
                }
                return runtime.construct_object(Some(first), site.offset);
            }
            // The receiver is an array that the host method copies as the pinned engine does:
            // nothing observable can run while it reads the range.
            Self::PlainRange => {
                let plain = if let RuntimeValue::Object(object) = first
                    && object.is_array()?
                {
                    args.iter().skip(1).take(2).all(|v| {
                        v.as_scalar()
                            .is_some_and(|w| w.is_number() || w.is_undefined())
                    }) && runtime.plain_array_copy(object)?
                } else {
                    false
                };
                return Ok(Word::from_bool(plain).into());
            }
            // The same for `splice`, whose arguments are in a rest array: the host method
            // converts a start and a count that are numbers, and takes any item.
            Self::PlainSplice => {
                let plain = if let RuntimeValue::Object(object) = first
                    && object.is_array()?
                    && let RuntimeValue::Object(rest) = &args[1]
                {
                    let simple = |index| -> std::result::Result<bool, VmError> {
                        Ok(index >= rest.array_length()?
                            || rest
                                .array_get(index)?
                                .as_scalar()
                                .is_some_and(|w| w.is_number() || w.is_undefined()))
                    };
                    simple(0)? && simple(1)? && runtime.plain_array_copy(object)?
                } else {
                    false
                };
                return Ok(Word::from_bool(plain).into());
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
            // `flat`: the depth, `ToIntegerOrInfinity` of the argument and not below zero.
            Self::Depth => builtins::to_integer_or_infinity(first.try_to_number()?).max(0.0),
            // `with`: the index to replace, or the `RangeError` of an index outside the array.
            Self::WithIndex => {
                let length = args[1].try_to_number()?;
                let relative = builtins::to_integer_or_infinity(first.try_to_number()?);
                let actual = if relative >= 0.0 {
                    relative
                } else {
                    length + relative
                };
                if actual >= length || actual < 0.0 {
                    return Err(runtime.throw_range_error("Array index out of range", site));
                }
                actual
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
    /// `String.prototype.concat` on a non-array receiver: `RequireObjectCoercible`
    /// first, then `ToString` of the receiver and each argument in order.
    /// Object arguments run their coercion hooks in the caller's frame.
    pub(super) fn string_concat(&mut self, inputs: &[i32], call: (usize, usize)) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let receiver = inputs.first().copied().unwrap_or(undefined);
        let ok = self.out.new_label();
        self.out
            .branch(opcode("op_jnundefined_or_null"), &[Register(receiver)], ok)?;
        self.throw_error(
            "TypeError",
            "String.prototype.concat requires that |this| not be null or undefined",
        )?;
        self.out.bind(ok)?;
        let first = self.primitive(receiver, call, conversion::Hint::Join)?;
        let result = self.local()?;
        self.emit("op_to_string", &[Register(result), Register(first)])?;
        for &argument in &inputs[1..] {
            let primitive = self.primitive(argument, call, conversion::Hint::Join)?;
            let text = self.local()?;
            self.emit("op_to_string", &[Register(text), Register(primitive)])?;
            let combined = self.binary(BinaryOp::Add, result, text, call.0)?;
            self.mov(result, combined)?;
        }
        Ok(result)
    }

    /// The frame of `Array.prototype.slice`, with `this`, the start and the end in its first
    /// three registers. A plain array whose range arguments are numbers is copied by the host
    /// method in one step; anything else, which can run script while it reads (a getter, a
    /// trap, a conversion, a species constructor), takes the generic algorithm in this frame,
    /// so its exceptions show the native function in their stack.
    pub(super) fn slice_frame(&mut self) -> Result<i32> {
        let call = (0, 0);
        let first = FIRST_ARGUMENT as i32;
        let inputs = [first - 1, first, first + 1];
        let start = self.out.position();
        let plain = self.slice_step(Step::PlainRange, &inputs, call)?;
        let generic = self.out.new_label();
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(plain)], generic)?;
        let result = self.emit_call(
            Callee::Host(Host::StringMethod(builtins::StringMethod::Slice)),
            &inputs,
            call,
            false,
        )?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(generic)?;
        let copy = self.borrowed_slice(&inputs, call)?;
        self.mov(result, copy)?;
        self.out.bind(done)?;
        self.native_frames
            .push((start..self.out.position(), "slice"));
        Ok(result)
    }

    pub(super) fn borrowed_slice(&mut self, inputs: &[i32], call: (usize, usize)) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let receiver = inputs.first().copied().unwrap_or(undefined);
        let source = self.slice_step(Step::Receiver, &[receiver], call)?;
        let length = self.array_like_length(source, call)?;
        let zero = self.constant(Word::from_i32(0))?;
        let start = if let Some(&arg) = inputs.get(1) {
            let value = self.primitive(arg, call, Hint::Number)?;
            self.slice_step(Step::Start, &[value, length], call)?
        } else {
            self.snapshot(zero)?
        };
        let end = if let Some(&arg) = inputs.get(2) {
            // Only the original undefined selects the default end. An
            // object converting to undefined instead gives NaN, hence zero.
            let value = self.primitive(arg, call, Hint::Number)?;
            self.slice_step(Step::End, &[value, length, arg], call)?
        } else {
            length
        };
        let count = self.slice_step(Step::Count, &[start, end], call)?;
        self.copy_array_range(source, start, count, call)
    }

    pub(super) fn array_like_length(&mut self, source: i32, call: (usize, usize)) -> Result<i32> {
        let key = self.constant(RuntimeValue::text("length"))?;
        let raw = self.get_member((source, key))?;
        let raw = self.primitive(raw, call, Hint::Number)?;
        self.slice_step(Step::Length, &[raw], call)
    }

    pub(super) fn copy_array_range(
        &mut self,
        source: i32,
        start: i32,
        count: i32,
        call: (usize, usize),
    ) -> Result<i32> {
        let zero = self.constant(Word::from_i32(0))?;
        let result = self.local()?;
        self.array_species_create(source, count, result, call)?;

        // Check presence afresh at each index. Earlier getters may have
        // deleted a property, exposed an inherited one or added a new one.
        let object = self.conversion_test("op_is_object", source)?;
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
        self.set_builtin_length(result, count, call)?;
        Ok(result)
    }

    /// `Set(object, "length", count, true)` as a builtin makes it.
    pub(super) fn set_builtin_length(
        &mut self,
        object: i32,
        count: i32,
        call: (usize, usize),
    ) -> Result<()> {
        self.slice_step(Step::WritableLength, &[object], call)?;
        self.set_array_result_length(object, count)
    }

    pub(super) fn set_array_result_length(&mut self, result: i32, count: i32) -> Result<()> {
        let key = self.constant(RuntimeValue::text("length"))?;
        self.set_array_property(result, key, count)
    }

    pub(super) fn set_array_property(&mut self, result: i32, key: i32, count: i32) -> Result<()> {
        // Set with Throw=true even when the calling script is sloppy.
        self.emit(
            "op_put_by_val",
            &[
                Register(result),
                Register(key),
                Register(count),
                Unsigned(0),
            ],
        )
    }

    pub(super) fn slice_step(
        &mut self,
        step: Step,
        args: &[i32],
        call: (usize, usize),
    ) -> Result<i32> {
        self.emit_call(Callee::Host(Host::BorrowedSlice(step)), args, call, false)
    }

    // Only arrays consult constructor and @@species. Run both getters
    // before allocating even an empty result. Custom species receive one
    // numeric argument and can return a non-array object.
    pub(super) fn array_species_create(
        &mut self,
        source: i32,
        size: i32,
        result: i32,
        call: (usize, usize),
    ) -> Result<()> {
        let default = self.out.new_label();
        let done = self.out.new_label();
        let array = self.emit_call(Callee::Host(Host::IsArray), &[source], call, false)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(array)], default)?;
        let key = self.constant(RuntimeValue::text("constructor"))?;
        let ctor = self.get_member((source, key))?;
        let undefined = self.constant(Word::UNDEFINED)?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(ctor), Register(undefined)],
            default,
        )?;
        let object = self.conversion_test("op_is_object", ctor)?;
        let lookup = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(object)], lookup)?;
        self.throw_error(
            "TypeError",
            "Species construction did not get a valid constructor",
        )?;
        self.out.bind(lookup)?;
        let foreign = self.slice_step(Step::ForeignArray, &[ctor], call)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(foreign)], default)?;
        let key = self.emit_call(
            Callee::Host(Host::WellKnownSymbol(WellKnown::Species)),
            &[],
            call,
            false,
        )?;
        let species = self.get_member((ctor, key))?;
        self.out.branch(
            opcode("op_jundefined_or_null"),
            &[Register(species)],
            default,
        )?;
        let intrinsic = self.slice_step(Step::Species, &[species], call)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(intrinsic)], default)?;
        let custom = self.emit_call_with_receiver(
            Callee::Register(species),
            &[size],
            call,
            true,
            Some(species),
        )?;
        self.mov(result, custom)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(default)?;
        // `ArrayCreate` refuses a length above 2 ** 32 - 1, which a receiver that is not an
        // array can have. A species constructor is given any length.
        self.check_copy_length(size)?;
        self.emit(
            "op_new_array_with_size",
            &[Register(result), Register(size)],
        )?;
        self.out.bind(done)?;
        Ok(())
    }
}
