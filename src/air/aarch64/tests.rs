// SPDX-License-Identifier: BSD-3-Clause
//! Oracle and boundary checks for the AArch64 encoder.
//!
//! The expected words were recorded once from the local clang assembler for
//! the pinned target. No instruction is executed.

use super::encoding::*;
use super::link::Origin as LinkOrigin;
use super::lower::emit_moves;
use super::*;
use crate::air::{
    AllocateOptions, Bank, ParallelCopy, ShuffleLoc, ShuffleScratch, SpillMoves, StepKind, Tmp,
    plan_shuffle,
};
use crate::b3::{Opcode, Origin, Procedure as B3Procedure, Reg};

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

#[test]
fn the_frame_prologue_and_epilogue_match_the_assembler_oracle() {
    let plan = plan_frame(32, &[19, 20, 21]).unwrap();
    assert_eq!(plan.frame_size, 64);
    assert_eq!(plan.save_area, 32);
    assert_eq!(
        plan.saves,
        [
            SaveSlot {
                bank: Bank::Gp,
                register: 19,
                offset_from_sp: 0
            },
            SaveSlot {
                bank: Bank::Gp,
                register: 20,
                offset_from_sp: 8
            },
            SaveSlot {
                bank: Bank::Gp,
                register: 21,
                offset_from_sp: 16
            },
        ]
    );
    let expected_prologue = [
        0xa9bf_7bfd,
        0x9100_03fd,
        0xd101_03ff,
        0xa900_53f3,
        0xf900_0bf5,
    ];
    let expected_epilogue = [
        0xf940_0bf5,
        0xa940_53f3,
        0x9101_03ff,
        0xa8c1_7bfd,
        0xd65f_03c0,
    ];
    assert_eq!(plan.prologue, expected_prologue);
    assert_eq!(plan.epilogue, expected_epilogue);
}

#[test]
fn a_spill_offset_is_translated_from_fp_to_sp() {
    let plan = plan_frame(32, &[19, 20]).unwrap();
    // A slot at fp-8 sits above the 16-byte save area.
    assert_eq!(plan.spill_offset(-8, 8), Ok(40));
    assert_eq!(plan.spill_offset(-32, 8), Ok(16));
    // Below the saves, past the frame, or a positive fp offset is refused.
    assert_eq!(plan.spill_offset(-48, 8), Err(FrameError::SpillOffset(-48)));
    assert_eq!(plan.spill_offset(-40, 8), Err(FrameError::SpillOffset(-40)));
    assert_eq!(plan.spill_offset(8, 8), Err(FrameError::SpillOffset(8)));
}

#[test]
fn a_large_frame_materializes_its_size_in_the_scratch_register() {
    let plan = plan_frame(4096, &[]).unwrap();
    assert_eq!(plan.frame_size, 4096);
    // sub sp, sp, #4096 cannot use imm12, so x16 carries the value.
    let tail = &plan.prologue[2..];
    assert_eq!(
        tail,
        [movz(16, 0x1000, 0, 8).unwrap(), sub_sp_from(16).unwrap()]
    );
    assert_eq!(
        plan.epilogue,
        [
            movz(16, 0x1000, 0, 8).unwrap(),
            add_sp_from(16).unwrap(),
            ldp_fp_lr_postindex().unwrap(),
            RET
        ]
    );
}

#[test]
fn frame_inputs_are_checked() {
    assert_eq!(plan_frame(8, &[]), Err(FrameError::Alignment(8)));
    assert_eq!(plan_frame(16, &[0]), Err(FrameError::SaveRegister(0)));
    assert_eq!(
        plan_frame(16, &[19, 19]),
        Err(FrameError::DuplicateSave(19))
    );
    assert_eq!(
        plan_frame(MAX_FRAME_BYTES + 16, &[]),
        Err(FrameError::TooLarge(MAX_FRAME_BYTES + 16))
    );
    assert!(plan_frame(MAX_FRAME_BYTES, &[]).is_ok());
}

#[test]
fn register_sets_do_not_overlap_and_exclude_the_reserved_ones() {
    for register in CALLEE_SAVED_GPR {
        assert!(is_callee_saved_gpr(register));
        assert!(!CALLER_SAVED_GPR.contains(&register));
        assert!(is_allocatable_gpr(register));
    }
    for register in CALLER_SAVED_GPR {
        assert!(!is_callee_saved_gpr(register));
    }
    for register in CALLEE_SAVED_FP {
        assert!(is_callee_saved_fp(register));
        assert!(!CALLER_SAVED_FP.contains(&register));
        assert!(is_allocatable_fp(register));
    }
    for reserved in [SCRATCH0, SCRATCH1, PLATFORM] {
        assert!(!DEFAULT_GP_PALETTE.contains(&reserved));
        assert!(!is_allocatable_gpr(reserved));
    }
    for reserved in [SP, FP, LR] {
        assert!(!DEFAULT_GP_PALETTE.contains(&reserved));
    }
    assert_eq!(DEFAULT_GP_PALETTE.len(), 26);
    assert_eq!(DEFAULT_FP_PALETTE, CALLER_SAVED_FP);
}

fn allocate_with(procedure: &Procedure, options: AllocateOptions) -> Allocated {
    let code = procedure.code();
    let allocation = crate::air::allocate(&code, &options).unwrap();
    let rewrite = crate::air::rewrite_spills(&code, &options, &allocation).unwrap();
    Allocated {
        options,
        allocation,
        rewrite,
    }
}

#[test]
fn lowered_arithmetic_and_control_match_the_assembler_oracle() {
    let a = Tmp::gp(1);
    let b = Tmp::gp(2);
    let c = Tmp::gp(3);
    let d = Tmp::gp(4);
    let procedure = Procedure::new([
        AirBlock::new(
            [
                Op::Add {
                    dst: d,
                    left: a,
                    right: b,
                    width: 8,
                },
                Op::Cmp {
                    left: d,
                    right: c,
                    width: 8,
                },
                Op::BranchCond {
                    condition: Condition::Eq,
                    target: 1,
                },
                Op::MoveImm {
                    dst: d,
                    value: 7,
                    width: 8,
                },
                Op::Branch { target: 2 },
            ],
            [1, 2],
        ),
        AirBlock::new(
            [
                Op::Sub {
                    dst: d,
                    left: a,
                    right: b,
                    width: 8,
                },
                Op::Branch { target: 2 },
            ],
            [2],
        ),
        AirBlock::new([Op::Ret], []),
    ]);
    let mut options = procedure.allocate_options();
    for (tmp, register) in [(a, 0), (b, 1), (c, 2), (d, 3)] {
        options.gp.precolored.insert(tmp, register);
    }
    let allocated = allocate_with(&procedure, options);
    let lowering = lower(&procedure, &allocated).unwrap();
    let expected = [
        0xa9bf_7bfd,
        0x9100_03fd,
        0x8b01_0003,
        0xeb02_007f,
        0x5400_0060,
        0xd280_00e3,
        0x1400_0003,
        0xcb01_0003,
        0x1400_0001,
        0xa8c1_7bfd,
        0xd65f_03c0,
    ];
    assert_eq!(words(&lowering.bytes), expected);
    assert_eq!(lowering.frame.frame_size, 0);
    assert_eq!(lowering.block_offsets, [8, 28, 36]);
    assert_eq!(lowering.block_offset(1), Some(28));
    assert_eq!(lowering.block_offset(3), None);
}

#[test]
fn lowered_memory_and_floating_point_match_the_assembler_oracle() {
    let base = Tmp::gp(1);
    let value = Tmp::gp(2);
    let d0 = Tmp::fp(1);
    let d1 = Tmp::fp(2);
    let d2 = Tmp::fp(3);
    let d3 = Tmp::fp(4);
    let d4 = Tmp::fp(5);
    let d5 = Tmp::fp(6);
    let d6 = Tmp::fp(7);
    let d7 = Tmp::fp(8);
    let x3 = Tmp::gp(3);
    let procedure = Procedure::new([AirBlock::new(
        [
            Op::Load {
                dst: value,
                base,
                offset: 8,
                width: 8,
            },
            Op::Store {
                source: value,
                base,
                offset: 8,
                width: 8,
            },
            Op::LoadDouble {
                dst: d0,
                base,
                offset: 16,
            },
            Op::StoreDouble {
                source: d0,
                base,
                offset: 16,
            },
            Op::FAdd {
                dst: d0,
                left: d1,
                right: d2,
            },
            Op::FSub {
                dst: d3,
                left: d4,
                right: d5,
            },
            Op::FMove {
                dst: d6,
                source: d0,
            },
            Op::FMoveFromGpr {
                dst: d7,
                source: value,
            },
            Op::FMoveToGpr {
                dst: x3,
                source: d6,
            },
            Op::Ret,
        ],
        [],
    )]);
    let mut options = procedure.allocate_options();
    for (tmp, register) in [
        (base, 1),
        (value, 0),
        (d0, 0),
        (d1, 1),
        (d2, 2),
        (d3, 3),
        (d4, 4),
        (d5, 5),
        (d6, 6),
        (d7, 7),
        (x3, 3),
    ] {
        match tmp.bank {
            Bank::Gp => {
                options.gp.precolored.insert(tmp, register);
            }
            Bank::Fp => {
                options.fp.precolored.insert(tmp, register);
            }
        }
    }
    let allocated = allocate_with(&procedure, options);
    let lowering = lower(&procedure, &allocated).unwrap();
    let expected = [
        0xa9bf_7bfd,
        0x9100_03fd,
        0xf940_0420,
        0xf900_0420,
        0xfd40_0820,
        0xfd00_0820,
        0x1e62_2820,
        0x1e65_3883,
        0x1e60_4006,
        0x9e67_0007,
        0x9e66_00c3,
        0xa8c1_7bfd,
        0xd65f_03c0,
    ];
    assert_eq!(words(&lowering.bytes), expected);
}

#[test]
fn lowering_refuses_missing_returns_and_bad_targets() {
    let t = Tmp::gp(1);
    let missing = Procedure::new([AirBlock::new(
        [Op::MoveImm {
            dst: t,
            value: 1,
            width: 8,
        }],
        [],
    )]);
    let mut options = missing.allocate_options();
    options.gp.precolored.insert(t, 0);
    let allocated = allocate_with(&missing, options);
    assert_eq!(
        lower(&missing, &allocated),
        Err(LowerError::MissingReturn { block: 0 })
    );

    let bad = Procedure::new([AirBlock::new([Op::Branch { target: 3 }, Op::Ret], [])]);
    let options = bad.allocate_options();
    let allocated = allocate_with(&bad, options);
    assert_eq!(lower(&bad, &allocated), Err(LowerError::Block(3)));

    let early = Procedure::new([AirBlock::new([Op::Ret, Op::Branch { target: 0 }], [0])]);
    let options = early.allocate_options();
    let allocated = allocate_with(&early, options);
    assert_eq!(
        lower(&early, &allocated),
        Err(LowerError::RetNotLast { block: 0 })
    );
}

#[test]
fn a_spilled_operand_is_filled_and_stored_through_the_frame() {
    let t1 = Tmp::gp(1);
    let t2 = Tmp::gp(2);
    let t3 = Tmp::gp(3);
    let procedure = Procedure::new([AirBlock::new(
        [
            Op::MoveImm {
                dst: t3,
                value: 3,
                width: 8,
            },
            Op::MoveImm {
                dst: t1,
                value: 1,
                width: 8,
            },
            Op::MoveImm {
                dst: t2,
                value: 2,
                width: 8,
            },
            Op::Add {
                dst: t1,
                left: t1,
                right: t2,
                width: 8,
            },
            Op::Add {
                dst: t1,
                left: t1,
                right: t3,
                width: 8,
            },
            Op::Ret,
        ],
        [],
    )]);
    let mut options = procedure.allocate_options();
    options.gp.palette = vec![5];
    options.gp.precolored.insert(t1, 4);
    options.gp.precolored.insert(t2, 5);
    let allocated = allocate_with(&procedure, options);
    assert_eq!(allocated.allocation.gp.coloring.register(t1), Some(4));
    assert_eq!(allocated.allocation.gp.coloring.register(t2), Some(5));
    assert!(allocated.allocation.gp.coloring.spilled(t3));
    let lowering = lower(&procedure, &allocated).unwrap();
    let expected = [
        0xa9bf_7bfd,
        0x9100_03fd,
        0xd100_43ff,
        0xd280_0065,
        0xf900_07e5,
        0xd280_0024,
        0xd280_0045,
        0x8b05_0084,
        0xf940_07e5,
        0x8b05_0084,
        0x9100_43ff,
        0xa8c1_7bfd,
        0xd65f_03c0,
    ];
    assert_eq!(words(&lowering.bytes), expected);
    assert_eq!(lowering.frame.frame_size, 16);
    assert_eq!(lowering.metrics.spills, 1);
    assert_eq!(lowering.metrics.words, lowering.bytes.len() / 4);
    assert_eq!(lowering.metrics.call_stack_bytes, 0);
}

#[test]
fn a_callee_saved_general_register_is_saved_once() {
    let t = Tmp::gp(1);
    let procedure = Procedure::new([AirBlock::new(
        [
            Op::MoveImm {
                dst: t,
                value: 5,
                width: 8,
            },
            Op::Ret,
        ],
        [],
    )]);
    let mut options = procedure.allocate_options();
    options.gp.precolored.insert(t, 19);
    let allocated = allocate_with(&procedure, options);
    let lowering = lower(&procedure, &allocated).unwrap();
    let expected = [
        0xa9bf_7bfd,
        0x9100_03fd,
        0xd100_43ff,
        0xf900_03f3,
        0xd280_00b3,
        0xf940_03f3,
        0x9100_43ff,
        0xa8c1_7bfd,
        0xd65f_03c0,
    ];
    assert_eq!(words(&lowering.bytes), expected);
    assert_eq!(lowering.frame.save_area, 16);
    assert_eq!(lowering.frame.saves.len(), 1);
    assert_eq!(lowering.frame.saves[0].register, 19);
}

#[test]
fn a_callee_saved_vector_pair_is_saved_once() {
    let d8 = Tmp::fp(1);
    let d9 = Tmp::fp(2);
    let procedure = Procedure::new([AirBlock::new(
        [
            Op::FMove {
                dst: d8,
                source: d9,
            },
            Op::Ret,
        ],
        [],
    )]);
    let mut options = procedure.allocate_options();
    options.fp.precolored.insert(d8, 8);
    options.fp.precolored.insert(d9, 9);
    let allocated = allocate_with(&procedure, options);
    let lowering = lower(&procedure, &allocated).unwrap();
    let expected = [
        0xa9bf_7bfd,
        0x9100_03fd,
        0xd100_43ff,
        0x6d00_27e8,
        0x1e60_4128,
        0x6d40_27e8,
        0x9100_43ff,
        0xa8c1_7bfd,
        0xd65f_03c0,
    ];
    assert_eq!(words(&lowering.bytes), expected);
    assert_eq!(lowering.frame.saves.len(), 2);
    assert_eq!(lowering.frame.saves[0].bank, Bank::Fp);
}

#[test]
fn an_abi_call_sequence_matches_the_assembler_oracle() {
    let plan = CallPlan {
        callee: Tmp::gp(3),
        args: vec![
            CallArg::gp(Tmp::gp(1), 0),
            CallArg::imm(7, 2),
            CallArg::fp(Tmp::fp(1), 0),
        ],
        result: CallResult::Both {
            gp_dst: Tmp::gp(4),
            gp_from: 0,
            fp_dst: Tmp::fp(5),
            fp_from: 0,
        },
    };
    let expected = [
        0xaa01_03e0,
        0xd280_00e2,
        0x1e60_4020,
        0xd63f_0060,
        0xaa00_03e4,
        0x1e60_4005,
    ];
    assert_eq!(words(&lower_call(&plan).unwrap()), expected);
}

#[test]
fn a_call_sequence_checks_places_banks_and_the_callee() {
    let mut plan = CallPlan::new(Tmp::gp(3));
    plan.args.push(CallArg::gp(Tmp::gp(1), 0));
    plan.args.push(CallArg::gp(Tmp::gp(2), 0));
    assert_eq!(
        lower_call(&plan),
        Err(CallError::DuplicatePlace(ArgPlace::Gp(0)))
    );

    plan.args = vec![CallArg::gp(Tmp::gp(1), 8)];
    assert_eq!(lower_call(&plan), Err(CallError::Place(ArgPlace::Gp(8))));

    plan.args = vec![CallArg::fp(Tmp::gp(1), 0)];
    assert_eq!(
        lower_call(&plan),
        Err(CallError::Bank {
            place: ArgPlace::Fp(0),
            tmp: Tmp::gp(1)
        })
    );

    plan.args = vec![CallArg::fp(Tmp::fp(1), 8)];
    assert_eq!(lower_call(&plan), Err(CallError::Place(ArgPlace::Fp(8))));

    plan.args.clear();
    plan.callee = Tmp::fp(3);
    assert_eq!(lower_call(&plan), Err(CallError::Callee(3)));

    plan.callee = Tmp::gp(31);
    assert_eq!(
        lower_call(&plan),
        Err(CallError::Register {
            bank: Bank::Gp,
            register: 31
        })
    );

    plan.callee = Tmp::gp(3);
    plan.args = (0..17)
        .map(|index| CallArg::gp(Tmp::gp(index + 1), index % 8))
        .collect();
    assert_eq!(lower_call(&plan), Err(CallError::TooManyArgs(17)));
}

#[test]
fn a_call_sequence_rejects_a_clobbered_source_register() {
    let mut plan = CallPlan::new(Tmp::gp(3));
    plan.args = vec![CallArg::gp(Tmp::gp(1), 0), CallArg::gp(Tmp::gp(0), 1)];
    assert_eq!(
        lower_call(&plan),
        Err(CallError::ClobberedSource {
            bank: Bank::Gp,
            register: 1
        })
    );
    // An immediate destination also replaces the register for a later source.
    plan.args = vec![CallArg::imm(7, 0), CallArg::gp(Tmp::gp(0), 1)];
    assert_eq!(
        lower_call(&plan),
        Err(CallError::ClobberedSource {
            bank: Bank::Gp,
            register: 0
        })
    );
    // A source that already sits in its own place needs no move and is fine.
    plan.args = vec![CallArg::gp(Tmp::gp(0), 0)];
    assert_eq!(lower_call(&plan).unwrap().len(), 4);

    plan.args = vec![CallArg {
        value: CallValue::Imm(7),
        place: ArgPlace::Fp(0),
    }];
    assert_eq!(
        lower_call(&plan),
        Err(CallError::ImmediatePlace(ArgPlace::Fp(0)))
    );
}

fn evaluate_gp(bytes: &[u8], target: u8) -> u64 {
    // A bounded decoder/evaluator for the straight-line forms in the tests.
    let mut registers = [0u64; 31];
    for word in words(bytes) {
        if word == RET {
            break;
        }
        if word & 0xff80_0000 == 0xd280_0000 {
            let half = (word >> 21) & 3;
            let imm = u64::from((word >> 5) & 0xffff);
            let rd = (word & 31) as usize;
            registers[rd] = imm << (half * 16);
        } else if word & 0xff80_0000 == 0xf280_0000 {
            let half = (word >> 21) & 3;
            let imm = u64::from((word >> 5) & 0xffff);
            let rd = (word & 31) as usize;
            let mask = 0xffffu64 << (half * 16);
            registers[rd] = (registers[rd] & !mask) | (imm << (half * 16));
        } else if word & 0x7f20_0000 == 0x0b00_0000 {
            let rm = ((word >> 16) & 31) as usize;
            let rn = ((word >> 5) & 31) as usize;
            let rd = (word & 31) as usize;
            registers[rd] = registers[rn].wrapping_add(registers[rm]);
        } else if word & 0x7f20_0000 == 0x4b00_0000 {
            let rm = ((word >> 16) & 31) as usize;
            let rn = ((word >> 5) & 31) as usize;
            let rd = (word & 31) as usize;
            registers[rd] = registers[rn].wrapping_sub(registers[rm]);
        } else if word & 0x7f80_0000 == 0x5300_0000 {
            let imms = (word >> 10) & 63;
            let immr = (word >> 16) & 63;
            let rn = ((word >> 5) & 31) as usize;
            let rd = (word & 31) as usize;
            if imms != 63 {
                let shift = 63 - imms;
                registers[rd] = registers[rn] << shift;
            } else {
                registers[rd] = registers[rn] >> immr;
            }
        }
    }
    registers[target as usize]
}

#[test]
fn a_lowered_straight_line_program_evaluates_to_the_expected_value() {
    let value = Tmp::gp(1);
    let other = Tmp::gp(2);
    let procedure = Procedure::new([AirBlock::new(
        [
            Op::MoveImm {
                dst: value,
                value: 5,
                width: 8,
            },
            Op::MoveImm {
                dst: other,
                value: 3,
                width: 8,
            },
            Op::Add {
                dst: value,
                left: value,
                right: other,
                width: 8,
            },
            Op::Lsl {
                dst: value,
                source: value,
                shift: 2,
                width: 8,
            },
            Op::Sub {
                dst: value,
                left: value,
                right: other,
                width: 8,
            },
            Op::Ret,
        ],
        [],
    )]);
    let mut options = procedure.allocate_options();
    options.gp.precolored.insert(value, 0);
    options.gp.precolored.insert(other, 1);
    let allocated = allocate_with(&procedure, options);
    let lowering = lower(&procedure, &allocated).unwrap();
    assert_eq!(evaluate_gp(&lowering.bytes, 0), 29);
}

#[test]
fn extended_instruction_words_match_the_assembler_oracle() {
    let cases: &[(u32, &str)] = &[
        (mul_reg(0, 1, 2, 8).unwrap(), "mul x0, x1, x2"),
        (mul_reg(3, 4, 5, 4).unwrap(), "mul w3, w4, w5"),
        (sdiv_reg(0, 1, 2, 8).unwrap(), "sdiv x0, x1, x2"),
        (udiv_reg(3, 4, 5, 4).unwrap(), "udiv w3, w4, w5"),
        (neg_reg(0, 1, 8).unwrap(), "neg x0, x1"),
        (neg_reg(2, 3, 4).unwrap(), "neg w2, w3"),
        (mvn_reg(0, 1, 8).unwrap(), "mvn x0, x1"),
        (mvn_reg(2, 3, 4).unwrap(), "mvn w2, w3"),
        (sxtw(0, 1).unwrap(), "sxtw x0, w1"),
        (uxtw(2, 3).unwrap(), "uxtw x2, w3"),
        (
            csel(0, 1, 2, Condition::Eq, 8).unwrap(),
            "csel x0, x1, x2, eq",
        ),
        (
            csel(3, 4, 5, Condition::Ne, 4).unwrap(),
            "csel w3, w4, w5, ne",
        ),
        (fcmp_double(0, 1).unwrap(), "fcmp d0, d1"),
        (fneg_double(0, 1).unwrap(), "fneg d0, d1"),
        (fabs_double(2, 3).unwrap(), "fabs d2, d3"),
        (fsqrt_double(4, 5).unwrap(), "fsqrt d4, d5"),
        (scvtf_double(0, 1, 8).unwrap(), "scvtf d0, x1"),
        (scvtf_double(2, 3, 4).unwrap(), "scvtf d2, w3"),
        (fcvtzs_gpr(0, 1, 8).unwrap(), "fcvtzs x0, d1"),
        (fcvtzs_gpr(2, 3, 4).unwrap(), "fcvtzs w2, d3"),
        (ldr_signed(0, 1, 3, 8, 1).unwrap(), "ldrsb x0, [x1, #3]"),
        (ldr_signed(2, 3, 3, 4, 1).unwrap(), "ldrsb w2, [x3, #3]"),
        (ldr_signed(4, 5, 6, 8, 2).unwrap(), "ldrsh x4, [x5, #6]"),
        (ldr_signed(6, 7, 6, 4, 2).unwrap(), "ldrsh w6, [x7, #6]"),
        (ldr_signed(8, 9, 12, 8, 4).unwrap(), "ldrsw x8, [x9, #12]"),
        (ldur_gpr(0, 1, -8, 8).unwrap(), "ldur x0, [x1, #-8]"),
        (stur_gpr(0, 1, -8, 8).unwrap(), "stur x0, [x1, #-8]"),
    ];
    let expected = [
        0x9b02_7c20,
        0x1b05_7c83,
        0x9ac2_0c20,
        0x1ac5_0883,
        0xcb01_03e0,
        0x4b03_03e2,
        0xaa21_03e0,
        0x2a23_03e2,
        0x9340_7c20,
        0xd340_7c62,
        0x9a82_0020,
        0x1a85_1083,
        0x1e61_2000,
        0x1e61_4020,
        0x1e60_c062,
        0x1e61_c0a4,
        0x9e62_0020,
        0x1e62_0062,
        0x9e78_0020,
        0x1e78_0062,
        0x3980_0c20,
        0x39c0_0c62,
        0x7980_0ca4,
        0x79c0_0ce6,
        0xb980_0d28,
        0xf85f_8020,
        0xf81f_8020,
    ];
    assert_eq!(cases.len(), expected.len());
    for ((word, text), expected) in cases.iter().zip(expected) {
        assert_eq!(*word, expected, "{text}");
    }
}

