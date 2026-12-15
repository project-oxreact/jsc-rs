// SPDX-License-Identifier: BSD-2-Clause AND BSD-3-Clause
//
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b,
// Source/JavaScriptCore/wasm/WasmFunctionParser.h. See the notice in the
// parent module (`wasm_validate.rs`), which applies to this file.

//! The function body validator: a port of `FunctionParser::parse`,
//! `parseTopLevelBody`, the opcode handlers and `parseUnreachableExpression`.
//!
//! The control flow of the engine's parser is kept: a *reachable* loop that
//! types every instruction, and an *unreachable* loop, entered after
//! `unreachable`, `br`, `br_table` and `return`, that only decodes
//! immediates and keeps count of the blocks it opens so that it knows which
//! `end` returns to reachable code.

use super::opcodes::{self, MemoryOp, Num};
use super::{Error, ErrorKind};
use crate::wasm::{Feature, Reader};
use crate::wasm_module::types;
use crate::wasm_module::{ConstExpr, ConstOp, ExternalKind, Module, ValType as Ty};

mod atomics;
mod gc;
mod simd;

/// The largest number of locals, parameters included, that the engine accepts
/// in one function (`maxFunctionLocals`).
pub const MAX_FUNCTION_LOCALS: usize = 50_000;

/// `br_table` targets are collected in a `Vector<ControlType*>` by the
/// engine, whose storage cannot exceed `INT32_MAX` bytes, so a table of more
/// than this many pointers cannot be allocated.
const MAX_BR_TABLE_TARGETS: u32 = i32::MAX as u32 / 8;

type Res<T> = Result<T, Error>;

/// The type of a numeric instruction operand or result.
fn num_type(num: Num) -> Ty {
    match num {
        Num::I32 => Ty::I32,
        Num::I64 => Ty::I64,
        Num::F32 => Ty::F32,
        Num::F64 => Ty::F64,
    }
}

/// A block's signature.
#[derive(Clone, Copy, Debug)]
enum Sig {
    /// No parameters and no result.
    Void,
    /// No parameters and one result.
    Value(Ty),
    /// The function type of the given index.
    Type(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    TopLevel,
    Try,
    Catch,
    CatchAll,
    Block,
    Loop,
    If,
    /// An `if` after its `else` (and so no longer accepts another `else`).
    Else,
}

struct Control {
    initialized_at_entry: usize,
    kind: Kind,
    sig: Sig,
    /// Height of the operand stack below this block's values: its parameters
    /// are the first entries of its slice.
    begin: usize,
}

enum Flow {
    Next,
    Unreachable,
    Done,
}

/// Why an extended constant expression was rejected.
pub(crate) enum ConstantError {
    /// The function parser's own failure; its offset counts from the start of
    /// the expression.
    Parser(Error),
    /// An instruction the constant subset does not have, at an offset counted
    /// from the start of the expression.
    Instruction(usize, String),
}

/// Types the constant expression that starts `bytes`, of result type
/// `expected`, as `parseExtendedConstExpr` does: with the function parser,
/// then refusing what is not constant. Returns the expression's length.
pub(crate) fn constant_expression(
    module: &Module<'_>,
    bytes: &[u8],
    expected: Ty,
) -> Result<usize, ConstantError> {
    let context = Context {
        module,
        declared: Vec::new(),
        legacy: Default::default(),
        modern: Default::default(),
    };
    let mut validator = Validator::new(&context, bytes, 0, Sig::Value(expected));
    validator.constant = true;
    validator.run_constant()
}

/// Module-wide facts the bodies depend on.
pub(super) struct Context<'m, 'a> {
    module: &'m Module<'a>,
    /// Functions `ref.func` may name: those that appear in an export, a global
    /// initializer or an element segment.
    declared: Vec<u64>,
    /// Which of the exception handling proposals the bodies have used.
    legacy: std::cell::Cell<bool>,
    modern: std::cell::Cell<bool>,
}

impl<'m, 'a> Context<'m, 'a> {
    pub(super) fn new(module: &'m Module<'a>) -> Self {
        let functions = module.function_types.len();
        let mut declared = vec![0u64; functions.div_ceil(64)];
        let mut declare = |index: u32| {
            let index = index as usize;
            if let Some(word) = declared.get_mut(index / 64) {
                *word |= 1 << (index % 64);
            }
        };
        for export in &module.exports {
            if export.kind == ExternalKind::Func {
                declare(export.index);
            }
        }
        for global in &module.globals {
            if let Some(ConstExpr::RefFunc(index)) = global.init {
                declare(index);
            }
        }
        for op in module.const_exprs.iter().flatten() {
            if let ConstOp::RefFunc(index) = *op {
                declare(index);
            }
        }
        for element in &module.elements {
            for item in &element.items {
                if let ConstExpr::RefFunc(index) = item {
                    declare(*index);
                }
            }
        }
        Context {
            module,
            declared,
            legacy: Default::default(),
            modern: Default::default(),
        }
    }

    /// Whether the bodies validated so far used both `try` and `try_table`.
    pub(super) fn mixes_exception_handling(&self) -> bool {
        self.legacy.get() && self.modern.get()
    }

    fn is_declared(&self, index: u32) -> bool {
        let index = index as usize;
        self.declared
            .get(index / 64)
            .is_some_and(|word| word & (1 << (index % 64)) != 0)
    }

    pub(super) fn validate(&self, bytes: &[u8], index: usize) -> Result<(), Error> {
        let fail = |message: &str| Error {
            kind: ErrorKind::Validation,
            function: index,
            offset: 0,
            message: message.into(),
        };
        let body = self
            .module
            .function_bodies
            .get(index)
            .and_then(|range| bytes.get(range.clone()))
            .ok_or_else(|| fail("the function body is not part of the module"))?;
        let type_index = self
            .module
            .function_types
            .get(self.module.imported_function_count + index)
            .map(|&index| index as usize)
            .filter(|&index| index < self.module.types.len())
            .ok_or_else(|| fail("the function has no type"))?;
        Validator::new(self, body, index, Sig::Type(type_index)).run()
    }
}

struct Validator<'c, 'm, 'a> {
    context: &'c Context<'m, 'a>,
    module: &'m Module<'a>,
    reader: Reader<'c>,
    function: usize,
    locals: Vec<Ty>,
    initialized: Vec<bool>,
    // Only first writes to non-defaultable locals are logged. A control
    // boundary restores the incoming set without copying every local.
    first_writes: Vec<usize>,
    stack: Vec<Ty>,
    controls: Vec<Control>,
    /// Height of the operand stack at the start of the innermost block.
    begin: usize,
    /// Number of blocks opened since the code became unreachable, counting the
    /// one it became unreachable in.
    unreachable_blocks: u32,
    /// Whether this is a constant expression, where `ref.func` declares the
    /// function it names instead of requiring it to be declared.
    constant: bool,
}

impl<'c, 'm, 'a> Validator<'c, 'm, 'a> {
    fn new(context: &'c Context<'m, 'a>, body: &'c [u8], function: usize, sig: Sig) -> Self {
        let module = context.module;
        Validator {
            context,
            module,
            reader: Reader::new(body),
            function,
            locals: Vec::new(),
            initialized: Vec::new(),
            first_writes: vec![],
            stack: Vec::new(),
            controls: vec![Control {
                initialized_at_entry: 0,
                kind: Kind::TopLevel,
                sig,
                begin: 0,
            }],
            begin: 0,
            unreachable_blocks: 0,
            constant: false,
        }
    }

    // ----- errors -----

    fn error(&self, kind: ErrorKind, offset: usize, message: String) -> Error {
        Error {
            kind,
            function: self.function,
            offset,
            message,
        }
    }

    /// A parse failure at the current position.
    fn malformed(&self, message: impl Into<String>) -> Error {
        self.error(ErrorKind::Parse, self.reader.offset(), message.into())
    }

    /// A validation failure.
    fn invalid(&self, message: impl Into<String>) -> Error {
        self.error(ErrorKind::Validation, 0, message.into())
    }

    // ----- signatures -----

