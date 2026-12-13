// SPDX-License-Identifier: BSD-3-Clause
//! Oracle and boundary checks for the AArch64 encoder.
//!
//! The expected words were recorded once from the local clang assembler for
//! the pinned target. No instruction is executed.

use super::*;

fn words(bytes: &[u8]) -> Vec<u32> {
    let (words, remainder) = bytes.as_chunks::<4>();
    assert!(remainder.is_empty());
    words.iter().copied().map(u32::from_le_bytes).collect()
}

#[test]
fn instruction_words_match_the_assembler_oracle() {
    // clang -target arm64-apple-macos11, one instruction per line.
    let cases: &[(u32, &str)] = &[
        (add_reg(0, 1, 2, 8).unwrap(), "add x0, x1, x2"),
        (sub_reg(0, 1, 2, 8).unwrap(), "sub x0, x1, x2"),
        (sub_reg(3, 4, 5, 4).unwrap(), "sub w3, w4, w5"),
        (add_imm(0, 1, 16, 8).unwrap(), "add x0, x1, #16"),
        (sub_imm(31, 31, 32, 8).unwrap(), "sub sp, sp, #32"),
        (mov_reg(0, 1, 8).unwrap(), "mov x0, x1"),
        (movz(0, 0x1234, 0, 8).unwrap(), "movz x0, #0x1234"),
        (movk(0, 0x5678, 16, 8).unwrap(), "movk x0, #0x5678, lsl #16"),
        (and_reg(0, 1, 2, 8).unwrap(), "and x0, x1, x2"),
        (orr_reg(0, 1, 2, 8).unwrap(), "orr x0, x1, x2"),
        (eor_reg(0, 1, 2, 8).unwrap(), "eor x0, x1, x2"),
        (lsl_imm(0, 1, 3, 8).unwrap(), "lsl x0, x1, #3"),
        (lsr_imm(0, 1, 3, 8).unwrap(), "lsr x0, x1, #3"),
        (asr_imm(0, 1, 3, 8).unwrap(), "asr x0, x1, #3"),
        (cmp_reg(1, 2, 8).unwrap(), "cmp x1, x2"),
        (ldr_gpr(0, 1, 8, 8).unwrap(), "ldr x0, [x1, #8]"),
        (str_gpr(0, 1, 8, 8).unwrap(), "str x0, [x1, #8]"),
        (ldr_gpr(3, 4, 4, 4).unwrap(), "ldr w3, [x4, #4]"),
        (str_gpr(3, 4, 4, 4).unwrap(), "str w3, [x4, #4]"),
        (ldr_double(0, 1, 16).unwrap(), "ldr d0, [x1, #16]"),
        (str_double(0, 1, 16).unwrap(), "str d0, [x1, #16]"),
        (fadd_double(0, 1, 2).unwrap(), "fadd d0, d1, d2"),
        (fsub_double(3, 4, 5).unwrap(), "fsub d3, d4, d5"),
        (fmul_double(6, 7, 8).unwrap(), "fmul d6, d7, d8"),
        (fdiv_double(9, 10, 11).unwrap(), "fdiv d9, d10, d11"),
        (fmov_double(12, 13).unwrap(), "fmov d12, d13"),
        (fmov_double_from_gpr(14, 15).unwrap(), "fmov d14, x15"),
        (fmov_gpr_from_double(16, 17).unwrap(), "fmov x16, d17"),
        (stp_fp_lr_preindex().unwrap(), "stp x29, x30, [sp, #-16]!"),
        (ldp_fp_lr_postindex().unwrap(), "ldp x29, x30, [sp], #16"),
        (mov_sp_from(29).unwrap(), "mov x29, sp"),
        (RET, "ret"),
    ];
    let expected = [
        0x8b02_0020,
        0xcb02_0020,
        0x4b05_0083,
        0x9100_4020,
        0xd100_83ff,
        0xaa01_03e0,
        0xd282_4680,
        0xf2aa_cf00,
        0x8a02_0020,
        0xaa02_0020,
        0xca02_0020,
        0xd37d_f020,
        0xd343_fc20,
        0x9343_fc20,
        0xeb02_003f,
        0xf940_0420,
        0xf900_0420,
        0xb940_0483,
        0xb900_0483,
        0xfd40_0820,
        0xfd00_0820,
        0x1e62_2820,
        0x1e65_3883,
        0x1e68_08e6,
        0x1e6b_1949,
        0x1e60_41ac,
        0x9e67_01ee,
        0x9e66_0230,
        0xa9bf_7bfd,
        0xa8c1_7bfd,
        0x9100_03fd,
        0xd65f_03c0,
    ];
    assert_eq!(cases.len(), expected.len());
    for ((word, text), expected) in cases.iter().zip(expected) {
        assert_eq!(*word, expected, "{text}");
    }
}

