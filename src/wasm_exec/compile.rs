// SPDX-License-Identifier: BSD-3-Clause
//! Translation of validated function bodies into the executor's instruction
//! list.
//!
//! The executor does not walk the binary encoding. Each body is translated
//! once, at instantiation, into a flat list of [`Op`]s in which
//!
//! * every branch carries its absolute target, the number of values it keeps
//!   and the operand height it unwinds to, so a branch is a copy and a jump;
//! * `block`, `loop`, `end` and `nop` have disappeared;
//! * immediates are decoded.
//!
//! The translation needs the operand height at every point, which it tracks
//! from each instruction's stack effect. Like the validator, it does not look
//! inside unreachable code: after an unconditional branch it only decodes
//! immediates until the block that contains it ends.
//!
//! Everything here assumes the body passed [`crate::wasm_validate`]. A body
//! that contradicts that fails with [`InstantiateError::Inconsistent`] rather
//! than panicking.

use crate::wasm::Reader;
use crate::wasm::simd::{self, Shape};
use crate::wasm_module::{Module, ValueType};
use crate::wasm_validate::MAX_FUNCTION_LOCALS;

use super::{InstantiateError, numeric};

/// A branch: where to go, how many values to carry, and the operand height
/// (relative to the function's operand base) to unwind to first.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Branch {
    pub target: u32,
    pub keep: u32,
    pub height: u32,
}

/// One executor instruction.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Op {
    Unreachable,
    /// Unconditional jump with no stack effect (the end of a `then` arm).
    Jump(u32),
    /// Pops the condition of an `if` and jumps when it is zero.
    IfFalse(u32),
    Br(Branch),
    BrIf(Branch),
    /// `count` targets and a default, at `targets[start..=start + count]`.
    BrTable {
        start: u32,
        count: u32,
    },
    /// The end of the function: moves its results to the frame base.
    Return,
    /// A direct call, indexed in the module's function space.
    Call {
        function: u32,
        tail: bool,
        params: u32,
    },
    ThrowRef,
    Throw {
        tag: u32,
        count: u32,
    },
    Rethrow(usize),
    /// `ty` is the canonical id of the expected type.
    CallIndirect {
        ty: u32,
        // None takes a typed function reference directly from the stack.
        table: Option<u32>,
        tail: bool,
        params: u32,
    },
    Drop,
    Select,
    /// Half of a `v128.const`, which fills two operand slots, low bits first.
    /// The compiled tiers have no lowering for it, so they decline any code
    /// that makes a vector.
    VectorHalf(u64),
    /// `select` between two `v128` operands.
    VectorSelect,
    /// A lane instruction without immediates, by its `0xfd` sub-opcode. A
    /// shuffle's lane indices arrive as a third vector.
    Simd(u16),
    /// `extract_lane` or `replace_lane`.
    SimdLane {
        op: u16,
        lane: u8,
    },
    SimdLoad {
        op: u16,
        offset: u32,
    },
    SimdStore {
        offset: u32,
    },
    /// `load_lane` or `store_lane` of `1 << log2` bytes.
    SimdAccessLane {
        store: bool,
        log2: u8,
        lane: u8,
        offset: u32,
    },
    LocalGet(u32),
    LocalSet(u32),
    LocalTee(u32),
    ImportedFunctionGlobal {
        index: u32,
        write: bool,
    },
    GlobalGet(u32, ValueType),
    GlobalSet(u32, ValueType),
    Load {
        op: u8,
        offset: u32,
    },
    Store {
        op: u8,
        offset: u32,
    },
    MemorySize,
    MemoryGrow,
    MemoryInit(u32),
    DataDrop(u32),
    MemoryCopy,
    MemoryFill,
    /// `table.get`, `table.set`, `table.size`, `table.grow` and `table.fill` of
    /// the table at the index.
    TableGet(u32),
    TableSet(u32),
    TableSize(u32),
    TableGrow(u32),
    TableFill(u32),
    TableCopy {
        destination: u32,
        source: u32,
    },
    TableInit {
        element: u32,
        table: u32,
    },
    ElemDrop(u32),
    RefIsNull,
    RefNonNull,
    FunctionCheck {
        ty: u32,
        nullable: bool,
        cast: bool,
    },
    BrOnNull {
        branch: Branch,
        non_null: bool,
    },
    Const(u64),
    Number(u64, ValueType),
    Numeric(u8),
    TruncSat(u8),
}

/// A protected range excludes every catch arm, including its siblings.
/// Nested handlers are emitted before enclosing ones, in declaration order.
#[derive(Debug)]
pub(crate) struct Handler {
    pub range: std::ops::Range<usize>,
    pub scope: usize,
    pub delegate: Option<usize>,
    pub rethrow: bool,
    pub by_ref: bool,
    pub tag: Option<u32>,
    pub height: u32,
    pub target: usize,
}

/// A translated function.
#[derive(Debug)]
pub(crate) struct Func {
    /// Canonical id of its type: equal for structurally equal types.
    pub type_id: u32,
    pub local_types: Vec<u8>,
    pub plan: std::cell::RefCell<Option<Box<crate::wasm_compiler::Plan>>>,
    pub generation: std::cell::Cell<u64>,
    pub hot: Option<Box<crate::wasm_compiler::Hot>>,
    pub params: u32,
    pub results: u32,
    /// Declared locals, not counting the parameters.
    pub locals: u32,
    /// The most operand slots its code ever holds.
    pub max_height: u32,
    pub code: Vec<Op>,
    pub handlers: Vec<Handler>,
    pub targets: Vec<Branch>,
}

