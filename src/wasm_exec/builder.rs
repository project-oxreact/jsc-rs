// SPDX-License-Identifier: BSD-3-Clause
//! A small assembler for the modules the tests run.

#![allow(dead_code)]

pub(super) const I32: u8 = 0x7f;
pub(super) const I64: u8 = 0x7e;
pub(super) const F32: u8 = 0x7d;
pub(super) const F64: u8 = 0x7c;
pub(super) const FUNCREF: u8 = 0x70;
pub(super) const EXTERNREF: u8 = 0x6f;
/// The block type with no result.
pub(super) const VOID: &[u8] = &[0x40];

pub(super) fn uleb(mut value: u64) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            return out;
        }
        out.push(byte | 0x80);
    }
}

pub(super) fn sleb(mut value: i64) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        let done = (value == 0 && byte & 0x40 == 0) || (value == -1 && byte & 0x40 != 0);
        if done {
            out.push(byte);
            return out;
        }
        out.push(byte | 0x80);
    }
}

/// A sequence of instructions, built by chaining.
#[derive(Clone, Debug, Default)]
pub(super) struct Code(pub Vec<u8>);

impl Code {
    pub fn new() -> Code {
        Code(Vec::new())
    }

    /// Appends raw bytes.
    pub fn raw(mut self, bytes: &[u8]) -> Code {
        self.0.extend_from_slice(bytes);
        self
    }

    /// Appends an instruction without immediates.
    pub fn op(self, opcode: u8) -> Code {
        self.raw(&[opcode])
    }

    /// Appends another sequence.
    pub fn then(self, other: Code) -> Code {
        self.raw(&other.0)
    }

    pub fn i32(self, value: i32) -> Code {
        self.op(0x41).raw(&sleb(i64::from(value)))
    }

    pub fn i64(self, value: i64) -> Code {
        self.op(0x42).raw(&sleb(value))
    }

    pub fn f32(self, value: f32) -> Code {
        self.op(0x43).raw(&value.to_bits().to_le_bytes())
    }

    pub fn f64(self, value: f64) -> Code {
        self.op(0x44).raw(&value.to_bits().to_le_bytes())
    }

    fn indexed(self, opcode: u8, index: u32) -> Code {
        self.op(opcode).raw(&uleb(u64::from(index)))
    }

    pub fn get(self, index: u32) -> Code {
        self.indexed(0x20, index)
    }

    pub fn set(self, index: u32) -> Code {
        self.indexed(0x21, index)
    }

    pub fn tee(self, index: u32) -> Code {
        self.indexed(0x22, index)
    }

    pub fn global_get(self, index: u32) -> Code {
        self.indexed(0x23, index)
    }

    pub fn global_set(self, index: u32) -> Code {
        self.indexed(0x24, index)
    }

    pub fn call(self, index: u32) -> Code {
        self.indexed(0x10, index)
    }

    pub fn call_indirect(self, type_index: u32, table: u32) -> Code {
        self.indexed(0x11, type_index).raw(&uleb(u64::from(table)))
    }

    pub fn br(self, depth: u32) -> Code {
        self.indexed(0x0c, depth)
    }

    pub fn br_if(self, depth: u32) -> Code {
        self.indexed(0x0d, depth)
    }

    pub fn br_table(self, depths: &[u32], default: u32) -> Code {
        let mut code = self.op(0x0e).raw(&uleb(depths.len() as u64));
        for &depth in depths {
            code = code.raw(&uleb(u64::from(depth)));
        }
        code.raw(&uleb(u64::from(default)))
    }

    /// A load or store with the given opcode, alignment exponent and offset.
    pub fn mem(self, opcode: u8, align: u32, offset: u32) -> Code {
        self.op(opcode)
            .raw(&uleb(u64::from(align)))
            .raw(&uleb(u64::from(offset)))
    }

