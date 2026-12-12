// SPDX-License-Identifier: BSD-3-Clause
//! Lower calls to array iteration methods into ordinary bytecode. Script
//! callbacks then use the enclosing VM's call stack, exception handlers and
//! instruction budget. The source length is fixed but each element is looked
//! up immediately before its call.
use super::*;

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
        let zero = self.constant(Word::from_i32(0))?;
        let mut output_index = None;
        let result = self.local()?;
        let stop = self.out.new_label();
        if method == ForEach {
            self.mov(result, undefined)?;
            // The prepare call returns a Number length for arrays and the
            // sentinels undefined (Set) or null (Map) for collections. The
            // array loop below stays the indexed fast path.
            let array_path = self.out.new_label();
            let set_path = self.out.new_label();
            let map_path = self.out.new_label();
            let null = self.constant(Word::NULL)?;
            let is_set = self.binary(BinaryOp::StrictEq, length, undefined, call.0)?;
            self.out
                .branch(opcode("op_jtrue"), &[Register(is_set)], set_path)?;
            let is_map = self.binary(BinaryOp::StrictEq, length, null, call.0)?;
            self.out
                .branch(opcode("op_jtrue"), &[Register(is_map)], map_path)?;
            self.out.branch(opcode("op_jmp"), &[], array_path)?;
            self.out.bind(set_path)?;
            self.collection_for_each(false, inputs, call, stop)?;
            self.out.branch(opcode("op_jmp"), &[], stop)?;
            self.out.bind(map_path)?;
            self.collection_for_each(true, inputs, call, stop)?;
            self.out.branch(opcode("op_jmp"), &[], stop)?;
            self.out.bind(array_path)?;
        }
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
                self.emit(
                    "op_new_array_with_size",
                    &[Register(result), Register(size)],
                )?;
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
        let need_seed = if reducing && inputs.len() < 3 {
            let flag = self.constant(Word::TRUE)?;
            Some(self.snapshot(flag)?)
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
        Ok(result)
    }

    /// A live `Map.prototype.forEach` or `Set.prototype.forEach` loop over a
    /// collection iterator. Map entries arrive as `[key, value]` arrays.
    fn collection_for_each(
        &mut self,
        map: bool,
        inputs: &[i32],
        call: (usize, usize),
        stop: Label,
    ) -> Result<()> {
        let receiver = inputs[0];
        let undefined = self.constant(Word::UNDEFINED)?;
        let callback = inputs.get(1).copied().unwrap_or(undefined);
        let this_arg = inputs.get(2).copied().unwrap_or(undefined);
        let iterator = self.open_iterator(receiver, true)?;
        let step = self.out.new_label();
        self.out.bind(step)?;
        self.iterator_next(&iterator)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(iterator.done)], stop)?;
        let args = if map {
            let zero = self.constant(Word::from_i32(0))?;
            let one = self.constant(Word::from_i32(1))?;
            let key = self.get_member((iterator.item, zero))?;
            let value = self.get_member((iterator.item, one))?;
            [value, key, receiver]
        } else {
            [iterator.item, iterator.item, receiver]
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