#[test]
fn signed_and_unscaled_memory_forms_are_checked() {
    assert_eq!(ldr_signed(0, 0, 0, 4, 4), Err(EncodeError::Width(4)));
    assert_eq!(ldr_signed(0, 0, 0, 8, 8), Err(EncodeError::Width(8)));
    assert_eq!(ldr_signed(0, 0, 1, 8, 2), Err(EncodeError::Offset(1)));
    assert_eq!(ldur_gpr(0, 0, 256, 8), Err(EncodeError::Offset(256)));
    assert_eq!(stur_gpr(0, 0, -257, 8), Err(EncodeError::Offset(-257)));
    assert_eq!(ldur_gpr(0, 0, 0, 3), Err(EncodeError::Width(3)));
    assert_eq!(stur_gpr(0, 0, 0, 16), Err(EncodeError::Width(16)));
}

#[test]
fn extended_allocated_operations_match_the_assembler_oracle() {
    let x = |index: u32| Tmp::gp(index);
    let d = |index: u32| Tmp::fp(index);
    let procedure = Procedure::new([AirBlock::new(
        [
            Op::Mul {
                dst: x(0),
                left: x(1),
                right: x(2),
                width: 8,
            },
            Op::SDiv {
                dst: x(3),
                left: x(4),
                right: x(5),
                width: 8,
            },
            Op::UDiv {
                dst: x(6),
                left: x(7),
                right: x(8),
                width: 8,
            },
            Op::Neg {
                dst: x(9),
                source: x(10),
                width: 8,
            },
            Op::Not {
                dst: x(11),
                source: x(12),
                width: 8,
            },
            Op::Sxtw {
                dst: x(13),
                source: x(14),
            },
            Op::Uxtw {
                dst: x(15),
                source: x(14),
            },
            Op::Csel {
                dst: x(0),
                left: x(1),
                right: x(2),
                condition: Condition::Eq,
                width: 8,
            },
            Op::AddImm {
                dst: x(3),
                source: x(4),
                value: 16,
                width: 8,
            },
            Op::SubImm {
                dst: x(5),
                source: x(6),
                value: 16,
                width: 8,
            },
            Op::CmpImm {
                left: x(7),
                value: 16,
                width: 8,
            },
            Op::LoadSigned {
                dst: x(8),
                base: x(9),
                offset: 3,
                width: 8,
                source_width: 1,
            },
            Op::LoadUnscaled {
                dst: x(10),
                base: x(11),
                offset: -8,
                width: 8,
            },
            Op::StoreUnscaled {
                source: x(10),
                base: x(11),
                offset: -8,
                width: 8,
            },
            Op::FCmp {
                left: d(0),
                right: d(1),
            },
            Op::FNeg {
                dst: d(2),
                source: d(3),
            },
            Op::FAbs {
                dst: d(4),
                source: d(5),
            },
            Op::FSqrt {
                dst: d(6),
                source: d(7),
            },
            Op::Scvtf {
                dst: d(0),
                source: x(12),
                width: 8,
            },
            Op::Fcvtzs {
                dst: x(13),
                source: d(1),
                width: 8,
            },
            Op::Ret,
        ],
        [],
    )]);
    let mut options = procedure.allocate_options();
    for index in 0..16 {
        options.gp.precolored.insert(x(index), index);
    }
    for index in 0..8 {
        options.fp.precolored.insert(d(index), index);
    }
    let allocated = allocate_with(&procedure, options);
    let lowering = lower(&procedure, &allocated).unwrap();
    let expected = [
        0xa9bf_7bfd,
        0x9100_03fd,
        0x9b02_7c20,
        0x9ac5_0c83,
        0x9ac8_08e6,
        0xcb0a_03e9,
        0xaa2c_03eb,
        0x9340_7dcd,
        0xd340_7dcf,
        0x9a82_0020,
        0x9100_4083,
        0xd100_40c5,
        0xf100_40ff,
        0x3980_0d28,
        0xf85f_816a,
        0xf81f_816a,
        0x1e61_2000,
        0x1e61_4062,
        0x1e60_c0a4,
        0x1e61_c0e6,
        0x9e62_0180,
        0x9e78_002d,
        0xa8c1_7bfd,
        0xd65f_03c0,
    ];
    assert_eq!(words(&lowering.bytes), expected);
}

#[test]
fn the_default_arm64_budgets_validate_and_allocate() {
    let t = Tmp::gp(1);
    let procedure = Procedure::new([AirBlock::new(
        [
            Op::MoveImm {
                dst: t,
                value: 1,
                width: 8,
            },
            Op::Ret,
        ],
        [],
    )]);
    let options = options(&procedure);
    assert!(validate_options(&options).is_ok());
    let allocated = procedure.allocate().unwrap();
    assert_eq!(allocated.options, options);
    assert!(allocated.allocation.gp.coloring.register(t).is_some());
}

#[test]
fn allocation_rejects_registers_the_backend_cannot_name() {
    let t = Tmp::gp(1);
    let procedure = Procedure::new([AirBlock::new(
        [
            Op::MoveImm {
                dst: t,
                value: 1,
                width: 8,
            },
            Op::Ret,
        ],
        [],
    )]);
    let mut options = options(&procedure);
    options.gp.palette = vec![16];
    assert_eq!(
        validate_options(&options),
        Err(LowerError::Register {
            bank: Bank::Gp,
            register: 16
        })
    );
    options.gp.palette = vec![0];
    options.gp.precolored.insert(t, 18);
    assert_eq!(
        validate_options(&options),
        Err(LowerError::Register {
            bank: Bank::Gp,
            register: 18
        })
    );
    options.gp.precolored.clear();
    options.fp.palette = vec![32];
    assert_eq!(
        validate_options(&options),
        Err(LowerError::Register {
            bank: Bank::Fp,
            register: 32
        })
    );
}

#[test]
fn lowering_reports_unsupported_widths_and_bad_block_targets() {
    let base = Tmp::gp(1);
    let dst = Tmp::gp(2);
    let bad_width = Procedure::new([AirBlock::new(
        [
            Op::Load {
                dst,
                base,
                offset: 0,
                width: 3,
            },
            Op::Ret,
        ],
        [],
    )]);
    let mut options = bad_width.allocate_options();
    options.gp.precolored.insert(base, 0);
    options.gp.precolored.insert(dst, 1);
    let allocated = allocate_with(&bad_width, options);
    assert_eq!(
        lower(&bad_width, &allocated),
        Err(LowerError::Encode(EncodeError::Width(3)))
    );

    let bad_target = Procedure::new([AirBlock::new(
        [
            Op::BranchZero {
                value: base,
                width: 8,
                non_zero: false,
                target: 9,
            },
            Op::Ret,
        ],
        [],
    )]);
    let mut options = bad_target.allocate_options();
    options.gp.precolored.insert(base, 0);
    let allocated = allocate_with(&bad_target, options);
    assert_eq!(lower(&bad_target, &allocated), Err(LowerError::Block(9)));
}

#[test]
fn a_register_cycle_is_broken_through_the_scratch() {
    let a = Tmp::gp(0);
    let b = Tmp::gp(1);
    let scratch = Tmp::gp(2);
    let shuffle = plan_shuffle(
        &[
            ParallelCopy {
                src: ShuffleLoc::reg(a),
                dst: ShuffleLoc::reg(b),
                width: 8,
            },
            ParallelCopy {
                src: ShuffleLoc::reg(b),
                dst: ShuffleLoc::reg(a),
                width: 8,
            },
        ],
        &ShuffleScratch {
            gp: vec![scratch],
            ..ShuffleScratch::default()
        },
    )
    .unwrap();
    assert!(shuffle.steps.iter().any(|step| step.kind == StepKind::Save));
    assert!(
        shuffle
            .steps
            .iter()
            .any(|step| step.kind == StepKind::Restore)
    );
    let moves = SpillMoves {
        transfers: Vec::new(),
        shuffle,
    };
    let frame = plan_frame(0, &[]).unwrap();
    let mut asm = Assembler::new();
    emit_moves(&mut asm, &moves, &frame).unwrap();
    let expected = [
        0xaa00_03e2, // mov x2, x0
        0xaa01_03e0, // mov x0, x1
        0xaa02_03e1, // mov x1, x2
    ];
    assert_eq!(words(&asm.finish().unwrap()), expected);
}

#[test]
fn an_edge_cycle_is_broken_before_the_branch() {
    let a = Tmp::gp(1);
    let b = Tmp::gp(2);
    let procedure = Procedure::new([
        AirBlock::with_edges(
            [
                Op::MoveImm {
                    dst: a,
                    value: 1,
                    width: 8,
                },
                Op::MoveImm {
                    dst: b,
                    value: 2,
                    width: 8,
                },
                Op::Branch { target: 1 },
            ],
            [(1, vec![EdgeMove::new(a, b, 8), EdgeMove::new(b, a, 8)])],
        ),
        AirBlock::new(
            [
                Op::Add {
                    dst: a,
                    left: a,
                    right: b,
                    width: 8,
                },
                Op::Ret,
            ],
            [],
        ),
    ]);
    let mut options = procedure.allocate_options();
    options.gp.precolored.insert(a, 0);
    options.gp.precolored.insert(b, 1);
    let allocated = allocate_with(&procedure, options);
    let lowering = lower(&procedure, &allocated).unwrap();
    let expected = [
        0xa9bf_7bfd,
        0x9100_03fd,
        0xd280_0020,
        0xd280_0041,
        0xaa00_03e2,
        0xaa01_03e0,
        0xaa02_03e1,
        0x1400_0001,
        0x8b01_0000,
        0xa8c1_7bfd,
        0xd65f_03c0,
    ];
    assert_eq!(words(&lowering.bytes), expected);
}

#[test]
fn an_edge_move_can_load_a_spilled_source() {
    let t1 = Tmp::gp(1);
    let t2 = Tmp::gp(2);
    let t3 = Tmp::gp(3);
    let d = Tmp::gp(4);
    let procedure = Procedure::new([
        AirBlock::with_edges(
            [
                Op::MoveImm {
                    dst: t3,
                    value: 3,
                    width: 8,
                },
                Op::MoveImm {
                    dst: t1,
                    value: 1,
                    width: 8,
                },
                Op::MoveImm {
                    dst: t2,
                    value: 2,
                    width: 8,
                },
                Op::Add {
                    dst: t1,
                    left: t1,
                    right: t2,
                    width: 8,
                },
                Op::Add {
                    dst: t1,
                    left: t1,
                    right: t3,
                    width: 8,
                },
                Op::Branch { target: 1 },
            ],
            [(1, vec![EdgeMove::new(t3, d, 8)])],
        ),
        AirBlock::new(
            [
                Op::Add {
                    dst: d,
                    left: d,
                    right: t1,
                    width: 8,
                },
                Op::Ret,
            ],
            [],
        ),
    ]);
    let mut options = procedure.allocate_options();
    options.gp.palette = vec![5];
    options.gp.precolored.insert(t1, 4);
    options.gp.precolored.insert(t2, 5);
    options.gp.precolored.insert(d, 6);
    let allocated = allocate_with(&procedure, options);
    assert!(allocated.allocation.gp.coloring.spilled(t3));
    let lowering = lower(&procedure, &allocated).unwrap();
    let expected = [
        0xa9bf_7bfd,
        0x9100_03fd,
        0xd100_43ff,
        0xd280_0065,
        0xf900_07e5,
        0xd280_0024,
        0xd280_0045,
        0x8b05_0084,
        0xf940_07e5,
        0x8b05_0084,
        0xf940_07e6,
        0x1400_0001,
        0x8b04_00c6,
        0x9100_43ff,
        0xa8c1_7bfd,
        0xd65f_03c0,
    ];
    assert_eq!(words(&lowering.bytes), expected);
    assert_eq!(lowering.frame.frame_size, 16);
}

#[test]
fn an_edge_scratch_that_is_callee_saved_is_preserved() {
    let a = Tmp::gp(1);
    let b = Tmp::gp(2);
    let procedure = Procedure::new([
        AirBlock::with_edges(
            [
                Op::MoveImm {
                    dst: a,
                    value: 1,
                    width: 8,
                },
                Op::MoveImm {
                    dst: b,
                    value: 2,
                    width: 8,
                },
                Op::Branch { target: 1 },
            ],
            [(1, vec![EdgeMove::new(a, b, 8), EdgeMove::new(b, a, 8)])],
        ),
        AirBlock::new(
            [
                Op::Add {
                    dst: a,
                    left: a,
                    right: b,
                    width: 8,
                },
                Op::Ret,
            ],
            [],
        ),
    ]);
    let mut options = procedure.allocate_options();
    options.gp.palette = vec![19, 20];
    options.gp.precolored.insert(a, 0);
    options.gp.precolored.insert(b, 1);
    let allocated = allocate_with(&procedure, options);
    let lowering = lower(&procedure, &allocated).unwrap();
    let expected = [
        0xa9bf_7bfd,
        0x9100_03fd,
        0xd100_43ff,
        0xf900_03f3,
        0xd280_0020,
        0xd280_0041,
        0xaa00_03f3,
        0xaa01_03e0,
        0xaa13_03e1,
        0x1400_0001,
        0x8b01_0000,
        0xf940_03f3,
        0x9100_43ff,
        0xa8c1_7bfd,
        0xd65f_03c0,
    ];
    assert_eq!(words(&lowering.bytes), expected);
    assert!(lowering.frame.saves.iter().any(|save| save.register == 19));
}

#[test]
fn edge_moves_on_a_conditional_edge_are_refused() {
    let t = Tmp::gp(1);
    let procedure = Procedure::new([
        AirBlock::with_edges(
            [
                Op::MoveImm {
                    dst: t,
                    value: 1,
                    width: 8,
                },
                Op::BranchCond {
                    condition: Condition::Eq,
                    target: 1,
                },
                Op::Branch { target: 2 },
            ],
            [(1, vec![EdgeMove::new(t, t, 8)]), (2, Vec::new())],
        ),
        AirBlock::new([Op::Ret], []),
        AirBlock::new([Op::Ret], []),
    ]);
    let mut options = procedure.allocate_options();
    options.gp.precolored.insert(t, 0);
    let allocated = allocate_with(&procedure, options);
    assert_eq!(
        lower(&procedure, &allocated),
        Err(LowerError::EdgeShape { block: 0 })
    );
}

#[test]
fn an_edge_move_duplicate_destination_is_refused() {
    let a = Tmp::gp(1);
    let b = Tmp::gp(2);
    let c = Tmp::gp(3);
    let procedure = Procedure::new([
        AirBlock::with_edges(
            [
                Op::MoveImm {
                    dst: a,
                    value: 1,
                    width: 8,
                },
                Op::MoveImm {
                    dst: b,
                    value: 2,
                    width: 8,
                },
                Op::MoveImm {
                    dst: c,
                    value: 3,
                    width: 8,
                },
                Op::Branch { target: 1 },
            ],
            [(1, vec![EdgeMove::new(a, b, 8), EdgeMove::new(c, b, 8)])],
        ),
        AirBlock::new(
            [
                Op::Add {
                    dst: a,
                    left: a,
                    right: b,
                    width: 8,
                },
                Op::Ret,
            ],
            [],
        ),
    ]);
    let mut options = procedure.allocate_options();
    options.gp.precolored.insert(a, 0);
    options.gp.precolored.insert(b, 1);
    options.gp.precolored.insert(c, 2);
    let allocated = allocate_with(&procedure, options);
    assert!(matches!(
        lower(&procedure, &allocated),
        Err(LowerError::Edge(EdgeError::Shuffle(
            crate::air::ShuffleError::DuplicateDestination { .. }
        )))
    ));
}

fn run_to_ret(bytes: &[u8]) -> Machine {
    let mut machine = Machine::new(0x1000);
    let stop = machine.run(bytes, 0, 500).unwrap();
    assert_eq!(stop, Stop::Ret);
    machine
}

#[test]
fn the_decoder_runs_a_spilled_procedure_to_the_expected_registers() {
    let t1 = Tmp::gp(1);
    let t2 = Tmp::gp(2);
    let t3 = Tmp::gp(3);
    let procedure = Procedure::new([AirBlock::new(
        [
            Op::MoveImm {
                dst: t3,
                value: 3,
                width: 8,
            },
            Op::MoveImm {
                dst: t1,
                value: 1,
                width: 8,
            },
            Op::MoveImm {
                dst: t2,
                value: 2,
                width: 8,
            },
            Op::Add {
                dst: t1,
                left: t1,
                right: t2,
                width: 8,
            },
            Op::Add {
                dst: t1,
                left: t1,
                right: t3,
                width: 8,
            },
            Op::Ret,
        ],
        [],
    )]);
    let mut options = procedure.allocate_options();
    options.gp.palette = vec![5];
    options.gp.precolored.insert(t1, 4);
    options.gp.precolored.insert(t2, 5);
    let allocated = allocate_with(&procedure, options);
    let lowering = lower(&procedure, &allocated).unwrap();
    assert!(decode(&lowering.bytes).is_ok());
    let machine = run_to_ret(&lowering.bytes);
    assert_eq!(machine.gp[4], 6);
}

#[test]
fn the_decoder_runs_an_edge_cycle_and_restores_a_saved_scratch() {
    let a = Tmp::gp(1);
    let b = Tmp::gp(2);
    let procedure = Procedure::new([
        AirBlock::with_edges(
            [
                Op::MoveImm {
                    dst: a,
                    value: 1,
                    width: 8,
                },
                Op::MoveImm {
                    dst: b,
                    value: 2,
                    width: 8,
                },
                Op::Branch { target: 1 },
            ],
            [(1, vec![EdgeMove::new(a, b, 8), EdgeMove::new(b, a, 8)])],
        ),
        AirBlock::new(
            [
                Op::Add {
                    dst: a,
                    left: a,
                    right: b,
                    width: 8,
                },
                Op::Ret,
            ],
            [],
        ),
    ]);
    let mut options = procedure.allocate_options();
    options.gp.palette = vec![19, 20];
    options.gp.precolored.insert(a, 0);
    options.gp.precolored.insert(b, 1);
    let allocated = allocate_with(&procedure, options);
    let lowering = lower(&procedure, &allocated).unwrap();
    let mut machine = Machine::new(0x1000);
    machine.gp[19] = 0x55;
    let stop = machine.run(&lowering.bytes, 0, 500).unwrap();
    assert_eq!(stop, Stop::Ret);
    assert_eq!(machine.gp[0], 3);
    assert_eq!(machine.gp[19], 0x55);
}

#[test]
fn the_decoder_runs_a_spilled_edge_source() {
    let t1 = Tmp::gp(1);
    let t2 = Tmp::gp(2);
    let t3 = Tmp::gp(3);
    let d = Tmp::gp(4);
    let procedure = Procedure::new([
        AirBlock::with_edges(
            [
                Op::MoveImm {
                    dst: t3,
                    value: 3,
                    width: 8,
                },
                Op::MoveImm {
                    dst: t1,
                    value: 1,
                    width: 8,
                },
                Op::MoveImm {
                    dst: t2,
                    value: 2,
                    width: 8,
                },
                Op::Add {
                    dst: t1,
                    left: t1,
                    right: t2,
                    width: 8,
                },
                Op::Add {
                    dst: t1,
                    left: t1,
                    right: t3,
                    width: 8,
                },
                Op::Branch { target: 1 },
            ],
            [(1, vec![EdgeMove::new(t3, d, 8)])],
        ),
        AirBlock::new(
            [
                Op::Add {
                    dst: d,
                    left: d,
                    right: t1,
                    width: 8,
                },
                Op::Ret,
            ],
            [],
        ),
    ]);
    let mut options = procedure.allocate_options();
    options.gp.palette = vec![5];
    options.gp.precolored.insert(t1, 4);
    options.gp.precolored.insert(t2, 5);
    options.gp.precolored.insert(d, 6);
    let allocated = allocate_with(&procedure, options);
    let lowering = lower(&procedure, &allocated).unwrap();
    let machine = run_to_ret(&lowering.bytes);
    assert_eq!(machine.gp[6], 9);
}

#[test]
fn the_decoder_runs_a_call_and_preserves_a_callee_saved_register() {
    let plan = CallPlan {
        callee: Tmp::gp(3),
        args: vec![
            CallArg::gp(Tmp::gp(1), 0),
            CallArg::imm(7, 2),
            CallArg::fp(Tmp::fp(1), 0),
        ],
        result: CallResult::Both {
            gp_dst: Tmp::gp(4),
            gp_from: 0,
            fp_dst: Tmp::fp(5),
            fp_from: 0,
        },
    };
    let mut bytes = lower_call(&plan).unwrap();
    bytes.extend_from_slice(&RET.to_le_bytes());
    assert!(decode(&bytes).is_ok());
    let mut machine = Machine::new(0x1000);
    machine.gp[1] = 11;
    machine.gp[3] = 0x2000;
    machine.gp[19] = 0x55;
    machine.fp[1] = 2.5f64.to_bits();
    let stop = machine.run(&bytes, 0, 100).unwrap();
    assert_eq!(
        stop,
        Stop::Call {
            register: 3,
            target: 0x2000
        }
    );
    assert_eq!(machine.gp[0], 11);
    assert_eq!(machine.gp[2], 7);
    assert_eq!(machine.fp[0], 2.5f64.to_bits());
    machine.gp[0] = 42;
    machine.fp[0] = 9.5f64.to_bits();
    let stop = machine.run(&bytes, machine.pc, 100).unwrap();
    assert_eq!(stop, Stop::Ret);
    assert_eq!(machine.gp[4], 42);
    assert_eq!(machine.fp[5], 9.5f64.to_bits());
    assert_eq!(machine.gp[19], 0x55);
}

#[test]
fn the_decoder_runs_integer_and_double_effects() {
    let a = Tmp::gp(1);
    let b = Tmp::gp(2);
    let c = Tmp::gp(3);
    let d0 = Tmp::fp(1);
    let d1 = Tmp::fp(2);
    let d2 = Tmp::fp(3);
    let d3 = Tmp::fp(4);
    let procedure = Procedure::new([AirBlock::new(
        [
            Op::MoveImm {
                dst: a,
                value: 6,
                width: 8,
            },
            Op::MoveImm {
                dst: b,
                value: 3,
                width: 8,
            },
            Op::Mul {
                dst: c,
                left: a,
                right: b,
                width: 8,
            },
            Op::SDiv {
                dst: a,
                left: c,
                right: b,
                width: 8,
            },
            Op::Neg {
                dst: b,
                source: a,
                width: 8,
            },
            Op::Not {
                dst: c,
                source: b,
                width: 8,
            },
            Op::Lsl {
                dst: a,
                source: c,
                shift: 2,
                width: 8,
            },
            Op::Lsr {
                dst: a,
                source: a,
                shift: 1,
                width: 8,
            },
            Op::Asr {
                dst: c,
                source: a,
                shift: 1,
                width: 8,
            },
            Op::FAdd {
                dst: d2,
                left: d0,
                right: d1,
            },
            Op::FNeg {
                dst: d0,
                source: d2,
            },
            Op::FAbs {
                dst: d1,
                source: d0,
            },
            Op::FSqrt {
                dst: d2,
                source: d1,
            },
            Op::Scvtf {
                dst: d3,
                source: a,
                width: 8,
            },
            Op::Fcvtzs {
                dst: b,
                source: d3,
                width: 8,
            },
            Op::Ret,
        ],
        [],
    )]);
    let mut options = procedure.allocate_options();
    for (tmp, register) in [(a, 0), (b, 1), (c, 2)] {
        options.gp.precolored.insert(tmp, register);
    }
    for (tmp, register) in [(d0, 0), (d1, 1), (d2, 2), (d3, 3)] {
        options.fp.precolored.insert(tmp, register);
    }
    let allocated = allocate_with(&procedure, options);
    let lowering = lower(&procedure, &allocated).unwrap();
    let mut machine = Machine::new(0x1000);
    machine.fp[0] = 3.0f64.to_bits();
    machine.fp[1] = 4.0f64.to_bits();
    let stop = machine.run(&lowering.bytes, 0, 500).unwrap();
    assert_eq!(stop, Stop::Ret);
    assert_eq!(machine.gp[0], 10);
    assert_eq!(machine.gp[1], 10);
    assert_eq!(machine.gp[2], 5);
    assert_eq!(machine.fp[0], (-7.0f64).to_bits());
    assert_eq!(machine.fp[1], 7.0f64.to_bits());
    assert_eq!(machine.fp[2], 7.0f64.sqrt().to_bits());
    assert_eq!(machine.fp[3], 10.0f64.to_bits());
}

