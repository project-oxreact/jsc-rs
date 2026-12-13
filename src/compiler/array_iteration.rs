// SPDX-License-Identifier: BSD-3-Clause
//! Lower calls to array iteration methods into ordinary bytecode. Script
//! callbacks then use the enclosing VM's call stack, exception handlers and
//! instruction budget. The source length is fixed but each element is looked
//! up immediately before its call.
use super::builtins::ArrayMethod;
use super::*;
use crate::interpreter::TypedStep;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Iteration {
    Map,
    Filter,
    FlatMap,
    ForEach,
    Every,
    Any,
    Find,
    FindLast,
    FindIndex,
    FindLastIndex,
    Reduce,
    ReduceRight,
}

impl Iteration {
    pub(super) fn named(key: &str) -> Option<Self> {
        Self::METHODS
            .iter()
            .find(|(name, _)| key == *name)
            .map(|(_, method)| *method)
    }

    pub(super) fn name(self) -> &'static str {
        Self::METHODS
            .iter()
            .find(|(_, method)| *method == self)
            .unwrap()
            .0
    }

    const METHODS: &[(&str, Self)] = &[
        ("map", Self::Map),
        ("filter", Self::Filter),
        ("flatMap", Self::FlatMap),
        ("forEach", Self::ForEach),
        ("every", Self::Every),
        ("some", Self::Any),
        ("find", Self::Find),
        ("findLast", Self::FindLast),
        ("findIndex", Self::FindIndex),
        ("findLastIndex", Self::FindLastIndex),
        ("reduce", Self::Reduce),
        ("reduceRight", Self::ReduceRight),
    ];
}

