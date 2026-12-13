// SPDX-License-Identifier: BSD-3-Clause
//! Focused tests for the ARM64 Wasm backend: encoder words, frame layout,
//! checked lowering, traps and bounded interpreter comparison.

use super::encoder::{AArch64Encoder, Condition, DataSize, Gpr, LogicalOp, MemOp, MemSize, Shift};
use super::frame::FrameLayout;
use super::lower::{LowerError, LoweredFunction, Op, TrapKind, lower_function};
use super::reference::evaluate;
use crate::wasm_exec::{CallError, Instance, Trap, Value};
use crate::wasm_module::{self, ValType};

const HEADER: [u8; 8] = [0, b'a', b's', b'm', 1, 0, 0, 0];
const I32: u8 = 0x7f;
const I64: u8 = 0x7e;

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
    let mut instance = Instance::new(bytes).expect("fixture instantiates");
    instance.call("f", args)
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
}

#[test]
fn frame_layout_aligns_and_places_slots() {
    let layout = FrameLayout::new(2, 3);
    assert_eq!(layout.bytes, 144);
    assert_eq!(layout.local_offset(0), 96);
    assert_eq!(layout.local_offset(1), 104);
    assert_eq!(layout.stack_offset(0), 112);
    assert_eq!(layout.stack_offset(2), 128);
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
    for _ in 0..29 {
        code.push(0x6a);
    }
    code.push(0x0b);
    let bytes = module_for(&[], &[I32], &[0], &code);
    let lowered = lower(&bytes);
    assert_eq!(lowered.max_stack, 30);
    assert_eq!(lowered.layout.stack_slots, 30);
    assert!(lowered.layout.bytes > 96);
    assert_eq!(evaluate(&lowered.instructions, &[]).unwrap(), [30]);
    assert_eq!(interpreter(&bytes, &[]).unwrap(), [Value::I32(30)]);
}

#[test]
fn unsupported_instructions_are_reported() {
    // f32.const is outside the integer subset.
    let bytes = module_for(&[], &[], &[0], &[0x43, 0, 0, 0, 0, 0x1a, 0x0b]);
    let module = wasm_module::parse(&bytes).unwrap();
    crate::wasm_validate::validate_bodies(&module, &bytes).unwrap();
    assert!(matches!(
        lower_function(&module, &bytes, 0),
        Err(LowerError::Unsupported(_))
    ));
}

#[test]
fn non_integer_signatures_are_unsupported() {
    let bytes = module_for(&[0x7d], &[I32], &[0], &[0x41, 0, 0x0b]);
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
