// SPDX-License-Identifier: BSD-3-Clause
//! Focused tests for the ARM64 Wasm backend: encoder words, frame layout,
//! checked lowering, traps and bounded interpreter comparison.

use super::encoder::{AArch64Encoder, Condition, DataSize, Gpr, LogicalOp, MemOp, MemSize, Shift};
use super::frame::FrameLayout;
use super::lower::{LowerError, LoweredFunction, Op, TrapKind, TypeSeq, lower_function};
use super::reference::evaluate;
use crate::wasm_exec::{CallError, Instance, Trap, Value};
use crate::wasm_module::{self, ValType};

const HEADER: [u8; 8] = [0, b'a', b's', b'm', 1, 0, 0, 0];
const I32: u8 = 0x7f;
const I64: u8 = 0x7e;

fn sleb(mut value: i64) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        let sign = byte & 0x40 != 0;
        if (value == 0 && !sign) || (value == -1 && sign) {
            out.push(byte);
            return out;
        }
        out.push(byte | 0x80);
    }
}

fn leb(mut value: u32) -> Vec<u8> {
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
    out.extend_from_slice(payload);
    out
}

fn vector(items: &[Vec<u8>]) -> Vec<u8> {
    let mut out = leb(items.len() as u32);
    for item in items {
        out.extend_from_slice(item);
    }
    out
}

fn func_type(params: &[u8], results: &[u8]) -> Vec<u8> {
    let mut out = vec![0x60];
    out.extend(leb(params.len() as u32));
    out.extend_from_slice(params);
    out.extend(leb(results.len() as u32));
    out.extend_from_slice(results);
    out
}

fn body(locals: &[u8], code: &[u8]) -> Vec<u8> {
    let mut out = locals.to_vec();
    out.extend_from_slice(code);
    let mut sized = leb(out.len() as u32);
    sized.extend(out);
    sized
}

/// A module with one exported function `f` of the given type.
fn module_for(params: &[u8], results: &[u8], locals: &[u8], code: &[u8]) -> Vec<u8> {
    let mut out = HEADER.to_vec();
    out.extend(section(1, &vector(&[func_type(params, results)])));
    out.extend(section(3, &vector(&[vec![0]])));
    out.extend(section(7, &vector(&[vec![1, b'f', 0, 0]])));
    out.extend(section(10, &vector(&[body(locals, code)])));
    out
}

fn lower(bytes: &[u8]) -> LoweredFunction {
    let module = wasm_module::parse(bytes).expect("fixture parses");
    crate::wasm_validate::validate_bodies(&module, bytes).expect("fixture validates");
    lower_function(&module, bytes, 0).expect("fixture lowers")
}

fn interpreter(bytes: &[u8], args: &[Value]) -> Result<Vec<Value>, CallError> {
    interpreter_export(bytes, "f", args)
}

fn interpreter_export(bytes: &[u8], name: &str, args: &[Value]) -> Result<Vec<Value>, CallError> {
    let mut instance = Instance::new(bytes).expect("fixture instantiates");
    instance.call(name, args)
}

fn word(enc: &AArch64Encoder, index: usize) -> u32 {
    let bytes = &enc.bytes()[index * 4..index * 4 + 4];
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

#[test]
fn encoder_words_match_the_architecture() {
    let mut enc = AArch64Encoder::new();
    enc.add_imm(DataSize::X, Gpr::X0, Gpr::X1, 1, 0).unwrap();
    assert_eq!(word(&enc, 0), 0x9100_0420); // add x0, x1, #1
    enc.mov_reg(DataSize::X, Gpr::X0, Gpr::X1);
    assert_eq!(word(&enc, 1), 0xaa01_03e0); // mov x0, x1
    enc.ret(Gpr::LR);
    assert_eq!(word(&enc, 2), 0xd65f_03c0); // ret
    enc.brk(0);
    assert_eq!(word(&enc, 3), 0xd420_0000); // brk #0
    enc.divide(DataSize::W, false, Gpr::X0, Gpr::X1, Gpr::X2);
    assert_eq!(word(&enc, 4), 0x1ac2_0820); // udiv w0, w1, w2
    enc.divide(DataSize::W, true, Gpr::X0, Gpr::X1, Gpr::X2);
    assert_eq!(word(&enc, 5), 0x1ac2_0c20); // sdiv w0, w1, w2
    enc.logical_shifted(
        DataSize::W,
        LogicalOp::And,
        Gpr::X0,
        Gpr::X1,
        Gpr::X2,
        Shift::Lsl,
        0,
        false,
    )
    .unwrap();
    assert_eq!(word(&enc, 6), 0x0a02_0020); // and w0, w1, w2
    enc.load_store_unsigned(MemSize::W, MemOp::Load, Gpr::X0, Gpr::X1, 4)
        .unwrap();
    assert_eq!(word(&enc, 7), 0xb940_0420); // ldr w0, [x1, #4]
    enc.emit_instruction_word(
        super::encoder::cset_word(DataSize::W, Gpr::X0, Condition::Eq).unwrap(),
    );
    assert_eq!(word(&enc, 8), 0x1a9f_17e0); // cset w0, eq
    enc.load_store_unsigned(MemSize::B, MemOp::LoadSigned, Gpr::X0, Gpr::X1, 0)
        .unwrap();
    assert_eq!(word(&enc, 9), 0x3980_0020); // ldrsb w0, [x1]
    enc.load_store_unsigned(MemSize::B, MemOp::LoadSignedTo64, Gpr::X0, Gpr::X1, 0)
        .unwrap();
    assert_eq!(word(&enc, 10), 0x39c0_0020); // ldrsb x0, [x1]
    enc.load_store_unsigned(MemSize::W, MemOp::LoadSigned, Gpr::X0, Gpr::X1, 0)
        .unwrap();
    assert_eq!(word(&enc, 11), 0xb980_0020); // ldrsw x0, [x1]
}

#[test]
fn frame_layout_aligns_and_places_slots() {
    let layout = FrameLayout::new(2, 3);
    assert_eq!(layout.bytes, 128);
    assert_eq!(layout.local_offset(0), 80);
    assert_eq!(layout.local_offset(1), 88);
    assert_eq!(layout.stack_offset(0), 96);
    assert_eq!(layout.stack_offset(2), 112);
}

#[test]
fn straight_line_i32_arithmetic_matches_the_interpreter() {
    let cases: [(&[u8], i32); 6] = [
        (&[0x41, 7, 0x41, 5, 0x6a, 0x0b], 12),
        (&[0x41, 7, 0x41, 5, 0x6b, 0x0b], 2),
        (&[0x41, 7, 0x41, 5, 0x6c, 0x0b], 35),
        (&[0x41, 7, 0x41, 5, 0x6d, 0x0b], 1),
        (&[0x41, 7, 0x41, 5, 0x6f, 0x0b], 2),
        (&[0x41, 7, 0x41, 5, 0x71, 0x0b], 5),
    ];
    for (code, expected) in cases {
        let bytes = module_for(&[], &[I32], &[0], code);
        let lowered = lower(&bytes);
        let reference = evaluate(&lowered.instructions, &[]).unwrap();
        assert_eq!(reference, [i64::from(expected)], "{code:02x?}");
        assert_eq!(
            interpreter(&bytes, &[]).unwrap(),
            [Value::I32(expected)],
            "{code:02x?}"
        );
    }
}

#[test]
fn comparisons_and_shifts_match_the_interpreter() {
    let cases: [(&[u8], i32); 6] = [
        (&[0x41, 0x7f, 0x41, 1, 0x48, 0x0b], 1),           // -1 <_s 1
        (&[0x41, 0x7f, 0x41, 1, 0x49, 0x0b], 0),           // -1 <_u 1
        (&[0x41, 1, 0x45, 0x0b], 0),                       // 1 == 0
        (&[0x41, 1, 0x41, 3, 0x74, 0x0b], 8),              // 1 << 3
        (&[0x41, 0x7f, 0x41, 1, 0x75, 0x0b], -1),          // -1 >>_s 1
        (&[0x41, 0x7f, 0x41, 1, 0x76, 0x0b], 0x7fff_ffff), // -1 >>_u 1
    ];
    for (code, expected) in cases {
        let bytes = module_for(&[], &[I32], &[0], code);
        let lowered = lower(&bytes);
        assert_eq!(
            evaluate(&lowered.instructions, &[]).unwrap(),
            [i64::from(expected)]
        );
        assert_eq!(interpreter(&bytes, &[]).unwrap(), [Value::I32(expected)]);
    }
}

#[test]
fn i64_arithmetic_matches_the_interpreter() {
    let code = [0x42, 7, 0x42, 5, 0x7e, 0x0b]; // i64.mul
    let bytes = module_for(&[], &[I64], &[0], &code);
    let lowered = lower(&bytes);
    assert_eq!(evaluate(&lowered.instructions, &[]).unwrap(), [35]);
    assert_eq!(interpreter(&bytes, &[]).unwrap(), [Value::I64(35)]);
}

#[test]
fn locals_and_tee_match_the_interpreter() {
    // (param i32) (result i32), one i32 local.
    let code = [0x20, 0, 0x22, 1, 0x41, 2, 0x6a, 0x0b];
    let bytes = module_for(&[I32], &[I32], &[1, 1, I32], &code);
    let lowered = lower(&bytes);
    assert_eq!(evaluate(&lowered.instructions, &[41, 0]).unwrap(), [43]);
    assert_eq!(
        interpreter(&bytes, &[Value::I32(41)]).unwrap(),
        [Value::I32(43)]
    );
}

#[test]
fn division_by_zero_and_overflow_are_traps() {
    let zero = [0x41, 7, 0x41, 0, 0x6d, 0x0b];
    let bytes = module_for(&[], &[I32], &[0], &zero);
    let lowered = lower(&bytes);
    assert_eq!(
        evaluate(&lowered.instructions, &[]),
        Err(TrapKind::IntegerDivideByZero)
    );
    assert!(
        lowered
            .traps
            .iter()
            .any(|site| site.kind == TrapKind::IntegerDivideByZero)
    );
    assert!(matches!(
        interpreter(&bytes, &[]),
        Err(CallError::Trap(Trap::DivisionByZero))
    ));

    let overflow = [0x41, 0x80, 0x80, 0x80, 0x80, 0x78, 0x41, 0x7f, 0x6d, 0x0b];
    let bytes = module_for(&[], &[I32], &[0], &overflow);
    let lowered = lower(&bytes);
    assert_eq!(
        evaluate(&lowered.instructions, &[]),
        Err(TrapKind::IntegerOverflow)
    );
    assert!(matches!(
        interpreter(&bytes, &[]),
        Err(CallError::Trap(Trap::IntegerOverflow))
    ));
}

#[test]
fn unreachable_and_return_are_lowered() {
    let bytes = module_for(&[], &[I32], &[0], &[0x00, 0x0b]);
    let lowered = lower(&bytes);
    assert_eq!(lowered.instructions[0].op, Op::Unreachable);
    assert_eq!(
        evaluate(&lowered.instructions, &[]),
        Err(TrapKind::Unreachable)
    );

    let bytes = module_for(&[], &[I32], &[0], &[0x41, 3, 0x0f, 0x41, 4, 0x0b]);
    let lowered = lower(&bytes);
    assert_eq!(evaluate(&lowered.instructions, &[]).unwrap(), [3]);
    assert_eq!(interpreter(&bytes, &[]).unwrap(), [Value::I32(3)]);
}

#[test]
fn deep_expression_spills_to_the_frame() {
    let mut code = Vec::new();
    for _ in 0..30 {
        code.extend([0x41, 1]);
    }
    code.extend(std::iter::repeat_n(0x6a, 29));
    code.push(0x0b);
    let bytes = module_for(&[], &[I32], &[0], &code);
    let lowered = lower(&bytes);
    assert_eq!(lowered.max_stack, 30);
    assert_eq!(lowered.layout.stack_slots, 30);
    assert!(lowered.layout.bytes > 88);
    assert!(lowered.spills > 0);
    assert_eq!(evaluate(&lowered.instructions, &[]).unwrap(), [30]);
    assert_eq!(interpreter(&bytes, &[]).unwrap(), [Value::I32(30)]);
}

#[test]
fn unsupported_instructions_are_reported() {
    // Extern references are outside the implemented scalar subset.
    let bytes = module_for(&[], &[], &[0], &[0xd0, 0x6f, 0x1a, 0x0b]);
    let module = wasm_module::parse(&bytes).unwrap();
    crate::wasm_validate::validate_bodies(&module, &bytes).unwrap();
    assert!(matches!(
        lower_function(&module, &bytes, 0),
        Err(LowerError::Unsupported(_))
    ));
}

#[test]
fn non_numeric_signatures_are_unsupported() {
    let bytes = module_for(&[0x70], &[I32], &[0], &[0x41, 0, 0x0b]);
    let module = wasm_module::parse(&bytes).unwrap();
    crate::wasm_validate::validate_bodies(&module, &bytes).unwrap();
    assert!(matches!(
        lower_function(&module, &bytes, 0),
        Err(LowerError::Unsupported(_))
    ));
}

#[test]
fn lowered_types_are_integer_only() {
    assert_eq!(Op::I32Add.result(), Some(ValType::I32));
    assert_eq!(Op::I64Add.result(), Some(ValType::I64));
    assert_eq!(Op::I32Eq.result(), Some(ValType::I32));
    assert_eq!(Op::Drop.result(), None);
}

#[test]
fn void_if_without_else_matches_the_interpreter() {
    // (param i32) (result i32), one local.
    let code = [
        0x41, 0, 0x21, 1, // result = 0
        0x20, 0, 0x04, 0x40, // if param
        0x41, 7, 0x21, 1,    // result = 7
        0x0b, // end if
        0x20, 1, 0x0b,
    ];
    let bytes = module_for(&[I32], &[I32], &[1, 1, I32], &code);
    let lowered = lower(&bytes);
    assert_eq!(evaluate(&lowered.instructions, &[0, 0]).unwrap(), [0]);
    assert_eq!(evaluate(&lowered.instructions, &[1, 0]).unwrap(), [7]);
    assert_eq!(
        interpreter(&bytes, &[Value::I32(0)]).unwrap(),
        [Value::I32(0)]
    );
    assert_eq!(
        interpreter(&bytes, &[Value::I32(1)]).unwrap(),
        [Value::I32(7)]
    );
}

#[test]
fn void_if_with_else_matches_the_interpreter() {
    let code = [
        0x20, 0, 0x04, 0x40, // if param
        0x41, 7, 0x21, 1,    // then: 7
        0x05, // else
        0x41, 9, 0x21, 1,    // else: 9
        0x0b, // end if
        0x20, 1, 0x0b,
    ];
    let bytes = module_for(&[I32], &[I32], &[1, 1, I32], &code);
    let lowered = lower(&bytes);
    assert_eq!(evaluate(&lowered.instructions, &[1, 0]).unwrap(), [7]);
    assert_eq!(evaluate(&lowered.instructions, &[0, 0]).unwrap(), [9]);
    assert_eq!(
        interpreter(&bytes, &[Value::I32(1)]).unwrap(),
        [Value::I32(7)]
    );
    assert_eq!(
        interpreter(&bytes, &[Value::I32(0)]).unwrap(),
        [Value::I32(9)]
    );
}

#[test]
fn block_branch_skips_to_the_end() {
    let code = [
        0x41, 1, // base value
        0x02, 0x40, // block
        0x41, 5, 0x1a, // 5; drop
        0x0c, 0,    // br 0
        0x0b, // end block
        0x41, 2, 0x6a, 0x0b,
    ];
    let bytes = module_for(&[], &[I32], &[0], &code);
    let lowered = lower(&bytes);
    assert_eq!(evaluate(&lowered.instructions, &[]).unwrap(), [3]);
    assert_eq!(interpreter(&bytes, &[]).unwrap(), [Value::I32(3)]);
}

#[test]
fn loop_branch_if_falls_through() {
    let code = [
        0x03, 0x40, // loop
        0x41, 0, // false condition
        0x0d, 0,    // br_if 0
        0x0b, // end loop
        0x41, 42, 0x0b,
    ];
    let bytes = module_for(&[], &[I32], &[0], &code);
    let lowered = lower(&bytes);
    assert_eq!(evaluate(&lowered.instructions, &[]).unwrap(), [42]);
    assert_eq!(interpreter(&bytes, &[]).unwrap(), [Value::I32(42)]);
}

#[test]
fn block_branch_if_takes_the_branch() {
    let code = [
        0x41, 0, 0x21, 1, // result = 0
        0x02, 0x40, // block
        0x20, 0, 0x0d, 0, // br_if 0
        0x41, 5, 0x21, 1,    // skipped when the branch is taken
        0x0b, // end block
        0x20, 1, 0x0b,
    ];
    let bytes = module_for(&[I32], &[I32], &[1, 1, I32], &code);
    let lowered = lower(&bytes);
    assert_eq!(evaluate(&lowered.instructions, &[1, 0]).unwrap(), [0]);
    assert_eq!(evaluate(&lowered.instructions, &[0, 0]).unwrap(), [5]);
    assert_eq!(
        interpreter(&bytes, &[Value::I32(1)]).unwrap(),
        [Value::I32(0)]
    );
    assert_eq!(
        interpreter(&bytes, &[Value::I32(0)]).unwrap(),
        [Value::I32(5)]
    );
}

#[test]
fn multi_depth_branch_carries_a_value_to_an_outer_block() {
    let code = [
        0x02, I32, // block (result i32)
        0x02, I32, // block (result i32)
        0x41, 7, // 7
        0x0c, 1,    // br 1: carry 7 to the outer end
        0x0b, // end inner
        0x0b, // end outer
        0x0b,
    ];
    let bytes = module_for(&[], &[I32], &[0], &code);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    assert_eq!(evaluate(&lowered.instructions, &[]).unwrap(), [7]);
    assert_eq!(emulate(&lowered, &mut memory, &[]).unwrap(), 7);
    assert_eq!(interpreter(&bytes, &[]).unwrap(), [Value::I32(7)]);
}

#[test]
fn value_carrying_block_and_if_join_match_the_interpreter() {
    let block = [0x02, I32, 0x41, 42, 0x0b, 0x0b];
    let bytes = module_for(&[], &[I32], &[0], &block);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    assert_eq!(evaluate(&lowered.instructions, &[]).unwrap(), [42]);
    assert_eq!(emulate(&lowered, &mut memory, &[]).unwrap(), 42);
    assert_eq!(interpreter(&bytes, &[]).unwrap(), [Value::I32(42)]);

    let if_else = [
        0x20, 0, 0x04, I32, // if (result i32)
        0x41, 1,    // then: 1
        0x05, // else
        0x41, 2, // else: 2
        0x0b, 0x0b,
    ];
    let bytes = module_for(&[I32], &[I32], &[0], &if_else);
    let lowered = lower(&bytes);
    for condition in [0i64, 1, -1] {
        let value = emulate(&lowered, &mut memory, &[condition]).unwrap();
        assert_eq!(
            interpreter(&bytes, &[Value::I32(condition as i32)]).unwrap(),
            [i32_value(value)]
        );
    }
}

#[test]
fn br_if_carries_the_top_value_without_clobbering_the_fallthrough_stack() {
    let code = [
        0x02, I32, // block (result i32)
        0x41, 10, // extra value below the branch value
        0x41, 20, // branch value
        0x20, 0, // condition
        0x0d, 0,    // br_if 0
        0x1a, // drop the branch value on fallthrough
        0x0b, // end block
        0x0b,
    ];
    let bytes = module_for(&[I32], &[I32], &[0], &code);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    assert_eq!(emulate(&lowered, &mut memory, &[1]).unwrap(), 20);
    assert_eq!(emulate(&lowered, &mut memory, &[0]).unwrap(), 10);
    assert_eq!(evaluate(&lowered.instructions, &[1]).unwrap(), [20]);
    assert_eq!(evaluate(&lowered.instructions, &[0]).unwrap(), [10]);
    assert_eq!(
        interpreter(&bytes, &[Value::I32(1)]).unwrap(),
        [Value::I32(20)]
    );
    assert_eq!(
        interpreter(&bytes, &[Value::I32(0)]).unwrap(),
        [Value::I32(10)]
    );
}

#[test]
fn select_chooses_between_integer_operands() {
    let code = [0x20, 0, 0x20, 1, 0x20, 2, 0x1b, 0x0b];
    let bytes = module_for(&[I32, I32, I32], &[I32], &[0], &code);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    for condition in [0i64, 1, -1] {
        let value = emulate(&lowered, &mut memory, &[11, 22, condition]).unwrap();
        assert_eq!(
            interpreter(
                &bytes,
                &[Value::I32(11), Value::I32(22), Value::I32(condition as i32)]
            )
            .unwrap(),
            [i32_value(value)]
        );
    }
}

fn module_for_memory(params: &[u8], results: &[u8], locals: &[u8], code: &[u8]) -> Vec<u8> {
    module_for_memory_pages(params, results, locals, code, 1)
}

fn module_for_memory_pages(
    params: &[u8],
    results: &[u8],
    locals: &[u8],
    code: &[u8],
    pages: u8,
) -> Vec<u8> {
    let mut out = HEADER.to_vec();
    out.extend(section(1, &vector(&[func_type(params, results)])));
    out.extend(section(3, &vector(&[vec![0]])));
    out.extend(section(5, &[1, 0, pages]));
    out.extend(section(7, &vector(&[vec![1, b'f', 0, 0]])));
    out.extend(section(10, &vector(&[body(locals, code)])));
    out
}

#[test]
fn memory_store_and_load_match_the_interpreter() {
    let code = [
        0x41, 0, 0x41, 42, 0x36, 2, 0, // store 42 at 0
        0x41, 0, 0x28, 2, 0, // load at 0
        0x0b,
    ];
    let bytes = module_for_memory(&[], &[I32], &[0], &code);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    assert_eq!(
        crate::wasm_arm64::reference::evaluate_memory(&lowered.instructions, &[], &mut memory)
            .unwrap(),
        [42]
    );
    assert_eq!(interpreter(&bytes, &[]).unwrap(), [Value::I32(42)]);
    assert!(
        lowered
            .traps
            .iter()
            .any(|site| site.kind == TrapKind::OutOfBoundsMemory)
    );
}

#[test]
fn memory_out_of_bounds_traps() {
    let code = [0x41, 0xff, 0xff, 0x03, 0x28, 2, 0, 0x0b]; // load 4 at 65535
    let bytes = module_for_memory(&[], &[I32], &[0], &code);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    assert_eq!(
        crate::wasm_arm64::reference::evaluate_memory(&lowered.instructions, &[], &mut memory),
        Err(TrapKind::OutOfBoundsMemory)
    );
    assert!(matches!(
        interpreter(&bytes, &[]),
        Err(CallError::Trap(Trap::OutOfBoundsMemory))
    ));
}

#[test]
fn memory_size_matches_the_interpreter() {
    let code = [0x3f, 0, 0x0b];
    let bytes = module_for_memory(&[], &[I32], &[0], &code);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    assert_eq!(
        crate::wasm_arm64::reference::evaluate_memory(&lowered.instructions, &[], &mut memory)
            .unwrap(),
        [1]
    );
    assert_eq!(interpreter(&bytes, &[]).unwrap(), [Value::I32(1)]);
}

#[test]
fn narrow_memory_access_and_offsets_match_the_interpreter() {
    let code = [
        0x41, 0, 0x41, 0xb4, 0x24, 0x3b, 1, 0, // store16 0x1234 at 0
        0x41, 0, 0x2f, 1, 0, // load16_u at 0
        0x0b,
    ];
    let bytes = module_for_memory(&[], &[I32], &[0], &code);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    assert_eq!(
        crate::wasm_arm64::reference::evaluate_memory(&lowered.instructions, &[], &mut memory)
            .unwrap(),
        [0x1234]
    );
    assert_eq!(interpreter(&bytes, &[]).unwrap(), [Value::I32(0x1234)]);

    let code = [
        0x41, 0, 0x41, 7, 0x36, 2, 4, // store 7 at offset 4
        0x41, 4, 0x28, 2, 0, // load at pointer 4
        0x0b,
    ];
    let bytes = module_for_memory(&[], &[I32], &[0], &code);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    assert_eq!(
        crate::wasm_arm64::reference::evaluate_memory(&lowered.instructions, &[], &mut memory)
            .unwrap(),
        [7]
    );
    assert_eq!(interpreter(&bytes, &[]).unwrap(), [Value::I32(7)]);
}

#[test]
fn large_memory_offset_is_guarded() {
    let good = [0x41, 0, 0x28, 2, 0xfc, 0xff, 0x03, 0x0b]; // offset 65532, 4 bytes
    let bytes = module_for_memory(&[], &[I32], &[0], &good);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    assert_eq!(
        crate::wasm_arm64::reference::evaluate_memory(&lowered.instructions, &[], &mut memory)
            .unwrap(),
        [0]
    );
    assert_eq!(interpreter(&bytes, &[]).unwrap(), [Value::I32(0)]);

    let bad = [0x41, 0, 0x28, 2, 0xfd, 0xff, 0x03, 0x0b]; // offset 65533
    let bytes = module_for_memory(&[], &[I32], &[0], &bad);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    assert_eq!(
        crate::wasm_arm64::reference::evaluate_memory(&lowered.instructions, &[], &mut memory),
        Err(TrapKind::OutOfBoundsMemory)
    );
    assert!(matches!(
        interpreter(&bytes, &[]),
        Err(CallError::Trap(Trap::OutOfBoundsMemory))
    ));
}

#[test]
fn i64_memory_access_matches_the_interpreter() {
    let code = [
        0x41, 0, 0x42, 42, 0x37, 3, 0, // store i64 42 at 0
        0x41, 0, 0x29, 3, 0, // load i64 at 0
        0x0b,
    ];
    let bytes = module_for_memory(&[], &[I64], &[0], &code);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    assert_eq!(
        crate::wasm_arm64::reference::evaluate_memory(&lowered.instructions, &[], &mut memory)
            .unwrap(),
        [42]
    );
    assert_eq!(interpreter(&bytes, &[]).unwrap(), [Value::I64(42)]);
}

#[test]
fn i64_division_remainder_and_comparisons_match_the_interpreter() {
    let cases: [(&[u8], u8, i64); 3] = [
        (&[0x42, 7, 0x42, 2, 0x7f, 0x0b], I64, 3),    // i64.div_s
        (&[0x42, 7, 0x42, 2, 0x81, 0x0b], I64, 1),    // i64.rem_s
        (&[0x42, 0x7f, 0x42, 1, 0x53, 0x0b], I32, 1), // i64.lt_s
    ];
    for (code, result_type, expected) in cases {
        let bytes = module_for(&[], &[result_type], &[0], code);
        let lowered = lower(&bytes);
        assert_eq!(evaluate(&lowered.instructions, &[]).unwrap(), [expected]);
        let value = if result_type == I32 {
            Value::I32(expected as i32)
        } else {
            Value::I64(expected)
        };
        assert_eq!(interpreter(&bytes, &[]).unwrap(), [value]);
    }
}

#[test]
fn local_set_matches_the_interpreter() {
    let code = [0x20, 0, 0x21, 1, 0x41, 3, 0x20, 1, 0x6a, 0x0b];
    let bytes = module_for(&[I32], &[I32], &[1, 1, I32], &code);
    let lowered = lower(&bytes);
    assert_eq!(evaluate(&lowered.instructions, &[39, 0]).unwrap(), [42]);
    assert_eq!(
        interpreter(&bytes, &[Value::I32(39)]).unwrap(),
        [Value::I32(42)]
    );
}

#[test]
fn trap_sites_point_at_brk_words() {
    let zero = [0x41, 7, 0x41, 0, 0x6d, 0x0b];
    let bytes = module_for(&[], &[I32], &[0], &zero);
    let lowered = lower(&bytes);
    assert!(!lowered.traps.is_empty());
    for site in &lowered.traps {
        assert_eq!(
            u32::from_le_bytes(
                lowered.bytes[site.offset..site.offset + 4]
                    .try_into()
                    .unwrap()
            ),
            0xd420_0000,
            "{site:?}"
        );
    }

    let out_of_bounds = [0x41, 0xff, 0xff, 0x03, 0x28, 2, 0, 0x0b];
    let bytes = module_for_memory(&[], &[I32], &[0], &out_of_bounds);
    let lowered = lower(&bytes);
    for site in &lowered.traps {
        assert_eq!(
            u32::from_le_bytes(
                lowered.bytes[site.offset..site.offset + 4]
                    .try_into()
                    .unwrap()
            ),
            0xd420_0000,
            "{site:?}"
        );
    }
}

#[test]
fn frame_prologue_and_epilogue_are_emitted() {
    let bytes = module_for(&[], &[I32], &[0], &[0x41, 1, 0x0b]);
    let lowered = lower(&bytes);
    let first = u32::from_le_bytes(lowered.bytes[0..4].try_into().unwrap());
    // sub sp, sp, #frame (unsigned immediate form).
    assert_eq!(first & 0xffc0_03ff, 0xd100_03ff);
    assert_eq!(first & 0x003f_fc00, (lowered.layout.bytes & 0xfff) << 10);
    let last = u32::from_le_bytes(lowered.bytes[lowered.bytes.len() - 4..].try_into().unwrap());
    assert_eq!(last, 0xd65f_03c0); // ret
}

#[test]
fn memory_size_tracks_the_declared_pages() {
    let code = [0x3f, 0, 0x0b];
    let bytes = module_for_memory_pages(&[], &[I32], &[0], &code, 2);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 2 * 65536];
    assert_eq!(
        crate::wasm_arm64::reference::evaluate_memory(&lowered.instructions, &[], &mut memory)
            .unwrap(),
        [2]
    );
    assert_eq!(interpreter(&bytes, &[]).unwrap(), [Value::I32(2)]);
}