#[test]
fn the_decoder_follows_conditional_and_zero_branches() {
    let a = Tmp::gp(1);
    let b = Tmp::gp(2);
    let conditional = Procedure::new([
        AirBlock::new(
            [
                Op::MoveImm {
                    dst: a,
                    value: 3,
                    width: 8,
                },
                Op::MoveImm {
                    dst: b,
                    value: 3,
                    width: 8,
                },
                Op::Cmp {
                    left: a,
                    right: b,
                    width: 8,
                },
                Op::BranchCond {
                    condition: Condition::Eq,
                    target: 1,
                },
                Op::MoveImm {
                    dst: a,
                    value: 0,
                    width: 8,
                },
                Op::Branch { target: 2 },
            ],
            [1, 2],
        ),
        AirBlock::new(
            [
                Op::MoveImm {
                    dst: a,
                    value: 1,
                    width: 8,
                },
                Op::Branch { target: 2 },
            ],
            [2],
        ),
        AirBlock::new([Op::Ret], []),
    ]);
    let mut options = conditional.allocate_options();
    options.gp.precolored.insert(a, 0);
    options.gp.precolored.insert(b, 1);
    let allocated = allocate_with(&conditional, options);
    let lowering = lower(&conditional, &allocated).unwrap();
    let machine = run_to_ret(&lowering.bytes);
    assert_eq!(machine.gp[0], 1);

    let zero = Procedure::new([
        AirBlock::new(
            [
                Op::MoveImm {
                    dst: a,
                    value: 0,
                    width: 8,
                },
                Op::BranchZero {
                    value: a,
                    width: 8,
                    non_zero: false,
                    target: 1,
                },
                Op::MoveImm {
                    dst: a,
                    value: 7,
                    width: 8,
                },
                Op::Branch { target: 2 },
            ],
            [1, 2],
        ),
        AirBlock::new(
            [
                Op::MoveImm {
                    dst: a,
                    value: 9,
                    width: 8,
                },
                Op::Branch { target: 2 },
            ],
            [2],
        ),
        AirBlock::new([Op::Ret], []),
    ]);
    let mut options = zero.allocate_options();
    options.gp.precolored.insert(a, 0);
    let allocated = allocate_with(&zero, options);
    let lowering = lower(&zero, &allocated).unwrap();
    let machine = run_to_ret(&lowering.bytes);
    assert_eq!(machine.gp[0], 9);
}

fn try_allocate_with(
    procedure: &Procedure,
    options: AllocateOptions,
) -> Result<Allocated, LowerError> {
    let code = procedure.code();
    let allocation = crate::air::allocate(&code, &options).map_err(LowerError::Allocate)?;
    let rewrite =
        crate::air::rewrite_spills(&code, &options, &allocation).map_err(LowerError::Rewrite)?;
    Ok(Allocated {
        options,
        allocation,
        rewrite,
    })
}

fn differential_procedure() -> (Procedure, Tmp, Tmp) {
    let t1 = Tmp::gp(1);
    let t2 = Tmp::gp(2);
    let t3 = Tmp::gp(3);
    let procedure = Procedure::new([AirBlock::new(
        [
            Op::MoveImm {
                dst: t3,
                value: 3,
                width: 8,
            },
            Op::MoveImm {
                dst: t1,
                value: 1,
                width: 8,
            },
            Op::MoveImm {
                dst: t2,
                value: 2,
                width: 8,
            },
            Op::Add {
                dst: t1,
                left: t1,
                right: t2,
                width: 8,
            },
            Op::Add {
                dst: t1,
                left: t1,
                right: t3,
                width: 8,
            },
            Op::Ret,
        ],
        [],
    )]);
    (procedure, t1, t2)
}

#[test]
fn differential_allocations_produce_the_same_effect() {
    let (procedure, t1, t2) = differential_procedure();
    let variants = [
        (vec![5], 4, 5),
        (vec![6], 4, 6),
        (vec![19, 20, 21], 4, 5),
        (DEFAULT_GP_PALETTE.to_vec(), 4, 5),
    ];
    let mut saw_spill = false;
    let mut saw_no_spill = false;
    for (palette, t1_register, t2_register) in variants {
        let mut options = procedure.allocate_options();
        options.gp.palette = palette.clone();
        options.gp.precolored.insert(t1, t1_register);
        options.gp.precolored.insert(t2, t2_register);
        let allocated = try_allocate_with(&procedure, options)
            .unwrap_or_else(|error| panic!("palette {palette:?} failed: {error}"));
        saw_spill |= !allocated.allocation.gp.coloring.spills.is_empty();
        saw_no_spill |= allocated.allocation.gp.coloring.spills.is_empty();
        let lowering = lower(&procedure, &allocated).unwrap();
        let machine = run_to_ret(&lowering.bytes);
        assert_eq!(machine.gp[4], 6, "palette {palette:?}");
    }
    assert!(saw_spill && saw_no_spill);
}

#[test]
fn an_impossible_allocation_is_a_checked_failure() {
    let (procedure, t1, _) = differential_procedure();
    let mut options = procedure.allocate_options();
    options.gp.palette.clear();
    options.gp.precolored.insert(t1, 0);
    assert!(matches!(
        try_allocate_with(&procedure, options),
        Err(LowerError::Rewrite(_)) | Err(LowerError::Allocate(_))
    ));
}

fn append(b3: &mut B3Procedure, block: crate::b3::BlockId, value: crate::b3::ValueId) {
    b3.append_to_block(block, value).unwrap();
}

#[test]
fn a_selected_b3_argument_sum_reaches_x0() {
    let mut b3 = B3Procedure::new();
    let block = b3.append_block();
    let left = b3.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    append(&mut b3, block, left);
    let right = b3.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    append(&mut b3, block, right);
    let sum = b3.add_add(Origin::NONE, left, right).unwrap();
    append(&mut b3, block, sum);
    let ret = b3.add_return(Origin::NONE, Some(sum)).unwrap();
    append(&mut b3, block, ret);

    let selected = select_b3(&b3).unwrap();
    let allocated = selected.allocate().unwrap();
    let lowering = lower(&selected.procedure, &allocated).unwrap();
    let mut machine = Machine::new(0x1000);
    machine.gp[0] = 5;
    machine.gp[1] = 7;
    let stop = machine.run(&lowering.bytes, 0, 200).unwrap();
    assert_eq!(stop, Stop::Ret);
    assert_eq!(machine.gp[0], 12);
}

#[test]
fn a_selected_b3_integer_constant_reaches_x0() {
    let mut b3 = B3Procedure::new();
    let block = b3.append_block();
    let value = b3.add_const32(Origin::NONE, 42);
    append(&mut b3, block, value);
    let ret = b3.add_return(Origin::NONE, Some(value)).unwrap();
    append(&mut b3, block, ret);

    let selected = select_b3(&b3).unwrap();
    let allocated = selected.allocate().unwrap();
    let lowering = lower(&selected.procedure, &allocated).unwrap();
    let machine = run_to_ret(&lowering.bytes);
    assert_eq!(machine.gp[0], 42);
}

#[test]
fn a_selected_b3_double_conversion_and_sqrt_reach_d0() {
    let mut b3 = B3Procedure::new();
    let block = b3.append_block();
    let argument = b3.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    append(&mut b3, block, argument);
    let double = b3.add_itod(Origin::NONE, argument).unwrap();
    append(&mut b3, block, double);
    let root = b3.add_sqrt(Origin::NONE, double).unwrap();
    append(&mut b3, block, root);
    let ret = b3.add_return(Origin::NONE, Some(root)).unwrap();
    append(&mut b3, block, ret);

    let selected = select_b3(&b3).unwrap();
    let allocated = selected.allocate().unwrap();
    let lowering = lower(&selected.procedure, &allocated).unwrap();
    let mut machine = Machine::new(0x1000);
    machine.gp[0] = 9;
    let stop = machine.run(&lowering.bytes, 0, 300).unwrap();
    assert_eq!(stop, Stop::Ret);
    assert_eq!(machine.fp[0], 3.0f64.to_bits());
}

#[test]
fn a_selected_b3_compare_and_select_reaches_x0() {
    let mut b3 = B3Procedure::new();
    let block = b3.append_block();
    let left = b3.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    append(&mut b3, block, left);
    let right = b3.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    append(&mut b3, block, right);
    let less = b3
        .add_compare(Opcode::LessThan, Origin::NONE, left, right)
        .unwrap();
    append(&mut b3, block, less);
    let when_true = b3.add_const64(Origin::NONE, 11);
    append(&mut b3, block, when_true);
    let when_false = b3.add_const64(Origin::NONE, 22);
    append(&mut b3, block, when_false);
    let selected_value = b3
        .add_select(Origin::NONE, less, when_true, when_false)
        .unwrap();
    append(&mut b3, block, selected_value);
    let ret = b3.add_return(Origin::NONE, Some(selected_value)).unwrap();
    append(&mut b3, block, ret);

    let selected = select_b3(&b3).unwrap();
    let allocated = selected.allocate().unwrap();
    let lowering = lower(&selected.procedure, &allocated).unwrap();
    let mut machine = Machine::new(0x1000);
    machine.gp[0] = 5;
    machine.gp[1] = 7;
    let stop = machine.run(&lowering.bytes, 0, 400).unwrap();
    assert_eq!(stop, Stop::Ret);
    assert_eq!(machine.gp[0], 11);
}

#[test]
fn a_b3_opcode_outside_the_selector_is_refused() {
    let mut b3 = B3Procedure::new();
    let block = b3.append_block();
    let left = b3.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    append(&mut b3, block, left);
    let right = b3.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    append(&mut b3, block, right);
    let unsupported = b3.add_umod(Origin::NONE, left, right).unwrap();
    append(&mut b3, block, unsupported);
    let ret = b3.add_return(Origin::NONE, Some(unsupported)).unwrap();
    append(&mut b3, block, ret);
    assert_eq!(
        select_b3(&b3),
        Err(SelectError::UnsupportedOpcode(Opcode::UMod))
    );
}

#[test]
fn a_multi_block_b3_procedure_is_refused() {
    let mut b3 = B3Procedure::new();
    let block = b3.append_block();
    let value = b3.add_const32(Origin::NONE, 1);
    append(&mut b3, block, value);
    let ret = b3.add_return(Origin::NONE, Some(value)).unwrap();
    append(&mut b3, block, ret);
    b3.append_block();
    assert_eq!(select_b3(&b3), Err(SelectError::MultipleBlocks(2)));
}

#[test]
fn an_integrated_call_preserves_live_through_values() {
    let arg = Tmp::gp(1);
    let callee = Tmp::gp(2);
    let live = Tmp::gp(3);
    let out = Tmp::gp(4);
    let bits = Tmp::gp(5);
    let fp_arg = Tmp::fp(1);
    let fp_out = Tmp::fp(2);
    let mut call = CallOp::new(callee);
    call.push(CallArg::gp(arg, 0)).unwrap();
    call.push(CallArg::imm(7, 2)).unwrap();
    call.push(CallArg::fp(fp_arg, 0)).unwrap();
    call.result = CallResult::Both {
        gp_dst: out,
        gp_from: 0,
        fp_dst: fp_out,
        fp_from: 0,
    };
    let procedure = Procedure::new([AirBlock::new(
        [
            Op::MoveImm {
                dst: live,
                value: 99,
                width: 8,
            },
            Op::MoveImm {
                dst: arg,
                value: 11,
                width: 8,
            },
            Op::MoveImm {
                dst: bits,
                value: 2.5f64.to_bits() as i64,
                width: 8,
            },
            Op::FMoveFromGpr {
                dst: fp_arg,
                source: bits,
            },
            Op::Call { call },
            Op::Add {
                dst: out,
                left: out,
                right: live,
                width: 8,
            },
            Op::Ret,
        ],
        [],
    )]);
    let mut options = procedure.allocate_options();
    options.gp.precolored.insert(arg, 1);
    options.gp.precolored.insert(callee, 3);
    options.gp.precolored.insert(out, 0);
    options.gp.precolored.insert(bits, 5);
    options.fp.precolored.insert(fp_arg, 1);
    options.fp.precolored.insert(fp_out, 0);
    let allocated = try_allocate_with(&procedure, options).unwrap();
    let live_register = allocated.allocation.gp.coloring.register(live);
    assert!(
        live_register.is_none_or(crate::air::aarch64::is_callee_saved_gpr),
        "live-through value was colored to {live_register:?}"
    );
    let lowering = lower(&procedure, &allocated).unwrap();
    let linked = lowering.link().unwrap();
    let mut machine = Machine::new(0x1000);
    machine.gp[3] = 0x2000;
    machine.gp[19] = 0x55;
    let stop = machine.run(&linked.bytes, 0, 300).unwrap();
    assert_eq!(
        stop,
        Stop::Call {
            register: 3,
            target: 0x2000
        }
    );
    assert_eq!(machine.gp[0], 11);
    assert_eq!(machine.gp[2], 7);
    assert_eq!(machine.fp[0], 2.5f64.to_bits());
    machine.gp[0] = 42;
    machine.fp[0] = 9.5f64.to_bits();
    let stop = machine.run(&lowering.bytes, machine.pc, 300).unwrap();
    assert_eq!(stop, Stop::Ret);
    assert_eq!(machine.gp[0], 141);
    assert_eq!(machine.fp[0], 9.5f64.to_bits());
    assert_eq!(machine.gp[19], 0x55);
    if let Some(register) = live_register {
        assert!(
            lowering
                .frame
                .saves
                .iter()
                .any(|save| save.bank == Bank::Gp && save.register == register)
        );
    }
}

#[test]
fn a_live_through_value_in_a_caller_saved_register_is_refused() {
    let live = Tmp::gp(1);
    let callee = Tmp::gp(2);
    let out = Tmp::gp(3);
    let mut call = CallOp::new(callee);
    call.result = CallResult::Gp { dst: out, from: 0 };
    let procedure = Procedure::new([AirBlock::new(
        [
            Op::MoveImm {
                dst: live,
                value: 1,
                width: 8,
            },
            Op::Call { call },
            Op::Add {
                dst: out,
                left: out,
                right: live,
                width: 8,
            },
            Op::Ret,
        ],
        [],
    )]);
    let mut options = procedure.allocate_options();
    options.gp.palette = vec![1, 2, 3];
    options.gp.precolored.insert(live, 2);
    options.gp.precolored.insert(callee, 3);
    options.gp.precolored.insert(out, 0);
    let allocated = try_allocate_with(&procedure, options).unwrap();
    assert_eq!(
        lower(&procedure, &allocated),
        Err(LowerError::CallClobber {
            tmp: live,
            register: 2
        })
    );
}

#[test]
fn the_decoder_refuses_words_and_lengths_outside_its_subset() {
    assert_eq!(
        decode_word(0xffff_ffff),
        Err(DecodeError::Unsupported(0xffff_ffff))
    );
    assert_eq!(decode(&[0, 0, 0]), Err(DecodeError::Length(3)));
    let mut machine = Machine::new(0x1000);
    assert_eq!(
        machine.run(&0xffff_ffffu32.to_le_bytes(), 0, 1),
        Err(RunError::Decode(DecodeError::Unsupported(0xffff_ffff)))
    );
}

#[test]
fn the_decoder_reads_a_csel_condition_and_its_registers() {
    let word = csel(0, 1, 2, Condition::Lt, 8).unwrap();
    assert_eq!(
        decode_word(word),
        Ok(Decoded::Csel {
            dst: 0,
            left: 1,
            right: 2,
            condition: Condition::Lt as u8,
            width: 8,
        })
    );
}

fn linked_cancellation_example() -> (Lowering, usize) {
    let out = Tmp::gp(1);
    let procedure = Procedure::new([
        AirBlock::new(
            [
                Op::MoveImm {
                    dst: out,
                    value: 7,
                    width: 8,
                },
                Op::Branch { target: 1 },
            ],
            [1],
        ),
        AirBlock::new([Op::Ret], []),
    ]);
    let mut options = procedure.allocate_options();
    options.gp.precolored.insert(out, 0);
    let allocated = allocate_with(&procedure, options);
    let lowering = lower(&procedure, &allocated).unwrap();
    let branch_word = (lowering.block_offsets[0] as usize) / 4 + 1;
    (lowering, branch_word)
}

#[test]
fn a_branch_to_the_next_block_is_cancelled_and_metadata_shifts() {
    let (lowering, branch_word) = linked_cancellation_example();
    let next_block_word = (lowering.block_offsets[1] as usize) / 4;
    let mut input = LinkInput::from_lowering(&lowering);
    input.origins.push(LinkOrigin {
        word: next_block_word,
        bytecode_index: 42,
    });
    input.stack_maps.push(StackMap {
        word: next_block_word,
        live: vec![1, 2],
    });
    input.register_locations.push(RegisterLocation {
        word: next_block_word,
        register: 0,
        slot: -8,
    });
    input.relocations.push(Relocation {
        word: next_block_word,
        symbol: 9,
        kind: RelocationKind::Call26,
    });
    let linked = link(input).unwrap();
    assert_eq!(linked.blocks[1], lowering.block_offsets[1] - 4);
    assert_eq!(linked.origins[0].word, next_block_word - 1);
    assert_eq!(linked.stack_maps[0].word, next_block_word - 1);
    assert_eq!(linked.register_locations[0].word, next_block_word - 1);
    assert_eq!(linked.relocations[0].word, next_block_word - 1);
    assert!(
        linked
            .branches
            .iter()
            .any(|branch| { branch.word == branch_word && branch.form == BranchForm::Deleted })
    );
    let machine = run_to_ret(&linked.bytes);
    assert_eq!(machine.gp[0], 7);
}

fn linked_inversion_example(rhs: i64) -> (Lowering, usize, usize) {
    let a = Tmp::gp(1);
    let b = Tmp::gp(2);
    let out = Tmp::gp(3);
    let procedure = Procedure::new([
        AirBlock::new(
            [
                Op::MoveImm {
                    dst: a,
                    value: 1,
                    width: 8,
                },
                Op::MoveImm {
                    dst: b,
                    value: rhs,
                    width: 8,
                },
                Op::Cmp {
                    left: a,
                    right: b,
                    width: 8,
                },
                Op::BranchCond {
                    condition: Condition::Eq,
                    target: 1,
                },
                Op::Branch { target: 2 },
            ],
            [1, 2],
        ),
        AirBlock::new(
            [
                Op::MoveImm {
                    dst: out,
                    value: 10,
                    width: 8,
                },
                Op::Branch { target: 3 },
            ],
            [3],
        ),
        AirBlock::new(
            [
                Op::MoveImm {
                    dst: out,
                    value: 20,
                    width: 8,
                },
                Op::Branch { target: 3 },
            ],
            [3],
        ),
        AirBlock::new([Op::Ret], []),
    ]);
    let mut options = procedure.allocate_options();
    for (tmp, register) in [(a, 0), (b, 1), (out, 2)] {
        options.gp.precolored.insert(tmp, register);
    }
    let allocated = allocate_with(&procedure, options);
    let lowering = lower(&procedure, &allocated).unwrap();
    let block0 = (lowering.block_offsets[0] as usize) / 4;
    (lowering, block0 + 3, block0 + 4)
}

#[test]
fn a_conditional_branch_is_inverted_over_a_fallthrough_jump() {
    let (lowering, conditional_word, branch_word) = linked_inversion_example(1);
    let mut input = LinkInput::from_lowering(&lowering);
    input.origins.push(LinkOrigin {
        word: (lowering.block_offsets[1] as usize) / 4,
        bytecode_index: 7,
    });
    let linked = link(input).unwrap();
    assert!(
        linked.branches.iter().any(|branch| {
            branch.word == conditional_word && branch.form == BranchForm::Inverted
        })
    );
    assert!(
        linked
            .branches
            .iter()
            .any(|branch| { branch.word == branch_word && branch.form == BranchForm::Deleted })
    );
    assert_eq!(
        linked.origins[0].word,
        (lowering.block_offsets[1] as usize) / 4 - 1
    );
    let machine = run_to_ret(&linked.bytes);
    assert_eq!(machine.gp[2], 10);
    let (lowering, _, _) = linked_inversion_example(2);
    let linked = link(LinkInput::from_lowering(&lowering)).unwrap();
    assert_eq!(run_to_ret(&linked.bytes).gp[2], 20);
}

#[test]
fn a_branch_threads_through_a_one_instruction_trampoline() {
    let out = Tmp::gp(1);
    let procedure = Procedure::new([
        AirBlock::new([Op::Branch { target: 1 }], [1]),
        AirBlock::new([Op::Branch { target: 2 }], [2]),
        AirBlock::new(
            [
                Op::MoveImm {
                    dst: out,
                    value: 3,
                    width: 8,
                },
                Op::Ret,
            ],
            [],
        ),
    ]);
    let mut options = procedure.allocate_options();
    options.gp.precolored.insert(out, 0);
    let allocated = allocate_with(&procedure, options);
    let lowering = lower(&procedure, &allocated).unwrap();
    let linked = link(LinkInput::from_lowering(&lowering)).unwrap();
    assert!(
        linked
            .branches
            .iter()
            .any(|branch| branch.form == BranchForm::Retargeted)
    );
    let machine = run_to_ret(&linked.bytes);
    assert_eq!(machine.gp[0], 3);
}

#[test]
fn the_linker_refuses_invalid_targets_relocations_and_cycles() {
    let (lowering, branch_word) = linked_cancellation_example();
    let mut unknown = LinkInput::from_lowering(&lowering);
    unknown.blocks.pop();
    assert!(matches!(
        link(unknown),
        Err(LinkError::UnknownTarget { .. })
    ));

    let mut relocation = LinkInput::from_lowering(&lowering);
    relocation.relocations.push(Relocation {
        word: branch_word,
        symbol: 1,
        kind: RelocationKind::Call26,
    });
    assert_eq!(
        link(relocation),
        Err(LinkError::RelocationDeleted(branch_word))
    );

    let mut order = LinkInput::from_lowering(&lowering);
    order.blocks.reverse();
    assert_eq!(link(order), Err(LinkError::BlockOrder));

    let cycle = Procedure::new([AirBlock::new([Op::Branch { target: 0 }], [0])]);
    let allocated = allocate_with(&cycle, cycle.allocate_options());
    let lowering = lower(&cycle, &allocated).unwrap();
    assert_eq!(
        link(LinkInput::from_lowering(&lowering)),
        Err(LinkError::ThreadCycle(0))
    );
}

#[test]
fn branch_forms_are_chosen_by_distance_without_materializing_far_code() {
    assert_eq!(
        plan_branch(BranchClass::Conditional, 1 << 19),
        BranchPlan::Compact
    );
    assert_eq!(
        plan_branch(BranchClass::Conditional, 1 << 20),
        BranchPlan::Expanded
    );
    assert_eq!(
        plan_branch(BranchClass::Conditional, 1 << 21),
        BranchPlan::Expanded
    );
    assert_eq!(
        plan_branch(BranchClass::Conditional, 1 << 28),
        BranchPlan::Veneer
    );
    assert_eq!(
        plan_branch(BranchClass::Branch, 1 << 26),
        BranchPlan::Compact
    );
    assert_eq!(
        plan_branch(BranchClass::Branch, 1 << 28),
        BranchPlan::Veneer
    );
    assert_eq!(plan_branch(BranchClass::CompareZero, 3), BranchPlan::TooFar);
}

#[test]
fn a_far_conditional_expands_to_an_inverted_skip_and_a_branch() {
    let [skip, far] = conditional_expansion(Condition::Eq, 10, 20).unwrap();
    assert_eq!(
        decode_word(skip),
        Ok(Decoded::BranchCond {
            condition: Condition::Ne as u8,
            offset: 8,
        })
    );
    assert_eq!(decode_word(far), Ok(Decoded::Branch { offset: 36 }));
    // A far target expands to a valid unconditional branch without
    // materializing the intervening code.
    let [_, far] = conditional_expansion(Condition::Eq, 0, 300_000).unwrap();
    assert_eq!(
        decode_word(far),
        Ok(Decoded::Branch {
            offset: (300_000 - 1) * 4
        })
    );
    assert_eq!(
        conditional_expansion(Condition::Eq, 0, 40_000_000),
        Err(LinkError::BranchTooFar {
            word: 0,
            distance: (40_000_000 - 1) * 4
        })
    );
}

