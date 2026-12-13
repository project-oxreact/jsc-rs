// SPDX-License-Identifier: BSD-3-Clause
// Original Rust test suite (see LICENSE).

//! Tests for the checked AArch64 encoders in `jsc_rs::baseline::aarch64`.
//!
//! The fixture tests assemble small `.s` files with the local Apple clang and
//! read the resulting `__TEXT,__text` bytes with `otool`, comparing them byte
//! for byte with the Rust encoders. They run only on macOS ARM64. All scratch
//! files live under `$TMPDIR` and are removed on drop. No test allocates
//! executable memory or runs native machine code.

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use jsc_rs::baseline::aarch64::IMM12_MAX;
use jsc_rs::baseline::aarch64::{
    AArch64Encoder, AddOp, BRANCH_DISP_MAX, BRANCH_DISP_MIN, BranchKind, DataSize, EncodeError,
    Gpr, Shift, add_sub_imm_word, add_sub_reg_word, branch_word, patch_branch, ret_word,
};
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use std::fs;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use std::path::PathBuf;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use std::process::Command;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
static FIXTURE_COUNTER: AtomicU64 = AtomicU64::new(0);

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
struct Fixture {
    dir: PathBuf,
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
impl Fixture {
    fn new(tag: &str) -> Self {
        let base = std::env::var_os("TMPDIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let id = FIXTURE_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = base.join(format!(
            "jsc_rs_aarch64_fixture_{tag}_{}_{id}",
            std::process::id()
        ));
        fs::create_dir(&dir).expect("create fixture scratch dir under TMPDIR");
        Self { dir }
    }