fn emulate(
    lowered: &LoweredFunction,
    memory: &mut [u8],
    args: &[i64],
) -> Result<u64, super::emulate::EmuError> {
    super::emulate::run(lowered, memory, args, super::emulate::DEFAULT_STEP_LIMIT)
        .map(|emulation| emulation.value)
}

fn i32_value(value: u64) -> Value {
    Value::I32(value as u32 as i32)
}

#[test]
fn emulator_runs_straight_line_arithmetic() {
    let code = [0x20, 0, 0x20, 1, 0x6c, 0x41, 7, 0x6a, 0x0b];
    let bytes = module_for(&[I32, I32], &[I32], &[0], &code);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    for (lhs, rhs) in [(3i64, 4i64), (-5, 9), (1 << 20, 3)] {
        let value = emulate(&lowered, &mut memory, &[lhs, rhs]).unwrap();
        assert_eq!(
            interpreter(&bytes, &[Value::I32(lhs as i32), Value::I32(rhs as i32)]).unwrap(),
            [i32_value(value)]
        );
    }
}

#[test]
fn emulator_runs_deep_expression_with_spills() {
    let mut code = Vec::new();
    for _ in 0..30 {
        code.extend([0x41, 1]);
    }
    code.extend([0x6a; 29]);
    code.push(0x0b);
    let bytes = module_for(&[], &[I32], &[0], &code);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    let value = emulate(&lowered, &mut memory, &[]).unwrap();
    assert_eq!(value, 30);
    assert_eq!(interpreter(&bytes, &[]).unwrap(), [Value::I32(30)]);
}

#[test]
fn emulator_runs_if_else_and_block_branches() {
    let if_code = [
        0x20, 0, 0x04, 0x40, // if param
        0x41, 7, 0x21, 1,    // then: 7
        0x05, // else
        0x41, 9, 0x21, 1,    // else: 9
        0x0b, // end if
        0x20, 1, 0x0b,
    ];
    let bytes = module_for(&[I32], &[I32], &[1, 1, I32], &if_code);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    for condition in [0i64, 1, -1] {
        let value = emulate(&lowered, &mut memory, &[condition]).unwrap();
        assert_eq!(
            interpreter(&bytes, &[Value::I32(condition as i32)]).unwrap(),
            [i32_value(value)]
        );
    }

    let block_code = [
        0x41, 1, // base value
        0x02, 0x40, // block
        0x41, 5, 0x1a, // 5; drop
        0x0c, 0,    // br 0
        0x0b, // end block
        0x41, 2, 0x6a, 0x0b,
    ];
    let bytes = module_for(&[], &[I32], &[0], &block_code);
    let lowered = lower(&bytes);
    assert_eq!(emulate(&lowered, &mut memory, &[]).unwrap(), 3);
    assert_eq!(interpreter(&bytes, &[]).unwrap(), [Value::I32(3)]);
}

#[test]
fn emulator_runs_loop_branch_and_conditional_branch() {
    let loop_code = [
        0x03, 0x40, // loop
        0x41, 0, // false condition
        0x0d, 0,    // br_if 0
        0x0b, // end loop
        0x41, 42, 0x0b,
    ];
    let bytes = module_for(&[], &[I32], &[0], &loop_code);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    assert_eq!(emulate(&lowered, &mut memory, &[]).unwrap(), 42);
    assert_eq!(interpreter(&bytes, &[]).unwrap(), [Value::I32(42)]);

    let branch_code = [
        0x41, 0, 0x21, 1, // result = 0
        0x02, 0x40, // block
        0x20, 0, 0x0d, 0, // br_if 0
        0x41, 5, 0x21, 1,    // skipped when the branch is taken
        0x0b, // end block
        0x20, 1, 0x0b,
    ];
    let bytes = module_for(&[I32], &[I32], &[1, 1, I32], &branch_code);
    let lowered = lower(&bytes);
    for condition in [0i64, 1] {
        let value = emulate(&lowered, &mut memory, &[condition]).unwrap();
        assert_eq!(
            interpreter(&bytes, &[Value::I32(condition as i32)]).unwrap(),
            [i32_value(value)]
        );
    }
}

#[test]
fn emulator_runs_i64_arithmetic_and_shifts() {
    let code = [
        0x20, 0, 0x20, 1, 0x7e, // i64.mul
        0x42, 3, 0x86, // i64.shl
        0x42, 1, 0x7c, // i64.add
        0x0b,
    ];
    let bytes = module_for(&[I64, I64], &[I64], &[0], &code);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    for (lhs, rhs) in [(2i64, 5i64), (-3, 7), (1 << 40, 3)] {
        let value = emulate(&lowered, &mut memory, &[lhs, rhs]).unwrap() as i64;
        assert_eq!(
            interpreter(&bytes, &[Value::I64(lhs), Value::I64(rhs)]).unwrap(),
            [Value::I64(value)]
        );
    }
}

#[test]
fn emulator_runs_memory_store_load_and_updates_linear_memory() {
    let code = [
        0x41, 0, 0x41, 42, 0x36, 2, 0, // store 42 at 0
        0x41, 0, 0x28, 2, 0, // load at 0
        0x0b,
    ];
    let bytes = module_for_memory(&[], &[I32], &[0], &code);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    let value = emulate(&lowered, &mut memory, &[]).unwrap();
    assert_eq!(value, 42);
    assert_eq!(&memory[..4], &42i32.to_le_bytes());
    assert_eq!(interpreter(&bytes, &[]).unwrap(), [Value::I32(42)]);
}

#[test]
fn emulator_reports_memory_and_integer_traps() {
    let out_of_bounds = [0x41, 0xff, 0xff, 0x03, 0x28, 2, 0, 0x0b];
    let bytes = module_for_memory(&[], &[I32], &[0], &out_of_bounds);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    assert!(matches!(
        emulate(&lowered, &mut memory, &[]),
        Err(super::emulate::EmuError::Trap {
            kind: TrapKind::OutOfBoundsMemory,
            ..
        })
    ));

    let divide = [0x41, 7, 0x41, 0, 0x6d, 0x0b];
    let bytes = module_for(&[], &[I32], &[0], &divide);
    let lowered = lower(&bytes);
    assert!(matches!(
        emulate(&lowered, &mut memory, &[]),
        Err(super::emulate::EmuError::Trap {
            kind: TrapKind::IntegerDivideByZero,
            ..
        })
    ));

    let overflow = [0x41, 0x80, 0x80, 0x80, 0x80, 0x78, 0x41, 0x7f, 0x6d, 0x0b];
    let bytes = module_for(&[], &[I32], &[0], &overflow);
    let lowered = lower(&bytes);
    assert!(matches!(
        emulate(&lowered, &mut memory, &[]),
        Err(super::emulate::EmuError::Trap {
            kind: TrapKind::IntegerOverflow,
            ..
        })
    ));
}

#[test]
fn emulator_is_bounded_by_its_step_limit() {
    let bytes = module_for(&[], &[I32], &[0], &[0x41, 1, 0x0b]);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    assert!(matches!(
        super::emulate::run(&lowered, &mut memory, &[], 1),
        Err(super::emulate::EmuError::StepLimit { .. })
    ));
}

#[test]
fn multi_depth_branch_carries_a_value_from_an_if() {
    let code = [
        0x02, I32, // block (result i32)
        0x20, 0, 0x04, I32, // if (result i32)
        0x41, 7, 0x0c, 1,    // then: carry 7 to the outer end
        0x05, // else
        0x41, 9,    // else: 9
        0x0b, // end if
        0x0b, // end block
        0x0b,
    ];
    let bytes = module_for(&[I32], &[I32], &[0], &code);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    for condition in [0i64, 1] {
        let value = emulate(&lowered, &mut memory, &[condition]).unwrap();
        assert_eq!(
            interpreter(&bytes, &[Value::I32(condition as i32)]).unwrap(),
            [i32_value(value)]
        );
    }
}

#[test]
fn branch_out_of_then_preserves_the_else_path() {
    let code = [
        0x41, 0, 0x21, 1, // result local = 0
        0x02, 0x40, // void block
        0x20, 0, 0x04, 0x40, // if (void)
        0x0c, 1,    // then: br 1
        0x05, // else
        0x41, 9, 0x21, 1,    // else: result local = 9
        0x0b, // end if
        0x0b, // end block
        0x20, 1, 0x0b,
    ];
    let bytes = module_for(&[I32], &[I32], &[1, 1, I32], &code);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    for condition in [0i64, 1] {
        let value = emulate(&lowered, &mut memory, &[condition]).unwrap();
        assert_eq!(
            interpreter(&bytes, &[Value::I32(condition as i32)]).unwrap(),
            [i32_value(value)]
        );
    }
}

#[test]
fn loop_result_falls_through() {
    let code = [
        0x03, I32, // loop (result i32)
        0x41, 0, 0x0d, 0, // br_if 0: false, no branch
        0x41, 7, // result
        0x0b, 0x0b,
    ];
    let bytes = module_for(&[], &[I32], &[0], &code);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    assert_eq!(evaluate(&lowered.instructions, &[]).unwrap(), [7]);
    assert_eq!(emulate(&lowered, &mut memory, &[]).unwrap(), 7);
    assert_eq!(interpreter(&bytes, &[]).unwrap(), [Value::I32(7)]);
}

#[test]
fn value_join_survives_register_pressure() {
    // Keep 22 live operands so the join value and the outer operand must spill.
    let mut code = Vec::new();
    code.extend([0x02, I32]); // block (result i32)
    for _ in 0..22 {
        code.extend([0x41, 1]);
    }
    code.extend([0x41, 9]); // branch value on top
    code.extend([0x20, 0, 0x0d, 0]); // br_if 0
    code.push(0x1a); // drop the branch value on fallthrough
    code.extend([0x6a; 21]);
    code.extend([0x0b, 0x0b]);
    let bytes = module_for(&[I32], &[I32], &[0], &code);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    assert_eq!(emulate(&lowered, &mut memory, &[1]).unwrap(), 9);
    assert_eq!(emulate(&lowered, &mut memory, &[0]).unwrap(), 22);
    assert_eq!(
        interpreter(&bytes, &[Value::I32(1)]).unwrap(),
        [Value::I32(9)]
    );
    assert_eq!(
        interpreter(&bytes, &[Value::I32(0)]).unwrap(),
        [Value::I32(22)]
    );
}

#[test]
fn br_if_to_an_outer_block_carries_a_value() {
    let code = [
        0x02, I32, // block (result i32)
        0x02, 0x40, // void inner block
        0x41, 5, // branch value
        0x20, 0, // condition
        0x0d, 1,    // br_if 1: carry 5 to the outer end
        0x1a, // fallthrough: drop 5
        0x0b, // end inner
        0x41, 9,    // outer fallthrough result
        0x0b, // end outer
        0x0b,
    ];
    let bytes = module_for(&[I32], &[I32], &[0], &code);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    for condition in [0i64, 1] {
        let value = emulate(&lowered, &mut memory, &[condition]).unwrap();
        assert_eq!(
            interpreter(&bytes, &[Value::I32(condition as i32)]).unwrap(),
            [i32_value(value)]
        );
    }
}

#[test]
fn select_chooses_between_i64_operands() {
    let code = [0x20, 0, 0x20, 1, 0x20, 2, 0x1b, 0x0b];
    let bytes = module_for(&[I64, I64, I32], &[I64], &[0], &code);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    for condition in [0i64, 1, -1] {
        let value = emulate(&lowered, &mut memory, &[11, 22, condition]).unwrap() as i64;
        assert_eq!(
            interpreter(
                &bytes,
                &[Value::I64(11), Value::I64(22), Value::I32(condition as i32)]
            )
            .unwrap(),
            [Value::I64(value)]
        );
    }
}

fn module_for_two(
    params: &[u8],
    results: &[u8],
    locals0: &[u8],
    code0: &[u8],
    locals1: &[u8],
    code1: &[u8],
) -> Vec<u8> {
    let mut out = HEADER.to_vec();
    out.extend(section(1, &vector(&[func_type(params, results)])));
    out.extend(section(3, &vector(&[vec![0], vec![0]])));
    out.extend(section(7, &vector(&[vec![1, b'f', 0, 0]])));
    out.extend(section(
        10,
        &vector(&[body(locals0, code0), body(locals1, code1)]),
    ));
    out
}

fn lower_index(bytes: &[u8], index: usize) -> LoweredFunction {
    let module = wasm_module::parse(bytes).expect("fixture parses");
    crate::wasm_validate::validate_bodies(&module, bytes).expect("fixture validates");
    lower_function(&module, bytes, index).expect("fixture lowers")
}

#[test]
fn call_passes_arguments_in_order_and_returns_the_result() {
    let callee = [
        0x20, 0, 0x41, 10, 0x6c, // a * 10
        0x20, 1, 0x6a, // + b
        0x0b,
    ];
    let caller = [0x41, 3, 0x41, 4, 0x10, 1, 0x0b];
    let bytes = module_for_two(&[I32, I32], &[I32], &[0], &caller, &[0], &callee);
    let f = lower_index(&bytes, 0);
    let g = lower_index(&bytes, 1);
    assert_eq!(f.calls.len(), 1);
    assert_eq!(f.calls[0].callee, 1);
    assert_eq!(f.calls[0].arguments, 2);
    assert_eq!(f.calls[0].result, Some(ValType::I32));
    assert_eq!(f.calls[0].stack_map.operands.len(), 2);
    assert_eq!(f.calls[0].stack_map.consumed, 2);
    assert!(
        f.exits
            .iter()
            .any(|exit| exit.kind == super::lower::ExitKind::Return)
    );
    let mut memory = vec![0u8; 65536];
    let value = super::emulate::run_with_callees(
        &f,
        &[f.clone(), g.clone()],
        &mut memory,
        &[3, 4],
        super::emulate::DEFAULT_STEP_LIMIT,
    )
    .unwrap()
    .value;
    assert_eq!(value, 34);
    assert_eq!(
        interpreter(&bytes, &[Value::I32(3), Value::I32(4)]).unwrap(),
        [Value::I32(34)]
    );
}

#[test]
fn recursive_call_computes_factorial() {
    let code = [
        0x20, 0, 0x41, 1, 0x4c, // n <= 1
        0x04, I32, // if (result i32)
        0x41, 1,    // then: 1
        0x05, // else
        0x20, 0, // live n across the call
        0x20, 0, 0x41, 1, 0x6b, // n - 1
        0x10, 0,    // call self
        0x6c, // n * result
        0x0b, // end if
        0x0b,
    ];
    let bytes = module_for(&[I32], &[I32], &[0], &code);
    let f = lower(&bytes);
    assert_eq!(f.calls.len(), 1);
    assert_eq!(f.calls[0].callee, 0);
    assert_eq!(f.calls[0].stack_map.operands.len(), 2);
    assert_eq!(f.calls[0].stack_map.consumed, 1);
    let mut memory = vec![0u8; 65536];
    for n in [0i64, 1, 2, 5] {
        let value = super::emulate::run_with_callees(
            &f,
            std::slice::from_ref(&f),
            &mut memory,
            &[n],
            super::emulate::DEFAULT_STEP_LIMIT,
        )
        .unwrap()
        .value as i32;
        assert_eq!(
            interpreter(&bytes, &[Value::I32(n as i32)]).unwrap(),
            [Value::I32(value)]
        );
    }
}

#[test]
fn call_spills_live_caller_saved_operands() {
    let callee = [0x41, 7, 0x0b];
    let mut caller = Vec::new();
    for _ in 0..10 {
        caller.extend([0x41, 1]);
    }
    caller.extend([0x10, 1]);
    caller.extend([0x6a; 10]);
    caller.push(0x0b);
    let bytes = module_for_two(&[], &[I32], &[0], &caller, &[0], &callee);
    let f = lower_index(&bytes, 0);
    let g = lower_index(&bytes, 1);
    assert_eq!(f.calls.len(), 1);
    assert!(
        f.calls[0]
            .live_stack_map
            .operands
            .iter()
            .any(|loc| matches!(loc, super::lower::ValueLocation::Slot(_)))
    );
    let mut memory = vec![0u8; 65536];
    let value = super::emulate::run_with_callees(
        &f,
        &[f.clone(), g],
        &mut memory,
        &[],
        super::emulate::DEFAULT_STEP_LIMIT,
    )
    .unwrap()
    .value;
    assert_eq!(value, 17);
    assert_eq!(interpreter(&bytes, &[]).unwrap(), [Value::I32(17)]);
}

#[test]
fn exits_point_at_returns_and_traps() {
    let bytes = module_for(&[], &[I32], &[0], &[0x41, 7, 0x41, 0, 0x6d, 0x0b]);
    let lowered = lower(&bytes);
    let mut saw_return = false;
    let mut saw_divide = false;
    for exit in &lowered.exits {
        let word = u32::from_le_bytes(
            lowered.bytes[exit.offset..exit.offset + 4]
                .try_into()
                .unwrap(),
        );
        match exit.kind {
            super::lower::ExitKind::Return => {
                saw_return = true;
                assert_eq!(word, 0xd65f_03c0);
                assert_eq!(exit.stack_map.operands.len(), 1);
                assert_eq!(exit.stack_map.consumed, 1);
                assert!(matches!(
                    exit.stack_map.operands[0],
                    super::lower::ValueLocation::Register(_)
                ));
            }
            super::lower::ExitKind::Trap(TrapKind::IntegerDivideByZero) => {
                saw_divide = true;
                assert_eq!(word, 0xd420_0000);
            }
            super::lower::ExitKind::Trap(_) => {}
        }
    }
    assert!(saw_return);
    assert!(saw_divide);
}

#[test]
fn return_in_one_arm_still_emits_the_fallthrough_return() {
    let code = [
        0x20, 0, 0x04, I32, // if (result i32)
        0x41, 1, 0x0f, // then: return 1
        0x05, // else
        0x41, 2,    // else: 2
        0x0b, // end if
        0x0b,
    ];
    let bytes = module_for(&[I32], &[I32], &[0], &code);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    for condition in [0i64, 1] {
        let value = emulate(&lowered, &mut memory, &[condition]).unwrap();
        assert_eq!(
            interpreter(&bytes, &[Value::I32(condition as i32)]).unwrap(),
            [i32_value(value)]
        );
    }
}

#[test]
fn unreachable_in_one_arm_preserves_the_else_operands() {
    let code = [
        0x02, I32, // block (result i32)
        0x41, 5, // outer operand
        0x20, 0, 0x04, 0x40, // if (void)
        0x00, // then: unreachable
        0x05, // else
        0x01, // else: nop
        0x0b, // end if
        0x0b, // end block
        0x0b,
    ];
    let bytes = module_for(&[I32], &[I32], &[0], &code);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    assert_eq!(emulate(&lowered, &mut memory, &[0]).unwrap(), 5);
    assert_eq!(
        interpreter(&bytes, &[Value::I32(0)]).unwrap(),
        [Value::I32(5)]
    );
    assert!(matches!(
        emulate(&lowered, &mut memory, &[1]),
        Err(super::emulate::EmuError::Trap {
            kind: TrapKind::Unreachable,
            ..
        })
    ));
    assert!(matches!(
        interpreter(&bytes, &[Value::I32(1)]),
        Err(CallError::Trap(Trap::Unreachable))
    ));
}

fn f64_const(value: f64) -> Vec<u8> {
    let mut out = vec![0x44];
    out.extend(value.to_bits().to_le_bytes());
    out
}

fn i32_trunc_module(value: f64, unsigned: bool) -> Vec<u8> {
    let mut code = f64_const(value);
    code.push(if unsigned { 0xab } else { 0xaa });
    code.push(0x0b);
    module_for(&[], &[I32], &[0], &code)
}

#[test]
fn i32_f64_round_trips_match_the_interpreter() {
    let code = [0x20, 0, 0xb7, 0xaa, 0x0b];
    let bytes = module_for(&[I32], &[I32], &[0], &code);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    for value in [0i32, 42, -7, i32::MIN, 1 << 20] {
        let emulated = emulate(&lowered, &mut memory, &[i64::from(value)]).unwrap();
        assert_eq!(
            evaluate(&lowered.instructions, &[i64::from(value)]).unwrap(),
            [i64::from(value)]
        );
        assert_eq!(
            interpreter(&bytes, &[Value::I32(value)]).unwrap(),
            [i32_value(emulated)]
        );
    }

    let code = [0x20, 0, 0xb8, 0xab, 0x0b];
    let bytes = module_for(&[I32], &[I32], &[0], &code);
    let lowered = lower(&bytes);
    for value in [0i32, 42, -1, i32::MIN] {
        let emulated = emulate(&lowered, &mut memory, &[i64::from(value)]).unwrap();
        assert_eq!(
            interpreter(&bytes, &[Value::I32(value)]).unwrap(),
            [i32_value(emulated)]
        );
    }
}

#[test]
fn f64_const_truncation_matches_the_interpreter_and_traps() {
    let cases: [(f64, Option<i32>); 7] = [
        (3.9, Some(3)),
        (-3.9, Some(-3)),
        (2147483647.9, Some(i32::MAX)),
        (-2147483648.9, Some(i32::MIN)),
        (2147483648.0, None),
        (-2147483649.0, None),
        (f64::NAN, None),
    ];
    for (value, expected) in cases {
        let bytes = i32_trunc_module(value, false);
        let lowered = lower(&bytes);
        let mut memory = vec![0u8; 65536];
        let emulated = emulate(&lowered, &mut memory, &[]);
        let interpreted = interpreter(&bytes, &[]);
        match expected {
            Some(expected) => {
                assert_eq!(emulated.unwrap() as u32 as i32, expected);
                assert_eq!(interpreted.unwrap(), [Value::I32(expected)]);
            }
            None => {
                assert!(matches!(
                    emulated,
                    Err(super::emulate::EmuError::Trap {
                        kind: TrapKind::OutOfBoundsTrunc,
                        ..
                    })
                ));
                assert!(matches!(
                    interpreted,
                    Err(CallError::Trap(Trap::OutOfBoundsTrunc))
                ));
            }
        }
    }
}

#[test]
fn f64_unsigned_truncation_matches_the_interpreter_and_traps() {
    let cases: [(f64, Option<i32>); 5] = [
        (4294967295.9, Some(-1)),
        (-0.9, Some(0)),
        (-1.0, None),
        (4294967296.0, None),
        (f64::INFINITY, None),
    ];
    for (value, expected) in cases {
        let bytes = i32_trunc_module(value, true);
        let lowered = lower(&bytes);
        let mut memory = vec![0u8; 65536];
        let emulated = emulate(&lowered, &mut memory, &[]);
        let interpreted = interpreter(&bytes, &[]);
        match expected {
            Some(expected) => {
                assert_eq!(emulated.unwrap() as u32 as i32, expected);
                assert_eq!(interpreted.unwrap(), [Value::I32(expected)]);
            }
            None => {
                assert!(matches!(
                    emulated,
                    Err(super::emulate::EmuError::Trap {
                        kind: TrapKind::OutOfBoundsTrunc,
                        ..
                    })
                ));
                assert!(matches!(
                    interpreted,
                    Err(CallError::Trap(Trap::OutOfBoundsTrunc))
                ));
            }
        }
    }
}

#[test]
fn i64_f64_round_trips_match_the_interpreter() {
    let code = [0x20, 0, 0xb9, 0xb0, 0x0b];
    let bytes = module_for(&[I64], &[I64], &[0], &code);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    for value in [0i64, 42, -42, 1 << 53, -(1 << 53)] {
        let emulated = emulate(&lowered, &mut memory, &[value]).unwrap() as i64;
        assert_eq!(
            interpreter(&bytes, &[Value::I64(value)]).unwrap(),
            [Value::I64(emulated)]
        );
    }

    let code = [0x20, 0, 0xba, 0xb1, 0x0b];
    let bytes = module_for(&[I64], &[I64], &[0], &code);
    let lowered = lower(&bytes);
    for value in [0i64, 42, 1 << 62] {
        let emulated = emulate(&lowered, &mut memory, &[value]).unwrap() as i64;
        assert_eq!(
            interpreter(&bytes, &[Value::I64(value)]).unwrap(),
            [Value::I64(emulated)]
        );
    }
}

#[test]
fn f64_reinterpret_round_trips_every_bit_pattern() {
    let code = [0x20, 0, 0xbf, 0xbd, 0x0b];
    let bytes = module_for(&[I64], &[I64], &[0], &code);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    for bits in [0i64, 1, 0x3ff0_0000_0000_0000, 0x7ff8_0000_0000_0001, -1] {
        let emulated = emulate(&lowered, &mut memory, &[bits]).unwrap() as i64;
        assert_eq!(emulated, bits);
        assert_eq!(
            interpreter(&bytes, &[Value::I64(bits)]).unwrap(),
            [Value::I64(bits)]
        );
    }
}

#[test]
fn f64_value_survives_a_call_that_clobbers_fp_registers() {
    let callee = [0x20, 0, 0xb7, 0xaa, 0x0b];
    let mut caller = f64_const(3.9);
    caller.extend([0x20, 0, 0x10, 1, 0x1a, 0xaa, 0x0b]);
    let bytes = module_for_two(&[I32], &[I32], &[0], &caller, &[0], &callee);
    let f = lower_index(&bytes, 0);
    let g = lower_index(&bytes, 1);
    assert_eq!(f.calls.len(), 1);
    assert!(
        f.calls[0]
            .live_stack_map
            .operands
            .iter()
            .any(|loc| matches!(loc, super::lower::ValueLocation::Slot(_)))
    );
    let mut memory = vec![0u8; 65536];
    let value = super::emulate::run_with_callees(
        &f,
        &[f.clone(), g],
        &mut memory,
        &[1],
        super::emulate::DEFAULT_STEP_LIMIT,
    )
    .unwrap()
    .value;
    assert_eq!(value, 3);
    assert_eq!(
        interpreter(&bytes, &[Value::I32(1)]).unwrap(),
        [Value::I32(3)]
    );
}

