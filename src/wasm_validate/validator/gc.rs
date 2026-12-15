// SPDX-License-Identifier: BSD-3-Clause
//! Typing of `ref.eq` and the `0xfb` instructions. The order of the checks and
//! the wording of the failures follow `FunctionParser::parseExtGCSubBody` in
//! `WasmFunctionParser.h` of WebKit revision
//! 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b. Unreachable code has its
//! immediates decoded, as in `parseUnreachableExpression`, and only struct
//! indices and casts are checked.

use crate::wasm_module::types::{self, Field, GcHeap, Heap};

use super::{Res, Ty, Validator};

/// `maxArrayNewFixedArgs`.
const MAX_FIXED: u32 = 10_000;

fn abstract_ref(nullable: bool, heap: GcHeap) -> Ty {
    Ty::Gc(nullable, heap)
}

impl<'m> Validator<'_, 'm, '_> {
    /// `ref.eq`.
    pub(super) fn ref_eq(&mut self) -> Res<()> {
        let eq = abstract_ref(true, GcHeap::Eq);
        let operands = [self.peek(1, "ref.eq")?, self.peek(2, "ref.eq")?];
        for (value, name) in operands.into_iter().zip(["ref0", "ref1"]) {
            if !value.is_subtype_of(eq, &self.module.type_defs) {
                return Err(self.invalid(format!(
                    "ref.eq {name} to type {} expected Eqref",
                    value.kind()
                )));
            }
        }
        self.stack.truncate(self.stack.len() - 2);
        self.push(Ty::I32);
        Ok(())
    }

    fn fits(&self, value: Ty, expected: Ty) -> bool {
        value.is_subtype_of(expected, &self.module.type_defs)
    }

    fn type_index(&mut self, op: &str) -> Res<(u32, usize)> {
        let index = self.var_u32(&format!("can't get type index for {op}"))?;
        match self.module.canonical_types.get(index as usize) {
            Some(&canonical) => Ok((canonical, index as usize)),
            None => {
                let plural = if op.starts_with("struct") { "" } else { "s" };
                Err(self.invalid(format!("{op} index {index} is out of bound{plural}")))
            }
        }
    }

    fn struct_type(&mut self, op: &str) -> Res<(Ty, usize, &'m [Field])> {
        let (canonical, index) = self.type_index(op)?;
        let module = self.module;
        match module.type_defs[index].fields() {
            Some(fields) => Ok((Ty::Gc(false, GcHeap::StructType(canonical)), index, fields)),
            None => Err(self.invalid(format!("{op}: invalid type index {index}"))),
        }
    }

    fn array_type(&mut self, op: &str) -> Res<(u32, Field)> {
        let (canonical, index) = self.type_index(op)?;
        match self.module.type_defs[index].element() {
            Some(element) => Ok((canonical, element)),
            None => Err(self.invalid(format!(
                "{op} index {index} does not reference an array definition"
            ))),
        }
    }

    /// The field an immediate names, and its index.
    fn field(&mut self, op: &str, fields: &[Field]) -> Res<(u32, Field)> {
        let index = self.var_u32(&format!("can't get type index for {op}"))?;
        fields
            .get(index as usize)
            .copied()
            .map(|field| (index, field))
            .ok_or_else(|| self.malformed(format!("{op} field immediate {index} is out of bounds")))
    }

    fn heap_immediate(&mut self, message: &str) -> Res<Heap> {
        let module = self.module;
        types::read_heap_type(&mut self.reader, |index| module.heap_type(index))
            .ok_or_else(|| self.malformed(message))
    }

    fn pop_typed(&mut self, what: &str, expected: Ty, message: &str) -> Res<()> {
        let value = self.pop(what)?;
        if !self.fits(value, expected) {
            return Err(self.invalid(format!(
                "{message} to type {} expected {}",
                value.describe(),
                expected.describe()
            )));
        }
        Ok(())
    }

