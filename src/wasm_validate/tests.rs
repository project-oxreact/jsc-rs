// SPDX-License-Identifier: BSD-3-Clause
//! Unit tests of the function body validator, and the module fixture and the
//! corpus the differential tests reuse.
//!
//! Every case is one function body inside the same module. The expectations
//! were checked against the native engine (see `differential.rs`), so a
//! message here is the engine's message.

use super::*;
use crate::wasm_module::parse;

// ----- the module every body is placed in -----

/// Function types of the fixture module.
pub(super) const T_VOID: u8 = 0; // () -> ()
pub(super) const T_I32_I32: u8 = 1; // (i32) -> (i32)
pub(super) const T_I32_I64: u8 = 2; // (i32, i64) -> ()
pub(super) const T_PAIR: u8 = 3; // () -> (i32, i64)
#[allow(dead_code)]
pub(super) const T_I64_I64: u8 = 4; // (i64) -> (i64)
pub(super) const T_REFS: u8 = 5; // (funcref, externref) -> (funcref)
#[allow(dead_code)]
pub(super) const T_TWO: u8 = 6; // (i32, i32) -> (i32)

/// The function under test is the fifth function with a body, after helpers
/// of type 1, 0, 2 and 3; before them in the function index space there is an
/// import of type 1, so the function's index there is 5.
pub(super) const TEST_FUNCTION: usize = 4;

