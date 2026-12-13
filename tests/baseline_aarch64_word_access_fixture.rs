// SPDX-License-Identifier: BSD-3-Clause
// Original Rust test suite (see LICENSE).

//! Apple assembler fixtures for cross-width access words used by the word
//! runner. Kept in a separate, platform-gated test binary.

use jsc_rs::baseline::aarch64::access::{
    AccessDescriptor, AccessKind, DenseArrayDescriptor, DenseKind, TypedKind, TypedViewDescriptor,
    compile_plan,
};
use jsc_rs::baseline::aarch64::double::{Fpr, fcvt_s_to_d_word};
use jsc_rs::baseline::aarch64::{
    Gpr, MemOp, MemSize, fp_load_store_unsigned_word_32, load_signed_unsigned_word,
    load_store_unsigned_word,
};
use jsc_rs::values::ValueBits;

fn assemble_arm64(name: &str, assembly: &str) -> Vec<u32> {
    use std::fs;
    use std::process::Command;

    let dir = std::env::temp_dir().join(format!(
        "jsc_rs_word_access_fixture_{}_{}",
        std::process::id(),
        name
    ));
    fs::create_dir_all(&dir).unwrap();
    let src = dir.join("f.s");
    let obj = dir.join("f.o");
    fs::write(&src, assembly).unwrap();
    let status = Command::new("clang")
        .args(["-target", "arm64-apple-darwin", "-c"])
        .arg(&src)
        .arg("-o")
        .arg(&obj)
        .status()
        .unwrap();
    assert!(status.success());
    let out = Command::new(if cfg!(target_os = "macos") {
        "otool"
    } else {
        "llvm-otool"
    })
    .arg("-t")
    .arg(&obj)
    .output()
    .unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    let mut words = Vec::new();
    for line in text.lines() {
        for token in line.split_whitespace() {
            if token.len() == 8 && token.bytes().all(|b| b.is_ascii_hexdigit()) {
                words.push(u32::from_str_radix(token, 16).unwrap());
            }
        }
    }
    let _ = fs::remove_dir_all(&dir);
    words
}

fn view(kind: TypedKind) -> AccessDescriptor {
    AccessDescriptor::TypedView(TypedViewDescriptor::new(1, 2, kind, 4, 0, 7, true).unwrap())
}

#[test]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "requires clang with ARM64 Mach-O support and llvm-otool"
)]
fn int8_load_plan_matches_clang() {
    let plan = compile_plan(view(TypedKind::Int8), AccessKind::Load, 1, 1).unwrap();
    let word = load_signed_unsigned_word(MemSize::B, Gpr::X0, Gpr::X12, 0).unwrap();
    assert!(plan.words.contains(&word));
    let clang = assemble_arm64(
        "int8_load",
        ".text\n.globl _f\n_f:\n  ldrsb w0, [x12]\n  ret\n",
    );
    assert_eq!(clang[0], word);
}

#[test]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "requires clang with ARM64 Mach-O support and llvm-otool"
)]
fn uint8_store_plan_matches_clang() {
    let plan = compile_plan(view(TypedKind::Uint8), AccessKind::Store, 2, 1).unwrap();
    let word = load_store_unsigned_word(MemSize::B, MemOp::Store, Gpr::X6, Gpr::X12, 0).unwrap();
    assert!(plan.words.contains(&word));
    let clang = assemble_arm64(
        "uint8_store",
        ".text\n.globl _f\n_f:\n  strb w6, [x12]\n  ret\n",
    );
    assert_eq!(clang[0], word);
}

#[test]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "requires clang with ARM64 Mach-O support and llvm-otool"
)]
fn float32_load_plan_matches_clang() {
    let plan = compile_plan(view(TypedKind::Float32), AccessKind::Load, 3, 1).unwrap();
    let load = fp_load_store_unsigned_word_32(MemOp::Load, Fpr::D16, Gpr::X12, 0).unwrap();
    let convert = fcvt_s_to_d_word(Fpr::D16, Fpr::D16);
    assert!(plan.words.contains(&load));
    assert!(plan.words.contains(&convert));
    let clang = assemble_arm64(
        "float32_load",
        ".text\n.globl _f\n_f:\n  ldr s16, [x12]\n  fcvt d16, s16\n  ret\n",
    );
    assert_eq!(clang[0], load);
    assert_eq!(clang[1], convert);
}

#[test]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "requires clang with ARM64 Mach-O support and llvm-otool"
)]
fn dense_int32_load_plan_matches_clang() {
    let descriptor = AccessDescriptor::Dense(
        DenseArrayDescriptor::new(
            1,
            2,
            4,
            DenseKind::Int32,
            false,
            ValueBits::from_i32(0x7fff).raw(),
        )
        .unwrap(),
    );
    let plan = compile_plan(descriptor, AccessKind::Load, 7, 1).unwrap();
    let word = load_store_unsigned_word(MemSize::W, MemOp::Load, Gpr::X0, Gpr::X12, 0)
        .expect("dense Int32 load word");
    assert!(plan.words.contains(&word));
    let clang = assemble_arm64(
        "dense_int32_load",
        ".text\n.globl _f\n_f:\n  ldr w0, [x12]\n  ret\n",
    );
    assert_eq!(clang[0], word);
}