    pub fn block(self, block_type: &[u8], body: Code) -> Code {
        self.op(0x02).raw(block_type).then(body).op(0x0b)
    }

    pub fn loop_(self, block_type: &[u8], body: Code) -> Code {
        self.op(0x03).raw(block_type).then(body).op(0x0b)
    }

    pub fn if_(self, block_type: &[u8], then: Code, otherwise: Option<Code>) -> Code {
        let mut code = self.op(0x04).raw(block_type).then(then);
        if let Some(otherwise) = otherwise {
            code = code.op(0x05).then(otherwise);
        }
        code.op(0x0b)
    }

    pub fn memory_size(self) -> Code {
        self.raw(&[0x3f, 0x00])
    }

    pub fn memory_grow(self) -> Code {
        self.raw(&[0x40, 0x00])
    }

    pub fn memory_fill(self) -> Code {
        self.raw(&[0xfc, 11, 0])
    }

    pub fn memory_copy(self) -> Code {
        self.raw(&[0xfc, 10, 0, 0])
    }

    pub fn memory_init(self, segment: u32) -> Code {
        self.raw(&[0xfc, 8])
            .raw(&uleb(u64::from(segment)))
            .raw(&[0])
    }

    pub fn data_drop(self, segment: u32) -> Code {
        self.raw(&[0xfc, 9]).raw(&uleb(u64::from(segment)))
    }

    pub fn ref_null(self) -> Code {
        self.raw(&[0xd0, FUNCREF])
    }

    pub fn ref_null_extern(self) -> Code {
        self.raw(&[0xd0, EXTERNREF])
    }

    pub fn ref_is_null(self) -> Code {
        self.op(0xd1)
    }

    pub fn ref_func(self, function: u32) -> Code {
        self.indexed(0xd2, function)
    }

    pub fn table_get(self, table: u32) -> Code {
        self.indexed(0x25, table)
    }

    pub fn table_set(self, table: u32) -> Code {
        self.indexed(0x26, table)
    }

    pub fn table_init(self, element: u32, table: u32) -> Code {
        self.raw(&[0xfc, 12])
            .raw(&uleb(u64::from(element)))
            .raw(&uleb(u64::from(table)))
    }

    pub fn elem_drop(self, element: u32) -> Code {
        self.raw(&[0xfc, 13]).raw(&uleb(u64::from(element)))
    }

    pub fn table_copy(self, destination: u32, source: u32) -> Code {
        self.raw(&[0xfc, 14])
            .raw(&uleb(u64::from(destination)))
            .raw(&uleb(u64::from(source)))
    }

    pub fn table_grow(self, table: u32) -> Code {
        self.raw(&[0xfc, 15]).raw(&uleb(u64::from(table)))
    }

    pub fn table_size(self, table: u32) -> Code {
        self.raw(&[0xfc, 16]).raw(&uleb(u64::from(table)))
    }

    pub fn table_fill(self, table: u32) -> Code {
        self.raw(&[0xfc, 17]).raw(&uleb(u64::from(table)))
    }

    /// A saturating truncation, `0xfc` with sub-opcode 0 to 7.
    pub fn trunc_sat(self, which: u8) -> Code {
        self.raw(&[0xfc, which])
    }
}

/// A block type that names function type `index`.
pub(super) fn type_block(index: u32) -> Vec<u8> {
    sleb(i64::from(index))
}