fn i64_trunc_module(value: f64, unsigned: bool) -> Vec<u8> {
    let mut code = f64_const(value);
    code.push(if unsigned { 0xb1 } else { 0xb0 });
    code.push(0x0b);
    module_for(&[], &[I64], &[0], &code)
}

#[test]
fn i64_truncation_boundaries_match_the_interpreter() {
    let signed: [(f64, Option<i64>); 4] = [
        (-9223372036854775808.0, Some(i64::MIN)),
        (9223372036854775808.0, None),
        (-9223372036854777856.0, None),
        (f64::NAN, None),
    ];
    for (value, expected) in signed {
        let bytes = i64_trunc_module(value, false);
        let lowered = lower(&bytes);
        let mut memory = vec![0u8; 65536];
        let emulated = emulate(&lowered, &mut memory, &[]);
        let interpreted = interpreter(&bytes, &[]);
        match expected {
            Some(expected) => {
                assert_eq!(emulated.unwrap() as i64, expected);
                assert_eq!(interpreted.unwrap(), [Value::I64(expected)]);
            }
            None => {
                assert!(matches!(
                    emulated,
                    Err(super::emulate::EmuError::Trap {
                        kind: TrapKind::OutOfBoundsTrunc,
                        ..
                    })
                ));
                assert!(matches!(
                    interpreted,
                    Err(CallError::Trap(Trap::OutOfBoundsTrunc))
                ));
            }
        }
    }

    let unsigned: [(f64, Option<i64>); 3] = [
        (18446744073709549568.0, Some(-2048)),
        (18446744073709551616.0, None),
        (f64::NAN, None),
    ];
    for (value, expected) in unsigned {
        let bytes = i64_trunc_module(value, true);
        let lowered = lower(&bytes);
        let mut memory = vec![0u8; 65536];
        let emulated = emulate(&lowered, &mut memory, &[]);
        let interpreted = interpreter(&bytes, &[]);
        match expected {
            Some(expected) => {
                assert_eq!(emulated.unwrap() as i64, expected);
                assert_eq!(interpreted.unwrap(), [Value::I64(expected)]);
            }
            None => {
                assert!(matches!(
                    emulated,
                    Err(super::emulate::EmuError::Trap {
                        kind: TrapKind::OutOfBoundsTrunc,
                        ..
                    })
                ));
                assert!(matches!(
                    interpreted,
                    Err(CallError::Trap(Trap::OutOfBoundsTrunc))
                ));
            }
        }
    }
}

#[test]
fn floating_point_locals_support_f32_and_f64() {
    for ty in [0x7d, 0x7c] {
        let bytes = module_for(&[], &[I32], &[1, 1, ty], &[0x41, 1, 0x0b]);
        let module = wasm_module::parse(&bytes).unwrap();
        crate::wasm_validate::validate_bodies(&module, &bytes).unwrap();
        assert!(lower_function(&module, &bytes, 0).is_ok());
    }
}

#[test]
fn emulator_bounds_recursive_call_depth() {
    let code = [
        0x20, 0, 0x41, 1, 0x4c, // n <= 1
        0x04, I32, // if (result i32)
        0x41, 1,    // then: 1
        0x05, // else
        0x20, 0, // live n
        0x20, 0, 0x41, 1, 0x6b, // n - 1
        0x10, 0,    // call self
        0x6c, // n * result
        0x0b, // end if
        0x0b,
    ];
    let bytes = module_for(&[I32], &[I32], &[0], &code);
    let f = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    assert!(matches!(
        super::emulate::run_with_callees(
            &f,
            std::slice::from_ref(&f),
            &mut memory,
            &[200],
            super::emulate::DEFAULT_STEP_LIMIT,
        ),
        Err(super::emulate::EmuError::CallDepth { .. })
    ));
}

#[test]
fn signed_narrow_loads_extend_like_the_interpreter() {
    let cases: [(&[u8], i64); 5] = [
        (
            &[
                0x41, 0, 0x41, 0x7f, 0x3a, 0, 0, // store8 -1
                0x41, 0, 0x2c, 0, 0, 0x0b, // i32.load8_s
            ],
            -1,
        ),
        (
            &[
                0x41, 0, 0x41, 0x7e, 0x3b, 0, 0, // store16 -2
                0x41, 0, 0x2e, 0, 0, 0x0b, // i32.load16_s
            ],
            -2,
        ),
        (
            &[
                0x41, 0, 0x41, 0x7f, 0x3a, 0, 0, // store8 -1
                0x41, 0, 0x30, 0, 0, 0x0b, // i64.load8_s
            ],
            -1,
        ),
        (
            &[
                0x41, 0, 0x41, 0x7e, 0x3b, 0, 0, // store16 -2
                0x41, 0, 0x32, 0, 0, 0x0b, // i64.load16_s
            ],
            -2,
        ),
        (
            &[
                0x41, 0, 0x41, 0x7d, 0x36, 0, 0, // store32 -3
                0x41, 0, 0x34, 0, 0, 0x0b, // i64.load32_s
            ],
            -3,
        ),
    ];
    for (code, expected) in cases {
        let result_type = if code.contains(&0x30) || code.contains(&0x32) || code.contains(&0x34) {
            I64
        } else {
            I32
        };
        let bytes = module_for_memory(&[], &[result_type], &[0], code);
        let lowered = lower(&bytes);
        let mut memory = vec![0u8; 65536];
        let emulated = emulate(&lowered, &mut memory, &[]).unwrap();
        let emulated = if result_type == I32 {
            i64::from(emulated as u32 as i32)
        } else {
            emulated as i64
        };
        assert_eq!(emulated, expected);
        assert_eq!(
            interpreter(&bytes, &[]).unwrap(),
            [if result_type == I32 {
                Value::I32(expected as i32)
            } else {
                Value::I64(expected)
            }]
        );
    }
}

#[test]
fn loop_backedge_uses_a_compare_and_branch_word() {
    let code = [
        0x03, 0x40, // loop
        0x20, 0, // condition
        0x0d, 0,    // br_if 0
        0x0b, // end loop
        0x0b,
    ];
    let bytes = module_for(&[I32], &[], &[0], &code);
    let lowered = lower(&bytes);
    let has_cbnz = lowered.bytes.as_chunks::<4>().0.iter().any(|&word| {
        let word = u32::from_le_bytes(word);
        word & 0x7e00_0000 == 0x3400_0000 && word & 0x0100_0000 != 0
    });
    assert!(has_cbnz, "loop backedge should use cbnz");
    assert_eq!(lowered.spills, 0);
}

#[test]
fn module_dispatch_checks_exports_arguments_and_fuel() {
    let callee = [0x20, 0, 0x41, 1, 0x6a, 0x0b];
    let caller = [0x20, 0, 0x10, 1, 0x0b];
    let bytes = module_for_two(&[I32], &[I32], &[0], &caller, &[0], &callee);
    let module = wasm_module::parse(&bytes).unwrap();
    crate::wasm_validate::validate_bodies(&module, &bytes).unwrap();
    let plan = super::lower::lower_module(&module, &bytes).unwrap();
    assert_eq!(plan.exports.len(), 1);
    assert_eq!(plan.export_index("f"), Some(0));
    assert!(plan.code_size() > 0);

    let mut memory = vec![0u8; 65536];
    let first = super::emulate::run_module(
        &plan,
        "f",
        &mut memory,
        &[41],
        super::emulate::DEFAULT_STEP_LIMIT,
    )
    .unwrap();
    assert_eq!(first.value, 42);
    assert_eq!(first.calls, 1);
    assert!(first.steps > 0);
    assert_eq!(
        interpreter(&bytes, &[Value::I32(41)]).unwrap(),
        [Value::I32(42)]
    );
    let second = super::emulate::run_module(
        &plan,
        "f",
        &mut memory,
        &[41],
        super::emulate::DEFAULT_STEP_LIMIT,
    )
    .unwrap();
    assert_eq!(first.steps, second.steps);
    assert_eq!(first.calls, second.calls);
    assert_eq!(
        super::emulate::run_module_function(
            &plan,
            0,
            &mut memory,
            &[41],
            super::emulate::DEFAULT_STEP_LIMIT,
        )
        .unwrap()
        .value,
        42
    );

    assert!(matches!(
        super::emulate::run_module(
            &plan,
            "missing",
            &mut memory,
            &[],
            super::emulate::DEFAULT_STEP_LIMIT,
        ),
        Err(super::emulate::EmuError::MissingExport)
    ));
    assert!(matches!(
        super::emulate::run_module(
            &plan,
            "f",
            &mut memory,
            &[],
            super::emulate::DEFAULT_STEP_LIMIT,
        ),
        Err(super::emulate::EmuError::ArgumentCount {
            expected: 1,
            found: 0
        })
    ));
    assert!(matches!(
        super::emulate::run_module(
            &plan,
            "f",
            &mut memory,
            &[i64::from(i32::MAX) + 1],
            super::emulate::DEFAULT_STEP_LIMIT,
        ),
        Err(super::emulate::EmuError::ArgumentType {
            index: 0,
            expected: ValType::I32,
            ..
        })
    ));

    let mut tampered = plan.clone();
    tampered.functions[0].calls[0].arguments = 0;
    assert!(matches!(
        super::emulate::run_module(
            &tampered,
            "f",
            &mut memory,
            &[41],
            super::emulate::DEFAULT_STEP_LIMIT,
        ),
        Err(super::emulate::EmuError::CallSignature { .. })
    ));
}

#[test]
fn call_trap_preserves_wasm_pc_fuel_and_call_stack() {
    let callee = [0x20, 0, 0x41, 0, 0x6d, 0x0b];
    let caller = [0x20, 0, 0x10, 1, 0x0b];
    let bytes = module_for_two(&[I32], &[I32], &[0], &caller, &[0], &callee);
    let module = wasm_module::parse(&bytes).unwrap();
    crate::wasm_validate::validate_bodies(&module, &bytes).unwrap();
    let plan = super::lower::lower_module(&module, &bytes).unwrap();
    let call = plan.functions[0].calls[0].clone();
    let trap = plan.functions[1]
        .traps
        .iter()
        .find(|site| site.kind == TrapKind::IntegerDivideByZero)
        .copied()
        .unwrap();
    let mut memory = vec![0u8; 65536];
    let error = super::emulate::run_module(
        &plan,
        "f",
        &mut memory,
        &[7],
        super::emulate::DEFAULT_STEP_LIMIT,
    )
    .unwrap_err();
    match error {
        super::emulate::EmuError::Trap {
            wasm_offset,
            kind,
            call_stack,
            fuel,
            ..
        } => {
            assert_eq!(kind, TrapKind::IntegerDivideByZero);
            assert_eq!(wasm_offset, trap.wasm_offset);
            assert_eq!(call_stack.len(), 1);
            assert_eq!(call_stack[0].callee, 1);
            assert_eq!(call_stack[0].wasm_offset, call.wasm_offset);
            assert!(call_stack[0].fuel > 0);
            assert!(fuel > call_stack[0].fuel);
        }
        other => panic!("expected a trap, got {other:?}"),
    }
    assert!(matches!(
        interpreter(&bytes, &[Value::I32(7)]),
        Err(CallError::Trap(Trap::DivisionByZero))
    ));
}

#[test]
fn supported_numeric_bytecodes_enter_the_plan() {
    let i32_arith = [
        0x6a, 0x6b, 0x6c, 0x6d, 0x6e, 0x6f, 0x70, 0x71, 0x72, 0x73, 0x74, 0x75, 0x76,
    ];
    let i64_arith = [
        0x7c, 0x7d, 0x7e, 0x7f, 0x80, 0x81, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88,
    ];
    let i32_cmp = [0x46, 0x47, 0x48, 0x49, 0x4a, 0x4b, 0x4c, 0x4d, 0x4e, 0x4f];
    let i64_cmp = [0x51, 0x52, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a];
    let mut memory = vec![0u8; 65536];
    for op in i32_arith {
        let bytes = module_for(&[I32, I32], &[I32], &[0], &[0x20, 0, 0x20, 1, op, 0x0b]);
        let lowered = lower(&bytes);
        assert!(!lowered.bytes.is_empty(), "opcode {op:#04x}");
        let value = emulate(&lowered, &mut memory, &[7, 3]).unwrap();
        assert_eq!(
            interpreter(&bytes, &[Value::I32(7), Value::I32(3)]).unwrap(),
            [i32_value(value)],
            "opcode {op:#04x}"
        );
    }
    for op in i64_arith {
        let bytes = module_for(&[I64, I64], &[I64], &[0], &[0x20, 0, 0x20, 1, op, 0x0b]);
        let lowered = lower(&bytes);
        let value = emulate(&lowered, &mut memory, &[7, 3]).unwrap() as i64;
        assert_eq!(
            interpreter(&bytes, &[Value::I64(7), Value::I64(3)]).unwrap(),
            [Value::I64(value)],
            "opcode {op:#04x}"
        );
    }
    for op in i32_cmp {
        let bytes = module_for(&[I32, I32], &[I32], &[0], &[0x20, 0, 0x20, 1, op, 0x0b]);
        let lowered = lower(&bytes);
        let value = emulate(&lowered, &mut memory, &[7, 3]).unwrap();
        assert_eq!(
            interpreter(&bytes, &[Value::I32(7), Value::I32(3)]).unwrap(),
            [i32_value(value)],
            "opcode {op:#04x}"
        );
    }
    for op in i64_cmp {
        let bytes = module_for(&[I64, I64], &[I32], &[0], &[0x20, 0, 0x20, 1, op, 0x0b]);
        let lowered = lower(&bytes);
        let value = emulate(&lowered, &mut memory, &[7, 3]).unwrap();
        assert_eq!(
            interpreter(&bytes, &[Value::I64(7), Value::I64(3)]).unwrap(),
            [i32_value(value)],
            "opcode {op:#04x}"
        );
    }
    for (op, ty) in [(0x45, I32), (0x50, I64)] {
        let bytes = module_for(&[ty], &[I32], &[0], &[0x20, 0, op, 0x0b]);
        let lowered = lower(&bytes);
        for input in [0i64, 7] {
            let value = emulate(&lowered, &mut memory, &[input]).unwrap();
            let argument = if ty == I32 {
                Value::I32(input as i32)
            } else {
                Value::I64(input)
            };
            assert_eq!(
                interpreter(&bytes, &[argument]).unwrap(),
                [i32_value(value)],
                "opcode {op:#04x}"
            );
        }
    }
}

#[test]
fn supported_memory_bytecodes_enter_the_plan() {
    // (load opcode, store opcode, value opcode, value, result type)
    let cases: [(u8, u8, u8, i64, u8); 12] = [
        (0x28, 0x36, 0x41, 0x1234_5678, I32),
        (0x29, 0x37, 0x42, 0x1234_5678, I64),
        (0x2c, 0x3a, 0x41, 0xff, I32),
        (0x2d, 0x3a, 0x41, 0xff, I32),
        (0x2e, 0x3b, 0x41, 0xfffe, I32),
        (0x2f, 0x3b, 0x41, 0xfffe, I32),
        (0x30, 0x3c, 0x42, 0xff, I64),
        (0x31, 0x3c, 0x42, 0xff, I64),
        (0x32, 0x3d, 0x42, 0xfffe, I64),
        (0x33, 0x3d, 0x42, 0xfffe, I64),
        (0x34, 0x3e, 0x42, -3, I64),
        (0x35, 0x3e, 0x42, -3, I64),
    ];
    let mut memory = vec![0u8; 65536];
    for (load, store, value_op, value, result_type) in cases {
        let mut code = vec![0x41, 0];
        code.push(value_op);
        code.extend(sleb(value));
        code.extend([store, 0, 0, 0x41, 0, load, 0, 0, 0x0b]);
        let bytes = module_for_memory(&[], &[result_type], &[0], &code);
        let lowered = lower(&bytes);
        let emulated = emulate(&lowered, &mut memory, &[]).unwrap();
        let interpreted = interpreter(&bytes, &[]).unwrap();
        assert_eq!(
            interpreted,
            [if result_type == I32 {
                i32_value(emulated)
            } else {
                Value::I64(emulated as i64)
            }],
            "load {load:#04x} store {store:#04x}"
        );
    }
}

fn module_for_two_memory(
    params: &[u8],
    results: &[u8],
    locals0: &[u8],
    code0: &[u8],
    locals1: &[u8],
    code1: &[u8],
    pages: u8,
) -> Vec<u8> {
    let mut out = HEADER.to_vec();
    out.extend(section(1, &vector(&[func_type(params, results)])));
    out.extend(section(3, &vector(&[vec![0], vec![0]])));
    out.extend(section(5, &[1, 0, pages]));
    out.extend(section(7, &vector(&[vec![1, b'f', 0, 0]])));
    out.extend(section(
        10,
        &vector(&[body(locals0, code0), body(locals1, code1)]),
    ));
    out
}

#[test]
fn memory_grow_updates_size_and_length() {
    let code = [0x41, 1, 0x40, 0, 0x1a, 0x3f, 0, 0x0b];
    let bytes = module_for_memory(&[], &[I32], &[0], &code);
    let lowered = lower(&bytes);
    assert_eq!(lowered.growths.len(), 1);
    assert_eq!(
        lowered.growths[0].wasm_offset,
        lowered
            .instructions
            .iter()
            .find(|instr| instr.op == Op::MemoryGrow)
            .unwrap()
            .wasm_offset
    );
    let mut memory = vec![0u8; 4 * 65536];
    let emulated = super::emulate::run_with_callees_memory(
        &lowered,
        &[],
        &mut memory,
        65536,
        &[],
        super::emulate::DEFAULT_STEP_LIMIT,
    )
    .unwrap();
    assert_eq!(emulated.value, 2);
    assert_eq!(emulated.memory_len, 2 * 65536);
    let mut reference_memory = vec![0u8; 4 * 65536];
    assert_eq!(
        super::reference::evaluate_memory_grow(
            &lowered.instructions,
            &[],
            &mut reference_memory,
            65536,
        )
        .unwrap(),
        (vec![2], 2 * 65536)
    );
    assert_eq!(interpreter(&bytes, &[]).unwrap(), [Value::I32(2)]);
}

#[test]
fn memory_grow_is_visible_across_a_call() {
    let callee = [0x41, 1, 0x40, 0, 0x0b];
    let caller = [0x20, 0, 0x10, 1, 0x1a, 0x3f, 0, 0x0b];
    let bytes = module_for_two_memory(&[I32], &[I32], &[0], &caller, &[0], &callee, 1);
    let module = wasm_module::parse(&bytes).unwrap();
    crate::wasm_validate::validate_bodies(&module, &bytes).unwrap();
    let plan = super::lower::lower_module(&module, &bytes).unwrap();
    assert_eq!(plan.functions[1].growths.len(), 1);
    let mut memory = vec![0u8; 4 * 65536];
    let emulated = super::emulate::run_module_function_memory(
        &plan,
        0,
        &mut memory,
        65536,
        &[0],
        super::emulate::DEFAULT_STEP_LIMIT,
    )
    .unwrap();
    assert_eq!(emulated.value, 2);
    assert_eq!(emulated.memory_len, 2 * 65536);
    assert_eq!(emulated.calls, 1);
    assert_eq!(
        interpreter(&bytes, &[Value::I32(0)]).unwrap(),
        [Value::I32(2)]
    );
}

#[test]
fn memory_grow_failure_returns_minus_one_without_changing_length() {
    let code = [0x41, 0x7f, 0x40, 0, 0x0b];
    let bytes = module_for_memory(&[], &[I32], &[0], &code);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 2 * 65536];
    let emulated = super::emulate::run_with_callees_memory(
        &lowered,
        &[],
        &mut memory,
        65536,
        &[],
        super::emulate::DEFAULT_STEP_LIMIT,
    )
    .unwrap();
    assert_eq!(emulated.value, u64::from(u32::MAX));
    assert_eq!(emulated.memory_len, 65536);
}

#[test]
fn aligned_memory_offset_is_folded_into_the_access() {
    let code = [0x41, 0, 0x28, 2, 4, 0x0b];
    let bytes = module_for_memory(&[], &[I32], &[0], &code);
    let lowered = lower(&bytes);
    let folded = lowered.bytes.as_chunks::<4>().0.iter().any(|&word| {
        let word = u32::from_le_bytes(word);
        word & 0xffc0_0000 == 0xb940_0000 && (word >> 10) & 0xfff == 1
    });
    assert!(folded, "aligned offset should be encoded in the load");
    let mut memory = vec![0u8; 65536];
    assert_eq!(emulate(&lowered, &mut memory, &[]).unwrap(), 0);
}

#[test]
fn trap_reconstructs_nested_frames_and_pre_instruction_operands() {
    let callee = [0x20, 0, 0x41, 0, 0x6d, 0x0b];
    let caller = [0x20, 0, 0x10, 1, 0x0b];
    let bytes = module_for_two(&[I32], &[I32], &[0], &caller, &[0], &callee);
    let module = wasm_module::parse(&bytes).unwrap();
    crate::wasm_validate::validate_bodies(&module, &bytes).unwrap();
    let plan = super::lower::lower_module(&module, &bytes).unwrap();
    let call = plan.functions[0].calls[0].clone();
    let trap = plan.functions[1]
        .traps
        .iter()
        .find(|site| site.kind == TrapKind::IntegerDivideByZero)
        .copied()
        .unwrap();
    let mut memory = vec![0u8; 65536];
    let error = super::emulate::run_module(
        &plan,
        "f",
        &mut memory,
        &[7],
        super::emulate::DEFAULT_STEP_LIMIT,
    )
    .unwrap_err();
    match error {
        super::emulate::EmuError::Trap { recovered, .. } => {
            assert_eq!(recovered.frames.len(), 2);
            assert_eq!(recovered.frames[0].function, 0);
            assert_eq!(recovered.frames[0].wasm_pc, call.wasm_offset);
            assert_eq!(recovered.frames[0].params, [7]);
            assert_eq!(recovered.frames[1].function, 1);
            assert_eq!(recovered.frames[1].wasm_pc, trap.wasm_offset);
            assert_eq!(recovered.frames[1].params, [7]);
            assert_eq!(recovered.frames[1].local_types, [ValType::I32]);
            assert_eq!(recovered.operands, [(ValType::I32, 7), (ValType::I32, 0)]);
            assert_eq!(recovered.consumed, 2);
        }
        other => panic!("expected a trap, got {other:?}"),
    }
}

#[test]
fn trap_keeps_operands_below_the_consumed_values() {
    let code = [0x41, 5, 0x41, 7, 0x41, 0, 0x6d, 0x6a, 0x0b];
    let bytes = module_for(&[], &[I32], &[0], &code);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    let error = emulate(&lowered, &mut memory, &[]).unwrap_err();
    match error {
        super::emulate::EmuError::Trap { recovered, .. } => {
            assert_eq!(recovered.consumed, 2);
            assert_eq!(
                recovered.operands,
                [(ValType::I32, 5), (ValType::I32, 7), (ValType::I32, 0)]
            );
            assert_eq!(recovered.frames.len(), 1);
            assert_eq!(recovered.frames[0].function, 0);
        }
        other => panic!("expected a trap, got {other:?}"),
    }
}

#[test]
fn memory_trap_reconstructs_the_pointer_operand() {
    let code = [0x41, 0xff, 0xff, 0x03, 0x28, 2, 0, 0x0b];
    let bytes = module_for_memory(&[], &[I32], &[0], &code);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    let error = emulate(&lowered, &mut memory, &[]).unwrap_err();
    match error {
        super::emulate::EmuError::Trap {
            recovered, kind, ..
        } => {
            assert_eq!(kind, TrapKind::OutOfBoundsMemory);
            assert_eq!(recovered.consumed, 1);
            assert_eq!(recovered.operands, [(ValType::I32, 65535)]);
        }
        other => panic!("expected a trap, got {other:?}"),
    }
}

#[test]
fn hot_loop_enters_and_exits_osr() {
    let code = [
        0x03, 0x40, // loop
        0x20, 0, 0x41, 1, 0x6b, 0x21, 0, // n = n - 1
        0x20, 0, 0x0d, 0,    // br_if 0
        0x0b, // end loop
        0x20, 0, 0x0b,
    ];
    let bytes = module_for(&[I32], &[I32], &[0], &code);
    let lowered = lower(&bytes);
    assert_eq!(lowered.loops.len(), 1);
    assert_ne!(lowered.loops[0].end_offset, usize::MAX);
    let mut memory = vec![0u8; 65536];
    let emulation = super::emulate::run(
        &lowered,
        &mut memory,
        &[5],
        super::emulate::DEFAULT_STEP_LIMIT,
    )
    .unwrap();
    assert_eq!(emulation.value, 0);
    assert_eq!(emulation.dispatch.osr_entries, 1);
    assert!(emulation.dispatch.osr_exits >= 1);
    assert_eq!(emulation.dispatch.loop_backedges, 4);
    assert!(emulation.dispatch.branches >= 4);
    assert_eq!(emulation.dispatch.instructions, emulation.steps);
    assert_eq!(emulation.code_size, lowered.code_words());
    let entry = emulation.last_osr_entry.as_ref().unwrap();
    assert_eq!(entry.recovered.frames.len(), 1);
    assert_eq!(entry.recovered.frames[0].params, [2]);
    assert!(entry.recovered.operands.is_empty());
    let exit = emulation.last_osr_exit.as_ref().unwrap();
    assert_eq!(exit.reason, super::emulate::OsrExitReason::LoopExit);
    assert_eq!(exit.recovered.frames[0].locals, [0]);
    assert_eq!(
        interpreter(&bytes, &[Value::I32(5)]).unwrap(),
        [Value::I32(0)]
    );
}

#[test]
fn hot_loop_trap_exits_with_recovered_state() {
    let code = [
        0x03, 0x40, // loop
        0x20, 0, 0x41, 1, 0x6b, 0x21, 0, // n = n - 1
        0x20, 0, 0x45, // n == 0
        0x04, 0x40, // if
        0x41, 1, 0x41, 0, 0x6d, 0x1a, // 1 / 0; drop
        0x0b, // end if
        0x20, 0, 0x0d, 0,    // br_if 0
        0x0b, // end loop
        0x41, 0, 0x0b,
    ];
    let bytes = module_for(&[I32], &[I32], &[0], &code);
    let lowered = lower(&bytes);
    let trap = lowered
        .traps
        .iter()
        .find(|site| site.kind == TrapKind::IntegerDivideByZero)
        .copied()
        .unwrap();
    let mut memory = vec![0u8; 65536];
    let error = super::emulate::run(
        &lowered,
        &mut memory,
        &[5],
        super::emulate::DEFAULT_STEP_LIMIT,
    )
    .unwrap_err();
    match error {
        super::emulate::EmuError::OsrExit(exit) => {
            assert_eq!(
                exit.reason,
                super::emulate::OsrExitReason::Trap(TrapKind::IntegerDivideByZero)
            );
            assert_eq!(exit.wasm_offset, trap.wasm_offset);
            assert_eq!(exit.recovered.consumed, 2);
            assert_eq!(
                exit.recovered.operands,
                [(ValType::I32, 1), (ValType::I32, 0)]
            );
            assert_eq!(exit.recovered.frames[0].locals, [0]);
        }
        other => panic!("expected an OSR exit, got {other:?}"),
    }
    assert!(matches!(
        interpreter(&bytes, &[Value::I32(5)]),
        Err(CallError::Trap(Trap::DivisionByZero))
    ));
}