    /// Assemble `body` with Apple clang for ARM64 and return the raw little-endian
    /// bytes of the `__TEXT,__text` section.
    fn assemble(&self, body: &str) -> Vec<u8> {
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
            .expect("invoke Apple clang assembler for independent ARM64 verification");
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

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn arm64_fixture_add_sub_immediate_forms() {
    let fixture = Fixture::new("imm");
    let expected = fixture.assemble(
        "add x0, x1, #7\n\
         add x2, x3, #0x123\n\
         sub w4, w5, #9\n\
         add sp, sp, #16\n\
         add x6, x7, #0xabc, lsl #12\n\
         sub w8, w9, #1, lsl #12\n",
    );

    let mut enc = AArch64Encoder::new();
    enc.add_imm(DataSize::X, Gpr::X0, Gpr::X1, 7, 0).unwrap();
    enc.add_imm(DataSize::X, Gpr::X2, Gpr::X3, 0x123, 0)
        .unwrap();
    enc.sub_imm(DataSize::W, Gpr::X4, Gpr::X5, 9, 0).unwrap();
    enc.add_imm(DataSize::X, Gpr::SP, Gpr::SP, 16, 0).unwrap();
    enc.add_imm(DataSize::X, Gpr::X6, Gpr::X7, 0xabc, 12)
        .unwrap();
    enc.sub_imm(DataSize::W, Gpr::X8, Gpr::X9, 1, 12).unwrap();

    assert_eq!(enc.bytes(), expected);
    assert_eq!(enc.len(), expected.len());
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn arm64_fixture_add_sub_register_forms() {
    let fixture = Fixture::new("reg");
    let expected = fixture.assemble(
        "add x0, x1, x2\n\
         sub w3, w4, w5\n\
         add x6, x7, x8, lsl #5\n\
         sub w9, w10, w11, lsr #7\n\
         add x12, x13, x14, asr #17\n\
         sub w15, w16, w17, asr #3\n",
    );

    let mut enc = AArch64Encoder::with_capacity(expected.len());
    enc.add_reg(DataSize::X, Gpr::X0, Gpr::X1, Gpr::X2, Shift::Lsl, 0)
        .unwrap();
    enc.sub_reg(DataSize::W, Gpr::X3, Gpr::X4, Gpr::X5, Shift::Lsl, 0)
        .unwrap();
    enc.add_reg(DataSize::X, Gpr::X6, Gpr::X7, Gpr::X8, Shift::Lsl, 5)
        .unwrap();
    enc.sub_reg(DataSize::W, Gpr::X9, Gpr::X10, Gpr::X11, Shift::Lsr, 7)
        .unwrap();
    enc.add_reg(DataSize::X, Gpr::X12, Gpr::X13, Gpr::X14, Shift::Asr, 17)
        .unwrap();
    enc.sub_reg(DataSize::W, Gpr::X15, Gpr::X16, Gpr::X17, Shift::Asr, 3)
        .unwrap();

    assert_eq!(enc.bytes(), expected);
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn arm64_fixture_ret_forms() {
    let fixture = Fixture::new("ret");
    let expected = fixture.assemble("ret\nret x0\nret x8\n");

    let mut enc = AArch64Encoder::new();
    enc.ret(Gpr::LR);
    enc.ret(Gpr::X0);
    enc.ret(Gpr::X8);

    assert_eq!(enc.bytes(), expected);
    assert_eq!(ret_word(Gpr::LR), 0xd65f_03c0);
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn arm64_fixture_branch_words_and_fixups() {
    let fixture = Fixture::new("branch");
    let expected = fixture.assemble("b .+8\nbl .-4\nb .+0x100\nb .-0x80\n");

    // Direct word encodings match all four fixture words, forward and backward.
    let words = [
        branch_word(BranchKind::B, 2).unwrap(),
        branch_word(BranchKind::Bl, -1).unwrap(),
        branch_word(BranchKind::B, 64).unwrap(),
        branch_word(BranchKind::B, -32).unwrap(),
    ];
    for (word, chunk) in words.iter().zip(expected.as_chunks::<4>().0) {
        assert_eq!(&word.to_le_bytes()[..], chunk);
    }

    // Placeholders plus link-time fixups reproduce the same bytes. The fourth
    // branch is emitted directly because its target lies before the buffer.
    let mut enc = AArch64Encoder::new();
    let s0 = enc.emit_branch_fixup(BranchKind::B);
    let s1 = enc.emit_branch_fixup(BranchKind::Bl);
    let s2 = enc.emit_branch_fixup(BranchKind::B);
    let s3 = enc.branch(BranchKind::B, -32).unwrap();
    assert_eq!((s0, s1, s2, s3), (0, 4, 8, 12));
    assert_eq!(enc.branch(BranchKind::B, 2).unwrap(), 16);
    assert_eq!(enc.link_branch(s0, 8).unwrap(), 2);
    assert_eq!(enc.link_branch(s1, 0).unwrap(), -1);
    assert_eq!(enc.link_branch(s2, 8 + 0x100).unwrap(), 64);

    assert_eq!(&enc.bytes()[..16], expected.as_slice());
    assert!(enc.fixups().iter().all(|fixup| fixup.is_linked()));
    assert_eq!(enc.fixups()[0].target_offset, Some(8));
    assert_eq!(enc.fixups()[1].target_offset, Some(0));
    assert_eq!(enc.fixups()[2].target_offset, Some(0x108));

    // A backward fixup across a synthetic buffer writes the same word as clang.
    let mut backing = vec![0u8; 0x84];
    assert_eq!(
        patch_branch(&mut backing, 0x80, BranchKind::B, 0).unwrap(),
        -32
    );
    assert_eq!(&backing[0x80..0x84], &expected[12..16]);
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn arm64_fixture_disp_and_imm_boundaries() {
    let fixture = Fixture::new("bounds");
    let expected = fixture.assemble(
        "add x0, x1, #0xfff\n\
         add x2, x3, #0xfff, lsl #12\n\
         add x4, x5, x6, lsl #63\n\
         sub w7, w8, w9, lsl #31\n\
         b .+0x7fffffc\n\
         bl .-0x8000000\n",
    );

    let mut enc = AArch64Encoder::new();
    enc.add_imm(DataSize::X, Gpr::X0, Gpr::X1, IMM12_MAX, 0)
        .unwrap();
    enc.add_imm(DataSize::X, Gpr::X2, Gpr::X3, IMM12_MAX, 12)
        .unwrap();
    enc.add_reg(DataSize::X, Gpr::X4, Gpr::X5, Gpr::X6, Shift::Lsl, 63)
        .unwrap();
    enc.sub_reg(DataSize::W, Gpr::X7, Gpr::X8, Gpr::X9, Shift::Lsl, 31)
        .unwrap();
    enc.branch(BranchKind::B, BRANCH_DISP_MAX).unwrap();
    enc.branch(BranchKind::Bl, BRANCH_DISP_MIN).unwrap();

    assert_eq!(enc.bytes(), expected);
}

#[test]
fn aarch64_known_word_encodings() {
    assert_eq!(
        add_sub_imm_word(DataSize::X, AddOp::Add, Gpr::X0, Gpr::X1, 7, 0).unwrap(),
        0x9100_1c20
    );
    assert_eq!(
        add_sub_imm_word(DataSize::W, AddOp::Sub, Gpr::X4, Gpr::X5, 9, 0).unwrap(),
        0x5100_24a4
    );
    assert_eq!(
        add_sub_reg_word(
            DataSize::X,
            AddOp::Add,
            Gpr::X6,
            Gpr::X7,
            Gpr::X8,
            Shift::Lsl,
            0
        )
        .unwrap(),
        0x8b08_00e6
    );
    assert_eq!(ret_word(Gpr::LR), 0xd65f_03c0);
    assert_eq!(branch_word(BranchKind::B, 2).unwrap(), 0x1400_0002);
    assert_eq!(branch_word(BranchKind::Bl, -1).unwrap(), 0x97ff_ffff);
}

#[test]
fn aarch64_imm12_and_shift_range_checks() {
    assert_eq!(
        add_sub_imm_word(DataSize::X, AddOp::Add, Gpr::X0, Gpr::X1, 4096, 0),
        Err(EncodeError::Immediate12OutOfRange(4096))
    );
    assert_eq!(
        add_sub_imm_word(DataSize::X, AddOp::Add, Gpr::X0, Gpr::X1, 0x1234, 12),
        Err(EncodeError::Immediate12OutOfRange(0x1234))
    );
    for bad in [1, 11, 13, 24] {
        assert_eq!(
            add_sub_imm_word(DataSize::X, AddOp::Sub, Gpr::X0, Gpr::X1, 1, bad),
            Err(EncodeError::InvalidImmediateShift(bad))
        );
    }

    let mut enc = AArch64Encoder::new();
    enc.add_imm(DataSize::X, Gpr::X0, Gpr::X1, 7, 0).unwrap();
    let before = enc.bytes().to_vec();
    assert!(enc.add_imm(DataSize::X, Gpr::X0, Gpr::X1, 4096, 0).is_err());
    assert!(enc.sub_imm(DataSize::X, Gpr::X0, Gpr::X1, 0, 13).is_err());
    assert_eq!(enc.bytes(), before);
    assert!(enc.fixups().is_empty());
}

#[test]
fn aarch64_register_shift_range_checks() {
    assert_eq!(
        add_sub_reg_word(
            DataSize::W,
            AddOp::Add,
            Gpr::X0,
            Gpr::X1,
            Gpr::X2,
            Shift::Lsl,
            32
        ),
        Err(EncodeError::ShiftAmountOutOfRange {
            amount: 32,
            max: 31
        })
    );
    assert_eq!(
        add_sub_reg_word(
            DataSize::X,
            AddOp::Sub,
            Gpr::X0,
            Gpr::X1,
            Gpr::X2,
            Shift::Asr,
            64
        ),
        Err(EncodeError::ShiftAmountOutOfRange {
            amount: 64,
            max: 63
        })
    );
    assert!(
        add_sub_reg_word(
            DataSize::W,
            AddOp::Add,
            Gpr::X0,
            Gpr::X1,
            Gpr::X2,
            Shift::Lsr,
            31
        )
        .is_ok()
    );
    assert!(
        add_sub_reg_word(
            DataSize::X,
            AddOp::Add,
            Gpr::X0,
            Gpr::X1,
            Gpr::X2,
            Shift::Lsl,
            63
        )
        .is_ok()
    );

    // Register 31 is accepted and encodes SP/ZR; higher numbers are rejected.
    assert_eq!(Gpr::new(31), Some(Gpr::SP));
    assert_eq!(Gpr::new(32), None);
    assert_eq!(Gpr::new(255), None);
    assert_eq!(Gpr::ZR.code(), 31);
    assert_eq!(Gpr::SP.code(), 31);
    assert_eq!(Gpr::LR.code(), 30);
}

#[test]
fn aarch64_branch_range_checks() {
    assert!(branch_word(BranchKind::B, BRANCH_DISP_MAX).is_ok());
    assert!(branch_word(BranchKind::Bl, BRANCH_DISP_MIN).is_ok());
    assert!(branch_word(BranchKind::B, BRANCH_DISP_MAX + 1).is_err());
    assert!(branch_word(BranchKind::B, BRANCH_DISP_MIN - 1).is_err());
    assert!(branch_word(BranchKind::Bl, i32::MAX).is_err());
    assert!(branch_word(BranchKind::B, i32::MIN).is_err());

    let mut enc = AArch64Encoder::new();
    enc.branch(BranchKind::B, 2).unwrap();
    let before = enc.bytes().to_vec();
    assert!(enc.branch(BranchKind::B, BRANCH_DISP_MAX + 1).is_err());
    assert_eq!(enc.bytes(), before);
}

#[test]
fn aarch64_patch_and_link_error_checks() {
    let mut bytes = [0u8; 8];
    let mut short = [0u8; 7];
    assert_eq!(
        patch_branch(&mut short, 4, BranchKind::B, 0),
        Err(EncodeError::InvalidBranchSite { offset: 4, len: 7 })
    );
    assert_eq!(
        patch_branch(&mut bytes, 8, BranchKind::B, 0),
        Err(EncodeError::InvalidBranchSite { offset: 8, len: 8 })
    );
    assert_eq!(
        patch_branch(&mut bytes, 6, BranchKind::B, 0),
        Err(EncodeError::InvalidBranchSite { offset: 6, len: 8 })
    );
    assert_eq!(
        patch_branch(&mut bytes, 0, BranchKind::B, 2),
        Err(EncodeError::MisalignedTarget(2))
    );
    assert_eq!(bytes, [0u8; 8]);

    let mut enc = AArch64Encoder::new();
    let site = enc.emit_branch_fixup(BranchKind::B);
    assert_eq!(
        enc.fixups()[0],
        jsc_rs::baseline::aarch64::BranchFixup {
            kind: BranchKind::B,
            site_offset: site,
            target_offset: None,
        }
    );
    assert_eq!(
        enc.link_branch(site + 4, 4),
        Err(EncodeError::UnknownBranchSite(site + 4))
    );
    assert_eq!(
        enc.link_branch(site, 2),
        Err(EncodeError::MisalignedTarget(2))
    );
    assert!(!enc.fixups()[0].is_linked());
    assert_eq!(
        enc.bytes(),
        branch_word(BranchKind::B, 0).unwrap().to_le_bytes()
    );

    // A fixup that would overflow the signed 26-bit field leaves state intact.
    assert!(
        enc.link_branch(site, (BRANCH_DISP_MAX as usize + 1) * 4)
            .is_err()
    );
    assert!(!enc.fixups()[0].is_linked());
    assert_eq!(
        enc.bytes(),
        branch_word(BranchKind::B, 0).unwrap().to_le_bytes()
    );
}
