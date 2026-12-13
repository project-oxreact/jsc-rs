// SPDX-License-Identifier: BSD-3-Clause
//! Typed array construction shares the VM frame, budget and unwinder
//! used for the other first-class intrinsic constructors.

use super::*;
use conversion::Hint;
use interpreter::{Creator, TypedOp};

impl Compiler<'_> {
    pub(super) fn typed_step(&mut self, op: TypedOp, inputs: &[i32]) -> Result<i32> {
        self.emit_call(Callee::Host(Host::Typed(op)), inputs, (0, 0), false)
    }

    pub(super) fn typed_prototype(&mut self, name: &'static str, argc: u8) -> Result<(i32, usize)> {
        let first = FIRST_ARGUMENT as i32;
        let receiver = first - 1;
        if let Some(method) = array_iteration::Iteration::named(name) {
            self.typed_step(TypedOp::Length { validate: true }, &[receiver])?;
            self.emit_call(
                Callee::Host(Host::ArrayIteration(method)),
                &[receiver, first],
                (0, 0),
                false,
            )?;
            let result = self.local()?;
            let done = self.out.new_label();
            let inputs = [receiver, first, first + 1];
            self.typed_iteration(
                method,
                &inputs[..=usize::from(argc.min(2))],
                (0, 0),
                result,
                done,
                true,
            )?;
            self.out.bind(done)?;
            return Ok((result, 2));
        }
        match name {
            "slice" | "subarray" => self.typed_range(name == "subarray", receiver, first),
            "keys" | "entries" => {
                let method = if name == "keys" {
                    interpreter::IteratorMethod::Keys
                } else {
                    interpreter::IteratorMethod::Entries
                };
                Ok((self.typed_step(TypedOp::Iterator(method), &[receiver])?, 0))
            }
            "join" => {
                let length = self.typed_step(TypedOp::JoinLength, &[receiver])?;
                Ok((self.join_elements(receiver, length, first, (0, 0))?, 1))
            }
            "toString" => Ok((self.array_to_string(receiver)?, 0)),
            "toLocaleString" => {
                // The view is validated first, so a detached one throws before
                // any element is read; the elements then convert in order.
                self.typed_step(TypedOp::Length { validate: true }, &[receiver])?;
                Ok((
                    self.array_to_locale_string(&[receiver, first, first + 1], (0, 0))?,
                    2,
                ))
            }
            "sort" | "toSorted" => {
                self.typed_step(TypedOp::Length { validate: false }, &[receiver])?;
                let method = if name == "sort" {
                    builtins::ArrayMethod::Sort
                } else {
                    builtins::ArrayMethod::ToSorted
                };
                Ok((
                    self.typed_sort(
                        method,
                        &[receiver, first],
                        (0, 0),
                        interpreter::SortMode::Typed,
                    )?,
                    1,
                ))
            }
            _ => Err(Error::Unsupported {
                offset: 0,
                feature: "typed array prototype method",
            }),
        }
    }

    fn typed_range(&mut self, subarray: bool, receiver: i32, first: i32) -> Result<(i32, usize)> {
        use array_slice::Step;
        let length = self.typed_step(
            TypedOp::Length {
                validate: !subarray,
            },
            &[receiver],
        )?;
        let start = self.primitive(first, (0, 0), Hint::Number)?;
        let start = self.slice_step(Step::Start, &[start, length], (0, 0))?;
        let end = self.primitive(first + 1, (0, 0), Hint::Number)?;
        let end = self.slice_step(Step::End, &[end, length, first + 1], (0, 0))?;
        let count = self.slice_step(Step::Count, &[start, end], (0, 0))?;
        let result = if subarray {
            let buffer = self.typed_step(TypedOp::Buffer, &[receiver])?;
            let offset = self.typed_step(TypedOp::ByteOffset, &[receiver, start])?;
            let auto = self.typed_step(TypedOp::AutoLength, &[receiver, first + 1])?;
            let ctor = self.typed_species(receiver)?;
            // JSC builds the intrinsic view directly, using the original
            // bounds even when a getter has since resized the buffer.
            let result = self.typed_step(
                TypedOp::Subarray,
                &[receiver, ctor, buffer, offset, count, auto],
            )?;
            let fixed = self.out.new_label();
            let done = self.out.new_label();
            self.out
                .branch(opcode("op_jnundefined_or_null"), &[Register(result)], done)?;
            self.out
                .branch(opcode("op_jfalse"), &[Register(auto)], fixed)?;
            let tracking = self.emit_call_with_receiver(
                Callee::Register(ctor),
                &[buffer, offset],
                (0, 0),
                true,
                Some(ctor),
            )?;
            self.mov(result, tracking)?;
            self.out.branch(opcode("op_jmp"), &[], done)?;
            self.out.bind(fixed)?;
            let sized = self.emit_call_with_receiver(
                Callee::Register(ctor),
                &[buffer, offset, count],
                (0, 0),
                true,
                Some(ctor),
            )?;
            self.mov(result, sized)?;
            self.out.bind(done)?;
            let zero = self.constant(Word::from_i32(0))?;
            self.typed_step(
                TypedOp::CheckResult(Creator::Species),
                &[result, zero, receiver],
            )?
        } else {
            let output = self.typed_species_create(receiver, count)?;
            self.typed_step(TypedOp::Copy, &[receiver, output, start, count])?
        };
        Ok((result, 2))
    }

    // Get both properties in the VM, retaining the receiver and the
    // intrinsic fallback even if either getter changes the global.
    fn typed_species(&mut self, source: i32) -> Result<i32> {
        let default = self.typed_step(TypedOp::DefaultConstructor, &[source])?;
        let ctor = self.iterator_member(source, "constructor")?;
        let done = self.out.new_label();
        let lookup = self.out.new_label();
        let undefined = self.constant(Word::UNDEFINED)?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(ctor), Register(undefined)],
            done,
        )?;
        let object = self.conversion_test("op_is_object", ctor)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(object)], lookup)?;
        self.throw_error("TypeError", "constructor Property should not be null")?;
        self.out.bind(lookup)?;
        let key = self.emit_call(
            Callee::Host(Host::WellKnownSymbol(interpreter::WellKnown::Species)),
            &[],
            (0, 0),
            false,
        )?;
        let species = self.get_member((ctor, key))?;
        self.out
            .branch(opcode("op_jundefined_or_null"), &[Register(species)], done)?;
        self.typed_step(TypedOp::CheckStatic, &[species])?;
        self.mov(default, species)?;
        self.out.bind(done)?;
        Ok(default)
    }

    pub(super) fn typed_species_create(&mut self, source: i32, count: i32) -> Result<i32> {
        let ctor = self.typed_species(source)?;
        let output = self.emit_call_with_receiver(
            Callee::Register(ctor),
            &[count],
            (0, 0),
            true,
            Some(ctor),
        )?;
        self.typed_step(
            TypedOp::CheckResult(Creator::Species),
            &[output, count, source],
        )
    }

    /// `new DataView(buffer, byteOffset, byteLength)` from a frame, in the
    /// engine's order: the arguments are counted and the buffer checked, the
    /// offset converted and checked, the length converted and checked against
    /// what the offset was, and only then is `new.target.prototype` read. The
    /// buffer is checked again for what that read left of it.
    pub(super) fn data_view_construct(&mut self, count: u8) -> Result<i32> {
        use interpreter::DataViewStep;
        let first = FIRST_ARGUMENT as i32;
        let target = first - 1;
        let undefined = self.constant(Word::UNDEFINED)?;
        self.typed_step(TypedOp::DataView(DataViewStep::Buffer(count)), &[first])?;
        let offset = if count > 1 {
            self.primitive(first + 1, (0, 0), Hint::Number)?
        } else {
            undefined
        };
        let capacity =
            self.typed_step(TypedOp::DataView(DataViewStep::Offset), &[first, offset])?;
        let length = if count > 2 {
            let length = self.primitive(first + 2, (0, 0), Hint::Number)?;
            self.typed_step(
                TypedOp::DataView(DataViewStep::Length),
                &[offset, length, capacity],
            )?
        } else {
            undefined
        };
        let prototype = self.iterator_member(target, "prototype")?;
        self.typed_step(
            TypedOp::DataView(DataViewStep::Construct),
            &[target, prototype, first, offset, length],
        )
    }

    pub(super) fn typed_construct(&mut self) -> Result<i32> {
        let first = FIRST_ARGUMENT as i32;
        let target = first - 1;
        let callee = interpreter::CALLEE as i32;
        // A primitive length is checked before GetPrototypeFromConstructor.
        // For objects the prototype precedes even the iterator lookup.
        self.typed_step(TypedOp::CheckLength, &[first])?;
        let prototype = self.iterator_member(target, "prototype")?;
        let buffer = self.typed_step(TypedOp::IsBuffer, &[first])?;
        let other = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(buffer)], other)?;
        let offset = self.primitive(first + 1, (0, 0), Hint::Number)?;
        let offset = self.typed_step(TypedOp::Offset, &[callee, offset])?;
        let length = self.primitive(first + 2, (0, 0), Hint::Number)?;
        let result = self.typed_step(
            TypedOp::Construct,
            &[callee, target, prototype, first, offset, length],
        )?;
        self.emit("op_ret", &[Register(result)])?;

        self.out.bind(other)?;
        let list = self.typed_step(TypedOp::NeedsList, &[first])?;
        let collect = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(list)], collect)?;
        let result = self.typed_step(TypedOp::Construct, &[callee, target, prototype, first])?;
        self.emit("op_ret", &[Register(result)])?;

        self.out.bind(collect)?;
        let (source, length, _) = self.typed_items(first)?;
        let output = self.typed_step(TypedOp::Construct, &[callee, target, prototype, length])?;
        self.typed_initialize(output, source, length, None, None)?;
        Ok(output)
    }

    // Iterator values must all be rooted before the first conversion.
    // The array-like path instead retains the original object and reads
    // each element immediately before converting it.
    fn typed_items(&mut self, items: i32) -> Result<(i32, i32, i32)> {
        let source = self.local()?;
        let zero = self.constant(Word::from_i32(0))?;
        let length = self.snapshot(zero)?;
        let mode = self.local()?;
        let no_mode = self.constant(Word::FALSE)?;
        self.mov(mode, no_mode)?;
        let indexed = self.out.new_label();
        let step = self.out.new_label();
        let done = self.out.new_label();
        let iterator =
            self.open_sync_iterator(items, true, enumeration::Consumer::Typed { indexed })?;
        self.emit(
            "op_new_array_with_size",
            &[Register(source), Register(zero)],
        )?;
        self.out.bind(step)?;
        self.iterator_next(&iterator)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(iterator.done)], done)?;
        // Only failure while consuming an already obtained value closes
        // this iterator. Steps and value access can themselves throw.
        let guard = self.protect_iterator(None)?;
        self.emit_call(
            Callee::Host(Host::ArrayFromLimit),
            &[iterator.state, iterator.cursor_mode, length],
            (0, 0),
            false,
        )?;
        self.set_member((source, length), iterator.item, true)?;
        self.emit("op_inc", &[Register(length), Unsigned(0)])?;
        self.finish_iterator(guard, &iterator, step)?;
        self.out.bind(indexed)?;
        let indexed_mode = self.constant(Word::TRUE)?;
        self.mov(mode, indexed_mode)?;
        let count = self.array_like_length(items, (0, 0))?;
        self.mov(length, count)?;
        self.mov(source, items)?;
        self.out.bind(done)?;
        Ok((source, length, mode))
    }

    pub(super) fn typed_static(&mut self, from: bool) -> Result<(i32, usize)> {
        let first = FIRST_ARGUMENT as i32;
        let ctor = first - 1;
        if from {
            self.typed_step(TypedOp::CheckStatic, &[ctor, first + 1])?;
            let fast = self.typed_step(TypedOp::FromFast, &[ctor, first, first + 1])?;
            let slow = self.out.new_label();
            let done = self.out.new_label();
            let result = self.local()?;
            self.out
                .branch(opcode("op_jundefined_or_null"), &[Register(fast)], slow)?;
            self.mov(result, fast)?;
            self.out.branch(opcode("op_jmp"), &[], done)?;
            self.out.bind(slow)?;
            let (source, length, mode) = self.typed_items(first)?;
            let output = self.emit_call_with_receiver(
                Callee::Register(ctor),
                &[length],
                (0, 0),
                true,
                Some(ctor),
            )?;
            self.typed_step(TypedOp::CheckResult(Creator::From), &[output, length])?;
            self.typed_initialize(
                output,
                source,
                length,
                Some((first + 1, first + 2)),
                Some(mode),
            )?;
            self.mov(result, output)?;
            self.out.bind(done)?;
            return Ok((result, 3));
        }
        self.typed_step(TypedOp::CheckStatic, &[ctor])?;
        let source = self.local()?;
        self.emit("op_create_rest", &[Register(source), Unsigned(0)])?;
        let length = self.iterator_member(source, "length")?;
        let output = self.emit_call_with_receiver(
            Callee::Register(ctor),
            &[length],
            (0, 0),
            true,
            Some(ctor),
        )?;
        self.typed_step(TypedOp::CheckResult(Creator::Of), &[output, length])?;
        self.typed_initialize(output, source, length, None, None)?;
        Ok((output, 0))
    }

    fn typed_initialize(
        &mut self,
        output: i32,
        source: i32,
        length: i32,
        mapper: Option<(i32, i32)>,
        array_like: Option<i32>,
    ) -> Result<()> {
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
        // The array-like branch of the pinned builtin stops before reading a
        // view that is detached, out of bounds or already shorter than k.
        if let Some(mode) = array_like {
            let read = self.out.new_label();
            self.out
                .branch(opcode("op_jfalse"), &[Register(mode)], read)?;
            let stopped = self.typed_step(TypedOp::StoppedAtBounds, &[source, index])?;
            self.out
                .branch(opcode("op_jtrue"), &[Register(stopped)], done)?;
            self.out.bind(read)?;
        }
        let value = self.get_member((source, index))?;
        if let Some((map, receiver)) = mapper {
            let store = self.out.new_label();
            let missing = self.emit_call(Callee::Host(Host::IsUndefined), &[map], (0, 0), false)?;
            self.out
                .branch(opcode("op_jtrue"), &[Register(missing)], store)?;
            let mapped = self.emit_call_with_receiver(
                Callee::Register(map),
                &[value, index],
                (0, 0),
                false,
                Some(receiver),
            )?;
            self.mov(value, mapped)?;
            // With a mapper the pinned builtin also stops before writing when
            // the result view has since shrunk or detached.
            if let Some(mode) = array_like {
                let write = self.out.new_label();
                self.out
                    .branch(opcode("op_jfalse"), &[Register(mode)], write)?;
                let stopped = self.typed_step(TypedOp::StoppedAtBounds, &[output, index])?;
                self.out
                    .branch(opcode("op_jtrue"), &[Register(stopped)], done)?;
                self.out.bind(write)?;
            }
            self.out.bind(store)?;
        }
        let converted = self.primitive(value, (0, 0), Hint::Element)?;
        self.set_member((output, index), converted, false)?;
        self.emit("op_inc", &[Register(index), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], step)?;
        self.out.bind(done)?;
        Ok(())
    }
}