#[test]
fn hot_loop_step_limit_exits_with_state() {
    let code = [
        0x03, 0x40, // loop
        0x20, 0, 0x41, 1, 0x6b, 0x21, 0, // n = n - 1
        0x20, 0, 0x0d, 0,    // br_if 0
        0x0b, // end loop
        0x20, 0, 0x0b,
    ];
    let bytes = module_for(&[I32], &[I32], &[0], &code);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    assert!(matches!(
        super::emulate::run(&lowered, &mut memory, &[100], 5),
        Err(super::emulate::EmuError::StepLimit { .. })
    ));
    let error = super::emulate::run(&lowered, &mut memory, &[100], 60).unwrap_err();
    match error {
        super::emulate::EmuError::OsrExit(exit) => {
            assert_eq!(exit.reason, super::emulate::OsrExitReason::StepLimit);
            assert_eq!(exit.fuel, 60);
            assert_eq!(exit.loop_offset, lowered.loops[0].offset);
            assert_eq!(exit.recovered.frames.len(), 1);
            assert!(exit.recovered.frames[0].params[0] < 100);
        }
        other => panic!("expected an OSR exit, got {other:?}"),
    }
}

#[test]
fn hot_loop_call_depth_exits_with_stack_limit() {
    let mut caller = f64_const(1.5);
    caller.extend([0x21, 1]); // local 1 = 1.5
    caller.extend([
        0x03, 0x40, // loop
        0x20, 0, 0x41, 1, 0x6b, 0x21, 0, // n = n - 1
        0x20, 0, 0x45, // n == 0
        0x04, 0x40, // if
        0x41, 0, 0x10, 1,    // i32.const 0; call 1
        0x0b, // end if
        0x20, 0, 0x0d, 0,    // br_if 0
        0x0b, // end loop
        0x0b,
    ]);
    let callee = [0x20, 0, 0x10, 1, 0x0b];
    let bytes = module_for_two(&[I32], &[], &[1, 1, 0x7c], &caller, &[0], &callee);
    let module = wasm_module::parse(&bytes).unwrap();
    crate::wasm_validate::validate_bodies(&module, &bytes).unwrap();
    let plan = super::lower::lower_module(&module, &bytes).unwrap();
    let mut memory = vec![0u8; 65536];
    let error = super::emulate::run_module(
        &plan,
        "f",
        &mut memory,
        &[5],
        super::emulate::DEFAULT_STEP_LIMIT,
    )
    .unwrap_err();
    match error {
        super::emulate::EmuError::OsrExit(exit) => {
            assert_eq!(exit.reason, super::emulate::OsrExitReason::StackLimit);
            assert_eq!(exit.loop_offset, plan.functions[0].loops[0].offset);
            assert!(exit.recovered.frames.len() > 1);
            assert_eq!(exit.recovered.frames[0].function, 0);
            assert_eq!(
                exit.recovered.frames[0].local_types,
                [ValType::I32, ValType::F64]
            );
            assert_eq!(
                f64::from_bits(exit.recovered.frames[0].locals[1] as u64),
                1.5
            );
            assert!(!exit.recovered.operands.is_empty());
        }
        other => panic!("expected an OSR exit, got {other:?}"),
    }
}

#[test]
fn hot_loop_growth_failure_exits_with_state() {
    let code = [
        0x03, 0x40, // loop
        0x41, 1, 0x40, 0, 0x1a, // 1; memory.grow; drop
        0x20, 0, 0x41, 1, 0x6b, 0x21, 0, // n = n - 1
        0x20, 0, 0x0d, 0,    // br_if 0
        0x0b, // end loop
        0x0b,
    ];
    let bytes = module_for_memory(&[I32], &[], &[0], &code);
    let lowered = lower(&bytes);
    let growth = lowered.growths[0].clone();
    let mut memory = vec![0u8; 65536];
    let error = super::emulate::run_with_callees_memory(
        &lowered,
        &[],
        &mut memory,
        65536,
        &[5],
        super::emulate::DEFAULT_STEP_LIMIT,
    )
    .unwrap_err();
    match error {
        super::emulate::EmuError::OsrExit(exit) => {
            assert_eq!(exit.reason, super::emulate::OsrExitReason::GrowthFailure);
            assert_eq!(exit.wasm_offset, growth.wasm_offset);
            assert_eq!(exit.recovered.consumed, 1);
            assert_eq!(exit.recovered.operands, [(ValType::I32, 1)]);
        }
        other => panic!("expected an OSR exit, got {other:?}"),
    }
}

fn module_for_indirect() -> Vec<u8> {
    let mut out = HEADER.to_vec();
    out.extend(section(1, &vector(&[func_type(&[], &[I32])])));
    out.extend(section(3, &vector(&[vec![0]])));
    out.extend(section(4, &vector(&[vec![0x70, 0, 1]])));
    out.extend(section(7, &vector(&[vec![1, b'f', 0, 0]])));
    out.extend(section(
        10,
        &vector(&[body(&[0], &[0x41, 0, 0x11, 0, 0, 0x0b])]),
    ));
    out
}

fn module_for_tail_indirect() -> Vec<u8> {
    let mut out = HEADER.to_vec();
    out.extend(section(1, &vector(&[func_type(&[], &[I32])])));
    out.extend(section(3, &vector(&[vec![0]])));
    out.extend(section(4, &vector(&[vec![0x70, 0, 1]])));
    out.extend(section(7, &vector(&[vec![1, b'f', 0, 0]])));
    out.extend(section(
        10,
        &vector(&[body(&[0], &[0x41, 0, 0x13, 0, 0, 0x0b])]),
    ));
    out
}

#[test]
fn call_indirect_lowers_and_tail_call_indirect_fails_precisely() {
    let bytes = module_for_indirect();
    let module = wasm_module::parse(&bytes).unwrap();
    crate::wasm_validate::validate_bodies(&module, &bytes).unwrap();
    let lowered = lower_function(&module, &bytes, 0).unwrap();
    assert!(
        lowered
            .instructions
            .iter()
            .any(|instr| matches!(instr.op, Op::CallIndirect { .. }))
    );

    let bytes = module_for_tail_indirect();
    let module = wasm_module::parse(&bytes).unwrap();
    crate::wasm_validate::validate_bodies(&module, &bytes).unwrap();
    assert!(matches!(
        lower_function(&module, &bytes, 0),
        Err(LowerError::IndirectCall { wasm_offset: 3 })
    ));
}

#[test]
fn mixed_integer_and_f64_locals_round_trip() {
    let mut code = f64_const(3.9);
    code.extend([0x21, 0, 0x20, 0, 0xaa, 0x0b]);
    let bytes = module_for(&[], &[I32], &[1, 1, 0x7c], &code);
    let lowered = lower(&bytes);
    assert_eq!(lowered.local_types, [ValType::F64]);
    let mut memory = vec![0u8; 65536];
    assert_eq!(emulate(&lowered, &mut memory, &[]).unwrap(), 3);
    assert_eq!(evaluate(&lowered.instructions, &[0]).unwrap(), [3]);
    assert_eq!(interpreter(&bytes, &[]).unwrap(), [Value::I32(3)]);

    let mut code = f64_const(2.5);
    code.extend([
        0x21, 1, // local.set f64
        0x41, 7, 0x21, 2, // local.set i32
        0x20, 1, 0xaa, // trunc f64 local
        0x20, 2, 0x6a, // add i32 local
        0x0b,
    ]);
    let bytes = module_for(&[I32], &[I32], &[2, 1, 0x7c, 1, I32], &code);
    let lowered = lower(&bytes);
    assert_eq!(
        lowered.local_types,
        [ValType::I32, ValType::F64, ValType::I32]
    );
    assert_eq!(emulate(&lowered, &mut memory, &[0]).unwrap(), 9);
    assert_eq!(
        interpreter(&bytes, &[Value::I32(0)]).unwrap(),
        [Value::I32(9)]
    );

    let mut code = f64_const(4.9);
    code.extend([0x22, 0, 0xaa, 0x0b]);
    let bytes = module_for(&[], &[I32], &[1, 1, 0x7c], &code);
    let lowered = lower(&bytes);
    assert_eq!(emulate(&lowered, &mut memory, &[]).unwrap(), 4);
    assert_eq!(interpreter(&bytes, &[]).unwrap(), [Value::I32(4)]);
}

#[test]
fn osr_reenters_a_loop_after_a_normal_exit() {
    let code = [
        0x03, 0x40, // outer loop
        0x41, 4, 0x21, 1, // inner counter = 4
        0x03, 0x40, // inner loop
        0x20, 1, 0x41, 1, 0x6b, 0x21, 1, // inner counter -= 1
        0x20, 1, 0x0d, 0,    // br_if 0
        0x0b, // end inner
        0x20, 0, 0x41, 1, 0x6b, 0x21, 0, // outer counter -= 1
        0x20, 0, 0x0d, 0,    // br_if 0 (outer loop)
        0x0b, // end outer
        0x20, 0, 0x0b,
    ];
    let bytes = module_for(&[I32], &[I32], &[1, 1, I32], &code);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    let emulation = super::emulate::run(
        &lowered,
        &mut memory,
        &[2],
        super::emulate::DEFAULT_STEP_LIMIT,
    )
    .unwrap();
    assert_eq!(emulation.value, 0);
    assert!(emulation.dispatch.osr_entries >= 2);
    assert!(emulation.dispatch.osr_exits >= 2);
    assert_eq!(
        interpreter(&bytes, &[Value::I32(2)]).unwrap(),
        [Value::I32(0)]
    );
}

#[test]
fn code_offsets_map_each_instruction_to_its_wasm_offset() {
    let code = [
        0x20, 0, 0x41, 1, 0x6a, 0x21, 1, // local 1 = param + 1
        0x20, 1, 0x0b,
    ];
    let bytes = module_for(&[I32], &[I32], &[1, 1, I32], &code);
    let lowered = lower(&bytes);
    assert_eq!(lowered.code_offsets.len(), lowered.instructions.len());
    for (instruction, &offset) in lowered.instructions.iter().zip(&lowered.code_offsets) {
        assert_eq!(
            lowered.wasm_offset_at(offset),
            Some(instruction.wasm_offset)
        );
    }
}

#[test]
fn trap_recovers_a_mixed_f64_local() {
    let mut code = f64_const(1.5);
    code.extend([0x21, 1, 0x20, 0, 0x41, 0, 0x6d, 0x0b]);
    let bytes = module_for(&[I32], &[I32], &[1, 1, 0x7c], &code);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    let error = emulate(&lowered, &mut memory, &[7]).unwrap_err();
    match error {
        super::emulate::EmuError::Trap { recovered, .. } => {
            let frame = &recovered.frames[0];
            assert_eq!(frame.local_types, [ValType::I32, ValType::F64]);
            assert_eq!(frame.params, [7]);
            assert_eq!(f64::from_bits(frame.locals[1] as u64), 1.5);
        }
        other => panic!("expected a trap, got {other:?}"),
    }
}

#[test]
fn osr_step_limit_keeps_an_operand_prefix() {
    let code = [
        0x41, 42, // operand prefix
        0x03, 0x40, // loop
        0x20, 0, 0x41, 1, 0x6b, 0x21, 0, // n = n - 1
        0x20, 0, 0x0d, 0,    // br_if 0
        0x0b, // end loop
        0x1a, // drop the prefix
        0x41, 0, 0x0b,
    ];
    let bytes = module_for(&[I32], &[I32], &[0], &code);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    let error = super::emulate::run(&lowered, &mut memory, &[42], 60).unwrap_err();
    match error {
        super::emulate::EmuError::OsrExit(exit) => {
            assert_eq!(exit.reason, super::emulate::OsrExitReason::StepLimit);
            assert_eq!(exit.recovered.operands.first(), Some(&(ValType::I32, 42)));
            assert!(!exit.recovered.operands.is_empty());
            assert_eq!(
                exit.recovered.frames[0].params[0],
                exit.recovered.frames[0].locals[0]
            );
        }
        other => panic!("expected an OSR exit, got {other:?}"),
    }
}

#[test]
fn osr_branch_exit_keeps_an_operand_prefix() {
    let code = [
        0x02, 0x40, // outer block
        0x41, 42, // operand prefix
        0x03, 0x40, // loop
        0x20, 0, 0x45, // n == 0
        0x04, 0x40, // if
        0x0c, 2,    // br 2: leave the loop and outer block
        0x0b, // end if
        0x20, 0, 0x41, 1, 0x6b, 0x21, 0, // n = n - 1
        0x20, 0, 0x0d, 0,    // br_if 0
        0x0b, // end loop
        0x1a, // drop the prefix on fallthrough
        0x0b, // end outer block
        0x0b,
    ];
    let bytes = module_for(&[I32], &[], &[0], &code);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    let emulation = super::emulate::run(
        &lowered,
        &mut memory,
        &[5],
        super::emulate::DEFAULT_STEP_LIMIT,
    )
    .unwrap();
    assert!(emulation.dispatch.osr_entries >= 1);
    let exit = emulation.last_osr_exit.as_ref().unwrap();
    assert_eq!(exit.reason, super::emulate::OsrExitReason::LoopExit);
    assert_eq!(exit.recovered.operands.first(), Some(&(ValType::I32, 42)));
    assert_eq!(interpreter(&bytes, &[Value::I32(5)]).unwrap(), []);
}

fn module_for_call_indirect() -> Vec<u8> {
    let mut out = HEADER.to_vec();
    out.extend(section(
        1,
        &vector(&[func_type(&[I32, I32], &[I32]), func_type(&[I32], &[I32])]),
    ));
    out.extend(section(3, &vector(&[vec![0], vec![1], vec![1], vec![0]])));
    out.extend(section(4, &vector(&[vec![0x70, 0, 4]])));
    out.extend(section(5, &[1, 0, 1]));
    out.extend(section(7, &vector(&[vec![1, b'f', 0, 0]])));
    out.extend(section(9, &vector(&[vec![0, 0x41, 0, 0x0b, 3, 1, 2, 3]])));
    let caller = [0x20, 0, 0x20, 1, 0x11, 1, 0, 0x0b];
    let first = [0x20, 0, 0x41, 1, 0x6a, 0x0b];
    let second = [0x20, 0, 0x41, 10, 0x6c, 0x0b];
    let writer = [0x41, 0, 0x20, 0, 0x36, 2, 0, 0x20, 0, 0x0b];
    out.extend(section(
        10,
        &vector(&[
            body(&[0], &caller),
            body(&[0], &first),
            body(&[0], &second),
            body(&[0], &writer),
        ]),
    ));
    out
}

fn call_indirect_table() -> super::emulate::IndirectTable {
    super::emulate::IndirectTable {
        entries: vec![
            Some(super::emulate::TableFunction::Defined(1)),
            Some(super::emulate::TableFunction::Defined(2)),
            Some(super::emulate::TableFunction::Defined(3)),
            None,
        ],
        imports: Vec::new(),
        ..Default::default()
    }
}

#[test]
fn call_indirect_checks_bounds_null_signature_and_table_changes() {
    let bytes = module_for_call_indirect();
    let module = wasm_module::parse(&bytes).unwrap();
    crate::wasm_validate::validate_bodies(&module, &bytes).unwrap();
    let plan = super::lower::lower_module(&module, &bytes).unwrap();
    assert_eq!(plan.functions[0].call_indirects.len(), 1);
    let site = &plan.functions[0].call_indirects[0];
    assert_eq!(site.type_index, 1);
    assert_eq!(site.table_index, 0);
    assert_eq!(site.arguments, 1);
    assert_eq!(site.params, [ValType::I32]);
    assert_eq!(site.result, Some(ValType::I32));
    let decoded = plan.functions[0]
        .instructions
        .iter()
        .find(|instr| matches!(instr.op, Op::CallIndirect { .. }))
        .unwrap();
    assert_eq!(
        decoded.op,
        Op::CallIndirect {
            type_index: 1,
            table_index: 0,
            arguments: 1,
            results: TypeSeq::from_slice(&[ValType::I32]).unwrap(),
        }
    );

    let table = call_indirect_table();
    let mut memory = vec![0u8; 65536];
    for (index, expected) in [(0i64, 6i64), (1, 50)] {
        let emulation = super::emulate::run_module_memory_table(
            &plan,
            "f",
            &table,
            &mut memory,
            65536,
            &[5, index],
            super::emulate::DEFAULT_STEP_LIMIT,
        )
        .unwrap();
        assert_eq!(emulation.value, expected as u64);
        assert_eq!(emulation.dispatch.calls, 1);
        assert_eq!(
            interpreter(&bytes, &[Value::I32(5), Value::I32(index as i32)]).unwrap(),
            [Value::I32(expected as i32)]
        );
    }

    let mut memory = vec![0u8; 65536];
    let error = super::emulate::run_module_memory_table(
        &plan,
        "f",
        &table,
        &mut memory,
        65536,
        &[5, 2],
        super::emulate::DEFAULT_STEP_LIMIT,
    )
    .unwrap_err();
    match error {
        super::emulate::EmuError::Trap {
            kind, recovered, ..
        } => {
            assert_eq!(kind, TrapKind::BadSignature);
            assert_eq!(recovered.operands, [(ValType::I32, 5), (ValType::I32, 2)]);
            assert_eq!(recovered.consumed, 2);
        }
        other => panic!("expected a signature trap, got {other:?}"),
    }
    assert_eq!(&memory[..4], &0i32.to_le_bytes());
    assert!(matches!(
        interpreter(&bytes, &[Value::I32(5), Value::I32(2)]),
        Err(CallError::Trap(Trap::BadSignature))
    ));

    assert!(matches!(
        super::emulate::run_module_memory_table(
            &plan,
            "f",
            &table,
            &mut memory,
            65536,
            &[5, 3],
            super::emulate::DEFAULT_STEP_LIMIT,
        ),
        Err(super::emulate::EmuError::Trap {
            kind: TrapKind::BadSignature,
            ..
        })
    ));
    assert!(matches!(
        super::emulate::run_module_memory_table(
            &plan,
            "f",
            &table,
            &mut memory,
            65536,
            &[5, 4],
            super::emulate::DEFAULT_STEP_LIMIT,
        ),
        Err(super::emulate::EmuError::Trap {
            kind: TrapKind::OutOfBoundsCallIndirect,
            ..
        })
    ));
    assert!(matches!(
        interpreter(&bytes, &[Value::I32(5), Value::I32(3)]),
        Err(CallError::Trap(Trap::BadSignature))
    ));
    assert!(matches!(
        interpreter(&bytes, &[Value::I32(5), Value::I32(4)]),
        Err(CallError::Trap(Trap::OutOfBoundsCallIndirect))
    ));

    let mut swapped = call_indirect_table();
    swapped.entries.swap(0, 1);
    assert_eq!(
        super::emulate::run_module_memory_table(
            &plan,
            "f",
            &swapped,
            &mut memory,
            65536,
            &[5, 0],
            super::emulate::DEFAULT_STEP_LIMIT,
        )
        .unwrap()
        .value,
        50
    );
    assert_eq!(
        super::emulate::run_module_memory_table(
            &plan,
            "f",
            &swapped,
            &mut memory,
            65536,
            &[5, 1],
            super::emulate::DEFAULT_STEP_LIMIT,
        )
        .unwrap()
        .value,
        6
    );

    let mut imported = call_indirect_table();
    imported.entries[0] = Some(super::emulate::TableFunction::Imported(0));
    imported.imports.push(super::emulate::ImportedFunction {
        params: vec![ValType::I32],
        result: Some(ValType::I32),
        results: vec![ValType::I32],
        value: 99,
        values: Vec::new(),
    });
    assert_eq!(
        super::emulate::run_module_memory_table(
            &plan,
            "f",
            &imported,
            &mut memory,
            65536,
            &[5, 0],
            super::emulate::DEFAULT_STEP_LIMIT,
        )
        .unwrap()
        .value,
        99
    );
}

fn module_for_call_indirect_nested(elements: &[u32]) -> Vec<u8> {
    let mut out = HEADER.to_vec();
    out.extend(section(
        1,
        &vector(&[
            func_type(&[I32, I32], &[I32]),
            func_type(&[I32], &[I32]),
            func_type(&[I32], &[I64]),
            func_type(&[I32, I32], &[I64]),
        ]),
    ));
    out.extend(section(
        3,
        &vector(&[vec![0], vec![1], vec![1], vec![2], vec![3]]),
    ));
    out.extend(section(4, &vector(&[vec![0x70, 0, elements.len() as u8]])));
    out.extend(section(5, &[1, 0, 1]));
    out.extend(section(
        7,
        &vector(&[vec![1, b'f', 0, 0], vec![1, b'g', 0, 4]]),
    ));
    let mut element = vec![0, 0x41, 0, 0x0b, elements.len() as u8];
    for &function in elements {
        element.push(function as u8);
    }
    out.extend(section(9, &vector(&[element])));
    let caller = [0x20, 0, 0x20, 1, 0x11, 1, 0, 0x0b];
    let nested = [0x20, 0, 0x41, 1, 0x11, 1, 0, 0x0b];
    let add = [0x20, 0, 0x41, 2, 0x6a, 0x0b];
    let constant = [0x42, 42, 0x0b];
    let i64_caller = [0x20, 0, 0x20, 1, 0x11, 2, 0, 0x0b];
    out.extend(section(
        10,
        &vector(&[
            body(&[0], &caller),
            body(&[0], &nested),
            body(&[0], &add),
            body(&[0], &constant),
            body(&[0], &i64_caller),
        ]),
    ));
    out
}

#[test]
fn nested_call_indirect_handles_same_and_different_return_types() {
    let bytes = module_for_call_indirect_nested(&[1, 2, 3]);
    let module = wasm_module::parse(&bytes).unwrap();
    crate::wasm_validate::validate_bodies(&module, &bytes).unwrap();
    let plan = super::lower::lower_module(&module, &bytes).unwrap();
    let table = super::emulate::IndirectTable {
        entries: vec![
            Some(super::emulate::TableFunction::Defined(1)),
            Some(super::emulate::TableFunction::Defined(2)),
            Some(super::emulate::TableFunction::Defined(3)),
        ],
        imports: Vec::new(),
        ..Default::default()
    };
    let mut memory = vec![0u8; 65536];
    let emulation = super::emulate::run_module_memory_table(
        &plan,
        "f",
        &table,
        &mut memory,
        65536,
        &[5, 0],
        super::emulate::DEFAULT_STEP_LIMIT,
    )
    .unwrap();
    assert_eq!(emulation.value, 7);
    assert_eq!(emulation.dispatch.calls, 2);
    assert_eq!(emulation.dispatch.instructions, emulation.steps);
    assert_eq!(
        interpreter(&bytes, &[Value::I32(5), Value::I32(0)]).unwrap(),
        [Value::I32(7)]
    );
    let emulation = super::emulate::run_module_memory_table(
        &plan,
        "g",
        &table,
        &mut memory,
        65536,
        &[5, 2],
        super::emulate::DEFAULT_STEP_LIMIT,
    )
    .unwrap();
    assert_eq!(emulation.value, 42);
    assert_eq!(
        interpreter_export(&bytes, "g", &[Value::I32(5), Value::I32(2)]).unwrap(),
        [Value::I64(42)]
    );
}

#[test]
fn nested_call_indirect_trap_reconstructs_both_frames() {
    let bytes = module_for_call_indirect_nested(&[1, 0, 3]);
    let module = wasm_module::parse(&bytes).unwrap();
    crate::wasm_validate::validate_bodies(&module, &bytes).unwrap();
    let plan = super::lower::lower_module(&module, &bytes).unwrap();
    let table = super::emulate::IndirectTable {
        entries: vec![
            Some(super::emulate::TableFunction::Defined(1)),
            Some(super::emulate::TableFunction::Defined(0)),
            Some(super::emulate::TableFunction::Defined(3)),
        ],
        imports: Vec::new(),
        ..Default::default()
    };
    let mut memory = vec![0u8; 65536];
    let error = super::emulate::run_module_memory_table(
        &plan,
        "f",
        &table,
        &mut memory,
        65536,
        &[5, 0],
        super::emulate::DEFAULT_STEP_LIMIT,
    )
    .unwrap_err();
    match error {
        super::emulate::EmuError::Trap {
            kind, recovered, ..
        } => {
            assert_eq!(kind, TrapKind::BadSignature);
            assert_eq!(recovered.frames.len(), 2);
            assert_eq!(recovered.frames[0].function, 0);
            assert_eq!(recovered.frames[1].function, 1);
            assert_eq!(recovered.operands, [(ValType::I32, 5), (ValType::I32, 1)]);
            assert_eq!(recovered.consumed, 2);
        }
        other => panic!("expected a signature trap, got {other:?}"),
    }
    assert!(matches!(
        interpreter(&bytes, &[Value::I32(5), Value::I32(0)]),
        Err(CallError::Trap(Trap::BadSignature))
    ));
}

#[test]
fn call_indirect_uses_an_exact_step_budget() {
    let bytes = module_for_call_indirect();
    let module = wasm_module::parse(&bytes).unwrap();
    crate::wasm_validate::validate_bodies(&module, &bytes).unwrap();
    let plan = super::lower::lower_module(&module, &bytes).unwrap();
    let table = call_indirect_table();
    let mut memory = vec![0u8; 65536];
    let full = super::emulate::run_module_memory_table(
        &plan,
        "f",
        &table,
        &mut memory,
        65536,
        &[5, 0],
        super::emulate::DEFAULT_STEP_LIMIT,
    )
    .unwrap();
    let exact = super::emulate::run_module_memory_table(
        &plan,
        "f",
        &table,
        &mut memory,
        65536,
        &[5, 0],
        full.steps,
    )
    .unwrap();
    assert_eq!(exact.value, 6);
    assert_eq!(exact.steps, full.steps);
    assert!(matches!(
        super::emulate::run_module_memory_table(
            &plan,
            "f",
            &table,
            &mut memory,
            65536,
            &[5, 0],
            full.steps - 1,
        ),
        Err(super::emulate::EmuError::StepLimit { .. })
    ));
}

#[test]
fn osr_callee_step_limit_reconstructs_operands_and_frames() {
    let caller = [
        0x03, 0x40, // loop
        0x20, 0, 0x41, 1, 0x6b, 0x21, 0, // n = n - 1
        0x20, 0, 0x45, // n == 0
        0x04, 0x40, // if
        0x41, 0, 0x10, 1, 0x1a, // i32.const 0; call 1; drop
        0x0b, // end if
        0x20, 0, 0x0d, 0,    // br_if 0
        0x0b, // end loop
        0x41, 0, 0x0b,
    ];
    let mut callee = vec![0x41, 42];
    for _ in 0..50 {
        callee.extend([0x41, 1, 0x6a]);
    }
    callee.push(0x0b);
    let bytes = module_for_two(&[I32], &[I32], &[0], &caller, &[0], &callee);
    let module = wasm_module::parse(&bytes).unwrap();
    crate::wasm_validate::validate_bodies(&module, &bytes).unwrap();
    let plan = super::lower::lower_module(&module, &bytes).unwrap();
    let mut memory = vec![0u8; 65536];
    let full = super::emulate::run_module(
        &plan,
        "f",
        &mut memory,
        &[5],
        super::emulate::DEFAULT_STEP_LIMIT,
    )
    .unwrap();
    assert!(full.dispatch.osr_entries >= 1);
    let error =
        super::emulate::run_module(&plan, "f", &mut memory, &[5], full.steps - 40).unwrap_err();
    match error {
        super::emulate::EmuError::OsrExit(exit) => {
            assert_eq!(exit.reason, super::emulate::OsrExitReason::StepLimit);
            assert_eq!(exit.recovered.frames.len(), 2);
            assert_eq!(exit.recovered.frames[0].function, 0);
            assert_eq!(exit.recovered.frames[1].function, 1);
            assert!(!exit.recovered.operands.is_empty());
        }
        other => panic!("expected an OSR step exit, got {other:?}"),
    }
}