#[test]
fn an_external_call_gets_a_veneered_literal() {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&bl(0).unwrap().to_le_bytes());
    bytes.extend_from_slice(&RET.to_le_bytes());
    let mut input = LinkInput::new(bytes, vec![0]);
    input.calls.push(DirectCall {
        word: 0,
        symbol: 7,
        external: true,
    });
    let linked = link(input).unwrap();
    assert_eq!(linked.veneers.len(), 1);
    assert_eq!(linked.veneers[0].call_word, 0);
    assert_eq!(linked.veneers[0].veneer_word, 2);
    assert_eq!(linked.veneers[0].symbol, 7);
    assert_eq!(linked.literals.len(), 1);
    assert_eq!(linked.literals[0].word, 4);
    assert!(linked.relocations.iter().any(|relocation| {
        relocation.word == 4
            && relocation.symbol == 7
            && relocation.kind == RelocationKind::Absolute64
    }));
    let decoded = decode(&linked.bytes[..16]).unwrap();
    assert_eq!(decoded[0], Decoded::Bl { offset: 8 });
    assert_eq!(decoded[1], Decoded::Ret);
    assert_eq!(decoded[2], Decoded::LoadLiteral { dst: 16, offset: 8 });
    assert_eq!(decoded[3], Decoded::Br { register: 16 });
    assert_eq!(linked.bytes.len(), 24);
}

#[test]
fn a_call_record_that_does_not_name_a_bl_word_is_refused() {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&bl(0).unwrap().to_le_bytes());
    bytes.extend_from_slice(&RET.to_le_bytes());
    let mut input = LinkInput::new(bytes, vec![0]);
    input.calls.push(DirectCall {
        word: 1,
        symbol: 7,
        external: true,
    });
    assert_eq!(link(input), Err(LinkError::NotCall(1)));
}

#[test]
fn a_selected_b3_procedure_links_and_runs_through_the_decoder() {
    let mut b3 = B3Procedure::new();
    let block = b3.append_block();
    let left = b3.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    append(&mut b3, block, left);
    let right = b3.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    append(&mut b3, block, right);
    let first = b3.add_add(Origin::NONE, left, right).unwrap();
    append(&mut b3, block, first);
    let second = b3.add_add(Origin::NONE, first, left).unwrap();
    append(&mut b3, block, second);
    let third = b3.add_add(Origin::NONE, second, right).unwrap();
    append(&mut b3, block, third);
    let ret = b3.add_return(Origin::NONE, Some(third)).unwrap();
    append(&mut b3, block, ret);

    let selected = select_b3(&b3).unwrap();
    let allocated = selected.allocate().unwrap();
    let lowering = lower(&selected.procedure, &allocated).unwrap();
    let linked = link(LinkInput::from_lowering(&lowering)).unwrap();
    let mut machine = Machine::new(0x1000);
    machine.gp[0] = 5;
    machine.gp[1] = 7;
    let stop = machine.run(&linked.bytes, 0, 300).unwrap();
    assert_eq!(stop, Stop::Ret);
    assert_eq!(machine.gp[0], 24);
}

#[test]
fn a_b3_selected_block_joins_with_a_constant_path() {
    let mut b3 = B3Procedure::new();
    let block = b3.append_block();
    let left = b3.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    append(&mut b3, block, left);
    let right = b3.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    append(&mut b3, block, right);
    let sum = b3.add_add(Origin::NONE, left, right).unwrap();
    append(&mut b3, block, sum);
    let ret = b3.add_return(Origin::NONE, Some(sum)).unwrap();
    append(&mut b3, block, ret);

    let selected = select_b3(&b3).unwrap();
    let ops = &selected.procedure.blocks[0].insts;
    let ret_index = ops.iter().position(|inst| inst.op == Op::Ret).unwrap();
    let return_move = &ops[ret_index - 1];
    let (value, return_dst) = match return_move.op {
        Op::Move { dst, source, .. } | Op::FMove { dst, source } => (source, dst),
        _ => panic!("unexpected B3 return move"),
    };
    let mut selected_precolored = selected.precolored.clone();
    selected_precolored.remove(&return_dst);

    let cond = Tmp::gp(7);
    let joined = Tmp::gp(8);
    let mut selected_ops: Vec<Op> = ops[..ret_index - 1].iter().map(|inst| inst.op).collect();
    selected_ops.push(Op::Move {
        dst: joined,
        source: value,
        width: 8,
    });
    selected_ops.push(Op::Branch { target: 3 });

    let procedure = Procedure::new([
        AirBlock::new(
            [
                Op::MoveImm {
                    dst: cond,
                    value: 1,
                    width: 8,
                },
                Op::CmpImm {
                    left: cond,
                    value: 0,
                    width: 8,
                },
                Op::BranchCond {
                    condition: Condition::Ne,
                    target: 1,
                },
                Op::Branch { target: 2 },
            ],
            [1, 2],
        ),
        AirBlock::new(selected_ops, [3]),
        AirBlock::new(
            [
                Op::MoveImm {
                    dst: joined,
                    value: 100,
                    width: 8,
                },
                Op::Branch { target: 3 },
            ],
            [3],
        ),
        AirBlock::new([Op::Ret], []),
    ]);
    let mut options = procedure.allocate_options();
    for (&tmp, &register) in &selected_precolored {
        match tmp.bank {
            Bank::Gp => {
                options.gp.precolored.insert(tmp, register);
            }
            Bank::Fp => {
                options.fp.precolored.insert(tmp, register);
            }
        }
    }
    options.gp.precolored.insert(cond, 2);
    options.gp.precolored.insert(joined, 3);
    let allocated = try_allocate_with(&procedure, options).unwrap();
    let lowering = lower(&procedure, &allocated).unwrap();
    let linked = lowering.link().unwrap();
    let mut machine = Machine::new(0x1000);
    machine.gp[0] = 5;
    machine.gp[1] = 7;
    let stop = machine.run(&linked.bytes, 0, 500).unwrap();
    assert_eq!(stop, Stop::Ret);
    assert_eq!(machine.gp[3], 12);
}

#[test]
fn link_rejects_invalid_indices_before_remapping() {
    let mut input = LinkInput::new(RET.to_le_bytes().to_vec(), vec![0]);
    input.origins.push(LinkOrigin {
        word: 1,
        bytecode_index: 0,
    });
    assert_eq!(link(input.clone()), Err(LinkError::Metadata(1)));
    input.origins.clear();
    input.calls.push(DirectCall {
        word: usize::MAX,
        symbol: 0,
        external: true,
    });
    assert_eq!(link(input), Err(LinkError::NotCall(usize::MAX)));
    let negative = super::encoding::b(-4).unwrap().to_le_bytes();
    assert_eq!(
        link(LinkInput::new(negative.to_vec(), vec![0])),
        Err(LinkError::NegativeTarget {
            word: 0,
            offset: -4
        })
    );
}

#[test]
fn a_frame_with_an_outgoing_call_area_places_saves_above_it() {
    let plan = plan_frame_with_call_area(16, &[19], &[], 16).unwrap();
    assert_eq!(plan.call_area, 16);
    assert_eq!(plan.save_area, 16);
    assert_eq!(plan.frame_size, 48);
    assert_eq!(plan.saves[0].offset_from_sp, 16);
    assert_eq!(plan.spill_offset(-8, 8), Ok(40));
    assert_eq!(plan.spill_offset(-16, 8), Ok(32));
}

#[test]
fn stack_arguments_are_stored_below_the_call() {
    let sources: Vec<Tmp> = [9, 10, 11, 12, 13, 14, 15, 19, 20, 21]
        .into_iter()
        .map(Tmp::gp)
        .collect();
    let mut plan = CallPlan::new(Tmp::gp(22));
    for (index, &source) in sources.iter().take(8).enumerate() {
        plan.args.push(CallArg::gp(source, index as u32));
    }
    plan.args.push(CallArg::stack(sources[8], 0));
    plan.args.push(CallArg::stack(sources[9], 8));
    let bytes = lower_call(&plan).unwrap();
    let decoded = decode(&bytes).unwrap();
    assert!(decoded.iter().any(|instruction| matches!(
        instruction,
        Decoded::Store {
            base: 31,
            offset: 0,
            width: 8,
            ..
        }
    )));
    assert!(decoded.iter().any(|instruction| matches!(
        instruction,
        Decoded::Store {
            base: 31,
            offset: 8,
            width: 8,
            ..
        }
    )));
    assert_eq!(CallOp::new(Tmp::gp(3)).stack_bytes(), 0);
}

#[test]
fn an_integrated_call_reserves_stack_arguments_and_reports_metrics() {
    let sources: Vec<Tmp> = [9, 10, 11, 12, 13, 14, 15, 19, 20, 21]
        .into_iter()
        .map(Tmp::gp)
        .collect();
    let callee = Tmp::gp(3);
    let mut call = CallOp::new(callee);
    for (index, &source) in sources.iter().take(8).enumerate() {
        call.push(CallArg::gp(source, index as u32)).unwrap();
    }
    call.push(CallArg::stack(sources[8], 0)).unwrap();
    call.push(CallArg::stack(sources[9], 8)).unwrap();
    let procedure = Procedure::new([AirBlock::new([Op::Call { call }, Op::Ret], [])]);
    let mut options = procedure.allocate_options();
    options.gp.precolored.insert(callee, 22);
    for (index, &source) in sources.iter().enumerate() {
        let register = match index {
            0..=6 => 9 + index as u32,
            7 => 19,
            8 => 20,
            _ => 21,
        };
        options.gp.precolored.insert(source, register);
    }
    let allocated = try_allocate_with(&procedure, options).unwrap();
    let lowering = lower(&procedure, &allocated).unwrap();
    assert_eq!(lowering.metrics.call_stack_bytes, 16);
    assert_eq!(lowering.frame.call_area, 16);
    assert!(
        lowering
            .frame
            .saves
            .iter()
            .any(|save| { save.bank == Bank::Gp && save.register == 20 })
    );
    assert_eq!(lowering.metrics.words, lowering.bytes.len() / 4);
    assert_eq!(lowering.metrics.spills, 0);
    let linked = lowering.link().unwrap();
    let mut machine = Machine::new(0x1000);
    for (index, &_source) in sources.iter().enumerate() {
        let register = match index {
            0..=6 => 9 + index as u32,
            7 => 19,
            8 => 20,
            _ => 21,
        };
        machine.gp[register as usize] = 100 + index as u64;
    }
    machine.gp[22] = 0x2000;
    let stop = machine.run(&linked.bytes, 0, 300).unwrap();
    assert_eq!(
        stop,
        Stop::Call {
            register: 22,
            target: 0x2000
        }
    );
    assert_eq!(machine.read(machine.sp, 8), 108);
    assert_eq!(machine.read(machine.sp + 8, 8), 109);
}

#[test]
fn call_stack_and_callee_places_are_checked() {
    let mut plan = CallPlan::new(Tmp::gp(0));
    plan.args.push(CallArg::gp(Tmp::gp(9), 0));
    assert_eq!(lower_call(&plan), Err(CallError::CalleePlace(0)));

    let mut stack = CallPlan::new(Tmp::gp(22));
    stack.args.push(CallArg::stack(Tmp::gp(9), 4));
    assert_eq!(lower_call(&stack), Err(CallError::StackOffset(4)));
    stack.args[0] = CallArg::stack(Tmp::gp(9), 0);
    stack.args.push(CallArg::stack(Tmp::gp(10), 0));
    assert_eq!(
        lower_call(&stack),
        Err(CallError::DuplicatePlace(ArgPlace::Stack(0)))
    );
    stack.args[1] = CallArg {
        value: CallValue::Imm(7),
        place: ArgPlace::Stack(8),
    };
    assert_eq!(
        lower_call(&stack),
        Err(CallError::ImmediatePlace(ArgPlace::Stack(8)))
    );
}

#[test]
fn an_ssa_diamond_transfers_phi_values_on_its_edges() {
    let cond = Tmp::gp(1);
    let zero = Tmp::gp(2);
    let one = Tmp::gp(3);
    let x = Tmp::gp(4);
    let y = Tmp::gp(5);
    let out = Tmp::gp(6);
    let function = SsaFunction::new(
        Vec::new(),
        vec![
            SsaBlock::new(
                Vec::new(),
                vec![
                    Op::MoveImm {
                        dst: cond,
                        value: 1,
                        width: 8,
                    },
                    Op::MoveImm {
                        dst: zero,
                        value: 0,
                        width: 8,
                    },
                    Op::MoveImm {
                        dst: one,
                        value: 1,
                        width: 8,
                    },
                ],
                SsaTerm::Branch {
                    left: cond,
                    right: zero,
                    condition: Condition::Ne,
                    then_block: 1,
                    else_block: 2,
                },
            ),
            SsaBlock::new(
                Vec::new(),
                vec![Op::MoveImm {
                    dst: x,
                    value: 10,
                    width: 8,
                }],
                SsaTerm::Jump(3),
            ),
            SsaBlock::new(
                Vec::new(),
                vec![Op::MoveImm {
                    dst: x,
                    value: 20,
                    width: 8,
                }],
                SsaTerm::Jump(3),
            ),
            SsaBlock::new(
                vec![SsaPhi::new(y, 8, vec![(1, x), (2, x)])],
                vec![Op::Add {
                    dst: out,
                    left: y,
                    right: one,
                    width: 8,
                }],
                SsaTerm::Ret(Some(out)),
            ),
        ],
    );
    let selected = select_ssa(&function).unwrap();
    let allocated = selected.allocate().unwrap();
    let lowering = lower(&selected.procedure, &allocated).unwrap();
    let linked = lowering.link().unwrap();
    let machine = run_to_ret(&linked.bytes);
    assert_eq!(machine.gp[0], 11);
}

#[test]
fn an_ssa_loop_updates_phis_and_can_spill() {
    let i0 = Tmp::gp(1);
    let s0 = Tmp::gp(2);
    let three = Tmp::gp(3);
    let i_phi = Tmp::gp(4);
    let s_phi = Tmp::gp(6);
    let i2 = Tmp::gp(7);
    let s2 = Tmp::gp(8);
    let t0 = Tmp::gp(9);
    let t_phi = Tmp::gp(10);
    let t2 = Tmp::gp(11);
    let u0 = Tmp::gp(12);
    let u_phi = Tmp::gp(13);
    let u2 = Tmp::gp(14);
    let function = SsaFunction::new(
        Vec::new(),
        vec![
            SsaBlock::new(
                Vec::new(),
                vec![
                    Op::MoveImm {
                        dst: i0,
                        value: 0,
                        width: 8,
                    },
                    Op::MoveImm {
                        dst: s0,
                        value: 0,
                        width: 8,
                    },
                    Op::MoveImm {
                        dst: three,
                        value: 3,
                        width: 8,
                    },
                    Op::MoveImm {
                        dst: t0,
                        value: 0,
                        width: 8,
                    },
                    Op::MoveImm {
                        dst: u0,
                        value: 0,
                        width: 8,
                    },
                ],
                SsaTerm::Jump(1),
            ),
            SsaBlock::new(
                vec![
                    SsaPhi::new(i_phi, 8, vec![(0, i0), (2, i2)]),
                    SsaPhi::new(s_phi, 8, vec![(0, s0), (2, s2)]),
                    SsaPhi::new(t_phi, 8, vec![(0, t0), (2, t2)]),
                    SsaPhi::new(u_phi, 8, vec![(0, u0), (2, u2)]),
                ],
                Vec::new(),
                SsaTerm::Branch {
                    left: i_phi,
                    right: three,
                    condition: Condition::Lt,
                    then_block: 2,
                    else_block: 3,
                },
            ),
            SsaBlock::new(
                Vec::new(),
                vec![
                    Op::AddImm {
                        dst: i2,
                        source: i_phi,
                        value: 1,
                        width: 8,
                    },
                    Op::Add {
                        dst: s2,
                        left: s_phi,
                        right: i_phi,
                        width: 8,
                    },
                    Op::AddImm {
                        dst: t2,
                        source: t_phi,
                        value: 1,
                        width: 8,
                    },
                    Op::AddImm {
                        dst: u2,
                        source: u_phi,
                        value: 1,
                        width: 8,
                    },
                ],
                SsaTerm::Jump(1),
            ),
            SsaBlock::new(Vec::new(), Vec::new(), SsaTerm::Ret(Some(s_phi))),
        ],
    );
    let selected = select_ssa(&function).unwrap();
    let mut options = selected.allocate_options();
    options.gp.palette = vec![5, 6, 7, 8, 9];
    let allocated = try_allocate_with(&selected.procedure, options).unwrap();
    let lowering = lower(&selected.procedure, &allocated).unwrap();
    let linked = lowering.link().unwrap();
    let machine = run_to_ret(&linked.bytes);
    assert_eq!(machine.gp[0], 3);
    assert_eq!(lowering.metrics.words, lowering.bytes.len() / 4);

    // One fewer register makes every palette register live in the body, so
    // the shared rewrite has no scratch and refuses the plan.
    let mut tight = selected.allocate_options();
    tight.gp.palette = vec![5, 6, 7, 8];
    assert!(matches!(
        try_allocate_with(&selected.procedure, tight),
        Err(LowerError::Rewrite(_))
    ));
}

#[test]
fn an_ssa_critical_edge_is_split_before_phi_transfer() {
    let cond = Tmp::gp(1);
    let zero = Tmp::gp(2);
    let ten = Tmp::gp(3);
    let twenty = Tmp::gp(4);
    let one = Tmp::gp(5);
    let p = Tmp::gp(6);
    let out = Tmp::gp(7);
    let function = SsaFunction::new(
        Vec::new(),
        vec![
            SsaBlock::new(
                Vec::new(),
                vec![
                    Op::MoveImm {
                        dst: cond,
                        value: 1,
                        width: 8,
                    },
                    Op::MoveImm {
                        dst: zero,
                        value: 0,
                        width: 8,
                    },
                    Op::MoveImm {
                        dst: ten,
                        value: 10,
                        width: 8,
                    },
                    Op::MoveImm {
                        dst: one,
                        value: 1,
                        width: 8,
                    },
                ],
                SsaTerm::Branch {
                    left: cond,
                    right: zero,
                    condition: Condition::Ne,
                    then_block: 1,
                    else_block: 2,
                },
            ),
            SsaBlock::new(
                vec![SsaPhi::new(p, 8, vec![(0, ten), (2, twenty)])],
                vec![Op::Add {
                    dst: out,
                    left: p,
                    right: one,
                    width: 8,
                }],
                SsaTerm::Ret(Some(out)),
            ),
            SsaBlock::new(
                Vec::new(),
                vec![Op::MoveImm {
                    dst: twenty,
                    value: 20,
                    width: 8,
                }],
                SsaTerm::Jump(1),
            ),
        ],
    );
    let selected = select_ssa(&function).unwrap();
    assert_eq!(selected.procedure.blocks.len(), 4);
    assert_eq!(selected.procedure.blocks[0].successors[0], 3);
    assert_eq!(selected.procedure.blocks[3].successors, [1]);
    assert!(selected.procedure.blocks[3].insts.len() > 1);
    let allocated = selected.allocate().unwrap();
    let lowering = lower(&selected.procedure, &allocated).unwrap();
    let linked = lowering.link().unwrap();
    let machine = run_to_ret(&linked.bytes);
    assert_eq!(machine.gp[0], 11);
}

#[test]
fn ssa_shape_errors_are_checked() {
    assert_eq!(
        select_ssa(&SsaFunction::new(Vec::new(), Vec::new())),
        Err(SsaError::Empty)
    );
    let bad_target = SsaFunction::new(
        Vec::new(),
        vec![SsaBlock::new(Vec::new(), Vec::new(), SsaTerm::Jump(4))],
    );
    assert_eq!(select_ssa(&bad_target), Err(SsaError::Block(4)));
    let missing = SsaFunction::new(
        Vec::new(),
        vec![
            SsaBlock::new(Vec::new(), Vec::new(), SsaTerm::Jump(1)),
            SsaBlock::new(
                vec![SsaPhi::new(Tmp::gp(1), 8, vec![(2, Tmp::gp(2))])],
                Vec::new(),
                SsaTerm::Ret(None),
            ),
        ],
    );
    assert_eq!(
        select_ssa(&missing),
        Err(SsaError::MissingIncoming { block: 1, pred: 0 })
    );
    let duplicate = SsaFunction::new(
        Vec::new(),
        vec![
            SsaBlock::new(Vec::new(), Vec::new(), SsaTerm::Jump(1)),
            SsaBlock::new(
                vec![SsaPhi::new(
                    Tmp::gp(1),
                    8,
                    vec![(0, Tmp::gp(2)), (0, Tmp::gp(3))],
                )],
                Vec::new(),
                SsaTerm::Ret(None),
            ),
        ],
    );
    assert_eq!(
        select_ssa(&duplicate),
        Err(SsaError::DuplicateIncoming { block: 1, pred: 0 })
    );
    let argument = SsaFunction::new(
        vec![Tmp::gp(16)],
        vec![SsaBlock::new(Vec::new(), Vec::new(), SsaTerm::Ret(None))],
    );
    assert_eq!(select_ssa(&argument), Err(SsaError::Argument(16)));
}

#[test]
fn block_layout_places_the_unconditional_target_next_and_preserves_metadata() {
    let out = Tmp::gp(1);
    let procedure = Procedure::new([
        AirBlock::new([Op::Branch { target: 2 }], [2]),
        AirBlock::new(
            [
                Op::MoveImm {
                    dst: out,
                    value: 1,
                    width: 8,
                },
                Op::Ret,
            ],
            [],
        ),
        AirBlock::new(
            [
                Op::MoveImm {
                    dst: out,
                    value: 2,
                    width: 8,
                },
                Op::Ret,
            ],
            [],
        ),
    ]);
    let mut options = procedure.allocate_options();
    options.gp.precolored.insert(out, 0);
    let allocated = allocate_with(&procedure, options);
    let lowering = lower(&procedure, &allocated).unwrap();
    let block1 = (lowering.block_offsets[1] as usize) / 4;
    let block2 = (lowering.block_offsets[2] as usize) / 4;
    let mut input = LinkInput::from_lowering(&lowering);
    input.origins.push(LinkOrigin {
        word: block1,
        bytecode_index: 1,
    });
    input.stack_maps.push(StackMap {
        word: block2,
        live: vec![1],
    });
    input.register_locations.push(RegisterLocation {
        word: block1,
        register: 0,
        slot: -8,
    });
    input.relocations.push(Relocation {
        word: block2,
        symbol: 5,
        kind: RelocationKind::Call26,
    });
    let linked = link_layout(input).unwrap();
    assert_eq!(linked.blocks.len(), 3);
    assert_eq!(linked.origins[0].word, (linked.blocks[2] as usize) / 4);
    assert_eq!(linked.stack_maps[0].word, (linked.blocks[1] as usize) / 4);
    assert_eq!(
        linked.register_locations[0].word,
        (linked.blocks[2] as usize) / 4
    );
    assert_eq!(linked.relocations[0].word, (linked.blocks[1] as usize) / 4);
    let machine = run_to_ret(&linked.bytes);
    assert_eq!(machine.gp[0], 2);
}

#[test]
fn block_layout_uses_the_fallthrough_edge_of_a_conditional_pair() {
    let cond = Tmp::gp(1);
    let out = Tmp::gp(2);
    let procedure = Procedure::new([
        AirBlock::new(
            [
                Op::MoveImm {
                    dst: cond,
                    value: 1,
                    width: 8,
                },
                Op::CmpImm {
                    left: cond,
                    value: 0,
                    width: 8,
                },
                Op::BranchCond {
                    condition: Condition::Ne,
                    target: 1,
                },
                Op::Branch { target: 2 },
            ],
            [1, 2],
        ),
        AirBlock::new(
            [
                Op::MoveImm {
                    dst: out,
                    value: 10,
                    width: 8,
                },
                Op::Ret,
            ],
            [],
        ),
        AirBlock::new(
            [
                Op::MoveImm {
                    dst: out,
                    value: 20,
                    width: 8,
                },
                Op::Ret,
            ],
            [],
        ),
    ]);
    let mut options = procedure.allocate_options();
    options.gp.precolored.insert(cond, 0);
    options.gp.precolored.insert(out, 1);
    let allocated = allocate_with(&procedure, options);
    let lowering = lower(&procedure, &allocated).unwrap();
    let linked = lowering.link_layout().unwrap();
    let machine = run_to_ret(&linked.bytes);
    assert_eq!(machine.gp[1], 10);
    assert!(
        linked
            .branches
            .iter()
            .any(|branch| branch.form == BranchForm::Deleted)
    );
}