/// Opcodes of the instructions the programs use.
pub(super) mod op {
    pub const UNREACHABLE: u8 = 0x00;
    pub const NOP: u8 = 0x01;
    pub const RETURN: u8 = 0x0f;
    pub const DROP: u8 = 0x1a;
    pub const SELECT: u8 = 0x1b;
    pub const I32_EQZ: u8 = 0x45;
    pub const I32_EQ: u8 = 0x46;
    pub const I32_NE: u8 = 0x47;
    pub const I32_LT_S: u8 = 0x48;
    pub const I32_LT_U: u8 = 0x49;
    pub const I32_GT_S: u8 = 0x4a;
    pub const I32_GE_S: u8 = 0x4e;
    pub const I64_EQZ: u8 = 0x50;
    pub const I32_ADD: u8 = 0x6a;
    pub const I32_SUB: u8 = 0x6b;
    pub const I32_MUL: u8 = 0x6c;
    pub const I32_DIV_S: u8 = 0x6d;
    pub const I32_DIV_U: u8 = 0x6e;
    pub const I32_REM_S: u8 = 0x6f;
    pub const I32_REM_U: u8 = 0x70;
    pub const I32_AND: u8 = 0x71;
    pub const I32_SHL: u8 = 0x74;
    pub const I64_ADD: u8 = 0x7c;
    pub const I64_SUB: u8 = 0x7d;
    pub const I64_MUL: u8 = 0x7e;
    pub const I64_DIV_S: u8 = 0x7f;
    pub const I64_DIV_U: u8 = 0x80;
    pub const I64_REM_S: u8 = 0x81;
    pub const I64_REM_U: u8 = 0x82;
    pub const F64_ADD: u8 = 0xa0;
    pub const F64_MUL: u8 = 0xa2;
    pub const F64_SQRT: u8 = 0x9f;
    pub const F64_PROMOTE_F32: u8 = 0xbb;
    pub const F64_CONVERT_I32_S: u8 = 0xb7;
    pub const F64_CONVERT_I64_S: u8 = 0xb9;
    pub const I32_LOAD: u8 = 0x28;
    pub const I64_LOAD: u8 = 0x29;
    pub const F32_LOAD: u8 = 0x2a;
    pub const F64_LOAD: u8 = 0x2b;
    pub const I32_LOAD8_S: u8 = 0x2c;
    pub const I32_LOAD8_U: u8 = 0x2d;
    pub const I32_LOAD16_S: u8 = 0x2e;
    pub const I32_LOAD16_U: u8 = 0x2f;
    pub const I64_LOAD8_S: u8 = 0x30;
    pub const I64_LOAD16_U: u8 = 0x33;
    pub const I64_LOAD32_S: u8 = 0x34;
    pub const I64_LOAD32_U: u8 = 0x35;
    pub const I32_STORE: u8 = 0x36;
    pub const I64_STORE: u8 = 0x37;
    pub const F64_STORE: u8 = 0x39;
    pub const I32_STORE8: u8 = 0x3a;
    pub const I32_STORE16: u8 = 0x3b;
    pub const I64_STORE32: u8 = 0x3e;
}

/// The element of a vector, preceded by its count.
fn vector(items: &[Vec<u8>]) -> Vec<u8> {
    let mut out = uleb(items.len() as u64);
    for item in items {
        out.extend_from_slice(item);
    }
    out
}

fn section(id: u8, contents: &[u8]) -> Vec<u8> {
    let mut out = vec![id];
    out.extend(uleb(contents.len() as u64));
    out.extend_from_slice(contents);
    out
}

/// A module under construction.
#[derive(Clone, Debug, Default)]
pub(super) struct Module {
    types: Vec<Vec<u8>>,
    funcs: Vec<u32>,
    bodies: Vec<Vec<u8>>,
    tables: Vec<Vec<u8>>,
    memory: Option<Vec<u8>>,
    globals: Vec<Vec<u8>>,
    exports: Vec<Vec<u8>>,
    start: Option<u32>,
    elements: Vec<Vec<u8>>,
    data: Vec<Vec<u8>>,
    imports: Vec<Vec<u8>>,
    imported_funcs: u32,
    imported_globals: u32,
    pub data_count: Option<u32>,
}

impl Module {
    pub fn new() -> Module {
        Module::default()
    }

    /// The index the next [`func`](Module::func) will get. Imports come
    /// first in the function index space, so add them before the functions.
    pub fn next_index(&self) -> u32 {
        self.imported_funcs + self.funcs.len() as u32
    }