fn module_for_call_indirect_osr() -> Vec<u8> {
    let mut out = HEADER.to_vec();
    out.extend(section(1, &vector(&[func_type(&[I32], &[I32])])));
    out.extend(section(3, &vector(&[vec![0]])));
    out.extend(section(4, &vector(&[vec![0x70, 0, 0]])));
    out.extend(section(7, &vector(&[vec![1, b'f', 0, 0]])));
    let code = [
        0x03, 0x40, // loop
        0x20, 0, 0x41, 1, 0x6b, 0x21, 0, // n = n - 1
        0x20, 0, 0x45, // n == 0
        0x04, 0x40, // if
        0x41, 5, 0x41, 4, 0x11, 0, 0, 0x1a, // call_indirect 0 0; drop
        0x0b, // end if
        0x20, 0, 0x0d, 0,    // br_if 0
        0x0b, // end loop
        0x41, 0, 0x0b,
    ];
    out.extend(section(10, &vector(&[body(&[0], &code)])));
    out
}

#[test]
fn call_indirect_trap_inside_osr_exits_with_operands() {
    let bytes = module_for_call_indirect_osr();
    let module = wasm_module::parse(&bytes).unwrap();
    crate::wasm_validate::validate_bodies(&module, &bytes).unwrap();
    let plan = super::lower::lower_module(&module, &bytes).unwrap();
    let site = plan.functions[0].call_indirects[0].clone();
    let table = super::emulate::IndirectTable::default();
    let mut memory = vec![0u8; 65536];
    let error = super::emulate::run_module_memory_table(
        &plan,
        "f",
        &table,
        &mut memory,
        65536,
        &[5],
        super::emulate::DEFAULT_STEP_LIMIT,
    )
    .unwrap_err();
    match error {
        super::emulate::EmuError::OsrExit(exit) => {
            assert_eq!(
                exit.reason,
                super::emulate::OsrExitReason::Trap(TrapKind::OutOfBoundsCallIndirect)
            );
            assert_eq!(exit.loop_offset, plan.functions[0].loops[0].offset);
            assert_eq!(exit.wasm_offset, site.wasm_offset);
            assert_eq!(
                exit.recovered.operands,
                [(ValType::I32, 5), (ValType::I32, 4)]
            );
            assert_eq!(exit.recovered.consumed, 2);
            assert_eq!(exit.recovered.frames[0].locals, [0]);
        }
        other => panic!("expected an OSR trap exit, got {other:?}"),
    }
    assert!(matches!(
        interpreter(&bytes, &[Value::I32(5)]),
        Err(CallError::Trap(Trap::OutOfBoundsCallIndirect))
    ));
}

fn emulate_full(
    lowered: &LoweredFunction,
    memory: &mut [u8],
    args: &[i64],
) -> Result<super::emulate::Emulation, super::emulate::EmuError> {
    super::emulate::run(lowered, memory, args, super::emulate::DEFAULT_STEP_LIMIT)
}

#[test]
fn f64_parameter_arithmetic_matches_reference_and_interpreter() {
    let cases: [(u8, f64, f64, f64); 6] = [
        (0xa0, 1.5, 2.25, 3.75),
        (0xa1, 1.5, 2.25, -0.75),
        (0xa2, 1.5, 2.25, 3.375),
        (0xa3, 7.5, 2.5, 3.0),
        (0xa4, -0.0, 0.0, -0.0),
        (0xa5, -0.0, 0.0, 0.0),
    ];
    let mut memory = vec![0u8; 65536];
    for (op, lhs, rhs, expected) in cases {
        let code = [0x20, 0, 0x20, 1, op, 0x0b];
        let bytes = module_for(&[0x7c, 0x7c], &[0x7c], &[0], &code);
        let lowered = lower(&bytes);
        let args = [lhs.to_bits() as i64, rhs.to_bits() as i64];
        let emulation = emulate_full(&lowered, &mut memory, &args).unwrap();
        let value = f64::from_bits(emulation.fp_value);
        assert_eq!(value.to_bits(), expected.to_bits(), "opcode {op:#04x}");
        assert_eq!(
            evaluate(&lowered.instructions, &args).unwrap(),
            [expected.to_bits() as i64]
        );
        assert_eq!(
            interpreter(&bytes, &[Value::F64(lhs), Value::F64(rhs)]).unwrap(),
            [Value::F64(expected)]
        );
    }
}

#[test]
fn f64_min_max_nan_and_signed_zero_match_the_interpreter() {
    let cases: [(u8, f64, f64); 4] = [
        (0xa4, f64::NAN, 1.0),
        (0xa5, 1.0, f64::NAN),
        (0xa4, 0.0, -0.0),
        (0xa5, -0.0, 0.0),
    ];
    let mut memory = vec![0u8; 65536];
    for (op, lhs, rhs) in cases {
        let code = [0x20, 0, 0x20, 1, op, 0x0b];
        let bytes = module_for(&[0x7c, 0x7c], &[0x7c], &[0], &code);
        let lowered = lower(&bytes);
        let args = [lhs.to_bits() as i64, rhs.to_bits() as i64];
        let emulation = emulate_full(&lowered, &mut memory, &args).unwrap();
        let value = f64::from_bits(emulation.fp_value);
        let interpreted = interpreter(&bytes, &[Value::F64(lhs), Value::F64(rhs)]).unwrap();
        match interpreted[0] {
            Value::F64(expected) => {
                if expected.is_nan() {
                    assert!(value.is_nan(), "opcode {op:#04x}");
                } else {
                    assert_eq!(value.to_bits(), expected.to_bits(), "opcode {op:#04x}");
                }
            }
            _ => panic!("expected f64"),
        }
    }
}

#[test]
fn f64_comparisons_match_the_interpreter() {
    let comparisons = [0x61, 0x62, 0x63, 0x64, 0x65, 0x66];
    let cases = [
        (1.5, 2.5),
        (2.5, 1.5),
        (2.5, 2.5),
        (f64::NAN, 1.0),
        (1.0, f64::NAN),
        (0.0, -0.0),
    ];
    let mut memory = vec![0u8; 65536];
    for op in comparisons {
        let code = [0x20, 0, 0x20, 1, op, 0x0b];
        let bytes = module_for(&[0x7c, 0x7c], &[0x7f], &[0], &code);
        let lowered = lower(&bytes);
        for (lhs, rhs) in cases {
            let args = [lhs.to_bits() as i64, rhs.to_bits() as i64];
            let emulation = emulate_full(&lowered, &mut memory, &args).unwrap();
            assert_eq!(
                interpreter(&bytes, &[Value::F64(lhs), Value::F64(rhs)]).unwrap(),
                [i32_value(emulation.value)],
                "opcode {op:#04x} lhs {lhs} rhs {rhs}"
            );
        }
    }
}

#[test]
fn f64_block_branch_and_if_join_match_the_interpreter() {
    let mut memory = vec![0u8; 65536];
    let code = [0x02, 0x7c, 0x20, 0, 0x0c, 0, 0x0b, 0x0b];
    let bytes = module_for(&[0x7c], &[0x7c], &[0], &code);
    let lowered = lower(&bytes);
    let args = [1.5f64.to_bits() as i64];
    assert_eq!(
        f64::from_bits(emulate_full(&lowered, &mut memory, &args).unwrap().fp_value),
        1.5
    );
    assert_eq!(
        interpreter(&bytes, &[Value::F64(1.5)]).unwrap(),
        [Value::F64(1.5)]
    );

    let mut code = vec![0x20, 0, 0x04, 0x7c];
    code.extend(f64_const(1.5));
    code.push(0x05);
    code.extend(f64_const(2.5));
    code.extend([0x0b, 0x0b]);
    let bytes = module_for(&[0x7f], &[0x7c], &[0], &code);
    let lowered = lower(&bytes);
    for condition in [0i64, 1] {
        let emulation = emulate_full(&lowered, &mut memory, &[condition]).unwrap();
        assert_eq!(
            interpreter(&bytes, &[Value::I32(condition as i32)]).unwrap(),
            [Value::F64(f64::from_bits(emulation.fp_value))]
        );
    }
}

#[test]
fn f64_select_matches_the_interpreter() {
    let code = [0x20, 0, 0x20, 1, 0x20, 2, 0x1b, 0x0b];
    let bytes = module_for(&[0x7c, 0x7c, 0x7f], &[0x7c], &[0], &code);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    for condition in [0i64, 1] {
        let args = [1.5f64.to_bits() as i64, 2.5f64.to_bits() as i64, condition];
        let emulation = emulate_full(&lowered, &mut memory, &args).unwrap();
        assert_eq!(
            interpreter(
                &bytes,
                &[
                    Value::F64(1.5),
                    Value::F64(2.5),
                    Value::I32(condition as i32)
                ]
            )
            .unwrap(),
            [Value::F64(f64::from_bits(emulation.fp_value))]
        );
    }
}

#[test]
fn f64_load_store_matches_the_interpreter() {
    let code = [0x41, 0, 0x20, 0, 0x39, 3, 0, 0x41, 0, 0x2b, 3, 0, 0x0b];
    let bytes = module_for_memory(&[0x7c], &[0x7c], &[0], &code);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    let args = [2.5f64.to_bits() as i64];
    let emulation = emulate_full(&lowered, &mut memory, &args).unwrap();
    assert_eq!(f64::from_bits(emulation.fp_value), 2.5);
    assert_eq!(&memory[..8], &2.5f64.to_bits().to_le_bytes());
    assert_eq!(
        interpreter(&bytes, &[Value::F64(2.5)]).unwrap(),
        [Value::F64(2.5)]
    );
}

#[test]
fn mixed_integer_and_f64_call_transfers_arguments_and_result() {
    let callee = [
        0x20, 1, // local.get f64
        0x20, 0, 0xb7, // local.get i32; f64.convert_i32_s
        0xa0, // f64.add
        0x0b,
    ];
    let caller = [0x20, 0, 0x20, 1, 0x10, 1, 0x0b];
    let bytes = module_for_two(&[0x7f, 0x7c], &[0x7c], &[0], &caller, &[0], &callee);
    let module = wasm_module::parse(&bytes).unwrap();
    crate::wasm_validate::validate_bodies(&module, &bytes).unwrap();
    let plan = super::lower::lower_module(&module, &bytes).unwrap();
    let mut memory = vec![0u8; 65536];
    let args = [7, 1.5f64.to_bits() as i64];
    let emulation = super::emulate::run_module(
        &plan,
        "f",
        &mut memory,
        &args,
        super::emulate::DEFAULT_STEP_LIMIT,
    )
    .unwrap();
    assert_eq!(emulation.dispatch.calls, 1);
    assert_eq!(f64::from_bits(emulation.fp_value), 8.5);
    assert_eq!(
        interpreter(&bytes, &[Value::I32(7), Value::F64(1.5)]).unwrap(),
        [Value::F64(8.5)]
    );
}

#[test]
fn f32_parameter_arithmetic_and_comparisons_match_the_interpreter() {
    let arithmetic: [(u8, f32, f32, f32); 6] = [
        (0x92, 1.5, 2.25, 3.75),
        (0x93, 1.5, 2.25, -0.75),
        (0x94, 1.5, 2.25, 3.375),
        (0x95, 7.5, 2.5, 3.0),
        (0x96, -0.0, 0.0, -0.0),
        (0x97, -0.0, 0.0, 0.0),
    ];
    let mut memory = vec![0u8; 65536];
    for (op, lhs, rhs, expected) in arithmetic {
        let code = [0x20, 0, 0x20, 1, op, 0x0b];
        let bytes = module_for(&[0x7d, 0x7d], &[0x7d], &[0], &code);
        let lowered = lower(&bytes);
        let args = [i64::from(lhs.to_bits()), i64::from(rhs.to_bits())];
        let emulation = emulate_full(&lowered, &mut memory, &args).unwrap();
        let value = f32::from_bits(emulation.fp_value as u32);
        assert_eq!(value.to_bits(), expected.to_bits(), "opcode {op:#04x}");
        assert_eq!(
            interpreter(&bytes, &[Value::F32(lhs), Value::F32(rhs)]).unwrap(),
            [Value::F32(expected)]
        );
    }

    for op in [0x5b, 0x5c, 0x5d, 0x5e, 0x5f, 0x60] {
        let code = [0x20, 0, 0x20, 1, op, 0x0b];
        let bytes = module_for(&[0x7d, 0x7d], &[0x7f], &[0], &code);
        let lowered = lower(&bytes);
        for (lhs, rhs) in [(1.5f32, 2.5f32), (f32::NAN, 1.0), (0.0, -0.0)] {
            let args = [i64::from(lhs.to_bits()), i64::from(rhs.to_bits())];
            let emulation = emulate_full(&lowered, &mut memory, &args).unwrap();
            assert_eq!(
                interpreter(&bytes, &[Value::F32(lhs), Value::F32(rhs)]).unwrap(),
                [i32_value(emulation.value)],
                "opcode {op:#04x}"
            );
        }
    }
}

#[test]
fn f32_conversions_and_truncation_traps_match_the_interpreter() {
    let mut memory = vec![0u8; 65536];
    let code = [0x20, 0, 0xb2, 0xa8, 0x0b];
    let bytes = module_for(&[0x7f], &[0x7f], &[0], &code);
    let lowered = lower(&bytes);
    for value in [0i32, 42, -7, i32::MIN, 1 << 20] {
        let args = [i64::from(value)];
        let emulation = emulate_full(&lowered, &mut memory, &args).unwrap();
        assert_eq!(
            interpreter(&bytes, &[Value::I32(value)]).unwrap(),
            [i32_value(emulation.value)]
        );
    }

    let cases: [(u8, f32, Option<i32>); 9] = [
        (0xa8, 3.9, Some(3)),
        (0xa8, -3.9, Some(-3)),
        (0xa8, -2147483648.0, Some(i32::MIN)),
        (0xa8, 2147483648.0, None),
        (0xa8, f32::NAN, None),
        (0xa9, 42.0, Some(42)),
        (0xa9, -0.9, Some(0)),
        (0xa9, -1.0, None),
        (0xa9, 4294967296.0, None),
    ];
    for (op, value, expected) in cases {
        let mut code = vec![0x43];
        code.extend(value.to_bits().to_le_bytes());
        code.extend([op, 0x0b]);
        let bytes = module_for(&[], &[0x7f], &[0], &code);
        let lowered = lower(&bytes);
        let result = emulate_full(&lowered, &mut memory, &[]);
        let interpreted = interpreter(&bytes, &[]);
        match expected {
            Some(expected) => {
                assert_eq!(result.unwrap().value as u32 as i32, expected);
                assert_eq!(interpreted.unwrap(), [Value::I32(expected)]);
            }
            None => {
                assert!(matches!(
                    result,
                    Err(super::emulate::EmuError::Trap {
                        kind: TrapKind::OutOfBoundsTrunc,
                        ..
                    })
                ));
                assert!(matches!(
                    interpreted,
                    Err(CallError::Trap(Trap::OutOfBoundsTrunc))
                ));
            }
        }
    }
}

#[test]
fn f32_block_select_load_store_and_conversions_match_the_interpreter() {
    let mut memory = vec![0u8; 65536];
    let code = [0x02, 0x7d, 0x20, 0, 0x0c, 0, 0x0b, 0x0b];
    let bytes = module_for(&[0x7d], &[0x7d], &[0], &code);
    let lowered = lower(&bytes);
    let args = [i64::from(1.5f32.to_bits())];
    let emulation = emulate_full(&lowered, &mut memory, &args).unwrap();
    assert_eq!(f32::from_bits(emulation.fp_value as u32), 1.5);
    assert_eq!(
        interpreter(&bytes, &[Value::F32(1.5)]).unwrap(),
        [Value::F32(1.5)]
    );

    let mut code = vec![0x20, 0, 0x04, 0x7d];
    code.push(0x43);
    code.extend(1.5f32.to_bits().to_le_bytes());
    code.push(0x05);
    code.push(0x43);
    code.extend(2.5f32.to_bits().to_le_bytes());
    code.extend([0x0b, 0x0b]);
    let bytes = module_for(&[0x7f], &[0x7d], &[0], &code);
    let lowered = lower(&bytes);
    for condition in [0i64, 1] {
        let emulation = emulate_full(&lowered, &mut memory, &[condition]).unwrap();
        assert_eq!(
            interpreter(&bytes, &[Value::I32(condition as i32)]).unwrap(),
            [Value::F32(f32::from_bits(emulation.fp_value as u32))]
        );
    }

    let code = [0x20, 0, 0x20, 1, 0x20, 2, 0x1b, 0x0b];
    let bytes = module_for(&[0x7d, 0x7d, 0x7f], &[0x7d], &[0], &code);
    let lowered = lower(&bytes);
    for condition in [0i64, 1] {
        let args = [
            i64::from(1.5f32.to_bits()),
            i64::from(2.5f32.to_bits()),
            condition,
        ];
        let emulation = emulate_full(&lowered, &mut memory, &args).unwrap();
        assert_eq!(
            interpreter(
                &bytes,
                &[
                    Value::F32(1.5),
                    Value::F32(2.5),
                    Value::I32(condition as i32)
                ]
            )
            .unwrap(),
            [Value::F32(f32::from_bits(emulation.fp_value as u32))]
        );
    }

    let code = [0x41, 0, 0x20, 0, 0x38, 2, 0, 0x41, 0, 0x2a, 2, 0, 0x0b];
    let bytes = module_for_memory(&[0x7d], &[0x7d], &[0], &code);
    let lowered = lower(&bytes);
    let args = [i64::from(2.5f32.to_bits())];
    let emulation = emulate_full(&lowered, &mut memory, &args).unwrap();
    assert_eq!(f32::from_bits(emulation.fp_value as u32), 2.5);
    assert_eq!(&memory[..4], &2.5f32.to_bits().to_le_bytes());
    assert_eq!(
        interpreter(&bytes, &[Value::F32(2.5)]).unwrap(),
        [Value::F32(2.5)]
    );

    let code = [0x20, 0, 0xb6, 0x0b];
    let bytes = module_for(&[0x7c], &[0x7d], &[0], &code);
    let lowered = lower(&bytes);
    let args = [1.5f64.to_bits() as i64];
    let emulation = emulate_full(&lowered, &mut memory, &args).unwrap();
    assert_eq!(f32::from_bits(emulation.fp_value as u32), 1.5);
    assert_eq!(
        interpreter(&bytes, &[Value::F64(1.5)]).unwrap(),
        [Value::F32(1.5)]
    );

    let code = [0x20, 0, 0xbb, 0x0b];
    let bytes = module_for(&[0x7d], &[0x7c], &[0], &code);
    let lowered = lower(&bytes);
    let args = [i64::from(1.5f32.to_bits())];
    let emulation = emulate_full(&lowered, &mut memory, &args).unwrap();
    assert_eq!(f64::from_bits(emulation.fp_value), 1.5);
    assert_eq!(
        interpreter(&bytes, &[Value::F32(1.5)]).unwrap(),
        [Value::F64(1.5)]
    );

    let code = [0x20, 0, 0xbe, 0xbc, 0x0b];
    let bytes = module_for(&[0x7f], &[0x7f], &[0], &code);
    let lowered = lower(&bytes);
    for bits in [0i32, 1, 0x3fc0_0000, -1] {
        let emulation = emulate_full(&lowered, &mut memory, &[i64::from(bits)]).unwrap();
        assert_eq!(emulation.value as u32 as i32, bits);
        assert_eq!(
            interpreter(&bytes, &[Value::I32(bits)]).unwrap(),
            [Value::I32(bits)]
        );
    }
}

#[test]
fn nested_trap_reconstructs_original_caller_operands() {
    let callee = [0x20, 0, 0x41, 0, 0x6d, 0x0b];
    let caller = [
        0x41, 42, // caller operand prefix
        0x20, 0, // argument
        0x10, 1,    // call callee
        0x1a, // drop result on the non-trapping path
        0x1a, // drop prefix
        0x41, 0, 0x0b,
    ];
    let bytes = module_for_two(&[0x7f], &[0x7f], &[0], &caller, &[0], &callee);
    let module = wasm_module::parse(&bytes).unwrap();
    crate::wasm_validate::validate_bodies(&module, &bytes).unwrap();
    let plan = super::lower::lower_module(&module, &bytes).unwrap();
    let mut memory = vec![0u8; 65536];
    let error = super::emulate::run_module(
        &plan,
        "f",
        &mut memory,
        &[7],
        super::emulate::DEFAULT_STEP_LIMIT,
    )
    .unwrap_err();
    match error {
        super::emulate::EmuError::Trap { recovered, .. } => {
            assert_eq!(recovered.frames.len(), 2);
            assert_eq!(
                recovered.frames[0].operands,
                [(ValType::I32, 42), (ValType::I32, 7)]
            );
            assert_eq!(
                recovered.frames[1].operands,
                [(ValType::I32, 7), (ValType::I32, 0)]
            );
            assert_eq!(recovered.operands, [(ValType::I32, 7), (ValType::I32, 0)]);
        }
        other => panic!("expected a trap, got {other:?}"),
    }
    assert!(matches!(
        interpreter(&bytes, &[Value::I32(7)]),
        Err(CallError::Trap(Trap::DivisionByZero))
    ));
}

#[test]
fn osr_keeps_a_live_f64_operand() {
    let mut code = vec![0x44];
    code.extend(1.5f64.to_bits().to_le_bytes());
    code.extend([
        0x03, 0x40, // loop
        0x20, 0, 0x41, 1, 0x6b, 0x21, 0, // n = n - 1
        0x20, 0, 0x0d, 0,    // br_if 0
        0x0b, // end loop
        0x0b,
    ]);
    let bytes = module_for(&[0x7f], &[0x7c], &[0], &code);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    let full = emulate_full(&lowered, &mut memory, &[5]).unwrap();
    assert_eq!(f64::from_bits(full.fp_value), 1.5);
    let entry = full.last_osr_entry.as_ref().unwrap();
    assert_eq!(
        entry.recovered.operands,
        [(ValType::F64, 1.5f64.to_bits() as i64)]
    );
    let exit = full.last_osr_exit.as_ref().unwrap();
    assert_eq!(
        exit.recovered.operands,
        [(ValType::F64, 1.5f64.to_bits() as i64)]
    );

    let error = super::emulate::run(&lowered, &mut memory, &[100], 60).unwrap_err();
    match error {
        super::emulate::EmuError::OsrExit(exit) => {
            assert_eq!(exit.reason, super::emulate::OsrExitReason::StepLimit);
            assert_eq!(
                exit.recovered.operands.first(),
                Some(&(ValType::F64, 1.5f64.to_bits() as i64))
            );
        }
        other => panic!("expected an OSR step exit, got {other:?}"),
    }
    assert_eq!(
        interpreter(&bytes, &[Value::I32(5)]).unwrap(),
        [Value::F64(1.5)]
    );
}

#[test]
fn f64_unary_rounding_and_sqrt_match_the_interpreter() {
    let ops = [0x99, 0x9a, 0x9b, 0x9c, 0x9d, 0x9e, 0x9f];
    let values = [1.5f64, -1.5, 2.5, -2.5, 3.7, -3.7, 0.0, -0.0];
    let mut memory = vec![0u8; 65536];
    for op in ops {
        let code = [0x20, 0, op, 0x0b];
        let bytes = module_for(&[0x7c], &[0x7c], &[0], &code);
        let lowered = lower(&bytes);
        for value in values {
            let args = [value.to_bits() as i64];
            let emulation = emulate_full(&lowered, &mut memory, &args).unwrap();
            let result = f64::from_bits(emulation.fp_value);
            let interpreted = interpreter(&bytes, &[Value::F64(value)]).unwrap();
            match interpreted[0] {
                Value::F64(expected) => {
                    if expected.is_nan() {
                        assert!(result.is_nan());
                    } else {
                        assert_eq!(result.to_bits(), expected.to_bits(), "opcode {op:#04x}");
                    }
                }
                _ => panic!("expected f64"),
            }
        }
    }
}

#[test]
fn f32_unary_rounding_min_max_and_sqrt_match_the_interpreter() {
    let unary = [0x8b, 0x8c, 0x8d, 0x8e, 0x8f, 0x90, 0x91];
    let values = [1.5f32, -1.5, 2.5, -2.5, 3.7, -3.7, 0.0, -0.0];
    let mut memory = vec![0u8; 65536];
    for op in unary {
        let code = [0x20, 0, op, 0x0b];
        let bytes = module_for(&[0x7d], &[0x7d], &[0], &code);
        let lowered = lower(&bytes);
        for value in values {
            let args = [i64::from(value.to_bits())];
            let emulation = emulate_full(&lowered, &mut memory, &args).unwrap();
            let result = f32::from_bits(emulation.fp_value as u32);
            let interpreted = interpreter(&bytes, &[Value::F32(value)]).unwrap();
            match interpreted[0] {
                Value::F32(expected) => {
                    if expected.is_nan() {
                        assert!(result.is_nan());
                    } else {
                        assert_eq!(result.to_bits(), expected.to_bits(), "opcode {op:#04x}");
                    }
                }
                _ => panic!("expected f32"),
            }
        }
    }

    for (op, lhs, rhs) in [
        (0x96u8, f32::NAN, 1.0f32),
        (0x97, 1.0, f32::NAN),
        (0x96, 0.0, -0.0),
        (0x97, -0.0, 0.0),
    ] {
        let code = [0x20, 0, 0x20, 1, op, 0x0b];
        let bytes = module_for(&[0x7d, 0x7d], &[0x7d], &[0], &code);
        let lowered = lower(&bytes);
        let args = [i64::from(lhs.to_bits()), i64::from(rhs.to_bits())];
        let emulation = emulate_full(&lowered, &mut memory, &args).unwrap();
        let result = f32::from_bits(emulation.fp_value as u32);
        let interpreted = interpreter(&bytes, &[Value::F32(lhs), Value::F32(rhs)]).unwrap();
        match interpreted[0] {
            Value::F32(expected) => {
                if expected.is_nan() {
                    assert!(result.is_nan());
                } else {
                    assert_eq!(result.to_bits(), expected.to_bits(), "opcode {op:#04x}");
                }
            }
            _ => panic!("expected f32"),
        }
    }
}

#[test]
fn mixed_integer_f32_f64_call_matches_the_interpreter() {
    let callee = [
        0x20, 1, 0xbb, // f64.promote_f32
        0x20, 2, 0xa0, // f64.add
        0x20, 0, 0xb7, // f64.convert_i32_s
        0xa0, 0x0b,
    ];
    let caller = [0x20, 0, 0x20, 1, 0x20, 2, 0x10, 1, 0x0b];
    let bytes = module_for_two(&[0x7f, 0x7d, 0x7c], &[0x7c], &[0], &caller, &[0], &callee);
    let module = wasm_module::parse(&bytes).unwrap();
    crate::wasm_validate::validate_bodies(&module, &bytes).unwrap();
    let plan = super::lower::lower_module(&module, &bytes).unwrap();
    let mut memory = vec![0u8; 65536];
    let args = [3, i64::from(1.5f32.to_bits()), 2.25f64.to_bits() as i64];
    let emulation = super::emulate::run_module(
        &plan,
        "f",
        &mut memory,
        &args,
        super::emulate::DEFAULT_STEP_LIMIT,
    )
    .unwrap();
    assert_eq!(f64::from_bits(emulation.fp_value), 6.75);
    assert_eq!(
        interpreter(&bytes, &[Value::I32(3), Value::F32(1.5), Value::F64(2.25)]).unwrap(),
        [Value::F64(6.75)]
    );
}

#[test]
fn f32_and_f64_out_of_bounds_loads_trap() {
    let f64_code = [0x41, 0xff, 0xff, 0x03, 0x2b, 3, 0, 0x0b];
    let f64_bytes = module_for_memory(&[], &[0x7c], &[0], &f64_code);
    let f64_lowered = lower(&f64_bytes);
    let mut memory = vec![0u8; 65536];
    assert!(matches!(
        emulate_full(&f64_lowered, &mut memory, &[]),
        Err(super::emulate::EmuError::Trap {
            kind: TrapKind::OutOfBoundsMemory,
            ..
        })
    ));
    assert!(matches!(
        interpreter(&f64_bytes, &[]),
        Err(CallError::Trap(Trap::OutOfBoundsMemory))
    ));

    let f32_code = [0x41, 0xff, 0xff, 0x03, 0x2a, 2, 0, 0x0b];
    let f32_bytes = module_for_memory(&[], &[0x7d], &[0], &f32_code);
    let f32_lowered = lower(&f32_bytes);
    assert!(matches!(
        emulate_full(&f32_lowered, &mut memory, &[]),
        Err(super::emulate::EmuError::Trap {
            kind: TrapKind::OutOfBoundsMemory,
            ..
        })
    ));
    assert!(matches!(
        interpreter(&f32_bytes, &[]),
        Err(CallError::Trap(Trap::OutOfBoundsMemory))
    ));
}