    /// The precise parameter and result types of a function type.
    fn signature(&self, index: usize) -> Option<&'m crate::wasm_module::FuncTypePrecise> {
        self.module.type_signatures.get(index)
    }

    /// The canonical index of a type: the first type with the same structure.
    fn canonical_type(&self, index: usize) -> u32 {
        self.module
            .canonical_types
            .get(index)
            .copied()
            .unwrap_or(index as u32)
    }

    fn param_count(&self, sig: Sig) -> usize {
        match sig {
            Sig::Void | Sig::Value(_) => 0,
            Sig::Type(index) => self.signature(index).map_or(0, |ty| ty.params.len()),
        }
    }

    fn param(&self, sig: Sig, index: usize) -> Ty {
        match sig {
            Sig::Type(type_index) => self
                .signature(type_index)
                .and_then(|ty| ty.params.get(index))
                .copied()
                .unwrap_or(Ty::I32),
            Sig::Void | Sig::Value(_) => Ty::I32,
        }
    }

    fn result_count(&self, sig: Sig) -> usize {
        match sig {
            Sig::Void => 0,
            Sig::Value(_) => 1,
            Sig::Type(index) => self.signature(index).map_or(0, |ty| ty.results.len()),
        }
    }

    fn result(&self, sig: Sig, index: usize) -> Ty {
        match sig {
            Sig::Value(ty) => ty,
            Sig::Type(type_index) => self
                .signature(type_index)
                .and_then(|ty| ty.results.get(index))
                .copied()
                .unwrap_or(Ty::I32),
            Sig::Void => Ty::I32,
        }
    }

    /// The signature as the engine prints it: `(I32, I64) -> [F32]`.
    fn describe_sig(&self, sig: Sig) -> String {
        let list = |count: usize, get: &dyn Fn(usize) -> Ty| {
            (0..count)
                .map(|i| get(i).kind())
                .collect::<Vec<_>>()
                .join(", ")
        };
        format!(
            "({}) -> [{}]",
            list(self.param_count(sig), &|i| self.param(sig, i)),
            list(self.result_count(sig), &|i| self.result(sig, i))
        )
    }

    // ----- control stack -----

    fn branch_arity(&self, control: usize) -> usize {
        let control = &self.controls[control];
        if control.kind == Kind::Loop {
            self.param_count(control.sig)
        } else {
            self.result_count(control.sig)
        }
    }

    fn branch_type(&self, control: usize, index: usize) -> Ty {
        let control = &self.controls[control];
        if control.kind == Kind::Loop {
            self.param(control.sig, index)
        } else {
            self.result(control.sig, index)
        }
    }

    // ----- operand stack -----

    fn pop(&mut self, what: &str) -> Res<Ty> {
        if self.stack.len() == self.begin {
            return Err(self.malformed(format!("can't pop empty stack in {what}")));
        }
        self.stack
            .pop()
            .ok_or_else(|| self.malformed(format!("can't pop empty stack in {what}")))
    }

    /// The value `depth` entries below the top (1 is the top), if it belongs
    /// to the current block.
    fn peek(&self, depth: usize, what: &str) -> Res<Ty> {
        let available = self.stack.len() - self.begin;
        if available < depth {
            return Err(self.malformed(format!("can't pop empty stack in {what}")));
        }
        Ok(self.stack[self.stack.len() - depth])
    }

    fn push(&mut self, ty: Ty) {
        self.stack.push(ty);
    }

    // ----- immediates -----

    fn var_u32(&mut self, what: &str) -> Res<u32> {
        self.reader
            .parse_var_uint32()
            .ok_or_else(|| self.malformed(what))
    }

    fn local_index(&mut self) -> Res<u32> {
        let index = self.var_u32("can't get index for local")?;
        if index as usize >= self.locals.len() {
            return Err(self.invalid(format!(
                "attempt to use unknown local {index}, the number of locals is {}",
                self.locals.len()
            )));
        }
        Ok(index)
    }

    fn global_index(&mut self) -> Res<u32> {
        let index = self.var_u32("can't get global's index")?;
        let count = self.module.globals.len();
        if index as usize >= count {
            return Err(self.invalid(format!("{index} of unknown global, limit is {count}")));
        }
        Ok(index)
    }

    fn function_index(&mut self) -> Res<u32> {
        let index = self.var_u32("can't parse function index")?;
        let space = self.module.function_types.len();
        if index as usize >= space {
            return Err(self.malformed(format!(
                "function index {index} exceeds function index space {space}"
            )));
        }
        Ok(index)
    }

    fn table_index(&mut self) -> Res<u32> {
        let index = self.var_u32("can't parse table index")?;
        self.check_table(index)?;
        Ok(index)
    }

    fn check_table(&self, index: u32) -> Res<()> {
        let count = self.module.tables.len();
        if index as usize >= count {
            return Err(self.invalid(format!("table index {index} is invalid, limit is {count}")));
        }
        Ok(())
    }

    /// The type of an address into memory `index`, which exists.
    fn memory_address(&self, index: u32) -> Ty {
        let memory = self.module.memories.get(index as usize);
        address_type(memory.is_some_and(|m| m.is_64))
    }

    /// The type of an index into table `index`, which exists.
    fn table_address(&self, index: u32) -> Ty {
        let table = self.module.tables.get(index as usize);
        address_type(table.is_some_and(|t| t.limits.is_64))
    }

    fn element_index(&mut self) -> Res<u32> {
        let index = self.var_u32("can't parse element index")?;
        let count = self.module.elements.len();
        if index as usize >= count {
            return Err(self.invalid(format!(
                "element index {index} is invalid, limit is {count}"
            )));
        }
        Ok(index)
    }

    fn data_segment_index(&mut self) -> Res<u32> {
        let index = self.var_u32("can't parse data segment index")?;
        let count = self.module.data_count.unwrap_or(0);
        if index >= count {
            return Err(self.invalid(format!(
                "data segment index {index} is invalid, limit is {count}"
            )));
        }
        Ok(index)
    }

    fn memory_index(&mut self) -> Res<u32> {
        let index = self.var_u32("can't get memory index")?;
        if index as usize >= self.module.memories.len() {
            return Err(self.invalid(format!("memory index {index} is out of range")));
        }
        Ok(index)
    }

    /// A branch target of `br`, `br_if` and friends. `unreachable_blocks` is
    /// the number of blocks the unreachable code has opened, which are not on
    /// the control stack.
    fn branch_target(&mut self, unreachable_blocks: u32) -> Res<u32> {
        let target = self.var_u32("can't get br / br_if's target")?;
        let mut size = self.controls.len() as u64;
        if unreachable_blocks > 0 {
            size += u64::from(unreachable_blocks - 1);
        }
        if u64::from(target) >= size {
            return Err(self.malformed(format!(
                "br / br_if's target {target} exceeds control stack size {size}"
            )));
        }
        Ok(target)
    }

    fn call_indirect_immediates(&mut self) -> Res<(u32, u32)> {
        if self.module.tables.is_empty() {
            return Err(
                self.malformed("call_indirect is only valid when a table is defined or imported")
            );
        }
        let signature = self.var_u32("can't get call_indirect's signature index")?;
        let table = self.var_u32("can't get call_indirect's table index")?;
        let tables = self.module.tables.len();
        if table as usize >= tables {
            return Err(self.malformed(format!(
                "call_indirect's table index {table} invalid, limit is {tables}"
            )));
        }
        let types = self.module.types.len();
        if signature as usize >= types {
            return Err(self.malformed(format!(
                "call_indirect's signature index {signature} exceeds known signatures {types}"
            )));
        }
        if !self.module.is_func_type(signature) {
            return Err(self.malformed(format!(
                "call_indirect's signature index {signature} does not reference a function signature"
            )));
        }
        if !self.module.tables[table as usize].element_type.is_func() {
            return Err(self.malformed("call_indirect is only valid when a table has type funcref"));
        }
        Ok((signature, table))
    }

    /// The `memarg` of a load or store. The messages differ between reachable
    /// and unreachable code, which `reachable` selects.
    fn memarg(&mut self, op: &MemoryOp, reachable: bool) -> Res<Ty> {
        let verb = if op.is_store { "store" } else { "load" };
        if self.module.memories.is_empty() {
            return Err(if reachable {
                self.invalid(format!("{verb} instruction without memory"))
            } else {
                self.malformed("load/store instruction without memory")
            });
        }
        let Some(mut alignment) = self.reader.parse_var_uint32() else {
            return Err(self.malformed(if reachable {
                format!("can't get {verb} alignment")
            } else {
                format!(
                    "can't get first immediate for {} in unreachable context",
                    op.name
                )
            }));
        };
        if alignment >= 1 << 7 {
            return Err(
                self.malformed(format!("byte alignment immediate {alignment} is too large"))
            );
        }
        let has_memory_index = alignment & (1 << 6) != 0;
        alignment &= 0b11_1111;
        let memory = if has_memory_index {
            self.memory_index()?
        } else {
            0
        };
        if alignment > op.log2_alignment {
            return Err(self.malformed(if reachable {
                format!(
                    "byte alignment {} exceeds {verb}'s natural alignment {}",
                    1u64 << alignment,
                    1u64 << op.log2_alignment
                )
            } else {
                format!(
                    "byte alignment {} exceeds {}'s natural alignment {}",
                    1u64 << alignment,
                    op.name,
                    1u64 << op.log2_alignment
                )
            }));
        }
        self.memory_offset(memory)?;
        Ok(self.memory_address(memory))
    }

    /// The offset of a `memarg`: a `u64` whatever the memory, whose value an
    /// `i32` memory restricts.
    fn memory_offset(&mut self, memory: u32) -> Res<()> {
        let offset = self
            .reader
            .parse_var_uint64()
            .ok_or_else(|| self.malformed("can't get memory offset"))?;
        if self.memory_address(memory) == Ty::I32 && offset > u64::from(u32::MAX) {
            return Err(self.invalid(format!(
                "memory offset {offset} is out of range for an i32 memory"
            )));
        }
        Ok(())
    }

    /// The immediates of `select` with a type: the vector of one result type.
    fn annotated_select_type(&mut self) -> Res<Ty> {
        let count = self.var_u32("select can't parse the size of annotation vector")?;
        if count != 1 {
            return Err(self.malformed("select invalid result arity for"));
        }
        self.value_type()
            .ok_or_else(|| self.malformed("select can't parse annotations"))
    }

    // ----- types -----

    /// A value type, as in a local declaration or `select`'s annotation.
    fn value_type(&mut self) -> Option<Ty> {
        let module = self.module;
        types::read_value_type(&mut self.reader, |index| module.heap_type(index))
    }

    /// A block type: nothing, one value type, or a function type index.
    fn block_signature(&mut self) -> Option<Sig> {
        if let Some(kind) = self.reader.peek_int7() {
            if kind == -64 {
                let _ = self.reader.parse_int7();
                return Some(Sig::Void);
            }
            // Disabled, the byte of `v128` is not consumed: the engine
            // reports the offset before it.
            if kind == -5 && !crate::wasm::simd_enabled() {
                return None;
            }
            if types::begins_value_type(kind) {
                return self.value_type().map(Sig::Value);
            }
        }
        let index = self.reader.parse_var_int64()?;
        let index = usize::try_from(index).ok()?;
        self.module
            .is_func_type(u32::try_from(index).ok()?)
            .then_some(Sig::Type(index))
    }

    /// Reads a block type, failing with `message` when it is malformed.
    fn block_type(&mut self, message: &str) -> Res<Sig> {
        self.block_signature()
            .ok_or_else(|| self.malformed(message))
    }

    // ----- block checks -----

    /// Checks the parameters of a block about to be entered, and widens them to
    /// the declared types.
    fn check_arguments_and_widen(&mut self, sig: Sig) -> Res<()> {
        let count = self.param_count(sig);
        let available = self.stack.len() - self.begin;
        if available < count {
            return Err(self.invalid(format!(
                "Too few values on stack for block. Block expects {count}, but only {available} were present. Block has signature: {}",
                self.describe_sig(sig)
            )));
        }
        let offset = self.stack.len() - count;
        for i in 0..count {
            let expected = self.param(sig, i);
            let actual = self.stack[offset + i];
            if !actual.is_subtype_of(expected, &self.module.type_defs) {
                return Err(self.invalid(format!(
                    "Block expects the argument at index {i} to be {} but argument has type {}",
                    expected.describe(),
                    actual.describe()
                )));
            }
            self.stack[offset + i] = expected;
        }
        Ok(())
    }

    /// Checks the values at the end of a block against its results, and widens
    /// them.
    fn check_results_and_widen(&mut self, sig: Sig) -> Res<()> {
        let count = self.result_count(sig);
        let available = self.stack.len() - self.begin;
        if count != available {
            return Err(self.invalid(format!(
                " block with type: {} returns: {count} but stack has: {available} values",
                self.describe_sig(sig)
            )));
        }
        for i in 0..count {
            let expected = self.result(sig, i);
            let actual = self.stack[self.begin + i];
            if !actual.is_subtype_of(expected, &self.module.type_defs) {
                return Err(self.invalid(format!(
                    "control flow returns with unexpected type. {} is not a {}",
                    actual.describe(),
                    expected.describe()
                )));
            }
            self.stack[self.begin + i] = expected;
        }
        Ok(())
    }

    /// Checks a branch to `control` (an index into the control stack).
    fn check_branch_target(&mut self, control: usize, conditional: bool) -> Res<()> {
        let arity = self.branch_arity(control);
        if arity == 0 {
            return Ok(());
        }
        let available = self.stack.len() - self.begin;
        if available < arity {
            let place = if self.controls[control].kind == Kind::TopLevel {
                "branch out of function"
            } else {
                "branch to block"
            };
            return Err(self.invalid(format!(
                "{place} on expression stack of size {available}, but block, {} expects {arity} values",
                self.describe_sig(self.controls[control].sig)
            )));
        }
        let offset = self.stack.len() - arity;
        for i in 0..arity {
            let expected = self.branch_type(control, i);
            let actual = self.stack[offset + i];
            if !actual.is_subtype_of(expected, &self.module.type_defs) {
                return Err(self.invalid(format!(
                    "branch's stack type is not a subtype of block's type branch target type. Stack value has type {} but branch target expects a value of {} at index {i}",
                    actual.describe(),
                    expected.describe()
                )));
            }
            if conditional {
                self.stack[offset + i] = expected;
            }
        }
        Ok(())
    }

    /// The engine's interpreter records how many values a taken branch drops
    /// in sixteen bits, and refuses a module that needs more.
    fn check_discard(&self, control: usize) -> Res<()> {
        let arity = self.branch_arity(control);
        let dropped = self
            .stack
            .len()
            .saturating_sub(self.controls[control].begin)
            .saturating_sub(arity);
        if dropped > usize::from(u16::MAX) {
            let mut error = self.invalid(format!(
                "Branch target would discard too many stack values: {dropped} max: {}",
                u16::MAX
            ));
            error.kind = ErrorKind::Compile;
            return Err(error);
        }
        Ok(())
    }

    /// Closes the innermost block: its results must be on the stack.
    fn end_block_and_check_results(&mut self, control: &Control) -> Res<()> {
        self.check_results_and_widen(control.sig)?;
        self.begin = self.controls.last().map_or(0, |parent| parent.begin);
        Ok(())
    }

    // ----- the function -----

    pub(super) fn run(mut self) -> Result<(), Error> {
        self.parse_locals()?;
        loop {
            let flow = if self.unreachable_blocks > 0 {
                self.step_unreachable()?
            } else {
                self.step()?
            };
            match flow {
                Flow::Next => {}
                Flow::Unreachable => self.unreachable_blocks = 1,
                Flow::Done => break,
            }
            if self.controls.is_empty() {
                break;
            }
        }
        if !self.reader.at_end() {
            return Err(self.malformed("function body size doesn't match the expected size"));
        }
        Ok(())
    }

    fn run_constant(mut self) -> Result<usize, ConstantError> {
        const REFUSED: &str = "Invalid instruction for constant expression";
        // `nop` reaches no handler, so it is only reported at the end.
        let mut nop = false;
        loop {
            let mut ahead = self.reader;
            let opcode = ahead.parse_uint8();
            let immediate = ahead.parse_var_uint32();
            self.step().map_err(ConstantError::Parser)?;
            let at = self.reader.offset();
            match (opcode, immediate) {
                (Some(0x01), _) => nop = true,
                (Some(0x23), Some(index))
                    if self
                        .module
                        .globals
                        .get(index as usize)
                        .is_some_and(|global| global.ty.mutable) =>
                {
                    return Err(ConstantError::Instruction(
                        at,
                        format!("get_global import kind index {index} is mutable "),
                    ));
                }
                (Some(0x0b | 0x23 | 0x41..=0x44 | 0x6a..=0x6c | 0x7c..=0x7e | 0xd0 | 0xd2), _)
                | (Some(0xfb), Some(0 | 1 | 6..=8 | 0x1a..=0x1c))
                | (Some(0xfd), Some(0x0c)) => {}
                _ => return Err(ConstantError::Instruction(at, REFUSED.into())),
            }
            if self.controls.is_empty() {
                break;
            }
        }
        let length = self.reader.offset();
        if nop {
            return Err(ConstantError::Instruction(length, REFUSED.into()));
        }
        Ok(length)
    }

    fn parse_locals(&mut self) -> Res<()> {
        let Some(signature) = self.signature(match self.controls[0].sig {
            Sig::Type(index) => index,
            Sig::Void | Sig::Value(_) => 0,
        }) else {
            return Err(self.invalid("type signature was not a function signature"));
        };
        let groups = self.var_u32("can't get local groups count")?;
        self.locals.extend(signature.params.iter().copied());
        self.initialized.resize(self.locals.len(), true);
        let mut total = signature.params.len() as u64;
        for group in 0..groups {
            let count = self.var_u32(&format!(
                "can't get Function's number of locals in group {group}"
            ))?;
            total += u64::from(count);
            if total > MAX_FUNCTION_LOCALS as u64 {
                return Err(self.malformed(format!(
                    "Function's number of locals is too big {total} maximum {MAX_FUNCTION_LOCALS}"
                )));
            }
            let Some(ty) = self.value_type() else {
                return Err(
                    self.malformed(format!("can't get Function local's type in group {group}"))
                );
            };
            self.initialized.resize(total as usize, ty.is_defaultable());
            self.locals.extend(std::iter::repeat_n(ty, count as usize));
        }
        Ok(())
    }

    // ----- reachable code -----

    fn step(&mut self) -> Res<Flow> {
        let Some(op) = self.reader.parse_uint8() else {
            return Err(self.malformed("can't decode opcode"));
        };
        match op {
            0x00 => return Ok(Flow::Unreachable),
            0x01 => {}
            0x02 => self.block()?,
            0x03 => self.loop_()?,
            0x04 => self.if_()?,
            0x05 => self.else_()?,
            0x18 => {
                self.delegate()?;
                return self.end();
            }
            0x1f => self.try_table()?,
            0x06 => {
                self.context.legacy.set(true);
                let sig = self.block_type("can't get try's signature")?;
                self.check_arguments_and_widen(sig)?;
                self.enter(Kind::Try, sig);
            }
            0x07 | 0x19 => self.catch(op == 7, false)?,
            0x08 => {
                let sig = self.tag_signature()?;
                let count = self.param_count(sig);
                let available = self.stack.len() - self.begin;
                if count > available {
                    return Err(self.invalid(format!("Too few arguments on stack for the exception being thrown. The exception expects {count}, but only {available} were present. Exception has signature: {}",self.describe_sig(sig))));
                }
                for i in 0..count {
                    let expected = self.param(sig, count - 1 - i);
                    let actual = self.stack[self.stack.len() - 1 - i];
                    if !actual.is_subtype_of(expected, &self.module.type_defs) {
                        return Err(self.invalid(format!("The exception being thrown expects the argument at index {i} to be {} but argument has type {}",expected.describe(),actual.describe())));
                    }
                }
                self.stack.truncate(self.stack.len() - count);
                return Ok(Flow::Unreachable);
            }
            0x09 => {
                self.rethrow()?;
                return Ok(Flow::Unreachable);
            }
            0x0a => {
                if !self
                    .pop("exception reference")?
                    .is_subtype_of(Ty::ExnRef, &self.module.type_defs)
                {
                    return Err(self.invalid("throw_ref expected an exception reference"));
                }
                return Ok(Flow::Unreachable);
            }
            0x0b => return self.end(),
            0x0c | 0x0d => return self.branch(op == 0x0d),
            0x0e => {
                self.br_table()?;
                return Ok(Flow::Unreachable);
            }
            0x0f => {
                self.check_branch_target(0, false)?;
                return Ok(Flow::Unreachable);
            }
            0x10 => self.call()?,
            0x11 => self.call_indirect()?,
            0x12 => return self.return_call(),
            0x13 => return self.return_call_indirect(),
            0x14 => self.call_ref()?,
            0x15 => return self.return_call_ref(),
            0x1a => {
                self.pop("can't drop on empty stack")?;
            }
            0x1b => self.select()?,
            0x1c => self.annotated_select()?,
            0x20 => {
                let index = self.local_index()?;
                if !self.initialized[index as usize] {
                    return Err(self.invalid(format!(
                        "non-defaultable function local {index} is accessed before initialization"
                    )));
                }
                self.push(self.locals[index as usize]);
            }
            0x21 => self.set_local()?,
            0x22 => self.tee_local()?,
            0x23 => {
                let index = self.global_index()?;
                self.push(self.module.globals[index as usize].ty.precise);
            }
            0x24 => self.set_global()?,
            0x25 => self.table_get()?,
            0x26 => self.table_set()?,
            0x28..=0x3e => self.memory_access(op)?,
            0x3f => self.memory_size()?,
            0x40 => self.memory_grow()?,
            0x41 => {
                if self.reader.parse_var_int32().is_none() {
                    return Err(self.malformed("can't parse 32-bit constant"));
                }
                self.push(Ty::I32);
            }
            0x42 => {
                if self.reader.parse_var_int64().is_none() {
                    return Err(self.malformed("can't parse 64-bit constant"));
                }
                self.push(Ty::I64);
            }
            0x43 => {
                if self.reader.parse_uint32().is_none() {
                    return Err(self.malformed("can't parse 32-bit floating-point constant"));
                }
                self.push(Ty::F32);
            }
            0x44 => {
                if self.reader.parse_uint64().is_none() {
                    return Err(self.malformed("can't parse 64-bit floating-point constant"));
                }
                self.push(Ty::F64);
            }
            0xd0 => self.ref_null()?,
            0xd1 => self.ref_is_null()?,
            0xd2 => self.ref_func()?,
            0xd4..=0xd6 => self.refine_reference(op)?,
            0xd3 => self.ref_eq()?,
            0xfb => self.gc()?,
            0xfc => self.extended()?,
            0xfd => self.simd(true)?,
            0xfe => self.atomic(true)?,
            _ => {
                if let Some(numeric) = opcodes::numeric(op) {
                    self.numeric(numeric)?;
                } else {
                    return Err(self.malformed(format!("invalid opcode {op}")));
                }
            }
        }
        Ok(Flow::Next)
    }

    fn numeric(&mut self, op: &opcodes::NumericOp) -> Res<()> {
        match op.rhs {
            Some(rhs) => {
                let available = self.stack.len() - self.begin;
                if available == 0 {
                    return Err(self.malformed("can't pop empty stack in binary right"));
                }
                if available < 2 {
                    return Err(self.malformed("can't pop empty stack in binary left"));
                }
                let right = self.stack[self.stack.len() - 1];
                let left = self.stack[self.stack.len() - 2];
                if left != num_type(op.lhs) {
                    return Err(self.invalid(format!("{} left value type mismatch", op.name)));
                }
                if right != num_type(rhs) {
                    return Err(self.invalid(format!("{} right value type mismatch", op.name)));
                }
                self.stack.truncate(self.stack.len() - 2);
            }
            None => {
                if self.stack.len() == self.begin {
                    return Err(self.malformed("can't pop empty stack in unary"));
                }
                if self.stack[self.stack.len() - 1] != num_type(op.lhs) {
                    return Err(self.invalid(format!("{} value type mismatch", op.name)));
                }
                self.stack.pop();
            }
        }
        self.push(num_type(op.result));
        Ok(())
    }

    /// Catch labels are relative to the enclosing control, before the
    /// try_table block is opened. No target vector is needed to validate.
    /// `rethrow`, in reachable code or not: the engine resolves the depth
    /// against the blocks it holds and requires a catch there.
    fn rethrow(&mut self) -> Res<()> {
        let depth = self.branch_target(0)? as usize;
        if !matches!(
            self.controls[self.controls.len() - 1 - depth].kind,
            Kind::Catch | Kind::CatchAll
        ) {
            return Err(self.invalid("rethrow doesn't refer to a catch block"));
        }
        Ok(())
    }

    /// `try_table` in unreachable code: the immediates are read, the targets
    /// are not checked, and the engine words each failure differently.
    fn dead_try_table(&mut self) -> Res<()> {
        self.block_type("can't get try_table's signature in unreachable context")?;
        let count = self.var_u32(
            "can't get the number of catch statements for try_table in unreachable context",
        )?;
        for _ in 0..count {
            let op = self.reader.parse_uint8().ok_or_else(|| {
                self.malformed("can't get catch opcode for try_table in unreachable context")
            })?;
            if op > 3 {
                return Err(
                    self.malformed("invalid catch opcode for try_table in unreachable context")
                );
            }
            if op < 2 && self.tag_signature().is_err() {
                return Err(
                    self.malformed("invalid exception tag for try_table in unreachable context")
                );
            }
            self.var_u32("invalid destination label for try_table in unreachable context")?;
        }
        self.unreachable_blocks += 1;
        Ok(())
    }

    fn try_table(&mut self) -> Res<()> {
        self.context.modern.set(true);
        let sig = self.block_type("can't get try_table's signature")?;
        self.check_arguments_and_widen(sig)?;
        let count = self.var_u32("can't get the number of catch statements for try_table")?;
        if count == u32::MAX {
            return Err(self.malformed(format!(
                "try_table's number of catch targets is too big {count}"
            )));
        }
        for i in 0..count {
            let op = self.reader.parse_uint8().ok_or_else(|| {
                self.malformed(format!("can't read opcode of try_table catch at index {i}"))
            })?;
            let tag =
                match op {
                    0 | 1 => Some(self.tag_signature().map_err(|_| {
                        self.malformed(format!("can't read tag of try_table catch at index {i}"))
                    })?),
                    2 | 3 => None,
                    _ => return Err(self.malformed(format!(
                        "invalid opcode of try_table catch at index {i},  opcode {op} is invalid"
                    ))),
                };
            let label = self.var_u32("can't read label of try_table catch")? as usize;
            let size = self.controls.len() + self.unreachable_blocks.saturating_sub(1) as usize;
            if label >= size {
                return Err(self.malformed(format!(
                    "try_table's catch target {label} exceeds control stack size {size}"
                )));
            }
            {
                let dest = size - 1 - label;
                let by_ref = matches!(op, 1 | 3);
                let payload = tag.map_or(0, |s| self.param_count(s));
                if payload + usize::from(by_ref) != self.branch_arity(dest) {
                    return Err(self.invalid("try_table target arity mismatch"));
                }
                if by_ref
                    && !Ty::NonNullExnRef
                        .is_subtype_of(self.branch_type(dest, payload), &self.module.type_defs)
                {
                    return Err(self.invalid("try_table target type mismatch"));
                }
                if let Some(tag) = tag {
                    for n in 0..self.param_count(tag) {
                        if !self
                            .param(tag, n)
                            .is_subtype_of(self.branch_type(dest, n), &self.module.type_defs)
                        {
                            return Err(self.invalid("try_table target type mismatch"));
                        }
                    }
                }
            }
        }
        self.enter(Kind::Block, sig);
        Ok(())
    }

    // A delegate closes its own try. The label is relative to its parent.
    fn delegate(&mut self) -> Res<()> {
        if self.controls.len() == 1 {
            return Err(self.malformed("can't use delegate at the top-level of a function"));
        }
        let target = self.var_u32("can't get delegate target")? as usize;
        let size = self.controls.len() - 1 + self.unreachable_blocks.saturating_sub(1) as usize;
        if target >= size {
            return Err(self.malformed(format!(
                "delegate target {target} exceeds control stack size {size}"
            )));
        }
        if self.unreachable_blocks <= 1 {
            if self.controls[size].kind != Kind::Try {
                return Err(self.invalid("delegate isn't associated to a try"));
            }
            if !matches!(
                self.controls[size - 1 - target].kind,
                Kind::Try | Kind::TopLevel
            ) {
                return Err(self.invalid("delegate target isn't a try or the top level block"));
            }
        }
        Ok(())
    }

    fn tag_signature(&mut self) -> Res<Sig> {
        let index = self.var_u32("can't parse exception index")? as usize;
        let tags = &self.module.tag_types;
        let Some(&ty) = tags.get(index) else {
            return Err(self.invalid(format!(
                "exception index {index} is invalid, limit is {}",
                tags.len()
            )));
        };
        Ok(Sig::Type(ty as usize))
    }

    fn catch(&mut self, typed: bool, dead: bool) -> Res<()> {
        if !dead && self.controls.len() == 1 {
            return Err(self.malformed("can't use catch block at the top-level of a function"));
        }
        let tag = typed.then(|| self.tag_signature()).transpose()?;
        if self.unreachable_blocks > 1 {
            return Ok(());
        }
        let top = self.controls.len() - 1;
        if !matches!(self.controls[top].kind, Kind::Try | Kind::Catch) {
            return Err(self.invalid("catch block isn't associated to a try"));
        }
        if !dead {
            self.check_results_and_widen(self.controls[top].sig)?;
        }
        self.unreachable_blocks = 0;
        self.stack.truncate(self.begin);
        self.restore_locals(self.controls[top].initialized_at_entry);
        self.controls[top].kind = if let Some(sig) = tag {
            self.push_parameters(sig);
            Kind::Catch
        } else {
            Kind::CatchAll
        };
        Ok(())
    }

    fn block(&mut self) -> Res<()> {
        let sig = self.block_type("can't get block's signature")?;
        self.check_arguments_and_widen(sig)?;
        self.enter(Kind::Block, sig);
        Ok(())
    }

    fn loop_(&mut self) -> Res<()> {
        let sig = self.block_type("can't get loop's signature")?;
        self.check_arguments_and_widen(sig)?;
        self.enter(Kind::Loop, sig);
        Ok(())
    }

    fn if_(&mut self) -> Res<()> {
        let sig = self.block_type("can't get if's signature")?;
        let condition = self.pop("if condition")?;
        if condition != Ty::I32 {
            return Err(self.invalid(format!(
                "if condition must be i32, got {}",
                condition.describe()
            )));
        }
        self.check_arguments_and_widen(sig)?;
        self.enter(Kind::If, sig);
        Ok(())
    }

    /// Pushes a block's parameter types: what the `else` branch of an `if`
    /// starts from, since the parameters were widened to these types when the
    /// `if` was entered.
    fn push_parameters(&mut self, sig: Sig) {
        for i in 0..self.param_count(sig) {
            self.push(self.param(sig, i));
        }
    }

    /// Opens a block whose parameters are the top of the operand stack.
    fn enter(&mut self, kind: Kind, sig: Sig) {
        let begin = self.stack.len() - self.param_count(sig);
        self.controls.push(Control {
            kind,
            sig,
            begin,
            initialized_at_entry: self.first_writes.len(),
        });
        self.begin = begin;
    }

    fn else_(&mut self) -> Res<()> {
        if self.controls.len() == 1 {
            return Err(self.malformed("can't use else block at the top-level of a function"));
        }
        let top = self.controls.len() - 1;
        if self.controls[top].kind != Kind::If {
            return Err(self.invalid("else block isn't associated to an if"));
        }
        self.check_results_and_widen(self.controls[top].sig)?;
        self.stack.truncate(self.begin);
        self.push_parameters(self.controls[top].sig);
        self.restore_locals(self.controls[top].initialized_at_entry);
        self.controls[top].kind = Kind::Else;
        Ok(())
    }

    fn end(&mut self) -> Res<Flow> {
        let Some(control) = self.controls.pop() else {
            return Err(self.malformed("can't decode opcode"));
        };
        self.restore_locals(control.initialized_at_entry);
        if control.kind == Kind::If {
            self.check_results_and_widen(control.sig)?;
            self.stack.truncate(self.begin);
            self.push_parameters(control.sig);
        }
        self.end_block_and_check_results(&control)?;
        if self.controls.is_empty() {
            Ok(Flow::Done)
        } else {
            Ok(Flow::Next)
        }
    }

    fn branch(&mut self, is_br_if: bool) -> Res<Flow> {
        let target = self.branch_target(0)?;
        if is_br_if {
            let condition = self.pop("br / br_if condition")?;
            if condition != Ty::I32 {
                return Err(self.invalid(format!(
                    "conditional branch with non-i32 condition {}",
                    condition.describe()
                )));
            }
        }
        let control = self.controls.len() - 1 - target as usize;
        self.check_branch_target(control, is_br_if)?;
        self.check_discard(control)?;
        Ok(if is_br_if {
            Flow::Next
        } else {
            Flow::Unreachable
        })
    }

    fn br_table(&mut self) -> Res<()> {
        let count = self.var_u32("can't get the number of targets for br_table")?;
        if count == u32::MAX {
            return Err(self.malformed(format!("br_table's number of targets is too big {count}")));
        }
        if count > MAX_BR_TABLE_TARGETS {
            return Err(self.malformed(format!(
                "can't allocate memory for {count} br_table targets"
            )));
        }
        let size = self.controls.len();
        let targets_start = self.reader.offset();
        // The engine goes on reading targets after the first bad one and only
        // then reports it.
        let mut failure: Option<String> = None;
        for i in 0..count {
            match self.reader.parse_var_uint32() {
                None => {
                    failure.get_or_insert_with(|| format!("can't get {i}th target for br_table"));
                    if self.reader.at_end() {
                        break;
                    }
                }
                Some(target) if target as usize >= size => {
                    failure.get_or_insert_with(|| {
                        format!(
                            "br_table's {i}th target {target} exceeds control stack size {size}"
                        )
                    });
                }
                Some(_) => {}
            }
        }
        if let Some(message) = failure {
            return Err(self.malformed(message));
        }
        let default = self.var_u32("can't get default target for br_table")?;
        if default as usize >= size {
            return Err(self.malformed(format!(
                "br_table's default target {default} exceeds control stack size {size}"
            )));
        }
        let default = size - 1 - default as usize;
        let condition = self.pop("br_table condition")?;
        if condition != Ty::I32 {
            return Err(self.invalid(format!(
                "br_table with non-i32 condition {}",
                condition.describe()
            )));
        }
        // Read the targets again; they were all valid.
        let mut targets = Reader::new(self.reader.source().get(targets_start..).unwrap_or(&[]));
        for i in 0..count {
            let Some(target) = targets.parse_var_uint32() else {
                break;
            };
            let control = size - 1 - target as usize;
            let (expected, actual) = (self.branch_arity(default), self.branch_arity(control));
            if expected != actual {
                return Err(self.invalid(format!(
                    "br_table target type size mismatch. Default has size: {expected}but target: {i} has size: {actual}"
                )));
            }
            self.check_branch_target(control, false)?;
            self.check_discard(control)?;
        }
        self.check_branch_target(default, false)?;
        self.check_discard(default)
    }

    fn call(&mut self) -> Res<()> {
        let index = self.function_index()?;
        let type_index = self.module.function_types[index as usize] as usize;
        let sig = Sig::Type(type_index);
        let params = self.param_count(sig);
        let available = self.stack.len() - self.begin;
        if params > available {
            return Err(self.malformed(format!(
                "call function index {index} has {params} arguments, but the expression stack currently holds {available} values"
            )));
        }
        let first = self.stack.len() - params;
        for i in 0..params {
            let actual = self.stack[self.stack.len() - 1 - i];
            let expected = self.param(sig, params - i - 1);
            if !actual.is_subtype_of(expected, &self.module.type_defs) {
                return Err(self.invalid(format!(
                    "argument type mismatch in call, got {}, expected {}",
                    actual.describe(),
                    expected.describe()
                )));
            }
        }
        self.stack.truncate(first);
        for i in 0..self.result_count(sig) {
            self.push(self.result(sig, i));
        }
        Ok(())
    }

    /// The direct tail call, opcode `0x12`: WebKit's `parseCallBody<true>`.
    /// Arguments are checked exactly as for `call`; then the callee's results
    /// must match the enclosing *function's* signature (the engine's
    /// `m_signature`, not the innermost block's). No results are pushed and
    /// the following code is unreachable.
    fn return_call(&mut self) -> Res<Flow> {
        self.require(Feature::TailCalls, "wasm tail calls are not enabled")?;
        let index = self.function_index()?;
        let callee = Sig::Type(self.module.function_types[index as usize] as usize);
        let params = self.param_count(callee);
        let available = self.stack.len() - self.begin;
        if params > available {
            return Err(self.malformed(format!(
                "call function index {index} has {params} arguments, but the expression stack currently holds {available} values"
            )));
        }
        for i in 0..params {
            let actual = self.stack[self.stack.len() - 1 - i];
            let expected = self.param(callee, params - i - 1);
            if !actual.is_subtype_of(expected, &self.module.type_defs) {
                return Err(self.invalid(format!(
                    "argument type mismatch in call, got {}, expected {}",
                    actual.describe(),
                    expected.describe()
                )));
            }
        }
        self.stack.truncate(self.stack.len() - params);

        let caller = self.controls[0].sig;
        let callee_returns = self.result_count(callee);
        let caller_returns = self.result_count(caller);
        if callee_returns != caller_returns {
            return Err(self.malformed(format!(
                "tail call function index {index} with return count {callee_returns}, but the caller's signature has {caller_returns} return values"
            )));
        }
        for i in 0..callee_returns {
            let expected = self.result(caller, i);
            let actual = self.result(callee, i);
            if !actual.is_subtype_of(expected, &self.module.type_defs) {
                return Err(self.invalid(format!(
                    "tail call function index {index} return type mismatch: expected {}, got {}",
                    expected.describe(),
                    actual.describe()
                )));
            }
        }
        Ok(Flow::Unreachable)
    }

    /// Pops the table index and the arguments of an indirect call, checking
    /// them against `callee`. Both `call_indirect` and `return_call_indirect`
    /// go through WebKit's `parseCallIndirectBody`, so both report these
    /// failures as `call_indirect`.
    fn check_indirect_arguments(&mut self, callee: Sig, table: u32) -> Res<()> {
        let arguments = self.param_count(callee) + 1;
        let available = self.stack.len() - self.begin;
        if arguments > available {
            return Err(self.malformed(format!(
                "call_indirect expects {arguments} arguments, but the expression stack currently holds {available} values"
            )));
        }
        let index = self.stack[self.stack.len() - 1];
        let address = self.table_address(table);
        if index != address {
            return Err(self.invalid(format!(
                "call_indirect index to type {} expected {}",
                index.kind(),
                address.kind()
            )));
        }
        for i in 1..arguments {
            let actual = self.stack[self.stack.len() - 1 - i];
            let expected = self.param(callee, arguments - i - 1);
            if !actual.is_subtype_of(expected, &self.module.type_defs) {
                return Err(self.invalid(format!(
                    "argument type mismatch in call_indirect, got {}, expected {}",
                    actual.describe(),
                    expected.describe()
                )));
            }
        }
        self.stack.truncate(self.stack.len() - arguments);
        Ok(())
    }

    fn call_indirect(&mut self) -> Res<()> {
        let (signature, table) = self.call_indirect_immediates()?;
        let sig = Sig::Type(signature as usize);
        self.check_indirect_arguments(sig, table)?;
        for i in 0..self.result_count(sig) {
            self.push(self.result(sig, i));
        }
        Ok(())
    }

    /// The indirect tail call, opcode `0x13`: WebKit's
    /// `parseCallIndirectBody<true>`. The table and signature immediates and
    /// the operands are checked as for `call_indirect`; then the callee's
    /// results must match the enclosing function's, no values are pushed and
    /// the following code is unreachable.
    fn return_call_indirect(&mut self) -> Res<Flow> {
        self.require(Feature::TailCalls, "wasm tail calls are not enabled")?;
        let (signature, table) = self.call_indirect_immediates()?;
        let callee = Sig::Type(signature as usize);
        self.check_indirect_arguments(callee, table)?;
        self.check_tail_results(callee, "indirect")?;
        Ok(Flow::Unreachable)
    }

    /// Checks the callee operand and the arguments of `call_ref` and
    /// `return_call_ref`, both of which WebKit parses with
    /// `parseCallRefBody`. `signature` has already been bounds-checked; the
    /// callee must be a non-null function reference of exactly that type. The
    /// callee and arguments are popped and the callee's signature returned.
    ///
    /// `ref.func` records the callee's canonical type index in
    /// [`Ty::NonNullFuncRef`], so the callee check is that index equalling the
    /// signature's canonical index. Every type in a module this parser accepts
    /// is a function type, so the engine's `RTTKind::Function` check cannot
    /// fail here.
    fn check_ref_arguments(&mut self, signature: u32) -> Res<Sig> {
        if self.stack.len() == self.begin {
            return Err(self.malformed("can't call_ref on empty expression stack"));
        }
        let callee = Sig::Type(signature as usize);
        let canonical = self.canonical_type(signature as usize);
        let value = self.stack[self.stack.len() - 1];
        // The operand type expected by the engine is `(ref null $t)`: a
        // non-null reference to that type is a subtype of it, and a nullable
        // one matches it (a null traps at run time).
        if !value.is_subtype_of(Ty::NullableFuncRef(canonical), &self.module.type_defs) {
            // The engine's `typeToStringModuleRelative` prints the expected
            // `(ref null <func:type>)`, naming the canonical type section index.
            return Err(self.invalid(format!(
                "invalid type for call_ref value, expected (ref null <func:{canonical}>) got {}",
                value.describe()
            )));
        }
        let arguments = self.param_count(callee) + 1;
        let available = self.stack.len() - self.begin;
        if arguments > available {
            return Err(self.malformed(format!(
                "call_ref expects {arguments} arguments, but the expression stack currently holds {available} values"
            )));
        }
        for i in 1..arguments {
            let actual = self.stack[self.stack.len() - 1 - i];
            let expected = self.param(callee, arguments - i - 1);
            if !actual.is_subtype_of(expected, &self.module.type_defs) {
                return Err(self.invalid(format!(
                    "argument type mismatch in call_ref, got {}, expected {}",
                    actual.describe(),
                    expected.describe()
                )));
            }
        }
        self.stack.truncate(self.stack.len() - arguments);
        Ok(callee)
    }

    /// The reference call, opcode `0x14`: WebKit's `parseCallRefBody<false>`.
    /// The signature index must be in range and the callee operand a non-null
    /// function reference of that type; the arguments are checked and the
    /// callee's results are pushed.
    fn call_ref(&mut self) -> Res<()> {
        let signature = self.ref_signature_index()?;
        let callee = self.check_ref_arguments(signature)?;
        for i in 0..self.result_count(callee) {
            self.push(self.result(callee, i));
        }
        Ok(())
    }

    /// The reference tail call, opcode `0x15`: WebKit's
    /// `parseCallRefBody<true>`. It shares the immediate, callee and argument
    /// checks with `call_ref`; then the callee's results must match the
    /// enclosing function's. No values are pushed and the following code is
    /// unreachable.
    fn return_call_ref(&mut self) -> Res<Flow> {
        self.require(Feature::TailCalls, "wasm tail calls are not enabled")?;
        let signature = self.ref_signature_index()?;
        let callee = self.check_ref_arguments(signature)?;
        self.check_tail_results(callee, "ref")?;
        Ok(Flow::Unreachable)
    }

    /// Reads and bounds-checks the signature index of `call_ref` and
    /// `return_call_ref`.
    fn ref_signature_index(&mut self) -> Res<u32> {
        let signature = self.var_u32("can't get call_ref's signature index")?;
        if signature as usize >= self.module.type_defs.len() {
            return Err(self.invalid(format!("call_ref index {signature} is out of bounds")));
        }
        if !self.module.is_func_type(signature) {
            return Err(self.invalid(format!(
                "invalid type index (not a function signature) for call_ref, got {signature}"
            )));
        }
        Ok(signature)
    }

    /// Checks a tail callee's results against the enclosing function's
    /// signature. `what` is `indirect` or `ref` for the type mismatch message;
    /// WebKit's return count message says `indirect` for both.
    fn check_tail_results(&self, callee: Sig, what: &str) -> Res<()> {
        let caller = self.controls[0].sig;
        let callee_returns = self.result_count(callee);
        let caller_returns = self.result_count(caller);
        if callee_returns != caller_returns {
            return Err(self.malformed(format!(
                "tail call indirect function with return count {callee_returns}_s, but the caller's signature has {caller_returns} return values"
            )));
        }
        for i in 0..callee_returns {
            let expected = self.result(caller, i);
            let actual = self.result(callee, i);
            if !actual.is_subtype_of(expected, &self.module.type_defs) {
                return Err(self.invalid(format!(
                    "tail call {what} return type mismatch: expected {}, got {}",
                    expected.describe(),
                    actual.describe()
                )));
            }
        }
        Ok(())
    }

    fn select(&mut self) -> Res<()> {
        let condition = self.peek(1, "select condition")?;
        let zero = self.peek(2, "select zero")?;
        let non_zero = self.peek(3, "select non-zero")?;
        if non_zero.is_ref() || zero.is_ref() {
            return Err(self.malformed("can't use ref-types with unannotated select"));
        }
        if condition != Ty::I32 {
            return Err(self.invalid(format!(
                "select condition must be i32, got {}",
                condition.describe()
            )));
        }
        if non_zero != zero {
            return Err(self.invalid(format!(
                "select result types must match, got {} and {}",
                non_zero.describe(),
                zero.describe()
            )));
        }
        self.stack.truncate(self.stack.len() - 3);
        self.push(zero);
        Ok(())
    }

    fn annotated_select(&mut self) -> Res<()> {
        let target = self.annotated_select_type()?;
        let condition = self.pop("select condition")?;
        let zero = self.pop("select zero")?;
        let non_zero = self.pop("select non-zero")?;
        if condition != Ty::I32 {
            return Err(self.invalid(format!(
                "select condition must be i32, got {}",
                condition.describe()
            )));
        }
        for value in [non_zero, zero] {
            if !value.is_subtype_of(target, &self.module.type_defs) {
                return Err(self.invalid(format!(
                    "select result types must match, got {} and {}",
                    value.describe(),
                    target.describe()
                )));
            }
        }
        self.push(target);
        Ok(())
    }

    fn restore_locals(&mut self, height: usize) {
        for index in self.first_writes.drain(height..) {
            self.initialized[index] = false;
        }
    }

    fn initialize(&mut self, index: u32) {
        let i = index as usize;
        if !self.initialized[i] {
            self.initialized[i] = true;
            self.first_writes.push(i);
        }
    }

    fn set_local(&mut self) -> Res<()> {
        let index = self.local_index()?;
        let value = self.pop("set_local")?;
        let local = self.locals[index as usize];
        if !value.is_subtype_of(local, &self.module.type_defs) {
            return Err(self.invalid(format!(
                "set_local to type {} expected {}",
                value.describe(),
                local.describe()
            )));
        }
        self.initialize(index);
        Ok(())
    }

    fn tee_local(&mut self) -> Res<()> {
        let index = self.local_index()?;
        if self.stack.len() == self.begin {
            return Err(self.malformed("can't tee_local on empty expression stack"));
        }
        let value = self.stack.pop().unwrap_or(Ty::I32);
        let local = self.locals[index as usize];
        if !value.is_subtype_of(local, &self.module.type_defs) {
            return Err(self.invalid(format!(
                "set_local to type {} expected {}",
                value.describe(),
                local.describe()
            )));
        }
        self.initialize(index);
        self.push(local);
        Ok(())
    }

    fn set_global(&mut self) -> Res<()> {
        let index = self.global_index()?;
        let global = self.module.globals[index as usize].ty;
        if !global.mutable {
            return Err(self.invalid(format!("set_global {index} is immutable")));
        }
        let value = self.pop("set_global value")?;
        let ty = global.precise;
        if !value.is_subtype_of(ty, &self.module.type_defs) {
            return Err(self.invalid(format!(
                "set_global {index} with type {} with a variable of type {}",
                ty.kind(),
                value.kind()
            )));
        }
        Ok(())
    }

    fn table_element(&self, table: u32) -> Ty {
        self.module.tables[table as usize].element_type
    }

    fn table_get(&mut self) -> Res<()> {
        let table = self.table_index()?;
        let index = self.pop("table.get")?;
        let address = self.table_address(table);
        if index != address {
            return Err(self.invalid(format!(
                "table.get index to type {} expected {}",
                index.describe(),
                address.describe()
            )));
        }
        self.push(self.table_element(table));
        Ok(())
    }

    fn table_set(&mut self) -> Res<()> {
        let table = self.table_index()?;
        let value = self.pop("table.set")?;
        let index = self.pop("table.set")?;
        let address = self.table_address(table);
        if index != address {
            return Err(self.invalid(format!(
                "table.set index to type {} expected {}",
                index.describe(),
                address.describe()
            )));
        }
        let element = self.table_element(table);
        if !value.is_subtype_of(element, &self.module.type_defs) {
            return Err(self.invalid(format!(
                "table.set value to type {} expected {}",
                value.describe(),
                element.describe()
            )));
        }
        Ok(())
    }

    fn memory_access(&mut self, op: u8) -> Res<()> {
        let Some(access) = opcodes::memory(op) else {
            return Err(self.malformed(format!("invalid opcode {op}")));
        };
        let address = self.memarg(access, true)?;
        let value_type = num_type(access.value);
        if access.is_store {
            let value = self.pop("store value")?;
            let pointer = self.pop("store pointer")?;
            if pointer != address {
                return Err(self.invalid(format!("{} pointer type mismatch", access.name)));
            }
            if value != value_type {
                return Err(self.invalid(format!("{} value type mismatch", access.name)));
            }
        } else {
            let pointer = self.pop("load pointer")?;
            if pointer != address {
                return Err(self.invalid(format!("{} pointer type mismatch", access.name)));
            }
            self.push(value_type);
        }
        Ok(())
    }

    fn memory_size(&mut self) -> Res<()> {
        if self.module.memories.is_empty() {
            return Err(
                self.malformed("current_memory is only valid if a memory is defined or imported")
            );
        }
        let memory = self.memory_index()?;
        self.push(self.memory_address(memory));
        Ok(())
    }

    fn memory_grow(&mut self) -> Res<()> {
        if self.module.memories.is_empty() {
            return Err(
                self.malformed("grow_memory is only valid if a memory is defined or imported")
            );
        }
        let memory = self.memory_index()?;
        let address = self.memory_address(memory);
        let name = if address == Ty::I64 { "i64" } else { "i32" };
        let delta = self.pop(&format!(
            "expect an {name} argument to grow_memory on the stack"
        ))?;
        if delta != address {
            return Err(self.invalid(format!(
                "grow_memory with non-{name} delta argument has type: {}",
                delta.describe()
            )));
        }
        self.push(address);
        Ok(())
    }

    /// The type operand of `ref.null`.
    fn ref_null_type(&mut self) -> Option<Ty> {
        let module = self.module;
        let heap = types::read_heap_type(&mut self.reader, |index| module.heap_type(index))?;
        Some(Ty::reference(true, heap))
    }

    fn ref_null(&mut self) -> Res<()> {
        let ty = self.ref_null_type().ok_or_else(|| {
            self.malformed("ref.null heaptype must be funcref, externref or type_idx")
        })?;
        self.push(ty);
        Ok(())
    }

    fn refine_reference(&mut self, op: u8) -> Res<()> {
        let name = match op {
            0xd4 => "ref.as_non_null",
            0xd5 => "br_on_null",
            _ => "br_on_non_null",
        };
        let dest = if op == 0xd4 {
            None
        } else {
            Some(self.controls.len() - 1 - self.branch_target(0)? as usize)
        };
        let original = self.pop(name)?;
        let Some((_, heap)) = original.heap() else {
            return Err(self.invalid(format!(
                "{name} ref to type {} expected a reference type",
                original.describe()
            )));
        };
        let refined = match original {
            Ty::NoExnRef => Ty::NonNullExnRef,
            _ => Ty::reference(false, heap),
        };
        if let Some(target) = dest {
            // br_on_non_null carries the refined value only on the taken edge.
            if op == 0xd6 {
                self.push(refined);
            }
            self.check_branch_target(target, true)?;
            self.check_discard(target)?;
            if op == 0xd6 {
                self.stack.pop();
                return Ok(());
            }
        }
        self.push(refined);
        Ok(())
    }

    fn ref_is_null(&mut self) -> Res<()> {
        let value = self.peek(1, "ref.is_null")?;
        if !value.is_ref() {
            return Err(self.invalid(format!(
                "ref.is_null to type {} expected a reference type",
                value.describe()
            )));
        }
        self.stack.pop();
        self.push(Ty::I32);
        Ok(())
    }

    fn ref_func(&mut self) -> Res<()> {
        let index = match self.function_index() {
            Ok(index) => index,
            Err(_) => return Err(self.malformed("can't get index for ref.func")),
        };
        if !self.constant && !self.context.is_declared(index) {
            return Err(self.invalid(format!("ref.func index {index} isn't declared")));
        }
        let raw = self.module.function_types[index as usize] as usize;
        self.push(Ty::NonNullFuncRef(self.canonical_type(raw)));
        Ok(())
    }

    /// The instructions behind the `0xfc` prefix.
    fn extended(&mut self) -> Res<()> {
        let op = self.var_u32("can't parse 0xfc extended opcode")?;
        match op {
            0..=7 => {
                let (operand, result) = match op {
                    0 | 1 => (Ty::F32, Ty::I32),
                    2 | 3 => (Ty::F64, Ty::I32),
                    4 | 5 => (Ty::F32, Ty::I64),
                    _ => (Ty::F64, Ty::I64),
                };
                let value = self.pop("unary")?;
                if value != operand {
                    return Err(self.invalid(format!(
                        "trunc-saturated value type mismatch. Expected: {} but expression stack has {}",
                        operand.describe(),
                        value.describe()
                    )));
                }
                self.push(result);
            }
            8 => {
                // memory.init
                self.data_segment_index()?;
                let memory = self.memory_index()?;
                self.require_memory()?;
                self.pop_three(
                    "memory.init",
                    [
                        ("memory.init dst address", self.memory_address(memory)),
                        ("memory.init src address", Ty::I32),
                        ("memory.init length", Ty::I32),
                    ],
                )?;
            }
            9 => {
                self.data_segment_index()?;
            }
            10 => {
                // memory.copy
                let destination = self.memory_index()?;
                let source = self.memory_index()?;
                self.require_memory()?;
                let to = self.memory_address(destination);
                let from = self.memory_address(source);
                self.pop_three(
                    "memory.copy",
                    [
                        ("memory.copy dstAddress", to),
                        ("memory.copy targetValue", from),
                        ("memory.copy size", narrower(to, from)),
                    ],
                )?;
            }
            11 => {
                // memory.fill
                self.require_memory()?;
                let memory = self.memory_index()?;
                let address = self.memory_address(memory);
                self.pop_three(
                    "memory.fill",
                    [
                        ("memory.fill dstAddress", address),
                        ("memory.fill targetValue", Ty::I32),
                        ("memory.fill size", address),
                    ],
                )?;
            }
            12 => {
                // table.init
                let element = self.element_index()?;
                let table = self.table_index()?;
                let element_type = self.module.elements[element as usize].element_type;
                let table_type = self.table_element(table);
                if !element_type.is_subtype_of(table_type, &self.module.type_defs) {
                    return Err(self.invalid(format!(
                        "table.init requires table's type \"{}\" and element's type \"{}\" are the same",
                        table_type.describe(),
                        element_type.describe()
                    )));
                }
                self.pop_three(
                    "table.init",
                    [
                        ("table.init dst_offset", self.table_address(table)),
                        ("table.init src_offset", Ty::I32),
                        ("table.init length", Ty::I32),
                    ],
                )?;
            }
            13 => {
                self.element_index()?;
            }
            14 => {
                // table.copy
                let destination = self.var_u32("can't parse destination table index")?;
                self.check_table(destination)?;
                let source = self.var_u32("can't parse source table index")?;
                self.check_table(source)?;
                let source_type = self.table_element(source);
                let destination_type = self.table_element(destination);
                if !source_type.is_subtype_of(destination_type, &self.module.type_defs) {
                    return Err(self.invalid(format!(
                        "type mismatch at table.copy. got {} and {}",
                        source_type.describe(),
                        destination_type.describe()
                    )));
                }
                let to = self.table_address(destination);
                let from = self.table_address(source);
                self.pop_three(
                    "table.copy",
                    [
                        ("table.copy dst_offset", to),
                        ("table.copy src_offset", from),
                        ("table.copy length", narrower(to, from)),
                    ],
                )?;
            }
            15 => {
                // table.grow
                let table = self.table_index()?;
                let delta = self.pop("table.grow")?;
                let fill = self.pop("table.grow")?;
                let element = self.table_element(table);
                if !fill.is_subtype_of(element, &self.module.type_defs) {
                    return Err(self.invalid(format!(
                        "table.grow expects fill value of type {} got {}",
                        element.describe(),
                        fill.describe()
                    )));
                }
                let address = self.table_address(table);
                if delta != address {
                    let name = if address == Ty::I64 { "i64" } else { "i32" };
                    return Err(self.invalid(format!(
                        "table.grow expects an {name} delta value, got {}",
                        delta.describe()
                    )));
                }
                self.push(address);
            }
            16 => {
                let table = self.table_index()?;
                self.push(self.table_address(table));
            }
            17 => {
                // table.fill
                let table = self.table_index()?;
                let count = self.pop("table.fill")?;
                let fill = self.pop("table.fill")?;
                let offset = self.pop("table.fill")?;
                let element = self.table_element(table);
                if !fill.is_subtype_of(element, &self.module.type_defs) {
                    return Err(self.invalid(format!(
                        "table.fill expects fill value of type {} got {}",
                        element.describe(),
                        fill.describe()
                    )));
                }
                let address = self.table_address(table);
                if offset != address {
                    return Err(self.invalid(format!(
                        "table.fill expects an {} offset value, got {}",
                        address.describe(),
                        offset.describe()
                    )));
                }
                if count != address {
                    return Err(self.invalid(format!(
                        "table.fill expects an {} count value, got {}",
                        address.describe(),
                        count.describe()
                    )));
                }
            }
            19..=22 => self.wide_arithmetic(op)?,
            _ => return Err(self.malformed(format!("invalid 0xfc extended op {op}"))),
        }
        Ok(())
    }

    /// Fails as the engine does when the option that gates an instruction is
    /// off.
    fn require(&self, feature: Feature, message: &str) -> Res<()> {
        if feature.enabled() {
            Ok(())
        } else {
            Err(self.malformed(message))
        }
    }

    /// `i64.add128`, `i64.sub128`, `i64.mul_wide_s` and `i64.mul_wide_u`: two
    /// `i64` results, low half first.
    fn wide_arithmetic(&mut self, op: u32) -> Res<()> {
        self.require(
            Feature::WideArithmetic,
            "wasm wide arithmetic is not enabled",
        )?;
        let (name, operands): (&str, &[&str]) = if op < 21 {
            (
                "i64.add128/sub128",
                &["lhs_lo", "lhs_hi", "rhs_lo", "rhs_hi"],
            )
        } else {
            ("i64.mul_wide", &["lhs", "rhs"])
        };
        let mut values = Vec::with_capacity(operands.len());
        for _ in operands {
            values.push(self.pop(name)?);
        }
        for (operand, value) in operands.iter().zip(values.iter().rev()) {
            if *value != Ty::I64 {
                return Err(self.invalid(format!(
                    "{name} {operand} to type {} expected I64",
                    value.describe()
                )));
            }
        }
        self.push(Ty::I64);
        self.push(Ty::I64);
        Ok(())
    }

    fn require_memory(&self) -> Res<()> {
        if self.module.memories.is_empty() {
            return Err(self.invalid("memory must be present"));
        }
        Ok(())
    }

    /// Pops the three operands of a bulk memory or table instruction, the
    /// last one first. `operands` names them and their types from the deepest.
    fn pop_three(&mut self, instruction: &str, operands: [(&str, Ty); 3]) -> Res<()> {
        let third = self.pop(instruction)?;
        let second = self.pop(instruction)?;
        let first = self.pop(instruction)?;
        for (value, (name, expected)) in [first, second, third].into_iter().zip(operands) {
            if value != expected {
                return Err(self.invalid(format!(
                    "{name} to type {} expected {}",
                    value.describe(),
                    expected.describe()
                )));
            }
        }
        Ok(())
    }

    // ----- unreachable code -----

    fn step_unreachable(&mut self) -> Res<Flow> {
        let Some(op) = self.reader.parse_uint8() else {
            return Err(self.malformed("can't decode opcode"));
        };
        match op {
            0x00 | 0x01 | 0x0a | 0x0f | 0x1a | 0x1b | 0xd1 | 0xd4 => {}
            0x05 => self.else_unreachable()?,
            0x18 => {
                self.delegate()?;
                self.end_unreachable()?;
            }
            0x1f => self.dead_try_table()?,
            0x07 | 0x19 => self.catch(op == 7, true)?,
            0x08 => {
                self.tag_signature()?;
            }
            0x09 => self.rethrow()?,
            0x0b => self.end_unreachable()?,
            0x02..=0x04 | 0x06 => {
                self.unreachable_blocks += 1;
                let name = if op == 6 {
                    "Try"
                } else {
                    ["Block", "Loop", "If"][usize::from(op - 2)]
                };
                if self.block_signature().is_none() {
                    return Err(self.malformed(format!(
                        "can't get inline type for {name} in unreachable context"
                    )));
                }
            }
            0x0c | 0x0d | 0xd5 | 0xd6 => {
                self.branch_target(self.unreachable_blocks)?;
            }
            0x0e => self.br_table_unreachable()?,
            0x10 | 0x12 => {
                if op == 0x12 {
                    self.require(Feature::TailCalls, "wasm tail calls are not enabled")?;
                }
                self.function_index()?;
            }
            0x11 | 0x13 => {
                if op == 0x13 {
                    self.require(Feature::TailCalls, "wasm tail calls are not enabled")?;
                }
                self.call_indirect_immediates()?;
            }
            0x14 | 0x15 => {
                if op == 0x15 {
                    self.require(Feature::TailCalls, "wasm tail calls are not enabled")?;
                }
                self.var_u32("can't call_ref's signature index in unreachable context")?;
            }
            0x1c => {
                self.annotated_select_type()?;
            }
            0x20..=0x22 => {
                self.local_index()?;
            }
            0x23 | 0x24 => {
                self.global_index()?;
            }
            0x25 | 0x26 => {
                self.table_index()?;
            }
            0x28..=0x3e => {
                let Some(access) = opcodes::memory(op) else {
                    return Err(self.malformed(format!("invalid opcode {op}")));
                };
                self.memarg(access, false)?;
            }
            0x3f | 0x40 => {
                if self.module.memories.is_empty() {
                    return Err(self.malformed(
                        "grow_memory/current_memory is only valid if a memory is defined or imported",
                    ));
                }
                self.memory_index()?;
            }
            0x41 => {
                if self.reader.parse_var_int32().is_none() {
                    return Err(
                        self.malformed("can't get immediate for I32Const in unreachable context")
                    );
                }
            }
            0x42 => {
                if self.reader.parse_var_int64().is_none() {
                    return Err(
                        self.malformed("can't get immediate for I64Const in unreachable context")
                    );
                }
            }
            0x43 => {
                if self.reader.parse_uint32().is_none() {
                    return Err(self.malformed("can't parse 32-bit floating-point constant"));
                }
            }
            0x44 => {
                if self.reader.parse_uint64().is_none() {
                    return Err(self.malformed("can't parse 64-bit floating-point constant"));
                }
            }
            0xd0 => {
                if self.ref_null_type().is_none() {
                    return Err(
                        self.malformed("can't get heap type for RefNull in unreachable context")
                    );
                }
            }
            0xd2 => {
                let index = self.function_index()?;
                if !self.context.is_declared(index) {
                    return Err(self.invalid(format!("ref.func index {index} isn't declared")));
                }
            }
            0xd3 => {}
            0xfb => self.gc_unreachable()?,
            0xfc => self.extended_unreachable()?,
            0xfd => self.simd(false)?,
            0xfe => self.atomic(false)?,
            _ => {
                if opcodes::numeric(op).is_some() {
                    // No immediates.
                } else {
                    return Err(self.malformed(format!("invalid opcode {op}")));
                }
            }
        }
        // `unreachable_blocks` only reaches zero here through an `end` or an
        // `else`; either way the code is reachable again, or the function is
        // finished.
        Ok(if self.controls.is_empty() {
            Flow::Done
        } else {
            Flow::Next
        })
    }

    fn else_unreachable(&mut self) -> Res<()> {
        if self.unreachable_blocks > 1 {
            return Ok(());
        }
        self.unreachable_blocks = 0;
        let top = self.controls.len() - 1;
        if self.controls[top].kind != Kind::If {
            return Err(self.invalid("else block isn't associated to an if"));
        }
        self.stack.truncate(self.begin);
        self.push_parameters(self.controls[top].sig);
        self.restore_locals(self.controls[top].initialized_at_entry);
        self.controls[top].kind = Kind::Else;
        Ok(())
    }

    fn end_unreachable(&mut self) -> Res<()> {
        if self.unreachable_blocks == 1 {
            let Some(control) = self.controls.pop() else {
                return Err(self.malformed("can't decode opcode"));
            };
            self.restore_locals(control.initialized_at_entry);
            if control.kind == Kind::If {
                self.stack.truncate(self.begin);
                self.push_parameters(control.sig);
                self.end_block_and_check_results(&control)?;
            } else {
                self.stack.truncate(self.begin);
                for i in 0..self.result_count(control.sig) {
                    self.push(self.result(control.sig, i));
                }
                self.begin = self.controls.last().map_or(0, |parent| parent.begin);
            }
        }
        self.unreachable_blocks -= 1;
        Ok(())
    }

    fn br_table_unreachable(&mut self) -> Res<()> {
        let count =
            self.var_u32("can't get the number of targets for br_table in unreachable context")?;
        if count == u32::MAX {
            return Err(self.malformed(format!("br_table's number of targets is too big {count}")));
        }
        for i in 0..count {
            if self.reader.parse_var_uint32().is_none() {
                return Err(self.malformed(format!(
                    "can't get {i}th target for br_table in unreachable context"
                )));
            }
        }
        self.var_u32("can't get default target for br_table in unreachable context")?;
        Ok(())
    }

    fn extended_unreachable(&mut self) -> Res<()> {
        let op = self.var_u32("can't parse extended 0xfc opcode")?;
        match op {
            0..=7 => {}
            8 => {
                self.data_segment_index()?;
                self.memory_index()?;
            }
            9 => {
                self.data_segment_index()?;
            }
            10 => {
                self.memory_index()?;
                self.memory_index()?;
            }
            11 => {
                self.memory_index()?;
            }
            12 => {
                self.element_index()?;
                self.table_index()?;
            }
            13 => {
                self.element_index()?;
            }
            14 => {
                let destination = self.var_u32("can't parse destination table index")?;
                self.check_table(destination)?;
                let source = self.var_u32("can't parse source table index")?;
                self.check_table(source)?;
            }
            15..=17 => {
                self.table_index()?;
            }
            19..=22 => self.require(
                Feature::WideArithmetic,
                "wasm wide arithmetic is not enabled",
            )?,
            _ => return Err(self.malformed(format!("invalid extended 0xfc op {op}"))),
        }
        Ok(())
    }
}

/// The type of an address or index into a memory or table.
fn address_type(is_64: bool) -> Ty {
    if is_64 { Ty::I64 } else { Ty::I32 }
}

/// The type of a length between memories or tables of these address types.
fn narrower(a: Ty, b: Ty) -> Ty {
    if a == Ty::I64 && b == Ty::I64 {
        Ty::I64
    } else {
        Ty::I32
    }
}