#[test]
fn block_layout_refuses_a_lone_conditional_branch() {
    let cond = Tmp::gp(1);
    let procedure = Procedure::new([
        AirBlock::new(
            [
                Op::MoveImm {
                    dst: cond,
                    value: 1,
                    width: 8,
                },
                Op::CmpImm {
                    left: cond,
                    value: 0,
                    width: 8,
                },
                Op::BranchCond {
                    condition: Condition::Ne,
                    target: 1,
                },
            ],
            [1, 2],
        ),
        AirBlock::new([Op::Ret], []),
        AirBlock::new([Op::Ret], []),
    ]);
    let mut options = procedure.allocate_options();
    options.gp.precolored.insert(cond, 0);
    let allocated = allocate_with(&procedure, options);
    let lowering = lower(&procedure, &allocated).unwrap();
    assert!(matches!(
        lowering.link_layout(),
        Err(LinkError::LayoutLoneConditional(0))
    ));
}

#[test]
fn a_b3_argument_sum_matches_the_assembler_oracle() {
    let mut b3 = B3Procedure::new();
    let block = b3.append_block();
    let left = b3.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    append(&mut b3, block, left);
    let right = b3.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    append(&mut b3, block, right);
    let sum = b3.add_add(Origin::NONE, left, right).unwrap();
    append(&mut b3, block, sum);
    let ret = b3.add_return(Origin::NONE, Some(sum)).unwrap();
    append(&mut b3, block, ret);

    let selected = select_b3(&b3).unwrap();
    let sum_dst = selected.procedure.blocks[0]
        .insts
        .iter()
        .find_map(|inst| match inst.op {
            Op::Add { dst, .. } => Some(dst),
            _ => None,
        })
        .unwrap();
    let mut options = selected.allocate_options();
    options.gp.precolored.insert(sum_dst, 2);
    let allocated = try_allocate_with(&selected.procedure, options).unwrap();
    let lowering = lower(&selected.procedure, &allocated).unwrap();
    let expected = [
        0xa9bf_7bfd,
        0x9100_03fd,
        0x8b01_0002,
        0xaa02_03e0,
        0xa8c1_7bfd,
        0xd65f_03c0,
    ];
    assert_eq!(words(&lowering.bytes), expected);
    assert_eq!(lowering.metrics.words, expected.len());
    let mut machine = Machine::new(0x1000);
    machine.gp[0] = 5;
    machine.gp[1] = 7;
    let stop = machine.run(&lowering.bytes, 0, 200).unwrap();
    assert_eq!(stop, Stop::Ret);
    assert_eq!(machine.gp[0], 12);
}

#[test]
fn an_ssa_phi_swap_uses_a_scratch_cycle_breaker() {
    let a = Tmp::gp(1);
    let b = Tmp::gp(2);
    let out = Tmp::gp(3);
    let function = SsaFunction::new(
        Vec::new(),
        vec![
            SsaBlock::new(
                Vec::new(),
                vec![
                    Op::MoveImm {
                        dst: a,
                        value: 1,
                        width: 8,
                    },
                    Op::MoveImm {
                        dst: b,
                        value: 2,
                        width: 8,
                    },
                ],
                SsaTerm::Jump(1),
            ),
            SsaBlock::new(
                vec![
                    SsaPhi::new(a, 8, vec![(0, b)]),
                    SsaPhi::new(b, 8, vec![(0, a)]),
                ],
                vec![Op::Add {
                    dst: out,
                    left: a,
                    right: b,
                    width: 8,
                }],
                SsaTerm::Ret(Some(out)),
            ),
        ],
    );
    let selected = select_ssa(&function).unwrap();
    assert!(selected.procedure.blocks[0].insts.len() > 3);
    let allocated = selected.allocate().unwrap();
    let lowering = lower(&selected.procedure, &allocated).unwrap();
    let linked = lowering.link().unwrap();
    let machine = run_to_ret(&linked.bytes);
    assert_eq!(machine.gp[0], 3);
}

#[test]
fn block_layout_preserves_a_direct_call_record() {
    let words = [b(12).unwrap(), bl(0).unwrap(), RET, RET];
    let mut bytes = Vec::new();
    for word in words {
        bytes.extend_from_slice(&word.to_le_bytes());
    }
    let mut input = LinkInput::new(bytes, vec![0, 4, 12]);
    input.calls.push(DirectCall {
        word: 1,
        symbol: 11,
        external: true,
    });
    input.stack_maps.push(StackMap {
        word: 1,
        live: vec![2],
    });
    let linked = link_layout(input).unwrap();
    assert_eq!(linked.veneers.len(), 1);
    assert_eq!(linked.veneers[0].call_word, 1);
    assert_eq!(linked.veneers[0].veneer_word, 3);
    assert_eq!(linked.stack_maps[0].word, 1);
    assert_eq!(linked.literals[0].word, 5);
    assert!(linked.relocations.iter().any(|relocation| {
        relocation.word == 5
            && relocation.symbol == 11
            && relocation.kind == RelocationKind::Absolute64
    }));
}

#[test]
fn block_layout_refuses_implicit_fallthrough_and_inner_branches() {
    let t = Tmp::gp(1);
    let fallthrough = Procedure::new([
        AirBlock::new(
            [Op::MoveImm {
                dst: t,
                value: 1,
                width: 8,
            }],
            [1],
        ),
        AirBlock::new([Op::Ret], []),
    ]);
    let mut options = fallthrough.allocate_options();
    options.gp.precolored.insert(t, 0);
    let allocated = allocate_with(&fallthrough, options);
    let lowering = lower(&fallthrough, &allocated).unwrap();
    assert!(matches!(
        lowering.link_layout(),
        Err(LinkError::LayoutImplicitFallthrough(0))
    ));

    let inner = Procedure::new([
        AirBlock::new(
            [
                Op::MoveImm {
                    dst: t,
                    value: 1,
                    width: 8,
                },
                Op::CmpImm {
                    left: t,
                    value: 0,
                    width: 8,
                },
                Op::BranchCond {
                    condition: Condition::Ne,
                    target: 1,
                },
                Op::Ret,
            ],
            [1],
        ),
        AirBlock::new([Op::Ret], []),
    ]);
    let mut options = inner.allocate_options();
    options.gp.precolored.insert(t, 0);
    let allocated = allocate_with(&inner, options);
    let lowering = lower(&inner, &allocated).unwrap();
    assert!(matches!(
        lowering.link_layout(),
        Err(LinkError::LayoutInnerBranch(0))
    ));
}

#[test]
fn link_metadata_and_negative_targets_are_checked() {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&RET.to_le_bytes());
    let mut metadata = LinkInput::new(bytes.clone(), vec![0]);
    metadata.origins.push(LinkOrigin {
        word: 5,
        bytecode_index: 1,
    });
    assert_eq!(link(metadata), Err(LinkError::Metadata(5)));

    let mut negative = Vec::new();
    negative.extend_from_slice(&b(-8).unwrap().to_le_bytes());
    let input = LinkInput::new(negative, vec![0]);
    assert_eq!(
        link(input.clone()),
        Err(LinkError::NegativeTarget {
            word: 0,
            offset: -8
        })
    );
    assert_eq!(
        layout_blocks(input),
        Err(LinkError::NegativeTarget {
            word: 0,
            offset: -8
        })
    );
}

#[test]
fn a_phi_swap_uses_a_reserved_stack_slot_under_pressure() {
    let a = Tmp::gp(1);
    let b = Tmp::gp(2);
    let out = Tmp::gp(3);
    let function = SsaFunction::new(
        Vec::new(),
        vec![
            SsaBlock::new(
                Vec::new(),
                vec![
                    Op::MoveImm {
                        dst: a,
                        value: 1,
                        width: 8,
                    },
                    Op::MoveImm {
                        dst: b,
                        value: 2,
                        width: 8,
                    },
                ],
                SsaTerm::Jump(1),
            ),
            SsaBlock::new(
                vec![
                    SsaPhi::new(a, 8, vec![(0, b)]),
                    SsaPhi::new(b, 8, vec![(0, a)]),
                ],
                vec![Op::Add {
                    dst: out,
                    left: a,
                    right: b,
                    width: 8,
                }],
                SsaTerm::Ret(Some(out)),
            ),
        ],
    );
    let selected = select_ssa(&function).unwrap();
    let mut options = selected.allocate_options();
    options.gp.palette.clear();
    options.gp.precolored.insert(a, 0);
    options.gp.precolored.insert(b, 1);
    options.gp.precolored.insert(out, 2);
    let allocated = try_allocate_with(&selected.procedure, options).unwrap();
    let lowering = lower(&selected.procedure, &allocated).unwrap();
    assert_eq!(lowering.frame.scratch_area, 16);
    assert_eq!(lowering.metrics.scratch_bytes, 16);
    assert_eq!(lowering.metrics.spills, 0);
    let linked = lowering.link().unwrap();
    let machine = run_to_ret(&linked.bytes);
    assert_eq!(machine.gp[2], 3);
}

#[test]
fn a_frame_with_a_scratch_area_places_saves_above_it() {
    let plan = plan_frame_with_areas(16, &[19], &[], 16, 16).unwrap();
    assert_eq!(plan.call_area, 16);
    assert_eq!(plan.scratch_area, 16);
    assert_eq!(plan.save_area, 16);
    assert_eq!(plan.frame_size, 64);
    assert_eq!(plan.saves[0].offset_from_sp, 32);
    assert_eq!(plan.spill_offset(-8, 8), Ok(56));
}

#[test]
fn f32_instruction_words_match_the_assembler_oracle() {
    let cases: &[(u32, &str)] = &[
        (fadd_single(0, 1, 2).unwrap(), "fadd s0, s1, s2"),
        (fsub_single(3, 4, 5).unwrap(), "fsub s3, s4, s5"),
        (fmul_single(6, 7, 8).unwrap(), "fmul s6, s7, s8"),
        (fdiv_single(9, 10, 11).unwrap(), "fdiv s9, s10, s11"),
        (fneg_single(0, 1).unwrap(), "fneg s0, s1"),
        (fabs_single(2, 3).unwrap(), "fabs s2, s3"),
        (fsqrt_single(4, 5).unwrap(), "fsqrt s4, s5"),
        (fcmp_single(0, 1).unwrap(), "fcmp s0, s1"),
        (fmov_single(0, 1).unwrap(), "fmov s0, s1"),
        (fmov_single_from_gpr(0, 1).unwrap(), "fmov s0, w1"),
        (fmov_gpr_from_single(0, 1).unwrap(), "fmov w0, s1"),
        (scvtf_single(0, 1, 4).unwrap(), "scvtf s0, w1"),
        (fcvtzs_single(0, 1, 4).unwrap(), "fcvtzs w0, s1"),
        (ldr_single(0, 1, 8).unwrap(), "ldr s0, [x1, #8]"),
        (str_single(0, 1, 8).unwrap(), "str s0, [x1, #8]"),
    ];
    let expected = [
        0x1e22_2820,
        0x1e25_3883,
        0x1e28_08e6,
        0x1e2b_1949,
        0x1e21_4020,
        0x1e20_c062,
        0x1e21_c0a4,
        0x1e21_2000,
        0x1e20_4020,
        0x1e27_0020,
        0x1e26_0020,
        0x1e22_0020,
        0x1e38_0020,
        0xbd40_0820,
        0xbd00_0820,
    ];
    assert_eq!(cases.len(), expected.len());
    for ((word, text), expected) in cases.iter().zip(expected) {
        assert_eq!(*word, expected, "{text}");
    }
}

#[test]
fn the_decoder_runs_f32_arithmetic_conversions_and_memory() {
    let bits = Tmp::gp(1);
    let base = Tmp::gp(2);
    let int = Tmp::gp(3);
    let d0 = Tmp::fp(1);
    let d1 = Tmp::fp(2);
    let d2 = Tmp::fp(3);
    let d3 = Tmp::fp(4);
    let d4 = Tmp::fp(5);
    let procedure = Procedure::new([AirBlock::new(
        [
            Op::MoveImm {
                dst: bits,
                value: i64::from(1.5f32.to_bits()),
                width: 4,
            },
            Op::FMoveFromGpr32 {
                dst: d0,
                source: bits,
            },
            Op::MoveImm {
                dst: bits,
                value: i64::from(2.5f32.to_bits()),
                width: 4,
            },
            Op::FMoveFromGpr32 {
                dst: d1,
                source: bits,
            },
            Op::FAdd32 {
                dst: d2,
                left: d0,
                right: d1,
            },
            Op::FNeg32 {
                dst: d3,
                source: d2,
            },
            Op::FAbs32 {
                dst: d3,
                source: d3,
            },
            Op::FSqrt32 {
                dst: d0,
                source: d2,
            },
            Op::MoveImm {
                dst: int,
                value: 9,
                width: 8,
            },
            Op::Scvtf32 {
                dst: d1,
                source: int,
                width: 8,
            },
            Op::Fcvtzs32 {
                dst: int,
                source: d1,
                width: 8,
            },
            Op::FMoveToGpr32 {
                dst: bits,
                source: d0,
            },
            Op::StoreSingle {
                source: d2,
                base,
                offset: 0,
            },
            Op::LoadSingle {
                dst: d4,
                base,
                offset: 0,
            },
            Op::Ret,
        ],
        [],
    )]);
    let mut options = procedure.allocate_options();
    for (tmp, register) in [(bits, 0), (base, 5), (int, 6)] {
        options.gp.precolored.insert(tmp, register);
    }
    for (tmp, register) in [(d0, 0), (d1, 1), (d2, 2), (d3, 3), (d4, 4)] {
        options.fp.precolored.insert(tmp, register);
    }
    let allocated = try_allocate_with(&procedure, options).unwrap();
    let lowering = lower(&procedure, &allocated).unwrap();
    let linked = lowering.link().unwrap();
    let mut machine = Machine::new(0x1000);
    machine.gp[5] = 0x2000;
    let stop = machine.run(&linked.bytes, 0, 500).unwrap();
    assert_eq!(stop, Stop::Ret);
    assert_eq!(machine.fp[0] as u32, 2.0f32.to_bits());
    assert_eq!(machine.fp[1] as u32, 9.0f32.to_bits());
    assert_eq!(machine.fp[2] as u32, 4.0f32.to_bits());
    assert_eq!(machine.fp[3] as u32, 4.0f32.to_bits());
    assert_eq!(machine.fp[4] as u32, 4.0f32.to_bits());
    assert_eq!(machine.gp[6], 9);
    assert_eq!(machine.gp[0] as u32, 2.0f32.to_bits());
}

#[test]
fn a_selected_b3_float_sum_reaches_s0() {
    let mut b3 = B3Procedure::new();
    let block = b3.append_block();
    let constant = b3.add_const_float(Origin::NONE, 1.5);
    append(&mut b3, block, constant);
    let argument = b3.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    append(&mut b3, block, argument);
    let converted = b3.add_itof(Origin::NONE, argument).unwrap();
    append(&mut b3, block, converted);
    let sum = b3.add_add(Origin::NONE, constant, converted).unwrap();
    append(&mut b3, block, sum);
    let ret = b3.add_return(Origin::NONE, Some(sum)).unwrap();
    append(&mut b3, block, ret);

    let selected = select_b3(&b3).unwrap();
    let allocated = selected.allocate().unwrap();
    let lowering = lower(&selected.procedure, &allocated).unwrap();
    let linked = lowering.link().unwrap();
    let mut machine = Machine::new(0x1000);
    machine.gp[0] = 2;
    let stop = machine.run(&linked.bytes, 0, 300).unwrap();
    assert_eq!(stop, Stop::Ret);
    assert_eq!(machine.fp[0] as u32, 3.5f32.to_bits());
}

fn switch_function(cases: Vec<(i64, u32)>, default: u32, dense: bool) -> SsaFunction {
    let value = Tmp::gp(0);
    let out = Tmp::gp(1);
    let mut blocks = vec![SsaBlock::new(
        Vec::new(),
        Vec::new(),
        SsaTerm::Switch {
            value,
            cases,
            default,
            dense,
        },
    )];
    for (index, amount) in [10i64, 20, 30, 40].into_iter().enumerate() {
        blocks.push(SsaBlock::new(
            Vec::new(),
            vec![Op::MoveImm {
                dst: out,
                value: amount,
                width: 8,
            }],
            SsaTerm::Ret(Some(out)),
        ));
        let _ = index;
    }
    SsaFunction::new(vec![value], blocks)
}

#[test]
fn an_ssa_sparse_switch_selects_cases_and_default() {
    let function = switch_function(vec![(1, 1), (2, 2), (3, 3)], 4, false);
    let selected = select_ssa(&function).unwrap();
    let allocated = selected.allocate().unwrap();
    let lowering = lower(&selected.procedure, &allocated).unwrap();
    let linked = lowering.link_layout().unwrap();
    for (input, expected) in [(1u64, 10u64), (2, 20), (3, 30), (5, 40)] {
        let mut machine = Machine::new(0x1000);
        machine.gp[0] = input;
        let stop = machine.run(&linked.bytes, 0, 400).unwrap();
        assert_eq!(stop, Stop::Ret, "input {input}");
        assert_eq!(machine.gp[0], expected, "input {input}");
    }
}

#[test]
fn an_ssa_dense_switch_uses_signed_range_guards() {
    let function = switch_function(vec![(-2, 1), (0, 2), (2, 3)], 4, true);
    let selected = select_ssa(&function).unwrap();
    let allocated = selected.allocate().unwrap();
    let lowering = lower(&selected.procedure, &allocated).unwrap();
    let linked = lowering.link_layout().unwrap();
    assert_eq!(linked.tables.len(), 1);
    assert_eq!(linked.tables[0].entries.len(), 5);
    let base_word = linked.tables[0].base_word;
    for &(entry_word, target) in &linked.tables[0].entries {
        let value = u64::from_le_bytes(
            linked.bytes[entry_word * 4..entry_word * 4 + 8]
                .try_into()
                .unwrap(),
        ) as i64;
        let target_word = (linked.blocks[target as usize] as usize) / 4;
        assert_eq!(value, (target_word as i64 - base_word as i64) * 4);
    }
    for (input, expected) in [
        ((-2i64) as u64, 10u64),
        (0, 20),
        (2, 30),
        (3, 40),
        ((-5i64) as u64, 40),
    ] {
        let mut machine = Machine::new(0x1000);
        machine.gp[0] = input;
        let stop = machine.run(&linked.bytes, 0, 600).unwrap();
        assert_eq!(stop, Stop::Ret, "input {input}");
        assert_eq!(machine.gp[0], expected, "input {input}");
    }
    let expanded = relax_linked(
        linked,
        LinkOptions {
            conditional_range_words: 0,
            ..LinkOptions::default()
        },
    )
    .unwrap();
    assert_eq!(expanded.tables.len(), 1);
    assert!(!expanded.adrs.is_empty());
    let mut machine = Machine::new(0x1000);
    machine.gp[0] = (-2i64) as u64;
    let stop = machine.run(&expanded.bytes, 0, 600).unwrap();
    assert_eq!(stop, Stop::Ret);
    assert_eq!(machine.gp[0], 10);
}

#[test]
fn a_switch_case_transfers_phi_values() {
    let value = Tmp::gp(0);
    let y = Tmp::gp(1);
    let out = Tmp::gp(2);
    let function = SsaFunction::new(
        vec![value],
        vec![
            SsaBlock::new(
                Vec::new(),
                Vec::new(),
                SsaTerm::Switch {
                    value,
                    cases: vec![(1, 1)],
                    default: 2,
                    dense: false,
                },
            ),
            SsaBlock::new(
                vec![SsaPhi::new(y, 8, vec![(0, value)])],
                vec![Op::Add {
                    dst: out,
                    left: y,
                    right: value,
                    width: 8,
                }],
                SsaTerm::Ret(Some(out)),
            ),
            SsaBlock::new(
                Vec::new(),
                vec![Op::MoveImm {
                    dst: out,
                    value: 99,
                    width: 8,
                }],
                SsaTerm::Ret(Some(out)),
            ),
        ],
    );
    let selected = select_ssa(&function).unwrap();
    let allocated = selected.allocate().unwrap();
    let lowering = lower(&selected.procedure, &allocated).unwrap();
    let linked = lowering.link_layout().unwrap();
    let mut machine = Machine::new(0x1000);
    machine.gp[0] = 1;
    let stop = machine.run(&linked.bytes, 0, 400).unwrap();
    assert_eq!(stop, Stop::Ret);
    assert_eq!(machine.gp[0], 2);
}

#[test]
fn a_duplicate_switch_case_is_refused() {
    let function = switch_function(vec![(1, 1), (1, 2)], 3, false);
    assert_eq!(select_ssa(&function), Err(SsaError::DuplicateCase(1)));
}

#[test]
fn an_external_tail_call_gets_a_veneered_literal() {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&b(0).unwrap().to_le_bytes());
    bytes.extend_from_slice(&RET.to_le_bytes());
    let mut input = LinkInput::new(bytes, vec![0]);
    input.tail_calls.push(DirectCall {
        word: 0,
        symbol: 9,
        external: true,
    });
    let linked = link(input).unwrap();
    assert_eq!(linked.tail_veneers.len(), 1);
    assert_eq!(linked.tail_veneers[0].call_word, 0);
    assert_eq!(linked.tail_veneers[0].veneer_word, 2);
    assert_eq!(linked.literals[0].word, 4);
    assert!(linked.relocations.iter().any(|relocation| {
        relocation.word == 0 && relocation.symbol == 9 && relocation.kind == RelocationKind::Tail26
    }));
    assert!(linked.relocations.iter().any(|relocation| {
        relocation.word == 4
            && relocation.symbol == 9
            && relocation.kind == RelocationKind::Absolute64
    }));
    let decoded = decode(&linked.bytes[..16]).unwrap();
    assert_eq!(decoded[0], Decoded::Branch { offset: 8 });
    assert_eq!(decoded[1], Decoded::Ret);
    assert_eq!(decoded[2], Decoded::LoadLiteral { dst: 16, offset: 8 });
    assert_eq!(decoded[3], Decoded::Br { register: 16 });
}

#[test]
fn a_tail_call_record_that_does_not_name_a_branch_is_refused() {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&b(0).unwrap().to_le_bytes());
    bytes.extend_from_slice(&RET.to_le_bytes());
    let mut input = LinkInput::new(bytes, vec![0]);
    input.tail_calls.push(DirectCall {
        word: 1,
        symbol: 9,
        external: true,
    });
    assert_eq!(link(input), Err(LinkError::NotTailCall(1)));
}

#[test]
fn an_empty_switch_uses_the_default_edge_and_phi_transfer() {
    let value = Tmp::gp(0);
    let y = Tmp::gp(1);
    let out = Tmp::gp(2);
    let function = SsaFunction::new(
        vec![value],
        vec![
            SsaBlock::new(
                Vec::new(),
                Vec::new(),
                SsaTerm::Switch {
                    value,
                    cases: Vec::new(),
                    default: 1,
                    dense: false,
                },
            ),
            SsaBlock::new(
                vec![SsaPhi::new(y, 8, vec![(0, value)])],
                vec![Op::Add {
                    dst: out,
                    left: y,
                    right: value,
                    width: 8,
                }],
                SsaTerm::Ret(Some(out)),
            ),
        ],
    );
    let selected = select_ssa(&function).unwrap();
    let allocated = selected.allocate().unwrap();
    let lowering = lower(&selected.procedure, &allocated).unwrap();
    let linked = lowering.link_layout().unwrap();
    let mut machine = Machine::new(0x1000);
    machine.gp[0] = 5;
    let stop = machine.run(&linked.bytes, 0, 300).unwrap();
    assert_eq!(stop, Stop::Ret);
    assert_eq!(machine.gp[0], 10);
}