/// What translation needs to know about the module.
pub(super) struct Env<'a> {
    pub module: &'a Module<'a>,
    /// Canonical type id of every type index.
    pub canonical: &'a [u32],
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Function,
    Block,
    Loop,
    If,
}

/// A pending forward branch whose target is not known yet.
enum Fixup {
    Handler(usize),
    Op(usize),
    Target(usize),
}

struct Control {
    kind: Kind,
    /// Operand height below the block's parameters.
    height: u32,
    params: u32,
    results: u32,
    /// Whether the one result is a `v128`, which `results` counts twice.
    vector: bool,
    /// For a loop, the index of its first instruction.
    start: usize,
    fixups: Vec<Fixup>,
    /// The `IfFalse` of an `if` whose `else` has not been seen.
    if_false: Option<usize>,
    try_end: Option<usize>,
    catch_entry: Option<usize>,
    catches: Vec<(Option<u32>, u32, bool)>,
}

fn inconsistent(what: &str) -> InstantiateError {
    InstantiateError::Inconsistent(what.to_string())
}

fn unsupported(what: &str) -> InstantiateError {
    InstantiateError::Unsupported(what.to_string())
}

type Res<T> = Result<T, InstantiateError>;

struct Compiler<'a> {
    env: &'a Env<'a>,
    reader: Reader<'a>,
    code: Vec<Op>,
    handlers: Vec<Handler>,
    targets: Vec<Branch>,
    controls: Vec<Control>,
    height: u32,
    max_height: u32,
    /// The height just above each live `v128` operand, ascending. Every other
    /// operand is one slot wide; `drop` and `select` are the only
    /// instructions that must tell them apart.
    vectors: Vec<u32>,
    /// The indices of the `v128` locals, ascending. Each takes two frame slots,
    /// low half first; every other local takes one.
    wide: Vec<u32>,
    /// Whether the block type just read is `v128`, for [`Compiler::open`].
    vector_block: bool,
    /// Whether the current position can be reached.
    live: bool,
    /// While not live, how many blocks opened since then are still open.
    nested_dead: u32,
}

/// Translates the function at `index` (among the module's own functions).
pub(super) fn compile(env: &Env<'_>, bytes: &[u8], index: usize) -> Res<Func> {
    let module = env.module;
    let body = module
        .function_bodies
        .get(index)
        .and_then(|range| bytes.get(range.clone()))
        .ok_or_else(|| inconsistent("function body outside the module"))?;
    let type_index = module
        .function_types
        .get(module.imported_function_count + index)
        .map(|&index| index as usize)
        .ok_or_else(|| inconsistent("function without a type"))?;
    let ty = module
        .types
        .get(type_index)
        .ok_or_else(|| inconsistent("function type out of range"))?;
    let params = u32::try_from(ty.params.len()).map_err(|_| inconsistent("too many parameters"))?;
    let results = u32::try_from(ty.results.len()).map_err(|_| inconsistent("too many results"))?;
    let type_id = env
        .canonical
        .get(type_index)
        .copied()
        .ok_or_else(|| inconsistent("type id out of range"))?;

    let mut reader = Reader::new(body);
    let (locals, local_types, wide) = read_locals(&mut reader, params)?;
    let mut compiler = Compiler {
        env,
        reader,
        code: Vec::new(),
        handlers: Vec::new(),
        targets: Vec::new(),
        controls: vec![Control {
            kind: Kind::Function,
            height: 0,
            params: 0,
            results,
            vector: false,
            start: 0,
            fixups: Vec::new(),
            if_false: None,
            try_end: None,
            catch_entry: None,
            catches: vec![],
        }],
        height: 0,
        max_height: 0,
        vectors: Vec::new(),
        wide,
        vector_block: false,
        live: true,
        nested_dead: 0,
    };
    compiler.run()?;
    Ok(Func {
        local_types,
        plan: Default::default(),
        generation: Default::default(),
        hot: None,
        type_id,
        params,
        results,
        locals,
        max_height: compiler.max_height,
        code: compiler.code,
        handlers: compiler.handlers,
        targets: compiler.targets,
    })
}

// A validated reference occupies a single slot, including the prefixed
// (ref [null] heaptype) forms. Consume the heap type even in dead code.
fn scalar_slot(reader: &mut Reader<'_>, ty: u8) -> Res<bool> {
    Ok(match ty {
        0x63 | 0x64 => matches!(
            reader
                .parse_var_int64()
                .ok_or_else(|| inconsistent("heap type"))?,
            -23 | -17 | -16 | -12 | 0..
        ),
        0x69 | 0x74 | 0x6f | 0x70 | 0x7c..=0x7f => true,
        _ => false,
    })
}