    /// Adds a function type and returns its index.
    pub fn ty(&mut self, params: &[u8], results: &[u8]) -> u32 {
        let mut bytes = vec![0x60];
        bytes.extend(uleb(params.len() as u64));
        bytes.extend_from_slice(params);
        bytes.extend(uleb(results.len() as u64));
        bytes.extend_from_slice(results);
        if let Some(position) = self.types.iter().position(|ty| *ty == bytes) {
            return position as u32;
        }
        self.types.push(bytes);
        (self.types.len() - 1) as u32
    }

    /// Adds a function of type `ty` with local groups `(count, type)` and the
    /// body `code` (the final `end` is added) and returns its index.
    pub fn func(&mut self, ty: u32, locals: &[(u32, u8)], code: Code) -> u32 {
        let mut body = uleb(locals.len() as u64);
        for &(count, ty) in locals {
            body.extend(uleb(u64::from(count)));
            body.push(ty);
        }
        body.extend(code.0);
        body.push(0x0b);
        self.funcs.push(ty);
        self.bodies.push(body);
        self.imported_funcs + self.funcs.len() as u32 - 1
    }

    /// Adds a function with a freshly interned type and exports it as `name`.
    pub fn export_func(
        &mut self,
        name: &str,
        params: &[u8],
        results: &[u8],
        locals: &[(u32, u8)],
        code: Code,
    ) -> u32 {
        let ty = self.ty(params, results);
        let index = self.func(ty, locals, code);
        self.export(name, 0, index);
        index
    }

    pub fn export(&mut self, name: &str, kind: u8, index: u32) {
        let mut bytes = uleb(name.len() as u64);
        bytes.extend_from_slice(name.as_bytes());
        bytes.push(kind);
        bytes.extend(uleb(u64::from(index)));
        self.exports.push(bytes);
    }

    pub fn table(&mut self, min: u32, max: Option<u32>) {
        self.table_of(0x70, min, max);
    }

    /// A table of the reference type `element` (`0x70` funcref, `0x6f`
    /// externref).
    pub fn table_of(&mut self, element: u8, min: u32, max: Option<u32>) {
        let mut bytes = vec![element];
        bytes.extend(limits(min, max));
        self.tables.push(bytes);
    }

    pub fn memory(&mut self, min: u32, max: Option<u32>) {
        self.memory = Some(limits(min, max));
    }

    pub fn global(&mut self, ty: u8, mutable: bool, init: Code) -> u32 {
        let mut bytes = vec![ty, u8::from(mutable)];
        bytes.extend(init.0);
        bytes.push(0x0b);
        self.globals.push(bytes);
        self.imported_globals + self.globals.len() as u32 - 1
    }

    pub fn start(&mut self, function: u32) {
        self.start = Some(function);
    }

    /// An active element segment of `table` at a constant offset.
    pub fn elements(&mut self, table: u32, offset: i32, functions: &[u32]) {
        let mut bytes = Vec::new();
        if table == 0 {
            bytes.push(0);
        } else {
            bytes.push(2);
            bytes.extend(uleb(u64::from(table)));
        }
        bytes.extend(Code::new().i32(offset).0);
        bytes.push(0x0b);
        if table != 0 {
            bytes.push(0);
        }
        bytes.extend(uleb(functions.len() as u64));
        for &function in functions {
            bytes.extend(uleb(u64::from(function)));
        }
        self.elements.push(bytes);
    }

    /// A passive element segment of function indices.
    pub fn passive_elements(&mut self, functions: &[u32]) {
        let mut bytes = vec![1, 0];
        bytes.extend(uleb(functions.len() as u64));
        for &function in functions {
            bytes.extend(uleb(u64::from(function)));
        }
        self.elements.push(bytes);
    }