#[test]
fn f32_compare_flags_drive_a_conditional_branch() {
    let bits = Tmp::gp(1);
    let out = Tmp::gp(2);
    let d0 = Tmp::fp(1);
    let d1 = Tmp::fp(2);
    let procedure = Procedure::new([
        AirBlock::new(
            [
                Op::MoveImm {
                    dst: bits,
                    value: i64::from(1.5f32.to_bits()),
                    width: 4,
                },
                Op::FMoveFromGpr32 {
                    dst: d0,
                    source: bits,
                },
                Op::MoveImm {
                    dst: bits,
                    value: i64::from(2.5f32.to_bits()),
                    width: 4,
                },
                Op::FMoveFromGpr32 {
                    dst: d1,
                    source: bits,
                },
                Op::FCmp32 {
                    left: d0,
                    right: d1,
                },
                Op::BranchCond {
                    condition: Condition::Lt,
                    target: 1,
                },
                Op::Branch { target: 2 },
            ],
            [1, 2],
        ),
        AirBlock::new(
            [
                Op::MoveImm {
                    dst: out,
                    value: 20,
                    width: 8,
                },
                Op::Branch { target: 2 },
            ],
            [2],
        ),
        AirBlock::new([Op::Ret], []),
    ]);
    let mut options = procedure.allocate_options();
    options.gp.precolored.insert(bits, 0);
    options.gp.precolored.insert(out, 1);
    options.fp.precolored.insert(d0, 0);
    options.fp.precolored.insert(d1, 1);
    let allocated = allocate_with(&procedure, options);
    let lowering = lower(&procedure, &allocated).unwrap();
    let linked = lowering.link_layout().unwrap();
    let machine = run_to_ret(&linked.bytes);
    assert_eq!(machine.gp[1], 20);
}

#[test]
fn fcsel_words_match_the_assembler_oracle() {
    assert_eq!(fcsel_double(0, 1, 2, Condition::Eq).unwrap(), 0x1e62_0c20);
    assert_eq!(fcsel_single(3, 4, 5, Condition::Ne).unwrap(), 0x1e25_1c83);
    assert_eq!(
        decode_word(0x1e62_0c20),
        Ok(Decoded::FCsel {
            dst: 0,
            left: 1,
            right: 2,
            condition: Condition::Eq as u8,
        })
    );
}

#[test]
fn a_selected_b3_float_compare_and_select_reaches_d0() {
    let mut b3 = B3Procedure::new();
    let block = b3.append_block();
    let left = b3.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    append(&mut b3, block, left);
    let right = b3.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    append(&mut b3, block, right);
    let left = b3.add_itod(Origin::NONE, left).unwrap();
    append(&mut b3, block, left);
    let right = b3.add_itod(Origin::NONE, right).unwrap();
    append(&mut b3, block, right);
    let less = b3
        .add_equal_or_unordered(Origin::NONE, left, right)
        .unwrap();
    append(&mut b3, block, less);
    let when_true = b3.add_const_double(Origin::NONE, 1.5);
    append(&mut b3, block, when_true);
    let when_false = b3.add_const_double(Origin::NONE, 2.5);
    append(&mut b3, block, when_false);
    let selected_value = b3
        .add_select(Origin::NONE, less, when_true, when_false)
        .unwrap();
    append(&mut b3, block, selected_value);
    let ret = b3.add_return(Origin::NONE, Some(selected_value)).unwrap();
    append(&mut b3, block, ret);

    let selected = select_b3(&b3).unwrap();
    let allocated = selected.allocate().unwrap();
    let lowering = lower(&selected.procedure, &allocated).unwrap();
    let linked = lowering.link().unwrap();
    let mut machine = Machine::new(0x1000);
    machine.gp[0] = 1;
    machine.gp[1] = 1;
    let stop = machine.run(&linked.bytes, 0, 500).unwrap();
    assert_eq!(stop, Stop::Ret);
    assert_eq!(machine.fp[0], 1.5f64.to_bits());
}

#[test]
fn a_selected_b3_equal_or_unordered_handles_nan() {
    let mut b3 = B3Procedure::new();
    let block = b3.append_block();
    let argument = b3.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    append(&mut b3, block, argument);
    let value = b3.add_itod(Origin::NONE, argument).unwrap();
    append(&mut b3, block, value);
    let nan = b3.add_const_double(Origin::NONE, f64::NAN);
    append(&mut b3, block, nan);
    let unordered = b3.add_equal_or_unordered(Origin::NONE, value, nan).unwrap();
    append(&mut b3, block, unordered);
    let one = b3.add_const32(Origin::NONE, 1);
    append(&mut b3, block, one);
    let zero = b3.add_const32(Origin::NONE, 0);
    append(&mut b3, block, zero);
    let selected_value = b3.add_select(Origin::NONE, unordered, one, zero).unwrap();
    append(&mut b3, block, selected_value);
    let ret = b3.add_return(Origin::NONE, Some(selected_value)).unwrap();
    append(&mut b3, block, ret);

    let selected = select_b3(&b3).unwrap();
    let allocated = selected.allocate().unwrap();
    let lowering = lower(&selected.procedure, &allocated).unwrap();
    let linked = lowering.link().unwrap();
    let mut machine = Machine::new(0x1000);
    machine.gp[0] = 1;
    let stop = machine.run(&linked.bytes, 0, 500).unwrap();
    assert_eq!(stop, Stop::Ret);
    assert_eq!(machine.gp[0], 1);
}

#[test]
fn an_ordered_fp_compare_selects_a_double() {
    let bits = Tmp::gp(1);
    let d0 = Tmp::fp(1);
    let d1 = Tmp::fp(2);
    let d2 = Tmp::fp(3);
    let procedure = Procedure::new([AirBlock::new(
        [
            Op::MoveImm {
                dst: bits,
                value: 1.5f64.to_bits() as i64,
                width: 8,
            },
            Op::FMoveFromGpr {
                dst: d0,
                source: bits,
            },
            Op::MoveImm {
                dst: bits,
                value: 2.5f64.to_bits() as i64,
                width: 8,
            },
            Op::FMoveFromGpr {
                dst: d1,
                source: bits,
            },
            Op::FCmp {
                left: d0,
                right: d1,
            },
            Op::FCsel {
                dst: d2,
                left: d0,
                right: d1,
                condition: Condition::Lt,
            },
            Op::Ret,
        ],
        [],
    )]);
    let mut options = procedure.allocate_options();
    options.gp.precolored.insert(bits, 0);
    options.fp.precolored.insert(d0, 0);
    options.fp.precolored.insert(d1, 1);
    options.fp.precolored.insert(d2, 2);
    let allocated = try_allocate_with(&procedure, options).unwrap();
    let lowering = lower(&procedure, &allocated).unwrap();
    let linked = lowering.link().unwrap();
    let machine = run_to_ret(&linked.bytes);
    assert_eq!(machine.fp[2], 1.5f64.to_bits());
}

#[test]
fn a_fp64_phi_swap_uses_the_reserved_scratch_under_pressure() {
    let a = Tmp::fp(1);
    let b = Tmp::fp(2);
    let out = Tmp::fp(3);
    let function = SsaFunction::new(
        vec![a, b],
        vec![
            SsaBlock::new(Vec::new(), Vec::new(), SsaTerm::Jump(1)),
            SsaBlock::new(
                vec![
                    SsaPhi::new(a, 8, vec![(0, b)]),
                    SsaPhi::new(b, 8, vec![(0, a)]),
                ],
                vec![Op::FAdd {
                    dst: out,
                    left: a,
                    right: b,
                }],
                SsaTerm::Ret(Some(out)),
            ),
        ],
    );
    let selected = select_ssa(&function).unwrap();
    let mut options = selected.allocate_options();
    options.fp.palette.clear();
    options.fp.precolored.insert(out, 3);
    let allocated = try_allocate_with(&selected.procedure, options).unwrap();
    let lowering = lower(&selected.procedure, &allocated).unwrap();
    assert_eq!(lowering.metrics.scratch_bytes, 16);
    let linked = lowering.link().unwrap();
    let mut machine = Machine::new(0x1000);
    machine.fp[1] = 1.5f64.to_bits();
    machine.fp[2] = 2.5f64.to_bits();
    let stop = machine.run(&linked.bytes, 0, 300).unwrap();
    assert_eq!(stop, Stop::Ret);
    assert_eq!(machine.fp[0], 4.0f64.to_bits());
}

#[test]
fn an_f32_phi_swap_uses_a_four_byte_scratch_slot() {
    let a = Tmp::fp(1);
    let b = Tmp::fp(2);
    let out = Tmp::fp(3);
    let function = SsaFunction::new(
        vec![a, b],
        vec![
            SsaBlock::new(Vec::new(), Vec::new(), SsaTerm::Jump(1)),
            SsaBlock::new(
                vec![
                    SsaPhi::new(a, 4, vec![(0, b)]),
                    SsaPhi::new(b, 4, vec![(0, a)]),
                ],
                vec![Op::FAdd32 {
                    dst: out,
                    left: a,
                    right: b,
                }],
                SsaTerm::Ret(Some(out)),
            ),
        ],
    );
    let selected = select_ssa(&function).unwrap();
    let mut options = selected.allocate_options();
    options.fp.palette.clear();
    options.fp.precolored.insert(out, 3);
    let allocated = try_allocate_with(&selected.procedure, options).unwrap();
    let lowering = lower(&selected.procedure, &allocated).unwrap();
    let linked = lowering.link().unwrap();
    let mut machine = Machine::new(0x1000);
    machine.fp[1] = u64::from(1.5f32.to_bits());
    machine.fp[2] = u64::from(2.5f32.to_bits());
    let stop = machine.run(&linked.bytes, 0, 300).unwrap();
    assert_eq!(stop, Stop::Ret);
    assert_eq!(machine.fp[0] as u32, 4.0f32.to_bits());
}

#[test]
fn far_conditional_expansion_remaps_metadata_and_runs() {
    let cond = Tmp::gp(1);
    let out = Tmp::gp(2);
    let procedure = Procedure::new([
        AirBlock::new(
            [
                Op::MoveImm {
                    dst: cond,
                    value: 1,
                    width: 8,
                },
                Op::CmpImm {
                    left: cond,
                    value: 0,
                    width: 8,
                },
                Op::BranchCond {
                    condition: Condition::Ne,
                    target: 1,
                },
                Op::Branch { target: 2 },
            ],
            [1, 2],
        ),
        AirBlock::new(
            [
                Op::MoveImm {
                    dst: out,
                    value: 10,
                    width: 8,
                },
                Op::Branch { target: 3 },
            ],
            [3],
        ),
        AirBlock::new(
            [
                Op::MoveImm {
                    dst: out,
                    value: 20,
                    width: 8,
                },
                Op::Branch { target: 3 },
            ],
            [3],
        ),
        AirBlock::new([Op::Ret], []),
    ]);
    let mut options = procedure.allocate_options();
    options.gp.precolored.insert(cond, 0);
    options.gp.precolored.insert(out, 1);
    let allocated = allocate_with(&procedure, options);
    let lowering = lower(&procedure, &allocated).unwrap();
    let end_word = (lowering.block_offsets[3] as usize) / 4;
    let mut input = LinkInput::from_lowering(&lowering);
    input.origins.push(LinkOrigin {
        word: end_word,
        bytecode_index: 3,
    });
    input.stack_maps.push(StackMap {
        word: end_word,
        live: vec![1],
    });
    input.register_locations.push(RegisterLocation {
        word: end_word,
        register: 1,
        slot: -8,
    });
    input.relocations.push(Relocation {
        word: end_word,
        symbol: 4,
        kind: RelocationKind::Call26,
    });
    let linked = link_with_options(
        input,
        LinkOptions {
            conditional_range_words: 0,
            ..LinkOptions::default()
        },
    )
    .unwrap();
    assert!(
        linked
            .branches
            .iter()
            .any(|branch| branch.form == BranchForm::Expanded)
    );
    assert_eq!(linked.origins[0].word, (linked.blocks[3] as usize) / 4);
    assert_eq!(linked.stack_maps[0].word, (linked.blocks[3] as usize) / 4);
    assert_eq!(
        linked.register_locations[0].word,
        (linked.blocks[3] as usize) / 4
    );
    assert_eq!(linked.relocations[0].word, (linked.blocks[3] as usize) / 4);
    let machine = run_to_ret(&linked.bytes);
    assert_eq!(machine.gp[1], 10);
}

#[test]
fn far_compare_zero_expansion_runs() {
    let value = Tmp::gp(1);
    let out = Tmp::gp(2);
    let procedure = Procedure::new([
        AirBlock::new(
            [
                Op::MoveImm {
                    dst: value,
                    value: 0,
                    width: 8,
                },
                Op::BranchZero {
                    value,
                    width: 8,
                    non_zero: false,
                    target: 1,
                },
                Op::Branch { target: 2 },
            ],
            [1, 2],
        ),
        AirBlock::new(
            [
                Op::MoveImm {
                    dst: out,
                    value: 10,
                    width: 8,
                },
                Op::Branch { target: 3 },
            ],
            [3],
        ),
        AirBlock::new(
            [
                Op::MoveImm {
                    dst: out,
                    value: 20,
                    width: 8,
                },
                Op::Branch { target: 3 },
            ],
            [3],
        ),
        AirBlock::new([Op::Ret], []),
    ]);
    let mut options = procedure.allocate_options();
    options.gp.precolored.insert(value, 0);
    options.gp.precolored.insert(out, 1);
    let allocated = allocate_with(&procedure, options);
    let lowering = lower(&procedure, &allocated).unwrap();
    let linked = link_with_options(
        LinkInput::from_lowering(&lowering),
        LinkOptions {
            conditional_range_words: 0,
            ..LinkOptions::default()
        },
    )
    .unwrap();
    assert!(
        linked
            .branches
            .iter()
            .any(|branch| branch.form == BranchForm::Expanded)
    );
    let machine = run_to_ret(&linked.bytes);
    assert_eq!(machine.gp[1], 10);
}

#[test]
fn adr_and_table_data_resolve_against_labels() {
    let mut asm = Assembler::new();
    let target = asm.label();
    asm.adr_label(0, target).unwrap();
    asm.emit(RET);
    asm.bind(target).unwrap();
    asm.emit(RET);
    let expected = [0x1000_0040, RET, RET];
    assert_eq!(words(&asm.finish().unwrap()), expected);

    let mut table = Assembler::new();
    let base = table.label();
    let target = table.label();
    table.bind(base).unwrap();
    table.table_offset(target, base);
    table.bind(target).unwrap();
    table.emit(RET);
    let expected = [8, 0, RET];
    assert_eq!(words(&table.finish().unwrap()), expected);
}

#[test]
fn block_layout_preserves_a_tail_call_record() {
    let words = [b(8).unwrap(), b(4).unwrap(), RET];
    let mut bytes = Vec::new();
    for word in words {
        bytes.extend_from_slice(&word.to_le_bytes());
    }
    let mut input = LinkInput::new(bytes, vec![0, 4, 8]);
    input.tail_calls.push(DirectCall {
        word: 1,
        symbol: 12,
        external: true,
    });
    let linked = link_layout(input).unwrap();
    assert_eq!(linked.tail_veneers.len(), 1);
    assert_eq!(linked.tail_veneers[0].call_word, 1);
    assert_eq!(linked.tail_veneers[0].veneer_word, 2);
    assert_eq!(linked.literals[0].word, 4);
    assert!(linked.relocations.iter().any(|relocation| {
        relocation.word == 1 && relocation.symbol == 12 && relocation.kind == RelocationKind::Tail26
    }));
    assert!(linked.relocations.iter().any(|relocation| {
        relocation.word == 4
            && relocation.symbol == 12
            && relocation.kind == RelocationKind::Absolute64
    }));
}

#[test]
fn a_dense_jump_table_transfers_phi_values_through_split_edges() {
    let value = Tmp::gp(0);
    let y = Tmp::gp(1);
    let out = Tmp::gp(2);
    let function = SsaFunction::new(
        vec![value],
        vec![
            SsaBlock::new(
                Vec::new(),
                Vec::new(),
                SsaTerm::Switch {
                    value,
                    cases: vec![(1, 1), (2, 1)],
                    default: 2,
                    dense: true,
                },
            ),
            SsaBlock::new(
                vec![SsaPhi::new(y, 8, vec![(0, value)])],
                vec![Op::Add {
                    dst: out,
                    left: y,
                    right: value,
                    width: 8,
                }],
                SsaTerm::Ret(Some(out)),
            ),
            SsaBlock::new(
                Vec::new(),
                vec![Op::MoveImm {
                    dst: out,
                    value: 99,
                    width: 8,
                }],
                SsaTerm::Ret(Some(out)),
            ),
        ],
    );
    let selected = select_ssa(&function).unwrap();
    assert_eq!(selected.procedure.tables.len(), 1);
    assert!(
        selected.procedure.tables[0]
            .entries
            .iter()
            .all(|entry| *entry != 1)
    );
    let allocated = selected.allocate().unwrap();
    let lowering = lower(&selected.procedure, &allocated).unwrap();
    let linked = lowering.link_layout().unwrap();
    let mut machine = Machine::new(0x1000);
    machine.gp[0] = 1;
    let stop = machine.run(&linked.bytes, 0, 400).unwrap();
    assert_eq!(stop, Stop::Ret);
    assert_eq!(machine.gp[0], 2);
}

#[test]
fn a_mixed_bank_phi_swap_uses_two_scratch_slots() {
    let ga = Tmp::gp(1);
    let gb = Tmp::gp(2);
    let fa = Tmp::fp(1);
    let fb = Tmp::fp(2);
    let out_gp = Tmp::gp(3);
    let out_fp = Tmp::fp(3);
    let function = SsaFunction::new(
        vec![ga, gb, fa, fb],
        vec![
            SsaBlock::new(Vec::new(), Vec::new(), SsaTerm::Jump(1)),
            SsaBlock::new(
                vec![
                    SsaPhi::new(ga, 8, vec![(0, gb)]),
                    SsaPhi::new(gb, 8, vec![(0, ga)]),
                    SsaPhi::new(fa, 8, vec![(0, fb)]),
                    SsaPhi::new(fb, 8, vec![(0, fa)]),
                ],
                vec![
                    Op::Add {
                        dst: out_gp,
                        left: ga,
                        right: gb,
                        width: 8,
                    },
                    Op::FAdd {
                        dst: out_fp,
                        left: fa,
                        right: fb,
                    },
                ],
                SsaTerm::Ret(Some(out_fp)),
            ),
        ],
    );
    let selected = select_ssa(&function).unwrap();
    let mut options = selected.allocate_options();
    options.gp.palette.clear();
    options.fp.palette.clear();
    options.gp.precolored.insert(out_gp, 3);
    options.fp.precolored.insert(out_fp, 3);
    let allocated = try_allocate_with(&selected.procedure, options).unwrap();
    let lowering = lower(&selected.procedure, &allocated).unwrap();
    assert_eq!(lowering.frame.scratch_area, 32);
    assert_eq!(lowering.metrics.scratch_bytes, 32);
    let linked = lowering.link().unwrap();
    let mut machine = Machine::new(0x1000);
    machine.gp[1] = 1;
    machine.gp[2] = 2;
    machine.fp[1] = 1.5f64.to_bits();
    machine.fp[2] = 2.5f64.to_bits();
    let stop = machine.run(&linked.bytes, 0, 400).unwrap();
    assert_eq!(stop, Stop::Ret);
    assert_eq!(machine.gp[3], 3);
    assert_eq!(machine.fp[3], 4.0f64.to_bits());
    assert_eq!(machine.fp[0], 4.0f64.to_bits());
}

#[test]
fn two_indirect_calls_preserve_frame_and_callee_saved_state() {
    let callee1 = Tmp::gp(1);
    let callee2 = Tmp::gp(2);
    let live = Tmp::gp(3);
    let r1 = Tmp::gp(4);
    let r2 = Tmp::gp(5);
    let out = Tmp::gp(6);
    let mut first = CallOp::new(callee1);
    first.result = CallResult::Gp { dst: r1, from: 0 };
    let mut second = CallOp::new(callee2);
    second.result = CallResult::Gp { dst: r2, from: 0 };
    let procedure = Procedure::new([AirBlock::new(
        [
            Op::MoveImm {
                dst: live,
                value: 99,
                width: 8,
            },
            Op::Call { call: first },
            Op::Call { call: second },
            Op::Add {
                dst: out,
                left: r1,
                right: r2,
                width: 8,
            },
            Op::Add {
                dst: out,
                left: out,
                right: live,
                width: 8,
            },
            Op::Ret,
        ],
        [],
    )]);
    let mut options = procedure.allocate_options();
    options.gp.precolored.insert(callee1, 3);
    options.gp.precolored.insert(callee2, 22);
    options.gp.precolored.insert(live, 19);
    options.gp.precolored.insert(r1, 20);
    options.gp.precolored.insert(r2, 21);
    options.gp.precolored.insert(out, 0);
    let allocated = try_allocate_with(&procedure, options).unwrap();
    let lowering = lower(&procedure, &allocated).unwrap();
    assert!(
        lowering
            .frame
            .saves
            .iter()
            .any(|save| { save.bank == Bank::Gp && save.register == 19 })
    );
    let linked = lowering.link().unwrap();
    let mut machine = Machine::new(0x1000);
    machine.gp[3] = 0x2000;
    machine.gp[22] = 0x3000;
    machine.gp[19] = 0x55;
    let stop = machine.run(&linked.bytes, 0, 300).unwrap();
    assert_eq!(
        stop,
        Stop::Call {
            register: 3,
            target: 0x2000
        }
    );
    let call_sp = machine.sp;
    assert_eq!(machine.gp[19], 99);
    machine.gp[0] = 10;
    let stop = machine.run(&linked.bytes, machine.pc, 300).unwrap();
    assert_eq!(
        stop,
        Stop::Call {
            register: 22,
            target: 0x3000
        }
    );
    assert_eq!(machine.sp, call_sp);
    assert_eq!(machine.gp[20], 10);
    machine.gp[0] = 20;
    let stop = machine.run(&linked.bytes, machine.pc, 300).unwrap();
    assert_eq!(stop, Stop::Ret);
    assert_eq!(machine.gp[0], 129);
    assert_eq!(machine.gp[19], 0x55);
    assert_eq!(machine.sp, 0x1000);
}

#[test]
fn veneer_and_trampoline_words_match_the_assembler_oracle() {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&bl(0).unwrap().to_le_bytes());
    bytes.extend_from_slice(&RET.to_le_bytes());
    let mut input = LinkInput::new(bytes, vec![0]);
    input.calls.push(DirectCall {
        word: 0,
        symbol: 7,
        external: true,
    });
    let linked = link(input).unwrap();
    assert_eq!(
        words(&linked.bytes),
        [0x9400_0002, RET, 0x5800_0050, 0xd61f_0200, 0, 0]
    );

    let value = Tmp::gp(1);
    let procedure = Procedure::new([
        AirBlock::new(
            [
                Op::MoveImm {
                    dst: value,
                    value: 1,
                    width: 8,
                },
                Op::Branch { target: 2 },
            ],
            [2],
        ),
        AirBlock::new([Op::Ret], []),
        AirBlock::new([Op::Ret], []),
    ]);
    let mut options = procedure.allocate_options();
    options.gp.precolored.insert(value, 0);
    let allocated = allocate_with(&procedure, options);
    let lowering = lower(&procedure, &allocated).unwrap();
    let linked = link_with_options(
        LinkInput::from_lowering(&lowering),
        LinkOptions {
            branch_range_words: 0,
            ..LinkOptions::default()
        },
    )
    .unwrap();
    assert_eq!(linked.local_veneers.len(), 1);
    assert!(
        linked
            .branches
            .iter()
            .any(|branch| branch.form == BranchForm::Trampolined)
    );
    assert_eq!(
        words(&linked.bytes),
        [
            0xa9bf_7bfd,
            0x9100_03fd,
            0xd280_0020,
            0x1400_0005,
            0xa8c1_7bfd,
            RET,
            0xa8c1_7bfd,
            RET,
            0x17ff_fffe,
        ]
    );
}

#[test]
fn unwind_intervals_survive_layout_reordering() {
    let (lowering, _, _) = linked_inversion_example(1);
    let linked = lowering.link_layout().unwrap();
    let plan = derive_unwind(&lowering, &linked).unwrap();
    assert!(intervals_are_bounded(&plan, linked.words()));
    for block in &linked.blocks {
        let word = (*block as usize) / 4;
        let interval = interval_at(&plan, word).unwrap();
        assert_eq!(interval.sp_offset, -16);
    }
    let mut previous = 0;
    for interval in &plan.intervals {
        assert!(interval.start_word >= previous || interval.start_word == 0);
        previous = interval.end_word;
    }
}