/// Reads the local declarations: the frame slots of the declared locals, the
/// types of the first of those slots, and the indices of the `v128` locals,
/// which follow `params` scalar locals.
fn read_locals(reader: &mut Reader<'_>, params: u32) -> Res<(u32, Vec<u8>, Vec<u32>)> {
    let mut types = Vec::new();
    let mut wide = Vec::new();
    let mut index = params;
    let groups = reader
        .parse_var_uint32()
        .ok_or_else(|| inconsistent("local declarations"))?;
    let mut total = 0u32;
    for _ in 0..groups {
        let count = reader
            .parse_var_uint32()
            .ok_or_else(|| inconsistent("local declarations"))?;
        let ty = reader
            .parse_uint8()
            .ok_or_else(|| inconsistent("local declarations"))?;
        let next = index
            .checked_add(count)
            .ok_or_else(|| inconsistent("too many locals"))?;
        let slots = if ty == 0x7b {
            // Two slots of the vector type, which every compiled tier declines.
            if next as usize > MAX_FUNCTION_LOCALS {
                return Err(inconsistent("too many locals"));
            }
            wide.extend(index..next);
            count.saturating_mul(2)
        } else if scalar_slot(reader, ty)? {
            count
        } else {
            return Err(unsupported("locals of this type"));
        };
        index = next;
        // Only retain the local prefix addressable by the B3 block ABI.
        types.resize(
            (types.len().saturating_add(slots as usize)).min(crate::b3::GPR_COUNT as usize),
            ty,
        );
        total = total
            .checked_add(slots)
            .ok_or_else(|| inconsistent("too many locals"))?;
    }
    Ok((total, types, wide))
}