#[test]
fn fp_encoder_words_match_the_apple_assembler() {
    use super::fp::{
        Fpr, fabs_word, fadd_word, fcmp_word, fcmp_zero_word, fcsel_word, fcvt_d_from_s_word,
        fcvt_s_from_d_word, fcvtzs_word, fcvtzu_word, fdiv_word, fmax_word, fmin_word,
        fmov_from_gpr_word, fmov_reg_word, fmov_to_gpr_word, fmul_word, fneg_word,
        fp_load_store_unsigned_word, frintm_word, frintn_word, frintp_word, frintz_word,
        fsqrt_word, fsub_word, scvtf_word, ucvtf_word,
    };
    let s0 = Fpr::D0;
    let s1 = Fpr::D1;
    let s2 = Fpr::D2;
    assert_eq!(fadd_word(MemSize::W, s0, s1, s2), 0x1e22_2820);
    assert_eq!(fadd_word(MemSize::X, s0, s1, s2), 0x1e62_2820);
    assert_eq!(fsub_word(MemSize::W, s0, s1, s2), 0x1e22_3820);
    assert_eq!(fmul_word(MemSize::X, s0, s1, s2), 0x1e62_0820);
    assert_eq!(fdiv_word(MemSize::W, s0, s1, s2), 0x1e22_1820);
    assert_eq!(fmax_word(MemSize::X, s0, s1, s2), 0x1e62_4820);
    assert_eq!(fmin_word(MemSize::W, s0, s1, s2), 0x1e22_5820);
    assert_eq!(fabs_word(MemSize::W, s0, s1), 0x1e20_c020);
    assert_eq!(fneg_word(MemSize::X, s0, s1), 0x1e61_4020);
    assert_eq!(fsqrt_word(MemSize::W, s0, s1), 0x1e21_c020);
    assert_eq!(frintn_word(MemSize::X, s0, s1), 0x1e64_4020);
    assert_eq!(frintp_word(MemSize::W, s0, s1), 0x1e24_c020);
    assert_eq!(frintm_word(MemSize::X, s0, s1), 0x1e65_4020);
    assert_eq!(frintz_word(MemSize::W, s0, s1), 0x1e25_c020);
    assert_eq!(fcmp_word(MemSize::W, s0, s1), 0x1e21_2000);
    assert_eq!(fcmp_word(MemSize::X, s0, s1), 0x1e61_2000);
    assert_eq!(fcmp_zero_word(MemSize::W, s0), 0x1e20_2008);
    assert_eq!(fcmp_zero_word(MemSize::X, s0), 0x1e60_2008);
    assert_eq!(fcvt_s_from_d_word(s0, s1), 0x1e62_4020);
    assert_eq!(fcvt_d_from_s_word(s0, s1), 0x1e22_c020);
    assert_eq!(scvtf_word(false, false, s0, Gpr::X1), 0x1e22_0020);
    assert_eq!(scvtf_word(true, true, s0, Gpr::X1), 0x9e62_0020);
    assert_eq!(ucvtf_word(false, false, s0, Gpr::X1), 0x1e23_0020);
    assert_eq!(ucvtf_word(true, true, s0, Gpr::X1), 0x9e63_0020);
    assert_eq!(fcvtzs_word(false, false, Gpr::X0, s1), 0x1e38_0020);
    assert_eq!(fcvtzs_word(true, true, Gpr::X0, s1), 0x9e78_0020);
    assert_eq!(fcvtzu_word(false, false, Gpr::X0, s1), 0x1e39_0020);
    assert_eq!(fcvtzu_word(true, true, Gpr::X0, s1), 0x9e79_0020);
    // Mixed-width forms used by f32/f64 conversions.
    assert_eq!(scvtf_word(true, false, s0, Gpr::X1), 0x1e62_0020);
    assert_eq!(ucvtf_word(true, false, s0, Gpr::X1), 0x1e63_0020);
    assert_eq!(scvtf_word(false, true, s0, Gpr::X1), 0x9e22_0020);
    assert_eq!(ucvtf_word(false, true, s0, Gpr::X1), 0x9e23_0020);
    assert_eq!(fcvtzs_word(true, false, Gpr::X0, s1), 0x9e38_0020);
    assert_eq!(fcvtzu_word(true, false, Gpr::X0, s1), 0x9e39_0020);
    assert_eq!(fcvtzs_word(false, true, Gpr::X0, s1), 0x1e78_0020);
    assert_eq!(fcvtzu_word(false, true, Gpr::X0, s1), 0x1e79_0020);
    assert_eq!(fmov_reg_word(MemSize::W, s0, s1), 0x1e20_4020);
    assert_eq!(fmov_reg_word(MemSize::X, s0, s1), 0x1e60_4020);
    assert_eq!(fmov_from_gpr_word(MemSize::W, s0, Gpr::X1), 0x1e27_0020);
    assert_eq!(fmov_from_gpr_word(MemSize::X, s0, Gpr::X1), 0x9e67_0020);
    assert_eq!(fmov_to_gpr_word(MemSize::W, Gpr::X0, s1), 0x1e26_0020);
    assert_eq!(fmov_to_gpr_word(MemSize::X, Gpr::X0, s1), 0x9e66_0020);
    assert_eq!(
        fcsel_word(MemSize::W, s0, s1, s2, Condition::Eq.bits()),
        0x1e22_0c20
    );
    assert_eq!(
        fcsel_word(MemSize::X, s0, s1, s2, Condition::Eq.bits()),
        0x1e62_0c20
    );
    assert_eq!(
        fcsel_word(MemSize::W, s0, s1, s2, Condition::Ne.bits()),
        0x1e22_1c20
    );
    assert_eq!(
        fcsel_word(MemSize::X, s0, s1, s2, Condition::Ne.bits()),
        0x1e62_1c20
    );
    assert_eq!(
        fp_load_store_unsigned_word(MemSize::W, MemOp::Store, s0, Gpr::X1, 4).unwrap(),
        0xbd00_0420
    );
    assert_eq!(
        fp_load_store_unsigned_word(MemSize::W, MemOp::Load, s0, Gpr::X1, 4).unwrap(),
        0xbd40_0420
    );
    assert_eq!(
        fp_load_store_unsigned_word(MemSize::X, MemOp::Store, s0, Gpr::X1, 8).unwrap(),
        0xfd00_0420
    );
    assert_eq!(
        fp_load_store_unsigned_word(MemSize::X, MemOp::Load, s0, Gpr::X1, 8).unwrap(),
        0xfd40_0420
    );
}

fn module_for_call_indirect_mixed(result: u8, callee: &[u8]) -> Vec<u8> {
    const F32: u8 = 0x7d;
    const F64: u8 = 0x7c;
    let mut out = HEADER.to_vec();
    out.extend(section(
        1,
        &vector(&[func_type(&[I32, F32, F64], &[result])]),
    ));
    out.extend(section(3, &vector(&[vec![0], vec![0]])));
    out.extend(section(4, &vector(&[vec![0x70, 0, 1]])));
    out.extend(section(5, &[1, 0, 1]));
    out.extend(section(7, &vector(&[vec![1, b'f', 0, 0]])));
    out.extend(section(9, &vector(&[vec![0, 0x41, 0, 0x0b, 1, 1]])));
    let caller = [0x20, 0, 0x20, 1, 0x20, 2, 0x41, 0, 0x11, 0, 0, 0x0b];
    out.extend(section(
        10,
        &vector(&[body(&[0], &caller), body(&[0], callee)]),
    ));
    out
}

#[test]
fn call_indirect_transfers_mixed_integer_and_float_arguments() {
    let callee = [
        0x20, 0, 0xb7, // f64.convert_i32_s
        0x20, 1, 0xbb, // f64.promote_f32
        0xa0, // f64.add
        0x20, 2, 0xa0, // f64.add
        0x0b,
    ];
    let bytes = module_for_call_indirect_mixed(0x7c, &callee);
    let module = wasm_module::parse(&bytes).unwrap();
    crate::wasm_validate::validate_bodies(&module, &bytes).unwrap();
    let plan = super::lower::lower_module(&module, &bytes).unwrap();
    let table = super::emulate::IndirectTable {
        entries: vec![Some(super::emulate::TableFunction::Defined(1))],
        imports: Vec::new(),
        ..Default::default()
    };
    let args = [3, i64::from(1.5f32.to_bits()), 2.25f64.to_bits() as i64];
    let mut memory = vec![0u8; 65536];
    let emulation = super::emulate::run_module_memory_table(
        &plan,
        "f",
        &table,
        &mut memory,
        65536,
        &args,
        super::emulate::DEFAULT_STEP_LIMIT,
    )
    .unwrap();
    assert_eq!(emulation.dispatch.calls, 1);
    assert_eq!(f64::from_bits(emulation.fp_value), 6.75);
    assert_eq!(
        interpreter(&bytes, &[Value::I32(3), Value::F32(1.5), Value::F64(2.25)]).unwrap(),
        [Value::F64(6.75)]
    );
}

#[test]
fn call_indirect_mixed_fp_recovery_records_original_arguments() {
    let callee = [0x20, 0, 0x41, 0, 0x6d, 0x0b];
    let bytes = module_for_call_indirect_mixed(0x7f, &callee);
    let module = wasm_module::parse(&bytes).unwrap();
    crate::wasm_validate::validate_bodies(&module, &bytes).unwrap();
    let plan = super::lower::lower_module(&module, &bytes).unwrap();
    let table = super::emulate::IndirectTable {
        entries: vec![Some(super::emulate::TableFunction::Defined(1))],
        imports: Vec::new(),
        ..Default::default()
    };
    let args = [7, i64::from(1.5f32.to_bits()), 2.25f64.to_bits() as i64];
    let mut memory = vec![0u8; 65536];
    let error = super::emulate::run_module_memory_table(
        &plan,
        "f",
        &table,
        &mut memory,
        65536,
        &args,
        super::emulate::DEFAULT_STEP_LIMIT,
    )
    .unwrap_err();
    match error {
        super::emulate::EmuError::Trap { recovered, .. } => {
            assert_eq!(recovered.frames.len(), 2);
            assert_eq!(
                recovered.frames[0].operands,
                [
                    (ValType::I32, 7),
                    (ValType::F32, i64::from(1.5f32.to_bits())),
                    (ValType::F64, 2.25f64.to_bits() as i64),
                    (ValType::I32, 0),
                ]
            );
        }
        other => panic!("expected a trap, got {other:?}"),
    }
    assert!(matches!(
        interpreter(&bytes, &[Value::I32(7), Value::F32(1.5), Value::F64(2.25)]),
        Err(CallError::Trap(Trap::DivisionByZero))
    ));
}

#[test]
fn seven_float_parameters_fill_d0_through_d6() {
    let code = [
        0x20, 0, 0x20, 1, 0xa0, 0x20, 2, 0xa0, 0x20, 3, 0xa0, 0x20, 4, 0xa0, 0x20, 5, 0xa0, 0x20,
        6, 0xa0, 0x0b,
    ];
    let bytes = module_for(&[0x7c; 7], &[0x7c], &[0], &code);
    let lowered = lower(&bytes);
    let args: Vec<i64> = (1..=7)
        .map(|value| (value as f64).to_bits() as i64)
        .collect();
    let mut memory = vec![0u8; 65536];
    let emulation = emulate_full(&lowered, &mut memory, &args).unwrap();
    assert_eq!(f64::from_bits(emulation.fp_value), 28.0);
    let values: Vec<Value> = (1..=7).map(|value| Value::F64(value as f64)).collect();
    assert_eq!(interpreter(&bytes, &values).unwrap(), [Value::F64(28.0)]);
}

#[test]
fn f32_call_result_returns_through_d0() {
    let callee = [
        0x20, 1, // local.get f32
        0x20, 0, 0xb2, // local.get i32; f32.convert_i32_s
        0x92, // f32.add
        0x0b,
    ];
    let caller = [0x20, 0, 0x20, 1, 0x10, 1, 0x0b];
    let bytes = module_for_two(&[0x7f, 0x7d], &[0x7d], &[0], &caller, &[0], &callee);
    let module = wasm_module::parse(&bytes).unwrap();
    crate::wasm_validate::validate_bodies(&module, &bytes).unwrap();
    let plan = super::lower::lower_module(&module, &bytes).unwrap();
    let mut memory = vec![0u8; 65536];
    let args = [7, i64::from(1.5f32.to_bits())];
    let emulation = super::emulate::run_module(
        &plan,
        "f",
        &mut memory,
        &args,
        super::emulate::DEFAULT_STEP_LIMIT,
    )
    .unwrap();
    assert_eq!(emulation.dispatch.calls, 1);
    assert_eq!(f32::from_bits(emulation.fp_value as u32), 8.5);
    assert_eq!(
        interpreter(&bytes, &[Value::I32(7), Value::F32(1.5)]).unwrap(),
        [Value::F32(8.5)]
    );
}

#[test]
fn multi_value_function_returns_ordered_results_with_nan_and_negative_zero() {
    let f64_nan = f64::from_bits(0x7ff8_0000_0000_1234);
    let f32_negative_zero = -0.0f32;
    let mut code = vec![0x41, 7, 0x44];
    code.extend(f64_nan.to_bits().to_le_bytes());
    code.push(0x43);
    code.extend(f32_negative_zero.to_bits().to_le_bytes());
    code.push(0x0b);
    let bytes = module_for(&[], &[0x7f, 0x7c, 0x7d], &[0], &code);
    let lowered = lower(&bytes);
    assert_eq!(lowered.results, [ValType::I32, ValType::F64, ValType::F32]);
    let mut memory = vec![0u8; 65536];
    let emulation = emulate_full(&lowered, &mut memory, &[]).unwrap();
    assert_eq!(emulation.results.len(), 3);
    assert_eq!(emulation.results[0], (ValType::I32, 7));
    assert_eq!(emulation.results[1].0, ValType::F64);
    assert_eq!(emulation.results[1].1 as u64, f64_nan.to_bits());
    assert_eq!(emulation.results[2].0, ValType::F32);
    assert_eq!(emulation.results[2].1 as u32, (-0.0f32).to_bits());

    let interpreted = interpreter(&bytes, &[]).unwrap();
    assert_eq!(interpreted.len(), 3);
    assert_eq!(interpreted[0], Value::I32(7));
    match interpreted[1] {
        Value::F64(value) => assert_eq!(value.to_bits(), f64_nan.to_bits()),
        _ => panic!("expected f64"),
    }
    match interpreted[2] {
        Value::F32(value) => assert_eq!(value.to_bits(), f32_negative_zero.to_bits()),
        _ => panic!("expected f32"),
    }
}

#[test]
fn multi_value_block_signature_moves_parameters_and_results() {
    let types = [
        func_type(&[], &[0x7c, 0x7f]),
        func_type(&[0x7c, 0x7f], &[0x7c, 0x7f]),
    ];
    let code = [
        0x44, 0, 0, 0, 0, 0, 0, 0xf8, 0x3f, 0x41, 5, // f64 1.5; i32 5
        0x02, 1, // block (f64, i32) -> (f64, i32)
        0x21, 0, // local.set 0: consume i32 parameter
        0x41, 9, // i32 9
        0x0b, 0x0b,
    ];
    let mut out = HEADER.to_vec();
    out.extend(section(1, &vector(&types)));
    out.extend(section(3, &vector(&[leb(0)])));
    out.extend(section(7, &vector(&[vec![1, b'f', 0, 0]])));
    out.extend(section(10, &vector(&[body(&[1, 1, 0x7f], &code)])));
    let bytes = out;
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    let emulation = emulate_full(&lowered, &mut memory, &[]).unwrap();
    assert_eq!(
        emulation.results,
        [(ValType::F64, 1.5f64.to_bits() as i64), (ValType::I32, 9)]
    );
    assert_eq!(
        interpreter(&bytes, &[]).unwrap(),
        [Value::F64(1.5), Value::I32(9)]
    );
}

#[test]
fn multi_value_loop_parameters_carry_each_iteration() {
    let types = [func_type(&[0x7f], &[0x7f]), func_type(&[0x7f], &[0x7f])];
    let code = [
        0x20, 0, // local.get n
        0x03, 1,    // loop (i32) -> i32
        0x1a, // drop the incoming loop parameter
        0x20, 0, 0x41, 1, 0x6b, // n - 1
        0x22, 0, // local.tee 0
        0x20, 0, // condition
        0x0d, 0, // br_if 0
        0x0b, 0x0b,
    ];
    let mut out = HEADER.to_vec();
    out.extend(section(1, &vector(&types)));
    out.extend(section(3, &vector(&[leb(0)])));
    out.extend(section(7, &vector(&[vec![1, b'f', 0, 0]])));
    out.extend(section(10, &vector(&[body(&[1, 1, 0x7f], &code)])));
    let bytes = out;
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    let emulation = emulate_full(&lowered, &mut memory, &[5]).unwrap();
    assert_eq!(emulation.results, [(ValType::I32, 0)]);
    assert_eq!(
        interpreter(&bytes, &[Value::I32(5)]).unwrap(),
        [Value::I32(0)]
    );
}

#[test]
fn multi_value_br_table_carries_all_results() {
    let types = [
        func_type(&[0x7f], &[0x7f, 0x7f]),
        func_type(&[], &[0x7f, 0x7f]),
    ];
    let code = [
        0x02, 1, // block () -> (i32, i32)
        0x41, 10, 0x41, 20, // carried results
        0x20, 0, // br_table selector
        0x0e, 1, 0, 0, // br_table 1 target depth 0, default depth 0
        0x0b, 0x0b,
    ];
    let mut out = HEADER.to_vec();
    out.extend(section(1, &vector(&types)));
    out.extend(section(3, &vector(&[leb(0)])));
    out.extend(section(7, &vector(&[vec![1, b'f', 0, 0]])));
    out.extend(section(10, &vector(&[body(&[0], &code)])));
    let bytes = out;
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    for selector in [-1i32, 0, 1, 7] {
        let emulation = emulate_full(&lowered, &mut memory, &[i64::from(selector)]).unwrap();
        assert_eq!(emulation.results, [(ValType::I32, 10), (ValType::I32, 20)]);
        assert_eq!(
            interpreter(&bytes, &[Value::I32(selector)]).unwrap(),
            [Value::I32(10), Value::I32(20)]
        );
    }
}

#[test]
fn multi_value_direct_call_transfers_all_results() {
    let callee = [
        0x41, 7, // i32 7
        0x44, 0, 0, 0, 0, 0, 0, 4, 0x40, // f64 2.5
        0x0b,
    ];
    let caller = [0x10, 1, 0x0b];
    let bytes = module_for_two(&[], &[0x7f, 0x7c], &[0], &caller, &[0], &callee);
    let module = wasm_module::parse(&bytes).unwrap();
    crate::wasm_validate::validate_bodies(&module, &bytes).unwrap();
    let plan = super::lower::lower_module(&module, &bytes).unwrap();
    let mut memory = vec![0u8; 65536];
    let emulation = super::emulate::run_module(
        &plan,
        "f",
        &mut memory,
        &[],
        super::emulate::DEFAULT_STEP_LIMIT,
    )
    .unwrap();
    assert_eq!(emulation.dispatch.calls, 1);
    assert_eq!(
        emulation.results,
        [(ValType::I32, 7), (ValType::F64, 2.5f64.to_bits() as i64)]
    );
    assert_eq!(
        interpreter(&bytes, &[]).unwrap(),
        [Value::I32(7), Value::F64(2.5)]
    );
}

#[test]
fn multi_value_if_restores_parameters_for_both_arms() {
    let types = [
        func_type(&[0x7f], &[0x7f, 0x7f]),
        func_type(&[0x7f], &[0x7f, 0x7f]),
    ];
    let code = [
        0x41, 7, // if parameter
        0x20, 0, // condition
        0x04, 1, // if (i32) -> (i32, i32)
        0x41, 10,   // then result
        0x05, // else
        0x41, 20, // else result
        0x0b, 0x0b,
    ];
    let mut out = HEADER.to_vec();
    out.extend(section(1, &vector(&types)));
    out.extend(section(3, &vector(&[leb(0)])));
    out.extend(section(7, &vector(&[vec![1, b'f', 0, 0]])));
    out.extend(section(10, &vector(&[body(&[0], &code)])));
    let bytes = out;
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    for (condition, expected) in [(1i32, [7, 10]), (0, [7, 20])] {
        let emulation = emulate_full(&lowered, &mut memory, &[i64::from(condition)]).unwrap();
        assert_eq!(
            emulation.results,
            [
                (ValType::I32, i64::from(expected[0])),
                (ValType::I32, i64::from(expected[1]))
            ]
        );
        assert_eq!(
            interpreter(&bytes, &[Value::I32(condition)]).unwrap(),
            [Value::I32(expected[0]), Value::I32(expected[1])]
        );
    }
}

fn module_for_multi_value_call_indirect() -> Vec<u8> {
    let mut out = HEADER.to_vec();
    out.extend(section(1, &vector(&[func_type(&[], &[0x7f, 0x7c])])));
    out.extend(section(3, &vector(&[vec![0], vec![0]])));
    out.extend(section(4, &vector(&[vec![0x70, 0, 1]])));
    out.extend(section(5, &[1, 0, 1]));
    out.extend(section(7, &vector(&[vec![1, b'f', 0, 0]])));
    out.extend(section(9, &vector(&[vec![0, 0x41, 0, 0x0b, 1, 1]])));
    let caller = [0x41, 0, 0x11, 0, 0, 0x0b];
    let callee = [0x41, 7, 0x44, 0, 0, 0, 0, 0, 0, 4, 0x40, 0x0b];
    out.extend(section(
        10,
        &vector(&[body(&[0], &caller), body(&[0], &callee)]),
    ));
    out
}

#[test]
fn multi_value_call_indirect_transfers_all_results() {
    let bytes = module_for_multi_value_call_indirect();
    let module = wasm_module::parse(&bytes).unwrap();
    crate::wasm_validate::validate_bodies(&module, &bytes).unwrap();
    let plan = super::lower::lower_module(&module, &bytes).unwrap();
    let table = super::emulate::IndirectTable {
        entries: vec![Some(super::emulate::TableFunction::Defined(1))],
        imports: Vec::new(),
        ..Default::default()
    };
    let mut memory = vec![0u8; 65536];
    let emulation = super::emulate::run_module_memory_table(
        &plan,
        "f",
        &table,
        &mut memory,
        65536,
        &[],
        super::emulate::DEFAULT_STEP_LIMIT,
    )
    .unwrap();
    assert_eq!(emulation.dispatch.calls, 1);
    assert_eq!(
        emulation.results,
        [(ValType::I32, 7), (ValType::F64, 2.5f64.to_bits() as i64)]
    );
    assert_eq!(
        interpreter(&bytes, &[]).unwrap(),
        [Value::I32(7), Value::F64(2.5)]
    );
}

#[test]
fn trap_after_multi_value_call_recovers_every_result_bit_pattern() {
    let f64_nan = f64::from_bits(0x7ff8_0000_0000_4321);
    let f32_negative_zero = -0.0f32;
    let mut callee = vec![0x41, 7, 0x44];
    callee.extend(f64_nan.to_bits().to_le_bytes());
    callee.push(0x43);
    callee.extend(f32_negative_zero.to_bits().to_le_bytes());
    callee.push(0x0b);
    let caller = [0x10, 1, 0x00, 0x0b];
    let bytes = module_for_two(&[], &[0x7f, 0x7c, 0x7d], &[0], &caller, &[0], &callee);
    let module = wasm_module::parse(&bytes).unwrap();
    crate::wasm_validate::validate_bodies(&module, &bytes).unwrap();
    let plan = super::lower::lower_module(&module, &bytes).unwrap();
    let mut memory = vec![0u8; 65536];
    let error = super::emulate::run_module(
        &plan,
        "f",
        &mut memory,
        &[],
        super::emulate::DEFAULT_STEP_LIMIT,
    )
    .unwrap_err();
    match error {
        super::emulate::EmuError::Trap {
            kind, recovered, ..
        } => {
            assert_eq!(kind, TrapKind::Unreachable);
            assert_eq!(
                recovered.operands,
                [
                    (ValType::I32, 7),
                    (ValType::F64, f64_nan.to_bits() as i64),
                    (ValType::F32, i64::from(f32_negative_zero.to_bits())),
                ]
            );
        }
        other => panic!("expected a trap, got {other:?}"),
    }
}

#[test]
fn osr_step_limit_preserves_multi_value_operands_and_bits() {
    let f64_nan = f64::from_bits(0x7ff8_0000_0000_9876);
    let mut code = vec![0x41, 7, 0x44];
    code.extend(f64_nan.to_bits().to_le_bytes());
    code.extend([0x03, 0x40, 0x0c, 0, 0x0b, 0x0b]);
    let bytes = module_for(&[], &[0x7f, 0x7c], &[0], &code);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    let error = super::emulate::run(&lowered, &mut memory, &[], 80).unwrap_err();
    match error {
        super::emulate::EmuError::OsrExit(exit) => {
            assert_eq!(exit.reason, super::emulate::OsrExitReason::StepLimit);
            assert_eq!(
                exit.recovered.operands,
                [(ValType::I32, 7), (ValType::F64, f64_nan.to_bits() as i64)]
            );
        }
        other => panic!("expected an OSR step exit, got {other:?}"),
    }
}

#[test]
fn integer_width_conversions_match_the_interpreter_and_reference() {
    let cases: [(u8, u8, u8, Vec<i64>); 8] = [
        (0x7e, 0x7f, 0xa7, vec![0x1_0000_0007, -1, i64::MIN]),
        (
            0x7f,
            0x7e,
            0xac,
            vec![i64::from(-1), i64::from(i32::MIN), 7],
        ),
        (
            0x7f,
            0x7e,
            0xad,
            vec![i64::from(-1), i64::from(i32::MIN), 7],
        ),
        (
            0x7e,
            0x7e,
            0xc4,
            vec![0xffff_ffff_0000_0001u64 as i64, -1, 0x8000_0000],
        ),
        (0x7f, 0x7f, 0xc0, vec![0x80, 0x7f, -128]),
        (0x7f, 0x7f, 0xc1, vec![0x8000, 0x7fff, -32768]),
        (
            0x7e,
            0x7e,
            0xc2,
            vec![0x80, 0x7f, 0xffff_ffff_ffff_ff80u64 as i64],
        ),
        (
            0x7e,
            0x7e,
            0xc3,
            vec![0x8000, 0x7fff, 0xffff_ffff_ffff_8000u64 as i64],
        ),
    ];
    let mut memory = vec![0u8; 65536];
    for (param, result, op, values) in cases {
        let bytes = module_for(&[param], &[result], &[0], &[0x20, 0, op, 0x0b]);
        let lowered = lower(&bytes);
        for value in values {
            let emulation = emulate_full(&lowered, &mut memory, &[value]).unwrap();
            let interpreted = interpreter(&bytes, &[value_value(param, value)]).unwrap();
            assert_eq!(
                emulation.results,
                [(type_of(result), value_to_i64(interpreted[0]))],
                "opcode {op:#04x} value {value}"
            );
            assert_eq!(
                evaluate(&lowered.instructions, &[value]).unwrap(),
                [value_to_i64(interpreted[0])]
            );
        }
    }
}