    /// A declarative element segment of function indices.
    pub fn declarative_elements(&mut self, functions: &[u32]) {
        let mut bytes = vec![3, 0];
        bytes.extend(uleb(functions.len() as u64));
        for &function in functions {
            bytes.extend(uleb(u64::from(function)));
        }
        self.elements.push(bytes);
    }

    /// A passive funcref element segment of constant expressions.
    pub fn passive_expressions(&mut self, items: &[Code]) {
        let mut bytes = vec![5, FUNCREF];
        bytes.extend(uleb(items.len() as u64));
        for item in items {
            bytes.extend(&item.0);
            bytes.push(0x0b);
        }
        self.elements.push(bytes);
    }

    /// A passive externref element segment of constant expressions.
    pub fn passive_extern_expressions(&mut self, items: &[Code]) {
        let mut bytes = vec![5, EXTERNREF];
        bytes.extend(uleb(items.len() as u64));
        for item in items {
            bytes.extend(&item.0);
            bytes.push(0x0b);
        }
        self.elements.push(bytes);
    }

    /// An active externref element segment of constant expressions in
    /// `table` at a constant offset.
    pub fn active_extern_expressions(&mut self, table: u32, offset: i32, items: &[Code]) {
        let mut bytes = vec![6];
        bytes.extend(uleb(u64::from(table)));
        bytes.extend(Code::new().i32(offset).0);
        bytes.push(0x0b);
        bytes.push(EXTERNREF);
        bytes.extend(uleb(items.len() as u64));
        for item in items {
            bytes.extend(&item.0);
            bytes.push(0x0b);
        }
        self.elements.push(bytes);
    }

    /// An active funcref element segment of constant expressions in table 0,
    /// at the offset the constant expression `offset` computes.
    pub fn active_expressions(&mut self, offset: Code, items: &[Code]) {
        let mut bytes = vec![4];
        bytes.extend(offset.0);
        bytes.push(0x0b);
        bytes.extend(uleb(items.len() as u64));
        for item in items {
            bytes.extend(&item.0);
            bytes.push(0x0b);
        }
        self.elements.push(bytes);
    }

    /// An active data segment at a constant offset.
    pub fn data(&mut self, offset: i32, contents: &[u8]) {
        let mut bytes = vec![0];
        bytes.extend(Code::new().i32(offset).0);
        bytes.push(0x0b);
        bytes.extend(uleb(contents.len() as u64));
        bytes.extend_from_slice(contents);
        self.data.push(bytes);
    }

    /// An active data segment at the offset held by global `global`.
    pub fn data_at_global(&mut self, global: u32, contents: &[u8]) {
        let mut bytes = vec![0];
        bytes.extend(Code::new().global_get(global).0);
        bytes.push(0x0b);
        bytes.extend(uleb(contents.len() as u64));
        bytes.extend_from_slice(contents);
        self.data.push(bytes);
    }

    /// A passive data segment.
    pub fn passive(&mut self, contents: &[u8]) {
        let mut bytes = vec![1];
        bytes.extend(uleb(contents.len() as u64));
        bytes.extend_from_slice(contents);
        self.data.push(bytes);
    }

    /// An import of a function of type `ty`; it takes the next index in the
    /// function index space, so import before defining functions. Returns that
    /// index.
    pub fn import_func(&mut self, module: &str, name: &str, ty: u32) -> u32 {
        let mut bytes = uleb(module.len() as u64);
        bytes.extend_from_slice(module.as_bytes());
        bytes.extend(uleb(name.len() as u64));
        bytes.extend_from_slice(name.as_bytes());
        bytes.push(0);
        bytes.extend(uleb(u64::from(ty)));
        self.imports.push(bytes);
        self.imported_funcs += 1;
        self.imported_funcs - 1
    }