impl Compiler<'_> {
    fn run(&mut self) -> Res<()> {
        while !self.controls.is_empty() {
            let op = self
                .reader
                .parse_uint8()
                .ok_or_else(|| inconsistent("body ended inside the code"))?;
            self.instruction(op)?;
        }
        Ok(())
    }

    fn var_u32(&mut self) -> Res<u32> {
        self.reader
            .parse_var_uint32()
            .ok_or_else(|| inconsistent("immediate"))
    }

    fn here(&self) -> Res<u32> {
        u32::try_from(self.code.len()).map_err(|_| inconsistent("function too large"))
    }

    /// Appends `op`, which pops `pops` values and pushes `pushes`, when the
    /// position is reachable.
    fn emit(&mut self, op: Op, pops: u32, pushes: u32) -> Res<()> {
        if !self.live {
            return Ok(());
        }
        self.height = self
            .height
            .checked_sub(pops)
            .ok_or_else(|| inconsistent("operand stack underflow"))?;
        self.forget_vectors(self.height);
        self.height = self
            .height
            .checked_add(pushes)
            .ok_or_else(|| inconsistent("operand stack overflow"))?;
        self.max_height = self.max_height.max(self.height);
        self.here()?;
        self.code.push(op);
        Ok(())
    }

    /// Forgets the vectors above `height`, whose slots are gone.
    fn forget_vectors(&mut self, height: u32) {
        while self.vectors.last().is_some_and(|&top| top > height) {
            self.vectors.pop();
        }
    }

    /// Appends an instruction whose one result is a `v128`.
    fn emit_vector(&mut self, op: Op, pops: u32) -> Res<()> {
        self.emit(op, pops, 2)?;
        if self.live {
            self.vectors.push(self.height);
        }
        Ok(())
    }

    fn vector_bytes(&mut self) -> Res<u128> {
        let bytes = self
            .reader
            .parse_imm_byte_array16()
            .ok_or_else(|| inconsistent("v128 immediate"))?;
        Ok(u128::from_le_bytes(bytes))
    }

    fn constant_vector(&mut self, bits: u128) -> Res<()> {
        self.emit(Op::VectorHalf(bits as u64), 0, 1)?;
        self.emit_vector_half((bits >> 64) as u64)
    }

    fn emit_vector_half(&mut self, high: u64) -> Res<()> {
        self.emit(Op::VectorHalf(high), 0, 1)?;
        if self.live {
            self.vectors.push(self.height);
        }
        Ok(())
    }

    fn lane(&mut self) -> Res<u8> {
        self.reader
            .parse_uint8()
            .ok_or_else(|| inconsistent("lane index"))
    }

    /// Translates the instruction behind the `0xfd` prefix. A `v128` operand
    /// is two slots.
    fn simd(&mut self) -> Res<()> {
        let sub = self.var_u32()?;
        let shape = simd::shape(sub).ok_or_else(|| unsupported("SIMD instruction"))?;
        let op = u16::try_from(sub).map_err(|_| inconsistent("SIMD opcode"))?;
        match shape {
            Shape::Const => {
                let bits = self.vector_bytes()?;
                self.constant_vector(bits)
            }
            Shape::Shuffle => {
                let lanes = self.vector_bytes()?;
                self.constant_vector(lanes)?;
                self.emit_vector(Op::Simd(op), 6)
            }
            Shape::Load { .. } => {
                let offset = self.memory_arg()?;
                self.emit_vector(Op::SimdLoad { op, offset }, 1)
            }
            Shape::Store => {
                let offset = self.memory_arg()?;
                self.emit(Op::SimdStore { offset }, 3, 0)
            }
            Shape::LoadLane { log2 } | Shape::StoreLane { log2 } => {
                let store = matches!(shape, Shape::StoreLane { .. });
                let offset = self.memory_arg()?;
                let lane = self.lane()?;
                let access = Op::SimdAccessLane {
                    store,
                    log2,
                    lane,
                    offset,
                };
                if store {
                    self.emit(access, 3, 0)
                } else {
                    self.emit_vector(access, 3)
                }
            }
            Shape::Extract { .. } => {
                let lane = self.lane()?;
                self.emit(Op::SimdLane { op, lane }, 2, 1)
            }
            Shape::Replace { .. } => {
                let lane = self.lane()?;
                self.emit_vector(Op::SimdLane { op, lane }, 3)
            }
            Shape::Splat(_) => self.emit_vector(Op::Simd(op), 1),
            Shape::Unary => self.emit_vector(Op::Simd(op), 2),
            Shape::Binary => self.emit_vector(Op::Simd(op), 4),
            Shape::Ternary => self.emit_vector(Op::Simd(op), 6),
            Shape::Shift => self.emit_vector(Op::Simd(op), 3),
            Shape::Test => self.emit(Op::Simd(op), 2, 1),
        }
    }

    /// The frame slot of local `index`, and whether it is a `v128`.
    fn local_slot(&self, index: u32) -> (u32, bool) {
        let before = self.wide.partition_point(|&wide| wide < index);
        let slot = index.saturating_add(before as u32);
        (slot, self.wide.get(before) == Some(&index))
    }

    fn local_get(&mut self, index: u32) -> Res<()> {
        let (slot, wide) = self.local_slot(index);
        self.emit(Op::LocalGet(slot), 0, 1)?;
        if wide {
            self.emit(Op::LocalGet(slot + 1), 0, 1)?;
            if self.live {
                self.vectors.push(self.height);
            }
        }
        Ok(())
    }

    fn local_set(&mut self, index: u32) -> Res<()> {
        let (slot, wide) = self.local_slot(index);
        if wide {
            // The high half is on top.
            self.emit(Op::LocalSet(slot + 1), 1, 0)?;
        }
        self.emit(Op::LocalSet(slot), 1, 0)
    }

    fn local_tee(&mut self, index: u32) -> Res<()> {
        let (slot, wide) = self.local_slot(index);
        if wide {
            self.local_set(index)?;
            self.local_get(index)
        } else {
            self.emit(Op::LocalTee(slot), 1, 1)
        }
    }

    fn drop_operand(&mut self) -> Res<()> {
        if self.vectors.last() == Some(&self.height) {
            self.emit(Op::Drop, 1, 0)?;
        }
        self.emit(Op::Drop, 1, 0)
    }

    fn select(&mut self) -> Res<()> {
        // The condition is above both operands.
        let second = self.height.checked_sub(1);
        if self.live && second.is_some() && self.vectors.last().copied() == second {
            self.emit(Op::VectorSelect, 5, 2)?;
            self.vectors.push(self.height);
            return Ok(());
        }
        self.emit(Op::Select, 3, 1)
    }

    fn become_dead(&mut self) {
        self.live = false;
    }

    /// The branch to the label `depth` levels out, registering a fix-up when
    /// its target is a forward one. `at` says what to fix up.
    fn branch(&mut self, depth: u32, at: Fixup) -> Res<Branch> {
        let index = self
            .controls
            .len()
            .checked_sub(1)
            .and_then(|last| last.checked_sub(depth as usize))
            .ok_or_else(|| inconsistent("branch depth"))?;
        let Some(control) = self.controls.get_mut(index) else {
            return Err(inconsistent("branch depth"));
        };
        if control.kind == Kind::Loop {
            Ok(Branch {
                target: u32::try_from(control.start).map_err(|_| inconsistent("function size"))?,
                keep: control.params,
                height: control.height,
            })
        } else {
            control.fixups.push(at);
            Ok(Branch {
                target: 0,
                keep: control.results,
                height: control.height,
            })
        }
    }

    /// Reads a block type. In unreachable code only the encoding is skipped:
    /// nothing there is checked.
    fn block_type(&mut self) -> Res<(u32, u32)> {
        if let Some(-29 | -28) = self.reader.peek_int7() {
            let ty = self
                .reader
                .parse_uint8()
                .ok_or_else(|| inconsistent("block ref"))?;
            if !scalar_slot(&mut self.reader, ty)? {
                return Err(unsupported("block ref"));
            }
            return Ok((0, 1));
        }
        if self.reader.peek_int7() == Some(-5) {
            let _ = self.reader.parse_int7();
            if !self.live {
                return Ok((0, 0));
            }
            self.vector_block = true;
            return Ok((0, 2));
        }
        if !self.live {
            if let Some(-64 | -4..=-1 | -17 | -16) = self.reader.peek_int7() {
                let _ = self.reader.parse_int7();
            } else {
                let _ = self.reader.parse_var_int64();
            }
            return Ok((0, 0));
        }
        if let Some(kind) = self.reader.peek_int7() {
            match kind {
                -64 => {
                    let _ = self.reader.parse_int7();
                    return Ok((0, 0));
                }
                -4..=-1 | -17 | -16 | -23 | -12 => {
                    let _ = self.reader.parse_int7();
                    return Ok((0, 1));
                }
                _ => {}
            }
        }
        let index = self
            .reader
            .parse_var_int64()
            .ok_or_else(|| inconsistent("block type"))?;
        let index = usize::try_from(index).map_err(|_| inconsistent("block type index"))?;
        let ty = self
            .env
            .module
            .types
            .get(index)
            .ok_or_else(|| inconsistent("block type index"))?;
        let count = |len: usize| u32::try_from(len).map_err(|_| inconsistent("block type size"));
        Ok((count(ty.params.len())?, count(ty.results.len())?))
    }

    fn memory_arg(&mut self) -> Res<u32> {
        // Bit 6 of the alignment says a memory index follows it. There is one
        // memory, so the index is zero, but it must still be consumed.
        if self.var_u32()? & (1 << 6) != 0 {
            self.var_u32()?;
        }
        self.var_u32()
    }

    fn open(&mut self, kind: Kind, params: u32, results: u32) -> Res<()> {
        let height = self
            .height
            .checked_sub(params)
            .ok_or_else(|| inconsistent("block parameters"))?;
        let start = self.code.len();
        self.controls.push(Control {
            kind,
            height,
            params,
            results,
            vector: std::mem::take(&mut self.vector_block),
            start,
            fixups: Vec::new(),
            if_false: None,
            try_end: None,
            catch_entry: None,
            catches: vec![],
        });
        Ok(())
    }

    fn patch(&mut self, fixups: Vec<Fixup>, target: u32) -> Res<()> {
        for fixup in fixups {
            match fixup {
                Fixup::Handler(index) => {
                    self.handlers
                        .get_mut(index)
                        .ok_or_else(|| inconsistent("catch target"))?
                        .target = target as usize
                }
                Fixup::Op(index) => match self.code.get_mut(index) {
                    Some(Op::Br(branch) | Op::BrIf(branch) | Op::BrOnNull { branch, .. }) => {
                        branch.target = target
                    }
                    Some(Op::Jump(destination)) => *destination = target,
                    _ => return Err(inconsistent("fix-up of a non-branch")),
                },
                Fixup::Target(index) => match self.targets.get_mut(index) {
                    Some(branch) => branch.target = target,
                    None => return Err(inconsistent("fix-up of a missing target")),
                },
            }
        }
        Ok(())
    }

    fn instruction(&mut self, op: u8) -> Res<()> {
        match op {
            0x00 => {
                self.emit(Op::Unreachable, 0, 0)?;
                self.become_dead();
            }
            0x01 => {}
            0x1f => {
                let (params, results) = self.block_type()?;
                if self.live {
                    self.open(Kind::Block, params, results)?;
                } else {
                    self.nested_dead += 1;
                }
                for _ in 0..self.var_u32()? {
                    let kind = self.reader.parse_uint8();
                    let tag = match kind {
                        Some(0 | 1) => Some(self.var_u32()?),
                        Some(2 | 3) => None,
                        _ => return Err(unsupported("try_table catch kind")),
                    };
                    let depth = self.var_u32()?;
                    if self.live {
                        self.controls
                            .last_mut()
                            .ok_or_else(|| inconsistent("try_table"))?
                            .catches
                            .push((tag, depth, matches!(kind, Some(1 | 3))));
                    }
                }
            }
            0x02..=0x04 | 0x06 => {
                let (params, results) = self.block_type()?;
                if !self.live {
                    self.nested_dead += 1;
                    return Ok(());
                }
                let kind = match op {
                    0x02 | 0x06 => Kind::Block,
                    0x03 => Kind::Loop,
                    _ => Kind::If,
                };
                if kind == Kind::If {
                    let at = self.code.len();
                    self.emit(Op::IfFalse(0), 1, 0)?;
                    self.open(kind, params, results)?;
                    if let Some(control) = self.controls.last_mut() {
                        control.if_false = Some(at);
                    }
                } else {
                    self.open(kind, params, results)?;
                }
            }
            0x05 => self.else_arm()?,
            0x07 | 0x19 => {
                let tag = (op == 7).then(|| self.var_u32()).transpose()?;
                if self.nested_dead == 0 {
                    self.catch_arm(tag)?;
                }
            }
            0x08 => {
                let tag = self.var_u32()?;
                if self.live {
                    let count = self.tag_arity(tag)?;
                    self.emit(Op::Throw { tag, count }, count, 0)?;
                    self.become_dead();
                }
            }
            0x0a => {
                if self.live {
                    self.emit(Op::ThrowRef, 1, 0)?;
                    self.become_dead();
                }
            }
            0x09 => {
                let depth = self.var_u32()? as usize;
                if self.live {
                    let target = self
                        .controls
                        .iter()
                        .rev()
                        .nth(depth)
                        .and_then(|control| control.catch_entry)
                        .ok_or_else(|| inconsistent("rethrow depth"))?;
                    let handler = self
                        .handlers
                        .get_mut(target)
                        .ok_or_else(|| inconsistent("rethrow handler"))?;
                    handler.rethrow = true;
                    let slot = handler.scope;
                    self.emit(Op::Rethrow(slot), 0, 0)?;
                    self.become_dead();
                }
            }
            0x18 => {
                let depth = self.var_u32()? as usize;
                if self.nested_dead == 0 {
                    let scope = self
                        .controls
                        .len()
                        .checked_sub(1)
                        .ok_or_else(|| inconsistent("delegate scope"))?;
                    let target = scope
                        .checked_sub(1 + depth)
                        .ok_or_else(|| inconsistent("delegate target"))?;
                    self.handlers.push(Handler {
                        range: self.controls[scope].start..self.code.len(),
                        scope,
                        delegate: Some(target),
                        rethrow: false,
                        by_ref: false,
                        tag: None,
                        height: 0,
                        target: 0,
                    });
                }
                self.end()?;
            }
            0x0b => self.end()?,
            0x0c => {
                let depth = self.var_u32()?;
                if self.live {
                    let at = Fixup::Op(self.code.len());
                    let branch = self.branch(depth, at)?;
                    self.emit(Op::Br(branch), 0, 0)?;
                    self.become_dead();
                }
            }
            0x0d => {
                let depth = self.var_u32()?;
                if self.live {
                    let at = Fixup::Op(self.code.len());
                    let branch = self.branch(depth, at)?;
                    self.emit(Op::BrIf(branch), 1, 0)?;
                }
            }
            0x0e => self.branch_table()?,
            0x0f => {
                if self.live {
                    let depth = u32::try_from(self.controls.len().saturating_sub(1))
                        .map_err(|_| inconsistent("control depth"))?;
                    let at = Fixup::Op(self.code.len());
                    let branch = self.branch(depth, at)?;
                    self.emit(Op::Br(branch), 0, 0)?;
                    self.become_dead();
                }
            }
            0x10 | 0x12 => {
                let function = self.var_u32()?;
                if self.live {
                    let (params, results) = self.function_arity(function)?;
                    let tail = op == 0x12;
                    self.emit(
                        Op::Call {
                            function,
                            tail,
                            params,
                        },
                        params,
                        if tail { 0 } else { results },
                    )?;
                    if tail {
                        self.become_dead();
                    }
                }
            }
            0x11 | 0x13..=0x15 => {
                let type_index = self.var_u32()? as usize;
                let table = if op <= 0x13 {
                    Some(self.var_u32()?)
                } else {
                    None
                };
                let tail = matches!(op, 0x13 | 0x15);
                if !self.live {
                    return Ok(());
                }
                let ty = self
                    .env
                    .module
                    .types
                    .get(type_index)
                    .ok_or_else(|| inconsistent("call_indirect type"))?;
                let id = self
                    .env
                    .canonical
                    .get(type_index)
                    .copied()
                    .ok_or_else(|| inconsistent("call_indirect type id"))?;
                let params = u32::try_from(ty.params.len()).map_err(|_| inconsistent("params"))?;
                let results =
                    u32::try_from(ty.results.len()).map_err(|_| inconsistent("results"))?;
                self.emit(
                    Op::CallIndirect {
                        ty: id,
                        table,
                        tail,
                        params,
                    },
                    params
                        .checked_add(1)
                        .ok_or_else(|| inconsistent("params"))?,
                    if tail { 0 } else { results },
                )?;
                if tail {
                    self.become_dead();
                }
            }
            0x1a => self.drop_operand()?,
            0x1b => self.select()?,
            0x1c => {
                let count = self.var_u32()?;
                for _ in 0..count {
                    let ty = self
                        .reader
                        .parse_uint8()
                        .ok_or_else(|| inconsistent("select type"))?;
                    if ty != 0x7b && !scalar_slot(&mut self.reader, ty)? {
                        return Err(unsupported("select type"));
                    }
                }
                self.select()?;
            }
            0x20 => {
                let index = self.var_u32()?;
                self.local_get(index)?;
            }
            0x21 => {
                let index = self.var_u32()?;
                self.local_set(index)?;
            }
            0x22 => {
                let index = self.var_u32()?;
                self.local_tee(index)?;
            }
            0x23 | 0x24 => {
                let index = self.var_u32()?;
                let write = op == 0x24;
                let global = self
                    .env
                    .module
                    .globals
                    .get(index as usize)
                    .ok_or_else(|| inconsistent("global index"))?;
                let access = if global.init.is_none()
                    && global.ty.mutable
                    && global.ty.value == ValueType::Ref(crate::wasm_module::RefType::FuncRef)
                {
                    Op::ImportedFunctionGlobal { index, write }
                } else if write {
                    Op::GlobalSet(index, global.ty.value)
                } else {
                    Op::GlobalGet(index, global.ty.value)
                };
                self.emit(access, u32::from(write), u32::from(!write))?;
            }
            0x25 => {
                let table = self.var_u32()?;
                self.emit(Op::TableGet(table), 1, 1)?;
            }
            0x26 => {
                let table = self.var_u32()?;
                self.emit(Op::TableSet(table), 2, 0)?;
            }
            0x28..=0x35 => {
                let offset = self.memory_arg()?;
                self.emit(Op::Load { op, offset }, 1, 1)?;
            }
            0x36..=0x3e => {
                let offset = self.memory_arg()?;
                self.emit(Op::Store { op, offset }, 2, 0)?;
            }
            0x3f | 0x40 => {
                let memory = self
                    .reader
                    .parse_uint8()
                    .ok_or_else(|| inconsistent("memory index"))?;
                if memory != 0 {
                    return Err(inconsistent("memory index"));
                }
                if op == 0x3f {
                    self.emit(Op::MemorySize, 0, 1)?;
                } else {
                    self.emit(Op::MemoryGrow, 1, 1)?;
                }
            }
            0x41 => {
                let value = self
                    .reader
                    .parse_var_int32()
                    .ok_or_else(|| inconsistent("i32 constant"))?;
                self.emit(Op::Number(u64::from(value as u32), ValueType::I32), 0, 1)?;
            }
            0x42 => {
                let value = self
                    .reader
                    .parse_var_int64()
                    .ok_or_else(|| inconsistent("i64 constant"))?;
                self.emit(Op::Number(value as u64, ValueType::I64), 0, 1)?;
            }
            0x43 => {
                let bits = self
                    .reader
                    .parse_uint32()
                    .ok_or_else(|| inconsistent("f32 constant"))?;
                self.emit(Op::Number(u64::from(bits), ValueType::F32), 0, 1)?;
            }
            0x44 => {
                let bits = self
                    .reader
                    .parse_uint64()
                    .ok_or_else(|| inconsistent("f64 constant"))?;
                self.emit(Op::Number(bits, ValueType::F64), 0, 1)?;
            }
            0xd0 => {
                let heap_type = self
                    .reader
                    .parse_var_int32()
                    .ok_or_else(|| inconsistent("ref.null type"))?;
                if self.live {
                    if !matches!(heap_type, -17 | -16 | -23 | -12 | 0..) {
                        return Err(inconsistent("ref.null type"));
                    }
                    self.emit(Op::Const(super::NULL_REF), 0, 1)?;
                }
            }
            0xd1 => self.emit(Op::RefIsNull, 1, 1)?,
            0xd2 => {
                let function = self.var_u32()?;
                self.emit(Op::Const(super::function_reference(function)), 0, 1)?;
            }
            0xd4 => self.emit(Op::RefNonNull, 1, 1)?,
            0xd5 | 0xd6 => {
                let depth = self.var_u32()?;
                if self.live {
                    let non_null = op == 0xd6;
                    let branch = self.branch(depth, Fixup::Op(self.code.len()))?;
                    self.emit(Op::BrOnNull { branch, non_null }, 1, u32::from(!non_null))?;
                }
            }
            0xfb => {
                let sub = self.var_u32()?;
                if !(20..=23).contains(&sub) {
                    return Err(unsupported("GC instruction"));
                }
                let heap = self
                    .reader
                    .parse_var_int64()
                    .ok_or_else(|| inconsistent("cast heap type"))?;
                let index =
                    usize::try_from(heap).map_err(|_| unsupported("non-function heap type"))?;
                let ty = *self
                    .env
                    .canonical
                    .get(index)
                    .ok_or_else(|| inconsistent("cast function index"))?;
                self.emit(
                    Op::FunctionCheck {
                        ty,
                        nullable: sub & 1 != 0,
                        cast: sub >= 22,
                    },
                    1,
                    1,
                )?;
            }
            0xfc => self.extended()?,
            0xfd => self.simd()?,
            _ => match numeric::operands(op) {
                Some(operands) => self.emit(Op::Numeric(op), operands, 1)?,
                None => {
                    return Err(unsupported(&format!("opcode {op:#04x}")));
                }
            },
        }
        Ok(())
    }

    fn function_arity(&self, function: u32) -> Res<(u32, u32)> {
        let module = self.env.module;
        let type_index = module
            .function_types
            .get(function as usize)
            .map(|&index| index as usize)
            .ok_or_else(|| inconsistent("callee index"))?;
        let ty = module
            .types
            .get(type_index)
            .ok_or_else(|| inconsistent("callee type"))?;
        let count = |len: usize| u32::try_from(len).map_err(|_| inconsistent("callee arity"));
        Ok((count(ty.params.len())?, count(ty.results.len())?))
    }

    fn extended(&mut self) -> Res<()> {
        let sub = self.var_u32()?;
        match sub {
            0..=7 => self.emit(Op::TruncSat(sub as u8), 1, 1),
            8 => {
                let segment = self.var_u32()?;
                let memory = self
                    .reader
                    .parse_uint8()
                    .ok_or_else(|| inconsistent("memory index"))?;
                if memory != 0 {
                    return Err(inconsistent("memory index"));
                }
                self.emit(Op::MemoryInit(segment), 3, 0)
            }
            9 => {
                let segment = self.var_u32()?;
                self.emit(Op::DataDrop(segment), 0, 0)
            }
            10 => {
                let (a, b) = (self.reader.parse_uint8(), self.reader.parse_uint8());
                if a != Some(0) || b != Some(0) {
                    return Err(inconsistent("memory index"));
                }
                self.emit(Op::MemoryCopy, 3, 0)
            }
            11 => {
                if self.reader.parse_uint8() != Some(0) {
                    return Err(inconsistent("memory index"));
                }
                self.emit(Op::MemoryFill, 3, 0)
            }
            12 => {
                let element = self.var_u32()?;
                let table = self.var_u32()?;
                self.emit(Op::TableInit { element, table }, 3, 0)
            }
            13 => {
                let element = self.var_u32()?;
                self.emit(Op::ElemDrop(element), 0, 0)
            }
            14 => {
                let destination = self.var_u32()?;
                let source = self.var_u32()?;
                self.emit(
                    Op::TableCopy {
                        destination,
                        source,
                    },
                    3,
                    0,
                )
            }
            15 => {
                let table = self.var_u32()?;
                self.emit(Op::TableGrow(table), 2, 1)
            }
            16 => {
                let table = self.var_u32()?;
                self.emit(Op::TableSize(table), 0, 1)
            }
            17 => {
                let table = self.var_u32()?;
                self.emit(Op::TableFill(table), 3, 0)
            }
            _ => Err(unsupported("extended opcode")),
        }
    }

    fn branch_table(&mut self) -> Res<()> {
        let count = self.var_u32()?;
        let live = self.live;
        let start = self.targets.len();
        // The labels are read one at a time and the table grows with them, so
        // a huge count in a short body fails at the end of the body instead
        // of allocating.
        for _ in 0..=count {
            let depth = self.var_u32()?;
            if live {
                let at = Fixup::Target(self.targets.len());
                let branch = self.branch(depth, at)?;
                self.targets.push(branch);
            }
        }
        if live {
            let start = u32::try_from(start).map_err(|_| inconsistent("table size"))?;
            self.emit(Op::BrTable { start, count }, 1, 0)?;
            self.become_dead();
        }
        Ok(())
    }

    fn tag_arity(&self, tag: u32) -> Res<u32> {
        let module = self.env.module;
        let index = module
            .tag_types
            .get(tag as usize)
            .ok_or_else(|| inconsistent("tag index"))?;
        let ty = module
            .types
            .get(*index as usize)
            .ok_or_else(|| inconsistent("tag signature"))?;
        u32::try_from(ty.params.len()).map_err(|_| inconsistent("tag arity"))
    }

    fn catch_arm(&mut self, tag: Option<u32>) -> Res<()> {
        let arity = tag
            .map(|index| self.tag_arity(index))
            .transpose()?
            .unwrap_or(0);
        let scope = self.controls.len().saturating_sub(1);
        let control = self
            .controls
            .last_mut()
            .ok_or_else(|| inconsistent("catch without try"))?;
        let end = *control.try_end.get_or_insert(self.code.len());
        if self.live {
            control.fixups.push(Fixup::Op(self.code.len()));
            self.code.push(Op::Jump(0));
        }
        let target = self.code.len();
        let height = control.height;
        control.catch_entry = Some(self.handlers.len());
        self.handlers.push(Handler {
            range: control.start..end,
            scope,
            delegate: None,
            rethrow: false,
            by_ref: false,
            tag,
            height,
            target,
        });
        self.forget_vectors(height);
        self.height = height
            .checked_add(arity)
            .ok_or_else(|| inconsistent("catch height"))?;
        self.max_height = self.max_height.max(self.height);
        self.live = true;
        Ok(())
    }

    fn else_arm(&mut self) -> Res<()> {
        if self.nested_dead > 0 {
            return Ok(());
        }
        let live = self.live;
        let jump_at = self.code.len();
        if live {
            self.here()?;
            self.code.push(Op::Jump(0));
        }
        let here = self.here()?;
        let Some(control) = self.controls.last_mut() else {
            return Err(inconsistent("else without a block"));
        };
        let Some(if_false) = control.if_false.take() else {
            return Err(inconsistent("else without an if"));
        };
        if live {
            control.fixups.push(Fixup::Op(jump_at));
        }
        let (base, params) = (control.height, control.params);
        self.forget_vectors(base);
        self.height = base
            .checked_add(params)
            .ok_or_else(|| inconsistent("height"))?;
        self.live = true;
        match self.code.get_mut(if_false) {
            Some(Op::IfFalse(target)) => *target = here,
            _ => return Err(inconsistent("if without a condition")),
        }
        Ok(())
    }

    fn end(&mut self) -> Res<()> {
        if self.nested_dead > 0 {
            self.nested_dead -= 1;
            return Ok(());
        }
        let Some(control) = self.controls.pop() else {
            return Err(inconsistent("end without a block"));
        };
        if let Some(if_false) = control.if_false {
            let here = self.here()?;
            match self.code.get_mut(if_false) {
                Some(Op::IfFalse(target)) => *target = here,
                _ => return Err(inconsistent("if without a condition")),
            }
        }
        let here = self.here()?;
        self.patch(control.fixups, here)?;
        // Closing inside out preserves priority even for identical ranges.
        for (tag, depth, by_ref) in control.catches {
            let branch = self.branch(depth, Fixup::Handler(self.handlers.len()))?;
            self.handlers.push(Handler {
                range: control.start..self.code.len(),
                scope: self.controls.len(),
                delegate: None,
                rethrow: false,
                by_ref,
                tag,
                height: branch.height,
                target: branch.target as usize,
            });
        }
        if control.kind == Kind::Function {
            self.code.push(Op::Return);
            return Ok(());
        }
        self.forget_vectors(control.height);
        self.height = control
            .height
            .checked_add(control.results)
            .ok_or_else(|| inconsistent("height"))?;
        if control.vector {
            self.vectors.push(self.height);
        }
        self.max_height = self.max_height.max(self.height);
        self.live = true;
        Ok(())
    }
}

/// Whether `ty` is one of the four numeric value types.
pub(super) fn is_numeric(ty: ValueType) -> bool {
    matches!(
        ty,
        ValueType::I32 | ValueType::I64 | ValueType::F32 | ValueType::F64
    )
}
