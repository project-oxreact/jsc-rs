// SPDX-License-Identifier: BSD-3-Clause
// Original Rust test suite (see LICENSE).

//! Tests for checked stack maps, PC origin maps and resume edges in
//! `jsc_rs::baseline::aarch64::metadata`.

use jsc_rs::baseline::aarch64::Gpr;
use jsc_rs::baseline::aarch64::double::Fpr;
use jsc_rs::baseline::aarch64::frame::{FrameKind, FrameLayout};
use jsc_rs::baseline::aarch64::integer::{SiteId, SiteRecord};
use jsc_rs::baseline::aarch64::metadata::{
    BlockMetadata, MetadataError, PcOrigin, PcOriginMap, ResumeEdge, ResumeEdgeTable,
    StackMapEntry, StackMapTable,
};
use std::collections::BTreeMap;

fn layout(spill: u32) -> FrameLayout {
    FrameLayout::new(FrameKind::NonLeaf, &[], &[], 0, spill).unwrap()
}

fn site(id: u32, start: usize, end: usize) -> SiteRecord {
    SiteRecord {
        site: SiteId(id),
        byte_start: start,
        byte_end: end,
        words: ((end - start) / 4) as u32,
    }
}

#[test]
fn metadata_stack_maps_validate() {
    let layout = layout(16);
    let entry = StackMapEntry::new(0, &[Gpr::X0, Gpr::X1], &[Fpr::D0], &[0, 8], &layout).unwrap();
    assert_eq!(entry.byte_offset, 0);

    assert_eq!(
        StackMapEntry::new(0, &[Gpr::SP], &[], &[], &layout),
        Err(MetadataError::InvalidRegister(Gpr::SP))
    );
    assert_eq!(
        StackMapEntry::new(0, &[Gpr::ZR], &[], &[], &layout),
        Err(MetadataError::InvalidRegister(Gpr::ZR))
    );
    assert_eq!(
        StackMapEntry::new(0, &[Gpr::X0, Gpr::X0], &[], &[], &layout),
        Err(MetadataError::DuplicateRegister(Gpr::X0))
    );
    assert_eq!(
        StackMapEntry::new(0, &[], &[Fpr::D0, Fpr::D0], &[], &layout),
        Err(MetadataError::DuplicateFpr(Fpr::D0))
    );
    assert_eq!(
        StackMapEntry::new(0, &[], &[], &[16], &layout),
        Err(MetadataError::SpillSlotOutOfFrame(16))
    );
    assert_eq!(
        StackMapEntry::new(0, &[], &[], &[4], &layout),
        Err(MetadataError::MisalignedSpillSlot(4))
    );
    assert_eq!(
        StackMapEntry::new(0, &[], &[], &[0, 0], &layout),
        Err(MetadataError::DuplicateSpillSlot(0))
    );
    assert_eq!(
        StackMapEntry::new(2, &[], &[], &[], &layout),
        Err(MetadataError::MisalignedOffset(2))
    );

    let table = StackMapTable::new(vec![entry.clone()], 8).unwrap();
    assert_eq!(table.at(0), Some(&entry));
    assert_eq!(table.at(4), None);

    let second = StackMapEntry::new(4, &[Gpr::X2], &[], &[], &layout).unwrap();
    assert_eq!(
        StackMapTable::new(vec![second.clone(), entry.clone()], 8),
        Err(MetadataError::UnsortedOffsets)
    );
    assert_eq!(
        StackMapTable::new(vec![entry.clone(), entry.clone()], 8),
        Err(MetadataError::DuplicateOffset(0))
    );
    assert_eq!(
        StackMapTable::new(vec![entry.clone()], 0),
        Err(MetadataError::OffsetOutOfRange(0))
    );
    assert_eq!(
        StackMapTable::new(vec![entry], 6),
        Err(MetadataError::CodeSizeMisaligned(6))
    );
}