    fn import_header(module: &str, name: &str, kind: u8) -> Vec<u8> {
        let mut bytes = uleb(module.len() as u64);
        bytes.extend_from_slice(module.as_bytes());
        bytes.extend(uleb(name.len() as u64));
        bytes.extend_from_slice(name.as_bytes());
        bytes.push(kind);
        bytes
    }

    /// An import of a memory of the given limits.
    pub fn import_memory(&mut self, module: &str, name: &str, min: u32) {
        self.import_memory_limits(module, name, min, None);
    }

    /// An import of a memory with a maximum, if given.
    pub fn import_memory_limits(&mut self, module: &str, name: &str, min: u32, max: Option<u32>) {
        let mut bytes = Module::import_header(module, name, 2);
        bytes.extend(limits(min, max));
        self.imports.push(bytes);
    }

    /// An import of a table of functions.
    pub fn import_table(&mut self, module: &str, name: &str, min: u32) {
        self.import_table_of(module, name, FUNCREF, min, None);
    }

    /// An import of a table of the reference type `element`, with a maximum
    /// if given.
    pub fn import_table_of(
        &mut self,
        module: &str,
        name: &str,
        element: u8,
        min: u32,
        max: Option<u32>,
    ) {
        let mut bytes = Module::import_header(module, name, 1);
        bytes.push(element);
        bytes.extend(limits(min, max));
        self.imports.push(bytes);
    }

    /// An import of a global; it takes the next index in the global index
    /// space, so import before defining globals. Returns that index.
    pub fn import_global(&mut self, module: &str, name: &str, ty: u8, mutable: bool) -> u32 {
        let mut bytes = Module::import_header(module, name, 3);
        bytes.push(ty);
        bytes.push(u8::from(mutable));
        self.imports.push(bytes);
        self.imported_globals += 1;
        self.imported_globals - 1
    }

    pub fn build(&self) -> Vec<u8> {
        let mut out = vec![0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00];
        if !self.types.is_empty() {
            out.extend(section(1, &vector(&self.types)));
        }
        if !self.imports.is_empty() {
            out.extend(section(2, &vector(&self.imports)));
        }
        if !self.funcs.is_empty() {
            let funcs: Vec<Vec<u8>> = self.funcs.iter().map(|&ty| uleb(u64::from(ty))).collect();
            out.extend(section(3, &vector(&funcs)));
        }
        if !self.tables.is_empty() {
            out.extend(section(4, &vector(&self.tables)));
        }
        if let Some(memory) = &self.memory {
            out.extend(section(5, &vector(std::slice::from_ref(memory))));
        }
        if !self.globals.is_empty() {
            out.extend(section(6, &vector(&self.globals)));
        }
        if !self.exports.is_empty() {
            out.extend(section(7, &vector(&self.exports)));
        }
        if let Some(start) = self.start {
            out.extend(section(8, &uleb(u64::from(start))));
        }
        if !self.elements.is_empty() {
            out.extend(section(9, &vector(&self.elements)));
        }
        let data_count = self
            .data_count
            .or_else(|| (!self.data.is_empty()).then_some(self.data.len() as u32));
        if let Some(count) = data_count {
            out.extend(section(12, &uleb(u64::from(count))));
        }
        if !self.bodies.is_empty() {
            let bodies: Vec<Vec<u8>> = self
                .bodies
                .iter()
                .map(|body| {
                    let mut entry = uleb(body.len() as u64);
                    entry.extend_from_slice(body);
                    entry
                })
                .collect();
            out.extend(section(10, &vector(&bodies)));
        }
        if !self.data.is_empty() {
            out.extend(section(11, &vector(&self.data)));
        }
        out
    }
}

fn limits(min: u32, max: Option<u32>) -> Vec<u8> {
    let mut out = Vec::new();
    match max {
        Some(max) => {
            out.push(1);
            out.extend(uleb(u64::from(min)));
            out.extend(uleb(u64::from(max)));
        }
        None => {
            out.push(0);
            out.extend(uleb(u64::from(min)));
        }
    }
    out
}