#[test]
fn dense_table_and_tail_metadata_survive_far_expansion() {
    let function = switch_function(vec![(-2, 1), (0, 2), (2, 3)], 4, true);
    let selected = select_ssa(&function).unwrap();
    let allocated = selected.allocate().unwrap();
    let lowering = lower(&selected.procedure, &allocated).unwrap();
    let code = words(&lowering.bytes);
    let mut tail_word = None;
    for (word, instruction) in code.iter().copied().enumerate() {
        if let Ok(Decoded::Branch { offset }) = decode_word(instruction) {
            let target = ((word as i64 + offset / 4) * 4) as u32;
            let next = lowering
                .block_offsets
                .iter()
                .copied()
                .find(|offset| *offset > word as u32 * 4);
            if next != Some(target) {
                tail_word = Some(word);
                break;
            }
        }
    }
    let tail_word = tail_word.unwrap();
    let mut input = LinkInput::from_lowering(&lowering);
    input.tail_calls.push(DirectCall {
        word: tail_word,
        symbol: 77,
        external: true,
    });
    let linked = link_with_options(
        input,
        LinkOptions {
            conditional_range_words: 0,
            ..LinkOptions::default()
        },
    )
    .unwrap();
    assert_eq!(linked.tables.len(), 1);
    assert!(!linked.adrs.is_empty());
    assert_eq!(linked.tail_veneers.len(), 1);
    assert_eq!(linked.literals.len(), 1);
    let word_count = linked.words();
    for offset in &linked.blocks {
        assert!((*offset as usize) / 4 < word_count);
    }
    for &(entry, target) in &linked.tables[0].entries {
        assert!(entry + 1 < word_count);
        assert!((linked.blocks[target as usize] as usize) / 4 < word_count);
    }
    let stream = words(&linked.bytes);
    for adr in &linked.adrs {
        assert!(adr.word < word_count);
        let table = &linked.tables[adr.table as usize];
        let offset = match decode_word(stream[adr.word]).unwrap() {
            Decoded::Adr { offset, .. } => offset,
            other => panic!("expected adr, got {other:?}"),
        };
        assert_eq!(adr.word as i64 * 4 + offset, table.base_word as i64 * 4);
    }
    for table in &linked.tables {
        for &(entry, target) in &table.entries {
            let value = u64::from(stream[entry]) | (u64::from(stream[entry + 1]) << 32);
            assert_eq!(
                table.base_word as i64 * 4 + value as i64,
                linked.blocks[target as usize] as i64
            );
        }
    }
    assert!(linked.tail_veneers[0].call_word < word_count);
    assert!(linked.tail_veneers[0].veneer_word < word_count);
    assert!(linked.literals[0].word + 1 < word_count);
    let literal_targets: Vec<usize> = stream
        .iter()
        .enumerate()
        .filter_map(|(word, instruction)| match decode_word(*instruction) {
            Ok(Decoded::LoadLiteral { offset, .. }) => {
                Some(((word as i64 * 4 + offset) / 4) as usize)
            }
            _ => None,
        })
        .collect();
    for literal in &linked.literals {
        assert!(literal_targets.contains(&literal.word));
    }
    assert!(
        literal_targets
            .iter()
            .all(|word| linked.literals.iter().any(|literal| literal.word == *word))
    );
}

#[test]
fn direct_calls_to_one_symbol_share_a_veneer_and_absolute_literal() {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&bl(0).unwrap().to_le_bytes());
    bytes.extend_from_slice(&bl(0).unwrap().to_le_bytes());
    bytes.extend_from_slice(&RET.to_le_bytes());
    let mut input = LinkInput::new(bytes, vec![0]);
    for word in [0, 1] {
        input.calls.push(DirectCall {
            word,
            symbol: 7,
            external: true,
        });
    }
    let linked = link(input).unwrap();
    assert_eq!(linked.veneers.len(), 2);
    assert_eq!(linked.veneers[0].veneer_word, 3);
    assert_eq!(linked.veneers[1].veneer_word, 3);
    assert_eq!(linked.literals.len(), 1);
    assert_eq!(
        linked
            .relocations
            .iter()
            .filter(|relocation| relocation.kind == RelocationKind::Absolute64)
            .count(),
        1
    );
    assert_eq!(
        linked
            .relocations
            .iter()
            .filter(|relocation| relocation.kind == RelocationKind::Call26)
            .count(),
        2
    );
}

#[test]
fn linked_validation_rejects_corrupt_metadata() {
    let bytes = RET.to_le_bytes().to_vec();
    let linked = link(LinkInput::new(bytes, vec![0])).unwrap();
    validate_linked(&linked).unwrap();

    let mut origin = linked.clone();
    origin.origins.push(LinkOrigin {
        word: 99,
        bytecode_index: 1,
    });
    assert_eq!(validate_linked(&origin), Err(LinkError::Metadata(99)));

    let mut veneer = linked.clone();
    veneer.veneers.push(VeneerRecord {
        call_word: 0,
        veneer_word: 99,
        symbol: 1,
    });
    assert_eq!(validate_linked(&veneer), Err(LinkError::Metadata(99)));

    let mut local = linked.clone();
    local.local_veneers.push(LocalVeneerRecord {
        branch_word: 0,
        veneer_word: 99,
        target_block: 0,
    });
    assert_eq!(validate_linked(&local), Err(LinkError::Metadata(99)));

    let mut cut = linked;
    cut.bytes.truncate(2);
    assert_eq!(validate_linked(&cut), Err(LinkError::Length(2)));
}

#[test]
fn table_and_adr_targets_are_bounded_and_fail_transactionally() {
    let function = switch_function(vec![(-2, 1), (0, 2), (2, 3)], 4, true);
    let selected = select_ssa(&function).unwrap();
    let allocated = selected.allocate().unwrap();
    let lowering = lower(&selected.procedure, &allocated).unwrap();

    let mut bad_table = LinkInput::from_lowering(&lowering);
    bad_table.tables[0].entries[0].1 = 99;
    assert!(matches!(link(bad_table), Err(LinkError::Metadata(_))));

    let mut bad_adr = LinkInput::from_lowering(&lowering);
    bad_adr.adrs[0].table = 99;
    assert!(matches!(link(bad_adr), Err(LinkError::Metadata(_))));

    assert_eq!(
        link(LinkInput::new(vec![0, 0, 0], vec![0])),
        Err(LinkError::Length(3))
    );
}

#[test]
fn a_local_far_branch_uses_a_shared_trampoline() {
    let out = Tmp::gp(1);
    let procedure = Procedure::new([
        AirBlock::new([Op::Branch { target: 2 }], [2]),
        AirBlock::new([Op::Ret], []),
        AirBlock::new(
            [
                Op::MoveImm {
                    dst: out,
                    value: 2,
                    width: 8,
                },
                Op::Ret,
            ],
            [],
        ),
    ]);
    let mut options = procedure.allocate_options();
    options.gp.precolored.insert(out, 0);
    let allocated = allocate_with(&procedure, options);
    let lowering = lower(&procedure, &allocated).unwrap();
    let linked = link_with_options(
        LinkInput::from_lowering(&lowering),
        LinkOptions {
            branch_range_words: 0,
            ..LinkOptions::default()
        },
    )
    .unwrap();
    assert_eq!(linked.local_veneers.len(), 1);
    assert!(
        linked
            .branches
            .iter()
            .any(|branch| branch.form == BranchForm::Trampolined)
    );
    let machine = run_to_ret(&linked.bytes);
    assert_eq!(machine.gp[0], 2);
}

#[test]
fn bounded_island_plan_partitions_blocks_and_reports_cross_edges() {
    let (lowering, _, _) = linked_inversion_example(1);
    let linked = link(LinkInput::from_lowering(&lowering)).unwrap();
    let plan = plan_islands(&linked, 4).unwrap();
    assert!(plan.islands.len() > 1);
    assert_eq!(
        plan.islands
            .iter()
            .map(|island| island.blocks.len())
            .sum::<usize>(),
        linked.blocks.len()
    );
    for island in &plan.islands {
        assert!(island.end_word.saturating_sub(island.start_word) <= 4);
    }
    assert!(!plan.cross_edges.is_empty());
    assert!(matches!(
        plan_islands(&linked, 0),
        Err(IslandError::TooLarge { .. })
    ));
}

#[test]
fn unwind_intervals_follow_prologue_epilogue_and_saves() {
    let t = Tmp::gp(1);
    let procedure = Procedure::new([AirBlock::new(
        [
            Op::MoveImm {
                dst: t,
                value: 5,
                width: 8,
            },
            Op::Ret,
        ],
        [],
    )]);
    let mut options = procedure.allocate_options();
    options.gp.precolored.insert(t, 19);
    let allocated = allocate_with(&procedure, options);
    let lowering = lower(&procedure, &allocated).unwrap();
    let linked = lowering.link().unwrap();
    let plan = derive_unwind(&lowering, &linked).unwrap();
    assert!(intervals_are_bounded(&plan, linked.words()));
    let entry = interval_at(&plan, 0).unwrap();
    assert_eq!(entry.sp_offset, 0);
    assert!(entry.saves.is_empty());
    let body = interval_at(&plan, lowering.block_offsets[0] as usize / 4).unwrap();
    assert_eq!(body.sp_offset, -32);
    assert_eq!(interval_saves(body, Bank::Gp), 1);
    let epilogue = interval_at(&plan, linked.words() - 1).unwrap();
    assert_eq!(epilogue.sp_offset, 0);
    assert!(epilogue.saves.is_empty());
    assert_eq!(plan.stack_map.frame_size, 16);
    assert_eq!(plan.stack_map.save_area, 16);
    assert!(plan.stack_map.safepoints.len() <= 1);
}

#[test]
fn unwind_rejects_empty_or_shifted_code() {
    let t = Tmp::gp(1);
    let procedure = Procedure::new([AirBlock::new(
        [
            Op::MoveImm {
                dst: t,
                value: 1,
                width: 8,
            },
            Op::Ret,
        ],
        [],
    )]);
    let allocated = allocate_with(&procedure, procedure.allocate_options());
    let lowering = lower(&procedure, &allocated).unwrap();
    let linked = lowering.link().unwrap();
    let mut empty = linked.clone();
    empty.bytes.clear();
    assert_eq!(
        derive_unwind(&lowering, &empty),
        Err(UnwindError::EmptyCode)
    );
    let mut shifted = linked;
    shifted.blocks[0] = (shifted.words() * 4) as u32;
    assert!(matches!(
        derive_unwind(&lowering, &shifted),
        Err(UnwindError::Offset(_))
    ));
}

#[test]
fn decoder_and_unwind_agree_across_a_bounded_call() {
    let callee = Tmp::gp(1);
    let live = Tmp::gp(2);
    let result = Tmp::gp(3);
    let out = Tmp::gp(4);
    let mut call = CallOp::new(callee);
    call.result = CallResult::Gp {
        dst: result,
        from: 0,
    };
    let procedure = Procedure::new([AirBlock::new(
        [
            Op::MoveImm {
                dst: live,
                value: 7,
                width: 8,
            },
            Op::Call { call },
            Op::Add {
                dst: out,
                left: result,
                right: live,
                width: 8,
            },
            Op::Ret,
        ],
        [],
    )]);
    let mut options = procedure.allocate_options();
    options.gp.precolored.insert(callee, 3);
    options.gp.precolored.insert(live, 19);
    options.gp.precolored.insert(result, 20);
    options.gp.precolored.insert(out, 0);
    let allocated = try_allocate_with(&procedure, options).unwrap();
    let lowering = lower(&procedure, &allocated).unwrap();
    let linked = lowering.link().unwrap();
    let plan = derive_unwind(&lowering, &linked).unwrap();
    assert!(intervals_are_bounded(&plan, linked.words()));
    let mut machine = Machine::new(0x1000);
    machine.gp[3] = 0x2000;
    let stop = machine.run(&linked.bytes, 0, 200).unwrap();
    assert_eq!(
        stop,
        Stop::Call {
            register: 3,
            target: 0x2000
        }
    );
    assert_eq!(machine.pc % 4, 0);
    let interval = interval_at(&plan, machine.pc / 4).unwrap();
    assert_eq!(interval.sp_offset, machine.sp as i64 - 0x1000);
    assert_eq!(
        interval.sp_offset,
        -16 - i64::from(plan.stack_map.frame_size)
    );
    assert_eq!(machine.gp[19], 7);
    machine.gp[0] = 32;
    let stop = machine.run(&linked.bytes, machine.pc, 200).unwrap();
    assert_eq!(stop, Stop::Ret);
    assert_eq!(machine.gp[0], 39);
    assert_eq!(machine.gp[19], 0);
    assert_eq!(machine.sp, 0x1000);
    assert_eq!(interval_at(&plan, linked.words() - 1).unwrap().sp_offset, 0);
}

#[test]
fn tail_calls_to_one_symbol_share_a_veneer_and_literal() {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&b(12).unwrap().to_le_bytes());
    bytes.extend_from_slice(&b(8).unwrap().to_le_bytes());
    bytes.extend_from_slice(&RET.to_le_bytes());
    bytes.extend_from_slice(&RET.to_le_bytes());
    let mut input = LinkInput::new(bytes, vec![0, 4, 8, 12]);
    for word in [0, 1] {
        input.tail_calls.push(DirectCall {
            word,
            symbol: 9,
            external: true,
        });
    }
    let linked = link(input).unwrap();
    assert_eq!(linked.tail_veneers.len(), 2);
    assert_eq!(linked.tail_veneers[0].veneer_word, 4);
    assert_eq!(linked.tail_veneers[1].veneer_word, 4);
    assert_eq!(linked.literals.len(), 1);
    assert_eq!(
        linked
            .relocations
            .iter()
            .filter(|relocation| relocation.kind == RelocationKind::Tail26)
            .count(),
        2
    );
    assert_eq!(
        linked
            .relocations
            .iter()
            .filter(|relocation| relocation.kind == RelocationKind::Absolute64)
            .count(),
        1
    );
}

#[test]
fn island_link_validates_coverage_edges_and_execution() {
    let (lowering, _, _) = linked_inversion_example(1);
    let (linked, plan) = link_islands(
        LinkInput::from_lowering(&lowering),
        LinkOptions::default(),
        4,
    )
    .unwrap();
    validate_islands(&linked, &plan).unwrap();
    assert!(plan.islands.len() > 1);
    assert!(!plan.cross_edges.is_empty());
    assert_eq!(
        plan.islands[0].start_word,
        lowering.block_offsets[0] as usize / 4
    );
    let machine = run_to_ret(&linked.bytes);
    assert_eq!(machine.gp[2], 10);

    assert_eq!(
        link_islands(
            LinkInput::from_lowering(&lowering),
            LinkOptions::default(),
            0
        ),
        Err(IslandLinkError::Island(IslandError::TooLarge {
            block: 0,
            words: 4
        }))
    );

    let mut corrupt = plan;
    corrupt.cross_edges[0].to_block = 99;
    assert_eq!(
        validate_islands(&linked, &corrupt),
        Err(IslandError::Invalid(corrupt.cross_edges[0].word))
    );
}

#[test]
fn branch_and_veneer_verifiers_accept_every_final_form() {
    let (lowering, _, _) = linked_inversion_example(1);
    let linked = link_with_options(
        LinkInput::from_lowering(&lowering),
        LinkOptions {
            conditional_range_words: 0,
            branch_range_words: 0,
        },
    )
    .unwrap();
    verify_branch_forms(&linked).unwrap();

    let value = Tmp::gp(1);
    let procedure = Procedure::new([
        AirBlock::new(
            [
                Op::MoveImm {
                    dst: value,
                    value: 1,
                    width: 8,
                },
                Op::Branch { target: 2 },
            ],
            [2],
        ),
        AirBlock::new([Op::Ret], []),
        AirBlock::new([Op::Ret], []),
    ]);
    let mut options = procedure.allocate_options();
    options.gp.precolored.insert(value, 0);
    let allocated = allocate_with(&procedure, options);
    let lowering = lower(&procedure, &allocated).unwrap();
    let trampolined = link_with_options(
        LinkInput::from_lowering(&lowering),
        LinkOptions {
            branch_range_words: 0,
            ..LinkOptions::default()
        },
    )
    .unwrap();
    verify_branch_forms(&trampolined).unwrap();

    let mut bytes = Vec::new();
    bytes.extend_from_slice(&bl(0).unwrap().to_le_bytes());
    bytes.extend_from_slice(&RET.to_le_bytes());
    let mut calls = LinkInput::new(bytes, vec![0]);
    calls.calls.push(DirectCall {
        word: 0,
        symbol: 5,
        external: true,
    });
    let direct = link(calls).unwrap();
    verify_veneers(&direct).unwrap();

    let mut bytes = Vec::new();
    bytes.extend_from_slice(&b(12).unwrap().to_le_bytes());
    bytes.extend_from_slice(&b(8).unwrap().to_le_bytes());
    bytes.extend_from_slice(&RET.to_le_bytes());
    bytes.extend_from_slice(&RET.to_le_bytes());
    let mut tails = LinkInput::new(bytes, vec![0, 4, 8, 12]);
    tails.tail_calls.push(DirectCall {
        word: 0,
        symbol: 6,
        external: true,
    });
    let tail = link(tails).unwrap();
    verify_veneers(&tail).unwrap();

    let mut bytes = Vec::new();
    bytes.extend_from_slice(&bl(4).unwrap().to_le_bytes());
    bytes.extend_from_slice(&RET.to_le_bytes());
    bytes.extend_from_slice(&b(8).unwrap().to_le_bytes());
    bytes.extend_from_slice(&RET.to_le_bytes());
    bytes.extend_from_slice(&RET.to_le_bytes());
    let mut both = LinkInput::new(bytes, vec![0, 4, 8, 12, 16]);
    both.calls.push(DirectCall {
        word: 0,
        symbol: 7,
        external: true,
    });
    both.tail_calls.push(DirectCall {
        word: 2,
        symbol: 7,
        external: true,
    });
    let linked = link(both).unwrap();
    assert_eq!(linked.veneers.len(), 1);
    assert_eq!(linked.tail_veneers.len(), 1);
    verify_veneers(&linked).unwrap();
}

#[test]
fn verifiers_reject_a_changed_branch_or_veneer_word() {
    let (lowering, _, _) = linked_inversion_example(1);
    let linked = link(LinkInput::from_lowering(&lowering)).unwrap();
    let mut bad = linked.clone();
    let record = bad
        .branches
        .iter()
        .find(|record| record.form == BranchForm::Compact)
        .or_else(|| {
            bad.branches
                .iter()
                .find(|record| record.form != BranchForm::Deleted)
        })
        .copied()
        .unwrap();
    bad.bytes[record.word * 4..record.word * 4 + 4].copy_from_slice(&RET.to_le_bytes());
    assert_eq!(
        verify_branch_forms(&bad),
        Err(LinkError::BranchMismatch(record.word))
    );

    let mut bytes = Vec::new();
    bytes.extend_from_slice(&bl(0).unwrap().to_le_bytes());
    bytes.extend_from_slice(&RET.to_le_bytes());
    let mut calls = LinkInput::new(bytes, vec![0]);
    calls.calls.push(DirectCall {
        word: 0,
        symbol: 5,
        external: true,
    });
    let mut bad = link(calls).unwrap();
    let veneer = bad.veneers[0].veneer_word;
    bad.bytes[veneer * 4..veneer * 4 + 4].copy_from_slice(&RET.to_le_bytes());
    assert_eq!(verify_veneers(&bad), Err(LinkError::BranchMismatch(veneer)));
}

fn read_u64(bytes: &[u8], word: usize) -> u64 {
    let start = word * 4;
    u64::from_le_bytes(bytes[start..start + 8].try_into().unwrap())
}

#[test]
fn symbol_bindings_patch_direct_calls_and_absolute_literals() {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&bl(0).unwrap().to_le_bytes());
    bytes.extend_from_slice(&RET.to_le_bytes());
    let mut input = LinkInput::new(bytes, vec![0]);
    input.calls.push(DirectCall {
        word: 0,
        symbol: 7,
        external: true,
    });
    let linked = link(input).unwrap();
    assert_eq!(linked.literals.len(), 1);
    assert_eq!(read_u64(&linked.bytes, linked.literals[0].word), 0);
    let plan = plan_symbol_bindings(&linked, &[SymbolBinding::new(7, 0x2000)]).unwrap();
    assert_eq!(plan.len(), linked.relocations.len());
    assert!(
        plan.iter()
            .any(|patch| patch.kind == RelocationKind::Absolute64 && patch.value == 0x2000)
    );
    let patched = apply_symbol_bindings(&linked, &[SymbolBinding::new(7, 0x2000)]).unwrap();
    assert_eq!(
        decode_word(words(&patched.bytes)[0]),
        Ok(Decoded::Bl { offset: 0x2000 })
    );
    assert_eq!(read_u64(&patched.bytes, linked.literals[0].word), 0x2000);
    let literal19 = linked
        .relocations
        .iter()
        .find(|relocation| relocation.kind == RelocationKind::Literal19)
        .unwrap();
    let Decoded::LoadLiteral { offset, .. } =
        decode_word(words(&patched.bytes)[literal19.word]).unwrap()
    else {
        panic!("expected literal load");
    };
    assert_eq!(
        (literal19.word as i64 * 4 + offset) / 4,
        linked.literals[0].word as i64
    );
}

#[test]
fn symbolic_relocation_rejects_bad_sites_without_changing_input() {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&bl(0).unwrap().to_le_bytes());
    bytes.extend_from_slice(&RET.to_le_bytes());
    let mut input = LinkInput::new(bytes, vec![0]);
    input.calls.push(DirectCall {
        word: 0,
        symbol: 7,
        external: true,
    });
    let linked = link(input).unwrap();
    let original = linked.clone();
    let bindings = [SymbolBinding::new(7, 0x2000)];

    assert_eq!(
        apply_symbol_bindings(&linked, &[bindings[0], bindings[0]]),
        Err(RelocationError::DuplicateBinding(7))
    );
    assert_eq!(
        apply_symbol_bindings(&linked, &[SymbolBinding::new(7, 0x2001)]),
        Err(RelocationError::MisalignedAddress(7))
    );
    assert_eq!(
        apply_symbol_bindings(&linked, &[]),
        Err(RelocationError::MissingBinding(7))
    );
    assert_eq!(
        apply_symbol_bindings(&linked, &[SymbolBinding::new(7, 0x8000_0000_0000)]),
        Err(RelocationError::OutOfRange {
            word: 0,
            distance: 0x8000_0000_0000
        })
    );

    let mut duplicate = linked.clone();
    duplicate.relocations.push(Relocation {
        word: 0,
        symbol: 7,
        kind: RelocationKind::Call26,
    });
    assert_eq!(
        apply_symbol_bindings(&duplicate, &bindings),
        Err(RelocationError::DuplicateSite(0))
    );

    let mut wrong = linked.clone();
    wrong.relocations.push(Relocation {
        word: 1,
        symbol: 7,
        kind: RelocationKind::Call26,
    });
    assert_eq!(
        apply_symbol_bindings(&wrong, &bindings),
        Err(RelocationError::WrongKind {
            word: 1,
            kind: RelocationKind::Call26
        })
    );

    let mut misaligned = linked.clone();
    misaligned.relocations.push(Relocation {
        word: 3,
        symbol: 7,
        kind: RelocationKind::Absolute64,
    });
    assert_eq!(
        apply_symbol_bindings(&misaligned, &bindings),
        Err(RelocationError::MisalignedSite(3))
    );

    let mut cut = linked.clone();
    cut.bytes.truncate(3);
    assert_eq!(
        apply_symbol_bindings(&cut, &bindings),
        Err(RelocationError::Length(3))
    );

    assert_eq!(linked, original);
}

fn two_word_call_fixture() -> LinkInput {
    let mut bytes = Vec::new();
    for _ in 0..4 {
        bytes.extend_from_slice(&bl(0).unwrap().to_le_bytes());
        bytes.extend_from_slice(&RET.to_le_bytes());
    }
    let mut input = LinkInput::new(bytes, vec![0, 8, 16, 24]);
    for word in [0, 2, 4, 6] {
        input.calls.push(DirectCall {
            word,
            symbol: 7,
            external: true,
        });
    }
    input
}

