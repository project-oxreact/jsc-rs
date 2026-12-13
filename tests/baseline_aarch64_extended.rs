// SPDX-License-Identifier: BSD-3-Clause
// Original Rust test suite (see LICENSE).

//! Extended checked-encoder tests for `jsc_rs::baseline::aarch64`: logical ops,
//! shifts, comparison, conditional branches, register moves, immediate
//! materialization and load/store.
//!
//! Fixture tests assemble small `.s` files with the local Apple clang and read
//! the `__TEXT,__text` bytes with `otool`, comparing byte-for-byte. They run
//! only on macOS ARM64. Scratch files live under `$TMPDIR` and are removed on
//! drop. No test allocates executable memory or runs native machine code.

use jsc_rs::baseline::aarch64::{
    AArch64Encoder, AddOp, COND_BRANCH_DISP_MAX, COND_BRANCH_DISP_MIN, Condition, DataSize,
    EncodeError, Gpr, IMM9_MAX, IMM9_MIN, LogicalImmediate, LogicalOp, MemOp, MemSize, MoveWideOp,
    NOP, Shift, ShiftedImm, bitfield_word, compare_imm_word, compare_reg_word, cond_branch_word,
    load_store_unscaled_word, load_store_unsigned_word, logical_imm_word, logical_shifted_reg_word,
    mov_reg_word, move_wide_word, shift_imm_word, shift_reg_word,
};

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod fixture {
    use std::fs;
    use std::path::PathBuf;
    use std::process::Command;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    pub struct Fixture {
        dir: PathBuf,
    }

    impl Fixture {
        pub fn new(tag: &str) -> Self {
            let base = std::env::var_os("TMPDIR")
                .map(PathBuf::from)
                .unwrap_or_else(std::env::temp_dir);
            let id = COUNTER.fetch_add(1, Ordering::Relaxed);
            let dir = base.join(format!(
                "jsc_rs_aarch64_ext_fixture_{tag}_{}_{id}",
                std::process::id()
            ));
            fs::create_dir(&dir).expect("create fixture scratch dir under TMPDIR");
            Self { dir }
        }

        pub fn assemble(&self, body: &str) -> Vec<u8> {
            let src = self.dir.join("fixture.s");
            let obj = self.dir.join("fixture.o");
            let full = format!(".text\n.globl _fixture\n_fixture:\n{body}\n");
            fs::write(&src, full).expect("write fixture assembly");

            let as_out = Command::new("clang")
                .args(["-arch", "arm64", "-c"])
                .arg(&src)
                .arg("-o")
                .arg(&obj)
                .output()
                .expect("invoke Apple clang for independent ARM64 verification");
            assert!(
                as_out.status.success(),
                "clang failed for:\n{body}\nstderr: {}",
                String::from_utf8_lossy(&as_out.stderr)
            );

            let ot_out = Command::new("otool")
                .arg("-t")
                .arg(&obj)
                .output()
                .expect("invoke otool to read assembled __text bytes");
            assert!(
                ot_out.status.success(),
                "otool failed: {}",
                String::from_utf8_lossy(&ot_out.stderr)
            );
            let text = String::from_utf8(ot_out.stdout).expect("otool utf-8 output");

            let mut bytes = Vec::new();
            let mut in_text = false;
            for line in text.lines() {
                if line.contains("(__TEXT,__text) section") {
                    in_text = true;
                    continue;
                }
                if !in_text {
                    continue;
                }
                for token in line.split_whitespace() {
                    if token.len() == 8 && token.bytes().all(|b| b.is_ascii_hexdigit()) {
                        let word = u32::from_str_radix(token, 16).expect("valid otool word");
                        bytes.extend_from_slice(&word.to_le_bytes());
                    }
                }
            }
            assert!(
                !bytes.is_empty(),
                "no __text bytes in otool output:\n{text}"
            );
            bytes
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use fixture::Fixture;

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn extended_fixture_logical_forms() {
    let f = Fixture::new("logical");
    let expected = f.assemble(
        "and x0, x1, x2\n\
         orr w3, w4, w5, lsl #7\n\
         eor x6, x7, x8, asr #9\n\
         ands x9, x10, x11\n\
         bic x12, x13, x14\n\
         orn w15, w16, w17, lsl #2\n\
         eon x18, x19, x20\n\
         and x21, x22, #0xff\n\
         orr x23, x24, #0x5555555555555555\n\
         eor w25, w26, #0xf0f0f0f0\n\
         ands x27, x28, #1\n",
    );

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
    enc.logical_shifted(
        DataSize::W,
        LogicalOp::Orr,
        Gpr::X3,
        Gpr::X4,
        Gpr::X5,
        Shift::Lsl,
        7,
        false,
    )
    .unwrap();
    enc.logical_shifted(
        DataSize::X,
        LogicalOp::Eor,
        Gpr::X6,
        Gpr::X7,
        Gpr::X8,
        Shift::Asr,
        9,
        false,
    )
    .unwrap();
    enc.logical_shifted(
        DataSize::X,
        LogicalOp::Ands,
        Gpr::X9,
        Gpr::X10,
        Gpr::X11,
        Shift::Lsl,
        0,
        false,
    )
    .unwrap();
    enc.logical_shifted(
        DataSize::X,
        LogicalOp::And,
        Gpr::X12,
        Gpr::X13,
        Gpr::X14,
        Shift::Lsl,
        0,
        true,
    )
    .unwrap();
    enc.logical_shifted(
        DataSize::W,
        LogicalOp::Orr,
        Gpr::X15,
        Gpr::X16,
        Gpr::X17,
        Shift::Lsl,
        2,
        true,
    )
    .unwrap();
    enc.logical_shifted(
        DataSize::X,
        LogicalOp::Eor,
        Gpr::X18,
        Gpr::X19,
        Gpr::X20,
        Shift::Lsl,
        0,
        true,
    )
    .unwrap();
    let imm_ff = LogicalImmediate::create64(0xff).unwrap();
    enc.logical_imm(DataSize::X, LogicalOp::And, Gpr::X21, Gpr::X22, imm_ff)
        .unwrap();
    let imm_alt = LogicalImmediate::create64(0x5555_5555_5555_5555).unwrap();
    enc.logical_imm(DataSize::X, LogicalOp::Orr, Gpr::X23, Gpr::X24, imm_alt)
        .unwrap();
    let imm_f0 = LogicalImmediate::create32(0xf0f0_f0f0).unwrap();
    enc.logical_imm(DataSize::W, LogicalOp::Eor, Gpr::X25, Gpr::X26, imm_f0)
        .unwrap();
    let imm_1 = LogicalImmediate::create64(1).unwrap();
    enc.logical_imm(DataSize::X, LogicalOp::Ands, Gpr::X27, Gpr::X28, imm_1)
        .unwrap();

    assert_eq!(enc.bytes(), expected);
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn extended_fixture_shift_forms() {
    let f = Fixture::new("shift");
    let expected = f.assemble(
        "lsl x0, x1, #5\n\
         lsr w2, w3, #7\n\
         asr x4, x5, #17\n\
         lsl x6, x7, x8\n\
         lsr w9, w10, w11\n\
         asr x12, x13, x14\n",
    );

    let mut enc = AArch64Encoder::new();
    enc.shift_imm(DataSize::X, Shift::Lsl, Gpr::X0, Gpr::X1, 5)
        .unwrap();
    enc.shift_imm(DataSize::W, Shift::Lsr, Gpr::X2, Gpr::X3, 7)
        .unwrap();
    enc.shift_imm(DataSize::X, Shift::Asr, Gpr::X4, Gpr::X5, 17)
        .unwrap();
    enc.shift_reg(DataSize::X, Shift::Lsl, Gpr::X6, Gpr::X7, Gpr::X8)
        .unwrap();
    enc.shift_reg(DataSize::W, Shift::Lsr, Gpr::X9, Gpr::X10, Gpr::X11)
        .unwrap();
    enc.shift_reg(DataSize::X, Shift::Asr, Gpr::X12, Gpr::X13, Gpr::X14)
        .unwrap();

    assert_eq!(enc.bytes(), expected);
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn extended_fixture_compare_and_cond_branch() {
    let f = Fixture::new("compare");
    let expected = f.assemble(
        "cmp x0, x1\n\
         cmp w2, #42\n\
         cmn x3, x4\n\
         cmn w5, #7\n\
         tst x6, x7\n\
         b.eq .+8\n\
         b.ne .-4\n\
         b.lt .+0x40\n",
    );

    let mut enc = AArch64Encoder::new();
    enc.cmp_reg(DataSize::X, Gpr::X0, Gpr::X1, Shift::Lsl, 0)
        .unwrap();
    enc.cmp_imm(DataSize::W, Gpr::X2, 42, 0).unwrap();
    enc.cmn_reg(DataSize::X, Gpr::X3, Gpr::X4, Shift::Lsl, 0)
        .unwrap();
    enc.cmn_imm(DataSize::W, Gpr::X5, 7, 0).unwrap();
    enc.tst_reg(DataSize::X, Gpr::X6, Gpr::X7, Shift::Lsl, 0)
        .unwrap();
    enc.b_cond(Condition::Eq, 2).unwrap();
    enc.b_cond(Condition::Ne, -1).unwrap();
    enc.b_cond(Condition::Lt, 16).unwrap();

    assert_eq!(enc.bytes(), expected);
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn extended_fixture_moves_and_materialization() {
    let f = Fixture::new("moves");
    let expected = f.assemble(
        "mov x0, x1\n\
         mov sp, x2\n\
         mov x3, sp\n\
         mov x4, x5\n\
         movz x6, #0x1234\n\
         movz w7, #0xabcd, lsl #16\n\
         movn x8, #0x1\n\
         movk x9, #0xbeef, lsl #32\n",
    );

    let mut enc = AArch64Encoder::new();
    enc.mov_reg(DataSize::X, Gpr::X0, Gpr::X1);
    enc.mov_reg(DataSize::X, Gpr::SP, Gpr::X2);
    enc.mov_reg(DataSize::X, Gpr::X3, Gpr::SP);
    enc.mov_reg(DataSize::X, Gpr::X4, Gpr::X5);
    enc.move_wide(DataSize::X, MoveWideOp::Movz, 0, 0x1234, Gpr::X6)
        .unwrap();
    enc.move_wide(DataSize::W, MoveWideOp::Movz, 1, 0xabcd, Gpr::X7)
        .unwrap();
    enc.move_wide(DataSize::X, MoveWideOp::Movn, 0, 0x1, Gpr::X8)
        .unwrap();
    enc.move_wide(DataSize::X, MoveWideOp::Movk, 2, 0xbeef, Gpr::X9)
        .unwrap();

    assert_eq!(enc.bytes(), expected);
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn extended_fixture_load_store() {
    let f = Fixture::new("mem");
    let expected = f.assemble(
        "ldr x0, [x1, #16]\n\
         str w2, [x3, #8]\n\
         ldrb w4, [x5, #3]\n\
         strh w6, [x7, #2]\n\
         ldr x8, [x9, #-8]\n\
         stur x10, [x11, #-16]\n",
    );

    let mut enc = AArch64Encoder::new();
    enc.load_store_unsigned(MemSize::X, MemOp::Load, Gpr::X0, Gpr::X1, 16)
        .unwrap();
    enc.load_store_unsigned(MemSize::W, MemOp::Store, Gpr::X2, Gpr::X3, 8)
        .unwrap();
    enc.load_store_unsigned(MemSize::B, MemOp::Load, Gpr::X4, Gpr::X5, 3)
        .unwrap();
    enc.load_store_unsigned(MemSize::H, MemOp::Store, Gpr::X6, Gpr::X7, 2)
        .unwrap();
    enc.load_store_unscaled(MemSize::X, MemOp::Load, Gpr::X8, Gpr::X9, -8)
        .unwrap();
    enc.load_store_unscaled(MemSize::X, MemOp::Store, Gpr::X10, Gpr::X11, -16)
        .unwrap();

    assert_eq!(enc.bytes(), expected);
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn extended_fixture_sp_base_and_nop() {
    let f = Fixture::new("sp");
    let expected = f.assemble("nop\nldr x0, [sp, #8]\nstr x1, [sp, #16]\n");

    let mut enc = AArch64Encoder::new();
    enc.mov_reg(DataSize::X, Gpr::ZR, Gpr::SP); // nop
    enc.load_store_unsigned(MemSize::X, MemOp::Load, Gpr::X0, Gpr::SP, 8)
        .unwrap();
    enc.load_store_unsigned(MemSize::X, MemOp::Store, Gpr::X1, Gpr::SP, 16)
        .unwrap();
    assert_eq!(enc.bytes(), expected);
}

#[test]
fn extended_known_word_encodings() {
    assert_eq!(mov_reg_word(DataSize::X, Gpr::ZR, Gpr::SP), NOP);
    assert_eq!(
        logical_shifted_reg_word(
            DataSize::X,
            LogicalOp::And,
            Gpr::X0,
            Gpr::X1,
            Gpr::X2,
            Shift::Lsl,
            0,
            false
        )
        .unwrap(),
        0x8a02_0020
    );
    assert_eq!(
        logical_imm_word(
            DataSize::X,
            LogicalOp::And,
            Gpr::X12,
            Gpr::X13,
            LogicalImmediate::create64(0xff).unwrap()
        )
        .unwrap(),
        0x9240_1dac
    );
    assert_eq!(
        shift_imm_word(DataSize::X, Shift::Lsl, Gpr::X0, Gpr::X1, 5).unwrap(),
        0xd37b_e820
    );
    assert_eq!(
        shift_reg_word(DataSize::X, Shift::Asr, Gpr::X12, Gpr::X13, Gpr::X14).unwrap(),
        0x9ace_29ac
    );
    assert_eq!(
        compare_reg_word(DataSize::X, AddOp::Sub, Gpr::X0, Gpr::X1, Shift::Lsl, 0).unwrap(),
        0xeb01_001f
    );
    assert_eq!(
        compare_imm_word(DataSize::W, AddOp::Sub, Gpr::X2, 42, 0).unwrap(),
        0x7100_a85f
    );
    assert_eq!(cond_branch_word(Condition::Eq, 2).unwrap(), 0x5400_0040);
    assert_eq!(cond_branch_word(Condition::Ne, -1).unwrap(), 0x54ff_ffe1);
    assert_eq!(
        move_wide_word(DataSize::X, MoveWideOp::Movz, 0, 0x1234, Gpr::X6).unwrap(),
        0xd282_4686
    );
    assert_eq!(
        load_store_unsigned_word(MemSize::X, MemOp::Load, Gpr::X0, Gpr::X1, 16).unwrap(),
        0xf940_0820
    );
    assert_eq!(
        load_store_unscaled_word(MemSize::X, MemOp::Load, Gpr::X8, Gpr::X9, -8).unwrap(),
        0xf85f_8128
    );
    assert_eq!(
        bitfield_word(DataSize::X, 2, Gpr::X0, Gpr::X1, 59, 58).unwrap(),
        0xd37b_e820
    );
}

#[test]
fn extended_range_and_invalid_operand_checks() {
    // Shifts by immediate are bounded by the register width.
    assert_eq!(
        shift_imm_word(DataSize::W, Shift::Lsl, Gpr::X0, Gpr::X1, 32),
        Err(EncodeError::ShiftAmountOutOfRange {
            amount: 32,
            max: 31
        })
    );
    assert_eq!(
        shift_imm_word(DataSize::X, Shift::Asr, Gpr::X0, Gpr::X1, 64),
        Err(EncodeError::ShiftAmountOutOfRange {
            amount: 64,
            max: 63
        })
    );
    assert!(shift_imm_word(DataSize::X, Shift::Lsr, Gpr::X0, Gpr::X1, 63).is_ok());

    // Logical shifted-register shift amounts reuse the same bound.
    assert_eq!(
        logical_shifted_reg_word(
            DataSize::W,
            LogicalOp::Orr,
            Gpr::X0,
            Gpr::X1,
            Gpr::X2,
            Shift::Lsl,
            32,
            false
        ),
        Err(EncodeError::ShiftAmountOutOfRange {
            amount: 32,
            max: 31
        })
    );

    // Conditional branches use the signed 19-bit word displacement.
    assert!(cond_branch_word(Condition::Eq, COND_BRANCH_DISP_MAX).is_ok());
    assert!(cond_branch_word(Condition::Eq, COND_BRANCH_DISP_MIN).is_ok());
    assert_eq!(
        cond_branch_word(Condition::Eq, COND_BRANCH_DISP_MAX + 1),
        Err(EncodeError::CondBranchDisplacementOutOfRange(
            COND_BRANCH_DISP_MAX + 1
        ))
    );
    assert!(cond_branch_word(Condition::Al, 0).is_err());

    // Move-wide halfword indices are bounded by the register width.
    assert!(move_wide_word(DataSize::W, MoveWideOp::Movz, 1, 1, Gpr::X0).is_ok());
    assert_eq!(
        move_wide_word(DataSize::W, MoveWideOp::Movz, 2, 1, Gpr::X0),
        Err(EncodeError::MoveWideHwOutOfRange { hw: 2, max: 2 })
    );
    assert_eq!(
        move_wide_word(DataSize::X, MoveWideOp::Movk, 4, 1, Gpr::X0),
        Err(EncodeError::MoveWideHwOutOfRange { hw: 4, max: 4 })
    );

    // Unscaled offsets are signed 9-bit; unsigned offsets must be non-negative
    // and width-aligned.
    assert!(load_store_unscaled_word(MemSize::X, MemOp::Load, Gpr::X0, Gpr::X1, IMM9_MIN).is_ok());
    assert!(load_store_unscaled_word(MemSize::X, MemOp::Load, Gpr::X0, Gpr::X1, IMM9_MAX).is_ok());
    assert_eq!(
        load_store_unscaled_word(MemSize::X, MemOp::Load, Gpr::X0, Gpr::X1, IMM9_MAX + 1),
        Err(EncodeError::MemOffsetOutOfRange(i64::from(IMM9_MAX + 1)))
    );
    assert_eq!(
        load_store_unsigned_word(MemSize::X, MemOp::Load, Gpr::X0, Gpr::X1, 12),
        Err(EncodeError::MemOffsetMisaligned {
            offset: 12,
            size: 8
        })
    );
    assert_eq!(
        load_store_unsigned_word(MemSize::W, MemOp::Store, Gpr::X0, Gpr::X1, -4),
        Err(EncodeError::MemOffsetMisaligned {
            offset: -4,
            size: 4
        })
    );
    assert_eq!(
        load_store_unsigned_word(MemSize::B, MemOp::Load, Gpr::X0, Gpr::X1, 0x1000),
        Err(EncodeError::MemOffsetOutOfRange(0x1000))
    );

    // State is unchanged when an emitter rejects an operand.
    let mut enc = AArch64Encoder::new();
    enc.shift_imm(DataSize::X, Shift::Lsl, Gpr::X0, Gpr::X1, 3)
        .unwrap();
    let before = enc.bytes().to_vec();
    assert!(
        enc.shift_imm(DataSize::W, Shift::Lsl, Gpr::X0, Gpr::X1, 40)
            .is_err()
    );
    assert!(
        enc.move_wide(DataSize::W, MoveWideOp::Movz, 5, 1, Gpr::X0)
            .is_err()
    );
    assert!(
        enc.load_store_unsigned(MemSize::X, MemOp::Load, Gpr::X0, Gpr::X1, 7)
            .is_err()
    );
    assert_eq!(enc.bytes(), before);
    assert!(enc.fixups().is_empty());
}

#[test]
fn extended_logical_immediate_encodability() {
    // Zero and all-ones are not encodable.
    assert!(LogicalImmediate::create32(0).is_none());
    assert!(LogicalImmediate::create32(u32::MAX).is_none());
    assert!(LogicalImmediate::create64(0).is_none());
    assert!(LogicalImmediate::create64(u64::MAX).is_none());

    // A simple run and a replicated 32-bit pattern round-trip through the field.
    let ff = LogicalImmediate::create64(0xff).unwrap();
    assert!(ff.is_64bit());
    assert_eq!(ff.encoded() & 0xfff, 0x007);
    let low = LogicalImmediate::create32(0xff).unwrap();
    assert!(!low.is_64bit());
    assert_eq!(low.encoded(), 0x007);

    // A non-encodable 32-bit pattern (alternating bits) is rejected by create32,
    // while its 64-bit all-replicated form is a valid 64-bit immediate.
    assert!(LogicalImmediate::create32(0xaaaa_aaaa).is_some());
    assert!(LogicalImmediate::create32(0x1234_5678).is_none());

    // A 64-bit logical immediate is invalid for a 32-bit operation.
    assert_eq!(
        logical_imm_word(DataSize::W, LogicalOp::And, Gpr::X0, Gpr::X1, ff),
        Err(EncodeError::Unsupported(
            "64-bit logical immediate used with a 32-bit operation"
        ))
    );
}

#[test]
fn extended_materialization_is_exact() {
    // Decode a `movz`/`movk`/`movn` sequence back into its value. This checks the
    // materializer for arbitrary constants without executing any machine code.
    fn decode(words: &[u32], size_x: bool) -> u64 {
        let mut value = 0u64;
        for &word in words {
            let opc = (word >> 29) & 0b11;
            let hw = (word >> 21) & 0x3;
            let imm16 = ((word >> 5) & 0xffff) as u64;
            let shift = hw * 16;
            match opc {
                0b00 => {
                    // movn: register = NOT(imm16 << shift) (whole-register write).
                    value = !(imm16 << shift);
                }
                0b10 => {
                    let mask: u64 = 0xffffu64 << shift;
                    value = (value & !mask) | (imm16 << shift);
                }
                0b11 => {
                    let mask: u64 = 0xffffu64 << shift;
                    value = (value & !mask) | (imm16 << shift);
                }
                _ => panic!("unexpected move-wide opc {opc:#b}"),
            }
        }
        if size_x { value } else { value & 0xffff_ffff }
    }

    let mut enc = AArch64Encoder::new();
    for &(value, expect_words) in &[
        (0u64, 1usize),
        (0x1234, 1),
        (0xabcd_1234, 2),
        (0xffff_ffff, 2),
        (0x1234_5678_9abc_def0, 4),
        (0xffff_0000_0000_ffff, 2),
        (0x1_0000_0000, 1),
    ] {
        let start = enc.len() / 4;
        let count = enc.materialize_u64(value, Gpr::X9);
        assert_eq!(count, expect_words, "word count for {value:#x}");
        let words: Vec<u32> = enc.bytes()[start * 4..]
            .as_chunks::<4>()
            .0
            .iter()
            .copied()
            .map(u32::from_le_bytes)
            .collect();
        assert_eq!(decode(&words, true), value, "materialized {value:#x}");
    }

    // 32-bit materialization uses one or two words and clears the high half.
    let mut enc32 = AArch64Encoder::new();
    for &value in &[0u32, 0x1234, 0xabcd_1234, 0xffff_ffff] {
        let start = enc32.len() / 4;
        let count = enc32.materialize_u32(value, Gpr::X10);
        assert_eq!(count, if value >> 16 == 0 { 1 } else { 2 });
        let words: Vec<u32> = enc32.bytes()[start * 4..]
            .as_chunks::<4>()
            .0
            .iter()
            .copied()
            .map(u32::from_le_bytes)
            .collect();
        assert_eq!(decode(&words, false), u64::from(value));
    }
}

#[test]
fn extended_shifted_immediate_extraction() {
    assert_eq!(
        ShiftedImm::from_i32(7),
        Some(ShiftedImm {
            imm12: 7,
            shift: 0,
            inverted: false
        })
    );
    assert_eq!(
        ShiftedImm::from_i32(-8),
        Some(ShiftedImm {
            imm12: 8,
            shift: 0,
            inverted: true
        })
    );
    assert_eq!(
        ShiftedImm::from_i32(0x00ab_c000),
        Some(ShiftedImm {
            imm12: 0xabc,
            shift: 12,
            inverted: false
        })
    );
    assert_eq!(
        ShiftedImm::from_i32(-0x00ab_c000),
        Some(ShiftedImm {
            imm12: 0xabc,
            shift: 12,
            inverted: true
        })
    );
    assert!(ShiftedImm::from_i32(0x1234_5678).is_none());
    assert!(ShiftedImm::from_i32(0x1234_5000).is_none());
    assert!(ShiftedImm::from_i32(i32::MIN + 1).is_none());
}

#[test]
fn extended_condition_helpers() {
    assert_eq!(Condition::Eq.invert(), Some(Condition::Ne));
    assert_eq!(Condition::Ne.invert(), Some(Condition::Eq));
    assert_eq!(Condition::Ge.invert(), Some(Condition::Lt));
    assert_eq!(Condition::Al.invert(), None);
    assert_eq!(Condition::from_bits(0xb), Some(Condition::Lt));
    assert_eq!(Condition::from_bits(15), None);
    assert_eq!(Condition::Vs.bits(), 6);
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn extended_fixture_label_forward_and_backward() {
    let f = Fixture::new("labels");
    let expected = f.assemble(
        "L0:\n\
         b.eq L1\n\
         mov x0, x1\n\
         L1:\n\
         b L0\n",
    );

    let mut enc = AArch64Encoder::new();
    let l0 = enc.new_label();
    let l1 = enc.new_label();
    assert_eq!(enc.bind_label(l0).unwrap(), 0);
    enc.b_cond_label(Condition::Eq, l1).unwrap();
    enc.mov_reg(DataSize::X, Gpr::X0, Gpr::X1);
    assert_eq!(enc.bind_label(l1).unwrap(), 8);
    enc.b_label(l0).unwrap();
    assert_eq!(enc.resolve_labels().unwrap(), 2);
    assert!(enc.label_relocations().is_empty());

    assert_eq!(enc.bytes(), expected);
}

#[test]
fn extended_label_forward_backward_offsets() {
    let mut enc = AArch64Encoder::new();
    let ahead = enc.new_label();
    let behind = enc.new_label();
    assert_eq!(enc.bind_label(behind).unwrap(), 0);
    enc.mov_reg(DataSize::X, Gpr::X0, Gpr::X1); // offset 0
    let branch_site = enc.b_label(ahead).unwrap(); // offset 4 -> forward
    enc.mov_reg(DataSize::X, Gpr::X2, Gpr::X3); // offset 8
    assert_eq!(enc.bind_label(ahead).unwrap(), 12);
    let back_site = enc.b_cond_label(Condition::Ne, behind).unwrap(); // offset 12 -> backward
    assert_eq!(enc.resolve_labels().unwrap(), 2);

    assert_eq!(branch_site, 4);
    assert_eq!(back_site, 12);
    assert_eq!(
        enc.bytes(),
        [
            // mov x0, x1
            0xe0, 0x03, 0x01, 0xaa, // b +8 -> imm26 = 2
            0x02, 0x00, 0x00, 0x14, // mov x2, x3
            0xe2, 0x03, 0x03, 0xaa, // b.ne -12 -> imm19 = -3
            0xa1, 0xff, 0xff, 0x54,
        ]
    );
}

#[test]
fn extended_label_errors_are_checked_and_atomic() {
    let mut enc = AArch64Encoder::new();
    let known = enc.new_label();
    let unknown = {
        // A second label from a separate encoder has index 1, which is out of
        // bounds for the first encoder that only created index 0.
        let mut other = AArch64Encoder::new();
        other.new_label();
        other.new_label()
    };
    assert_eq!(
        enc.bind_label(unknown),
        Err(jsc_rs::baseline::aarch64::LabelError::UnknownLabel(unknown))
    );

    // Already bound.
    enc.bind_label(known).unwrap();
    assert_eq!(
        enc.bind_label(known),
        Err(jsc_rs::baseline::aarch64::LabelError::AlreadyBound(known))
    );

    // Invalid condition for a conditional branch.
    let target = enc.new_label();
    assert!(matches!(
        enc.b_cond_label(Condition::Al, target),
        Err(jsc_rs::baseline::aarch64::LabelError::InvalidCondition(
            Condition::Al
        ))
    ));

    // Unbound labels fail resolution and leave the buffer untouched.
    let mut enc = AArch64Encoder::new();
    let bound = enc.new_label();
    let unbound = enc.new_label();
    assert_eq!(enc.bind_label(bound).unwrap(), 0);
    enc.mov_reg(DataSize::X, Gpr::X0, Gpr::X1);
    enc.b_label(bound).unwrap();
    enc.b_label(unbound).unwrap();
    let before = enc.bytes().to_vec();
    assert_eq!(
        enc.resolve_labels(),
        Err(jsc_rs::baseline::aarch64::LabelError::Unbound(unbound))
    );
    assert_eq!(enc.bytes(), before);
    assert_eq!(enc.label_relocations().len(), 2);
}

#[test]
fn extended_patch_branch_form_checks_conditional_range() {
    let mut bytes = [0u8; 8];
    // A conditional branch beyond imm19 range is rejected without modifying bytes.
    let far = (i64::from(jsc_rs::baseline::aarch64::COND_BRANCH_DISP_MAX) + 1) * 4;
    let far = usize::try_from(far).unwrap();
    assert_eq!(
        jsc_rs::baseline::aarch64::patch_branch_form(
            &mut bytes,
            0,
            jsc_rs::baseline::aarch64::BranchForm::Conditional(Condition::Eq),
            far,
        ),
        Err(EncodeError::CondBranchDisplacementOutOfRange(
            jsc_rs::baseline::aarch64::COND_BRANCH_DISP_MAX + 1
        ))
    );
    assert_eq!(bytes, [0u8; 8]);

    // A nearby conditional branch patches to the expected imm19 word.
    assert_eq!(
        jsc_rs::baseline::aarch64::patch_branch_form(
            &mut bytes,
            0,
            jsc_rs::baseline::aarch64::BranchForm::Conditional(Condition::Ne),
            8,
        )
        .unwrap(),
        2
    );
    assert_eq!(&bytes[..4], &0x5400_0041u32.to_le_bytes());
}