pub(super) fn leb(mut value: u32) -> Vec<u8> {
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

fn section(id: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![id];
    out.extend(leb(payload.len() as u32));
    out.extend(payload);
    out
}

fn vector(items: &[Vec<u8>]) -> Vec<u8> {
    let mut out = leb(items.len() as u32);
    for item in items {
        out.extend(item);
    }
    out
}

const I32: u8 = 0x7f;
const I64: u8 = 0x7e;
const F32: u8 = 0x7d;
const F64: u8 = 0x7c;
const FUNCREF: u8 = 0x70;
const EXTERNREF: u8 = 0x6f;

fn func_type(params: &[u8], results: &[u8]) -> Vec<u8> {
    let mut out = vec![0x60];
    out.extend(leb(params.len() as u32));
    out.extend(params);
    out.extend(leb(results.len() as u32));
    out.extend(results);
    out
}

/// A function type whose parameters and results are individually encoded, for
/// value types that take more than one byte (`(ref null $t)`).
fn typed_func_type(params: &[&[u8]], results: &[&[u8]]) -> Vec<u8> {
    let mut out = vec![0x60];
    out.extend(leb(params.len() as u32));
    for param in params {
        out.extend_from_slice(param);
    }
    out.extend(leb(results.len() as u32));
    for result in results {
        out.extend_from_slice(result);
    }
    out
}

/// A function body: `locals` is the encoded vector of local groups.
fn body(locals: &[u8], code: &[u8]) -> Vec<u8> {
    let mut out = locals.to_vec();
    out.extend(code);
    let mut sized = leb(out.len() as u32);
    sized.extend(out);
    sized
}

/// Builds the fixture module with `test` (locals vector, code including its
/// final `end`) as the function under test, of type `ty`.
pub(super) fn fixture(ty: u8, locals: &[u8], code: &[u8]) -> Vec<u8> {
    let types = vector(&[
        func_type(&[], &[]),
        func_type(&[I32], &[I32]),
        func_type(&[I32, I64], &[]),
        func_type(&[], &[I32, I64]),
        func_type(&[I64], &[I64]),
        func_type(&[FUNCREF, EXTERNREF], &[FUNCREF]),
        func_type(&[I32, I32], &[I32]),
    ]);
    let imports = vector(&[[vec![1, b'm', 1, b'f', 0, T_I32_I32]].concat()]);
    let functions = vector(&[
        vec![T_I32_I32],
        vec![T_VOID],
        vec![T_I32_I64],
        vec![T_PAIR],
        vec![ty],
    ]);
    // Table 0: funcref, table 1: externref.
    let tables = vector(&[vec![FUNCREF, 0, 2], vec![EXTERNREF, 0, 2]]);
    let memories = vector(&[vec![0, 1]]);
    let globals = vector(&[
        vec![I32, 0, 0x41, 0, 0x0b],
        vec![I64, 1, 0x42, 0, 0x0b],
        vec![FUNCREF, 1, 0xd0, FUNCREF, 0x0b],
        vec![EXTERNREF, 0, 0xd0, EXTERNREF, 0x0b],
    ]);
    // Function 1 is exported, which declares it for `ref.func`.
    let exports = vector(&[vec![1, b'f', 0, 1]]);
    let elements = vector(&[
        // Passive, function indices: declares function 3.
        vec![1, 0, 1, 3],
        // Passive, externref expressions.
        vec![5, EXTERNREF, 1, 0xd0, EXTERNREF, 0x0b],
    ]);
    let helpers = [
        body(&[0], &[0x20, 0, 0x0b]),
        body(&[0], &[0x0b]),
        body(&[0], &[0x0b]),
        body(&[0], &[0x41, 0, 0x42, 0, 0x0b]),
    ];
    let mut codes = helpers.to_vec();
    codes.push(body(locals, code));
    let mut out = vec![0, 0x61, 0x73, 0x6d, 1, 0, 0, 0];
    out.extend(section(1, &types));
    out.extend(section(2, &imports));
    out.extend(section(3, &functions));
    out.extend(section(4, &tables));
    out.extend(section(5, &memories));
    out.extend(section(6, &globals));
    out.extend(section(7, &exports));
    out.extend(section(9, &elements));
    out.extend(section(12, &[1]));
    out.extend(section(10, &vector(&codes)));
    out.extend(section(11, &vector(&[vec![1, 1, b'a']])));
    out
}

// ----- the corpus -----

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Expect {
    Ok,
    /// A parse failure at the offset, counted from the start of the body.
    Parse(usize, String),
    Invalid(String),
}

#[derive(Clone, Debug)]
pub(super) struct Case {
    pub name: String,
    pub ty: u8,
    pub locals: Vec<u8>,
    /// The code, including the final `end` unless the case is about it.
    pub code: Vec<u8>,
    pub expect: Expect,
}

impl Case {
    pub(super) fn module(&self) -> Vec<u8> {
        fixture(self.ty, &self.locals, &self.code)
    }
}

fn case(name: &str, ty: u8, locals: &[u8], instructions: &[u8], expect: Expect) -> Case {
    let mut code = instructions.to_vec();
    code.push(0x0b);
    Case {
        name: name.into(),
        ty,
        locals: locals.to_vec(),
        code,
        expect,
    }
}

fn parse_error(offset: usize, message: &str) -> Expect {
    Expect::Parse(offset, message.into())
}

fn invalid(message: &str) -> Expect {
    Expect::Invalid(message.into())
}

/// A body of type `() -> ()` without locals.
fn void(name: &str, instructions: &[u8], expect: Expect) -> Case {
    case(name, T_VOID, &[0], instructions, expect)
}

/// A body of type `() -> ()` without locals and without a final `end`.
fn open(name: &str, instructions: &[u8], expect: Expect) -> Case {
    whole(name, T_VOID, &[0], instructions, expect)
}

/// A case with the whole code given, the `end` included.
fn whole(name: &str, ty: u8, locals: &[u8], code: &[u8], expect: Expect) -> Case {
    Case {
        name: name.into(),
        ty,
        locals: locals.to_vec(),
        code: code.to_vec(),
        expect,
    }
}

pub(super) fn corpus() -> Vec<Case> {
    let mut cases = Vec::new();
    cases.extend(basic_cases());
    cases.extend(stack_cases());
    cases.extend(control_cases());
    cases.extend(unreachable_exception_cases());
    cases.extend(unreachable_cases());
    cases.extend(variable_cases());
    cases.extend(call_cases());
    cases.extend(return_call_cases());
    cases.extend(return_call_indirect_cases());
    cases.extend(return_call_ref_cases());
    cases.extend(call_ref_cases());
    cases.extend(memory_cases());
    cases.extend(reference_cases());
    cases.extend(bulk_cases());
    cases.extend(unsupported_cases());
    cases.extend(locals_cases());
    cases
}

fn basic_cases() -> Vec<Case> {
    vec![
        void("empty", &[], Expect::Ok),
        void("nop", &[1, 1], Expect::Ok),
        void(
            "drop with nothing left",
            &[0x41, 5, 0x1a, 0x42, 5, 0x1a, 0x1a],
            parse_error(8, "can't pop empty stack in can't drop on empty stack"),
        ),
        void(
            "constants",
            &[
                0x41, 5, 0x1a, 0x42, 0x80, 0x01, 0x1a, 0x43, 0, 0, 0x80, 0x3f, 0x1a, 0x44, 0, 0, 0,
                0, 0, 0, 0xf0, 0x3f, 0x1a,
            ],
            Expect::Ok,
        ),
        void("i32 add", &[0x41, 1, 0x41, 2, 0x6a, 0x1a], Expect::Ok),
        void(
            "i32 add missing right",
            &[0x6a],
            parse_error(2, "can't pop empty stack in binary right"),
        ),
        void(
            "i32 add missing left",
            &[0x41, 1, 0x6a],
            parse_error(4, "can't pop empty stack in binary left"),
        ),
        void(
            "i32 add left f32",
            &[0x43, 0, 0, 0, 0, 0x41, 0, 0x6a],
            invalid("I32Add left value type mismatch"),
        ),
        void(
            "i32 add right i64",
            &[0x41, 0, 0x42, 0, 0x6a],
            invalid("I32Add right value type mismatch"),
        ),
        void(
            "f64 abs",
            &[0x44, 0, 0, 0, 0, 0, 0, 0, 0, 0x99, 0x1a],
            Expect::Ok,
        ),
        void(
            "f64 abs of i32",
            &[0x41, 0, 0x99],
            invalid("F64Abs value type mismatch"),
        ),
        void(
            "unary empty",
            &[0x99],
            parse_error(2, "can't pop empty stack in unary"),
        ),
        void(
            "i32.eqz of i64",
            &[0x42, 0, 0x45],
            invalid("I32Eqz value type mismatch"),
        ),
        void(
            "wrap of i32",
            &[0x41, 0, 0xa7],
            invalid("I32WrapI64 value type mismatch"),
        ),
        void("extend then wrap", &[0x41, 0, 0xac, 0xa7, 0x1a], Expect::Ok),
        void(
            "sign extension",
            &[0x41, 0, 0xc0, 0x42, 0, 0xc4, 0x1a, 0x1a],
            Expect::Ok,
        ),
        void("reinterpret", &[0x43, 0, 0, 0, 0, 0xbc, 0x1a], Expect::Ok),
        void("truncation", &[0x43, 0, 0, 0, 0, 0xa8, 0x1a], Expect::Ok),
        void(
            "invalid opcode",
            &[0xff],
            parse_error(2, "invalid opcode 255"),
        ),
        void(
            "invalid opcode c5",
            &[0xc5],
            parse_error(2, "invalid opcode 197"),
        ),
        void(
            "invalid opcode 27",
            &[0x27],
            parse_error(2, "invalid opcode 39"),
        ),
        void(
            "invalid opcode 16",
            &[0x16],
            parse_error(2, "invalid opcode 22"),
        ),
        open(
            "truncated i32.const",
            &[0x41],
            parse_error(2, "can't parse 32-bit constant"),
        ),
        open(
            "truncated f32.const",
            &[0x43, 0, 0],
            parse_error(2, "can't parse 32-bit floating-point constant"),
        ),
        open(
            "truncated f64.const",
            &[0x44, 0, 0],
            parse_error(2, "can't parse 64-bit floating-point constant"),
        ),
        void(
            "overlong i32.const",
            &[0x41, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00],
            parse_error(7, "can't parse 32-bit constant"),
        ),
        void(
            "overlong i64.const",
            &[
                0x42, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00,
            ],
            parse_error(12, "can't parse 64-bit constant"),
        ),
        whole(
            "missing end",
            T_VOID,
            &[0],
            &[0x01],
            parse_error(2, "can't decode opcode"),
        ),
        whole(
            "extra end",
            T_VOID,
            &[0],
            &[0x0b, 0x0b],
            parse_error(2, "function body size doesn't match the expected size"),
        ),
        whole(
            "trailing byte",
            T_VOID,
            &[0],
            &[0x0b, 0x01],
            parse_error(2, "function body size doesn't match the expected size"),
        ),
        whole(
            "empty body",
            T_VOID,
            &[],
            &[],
            parse_error(0, "can't get local groups count"),
        ),
    ]
}

fn stack_cases() -> Vec<Case> {
    vec![
        void(
            "drop empty",
            &[0x1a],
            parse_error(2, "can't pop empty stack in can't drop on empty stack"),
        ),
        void(
            "select empty",
            &[0x1b],
            parse_error(2, "can't pop empty stack in select condition"),
        ),
        void(
            "select one",
            &[0x41, 0, 0x1b],
            parse_error(4, "can't pop empty stack in select zero"),
        ),
        void(
            "select two",
            &[0x41, 0, 0x41, 0, 0x1b],
            parse_error(6, "can't pop empty stack in select non-zero"),
        ),
        void(
            "select",
            &[0x41, 0, 0x41, 0, 0x41, 0, 0x1b, 0x1a],
            Expect::Ok,
        ),
        void(
            "select i64",
            &[0x42, 0, 0x42, 0, 0x41, 0, 0x1b, 0x1a],
            Expect::Ok,
        ),
        void(
            "select mismatch",
            &[0x41, 0, 0x42, 0, 0x41, 0, 0x1b],
            invalid("select result types must match, got I32 and I64"),
        ),
        void(
            "select condition i64",
            &[0x41, 0, 0x41, 0, 0x42, 0, 0x1b],
            invalid("select condition must be i32, got I64"),
        ),
        void(
            "select refs",
            &[0xd0, FUNCREF, 0xd0, FUNCREF, 0x41, 0, 0x1b],
            parse_error(8, "can't use ref-types with unannotated select"),
        ),
        void(
            "annotated select",
            &[0x41, 0, 0x41, 0, 0x41, 0, 0x1c, 1, I32, 0x1a],
            Expect::Ok,
        ),
        void(
            "annotated select refs",
            &[
                0xd0, FUNCREF, 0xd0, FUNCREF, 0x41, 0, 0x1c, 1, FUNCREF, 0x1a,
            ],
            Expect::Ok,
        ),
        void(
            "annotated select two types",
            &[0x41, 0, 0x41, 0, 0x41, 0, 0x1c, 2, I32, I32],
            parse_error(9, "select invalid result arity for"),
        ),
        void(
            "annotated select bad type",
            &[0x41, 0, 0x41, 0, 0x41, 0, 0x1c, 1, 0x40],
            parse_error(10, "select can't parse annotations"),
        ),
        void(
            "annotated select mismatch",
            &[0x41, 0, 0x41, 0, 0x41, 0, 0x1c, 1, I64],
            invalid("select result types must match, got I32 and I64"),
        ),
        void(
            "annotated select empty",
            &[0x1c, 1, I32],
            parse_error(4, "can't pop empty stack in select condition"),
        ),
        case(
            "values left on the stack",
            T_VOID,
            &[0],
            &[0x41, 0],
            invalid(" block with type: () -> [] returns: 0 but stack has: 1 values"),
        ),
        case(
            "missing result",
            T_I32_I32,
            &[0],
            &[0x1a],
            parse_error(2, "can't pop empty stack in can't drop on empty stack"),
        ),
        case(
            "result from a parameter",
            T_I32_I32,
            &[0],
            &[0x20, 0],
            Expect::Ok,
        ),
        case(
            "wrong result type",
            T_I32_I32,
            &[0],
            &[0x42, 0],
            invalid("control flow returns with unexpected type. I64 is not a I32"),
        ),
        case("two results", T_PAIR, &[0], &[0x41, 0, 0x42, 0], Expect::Ok),
        case(
            "results in the wrong order",
            T_PAIR,
            &[0],
            &[0x42, 0, 0x41, 0],
            invalid("control flow returns with unexpected type. I64 is not a I32"),
        ),
        case(
            "one result too few",
            T_PAIR,
            &[0],
            &[0x41, 0],
            invalid(" block with type: () -> [I32, I64] returns: 2 but stack has: 1 values"),
        ),
    ]
}

fn control_cases() -> Vec<Case> {
    vec![
        void("block", &[0x02, 0x40, 0x0b], Expect::Ok),
        void(
            "block with result",
            &[0x02, I32, 0x41, 0, 0x0b, 0x1a],
            Expect::Ok,
        ),
        void(
            "block missing result",
            &[0x02, I32, 0x0b, 0x1a],
            invalid(" block with type: () -> [I32] returns: 1 but stack has: 0 values"),
        ),
        void(
            "block wrong result",
            &[0x02, I32, 0x42, 0, 0x0b, 0x1a],
            invalid("control flow returns with unexpected type. I64 is not a I32"),
        ),
        void(
            "block bad type",
            &[0x02, 0x09, 0x0b],
            parse_error(3, "can't get block's signature"),
        ),
        void(
            "block negative type",
            &[0x02, 0x7b, 0x0b],
            invalid(" block with type: () -> [V128] returns: 1 but stack has: 0 values"),
        ),
        void(
            "block bad kind",
            &[0x02, 0x41, 0x0b],
            parse_error(3, "can't get block's signature"),
        ),
        void("block type index", &[0x02, T_VOID, 0x0b], Expect::Ok),
        void(
            "block with params",
            &[0x41, 0, 0x02, T_I32_I32, 0x0b, 0x1a],
            Expect::Ok,
        ),
        void(
            "block params missing",
            &[0x02, T_I32_I32, 0x0b, 0x1a],
            invalid(
                "Too few values on stack for block. Block expects 1, but only 0 were present. Block has signature: (I32) -> [I32]",
            ),
        ),
        void(
            "block param mismatch",
            &[0x42, 0, 0x02, T_I32_I32, 0x0b, 0x1a],
            invalid("Block expects the argument at index 0 to be I32 but argument has type I64"),
        ),
        void(
            "block funcref result",
            &[0x02, FUNCREF, 0xd0, FUNCREF, 0x0b, 0x1a],
            Expect::Ok,
        ),
        void("loop", &[0x03, 0x40, 0x0b], Expect::Ok),
        void("loop branch back", &[0x03, 0x40, 0x0c, 0, 0x0b], Expect::Ok),
        void(
            "loop bad type",
            &[0x03, 0x09, 0x0b],
            parse_error(3, "can't get loop's signature"),
        ),
        void("if", &[0x41, 0, 0x04, 0x40, 0x0b], Expect::Ok),
        void("if else", &[0x41, 0, 0x04, 0x40, 0x05, 0x0b], Expect::Ok),
        void(
            "if with result and else",
            &[0x41, 0, 0x04, I32, 0x41, 1, 0x05, 0x41, 2, 0x0b, 0x1a],
            Expect::Ok,
        ),
        void(
            "if with result without else",
            &[0x41, 0, 0x04, I32, 0x41, 1, 0x0b, 0x1a],
            invalid(" block with type: () -> [I32] returns: 1 but stack has: 0 values"),
        ),
        void(
            "if with params without else",
            &[0x41, 0, 0x41, 0, 0x04, T_I32_I32, 0x0b, 0x1a],
            Expect::Ok,
        ),
        void(
            "if without condition",
            &[0x04, 0x40, 0x0b],
            parse_error(3, "can't pop empty stack in if condition"),
        ),
        void(
            "if with i64 condition",
            &[0x42, 0, 0x04, 0x40, 0x0b],
            invalid("if condition must be i32, got I64"),
        ),
        void(
            "if bad type",
            &[0x41, 0, 0x04, 0x09, 0x0b],
            parse_error(5, "can't get if's signature"),
        ),
        void(
            "else branch result missing",
            &[0x41, 0, 0x04, I32, 0x41, 1, 0x05, 0x0b, 0x1a],
            invalid(" block with type: () -> [I32] returns: 1 but stack has: 0 values"),
        ),
        void(
            "else at the top level",
            &[0x05],
            parse_error(2, "can't use else block at the top-level of a function"),
        ),
        void(
            "else in a block",
            &[0x02, 0x40, 0x05, 0x0b],
            invalid("else block isn't associated to an if"),
        ),
        void(
            "second else",
            &[0x41, 0, 0x04, 0x40, 0x05, 0x05, 0x0b],
            invalid("else block isn't associated to an if"),
        ),
        void("branch", &[0x02, 0x40, 0x0c, 0, 0x0b], Expect::Ok),
        void("branch out", &[0x02, 0x40, 0x0c, 1, 0x0b], Expect::Ok),
        void(
            "branch too far",
            &[0x0c, 5],
            parse_error(3, "br / br_if's target 5 exceeds control stack size 1"),
        ),
        void(
            "branch if",
            &[0x02, 0x40, 0x41, 0, 0x0d, 0, 0x0b],
            Expect::Ok,
        ),
        void(
            "branch if empty",
            &[0x0d, 0],
            parse_error(3, "can't pop empty stack in br / br_if condition"),
        ),
        void(
            "branch if i64",
            &[0x42, 0, 0x0d, 0],
            invalid("conditional branch with non-i32 condition I64"),
        ),
        void(
            "branch if too far",
            &[0x41, 0, 0x0d, 3],
            parse_error(5, "br / br_if's target 3 exceeds control stack size 1"),
        ),
        void(
            "branch with value",
            &[0x02, I32, 0x41, 0, 0x0c, 0, 0x0b, 0x1a],
            Expect::Ok,
        ),
        void(
            "branch with wrong value",
            &[0x02, I32, 0x42, 0, 0x0c, 0, 0x0b, 0x1a],
            invalid(
                "branch's stack type is not a subtype of block's type branch target type. Stack value has type I64 but branch target expects a value of I32 at index 0",
            ),
        ),
        void(
            "branch value missing",
            &[0x02, I32, 0x0c, 0, 0x0b, 0x1a],
            invalid(
                "branch to block on expression stack of size 0, but block, () -> [I32] expects 1 values",
            ),
        ),
        void(
            "loop branch needs params not results",
            &[0x03, I32, 0x0c, 0, 0x41, 0, 0x0b, 0x1a],
            Expect::Ok,
        ),
        void(
            "branch if keeps the value",
            &[0x02, I32, 0x41, 0, 0x41, 0, 0x0d, 0, 0x0b, 0x1a],
            Expect::Ok,
        ),
        void(
            "br_table",
            &[0x02, 0x40, 0x41, 0, 0x0e, 1, 0, 1, 0x0b],
            Expect::Ok,
        ),
        void("br_table no targets", &[0x41, 0, 0x0e, 0, 0], Expect::Ok),
        void(
            "br_table condition missing",
            &[0x0e, 0, 0],
            parse_error(4, "can't pop empty stack in br_table condition"),
        ),
        void(
            "br_table i64 condition",
            &[0x42, 0, 0x0e, 0, 0],
            invalid("br_table with non-i32 condition I64"),
        ),
        void(
            "br_table target too far",
            &[0x41, 0, 0x0e, 1, 7, 0],
            parse_error(6, "br_table's 0th target 7 exceeds control stack size 1"),
        ),
        void(
            "br_table default too far",
            &[0x41, 0, 0x0e, 0, 7],
            parse_error(
                6,
                "br_table's default target 7 exceeds control stack size 1",
            ),
        ),
        open(
            "br_table truncated target",
            &[0x41, 0, 0x0e, 2, 0],
            parse_error(6, "can't get 1th target for br_table"),
        ),
        open(
            "br_table truncated count",
            &[0x41, 0, 0x0e],
            parse_error(4, "can't get the number of targets for br_table"),
        ),
        void(
            "br_table count too big",
            &[0x41, 0, 0x0e, 0xff, 0xff, 0xff, 0xff, 0x0f, 0],
            parse_error(9, "br_table's number of targets is too big 4294967295"),
        ),
        void(
            "br_table count not allocatable",
            &[0x41, 0, 0x0e, 0xfe, 0xff, 0xff, 0xff, 0x0f, 0],
            parse_error(9, "can't allocate memory for 4294967294 br_table targets"),
        ),
        void(
            "br_table count lies",
            &[0x41, 0, 0x0e, 0xff, 0xff, 0xff, 0x7f, 0],
            parse_error(10, "br_table's 1th target 11 exceeds control stack size 1"),
        ),
        void(
            "br_table arity mismatch",
            &[
                0x02, I32, 0x02, 0x40, 0x41, 0, 0x0e, 1, 1, 0, 0x0b, 0x41, 0, 0x0b, 0x1a,
            ],
            invalid(
                "br_table target type size mismatch. Default has size: 0but target: 0 has size: 1",
            ),
        ),
        void(
            "br_table value types",
            &[0x02, I32, 0x42, 0, 0x41, 0, 0x0e, 0, 0, 0x0b, 0x1a],
            invalid(
                "branch's stack type is not a subtype of block's type branch target type. Stack value has type I64 but branch target expects a value of I32 at index 0",
            ),
        ),
        case(
            "return",
            T_I32_I32,
            &[0],
            &[0x41, 0, 0x0f, 0x1a],
            Expect::Ok,
        ),
        case(
            "return of a missing value",
            T_I32_I32,
            &[0],
            &[0x0f, 0x41, 0],
            invalid(
                "branch out of function on expression stack of size 0, but block, (I32) -> [I32] expects 1 values",
            ),
        ),
        void("return with extra values", &[0x41, 0, 0x0f], Expect::Ok),
        void(
            "end of nested blocks",
            &[0x02, 0x40, 0x02, 0x40, 0x0b, 0x0b],
            Expect::Ok,
        ),
        open(
            "unclosed block",
            &[0x02, 0x40],
            parse_error(3, "can't decode opcode"),
        ),
        open(
            "typed block type truncated heap",
            &[0x02, 0x63],
            parse_error(3, "can't get block's signature"),
        ),
        void(
            "typed block type anyref",
            &[0x02, 0x63, 0x6e],
            invalid(" block with type: () -> [RefNull] returns: 1 but stack has: 0 values"),
        ),
        void("deep nesting", &deep_nesting(2000), Expect::Ok),
    ]
}

fn deep_nesting(depth: usize) -> Vec<u8> {
    let mut code = Vec::new();
    for _ in 0..depth {
        code.extend([0x02, 0x40]);
    }
    code.extend(std::iter::repeat_n(0x0b, depth));
    code
}

fn unreachable_cases() -> Vec<Case> {
    vec![
        void("unreachable", &[0x00], Expect::Ok),
        void(
            "code after unreachable is not typed",
            &[0x00, 0x6a, 0x6a, 0x1a],
            Expect::Ok,
        ),
        void("unreachable result", &[0x00, 0x41, 0, 0x42, 0], Expect::Ok),
        case(
            "unreachable satisfies results",
            T_PAIR,
            &[0],
            &[0x00],
            Expect::Ok,
        ),
        void(
            "unreachable then a trailing end",
            &[0x00, 0x0b],
            parse_error(3, "function body size doesn't match the expected size"),
        ),
        void(
            "unreachable block",
            &[0x00, 0x02, I32, 0x0b, 0x1a],
            Expect::Ok,
        ),
        void(
            "unreachable bad block type",
            &[0x00, 0x02, 0x09, 0x0b],
            parse_error(4, "can't get inline type for Block in unreachable context"),
        ),
        void(
            "unreachable bad loop type",
            &[0x00, 0x03, 0x09, 0x0b],
            parse_error(4, "can't get inline type for Loop in unreachable context"),
        ),
        void(
            "unreachable bad if type",
            &[0x00, 0x04, 0x09, 0x0b],
            parse_error(4, "can't get inline type for If in unreachable context"),
        ),
        void(
            "unreachable branch too far",
            &[0x00, 0x0c, 9],
            parse_error(4, "br / br_if's target 9 exceeds control stack size 1"),
        ),
        void(
            "unreachable branch in nested blocks",
            &[0x00, 0x02, 0x40, 0x0c, 1, 0x0b],
            Expect::Ok,
        ),
        void(
            "unreachable branch too far in nested blocks",
            &[0x00, 0x02, 0x40, 0x0c, 2, 0x0b],
            parse_error(6, "br / br_if's target 2 exceeds control stack size 2"),
        ),
        void(
            "unreachable bad local",
            &[0x00, 0x20, 9],
            invalid("attempt to use unknown local 9, the number of locals is 0"),
        ),
        void(
            "unreachable bad global",
            &[0x00, 0x23, 9],
            invalid("9 of unknown global, limit is 4"),
        ),
        void(
            "unreachable bad call",
            &[0x00, 0x10, 99],
            parse_error(4, "function index 99 exceeds function index space 6"),
        ),
        void("unreachable return_call", &[0x00, 0x12, 2], Expect::Ok),
        void(
            "unreachable bad return_call",
            &[0x00, 0x12, 99],
            parse_error(4, "function index 99 exceeds function index space 6"),
        ),
        open(
            "unreachable truncated return_call",
            &[0x00, 0x12],
            parse_error(3, "can't parse function index"),
        ),
        void(
            "unreachable return_call_indirect",
            &[0x00, 0x13, T_VOID, 0],
            Expect::Ok,
        ),
        void(
            "unreachable bad return_call_indirect",
            &[0x00, 0x13, 0, 5],
            parse_error(5, "call_indirect's table index 5 invalid, limit is 2"),
        ),
        void(
            "unreachable return_call_indirect through an externref table",
            &[0x00, 0x13, 0, 1],
            parse_error(
                5,
                "call_indirect is only valid when a table has type funcref",
            ),
        ),
        open(
            "unreachable truncated return_call_indirect",
            &[0x00, 0x13],
            parse_error(3, "can't get call_indirect's signature index"),
        ),
        void(
            "unreachable return_call_ref",
            &[0x00, 0x15, T_I32_I32],
            Expect::Ok,
        ),
        void(
            "unreachable return_call_ref ignores the index",
            &[0x00, 0x15, 99],
            Expect::Ok,
        ),
        open(
            "unreachable truncated return_call_ref",
            &[0x00, 0x15],
            parse_error(3, "can't call_ref's signature index in unreachable context"),
        ),
        void("unreachable call_ref", &[0x00, 0x14, T_I32_I32], Expect::Ok),
        void(
            "unreachable call_ref ignores the index",
            &[0x00, 0x14, 99],
            Expect::Ok,
        ),
        open(
            "unreachable truncated call_ref",
            &[0x00, 0x14],
            parse_error(3, "can't call_ref's signature index in unreachable context"),
        ),
        void(
            "unreachable constants",
            &[
                0x00, 0x41, 0x80, 0x01, 0x42, 0x01, 0x43, 0, 0, 0, 0, 0x44, 0, 0, 0, 0, 0, 0, 0, 0,
            ],
            Expect::Ok,
        ),
        open(
            "unreachable truncated i32",
            &[0x00, 0x41],
            parse_error(3, "can't get immediate for I32Const in unreachable context"),
        ),
        open(
            "unreachable truncated i32 immediate",
            &[0x00, 0x41, 0x80],
            parse_error(4, "can't get immediate for I32Const in unreachable context"),
        ),
        open(
            "unreachable truncated i64 immediate",
            &[0x00, 0x42, 0x80],
            parse_error(4, "can't get immediate for I64Const in unreachable context"),
        ),
        open(
            "unreachable truncated f32",
            &[0x00, 0x43, 0],
            parse_error(3, "can't parse 32-bit floating-point constant"),
        ),
        void(
            "unreachable load alignment",
            &[0x00, 0x28, 9, 0],
            parse_error(
                4,
                "byte alignment 512 exceeds I32Load's natural alignment 4",
            ),
        ),
        void("unreachable load", &[0x00, 0x28, 2, 0], Expect::Ok),
        void(
            "unreachable ref.func undeclared",
            &[0x00, 0xd2, 2],
            invalid("ref.func index 2 isn't declared"),
        ),
        void(
            "unreachable ref.null bad",
            &[0x00, 0xd0, 0x7f],
            parse_error(4, "can't get heap type for RefNull in unreachable context"),
        ),
        void(
            "unreachable extended op",
            &[0x00, 0xfc, 99],
            parse_error(4, "invalid extended 0xfc op 99"),
        ),
        void("unreachable br_table", &[0x00, 0x0e, 1, 0, 0], Expect::Ok),
        open(
            "unreachable br_table truncated",
            &[0x00, 0x0e, 2, 0],
            parse_error(
                5,
                "can't get 1th target for br_table in unreachable context",
            ),
        ),
        void(
            "unreachable invalid opcode",
            &[0x00, 0xff],
            parse_error(3, "invalid opcode 255"),
        ),
        void(
            "if else after unreachable",
            &[0x41, 0, 0x04, I32, 0x00, 0x05, 0x41, 1, 0x0b, 0x1a],
            Expect::Ok,
        ),
        void(
            "unreachable then branch to a block",
            &[0x02, I32, 0x00, 0x0c, 0, 0x0b, 0x1a],
            Expect::Ok,
        ),
        void(
            "unreachable if without else needs matching types",
            &[0x41, 0, 0x04, I32, 0x00, 0x0b, 0x1a],
            invalid(" block with type: () -> [I32] returns: 1 but stack has: 0 values"),
        ),
        void(
            "unreachable else in a block",
            &[0x02, 0x40, 0x00, 0x05, 0x0b],
            invalid("else block isn't associated to an if"),
        ),
        void(
            "end of unreachable block restores types",
            &[0x00, 0x02, I32, 0x0b, 0x6a],
            Expect::Ok,
        ),
        void(
            "code is reachable again after the block",
            &[0x02, 0x40, 0x00, 0x0b, 0x6a],
            parse_error(6, "can't pop empty stack in binary right"),
        ),
        void(
            "branch makes the rest unreachable",
            &[0x02, 0x40, 0x0c, 0, 0x6a, 0x0b],
            Expect::Ok,
        ),
        void(
            "br_table makes the rest unreachable",
            &[0x02, 0x40, 0x41, 0, 0x0e, 0, 0, 0x6a, 0x0b],
            Expect::Ok,
        ),
        void(
            "return makes the rest unreachable",
            &[0x0f, 0x6a],
            Expect::Ok,
        ),
    ]
}

fn variable_cases() -> Vec<Case> {
    vec![
        case(
            "local.get parameter",
            T_I32_I32,
            &[0],
            &[0x20, 0],
            Expect::Ok,
        ),
        case(
            "local.get second parameter",
            T_I32_I64,
            &[0],
            &[0x20, 1, 0x1a],
            Expect::Ok,
        ),
        void(
            "local.get out of range",
            &[0x20, 5],
            invalid("attempt to use unknown local 5, the number of locals is 0"),
        ),
        open(
            "local.get truncated",
            &[0x20],
            parse_error(2, "can't get index for local"),
        ),
        case(
            "local.set",
            T_I32_I32,
            &[0],
            &[0x41, 1, 0x21, 0, 0x20, 0],
            Expect::Ok,
        ),
        case(
            "local.set mismatch",
            T_I32_I32,
            &[0],
            &[0x42, 0, 0x21, 0],
            invalid("set_local to type I64 expected I32"),
        ),
        case(
            "local.set empty",
            T_I32_I32,
            &[0],
            &[0x21, 0],
            parse_error(3, "can't pop empty stack in set_local"),
        ),
        void(
            "local.set out of range",
            &[0x41, 0, 0x21, 9],
            invalid("attempt to use unknown local 9, the number of locals is 0"),
        ),
        case(
            "local.tee",
            T_I32_I32,
            &[0],
            &[0x41, 1, 0x22, 0],
            Expect::Ok,
        ),
        case(
            "local.tee empty",
            T_I32_I32,
            &[0],
            &[0x22, 0],
            parse_error(3, "can't tee_local on empty expression stack"),
        ),
        case(
            "local.tee mismatch",
            T_I32_I32,
            &[0],
            &[0x42, 0, 0x22, 0],
            invalid("set_local to type I64 expected I32"),
        ),
        case(
            "declared locals",
            T_VOID,
            &[2, 2, I32, 1, F64],
            &[
                0x20, 0, 0x1a, 0x20, 2, 0x1a, 0x44, 0, 0, 0, 0, 0, 0, 0, 0, 0x21, 2,
            ],
            Expect::Ok,
        ),
        case(
            "declared local out of range",
            T_VOID,
            &[1, 2, I32],
            &[0x20, 2],
            invalid("attempt to use unknown local 2, the number of locals is 2"),
        ),
        case(
            "declared local mismatch",
            T_VOID,
            &[1, 1, F32],
            &[0x41, 0, 0x21, 0],
            invalid("set_local to type I32 expected F32"),
        ),
        case(
            "reference locals",
            T_VOID,
            &[2, 1, FUNCREF, 1, EXTERNREF],
            &[0x20, 0, 0x1a, 0x20, 1, 0x1a, 0xd0, FUNCREF, 0x21, 0],
            Expect::Ok,
        ),
        case(
            "funcref local from ref.func",
            T_VOID,
            &[1, 1, FUNCREF],
            &[0xd2, 1, 0x21, 0],
            Expect::Ok,
        ),
        void(
            "global.get",
            &[0x23, 0, 0x1a, 0x23, 1, 0x1a, 0x23, 2, 0x1a, 0x23, 3, 0x1a],
            Expect::Ok,
        ),
        void(
            "global.get out of range",
            &[0x23, 9],
            invalid("9 of unknown global, limit is 4"),
        ),
        open(
            "global.get truncated",
            &[0x23],
            parse_error(2, "can't get global's index"),
        ),
        void("global.set", &[0x42, 0, 0x24, 1], Expect::Ok),
        void(
            "global.set immutable",
            &[0x41, 0, 0x24, 0],
            invalid("set_global 0 is immutable"),
        ),
        void(
            "global.set mismatch",
            &[0x41, 0, 0x24, 1],
            invalid("set_global 1 with type I64 with a variable of type I32"),
        ),
        void(
            "global.set empty",
            &[0x24, 1],
            parse_error(3, "can't pop empty stack in set_global value"),
        ),
        void("global.set funcref", &[0xd0, FUNCREF, 0x24, 2], Expect::Ok),
        void(
            "global.set funcref from ref.func",
            &[0xd2, 1, 0x24, 2],
            Expect::Ok,
        ),
        void(
            "global.set externref with funcref",
            &[0xd0, FUNCREF, 0x24, 3],
            invalid("set_global 3 is immutable"),
        ),
        void(
            "global.set out of range",
            &[0x41, 0, 0x24, 9],
            invalid("9 of unknown global, limit is 4"),
        ),
    ]
}

fn call_cases() -> Vec<Case> {
    vec![
        void("call", &[0x10, 2], Expect::Ok),
        void("call with result", &[0x41, 0, 0x10, 0, 0x1a], Expect::Ok),
        void("call with two results", &[0x10, 4, 0x1a, 0x1a], Expect::Ok),
        void(
            "call with two parameters",
            &[0x41, 0, 0x42, 0, 0x10, 3],
            Expect::Ok,
        ),
        void(
            "call out of range",
            &[0x10, 9],
            parse_error(3, "function index 9 exceeds function index space 6"),
        ),
        open(
            "call truncated",
            &[0x10],
            parse_error(2, "can't parse function index"),
        ),
        void(
            "call missing arguments",
            &[0x10, 3],
            parse_error(
                3,
                "call function index 3 has 2 arguments, but the expression stack currently holds 0 values",
            ),
        ),
        void(
            "call argument mismatch",
            &[0x42, 0, 0x42, 0, 0x10, 3],
            invalid("argument type mismatch in call, got I64, expected I32"),
        ),
        void(
            "call arguments in the wrong order",
            &[0x42, 0, 0x41, 0, 0x10, 3],
            invalid("argument type mismatch in call, got I32, expected I64"),
        ),
        void(
            "call only sees its block",
            &[0x41, 0, 0x02, 0x40, 0x10, 0, 0x1a, 0x0b, 0x1a],
            parse_error(
                7,
                "call function index 0 has 1 arguments, but the expression stack currently holds 0 values",
            ),
        ),
        void(
            "call_indirect",
            &[0x41, 0, 0x41, 0, 0x11, T_I32_I32, 0, 0x1a],
            Expect::Ok,
        ),
        void(
            "call_indirect void",
            &[0x41, 0, 0x11, T_VOID, 0],
            Expect::Ok,
        ),
        void(
            "call_indirect missing callee",
            &[0x11, T_VOID, 0],
            parse_error(
                4,
                "call_indirect expects 1 arguments, but the expression stack currently holds 0 values",
            ),
        ),
        void(
            "call_indirect missing argument",
            &[0x41, 0, 0x11, T_I32_I32, 0],
            parse_error(
                6,
                "call_indirect expects 2 arguments, but the expression stack currently holds 1 values",
            ),
        ),
        void(
            "call_indirect callee not i32",
            &[0x42, 0, 0x11, T_VOID, 0],
            invalid("call_indirect index to type I64 expected I32"),
        ),
        void(
            "call_indirect argument mismatch",
            &[0x42, 0, 0x41, 0, 0x11, T_I32_I32, 0],
            invalid("argument type mismatch in call_indirect, got I64, expected I32"),
        ),
        void(
            "call_indirect bad type",
            &[0x41, 0, 0x11, 99, 0],
            parse_error(
                6,
                "call_indirect's signature index 99 exceeds known signatures 7",
            ),
        ),
        void(
            "call_indirect bad table",
            &[0x41, 0, 0x11, 0, 5],
            parse_error(6, "call_indirect's table index 5 invalid, limit is 2"),
        ),
        void(
            "call_indirect through an externref table",
            &[0x41, 0, 0x11, 0, 1],
            parse_error(
                6,
                "call_indirect is only valid when a table has type funcref",
            ),
        ),
        open(
            "call_indirect truncated",
            &[0x41, 0, 0x11, 0],
            parse_error(5, "can't get call_indirect's table index"),
        ),
        case(
            "call result feeds a parameter",
            T_I32_I32,
            &[0],
            &[0x20, 0, 0x10, 0, 0x10, 0],
            Expect::Ok,
        ),
    ]
}

// Direct `return_call`: function index 2 is `() -> ()`, 0 and 1 are
// `(i32) -> (i32)`, 3 is `(i32, i64) -> ()`, and 5 is the function under test.
fn return_call_cases() -> Vec<Case> {
    vec![
        void("return_call", &[0x12, 2], Expect::Ok),
        void(
            "return_call makes the following code unreachable",
            &[0x12, 2, 0x6a, 0x6a, 0x1a],
            Expect::Ok,
        ),
        case(
            "return_call with a parameter and result",
            T_I32_I32,
            &[0],
            &[0x20, 0, 0x12, 1],
            Expect::Ok,
        ),
        case(
            "return_call to an import",
            T_I32_I32,
            &[0],
            &[0x20, 0, 0x12, 0],
            Expect::Ok,
        ),
        case(
            "return_call with reference arguments and result",
            T_REFS,
            &[0],
            &[0x20, 0, 0x20, 1, 0x12, 5],
            Expect::Ok,
        ),
        case(
            "return_call with two results",
            T_PAIR,
            &[0],
            &[0x12, 4],
            Expect::Ok,
        ),
        void(
            "return_call only sees its block",
            &[0x41, 0, 0x02, 0x40, 0x12, 0, 0x1a, 0x0b, 0x1a],
            parse_error(
                7,
                "call function index 0 has 1 arguments, but the expression stack currently holds 0 values",
            ),
        ),
        void(
            "return_call out of range",
            &[0x12, 9],
            parse_error(3, "function index 9 exceeds function index space 6"),
        ),
        open(
            "return_call truncated",
            &[0x12],
            parse_error(2, "can't parse function index"),
        ),
        void(
            "return_call missing arguments",
            &[0x12, 3],
            parse_error(
                3,
                "call function index 3 has 2 arguments, but the expression stack currently holds 0 values",
            ),
        ),
        void(
            "return_call argument mismatch",
            &[0x42, 0, 0x12, 0],
            invalid("argument type mismatch in call, got I64, expected I32"),
        ),
        void(
            "return_call return count mismatch",
            &[0x41, 0, 0x12, 0],
            parse_error(
                5,
                "tail call function index 0 with return count 1, but the caller's signature has 0 return values",
            ),
        ),
        case(
            "return_call return type mismatch",
            T_REFS,
            &[0],
            &[0x41, 0, 0x12, 0],
            invalid(
                "tail call function index 0 return type mismatch: expected (ref null func), got I32",
            ),
        ),
    ]
}

// `return_call_indirect`: the callee is a table index, so every case leaves an
// `i32` on top of the arguments. The table and signature immediates are
// checked exactly as for `call_indirect`.
fn return_call_indirect_cases() -> Vec<Case> {
    vec![
        void(
            "return_call_indirect",
            &[0x41, 0, 0x13, T_VOID, 0],
            Expect::Ok,
        ),
        case(
            "return_call_indirect with an argument and result",
            T_I32_I32,
            &[0],
            &[0x20, 0, 0x41, 0, 0x13, T_I32_I32, 0, 0x6a, 0x1a],
            Expect::Ok,
        ),
        case(
            "return_call_indirect with two results",
            T_PAIR,
            &[0],
            &[0x41, 0, 0x13, T_PAIR, 0],
            Expect::Ok,
        ),
        whole(
            "return_call_indirect inside a matching block",
            T_I32_I32,
            &[0],
            &[0x02, I32, 0x20, 0, 0x41, 0, 0x13, T_I32_I32, 0, 0x0b, 0x0b],
            Expect::Ok,
        ),
        void(
            "return_call_indirect through an externref table",
            &[0x41, 0, 0x13, T_VOID, 1],
            parse_error(
                6,
                "call_indirect is only valid when a table has type funcref",
            ),
        ),
        void(
            "return_call_indirect bad table",
            &[0x41, 0, 0x13, T_VOID, 5],
            parse_error(6, "call_indirect's table index 5 invalid, limit is 2"),
        ),
        void(
            "return_call_indirect bad type",
            &[0x41, 0, 0x13, 99, 0],
            parse_error(
                6,
                "call_indirect's signature index 99 exceeds known signatures 7",
            ),
        ),
        void(
            "return_call_indirect missing callee",
            &[0x13, T_VOID, 0],
            parse_error(
                4,
                "call_indirect expects 1 arguments, but the expression stack currently holds 0 values",
            ),
        ),
        void(
            "return_call_indirect callee not i32",
            &[0x42, 0, 0x13, T_VOID, 0],
            invalid("call_indirect index to type I64 expected I32"),
        ),
        void(
            "return_call_indirect argument mismatch",
            &[0x42, 0, 0x41, 0, 0x13, T_I32_I32, 0],
            invalid("argument type mismatch in call_indirect, got I64, expected I32"),
        ),
        void(
            "return_call_indirect return count mismatch",
            &[0x41, 0, 0x41, 0, 0x13, T_I32_I32, 0],
            parse_error(
                8,
                "tail call indirect function with return count 1_s, but the caller's signature has 0 return values",
            ),
        ),
        case(
            "return_call_indirect return type mismatch",
            T_I64_I64,
            &[0],
            &[0x41, 0, 0x41, 0, 0x13, T_I32_I32, 0],
            invalid("tail call indirect return type mismatch: expected I64, got I32"),
        ),
        whole(
            "return_call_indirect uses the function signature",
            T_VOID,
            &[0],
            &[0x02, I32, 0x41, 0, 0x41, 0, 0x13, T_I32_I32, 0, 0x0b, 0x0b],
            parse_error(
                10,
                "tail call indirect function with return count 1_s, but the caller's signature has 0 return values",
            ),
        ),
        open(
            "return_call_indirect truncated signature",
            &[0x13],
            parse_error(2, "can't get call_indirect's signature index"),
        ),
        open(
            "return_call_indirect truncated table",
            &[0x13, 0],
            parse_error(3, "can't get call_indirect's table index"),
        ),
    ]
}

// `return_call_ref`: the callee is a non-null function reference of the
// signature index, which `ref.func` of a declared function produces. Function
// 1 is exported and has type 1, `(i32) -> (i32)`; function 3 is in an element
// segment and has type 2, `(i32, i64) -> ()`.
fn return_call_ref_cases() -> Vec<Case> {
    vec![
        case(
            "return_call_ref",
            T_I32_I32,
            &[0],
            &[0x20, 0, 0xd2, 1, 0x15, T_I32_I32],
            Expect::Ok,
        ),
        case(
            "return_call_ref with no results",
            T_I32_I64,
            &[0],
            &[0x20, 0, 0x20, 1, 0xd2, 3, 0x15, T_I32_I64],
            Expect::Ok,
        ),
        case(
            "return_call_ref makes the following code unreachable",
            T_I32_I32,
            &[0],
            &[0x20, 0, 0xd2, 1, 0x15, T_I32_I32, 0x6a, 0x1a],
            Expect::Ok,
        ),
        whole(
            "return_call_ref inside a matching block",
            T_I32_I32,
            &[0],
            &[0x02, I32, 0x20, 0, 0xd2, 1, 0x15, T_I32_I32, 0x0b, 0x0b],
            Expect::Ok,
        ),
        void(
            "return_call_ref out of bounds",
            &[0xd2, 1, 0x15, 99],
            invalid("call_ref index 99 is out of bounds"),
        ),
        void(
            "return_call_ref bounds are checked before the stack",
            &[0x15, 99],
            invalid("call_ref index 99 is out of bounds"),
        ),
        void(
            "return_call_ref empty stack",
            &[0x15, 0],
            parse_error(3, "can't call_ref on empty expression stack"),
        ),
        open(
            "return_call_ref truncated",
            &[0x15],
            parse_error(2, "can't get call_ref's signature index"),
        ),
        void(
            "return_call_ref of a null funcref",
            &[0xd0, FUNCREF, 0x15, 0],
            invalid(
                "invalid type for call_ref value, expected (ref null <func:0>) got (ref null func)",
            ),
        ),
        void(
            "return_call_ref of a number",
            &[0x41, 0, 0x15, 0],
            invalid("invalid type for call_ref value, expected (ref null <func:0>) got I32"),
        ),
        void(
            "return_call_ref of the wrong signature",
            &[0xd2, 1, 0x15, 0],
            invalid(
                "invalid type for call_ref value, expected (ref null <func:0>) got (ref <func:1>)",
            ),
        ),
        void(
            "return_call_ref missing arguments",
            &[0xd2, 1, 0x15, T_I32_I32],
            parse_error(
                5,
                "call_ref expects 2 arguments, but the expression stack currently holds 1 values",
            ),
        ),
        case(
            "return_call_ref argument mismatch",
            T_I32_I32,
            &[0],
            &[0x42, 0, 0xd2, 1, 0x15, T_I32_I32],
            invalid("argument type mismatch in call_ref, got I64, expected I32"),
        ),
        void(
            "return_call_ref return count mismatch",
            &[0x41, 0, 0xd2, 1, 0x15, T_I32_I32],
            parse_error(
                7,
                "tail call indirect function with return count 1_s, but the caller's signature has 0 return values",
            ),
        ),
        case(
            "return_call_ref return type mismatch",
            T_I64_I64,
            &[0],
            &[0x41, 0, 0xd2, 1, 0x15, T_I32_I32],
            invalid("tail call ref return type mismatch: expected I64, got I32"),
        ),
        whole(
            "return_call_ref uses the function signature",
            T_VOID,
            &[0],
            &[0x02, I32, 0x41, 0, 0xd2, 1, 0x15, T_I32_I32, 0x0b, 0x0b],
            parse_error(
                9,
                "tail call indirect function with return count 1_s, but the caller's signature has 0 return values",
            ),
        ),
    ]
}

// `call_ref` is the non-tail reference call: it shares the callee and argument
// checks with `return_call_ref`, pushes the results and leaves the flow
// reachable.
fn call_ref_cases() -> Vec<Case> {
    vec![
        case(
            "call_ref",
            T_I32_I32,
            &[0],
            &[0x20, 0, 0xd2, 1, 0x14, T_I32_I32],
            Expect::Ok,
        ),
        case(
            "call_ref with no results",
            T_I32_I64,
            &[0],
            &[0x20, 0, 0x20, 1, 0xd2, 3, 0x14, T_I32_I64],
            Expect::Ok,
        ),
        case(
            "call_ref result stays on the stack",
            T_I32_I32,
            &[0],
            &[0x20, 0, 0xd2, 1, 0x14, T_I32_I32, 0x41, 1, 0x6a],
            Expect::Ok,
        ),
        void(
            "call_ref result can be dropped",
            &[0x41, 0, 0xd2, 1, 0x14, T_I32_I32, 0x1a],
            Expect::Ok,
        ),
        void(
            "call_ref out of bounds",
            &[0xd2, 1, 0x14, 99],
            invalid("call_ref index 99 is out of bounds"),
        ),
        void(
            "call_ref bounds are checked before the stack",
            &[0x14, 99],
            invalid("call_ref index 99 is out of bounds"),
        ),
        void(
            "call_ref empty stack",
            &[0x14, 0],
            parse_error(3, "can't call_ref on empty expression stack"),
        ),
        open(
            "call_ref truncated",
            &[0x14],
            parse_error(2, "can't get call_ref's signature index"),
        ),
        void(
            "call_ref of a null funcref",
            &[0xd0, FUNCREF, 0x14, 0],
            invalid(
                "invalid type for call_ref value, expected (ref null <func:0>) got (ref null func)",
            ),
        ),
        void(
            "call_ref of a number",
            &[0x41, 0, 0x14, 0],
            invalid("invalid type for call_ref value, expected (ref null <func:0>) got I32"),
        ),
        void(
            "call_ref of the wrong signature",
            &[0xd2, 1, 0x14, 0],
            invalid(
                "invalid type for call_ref value, expected (ref null <func:0>) got (ref <func:1>)",
            ),
        ),
        void(
            "call_ref missing arguments",
            &[0xd2, 1, 0x14, T_I32_I32],
            parse_error(
                5,
                "call_ref expects 2 arguments, but the expression stack currently holds 1 values",
            ),
        ),
        case(
            "call_ref argument mismatch",
            T_I32_I32,
            &[0],
            &[0x42, 0, 0xd2, 1, 0x14, T_I32_I32],
            invalid("argument type mismatch in call_ref, got I64, expected I32"),
        ),
        whole(
            "call_ref inside a block",
            T_I32_I32,
            &[0],
            &[0x02, I32, 0x20, 0, 0xd2, 1, 0x14, T_I32_I32, 0x0b, 0x0b],
            Expect::Ok,
        ),
    ]
}

fn memory_cases() -> Vec<Case> {
    vec![
        void("i32.load", &[0x41, 0, 0x28, 2, 0, 0x1a], Expect::Ok),
        void("every load", &every_load(), Expect::Ok),
        void("every store", &every_store(), Expect::Ok),
        void(
            "load with offset",
            &[0x41, 0, 0x28, 2, 0xff, 0xff, 0xff, 0xff, 0x0f, 0x1a],
            Expect::Ok,
        ),
        void(
            "load offset out of range",
            &[0x41, 0, 0x28, 2, 0x80, 0x80, 0x80, 0x80, 0x10, 0x1a],
            invalid("memory offset 4294967296 is out of range for an i32 memory"),
        ),
        void(
            "load alignment too large",
            &[0x41, 0, 0x28, 3, 0],
            parse_error(5, "byte alignment 8 exceeds load's natural alignment 4"),
        ),
        void(
            "load alignment immediate",
            &[0x41, 0, 0x28, 0x80, 0x01, 0],
            parse_error(6, "byte alignment immediate 128 is too large"),
        ),
        void(
            "load with explicit memory index",
            &[0x41, 0, 0x28, 0x42, 0, 0, 0x1a],
            Expect::Ok,
        ),
        void(
            "load memory index out of range",
            &[0x41, 0, 0x28, 0x42, 1, 0],
            invalid("memory index 1 is out of range"),
        ),
        void(
            "load pointer missing",
            &[0x28, 2, 0],
            parse_error(4, "can't pop empty stack in load pointer"),
        ),
        void(
            "load pointer i64",
            &[0x42, 0, 0x28, 2, 0, 0x1a],
            invalid("I32Load pointer type mismatch"),
        ),
        open(
            "load truncated alignment",
            &[0x41, 0, 0x28],
            parse_error(4, "can't get load alignment"),
        ),
        open(
            "load truncated offset",
            &[0x41, 0, 0x28, 2],
            parse_error(5, "can't get memory offset"),
        ),
        void(
            "i64.load8_u alignment",
            &[0x41, 0, 0x31, 1, 0],
            parse_error(5, "byte alignment 2 exceeds load's natural alignment 1"),
        ),
        void("i32.store", &[0x41, 0, 0x41, 0, 0x36, 2, 0], Expect::Ok),
        void(
            "store value missing",
            &[0x36, 2, 0],
            parse_error(4, "can't pop empty stack in store value"),
        ),
        void(
            "store pointer missing",
            &[0x41, 0, 0x36, 2, 0],
            parse_error(6, "can't pop empty stack in store pointer"),
        ),
        void(
            "store value mismatch",
            &[0x41, 0, 0x42, 0, 0x36, 2, 0],
            invalid("I32Store value type mismatch"),
        ),
        void(
            "store pointer mismatch",
            &[0x42, 0, 0x41, 0, 0x36, 2, 0],
            invalid("I32Store pointer type mismatch"),
        ),
        void(
            "store alignment too large",
            &[0x41, 0, 0x41, 0, 0x3a, 1, 0],
            parse_error(7, "byte alignment 2 exceeds store's natural alignment 1"),
        ),
        void("memory.size", &[0x3f, 0, 0x1a], Expect::Ok),
        void(
            "memory.size index",
            &[0x3f, 1],
            invalid("memory index 1 is out of range"),
        ),
        open(
            "memory.size truncated",
            &[0x3f],
            parse_error(2, "can't get memory index"),
        ),
        void("memory.grow", &[0x41, 1, 0x40, 0, 0x1a], Expect::Ok),
        void(
            "memory.grow i64",
            &[0x42, 0, 0x40, 0],
            invalid("grow_memory with non-i32 delta argument has type: I64"),
        ),
        void(
            "memory.grow empty",
            &[0x40, 0],
            parse_error(
                3,
                "can't pop empty stack in expect an i32 argument to grow_memory on the stack",
            ),
        ),
    ]
}

fn every_load() -> Vec<u8> {
    let mut code = Vec::new();
    for (op, alignment) in [
        (0x28, 2),
        (0x29, 3),
        (0x2a, 2),
        (0x2b, 3),
        (0x2c, 0),
        (0x2d, 0),
        (0x2e, 1),
        (0x2f, 1),
        (0x30, 0),
        (0x31, 0),
        (0x32, 1),
        (0x33, 1),
        (0x34, 2),
        (0x35, 2),
    ] {
        code.extend([0x41, 0, op, alignment, 0, 0x1a]);
    }
    code
}

fn every_store() -> Vec<u8> {
    let mut code = Vec::new();
    for (op, value, alignment) in [
        (0x36, [0x41, 0], 2),
        (0x37, [0x42, 0], 3),
        (0x3a, [0x41, 0], 0),
        (0x3b, [0x41, 0], 1),
        (0x3c, [0x42, 0], 0),
        (0x3d, [0x42, 0], 1),
        (0x3e, [0x42, 0], 2),
    ] {
        code.extend([0x41, 0]);
        code.extend(value);
        code.extend([op, alignment, 0]);
    }
    code.extend([0x41, 0, 0x43, 0, 0, 0, 0, 0x38, 2, 0]);
    code.extend([0x41, 0, 0x44, 0, 0, 0, 0, 0, 0, 0, 0, 0x39, 3, 0]);
    code
}

fn reference_cases() -> Vec<Case> {
    vec![
        void("ref.null func", &[0xd0, FUNCREF, 0x1a], Expect::Ok),
        void("ref.null extern", &[0xd0, EXTERNREF, 0x1a], Expect::Ok),
        void(
            "ref.null bad",
            &[0xd0, 0x7f],
            parse_error(
                3,
                "ref.null heaptype must be funcref, externref or type_idx",
            ),
        ),
        void("ref.null typed", &[0xd0, 0x00, 0x1a], Expect::Ok),
        void("ref.null eq", &[0xd0, 0x6d, 0x1a], Expect::Ok),
        void(
            "ref.null typed heap out of range",
            &[0xd0, 0x63, 0x1a],
            parse_error(
                3,
                "ref.null heaptype must be funcref, externref or type_idx",
            ),
        ),
        void(
            "ref.null typed heap anyref",
            &[0xd0, 0x6e, 0x1a],
            Expect::Ok,
        ),
        open(
            "ref.null truncated",
            &[0xd0],
            parse_error(
                2,
                "ref.null heaptype must be funcref, externref or type_idx",
            ),
        ),
        void("ref.is_null", &[0xd0, FUNCREF, 0xd1, 0x1a], Expect::Ok),
        void(
            "ref.is_null of i32",
            &[0x41, 0, 0xd1],
            invalid("ref.is_null to type I32 expected a reference type"),
        ),
        void(
            "ref.is_null empty",
            &[0xd1],
            parse_error(2, "can't pop empty stack in ref.is_null"),
        ),
        void(
            "ref.func declared by an export",
            &[0xd2, 1, 0x1a],
            Expect::Ok,
        ),
        void(
            "ref.func declared by an element",
            &[0xd2, 3, 0x1a],
            Expect::Ok,
        ),
        void(
            "ref.func undeclared",
            &[0xd2, 2, 0x1a],
            invalid("ref.func index 2 isn't declared"),
        ),
        void(
            "ref.func out of range",
            &[0xd2, 99],
            parse_error(3, "can't get index for ref.func"),
        ),
        open(
            "ref.func truncated",
            &[0xd2],
            parse_error(2, "can't get index for ref.func"),
        ),
        void(
            "ref.func is a funcref",
            &[0x02, FUNCREF, 0xd2, 1, 0x0b, 0x1a],
            Expect::Ok,
        ),
        void(
            "ref.func is not an i32",
            &[0x02, I32, 0xd2, 1, 0x0b, 0x1a],
            invalid("control flow returns with unexpected type. (ref <func:1>) is not a I32"),
        ),
        void(
            "ref.is_null of ref.func",
            &[0xd2, 1, 0xd1, 0x1a],
            Expect::Ok,
        ),
        void(
            "table.get",
            &[0x41, 0, 0x25, 0, 0x1a, 0x41, 0, 0x25, 1, 0x1a],
            Expect::Ok,
        ),
        void(
            "table.get out of range",
            &[0x41, 0, 0x25, 5],
            invalid("table index 5 is invalid, limit is 2"),
        ),
        void(
            "table.get empty",
            &[0x25, 0],
            parse_error(3, "can't pop empty stack in table.get"),
        ),
        void(
            "table.get index i64",
            &[0x42, 0, 0x25, 0],
            invalid("table.get index to type I64 expected I32"),
        ),
        open(
            "table.get truncated",
            &[0x41, 0, 0x25],
            parse_error(4, "can't parse table index"),
        ),
        void("table.set", &[0x41, 0, 0xd0, FUNCREF, 0x26, 0], Expect::Ok),
        void(
            "table.set externref",
            &[0x41, 0, 0xd0, EXTERNREF, 0x26, 1],
            Expect::Ok,
        ),
        void(
            "table.set nonnull",
            &[0x41, 0, 0xd2, 1, 0x26, 0],
            Expect::Ok,
        ),
        void(
            "table.set wrong reference",
            &[0x41, 0, 0xd0, EXTERNREF, 0x26, 0],
            invalid("table.set value to type (ref null extern) expected (ref null func)"),
        ),
        void(
            "table.set wrong value",
            &[0x41, 0, 0x41, 0, 0x26, 0],
            invalid("table.set value to type I32 expected (ref null func)"),
        ),
        void(
            "table.set index i64",
            &[0x42, 0, 0xd0, FUNCREF, 0x26, 0],
            invalid("table.set index to type I64 expected I32"),
        ),
        void(
            "table.set empty",
            &[0x26, 0],
            parse_error(3, "can't pop empty stack in table.set"),
        ),
        case("reference parameters", T_REFS, &[0], &[0x20, 0], Expect::Ok),
        case(
            "reference parameter of the wrong kind",
            T_REFS,
            &[0],
            &[0x20, 1],
            invalid(
                "control flow returns with unexpected type. (ref null extern) is not a (ref null func)",
            ),
        ),
    ]
}

fn bulk_cases() -> Vec<Case> {
    vec![
        void(
            "memory.fill",
            &[0x41, 0, 0x41, 0, 0x41, 0, 0xfc, 11, 0],
            Expect::Ok,
        ),
        void(
            "memory.fill index",
            &[0x41, 0, 0x41, 0, 0x41, 0, 0xfc, 11, 1],
            invalid("memory index 1 is out of range"),
        ),
        void(
            "memory.fill empty",
            &[0xfc, 11, 0],
            parse_error(4, "can't pop empty stack in memory.fill"),
        ),
        void(
            "memory.fill types",
            &[0x42, 0, 0x41, 0, 0x41, 0, 0xfc, 11, 0],
            invalid("memory.fill dstAddress to type I64 expected I32"),
        ),
        void(
            "memory.copy",
            &[0x41, 0, 0x41, 0, 0x41, 0, 0xfc, 10, 0, 0],
            Expect::Ok,
        ),
        void(
            "memory.copy types",
            &[0x41, 0, 0x41, 0, 0x42, 0, 0xfc, 10, 0, 0],
            invalid("memory.copy size to type I64 expected I32"),
        ),
        void(
            "memory.init",
            &[0x41, 0, 0x41, 0, 0x41, 0, 0xfc, 8, 0, 0],
            Expect::Ok,
        ),
        void(
            "memory.init segment",
            &[0x41, 0, 0x41, 0, 0x41, 0, 0xfc, 8, 1, 0],
            invalid("data segment index 1 is invalid, limit is 1"),
        ),
        void(
            "memory.init types",
            &[0x41, 0, 0x42, 0, 0x41, 0, 0xfc, 8, 0, 0],
            invalid("memory.init src address to type I64 expected I32"),
        ),
        void("data.drop", &[0xfc, 9, 0], Expect::Ok),
        void(
            "data.drop out of range",
            &[0xfc, 9, 1],
            invalid("data segment index 1 is invalid, limit is 1"),
        ),
        void(
            "table.init",
            &[0x41, 0, 0x41, 0, 0x41, 0, 0xfc, 12, 0, 0],
            Expect::Ok,
        ),
        void(
            "table.init element out of range",
            &[0xfc, 12, 5, 0],
            invalid("element index 5 is invalid, limit is 2"),
        ),
        void(
            "table.init type mismatch",
            &[0xfc, 12, 1, 0],
            invalid(
                "table.init requires table's type \"(ref null func)\" and element's type \"(ref null extern)\" are the same",
            ),
        ),
        void(
            "table.init externref",
            &[0x41, 0, 0x41, 0, 0x41, 0, 0xfc, 12, 1, 1],
            Expect::Ok,
        ),
        void("elem.drop", &[0xfc, 13, 1], Expect::Ok),
        void(
            "elem.drop out of range",
            &[0xfc, 13, 2],
            invalid("element index 2 is invalid, limit is 2"),
        ),
        void(
            "table.copy",
            &[0x41, 0, 0x41, 0, 0x41, 0, 0xfc, 14, 0, 0],
            Expect::Ok,
        ),
        void(
            "table.copy mismatch",
            &[0xfc, 14, 0, 1],
            invalid("type mismatch at table.copy. got (ref null extern) and (ref null func)"),
        ),
        void(
            "table.copy out of range",
            &[0xfc, 14, 5, 0],
            invalid("table index 5 is invalid, limit is 2"),
        ),
        void(
            "table.grow",
            &[0xd0, FUNCREF, 0x41, 1, 0xfc, 15, 0, 0x1a],
            Expect::Ok,
        ),
        void(
            "table.grow fill",
            &[0x41, 0, 0x41, 1, 0xfc, 15, 0],
            invalid("table.grow expects fill value of type (ref null func) got I32"),
        ),
        void(
            "table.grow delta",
            &[0xd0, FUNCREF, 0x42, 1, 0xfc, 15, 0],
            invalid("table.grow expects an i32 delta value, got I64"),
        ),
        void("table.size", &[0xfc, 16, 1, 0x1a], Expect::Ok),
        void(
            "table.fill",
            &[0x41, 0, 0xd0, FUNCREF, 0x41, 1, 0xfc, 17, 0],
            Expect::Ok,
        ),
        void(
            "table.fill offset",
            &[0x42, 0, 0xd0, FUNCREF, 0x41, 1, 0xfc, 17, 0],
            invalid("table.fill expects an I32 offset value, got I64"),
        ),
        void(
            "table.fill count",
            &[0x41, 0, 0xd0, FUNCREF, 0x42, 1, 0xfc, 17, 0],
            invalid("table.fill expects an I32 count value, got I64"),
        ),
        void(
            "saturating truncation",
            &[
                0x43, 0, 0, 0, 0, 0xfc, 0, 0x1a, 0x44, 0, 0, 0, 0, 0, 0, 0, 0, 0xfc, 7, 0x1a,
            ],
            Expect::Ok,
        ),
        void(
            "saturating truncation mismatch",
            &[0x41, 0, 0xfc, 0],
            invalid(
                "trunc-saturated value type mismatch. Expected: F32 but expression stack has I32",
            ),
        ),
        void(
            "saturating truncation empty",
            &[0xfc, 0],
            parse_error(3, "can't pop empty stack in unary"),
        ),
        void(
            "extended opcode invalid",
            &[0xfc, 99],
            parse_error(3, "invalid 0xfc extended op 99"),
        ),
        void(
            "extended opcode 18",
            &[0xfc, 18],
            parse_error(3, "invalid 0xfc extended op 18"),
        ),
        open(
            "extended opcode truncated",
            &[0xfc],
            parse_error(2, "can't parse 0xfc extended opcode"),
        ),
    ]
}

/// Exception instructions after `unreachable`, which the engine still checks.
fn unreachable_exception_cases() -> Vec<Case> {
    vec![
        void(
            "unreachable rethrow outside a catch",
            &[0x00, 0x09, 0],
            invalid("rethrow doesn't refer to a catch block"),
        ),
        void(
            "unreachable catch at the top level reads its tag first",
            &[0x00, 0x07, 0],
            invalid("exception index 0 is invalid, limit is 0"),
        ),
        void(
            "unreachable catch_all at the top level",
            &[0x00, 0x19],
            invalid("catch block isn't associated to a try"),
        ),
    ]
}

fn unsupported_cases() -> Vec<Case> {
    let mut cases = vec![
        void("try", &[0x06, 0x40, 0x0b], Expect::Ok),
        void(
            "throw",
            &[0x08, 0],
            invalid("exception index 0 is invalid, limit is 0"),
        ),
        void(
            "ref.eq",
            &[0xd3],
            parse_error(2, "can't pop empty stack in ref.eq"),
        ),
        void("br_on_null", &[0xd0, 0x70, 0xd5, 0, 0x1a], Expect::Ok),
        void(
            "gc prefix",
            &[0xfb, 0],
            invalid("struct.new index 11 is out of bound"),
        ),
        void(
            "simd opcode the engine lacks",
            &[0xfd, 0x9a, 0x01],
            parse_error(4, "invalid extended simd op 154"),
        ),
        void(
            "vector splat of nothing",
            &[0xfd, 0x11],
            parse_error(3, "can't pop empty stack in select condition"),
        ),
        void(
            "atomic prefix",
            &[0xfe, 0],
            parse_error(
                4,
                "byte alignment 2048 does not match against atomic op's natural alignment 4",
            ),
        ),
        void(
            "wide arithmetic",
            &[0xfc, 19],
            parse_error(3, "can't pop empty stack in i64.add128/sub128"),
        ),
        case("v128 local", T_VOID, &[1, 1, 0x7b], &[], Expect::Ok),
        case(
            "typed reference local",
            T_VOID,
            &[1, 1, 0x64, 0],
            &[],
            Expect::Ok,
        ),
        void(
            "v128 block type",
            &[0x02, 0x7b, 0x0b],
            invalid(" block with type: () -> [V128] returns: 1 but stack has: 0 values"),
        ),
        void("unreachable try", &[0x00, 0x06, 0x40, 0x0b], Expect::Ok),
        void(
            "unreachable gc prefix",
            &[0x00, 0xfb],
            parse_error(
                4,
                "can't get type index immediate for array.get in unreachable context",
            ),
        ),
    ];
    // Unsupported does not hide an earlier failure.
    cases.push(void(
        "an earlier error comes first",
        &[0x6a, 0x06],
        parse_error(2, "can't pop empty stack in binary right"),
    ));
    cases
}

/// The encoded vector of local groups.
fn local_groups(groups: &[(u32, u8)]) -> Vec<u8> {
    let mut out = leb(groups.len() as u32);
    for &(count, ty) in groups {
        out.extend(leb(count));
        out.push(ty);
    }
    out
}

fn locals_cases() -> Vec<Case> {
    let mut get_last = vec![0x20];
    get_last.extend(leb(49_998));
    get_last.push(0x1a);
    vec![
        case(
            "many locals",
            T_VOID,
            &local_groups(&[(49_999, I32)]),
            &get_last,
            Expect::Ok,
        ),
        case(
            "exactly the most locals",
            T_VOID,
            &local_groups(&[(50_000, I32)]),
            &[],
            Expect::Ok,
        ),
        case(
            "too many locals",
            T_VOID,
            &local_groups(&[(50_001, I32)]),
            &[],
            parse_error(
                4,
                "Function's number of locals is too big 50001 maximum 50000",
            ),
        ),
        case(
            "locals sum too big",
            T_VOID,
            &local_groups(&[(30_000, I32), (30_000, I32)]),
            &[],
            parse_error(
                8,
                "Function's number of locals is too big 60000 maximum 50000",
            ),
        ),
        case(
            "parameters count towards the most locals",
            T_I32_I32,
            &local_groups(&[(50_000, I32)]),
            &[0x20, 0],
            parse_error(
                4,
                "Function's number of locals is too big 50001 maximum 50000",
            ),
        ),
        case(
            "locals truncated type",
            T_VOID,
            &[1],
            &[],
            parse_error(2, "can't get Function local's type in group 0"),
        ),
        case(
            "locals bad type",
            T_VOID,
            &[1, 1, 0x40],
            &[],
            parse_error(3, "can't get Function local's type in group 0"),
        ),
        case(
            "locals bad kind",
            T_VOID,
            &[1, 1, 0x41],
            &[],
            parse_error(3, "can't get Function local's type in group 0"),
        ),
        case(
            "empty groups",
            T_VOID,
            &[2, 0, I32, 0, I64],
            &[],
            Expect::Ok,
        ),
        case(
            "parameters count as locals",
            T_I32_I64,
            &[0],
            &[0x20, 1, 0x1a, 0x20, 2],
            invalid("attempt to use unknown local 2, the number of locals is 2"),
        ),
        case(
            "nullable typed reference local",
            T_VOID,
            &[1, 1, 0x63, 0x00],
            &[0xd0, 0x00, 0x21, 0],
            Expect::Ok,
        ),
        case(
            "non-null typed reference local",
            T_VOID,
            &[1, 1, 0x64, 0x00],
            &[],
            Expect::Ok,
        ),
        whole(
            "typed reference local truncated heap",
            T_VOID,
            &[1, 1, 0x63],
            &[],
            parse_error(3, "can't get Function local's type in group 0"),
        ),
        whole(
            "typed reference local heap out of range",
            T_VOID,
            &[1, 1, 0x63, 0x63],
            &[],
            parse_error(4, "can't get Function local's type in group 0"),
        ),
        whole(
            "typed reference local anyref",
            T_VOID,
            &[1, 1, 0x63, 0x6e],
            &[],
            parse_error(4, "can't decode opcode"),
        ),
    ]
}

// ----- tests -----

fn run(case: &Case) -> Result<(), Error> {
    let bytes = case.module();
    let module = parse(&bytes).unwrap_or_else(|error| {
        panic!("{}: the fixture does not parse: {error}", case.name);
    });
    validate_function(&module, &bytes, TEST_FUNCTION)
}

fn matches_expectation(result: &Result<(), Error>, expect: &Expect) -> bool {
    match (result, expect) {
        (Ok(()), Expect::Ok) => true,
        (Err(error), Expect::Parse(offset, message)) => {
            error.kind == ErrorKind::Parse && error.offset == *offset && error.message == *message
        }
        (Err(error), Expect::Invalid(message)) => {
            error.kind == ErrorKind::Validation && error.message == *message
        }
        _ => false,
    }
}

#[test]
fn corpus_agrees_with_expectations() {
    let cases = corpus();
    assert!(
        cases.len() > 280,
        "the corpus shrank to {} cases",
        cases.len()
    );
    let mut failures = Vec::new();
    for case in &cases {
        let result = run(case);
        if !matches_expectation(&result, &case.expect) {
            failures.push(format!(
                "{}: expected {:?}, got {:?}",
                case.name, case.expect, result
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} cases disagree:\n{}",
        failures.len(),
        cases.len(),
        failures.join("\n")
    );
}

#[test]
fn corpus_names_are_unique() {
    let mut names: Vec<_> = corpus().into_iter().map(|case| case.name).collect();
    names.sort();
    let before = names.len();
    names.dedup();
    assert_eq!(before, names.len(), "two cases share a name");
}

/// A tiny module with type 0 `() -> ()`, one function of that type, and the
/// given exports and body. Table sections are left out, which the shared
/// fixture cannot express because it always has two tables.
fn one_function_module(exported: bool, code: &[u8]) -> Vec<u8> {
    let mut out = vec![0, 0x61, 0x73, 0x6d, 1, 0, 0, 0];
    out.extend(section(1, &vector(&[func_type(&[], &[])])));
    out.extend(section(3, &vector(&[vec![0]])));
    if exported {
        out.extend(section(7, &vector(&[vec![1, b'f', 0, 0]])));
    }
    out.extend(section(10, &vector(&[body(&[0], code)])));
    out
}

#[test]
fn return_call_ref_does_not_require_a_table() {
    // Function 0 is exported, which declares it for `ref.func`; the tail call
    // goes through the reference, not a table.
    let bytes = one_function_module(true, &[0xd2, 0, 0x15, 0, 0x0b]);
    let module = parse(&bytes).unwrap();
    assert_eq!(validate_function(&module, &bytes, 0), Ok(()));
}

#[test]
fn return_call_indirect_requires_a_table() {
    // The engine rejects the instruction before reading its operands, so the
    // offset is just past the opcode.
    let bytes = one_function_module(false, &[0x13, 0, 0, 0x0b]);
    let module = parse(&bytes).unwrap();
    let error = validate_function(&module, &bytes, 0).unwrap_err();
    assert_eq!(error.kind, ErrorKind::Parse);
    assert_eq!(error.offset, 2);
    assert_eq!(
        error.message,
        "call_indirect is only valid when a table is defined or imported"
    );
}

/// A module with the given encoded types, function type indices, exports and
/// encoded bodies. Unlike the shared fixture it can declare typed references.
fn custom_module(
    types: &[Vec<u8>],
    functions: &[u8],
    exports: &[Vec<u8>],
    bodies: &[Vec<u8>],
) -> Vec<u8> {
    custom_module_with(types, functions, &[], &[], exports, bodies)
}

/// Like [`custom_module`] with an element section and table section.
fn custom_module_with(
    types: &[Vec<u8>],
    functions: &[u8],
    tables: &[Vec<u8>],
    elements: &[Vec<u8>],
    exports: &[Vec<u8>],
    bodies: &[Vec<u8>],
) -> Vec<u8> {
    let mut out = vec![0, 0x61, 0x73, 0x6d, 1, 0, 0, 0];
    out.extend(section(1, &vector(types)));
    let funcs: Vec<Vec<u8>> = functions.iter().map(|&ty| vec![ty]).collect();
    out.extend(section(3, &vector(&funcs)));
    if !tables.is_empty() {
        out.extend(section(4, &vector(tables)));
    }
    if !exports.is_empty() {
        out.extend(section(7, &vector(exports)));
    }
    if !elements.is_empty() {
        out.extend(section(9, &vector(elements)));
    }
    out.extend(section(10, &vector(bodies)));
    out
}

#[test]
fn call_ref_accepts_a_non_null_typed_parameter() {
    // Type 1 takes `(ref 0)`; the body calls it through the parameter.
    let types = [func_type(&[], &[]), typed_func_type(&[&[0x64, 0x00]], &[])];
    let bodies = [body(&[0], &[0x0b]), body(&[0], &[0x20, 0, 0x14, 0, 0x0b])];
    let bytes = custom_module(&types, &[0, 1], &[], &bodies);
    let module = parse(&bytes).unwrap();
    assert_eq!(validate_function(&module, &bytes, 1), Ok(()));
}

#[test]
fn call_ref_accepts_a_nullable_typed_parameter() {
    // `(ref null $t)` matches the engine's nullable callee type; a null is a
    // run-time trap, not a validation failure.
    let types = [func_type(&[], &[]), typed_func_type(&[&[0x63, 0x00]], &[])];
    let bodies = [body(&[0], &[0x0b]), body(&[0], &[0x20, 0, 0x14, 0, 0x0b])];
    let bytes = custom_module(&types, &[0, 1], &[], &bodies);
    let module = parse(&bytes).unwrap();
    assert_eq!(validate_function(&module, &bytes, 1), Ok(()));
}

#[test]
fn typed_reference_locals_are_defaultable() {
    let types = [func_type(&[], &[])];
    let exports = [vec![1, b'f', 0, 0]];
    // One local of `(ref null 0)`, initialised from `ref.func 0`.
    let locals = [1, 1, 0x63, 0x00];
    let code = [0xd2, 0, 0x21, 0, 0x20, 0, 0xd1, 0x1a, 0x0b];
    let bytes = custom_module(&types, &[0], &exports, &[body(&locals, &code)]);
    let module = parse(&bytes).unwrap();
    assert_eq!(validate_function(&module, &bytes, 0), Ok(()));
}

#[test]
fn non_null_typed_locals_require_initialization_before_read() {
    let types = [func_type(&[], &[])];
    // One local of `(ref 0)`, which needs initialization tracking.
    let locals = [1, 1, 0x64, 0x00];
    let bytes = custom_module(&types, &[0], &[], &[body(&locals, &[0x0b])]);
    validate(&bytes).unwrap();
    let bytes = custom_module(&types, &[0], &[], &[body(&locals, &[0x20, 0, 0x1a, 0x0b])]);
    let module = parse(&bytes).unwrap();
    let error = validate_function(&module, &bytes, 0).unwrap_err();
    assert_eq!(error.kind, ErrorKind::Validation);
    assert_eq!(
        error.message,
        "non-defaultable function local 0 is accessed before initialization"
    );
}

#[test]
fn typed_reference_results_are_checked() {
    let types = [func_type(&[], &[]), typed_func_type(&[], &[&[0x63, 0x00]])];
    let good = custom_module(&types, &[1], &[], &[body(&[0], &[0xd0, 0x00, 0x0b])]);
    let module = parse(&good).unwrap();
    assert_eq!(validate_function(&module, &good, 0), Ok(()));

    let bad = custom_module(&types, &[1], &[], &[body(&[0], &[0xd0, 0x70, 0x0b])]);
    let module = parse(&bad).unwrap();
    let error = validate_function(&module, &bad, 0).unwrap_err();
    assert_eq!(error.kind, ErrorKind::Validation);
    assert_eq!(
        error.message,
        "control flow returns with unexpected type. (ref null func) is not a (ref null <func:0>)"
    );
}

#[test]
fn typed_reference_block_signatures_are_checked() {
    let types = [func_type(&[], &[])];
    let good = custom_module(
        &types,
        &[0],
        &[],
        &[body(
            &[0],
            &[0x02, 0x63, 0x00, 0xd0, 0x00, 0x0b, 0x1a, 0x0b],
        )],
    );
    let module = parse(&good).unwrap();
    assert_eq!(validate_function(&module, &good, 0), Ok(()));

    let bad = custom_module(
        &types,
        &[0],
        &[],
        &[body(
            &[0],
            &[0x02, 0x63, 0x00, 0xd0, 0x70, 0x0b, 0x1a, 0x0b],
        )],
    );
    let module = parse(&bad).unwrap();
    let error = validate_function(&module, &bad, 0).unwrap_err();
    assert_eq!(error.kind, ErrorKind::Validation);
    assert!(error.message.contains("(ref null <func:0>)"), "{error:?}");
}

#[test]
fn duplicate_function_signatures_share_a_canonical_type() {
    // Types 0 and 1 are structurally identical. A reference to a function of
    // type 0 is usable by `call_ref 1` and `return_call_ref 1`.
    let types = [func_type(&[I32], &[I32]), func_type(&[I32], &[I32])];
    let exports = [vec![1, b'f', 0, 0]];
    let first = body(&[0], &[0x20, 0, 0x0b]);
    let call = custom_module(
        &types,
        &[0, 1],
        &exports,
        &[
            first.clone(),
            body(&[0], &[0x20, 0, 0xd2, 0, 0x14, 1, 0x0b]),
        ],
    );
    let module = parse(&call).unwrap();
    assert_eq!(validate_function(&module, &call, 1), Ok(()));

    let tail = custom_module(
        &types,
        &[0, 1],
        &exports,
        &[first, body(&[0], &[0x20, 0, 0xd2, 0, 0x15, 1, 0x0b])],
    );
    let module = parse(&tail).unwrap();
    assert_eq!(validate_function(&module, &tail, 1), Ok(()));
}

#[test]
fn a_distinct_function_signature_does_not_match_a_reference() {
    let types = [
        func_type(&[I32], &[I32]),
        func_type(&[I32], &[I32]),
        func_type(&[], &[]),
    ];
    let exports = [vec![1, b'f', 0, 0]];
    let bodies = [
        body(&[0], &[0x20, 0, 0x0b]),
        body(&[0], &[0x20, 0, 0xd2, 0, 0x14, 2, 0x0b]),
    ];
    let bytes = custom_module(&types, &[0, 1], &exports, &bodies);
    let module = parse(&bytes).unwrap();
    let error = validate_function(&module, &bytes, 1).unwrap_err();
    assert_eq!(error.kind, ErrorKind::Validation);
    assert_eq!(
        error.message,
        "invalid type for call_ref value, expected (ref null <func:2>) got (ref <func:0>)"
    );
}

#[test]
fn call_indirect_accepts_a_typed_function_table() {
    // A table of `(ref null 0)` is still a function table for call_indirect.
    let types = [func_type(&[], &[])];
    let table = vec![0x63, 0x00, 0, 1];
    let bodies = [body(&[0], &[0x41, 0, 0x11, 0, 0, 0x0b])];
    let bytes = custom_module_with(&types, &[0], &[table], &[], &[], &bodies);
    let module = parse(&bytes).unwrap();
    assert_eq!(validate_function(&module, &bytes, 0), Ok(()));
}

#[test]
fn table_get_yields_a_typed_reference_for_call_ref() {
    let types = [func_type(&[], &[])];
    let table = vec![0x63, 0x00, 0, 1];
    let bodies = [body(&[0], &[0x41, 0, 0x25, 0, 0x14, 0, 0x0b])];
    let bytes = custom_module_with(&types, &[0], &[table], &[], &[], &bodies);
    let module = parse(&bytes).unwrap();
    assert_eq!(validate_function(&module, &bytes, 0), Ok(()));
}

#[test]
fn table_set_checks_typed_subtypes() {
    let types = [func_type(&[], &[])];
    let table = vec![0x63, 0x00, 0, 1];
    let exports = [vec![1, b'f', 0, 0]];
    let good = custom_module_with(
        &types,
        &[0],
        std::slice::from_ref(&table),
        &[],
        &exports,
        &[body(&[0], &[0x41, 0, 0xd2, 0, 0x26, 0, 0x0b])],
    );
    let module = parse(&good).unwrap();
    assert_eq!(validate_function(&module, &good, 0), Ok(()));

    let bad = custom_module_with(
        &types,
        &[0],
        &[table],
        &[],
        &[],
        &[body(&[0], &[0x41, 0, 0xd0, 0x70, 0x26, 0, 0x0b])],
    );
    let module = parse(&bad).unwrap();
    let error = validate_function(&module, &bad, 0).unwrap_err();
    assert_eq!(
        error.message,
        "table.set value to type (ref null func) expected (ref null <func:0>)"
    );
}

#[test]
fn typed_reference_block_type_index_uses_the_signature() {
    let types = [func_type(&[], &[]), typed_func_type(&[&[0x63, 0x00]], &[])];
    let good = custom_module(
        &types,
        &[0, 1],
        &[],
        &[
            body(&[0], &[0x0b]),
            body(&[0], &[0xd0, 0x00, 0x02, 1, 0x1a, 0x0b, 0x0b]),
        ],
    );
    let module = parse(&good).unwrap();
    assert_eq!(validate_function(&module, &good, 1), Ok(()));

    let bad = custom_module(
        &types,
        &[0, 1],
        &[],
        &[
            body(&[0], &[0x0b]),
            body(&[0], &[0xd0, 0x70, 0x02, 1, 0x1a, 0x0b, 0x0b]),
        ],
    );
    let module = parse(&bad).unwrap();
    let error = validate_function(&module, &bad, 1).unwrap_err();
    assert_eq!(error.kind, ErrorKind::Validation);
    assert!(
        error.message.contains("(ref null <func:0>)") && error.message.contains("(ref null func)"),
        "{error:?}"
    );
}

#[test]
fn table_init_accepts_a_typed_element_segment() {
    let types = [func_type(&[], &[])];
    let table = vec![0x63, 0x00, 0, 1];
    // Passive segment of type `(ref 0)` with one `ref.func 0`.
    let element = vec![5, 0x64, 0x00, 1, 0xd2, 0, 0x0b];
    let bodies = [body(
        &[0],
        &[0x41, 0, 0x41, 0, 0x41, 0, 0xfc, 12, 0, 0, 0x0b],
    )];
    let bytes = custom_module_with(&types, &[0], &[table], &[element], &[], &bodies);
    let module = parse(&bytes).unwrap();
    assert_eq!(validate_function(&module, &bytes, 0), Ok(()));
}

#[test]
fn errors_carry_the_function_index_of_the_engine() {
    let case = void("x", &[0x6a], Expect::Ok);
    let error = run(&case).unwrap_err();
    assert_eq!(error.function, TEST_FUNCTION);
    assert_eq!(
        error.to_string(),
        "WebAssembly.Module doesn't parse at byte 2: can't pop empty stack in binary right, in function at index 4"
    );
    let case = void("x", &[0x41, 0, 0x99], Expect::Ok);
    assert_eq!(
        run(&case).unwrap_err().to_string(),
        "WebAssembly.Module doesn't validate: F64Abs value type mismatch, in function at index 4"
    );
}

#[test]
fn validate_checks_structure_first_and_then_bodies() {
    let good = void("good", &[0x41, 0, 0x1a], Expect::Ok).module();
    assert_eq!(validate(&good), Ok(()));
    let bad = void("bad", &[0x6a], Expect::Ok).module();
    assert!(matches!(validate(&bad), Err(ValidateError::Function(_))));
    let mut broken = good.clone();
    broken[0] = 1;
    assert!(matches!(validate(&broken), Err(ValidateError::Module(_))));
}

#[test]
fn the_first_failing_function_is_reported() {
    // Two bad functions: the helper at index 2 (type 0, empty) is made bad by
    // replacing the body of the function under test only, so check the order
    // with an unsupported body in front of a malformed one.
    let mut bytes = void("x", &[0x6a], Expect::Ok).module();
    let module = parse(&bytes).unwrap();
    let helper = module.function_bodies[1].clone();
    // The helper is `0, end` (two bytes); make it `0, ref.eq`.
    assert_eq!(helper.len(), 2);
    bytes[helper.start + 1] = 0xd3;
    let module = parse(&bytes).unwrap();
    let error = validate_bodies(&module, &bytes).unwrap_err();
    assert_eq!(error.kind, ErrorKind::Parse);
    assert_eq!(error.function, 1);
}

#[test]
fn bodies_outside_the_input_are_reported_not_trusted() {
    let bytes = void("x", &[], Expect::Ok).module();
    let module = parse(&bytes).unwrap();
    let error = validate_function(&module, &bytes[..bytes.len() - 20], 4).unwrap_err();
    assert_eq!(error.kind, ErrorKind::Validation);
    let error = validate_function(&module, &bytes, 99).unwrap_err();
    assert_eq!(error.kind, ErrorKind::Validation);
}

#[test]
fn br_table_counts_do_not_allocate() {
    // 2^29 targets on a ten byte body: the loop stops at the end of the body.
    let case = void(
        "x",
        &[0x41, 0, 0x0e, 0xff, 0xff, 0xff, 0xff, 0x01, 0],
        Expect::Ok,
    );
    let error = run(&case).unwrap_err();
    assert_eq!(error.kind, ErrorKind::Parse);
}

#[test]
fn a_long_body_stays_linear() {
    // One million pushes and drops.
    let mut code = Vec::new();
    for _ in 0..500_000 {
        code.extend([0x41, 0]);
    }
    code.extend(std::iter::repeat_n(0x1a, 500_000));
    let result = run(&void("x", &code, Expect::Ok));
    assert!(result.is_ok(), "{result:?}");
}

#[test]
fn deep_blocks_do_not_recurse() {
    let result = run(&void("x", &deep_nesting(200_000), Expect::Ok));
    assert!(result.is_ok(), "{result:?}");
}

#[test]
fn deep_ifs_stay_linear() {
    // Each `if` has the previous block's values as its parameters; none of
    // them is copied.
    let mut code = Vec::new();
    for _ in 0..100_000 {
        code.extend([0x41, 0, 0x04, 0x40]);
    }
    code.extend(std::iter::repeat_n(0x0b, 100_000));
    let result = run(&void("x", &code, Expect::Ok));
    assert!(result.is_ok(), "{result:?}");
}

#[test]
fn every_truncation_of_every_body_fails_cleanly() {
    for case in corpus() {
        let body = [case.locals.clone(), case.code.clone()].concat();
        for length in 0..body.len() {
            let truncated = Case {
                locals: Vec::new(),
                code: body[..length].to_vec(),
                ..case.clone()
            };
            let bytes = fixture(case.ty, &truncated.code, &[]);
            if let Ok(module) = parse(&bytes) {
                // Must not panic, whatever the verdict.
                let _ = validate_bodies(&module, &bytes);
            }
        }
    }
}

#[test]
fn every_byte_substitution_of_every_body_is_handled() {
    for case in corpus() {
        let body = [case.locals.clone(), case.code.clone()].concat();
        for position in 0..body.len() {
            for replacement in [0x00, 0x01, 0x0b, 0x20, 0x40, 0x41, 0x7f, 0x80, 0xfc, 0xff] {
                let mut mutated = body.clone();
                mutated[position] = replacement;
                let bytes = fixture(case.ty, &mutated, &[]);
                if let Ok(module) = parse(&bytes) {
                    let _ = validate_bodies(&module, &bytes);
                }
            }
        }
    }
}