fn type_of(byte: u8) -> ValType {
    match byte {
        0x7f => ValType::I32,
        0x7e => ValType::I64,
        0x7d => ValType::F32,
        _ => ValType::F64,
    }
}

fn value_to_i64(value: Value) -> i64 {
    match value {
        Value::I32(value) => i64::from(value),
        Value::I64(value) => value,
        Value::F32(value) => i64::from(value.to_bits()),
        Value::F64(value) => value.to_bits() as i64,
        _ => panic!("numeric value expected"),
    }
}

fn value_value(byte: u8, value: i64) -> Value {
    match byte {
        0x7f => Value::I32(value as i32),
        0x7e => Value::I64(value),
        0x7d => Value::F32(f32::from_bits(value as u32)),
        _ => Value::F64(f64::from_bits(value as u64)),
    }
}

#[test]
fn floating_copysign_preserves_payload_and_sign_bits() {
    let f32_cases = [
        (1.0f32.to_bits(), (-2.0f32).to_bits()),
        ((-1.0f32).to_bits(), 2.0f32.to_bits()),
        (0x7fc0_1234u32, (-0.0f32).to_bits()),
        ((-0.0f32).to_bits(), 3.0f32.to_bits()),
    ];
    let f64_cases = [
        (1.0f64.to_bits(), (-2.0f64).to_bits()),
        ((-1.0f64).to_bits(), 2.0f64.to_bits()),
        (0x7ff8_0000_0000_1234u64, (-0.0f64).to_bits()),
        ((-0.0f64).to_bits(), 3.0f64.to_bits()),
    ];
    let mut memory = vec![0u8; 65536];

    let bytes = module_for(
        &[0x7d, 0x7d],
        &[0x7d],
        &[0],
        &[0x20, 0, 0x20, 1, 0x98, 0x0b],
    );
    let lowered = lower(&bytes);
    for (lhs, rhs) in f32_cases {
        let expected = (lhs & 0x7fff_ffff) | (rhs & 0x8000_0000);
        let args = [i64::from(lhs), i64::from(rhs)];
        let emulation = emulate_full(&lowered, &mut memory, &args).unwrap();
        assert_eq!(emulation.results[0].1 as u32, expected);
        assert_eq!(
            evaluate(&lowered.instructions, &args).unwrap(),
            [i64::from(expected)]
        );
        let interpreted = interpreter(
            &bytes,
            &[
                Value::F32(f32::from_bits(lhs)),
                Value::F32(f32::from_bits(rhs)),
            ],
        )
        .unwrap();
        assert_eq!(value_to_i64(interpreted[0]), i64::from(expected));
    }

    let bytes = module_for(
        &[0x7c, 0x7c],
        &[0x7c],
        &[0],
        &[0x20, 0, 0x20, 1, 0xa6, 0x0b],
    );
    let lowered = lower(&bytes);
    for (lhs, rhs) in f64_cases {
        let expected = (lhs & 0x7fff_ffff_ffff_ffff) | (rhs & 0x8000_0000_0000_0000);
        let args = [lhs as i64, rhs as i64];
        let emulation = emulate_full(&lowered, &mut memory, &args).unwrap();
        assert_eq!(emulation.results[0].1 as u64, expected);
        assert_eq!(
            evaluate(&lowered.instructions, &args).unwrap(),
            [expected as i64]
        );
        let interpreted = interpreter(
            &bytes,
            &[
                Value::F64(f64::from_bits(lhs)),
                Value::F64(f64::from_bits(rhs)),
            ],
        )
        .unwrap();
        assert_eq!(value_to_i64(interpreted[0]), expected as i64);
    }
}

#[test]
fn integer_conversion_words_match_the_apple_assembler() {
    let mut enc = AArch64Encoder::new();
    enc.mov_reg(DataSize::W, Gpr::X0, Gpr::X1);
    assert_eq!(word(&enc, 0), 0x2a01_03e0); // mov w0, w1
    let mut enc = AArch64Encoder::new();
    enc.sxtw(Gpr::X0, Gpr::X1).unwrap();
    assert_eq!(word(&enc, 0), 0x9340_7c20); // sxtw x0, w1
    let mut enc = AArch64Encoder::new();
    enc.logical_shifted(
        DataSize::W,
        LogicalOp::And,
        Gpr::X0,
        Gpr::X1,
        Gpr::X2,
        Shift::Lsl,
        0,
        false,
    )
    .unwrap();
    assert_eq!(word(&enc, 0), 0x0a02_0020); // and w0, w1, w2
    let mut enc = AArch64Encoder::new();
    enc.logical_shifted(
        DataSize::W,
        LogicalOp::Orr,
        Gpr::X0,
        Gpr::X1,
        Gpr::X2,
        Shift::Lsl,
        0,
        false,
    )
    .unwrap();
    assert_eq!(word(&enc, 0), 0x2a02_0020); // orr w0, w1, w2
    let mut enc = AArch64Encoder::new();
    enc.logical_shifted(
        DataSize::X,
        LogicalOp::And,
        Gpr::X0,
        Gpr::X1,
        Gpr::X2,
        Shift::Lsl,
        0,
        false,
    )
    .unwrap();
    assert_eq!(word(&enc, 0), 0x8a02_0020); // and x0, x1, x2
    let mut enc = AArch64Encoder::new();
    enc.logical_shifted(
        DataSize::X,
        LogicalOp::Orr,
        Gpr::X0,
        Gpr::X1,
        Gpr::X2,
        Shift::Lsl,
        0,
        false,
    )
    .unwrap();
    assert_eq!(word(&enc, 0), 0xaa02_0020); // orr x0, x1, x2
    let cases = [
        (DataSize::W, 7, 0x1300_1c20u32),
        (DataSize::W, 15, 0x1300_3c20),
        (DataSize::X, 7, 0x9340_1c20),
        (DataSize::X, 15, 0x9340_3c20),
    ];
    for (size, imms, expected) in cases {
        let mut enc = AArch64Encoder::new();
        enc.emit_instruction_word(
            super::encoder::bitfield_word(size, 0, Gpr::X0, Gpr::X1, 0, imms).unwrap(),
        );
        assert_eq!(word(&enc, 0), expected);
    }
}

#[test]
fn too_many_function_results_fail_explicitly() {
    let bytes = module_for(&[], &[0x7f; 9], &[0], &[0x0b]);
    let module = wasm_module::parse(&bytes).unwrap();
    assert!(matches!(
        lower_function(&module, &bytes, 0),
        Err(LowerError::Unsupported("too many block values"))
    ));
}

#[test]
fn too_many_br_table_targets_fail_explicitly() {
    let mut code = vec![0x02, 1, 0x41, 1, 0x41, 0, 0x0e, 9];
    code.extend([0; 9]);
    code.extend([0, 0x0b, 0x0b]);
    let types = [func_type(&[], &[0x7f]), func_type(&[], &[0x7f])];
    let mut out = HEADER.to_vec();
    out.extend(section(1, &vector(&types)));
    out.extend(section(3, &vector(&[leb(0)])));
    out.extend(section(7, &vector(&[vec![1, b'f', 0, 0]])));
    out.extend(section(10, &vector(&[body(&[0], &code)])));
    let bytes = out;
    let module = wasm_module::parse(&bytes).unwrap();
    crate::wasm_validate::validate_bodies(&module, &bytes).unwrap();
    assert!(matches!(
        lower_function(&module, &bytes, 0),
        Err(LowerError::Unsupported("too many br_table targets"))
    ));
}

#[test]
fn imported_multi_value_call_indirect_transfers_all_results() {
    let bytes = module_for_multi_value_call_indirect();
    let module = wasm_module::parse(&bytes).unwrap();
    crate::wasm_validate::validate_bodies(&module, &bytes).unwrap();
    let plan = super::lower::lower_module(&module, &bytes).unwrap();
    let table = super::emulate::IndirectTable {
        entries: vec![Some(super::emulate::TableFunction::Imported(0))],
        imports: vec![super::emulate::ImportedFunction {
            params: Vec::new(),
            result: Some(ValType::I32),
            results: vec![ValType::I32, ValType::F64],
            value: 0,
            values: vec![7, 2.5f64.to_bits() as i64],
        }],
        ..Default::default()
    };
    let mut memory = vec![0u8; 65536];
    let emulation = super::emulate::run_module_memory_table(
        &plan,
        "f",
        &table,
        &mut memory,
        65536,
        &[],
        super::emulate::DEFAULT_STEP_LIMIT,
    )
    .unwrap();
    assert_eq!(emulation.dispatch.calls, 1);
    assert_eq!(
        emulation.results,
        [(ValType::I32, 7), (ValType::F64, 2.5f64.to_bits() as i64)]
    );
}

#[test]
fn unreachable_br_table_and_floats_are_skipped() {
    let bytes = module_for(&[], &[0x7f], &[0], &[0x00, 0x0e, 0, 0, 0x92, 0x41, 7, 0x0b]);
    let lowered = lower(&bytes);
    let mut memory = vec![0u8; 65536];
    assert!(matches!(
        super::emulate::run(
            &lowered,
            &mut memory,
            &[],
            super::emulate::DEFAULT_STEP_LIMIT
        ),
        Err(super::emulate::EmuError::Trap {
            kind: TrapKind::Unreachable,
            ..
        })
    ));
}

#[test]
fn multi_value_call_indirect_mixes_integer_and_float_arguments() {
    let mut out = HEADER.to_vec();
    out.extend(section(
        1,
        &vector(&[func_type(&[0x7f, 0x7d, 0x7c], &[0x7f, 0x7c])]),
    ));
    out.extend(section(3, &vector(&[vec![0], vec![0]])));
    out.extend(section(4, &vector(&[vec![0x70, 0, 1]])));
    out.extend(section(5, &[1, 0, 1]));
    out.extend(section(7, &vector(&[vec![1, b'f', 0, 0]])));
    out.extend(section(9, &vector(&[vec![0, 0x41, 0, 0x0b, 1, 1]])));
    let caller = [0x20, 0, 0x20, 1, 0x20, 2, 0x41, 0, 0x11, 0, 0, 0x0b];
    let callee = [
        0x20, 0, 0x41, 1, 0x6a, // i32 + 1
        0x20, 1, 0xbb, // f64.promote_f32
        0x20, 2, 0xa0, // + f64
        0x0b,
    ];
    out.extend(section(
        10,
        &vector(&[body(&[0], &caller), body(&[0], &callee)]),
    ));
    let bytes = out;
    let module = wasm_module::parse(&bytes).unwrap();
    crate::wasm_validate::validate_bodies(&module, &bytes).unwrap();
    let plan = super::lower::lower_module(&module, &bytes).unwrap();
    let table = super::emulate::IndirectTable {
        entries: vec![Some(super::emulate::TableFunction::Defined(1))],
        imports: Vec::new(),
        ..Default::default()
    };
    let args = [3, i64::from(1.5f32.to_bits()), 2.25f64.to_bits() as i64];
    let mut memory = vec![0u8; 65536];
    let emulation = super::emulate::run_module_memory_table(
        &plan,
        "f",
        &table,
        &mut memory,
        65536,
        &args,
        super::emulate::DEFAULT_STEP_LIMIT,
    )
    .unwrap();
    assert_eq!(
        emulation.results,
        [(ValType::I32, 4), (ValType::F64, 3.75f64.to_bits() as i64)]
    );
    assert_eq!(
        interpreter(&bytes, &[Value::I32(3), Value::F32(1.5), Value::F64(2.25)]).unwrap(),
        [Value::I32(4), Value::F64(3.75)]
    );
}

#[test]
fn mixed_multi_value_direct_call_recovers_all_caller_arguments() {
    let callee = [0x20, 0, 0x41, 0, 0x6d, 0x0b];
    let caller = [0x20, 0, 0x20, 1, 0x20, 2, 0x10, 1, 0x0b];
    let bytes = module_for_two(&[0x7f, 0x7d, 0x7c], &[0x7f], &[0], &caller, &[0], &callee);
    let module = wasm_module::parse(&bytes).unwrap();
    crate::wasm_validate::validate_bodies(&module, &bytes).unwrap();
    let plan = super::lower::lower_module(&module, &bytes).unwrap();
    let args = [7, i64::from(1.5f32.to_bits()), 2.25f64.to_bits() as i64];
    let mut memory = vec![0u8; 65536];
    let error = super::emulate::run_module(
        &plan,
        "f",
        &mut memory,
        &args,
        super::emulate::DEFAULT_STEP_LIMIT,
    )
    .unwrap_err();
    match error {
        super::emulate::EmuError::Trap { recovered, .. } => {
            assert_eq!(recovered.frames.len(), 2);
            assert_eq!(
                recovered.frames[0].operands,
                [
                    (ValType::I32, 7),
                    (ValType::F32, i64::from(1.5f32.to_bits())),
                    (ValType::F64, 2.25f64.to_bits() as i64),
                ]
            );
        }
        other => panic!("expected a trap, got {other:?}"),
    }
}

fn global_entry(ty: u8, mutable: bool, init: &[u8]) -> Vec<u8> {
    let mut out = vec![ty, u8::from(mutable)];
    out.extend_from_slice(init);
    out.push(0x0b);
    out
}

#[test]
fn scalar_globals_initialize_read_write_and_isolate_per_run() {
    let mut globals = vec![
        global_entry(0x7f, false, &[0x41, 7]),
        global_entry(0x7c, true, &{
            let mut init = vec![0x44];
            init.extend(1.5f64.to_bits().to_le_bytes());
            init
        }),
    ];
    let _ = &mut globals;
    let code = [
        0x23, 0, // global.get 0
        0x23, 1, // global.get 1
        0x44, 0, 0, 0, 0, 0, 0, 4, 0x40, // f64 2.5
        0xa0, // f64.add
        0x22, 0, // local.tee 0
        0x24, 1, // global.set 1
        0x20, 0, // local.get 0
        0x0b,
    ];
    let mut out = HEADER.to_vec();
    out.extend(section(1, &vector(&[func_type(&[], &[0x7f, 0x7c])])));
    out.extend(section(3, &vector(&[vec![0]])));
    out.extend(section(6, &vector(&globals)));
    out.extend(section(7, &vector(&[vec![1, b'f', 0, 0]])));
    out.extend(section(10, &vector(&[body(&[1, 1, 0x7c], &code)])));
    let bytes = out;
    let module = wasm_module::parse(&bytes).unwrap();
    crate::wasm_validate::validate_bodies(&module, &bytes).unwrap();
    let plan = super::lower::lower_module(&module, &bytes).unwrap();
    assert_eq!(plan.globals.len(), 2);
    assert_eq!(plan.globals[0].ty, ValType::I32);
    assert!(!plan.globals[0].mutable);
    assert_eq!(plan.globals[1].ty, ValType::F64);
    assert!(plan.globals[1].mutable);

    let mut memory = vec![0u8; 65536];
    for _ in 0..2 {
        let emulation = super::emulate::run_module(
            &plan,
            "f",
            &mut memory,
            &[],
            super::emulate::DEFAULT_STEP_LIMIT,
        )
        .unwrap();
        assert_eq!(
            emulation.results,
            [(ValType::I32, 7), (ValType::F64, 4.0f64.to_bits() as i64)]
        );
        assert_eq!(
            interpreter(&bytes, &[]).unwrap(),
            [Value::I32(7), Value::F64(4.0)]
        );
    }

    let lowered = &plan.functions[0];
    let mut reference_globals = [7, 1.5f64.to_bits() as i64];
    assert_eq!(
        super::reference::evaluate_with_globals(
            &lowered.instructions,
            &[0],
            &mut reference_globals
        )
        .unwrap(),
        [7, 4.0f64.to_bits() as i64]
    );
    assert_eq!(reference_globals[1], 4.0f64.to_bits() as i64);
}

#[test]
fn immutable_global_set_fails_explicitly() {
    let globals = [global_entry(0x7f, false, &[0x41, 1])];
    let code = [0x41, 2, 0x24, 0, 0x0b];
    let mut out = HEADER.to_vec();
    out.extend(section(1, &vector(&[func_type(&[], &[])])));
    out.extend(section(3, &vector(&[vec![0]])));
    out.extend(section(6, &vector(&globals)));
    out.extend(section(7, &vector(&[vec![1, b'f', 0, 0]])));
    out.extend(section(10, &vector(&[body(&[0], &code)])));
    let bytes = out;
    let module = wasm_module::parse(&bytes).unwrap();
    assert!(matches!(
        lower_function(&module, &bytes, 0),
        Err(LowerError::Unsupported("immutable global set"))
    ));
}

#[test]
fn mutable_global_persists_across_a_direct_call() {
    let globals = [global_entry(0x7f, true, &[0x41, 1])];
    let callee = [
        0x23, 0, 0x41, 1, 0x6a, // global.get 0; i32 1; add
        0x24, 0, // global.set 0
        0x23, 0, 0x0b, // global.get 0
    ];
    let caller = [0x23, 0, 0x10, 1, 0x6a, 0x0b];
    let mut out = HEADER.to_vec();
    out.extend(section(1, &vector(&[func_type(&[], &[0x7f])])));
    out.extend(section(3, &vector(&[vec![0], vec![0]])));
    out.extend(section(6, &vector(&globals)));
    out.extend(section(7, &vector(&[vec![1, b'f', 0, 0]])));
    out.extend(section(
        10,
        &vector(&[body(&[0], &caller), body(&[0], &callee)]),
    ));
    let bytes = out;
    let module = wasm_module::parse(&bytes).unwrap();
    crate::wasm_validate::validate_bodies(&module, &bytes).unwrap();
    let plan = super::lower::lower_module(&module, &bytes).unwrap();
    let mut memory = vec![0u8; 65536];
    for _ in 0..2 {
        let emulation = super::emulate::run_module(
            &plan,
            "f",
            &mut memory,
            &[],
            super::emulate::DEFAULT_STEP_LIMIT,
        )
        .unwrap();
        assert_eq!(emulation.results, [(ValType::I32, 3)]);
        assert_eq!(interpreter(&bytes, &[]).unwrap(), [Value::I32(3)]);
    }
}

#[test]
fn saturating_scalar_conversions_match_reference_and_interpreter() {
    let f32_nan = f32::NAN.to_bits();
    let f32_neg_zero = (-0.0f32).to_bits();
    let f32_zero = 0.0f32.to_bits();
    let f64_nan = f64::NAN.to_bits();
    let f64_neg_zero = (-0.0f64).to_bits();
    let f64_zero = 0.0f64.to_bits();
    let cases: [(u8, u8, u8, &[i64]); 8] = [
        (
            0,
            0x7d,
            0x7f,
            &[
                i64::from(f32_nan),
                i64::from(f32_neg_zero),
                i64::from(f32_zero),
                i64::from(f32::from_bits(0x4eff_ffff).to_bits()),
                i64::from(2_147_483_648.0f32.to_bits()),
                i64::from((-2_147_483_648.0f32).to_bits()),
                i64::from((-2_147_483_904.0f32).to_bits()),
            ],
        ),
        (
            1,
            0x7d,
            0x7f,
            &[
                i64::from(f32_nan),
                i64::from(f32_neg_zero),
                i64::from(1.9f32.to_bits()),
                i64::from(f32::from_bits(0x4f7f_ffff).to_bits()),
                i64::from(4_294_967_296.0f32.to_bits()),
                i64::from((-1.0f32).to_bits()),
            ],
        ),
        (
            2,
            0x7c,
            0x7f,
            &[
                f64_nan as i64,
                f64_neg_zero as i64,
                f64_zero as i64,
                2_147_483_647.0f64.to_bits() as i64,
                2_147_483_648.0f64.to_bits() as i64,
                (-2_147_483_648.0f64).to_bits() as i64,
                f64::from_bits(0xc1e0_0000_0000_0001).to_bits() as i64,
            ],
        ),
        (
            3,
            0x7c,
            0x7f,
            &[
                f64_nan as i64,
                f64_neg_zero as i64,
                4_294_967_295.0f64.to_bits() as i64,
                4_294_967_296.0f64.to_bits() as i64,
                (-1.0f64).to_bits() as i64,
            ],
        ),
        (
            4,
            0x7d,
            0x7e,
            &[
                i64::from(f32_nan),
                i64::from(f32_neg_zero),
                i64::from(f32::from_bits(0x5eff_ffff).to_bits()),
                i64::from(9_223_372_036_854_775_808.0f32.to_bits()),
                i64::from((-9_223_372_036_854_775_808.0f32).to_bits()),
            ],
        ),
        (
            5,
            0x7d,
            0x7e,
            &[
                i64::from(f32_nan),
                i64::from(f32_neg_zero),
                i64::from(f32::from_bits(0x5f7f_ffff).to_bits()),
                i64::from(18_446_744_073_709_551_616.0f32.to_bits()),
                i64::from((-1.0f32).to_bits()),
            ],
        ),
        (
            6,
            0x7c,
            0x7e,
            &[
                f64_nan as i64,
                f64_neg_zero as i64,
                f64::from_bits(0x43df_ffff_ffff_ffff).to_bits() as i64,
                9_223_372_036_854_775_808.0f64.to_bits() as i64,
                (-9_223_372_036_854_775_808.0f64).to_bits() as i64,
                f64::from_bits(0xc3e0_0000_0000_0001).to_bits() as i64,
            ],
        ),
        (
            7,
            0x7c,
            0x7e,
            &[
                f64_nan as i64,
                f64_neg_zero as i64,
                f64::from_bits(0x43ef_ffff_ffff_ffff).to_bits() as i64,
                18_446_744_073_709_551_616.0f64.to_bits() as i64,
                (-1.0f64).to_bits() as i64,
            ],
        ),
    ];
    let mut memory = vec![0u8; 65536];
    for (sub, param, result, values) in cases {
        let bytes = module_for(&[param], &[result], &[0], &[0x20, 0, 0xfc, sub, 0x0b]);
        let lowered = lower(&bytes);
        assert_eq!(lowered.saturations.len(), 1);
        for &value in values {
            let emulation = emulate_full(&lowered, &mut memory, &[value]).unwrap();
            let interpreted = interpreter(&bytes, &[value_value(param, value)]).unwrap();
            assert_eq!(
                emulation.results,
                [(type_of(result), value_to_i64(interpreted[0]))],
                "subopcode {sub} value {value:#x}"
            );
            assert_eq!(
                evaluate(&lowered.instructions, &[value]).unwrap(),
                [value_to_i64(interpreted[0])],
                "reference subopcode {sub} value {value:#x}"
            );
        }
    }
}

fn import_function_entry(module: &str, name: &str, type_index: u32) -> Vec<u8> {
    let mut out = leb(module.len() as u32);
    out.extend_from_slice(module.as_bytes());
    out.extend(leb(name.len() as u32));
    out.extend_from_slice(name.as_bytes());
    out.push(0x00);
    out.extend(leb(type_index));
    out
}

fn module_for_imported_call(params: &[u8], results: &[u8], caller: &[u8]) -> Vec<u8> {
    let mut out = HEADER.to_vec();
    out.extend(section(1, &vector(&[func_type(params, results)])));
    out.extend(section(
        2,
        &vector(&[import_function_entry("host", "f", 0)]),
    ));
    out.extend(section(3, &vector(&[vec![0]])));
    out.extend(section(7, &vector(&[vec![1, b'f', 0, 1]])));
    out.extend(section(10, &vector(&[body(&[0], caller)])));
    out
}

#[test]
fn direct_imported_multi_value_call_transfers_all_results() {
    let bytes = module_for_imported_call(
        &[0x7f, 0x7d],
        &[0x7f, 0x7c],
        &[0x20, 0, 0x20, 1, 0x10, 0, 0x0b],
    );
    let module = wasm_module::parse(&bytes).unwrap();
    crate::wasm_validate::validate_bodies(&module, &bytes).unwrap();
    let plan = super::lower::lower_module(&module, &bytes).unwrap();
    let table = super::emulate::IndirectTable {
        imports: vec![super::emulate::ImportedFunction {
            params: vec![ValType::I32, ValType::F32],
            result: Some(ValType::I32),
            results: vec![ValType::I32, ValType::F64],
            value: 0,
            values: vec![4, 3.75f64.to_bits() as i64],
        }],
        ..Default::default()
    };
    let mut memory = vec![0u8; 65536];
    let args = [3, i64::from(1.5f32.to_bits())];
    let emulation = super::emulate::run_module_memory_table(
        &plan,
        "f",
        &table,
        &mut memory,
        65536,
        &args,
        super::emulate::DEFAULT_STEP_LIMIT,
    )
    .unwrap();
    assert_eq!(emulation.dispatch.calls, 1);
    assert_eq!(
        emulation.results,
        [(ValType::I32, 4), (ValType::F64, 3.75f64.to_bits() as i64)]
    );
}

#[test]
fn direct_imported_signature_failure_recovers_call_operands() {
    let bytes = module_for_imported_call(
        &[0x7f, 0x7d],
        &[0x7f, 0x7c],
        &[0x20, 0, 0x20, 1, 0x10, 0, 0x0b],
    );
    let module = wasm_module::parse(&bytes).unwrap();
    crate::wasm_validate::validate_bodies(&module, &bytes).unwrap();
    let plan = super::lower::lower_module(&module, &bytes).unwrap();
    let table = super::emulate::IndirectTable {
        imports: vec![super::emulate::ImportedFunction {
            params: vec![ValType::I32, ValType::F32],
            result: Some(ValType::I32),
            results: vec![ValType::I32],
            value: 0,
            values: vec![4],
        }],
        ..Default::default()
    };
    let mut memory = vec![0u8; 65536];
    let args = [3, i64::from(1.5f32.to_bits())];
    let error = super::emulate::run_module_memory_table(
        &plan,
        "f",
        &table,
        &mut memory,
        65536,
        &args,
        super::emulate::DEFAULT_STEP_LIMIT,
    )
    .unwrap_err();
    match error {
        super::emulate::EmuError::HostCallFailure {
            kind, recovered, ..
        } => {
            assert_eq!(kind, super::emulate::HostCallFailureKind::Signature);
            assert_eq!(
                recovered.operands,
                [
                    (ValType::I32, 3),
                    (ValType::F32, i64::from(1.5f32.to_bits())),
                ]
            );
        }
        other => panic!("expected a host failure, got {other:?}"),
    }
}