    /// Pops `count` operands that build the fields of an aggregate.
    fn pop_arguments(&mut self, op: &str, expected: impl Fn(usize) -> Ty, count: usize) -> Res<()> {
        let available = self.stack.len() - self.begin;
        if count > available && op == "array.new_fixed" {
            return Err(self.invalid(format!(
                "array_new_fixed: found {available} operands on stack; expected {count} operands"
            )));
        }
        if count > available {
            return Err(self.malformed(format!(
                "{op} requires {count} values, but the expression stack currently holds {available} values"
            )));
        }
        let first = self.stack.len() - count;
        for i in (0..count).rev() {
            let value = self.stack[first + i];
            if !self.fits(value, expected(i)) {
                return Err(self.invalid(format!(
                    "argument type mismatch in {op}, got {}, expected {}{}",
                    value.describe(),
                    // The engine words this one differently.
                    if op == "array.new_fixed" {
                        "a subtype of "
                    } else {
                        ""
                    },
                    expected(i).describe()
                )));
            }
        }
        self.stack.truncate(first);
        Ok(())
    }

    /// Decodes one `0xfb` instruction of unreachable code.
    pub(super) fn gc_unreachable(&mut self) -> Res<()> {
        let op = self.var_u32("can't parse extended GC opcode")?;
        let mut immediates = |name: &str, whats: &[&str]| -> Res<()> {
            for what in whats {
                self.var_u32(&format!(
                    "can't get {what} for {name} in unreachable context"
                ))?;
            }
            Ok(())
        };
        const TYPE: &str = "type index immediate";
        const PAIR: [&str; 2] = ["first type index immediate", "second type index immediate"];
        match op {
            0 => {
                self.struct_type("struct.new")?;
            }
            1 => {
                self.struct_type("struct.new_default")?;
            }
            2..=5 => {
                let name =
                    ["struct.get", "struct.get_s", "struct.get_u", "struct.set"][op as usize - 2];
                let (_, _, fields) = self.struct_type(name)?;
                self.field(name, fields)?;
            }
            6 => immediates("array.new", &[TYPE])?,
            7 => immediates("array.new_default", &[TYPE])?,
            8 => {
                immediates("array.new_fixed", &[TYPE])?;
                immediates("array.new_fixed", &["argument count"])?;
            }
            9 => immediates("array.new_data", &[TYPE, "data segment index"])?,
            10 => immediates("array.new_elem", &[TYPE, "elements segment index"])?,
            11 => immediates("array.get", &[TYPE])?,
            12 => immediates("array.get_s", &[TYPE])?,
            13 => immediates("array.get_u", &[TYPE])?,
            14 => immediates("array.set", &[TYPE])?,
            16 => immediates("array.fill", &[TYPE])?,
            17 => immediates("array.copy", &PAIR)?,
            18 => immediates("array.init_data", &PAIR)?,
            19 => immediates("array.init_elem", &PAIR)?,
            15 | 26..=30 => {}
            20..=23 => {
                let name = if op >= 22 { "ref.cast" } else { "ref.test" };
                self.heap_immediate(&format!("can't get heap type for {name}"))?;
            }
            24 | 25 => {
                let name = if op == 24 {
                    "br_on_cast"
                } else {
                    "br_on_cast_fail"
                };
                let flags = self.cast_flags(name)?;
                self.branch_target(self.unreachable_blocks)?;
                let first =
                    self.heap_immediate(&format!("can't get first heap type for {name}"))?;
                let second =
                    self.heap_immediate(&format!("can't get second heap type for {name}"))?;
                let source = Ty::reference(flags & 1 != 0, first);
                if !self.fits(Ty::reference(flags & 2 != 0, second), source) {
                    return Err(self.invalid(format!(
                        "target heaptype was not a subtype of source heaptype for {name}"
                    )));
                }
            }
            _ => return Err(self.malformed(format!("invalid extended GC op {op}"))),
        }
        Ok(())
    }

    fn cast_flags(&mut self, name: &str) -> Res<u8> {
        let flags = self
            .reader
            .parse_uint8()
            .ok_or_else(|| self.invalid(format!("can't get flags byte for {name}")))?;
        if flags & 0xfc != 0 {
            return Err(self.invalid(format!("reserved bits set in flags byte for {name}")));
        }
        Ok(flags)
    }

