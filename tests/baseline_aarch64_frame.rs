// SPDX-License-Identifier: BSD-3-Clause
// Original Rust test suite (see LICENSE).

//! Tests for checked macOS ARM64 frame layouts, prologues, epilogues, stack
//! adjustments and call boundaries in `jsc_rs::baseline::aarch64::frame`.

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use jsc_rs::baseline::aarch64::AArch64Encoder;
use jsc_rs::baseline::aarch64::Gpr;
use jsc_rs::baseline::aarch64::double::Fpr;
use jsc_rs::baseline::aarch64::frame::{
    CallBoundary, FrameError, FrameKind, FrameLayout, MAX_STACK_ADJUST, validate_call_boundary,
};
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use jsc_rs::baseline::aarch64::frame::{
    emit_epilogue, emit_prologue, emit_return, emit_stack_adjust, ldp_fpr_offset_word,
    ldp_gpr_offset_word, ldp_gpr_post_word, stp_fpr_offset_word, stp_gpr_offset_word,
    stp_gpr_pre_word,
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
                "jsc_rs_aarch64_frame_fixture_{tag}_{}_{id}",
                std::process::id()
            ));
            fs::create_dir_all(&dir).expect("create fixture scratch dir under TMPDIR");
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
            assert!(ot_out.status.success(), "otool failed");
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
                        let word = u32::from_str_radix(token, 16).expect("valid word");
                        bytes.extend_from_slice(&word.to_le_bytes());
                    }
                }
            }
            assert!(!bytes.is_empty(), "no __text bytes:\n{text}");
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
fn frame_non_leaf_prologue_epilogue_match_clang() {
    let layout = FrameLayout::new(
        FrameKind::NonLeaf,
        &[Gpr::X19, Gpr::X20],
        &[Fpr::D8, Fpr::D9],
        16,
        8,
    )
    .unwrap();
    assert_eq!(layout.frame_size, 64);
    assert_eq!(layout.outgoing_offset, 0);
    assert_eq!(layout.saved_gpr_offset, 16);
    assert_eq!(layout.saved_fpr_offset, 32);
    assert_eq!(layout.spill_offset, 48);
    assert_eq!(layout.total_stack_bytes(), 80);

    let mut enc = AArch64Encoder::new();
    emit_prologue(&mut enc, &layout).unwrap();
    emit_epilogue(&mut enc, &layout).unwrap();
    emit_return(&mut enc);

    let f = Fixture::new("nonleaf");
    let expected = f.assemble(
        "stp x29, x30, [sp, #-16]!\n\
         mov x29, sp\n\
         sub sp, sp, #64\n\
         stp x19, x20, [sp, #16]\n\
         stp d8, d9, [sp, #32]\n\
         ldp d8, d9, [sp, #32]\n\
         ldp x19, x20, [sp, #16]\n\
         add sp, sp, #64\n\
         mov sp, x29\n\
         ldp x29, x30, [sp], #16\n\
         ret\n",
    );
    assert_eq!(enc.bytes(), expected);
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn frame_leaf_prologue_epilogue_match_clang() {
    let layout = FrameLayout::new(FrameKind::Leaf, &[Gpr::X19], &[], 0, 8).unwrap();
    assert_eq!(layout.frame_size, 16);
    assert_eq!(layout.saved_gpr_offset, 0);
    assert_eq!(layout.spill_offset, 8);
    assert_eq!(layout.total_stack_bytes(), 16);

    let mut enc = AArch64Encoder::new();
    emit_prologue(&mut enc, &layout).unwrap();
    emit_epilogue(&mut enc, &layout).unwrap();
    emit_return(&mut enc);

    let f = Fixture::new("leaf");
    let expected = f.assemble(
        "sub sp, sp, #16\n\
         str x19, [sp, #0]\n\
         ldr x19, [sp, #0]\n\
         add sp, sp, #16\n\
         ret\n",
    );
    assert_eq!(enc.bytes(), expected);
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn frame_stack_adjust_and_pairs_match_clang() {
    let f = Fixture::new("adjust");
    let expected = f.assemble(
        "sub sp, sp, #0x1000\n\
         add sp, sp, #0xfff000\n\
         stp x29, x30, [sp, #-16]!\n\
         ldp x29, x30, [sp], #16\n\
         stp x19, x20, [sp, #0]\n\
         ldp x19, x20, [sp, #0]\n\
         stp d8, d9, [sp, #0]\n\
         ldp d8, d9, [sp, #0]\n",
    );

    let mut enc = AArch64Encoder::new();
    emit_stack_adjust(&mut enc, 0x1000, false).unwrap();
    emit_stack_adjust(&mut enc, 0xfff000, true).unwrap();
    enc.emit_instruction_word(stp_gpr_pre_word(Gpr::FP, Gpr::LR, Gpr::SP, -16).unwrap());
    enc.emit_instruction_word(ldp_gpr_post_word(Gpr::FP, Gpr::LR, Gpr::SP, 16).unwrap());
    enc.emit_instruction_word(stp_gpr_offset_word(Gpr::X19, Gpr::X20, Gpr::SP, 0).unwrap());
    enc.emit_instruction_word(ldp_gpr_offset_word(Gpr::X19, Gpr::X20, Gpr::SP, 0).unwrap());
    enc.emit_instruction_word(stp_fpr_offset_word(Fpr::D8, Fpr::D9, Gpr::SP, 0).unwrap());
    enc.emit_instruction_word(ldp_fpr_offset_word(Fpr::D8, Fpr::D9, Gpr::SP, 0).unwrap());
    assert_eq!(enc.bytes(), expected);

    assert_eq!(
        emit_stack_adjust(&mut AArch64Encoder::new(), 0x1001, false),
        Err(FrameError::FrameTooLarge(0x1001))
    );
}

#[test]
fn frame_invalid_layouts_are_rejected() {
    assert_eq!(
        FrameLayout::new(FrameKind::Leaf, &[Gpr::X0], &[], 0, 0),
        Err(FrameError::InvalidSavedGpr(Gpr::X0))
    );
    assert_eq!(
        FrameLayout::new(FrameKind::Leaf, &[Gpr::X19, Gpr::X19], &[], 0, 0),
        Err(FrameError::DuplicateSavedGpr(19))
    );
    assert_eq!(
        FrameLayout::new(FrameKind::Leaf, &[], &[Fpr::D0], 0, 0),
        Err(FrameError::InvalidSavedFpr(Fpr::D0))
    );
    assert_eq!(
        FrameLayout::new(FrameKind::Leaf, &[], &[Fpr::D8, Fpr::D8], 0, 0),
        Err(FrameError::DuplicateSavedFpr(8))
    );
    assert_eq!(
        FrameLayout::new(FrameKind::Leaf, &[], &[], 16, 0),
        Err(FrameError::LeafWithOutgoing(16))
    );
    assert_eq!(
        FrameLayout::new(FrameKind::NonLeaf, &[], &[], 8, 0),
        Err(FrameError::MisalignedOutgoing(8))
    );
    assert_eq!(
        FrameLayout::new(FrameKind::NonLeaf, &[], &[], 0, 4),
        Err(FrameError::MisalignedSpill(4))
    );
    assert!(matches!(
        FrameLayout::new(FrameKind::NonLeaf, &[], &[], 0, MAX_STACK_ADJUST + 8),
        Err(FrameError::FrameTooLarge(_))
    ));
    // Saved FPRs must remain addressable by a 12-bit scaled offset.
    assert!(matches!(
        FrameLayout::new(FrameKind::NonLeaf, &[], &[Fpr::D8], 32768, 0),
        Err(FrameError::FrameTooLarge(_))
    ));
}

#[test]
fn frame_spill_addresses_are_checked() {
    let layout = FrameLayout::new(FrameKind::NonLeaf, &[Gpr::X19], &[], 16, 16).unwrap();
    assert_eq!(layout.spill_offset, 24);
    assert_eq!(layout.spill_address(0), Some(24));
    assert_eq!(layout.spill_address(8), Some(32));
    assert_eq!(layout.spill_address(16), None);
    assert_eq!(layout.spill_address(4), None);
}

#[test]
fn frame_call_boundary_is_validated() {
    let layout = FrameLayout::new(FrameKind::NonLeaf, &[Gpr::X19], &[Fpr::D8], 16, 0).unwrap();
    let good = CallBoundary {
        argument_regs: vec![Gpr::X0, Gpr::X1],
        callee_saved_gprs_used: vec![Gpr::X19],
        callee_saved_fprs_used: vec![Fpr::D8],
        outgoing_bytes: 16,
    };
    assert!(validate_call_boundary(&layout, &good).is_ok());

    let leaf = FrameLayout::new(FrameKind::Leaf, &[], &[], 0, 0).unwrap();
    assert_eq!(
        validate_call_boundary(&leaf, &good),
        Err(FrameError::CallInLeaf)
    );

    let mut bad = good.clone();
    bad.outgoing_bytes = 32;
    assert_eq!(
        validate_call_boundary(&layout, &bad),
        Err(FrameError::OutgoingMismatch {
            expected: 16,
            actual: 32
        })
    );

    let mut bad = good.clone();
    bad.argument_regs = vec![Gpr::X8];
    assert_eq!(
        validate_call_boundary(&layout, &bad),
        Err(FrameError::InvalidArgumentRegister(Gpr::X8))
    );

    let mut bad = good.clone();
    bad.argument_regs = vec![Gpr::X0, Gpr::X0];
    assert_eq!(
        validate_call_boundary(&layout, &bad),
        Err(FrameError::DuplicateArgument(Gpr::X0))
    );

    let mut bad = good.clone();
    bad.callee_saved_gprs_used = vec![Gpr::X20];
    assert_eq!(
        validate_call_boundary(&layout, &bad),
        Err(FrameError::UnsavedCalleeSavedGpr(Gpr::X20))
    );

    let mut bad = good;
    bad.callee_saved_fprs_used = vec![Fpr::D9];
    assert_eq!(
        validate_call_boundary(&layout, &bad),
        Err(FrameError::UnsavedCalleeSavedFpr(Fpr::D9))
    );
}