#[test]
fn physical_windows_place_reused_direct_veneers_and_aligned_literals() {
    let linked = link(two_word_call_fixture()).unwrap();
    assert_eq!(linked.veneers.len(), 4);
    assert_eq!(linked.literals.len(), 1);
    let scheduled = schedule_blocks(
        &linked,
        ScheduleOptions {
            max_island_words: 2,
            veneer_window_words: 0,
            literal_align_words: 2,
        },
    )
    .unwrap();
    assert_eq!(scheduled.linked.veneers.len(), 4);
    assert_eq!(scheduled.linked.literals.len(), 4);
    assert_eq!(scheduled.windows.len(), 4);
    for window in &scheduled.windows {
        assert!(window.pool_start <= window.pool_end);
        assert_eq!(window.veneers.len(), 1);
        assert_eq!(window.literals.len(), 1);
    }
    for literal in &scheduled.linked.literals {
        assert_eq!(literal.word % 2, 0);
    }
    let stream = words(&scheduled.linked.bytes);
    let call_words: Vec<usize> = [0, 2, 4, 6]
        .into_iter()
        .map(|old| scheduled.source_map[old])
        .collect();
    for (index, &call) in call_words.iter().enumerate() {
        let Ok(Decoded::Bl { offset }) = decode_word(stream[call]) else {
            panic!("expected bl at {call}: {:08x}", stream[call]);
        };
        assert_eq!(
            (call as i64 * 4 + offset) / 4,
            scheduled.veneers[index].veneer_word as i64
        );
    }
    verify_veneers(&scheduled.linked).unwrap();
    let patched =
        apply_symbol_bindings(&scheduled.linked, &[SymbolBinding::new(7, 0x2000)]).unwrap();
    let patched_words = words(&patched.bytes);
    for &call in &call_words {
        assert_eq!(
            decode_word(patched_words[call]),
            Ok(Decoded::Bl {
                offset: 0x2000 - call as i64 * 4
            })
        );
    }
    for literal in &scheduled.linked.literals {
        assert_eq!(read_u64(&patched.bytes, literal.word), 0x2000);
    }

    let reused = schedule_blocks(
        &linked,
        ScheduleOptions {
            max_island_words: 2,
            veneer_window_words: 64,
            literal_align_words: 2,
        },
    )
    .unwrap();
    assert!(reused.veneers.len() < scheduled.veneers.len());
    assert_eq!(reused.veneers.len(), 1);
    let reused_words = words(&reused.linked.bytes);
    let first_veneer = reused.veneers[0].veneer_word as i64;
    for &call in reused.veneers[0].calls.iter() {
        let Ok(Decoded::Bl { offset }) = decode_word(reused_words[call]) else {
            panic!("expected reused bl");
        };
        assert_eq!((call as i64 * 4 + offset) / 4, first_veneer);
    }
}

#[test]
fn physical_scheduling_pads_to_an_aligned_literal_pool() {
    let value = Tmp::gp(1);
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&0xd280_0020u32.to_le_bytes());
    bytes.extend_from_slice(&bl(0).unwrap().to_le_bytes());
    bytes.extend_from_slice(&RET.to_le_bytes());
    let mut input = LinkInput::new(bytes, vec![0]);
    input.calls.push(DirectCall {
        word: 1,
        symbol: 5,
        external: true,
    });
    let linked = link(input).unwrap();
    let scheduled = schedule_blocks(
        &linked,
        ScheduleOptions {
            max_island_words: 8,
            veneer_window_words: 0,
            literal_align_words: 2,
        },
    )
    .unwrap();
    assert_eq!(scheduled.windows[0].pool_start, 3);
    assert_eq!(scheduled.linked.literals[0].word, 4);
    assert_eq!(words(&scheduled.linked.bytes)[3], 0);
    assert_eq!(scheduled.linked.literals[0].word % 2, 0);
    let _ = value;
}

#[test]
fn physical_scheduling_places_tail_veneers_and_conditional_blocks() {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&b(16).unwrap().to_le_bytes());
    bytes.extend_from_slice(&RET.to_le_bytes());
    bytes.extend_from_slice(&b(8).unwrap().to_le_bytes());
    bytes.extend_from_slice(&RET.to_le_bytes());
    bytes.extend_from_slice(&RET.to_le_bytes());
    let mut input = LinkInput::new(bytes, vec![0, 4, 8, 12, 16]);
    for word in [0, 2] {
        input.tail_calls.push(DirectCall {
            word,
            symbol: 9,
            external: true,
        });
    }
    let linked = link(input).unwrap();
    let scheduled = schedule_blocks(
        &linked,
        ScheduleOptions {
            max_island_words: 2,
            veneer_window_words: 0,
            literal_align_words: 2,
        },
    )
    .unwrap();
    assert_eq!(scheduled.veneers.len(), 2);
    assert_eq!(scheduled.linked.tail_veneers.len(), 2);
    assert_eq!(scheduled.linked.literals.len(), 2);
    verify_veneers(&scheduled.linked).unwrap();
    verify_branch_forms(&scheduled.linked).unwrap();
    let patched =
        apply_symbol_bindings(&scheduled.linked, &[SymbolBinding::new(9, 0x3000)]).unwrap();
    for call in [0, scheduled.source_map[2]] {
        assert_eq!(
            decode_word(words(&patched.bytes)[call]),
            Ok(Decoded::Branch {
                offset: 0x3000 - call as i64 * 4
            })
        );
    }
    let reused = schedule_blocks(
        &linked,
        ScheduleOptions {
            max_island_words: 2,
            veneer_window_words: 64,
            literal_align_words: 2,
        },
    )
    .unwrap();
    assert_eq!(reused.veneers.len(), 1);
    assert_eq!(reused.veneers[0].calls.len(), 2);

    let (lowering, _, _) = linked_inversion_example(1);
    let linked = link(LinkInput::from_lowering(&lowering)).unwrap();
    let scheduled = schedule_blocks(
        &linked,
        ScheduleOptions {
            max_island_words: 4,
            ..ScheduleOptions::default()
        },
    )
    .unwrap();
    verify_branch_forms(&scheduled.linked).unwrap();
    let machine = run_to_ret(&scheduled.linked.bytes);
    assert_eq!(machine.gp[2], 10);

    let expanded = link_with_options(
        LinkInput::from_lowering(&lowering),
        LinkOptions {
            conditional_range_words: 0,
            ..LinkOptions::default()
        },
    )
    .unwrap();
    assert!(
        expanded
            .branches
            .iter()
            .any(|branch| branch.form == BranchForm::Expanded)
    );
    let scheduled = schedule_blocks(
        &expanded,
        ScheduleOptions {
            max_island_words: 8,
            ..ScheduleOptions::default()
        },
    )
    .unwrap();
    verify_branch_forms(&scheduled.linked).unwrap();
    let machine = run_to_ret(&scheduled.linked.bytes);
    assert_eq!(machine.gp[2], 10);
}

#[test]
fn physical_scheduling_keeps_cold_trampolines_in_the_source_window() {
    let value = Tmp::gp(1);
    let procedure = Procedure::new([
        AirBlock::new(
            [
                Op::MoveImm {
                    dst: value,
                    value: 1,
                    width: 8,
                },
                Op::Branch { target: 2 },
            ],
            [2],
        ),
        AirBlock::new([Op::Ret], []),
        AirBlock::new([Op::Ret], []),
    ]);
    let mut options = procedure.allocate_options();
    options.gp.precolored.insert(value, 0);
    let allocated = allocate_with(&procedure, options);
    let lowering = lower(&procedure, &allocated).unwrap();
    let linked = link_with_options(
        LinkInput::from_lowering(&lowering),
        LinkOptions {
            branch_range_words: 0,
            ..LinkOptions::default()
        },
    )
    .unwrap();
    assert_eq!(linked.local_veneers.len(), 1);
    let scheduled = schedule_blocks(
        &linked,
        ScheduleOptions {
            max_island_words: 8,
            ..ScheduleOptions::default()
        },
    )
    .unwrap();
    assert_eq!(scheduled.linked.local_veneers.len(), 1);
    assert!(
        scheduled
            .windows
            .iter()
            .any(|window| !window.trampolines.is_empty())
    );
    verify_branch_forms(&scheduled.linked).unwrap();
    let _ = run_to_ret(&scheduled.linked.bytes);
}

#[test]
fn physical_scheduling_relocates_switch_tables_and_adrs() {
    let function = switch_function(vec![(-2, 1), (0, 2), (2, 3)], 4, true);
    let selected = select_ssa(&function).unwrap();
    let allocated = selected.allocate().unwrap();
    let lowering = lower(&selected.procedure, &allocated).unwrap();
    let linked = link_with_options(
        LinkInput::from_lowering(&lowering),
        LinkOptions {
            conditional_range_words: 0,
            ..LinkOptions::default()
        },
    )
    .unwrap();
    assert!(!linked.tables.is_empty());
    assert!(!linked.adrs.is_empty());
    let scheduled = schedule_blocks(
        &linked,
        ScheduleOptions {
            max_island_words: 16,
            ..ScheduleOptions::default()
        },
    )
    .unwrap();
    assert!(scheduled.windows.len() > 1);
    assert_eq!(scheduled.linked.tables.len(), linked.tables.len());
    assert_eq!(scheduled.linked.adrs.len(), linked.adrs.len());
    verify_branch_forms(&scheduled.linked).unwrap();
    verify_veneers(&scheduled.linked).unwrap();
    verify_tables(&scheduled.linked).unwrap();
    for table in &scheduled.linked.tables {
        assert_eq!(table.base_word % 2, 0);
        for &(entry, target) in &table.entries {
            let value = u64::from_le_bytes(
                scheduled.linked.bytes[entry * 4..entry * 4 + 8]
                    .try_into()
                    .unwrap(),
            ) as i64;
            assert_eq!(
                value,
                (scheduled.linked.blocks[target as usize] as i64 - table.base_word as i64 * 4)
            );
        }
    }
    for adr in &scheduled.linked.adrs {
        let table = &scheduled.linked.tables[adr.table as usize];
        let Ok(Decoded::Adr { offset, .. }) = decode_word(words(&scheduled.linked.bytes)[adr.word])
        else {
            panic!("expected adr");
        };
        assert_eq!(adr.word as i64 * 4 + offset, table.base_word as i64 * 4);
    }
    for (input, expected) in [(-2i64, 10u64), (0, 20), (2, 30), (7, 40)] {
        let mut machine = Machine::new(0x1000);
        machine.gp[0] = input as u64;
        let stop = machine.run(&scheduled.linked.bytes, 0, 500).unwrap();
        assert_eq!(stop, Stop::Ret, "input {input}");
        assert_eq!(machine.gp[0], expected, "input {input}");
    }

    let ordered = link_with_options(
        layout_blocks(LinkInput::from_lowering(&lowering)).unwrap(),
        LinkOptions {
            conditional_range_words: 0,
            ..LinkOptions::default()
        },
    )
    .unwrap();
    let scheduled = schedule_blocks(
        &ordered,
        ScheduleOptions {
            max_island_words: 64,
            ..ScheduleOptions::default()
        },
    )
    .unwrap();
    verify_tables(&scheduled.linked).unwrap();
    for (input, expected) in [(-2i64, 10u64), (0, 20), (2, 30), (7, 40)] {
        let mut machine = Machine::new(0x1000);
        machine.gp[0] = input as u64;
        let stop = machine.run(&scheduled.linked.bytes, 0, 500).unwrap();
        assert_eq!(stop, Stop::Ret, "reordered input {input}");
        assert_eq!(machine.gp[0], expected, "reordered input {input}");
    }
}

#[test]
fn physical_scheduling_remaps_metadata_and_unwind_boundaries() {
    let mut input = two_word_call_fixture();
    input.origins.push(LinkOrigin {
        word: 0,
        bytecode_index: 3,
    });
    input.stack_maps.push(StackMap {
        word: 2,
        live: vec![19],
    });
    input.register_locations.push(RegisterLocation {
        word: 4,
        register: 19,
        slot: -8,
    });
    let linked = link(input).unwrap();
    let scheduled = schedule_blocks(
        &linked,
        ScheduleOptions {
            max_island_words: 2,
            veneer_window_words: 0,
            literal_align_words: 2,
        },
    )
    .unwrap();
    assert_eq!(scheduled.linked.origins[0].word, scheduled.source_map[0]);
    assert_eq!(scheduled.linked.stack_maps[0].word, scheduled.source_map[2]);
    assert_eq!(
        scheduled.linked.register_locations[0].word,
        scheduled.source_map[4]
    );

    let value = Tmp::gp(1);
    let procedure = Procedure::new([AirBlock::new(
        [
            Op::MoveImm {
                dst: value,
                value: 1,
                width: 8,
            },
            Op::Ret,
        ],
        [],
    )]);
    let allocated = allocate_with(&procedure, procedure.allocate_options());
    let lowering = lower(&procedure, &allocated).unwrap();
    let linked = link(LinkInput::from_lowering(&lowering)).unwrap();
    let mut plan = derive_unwind(&lowering, &linked).unwrap();
    let block = (linked.blocks[0] as usize) / 4;
    plan.exceptions.push(ExceptionInterval {
        start_word: block,
        end_word: block + 1,
        handler_word: block,
    });
    let scheduled = schedule_blocks(
        &linked,
        ScheduleOptions {
            max_island_words: 8,
            ..ScheduleOptions::default()
        },
    )
    .unwrap();
    let remapped = scheduled.remap_unwind(&plan).unwrap();
    assert_eq!(
        remapped.exceptions[0].start_word,
        (scheduled.linked.blocks[0] as usize) / 4
    );
    assert!(
        remapped
            .intervals
            .iter()
            .all(|interval| interval.start_word <= interval.end_word)
    );
    assert!(intervals_are_bounded(&remapped, scheduled.linked.words()));
    validate_unwind(&remapped, scheduled.linked.words()).unwrap();
    let mut dropped = scheduled.source_map.clone();
    dropped[block] = usize::MAX;
    assert_eq!(
        remap_unwind(&plan, &dropped),
        Err(UnwindError::Offset(block))
    );
}

#[test]
fn scheduled_pool_words_match_the_assembler_oracle() {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&bl(0).unwrap().to_le_bytes());
    bytes.extend_from_slice(&RET.to_le_bytes());
    let mut input = LinkInput::new(bytes, vec![0]);
    input.calls.push(DirectCall {
        word: 0,
        symbol: 5,
        external: true,
    });
    let linked = link(input).unwrap();
    let scheduled = schedule_blocks(&linked, ScheduleOptions::default()).unwrap();
    // clang -target arm64-apple-macos11
    assert_eq!(
        words(&scheduled.linked.bytes),
        [0x9400_0004, RET, 0, 0, 0x58ff_ffd0, 0xd61f_0200]
    );
    let patched =
        apply_symbol_bindings(&scheduled.linked, &[SymbolBinding::new(5, 0x2000)]).unwrap();
    assert_eq!(words(&patched.bytes)[0], 0x9400_0800);
    assert_eq!(read_u64(&patched.bytes, 2), 0x2000);
}

#[test]
fn physical_scheduling_rejects_adr_records_without_partial_output() {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&RET.to_le_bytes());
    let linked = link(LinkInput::new(bytes, vec![0])).unwrap();
    let mut with_adr = linked.clone();
    with_adr.adrs.push(AdrRecord { word: 0, table: 0 });
    assert_eq!(
        schedule_blocks(&with_adr, ScheduleOptions::default()),
        Err(ScheduleError::AdrOutOfRange(0))
    );

    let mut far_adr = linked.clone();
    far_adr.tables.push(LinkedJumpTable {
        base_word: 1 << 21,
        entries: Vec::new(),
    });
    far_adr.adrs.push(AdrRecord { word: 0, table: 0 });
    assert_eq!(
        validate_adr_ranges(&far_adr),
        Err(ScheduleError::AdrOutOfRange(0))
    );
    assert_eq!(linked.adrs.len(), 0);
}

#[test]
fn physical_literal_pool_alignment_keeps_each_slot_eight_byte_aligned() {
    let mut input = two_word_call_fixture();
    for call in &mut input.calls {
        call.symbol = 7 + (call.word / 2) as u32;
    }
    let linked = link(input).unwrap();
    let scheduled = schedule_blocks(
        &linked,
        ScheduleOptions {
            max_island_words: 4,
            veneer_window_words: 0,
            literal_align_words: 4,
        },
    )
    .unwrap();
    assert_eq!(scheduled.windows[0].pool_start % 4, 0);
    assert_eq!(scheduled.windows[0].literals.len(), 2);
    for &literal in &scheduled.windows[0].literals {
        assert_eq!(scheduled.literals[literal].word % 2, 0);
    }
}

#[test]
fn unwind_verifier_rejects_mutated_intervals_exceptions_and_overflow() {
    let t = Tmp::gp(1);
    let procedure = Procedure::new([AirBlock::new(
        [
            Op::MoveImm {
                dst: t,
                value: 5,
                width: 8,
            },
            Op::Ret,
        ],
        [],
    )]);
    let mut options = procedure.allocate_options();
    options.gp.precolored.insert(t, 19);
    let allocated = allocate_with(&procedure, options);
    let lowering = lower(&procedure, &allocated).unwrap();
    let linked = lowering.link().unwrap();
    let plan = derive_unwind(&lowering, &linked).unwrap();
    validate_unwind(&plan, linked.words()).unwrap();

    let mut bad = plan.clone();
    bad.intervals[0].end_word = linked.words() + 1;
    assert_eq!(
        validate_unwind(&bad, linked.words()),
        Err(UnwindError::Offset(linked.words() + 1))
    );

    let mut order = plan.clone();
    order.intervals[0].start_word = order.intervals[0].end_word;
    assert!(matches!(
        validate_unwind(&order, linked.words()),
        Err(UnwindError::Order(_))
    ));

    let mut handler = plan.clone();
    handler.exceptions.push(ExceptionInterval {
        start_word: 1,
        end_word: 2,
        handler_word: linked.words(),
    });
    assert_eq!(
        validate_unwind(&handler, linked.words()),
        Err(UnwindError::Handler(linked.words()))
    );

    let mut overflow = plan.clone();
    let interval = overflow
        .intervals
        .iter_mut()
        .find(|interval| !interval.saves.is_empty())
        .unwrap();
    interval.saves[0].offset_from_sp = i64::MAX;
    assert!(matches!(
        validate_unwind(&overflow, linked.words()),
        Err(UnwindError::Overflow(_))
    ));
}

fn hot_loop_model() -> Linked {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&b_cond(Condition::Eq, 8).unwrap().to_le_bytes());
    bytes.extend_from_slice(&RET.to_le_bytes());
    bytes.extend_from_slice(&b(-8).unwrap().to_le_bytes());
    Linked {
        bytes,
        blocks: vec![0, 4, 8],
        origins: Vec::new(),
        stack_maps: Vec::new(),
        register_locations: Vec::new(),
        relocations: Vec::new(),
        branches: Vec::new(),
        veneers: Vec::new(),
        tail_veneers: Vec::new(),
        local_veneers: Vec::new(),
        literals: Vec::new(),
        tables: Vec::new(),
        adrs: Vec::new(),
    }
}

#[test]
fn hot_layout_inverts_a_hot_conditional_and_inserts_a_cold_fallback() {
    let linked = hot_loop_model();
    let layout = hot_layout(
        &linked,
        &[
            EdgeWeight {
                from: 0,
                to: 2,
                weight: 10,
            },
            EdgeWeight {
                from: 0,
                to: 1,
                weight: 1,
            },
            EdgeWeight {
                from: 2,
                to: 0,
                weight: 5,
            },
        ],
        HotOptions {
            max_blocks: 8,
            max_words: 8,
        },
    )
    .unwrap();
    assert_eq!(layout.order, [0, 2, 1]);
    assert!(layout.blocks[0].inverted);
    assert!(layout.blocks[0].cold_fallback);
    assert_eq!(layout.metrics.fallthroughs, 1);
    assert_eq!(layout.metrics.jumps, 2);
    assert_eq!(layout.metrics.branches, 3);
    assert_eq!(layout.metrics.inversions, 1);
    assert_eq!(layout.metrics.cold_fallbacks, 1);
    assert_eq!(layout.metrics.block_words, 3);
    assert_eq!(layout.metrics.code_bytes, 12);
    assert_eq!(layout.metrics.total_bytes, 12);
    assert_eq!(layout.metrics.veneers, 0);
}

#[test]
fn hot_layout_quantifies_a_small_switch_chain_and_bounds_work() {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&b_cond(Condition::Eq, 8).unwrap().to_le_bytes());
    bytes.extend_from_slice(&b_cond(Condition::Ne, 8).unwrap().to_le_bytes());
    bytes.extend_from_slice(&RET.to_le_bytes());
    bytes.extend_from_slice(&RET.to_le_bytes());
    bytes.extend_from_slice(&RET.to_le_bytes());
    let linked = Linked {
        bytes,
        blocks: vec![0, 4, 8, 12, 16],
        origins: Vec::new(),
        stack_maps: Vec::new(),
        register_locations: Vec::new(),
        relocations: Vec::new(),
        branches: Vec::new(),
        veneers: Vec::new(),
        tail_veneers: Vec::new(),
        local_veneers: Vec::new(),
        literals: Vec::new(),
        tables: Vec::new(),
        adrs: Vec::new(),
    };
    let layout = hot_layout(
        &linked,
        &[
            EdgeWeight {
                from: 0,
                to: 1,
                weight: 9,
            },
            EdgeWeight {
                from: 0,
                to: 2,
                weight: 1,
            },
            EdgeWeight {
                from: 1,
                to: 2,
                weight: 8,
            },
            EdgeWeight {
                from: 1,
                to: 3,
                weight: 1,
            },
        ],
        HotOptions {
            max_blocks: 8,
            max_words: 8,
        },
    )
    .unwrap();
    assert_eq!(layout.order, [0, 1, 2, 3, 4]);
    assert_eq!(layout.metrics.block_words, 5);
    assert_eq!(layout.metrics.code_bytes, 20);
    assert_eq!(layout.metrics.fallthroughs, 2);
    assert_eq!(layout.metrics.jumps, 2);
    assert_eq!(layout.metrics.branches, 2);
    assert_eq!(layout.metrics.inversions, 0);
    assert_eq!(layout.metrics.veneers, 0);

    assert_eq!(
        hot_layout(
            &linked,
            &[],
            HotOptions {
                max_blocks: 2,
                max_words: 8
            }
        ),
        Err(HotError::TooManyBlocks { count: 5, max: 2 })
    );
    assert_eq!(
        hot_layout(
            &linked,
            &[],
            HotOptions {
                max_blocks: 8,
                max_words: 2
            }
        ),
        Err(HotError::TooManyWords { words: 5, max: 2 })
    );
    assert_eq!(
        hot_layout(
            &linked,
            &[EdgeWeight {
                from: 1,
                to: 4,
                weight: 1
            }],
            HotOptions::default()
        ),
        Err(HotError::UnknownEdge { from: 1, to: 4 })
    );
}

#[test]
fn table_verifier_rejects_mutated_entries_and_adrs() {
    let function = switch_function(vec![(-2, 1), (0, 2), (2, 3)], 4, true);
    let selected = select_ssa(&function).unwrap();
    let allocated = selected.allocate().unwrap();
    let lowering = lower(&selected.procedure, &allocated).unwrap();
    let linked = link(LinkInput::from_lowering(&lowering)).unwrap();
    verify_tables(&linked).unwrap();

    let (entry, _) = linked.tables[0].entries[0];
    let mut bad_entry = linked.clone();
    bad_entry.bytes[entry * 4] ^= 1;
    assert_eq!(
        verify_tables(&bad_entry),
        Err(LinkError::TableMismatch(entry))
    );

    let adr = linked.adrs[0].word;
    let mut bad_adr = linked.clone();
    bad_adr.bytes[adr * 4..adr * 4 + 4].copy_from_slice(&RET.to_le_bytes());
    assert_eq!(verify_tables(&bad_adr), Err(LinkError::TableMismatch(adr)));
}

#[test]
fn hot_layout_quantifies_a_scheduled_switch_graph() {
    let function = switch_function(vec![(-2, 1), (0, 2), (2, 3)], 4, true);
    let selected = select_ssa(&function).unwrap();
    let allocated = selected.allocate().unwrap();
    let lowering = lower(&selected.procedure, &allocated).unwrap();
    let linked = link(LinkInput::from_lowering(&lowering)).unwrap();
    let scheduled = schedule_blocks(
        &linked,
        ScheduleOptions {
            max_island_words: 16,
            ..ScheduleOptions::default()
        },
    )
    .unwrap();
    let edges = hot_edges(&scheduled.linked).unwrap();
    assert!(!edges.is_empty());
    let weights: Vec<EdgeWeight> = edges
        .iter()
        .enumerate()
        .map(|(index, &(from, to))| EdgeWeight {
            from,
            to,
            weight: (edges.len() - index) as u32,
        })
        .collect();
    let layout = hot_layout(
        &scheduled.linked,
        &weights,
        HotOptions {
            max_blocks: 64,
            max_words: 512,
        },
    )
    .unwrap();
    assert_eq!(layout.order.len(), scheduled.linked.blocks.len());
    let unique: std::collections::BTreeSet<u32> = layout.order.iter().copied().collect();
    assert_eq!(unique.len(), layout.order.len());
    assert!(layout.metrics.fallthroughs > 0);
    assert!(layout.metrics.jumps + layout.metrics.fallthroughs > 0);
    assert_eq!(
        layout.metrics.veneers,
        scheduled.linked.veneers.len()
            + scheduled.linked.tail_veneers.len()
            + scheduled.linked.local_veneers.len()
    );
    assert!(layout.metrics.code_bytes <= layout.metrics.total_bytes);
}