#[test]
fn metadata_origins_from_sites() {
    let sites = [site(1, 0, 4), site(2, 4, 8)];
    let resumes = BTreeMap::from([(1u32, 10usize), (2u32, 20usize)]);
    let map = PcOriginMap::from_sites(&sites, &resumes).unwrap();
    assert_eq!(map.code_size, 8);
    assert_eq!(map.entries.len(), 2);
    assert_eq!(map.entries[0].site, SiteId(1));
    assert_eq!(map.entries[0].bytecode_offset, 10);
    assert_eq!(map.site_at(0), Some(SiteId(1)));
    assert_eq!(map.site_at(6), Some(SiteId(2)));
    assert!(map.contains_site(SiteId(2)));

    let missing = BTreeMap::from([(1u32, 10usize)]);
    assert_eq!(
        PcOriginMap::from_sites(&sites, &missing),
        Err(MetadataError::UnknownSite(SiteId(2)))
    );

    let duplicate = vec![
        PcOrigin {
            byte_offset: 0,
            site: SiteId(1),
            bytecode_offset: 0,
        },
        PcOrigin {
            byte_offset: 4,
            site: SiteId(1),
            bytecode_offset: 4,
        },
    ];
    assert_eq!(
        PcOriginMap::new(duplicate, 8),
        Err(MetadataError::DuplicateSite(SiteId(1)))
    );
}

#[test]
fn metadata_resume_edges_validate() {
    let edges = vec![
        ResumeEdge {
            site: SiteId(1),
            bytecode_offset: 10,
            byte_offset: 0,
        },
        ResumeEdge {
            site: SiteId(2),
            bytecode_offset: 20,
            byte_offset: 4,
        },
    ];
    let table = ResumeEdgeTable::new(edges.clone(), 8).unwrap();
    assert_eq!(table.edges.len(), 2);

    let mut duplicate = edges.clone();
    duplicate[1].site = SiteId(1);
    assert_eq!(
        ResumeEdgeTable::new(duplicate, 8),
        Err(MetadataError::DuplicateSite(SiteId(1)))
    );

    let mut out_of_range = edges.clone();
    out_of_range[1].byte_offset = 8;
    assert_eq!(
        ResumeEdgeTable::new(out_of_range, 8),
        Err(MetadataError::OffsetOutOfRange(8))
    );

    let mut misaligned = edges;
    misaligned[1].byte_offset = 6;
    assert_eq!(
        ResumeEdgeTable::new(misaligned, 8),
        Err(MetadataError::MisalignedOffset(6))
    );
}

#[test]
fn metadata_block_cross_validation() {
    let sites = [site(1, 0, 4), site(2, 4, 8)];
    let resumes = BTreeMap::from([(1u32, 10usize), (2u32, 20usize)]);
    let origins = PcOriginMap::from_sites(&sites, &resumes).unwrap();

    let edges = vec![
        ResumeEdge {
            site: SiteId(1),
            bytecode_offset: 10,
            byte_offset: 0,
        },
        ResumeEdge {
            site: SiteId(2),
            bytecode_offset: 20,
            byte_offset: 4,
        },
    ];
    let resume_table = ResumeEdgeTable::new(edges, 8).unwrap();

    let layout = layout(8);
    let stack_maps = StackMapTable::new(
        vec![
            StackMapEntry::new(0, &[Gpr::X0], &[], &[0], &layout).unwrap(),
            StackMapEntry::new(4, &[Gpr::X1], &[], &[], &layout).unwrap(),
        ],
        8,
    )
    .unwrap();

    let block = BlockMetadata::new(origins, resume_table, stack_maps).unwrap();
    assert_eq!(block.code_size(), 8);

    // Mismatched code sizes.
    let origins = PcOriginMap::from_sites(&sites, &resumes).unwrap();
    let resumes_bad = ResumeEdgeTable::new(vec![], 4).unwrap();
    let maps_bad = StackMapTable::new(vec![], 8).unwrap();
    assert!(matches!(
        BlockMetadata::new(origins, resumes_bad, maps_bad),
        Err(MetadataError::CodeSizeMismatch { .. })
    ));

    // Resume site absent from origins.
    let origins = PcOriginMap::from_sites(&sites, &resumes).unwrap();
    let resumes_unknown = ResumeEdgeTable::new(
        vec![ResumeEdge {
            site: SiteId(9),
            bytecode_offset: 0,
            byte_offset: 0,
        }],
        8,
    )
    .unwrap();
    let maps = StackMapTable::new(vec![], 8).unwrap();
    assert_eq!(
        BlockMetadata::new(origins, resumes_unknown, maps),
        Err(MetadataError::UnknownSite(SiteId(9)))
    );

    // Stack map before the first origin is uncovered.
    let origins = PcOriginMap::new(
        vec![PcOrigin {
            byte_offset: 4,
            site: SiteId(1),
            bytecode_offset: 0,
        }],
        8,
    )
    .unwrap();
    let resumes = ResumeEdgeTable::new(vec![], 8).unwrap();
    let maps = StackMapTable::new(
        vec![StackMapEntry::new(0, &[], &[], &[], &layout).unwrap()],
        8,
    )
    .unwrap();
    assert_eq!(
        BlockMetadata::new(origins, resumes, maps),
        Err(MetadataError::UncoveredStackMap(0))
    );
}