#[test]
fn table_ops_mutate_grow_and_isolate_per_run() {
    let f = [
        0x41, 0, 0x11, 0, 0, 0x1a, // call and drop the initial target
        0x41, 0, // index 0
        0xd2, 3, // ref.func 3
        0x26, 0, // table.set 0
        0x41, 0, // call_indirect table index
        0x11, 0, 0, // call_indirect type 0 table 0
        0x0b,
    ];
    let g = [0x41, 0, 0x11, 0, 0, 0x0b];
    let first = [0x41, 10, 0x0b];
    let second = [0x41, 20, 0x0b];
    let grow = [
        0xd0, 0x70, // ref.null func
        0x41, 2, // delta 2
        0xfc, 15, 0, // table.grow 0
        0x21, 0, // local.set 0
        0xfc, 16, 0, // table.size 0
        0x20, 0, 0x6a, 0x0b,
    ];
    let null = [
        0x41, 0, 0xd0, 0x70, 0x26, 0, // i32 0; ref.null; table.set 0
        0x41, 0, 0x25, 0, // i32 0; table.get 0
        0xd1, 0x0b, // ref.is_null
    ];
    let too_big = [0xd0, 0x70, 0x41, 10, 0xfc, 15, 0, 0x0b];
    let out_of_bounds = [0x41, 5, 0x25, 0, 0x1a, 0x41, 0, 0x0b];

    let mut out = HEADER.to_vec();
    out.extend(section(1, &vector(&[func_type(&[], &[0x7f])])));
    out.extend(section(3, &vector(&vec![vec![0]; 8])));
    out.extend(section(4, &vector(&[vec![0x70, 0x01, 2, 4]])));
    out.extend(section(
        7,
        &vector(&[
            vec![1, b'f', 0, 0],
            vec![1, b'g', 0, 1],
            vec![1, b'h', 0, 4],
            vec![1, b'i', 0, 5],
            vec![1, b'j', 0, 6],
            vec![1, b'k', 0, 7],
        ]),
    ));
    out.extend(section(9, &vector(&[vec![0, 0x41, 0, 0x0b, 2, 2, 3]])));
    out.extend(section(
        10,
        &vector(&[
            body(&[0], &f),
            body(&[0], &g),
            body(&[0], &first),
            body(&[0], &second),
            body(&[1, 1, 0x7f], &grow),
            body(&[0], &null),
            body(&[0], &too_big),
            body(&[0], &out_of_bounds),
        ]),
    ));
    let bytes = out;
    let module = wasm_module::parse(&bytes).unwrap();
    crate::wasm_validate::validate_bodies(&module, &bytes).unwrap();
    let plan = super::lower::lower_module(&module, &bytes).unwrap();
    let mut memory = vec![0u8; 65536];
    let cases = [
        ("f", 20i32, 2u32, 1u64),
        ("g", 10, 2, 0),
        ("h", 6, 4, 1),
        ("j", -1, 2, 0),
        ("i", 1, 2, 1),
    ];
    for (name, expected, table_len, generation) in cases {
        let emulation = super::emulate::run_module(&plan, name, &mut memory, &[], 100_000).unwrap();
        assert_eq!(emulation.results, [(ValType::I32, i64::from(expected))]);
        assert_eq!(emulation.table_len, table_len);
        assert_eq!(emulation.table_generation, generation);
        assert_eq!(
            interpreter_export(&bytes, name, &[]).unwrap(),
            [Value::I32(expected)]
        );
    }
    let error = super::emulate::run_module(&plan, "k", &mut memory, &[], 100_000).unwrap_err();
    match error {
        super::emulate::EmuError::Trap {
            kind, recovered, ..
        } => {
            assert_eq!(kind, TrapKind::OutOfBoundsTable);
            assert_eq!(recovered.operands, [(ValType::I32, 5)]);
        }
        other => panic!("expected a table trap, got {other:?}"),
    }
    assert!(matches!(
        interpreter_export(&bytes, "k", &[]),
        Err(CallError::Trap(Trap::OutOfBoundsTable))
    ));
}

#[test]
fn imported_call_loop_fuel_exit_recovers_operands() {
    let mut out = HEADER.to_vec();
    out.extend(section(
        1,
        &vector(&[func_type(&[], &[]), func_type(&[0x7f], &[])]),
    ));
    out.extend(section(
        2,
        &vector(&[import_function_entry("host", "f", 0)]),
    ));
    out.extend(section(3, &vector(&[vec![0]])));
    out.extend(section(7, &vector(&[vec![1, b'f', 0, 1]])));
    let code = [
        0x41, 7, // loop parameter
        0x03, 1, // loop (i32) -> ()
        0x10, 0, // call imported function 0
        0x0c, 0, // br 0
        0x0b, 0x0b,
    ];
    out.extend(section(10, &vector(&[body(&[0], &code)])));
    let bytes = out;
    let module = wasm_module::parse(&bytes).unwrap();
    crate::wasm_validate::validate_bodies(&module, &bytes).unwrap();
    let plan = super::lower::lower_module(&module, &bytes).unwrap();
    let table = super::emulate::IndirectTable {
        imports: vec![super::emulate::ImportedFunction {
            params: Vec::new(),
            result: None,
            results: Vec::new(),
            value: 0,
            values: Vec::new(),
        }],
        ..Default::default()
    };
    let mut memory = vec![0u8; 65536];
    let error =
        super::emulate::run_module_memory_table(&plan, "f", &table, &mut memory, 65536, &[], 120)
            .unwrap_err();
    match error {
        super::emulate::EmuError::OsrExit(exit) => {
            assert_eq!(exit.reason, super::emulate::OsrExitReason::StepLimit);
            assert_eq!(exit.recovered.operands, [(ValType::I32, 7)]);
        }
        other => panic!("expected an OSR fuel exit, got {other:?}"),
    }
}

#[test]
fn direct_imported_result_count_failure_recovers_call_operands() {
    let bytes = module_for_imported_call(
        &[0x7f, 0x7d],
        &[0x7f, 0x7c],
        &[0x20, 0, 0x20, 1, 0x10, 0, 0x0b],
    );
    let module = wasm_module::parse(&bytes).unwrap();
    crate::wasm_validate::validate_bodies(&module, &bytes).unwrap();
    let plan = super::lower::lower_module(&module, &bytes).unwrap();
    let table = super::emulate::IndirectTable {
        imports: vec![super::emulate::ImportedFunction {
            params: vec![ValType::I32, ValType::F32],
            result: Some(ValType::I32),
            results: vec![ValType::I32, ValType::F64],
            value: 0,
            values: vec![4],
        }],
        ..Default::default()
    };
    let mut memory = vec![0u8; 65536];
    let args = [3, i64::from(1.5f32.to_bits())];
    let error = super::emulate::run_module_memory_table(
        &plan,
        "f",
        &table,
        &mut memory,
        65536,
        &args,
        super::emulate::DEFAULT_STEP_LIMIT,
    )
    .unwrap_err();
    match error {
        super::emulate::EmuError::HostCallFailure {
            kind, recovered, ..
        } => {
            assert_eq!(kind, super::emulate::HostCallFailureKind::ResultCount);
            assert_eq!(
                recovered.operands,
                [
                    (ValType::I32, 3),
                    (ValType::F32, i64::from(1.5f32.to_bits())),
                ]
            );
        }
        other => panic!("expected a host failure, got {other:?}"),
    }
}

#[test]
fn state_and_reference_words_match_the_apple_assembler() {
    let mut enc = AArch64Encoder::new();
    enc.load_store_unsigned(MemSize::X, MemOp::Store, Gpr::X0, super::frame::STATE, 8)
        .unwrap();
    assert_eq!(word(&enc, 0), 0xf900_0700); // str x0, [x24, #8]
    let mut enc = AArch64Encoder::new();
    enc.load_store_unsigned(MemSize::X, MemOp::Load, Gpr::X0, super::frame::STATE, 8)
        .unwrap();
    assert_eq!(word(&enc, 0), 0xf940_0700); // ldr x0, [x24, #8]

    let mut enc = AArch64Encoder::new();
    super::fp::store_fp_state(&mut enc, 8, super::fp::Fpr::D0, MemSize::W).unwrap();
    assert_eq!(word(&enc, 0), 0xbd00_0b00); // str s0, [x24, #8]
    let mut enc = AArch64Encoder::new();
    super::fp::load_fp_state(&mut enc, 8, super::fp::Fpr::D0, MemSize::W).unwrap();
    assert_eq!(word(&enc, 0), 0xbd40_0b00); // ldr s0, [x24, #8]
    let mut enc = AArch64Encoder::new();
    super::fp::store_fp_state(&mut enc, 8, super::fp::Fpr::D0, MemSize::X).unwrap();
    assert_eq!(word(&enc, 0), 0xfd00_0700); // str d0, [x24, #8]
    let mut enc = AArch64Encoder::new();
    super::fp::load_fp_state(&mut enc, 8, super::fp::Fpr::D0, MemSize::X).unwrap();
    assert_eq!(word(&enc, 0), 0xfd40_0700); // ldr d0, [x24, #8]

    let mut enc = AArch64Encoder::new();
    enc.materialize_u32(0x4001, Gpr::X0);
    assert_eq!(word(&enc, 0), 0x5288_0020); // movz w0, #0x4001
}

#[test]
fn table_fill_copy_init_and_drop_match_the_interpreter() {
    let f = [
        0x41, 0, 0x41, 0, 0x41, 2, // dst, src, count
        0xfc, 12, 1, 0, // table.init segment 1, table 0
        0x41, 0, 0x11, 0, 0, 0x0b, // call_indirect
    ];
    let target = |value: u8| [0x41, value, 0x0b];
    let g = [
        0xfc, 13, 1, // elem.drop 1
        0x41, 0, 0x41, 0, 0x41, 0, // zero-length init after drop
        0xfc, 12, 1, 0, 0x41, 1, 0x0b,
    ];
    let h = [
        0x41, 0, 0xd2, 4, 0x41, 2, // dst, ref.func 4, count
        0xfc, 17, 0, // table.fill 0
        0x41, 0, 0x11, 0, 0, 0x0b,
    ];
    let i = [
        0x41, 1, 0x41, 0, 0x41, 3, // dst 1, src 0, count 3
        0xfc, 14, 0, 0, // table.copy 0 0
        0x41, 1, 0x11, 0, 0, 0x0b,
    ];
    let j = [
        0x41, 3, 0x41, 0, 0x41, 2, // out-of-range init
        0xfc, 12, 1, 0, 0x41, 0, 0x0b,
    ];
    let k = [
        0xfc, 13, 1, 0x41, 0, 0x41, 0, 0x41, 1, 0xfc, 12, 1, 0, 0x41, 0, 0x0b,
    ];

    let mut out = HEADER.to_vec();
    out.extend(section(1, &vector(&[func_type(&[], &[0x7f])])));
    out.extend(section(3, &vector(&vec![vec![0]; 10])));
    out.extend(section(4, &vector(&[vec![0x70, 0x01, 4, 8]])));
    out.extend(section(
        7,
        &vector(&[
            vec![1, b'f', 0, 0],
            vec![1, b'g', 0, 5],
            vec![1, b'h', 0, 6],
            vec![1, b'i', 0, 7],
            vec![1, b'j', 0, 8],
            vec![1, b'k', 0, 9],
        ]),
    ));
    out.extend(section(
        9,
        &vector(&[
            vec![0, 0x41, 0, 0x0b, 4, 1, 2, 3, 4],
            vec![1, 0x00, 2, 2, 3],
        ]),
    ));
    let bodies = vec![
        body(&[0], &f),
        body(&[0], &target(10)),
        body(&[0], &target(20)),
        body(&[0], &target(30)),
        body(&[0], &target(40)),
        body(&[0], &g),
        body(&[0], &h),
        body(&[0], &i),
        body(&[0], &j),
        body(&[0], &k),
    ];
    out.extend(section(10, &vector(&bodies)));
    let bytes = out;
    let module = wasm_module::parse(&bytes).unwrap();
    crate::wasm_validate::validate_bodies(&module, &bytes).unwrap();
    let plan = super::lower::lower_module(&module, &bytes).unwrap();
    let mut memory = vec![0u8; 65536];
    for (name, expected) in [("f", 20i32), ("g", 1), ("h", 40), ("i", 10)] {
        let emulation = super::emulate::run_module(&plan, name, &mut memory, &[], 100_000).unwrap();
        assert_eq!(emulation.results, [(ValType::I32, i64::from(expected))]);
        assert_eq!(
            interpreter_export(&bytes, name, &[]).unwrap(),
            [Value::I32(expected)]
        );
    }
    for name in ["j", "k"] {
        let error = super::emulate::run_module(&plan, name, &mut memory, &[], 100_000).unwrap_err();
        assert!(matches!(
            error,
            super::emulate::EmuError::Trap {
                kind: TrapKind::OutOfBoundsTable,
                ..
            }
        ));
        assert!(matches!(
            interpreter_export(&bytes, name, &[]),
            Err(CallError::Trap(Trap::OutOfBoundsTable))
        ));
    }
}

fn module_for_persistent_instance() -> Vec<u8> {
    let get = [0x23, 0, 0x0b];
    let bump = [0x23, 0, 0x41, 1, 0x6a, 0x24, 0, 0x23, 0, 0x0b];
    let call0 = [0x41, 0, 0x11, 0, 0, 0x0b];
    let trap_write = [0x41, 42, 0x24, 0, 0x00, 0x0b];
    let mem_trap = [0x41, 0, 0x41, 42, 0x36, 2, 0, 0x00, 0x0b];
    let mem_read = [0x41, 0, 0x28, 2, 0, 0x0b];
    let start = [0x41, 7, 0x24, 0, 0x41, 0, 0xd2, 8, 0x26, 0, 0x0b];
    let first = [0x41, 10, 0x0b];
    let second = [0x41, 20, 0x0b];
    let grow = [0xd0, 0x70, 0x41, 2, 0xfc, 15, 0, 0x0b];
    let size = [0xfc, 16, 0, 0x0b];

    let mut out = HEADER.to_vec();
    out.extend(section(
        1,
        &vector(&[func_type(&[], &[0x7f]), func_type(&[], &[])]),
    ));
    out.extend(section(
        3,
        &vector(&[
            vec![0],
            vec![0],
            vec![0],
            vec![1],
            vec![1],
            vec![0],
            vec![1],
            vec![0],
            vec![0],
            vec![0],
            vec![0],
        ]),
    ));
    out.extend(section(4, &vector(&[vec![0x70, 0x01, 2, 4]])));
    out.extend(section(5, &[1, 0, 1]));
    out.extend(section(6, &vector(&[global_entry(0x7f, true, &[0x41, 0])])));
    out.extend(section(
        7,
        &vector(&[
            vec![1, b'g', 0, 0],
            vec![1, b'b', 0, 1],
            vec![1, b'c', 0, 2],
            vec![1, b't', 0, 3],
            vec![1, b'm', 0, 4],
            vec![1, b'r', 0, 5],
            vec![1, b'w', 0, 9],
            vec![1, b's', 0, 10],
        ]),
    ));
    out.extend(section(8, &leb(6)));
    out.extend(section(9, &vector(&[vec![0, 0x41, 0, 0x0b, 2, 7, 8]])));
    out.extend(section(
        10,
        &vector(&[
            body(&[0], &get),
            body(&[0], &bump),
            body(&[0], &call0),
            body(&[0], &trap_write),
            body(&[0], &mem_trap),
            body(&[0], &mem_read),
            body(&[0], &start),
            body(&[0], &first),
            body(&[0], &second),
            body(&[0], &grow),
            body(&[0], &size),
        ]),
    ));
    out
}

#[test]
fn persistent_instance_repeats_calls_and_keeps_trap_side_effects() {
    let bytes = module_for_persistent_instance();
    let module = wasm_module::parse(&bytes).unwrap();
    crate::wasm_validate::validate_bodies(&module, &bytes).unwrap();
    let plan = super::lower::lower_module(&module, &bytes).unwrap();
    let limits = super::emulate::InstanceLimits {
        memory_bytes: 65536,
        start_step_limit: 100_000,
    };
    let mut instance =
        super::emulate::Instance::new(plan.clone(), Default::default(), limits).unwrap();
    let mut reference = crate::wasm_exec::Instance::new(&bytes).unwrap();

    for (name, expected) in [("g", 7), ("c", 20), ("b", 8), ("b", 9)] {
        let ours = instance.call(name, &[], 100_000).unwrap();
        assert_eq!(ours.results, [(ValType::I32, expected)]);
        assert_eq!(
            reference.call(name, &[]).unwrap(),
            [Value::I32(expected as i32)]
        );
    }
    instance.call("t", &[], 100_000).unwrap_err();
    assert_eq!(instance.global(0), Some(42));
    assert_eq!(
        instance.call("g", &[], 100_000).unwrap().results,
        [(ValType::I32, 42)]
    );
    assert!(reference.call("t", &[]).is_err());
    assert_eq!(reference.call("g", &[]).unwrap(), [Value::I32(42)]);

    instance.call("m", &[], 100_000).unwrap_err();
    assert_eq!(
        instance.call("r", &[], 100_000).unwrap().results,
        [(ValType::I32, 42)]
    );
    assert!(reference.call("m", &[]).is_err());
    assert_eq!(reference.call("r", &[]).unwrap(), [Value::I32(42)]);

    assert_eq!(
        instance.call("w", &[], 100_000).unwrap().results,
        [(ValType::I32, 2)]
    );
    assert_eq!(instance.table_len(), 4);
    assert_eq!(
        instance.call("s", &[], 100_000).unwrap().results,
        [(ValType::I32, 4)]
    );

    let mut second = super::emulate::Instance::new(plan, Default::default(), limits).unwrap();
    assert_eq!(
        second.call("g", &[], 100_000).unwrap().results,
        [(ValType::I32, 7)]
    );
    assert_eq!(
        second.call("c", &[], 100_000).unwrap().results,
        [(ValType::I32, 20)]
    );
    assert_eq!(
        second.call("r", &[], 100_000).unwrap().results,
        [(ValType::I32, 0)]
    );
}

#[test]
fn start_trap_keeps_global_side_effects() {
    let start = [0x41, 5, 0x24, 0, 0x00, 0x0b];
    let mut out = HEADER.to_vec();
    out.extend(section(1, &vector(&[func_type(&[], &[])])));
    out.extend(section(3, &vector(&[vec![0]])));
    out.extend(section(6, &vector(&[global_entry(0x7f, true, &[0x41, 0])])));
    out.extend(section(8, &leb(0)));
    out.extend(section(10, &vector(&[body(&[0], &start)])));
    let bytes = out;
    let module = wasm_module::parse(&bytes).unwrap();
    crate::wasm_validate::validate_bodies(&module, &bytes).unwrap();
    let plan = super::lower::lower_module(&module, &bytes).unwrap();
    let limits = super::emulate::InstanceLimits {
        memory_bytes: 65536,
        start_step_limit: 100_000,
    };
    let mut instance =
        super::emulate::Instance::instantiate(plan.clone(), Default::default(), limits).unwrap();
    assert!(matches!(
        instance.start(100_000),
        Err(super::emulate::EmuError::Trap { .. })
    ));
    assert_eq!(instance.global(0), Some(5));
    assert!(matches!(
        super::emulate::Instance::new(plan, Default::default(), limits),
        Err(super::emulate::InstantiateError::Start(
            super::emulate::EmuError::Trap { .. }
        ))
    ));
}

fn import_global_entry(module: &str, name: &str, ty: u8, mutable: bool) -> Vec<u8> {
    let mut out = leb(module.len() as u32);
    out.extend_from_slice(module.as_bytes());
    out.extend(leb(name.len() as u32));
    out.extend_from_slice(name.as_bytes());
    out.push(0x03);
    out.extend([ty, u8::from(mutable)]);
    out
}

fn import_table_entry(module: &str, name: &str, initial: u32, maximum: u32) -> Vec<u8> {
    let mut out = leb(module.len() as u32);
    out.extend_from_slice(module.as_bytes());
    out.extend(leb(name.len() as u32));
    out.extend_from_slice(name.as_bytes());
    out.push(0x01);
    out.push(0x70);
    out.push(0x01);
    out.extend(leb(initial));
    out.extend(leb(maximum));
    out
}

#[test]
fn imported_globals_and_tables_alias_across_instances() {
    let get = [0x23, 0, 0x0b];
    let bump = [0x23, 0, 0x41, 1, 0x6a, 0x24, 0, 0x23, 0, 0x0b];
    let call0 = [0x41, 0, 0x11, 0, 0, 0x0b];
    let target = |value: u8| [0x41, value, 0x0b];
    let grow = [0xd0, 0x70, 0x41, 2, 0xfc, 15, 0, 0x0b];
    let size = [0xfc, 16, 0, 0x0b];

    let mut out = HEADER.to_vec();
    out.extend(section(1, &vector(&[func_type(&[], &[0x7f])])));
    out.extend(section(
        2,
        &vector(&[
            import_global_entry("h", "g", 0x7f, true),
            import_table_entry("h", "t", 2, 4),
        ]),
    ));
    out.extend(section(3, &vector(&vec![vec![0]; 7])));
    out.extend(section(
        7,
        &vector(&[
            vec![1, b'g', 0, 0],
            vec![1, b'b', 0, 1],
            vec![1, b'c', 0, 2],
            vec![1, b'w', 0, 5],
            vec![1, b's', 0, 6],
        ]),
    ));
    out.extend(section(9, &vector(&[vec![0, 0x41, 0, 0x0b, 2, 3, 4]])));
    out.extend(section(
        10,
        &vector(&[
            body(&[0], &get),
            body(&[0], &bump),
            body(&[0], &call0),
            body(&[0], &target(30)),
            body(&[0], &target(40)),
            body(&[0], &grow),
            body(&[0], &size),
        ]),
    ));
    let bytes = out;
    let module = wasm_module::parse(&bytes).unwrap();
    crate::wasm_validate::validate_bodies(&module, &bytes).unwrap();
    let plan = super::lower::lower_module(&module, &bytes).unwrap();
    assert!(plan.table.as_ref().unwrap().imported);

    let cell = std::rc::Rc::new(std::cell::Cell::new(0u64));
    let table = std::rc::Rc::new(std::cell::RefCell::new(super::emulate::IndirectTable {
        entries: vec![None, None],
        maximum: Some(4),
        ..Default::default()
    }));
    let imports = super::emulate::HostImports {
        functions: Vec::new(),
        globals: vec![super::emulate::HostGlobal {
            ty: ValType::I32,
            mutable: true,
            cell: std::rc::Rc::clone(&cell),
        }],
        table: Some(std::rc::Rc::clone(&table)),
    };
    let limits = super::emulate::InstanceLimits {
        memory_bytes: 65536,
        start_step_limit: 100_000,
    };
    let mut first = super::emulate::Instance::new(plan.clone(), imports.clone(), limits).unwrap();
    assert_eq!(
        first.call("c", &[], 100_000).unwrap().results,
        [(ValType::I32, 30)]
    );
    assert_eq!(
        first.call("g", &[], 100_000).unwrap().results,
        [(ValType::I32, 0)]
    );
    assert_eq!(
        first.call("b", &[], 100_000).unwrap().results,
        [(ValType::I32, 1)]
    );
    assert_eq!(cell.get(), 1);

    let mut second = super::emulate::Instance::new(plan, imports, limits).unwrap();
    assert_eq!(
        second.call("g", &[], 100_000).unwrap().results,
        [(ValType::I32, 1)]
    );
    assert_eq!(
        second.call("b", &[], 100_000).unwrap().results,
        [(ValType::I32, 2)]
    );
    assert_eq!(cell.get(), 2);
    assert_eq!(
        first.call("w", &[], 100_000).unwrap().results,
        [(ValType::I32, 2)]
    );
    assert_eq!(first.table_len(), 4);
    assert_eq!(second.table_len(), 4);
    assert_eq!(
        second.call("s", &[], 100_000).unwrap().results,
        [(ValType::I32, 4)]
    );

    let wrong = super::emulate::HostImports {
        functions: Vec::new(),
        globals: vec![super::emulate::HostGlobal::new(ValType::I64, true, 0)],
        table: Some(table),
    };
    assert!(matches!(
        super::emulate::Instance::instantiate(plan_for_alias_guard(), wrong, limits),
        Err(super::emulate::InstantiateError::GlobalType { .. })
    ));
}

fn plan_for_alias_guard() -> super::lower::ModulePlan {
    let mut out = HEADER.to_vec();
    out.extend(section(1, &vector(&[func_type(&[], &[0x7f])])));
    out.extend(section(
        2,
        &vector(&[import_global_entry("h", "g", 0x7f, true)]),
    ));
    out.extend(section(3, &vector(&[vec![0]])));
    out.extend(section(7, &vector(&[vec![1, b'g', 0, 0]])));
    out.extend(section(10, &vector(&[body(&[0], &[0x23, 0, 0x0b])])));
    let module = wasm_module::parse(&out).unwrap();
    crate::wasm_validate::validate_bodies(&module, &out).unwrap();
    super::lower::lower_module(&module, &out).unwrap()
}

#[test]
fn reference_table_fill_and_grow_match_interpreter() {
    let fill = [
        0x41, 0, 0xd0, 0x70, 0x41, 2, 0xfc, 17, 0, // fill 0..2 with null
        0x41, 0, 0x25, 0, 0xd1, 0x0b, // get 0, ref.is_null
    ];
    let grow = [0xd0, 0x70, 0x41, 2, 0xfc, 15, 0, 0x0b];
    let out_of_bounds = [0x41, 2, 0xd0, 0x70, 0x41, 1, 0xfc, 17, 0, 0x41, 0, 0x0b];
    let mut out = HEADER.to_vec();
    out.extend(section(1, &vector(&[func_type(&[], &[0x7f])])));
    out.extend(section(3, &vector(&vec![vec![0]; 5])));
    out.extend(section(4, &vector(&[vec![0x70, 0x01, 2, 4]])));
    out.extend(section(
        7,
        &vector(&[
            vec![1, b'f', 0, 0],
            vec![1, b'g', 0, 1],
            vec![1, b'o', 0, 4],
        ]),
    ));
    out.extend(section(
        10,
        &vector(&[
            body(&[0], &fill),
            body(&[0], &grow),
            body(&[0], &[0x41, 0, 0x0b]),
            body(&[0], &[0x41, 0, 0x0b]),
            body(&[0], &out_of_bounds),
        ]),
    ));
    let bytes = out;
    let module = wasm_module::parse(&bytes).unwrap();
    crate::wasm_validate::validate_bodies(&module, &bytes).unwrap();
    let plan = super::lower::lower_module(&module, &bytes).unwrap();
    let mut memory = vec![0u8; 65536];
    for (name, expected) in [("f", 1i32), ("g", 2)] {
        let lowered = plan.export(name).unwrap();
        let mut table = super::emulate::table_from_plan(plan.table.as_ref());
        assert_eq!(
            super::reference::evaluate_with_table(&lowered.instructions, &[], &mut [], &mut table)
                .unwrap(),
            [i64::from(expected)]
        );
        let emulation = super::emulate::run_module(&plan, name, &mut memory, &[], 100_000).unwrap();
        assert_eq!(emulation.results, [(ValType::I32, i64::from(expected))]);
        assert_eq!(
            interpreter_export(&bytes, name, &[]).unwrap(),
            [Value::I32(expected)]
        );
    }
    let lowered = plan.export("o").unwrap();
    let mut table = super::emulate::table_from_plan(plan.table.as_ref());
    assert!(matches!(
        super::reference::evaluate_with_table(&lowered.instructions, &[], &mut [], &mut table),
        Err(TrapKind::OutOfBoundsTable)
    ));
    assert!(matches!(
        super::emulate::run_module(&plan, "o", &mut memory, &[], 100_000),
        Err(super::emulate::EmuError::Trap {
            kind: TrapKind::OutOfBoundsTable,
            ..
        })
    ));
    assert!(matches!(
        interpreter_export(&bytes, "o", &[]),
        Err(CallError::Trap(Trap::OutOfBoundsTable))
    ));
}

#[test]
fn table_copy_charges_each_element_against_the_step_budget() {
    let mut code = vec![0x41, 0, 0x41, 0, 0x41];
    code.extend(leb(1000));
    code.extend([0xfc, 14, 0, 0, 0x41, 0, 0x0b]);
    let mut out = HEADER.to_vec();
    out.extend(section(1, &vector(&[func_type(&[], &[0x7f])])));
    out.extend(section(3, &vector(&[vec![0]])));
    let mut table = vec![0x70, 0x01];
    table.extend(leb(1000));
    table.extend(leb(1000));
    out.extend(section(4, &vector(&[table])));
    out.extend(section(7, &vector(&[vec![1, b'f', 0, 0]])));
    out.extend(section(10, &vector(&[body(&[0], &code)])));
    let bytes = out;
    let module = wasm_module::parse(&bytes).unwrap();
    crate::wasm_validate::validate_bodies(&module, &bytes).unwrap();
    let plan = super::lower::lower_module(&module, &bytes).unwrap();
    let limits = super::emulate::InstanceLimits {
        memory_bytes: 65536,
        start_step_limit: 1000,
    };
    let mut instance = super::emulate::Instance::new(plan, Default::default(), limits).unwrap();
    assert!(matches!(
        instance.call("f", &[], 50),
        Err(super::emulate::EmuError::StepLimit { .. })
    ));
    assert_eq!(instance.table_len(), 1000);
}
