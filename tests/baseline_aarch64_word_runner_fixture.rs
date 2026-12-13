// SPDX-License-Identifier: BSD-3-Clause
// Original Rust test suite (see LICENSE).

//! Apple assembler fixtures for word-executor ABI and handoff encodings.

use jsc_rs::baseline::aarch64::script::BlockClass;
use jsc_rs::baseline::aarch64::word_runner::{WordConfig, WordRunner};
use jsc_rs::baseline::aarch64::{AddOp, DataSize, Gpr, add_sub_imm_word, ret_word};
use jsc_rs::compiler::{Script, compile};

fn compile_source(source: &str) -> Script {
    let utf16: Vec<u16> = source.encode_utf16().collect();
    compile(&utf16).expect("compile test script")
}

fn word_runner(script: &Script, index: usize) -> WordRunner<'_> {
    WordRunner::new(
        script.function_block(index).unwrap(),
        BlockClass::Function(index as u32),
        WordConfig::default(),
    )
    .unwrap()
}

fn assemble_arm64(name: &str, assembly: &str) -> Vec<u32> {
    use std::fs;
    use std::process::Command;

    let dir = std::env::temp_dir().join(format!(
        "jsc_rs_word_fixture_{}_{}",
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

fn word_at(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

fn branch_with_displacement(name: &str, code_offset: usize, target: usize) -> u32 {
    let displacement = (target - code_offset) / 4;
    let mut assembly = String::from(".text\n.globl _f\n_f:\n");
    for _ in 0..code_offset / 4 {
        assembly.push_str("  nop\n");
    }
    assembly.push_str("  b Ltarget\n");
    for _ in 0..displacement.saturating_sub(1) {
        assembly.push_str("  nop\n");
    }
    assembly.push_str("Ltarget:\n  ret\n");
    assemble_arm64(name, &assembly)[code_offset / 4]
}

#[test]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "requires clang with ARM64 Mach-O support and llvm-otool"
)]
fn word_abi_prologue_and_slow_stub_match_clang() {
    let script = compile_source(
        "function f(a,n){ var s=0,i=0; while(i<n){ s=s+a[i]; i=i+1; } return s; } f(0,2);",
    );
    let runner = word_runner(&script, 0);
    let frame = runner.frame_size();
    assert!(frame > 0);
    let prologue = add_sub_imm_word(DataSize::X, AddOp::Sub, Gpr::SP, Gpr::SP, frame, 0).unwrap();
    assert_eq!(word_at(runner.code_bytes(), 0), prologue);
    let clang = assemble_arm64(
        "prologue",
        &format!(".text\n.globl _f\n_f:\n  sub sp, sp, #{frame}\n  ret\n"),
    );
    assert_eq!(clang[0], prologue);

    let stub = runner.slow_stub_offset().expect("slow stub");
    let expected = [
        add_sub_imm_word(DataSize::X, AddOp::Add, Gpr::SP, Gpr::SP, frame, 0).unwrap(),
        ret_word(Gpr::LR),
    ];
    let mut bytes = Vec::new();
    for word in expected {
        bytes.extend_from_slice(&word.to_le_bytes());
    }
    assert_eq!(&runner.code_bytes()[stub..stub + 8], bytes.as_slice());
    let clang = assemble_arm64(
        "slow",
        &format!(".text\n.globl _f\n_f:\n  add sp, sp, #{frame}\n  ret\n"),
    );
    assert_eq!(&clang[..2], &expected);
}

#[test]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "requires clang with ARM64 Mach-O support and llvm-otool"
)]
fn word_call_and_access_handoff_branches_match_clang() {
    let call_script =
        compile_source("function h(x){ return x+1; } function f(g,a){ return g(a); } f(h,2);");
    let call_runner = word_runner(&call_script, 1);
    let site = call_runner.call_sites()[0];
    assert_eq!(
        word_at(call_runner.code_bytes(), site.code_offset),
        branch_with_displacement(
            "call_handoff",
            site.code_offset,
            call_runner.call_stub_offset()
        )
    );

    let access_script = compile_source(
        "function f(a,n){ var s=0,i=0; while(i<n){ s=s+a[i]; i=i+1; } return s; } f(0,2);",
    );
    let access_runner = word_runner(&access_script, 0);
    let site = access_runner
        .access_sites()
        .iter()
        .find(|site| site.kind == jsc_rs::baseline::aarch64::access::AccessKind::Load)
        .expect("access site");
    assert_eq!(
        word_at(access_runner.code_bytes(), site.code_offset),
        branch_with_displacement(
            "access_handoff",
            site.code_offset,
            access_runner.access_stub_offset()
        )
    );
}