    /// Decodes and types one reachable `0xfb` instruction.
    pub(super) fn gc(&mut self) -> Res<()> {
        let op = self.var_u32("can't parse extended GC opcode")?;
        match op {
            // struct.new, struct.new_default
            0 | 1 => {
                let name = if op == 0 {
                    "struct.new"
                } else {
                    "struct.new_default"
                };
                let (result, index, fields) = self.struct_type(name)?;
                if op == 0 {
                    self.pop_arguments(name, |i| fields[i].storage.unpacked(), fields.len())?;
                } else if let Some(i) = fields.iter().position(|f| !f.storage.is_defaultable()) {
                    return Err(self.malformed(format!(
                        "struct.new_default {index} requires all fields to be defaultable, but field {i} has type {}",
                        fields[i].storage.unpacked().kind()
                    )));
                }
                self.push(result);
            }
            // struct.get, struct.get_s, struct.get_u, struct.set
            2..=5 => {
                let name =
                    ["struct.get", "struct.get_s", "struct.get_u", "struct.set"][op as usize - 2];
                // The value of a set is popped before the immediates.
                let value = if op == 5 {
                    Some(self.pop("struct.set value")?)
                } else {
                    None
                };
                let (reference, _, fields) = self.struct_type(name)?;
                let (number, field) = self.field(name, fields)?;
                let object = self.pop("struct reference")?;
                let expected =
                    Ty::reference(true, reference.heap().map_or(Heap::Func, |(_, heap)| heap));
                if !self.fits(object, expected) {
                    return Err(self.invalid(format!(
                        "{name} structref to type {} expected {}",
                        object.describe(),
                        expected.describe()
                    )));
                }
                if let Some(value) = value {
                    if !field.mutable {
                        return Err(self.malformed(format!(
                            "the field {number} can't be set because it is immutable"
                        )));
                    }
                    if !self.fits(value, field.storage.unpacked()) {
                        return Err(self.malformed("type mismatch in struct.set"));
                    }
                    return Ok(());
                }
                if op != 2 && !field.storage.is_packed() {
                    return Err(self.malformed(format!(
                        "{name} applied to wrong type of struct -- expected: i8 or i16, found {}",
                        field.storage.unpacked().kind()
                    )));
                }
                if op == 2 && field.storage.is_packed() {
                    return Err(self.malformed(format!(
                        "{name} applied to packed array of {:?} -- use struct.get_s or struct.get_u",
                        field.storage
                    )));
                }
                self.push(field.storage.unpacked());
            }
            // array.new, array.new_default, array.new_fixed
            6..=8 => {
                let name = ["array.new", "array.new_default", "array.new_fixed"][op as usize - 6];
                let (canonical, element) = self.array_type(name)?;
                let result = Ty::Gc(false, GcHeap::ArrayType(canonical));
                let count = if op == 8 {
                    let count = self.var_u32("can't get argument count for array.new_fixed")?;
                    if count > MAX_FIXED {
                        return Err(self.invalid(format!(
                            "array_new_fixed can take at most {MAX_FIXED} operands. Got {count}"
                        )));
                    }
                    count as usize
                } else {
                    0
                };
                match op {
                    6 => {
                        let size = self.pop("array.new")?;
                        let value = self.pop("array.new")?;
                        if !self.fits(value, element.storage.unpacked()) {
                            return Err(self.invalid(format!(
                                "array.new value to type {} expected {}",
                                value.describe(),
                                element.storage.unpacked().describe()
                            )));
                        }
                        self.expect_i32(size, "array.new index")?;
                    }
                    7 => {
                        if !element.storage.is_defaultable() {
                            return Err(self.invalid(format!(
                                "array.new_default index {canonical} does not reference an array definition with a defaultable type"
                            )));
                        }
                        let size = self.pop("array.new_default")?;
                        self.expect_i32(size, "array.new_default index")?;
                    }
                    _ => self.pop_arguments(name, |_| element.storage.unpacked(), count)?,
                }
                self.push(result);
            }
            // array.new_data, array.new_elem
            9 | 10 => {
                let name = if op == 9 {
                    "array.new_data"
                } else {
                    "array.new_elem"
                };
                let (canonical, element) = self.array_type(name)?;
                if op == 9 {
                    if element.storage.unpacked().is_ref() {
                        return Err(self.invalid(format!(
                            "array.new_data expected numeric, packed, or vector type; found {}",
                            element.storage.unpacked().describe()
                        )));
                    }
                    self.gc_data_index(name)?;
                } else {
                    let segment = self.gc_element_index(name)?;
                    if element.storage.is_packed() {
                        return Err(self.invalid(
                            "type mismatch in array.new_elem: expected `funcref` or `externref`",
                        ));
                    }
                    if !self.fits(segment, element.storage.unpacked()) {
                        return Err(self.invalid(format!(
                            "type mismatch in array.new_elem: segment elements have type {} but array.new_elem operation expects elements of type {}",
                            segment.describe(),
                            element.storage.unpacked().describe()
                        )));
                    }
                }
                for what in ["size", "offset"] {
                    let value = self.pop(name)?;
                    if value != Ty::I32 {
                        return Err(self.invalid(format!(
                            "{name}: {what} has type {} expected I32",
                            value.kind()
                        )));
                    }
                }
                self.push(Ty::Gc(false, GcHeap::ArrayType(canonical)));
            }
            // array.get, array.get_s, array.get_u, array.set
            11..=14 => {
                let name =
                    ["array.get", "array.get_s", "array.get_u", "array.set"][op as usize - 11];
                let (canonical, element) = self.array_type(name)?;
                let expected = Ty::Gc(true, GcHeap::ArrayType(canonical));
                if matches!(op, 12 | 13) && !element.storage.is_packed() {
                    return Err(self.malformed(format!(
                        "{name} applied to wrong type of array -- expected: i8 or i16, found {}",
                        element.storage.unpacked().kind()
                    )));
                }
                if op == 11 && element.storage.is_packed() {
                    return Err(self.malformed(format!(
                        "{name} applied to packed array of {:?} -- use array.get_s or array.get_u",
                        element.storage
                    )));
                }
                if op == 14 && !element.mutable {
                    return Err(self.invalid(format!(
                        "array.set index {canonical} does not reference a mutable array definition"
                    )));
                }
                let value = if op == 14 {
                    Some(self.pop("array.set")?)
                } else {
                    None
                };
                let what = if op == 14 { "array.set" } else { "array.get" };
                let index = self.pop(what)?;
                let array = self.pop(what)?;
                if !self.fits(array, expected) {
                    return Err(self.invalid(format!(
                        "{name} arrayref to type {} expected {}",
                        array.describe(),
                        expected.describe()
                    )));
                }
                self.expect_i32(index, &format!("{what} index"))?;
                match value {
                    Some(value) => {
                        if !self.fits(value, element.storage.unpacked()) {
                            return Err(self.invalid(format!(
                                "array.set value to type {} expected {}",
                                value.describe(),
                                element.storage.unpacked().describe()
                            )));
                        }
                    }
                    None => self.push(element.storage.unpacked()),
                }
            }
            // array.len
            15 => {
                let value = self.pop("array.len")?;
                if !self.fits(value, abstract_ref(true, GcHeap::Array)) {
                    return Err(self.invalid(format!(
                        "array.len value to type {} expected arrayref",
                        value.describe()
                    )));
                }
                self.push(Ty::I32);
            }
            // array.fill
            16 => {
                let (canonical, element) = self.array_type("array.fill")?;
                if !element.mutable {
                    return Err(self.invalid(format!(
                        "array.fill index {canonical} does not reference a mutable array definition"
                    )));
                }
                let size = self.pop("array.fill")?;
                let value = self.pop("array.fill")?;
                let offset = self.pop("array.fill")?;
                let expected = Ty::Gc(true, GcHeap::ArrayType(canonical));
                self.pop_typed("array.fill", expected, "array.fill arrayref")?;
                self.expect_i32(offset, "array.fill offset")?;
                if !self.fits(value, element.storage.unpacked()) {
                    return Err(self.invalid(format!(
                        "array.fill value to type {} expected {}",
                        value.describe(),
                        element.storage.unpacked().describe()
                    )));
                }
                self.expect_i32(size, "array.fill size")?;
            }
            // array.copy
            17 => {
                let (to, destination) = self.array_type("array.copy")?;
                let (from, source) = self.array_type("array.copy")?;
                if !destination.mutable {
                    return Err(self.invalid(format!(
                        "array.copy index {to} does not reference a mutable array definition"
                    )));
                }
                let compatible = if destination.storage.is_packed() || source.storage.is_packed() {
                    destination.storage == source.storage
                } else {
                    self.fits(source.storage.unpacked(), destination.storage.unpacked())
                };
                if !compatible {
                    return Err(self.invalid(format!(
                        "array.copy src index {from} does not reference a subtype of dst index {to}"
                    )));
                }
                let size = self.pop("array.copy")?;
                let source_offset = self.pop("array.copy")?;
                let source_array = self.pop("array.copy")?;
                let destination_offset = self.pop("array.copy")?;
                let expected = Ty::Gc(true, GcHeap::ArrayType(to));
                self.pop_typed("array.copy", expected, "array.copy dst")?;
                self.expect_i32(destination_offset, "array.copy dstOffset")?;
                let expected = Ty::Gc(true, GcHeap::ArrayType(from));
                if !self.fits(source_array, expected) {
                    return Err(self.invalid(format!(
                        "array.copy src to type {} expected {}",
                        source_array.describe(),
                        expected.describe()
                    )));
                }
                self.expect_i32(source_offset, "array.copy srcOffset")?;
                self.expect_i32(size, "array.copy size")?;
            }
            // array.init_data, array.init_elem
            18 | 19 => {
                let name = if op == 18 {
                    "array.init_data"
                } else {
                    "array.init_elem"
                };
                let (canonical, element) = self.array_type(name)?;
                if op == 18 {
                    self.gc_data_index(name)?;
                } else {
                    let segment = self.gc_element_index(name)?;
                    if element.mutable
                        && (element.storage.is_packed()
                            || !self.fits(segment, element.storage.unpacked()))
                    {
                        return Err(self.invalid(format!(
                            "type mismatch in array.init_elem: segment elements have type {} but array.init_elem operation expects elements of type {}",
                            segment.describe(),
                            element.storage.unpacked().describe()
                        )));
                    }
                }
                if !element.mutable {
                    return Err(self.invalid(format!(
                        "{name} index {canonical} does not reference a mutable array definition"
                    )));
                }
                if op == 18 && element.storage.unpacked().is_ref() {
                    return Err(self.invalid(format!(
                        "array.init_data index {canonical} must refer to an array definition with numeric or vector type"
                    )));
                }
                let size = self.pop(name)?;
                let source = self.pop(name)?;
                let destination = self.pop(name)?;
                let expected = Ty::Gc(true, GcHeap::ArrayType(canonical));
                self.pop_typed(name, expected, &format!("{name} dst"))?;
                self.expect_i32(destination, &format!("{name} dstOffset"))?;
                self.expect_i32(source, &format!("{name} srcOffset"))?;
                self.expect_i32(size, &format!("{name} size"))?;
            }
            // ref.test, ref.cast
            20..=23 => {
                let name = if op >= 22 { "ref.cast" } else { "ref.test" };
                let heap = self.heap_immediate(&format!("can't get heap type for {name}"))?;
                let value = self.pop(name)?;
                let Some((_, source)) = value.heap() else {
                    return Err(self.invalid(format!(
                        "{name} to type {} expected a reference type",
                        value.describe()
                    )));
                };
                // The hierarchy the target belongs to.
                let (top, expected) = match heap {
                    Heap::Func | Heap::FuncType(_) | Heap::Gc(GcHeap::NoFunc) => {
                        (Heap::Func, "a funcref")
                    }
                    Heap::Extern | Heap::Gc(GcHeap::NoExtern) => (Heap::Extern, "an externref"),
                    Heap::Exn | Heap::NoExn => (Heap::Exn, "an exnref"),
                    Heap::Gc(_) => (Heap::Gc(GcHeap::Any), "a subtype of anyref"),
                };
                if !types::heap_matches(source, top, &self.module.type_defs) {
                    // The engine names `ref.cast` for both instructions when
                    // the target is an abstract type of the `any` hierarchy.
                    let concrete =
                        matches!(heap, Heap::Gc(GcHeap::StructType(_) | GcHeap::ArrayType(_)));
                    let name = if top == Heap::Gc(GcHeap::Any) && !concrete {
                        "ref.cast"
                    } else {
                        name
                    };
                    return Err(self.invalid(format!(
                        "{name} to type {} expected {expected}",
                        value.describe()
                    )));
                }
                if op >= 22 {
                    self.push(Ty::reference(op == 23, heap));
                } else {
                    self.push(Ty::I32);
                }
            }
            // br_on_cast, br_on_cast_fail
            24 | 25 => {
                let name = if op == 24 {
                    "br_on_cast"
                } else {
                    "br_on_cast_fail"
                };
                let flags = self.cast_flags(name)?;
                let depth = self.branch_target(0)?;
                let first =
                    self.heap_immediate(&format!("can't get first heap type for {name}"))?;
                let second =
                    self.heap_immediate(&format!("can't get second heap type for {name}"))?;
                let target = self.controls.len() - 1 - depth as usize;
                if self.stack.len() == self.begin {
                    return Err(self.malformed(format!("can't pop empty stack in {name}")));
                }
                let value = self.pop(name)?;
                let (null1, null2) = (flags & 1 != 0, flags & 2 != 0);
                let source = Ty::reference(null1, first);
                let cast = Ty::reference(null2, second);
                if !self.fits(value, source) {
                    return Err(self.invalid(format!(
                        "{name} to type {} expected a reference type with source heaptype",
                        value.describe()
                    )));
                }
                if !self.fits(cast, source) {
                    return Err(self.invalid(format!(
                        "target heaptype was not a subtype of source heaptype for {name}"
                    )));
                }
                // The source without the values of the target type.
                let rest = Ty::reference(null1 && !null2, first);
                let (taken, kept) = if op == 24 { (cast, rest) } else { (rest, cast) };
                self.push(taken);
                self.check_branch_target(target, true)?;
                self.stack.pop();
                self.push(kept);
            }
            // any.convert_extern, extern.convert_any
            26 | 27 => {
                let (name, from, to) = if op == 26 {
                    ("any.convert_extern", Heap::Extern, Heap::Gc(GcHeap::Any))
                } else {
                    ("extern.convert_any", Heap::Gc(GcHeap::Any), Heap::Extern)
                };
                let value = self.pop(name)?;
                let expected = Ty::reference(true, from);
                if !self.fits(value, expected) {
                    return Err(self.invalid(format!(
                        "{name} reference to type {} expected {}",
                        value.describe(),
                        expected.describe()
                    )));
                }
                self.push(Ty::reference(value.is_nullable(), to));
            }
            // ref.i31
            28 => {
                let value = self.pop("ref.i31")?;
                self.expect_i32(value, "ref.i31 value")?;
                self.push(abstract_ref(false, GcHeap::I31));
            }
            // i31.get_s, i31.get_u
            29 | 30 => {
                let name = if op == 29 { "i31.get_s" } else { "i31.get_u" };
                let value = self.pop(name)?;
                if !self.fits(value, abstract_ref(true, GcHeap::I31)) {
                    return Err(self.invalid(format!(
                        "{name} ref to type {} expected I31ref",
                        value.describe()
                    )));
                }
                self.push(Ty::I32);
            }
            _ => return Err(self.malformed(format!("invalid extended GC op {op}"))),
        }
        Ok(())
    }