#[test]
fn metadata_covers_existing_integer_and_double_lowering() {
    use jsc_rs::baseline::aarch64::double::{
        DoubleInstr, DoubleOp, DoubleOperand, Fpr, lower_double_ops,
    };
    use jsc_rs::baseline::aarch64::integer::{BinOp, Instr, Operand, lower_integer_ops};

    // Integer lowering: every emitted word belongs to a recorded site.
    let int_instrs = [
        Instr::Move {
            site: SiteId(0),
            dst: Gpr::X0,
            src: Operand::imm(1),
        },
        Instr::Binary {
            site: SiteId(1),
            op: BinOp::Add,
            dst: Gpr::X0,
            lhs: Operand::reg(Gpr::X0),
            rhs: Operand::imm(2),
            checked: false,
        },
    ];
    let int_block = lower_integer_ops(
        &int_instrs,
        jsc_rs::baseline::aarch64::integer::BudgetLimit::per_words(16),
    )
    .unwrap();
    let int_resumes = BTreeMap::from([(0u32, 0usize), (1u32, 4usize)]);
    let int_origins = PcOriginMap::from_sites(int_block.sites(), &int_resumes).unwrap();
    assert_eq!(int_origins.code_size, int_block.bytes().len());
    let int_meta = BlockMetadata::new(
        int_origins,
        ResumeEdgeTable::new(vec![], int_block.bytes().len()).unwrap(),
        StackMapTable::new(vec![], int_block.bytes().len()).unwrap(),
    )
    .unwrap();
    assert_eq!(int_meta.code_size(), int_block.bytes().len());

    // Double lowering: same site records and origin construction.
    let dbl_instrs = [
        DoubleInstr::Move {
            site: SiteId(0),
            dst: Fpr::D0,
            src: DoubleOperand::constant(1.0),
        },
        DoubleInstr::Binary {
            site: SiteId(1),
            op: DoubleOp::Add,
            dst: Fpr::D0,
            lhs: DoubleOperand::reg(Fpr::D0),
            rhs: DoubleOperand::reg(Fpr::D0),
        },
    ];
    let dbl_block = lower_double_ops(
        &dbl_instrs,
        jsc_rs::baseline::aarch64::integer::BudgetLimit::per_words(16),
    )
    .unwrap();
    let dbl_resumes = BTreeMap::from([(0u32, 0usize), (1u32, 8usize)]);
    let dbl_origins = PcOriginMap::from_sites(dbl_block.sites(), &dbl_resumes).unwrap();
    assert_eq!(dbl_origins.code_size, dbl_block.bytes().len());
    assert!(dbl_origins.contains_site(SiteId(1)));
}