#[test]
fn a_whole_procedure_matches_the_assembler_bytes() {
    let mut asm = Assembler::new();
    let done = asm.label();
    asm.emit(stp_fp_lr_preindex().unwrap());
    asm.emit(mov_sp_from(29).unwrap());
    asm.emit(sub_imm(31, 31, 32, 8).unwrap());
    asm.emit(add_reg(0, 1, 2, 8).unwrap());
    asm.emit(sub_reg(3, 4, 5, 4).unwrap());
    asm.emit(cmp_reg(1, 2, 8).unwrap());
    asm.branch_cond(Condition::Eq, done).unwrap();
    asm.emit(movz(0, 0x1234, 0, 8).unwrap());
    asm.bind(done).unwrap();
    asm.emit(add_imm(31, 31, 32, 8).unwrap());
    asm.emit(ldp_fp_lr_postindex().unwrap());
    asm.emit(RET);
    let expected = [
        0xa9bf_7bfd,
        0x9100_03fd,
        0xd100_83ff,
        0x8b02_0020,
        0x4b05_0083,
        0xeb02_003f,
        0x5400_0040,
        0xd282_4680,
        0x9100_83ff,
        0xa8c1_7bfd,
        0xd65f_03c0,
    ];
    assert_eq!(words(&asm.finish().unwrap()), expected);
}

#[test]
fn the_encoder_fields_decode_back_to_their_inputs() {
    // A bounded independent decode of the arithmetic and memory forms.
    let add = add_reg(11, 12, 13, 8).unwrap();
    assert_eq!(add >> 24 & 0x1f, 0b01011);
    assert_eq!((add >> 16) & 0x1f, 13);
    assert_eq!((add >> 5) & 0x1f, 12);
    assert_eq!(add & 0x1f, 11);

    let sub = sub_reg(3, 4, 5, 4).unwrap();
    assert_eq!(sub >> 24 & 0x1f, 0b01011);
    assert_eq!((sub >> 16) & 0x1f, 5);
    assert_eq!((sub >> 5) & 0x1f, 4);
    assert_eq!(sub & 0x1f, 3);

    let load = ldr_gpr(7, 8, 24, 8).unwrap();
    assert_eq!((load >> 10) & 0xfff, 3, "24 bytes is three 8-byte units");
    assert_eq!((load >> 5) & 0x1f, 8);
    assert_eq!(load & 0x1f, 7);

    let branch = b_cond(Condition::Ne, -8).unwrap();
    assert_eq!(branch >> 24, 0x54);
    assert_eq!((branch >> 5) & 0x7ffff, (-2i64 as u32) & 0x7ffff);
    assert_eq!(branch & 0xf, Condition::Ne as u32);
}

#[test]
fn materialized_immediates_skip_zero_halfwords() {
    assert_eq!(
        mov_imm(0, 0x1234_5678, 8).unwrap(),
        [
            movz(0, 0x5678, 0, 8).unwrap(),
            movk(0, 0x1234, 16, 8).unwrap()
        ]
    );
    assert_eq!(mov_imm(0, 0, 8).unwrap(), [movz(0, 0, 0, 8).unwrap()]);
    assert_eq!(
        mov_imm(0, -1, 4).unwrap().len(),
        2,
        "a 32-bit -1 needs both halfwords"
    );
}

#[test]
fn out_of_range_fields_are_refused() {
    assert_eq!(add_reg(31, 0, 0, 8), Err(EncodeError::Register(31)));
    assert_eq!(ldr_gpr(0, 32, 0, 8), Err(EncodeError::Register(32)));
    assert_eq!(fadd_double(0, 1, 32), Err(EncodeError::Register(32)));
    assert_eq!(
        add_imm(0, 0, 0x1000, 8),
        Err(EncodeError::Immediate(0x1000))
    );
    assert_eq!(add_imm(0, 0, -1, 8), Err(EncodeError::Immediate(-1)));
    assert_eq!(ldr_gpr(0, 0, 9, 8), Err(EncodeError::Offset(9)));
    assert_eq!(ldr_gpr(0, 0, 0, 3), Err(EncodeError::Width(3)));
    assert_eq!(lsl_imm(0, 0, 64, 8), Err(EncodeError::Shift(64)));
    assert_eq!(movz(0, 0, 8, 8), Err(EncodeError::Shift(8)));
    assert_eq!(b(2), Err(EncodeError::Branch(2)));
    assert_eq!(b(1 << 27), Err(EncodeError::Branch(1 << 27)));
    assert_eq!(
        b_cond(Condition::Eq, 1 << 20),
        Err(EncodeError::Branch(1 << 20))
    );
    assert_eq!(cbz(0, 2, 8, false), Err(EncodeError::Branch(2)));
    assert_eq!(stp(0, 1, 2, 4), Err(EncodeError::Offset(4)));
    assert_eq!(stp(0, 1, 2, 512), Err(EncodeError::Offset(512)));
}

#[test]
fn labels_are_checked_before_bytes_are_returned() {
    let mut unbound = Assembler::new();
    let label = unbound.label();
    unbound.branch(label).unwrap();
    assert_eq!(unbound.finish(), Err(EncodeError::Unbound(label)));

    let mut twice = Assembler::new();
    let label = twice.label();
    twice.bind(label).unwrap();
    assert_eq!(twice.bind(label), Err(EncodeError::Bound(label)));

    let mut unknown = Assembler::new();
    assert_eq!(unknown.bind(0), Err(EncodeError::Unbound(0)));
}

#[test]
fn a_backwards_branch_has_a_signed_distance() {
    let mut asm = Assembler::new();
    let top = asm.label();
    asm.bind(top).unwrap();
    asm.emit(RET);
    asm.branch(top).unwrap();
    let bytes = asm.finish().unwrap();
    assert_eq!(words(&bytes), [RET, b(-4).unwrap()]);
}