    fn expect_i32(&self, value: Ty, what: &str) -> Res<()> {
        if value == Ty::I32 {
            Ok(())
        } else {
            Err(self.invalid(format!("{what} to type {} expected I32", value.describe())))
        }
    }

    fn gc_data_index(&mut self, name: &str) -> Res<()> {
        let index = self.var_u32(&format!("can't get data segment index for {name}"))?;
        if name == "array.init_data" {
            let count = self.module.data_count.unwrap_or(0);
            if index >= count {
                return Err(self.invalid(format!(
                    "data segment index {index} is invalid, limit is {count}"
                )));
            }
        }
        match self.module.data_count {
            None | Some(0) => Err(self.invalid(format!("{name} in module with no data segments"))),
            Some(count) if index >= count => Err(self.invalid(format!(
                "{name} segment index {index} is out of bounds (maximum data segment index is {})",
                count - 1
            ))),
            Some(_) => Ok(()),
        }
    }

    /// The element type of the segment the immediate names.
    fn gc_element_index(&mut self, name: &str) -> Res<Ty> {
        let index = self.var_u32(&format!("can't get elements segment index for {name}"))?;
        let count = self.module.elements.len();
        // `array.init_elem` shares the check of the table instructions.
        if name == "array.init_elem" && index as usize >= count {
            return Err(self.invalid(format!(
                "element index {index} is invalid, limit is {count}"
            )));
        }
        if count == 0 {
            return Err(self.invalid(format!("{name} in module with no elements segments")));
        }
        match self.module.elements.get(index as usize) {
            Some(segment) => Ok(segment.element_type),
            None => Err(self.invalid(format!(
                "{name} segment index {index} is out of bounds (maximum element segment index is {})",
                count - 1
            ))),
        }
    }
}
