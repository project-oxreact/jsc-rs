// SPDX-License-Identifier: BSD-3-Clause
// Original Rust test suite (see LICENSE).

//! Tests for the linked, non-executable ARM64 block builder in
//! `jsc_rs::baseline::aarch64::linked`.

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use jsc_rs::baseline::aarch64::double::Fpr;
use jsc_rs::baseline::aarch64::frame::{FrameKind, FrameLayout};
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use jsc_rs::baseline::aarch64::integer::RelocKind;
use jsc_rs::baseline::aarch64::integer::SiteId;
use jsc_rs::baseline::aarch64::linked::{BlockBuilder, BlockError, checked_literal_displacement};
use jsc_rs::baseline::aarch64::metadata::MetadataError;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use jsc_rs::baseline::aarch64::metadata::{ResumeEdge, StackMapEntry};
use jsc_rs::baseline::aarch64::{
    AddOp, Condition, DataSize, Gpr, NOP, add_sub_imm_word, compare_imm_word,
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
                "jsc_rs_aarch64_linked_fixture_{tag}_{}_{id}",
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

fn leaf_frame() -> FrameLayout {
    FrameLayout::new(FrameKind::Leaf, &[], &[], 0, 0).unwrap()
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn linked_mixed_control_flow_and_literal_pool_match_clang() {
    let layout = FrameLayout::new(FrameKind::NonLeaf, &[], &[], 0, 8).unwrap();
    let mut builder = BlockBuilder::new(layout.clone());
    builder.emit_prologue().unwrap();

    let site0 = SiteId(0);
    builder.begin_site(site0).unwrap();
    builder.load_gpr_literal(site0, Gpr::X0, 3).unwrap();
    builder.end_site(site0).unwrap();

    let lloop = builder.new_label().unwrap();
    builder.bind(lloop).unwrap();
    {
        let enc = builder.encoder_mut();
        enc.emit_instruction_word(
            add_sub_imm_word(DataSize::X, AddOp::Sub, Gpr::X0, Gpr::X0, 1, 0).unwrap(),
        );
        enc.emit_instruction_word(
            compare_imm_word(DataSize::X, AddOp::Sub, Gpr::X0, 0, 0).unwrap(),
        );
    }

    let site1 = SiteId(1);
    builder.begin_site(site1).unwrap();
    builder.cond_branch(site1, Condition::Ne, lloop).unwrap();
    builder.end_site(site1).unwrap();
    builder.emit_epilogue().unwrap();
    builder.emit_return();

    builder.set_resume_offset(site0, 100);
    builder.set_resume_offset(site1, 104);
    builder.add_resume_edge(ResumeEdge {
        site: site0,
        bytecode_offset: 100,
        byte_offset: 12,
    });
    builder.add_stack_map(StackMapEntry::new(12, &[Gpr::X0], &[], &[0], &layout).unwrap());

    let block = builder.finish().unwrap();
    assert_eq!(block.code_size, 48);
    assert_eq!(block.pool_offset, 48);
    assert_eq!(block.literals, vec![3]);
    assert_eq!(block.relocations.len(), 1);
    assert_eq!(block.relocations[0].kind, RelocKind::Branch19);
    assert_eq!(block.metadata.code_size(), 48);
    block.validate().unwrap();

    let f = Fixture::new("loop");
    let expected = f.assemble(
        "stp x29, x30, [sp, #-16]!\n\
         mov x29, sp\n\
         sub sp, sp, #16\n\
         ldr x0, Lpool\n\
         Lloop:\n\
         sub x0, x0, #1\n\
         cmp x0, #0\n\
         b.ne Lloop\n\
         add sp, sp, #16\n\
         mov sp, x29\n\
         ldp x29, x30, [sp], #16\n\
         ret\n\
         .p2align 3\n\
         Lpool:\n\
         .quad 3\n",
    );
    assert_eq!(block.bytes(), expected);
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn linked_forward_branch_and_literal_dedup_match_clang() {
    let layout = leaf_frame();
    let mut builder = BlockBuilder::new(layout);
    let skip = builder.new_label().unwrap();
    builder.branch(SiteId(0), skip).unwrap();
    builder.encoder_mut().emit_instruction_word(NOP);
    builder.bind(skip).unwrap();
    let block = builder.finish().unwrap();
    assert_eq!(block.relocations.len(), 1);
    assert_eq!(block.relocations[0].kind, RelocKind::Branch26);
    assert_eq!(block.relocations[0].target_offset, 8);

    let f = Fixture::new("forward");
    let expected = f.assemble("b Lskip\nnop\nLskip:\n");
    assert_eq!(block.bytes(), expected);

    // Duplicate literal values share one pool entry.
    let mut builder = BlockBuilder::new(leaf_frame());
    let site = SiteId(0);
    builder.begin_site(site).unwrap();
    builder.load_gpr_literal(site, Gpr::X0, 0x1122).unwrap();
    builder.load_gpr_literal(site, Gpr::X1, 0x1122).unwrap();
    builder.end_site(site).unwrap();
    builder.set_resume_offset(site, 0);
    let block = builder.finish().unwrap();
    assert_eq!(block.literals, vec![0x1122]);
    assert_eq!(block.literal_refs.len(), 2);
    block.validate().unwrap();
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn linked_fpr_literal_matches_clang() {
    let mut builder = BlockBuilder::new(leaf_frame());
    let site = SiteId(0);
    builder.begin_site(site).unwrap();
    builder
        .load_fpr_literal(site, Fpr::D0, 0x3ff0_0000_0000_0000)
        .unwrap();
    builder.end_site(site).unwrap();
    builder.set_resume_offset(site, 0);
    let block = builder.finish().unwrap();

    let f = Fixture::new("fpr");
    let expected = f.assemble(
        "ldr d0, Lpool\n\
         .p2align 3\n\
         Lpool:\n\
         .quad 0x3ff0000000000000\n",
    );
    assert_eq!(block.bytes(), expected);
}

#[test]
fn linked_literal_displacement_checks() {
    let max = (1i32 << 18) - 1;
    assert_eq!(checked_literal_displacement(0, (max as usize) * 4), Ok(max));
    assert!(matches!(
        checked_literal_displacement(0, (1usize << 18) * 4),
        Err(BlockError::LiteralOutOfRange { .. })
    ));
    assert!(matches!(
        checked_literal_displacement(2, 0),
        Err(BlockError::MisalignedLiteral { .. })
    ));
}

#[test]
fn linked_rejects_invalid_labels_sites_and_metadata() {
    // Unbound label.
    let mut builder = BlockBuilder::new(leaf_frame());
    let label = builder.new_label().unwrap();
    builder.branch(SiteId(0), label).unwrap();
    assert_eq!(builder.finish(), Err(BlockError::UnboundLabel(label)));

    // Duplicate bind.
    let mut builder = BlockBuilder::new(leaf_frame());
    let label = builder.new_label().unwrap();
    builder.bind(label).unwrap();
    assert_eq!(builder.bind(label), Err(BlockError::DuplicateLabel(label)));

    // Duplicate and unknown sites.
    let mut builder = BlockBuilder::new(leaf_frame());
    builder.begin_site(SiteId(0)).unwrap();
    assert_eq!(
        builder.begin_site(SiteId(0)),
        Err(BlockError::DuplicateSite(SiteId(0)))
    );
    assert_eq!(
        builder.end_site(SiteId(1)),
        Err(BlockError::UnknownSite(SiteId(1)))
    );

    // Unterminated site.
    let mut builder = BlockBuilder::new(leaf_frame());
    builder.begin_site(SiteId(0)).unwrap();
    assert_eq!(
        builder.finish(),
        Err(BlockError::UnterminatedSite(SiteId(0)))
    );

    // Invalid conditional condition.
    let mut builder = BlockBuilder::new(leaf_frame());
    let label = builder.new_label().unwrap();
    builder.bind(label).unwrap();
    assert!(matches!(
        builder.cond_branch(SiteId(0), Condition::Al, label),
        Err(BlockError::Label(_))
    ));

    // Missing resume offset for a recorded site.
    let mut builder = BlockBuilder::new(leaf_frame());
    builder.begin_site(SiteId(0)).unwrap();
    builder.end_site(SiteId(0)).unwrap();
    assert!(matches!(
        builder.finish(),
        Err(BlockError::Metadata(MetadataError::UnknownSite(SiteId(0))))
    ));

    // Word budget.
    let mut builder = BlockBuilder::with_limit(leaf_frame(), 0);
    builder.encoder_mut().emit_instruction_word(NOP);
    assert!(matches!(builder.finish(), Err(BlockError::TooLarge { .. })));
}

#[test]
fn linked_validation_rejects_corruption() {
    let mut builder = BlockBuilder::new(leaf_frame());
    let label = builder.new_label().unwrap();
    builder.branch(SiteId(0), label).unwrap();
    builder.bind(label).unwrap();
    let block = builder.finish().unwrap();
    block.validate().unwrap();

    let mut truncated = block.clone();
    truncated.bytes.truncate(truncated.bytes.len() - 4);
    assert!(truncated.validate().is_err());

    let mut bad_pool = block.clone();
    bad_pool.pool_offset += 8;
    assert!(bad_pool.validate().is_err());

    let mut bad_reloc = block.clone();
    bad_reloc.relocations[0].target_offset = bad_reloc.code_size + 4;
    assert!(bad_reloc.validate().is_err());

    // A literal reference outside the code region is rejected.
    let mut builder = BlockBuilder::new(leaf_frame());
    let site = SiteId(0);
    builder.begin_site(site).unwrap();
    builder.load_gpr_literal(site, Gpr::X0, 7).unwrap();
    builder.end_site(site).unwrap();
    builder.set_resume_offset(site, 0);
    let block = builder.finish().unwrap();
    let mut bad_literal = block.clone();
    bad_literal.literal_refs[0].instruction_offset = bad_literal.code_size;
    assert!(bad_literal.validate().is_err());
}

use jsc_rs::baseline::aarch64::frame::{ldp_gpr_post_word, stp_gpr_pre_word};
use jsc_rs::baseline::aarch64::{mov_reg_word, ret_word};
use std::collections::BTreeMap;

struct Machine {
    x: [u64; 32],
    sp: u64,
    z: bool,
    steps: usize,
}

fn word_at(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

fn u64_at(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
        bytes[offset + 4],
        bytes[offset + 5],
        bytes[offset + 6],
        bytes[offset + 7],
    ])
}

fn sign_extend_19(value: u32) -> i64 {
    (((value & 0x7ffff) << 13) as i32 >> 13) as i64
}

/// Bounded software model of the exact instruction subset emitted by the
/// mixed-control-flow fixture. Executes no host machine code.
fn run_model(bytes: &[u8], code_size: usize, mut sp: u64) -> Machine {
    let mut x = [0u64; 32];
    let mut z = false;
    let mut stack: BTreeMap<u64, u64> = BTreeMap::new();
    let mut pc = 0usize;
    let mut steps = 0usize;
    while pc < code_size {
        steps += 1;
        assert!(steps < 256, "bounded model exceeded its step limit");
        let word = word_at(bytes, pc);
        if word == stp_gpr_pre_word(Gpr::FP, Gpr::LR, Gpr::SP, -16).unwrap() {
            sp -= 16;
            stack.insert(sp, x[29]);
            stack.insert(sp + 8, x[30]);
            pc += 4;
        } else if word == mov_reg_word(DataSize::X, Gpr::FP, Gpr::SP) {
            x[29] = sp;
            pc += 4;
        } else if word
            == add_sub_imm_word(DataSize::X, AddOp::Sub, Gpr::SP, Gpr::SP, 16, 0).unwrap()
        {
            sp -= 16;
            pc += 4;
        } else if word
            == add_sub_imm_word(DataSize::X, AddOp::Add, Gpr::SP, Gpr::SP, 16, 0).unwrap()
        {
            sp += 16;
            pc += 4;
        } else if word == mov_reg_word(DataSize::X, Gpr::SP, Gpr::FP) {
            sp = x[29];
            pc += 4;
        } else if word == ldp_gpr_post_word(Gpr::FP, Gpr::LR, Gpr::SP, 16).unwrap() {
            x[29] = *stack.get(&sp).unwrap_or(&0);
            x[30] = *stack.get(&(sp + 8)).unwrap_or(&0);
            sp += 16;
            pc += 4;
        } else if word & 0xff00_0000 == 0x5800_0000 {
            let imm19 = sign_extend_19(word >> 5);
            let target = (pc as i64 + imm19 * 4) as usize;
            x[(word & 0x1f) as usize] = u64_at(bytes, target);
            pc += 4;
        } else if word == add_sub_imm_word(DataSize::X, AddOp::Sub, Gpr::X0, Gpr::X0, 1, 0).unwrap()
        {
            x[0] = x[0].wrapping_sub(1);
            pc += 4;
        } else if word == compare_imm_word(DataSize::X, AddOp::Sub, Gpr::X0, 0, 0).unwrap() {
            z = x[0] == 0;
            pc += 4;
        } else if word == ret_word(Gpr::LR) {
            break;
        } else if word == NOP {
            pc += 4;
        } else if word & 0xff00_0000 == 0x5400_0000 {
            let cond = word & 0xf;
            let imm19 = sign_extend_19(word >> 5);
            // Only B.NE appears in this block.
            assert_eq!(cond, 1, "unexpected conditional code {cond}");
            if !z {
                pc = (pc as i64 + imm19 * 4) as usize;
            } else {
                pc += 4;
            }
        } else {
            panic!("unexpected instruction word {word:#010x}");
        }
    }
    Machine { x, sp, z, steps }
}

#[test]
fn linked_block_bounded_model_equivalence() {
    let layout = FrameLayout::new(FrameKind::NonLeaf, &[], &[], 0, 8).unwrap();
    let mut builder = BlockBuilder::new(layout);
    builder.emit_prologue().unwrap();
    let site0 = SiteId(0);
    builder.begin_site(site0).unwrap();
    builder.load_gpr_literal(site0, Gpr::X0, 3).unwrap();
    builder.end_site(site0).unwrap();
    let lloop = builder.new_label().unwrap();
    builder.bind(lloop).unwrap();
    {
        let enc = builder.encoder_mut();
        enc.emit_instruction_word(
            add_sub_imm_word(DataSize::X, AddOp::Sub, Gpr::X0, Gpr::X0, 1, 0).unwrap(),
        );
        enc.emit_instruction_word(
            compare_imm_word(DataSize::X, AddOp::Sub, Gpr::X0, 0, 0).unwrap(),
        );
    }
    let site1 = SiteId(1);
    builder.begin_site(site1).unwrap();
    builder.cond_branch(site1, Condition::Ne, lloop).unwrap();
    builder.end_site(site1).unwrap();
    builder.emit_epilogue().unwrap();
    builder.emit_return();
    builder.set_resume_offset(site0, 100);
    builder.set_resume_offset(site1, 104);
    let block = builder.finish().unwrap();

    let machine = run_model(block.bytes(), block.code_size, 0x1000);
    // 3 - 1 - 1 - 1 == 0; the frame is balanced and fp/lr are restored.
    assert_eq!(machine.x[0], 0);
    assert!(machine.z);
    assert_eq!(machine.sp, 0x1000);
    assert_eq!(machine.x[29], 0);
    assert_eq!(machine.x[30], 0);
    assert!(machine.steps > 10);
}