impl Compiler<'_> {
    pub(super) fn array_iteration(
        &mut self,
        method: Iteration,
        inputs: &[i32],
        call: (usize, usize),
    ) -> Result<i32> {
        use Iteration::*;
        let array = inputs[0];
        let undefined = self.constant(Word::UNDEFINED)?;
        let callback = inputs.get(1).copied().unwrap_or(undefined);
        let length = self.emit_call(
            Callee::Host(Host::ArrayIteration(method)),
            &[array, callback],
            call,
            false,
        )?;
        let result = self.local()?;
        let stop = self.out.new_label();
        // Where the typed loop ends: past the seed check of the array loop, which only
        // that loop initializes.
        let done = self.out.new_label();
        if method != FlatMap {
            // The prepare call returns `true` for a typed array, whose loop differs from
            // the array's: it never skips an index, so it has a body of its own.
            let truth = self.constant(Word::TRUE)?;
            let is_typed = self.binary(BinaryOp::StrictEq, length, truth, call.0)?;
            let array_path = self.out.new_label();
            self.out
                .branch(opcode("op_jfalse"), &[Register(is_typed)], array_path)?;
            self.typed_iteration(method, inputs, call, result, done, false)?;
            self.out.bind(array_path)?;
        }
        if method == ForEach {
            self.mov(result, undefined)?;
        }
        self.indexed_iteration(method, inputs, call, length, result, stop, None)?;
        self.out.bind(done)?;
        Ok(result)
    }

    /// The indexed loop shared by array and array-like receivers. `length` is
    /// already converted; every present index is read immediately before its
    /// callback so holes, inherited values and side effects stay observable.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn indexed_iteration(
        &mut self,
        method: Iteration,
        inputs: &[i32],
        call: (usize, usize),
        length: i32,
        result: i32,
        stop: Label,
        missing_seed: Option<i32>,
    ) -> Result<()> {
        use Iteration::*;
        let array = inputs[0];
        let undefined = self.constant(Word::UNDEFINED)?;
        let zero = self.constant(Word::from_i32(0))?;
        let callback = inputs.get(1).copied().unwrap_or(undefined);
        let mut output_index = None;
        let reverse = matches!(method, FindLast | FindLastIndex | ReduceRight);
        let reducing = matches!(method, Reduce | ReduceRight);
        let index = self.snapshot(if reverse { length } else { zero })?;
        match method {
            Map | Filter | FlatMap => {
                let size = if method == Map {
                    length
                } else {
                    if method == Filter {
                        output_index = Some(self.snapshot(zero)?);
                    }
                    zero
                };
                if method == FlatMap {
                    self.emit(
                        "op_new_array_with_size",
                        &[Register(result), Register(size)],
                    )?;
                } else {
                    self.array_species_create(array, size, result, call)?;
                }
            }
            _ => {
                let initial = match method {
                    Every | Any => self.constant(Word::from_bool(method == Every))?,
                    FindIndex | FindLastIndex => self.constant(Word::from_i32(-1))?,
                    Reduce | ReduceRight => inputs.get(2).copied().unwrap_or(undefined),
                    _ => undefined,
                };
                self.mov(result, initial)?;
            }
        }
        // A missing initial accumulator differs from an explicit undefined.
        // Borrowed reduce passes a runtime flag when its initial value came
        // from an apply argument list.
        let need_seed = if reducing {
            match missing_seed {
                Some(flag) => Some(self.snapshot(flag)?),
                None if inputs.len() < 3 => {
                    let flag = self.constant(Word::TRUE)?;
                    Some(self.snapshot(flag)?)
                }
                None => None,
            }
        } else {
            None
        };
        let start = self.out.new_label();
        let advance = self.out.new_label();
        self.out.bind(start)?;
        if reverse {
            self.out
                .branch(opcode("op_jfalse"), &[Register(index)], stop)?;
            self.emit("op_dec", &[Register(index), Unsigned(0)])?;
        } else {
            let more = self.binary(BinaryOp::Lt, index, length, call.0)?;
            self.out
                .branch(opcode("op_jfalse"), &[Register(more)], stop)?;
        }
        if !matches!(method, Find | FindIndex | FindLast | FindLastIndex) {
            let present = self.local()?;
            self.emit(
                "op_in_by_val",
                &[Register(present), Register(array), Register(index)],
            )?;
            self.out
                .branch(opcode("op_jfalse"), &[Register(present)], advance)?;
        }
        let element = self.get_member((array, index))?;
        if let Some(flag) = need_seed {
            let ready = self.out.new_label();
            self.out
                .branch(opcode("op_jfalse"), &[Register(flag)], ready)?;
            self.mov(result, element)?;
            self.mov(flag, zero)?;
            self.out.branch(opcode("op_jmp"), &[], advance)?;
            self.out.bind(ready)?;
        }
        let args = [result, element, index, array];
        let args = if reducing { &args[..] } else { &args[1..] };
        let receiver = if reducing {
            None
        } else {
            inputs.get(2).copied()
        };
        let value =
            self.emit_call_with_receiver(Callee::Register(callback), args, call, false, receiver)?;
        match method {
            ForEach => {}
            Map => self.set_member((result, index), value, true)?,
            FlatMap => {
                self.emit_call(
                    Callee::Host(Host::FlatMapAppend),
                    &[result, value],
                    call,
                    false,
                )?;
            }
            Filter => {
                self.out
                    .branch(opcode("op_jfalse"), &[Register(value)], advance)?;
                let dst = output_index.unwrap();
                self.set_member((result, dst), element, true)?;
                self.emit("op_inc", &[Register(dst), Unsigned(0)])?;
            }
            Reduce | ReduceRight => self.mov(result, value)?,
            _ => {
                let skip = if method == Every {
                    "op_jtrue"
                } else {
                    "op_jfalse"
                };
                self.out.branch(opcode(skip), &[Register(value)], advance)?;
                let found = match method {
                    Every | Any => self.constant(Word::from_bool(method == Any))?,
                    FindIndex | FindLastIndex => index,
                    _ => element,
                };
                self.mov(result, found)?;
                self.out.branch(opcode("op_jmp"), &[], stop)?;
            }
        }
        self.out.bind(advance)?;
        if !reverse {
            self.emit("op_inc", &[Register(index), Unsigned(0)])?;
        }
        self.out.branch(opcode("op_jmp"), &[], start)?;
        self.out.bind(stop)?;
        if let Some(flag) = need_seed {
            let ready = self.out.new_label();
            self.out
                .branch(opcode("op_jfalse"), &[Register(flag)], ready)?;
            self.throw_error(
                "TypeError",
                &format!("{} of empty array with no initial value", method.name()),
            )?;
            self.out.bind(ready)?;
        }
        Ok(())
    }

    /// `forEach`, `map`, `filter`, a predicate search or a fold of a typed array: the length is
    /// read once, each index below it is visited, and an element that has gone reads as
    /// `undefined`. The searches stop at the first callback that decides the answer. A fold
    /// without an initial value starts from the first (or last) element and is an error on an
    /// empty array before any callback runs.
    pub(super) fn typed_iteration(
        &mut self,
        method: Iteration,
        inputs: &[i32],
        call: (usize, usize),
        result: i32,
        stop: Label,
        intrinsic: bool,
    ) -> Result<()> {
        let receiver = inputs[0];
        let undefined = self.constant(Word::UNDEFINED)?;
        let zero = self.constant(Word::from_i32(0))?;
        let callback = inputs.get(1).copied().unwrap_or(undefined);
        let step = |step| Callee::Host(Host::TypedIteration(step));
        let length = self.emit_call(step(TypedStep::Length), &[receiver], call, false)?;
        // `map` writes its mapped values into the result, and `filter` captures the kept
        // elements into a scratch array that `Finish` trims.
        let output = match method {
            Iteration::Map if intrinsic => Some(self.typed_species_create(receiver, length)?),
            Iteration::Map | Iteration::Filter => {
                Some(self.emit_call(step(TypedStep::NewLike), &[receiver, length], call, false)?)
            }
            _ => None,
        };
        let reverse = matches!(
            method,
            Iteration::FindLast | Iteration::FindLastIndex | Iteration::ReduceRight
        );
        let reducing = matches!(method, Iteration::Reduce | Iteration::ReduceRight);
        match (method, output) {
            (Iteration::Map, Some(output)) => self.mov(result, output)?,
            // What a search answers when no callback decides it.
            (Iteration::Every, _) => {
                let all = self.constant(Word::TRUE)?;
                self.mov(result, all)?;
            }
            (Iteration::Any, _) => {
                let none = self.constant(Word::FALSE)?;
                self.mov(result, none)?;
            }
            (Iteration::FindIndex | Iteration::FindLastIndex, _) => {
                let missing = self.constant(Word::from_i32(-1))?;
                self.mov(result, missing)?;
            }
            // An initial value that was passed, even `undefined`, is the first accumulator.
            (Iteration::Reduce | Iteration::ReduceRight, _) => {
                self.mov(result, inputs.get(2).copied().unwrap_or(undefined))?
            }
            _ => self.mov(result, undefined)?,
        }
        let kept = match method {
            Iteration::Filter => Some(self.snapshot(zero)?),
            _ => None,
        };
        let index = self.snapshot(if reverse { length } else { zero })?;
        if reducing && inputs.len() < 3 {
            let seedable = self.out.new_label();
            self.out
                .branch(opcode("op_jtrue"), &[Register(length)], seedable)?;
            self.throw_error(
                "TypeError",
                &format!(
                    "TypedArray.prototype.{} of empty array with no initial value",
                    method.name()
                ),
            )?;
            self.out.bind(seedable)?;
            // The seed is read like any element, and the loop continues after it.
            if reverse {
                self.emit("op_dec", &[Register(index), Unsigned(0)])?;
            }
            let seed = self.get_member((receiver, index))?;
            self.mov(result, seed)?;
            if !reverse {
                self.emit("op_inc", &[Register(index), Unsigned(0)])?;
            }
        }
        let start = self.out.new_label();
        let advance = self.out.new_label();
        let finish = self.out.new_label();
        self.out.bind(start)?;
        if reverse {
            self.out
                .branch(opcode("op_jfalse"), &[Register(index)], finish)?;
            self.emit("op_dec", &[Register(index), Unsigned(0)])?;
        } else {
            let more = self.binary(BinaryOp::Lt, index, length, call.0)?;
            self.out
                .branch(opcode("op_jfalse"), &[Register(more)], finish)?;
        }
        let element = match (output, kept) {
            (Some(scratch), Some(kept)) => self.emit_call(
                step(TypedStep::Capture),
                &[receiver, index, scratch, kept],
                call,
                false,
            )?,
            _ => self.get_member((receiver, index))?,
        };
        // A fold passes the accumulator first and calls with an undefined `this`.
        let fold = [result, element, index, receiver];
        let (args, this_arg) = if reducing {
            (&fold[..], None)
        } else {
            (&fold[1..], inputs.get(2).copied())
        };
        let value =
            self.emit_call_with_receiver(Callee::Register(callback), args, call, false, this_arg)?;
        match (method, kept) {
            (Iteration::Reduce | Iteration::ReduceRight, _) => self.mov(result, value)?,
            // An ordinary `Set`, which converts the value to the element type, not the
            // `CreateDataProperty` of the array path.
            (Iteration::Map, _) => {
                let value = if intrinsic {
                    self.primitive(value, call, conversion::Hint::Element)?
                } else {
                    value
                };
                self.set_member((result, index), value, false)?;
            }
            (_, Some(kept)) => {
                self.out
                    .branch(opcode("op_jfalse"), &[Register(value)], advance)?;
                self.emit("op_inc", &[Register(kept), Unsigned(0)])?;
            }
            (Iteration::ForEach, _) => {}
            _ => {
                // A search ends at the first callback that decides it: `every` at a
                // falsy result, the others at a truthy one.
                let skip = if method == Iteration::Every {
                    "op_jtrue"
                } else {
                    "op_jfalse"
                };
                self.out.branch(opcode(skip), &[Register(value)], advance)?;
                let found = match method {
                    Iteration::Every | Iteration::Any => {
                        self.constant(Word::from_bool(method == Iteration::Any))?
                    }
                    Iteration::FindIndex | Iteration::FindLastIndex => index,
                    _ => element,
                };
                self.mov(result, found)?;
                self.out.branch(opcode("op_jmp"), &[], finish)?;
            }
        }
        self.out.bind(advance)?;
        if !reverse {
            self.emit("op_inc", &[Register(index), Unsigned(0)])?;
        }
        self.out.branch(opcode("op_jmp"), &[], start)?;
        self.out.bind(finish)?;
        if let (Some(scratch), Some(kept)) = (output, kept) {
            let trimmed = if intrinsic {
                let output = self.typed_species_create(receiver, kept)?;
                self.typed_step(interpreter::TypedOp::Copy, &[scratch, output, zero, kept])?
            } else {
                self.emit_call(step(TypedStep::Finish), &[scratch, kept], call, false)?
            };
            self.mov(result, trimmed)?;
        }
        self.out.branch(opcode("op_jmp"), &[], stop)?;
        Ok(())
    }

    /// `sort` and `toSorted`. An array, or a typed array with a comparator that is a function,
    /// is sorted by a loop that asks the sort what it wants next and does it: it calls the
    /// comparator with two elements (and an undefined `this`) and hands the result back, with
    /// an object result converted to a number first; or, without a comparator, it converts an
    /// element that is an object to a string, as `join` does, and hands the string back. The
    /// sorted elements are committed and the result returned after. Any other receiver or
    /// comparator takes the method itself, which is what `SortBegin` signals with `undefined`.
    pub(super) fn typed_sort(
        &mut self,
        method: ArrayMethod,
        inputs: &[i32],
        call: (usize, usize),
        mode: interpreter::SortMode,
    ) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let receiver = inputs[0];
        let comparator = inputs.get(1).copied().unwrap_or(undefined);
        let step = |step| Callee::Host(Host::TypedIteration(step));
        let result = self.local()?;
        let copies = self.constant(Word::from_bool(matches!(method, ArrayMethod::ToSorted)))?;
        let resolved = self.constant(mode.word())?;
        // The comparator and conversion hooks run in this caller's bytecode.
        // Preserve the intervening native frame for exception stack walks.
        let start = self.out.position();
        let sort = self.emit_call(
            step(TypedStep::SortBegin),
            &[receiver, comparator, copies, resolved],
            call,
            false,
        )?;
        let method_itself = self.out.new_label();
        let done = self.out.new_label();
        let not_typed = self.binary(BinaryOp::StrictEq, sort, undefined, call.0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(not_typed)], method_itself)?;
        // An object whose elements run script when they are read or written is the answer
        // `true`: bytecode reads them, the sort is made of what it read, and bytecode
        // writes the result.
        let truth = self.constant(Word::TRUE)?;
        let generic = self.binary(BinaryOp::StrictEq, sort, truth, call.0)?;
        let ready = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(generic)], ready)?;
        let writes = matches!(method, ArrayMethod::Sort);
        if writes {
            let job = self.emit_call_with_receiver(
                Callee::Array(interpreter::ArrayBuiltin::SortRead),
                &[comparator],
                call,
                false,
                Some(receiver),
            )?;
            self.mov(sort, job)?;
            let empty = self.binary(BinaryOp::StrictEq, sort, undefined, call.0)?;
            let returned = self.out.new_label();
            self.out
                .branch(opcode("op_jfalse"), &[Register(empty)], returned)?;
            // Fewer than two elements: nothing was read and nothing is written.
            self.mov(result, receiver)?;
            self.out.branch(opcode("op_jmp"), &[], done)?;
            self.out.bind(returned)?;
        } else {
            let clone = self.emit_call_with_receiver(
                Callee::Array(interpreter::ArrayBuiltin::SortClone),
                &[],
                call,
                false,
                Some(receiver),
            )?;
            let off = self.constant(Word::FALSE)?;
            let copy = self.constant(interpreter::SortMode::Copy.word())?;
            let job = self.emit_call(
                step(TypedStep::SortBegin),
                &[clone, comparator, off, copy],
                call,
                false,
            )?;
            self.mov(sort, job)?;
            let empty = self.binary(BinaryOp::StrictEq, sort, undefined, call.0)?;
            let returned = self.out.new_label();
            self.out
                .branch(opcode("op_jfalse"), &[Register(empty)], returned)?;
            // The copy holds fewer than two elements.
            self.mov(result, clone)?;
            self.out.branch(opcode("op_jmp"), &[], done)?;
            self.out.bind(returned)?;
        }
        self.out.bind(ready)?;
        let by_keys = self.binary(BinaryOp::StrictEq, comparator, undefined, call.0)?;
        let zero = self.constant(Word::from_i32(0))?;
        let one = self.constant(Word::from_i32(1))?;
        let previous = self.snapshot(undefined)?;
        let again = self.out.new_label();
        let compare = self.out.new_label();
        let finish = self.out.new_label();
        self.out.bind(again)?;
        let more = self.emit_call(step(TypedStep::SortNext), &[sort, previous], call, false)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(more)], finish)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(by_keys)], compare)?;
        let element = self.emit_call(step(TypedStep::SortOperand), &[sort, zero], call, false)?;
        let text = self.string_value(element, call)?;
        self.mov(previous, text)?;
        self.out.branch(opcode("op_jmp"), &[], again)?;
        self.out.bind(compare)?;
        let first = self.emit_call(step(TypedStep::SortOperand), &[sort, zero], call, false)?;
        let second = self.emit_call(step(TypedStep::SortOperand), &[sort, one], call, false)?;
        let answer = self.emit_call_with_receiver(
            Callee::Register(comparator),
            &[first, second],
            call,
            false,
            None,
        )?;
        // `coerceComparatorResultToBoolean` converts what is not an integer or a boolean with
        // `toNumber`, which runs the hooks of an object. The number is what the sort is
        // given, so that a `new Boolean(false)` is a zero and not the boolean it holds.
        self.mov(previous, answer)?;
        let object = self.conversion_test("op_is_object", answer)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(object)], again)?;
        let primitive = self.primitive(answer, call, conversion::Hint::Number)?;
        self.emit(
            "op_to_number",
            &[Register(previous), Register(primitive), Unsigned(0)],
        )?;
        self.out.branch(opcode("op_jmp"), &[], again)?;
        self.out.bind(finish)?;
        let sorted = self.emit_call(step(TypedStep::SortFinish), &[sort], call, false)?;
        self.mov(result, sorted)?;
        if writes {
            // The first answer of a sort that bytecode read asks it to write.
            let written = self.binary(BinaryOp::StrictEq, sorted, truth, call.0)?;
            self.out
                .branch(opcode("op_jfalse"), &[Register(written)], done)?;
            self.emit_call_with_receiver(
                Callee::Array(interpreter::ArrayBuiltin::SortWrite),
                &[sort],
                call,
                false,
                Some(receiver),
            )?;
            let ended = self.emit_call(step(TypedStep::SortFinish), &[sort], call, false)?;
            self.mov(result, ended)?;
        }
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(method_itself)?;
        let called = if mode == interpreter::SortMode::Typed {
            let op = if matches!(method, ArrayMethod::Sort) {
                interpreter::TypedMethod::Sort
            } else {
                interpreter::TypedMethod::ToSorted
            };
            self.typed_step(interpreter::TypedOp::Method(op), inputs)?
        } else {
            self.emit_call(Callee::Host(Host::ArrayMethod(method)), inputs, call, false)?
        };
        self.mov(result, called)?;
        self.out.bind(done)?;
        let name = if matches!(method, ArrayMethod::Sort) {
            "sort"
        } else {
            "toSorted"
        };
        self.native_frames.push((start..self.out.position(), name));
        Ok(result)
    }

    /// A live `Map.prototype.forEach` or `Set.prototype.forEach` loop over a
    /// collection iterator. Map entries arrive as `[key, value]` arrays.
    pub(super) fn collection_for_each(
        &mut self,
        kind: crate::objects::CollectionKind,
        inputs: &[i32],
        call: (usize, usize),
        stop: Label,
    ) -> Result<()> {
        let receiver = inputs[0];
        let undefined = self.constant(Word::UNDEFINED)?;
        let callback = inputs.get(1).copied().unwrap_or(undefined);
        let this_arg = inputs.get(2).copied().unwrap_or(undefined);
        self.emit_call(
            Callee::Host(Host::CollectionForEachCheck(kind)),
            &[receiver, callback],
            call,
            false,
        )?;
        let map = kind == crate::objects::CollectionKind::Map;
        // forEach walks the collection directly, never a script iterator.
        use interpreter::IteratorMethod;
        let method = if map {
            IteratorMethod::Entries
        } else {
            IteratorMethod::Values
        };
        let state = self.emit_call(
            Callee::Host(Host::CollectionIterator(method)),
            &[receiver],
            call,
            false,
        )?;
        let zero = self.constant(Word::from_i32(0))?;
        let cursor = self.snapshot(zero)?;
        let item = self.local()?;
        let done = self.local()?;
        let step = self.out.new_label();
        self.out.bind(step)?;
        self.advance_cursor(done, item, receiver, cursor, state)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(done)], stop)?;
        let args = if map {
            let one = self.constant(Word::from_i32(1))?;
            let key = self.get_member((item, zero))?;
            let value = self.get_member((item, one))?;
            [value, key, receiver]
        } else {
            [item, item, receiver]
        };
        self.emit_call_with_receiver(
            Callee::Register(callback),
            &args,
            call,
            false,
            Some(this_arg),
        )?;
        self.out.branch(opcode("op_jmp"), &[], step)?;
        Ok(())
    }
}
