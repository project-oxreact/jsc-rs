// SPDX-License-Identifier: BSD-3-Clause

use super::liveness::{DENSE_MATRIX_BIT_BUDGET, prefers_sparse};
use super::*;
use std::collections::{BTreeMap, BTreeSet};

fn gp(index: u32) -> Tmp {
    Tmp::gp(index)
}

fn fp(index: u32) -> Tmp {
    Tmp::fp(index)
}

fn op(tmp: Tmp, role: Role) -> Inst {
    Inst::mentions([Mention::new(tmp, role)])
}

fn block(
    insts: impl IntoIterator<Item = Inst>,
    successors: impl IntoIterator<Item = u32>,
) -> Block {
    Block::new(insts, successors)
}

fn code(blocks: impl IntoIterator<Item = Block>) -> Code {
    Code::new(blocks)
}

fn set(tmps: &[Tmp]) -> BTreeSet<Tmp> {
    tmps.iter().copied().collect()
}

fn solve(procedure: &Code, mut options: Options, storage: Storage) -> Vec<BlockLiveness> {
    options.storage = storage;
    let live = analyze(procedure, options).unwrap();
    assert_eq!(live.storage, storage);
    for (block, facts) in procedure.blocks.iter().zip(&live.blocks) {
        assert_boundary_steps(facts, block.insts.len());
    }
    live.blocks
}

fn assert_boundary_steps(facts: &BlockLiveness, insts: usize) {
    assert_eq!(facts.boundaries.len(), insts + 1);
    let last = facts.boundaries.len() - 1;
    assert_eq!(facts.boundaries[last].live, facts.live_out);
    for index in 0..last {
        let mut expect = facts.boundaries[index + 1].live.clone();
        for def in &facts.boundaries[index + 1].defs {
            expect.remove(def);
        }
        expect.extend(&facts.boundaries[index].uses);
        assert_eq!(facts.boundaries[index].live, expect);
    }
    let mut head = facts.boundaries[0].live.clone();
    for def in &facts.boundaries[0].defs {
        head.remove(def);
    }
    assert_eq!(head, facts.live_in);
}

/// Chaotic iteration in temporary space. It does not share the bit matrix,
/// postorder worklist or gen/kill summary with the solver under test.
fn reference(procedure: &Code, options: Options) -> Vec<(BTreeSet<Tmp>, BTreeSet<Tmp>)> {
    let bounds: Vec<Vec<(BTreeSet<Tmp>, BTreeSet<Tmp>)>> = procedure
        .blocks
        .iter()
        .map(|block| reference_bounds(block, options))
        .collect();
    let mut live_in = vec![BTreeSet::new(); procedure.blocks.len()];
    let mut live_out = vec![BTreeSet::new(); procedure.blocks.len()];
    for _ in 0..10_000 {
        let mut changed = false;
        for index in (0..procedure.blocks.len()).rev() {
            let mut out = bounds[index]
                .last()
                .map(|(uses, _)| uses.clone())
                .unwrap_or_default();
            for &successor in &procedure.blocks[index].successors {
                out.extend(&live_in[successor as usize]);
            }
            let incoming = reference_transfer(&bounds[index], &out);
            if out != live_out[index] {
                live_out[index] = out;
                changed = true;
            }
            if incoming != live_in[index] {
                live_in[index] = incoming;
                changed = true;
            }
        }
        if !changed {
            return live_in.into_iter().zip(live_out).collect();
        }
    }
    panic!("reference liveness did not converge");
}

fn reference_bounds(block: &Block, options: Options) -> Vec<(BTreeSet<Tmp>, BTreeSet<Tmp>)> {
    let mut uses = vec![BTreeSet::new(); block.insts.len() + 1];
    let mut defs = vec![BTreeSet::new(); block.insts.len() + 1];
    for (index, inst) in block.insts.iter().enumerate() {
        for mention in &inst.mentions {
            if !accepted(mention.tmp, options) || !mention.role.accepts(options.minimum_temperature)
            {
                continue;
            }
            if mention.role.is_early_use() {
                uses[index].insert(mention.tmp);
            }
            if mention.role.is_early_def() {
                defs[index].insert(mention.tmp);
            }
            if mention.role.is_late_use() {
                uses[index + 1].insert(mention.tmp);
            }
            if mention.role.is_late_def() {
                defs[index + 1].insert(mention.tmp);
            }
        }
        for &tmp in &inst.early_clobbers {
            if accepted(tmp, options) {
                defs[index].insert(tmp);
            }
        }
        for &tmp in &inst.late_clobbers {
            if accepted(tmp, options) {
                defs[index + 1].insert(tmp);
            }
        }
    }
    uses.into_iter().zip(defs).collect()
}

fn accepted(tmp: Tmp, options: Options) -> bool {
    options.bank.is_none_or(|bank| bank == tmp.bank)
}

fn reference_transfer(
    bounds: &[(BTreeSet<Tmp>, BTreeSet<Tmp>)],
    live_out: &BTreeSet<Tmp>,
) -> BTreeSet<Tmp> {
    let mut live = live_out.clone();
    for (uses, defs) in bounds.iter().rev() {
        live.extend(uses);
        for def in defs {
            live.remove(def);
        }
    }
    live
}

fn assert_reference(procedure: &Code, options: Options) {
    let dense = solve(procedure, options, Storage::Dense);
    let sparse = solve(procedure, options, Storage::Sparse);
    assert_eq!(dense, sparse);
    let expected = reference(procedure, options);
    assert_eq!(dense.len(), expected.len());
    for (facts, (live_in, live_out)) in dense.iter().zip(expected) {
        assert_eq!(facts.live_in, live_in);
        assert_eq!(facts.live_out, live_out);
    }
}

#[test]
fn role_timing_matches_air_arg() {
    use Role::*;
    let rows = [
        (Use, true, false, false, false, false, false),
        (ColdUse, true, false, false, false, true, false),
        (LateUse, false, true, false, false, false, false),
        (LateColdUse, false, true, false, false, true, false),
        (Def, false, false, false, true, false, false),
        (ZDef, false, false, false, true, false, true),
        (UseDef, true, false, false, true, false, false),
        (UseZDef, true, false, false, true, false, true),
        (EarlyDef, false, false, true, false, false, false),
        (EarlyZDef, false, false, true, false, false, true),
        (Scratch, false, true, true, false, false, false),
    ];
    for (role, early_use, late_use, early_def, late_def, cold, zdef) in rows {
        assert_eq!(role.is_early_use(), early_use);
        assert_eq!(role.is_late_use(), late_use);
        assert_eq!(role.is_early_def(), early_def);
        assert_eq!(role.is_late_def(), late_def);
        assert_eq!(role.is_cold_use(), cold);
        assert_eq!(role.is_zdef(), zdef);
        assert_eq!(role.is_any_use(), early_use || late_use);
        assert_eq!(role.is_any_def(), early_def || late_def);
        assert_eq!(role.is_warm_use(), role.is_any_use() && !cold);
        assert!(role.accepts(Temperature::Cold));
        assert_eq!(role.accepts(Temperature::Warm), !cold);
        assert_eq!(role.temperature() == Temperature::Cold, cold);
        let timing = match role {
            Use | ColdUse | EarlyDef | EarlyZDef => Timing::OnlyEarly,
            LateUse | LateColdUse | Def | ZDef => Timing::OnlyLate,
            UseDef | UseZDef | Scratch => Timing::EarlyAndLate,
        };
        assert_eq!(role.timing(), timing);
    }
}

#[test]
fn straight_line_kills_on_def_and_crosses_word_boundaries() {
    let low = gp(0);
    let mid = gp(63);
    let high = gp(64);
    let procedure = code([
        block(
            [op(low, Role::Def), op(mid, Role::Def), op(high, Role::Def)],
            [1],
        ),
        block([], [2]),
        block(
            [op(low, Role::Use), op(mid, Role::Use), op(high, Role::Use)],
            [],
        ),
    ]);
    assert_reference(&procedure, Options::default());
    let live = solve(&procedure, Options::default(), Storage::Dense);
    assert_eq!(live[0].live_in, set(&[]));
    assert_eq!(live[0].live_out, set(&[low, mid, high]));
    assert_eq!(live[1].live_in, set(&[low, mid, high]));
    assert_eq!(live[1].live_out, set(&[low, mid, high]));
    assert_eq!(live[2].live_in, set(&[low, mid, high]));
    assert_eq!(live[2].live_out, set(&[]));
    assert_eq!(
        analyze(&procedure, Options::default()).unwrap().storage,
        Storage::Dense
    );
}

#[test]
fn diamond_unions_both_arms() {
    let left = gp(0);
    let right = gp(1);
    let shared = gp(2);
    let procedure = code([
        block([op(shared, Role::Use)], [1, 2]),
        block([op(left, Role::Use)], [3]),
        block([op(right, Role::Use)], [3]),
        block([op(shared, Role::LateUse)], []),
    ]);
    assert_reference(&procedure, Options::default());
    let live = solve(&procedure, Options::default(), Storage::Dense);
    assert_eq!(live[3].live_in, set(&[shared]));
    assert_eq!(live[3].live_out, set(&[shared]));
    assert_eq!(live[1].live_in, set(&[left, shared]));
    assert_eq!(live[2].live_in, set(&[right, shared]));
    assert_eq!(live[0].live_out, set(&[left, right, shared]));
    assert_eq!(live[0].live_in, set(&[left, right, shared]));
}

#[test]
fn loop_carries_a_definition_to_the_header_use() {
    let carried = gp(0);
    let procedure = code([
        block([op(carried, Role::Use)], [1]),
        block([op(carried, Role::Def)], [0]),
    ]);
    assert_reference(&procedure, Options::default());
    let live = solve(&procedure, Options::default(), Storage::Sparse);
    assert_eq!(live[0].live_in, set(&[carried]));
    assert_eq!(live[0].live_out, set(&[]));
    assert_eq!(live[1].live_in, set(&[]));
    assert_eq!(live[1].live_out, set(&[carried]));
}

#[test]
fn read_modify_write_keeps_the_incoming_value() {
    let tmp = gp(0);
    let once = code([block([op(tmp, Role::UseDef)], [])]);
    assert_reference(&once, Options::default());
    let live = solve(&once, Options::default(), Storage::Dense);
    assert_eq!(live[0].live_in, set(&[tmp]));
    assert_eq!(live[0].live_out, set(&[]));
    assert_eq!(live[0].boundaries[0].uses, set(&[tmp]));
    assert_eq!(live[0].boundaries[1].defs, set(&[tmp]));

    let split = code([block(
        [Inst::mentions([
            Mention::new(tmp, Role::Use),
            Mention::new(tmp, Role::Def),
        ])],
        [],
    )]);
    assert_eq!(
        solve(&split, Options::default(), Storage::Dense)[0].live_in,
        live[0].live_in
    );
    assert_eq!(
        solve(
            &code([block([op(tmp, Role::UseZDef)], [])]),
            Options::default(),
            Storage::Dense
        )[0]
        .live_in,
        set(&[tmp])
    );

    let around = code([block([op(tmp, Role::UseDef)], [0])]);
    assert_reference(&around, Options::default());
    let looped = solve(&around, Options::default(), Storage::Dense);
    assert_eq!(looped[0].live_in, set(&[tmp]));
    assert_eq!(looped[0].live_out, set(&[tmp]));
}

#[test]
fn def_then_use_is_satisfied_inside_the_block() {
    let tmp = gp(0);
    let procedure = code([block([op(tmp, Role::Def), op(tmp, Role::Use)], [])]);
    assert_reference(&procedure, Options::default());
    let live = solve(&procedure, Options::default(), Storage::Dense);
    assert_eq!(live[0].live_in, set(&[]));
    assert_eq!(live[0].live_out, set(&[]));
    assert_eq!(live[0].boundaries[0].live, set(&[]));
    assert_eq!(live[0].boundaries[1].uses, set(&[tmp]));
    assert_eq!(live[0].boundaries[1].defs, set(&[tmp]));
    // The use is recorded before the def at this same boundary is removed.
    assert_eq!(live[0].boundaries[1].live, set(&[tmp]));
}

#[test]
fn non_ssa_redefinition_exposes_only_the_earlier_use() {
    let tmp = gp(0);
    let procedure = code([block(
        [op(tmp, Role::Use), op(tmp, Role::Def), op(tmp, Role::Use)],
        [],
    )]);
    assert_reference(&procedure, Options::default());
    let live = solve(&procedure, Options::default(), Storage::Dense);
    assert_eq!(live[0].live_in, set(&[tmp]));
    assert_eq!(live[0].live_out, set(&[]));
}

#[test]
fn early_and_late_roles_meet_at_boundaries() {
    let tmp = gp(0);
    let unpadded = code([block([op(tmp, Role::LateUse), op(tmp, Role::EarlyDef)], [])]);
    assert_reference(&unpadded, Options::default());
    let hidden = solve(&unpadded, Options::default(), Storage::Dense);
    assert_eq!(hidden[0].live_in, set(&[]));
    assert_eq!(hidden[0].boundaries[1].uses, set(&[tmp]));
    assert_eq!(hidden[0].boundaries[1].defs, set(&[tmp]));

    let padded = code([block(
        [op(tmp, Role::LateUse), Inst::pad(), op(tmp, Role::EarlyDef)],
        [],
    )]);
    assert_reference(&padded, Options::default());
    let split = solve(&padded, Options::default(), Storage::Dense);
    assert_eq!(split[0].live_in, set(&[tmp]));
    assert_eq!(split[0].boundaries[1].uses, set(&[tmp]));
    assert_eq!(split[0].boundaries[1].defs, set(&[]));
    assert_eq!(split[0].boundaries[2].defs, set(&[tmp]));

    let produced = code([
        block([op(tmp, Role::EarlyDef)], [1]),
        block([op(tmp, Role::Use)], []),
    ]);
    assert_reference(&produced, Options::default());
    let live = solve(&produced, Options::default(), Storage::Dense);
    assert_eq!(live[0].live_in, set(&[]));
    assert_eq!(live[0].live_out, set(&[tmp]));
    assert_eq!(live[0].boundaries[0].live, set(&[tmp]));
    assert_eq!(live[0].boundaries[0].defs, set(&[tmp]));

    let scratch = code([block([op(tmp, Role::Scratch)], [])]);
    assert_reference(&scratch, Options::default());
    let scratch_live = solve(&scratch, Options::default(), Storage::Dense);
    assert_eq!(scratch_live[0].live_in, set(&[]));
    assert_eq!(scratch_live[0].live_out, set(&[tmp]));
    assert_eq!(scratch_live[0].boundaries[0].defs, set(&[tmp]));
    assert_eq!(scratch_live[0].boundaries[1].uses, set(&[tmp]));
    let as_pair = code([block(
        [Inst::mentions([
            Mention::new(tmp, Role::EarlyDef),
            Mention::new(tmp, Role::LateUse),
        ])],
        [],
    )]);
    assert_eq!(
        solve(&as_pair, Options::default(), Storage::Dense)[0].live_out,
        scratch_live[0].live_out
    );
}

#[test]
fn clobbers_are_early_or_late_defs() {
    let tmp = gp(0);
    let late = code([
        block([], [1]),
        block([Inst::pad().with_late_clobbers([tmp])], [2]),
        block([op(tmp, Role::Use)], []),
    ]);
    assert_reference(&late, Options::default());
    let live = solve(&late, Options::default(), Storage::Dense);
    assert_eq!(live[0].live_in, set(&[]));
    assert_eq!(live[1].live_in, set(&[]));
    assert_eq!(live[1].live_out, set(&[tmp]));
    assert_eq!(live[1].boundaries[0].live, set(&[]));
    assert_eq!(live[1].boundaries[1].defs, set(&[tmp]));
    assert_eq!(live[2].live_in, set(&[tmp]));

    let early = code([
        block([], [1]),
        block([Inst::pad().with_early_clobbers([tmp])], [2]),
        block([op(tmp, Role::Use)], []),
    ]);
    assert_reference(&early, Options::default());
    let live = solve(&early, Options::default(), Storage::Dense);
    assert_eq!(live[1].live_in, set(&[]));
    assert_eq!(live[1].live_out, set(&[tmp]));
    assert_eq!(live[1].boundaries[0].live, set(&[tmp]));
    assert_eq!(live[1].boundaries[0].defs, set(&[tmp]));

    let read = code([block([op(tmp, Role::Use).with_late_clobbers([tmp])], [])]);
    assert_reference(&read, Options::default());
    let live = solve(&read, Options::default(), Storage::Dense);
    assert_eq!(live[0].live_in, set(&[tmp]));
    assert_eq!(live[0].live_out, set(&[]));
}

#[test]
fn banks_and_cold_uses_filter_independently() {
    let general = gp(0);
    let float = fp(1);
    let cold = gp(2);
    let procedure = code([block(
        [
            op(general, Role::Use),
            op(float, Role::Use),
            op(cold, Role::ColdUse),
            op(gp(3), Role::LateColdUse),
        ],
        [],
    )]);
    assert_reference(&procedure, Options::default());
    let unified = solve(&procedure, Options::default(), Storage::Dense);
    assert_eq!(unified[0].live_in, set(&[general, float, cold, gp(3)]));
    assert_eq!(unified[0].live_out, set(&[gp(3)]));

    let gp_only = Options {
        bank: Some(Bank::Gp),
        ..Options::default()
    };
    assert_reference(&procedure, gp_only);
    assert_eq!(
        solve(&procedure, gp_only, Storage::Dense)[0].live_in,
        set(&[general, cold, gp(3)])
    );
    let fp_only = Options {
        bank: Some(Bank::Fp),
        ..Options::default()
    };
    assert_reference(&procedure, fp_only);
    assert_eq!(
        solve(&procedure, fp_only, Storage::Sparse)[0].live_in,
        set(&[float])
    );

    let warm = Options {
        minimum_temperature: Temperature::Warm,
        ..Options::default()
    };
    assert_reference(&procedure, warm);
    let warm_live = solve(&procedure, warm, Storage::Dense);
    assert_eq!(warm_live[0].live_in, set(&[general, float]));
    assert!(warm_live[0].live_out.is_empty());
}

#[test]
fn disconnected_blocks_do_not_invent_edges() {
    let entry_tmp = gp(0);
    let other = gp(1);
    let separate = code([
        block([op(entry_tmp, Role::Use)], []),
        block([op(other, Role::Use)], []),
    ]);
    assert_reference(&separate, Options::default());
    let live = solve(&separate, Options::default(), Storage::Dense);
    assert_eq!(live[0].live_in, set(&[entry_tmp]));
    assert_eq!(live[0].live_out, set(&[]));
    assert_eq!(live[1].live_in, set(&[other]));
    assert_eq!(live[1].live_out, set(&[]));

    let side_entry = code([
        block([op(entry_tmp, Role::Use)], []),
        block([op(other, Role::Use)], [0]),
    ]);
    assert_reference(&side_entry, Options::default());
    let live = solve(&side_entry, Options::default(), Storage::Sparse);
    assert_eq!(live[0].live_in, set(&[entry_tmp]));
    assert_eq!(live[0].live_out, set(&[]));
    assert_eq!(live[1].live_in, set(&[other, entry_tmp]));
    assert_eq!(live[1].live_out, set(&[entry_tmp]));

    let unreachable_loop = code([block([], []), block([op(other, Role::UseDef)], [1])]);
    assert_reference(&unreachable_loop, Options::default());
    let live = solve(&unreachable_loop, Options::default(), Storage::Dense);
    assert!(live[0].live_in.is_empty());
    assert_eq!(live[1].live_in, set(&[other]));
    assert_eq!(live[1].live_out, set(&[other]));
}

#[test]
fn mixed_graph_matches_the_reference_in_both_matrices() {
    let procedure = code([
        block([op(gp(0), Role::Use), op(fp(0), Role::Scratch)], [1, 2]),
        block([op(gp(1), Role::UseDef)], [3]),
        block([op(gp(2), Role::Def), Inst::pad()], [3]),
        block(
            [
                op(gp(1), Role::LateUse),
                Inst::pad(),
                op(gp(0), Role::EarlyDef),
            ],
            [4],
        ),
        block([Inst::pad().with_late_clobbers([gp(3)])], [1]),
        block([op(fp(1), Role::ColdUse), op(gp(4), Role::Use)], []),
    ]);
    assert_reference(&procedure, Options::default());
    let warm = Options {
        bank: Some(Bank::Gp),
        minimum_temperature: Temperature::Warm,
        ..Options::default()
    };
    assert_reference(&procedure, warm);
}

#[test]
fn empty_procedure_and_identity_block() {
    let empty = code([]);
    assert_reference(&empty, Options::default());
    assert!(solve(&empty, Options::default(), Storage::Dense).is_empty());
    let identity = code([block([], [0])]);
    assert_reference(&identity, Options::default());
    let live = solve(&identity, Options::default(), Storage::Sparse);
    assert!(live[0].live_in.is_empty());
    assert_eq!(live[0].boundaries.len(), 1);
}

#[test]
fn matrix_budget_switches_to_sparse_storage() {
    assert!(!prefers_sparse(0, u64::MAX));
    assert!(!prefers_sparse(1, DENSE_MATRIX_BIT_BUDGET));
    assert!(prefers_sparse(1, DENSE_MATRIX_BIT_BUDGET + 1));
    assert!(!prefers_sparse(64, u64::from(MAX_TMP_INDEX) + 1));
    assert!(prefers_sparse(65, u64::from(MAX_TMP_INDEX) + 1));

    let mut blocks = vec![block([], []); 65];
    blocks[0] = block([op(gp(MAX_TMP_INDEX), Role::Use)], []);
    let procedure = code(blocks);
    let err = analyze(
        &procedure,
        Options {
            storage: Storage::Dense,
            ..Options::default()
        },
    )
    .unwrap_err();
    assert!(matches!(err, Error::DenseBudget { .. }));
    let live = analyze(&procedure, Options::default()).unwrap();
    assert_eq!(live.storage, Storage::Sparse);
    assert_eq!(live.blocks[0].live_in, set(&[gp(MAX_TMP_INDEX)]));
    let expected = reference(&procedure, Options::default());
    assert_eq!(live.blocks[0].live_in, expected[0].0);
    assert!(live.blocks[1].live_in.is_empty());
}

#[test]
fn malformed_inputs_are_rejected() {
    let missing = code([block([], [1])]);
    assert!(matches!(
        analyze(&missing, Options::default()),
        Err(Error::SuccessorOutOfRange {
            block: 0,
            successor: 1
        })
    ));
    let duplicate = code([block([], [0, 0])]);
    let err = analyze(&duplicate, Options::default()).unwrap_err();
    assert!(matches!(
        err,
        Error::DuplicateSuccessor {
            block: 0,
            successor: 0
        }
    ));
    assert!(err.to_string().contains("twice"));

    let conflict = code([block(
        [Inst::mentions([
            Mention::new(gp(0), Role::EarlyDef),
            Mention::new(gp(0), Role::Use),
        ])],
        [],
    )]);
    assert!(matches!(
        analyze(&conflict, Options::default()),
        Err(Error::ConflictingRole { tmp, .. }) if tmp == gp(0)
    ));
    let late = code([block(
        [Inst::mentions([
            Mention::new(fp(2), Role::Def),
            Mention::new(fp(2), Role::LateUse),
        ])],
        [],
    )]);
    assert!(matches!(
        analyze(&late, Options { bank: Some(Bank::Gp), ..Options::default() }),
        Err(Error::ConflictingRole { tmp, .. }) if tmp == fp(2)
    ));
    let scratch_use = code([block(
        [Inst::mentions([
            Mention::new(gp(1), Role::Scratch),
            Mention::new(gp(1), Role::Use),
        ])],
        [],
    )]);
    assert!(matches!(
        analyze(&scratch_use, Options::default()),
        Err(Error::ConflictingRole { .. })
    ));
    let clobber = code([block(
        [op(gp(0), Role::LateUse).with_late_clobbers([gp(0)])],
        [],
    )]);
    assert!(matches!(
        analyze(&clobber, Options::default()),
        Err(Error::ConflictingRole { .. })
    ));

    let huge = code([block([op(gp(MAX_TMP_INDEX + 1), Role::Use)], [])]);
    assert!(matches!(
        analyze(&huge, Options::default()),
        Err(Error::TmpIndexLimit { .. })
    ));
    let wide = code([block(
        [Inst::mentions(vec![
            Mention::new(gp(0), Role::Use);
            MAX_OPERANDS + 1
        ])],
        [],
    )]);
    assert!(matches!(
        analyze(&wide, Options::default()),
        Err(Error::OperandLimit { .. })
    ));
    let long = code([block(vec![Inst::pad(); MAX_INSTS + 1], [])]);
    assert!(matches!(
        analyze(&long, Options::default()),
        Err(Error::InstLimit { .. })
    ));
    let many = code(vec![block([], []); MAX_BLOCKS + 1]);
    assert!(matches!(
        analyze(&many, Options::default()),
        Err(Error::BlockLimit { .. })
    ));
}

/// Pair witness over the independent liveness reference. The production
/// graph walks each boundary's live set; this asks, for each pair, whether
/// any boundary forces an edge.
fn oracle_edges(procedure: &Code, bank: Bank, temperature: Temperature) -> BTreeSet<(Tmp, Tmp)> {
    let options = Options {
        bank: Some(bank),
        minimum_temperature: temperature,
        storage: Storage::Dense,
    };
    let bounds: Vec<Vec<(BTreeSet<Tmp>, BTreeSet<Tmp>)>> = procedure
        .blocks
        .iter()
        .map(|block| reference_bounds(block, options))
        .collect();
    let io = reference(procedure, options);
    let mut live_at = Vec::new();
    let mut defs_at = Vec::new();
    let mut spared = Vec::new();
    let mut vertices = BTreeSet::new();
    for (block_index, block) in procedure.blocks.iter().enumerate() {
        let block_bounds = &bounds[block_index];
        let mut live = io[block_index].1.clone();
        let mut recorded_live = Vec::with_capacity(block_bounds.len());
        let mut recorded_defs = Vec::with_capacity(block_bounds.len());
        for boundary in (0..block_bounds.len()).rev() {
            if boundary + 1 < block_bounds.len() {
                for def in &block_bounds[boundary + 1].1 {
                    live.remove(def);
                }
                live.extend(&block_bounds[boundary].0);
            }
            vertices.extend(&live);
            vertices.extend(&block_bounds[boundary].1);
            recorded_live.push(live.clone());
            recorded_defs.push(block_bounds[boundary].1.clone());
        }
        recorded_live.reverse();
        recorded_defs.reverse();
        let mut skip = vec![None; block_bounds.len()];
        for (inst_index, inst) in block.insts.iter().enumerate() {
            if let Some(pair) = oracle_move(inst, bank) {
                skip[inst_index + 1] = Some(pair);
            }
        }
        live_at.push(recorded_live);
        defs_at.push(recorded_defs);
        spared.push(skip);
    }
    let tmps: Vec<Tmp> = vertices.into_iter().collect();
    let mut edges = BTreeSet::new();
    for left_index in 0..tmps.len() {
        for right_index in (left_index + 1)..tmps.len() {
            let left = tmps[left_index];
            let right = tmps[right_index];
            if pair_interferes(left, right, &live_at, &defs_at, &spared) {
                edges.insert((left, right));
            }
        }
    }
    edges
}

fn oracle_move(inst: &Inst, bank: Bank) -> Option<(Tmp, Tmp)> {
    if !inst.coalescable_move
        || !inst.early_clobbers.is_empty()
        || !inst.late_clobbers.is_empty()
        || inst.mentions.len() != 2
    {
        return None;
    }
    let mut src = None;
    let mut dst = None;
    for mention in &inst.mentions {
        match mention.role {
            Role::Use if src.is_none() => src = Some(mention.tmp),
            Role::Def | Role::ZDef if dst.is_none() => dst = Some(mention.tmp),
            _ => return None,
        }
    }
    let (src, dst) = (src?, dst?);
    if src.bank != bank || dst.bank != bank {
        return None;
    }
    Some((src, dst))
}

fn pair_interferes(
    left: Tmp,
    right: Tmp,
    live_at: &[Vec<BTreeSet<Tmp>>],
    defs_at: &[Vec<BTreeSet<Tmp>>],
    spared: &[Vec<Option<(Tmp, Tmp)>>],
) -> bool {
    for (block_live, (block_defs, block_spared)) in
        live_at.iter().zip(defs_at.iter().zip(spared.iter()))
    {
        for ((live, defs), skip) in block_live.iter().zip(block_defs).zip(block_spared) {
            let left_live = live.contains(&left);
            let right_live = live.contains(&right);
            let left_def = defs.contains(&left);
            let right_def = defs.contains(&right);
            if left_live && right_live && !left_def && !right_def {
                return true;
            }
            if left_def && right_live && !move_spares(skip, left, right) {
                return true;
            }
            if right_def && left_live && !move_spares(skip, right, left) {
                return true;
            }
        }
    }
    false
}

fn move_spares(skip: &Option<(Tmp, Tmp)>, def: Tmp, other: Tmp) -> bool {
    skip.is_some_and(|(src, dst)| dst == def && src == other)
}

fn assert_oracle(procedure: &Code, temperature: Temperature) {
    let options = Options {
        bank: None,
        minimum_temperature: temperature,
        storage: Storage::Dense,
    };
    let dense = build_interference(procedure, options).unwrap();
    let sparse = build_interference(
        procedure,
        Options {
            storage: Storage::Sparse,
            ..options
        },
    )
    .unwrap();
    assert_eq!(dense, sparse);
    for bank in [Bank::Gp, Bank::Fp] {
        let graph = match bank {
            Bank::Gp => &dense.gp,
            Bank::Fp => &dense.fp,
        };
        let expected = oracle_edges(procedure, bank, temperature);
        let actual: BTreeSet<_> = graph.edges().collect();
        assert_eq!(actual, expected);
        assert_eq!(graph.edge_count(), expected.len());
        for &(left, right) in &expected {
            assert!(graph.contains(left, right));
            assert!(graph.contains(right, left));
            assert!(graph.neighbors(left).any(|tmp| tmp == right));
        }
        for tmp in graph.vertices() {
            assert!(!graph.contains(*tmp, *tmp));
        }
    }
}

#[test]
fn diamond_interference_matches_oracle() {
    let left = gp(0);
    let right = gp(1);
    let procedure = code([
        block([op(left, Role::Def), op(right, Role::Def)], [1, 2]),
        block([op(left, Role::Use)], [3]),
        block([op(right, Role::Use)], [3]),
        block([], []),
    ]);
    assert_oracle(&procedure, Temperature::Cold);
    let graph = build_interference(&procedure, Options::default()).unwrap();
    assert!(graph.gp.contains(left, right));
    assert!(graph.fp.vertices().is_empty());
    assert_eq!(graph.fp.edge_count(), 0);
    assert_eq!(graph.gp.bank(), Bank::Gp);
}

#[test]
fn loop_carried_values_interfere() {
    let carried = gp(0);
    let other = gp(1);
    let procedure = code([
        block([op(carried, Role::Use), op(other, Role::Use)], [1]),
        block([op(carried, Role::Def), op(other, Role::Def)], [0]),
    ]);
    assert_oracle(&procedure, Temperature::Cold);
    let graph = build_interference(&procedure, Options::default()).unwrap();
    assert!(graph.gp.contains(carried, other));
}

#[test]
fn live_ins_interfere_without_a_local_def() {
    let first = gp(3);
    let second = gp(4);
    let procedure = code([block([op(first, Role::Use), op(second, Role::Use)], [])]);
    assert_oracle(&procedure, Temperature::Cold);
    let graph = build_interference(&procedure, Options::default()).unwrap();
    assert!(graph.gp.contains(first, second));
    assert_eq!(graph.gp.edge_count(), 1);
    assert_eq!(graph.gp.vertices(), &set(&[first, second]));
}

#[test]
fn coalescable_move_spares_its_source() {
    let src = gp(1);
    let dst = gp(2);
    let copied = code([block(
        [
            Inst::coalescable_move(src, dst),
            op(src, Role::Use),
            op(dst, Role::Use),
        ],
        [],
    )]);
    assert_oracle(&copied, Temperature::Cold);
    assert!(
        !build_interference(&copied, Options::default())
            .unwrap()
            .gp
            .contains(src, dst)
    );

    let ordinary = code([block(
        [
            Inst::mentions([Mention::new(src, Role::Use), Mention::new(dst, Role::Def)]),
            op(src, Role::Use),
            op(dst, Role::Use),
        ],
        [],
    )]);
    assert_oracle(&ordinary, Temperature::Cold);
    assert!(
        build_interference(&ordinary, Options::default())
            .unwrap()
            .gp
            .contains(src, dst)
    );

    let zero_extending = code([block(
        [
            Inst::coalescable_zmove(src, dst),
            op(src, Role::Use),
            op(dst, Role::Use),
        ],
        [],
    )]);
    assert_oracle(&zero_extending, Temperature::Cold);
    assert!(
        !build_interference(&zero_extending, Options::default())
            .unwrap()
            .gp
            .contains(src, dst)
    );

    let redefined = code([block(
        [
            Inst::coalescable_move(src, dst),
            op(src, Role::Def),
            op(dst, Role::Use),
        ],
        [],
    )]);
    assert_oracle(&redefined, Temperature::Cold);
    assert!(
        build_interference(&redefined, Options::default())
            .unwrap()
            .gp
            .contains(src, dst)
    );

    let useless = gp(7);
    let same = code([block(
        [
            Inst::coalescable_move(useless, useless),
            op(useless, Role::Use),
        ],
        [],
    )]);
    assert_oracle(&same, Temperature::Cold);
    assert!(
        !build_interference(&same, Options::default())
            .unwrap()
            .gp
            .contains(useless, useless)
    );
}

#[test]
fn clobbers_and_scratch_interfere_with_live_values() {
    let value = gp(0);
    let reg = gp(1);
    let late = code([block(
        [
            op(value, Role::Use),
            Inst::pad().with_late_clobbers([reg]),
            op(value, Role::Use),
        ],
        [],
    )]);
    assert_oracle(&late, Temperature::Cold);
    assert!(
        build_interference(&late, Options::default())
            .unwrap()
            .gp
            .contains(value, reg)
    );

    let early = code([block(
        [Inst::pad().with_early_clobbers([reg]), op(value, Role::Use)],
        [],
    )]);
    assert_oracle(&early, Temperature::Cold);
    assert!(
        build_interference(&early, Options::default())
            .unwrap()
            .gp
            .contains(value, reg)
    );

    let scratch = gp(2);
    let scratched = code([block(
        [
            op(value, Role::Use),
            op(scratch, Role::Scratch),
            op(value, Role::Use),
        ],
        [],
    )]);
    assert_oracle(&scratched, Temperature::Cold);
    assert!(
        build_interference(&scratched, Options::default())
            .unwrap()
            .gp
            .contains(value, scratch)
    );

    let other_bank = code([block(
        [
            op(value, Role::Use),
            Inst::pad().with_late_clobbers([fp(0)]),
            op(value, Role::Use),
        ],
        [],
    )]);
    assert_oracle(&other_bank, Temperature::Cold);
    let split = build_interference(&other_bank, Options::default()).unwrap();
    assert!(!split.gp.vertices().contains(&fp(0)));
    assert!(split.fp.vertices().contains(&fp(0)));
    assert_eq!(split.gp.edge_count(), 0);
    assert_eq!(split.fp.edge_count(), 0);
}

#[test]
fn late_use_and_early_def_share_a_boundary_until_padded() {
    let used = gp(5);
    let defined = gp(6);
    let collapsed = code([block(
        [op(used, Role::LateUse), op(defined, Role::EarlyDef)],
        [],
    )]);
    assert_oracle(&collapsed, Temperature::Cold);
    assert!(
        build_interference(&collapsed, Options::default())
            .unwrap()
            .gp
            .contains(used, defined)
    );

    let padded = code([block(
        [
            op(used, Role::LateUse),
            Inst::pad(),
            op(defined, Role::EarlyDef),
        ],
        [],
    )]);
    assert_oracle(&padded, Temperature::Cold);
    assert!(
        !build_interference(&padded, Options::default())
            .unwrap()
            .gp
            .contains(used, defined)
    );
}

#[test]
fn banks_and_cold_uses_do_not_share_edges() {
    let general = gp(0);
    let float = fp(1);
    let cold = gp(2);
    let procedure = code([block(
        [
            op(general, Role::Use),
            op(float, Role::Use),
            op(cold, Role::ColdUse),
        ],
        [],
    )]);
    assert_oracle(&procedure, Temperature::Cold);
    assert_oracle(&procedure, Temperature::Warm);
    let cold_graph = build_interference(&procedure, Options::default()).unwrap();
    assert!(cold_graph.gp.contains(general, cold));
    assert!(!cold_graph.gp.contains(general, float));
    assert!(!cold_graph.fp.contains(float, general));
    assert_eq!(cold_graph.fp.edge_count(), 0);
    let warm = build_interference(
        &procedure,
        Options {
            minimum_temperature: Temperature::Warm,
            ..Options::default()
        },
    )
    .unwrap();
    assert!(!warm.gp.contains(general, cold));
    assert!(!warm.gp.vertices().contains(&cold));
    let gp_only = build_interference(
        &procedure,
        Options {
            bank: Some(Bank::Gp),
            ..Options::default()
        },
    )
    .unwrap();
    assert!(gp_only.fp.vertices().is_empty());
    assert!(gp_only.gp.contains(general, cold));
}

#[test]
fn disconnected_blocks_keep_independent_edges() {
    let left = gp(0);
    let right = gp(1);
    let alone = gp(2);
    let procedure = code([
        block([op(left, Role::Use), op(right, Role::Use)], []),
        block([op(alone, Role::Def), op(alone, Role::Use)], []),
    ]);
    assert_oracle(&procedure, Temperature::Cold);
    let graph = build_interference(&procedure, Options::default()).unwrap();
    assert!(graph.gp.contains(left, right));
    assert!(!graph.gp.contains(left, alone));
    assert!(!graph.gp.contains(right, alone));
}

#[test]
fn read_modify_write_interferes_with_a_neighbor() {
    let acc = gp(0);
    let other = gp(1);
    let procedure = code([block(
        [
            op(other, Role::Use),
            op(acc, Role::UseDef),
            op(other, Role::Use),
        ],
        [],
    )]);
    assert_oracle(&procedure, Temperature::Cold);
    assert!(
        build_interference(&procedure, Options::default())
            .unwrap()
            .gp
            .contains(acc, other)
    );
}

#[test]
fn sequential_ranges_do_not_interfere() {
    let first = gp(0);
    let second = gp(1);
    let procedure = code([block(
        [
            op(first, Role::Def),
            op(first, Role::Use),
            op(second, Role::Def),
            op(second, Role::Use),
        ],
        [],
    )]);
    assert_oracle(&procedure, Temperature::Cold);
    let graph = build_interference(&procedure, Options::default()).unwrap();
    assert!(!graph.gp.contains(first, second));
    assert!(graph.gp.vertices().contains(&first));
    assert!(graph.gp.vertices().contains(&second));
    assert_eq!(graph.gp.edge_count(), 0);
}

#[test]
fn vertex_and_edge_caps_are_enforced() {
    let wide: Vec<Inst> = (0..=MAX_GRAPH_VERTICES as u32)
        .map(|index| op(gp(index), Role::Def))
        .collect();
    let over = code([block(wide, [])]);
    let err = build_interference(&over, Options::default()).unwrap_err();
    assert!(matches!(
        err,
        InterferenceError::VertexLimit {
            bank: Bank::Gp,
            vertices
        } if vertices == MAX_GRAPH_VERTICES + 1
    ));
    assert!(err.to_string().contains("400"));

    // n(n-1)/2 first exceeds MAX_GRAPH_EDGES at n = 363.
    let crowded: Vec<Inst> = (0..363).map(|index| op(gp(index), Role::Use)).collect();
    let complete = code([block(crowded, [])]);
    let err = build_interference(&complete, Options::default()).unwrap_err();
    assert!(matches!(
        err,
        InterferenceError::EdgeLimit {
            bank: Bank::Gp,
            edges
        } if edges == MAX_GRAPH_EDGES + 1
    ));
    assert!(err.to_string().contains("65536"));
}

#[test]
fn malformed_moves_and_liveness_errors_surface() {
    let bad_shape = Inst {
        mentions: vec![
            Mention::new(gp(0), Role::Use),
            Mention::new(gp(1), Role::Use),
        ],
        early_clobbers: Vec::new(),
        late_clobbers: Vec::new(),
        coalescable_move: true,
    };
    let err = build_interference(&code([block([bad_shape], [])]), Options::default()).unwrap_err();
    assert!(matches!(
        err,
        InterferenceError::CoalescableMove { block: 0, inst: 0 }
    ));
    assert!(err.to_string().contains("coalescable"));

    let cross = code([block([Inst::coalescable_move(gp(0), fp(0))], [])]);
    assert!(matches!(
        build_interference(
            &cross,
            Options {
                bank: Some(Bank::Gp),
                ..Options::default()
            }
        ),
        Err(InterferenceError::CoalescableMove { .. })
    ));

    let clobber = code([block(
        [Inst::coalescable_move(gp(0), gp(1)).with_late_clobbers([gp(2)])],
        [],
    )]);
    assert!(matches!(
        build_interference(&clobber, Options::default()),
        Err(InterferenceError::CoalescableMove { .. })
    ));

    let missing = code([block([], [1])]);
    assert!(matches!(
        build_interference(&missing, Options::default()),
        Err(InterferenceError::Liveness(
            Error::SuccessorOutOfRange { .. }
        ))
    ));

    assert!(
        build_interference(&Code::new([]), Options::default())
            .unwrap()
            .gp
            .vertices()
            .is_empty()
    );
}

fn palette(registers: &[u32]) -> ColorOptions {
    ColorOptions {
        palette: registers.to_vec(),
        ..ColorOptions::default()
    }
}

fn with_precolored(registers: &[u32], precolored: BTreeMap<Tmp, u32>) -> ColorOptions {
    ColorOptions {
        precolored,
        ..palette(registers)
    }
}

/// Legal coloring, checked against a fresh interference graph. The fixtures
/// stay small so the neighbor walk is bounded.
fn paint(procedure: &Code, options: &ColorOptions) -> Coloring {
    let colored = color(procedure, options).unwrap();
    assert_eq!(color(procedure, options).unwrap(), colored);
    for storage in [Storage::Sparse, Storage::Dense] {
        let forced = ColorOptions {
            storage,
            ..options.clone()
        };
        assert_eq!(color(procedure, &forced).unwrap(), colored);
    }
    assert_color_invariants(procedure, options, &colored);
    colored
}

fn assert_color_invariants(procedure: &Code, options: &ColorOptions, colored: &Coloring) {
    assert_eq!(colored.bank, options.bank);
    let built = build_interference(
        procedure,
        Options {
            bank: Some(options.bank),
            minimum_temperature: options.minimum_temperature,
            storage: options.storage,
        },
    )
    .unwrap();
    let graph = match options.bank {
        Bank::Gp => &built.gp,
        Bank::Fp => &built.fp,
    };
    assert!(graph.vertices().len() <= 16);
    for &tmp in &colored.spills {
        assert!(graph.vertices().contains(&tmp));
        assert!(!colored.assignment.contains_key(&tmp));
        assert!(!options.precolored.contains_key(&tmp));
    }
    for (&tmp, &register) in &options.precolored {
        assert_eq!(colored.register(tmp), Some(register));
        assert!(!colored.spilled(tmp));
    }
    let palette: BTreeSet<u32> = options.palette.iter().copied().collect();
    let pinned: BTreeSet<u32> = options.precolored.values().copied().collect();
    for (&tmp, &register) in &colored.assignment {
        if !options.precolored.contains_key(&tmp) {
            assert!(
                palette.contains(&register) || pinned.contains(&register),
                "{tmp} received {register}, which is neither in the palette nor pinned"
            );
        }
    }
    for (left, right) in graph.edges() {
        if let (Some(first), Some(second)) = (colored.register(left), colored.register(right)) {
            assert_ne!(first, second, "{left} interferes with {right}");
        }
    }
    let mut degree = BTreeMap::new();
    for &tmp in graph.vertices() {
        let neighbors = graph.neighbors(tmp).count();
        degree.insert(tmp, neighbors);
        assert!(colored.assignment.contains_key(&tmp) ^ colored.spills.contains(&tmp));
    }
    let max_degree = degree.values().copied().max().unwrap_or(0);
    if max_degree < options.palette.len() {
        assert!(
            colored.spills.is_empty(),
            "degree {max_degree} is below the palette of {}",
            options.palette.len()
        );
    }
    let mut order: Vec<Tmp> = graph
        .vertices()
        .iter()
        .copied()
        .filter(|tmp| !options.precolored.contains_key(tmp))
        .collect();
    order.sort_by(|left, right| {
        degree[right]
            .cmp(&degree[left])
            .then(left.index.cmp(&right.index))
    });
    let mut assigned = options.precolored.clone();
    for tmp in order {
        let mut forbidden = BTreeSet::new();
        for neighbor in graph.neighbors(tmp) {
            if let Some(&register) = assigned.get(&neighbor) {
                forbidden.insert(register);
            }
        }
        match colored.register(tmp) {
            Some(register) => {
                assert!(!forbidden.contains(&register), "{tmp} reused {register}");
                assigned.insert(tmp, register);
            }
            None => {
                assert!(colored.spilled(tmp));
                for &register in &options.palette {
                    assert!(
                        forbidden.contains(&register),
                        "{tmp} spilled while {register} was still free"
                    );
                }
            }
        }
    }
}

#[test]
fn low_pressure_reuses_the_first_palette_register() {
    let first = gp(0);
    let second = gp(1);
    let procedure = code([block(
        [
            op(first, Role::Def),
            op(first, Role::Use),
            op(second, Role::Def),
            op(second, Role::Use),
        ],
        [],
    )]);
    let colored = paint(&procedure, &palette(&[9, 4]));
    assert_eq!(colored.register(first), Some(9));
    assert_eq!(colored.register(second), Some(9));
    assert!(colored.spills.is_empty());

    let dead = gp(4);
    let alone = paint(&code([block([op(dead, Role::Def)], [])]), &palette(&[3, 9]));
    assert_eq!(alone.register(dead), Some(3));
    assert!(alone.spills.is_empty());
}

#[test]
fn low_pressure_loop_fits_two_registers() {
    let carried = gp(0);
    let other = gp(1);
    let procedure = code([
        block([op(carried, Role::Use), op(other, Role::Use)], [1]),
        block([op(carried, Role::Def), op(other, Role::Def)], [0]),
    ]);
    let colored = paint(&procedure, &palette(&[2, 6]));
    assert_eq!(colored.register(carried), Some(2));
    assert_eq!(colored.register(other), Some(6));
    assert!(colored.spills.is_empty());
}

#[test]
fn unavoidable_clique_spills_the_extra_temporary() {
    let procedure = code([block(
        [
            op(gp(0), Role::Use),
            op(gp(1), Role::Use),
            op(gp(2), Role::Use),
        ],
        [],
    )]);
    let colored = paint(&procedure, &palette(&[10, 11]));
    assert_eq!(colored.register(gp(0)), Some(10));
    assert_eq!(colored.register(gp(1)), Some(11));
    assert!(colored.spilled(gp(2)));
    assert_eq!(colored.spills, set(&[gp(2)]));
    let mut used: Vec<u32> = colored.assignment.values().copied().collect();
    used.sort_unstable();
    assert_eq!(used, vec![10, 11]);
}

#[test]
fn unavoidable_loop_spills_when_the_palette_has_one_register() {
    let carried = gp(0);
    let other = gp(1);
    let procedure = code([
        block([op(carried, Role::Use), op(other, Role::Use)], [1]),
        block([op(carried, Role::Def), op(other, Role::Def)], [0]),
    ]);
    let colored = paint(&procedure, &palette(&[4]));
    assert_eq!(colored.register(carried), Some(4));
    assert!(colored.spilled(other));
    assert!(!colored.spilled(carried));
}

#[test]
fn most_constrained_temporary_takes_the_first_register() {
    let procedure = code([
        block([op(gp(0), Role::Use), op(gp(1), Role::Use)], []),
        block(
            [
                op(gp(1), Role::Use),
                op(gp(2), Role::Use),
                op(gp(3), Role::Use),
            ],
            [],
        ),
    ]);
    let graph = build_interference(&procedure, Options::default()).unwrap();
    assert_eq!(graph.gp.neighbors(gp(1)).count(), 3);
    assert_eq!(graph.gp.neighbors(gp(2)).count(), 2);
    assert_eq!(graph.gp.neighbors(gp(0)).count(), 1);
    let colored = paint(&procedure, &palette(&[10, 11]));
    assert_eq!(colored.register(gp(1)), Some(10));
    assert_eq!(colored.register(gp(2)), Some(11));
    assert_eq!(colored.register(gp(0)), Some(11));
    assert!(colored.spilled(gp(3)));
}

#[test]
fn coalescable_move_prefers_its_partner() {
    let src = gp(4);
    let dst = gp(5);
    let copied = code([block([Inst::coalescable_move(src, dst)], [])]);
    let colored = paint(&copied, &palette(&[3, 4]));
    assert_eq!(colored.register(src), Some(3));
    assert_eq!(colored.register(dst), Some(3));
    assert!(colored.spills.is_empty());

    let zero = code([block([Inst::coalescable_zmove(src, dst)], [])]);
    let extended = paint(&zero, &palette(&[3, 4]));
    assert_eq!(extended.register(src), Some(3));
    assert_eq!(extended.register(dst), Some(3));

    let same = gp(7);
    let useless = paint(
        &code([block(
            [Inst::coalescable_move(same, same), op(same, Role::Use)],
            [],
        )]),
        &palette(&[3]),
    );
    assert_eq!(useless.register(same), Some(3));
    assert!(useless.spills.is_empty());
}

#[test]
fn interference_blocks_a_move_preference() {
    let src = gp(4);
    let dst = gp(5);
    let procedure = code([block(
        [
            Inst::coalescable_move(src, dst),
            op(src, Role::Def),
            op(dst, Role::Use),
        ],
        [],
    )]);
    assert!(
        build_interference(&procedure, Options::default())
            .unwrap()
            .gp
            .contains(src, dst)
    );
    let colored = paint(&procedure, &palette(&[3, 4]));
    assert_eq!(colored.register(src), Some(3));
    assert_eq!(colored.register(dst), Some(4));
    assert!(colored.spills.is_empty());
}

#[test]
fn pinned_move_reuses_a_register_outside_the_palette() {
    let src = gp(4);
    let dst = gp(6);
    let mut pinned = BTreeMap::new();
    pinned.insert(src, 5);
    let copied = code([block([Inst::coalescable_move(src, dst)], [])]);
    let colored = paint(&copied, &with_precolored(&[0, 1], pinned.clone()));
    assert_eq!(colored.register(src), Some(5));
    assert_eq!(colored.register(dst), Some(5));
    assert!(colored.spills.is_empty());

    let blocked = code([block(
        [
            Inst::coalescable_move(src, dst),
            op(src, Role::Def),
            op(dst, Role::Use),
        ],
        [],
    )]);
    assert!(
        build_interference(&blocked, Options::default())
            .unwrap()
            .gp
            .contains(src, dst)
    );
    let separate = paint(&blocked, &with_precolored(&[0, 1], pinned));
    assert_eq!(separate.register(src), Some(5));
    assert_eq!(separate.register(dst), Some(0));
}

#[test]
fn earlier_move_supplies_the_preferred_register() {
    let dst = gp(0);
    let first = gp(2);
    let second = gp(3);
    let mut pinned = BTreeMap::new();
    pinned.insert(first, 7);
    pinned.insert(second, 8);
    let procedure = code([block(
        [
            Inst::coalescable_move(first, dst),
            Inst::coalescable_move(second, dst),
        ],
        [],
    )]);
    let colored = paint(&procedure, &with_precolored(&[1], pinned.clone()));
    assert_eq!(colored.register(dst), Some(7));
    assert_eq!(colored.register(first), Some(7));
    assert_eq!(colored.register(second), Some(8));

    // The first partner is redefined while `dst` is still live, so its
    // register is forbidden. The second move copies `dst` onward and does
    // not overlap, so that partner is the one that supplies the color.
    let blocked_first = code([block(
        [
            Inst::coalescable_move(first, dst),
            Inst::coalescable_move(dst, second),
            op(first, Role::Def),
            op(dst, Role::Use),
        ],
        [],
    )]);
    let graph = build_interference(&blocked_first, Options::default()).unwrap();
    assert!(graph.gp.contains(dst, first));
    assert!(!graph.gp.contains(dst, second));
    let colored = paint(&blocked_first, &with_precolored(&[1], pinned));
    assert_eq!(colored.register(dst), Some(8));
    assert!(!colored.spilled(dst));
}

#[test]
fn precolored_clobber_occupies_its_register() {
    let fixed = gp(0);
    let value = gp(1);
    let procedure = code([block(
        [
            Inst::pad().with_late_clobbers([fixed]),
            op(value, Role::Use),
        ],
        [],
    )]);
    assert!(
        build_interference(&procedure, Options::default())
            .unwrap()
            .gp
            .contains(fixed, value)
    );
    let mut pinned = BTreeMap::new();
    pinned.insert(fixed, 5);
    let colored = paint(&procedure, &with_precolored(&[5, 6], pinned));
    assert_eq!(colored.register(fixed), Some(5));
    assert_eq!(colored.register(value), Some(6));
    assert!(colored.spills.is_empty());

    let mut only = BTreeMap::new();
    only.insert(fixed, 5);
    let spilled = paint(&procedure, &with_precolored(&[5], only));
    assert_eq!(spilled.register(fixed), Some(5));
    assert!(spilled.spilled(value));
}

#[test]
fn precolored_conflict_is_reported_instead_of_spilling() {
    let left = gp(0);
    let right = gp(1);
    let procedure = code([block([op(left, Role::Use), op(right, Role::Use)], [])]);
    let mut pinned = BTreeMap::new();
    pinned.insert(left, 4);
    pinned.insert(right, 4);
    let err = color(&procedure, &with_precolored(&[4, 9], pinned)).unwrap_err();
    assert_eq!(
        err,
        ColorError::PrecoloredConflict {
            left,
            right,
            register: 4,
        }
    );
    assert!(err.to_string().contains("gp0"));
    assert!(err.to_string().contains("gp1"));
    assert!(std::error::Error::source(&err).is_none());

    let sequential = code([block(
        [
            op(left, Role::Def),
            op(left, Role::Use),
            op(right, Role::Def),
            op(right, Role::Use),
        ],
        [],
    )]);
    let mut shared = BTreeMap::new();
    shared.insert(left, 4);
    shared.insert(right, 4);
    let colored = paint(&sequential, &with_precolored(&[1], shared));
    assert_eq!(colored.register(left), Some(4));
    assert_eq!(colored.register(right), Some(4));
    assert!(colored.spills.is_empty());
}

#[test]
fn empty_palette_spills_every_uncolored_temporary() {
    let tmp = gp(2);
    let colored = paint(&code([block([op(tmp, Role::Def)], [])]), &palette(&[]));
    assert!(colored.assignment.is_empty());
    assert_eq!(colored.spills, set(&[tmp]));

    let mut pinned = BTreeMap::new();
    pinned.insert(gp(9), 1);
    let kept = paint(
        &code([block([op(tmp, Role::Def)], [])]),
        &with_precolored(&[], pinned),
    );
    assert_eq!(kept.register(gp(9)), Some(1));
    assert_eq!(kept.spills, set(&[tmp]));
}

#[test]
fn float_coloring_ignores_general_temporaries() {
    let procedure = code([block(
        [
            op(fp(0), Role::Use),
            op(fp(1), Role::Use),
            op(gp(0), Role::Use),
            op(gp(1), Role::Use),
        ],
        [],
    )]);
    let mut options = palette(&[4]);
    options.bank = Bank::Fp;
    let colored = paint(&procedure, &options);
    assert_eq!(colored.bank, Bank::Fp);
    assert_eq!(colored.register(fp(0)), Some(4));
    assert!(colored.spilled(fp(1)));
    assert!(colored.register(gp(0)).is_none());
    assert!(colored.register(gp(1)).is_none());
    assert!(!colored.spilled(gp(0)));
    assert!(!colored.spilled(gp(1)));
}

#[test]
fn warm_coloring_drops_cold_uses() {
    let cold = gp(0);
    let warm = gp(1);
    let procedure = code([block([op(cold, Role::ColdUse), op(warm, Role::Use)], [])]);
    let tight = paint(&procedure, &palette(&[8]));
    assert_eq!(tight.register(cold), Some(8));
    assert!(tight.spilled(warm));

    let mut warm_only = palette(&[8]);
    warm_only.minimum_temperature = Temperature::Warm;
    let colored = paint(&procedure, &warm_only);
    assert_eq!(colored.register(warm), Some(8));
    assert!(colored.register(cold).is_none());
    assert!(colored.spills.is_empty());
}

#[test]
fn color_rejects_a_palette_or_precolored_set_it_cannot_use() {
    let wide: Vec<u32> = (0..=MAX_PALETTE as u32).collect();
    assert!(matches!(
        color(&code([]), &palette(&wide)).unwrap_err(),
        ColorError::PaletteLimit { len } if len == MAX_PALETTE + 1
    ));
    let err = color(&code([]), &palette(&[1, 2, 1])).unwrap_err();
    assert_eq!(err, ColorError::DuplicatePalette { register: 1 });
    assert!(err.to_string().contains("twice"));
    assert!(matches!(
        color(&code([]), &palette(&[MAX_TMP_INDEX + 1])).unwrap_err(),
        ColorError::RegisterLimit { register } if register == MAX_TMP_INDEX + 1
    ));

    let mut too_many = BTreeMap::new();
    for index in 0..=MAX_PRECOLORED as u32 {
        too_many.insert(gp(index), 0);
    }
    assert!(matches!(
        color(&code([]), &with_precolored(&[0], too_many)).unwrap_err(),
        ColorError::PrecoloredLimit { count } if count == MAX_PRECOLORED + 1
    ));

    let mut wrong_bank = BTreeMap::new();
    wrong_bank.insert(fp(0), 1);
    let err = color(&code([]), &with_precolored(&[1], wrong_bank)).unwrap_err();
    assert_eq!(err, ColorError::PrecoloredBank { tmp: fp(0) });
    assert!(err.to_string().contains("fp0"));

    let mut huge = BTreeMap::new();
    huge.insert(gp(MAX_TMP_INDEX + 1), 0);
    assert!(matches!(
        color(&code([]), &with_precolored(&[0], huge)).unwrap_err(),
        ColorError::PrecoloredIndex { tmp } if tmp == gp(MAX_TMP_INDEX + 1)
    ));

    let mut high_reg = BTreeMap::new();
    high_reg.insert(gp(0), MAX_TMP_INDEX + 1);
    assert!(matches!(
        color(&code([]), &with_precolored(&[0], high_reg)).unwrap_err(),
        ColorError::RegisterLimit { register } if register == MAX_TMP_INDEX + 1
    ));
}

#[test]
fn color_wraps_interference_failures() {
    let missing = code([block([], [1])]);
    let err = color(&missing, &palette(&[0])).unwrap_err();
    assert!(matches!(
        err,
        ColorError::Interference(InterferenceError::Liveness(Error::SuccessorOutOfRange {
            block: 0,
            successor: 1,
        }))
    ));
    assert!(err.to_string().contains("successor"));
    assert!(std::error::Error::source(&err).is_some());

    let bad_shape = Inst {
        mentions: vec![
            Mention::new(gp(0), Role::Use),
            Mention::new(gp(1), Role::Use),
        ],
        early_clobbers: Vec::new(),
        late_clobbers: Vec::new(),
        coalescable_move: true,
    };
    assert!(matches!(
        color(&code([block([bad_shape], [])]), &palette(&[0])).unwrap_err(),
        ColorError::Interference(InterferenceError::CoalescableMove { block: 0, inst: 0 })
    ));

    let cross = code([block([Inst::coalescable_move(gp(0), fp(0))], [])]);
    assert!(matches!(
        color(&cross, &palette(&[0])).unwrap_err(),
        ColorError::Interference(InterferenceError::CoalescableMove { .. })
    ));
}

fn spill_specs(tmps: &[Tmp], byte_size: u32, alignment: u32) -> SpillOptions {
    let mut specs = BTreeMap::new();
    for &tmp in tmps {
        specs.insert(
            tmp,
            SpillSpec {
                byte_size,
                alignment,
            },
        );
    }
    SpillOptions {
        specs,
        ..SpillOptions::default()
    }
}

fn layout(procedure: &Code, mut colors: ColorOptions, spills: &SpillOptions) -> Frame {
    colors.minimum_temperature = spills.minimum_temperature;
    colors.storage = spills.storage;
    let colored = color(procedure, &colors).unwrap();
    let frame = assign_spills(procedure, &colored, spills).unwrap();
    assert_eq!(assign_spills(procedure, &colored, spills).unwrap(), frame);
    for storage in [Storage::Sparse, Storage::Dense] {
        let forced = SpillOptions {
            storage,
            ..spills.clone()
        };
        assert_eq!(assign_spills(procedure, &colored, &forced).unwrap(), frame);
    }
    assert_spill_invariants(procedure, &colored, spills, &frame);
    frame
}

/// Escaped-slot worklist: the last locked slot is first-fit first.
/// This is a separate search from `place_locked`.
fn place_reference(pins: &[PinnedSlot], locked: &[LockedSlot]) -> Vec<PinnedSlot> {
    let mut assigned = pins.to_vec();
    assigned.sort_by(|left, right| {
        right
            .offset_from_fp
            .cmp(&left.offset_from_fp)
            .then(right.byte_size.cmp(&left.byte_size))
    });
    let mut placed = vec![
        PinnedSlot {
            byte_size: 1,
            alignment: 1,
            offset_from_fp: -1,
        };
        locked.len()
    ];
    for index in (0..locked.len()).rev() {
        let slot = locked[index];
        let neighbors: Vec<(i64, u32)> = assigned
            .iter()
            .map(|pin| (pin.offset_from_fp, pin.byte_size))
            .collect();
        let offset_from_fp = push_reference(slot.byte_size, slot.alignment, &neighbors);
        let stored = PinnedSlot {
            byte_size: slot.byte_size,
            alignment: slot.alignment,
            offset_from_fp,
        };
        let insert_at = assigned
            .iter()
            .position(|other| other.offset_from_fp < offset_from_fp)
            .unwrap_or(assigned.len());
        assigned.insert(insert_at, stored);
        placed[index] = stored;
    }
    placed
}

fn push_reference(byte_size: u32, alignment: u32, neighbors: &[(i64, u32)]) -> i64 {
    let mut offset = align_reference(-i64::from(byte_size), alignment);
    for &(other_offset, other_size) in neighbors {
        if occupied(offset, byte_size, other_offset, other_size) {
            offset = align_reference(other_offset - i64::from(byte_size), alignment);
        }
    }
    offset
}

fn align_reference(offset: i64, alignment: u32) -> i64 {
    let span = u64::try_from(-offset).unwrap();
    let align = u64::from(alignment);
    let rounded = (span + align - 1) & !(align - 1);
    -i64::try_from(rounded).unwrap()
}

fn assert_spill_invariants(
    procedure: &Code,
    coloring: &Coloring,
    options: &SpillOptions,
    frame: &Frame,
) {
    assert_eq!(frame.bank, coloring.bank);
    assert_eq!(frame.pinned, options.pinned);
    assert!(coloring.spills.len() <= 8);
    assert_eq!(frame.slots.len(), coloring.spills.len());
    let built = build_interference(
        procedure,
        Options {
            bank: Some(coloring.bank),
            minimum_temperature: options.minimum_temperature,
            storage: options.storage,
        },
    )
    .unwrap();
    let graph = match coloring.bank {
        Bank::Gp => &built.gp,
        Bank::Fp => &built.fp,
    };
    let mut extent = 0u64;
    for (&tmp, slot) in &frame.slots {
        assert!(coloring.spills.contains(&tmp));
        assert!(!coloring.assignment.contains_key(&tmp));
        let spec = options.specs[&tmp];
        assert_eq!(slot.byte_size, spec.byte_size);
        assert_eq!(slot.alignment, spec.alignment);
        assert!(slot.offset_from_fp < 0);
        let end = slot.offset_from_fp + i64::from(slot.byte_size);
        assert!(end <= 0);
        assert_eq!((-slot.offset_from_fp) % i64::from(slot.alignment), 0);
        extent = extent.max(u64::try_from(-slot.offset_from_fp).unwrap());
        for (&other, other_slot) in &frame.slots {
            if tmp < other && graph.contains(tmp, other) {
                assert!(
                    !ranges_overlap_slot(slot, other_slot),
                    "{tmp} overlaps {other}"
                );
            }
        }
        for pin in &frame.pinned {
            assert!(
                !ranges_overlap_pin(slot, pin),
                "{tmp} overlaps a pinned slot"
            );
        }
        for locked in &frame.locked {
            assert!(
                !ranges_overlap_pin(slot, locked),
                "{tmp} overlaps a locked slot"
            );
        }
    }
    for &tmp in coloring.assignment.keys() {
        assert!(frame.slot(tmp).is_none());
    }
    for pin in &frame.pinned {
        extent = extent.max(u64::try_from(-pin.offset_from_fp).unwrap());
    }
    assert_eq!(
        frame.locked,
        place_reference(&options.pinned, &options.locked)
    );
    for (index, locked) in frame.locked.iter().enumerate() {
        assert_eq!(locked.byte_size, options.locked[index].byte_size);
        assert_eq!(locked.alignment, options.locked[index].alignment);
        assert!(locked.offset_from_fp < 0);
        assert_eq!(
            locked
                .offset_from_fp
                .rem_euclid(i64::from(locked.alignment)),
            0
        );
        extent = extent.max(u64::try_from(-locked.offset_from_fp).unwrap());
        for pin in &frame.pinned {
            assert!(!occupied(
                locked.offset_from_fp,
                locked.byte_size,
                pin.offset_from_fp,
                pin.byte_size
            ));
        }
        for other in &frame.locked[index + 1..] {
            assert!(!occupied(
                locked.offset_from_fp,
                locked.byte_size,
                other.offset_from_fp,
                other.byte_size
            ));
        }
    }
    let aligned = extent.div_ceil(u64::from(STACK_ALIGNMENT_BYTES))
        * u64::from(STACK_ALIGNMENT_BYTES)
        + u64::from(STACK_ADJUSTMENT_FOR_ALIGNMENT);
    assert_eq!(u64::from(frame.frame_size), aligned);
    assert_eq!(
        (u64::from(frame.frame_size) + u64::from(CALLER_FRAME_AND_PC_BYTES))
            % u64::from(STACK_ALIGNMENT_BYTES),
        0
    );
}

fn ranges_overlap_slot(left: &SpillSlot, right: &SpillSlot) -> bool {
    ranges_overlap(
        left.offset_from_fp,
        left.byte_size,
        right.offset_from_fp,
        right.byte_size,
    )
}

fn ranges_overlap_pin(slot: &SpillSlot, pin: &PinnedSlot) -> bool {
    ranges_overlap(
        slot.offset_from_fp,
        slot.byte_size,
        pin.offset_from_fp,
        pin.byte_size,
    )
}

fn ranges_overlap(left: i64, left_size: u32, right: i64, right_size: u32) -> bool {
    let left_end = left + i64::from(left_size);
    let right_end = right + i64::from(right_size);
    left_end > right && right_end > left
}

fn gp_colors() -> ColorOptions {
    ColorOptions {
        bank: Bank::Gp,
        ..ColorOptions::default()
    }
}

#[test]
fn spill_layout_properties_hold_for_small_frames() {
    for count in 1..=4u32 {
        let tmps: Vec<Tmp> = (0..count).map(gp).collect();
        let uses: Vec<Inst> = tmps.iter().copied().map(|tmp| op(tmp, Role::Use)).collect();
        let clique = layout(
            &code([block(uses, [])]),
            gp_colors(),
            &spill_specs(&tmps, 8, 8),
        );
        for (index, tmp) in tmps.iter().copied().enumerate() {
            assert_eq!(
                clique.slot(tmp).unwrap().offset_from_fp,
                -8 * (index as i64 + 1)
            );
        }
        let extent = u64::from(8 * count);
        assert_eq!(
            u64::from(clique.frame_size),
            extent.div_ceil(u64::from(STACK_ALIGNMENT_BYTES)) * u64::from(STACK_ALIGNMENT_BYTES)
                + u64::from(STACK_ADJUSTMENT_FOR_ALIGNMENT)
        );

        let mut insts = Vec::new();
        for tmp in &tmps {
            insts.push(op(*tmp, Role::Def));
            insts.push(op(*tmp, Role::Use));
        }
        let chain = layout(
            &code([block(insts, [])]),
            gp_colors(),
            &spill_specs(&tmps, 8, 8),
        );
        for tmp in &tmps {
            assert_eq!(chain.slot(*tmp).unwrap().offset_from_fp, -8);
        }
        assert_eq!(
            chain.frame_size,
            STACK_ALIGNMENT_BYTES + STACK_ADJUSTMENT_FOR_ALIGNMENT
        );
    }
}

#[test]
fn nonoverlapping_spills_share_a_slot_and_moves_can_share() {
    let src = gp(1);
    let dst = gp(2);
    let copied = layout(
        &code([block([Inst::coalescable_move(src, dst)], [])]),
        gp_colors(),
        &spill_specs(&[src, dst], 8, 8),
    );
    assert_eq!(copied.slot(src).unwrap().offset_from_fp, -8);
    assert_eq!(copied.slot(dst).unwrap().offset_from_fp, -8);
    assert_eq!(copied.frame_size, 16);

    let blocked = layout(
        &code([block(
            [
                Inst::coalescable_move(src, dst),
                op(src, Role::Def),
                op(dst, Role::Use),
            ],
            [],
        )]),
        gp_colors(),
        &spill_specs(&[src, dst], 8, 8),
    );
    assert_eq!(blocked.slot(src).unwrap().offset_from_fp, -8);
    assert_eq!(blocked.slot(dst).unwrap().offset_from_fp, -16);
    assert!(!ranges_overlap_slot(
        blocked.slot(src).unwrap(),
        blocked.slot(dst).unwrap()
    ));

    let carried = gp(0);
    let other = gp(1);
    let looped = layout(
        &code([
            block([op(carried, Role::Use), op(other, Role::Use)], [1]),
            block([op(carried, Role::Def), op(other, Role::Def)], [0]),
        ]),
        gp_colors(),
        &spill_specs(&[carried, other], 8, 8),
    );
    assert_eq!(looped.slot(carried).unwrap().offset_from_fp, -8);
    assert_eq!(looped.slot(other).unwrap().offset_from_fp, -16);
}

#[test]
fn alignment_and_mixed_sizes_place_the_least_negative_fit() {
    let wide = gp(0);
    let frame = layout(
        &code([block([op(wide, Role::Def), op(wide, Role::Use)], [])]),
        gp_colors(),
        &spill_specs(&[wide], 12, 16),
    );
    let slot = *frame.slot(wide).unwrap();
    assert_eq!(slot.offset_from_fp, -16);
    assert_eq!(slot.offset_from_fp + i64::from(slot.byte_size), -4);
    assert_eq!(frame.frame_size, 16);

    let narrow = gp(1);
    let mut mixed = spill_specs(&[wide, narrow], 8, 8);
    mixed.specs.insert(
        narrow,
        SpillSpec {
            byte_size: 4,
            alignment: 4,
        },
    );
    let interfering = layout(
        &code([block([op(wide, Role::Use), op(narrow, Role::Use)], [])]),
        gp_colors(),
        &mixed,
    );
    assert_eq!(interfering.slot(wide).unwrap().offset_from_fp, -8);
    assert_eq!(interfering.slot(narrow).unwrap().offset_from_fp, -12);
    assert_eq!(interfering.frame_size, 16);

    let separate = layout(
        &code([block(
            [
                op(wide, Role::Def),
                op(wide, Role::Use),
                op(narrow, Role::Def),
                op(narrow, Role::Use),
            ],
            [],
        )]),
        gp_colors(),
        &mixed,
    );
    assert_eq!(separate.slot(wide).unwrap().offset_from_fp, -8);
    assert_eq!(separate.slot(narrow).unwrap().offset_from_fp, -4);
    assert!(ranges_overlap_slot(
        separate.slot(wide).unwrap(),
        separate.slot(narrow).unwrap()
    ));
    assert_eq!(separate.frame_size, 16);

    let high = gp(3);
    let low = gp(4);
    let aligned = layout(
        &code([block([op(high, Role::Use), op(low, Role::Use)], [])]),
        gp_colors(),
        &spill_specs(&[high, low], 4, 16),
    );
    assert_eq!(aligned.slot(high).unwrap().offset_from_fp, -16);
    assert_eq!(aligned.slot(low).unwrap().offset_from_fp, -32);
    assert_eq!(aligned.frame_size, 32);
}

#[test]
fn pinned_regions_block_every_spill() {
    let first = gp(0);
    let second = gp(1);
    let mut options = spill_specs(&[first, second], 8, 8);
    options.pinned.push(PinnedSlot {
        byte_size: 8,
        alignment: 8,
        offset_from_fp: -8,
    });
    let frame = layout(
        &code([block(
            [
                op(first, Role::Def),
                op(first, Role::Use),
                op(second, Role::Def),
                op(second, Role::Use),
            ],
            [],
        )]),
        gp_colors(),
        &options,
    );
    assert_eq!(frame.slot(first).unwrap().offset_from_fp, -16);
    assert_eq!(frame.slot(second).unwrap().offset_from_fp, -16);
    assert_eq!(frame.frame_size, 16);
}

#[test]
fn locked_slots_are_placed_before_spills() {
    let bare = Coloring {
        bank: Bank::Gp,
        assignment: BTreeMap::new(),
        spills: BTreeSet::new(),
    };
    let widest = assign_spills(
        &code([]),
        &bare,
        &SpillOptions {
            locked: vec![LockedSlot {
                byte_size: 8,
                alignment: 16,
            }],
            ..SpillOptions::default()
        },
    )
    .unwrap();
    assert_eq!(widest.locked[0].offset_from_fp, -16);
    assert_eq!(widest.frame_size, 16);
    assert!(widest.slots.is_empty());

    let ordered = assign_spills(
        &code([]),
        &bare,
        &SpillOptions {
            locked: vec![
                LockedSlot {
                    byte_size: 8,
                    alignment: 8,
                },
                LockedSlot {
                    byte_size: 16,
                    alignment: 16,
                },
            ],
            ..SpillOptions::default()
        },
    )
    .unwrap();
    assert_eq!(ordered.locked[0].offset_from_fp, -24);
    assert_eq!(ordered.locked[1].offset_from_fp, -16);
    assert_eq!(ordered.frame_size, 32);
    assert_eq!(
        ordered.locked,
        place_reference(
            &[],
            &[
                LockedSlot {
                    byte_size: 8,
                    alignment: 8,
                },
                LockedSlot {
                    byte_size: 16,
                    alignment: 16,
                },
            ],
        )
    );

    let blocked = assign_spills(
        &code([]),
        &bare,
        &SpillOptions {
            pinned: vec![PinnedSlot {
                byte_size: 8,
                alignment: 8,
                offset_from_fp: -8,
            }],
            locked: vec![LockedSlot {
                byte_size: 8,
                alignment: 8,
            }],
            ..SpillOptions::default()
        },
    )
    .unwrap();
    assert_eq!(blocked.locked[0].offset_from_fp, -16);
    assert_eq!(blocked.frame_size, 16);

    let src = gp(0);
    let dst = gp(1);
    let mut shared_options = spill_specs(&[src, dst], 8, 8);
    shared_options.locked.push(LockedSlot {
        byte_size: 16,
        alignment: 16,
    });
    let shared = layout(
        &code([block(
            [
                op(src, Role::Def),
                Inst::coalescable_move(src, dst),
                op(dst, Role::Use),
            ],
            [],
        )]),
        gp_colors(),
        &shared_options,
    );
    assert_eq!(shared.locked[0].offset_from_fp, -16);
    assert_eq!(shared.slot(src).unwrap().offset_from_fp, -24);
    assert_eq!(shared.slot(dst).unwrap().offset_from_fp, -24);
    assert_eq!(shared.frame_size, 32);

    let mut crowded = spill_specs(&[src, dst], 8, 8);
    crowded.locked.push(LockedSlot {
        byte_size: 16,
        alignment: 16,
    });
    let interfere = layout(
        &code([block([op(src, Role::Use), op(dst, Role::Use)], [])]),
        gp_colors(),
        &crowded,
    );
    assert_eq!(interfere.slot(src).unwrap().offset_from_fp, -24);
    assert_eq!(interfere.slot(dst).unwrap().offset_from_fp, -32);
    assert_eq!(interfere.frame_size, 32);

    let empty_size = SpillOptions {
        locked: vec![LockedSlot {
            byte_size: 0,
            alignment: 8,
        }],
        ..SpillOptions::default()
    };
    let err = assign_spills(&code([]), &bare, &empty_size).unwrap_err();
    assert_eq!(err, SpillError::LockedSize { index: 0 });
    assert!(err.to_string().contains("size 0"));
    assert!(std::error::Error::source(&err).is_none());
    assert!(matches!(
        assign_spills(
            &code([]),
            &bare,
            &SpillOptions {
                locked: vec![LockedSlot {
                    byte_size: 8,
                    alignment: 3,
                }],
                ..SpillOptions::default()
            }
        )
        .unwrap_err(),
        SpillError::LockedAlignment {
            index: 0,
            alignment: 3
        }
    ));
    let too_many = SpillOptions {
        locked: vec![
            LockedSlot {
                byte_size: 8,
                alignment: 8,
            };
            MAX_PINNED_SLOTS + 1
        ],
        ..SpillOptions::default()
    };
    assert!(matches!(
        assign_spills(&code([]), &bare, &too_many).unwrap_err(),
        SpillError::LockedLimit { count } if count == MAX_PINNED_SLOTS + 1
    ));

    let mut state = 0xA11C_51E7u32;
    for _ in 0..8 {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        let count = (state % 3) as usize;
        let mut options = spill_specs(&[gp(2)], 8, 8);
        for index in 0..count {
            let size = if (state >> index) & 1 == 0 { 8 } else { 16 };
            options.locked.push(LockedSlot {
                byte_size: size,
                alignment: size,
            });
        }
        if state & 32 != 0 {
            options.pinned.push(PinnedSlot {
                byte_size: 8,
                alignment: 8,
                offset_from_fp: -8,
            });
        }
        let frame = layout(
            &code([block([op(gp(2), Role::Def), op(gp(2), Role::Use)], [])]),
            gp_colors(),
            &options,
        );
        let spill = frame.slot(gp(2)).unwrap();
        for locked in &frame.locked {
            assert!(!ranges_overlap_pin(spill, locked));
        }
    }
}

#[test]
fn spill_assignment_follows_one_bank_and_drops_colored_tmps() {
    let general = gp(0);
    let other = gp(1);
    let float = fp(0);
    let another = fp(1);
    let mut precolored = BTreeMap::new();
    precolored.insert(general, 3);
    let kept = layout(
        &code([block([op(general, Role::Use), op(other, Role::Use)], [])]),
        ColorOptions {
            precolored,
            ..gp_colors()
        },
        &spill_specs(&[other], 8, 8),
    );
    assert!(kept.slot(general).is_none());
    assert_eq!(kept.slot(other).unwrap().offset_from_fp, -8);

    let floats = spill_specs(&[float, another], 16, 16);
    let frame = layout(
        &code([block(
            [
                op(float, Role::Use),
                op(another, Role::Use),
                op(general, Role::Use),
                op(other, Role::Use),
            ],
            [],
        )]),
        ColorOptions {
            bank: Bank::Fp,
            ..ColorOptions::default()
        },
        &floats,
    );
    assert_eq!(frame.bank, Bank::Fp);
    assert_eq!(frame.slot(float).unwrap().offset_from_fp, -16);
    assert_eq!(frame.slot(another).unwrap().offset_from_fp, -32);
    assert!(frame.slot(general).is_none());
    assert!(frame.slot(other).is_none());
    assert_eq!(frame.frame_size, 32);

    let cold = gp(4);
    let warm = gp(5);
    let mut warm_only = spill_specs(&[warm], 8, 8);
    warm_only.minimum_temperature = Temperature::Warm;
    let colored = layout(
        &code([block([op(cold, Role::ColdUse), op(warm, Role::Use)], [])]),
        gp_colors(),
        &warm_only,
    );
    assert!(colored.slot(cold).is_none());
    assert_eq!(colored.slot(warm).unwrap().offset_from_fp, -8);
}

#[test]
fn spill_widths_match_air_and_impossible_sizes_fail() {
    for bytes in 1..=16 {
        let spec = spill_slot_size(bytes).unwrap();
        let expect = if bytes <= 4 {
            4
        } else if bytes <= 8 {
            8
        } else {
            16
        };
        assert_eq!(spec.byte_size, expect);
        assert_eq!(spec.alignment, alignment_for_size(spec.byte_size));
    }
    assert_eq!(alignment_for_size(1), 1);
    assert_eq!(alignment_for_size(3), 4);
    assert_eq!(alignment_for_size(9), 16);
    let err = spill_slot_size(0).unwrap_err();
    assert_eq!(err, SpillError::Width { bytes: 0 });
    assert!(err.to_string().contains("1..=16"));
    assert!(std::error::Error::source(&err).is_none());
    assert!(matches!(
        spill_slot_size(17),
        Err(SpillError::Width { bytes: 17 })
    ));

    let empty = Coloring {
        bank: Bank::Gp,
        assignment: BTreeMap::new(),
        spills: set(&[gp(0)]),
    };
    let mut zero = spill_specs(&[gp(0)], 0, 8);
    zero.specs.get_mut(&gp(0)).unwrap().byte_size = 0;
    assert!(matches!(
        assign_spills(&code([]), &empty, &zero).unwrap_err(),
        SpillError::EmptySize { tmp } if tmp == gp(0)
    ));
    assert!(matches!(
        assign_spills(&code([]), &empty, &spill_specs(&[gp(0)], 8, 3)).unwrap_err(),
        SpillError::Alignment { tmp, alignment: 3 } if tmp == gp(0)
    ));
    assert!(matches!(
        assign_spills(&code([]), &empty, &SpillOptions::default()).unwrap_err(),
        SpillError::MissingSpec { tmp } if tmp == gp(0)
    ));
    assert!(matches!(
        assign_spills(&code([]), &Coloring {
            bank: Bank::Gp,
            assignment: BTreeMap::new(),
            spills: BTreeSet::new(),
        }, &spill_specs(&[gp(0)], 8, 8)).unwrap_err(),
        SpillError::UnexpectedSpec { tmp } if tmp == gp(0)
    ));

    let huge = layout_error_frame();
    assert!(matches!(huge, SpillError::FrameLimit { extent } if extent > u64::from(u32::MAX)));
    assert!(huge.to_string().contains("32 bits"));

    let mut too_many = BTreeSet::new();
    for index in 0..=MAX_GRAPH_VERTICES as u32 {
        too_many.insert(gp(index));
    }
    assert!(matches!(
        assign_spills(&code([]), &Coloring {
            bank: Bank::Gp,
            assignment: BTreeMap::new(),
            spills: too_many,
        }, &SpillOptions::default()).unwrap_err(),
        SpillError::SpillLimit { count } if count == MAX_GRAPH_VERTICES + 1
    ));

    let mut specs = BTreeMap::new();
    for index in 0..=MAX_GRAPH_VERTICES as u32 {
        specs.insert(
            gp(index),
            SpillSpec {
                byte_size: 8,
                alignment: 8,
            },
        );
    }
    assert!(matches!(
        assign_spills(&code([]), &Coloring {
            bank: Bank::Gp,
            assignment: BTreeMap::new(),
            spills: BTreeSet::new(),
        }, &SpillOptions { specs, ..SpillOptions::default() }).unwrap_err(),
        SpillError::SpecLimit { count } if count == MAX_GRAPH_VERTICES + 1
    ));

    let pinned = vec![
        PinnedSlot {
            byte_size: 8,
            alignment: 8,
            offset_from_fp: -8,
        };
        MAX_PINNED_SLOTS + 1
    ];
    assert!(matches!(
        assign_spills(&code([]), &Coloring {
            bank: Bank::Gp,
            assignment: BTreeMap::new(),
            spills: BTreeSet::new(),
        }, &SpillOptions { pinned, ..SpillOptions::default() }).unwrap_err(),
        SpillError::PinnedLimit { count } if count == MAX_PINNED_SLOTS + 1
    ));

    let bad_pin = SpillOptions {
        pinned: vec![PinnedSlot {
            byte_size: 8,
            alignment: 8,
            offset_from_fp: -4,
        }],
        ..SpillOptions::default()
    };
    assert!(matches!(
        assign_spills(
            &code([]),
            &Coloring {
                bank: Bank::Gp,
                assignment: BTreeMap::new(),
                spills: BTreeSet::new(),
            },
            &bad_pin
        )
        .unwrap_err(),
        SpillError::PinnedExtent { index: 0 }
    ));
}

fn layout_error_frame() -> SpillError {
    let coloring = Coloring {
        bank: Bank::Gp,
        assignment: BTreeMap::new(),
        spills: set(&[gp(0)]),
    };
    assign_spills(&code([]), &coloring, &spill_specs(&[gp(0)], u32::MAX, 16)).unwrap_err()
}

#[test]
fn spill_assignment_rejects_the_wrong_bank_and_wraps_liveness() {
    let mut wrong = BTreeSet::new();
    wrong.insert(fp(0));
    assert!(matches!(
        assign_spills(&code([]), &Coloring {
            bank: Bank::Gp,
            assignment: BTreeMap::new(),
            spills: wrong,
        }, &SpillOptions::default()).unwrap_err(),
        SpillError::SpillBank { tmp } if tmp == fp(0)
    ));
    assert!(matches!(
        assign_spills(&code([]), &Coloring {
            bank: Bank::Gp,
            assignment: BTreeMap::new(),
            spills: BTreeSet::new(),
        }, &spill_specs(&[fp(1)], 8, 8)).unwrap_err(),
        SpillError::SpecBank { tmp } if tmp == fp(1)
    ));
    let mut high = BTreeSet::new();
    high.insert(gp(MAX_TMP_INDEX + 1));
    assert!(matches!(
        assign_spills(
            &code([]),
            &Coloring {
                bank: Bank::Gp,
                assignment: BTreeMap::new(),
                spills: high,
            },
            &SpillOptions::default()
        )
        .unwrap_err(),
        SpillError::SpillIndex { .. }
    ));

    let err = assign_spills(
        &code([block([], [1])]),
        &Coloring {
            bank: Bank::Gp,
            assignment: BTreeMap::new(),
            spills: set(&[gp(0)]),
        },
        &spill_specs(&[gp(0)], 8, 8),
    )
    .unwrap_err();
    assert!(matches!(
        err,
        SpillError::Interference(InterferenceError::Liveness(Error::SuccessorOutOfRange {
            block: 0,
            successor: 1,
        }))
    ));
    assert!(std::error::Error::source(&err).is_some());

    let none = assign_spills(
        &code([]),
        &Coloring {
            bank: Bank::Gp,
            assignment: BTreeMap::new(),
            spills: BTreeSet::new(),
        },
        &SpillOptions::default(),
    )
    .unwrap();
    assert_eq!(none.frame_size, STACK_ADJUSTMENT_FOR_ALIGNMENT);
    assert!(none.slots.is_empty());
}

fn slot_frame(bank: Bank, slots: &[(Tmp, u32, i64)]) -> Frame {
    let mut map = BTreeMap::new();
    for &(tmp, byte_size, offset_from_fp) in slots {
        map.insert(
            tmp,
            SpillSlot {
                byte_size,
                alignment: alignment_for_size(byte_size),
                offset_from_fp,
            },
        );
    }
    Frame {
        bank,
        slots: map,
        pinned: Vec::new(),
        locked: Vec::new(),
        frame_size: 16,
    }
}

fn schedule(procedure: &Code, frame: &Frame) -> SpillPlan {
    let plan = plan_spill_fills(procedure, frame).unwrap();
    assert_eq!(plan_spill_fills(procedure, frame).unwrap(), plan);
    assert_eq!(plan.bank, frame.bank);
    for fixup in &plan.fixups {
        let slot = frame.slot(fixup.tmp).unwrap();
        assert_eq!(fixup.tmp.bank, frame.bank);
        assert_eq!(fixup.byte_size, slot.byte_size);
        assert_eq!(fixup.offset_from_fp, slot.offset_from_fp);
        assert_eq!(fixup.timing, interval_for_spill(fixup.role));
        assert!((fixup.block as usize) < procedure.blocks.len());
        let insts = &procedure.blocks[fixup.block as usize].insts;
        assert!((fixup.inst as usize) < insts.len());
        let inst = &insts[fixup.inst as usize];
        assert_eq!(inst.mentions[fixup.mention as usize].tmp, fixup.tmp);
        assert_eq!(inst.mentions[fixup.mention as usize].role, fixup.role);
    }
    plan
}

#[test]
fn spill_fixups_follow_role_timing() {
    let tmp = gp(0);
    let frame = slot_frame(Bank::Gp, &[(tmp, 8, -8)]);
    let rows = [
        (Role::Use, Timing::OnlyEarly, true, false),
        (Role::ColdUse, Timing::OnlyEarly, true, false),
        (Role::LateUse, Timing::EarlyAndLate, true, false),
        (Role::LateColdUse, Timing::EarlyAndLate, true, false),
        (Role::Def, Timing::OnlyLate, false, true),
        (Role::ZDef, Timing::OnlyLate, false, true),
        (Role::UseDef, Timing::EarlyAndLate, true, true),
        (Role::UseZDef, Timing::EarlyAndLate, true, true),
        (Role::EarlyDef, Timing::EarlyAndLate, false, true),
        (Role::EarlyZDef, Timing::EarlyAndLate, false, true),
        (Role::Scratch, Timing::EarlyAndLate, false, false),
    ];
    for (role, timing, fill, spill) in rows {
        assert_eq!(interval_for_spill(role), timing);
        let plan = schedule(&code([block([op(tmp, role)], [])]), &frame);
        let mut kinds = Vec::new();
        if fill {
            kinds.push(FixKind::Fill);
        }
        if spill {
            kinds.push(FixKind::Spill);
        }
        assert_eq!(plan.fixups.len(), kinds.len(), "{role:?}");
        for (fixup, kind) in plan.fixups.iter().zip(kinds) {
            assert_eq!(fixup.kind, kind);
            assert_eq!(fixup.timing, timing);
            assert_eq!(fixup.role, role);
            assert_eq!(fixup.byte_size, 8);
            assert_eq!(fixup.offset_from_fp, -8);
            assert_eq!(fixup.mention, 0);
            assert_eq!((fixup.block, fixup.inst), (0, 0));
        }
        if role == Role::UseDef || role == Role::UseZDef {
            assert_eq!(plan.fixups[0].mention, plan.fixups[1].mention);
        }
    }
}

#[test]
fn early_and_late_fixups_extend_only_when_the_move_crosses_the_instruction() {
    let early = gp(0);
    let late = gp(1);
    let frame = slot_frame(Bank::Gp, &[(early, 8, -8), (late, 4, -12)]);
    let crossed = schedule(
        &code([block(
            [Inst::mentions([
                Mention::new(early, Role::EarlyDef),
                Mention::new(late, Role::LateUse),
            ])],
            [],
        )]),
        &frame,
    );
    assert_eq!(crossed.fixups.len(), 2);
    assert_eq!(crossed.fixups[0].kind, FixKind::Fill);
    assert_eq!(crossed.fixups[0].tmp, late);
    assert_eq!(crossed.fixups[0].timing, Timing::EarlyAndLate);
    assert_eq!(crossed.fixups[0].byte_size, 4);
    assert_eq!(crossed.fixups[1].kind, FixKind::Spill);
    assert_eq!(crossed.fixups[1].tmp, early);
    assert_eq!(crossed.fixups[1].timing, Timing::EarlyAndLate);
    assert_eq!(crossed.fixups[1].byte_size, 8);

    let separate = schedule(
        &code([block(
            [Inst::mentions([
                Mention::new(early, Role::Use),
                Mention::new(late, Role::Def),
            ])],
            [],
        )]),
        &frame,
    );
    assert_eq!(
        (separate.fixups[0].kind, separate.fixups[0].timing),
        (FixKind::Fill, Timing::OnlyEarly)
    );
    assert_eq!(
        (separate.fixups[1].kind, separate.fixups[1].timing),
        (FixKind::Spill, Timing::OnlyLate)
    );
    assert_eq!(separate.fixups[0].tmp, early);
    assert_eq!(separate.fixups[1].tmp, late);

    let shared = schedule(
        &code([block([Inst::coalescable_move(early, late)], [])]),
        &frame,
    );
    assert_eq!(shared.fixups[0].kind, FixKind::Fill);
    assert_eq!(shared.fixups[0].role, Role::Use);
    assert_eq!(shared.fixups[0].timing, Timing::OnlyEarly);
    assert_eq!(shared.fixups[1].kind, FixKind::Spill);
    assert_eq!(shared.fixups[1].role, Role::Def);
    assert_eq!(shared.fixups[1].timing, Timing::OnlyLate);
    assert_ne!(
        shared.fixups[0].offset_from_fp,
        shared.fixups[1].offset_from_fp
    );

    let same_slot = slot_frame(Bank::Gp, &[(early, 8, -8), (late, 8, -8)]);
    let copy = schedule(
        &code([block([Inst::coalescable_move(early, late)], [])]),
        &same_slot,
    );
    assert_eq!(copy.fixups.len(), 2);
    assert_eq!(copy.fixups[0].offset_from_fp, -8);
    assert_eq!(copy.fixups[1].offset_from_fp, -8);

    let both = schedule(
        &code([block(
            [Inst::mentions([
                Mention::new(early, Role::UseDef),
                Mention::new(late, Role::UseZDef),
            ])],
            [],
        )]),
        &frame,
    );
    assert_eq!(
        both.fixups
            .iter()
            .map(|fixup| (fixup.kind, fixup.tmp, fixup.mention))
            .collect::<Vec<_>>(),
        vec![
            (FixKind::Fill, early, 0),
            (FixKind::Fill, late, 1),
            (FixKind::Spill, early, 0),
            (FixKind::Spill, late, 1),
        ]
    );
    assert!(
        both.fixups
            .iter()
            .all(|fixup| fixup.byte_size == frame.slot(fixup.tmp).unwrap().byte_size)
    );
}

#[test]
fn banks_and_slot_sizes_select_the_transfer() {
    let gp_tmp = gp(0);
    let fp_tmp = fp(0);
    let procedure = code([block(
        [Inst::mentions([
            Mention::new(gp_tmp, Role::Use),
            Mention::new(fp_tmp, Role::Def),
        ])],
        [],
    )]);
    let gp_plan = schedule(&procedure, &slot_frame(Bank::Gp, &[(gp_tmp, 4, -4)]));
    assert_eq!(gp_plan.fixups.len(), 1);
    assert_eq!(gp_plan.fixups[0].kind, FixKind::Fill);
    assert_eq!(gp_plan.fixups[0].tmp, gp_tmp);
    assert_eq!(gp_plan.fixups[0].byte_size, 4);
    let fp_plan = schedule(&procedure, &slot_frame(Bank::Fp, &[(fp_tmp, 16, -16)]));
    assert_eq!(fp_plan.fixups.len(), 1);
    assert_eq!(fp_plan.fixups[0].kind, FixKind::Spill);
    assert_eq!(fp_plan.fixups[0].tmp, fp_tmp);
    assert_eq!(fp_plan.fixups[0].byte_size, 16);
    assert_eq!(fp_plan.fixups[0].timing, Timing::OnlyLate);

    let narrow = schedule(
        &code([block([op(gp_tmp, Role::ZDef)], [])]),
        &slot_frame(Bank::Gp, &[(gp_tmp, 12, -16)]),
    );
    assert_eq!(narrow.fixups[0].byte_size, 12);
    assert_eq!(narrow.fixups[0].offset_from_fp, -16);
    assert_eq!(narrow.fixups[0].timing, Timing::OnlyLate);

    let pressured = code([block(
        [
            Inst::mentions([
                Mention::new(gp(0), Role::Def),
                Mention::new(gp(1), Role::Def),
            ]),
            Inst::mentions([
                Mention::new(gp(0), Role::Use),
                Mention::new(gp(1), Role::Use),
            ]),
        ],
        [],
    )]);
    let coloring = color(&pressured, &palette(&[3])).unwrap();
    assert_eq!(coloring.assignment.get(&gp(0)).copied(), Some(3));
    assert_eq!(coloring.spills, set(&[gp(1)]));
    let frame = assign_spills(&pressured, &coloring, &spill_specs(&[gp(1)], 8, 8)).unwrap();
    let plan = schedule(&pressured, &frame);
    assert_eq!(plan.fixups.len(), 2);
    assert_eq!(plan.fixups[0].kind, FixKind::Spill);
    assert_eq!(plan.fixups[0].inst, 0);
    assert_eq!(plan.fixups[1].kind, FixKind::Fill);
    assert_eq!(plan.fixups[1].inst, 1);
    assert!(plan.fixups.iter().all(|fixup| fixup.tmp == gp(1)));
    assert_eq!(
        plan.fixups[0].byte_size,
        frame.slot(gp(1)).unwrap().byte_size
    );
    assert_eq!(
        plan.fixups[0].offset_from_fp,
        frame.slot(gp(1)).unwrap().offset_from_fp
    );
}

#[test]
fn control_flow_plans_each_mention_once() {
    let tmp = gp(0);
    let frame = slot_frame(Bank::Gp, &[(tmp, 8, -8)]);
    let diamond = schedule(
        &code([
            block([op(tmp, Role::Def)], [1, 2]),
            block([op(tmp, Role::Use)], [3]),
            block([op(tmp, Role::LateUse)], [3]),
            block([], []),
        ]),
        &frame,
    );
    assert_eq!(diamond.fixups.len(), 3);
    assert_eq!(
        (
            diamond.fixups[0].kind,
            diamond.fixups[0].block,
            diamond.fixups[0].timing
        ),
        (FixKind::Spill, 0, Timing::OnlyLate)
    );
    assert_eq!(
        (
            diamond.fixups[1].kind,
            diamond.fixups[1].block,
            diamond.fixups[1].timing
        ),
        (FixKind::Fill, 1, Timing::OnlyEarly)
    );
    assert_eq!(
        (
            diamond.fixups[2].kind,
            diamond.fixups[2].block,
            diamond.fixups[2].timing
        ),
        (FixKind::Fill, 2, Timing::EarlyAndLate)
    );

    let looping = schedule(
        &code([block([op(tmp, Role::Def), op(tmp, Role::Use)], [0])]),
        &frame,
    );
    assert_eq!(looping.fixups.len(), 2);
    assert_eq!(looping.fixups[0].inst, 0);
    assert_eq!(looping.fixups[1].inst, 1);
    assert_eq!(looping.fixups[0].kind, FixKind::Spill);
    assert_eq!(looping.fixups[1].kind, FixKind::Fill);

    let disconnected = schedule(
        &code([
            block([op(gp(0), Role::Def), op(gp(0), Role::Use)], []),
            block([op(gp(1), Role::EarlyDef)], []),
        ]),
        &slot_frame(Bank::Gp, &[(gp(0), 8, -8), (gp(1), 8, -16)]),
    );
    assert_eq!(disconnected.fixups.len(), 3);
    assert_eq!(disconnected.fixups[2].tmp, gp(1));
    assert_eq!(disconnected.fixups[2].timing, Timing::EarlyAndLate);
    assert_eq!(disconnected.fixups[2].byte_size, 8);
    assert_eq!(disconnected.fixups[2].offset_from_fp, -16);
}

#[test]
fn colored_temporaries_and_scratches_are_not_moved() {
    let kept = code([block([op(gp(0), Role::Def), op(gp(0), Role::Use)], [])]);
    let colored = layout(&kept, palette(&[4]), &SpillOptions::default());
    assert!(colored.slots.is_empty());
    assert!(schedule(&kept, &colored).fixups.is_empty());

    let spilled = gp(1);
    let frame = slot_frame(Bank::Gp, &[(spilled, 8, -8)]);
    let mixed = schedule(
        &code([block(
            [Inst::mentions([
                Mention::new(gp(0), Role::Use),
                Mention::new(spilled, Role::LateUse),
            ])
            .with_early_clobbers([spilled])
            .with_late_clobbers([gp(2)])],
            [],
        )]),
        &frame,
    );
    assert_eq!(mixed.fixups.len(), 1);
    assert_eq!(mixed.fixups[0].tmp, spilled);
    assert_eq!(mixed.fixups[0].kind, FixKind::Fill);
    assert_eq!(mixed.fixups[0].role, Role::LateUse);
    assert_eq!(mixed.fixups[0].timing, Timing::EarlyAndLate);

    let scratch = schedule(
        &code([block(
            [op(spilled, Role::Scratch), op(spilled, Role::Use)],
            [],
        )]),
        &frame,
    );
    assert_eq!(scratch.fixups.len(), 1);
    assert_eq!(scratch.fixups[0].inst, 1);
    assert_eq!(scratch.fixups[0].kind, FixKind::Fill);

    let cold_only = code([block([op(gp(0), Role::ColdUse)], [])]);
    let warm = SpillOptions {
        minimum_temperature: Temperature::Warm,
        ..SpillOptions::default()
    };
    let dropped = layout(&cold_only, palette(&[]), &warm);
    assert!(dropped.slots.is_empty());
    assert!(schedule(&cold_only, &dropped).fixups.is_empty());
    let forced = schedule(&cold_only, &slot_frame(Bank::Gp, &[(gp(0), 8, -8)]));
    assert_eq!(forced.fixups.len(), 1);
    assert_eq!(forced.fixups[0].role, Role::ColdUse);
    assert_eq!(forced.fixups[0].timing, Timing::OnlyEarly);
}

#[test]
fn spill_plan_rejects_a_bad_frame_and_wraps_liveness() {
    let tmp = gp(0);
    let procedure = code([block([op(tmp, Role::Use)], [])]);
    let bad_size = Frame {
        bank: Bank::Gp,
        slots: BTreeMap::from([(
            tmp,
            SpillSlot {
                byte_size: 0,
                alignment: 1,
                offset_from_fp: -1,
            },
        )]),
        pinned: Vec::new(),
        locked: Vec::new(),
        frame_size: 0,
    };
    assert!(matches!(
        plan_spill_fills(&procedure, &bad_size).unwrap_err(),
        SpillPlanError::SlotSize { tmp: found } if found == tmp
    ));

    let mut bad_align = slot_frame(Bank::Gp, &[(tmp, 8, -8)]);
    bad_align.slots.get_mut(&tmp).unwrap().alignment = 3;
    let err = plan_spill_fills(&procedure, &bad_align).unwrap_err();
    assert!(matches!(
        err,
        SpillPlanError::SlotAlignment { alignment: 3, .. }
    ));
    assert!(err.to_string().contains("power of two"));
    assert!(std::error::Error::source(&err).is_none());

    let mut high = slot_frame(Bank::Gp, &[(tmp, 8, -8)]);
    high.slots.get_mut(&tmp).unwrap().offset_from_fp = 0;
    assert!(matches!(
        plan_spill_fills(&procedure, &high).unwrap_err(),
        SpillPlanError::SlotOffset { .. }
    ));
    let mut past = slot_frame(Bank::Gp, &[(tmp, 8, -4)]);
    past.slots.get_mut(&tmp).unwrap().offset_from_fp = -4;
    assert!(matches!(
        plan_spill_fills(&procedure, &past).unwrap_err(),
        SpillPlanError::SlotExtent { .. }
    ));

    let mut wrong = BTreeMap::new();
    wrong.insert(
        fp(0),
        SpillSlot {
            byte_size: 8,
            alignment: 8,
            offset_from_fp: -8,
        },
    );
    assert!(matches!(
        plan_spill_fills(&code([]), &Frame {
            bank: Bank::Gp,
            slots: wrong,
            pinned: Vec::new(),
            locked: Vec::new(),
            frame_size: 16,
        }).unwrap_err(),
        SpillPlanError::SlotBank { tmp } if tmp == fp(0)
    ));

    let mut huge = BTreeMap::new();
    huge.insert(
        gp(MAX_TMP_INDEX + 1),
        SpillSlot {
            byte_size: 8,
            alignment: 8,
            offset_from_fp: -8,
        },
    );
    assert!(matches!(
        plan_spill_fills(
            &code([]),
            &Frame {
                bank: Bank::Gp,
                slots: huge,
                pinned: Vec::new(),
                locked: Vec::new(),
                frame_size: 16,
            }
        )
        .unwrap_err(),
        SpillPlanError::SlotIndex { .. }
    ));

    let mut too_many = BTreeMap::new();
    for index in 0..=MAX_GRAPH_VERTICES as u32 {
        too_many.insert(
            gp(index),
            SpillSlot {
                byte_size: 8,
                alignment: 8,
                offset_from_fp: -8,
            },
        );
    }
    assert!(matches!(
        plan_spill_fills(&code([]), &Frame {
            bank: Bank::Gp,
            slots: too_many,
            pinned: Vec::new(),
            locked: Vec::new(),
            frame_size: 16,
        }).unwrap_err(),
        SpillPlanError::SlotLimit { count } if count == MAX_GRAPH_VERTICES + 1
    ));

    let err = plan_spill_fills(&code([block([], [1])]), &slot_frame(Bank::Gp, &[])).unwrap_err();
    assert!(matches!(
        err,
        SpillPlanError::Code(Error::SuccessorOutOfRange {
            block: 0,
            successor: 1,
        })
    ));
    assert!(std::error::Error::source(&err).is_some());

    let conflict = code([block(
        [Inst::mentions([
            Mention::new(tmp, Role::Use),
            Mention::new(tmp, Role::EarlyDef),
        ])],
        [],
    )]);
    assert!(matches!(
        plan_spill_fills(&conflict, &slot_frame(Bank::Gp, &[(tmp, 8, -8)])).unwrap_err(),
        SpillPlanError::Code(Error::ConflictingRole { tmp: found, .. }) if found == tmp
    ));
}

fn parallel(src: Tmp, dst: Tmp, width: u32) -> ParallelCopy {
    ParallelCopy {
        src: ShuffleLoc::reg(src),
        dst: ShuffleLoc::reg(dst),
        width,
    }
}

fn slots(src: ShuffleLoc, dst: ShuffleLoc, width: u32) -> ParallelCopy {
    ParallelCopy { src, dst, width }
}

fn gp_slot(index: u32) -> ShuffleLoc {
    ShuffleLoc::slot(Bank::Gp, index)
}

fn fp_slot(index: u32) -> ShuffleLoc {
    ShuffleLoc::slot(Bank::Fp, index)
}

fn scratch_of(gp_regs: &[Tmp], fp_regs: &[Tmp]) -> ShuffleScratch {
    ShuffleScratch {
        gp: gp_regs.to_vec(),
        fp: fp_regs.to_vec(),
    }
}

fn step(kind: StepKind, src: Tmp, dst: Tmp, width: u32) -> ShuffleStep {
    ShuffleStep {
        kind,
        src: ShuffleLoc::reg(src),
        dst: ShuffleLoc::reg(dst),
        width,
    }
}

fn loc_step(kind: StepKind, src: ShuffleLoc, dst: ShuffleLoc, width: u32) -> ShuffleStep {
    ShuffleStep {
        kind,
        src,
        dst,
        width,
    }
}

/// Apply the plan one move at a time and the copies all at once.
fn assert_simultaneous(copies: &[ParallelCopy], scratch: &ShuffleScratch, plan: &ShufflePlan) {
    assert_eq!(plan_shuffle(copies, scratch).unwrap(), *plan);
    assert!(plan.steps.len() <= copies.len().saturating_mul(2));
    let mut initial = BTreeMap::new();
    for copy in copies {
        initial.insert(copy.src, copy.src);
        initial.insert(copy.dst, copy.dst);
    }
    for move_step in &plan.steps {
        initial.insert(move_step.src, move_step.src);
        initial.insert(move_step.dst, move_step.dst);
    }
    let mut parallel = initial.clone();
    for copy in copies {
        parallel.insert(copy.dst, initial[&copy.src]);
    }
    let mut sequential = initial;
    for move_step in &plan.steps {
        assert_eq!(move_step.src.bank(), move_step.dst.bank());
        let value = sequential[&move_step.src];
        sequential.insert(move_step.dst, value);
    }
    for copy in copies {
        assert_eq!(sequential[&copy.dst], parallel[&copy.dst]);
    }
}

#[test]
fn shifts_run_backwards_and_cycles_use_one_scratch() {
    let chain = [parallel(gp(0), gp(1), 4), parallel(gp(1), gp(2), 8)];
    let none = scratch_of(&[], &[]);
    let planned = plan_shuffle(&chain, &none).unwrap();
    assert_eq!(
        planned.steps,
        vec![
            step(StepKind::Move, gp(1), gp(2), 8),
            step(StepKind::Move, gp(0), gp(1), 4),
        ]
    );
    assert_simultaneous(&chain, &none, &planned);

    let disjoint = [parallel(gp(0), gp(1), 8), parallel(gp(2), gp(3), 8)];
    let planned = plan_shuffle(&disjoint, &none).unwrap();
    assert_eq!(
        planned.steps,
        vec![
            step(StepKind::Move, gp(2), gp(3), 8),
            step(StepKind::Move, gp(0), gp(1), 8),
        ]
    );
    assert_simultaneous(&disjoint, &none, &planned);

    let cycle = [parallel(gp(0), gp(1), 8), parallel(gp(1), gp(0), 8)];
    let saved = scratch_of(&[gp(0), gp(5)], &[]);
    let planned = plan_shuffle(&cycle, &saved).unwrap();
    assert_eq!(
        planned.steps,
        vec![
            step(StepKind::Save, gp(0), gp(5), 8),
            step(StepKind::Move, gp(1), gp(0), 8),
            step(StepKind::Restore, gp(5), gp(1), 8),
        ]
    );
    assert_simultaneous(&cycle, &saved, &planned);

    let mixed = [parallel(gp(0), gp(1), 4), parallel(gp(1), gp(0), 8)];
    let planned = plan_shuffle(&mixed, &saved).unwrap();
    assert_eq!(planned.steps[0], step(StepKind::Save, gp(0), gp(5), 4));
    assert_eq!(planned.steps[1], step(StepKind::Move, gp(1), gp(0), 8));
    assert_eq!(planned.steps[2], step(StepKind::Restore, gp(5), gp(1), 4));
    assert_simultaneous(&mixed, &saved, &planned);

    let fringe = [
        parallel(gp(0), gp(1), 8),
        parallel(gp(1), gp(0), 8),
        parallel(gp(0), gp(2), 8),
        parallel(gp(1), gp(3), 8),
    ];
    let park = scratch_of(&[gp(4)], &[]);
    let planned = plan_shuffle(&fringe, &park).unwrap();
    assert_eq!(
        planned.steps,
        vec![
            step(StepKind::Move, gp(1), gp(3), 8),
            step(StepKind::Move, gp(0), gp(2), 8),
            step(StepKind::Save, gp(0), gp(4), 8),
            step(StepKind::Move, gp(1), gp(0), 8),
            step(StepKind::Restore, gp(4), gp(1), 8),
        ]
    );
    assert_simultaneous(&fringe, &park, &planned);
}

#[test]
fn a_later_shift_lends_its_destination_to_a_cycle() {
    let copies = [
        parallel(gp(0), gp(1), 8),
        parallel(gp(1), gp(0), 8),
        parallel(gp(2), gp(3), 8),
    ];
    let planned = plan_shuffle(&copies, &scratch_of(&[], &[])).unwrap();
    assert_eq!(
        planned.steps,
        vec![
            step(StepKind::Save, gp(0), gp(3), 8),
            step(StepKind::Move, gp(1), gp(0), 8),
            step(StepKind::Restore, gp(3), gp(1), 8),
            step(StepKind::Move, gp(2), gp(3), 8),
        ]
    );
    assert_simultaneous(&copies, &scratch_of(&[], &[]), &planned);

    let banks = [
        parallel(gp(0), gp(1), 8),
        parallel(gp(1), gp(0), 8),
        parallel(fp(0), fp(1), 16),
        parallel(fp(1), fp(0), 16),
    ];
    let both = scratch_of(&[gp(5)], &[fp(6)]);
    let planned = plan_shuffle(&banks, &both).unwrap();
    assert_eq!(planned.steps[0], step(StepKind::Save, gp(0), gp(5), 8));
    assert_eq!(planned.steps[3], step(StepKind::Save, fp(0), fp(6), 16));
    assert!(
        planned
            .steps
            .iter()
            .take(3)
            .all(|move_step| move_step.src.bank() == Bank::Gp)
    );
    assert!(
        planned
            .steps
            .iter()
            .skip(3)
            .all(|move_step| move_step.src.bank() == Bank::Fp)
    );
    assert_simultaneous(&banks, &both, &planned);

    let err = plan_shuffle(&copies[..2], &scratch_of(&[], &[fp(0)])).unwrap_err();
    assert_eq!(err, ShuffleError::NeedScratch { bank: Bank::Gp });
    assert!(err.to_string().contains("scratch"));
    assert!(std::error::Error::source(&err).is_none());
}

#[test]
fn random_parallel_copies_match_simultaneous_moves() {
    // Fixed seed. Each trial uses at most five registers and one scratch.
    const TRIALS: u32 = 24;
    const MAX_REGS: u32 = 5;
    let mut rng = 0x5A17_5A17_u64;
    let mut next = || {
        rng ^= rng << 7;
        rng ^= rng >> 9;
        rng ^= rng << 8;
        rng
    };
    for trial in 0..TRIALS {
        let regs = 1 + (next() % u64::from(MAX_REGS)) as u32;
        let mut order: Vec<u32> = (0..regs).collect();
        for index in (1..regs).rev() {
            let swap_with = (next() % u64::from(index + 1)) as u32;
            order.swap(index as usize, swap_with as usize);
        }
        let mut copies = Vec::new();
        if trial % 2 == 0 {
            for src in 0..regs {
                copies.push(parallel(gp(src), gp(order[src as usize]), 8));
            }
        } else {
            let destinations = 1 + (next() % u64::from(regs)) as u32;
            for &dst in order.iter().take(destinations as usize) {
                let src = (next() % u64::from(regs)) as u32;
                copies.push(parallel(gp(src), gp(dst), 8));
            }
        }
        let scratch = scratch_of(&[gp(regs)], &[]);
        let planned = plan_shuffle(&copies, &scratch).unwrap();
        assert!(copies.len() <= 5);
        assert_simultaneous(&copies, &scratch, &planned);
        for move_step in &planned.steps {
            if move_step.kind != StepKind::Move {
                let scratch_reg = ShuffleLoc::reg(gp(regs));
                assert!(move_step.src == scratch_reg || move_step.dst == scratch_reg);
            }
        }
    }
}

#[test]
fn shuffle_rejects_crossed_banks_and_unusable_widths() {
    let mismatch = [parallel(gp(0), fp(0), 8)];
    assert!(matches!(
        plan_shuffle(&mismatch, &ShuffleScratch::default()).unwrap_err(),
        ShuffleError::BankMismatch { src, dst }
            if src == ShuffleLoc::reg(gp(0)) && dst == ShuffleLoc::reg(fp(0))
    ));
    assert!(matches!(
        plan_shuffle(&[parallel(gp(0), gp(1), 16)], &ShuffleScratch::default()).unwrap_err(),
        ShuffleError::Width { bytes: 16, .. }
    ));
    assert!(matches!(
        plan_shuffle(&[parallel(gp(0), gp(0), 0)], &ShuffleScratch::default()).unwrap_err(),
        ShuffleError::Width { bytes: 0, .. }
    ));
    assert!(matches!(
        plan_shuffle(
            &[parallel(gp(0), gp(1), 8), parallel(gp(2), gp(1), 8)],
            &ShuffleScratch::default()
        )
        .unwrap_err(),
        ShuffleError::DuplicateDestination { loc } if loc == ShuffleLoc::reg(gp(1))
    ));
    assert!(matches!(
        plan_shuffle(
            &[parallel(gp(MAX_TMP_INDEX + 1), gp(0), 8)],
            &ShuffleScratch::default()
        )
        .unwrap_err(),
        ShuffleError::TmpIndex { .. }
    ));
    assert!(matches!(
        plan_shuffle(&[], &scratch_of(&[fp(0)], &[])).unwrap_err(),
        ShuffleError::ScratchBank { tmp } if tmp == fp(0)
    ));
    assert!(matches!(
        plan_shuffle(&[], &scratch_of(&[gp(0), gp(0)], &[])).unwrap_err(),
        ShuffleError::DuplicateScratch { tmp } if tmp == gp(0)
    ));

    let mut many = Vec::new();
    for index in 0..=MAX_SCRATCHES as u32 {
        many.push(gp(index));
    }
    assert!(matches!(
        plan_shuffle(&[], &scratch_of(&many, &[])).unwrap_err(),
        ShuffleError::ScratchLimit { count, .. } if count == MAX_SCRATCHES + 1
    ));

    let mut copies = Vec::new();
    for index in 0..=MAX_SHUFFLE_COPIES as u32 {
        copies.push(parallel(gp(index), gp(index), 8));
    }
    assert!(matches!(
        plan_shuffle(&copies, &ShuffleScratch::default()).unwrap_err(),
        ShuffleError::CopyLimit { count } if count == MAX_SHUFFLE_COPIES + 1
    ));

    let kept = plan_shuffle(&[parallel(gp(3), gp(3), 8)], &ShuffleScratch::default()).unwrap();
    assert!(kept.steps.is_empty());
}

#[test]
fn stack_slots_move_through_one_scratch() {
    let reload = [slots(gp_slot(0), ShuffleLoc::reg(gp(1)), 8)];
    let none = scratch_of(&[], &[]);
    let planned = plan_shuffle(&reload, &none).unwrap();
    assert_eq!(
        planned.steps,
        vec![loc_step(
            StepKind::Move,
            gp_slot(0),
            ShuffleLoc::reg(gp(1)),
            8
        )]
    );
    assert_simultaneous(&reload, &none, &planned);

    let spill = [slots(ShuffleLoc::reg(gp(0)), gp_slot(1), 4)];
    let planned = plan_shuffle(&spill, &none).unwrap();
    assert_eq!(
        planned.steps,
        vec![loc_step(
            StepKind::Move,
            ShuffleLoc::reg(gp(0)),
            gp_slot(1),
            4
        )]
    );
    assert_simultaneous(&spill, &none, &planned);

    let across = [slots(gp_slot(0), gp_slot(1), 8)];
    let saved = scratch_of(&[gp(5)], &[]);
    let planned = plan_shuffle(&across, &saved).unwrap();
    assert_eq!(
        planned.steps,
        vec![
            loc_step(StepKind::Move, gp_slot(0), ShuffleLoc::reg(gp(5)), 8),
            loc_step(StepKind::Move, ShuffleLoc::reg(gp(5)), gp_slot(1), 8),
        ]
    );
    assert_simultaneous(&across, &saved, &planned);

    let chain = [
        slots(gp_slot(0), gp_slot(1), 4),
        slots(gp_slot(1), gp_slot(2), 8),
    ];
    let planned = plan_shuffle(&chain, &saved).unwrap();
    assert_eq!(
        planned.steps,
        vec![
            loc_step(StepKind::Move, gp_slot(1), ShuffleLoc::reg(gp(5)), 8),
            loc_step(StepKind::Move, ShuffleLoc::reg(gp(5)), gp_slot(2), 8),
            loc_step(StepKind::Move, gp_slot(0), ShuffleLoc::reg(gp(5)), 4),
            loc_step(StepKind::Move, ShuffleLoc::reg(gp(5)), gp_slot(1), 4),
        ]
    );
    assert_simultaneous(&chain, &saved, &planned);

    let disjoint = [
        slots(gp_slot(0), gp_slot(1), 8),
        slots(gp_slot(2), gp_slot(3), 8),
    ];
    let planned = plan_shuffle(&disjoint, &saved).unwrap();
    assert_eq!(
        planned.steps,
        vec![
            loc_step(StepKind::Move, gp_slot(2), ShuffleLoc::reg(gp(5)), 8),
            loc_step(StepKind::Move, ShuffleLoc::reg(gp(5)), gp_slot(3), 8),
            loc_step(StepKind::Move, gp_slot(0), ShuffleLoc::reg(gp(5)), 8),
            loc_step(StepKind::Move, ShuffleLoc::reg(gp(5)), gp_slot(1), 8),
        ]
    );
    assert_simultaneous(&disjoint, &saved, &planned);

    // The register chain runs after the stack copy, so its destination can
    // carry the stack copy when the caller passed no scratch.
    let donated = [slots(gp_slot(0), gp_slot(1), 8), parallel(gp(0), gp(1), 8)];
    let planned = plan_shuffle(&donated, &none).unwrap();
    assert_eq!(
        planned.steps,
        vec![
            loc_step(StepKind::Move, gp_slot(0), ShuffleLoc::reg(gp(1)), 8),
            loc_step(StepKind::Move, ShuffleLoc::reg(gp(1)), gp_slot(1), 8),
            step(StepKind::Move, gp(0), gp(1), 8),
        ]
    );
    assert_simultaneous(&donated, &none, &planned);

    let skipped = [parallel(gp(0), gp(1), 8), slots(gp_slot(0), gp_slot(1), 8)];
    let mentioned = scratch_of(&[gp(0), gp(5)], &[]);
    let planned = plan_shuffle(&skipped, &mentioned).unwrap();
    assert_eq!(
        planned.steps,
        vec![
            loc_step(StepKind::Move, gp_slot(0), ShuffleLoc::reg(gp(5)), 8),
            loc_step(StepKind::Move, ShuffleLoc::reg(gp(5)), gp_slot(1), 8),
            step(StepKind::Move, gp(0), gp(1), 8),
        ]
    );
    assert_simultaneous(&skipped, &mentioned, &planned);

    let banks = [
        slots(gp_slot(0), gp_slot(1), 8),
        slots(fp_slot(0), fp_slot(1), 16),
    ];
    let both = scratch_of(&[gp(4)], &[fp(7)]);
    let planned = plan_shuffle(&banks, &both).unwrap();
    assert_eq!(
        planned.steps,
        vec![
            loc_step(StepKind::Move, gp_slot(0), ShuffleLoc::reg(gp(4)), 8),
            loc_step(StepKind::Move, ShuffleLoc::reg(gp(4)), gp_slot(1), 8),
            loc_step(StepKind::Move, fp_slot(0), ShuffleLoc::reg(fp(7)), 16),
            loc_step(StepKind::Move, ShuffleLoc::reg(fp(7)), fp_slot(1), 16),
        ]
    );
    assert_simultaneous(&banks, &both, &planned);
}

#[test]
fn stack_cycles_keep_a_second_scratch() {
    let none = scratch_of(&[], &[]);
    let swapped = [
        slots(gp_slot(0), gp_slot(1), 8),
        slots(gp_slot(1), gp_slot(0), 8),
    ];
    let saved = scratch_of(&[gp(5), gp(6)], &[]);
    let planned = plan_shuffle(&swapped, &saved).unwrap();
    assert_eq!(
        planned.steps,
        vec![
            loc_step(StepKind::Save, gp_slot(0), ShuffleLoc::reg(gp(5)), 8),
            loc_step(StepKind::Move, gp_slot(1), ShuffleLoc::reg(gp(6)), 8),
            loc_step(StepKind::Move, ShuffleLoc::reg(gp(6)), gp_slot(0), 8),
            loc_step(StepKind::Restore, ShuffleLoc::reg(gp(5)), gp_slot(1), 8),
        ]
    );
    assert_simultaneous(&swapped, &saved, &planned);

    let mixed = [
        slots(ShuffleLoc::reg(gp(0)), gp_slot(1), 4),
        slots(gp_slot(1), ShuffleLoc::reg(gp(0)), 8),
    ];
    let one = scratch_of(&[gp(5)], &[]);
    let planned = plan_shuffle(&mixed, &one).unwrap();
    assert_eq!(
        planned.steps,
        vec![
            loc_step(
                StepKind::Save,
                ShuffleLoc::reg(gp(0)),
                ShuffleLoc::reg(gp(5)),
                4
            ),
            loc_step(StepKind::Move, gp_slot(1), ShuffleLoc::reg(gp(0)), 8),
            loc_step(StepKind::Restore, ShuffleLoc::reg(gp(5)), gp_slot(1), 4),
        ]
    );
    assert_simultaneous(&mixed, &one, &planned);

    let triangle = [
        slots(gp_slot(0), gp_slot(1), 8),
        slots(gp_slot(1), gp_slot(2), 8),
        slots(gp_slot(2), gp_slot(0), 8),
    ];
    let two = scratch_of(&[gp(8), gp(9)], &[]);
    let planned = plan_shuffle(&triangle, &two).unwrap();
    assert_eq!(
        planned.steps,
        vec![
            loc_step(StepKind::Save, gp_slot(0), ShuffleLoc::reg(gp(8)), 8),
            loc_step(StepKind::Move, gp_slot(2), ShuffleLoc::reg(gp(9)), 8),
            loc_step(StepKind::Move, ShuffleLoc::reg(gp(9)), gp_slot(0), 8),
            loc_step(StepKind::Move, gp_slot(1), ShuffleLoc::reg(gp(9)), 8),
            loc_step(StepKind::Move, ShuffleLoc::reg(gp(9)), gp_slot(2), 8),
            loc_step(StepKind::Restore, ShuffleLoc::reg(gp(8)), gp_slot(1), 8),
        ]
    );
    assert_simultaneous(&triangle, &two, &planned);

    let through = [
        slots(ShuffleLoc::reg(gp(1)), gp_slot(2), 8),
        slots(gp_slot(2), gp_slot(0), 8),
        slots(gp_slot(0), ShuffleLoc::reg(gp(1)), 8),
    ];
    let planned = plan_shuffle(&through, &two).unwrap();
    assert_eq!(
        planned.steps,
        vec![
            loc_step(
                StepKind::Save,
                ShuffleLoc::reg(gp(1)),
                ShuffleLoc::reg(gp(8)),
                8
            ),
            loc_step(StepKind::Move, gp_slot(0), ShuffleLoc::reg(gp(1)), 8),
            loc_step(StepKind::Move, gp_slot(2), ShuffleLoc::reg(gp(9)), 8),
            loc_step(StepKind::Move, ShuffleLoc::reg(gp(9)), gp_slot(0), 8),
            loc_step(StepKind::Restore, ShuffleLoc::reg(gp(8)), gp_slot(2), 8),
        ]
    );
    assert_simultaneous(&through, &two, &planned);

    let fringe = [
        parallel(gp(0), gp(1), 8),
        parallel(gp(1), gp(0), 8),
        slots(ShuffleLoc::reg(gp(0)), gp_slot(2), 8),
    ];
    let planned = plan_shuffle(&fringe, &one).unwrap();
    assert_eq!(
        planned.steps,
        vec![
            loc_step(StepKind::Move, ShuffleLoc::reg(gp(0)), gp_slot(2), 8),
            step(StepKind::Save, gp(0), gp(5), 8),
            step(StepKind::Move, gp(1), gp(0), 8),
            step(StepKind::Restore, gp(5), gp(1), 8),
        ]
    );
    assert_simultaneous(&fringe, &one, &planned);

    let borrowed = [
        slots(gp_slot(0), gp_slot(1), 8),
        slots(gp_slot(1), gp_slot(0), 8),
        parallel(gp(2), gp(3), 8),
        parallel(gp(4), gp(5), 8),
    ];
    let planned = plan_shuffle(&borrowed, &none).unwrap();
    assert_eq!(
        planned.steps,
        vec![
            loc_step(StepKind::Save, gp_slot(0), ShuffleLoc::reg(gp(3)), 8),
            loc_step(StepKind::Move, gp_slot(1), ShuffleLoc::reg(gp(5)), 8),
            loc_step(StepKind::Move, ShuffleLoc::reg(gp(5)), gp_slot(0), 8),
            loc_step(StepKind::Restore, ShuffleLoc::reg(gp(3)), gp_slot(1), 8),
            step(StepKind::Move, gp(4), gp(5), 8),
            step(StepKind::Move, gp(2), gp(3), 8),
        ]
    );
    assert_simultaneous(&borrowed, &none, &planned);
}

#[test]
fn random_stack_copies_match_simultaneous_moves() {
    // Fixed seed. Each trial uses at most three slots, two registers, and
    // two scratch registers outside that set.
    const TRIALS: u32 = 12;
    let mut rng = 0xA17A_5107_u64;
    let mut next = || {
        rng ^= rng << 7;
        rng ^= rng >> 9;
        rng ^= rng << 8;
        rng
    };
    for trial in 0..TRIALS {
        let bank = if trial % 2 == 0 { Bank::Gp } else { Bank::Fp };
        let width = if bank == Bank::Gp { 8 } else { 16 };
        let slot_count = 1 + (next() % 3) as u32;
        let reg_count = (next() % 3) as u32;
        let mut locs = Vec::new();
        for index in 0..slot_count {
            locs.push(ShuffleLoc::slot(bank, index));
        }
        for index in 0..reg_count {
            let tmp = match bank {
                Bank::Gp => gp(index),
                Bank::Fp => fp(index),
            };
            locs.push(ShuffleLoc::reg(tmp));
        }
        let mut order: Vec<usize> = (0..locs.len()).collect();
        for index in (1..locs.len()).rev() {
            let swap_with = (next() % (index as u64 + 1)) as usize;
            order.swap(index, swap_with);
        }
        let copies: Vec<ParallelCopy> = order
            .into_iter()
            .enumerate()
            .map(|(src, dst)| slots(locs[src], locs[dst], width))
            .collect();
        let low = match bank {
            Bank::Gp => gp(reg_count),
            Bank::Fp => fp(reg_count),
        };
        let high = match bank {
            Bank::Gp => gp(reg_count + 1),
            Bank::Fp => fp(reg_count + 1),
        };
        let scratch = match bank {
            Bank::Gp => scratch_of(&[low, high], &[]),
            Bank::Fp => scratch_of(&[], &[low, high]),
        };
        let planned = plan_shuffle(&copies, &scratch).unwrap();
        assert!(copies.len() <= 5);
        assert_simultaneous(&copies, &scratch, &planned);
        for move_step in &planned.steps {
            assert_eq!(move_step.src.bank(), bank);
            assert_eq!(move_step.dst.bank(), bank);
        }
    }
}

#[test]
fn stack_shuffle_rejects_bad_slots_and_missing_scratches() {
    assert!(matches!(
        plan_shuffle(
            &[slots(ShuffleLoc::reg(gp(0)), fp_slot(0), 8)],
            &ShuffleScratch::default()
        )
        .unwrap_err(),
        ShuffleError::BankMismatch { src, dst }
            if src == ShuffleLoc::reg(gp(0)) && dst == fp_slot(0)
    ));
    assert!(matches!(
        plan_shuffle(
            &[slots(gp_slot(0), fp_slot(1), 8)],
            &ShuffleScratch::default()
        )
        .unwrap_err(),
        ShuffleError::BankMismatch { .. }
    ));
    assert!(matches!(
        plan_shuffle(
            &[slots(gp_slot(0), gp_slot(1), 16)],
            &ShuffleScratch::default()
        )
        .unwrap_err(),
        ShuffleError::Width { bytes: 16, .. }
    ));
    assert!(matches!(
        plan_shuffle(
            &[slots(gp_slot(0), gp_slot(1), 8), slots(gp_slot(2), gp_slot(1), 8)],
            &ShuffleScratch::default()
        )
        .unwrap_err(),
        ShuffleError::DuplicateDestination { loc } if loc == gp_slot(1)
    ));
    assert!(matches!(
        plan_shuffle(
            &[slots(gp_slot(MAX_TMP_INDEX + 1), gp_slot(0), 8)],
            &ShuffleScratch::default()
        )
        .unwrap_err(),
        ShuffleError::SlotIndex { .. }
    ));

    let across = [slots(gp_slot(0), gp_slot(1), 8)];
    let err = plan_shuffle(&across, &scratch_of(&[], &[fp(0)])).unwrap_err();
    assert_eq!(err, ShuffleError::NeedScratch { bank: Bank::Gp });
    assert!(err.to_string().contains("scratch"));
    assert!(std::error::Error::source(&err).is_none());

    let swapped = [
        slots(gp_slot(0), gp_slot(1), 8),
        slots(gp_slot(1), gp_slot(0), 8),
    ];
    assert_eq!(
        plan_shuffle(&swapped, &scratch_of(&[gp(5)], &[])).unwrap_err(),
        ShuffleError::NeedScratch { bank: Bank::Gp }
    );
    assert_eq!(
        plan_shuffle(&swapped, &scratch_of(&[], &[fp(1), fp(2)])).unwrap_err(),
        ShuffleError::NeedScratch { bank: Bank::Gp }
    );

    let kept = plan_shuffle(
        &[slots(gp_slot(4), gp_slot(4), 8)],
        &ShuffleScratch::default(),
    )
    .unwrap();
    assert!(kept.steps.is_empty());
}

fn budget(palette: &[u32], precolored: &[(Tmp, u32)], widths: &[(Tmp, u32)]) -> BankBudget {
    BankBudget {
        palette: palette.to_vec(),
        precolored: precolored.iter().copied().collect(),
        widths: widths.iter().copied().collect(),
    }
}

#[test]
fn allocation_plans_a_loop_spill_and_a_coalesced_move() {
    let carried = gp(0);
    let other = gp(1);
    let copied = gp(2);
    let alias = gp(3);
    let scratch = gp(4);
    let spilled_fp = fp(0);
    // The exit is a successor of the loop, so the move is not live with the
    // values that already fill the one GP register.
    let procedure = code([
        block([op(carried, Role::Use), op(other, Role::Use)], [1]),
        block([op(carried, Role::Def), op(other, Role::Def)], [0, 2]),
        block(
            [
                op(copied, Role::Def),
                Inst::coalescable_move(copied, alias),
                op(alias, Role::Use),
                op(scratch, Role::Scratch),
                op(spilled_fp, Role::Use),
            ],
            [],
        ),
    ]);
    let options = AllocateOptions {
        gp: budget(
            &[4],
            &[(carried, 4), (scratch, 7)],
            &[(carried, 4), (other, 8), (copied, 8)],
        ),
        fp: budget(&[], &[], &[(spilled_fp, 16)]),
        ..AllocateOptions::default()
    };
    let plan = allocate(&procedure, &options).unwrap();
    assert_eq!(allocate(&procedure, &options).unwrap(), plan);
    for storage in [Storage::Sparse, Storage::Dense] {
        let forced = AllocateOptions {
            storage,
            ..options.clone()
        };
        assert_eq!(allocate(&procedure, &forced).unwrap(), plan);
    }

    let gp_colors = ColorOptions {
        bank: Bank::Gp,
        palette: options.gp.palette.clone(),
        precolored: options.gp.precolored.clone(),
        ..ColorOptions::default()
    };
    let colored = color(&procedure, &gp_colors).unwrap();
    assert_eq!(plan.gp.coloring, colored);
    assert_eq!(plan.gp.coloring.register(carried), Some(4));
    assert_eq!(plan.gp.coloring.register(scratch), Some(7));
    assert_eq!(plan.gp.coloring.register(copied), Some(4));
    assert_eq!(plan.gp.coloring.register(alias), Some(4));
    assert_eq!(plan.gp.coloring.spills, set(&[other]));
    assert!(!plan.gp.coloring.spilled(carried));
    assert!(!plan.gp.coloring.spilled(scratch));

    let mut specs = BTreeMap::new();
    specs.insert(other, spill_slot_size(8).unwrap());
    let gp_frame = assign_spills(
        &procedure,
        &colored,
        &SpillOptions {
            specs,
            ..SpillOptions::default()
        },
    )
    .unwrap();
    assert_eq!(plan.gp.frame, gp_frame);
    assert_eq!(
        plan.gp.spills,
        plan_spill_fills(&procedure, &gp_frame).unwrap()
    );
    assert_eq!(plan.gp.frame.frame_size, 16);
    assert_eq!(plan.gp.frame.slot(other).unwrap().offset_from_fp, -8);
    assert_eq!(plan.gp.frame.slot(other).unwrap().byte_size, 8);
    assert_eq!(plan.gp.spills.fixups.len(), 2);
    assert_eq!(
        (
            plan.gp.spills.fixups[0].kind,
            plan.gp.spills.fixups[0].tmp,
            plan.gp.spills.fixups[0].block,
            plan.gp.spills.fixups[0].inst,
            plan.gp.spills.fixups[0].role,
            plan.gp.spills.fixups[0].timing,
            plan.gp.spills.fixups[0].byte_size,
            plan.gp.spills.fixups[0].offset_from_fp,
        ),
        (
            FixKind::Fill,
            other,
            0,
            1,
            Role::Use,
            Timing::OnlyEarly,
            8,
            -8,
        )
    );
    assert_eq!(
        (
            plan.gp.spills.fixups[1].kind,
            plan.gp.spills.fixups[1].block,
            plan.gp.spills.fixups[1].inst,
            plan.gp.spills.fixups[1].role,
            plan.gp.spills.fixups[1].timing,
        ),
        (FixKind::Spill, 1, 1, Role::Def, Timing::OnlyLate)
    );
    assert!(plan.gp.spills.fixups.iter().all(|fixup| {
        fixup.tmp == other && fixup.role != Role::Scratch && fixup.byte_size == 8
    }));

    let fp_colors = ColorOptions {
        bank: Bank::Fp,
        ..ColorOptions::default()
    };
    assert_eq!(plan.fp.coloring, color(&procedure, &fp_colors).unwrap());
    assert_eq!(plan.fp.coloring.spills, set(&[spilled_fp]));
    let gp_slot = plan.gp.frame.slot(other).unwrap();
    let mut fp_specs = BTreeMap::new();
    fp_specs.insert(spilled_fp, spill_slot_size(16).unwrap());
    let fp_frame = assign_spills(
        &procedure,
        &plan.fp.coloring,
        &SpillOptions {
            specs: fp_specs,
            pinned: vec![PinnedSlot {
                byte_size: gp_slot.byte_size,
                alignment: gp_slot.alignment,
                offset_from_fp: gp_slot.offset_from_fp,
            }],
            ..SpillOptions::default()
        },
    )
    .unwrap();
    assert_eq!(plan.fp.frame, fp_frame);
    assert_eq!(
        plan.fp.spills,
        plan_spill_fills(&procedure, &fp_frame).unwrap()
    );
    assert_eq!(plan.fp.frame.frame_size, 32);
    assert_eq!(plan.frame_size, 32);
    let fp_slot = plan.fp.frame.slot(spilled_fp).unwrap();
    assert_eq!(fp_slot.offset_from_fp, -32);
    assert_eq!(fp_slot.byte_size, 16);
    assert!(fp_slot.offset_from_fp + i64::from(fp_slot.byte_size) <= gp_slot.offset_from_fp);
    assert_eq!(plan.fp.spills.fixups.len(), 1);
    assert_eq!(
        (
            plan.fp.spills.fixups[0].kind,
            plan.fp.spills.fixups[0].tmp,
            plan.fp.spills.fixups[0].block,
            plan.fp.spills.fixups[0].inst,
            plan.fp.spills.fixups[0].role,
            plan.fp.spills.fixups[0].timing,
            plan.fp.spills.fixups[0].byte_size,
            plan.fp.spills.fixups[0].offset_from_fp,
        ),
        (
            FixKind::Fill,
            spilled_fp,
            2,
            4,
            Role::Use,
            Timing::OnlyEarly,
            16,
            -32,
        )
    );

    let src = gp(8);
    let dst = gp(9);
    let moved = code([block(
        [
            op(src, Role::Def),
            Inst::coalescable_move(src, dst),
            op(dst, Role::Use),
        ],
        [],
    )]);
    let shared = allocate(
        &moved,
        &AllocateOptions {
            gp: budget(&[], &[], &[(src, 8), (dst, 8)]),
            ..AllocateOptions::default()
        },
    )
    .unwrap();
    assert_eq!(shared.gp.coloring.spills, set(&[src, dst]));
    assert_eq!(shared.gp.frame.slot(src).unwrap().offset_from_fp, -8);
    assert_eq!(shared.gp.frame.slot(dst).unwrap().offset_from_fp, -8);
    assert_eq!(shared.gp.frame.frame_size, 16);
    assert_eq!(shared.frame_size, 16);
    assert_eq!(shared.gp.spills.fixups.len(), 4);
    assert_eq!(shared.gp.spills.fixups[0].kind, FixKind::Spill);
    assert_eq!(shared.gp.spills.fixups[1].kind, FixKind::Fill);
    assert_eq!(shared.gp.spills.fixups[1].tmp, src);
    assert_eq!(shared.gp.spills.fixups[2].kind, FixKind::Spill);
    assert_eq!(shared.gp.spills.fixups[2].tmp, dst);
    assert_eq!(shared.gp.spills.fixups[3].kind, FixKind::Fill);

    let reserved = allocate(
        &code([block([op(gp(0), Role::Def), op(gp(0), Role::Use)], [])]),
        &AllocateOptions {
            gp: budget(&[1], &[], &[(gp(0), 8)]),
            pinned: vec![PinnedSlot {
                byte_size: 8,
                alignment: 8,
                offset_from_fp: -40,
            }],
            ..AllocateOptions::default()
        },
    )
    .unwrap();
    assert!(reserved.gp.coloring.spills.is_empty());
    assert!(reserved.gp.frame.slots.is_empty());
    assert_eq!(reserved.gp.frame.frame_size, 48);
    assert_eq!(reserved.fp.frame.frame_size, 48);
    assert_eq!(reserved.frame_size, 48);

    let mut kept_scratch = BTreeMap::new();
    kept_scratch.insert(gp(3), 7);
    let colored_scratch = allocate(
        &code([block([op(gp(3), Role::Scratch)], [])]),
        &AllocateOptions {
            gp: BankBudget {
                precolored: kept_scratch,
                ..BankBudget::default()
            },
            ..AllocateOptions::default()
        },
    )
    .unwrap();
    assert_eq!(colored_scratch.gp.coloring.register(gp(3)), Some(7));
    assert!(colored_scratch.gp.spills.fixups.is_empty());
    assert_eq!(colored_scratch.frame_size, 0);
}

#[test]
fn allocation_rejects_a_spilled_scratch_and_a_bad_width() {
    let scratch_only = code([block([op(gp(3), Role::Scratch)], [])]);
    let spilled_scratch = allocate(&scratch_only, &AllocateOptions::default()).unwrap_err();
    assert_eq!(
        spilled_scratch,
        AllocateError::ScratchSpilled { tmp: gp(3) }
    );
    assert!(spilled_scratch.to_string().contains("scratch"));
    assert!(std::error::Error::source(&spilled_scratch).is_none());

    let carried = gp(0);
    let other = gp(1);
    let looping = code([
        block([op(carried, Role::Use), op(other, Role::Use)], [1]),
        block([op(carried, Role::Def), op(other, Role::Def)], [0]),
    ]);
    let missing = allocate(
        &looping,
        &AllocateOptions {
            gp: budget(&[4], &[], &[]),
            ..AllocateOptions::default()
        },
    )
    .unwrap_err();
    assert_eq!(missing, AllocateError::MissingWidth { tmp: other });
    assert!(missing.to_string().contains("gp1"));
    assert!(std::error::Error::source(&missing).is_none());

    let narrow = allocate(
        &looping,
        &AllocateOptions {
            gp: budget(&[4], &[], &[(other, 0)]),
            ..AllocateOptions::default()
        },
    )
    .unwrap_err();
    assert_eq!(narrow, AllocateError::Spill(SpillError::Width { bytes: 0 }));
    assert!(std::error::Error::source(&narrow).is_some());

    let mut pinned = BTreeMap::new();
    pinned.insert(carried, 4);
    pinned.insert(other, 4);
    let conflict = allocate(
        &code([block([op(carried, Role::Use), op(other, Role::Use)], [])]),
        &AllocateOptions {
            gp: BankBudget {
                palette: vec![4, 9],
                precolored: pinned,
                ..BankBudget::default()
            },
            ..AllocateOptions::default()
        },
    )
    .unwrap_err();
    assert_eq!(
        conflict,
        AllocateError::Color(ColorError::PrecoloredConflict {
            left: carried,
            right: other,
            register: 4,
        })
    );
    assert!(conflict.to_string().contains("gp0"));
    assert!(conflict.to_string().contains("gp1"));
    assert!(std::error::Error::source(&conflict).is_some());
}

fn vacant(bank: Bank) -> BankAllocation {
    BankAllocation {
        coloring: Coloring {
            bank,
            assignment: BTreeMap::new(),
            spills: BTreeSet::new(),
        },
        frame: Frame {
            bank,
            slots: BTreeMap::new(),
            pinned: Vec::new(),
            locked: Vec::new(),
            frame_size: 0,
        },
        spills: SpillPlan {
            bank,
            fixups: Vec::new(),
        },
    }
}

#[test]
fn locked_slots_steer_spill_colors() {
    let src = gp(8);
    let dst = gp(9);
    let moved = code([block(
        [
            op(src, Role::Def),
            Inst::coalescable_move(src, dst),
            op(dst, Role::Use),
        ],
        [],
    )]);
    let shared_options = AllocateOptions {
        gp: budget(&[], &[], &[(src, 8), (dst, 8)]),
        locked: vec![LockedSlot {
            byte_size: 16,
            alignment: 16,
        }],
        ..AllocateOptions::default()
    };
    let shared = allocate(&moved, &shared_options).unwrap();
    verify_allocation(&moved, &shared_options, &shared).unwrap();
    assert_eq!(shared.gp.frame.locked[0].offset_from_fp, -16);
    assert_eq!(shared.gp.frame.slot(src).unwrap().offset_from_fp, -24);
    assert_eq!(shared.gp.frame.slot(dst).unwrap().offset_from_fp, -24);
    assert_eq!(shared.frame_size, 32);
    assert!(shared.fp.frame.locked.is_empty());

    let spilled_gp = gp(0);
    let spilled_fp = fp(0);
    let both = code([block(
        [
            op(spilled_gp, Role::Def),
            op(spilled_gp, Role::Use),
            op(spilled_fp, Role::Def),
            op(spilled_fp, Role::Use),
        ],
        [],
    )]);
    let both_options = AllocateOptions {
        gp: budget(&[], &[], &[(spilled_gp, 8)]),
        fp: budget(&[], &[], &[(spilled_fp, 16)]),
        locked: vec![LockedSlot {
            byte_size: 16,
            alignment: 16,
        }],
        ..AllocateOptions::default()
    };
    let banks = allocate(&both, &both_options).unwrap();
    verify_allocation(&both, &both_options, &banks).unwrap();
    assert_eq!(banks.gp.frame.locked[0].offset_from_fp, -16);
    assert_eq!(banks.gp.frame.slot(spilled_gp).unwrap().offset_from_fp, -24);
    assert_eq!(banks.fp.frame.slot(spilled_fp).unwrap().offset_from_fp, -48);
    assert_eq!(banks.frame_size, 48);

    let ordinary = gp(0);
    let rsp_options = AllocateOptions {
        gp: budget(&[4], &[], &[]),
        locked: vec![LockedSlot {
            byte_size: 8,
            alignment: 8,
        }],
        ..AllocateOptions::default()
    };
    let rsp_code = code([block([op(ordinary, Role::Use)], [])]);
    let colored = allocate(&rsp_code, &rsp_options).unwrap();
    verify_allocation(&rsp_code, &rsp_options, &colored).unwrap();
    assert_eq!(colored.gp.coloring.register(ordinary), Some(4));
    assert!(colored.gp.coloring.spills.is_empty());
    assert_eq!(colored.gp.frame.locked[0].offset_from_fp, -8);

    let bad = allocate(
        &code([block([], [])]),
        &AllocateOptions {
            locked: vec![LockedSlot {
                byte_size: 8,
                alignment: 3,
            }],
            ..AllocateOptions::default()
        },
    )
    .unwrap_err();
    assert_eq!(
        bad,
        AllocateError::Spill(SpillError::LockedAlignment {
            index: 0,
            alignment: 3,
        })
    );
    assert!(std::error::Error::source(&bad).is_some());

    let mut overlapped = shared.clone();
    overlapped
        .gp
        .frame
        .slots
        .get_mut(&src)
        .unwrap()
        .offset_from_fp = -16;
    assert_eq!(
        verify_allocation(&moved, &shared_options, &overlapped).unwrap_err(),
        AllocationFault::Alias {
            bank: Bank::Gp,
            tmp: src,
        }
    );

    let mut tilted = shared.clone();
    tilted.gp.frame.locked[0].offset_from_fp = -24;
    assert_eq!(
        verify_allocation(&moved, &shared_options, &tilted).unwrap_err(),
        AllocationFault::Frame { bank: None }
    );

    let mut stacked = shared.clone();
    stacked.gp.frame.locked.push(PinnedSlot {
        byte_size: 8,
        alignment: 8,
        offset_from_fp: -16,
    });
    assert_eq!(
        verify_allocation(&moved, &shared_options, &stacked).unwrap_err(),
        AllocationFault::Frame { bank: None }
    );

    let wide_options = AllocateOptions {
        locked: vec![LockedSlot {
            byte_size: 32,
            alignment: 16,
        }],
        ..AllocateOptions::default()
    };
    let wide_code = code([block([], [])]);
    let mut shortened = allocate(&wide_code, &wide_options).unwrap();
    assert_eq!(shortened.gp.frame.locked[0].offset_from_fp, -32);
    assert_eq!(shortened.frame_size, 32);
    shortened.gp.frame.frame_size = 16;
    assert_eq!(
        verify_allocation(&wide_code, &wide_options, &shortened).unwrap_err(),
        AllocationFault::Frame {
            bank: Some(Bank::Gp),
        }
    );
}

#[test]
fn verifier_accepts_colored_spilled_and_aliased_plans() {
    let carried = gp(0);
    let other = gp(1);
    let copied = gp(2);
    let alias = gp(3);
    let scratch = gp(4);
    let spilled_fp = fp(0);
    let procedure = code([
        block([op(carried, Role::Use), op(other, Role::Use)], [1]),
        block([op(carried, Role::Def), op(other, Role::Def)], [0, 2]),
        block(
            [
                op(copied, Role::Def),
                Inst::coalescable_move(copied, alias),
                op(alias, Role::Use),
                op(scratch, Role::Scratch),
                op(spilled_fp, Role::Use),
            ],
            [],
        ),
    ]);
    let options = AllocateOptions {
        gp: budget(
            &[4],
            &[(carried, 4), (scratch, 7)],
            &[(carried, 4), (other, 8), (copied, 8)],
        ),
        fp: budget(&[], &[], &[(spilled_fp, 16)]),
        ..AllocateOptions::default()
    };
    let plan = allocate(&procedure, &options).unwrap();
    verify_allocation(&procedure, &options, &plan).unwrap();
    assert_eq!(verify_allocation(&procedure, &options, &plan), Ok(()));
    for storage in [Storage::Sparse, Storage::Dense] {
        let forced = AllocateOptions {
            storage,
            ..options.clone()
        };
        let forced_plan = allocate(&procedure, &forced).unwrap();
        assert_eq!(forced_plan, plan);
        verify_allocation(&procedure, &forced, &plan).unwrap();
    }
    assert_eq!(plan.gp.coloring.register(copied), Some(4));
    assert_eq!(plan.gp.coloring.register(alias), Some(4));
    assert_eq!(plan.gp.frame.slot(other).unwrap().offset_from_fp, -8);
    assert_eq!(plan.fp.frame.slot(spilled_fp).unwrap().offset_from_fp, -32);

    let src = gp(8);
    let dst = gp(9);
    let moved = code([block(
        [
            op(src, Role::Def),
            Inst::coalescable_move(src, dst),
            op(dst, Role::Use),
        ],
        [],
    )]);
    let shared_options = AllocateOptions {
        gp: budget(&[], &[], &[(src, 8), (dst, 8)]),
        ..AllocateOptions::default()
    };
    let shared = allocate(&moved, &shared_options).unwrap();
    assert_eq!(shared.gp.frame.slot(src).unwrap().offset_from_fp, -8);
    assert_eq!(shared.gp.frame.slot(dst).unwrap().offset_from_fp, -8);
    verify_allocation(&moved, &shared_options, &shared).unwrap();

    let clique_options = AllocateOptions {
        gp: budget(&[1], &[], &[(gp(0), 8), (gp(1), 8), (gp(2), 8)]),
        ..AllocateOptions::default()
    };
    let clique = code([block(
        [
            op(gp(0), Role::Use),
            op(gp(1), Role::Use),
            op(gp(2), Role::Use),
        ],
        [],
    )]);
    let pressured = allocate(&clique, &clique_options).unwrap();
    assert_ne!(
        pressured.gp.frame.slot(gp(1)).unwrap().offset_from_fp,
        pressured.gp.frame.slot(gp(2)).unwrap().offset_from_fp
    );
    verify_allocation(&clique, &clique_options, &pressured).unwrap();
}

#[test]
fn verifier_rejects_corrupted_allocations() {
    let carried = gp(0);
    let other = gp(1);
    let copied = gp(2);
    let alias = gp(3);
    let scratch = gp(4);
    let spilled_fp = fp(0);
    let procedure = code([
        block([op(carried, Role::Use), op(other, Role::Use)], [1]),
        block([op(carried, Role::Def), op(other, Role::Def)], [0, 2]),
        block(
            [
                op(copied, Role::Def),
                Inst::coalescable_move(copied, alias),
                op(alias, Role::Use),
                op(scratch, Role::Scratch),
                op(spilled_fp, Role::Use),
            ],
            [],
        ),
    ]);
    let options = AllocateOptions {
        gp: budget(
            &[4],
            &[(carried, 4), (scratch, 7)],
            &[(carried, 4), (other, 8), (copied, 8)],
        ),
        fp: budget(&[], &[], &[(spilled_fp, 16)]),
        ..AllocateOptions::default()
    };
    let plan = allocate(&procedure, &options).unwrap();

    let mut conflict = plan.clone();
    conflict.gp.coloring.spills.remove(&other);
    conflict.gp.coloring.assignment.insert(other, 4);
    conflict.gp.frame.slots.remove(&other);
    conflict.gp.spills.fixups.retain(|fixup| fixup.tmp != other);
    let err = verify_allocation(&procedure, &options, &conflict).unwrap_err();
    assert_eq!(
        err,
        AllocationFault::ColorConflict {
            left: carried,
            right: other,
            register: 4,
        }
    );
    assert!(err.to_string().contains("gp0"));
    assert!(err.to_string().contains("gp1"));
    assert!(std::error::Error::source(&err).is_none());

    let mut painted = plan.clone();
    painted.gp.coloring.assignment.insert(carried, 5);
    assert_eq!(
        verify_allocation(&procedure, &options, &painted).unwrap_err(),
        AllocationFault::Precolored {
            tmp: carried,
            register: 4,
        }
    );

    let mut crossed = plan.clone();
    crossed.gp.coloring.bank = Bank::Fp;
    assert_eq!(
        verify_allocation(&procedure, &options, &crossed).unwrap_err(),
        AllocationFault::Class {
            bank: Bank::Gp,
            tmp: None,
        }
    );

    let mut dropped = plan.clone();
    dropped.gp.coloring.assignment.remove(&copied);
    assert_eq!(
        verify_allocation(&procedure, &options, &dropped).unwrap_err(),
        AllocationFault::Missing { tmp: copied }
    );

    let mut shortened = plan.clone();
    shortened.gp.spills.fixups.pop();
    assert_eq!(
        verify_allocation(&procedure, &options, &shortened).unwrap_err(),
        AllocationFault::Spill { tmp: other }
    );

    let mut aliased = plan.clone();
    aliased
        .fp
        .frame
        .slots
        .get_mut(&spilled_fp)
        .unwrap()
        .offset_from_fp = -16;
    let err = verify_allocation(&procedure, &options, &aliased).unwrap_err();
    assert_eq!(
        err,
        AllocationFault::Alias {
            bank: Bank::Fp,
            tmp: spilled_fp,
        }
    );
    assert!(err.to_string().contains("alias"));

    let mut short_frame = plan.clone();
    short_frame.frame_size = 0;
    assert_eq!(
        verify_allocation(&procedure, &options, &short_frame).unwrap_err(),
        AllocationFault::Frame { bank: None }
    );

    let scratch_code = code([block([op(gp(1), Role::Scratch)], [])]);
    let scratch_options = AllocateOptions {
        gp: budget(&[3], &[], &[]),
        ..AllocateOptions::default()
    };
    let mut spilled_scratch = allocate(&scratch_code, &scratch_options).unwrap();
    spilled_scratch.gp.coloring.assignment.remove(&gp(1));
    spilled_scratch.gp.coloring.spills.insert(gp(1));
    spilled_scratch.gp.frame.slots.insert(
        gp(1),
        SpillSlot {
            byte_size: 8,
            alignment: 8,
            offset_from_fp: -8,
        },
    );
    assert_eq!(
        verify_allocation(&scratch_code, &scratch_options, &spilled_scratch).unwrap_err(),
        AllocationFault::Scratch { tmp: gp(1) }
    );

    let clique = code([block(
        [
            op(gp(0), Role::Use),
            op(gp(1), Role::Use),
            op(gp(2), Role::Use),
        ],
        [],
    )]);
    let clique_options = AllocateOptions {
        gp: budget(&[1], &[], &[(gp(0), 8), (gp(1), 8), (gp(2), 8)]),
        ..AllocateOptions::default()
    };
    let mut stacked = allocate(&clique, &clique_options).unwrap();
    let shared_offset = stacked.gp.frame.slot(gp(1)).unwrap().offset_from_fp;
    assert_ne!(
        shared_offset,
        stacked.gp.frame.slot(gp(2)).unwrap().offset_from_fp
    );
    stacked
        .gp
        .frame
        .slots
        .get_mut(&gp(2))
        .unwrap()
        .offset_from_fp = shared_offset;
    assert_eq!(
        verify_allocation(&clique, &clique_options, &stacked).unwrap_err(),
        AllocationFault::Alias {
            bank: Bank::Gp,
            tmp: gp(1),
        }
    );

    let mut inst = Inst::coalescable_move(gp(0), gp(1));
    inst.mentions.pop();
    let broken = code([block([inst], [])]);
    let empty = Allocation {
        gp: vacant(Bank::Gp),
        fp: vacant(Bank::Fp),
        frame_size: 0,
    };
    let err = verify_allocation(&broken, &AllocateOptions::default(), &empty).unwrap_err();
    assert!(matches!(
        err,
        AllocationFault::Interference(InterferenceError::CoalescableMove { block: 0, inst: 0 })
    ));
    assert!(err.to_string().contains("coalescable"));
    assert!(std::error::Error::source(&err).is_some());
}

fn pressure_code(spilled_role: Role) -> Code {
    let carried = gp(0);
    let hot = gp(1);
    let spilled = gp(2);
    let other = gp(3);
    let wide = fp(2);
    code([
        block(
            [
                op(carried, Role::Def),
                op(spilled, Role::Def),
                op(other, Role::Def),
                op(fp(0), Role::Def),
                op(wide, Role::Def),
            ],
            [1],
        ),
        block(
            [
                op(carried, Role::Use),
                op(hot, Role::Def),
                op(hot, Role::Use),
                op(fp(0), Role::Use),
                op(fp(1), Role::Def),
                op(fp(1), Role::Use),
            ],
            [2],
        ),
        block(
            [Inst::mentions([
                Mention::new(spilled, spilled_role),
                Mention::new(other, Role::Use),
                Mention::new(wide, Role::Use),
            ])],
            [],
        ),
    ])
}

fn pressure_options(gp_palette: &[u32], fp_palette: &[u32], width: u32) -> AllocateOptions {
    AllocateOptions {
        gp: budget(
            gp_palette,
            &[(gp(0), gp_palette[0]), (gp(1), gp_palette[1])],
            &[
                (gp(0), width),
                (gp(1), width),
                (gp(2), width),
                (gp(3), width),
            ],
        ),
        fp: budget(
            fp_palette,
            &[(fp(0), fp_palette[0]), (fp(1), fp_palette[1])],
            &[(fp(0), 16), (fp(1), 16), (fp(2), 16)],
        ),
        ..AllocateOptions::default()
    }
}

fn site(lowered: &SpillRewrite, block: u32, inst: u32) -> &InstSpill {
    lowered
        .insts
        .iter()
        .find(|site| site.block == block && site.inst == inst)
        .unwrap()
}

fn shuffle_covers(moves: &SpillMoves) {
    if moves.transfers.is_empty() {
        assert!(moves.shuffle.steps.is_empty());
        return;
    }
    for transfer in &moves.transfers {
        let slot = ShuffleLoc::slot(transfer.tmp.bank, transfer.slot_index);
        let reg = ShuffleLoc::reg(Tmp {
            bank: transfer.tmp.bank,
            index: transfer.scratch,
        });
        let (src, dst) = match transfer.kind {
            FixKind::Fill => (slot, reg),
            FixKind::Spill => (reg, slot),
        };
        assert!(
            moves.shuffle.steps.iter().any(|step| {
                step.kind == StepKind::Move
                    && step.src == src
                    && step.dst == dst
                    && step.width == transfer.byte_size
            }),
            "missing shuffle step for {src} -> {dst}"
        );
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Machine {
    slots: BTreeMap<(Bank, u32), u128>,
    regs: BTreeMap<(Bank, u32), u128>,
}

fn width_mask(width: u32) -> u128 {
    if width >= 16 {
        u128::MAX
    } else {
        (1u128 << (width * 8)) - 1
    }
}

fn machine_read(machine: &Machine, loc: ShuffleLoc, width: u32) -> u128 {
    let raw = match loc {
        ShuffleLoc::Reg(tmp) => machine
            .regs
            .get(&(tmp.bank, tmp.index))
            .copied()
            .unwrap_or(0),
        ShuffleLoc::Slot { bank, index } => machine.slots.get(&(bank, index)).copied().unwrap_or(0),
    };
    raw & width_mask(width)
}

fn machine_write(machine: &mut Machine, loc: ShuffleLoc, width: u32, value: u128) {
    let value = value & width_mask(width);
    match loc {
        ShuffleLoc::Reg(tmp) => {
            machine.regs.insert((tmp.bank, tmp.index), value);
        }
        ShuffleLoc::Slot { bank, index } => {
            machine.slots.insert((bank, index), value);
        }
    }
}

fn apply_steps(machine: &mut Machine, steps: &[ShuffleStep]) {
    for step in steps {
        let value = machine_read(machine, step.src, step.width);
        machine_write(machine, step.dst, step.width, value);
    }
}

fn apply_simultaneous(machine: &mut Machine, transfers: &[Transfer]) {
    let mut pending = Vec::with_capacity(transfers.len());
    for transfer in transfers {
        let slot = ShuffleLoc::slot(transfer.tmp.bank, transfer.slot_index);
        let reg = ShuffleLoc::reg(Tmp {
            bank: transfer.tmp.bank,
            index: transfer.scratch,
        });
        let (src, dst) = match transfer.kind {
            FixKind::Fill => (slot, reg),
            FixKind::Spill => (reg, slot),
        };
        pending.push((
            dst,
            transfer.byte_size,
            machine_read(machine, src, transfer.byte_size),
        ));
    }
    for (dst, width, value) in pending {
        machine_write(machine, dst, width, value);
    }
}

fn def_pattern(block: u32, inst: u32, mention: u32) -> u128 {
    0xD000_0000 + u128::from(block << 16 | inst << 8 | mention)
}

/// Sequential shuffle steps must match an independent simultaneous copy,
/// and a spilled def must land in its slot.
fn simulate(procedure: &Code, allocation: &Allocation, lowered: &SpillRewrite) {
    let mut machine = Machine {
        slots: BTreeMap::new(),
        regs: BTreeMap::new(),
    };
    for bank in [&allocation.gp, &allocation.fp] {
        for tmp in bank.frame.slots.keys() {
            machine
                .slots
                .insert((tmp.bank, tmp.index), 0x100 + u128::from(tmp.index));
        }
        for (tmp, register) in &bank.coloring.assignment {
            if !bank.coloring.spilled(*tmp) {
                machine
                    .regs
                    .insert((tmp.bank, *register), 0x200 + u128::from(*register));
            }
        }
    }
    assert_eq!(
        lowered.insts.len(),
        procedure.blocks.iter().map(|block| block.insts.len()).sum()
    );
    let mut cursor = 0;
    for (block_index, block) in procedure.blocks.iter().enumerate() {
        for (inst_index, _) in block.insts.iter().enumerate() {
            let site = &lowered.insts[cursor];
            cursor += 1;
            assert_eq!(site.block, block_index as u32);
            assert_eq!(site.inst, inst_index as u32);
            shuffle_covers(&site.fills);
            shuffle_covers(&site.spills);
            let before = machine.clone();
            let mut sequential = machine.clone();
            apply_steps(&mut sequential, &site.fills.shuffle.steps);
            let mut parallel = machine.clone();
            apply_simultaneous(&mut parallel, &site.fills.transfers);
            assert_eq!(sequential, parallel);
            machine = sequential;
            for (mention, operand) in site.operands.iter().enumerate() {
                if !operand.spilled || !operand.role.is_any_use() {
                    continue;
                }
                let width = site
                    .fills
                    .transfers
                    .iter()
                    .find(|transfer| transfer.mention == mention as u32)
                    .unwrap()
                    .byte_size;
                let slot = before.slots[&(operand.tmp.bank, operand.tmp.index)] & width_mask(width);
                let reg = machine.regs[&(operand.tmp.bank, operand.register)];
                assert_eq!(reg, slot);
            }
            for (mention, operand) in site.operands.iter().enumerate() {
                if !operand.role.is_any_def() {
                    continue;
                }
                let width = site
                    .spills
                    .transfers
                    .iter()
                    .find(|transfer| transfer.mention == mention as u32)
                    .map(|transfer| transfer.byte_size)
                    .unwrap_or(8);
                machine.regs.insert(
                    (operand.tmp.bank, operand.register),
                    def_pattern(site.block, site.inst, mention as u32) & width_mask(width),
                );
            }
            let mut sequential = machine.clone();
            apply_steps(&mut sequential, &site.spills.shuffle.steps);
            let mut parallel = machine.clone();
            apply_simultaneous(&mut parallel, &site.spills.transfers);
            assert_eq!(sequential, parallel);
            machine = sequential;
            for (mention, operand) in site.operands.iter().enumerate() {
                if !operand.spilled || !operand.role.is_any_def() {
                    continue;
                }
                let width = site
                    .spills
                    .transfers
                    .iter()
                    .find(|transfer| transfer.mention == mention as u32)
                    .unwrap()
                    .byte_size;
                let slot = machine.slots[&(operand.tmp.bank, operand.tmp.index)];
                assert_eq!(
                    slot,
                    def_pattern(site.block, site.inst, mention as u32) & width_mask(width)
                );
            }
        }
    }
}

#[test]
fn rewrite_loads_stores_and_shuffles_spilled_values() {
    let procedure = pressure_code(Role::Use);
    let options = pressure_options(&[4, 5], &[1, 2], 8);
    let plan = allocate(&procedure, &options).unwrap();
    let lowered = rewrite_spills(&procedure, &options, &plan).unwrap();
    assert_eq!(
        rewrite_spills(&procedure, &options, &plan).unwrap(),
        lowered
    );
    assert!(plan.gp.coloring.spilled(gp(2)));
    assert!(plan.gp.coloring.spilled(gp(3)));
    assert!(plan.fp.coloring.spilled(fp(2)));

    let store = site(&lowered, 0, 1);
    assert_eq!(store.spills.transfers.len(), 1);
    assert_eq!(store.spills.transfers[0].scratch, 5);
    assert_eq!(store.spills.transfers[0].timing, Timing::OnlyLate);
    assert_eq!(store.spills.transfers[0].byte_size, 8);
    assert_eq!(store.spills.transfers[0].slot_index, 2);
    assert_eq!(
        store.spills.transfers[0].offset_from_fp,
        plan.gp.frame.slot(gp(2)).unwrap().offset_from_fp
    );
    assert!(store.fills.transfers.is_empty());

    let other_store = site(&lowered, 0, 2);
    assert_eq!(other_store.spills.transfers[0].tmp, gp(3));
    assert_eq!(other_store.spills.transfers[0].scratch, 5);

    let wide_store = site(&lowered, 0, 4);
    assert_eq!(wide_store.spills.transfers[0].tmp, fp(2));
    assert_eq!(wide_store.spills.transfers[0].scratch, 2);
    assert_eq!(wide_store.spills.transfers[0].byte_size, 16);
    assert_eq!(wide_store.spills.transfers[0].alignment, 16);

    let cold = site(&lowered, 2, 0);
    assert_eq!(cold.fills.transfers.len(), 3);
    assert!(cold.spills.transfers.is_empty());
    assert_eq!(cold.fills.transfers[0].scratch, 4);
    assert_eq!(cold.fills.transfers[1].scratch, 5);
    assert_eq!(cold.fills.transfers[1].tmp, gp(3));
    assert_eq!(cold.fills.transfers[2].scratch, 1);
    assert_eq!(cold.fills.transfers[2].byte_size, 16);
    assert_eq!(cold.operands[0].register, 4);
    assert!(cold.operands[0].spilled);
    simulate(&procedure, &plan, &lowered);
}

#[test]
fn rewrite_keeps_one_scratch_for_a_tied_role() {
    let carried = gp(0);
    let hot = gp(1);
    let spilled = gp(2);
    let procedure = code([
        block([op(carried, Role::Def), op(spilled, Role::Def)], [1]),
        block(
            [
                op(carried, Role::Use),
                op(hot, Role::Def),
                op(hot, Role::Use),
            ],
            [2],
        ),
        block([op(spilled, Role::UseDef)], []),
    ]);
    let options = AllocateOptions {
        gp: budget(&[4, 5], &[(carried, 4), (hot, 5)], &[(spilled, 8)]),
        ..AllocateOptions::default()
    };
    let plan = allocate(&procedure, &options).unwrap();
    assert!(plan.gp.coloring.spilled(spilled));
    let lowered = rewrite_spills(&procedure, &options, &plan).unwrap();
    let tied = site(&lowered, 2, 0);
    assert_eq!(tied.fills.transfers.len(), 1);
    assert_eq!(tied.spills.transfers.len(), 1);
    assert_eq!(
        tied.fills.transfers[0].scratch,
        tied.spills.transfers[0].scratch
    );
    assert_eq!(tied.fills.transfers[0].scratch, 4);
    assert_eq!(tied.fills.transfers[0].timing, Timing::EarlyAndLate);
    assert_eq!(tied.spills.transfers[0].timing, Timing::EarlyAndLate);
    assert_eq!(tied.operands.len(), 1);
    assert_eq!(tied.operands[0].register, tied.fills.transfers[0].scratch);
    let early = site(&lowered, 0, 1);
    assert_eq!(early.spills.transfers[0].timing, Timing::OnlyLate);
    assert_eq!(early.spills.transfers[0].scratch, 5);
    simulate(&procedure, &plan, &lowered);

    let early_def = code([
        block([op(carried, Role::Def), op(spilled, Role::EarlyDef)], [1]),
        block(
            [
                op(carried, Role::Use),
                op(hot, Role::Def),
                op(hot, Role::Use),
            ],
            [2],
        ),
        block([op(spilled, Role::LateUse)], []),
    ]);
    let plan = allocate(&early_def, &options).unwrap();
    let lowered = rewrite_spills(&early_def, &options, &plan).unwrap();
    assert_eq!(
        site(&lowered, 0, 1).spills.transfers[0].timing,
        Timing::EarlyAndLate
    );
    assert_eq!(site(&lowered, 0, 1).spills.transfers[0].scratch, 5);
    assert_eq!(
        site(&lowered, 2, 0).fills.transfers[0].timing,
        Timing::EarlyAndLate
    );
    assert_eq!(site(&lowered, 2, 0).fills.transfers[0].scratch, 4);
    simulate(&early_def, &plan, &lowered);
}

#[test]
fn rewrite_refuses_conflicts_width_alignment_and_unsupported_moves() {
    let overlapped = code([block(
        [Inst::mentions([
            Mention::new(gp(0), Role::Use),
            Mention::new(gp(1), Role::Use),
        ])],
        [],
    )]);
    let mut assigned = Allocation {
        gp: vacant(Bank::Gp),
        fp: vacant(Bank::Fp),
        frame_size: 0,
    };
    assigned.gp.coloring.assignment.insert(gp(0), 4);
    assigned.gp.coloring.assignment.insert(gp(1), 4);
    let err = rewrite_spills(&overlapped, &AllocateOptions::default(), &assigned).unwrap_err();
    assert_eq!(
        err,
        RewriteError::Conflict {
            block: 0,
            inst: 0,
            register: 4,
            left: gp(0),
            right: gp(1),
        }
    );
    assert!(err.to_string().contains("register 4"));
    assert!(std::error::Error::source(&err).is_none());

    let killed = code([block(
        [Inst::mentions([
            Mention::new(gp(0), Role::EarlyDef),
            Mention::new(gp(1), Role::LateUse),
        ])],
        [],
    )]);
    assigned.gp.coloring.assignment.insert(gp(0), 4);
    assigned.gp.coloring.assignment.insert(gp(1), 4);
    assert_eq!(
        rewrite_spills(&killed, &AllocateOptions::default(), &assigned).unwrap_err(),
        RewriteError::Conflict {
            block: 0,
            inst: 0,
            register: 4,
            left: gp(0),
            right: gp(1),
        }
    );

    let shared = code([block(
        [Inst::coalescable_move(gp(0), gp(1)), op(gp(1), Role::Use)],
        [],
    )]);
    let shared_options = AllocateOptions {
        gp: budget(&[4], &[], &[]),
        ..AllocateOptions::default()
    };
    let shared_plan = allocate(&shared, &shared_options).unwrap();
    let lowered = rewrite_spills(&shared, &shared_options, &shared_plan).unwrap();
    assert!(
        lowered
            .insts
            .iter()
            .all(|site| site.fills.transfers.is_empty())
    );
    assert!(
        lowered
            .insts
            .iter()
            .all(|site| site.spills.transfers.is_empty())
    );

    let busy = code([
        block([op(gp(0), Role::Def), op(gp(2), Role::Def)], [1]),
        block([op(gp(0), Role::Use), op(gp(2), Role::Use)], []),
    ]);
    let busy_options = AllocateOptions {
        gp: budget(&[4], &[(gp(0), 4)], &[(gp(2), 8)]),
        ..AllocateOptions::default()
    };
    let busy_plan = allocate(&busy, &busy_options).unwrap();
    assert!(busy_plan.gp.coloring.spilled(gp(2)));
    let err = rewrite_spills(&busy, &busy_options, &busy_plan).unwrap_err();
    assert_eq!(
        err,
        RewriteError::NeedScratch {
            block: 0,
            inst: 1,
            tmp: gp(2),
        }
    );
    assert!(std::error::Error::source(&err).is_none());

    let wide = code([block([op(gp(2), Role::Def), op(gp(2), Role::Use)], [])]);
    let wide_options = AllocateOptions {
        gp: budget(&[], &[], &[(gp(2), 16)]),
        ..AllocateOptions::default()
    };
    let wide_plan = allocate(&wide, &wide_options).unwrap();
    assert_eq!(
        rewrite_spills(&wide, &wide_options, &wide_plan).unwrap_err(),
        RewriteError::Width {
            tmp: gp(2),
            bytes: 16,
        }
    );

    let stack_move = code([block(
        [Inst::coalescable_move(gp(0), gp(1)), op(gp(1), Role::Use)],
        [],
    )]);
    let stack_options = AllocateOptions {
        gp: budget(&[], &[], &[(gp(0), 8), (gp(1), 8)]),
        ..AllocateOptions::default()
    };
    let stack_plan = allocate(&stack_move, &stack_options).unwrap();
    assert!(stack_plan.gp.coloring.spilled(gp(0)));
    assert!(stack_plan.gp.coloring.spilled(gp(1)));
    let err = rewrite_spills(&stack_move, &stack_options, &stack_plan).unwrap_err();
    assert_eq!(
        err,
        RewriteError::Unsupported {
            block: 0,
            inst: 0,
            tmp: gp(0),
        }
    );
    assert!(err.to_string().contains("cannot lower"));

    let one = code([
        block([op(gp(0), Role::Def), op(gp(2), Role::Def)], [1]),
        block(
            [
                op(gp(0), Role::Use),
                op(gp(1), Role::Def),
                op(gp(1), Role::Use),
            ],
            [2],
        ),
        block([op(gp(2), Role::Use)], []),
    ]);
    let one_options = AllocateOptions {
        gp: budget(&[4, 5], &[(gp(0), 4), (gp(1), 5)], &[(gp(2), 8)]),
        ..AllocateOptions::default()
    };
    let mut one_plan = allocate(&one, &one_options).unwrap();
    one_plan
        .gp
        .frame
        .slots
        .get_mut(&gp(2))
        .unwrap()
        .offset_from_fp = -12;
    for fixup in &mut one_plan.gp.spills.fixups {
        if fixup.tmp == gp(2) {
            fixup.offset_from_fp = -12;
        }
    }
    assert!(verify_allocation(&one, &one_options, &one_plan).is_ok());
    assert_eq!(
        rewrite_spills(&one, &one_options, &one_plan).unwrap_err(),
        RewriteError::Alignment {
            tmp: gp(2),
            alignment: 8,
            offset_from_fp: -12,
        }
    );

    let mut broken = Inst::coalescable_move(gp(0), gp(1));
    broken.mentions.pop();
    let malformed = code([block([broken], [])]);
    let empty = Allocation {
        gp: vacant(Bank::Gp),
        fp: vacant(Bank::Fp),
        frame_size: 0,
    };
    let err = rewrite_spills(&malformed, &AllocateOptions::default(), &empty).unwrap_err();
    assert!(matches!(
        err,
        RewriteError::Fault(AllocationFault::Interference(
            InterferenceError::CoalescableMove { block: 0, inst: 0 }
        ))
    ));
    assert!(std::error::Error::source(&err).is_some());
}

#[test]
fn rewrite_avoids_a_live_clobber_when_choosing_a_scratch() {
    let procedure = code([
        block([op(gp(0), Role::Def), op(gp(2), Role::Def)], [1]),
        block(
            [
                op(gp(0), Role::Use),
                op(gp(1), Role::Def),
                op(gp(1), Role::Use),
            ],
            [2],
        ),
        block(
            [
                op(gp(2), Role::Use).with_early_clobbers([gp(9)]),
                op(gp(0), Role::Use),
            ],
            [],
        ),
    ]);
    let options = AllocateOptions {
        gp: budget(
            &[4, 5, 6],
            &[(gp(0), 4), (gp(1), 5), (gp(9), 6)],
            &[(gp(2), 8)],
        ),
        ..AllocateOptions::default()
    };
    let plan = allocate(&procedure, &options).unwrap();
    assert!(plan.gp.coloring.spilled(gp(2)));
    assert_eq!(plan.gp.coloring.register(gp(9)), Some(6));
    let lowered = rewrite_spills(&procedure, &options, &plan).unwrap();
    let cold = site(&lowered, 2, 0);
    assert_eq!(cold.fills.transfers.len(), 1);
    assert_eq!(cold.fills.transfers[0].scratch, 5);
    assert_ne!(cold.fills.transfers[0].scratch, 6);
    assert_ne!(cold.fills.transfers[0].scratch, 4);
    simulate(&procedure, &plan, &lowered);
}

#[test]
fn rewrite_matches_the_simulator_for_palette_and_width_variants() {
    let mut state = 0xA5A5_1234u32;
    for _ in 0..8 {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        let width = if state.is_multiple_of(2) { 4 } else { 8 };
        let gp_palette: [u32; 2] = if state.is_multiple_of(3) {
            [5, 4]
        } else {
            [4, 5]
        };
        let fp_palette: [u32; 2] = if state.is_multiple_of(5) {
            [2, 1]
        } else {
            [1, 2]
        };
        let procedure = pressure_code(Role::Use);
        let options = pressure_options(&gp_palette, &fp_palette, width);
        let plan = allocate(&procedure, &options).unwrap();
        let lowered = rewrite_spills(&procedure, &options, &plan).unwrap();
        for site in &lowered.insts {
            for transfer in site.fills.transfers.iter().chain(&site.spills.transfers) {
                let palette = if transfer.tmp.bank == Bank::Gp {
                    &gp_palette[..]
                } else {
                    &fp_palette[..]
                };
                assert!(palette.contains(&transfer.scratch));
                assert_eq!(transfer.slot_index, transfer.tmp.index);
                assert_eq!(transfer.alignment, transfer.byte_size);
                assert_eq!(
                    transfer
                        .offset_from_fp
                        .rem_euclid(i64::from(transfer.alignment)),
                    0
                );
            }
        }
        simulate(&procedure, &plan, &lowered);
    }
}

fn empty_rewrite(procedure: &Code) -> SpillRewrite {
    let mut insts = Vec::new();
    for (block_index, block) in procedure.blocks.iter().enumerate() {
        for inst_index in 0..block.insts.len() {
            insts.push(InstSpill {
                block: block_index as u32,
                inst: inst_index as u32,
                fills: SpillMoves {
                    transfers: Vec::new(),
                    shuffle: ShufflePlan { steps: Vec::new() },
                },
                spills: SpillMoves {
                    transfers: Vec::new(),
                    shuffle: ShufflePlan { steps: Vec::new() },
                },
                operands: Vec::new(),
            });
        }
    }
    SpillRewrite { insts }
}

fn scratch_fill(scratch: u32) -> Transfer {
    Transfer {
        kind: FixKind::Fill,
        tmp: gp(9),
        scratch,
        slot_index: 9,
        byte_size: 8,
        alignment: 8,
        offset_from_fp: -8,
        timing: Timing::OnlyEarly,
        role: Role::Use,
        mention: 0,
    }
}

fn colored_frame(
    gp_regs: &[(Tmp, u32)],
    fp_regs: &[(Tmp, u32)],
    slots: &[(Tmp, SpillSlot)],
    pinned: &[PinnedSlot],
    frame_size: u32,
) -> Allocation {
    let mut allocation = Allocation {
        gp: vacant(Bank::Gp),
        fp: vacant(Bank::Fp),
        frame_size,
    };
    for &(tmp, register) in gp_regs {
        allocation.gp.coloring.assignment.insert(tmp, register);
    }
    for &(tmp, register) in fp_regs {
        allocation.fp.coloring.assignment.insert(tmp, register);
    }
    for &(tmp, slot) in slots {
        allocation.gp.frame.slots.insert(tmp, slot);
    }
    allocation.gp.frame.pinned = pinned.to_vec();
    allocation.gp.frame.frame_size = frame_size;
    allocation
}

fn frame_obstacles(allocation: &Allocation) -> Vec<(i64, u32)> {
    let mut regions = Vec::new();
    for frame in [&allocation.gp.frame, &allocation.fp.frame] {
        for slot in frame.slots.values() {
            regions.push((slot.offset_from_fp, slot.byte_size));
        }
        for pin in &frame.pinned {
            regions.push((pin.offset_from_fp, pin.byte_size));
        }
        for slot in &frame.locked {
            regions.push((slot.offset_from_fp, slot.byte_size));
        }
    }
    regions
}

fn matching_callee_slot(
    allocation: &Allocation,
    byte_size: u32,
    alignment: u32,
) -> Option<PinnedSlot> {
    allocation
        .gp
        .frame
        .locked
        .iter()
        .chain(allocation.fp.frame.locked.iter())
        .rfind(|slot| slot.byte_size == byte_size && slot.alignment == alignment)
        .copied()
}

fn occupied(left: i64, left_size: u32, right: i64, right_size: u32) -> bool {
    let left_end = left + i64::from(left_size);
    let right_end = right + i64::from(right_size);
    left_end > right && right_end > left
}

/// Width64 frame-pointer packing: each register is 8 bytes, indices ascending.
fn pack_reference(registers: &[u32]) -> Vec<i64> {
    let mut offset = -8 * i64::try_from(registers.len()).unwrap();
    let mut packed = Vec::with_capacity(registers.len());
    for _ in registers {
        offset = (offset + 7) & !7;
        packed.push(offset);
        offset += 8;
    }
    packed
}

/// Least-negative aligned offset whose bytes miss every obstacle.
fn first_clear_offset(size: u32, alignment: u32, obstacles: &[(i64, u32)]) -> i64 {
    let align = u64::from(alignment);
    let mut distance = (u64::from(size) + align - 1) & !(align - 1);
    for _ in 0..64 {
        let offset = -i64::try_from(distance).unwrap();
        let hit = obstacles
            .iter()
            .any(|&(other, other_size)| occupied(offset, size, other, other_size));
        if !hit {
            return offset;
        }
        distance += align;
    }
    panic!("no aligned callee-save offset within the search bound");
}

fn assert_callee_plan(
    procedure: &Code,
    allocation: &Allocation,
    plan: &CalleeSavePlan,
    registers: &[u32],
) {
    let mut expected = registers.to_vec();
    expected.sort_unstable();
    expected.dedup();
    assert_eq!(
        plan.saves
            .iter()
            .map(|save| save.register)
            .collect::<Vec<_>>(),
        expected
    );
    let returns = procedure
        .blocks
        .iter()
        .enumerate()
        .filter(|(_, block)| block.successors.is_empty())
        .map(|(index, _)| index as u32);
    assert_eq!(plan.restores.len(), returns.clone().count());
    for (restore, block_index) in plan.restores.iter().zip(returns) {
        assert_eq!(restore.block, block_index);
        assert_eq!(restore.loads, plan.saves);
    }
    if expected.is_empty() {
        assert_eq!(plan.slot_byte_size, 0);
        assert_eq!(plan.slot_alignment, 0);
        assert_eq!(plan.slot_offset_from_fp, 0);
        assert_eq!(plan.frame_size, allocation.frame_size);
        return;
    }
    let byte_size = u32::try_from(expected.len()).unwrap() * 8;
    let alignment = if byte_size <= 8 { 8 } else { 16 };
    let mut obstacles = frame_obstacles(allocation);
    let slot_offset = if let Some(slot) = matching_callee_slot(allocation, byte_size, alignment) {
        if let Some(index) = obstacles
            .iter()
            .rposition(|&(offset, size)| offset == slot.offset_from_fp && size == slot.byte_size)
        {
            obstacles.remove(index);
        }
        slot.offset_from_fp
    } else {
        first_clear_offset(byte_size, alignment, &obstacles)
    };
    let addend = i64::from(byte_size) + slot_offset;
    assert_eq!(plan.slot_byte_size, byte_size);
    assert_eq!(plan.slot_alignment, alignment);
    assert_eq!(plan.slot_offset_from_fp, slot_offset);
    assert!(plan.frame_size.is_multiple_of(16));
    assert!(plan.frame_size >= allocation.frame_size);
    assert!(u64::from(plan.frame_size) >= u64::try_from(-slot_offset).unwrap());
    for (save, raw) in plan.saves.iter().zip(pack_reference(&expected)) {
        assert_eq!(save.offset_from_fp, raw + addend);
        assert_eq!(save.byte_size, 8);
        assert!(save.offset_from_fp < 0);
        assert_eq!(save.offset_from_fp.rem_euclid(8), 0);
        assert!(save.offset_from_fp >= slot_offset);
        assert!(save.offset_from_fp + 8 <= slot_offset + i64::from(byte_size));
        for &(other, other_size) in &obstacles {
            assert!(!occupied(save.offset_from_fp, 8, other, other_size));
        }
    }
    for &(other, other_size) in &obstacles {
        assert!(!occupied(slot_offset, byte_size, other, other_size));
        assert!(u64::from(plan.frame_size) >= u64::try_from(-other).unwrap());
    }
    for (index, save) in plan.saves.iter().enumerate() {
        for other in &plan.saves[index + 1..] {
            assert!(!occupied(save.offset_from_fp, 8, other.offset_from_fp, 8));
        }
    }
}

#[test]
fn callee_saves_are_restored_at_every_return() {
    let rbx = gp(1);
    let r15 = gp(2);
    let spilled = gp(3);
    let xmm = fp(0);
    let procedure = code([
        block(
            [
                op(spilled, Role::Def),
                op(rbx, Role::Def),
                op(r15, Role::Def),
                op(xmm, Role::Def),
            ],
            [1, 2],
        ),
        block([op(rbx, Role::Use), op(xmm, Role::Use)], []),
        block(
            [Inst::mentions([
                Mention::new(r15, Role::Use),
                Mention::new(spilled, Role::Use),
            ])],
            [],
        ),
    ]);
    let options = AllocateOptions {
        gp: budget(&[3, 15], &[(rbx, 3), (r15, 15)], &[(spilled, 8)]),
        fp: budget(&[0], &[], &[]),
        locked: vec![LockedSlot {
            byte_size: 16,
            alignment: 16,
        }],
        ..AllocateOptions::default()
    };
    let allocation = allocate(&procedure, &options).unwrap();
    verify_allocation(&procedure, &options, &allocation).unwrap();
    assert!(allocation.gp.coloring.spilled(spilled));
    assert_eq!(allocation.gp.coloring.register(rbx), Some(3));
    assert_eq!(allocation.gp.coloring.register(r15), Some(15));
    assert_eq!(allocation.fp.coloring.register(xmm), Some(0));
    assert_eq!(allocation.gp.frame.locked[0].offset_from_fp, -16);
    assert_eq!(
        allocation.gp.frame.slot(spilled).unwrap().offset_from_fp,
        -24
    );
    assert_eq!(allocation.frame_size, 32);
    let rewrite = rewrite_spills(&procedure, &options, &allocation).unwrap();
    let cold = site(&rewrite, 2, 0);
    assert_eq!(cold.fills.transfers.len(), 1);
    assert_eq!(cold.fills.transfers[0].scratch, 3);
    let plan = plan_callee_saves(&procedure, &allocation, &rewrite).unwrap();
    assert_eq!(plan.saves[0].offset_from_fp, -16);
    assert_eq!(plan.saves[1].offset_from_fp, -8);
    assert_eq!(plan.slot_offset_from_fp, -16);
    assert_eq!(plan.slot_byte_size, 16);
    assert_eq!(plan.frame_size, 32);
    assert_callee_plan(&procedure, &allocation, &plan, &[3, 15]);
}

#[test]
fn callee_area_moves_below_a_pin_and_spills_follow() {
    let rbx = gp(1);
    let r15 = gp(2);
    let spilled = gp(3);
    let procedure = code([
        block(
            [
                op(spilled, Role::Def),
                op(rbx, Role::Def),
                op(r15, Role::Def),
            ],
            [1],
        ),
        block(
            [Inst::mentions([
                Mention::new(r15, Role::Use),
                Mention::new(spilled, Role::Use),
            ])],
            [],
        ),
    ]);
    let options = AllocateOptions {
        gp: budget(&[3, 15], &[(rbx, 3), (r15, 15)], &[(spilled, 8)]),
        pinned: vec![PinnedSlot {
            byte_size: 16,
            alignment: 16,
            offset_from_fp: -16,
        }],
        locked: vec![LockedSlot {
            byte_size: 16,
            alignment: 16,
        }],
        ..AllocateOptions::default()
    };
    let allocation = allocate(&procedure, &options).unwrap();
    verify_allocation(&procedure, &options, &allocation).unwrap();
    assert_eq!(allocation.gp.frame.locked[0].offset_from_fp, -32);
    assert_eq!(
        allocation.gp.frame.slot(spilled).unwrap().offset_from_fp,
        -40
    );
    assert_eq!(allocation.frame_size, 48);
    let rewrite = rewrite_spills(&procedure, &options, &allocation).unwrap();
    let plan = plan_callee_saves(&procedure, &allocation, &rewrite).unwrap();
    assert_eq!(plan.slot_offset_from_fp, -32);
    assert_eq!(plan.saves[0].offset_from_fp, -32);
    assert_eq!(plan.saves[1].offset_from_fp, -24);
    assert_eq!(plan.frame_size, 48);
    assert_callee_plan(&procedure, &allocation, &plan, &[3, 15]);
}

#[test]
fn a_nonmatching_locked_slot_stays_an_obstacle() {
    let rbx = gp(1);
    let r15 = gp(2);
    let spilled = gp(3);
    let procedure = code([
        block(
            [
                op(spilled, Role::Def),
                op(rbx, Role::Def),
                op(r15, Role::Def),
            ],
            [1],
        ),
        block(
            [
                op(rbx, Role::Use),
                op(r15, Role::Use),
                op(spilled, Role::Use),
            ],
            [],
        ),
    ]);
    let options = AllocateOptions {
        gp: budget(&[3, 15], &[(rbx, 3), (r15, 15)], &[(spilled, 8)]),
        locked: vec![LockedSlot {
            byte_size: 8,
            alignment: 8,
        }],
        ..AllocateOptions::default()
    };
    let allocation = allocate(&procedure, &options).unwrap();
    assert_eq!(allocation.gp.frame.locked[0].offset_from_fp, -8);
    assert_eq!(
        allocation.gp.frame.slot(spilled).unwrap().offset_from_fp,
        -16
    );
    assert_eq!(allocation.frame_size, 16);
    let plan = plan_callee_saves(&procedure, &allocation, &empty_rewrite(&procedure)).unwrap();
    assert_eq!(plan.slot_offset_from_fp, -32);
    assert_eq!(plan.saves[0].offset_from_fp, -32);
    assert_eq!(plan.saves[1].offset_from_fp, -24);
    assert_eq!(plan.frame_size, 32);
    assert_callee_plan(&procedure, &allocation, &plan, &[3, 15]);

    let mut chosen = colored_frame(&[(gp(1), 3), (gp(2), 12)], &[], &[], &[], 48);
    chosen.gp.frame.locked = vec![
        PinnedSlot {
            byte_size: 16,
            alignment: 16,
            offset_from_fp: -48,
        },
        PinnedSlot {
            byte_size: 16,
            alignment: 16,
            offset_from_fp: -16,
        },
    ];
    let picks = code([block([op(gp(1), Role::Use), op(gp(2), Role::Use)], [])]);
    let plan = plan_callee_saves(&picks, &chosen, &empty_rewrite(&picks)).unwrap();
    assert_eq!(plan.slot_offset_from_fp, -16);
    assert_eq!(plan.saves[0].offset_from_fp, -16);
    assert_eq!(plan.saves[1].offset_from_fp, -8);
    assert_callee_plan(&picks, &chosen, &plan, &[3, 12]);
    assert_eq!(callee_save_area(1).unwrap().byte_size, 8);
    assert_eq!(callee_save_area(5).unwrap().byte_size, 40);
    assert_eq!(callee_save_area(5).unwrap().alignment, 16);
}

#[test]
fn five_callee_saves_pack_from_the_low_address() {
    let procedure = code([block(
        [
            op(gp(1), Role::Use),
            op(gp(2), Role::Use),
            op(gp(3), Role::Use),
            op(gp(4), Role::Use),
            op(gp(5), Role::Use),
        ],
        [],
    )]);
    let allocation = colored_frame(
        &[
            (gp(1), 3),
            (gp(2), 12),
            (gp(3), 13),
            (gp(4), 14),
            (gp(5), 15),
        ],
        &[],
        &[],
        &[],
        0,
    );
    let plan = plan_callee_saves(&procedure, &allocation, &empty_rewrite(&procedure)).unwrap();
    assert_eq!(plan.slot_byte_size, 40);
    assert_eq!(plan.slot_alignment, 16);
    assert_eq!(plan.slot_offset_from_fp, -48);
    let offsets: Vec<i64> = plan.saves.iter().map(|save| save.offset_from_fp).collect();
    assert_eq!(offsets, vec![-48, -40, -32, -24, -16]);
    assert_eq!(plan.frame_size, 48);
    assert_callee_plan(&procedure, &allocation, &plan, &[3, 12, 13, 14, 15]);
}

#[test]
fn callee_save_area_avoids_a_pinned_region() {
    let rbx = gp(1);
    let procedure = code([block([op(rbx, Role::Use)], [])]);
    let pin = PinnedSlot {
        byte_size: 16,
        alignment: 16,
        offset_from_fp: -16,
    };
    let allocation = colored_frame(&[(rbx, 3)], &[], &[], &[pin], 16);
    let plan = plan_callee_saves(&procedure, &allocation, &empty_rewrite(&procedure)).unwrap();
    assert_eq!(plan.slot_offset_from_fp, -24);
    assert_eq!(plan.saves[0].offset_from_fp, -24);
    assert_eq!(plan.frame_size, 32);
    assert_callee_plan(&procedure, &allocation, &plan, &[3]);
}

#[test]
fn rewrite_scratches_are_saved_when_coloring_did_not_assign_them() {
    let rax = gp(1);
    let procedure = code([
        block([op(rax, Role::Use)], [1]),
        block([op(rax, Role::Use)], []),
    ]);
    // gp(7) is colored to r13 and never mentioned. gp(4) is colored to r12
    // and also never mentioned. Only the rewrite clobbers r12 and r14.
    let allocation = colored_frame(&[(rax, 0), (gp(4), 12), (gp(7), 13)], &[], &[], &[], 0);
    let mut rewrite = empty_rewrite(&procedure);
    rewrite.insts[1].fills.transfers.push(scratch_fill(12));
    rewrite.insts[1].fills.shuffle.steps.push(ShuffleStep {
        kind: StepKind::Save,
        src: ShuffleLoc::reg(Tmp::gp(14)),
        dst: ShuffleLoc::reg(Tmp::gp(0)),
        width: 8,
    });
    let plan = plan_callee_saves(&procedure, &allocation, &rewrite).unwrap();
    assert_eq!(plan.saves[0].offset_from_fp, -16);
    assert_eq!(plan.saves[1].offset_from_fp, -8);
    assert_eq!(plan.frame_size, 16);
    assert_eq!(plan.restores.len(), 1);
    assert_eq!(plan.restores[0].block, 1);
    assert_callee_plan(&procedure, &allocation, &plan, &[12, 14]);
}

#[test]
fn clobbered_callee_saves_are_saved_once() {
    let rax = gp(1);
    let early = gp(2);
    let late = gp(3);
    let procedure = code([block(
        [
            op(rax, Role::Use).with_early_clobbers([early]),
            Inst::pad().with_late_clobbers([late]),
        ],
        [],
    )]);
    let allocation = colored_frame(&[(rax, 0), (early, 3), (late, 13)], &[], &[], &[], 0);
    let plan = plan_callee_saves(&procedure, &allocation, &empty_rewrite(&procedure)).unwrap();
    assert_callee_plan(&procedure, &allocation, &plan, &[3, 13]);
}

#[test]
fn a_loop_without_a_return_still_saves_rbx() {
    let rbx = gp(1);
    let procedure = code([block([op(rbx, Role::Def), op(rbx, Role::Use)], [0])]);
    let allocation = colored_frame(&[(rbx, 3)], &[], &[], &[], 0);
    let plan = plan_callee_saves(&procedure, &allocation, &empty_rewrite(&procedure)).unwrap();
    assert!(plan.restores.is_empty());
    assert_callee_plan(&procedure, &allocation, &plan, &[3]);
}

#[test]
fn caller_saves_and_xmm_do_not_grow_the_frame() {
    let rax = gp(1);
    let r11 = gp(2);
    let xmm = fp(0);
    let procedure = code([
        block(
            [op(rax, Role::Def), op(r11, Role::Def), op(xmm, Role::Def)],
            [1, 2],
        ),
        block([op(rax, Role::Use)], []),
        block([op(r11, Role::Use), op(xmm, Role::Use)], []),
    ]);
    let allocation = colored_frame(
        &[(rax, 0), (r11, 11)],
        &[(xmm, 15)],
        &[(
            gp(8),
            SpillSlot {
                byte_size: 8,
                alignment: 8,
                offset_from_fp: -8,
            },
        )],
        &[],
        16,
    );
    let mut rewrite = empty_rewrite(&procedure);
    rewrite.insts[0].fills.transfers.push(scratch_fill(0));
    rewrite.insts[0].spills.shuffle.steps.push(ShuffleStep {
        kind: StepKind::Move,
        src: ShuffleLoc::reg(Tmp::fp(7)),
        dst: ShuffleLoc::slot(Bank::Fp, 1),
        width: 8,
    });
    let plan = plan_callee_saves(&procedure, &allocation, &rewrite).unwrap();
    assert_eq!(plan.frame_size, 16);
    assert_callee_plan(&procedure, &allocation, &plan, &[]);
}

#[test]
fn callee_saves_reject_unsupported_registers_and_frames() {
    let tmp = gp(1);
    let procedure = code([block([op(tmp, Role::Use)], [])]);
    let rewrite = empty_rewrite(&procedure);

    let err = plan_callee_saves(
        &procedure,
        &colored_frame(&[(tmp, 5)], &[], &[], &[], 0),
        &rewrite,
    )
    .unwrap_err();
    assert_eq!(err, CalleeError::Stack { register: 5 });
    assert!(err.to_string().contains("rbp"));
    assert!(std::error::Error::source(&err).is_none());

    assert_eq!(
        plan_callee_saves(
            &procedure,
            &colored_frame(&[(tmp, 4)], &[], &[], &[], 0),
            &rewrite
        )
        .unwrap_err(),
        CalleeError::Stack { register: 4 }
    );
    let wide = plan_callee_saves(
        &procedure,
        &colored_frame(&[(tmp, 16)], &[], &[], &[], 0),
        &rewrite,
    )
    .unwrap_err();
    assert_eq!(
        wide,
        CalleeError::Register {
            bank: Bank::Gp,
            register: 16
        }
    );
    assert!(wide.to_string().contains("gp register 16"));
    assert!(std::error::Error::source(&wide).is_none());

    let fp_code = code([block([op(fp(0), Role::Use)], [])]);
    assert_eq!(
        plan_callee_saves(
            &fp_code,
            &colored_frame(&[], &[(fp(0), 16)], &[], &[], 0),
            &empty_rewrite(&fp_code)
        )
        .unwrap_err(),
        CalleeError::Register {
            bank: Bank::Fp,
            register: 16
        }
    );

    let err =
        plan_callee_saves(&procedure, &colored_frame(&[], &[], &[], &[], 0), &rewrite).unwrap_err();
    assert_eq!(err, CalleeError::Unresolved { tmp });
    assert!(err.to_string().contains("gp1"));

    let mut misaligned = colored_frame(&[(tmp, 0)], &[], &[], &[], 16);
    misaligned.gp.frame.slots.insert(
        gp(8),
        SpillSlot {
            byte_size: 8,
            alignment: 8,
            offset_from_fp: -12,
        },
    );
    assert_eq!(
        plan_callee_saves(&procedure, &misaligned, &rewrite).unwrap_err(),
        CalleeError::Frame
    );

    let uncovered = colored_frame(
        &[(tmp, 0)],
        &[],
        &[(
            gp(8),
            SpillSlot {
                byte_size: 8,
                alignment: 8,
                offset_from_fp: -32,
            },
        )],
        &[],
        16,
    );
    assert_eq!(
        plan_callee_saves(&procedure, &uncovered, &rewrite).unwrap_err(),
        CalleeError::Frame
    );

    let mut crossed = colored_frame(&[(tmp, 0)], &[], &[], &[], 16);
    crossed.gp.frame.pinned.push(PinnedSlot {
        byte_size: 8,
        alignment: 8,
        offset_from_fp: -4,
    });
    assert_eq!(
        plan_callee_saves(&procedure, &crossed, &rewrite).unwrap_err(),
        CalleeError::Frame
    );

    let mut shifted = rewrite.clone();
    shifted.insts.clear();
    assert_eq!(
        plan_callee_saves(
            &procedure,
            &colored_frame(&[(tmp, 0)], &[], &[], &[], 0),
            &shifted
        )
        .unwrap_err(),
        CalleeError::Shape
    );

    let mut bad_scratch = empty_rewrite(&procedure);
    bad_scratch.insts[0].fills.transfers.push(scratch_fill(4));
    assert_eq!(
        plan_callee_saves(
            &procedure,
            &colored_frame(&[(tmp, 0)], &[], &[], &[], 0),
            &bad_scratch
        )
        .unwrap_err(),
        CalleeError::Stack { register: 4 }
    );
}

#[test]
fn callee_save_offsets_match_an_independent_frame_search() {
    let abi = [3u32, 12, 13, 14, 15];
    let mut state = 0xC411_5A5Eu32;
    for _ in 0..12 {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        let mut registers = Vec::new();
        let mut assigned = vec![(gp(1), 0u32)];
        for (bit, reg) in abi.into_iter().enumerate() {
            if state & (1 << bit) != 0 {
                registers.push(reg);
                assigned.push((gp(10 + bit as u32), reg));
            }
        }
        assigned.push((gp(7), 13));
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        if state.is_multiple_of(2) {
            let extra = abi[(state as usize) % abi.len()];
            if !registers.contains(&extra) {
                registers.push(extra);
            }
        }
        let scratch_only = if state.is_multiple_of(2) {
            Some(abi[(state as usize) % abi.len()])
        } else {
            None
        };
        registers.sort_unstable();
        registers.dedup();

        let mut slots = Vec::new();
        let mut next = 0i64;
        let obstacle_count = (state >> 8) % 3;
        for index in 0..obstacle_count {
            let size: u32 = if index == 1 { 16 } else { 8 };
            let span = u64::try_from(-next).unwrap() + u64::from(size);
            let rounded = (span + u64::from(size) - 1) & !(u64::from(size) - 1);
            let offset = -i64::try_from(rounded).unwrap();
            slots.push((
                gp(20 + index),
                SpillSlot {
                    byte_size: size,
                    alignment: size,
                    offset_from_fp: offset,
                },
            ));
            next = offset;
        }
        let extent = u64::try_from(-next).unwrap();
        let frame_size = u32::try_from((extent + 15) & !15).unwrap();
        let allocation = colored_frame(&assigned, &[(fp(1), 2)], &slots, &[], frame_size);
        let mentions = assigned
            .iter()
            .filter(|(tmp, _)| *tmp != gp(7))
            .map(|(tmp, _)| op(*tmp, Role::Use))
            .collect::<Vec<_>>();
        let procedure = code([
            block([op(gp(1), Role::Use), op(fp(1), Role::Use)], [1]),
            block(mentions, []),
        ]);
        let mut rewrite = empty_rewrite(&procedure);
        if let Some(scratch) = scratch_only {
            let last = rewrite.insts.len() - 1;
            rewrite.insts[last]
                .fills
                .transfers
                .push(scratch_fill(scratch));
        }
        let plan = plan_callee_saves(&procedure, &allocation, &rewrite).unwrap();
        assert_callee_plan(&procedure, &allocation, &plan, &registers);
        if !registers.contains(&13) {
            assert!(plan.saves.iter().all(|save| save.register != 13));
        }
    }
}

fn idle_callee(frame_size: u32) -> CalleeSavePlan {
    CalleeSavePlan {
        saves: Vec::new(),
        restores: Vec::new(),
        slot_offset_from_fp: 0,
        slot_byte_size: 0,
        slot_alignment: 0,
        frame_size,
    }
}

fn spill_at(offset: i64, byte_size: u32) -> SpillSlot {
    SpillSlot {
        byte_size,
        alignment: alignment_for_size(byte_size),
        offset_from_fp: offset,
    }
}

fn pin_at(offset: i64, byte_size: u32) -> PinnedSlot {
    PinnedSlot {
        byte_size,
        alignment: alignment_for_size(byte_size),
        offset_from_fp: offset,
    }
}

fn plain_frame(frame_size: u32) -> Allocation {
    colored_frame(&[], &[], &[], &[], frame_size)
}

/// x86-64 form: the displacement is from the frame pointer, and the stack
/// pointer form is the same byte plus the final frame.
fn frame_address(offset_from_fp: i64, frame_size: u32, extended: bool) -> StackAddress {
    StackAddress {
        base: if extended {
            AddressBase::ExtendedFramePointer
        } else {
            AddressBase::FramePointer
        },
        offset_from_fp: i32::try_from(offset_from_fp).unwrap(),
        offset_from_sp: i32::try_from(offset_from_fp + i64::from(frame_size)).unwrap(),
    }
}

fn placed(plan: &FramePlan, kind: RegionKind) -> PlacedRegion {
    plan.regions
        .iter()
        .copied()
        .find(|region| region.kind == kind)
        .unwrap()
}

fn assert_frame_error(err: FrameError, expected: FrameError, message: &str) {
    assert_eq!(err, expected);
    assert_eq!(err.to_string(), message);
    assert!(std::error::Error::source(&err).is_none());
}

/// Each call argument is rounded up on its own, then the largest wins.
fn reserved_call_area(offsets: &[u32], uses_simd: bool) -> u32 {
    let conservative = if uses_simd { 16 } else { 8 };
    let mut area = 0u32;
    for &offset in offsets {
        let reach = offset + conservative;
        let rounded = (u64::from(reach) + 15) & !15;
        area = area.max(u32::try_from(rounded).unwrap());
    }
    area
}

#[test]
fn outgoing_arguments_resolve_below_locked_spills_and_callee_saves() {
    let rbx = gp(1);
    let r15 = gp(2);
    let spilled = gp(3);
    let xmm = fp(0);
    let procedure = code([
        block(
            [
                op(spilled, Role::Def),
                op(rbx, Role::Def),
                op(r15, Role::Def),
                op(xmm, Role::Def),
            ],
            [1, 2],
        ),
        block([op(rbx, Role::Use), op(xmm, Role::Use)], []),
        block(
            [Inst::mentions([
                Mention::new(r15, Role::Use),
                Mention::new(spilled, Role::Use),
            ])],
            [],
        ),
    ]);
    let options = AllocateOptions {
        gp: budget(&[3, 15], &[(rbx, 3), (r15, 15)], &[(spilled, 8)]),
        fp: budget(&[0], &[], &[]),
        locked: vec![LockedSlot {
            byte_size: 16,
            alignment: 16,
        }],
        ..AllocateOptions::default()
    };
    let allocation = allocate(&procedure, &options).unwrap();
    verify_allocation(&procedure, &options, &allocation).unwrap();
    let rewrite = rewrite_spills(&procedure, &options, &allocation).unwrap();
    let callee = plan_callee_saves(&procedure, &allocation, &rewrite).unwrap();
    assert_eq!(allocation.frame_size, 32);
    assert_eq!(callee.frame_size, 32);
    assert_eq!(allocation.gp.frame.locked[0].offset_from_fp, -16);
    assert_eq!(
        allocation.gp.frame.slot(spilled).unwrap().offset_from_fp,
        -24
    );
    assert_eq!(callee.saves[0].register, 3);
    assert_eq!(callee.saves[0].offset_from_fp, -16);
    assert_eq!(callee.saves[1].register, 15);
    assert_eq!(callee.saves[1].offset_from_fp, -8);
    assert!(allocation.gp.frame.pinned.is_empty());
    assert_eq!(allocation.fp.frame.pinned.len(), 1);
    assert_eq!(allocation.fp.frame.pinned[0].offset_from_fp, -24);
    assert_eq!(allocation.fp.frame.pinned[0].byte_size, 8);

    let accesses = [
        StackAccess::spill(spilled, 0, 8),
        StackAccess::spill(spilled, 4, 4),
        StackAccess::Locked {
            bank: Bank::Gp,
            index: 0,
            displacement: 0,
            width: 8,
            extended: false,
        },
        StackAccess::Callee {
            register: 3,
            displacement: 0,
            width: 8,
            extended: false,
        },
        StackAccess::Callee {
            register: 15,
            displacement: 0,
            width: 8,
            extended: false,
        },
        StackAccess::call_arg(0, 8),
        StackAccess::CallArg {
            offset: 8,
            width: 8,
            extended: true,
        },
    ];
    let plan = layout_frame(&allocation, &callee, &accesses, false).unwrap();
    assert_eq!(
        layout_frame(&allocation, &callee, &accesses, false).unwrap(),
        plan
    );
    assert_eq!(plan.local_frame_size, 32);
    assert_eq!(plan.call_arg_area, 16);
    assert_eq!(plan.frame_size, 48);
    assert!(!plan.uses_simd);
    assert_eq!(plan.regions.len(), 5);
    assert!(
        plan.regions
            .iter()
            .all(|region| region.address.base == AddressBase::FramePointer)
    );
    assert_eq!(placed(&plan, RegionKind::Spill(spilled)).byte_size, 8);
    assert_eq!(
        placed(&plan, RegionKind::Spill(spilled)).address,
        frame_address(-24, 48, false)
    );
    assert_eq!(
        placed(
            &plan,
            RegionKind::Locked {
                bank: Bank::Gp,
                index: 0,
            }
        )
        .address,
        frame_address(-16, 48, false)
    );
    assert_eq!(
        placed(
            &plan,
            RegionKind::Locked {
                bank: Bank::Gp,
                index: 0,
            }
        )
        .byte_size,
        16
    );
    assert_eq!(
        placed(
            &plan,
            RegionKind::Pin {
                bank: Bank::Fp,
                index: 0,
            }
        )
        .address,
        frame_address(-24, 48, false)
    );
    assert_eq!(
        placed(&plan, RegionKind::Callee(3)).address,
        frame_address(-16, 48, false)
    );
    assert_eq!(
        placed(&plan, RegionKind::Callee(15)).address,
        frame_address(-8, 48, false)
    );
    assert_eq!(plan.accesses[0], frame_address(-24, 48, false));
    assert_eq!(plan.accesses[1], frame_address(-20, 48, false));
    assert_eq!(plan.accesses[2], frame_address(-16, 48, false));
    assert_eq!(plan.accesses[3], frame_address(-16, 48, false));
    assert_eq!(plan.accesses[4], frame_address(-8, 48, false));
    assert_eq!(plan.accesses[5], frame_address(-48, 48, false));
    assert_eq!(plan.accesses[5].offset_from_sp, 0);
    assert_eq!(plan.accesses[6], frame_address(-40, 48, true));
    assert_eq!(plan.accesses[6].offset_from_sp, 8);
    assert_eq!(plan.accesses[6].base, AddressBase::ExtendedFramePointer);

    let quiet = layout_frame(&allocation, &callee, &[], false).unwrap();
    assert_eq!(quiet.call_arg_area, 0);
    assert_eq!(quiet.frame_size, 32);
    assert!(quiet.accesses.is_empty());
    assert_eq!(
        placed(&quiet, RegionKind::Spill(spilled)).address,
        frame_address(-24, 32, false)
    );

    let simd = layout_frame(&allocation, &callee, &[StackAccess::call_arg(8, 8)], true).unwrap();
    assert!(simd.uses_simd);
    assert_eq!(simd.local_frame_size, 32);
    assert_eq!(simd.call_arg_area, 32);
    assert_eq!(simd.frame_size, 64);
    assert_eq!(simd.accesses[0], frame_address(-56, 64, false));
    assert_eq!(simd.accesses[0].offset_from_sp, 8);
    assert_eq!(
        placed(&simd, RegionKind::Spill(spilled))
            .address
            .offset_from_fp,
        -24
    );
}

#[test]
fn outgoing_arguments_sit_below_a_grown_callee_frame() {
    let rbx = gp(1);
    let r15 = gp(2);
    let spilled = gp(3);
    let procedure = code([
        block(
            [
                op(spilled, Role::Def),
                op(rbx, Role::Def),
                op(r15, Role::Def),
            ],
            [1],
        ),
        block(
            [
                op(rbx, Role::Use),
                op(r15, Role::Use),
                op(spilled, Role::Use),
            ],
            [],
        ),
    ]);
    let options = AllocateOptions {
        gp: budget(&[3, 15], &[(rbx, 3), (r15, 15)], &[(spilled, 8)]),
        locked: vec![LockedSlot {
            byte_size: 8,
            alignment: 8,
        }],
        ..AllocateOptions::default()
    };
    let allocation = allocate(&procedure, &options).unwrap();
    verify_allocation(&procedure, &options, &allocation).unwrap();
    let rewrite = rewrite_spills(&procedure, &options, &allocation).unwrap();
    let callee = plan_callee_saves(&procedure, &allocation, &rewrite).unwrap();
    assert_eq!(allocation.frame_size, 16);
    assert_eq!(
        allocation.gp.frame.slot(spilled).unwrap().offset_from_fp,
        -16
    );
    assert_eq!(allocation.gp.frame.locked[0].offset_from_fp, -8);
    assert_eq!(callee.frame_size, 32);
    assert_eq!(callee.slot_offset_from_fp, -32);
    assert_eq!(callee.saves[0].register, 3);
    assert_eq!(callee.saves[0].offset_from_fp, -32);
    assert_eq!(callee.saves[1].register, 15);
    assert_eq!(callee.saves[1].offset_from_fp, -24);

    let plan = layout_frame(&allocation, &callee, &[StackAccess::call_arg(0, 8)], false).unwrap();
    assert_eq!(plan.local_frame_size, 32);
    assert_eq!(plan.call_arg_area, 16);
    assert_eq!(plan.frame_size, 48);
    assert_eq!(
        placed(&plan, RegionKind::Spill(spilled)).address,
        frame_address(-16, 48, false)
    );
    assert_eq!(
        placed(
            &plan,
            RegionKind::Locked {
                bank: Bank::Gp,
                index: 0,
            }
        )
        .address,
        frame_address(-8, 48, false)
    );
    assert_eq!(
        placed(
            &plan,
            RegionKind::Pin {
                bank: Bank::Fp,
                index: 0,
            }
        )
        .address,
        frame_address(-16, 48, false)
    );
    assert_eq!(
        placed(&plan, RegionKind::Callee(3)).address,
        frame_address(-32, 48, false)
    );
    assert_eq!(
        placed(&plan, RegionKind::Callee(15)).address,
        frame_address(-24, 48, false)
    );
    assert_eq!(plan.accesses[0], frame_address(-48, 48, false));
    assert_eq!(plan.accesses[0].offset_from_sp, 0);
    assert!(!occupied(-32, 32, -48, 16));
}

#[test]
fn call_argument_area_is_the_aligned_max_of_each_request() {
    assert_eq!(conservative_call_arg_bytes(false), 8);
    assert_eq!(conservative_call_arg_bytes(true), 16);
    let allocation = plain_frame(0);
    let callee = idle_callee(0);

    let one = layout_frame(&allocation, &callee, &[StackAccess::call_arg(0, 8)], false).unwrap();
    assert_eq!(one.local_frame_size, 0);
    assert_eq!(one.call_arg_area, 16);
    assert_eq!(one.frame_size, 16);
    assert_eq!(one.accesses[0], frame_address(-16, 16, false));
    assert_eq!(one.accesses[0].offset_from_sp, 0);

    let wide = layout_frame(&allocation, &callee, &[StackAccess::call_arg(0, 16)], false).unwrap();
    assert_eq!(wide.call_arg_area, 16);
    assert_eq!(wide.accesses[0], frame_address(-16, 16, false));

    let pair = layout_frame(
        &allocation,
        &callee,
        &[StackAccess::call_arg(0, 8), StackAccess::call_arg(24, 8)],
        false,
    )
    .unwrap();
    assert_eq!(pair.call_arg_area, 32);
    assert_eq!(pair.frame_size, 32);
    assert_eq!(pair.accesses[0], frame_address(-32, 32, false));
    assert_eq!(pair.accesses[1], frame_address(-8, 32, false));
    assert_eq!(pair.accesses[1].offset_from_sp, 24);

    let simd = layout_frame(&allocation, &callee, &[StackAccess::call_arg(8, 8)], true).unwrap();
    assert_eq!(simd.call_arg_area, 32);
    assert_eq!(simd.accesses[0], frame_address(-24, 32, false));
    assert_eq!(simd.accesses[0].offset_from_sp, 8);

    let simd_wide =
        layout_frame(&allocation, &callee, &[StackAccess::call_arg(8, 16)], true).unwrap();
    assert_eq!(simd_wide.call_arg_area, 32);
    assert_eq!(simd_wide.accesses[0].offset_from_fp, -24);

    let past =
        layout_frame(&allocation, &callee, &[StackAccess::call_arg(8, 16)], false).unwrap_err();
    assert_frame_error(
        past,
        FrameError::OutOfSlot,
        "stack access is outside its slot",
    );

    let narrow = layout_frame(&allocation, &callee, &[StackAccess::call_arg(4, 8)], false).unwrap();
    assert_eq!(narrow.call_arg_area, 16);
    assert_eq!(narrow.accesses[0].offset_from_fp, -12);
    assert_eq!(narrow.accesses[0].offset_from_sp, 4);

    let kept = layout_frame(&plain_frame(16), &idle_callee(16), &[], false).unwrap();
    assert_eq!(kept.call_arg_area, 0);
    assert_eq!(kept.frame_size, kept.local_frame_size);
}

#[test]
fn frame_addresses_stay_inside_slots_and_fit_i32() {
    let tmp = gp(4);
    let mut allocation = plain_frame(16);
    allocation.gp.frame.slots.insert(tmp, spill_at(-16, 16));
    let callee = idle_callee(16);
    for width in [1, 2, 4, 8, 16] {
        let plan = layout_frame(
            &allocation,
            &callee,
            &[StackAccess::spill(tmp, 0, width)],
            false,
        )
        .unwrap();
        assert_eq!(plan.accesses[0], frame_address(-16, 16, false));
        assert_eq!(plan.call_arg_area, 0);
    }
    let extended = StackAccess::Spill {
        tmp,
        displacement: 2,
        width: 2,
        extended: true,
        zero_def: false,
    };
    let plan = layout_frame(&allocation, &callee, &[extended], false).unwrap();
    assert_eq!(plan.accesses[0], frame_address(-14, 16, true));
    let covered = StackAccess::Spill {
        tmp,
        displacement: 0,
        width: 16,
        extended: false,
        zero_def: true,
    };
    let plan = layout_frame(&allocation, &callee, &[covered], false).unwrap();
    assert_eq!(plan.accesses[0], frame_address(-16, 16, false));
    let partial = StackAccess::Spill {
        tmp,
        displacement: 0,
        width: 8,
        extended: false,
        zero_def: true,
    };
    assert_frame_error(
        layout_frame(&allocation, &callee, &[partial], false).unwrap_err(),
        FrameError::PartialZeroDef {
            tmp,
            slot_size: 16,
            width: 8,
        },
        "zero-def of gp4 writes 8 bytes of a 16-byte spill",
    );
    assert_frame_error(
        layout_frame(
            &allocation,
            &callee,
            &[StackAccess::spill(tmp, 1, 16)],
            false,
        )
        .unwrap_err(),
        FrameError::OutOfSlot,
        "stack access is outside its slot",
    );

    let mut allocation = plain_frame(32);
    allocation.gp.frame.slots.insert(tmp, spill_at(-24, 8));
    let callee = idle_callee(32);
    let plan = layout_frame(
        &allocation,
        &callee,
        &[StackAccess::spill(tmp, 4, 4)],
        false,
    )
    .unwrap();
    assert_eq!(plan.accesses[0], frame_address(-20, 32, false));
    assert_eq!(plan.accesses[0].offset_from_sp, 12);
    assert_frame_error(
        layout_frame(
            &allocation,
            &callee,
            &[StackAccess::spill(tmp, 8, 1)],
            false,
        )
        .unwrap_err(),
        FrameError::OutOfSlot,
        "stack access is outside its slot",
    );
    assert_frame_error(
        layout_frame(
            &allocation,
            &callee,
            &[StackAccess::spill(tmp, -1, 1)],
            false,
        )
        .unwrap_err(),
        FrameError::OutOfSlot,
        "stack access is outside its slot",
    );

    let spilled = gp(4);
    let mut allocation = plain_frame(16);
    allocation.gp.frame.slots.insert(spilled, spill_at(-8, 8));
    let callee = idle_callee(16);
    let mut state = 0x1234_5678u32;
    for _ in 0..8 {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        let choices = [0u32, 8, 16, 24];
        let first = choices[(state as usize) % 4];
        let second = choices[((state >> 3) as usize) % 4];
        let uses_simd = state & 1 == 1;
        let mut requested = vec![first];
        if second != first {
            requested.push(second);
        }
        let mut accesses = vec![StackAccess::spill(spilled, 0, 8)];
        for &offset in &requested {
            accesses.push(StackAccess::call_arg(offset, 8));
        }
        let area = reserved_call_area(&requested, uses_simd);
        let frame_size = 16 + area;
        let plan = layout_frame(&allocation, &callee, &accesses, uses_simd).unwrap();
        assert_eq!(plan.local_frame_size, 16);
        assert_eq!(plan.call_arg_area, area);
        assert_eq!(plan.frame_size, frame_size);
        assert!(plan.frame_size.is_multiple_of(16));
        assert_eq!(plan.accesses[0], frame_address(-8, frame_size, false));
        assert!(!occupied(-8, 8, -i64::from(frame_size), area));
        for (access, &offset) in plan.accesses[1..].iter().zip(&requested) {
            let start = i64::from(offset) - i64::from(frame_size);
            assert_eq!(access.base, AddressBase::FramePointer);
            assert_eq!(access.offset_from_sp, i32::try_from(offset).unwrap());
            assert_eq!(
                i64::from(access.offset_from_fp) + i64::from(frame_size),
                i64::from(offset)
            );
            assert!(!occupied(-8, 8, start, 8));
            assert!(start >= -i64::from(frame_size));
            assert!(start + 8 <= -16);
        }
    }
}

#[test]
fn frame_layout_rejects_a_broken_frame() {
    let slot_message = "stack slot is not an aligned range inside the frame";
    let alias_message = "stack regions that must stay apart overlap";
    let overflow_message = "stack address or frame size overflowed";
    let callee_message = "callee-save slot does not contain its registers";
    assert_frame_error(
        layout_frame(&plain_frame(8), &idle_callee(0), &[], false).unwrap_err(),
        FrameError::Align { frame_size: 8 },
        "frame size 8 is not a multiple of the stack alignment",
    );
    assert_frame_error(
        layout_frame(&plain_frame(0), &idle_callee(8), &[], false).unwrap_err(),
        FrameError::Align { frame_size: 8 },
        "frame size 8 is not a multiple of the stack alignment",
    );
    let mut unaligned_bank = plain_frame(16);
    unaligned_bank.gp.frame.frame_size = 8;
    assert_frame_error(
        layout_frame(&unaligned_bank, &idle_callee(16), &[], false).unwrap_err(),
        FrameError::Align { frame_size: 8 },
        "frame size 8 is not a multiple of the stack alignment",
    );

    let mut tagged = plain_frame(0);
    tagged.gp.frame.bank = Bank::Fp;
    assert_frame_error(
        layout_frame(&tagged, &idle_callee(0), &[], false).unwrap_err(),
        FrameError::Bank { bank: Bank::Gp },
        "gp frame does not match the allocation frame",
    );
    let mut oversized = plain_frame(16);
    oversized.fp.frame.frame_size = 32;
    assert_frame_error(
        layout_frame(&oversized, &idle_callee(16), &[], false).unwrap_err(),
        FrameError::Bank { bank: Bank::Fp },
        "fp frame does not match the allocation frame",
    );

    let mut past = plain_frame(32);
    past.gp.frame.frame_size = 16;
    past.gp.frame.slots.insert(gp(1), spill_at(-24, 8));
    assert_frame_error(
        layout_frame(&past, &idle_callee(32), &[], false).unwrap_err(),
        FrameError::Slot,
        slot_message,
    );
    let mut crooked = plain_frame(32);
    crooked.gp.frame.slots.insert(
        gp(1),
        SpillSlot {
            byte_size: 8,
            alignment: 16,
            offset_from_fp: -24,
        },
    );
    assert_frame_error(
        layout_frame(&crooked, &idle_callee(32), &[], false).unwrap_err(),
        FrameError::Slot,
        slot_message,
    );
    let mut positive = plain_frame(16);
    positive.gp.frame.slots.insert(
        gp(1),
        SpillSlot {
            byte_size: 8,
            alignment: 8,
            offset_from_fp: 0,
        },
    );
    assert_frame_error(
        layout_frame(&positive, &idle_callee(16), &[], false).unwrap_err(),
        FrameError::Slot,
        slot_message,
    );
    let mut empty_slot = plain_frame(16);
    empty_slot.gp.frame.slots.insert(
        gp(1),
        SpillSlot {
            byte_size: 0,
            alignment: 1,
            offset_from_fp: -8,
        },
    );
    assert_frame_error(
        layout_frame(&empty_slot, &idle_callee(16), &[], false).unwrap_err(),
        FrameError::Slot,
        slot_message,
    );
    let mut crossed_bank = plain_frame(16);
    crossed_bank.gp.frame.slots.insert(fp(1), spill_at(-8, 8));
    assert_frame_error(
        layout_frame(&crossed_bank, &idle_callee(16), &[], false).unwrap_err(),
        FrameError::Slot,
        slot_message,
    );

    assert_frame_error(
        layout_frame(
            &plain_frame(0),
            &idle_callee(0),
            &[StackAccess::call_arg(0, 3)],
            false,
        )
        .unwrap_err(),
        FrameError::Width { width: 3 },
        "stack access width 3 is not 1, 2, 4, 8, or 16",
    );
    assert_frame_error(
        layout_frame(
            &plain_frame(0),
            &idle_callee(0),
            &[StackAccess::call_arg(0, 0)],
            false,
        )
        .unwrap_err(),
        FrameError::Width { width: 0 },
        "stack access width 0 is not 1, 2, 4, 8, or 16",
    );
    let missing = "stack access names a slot that is not on the frame";
    assert_frame_error(
        layout_frame(
            &plain_frame(0),
            &idle_callee(0),
            &[StackAccess::spill(gp(9), 0, 8)],
            false,
        )
        .unwrap_err(),
        FrameError::Missing,
        missing,
    );
    assert_frame_error(
        layout_frame(
            &plain_frame(0),
            &idle_callee(0),
            &[StackAccess::Locked {
                bank: Bank::Gp,
                index: 1,
                displacement: 0,
                width: 8,
                extended: false,
            }],
            false,
        )
        .unwrap_err(),
        FrameError::Missing,
        missing,
    );
    assert_frame_error(
        layout_frame(
            &plain_frame(0),
            &idle_callee(0),
            &[StackAccess::Callee {
                register: 3,
                displacement: 0,
                width: 8,
                extended: false,
            }],
            false,
        )
        .unwrap_err(),
        FrameError::Missing,
        missing,
    );

    // 2147483664 is 16-aligned and above i32::MAX. A call argument then has
    // frame-pointer displacement -(2147483664 + 16), and a slot at -8 has
    // stack-pointer displacement 2147483656. Neither fits in i32.
    let huge = 2_147_483_664;
    assert_frame_error(
        layout_frame(
            &plain_frame(huge),
            &idle_callee(huge),
            &[StackAccess::call_arg(0, 8)],
            false,
        )
        .unwrap_err(),
        FrameError::Overflow,
        overflow_message,
    );
    let mut sp_only = plain_frame(huge);
    sp_only.gp.frame.slots.insert(gp(1), spill_at(-8, 8));
    assert_frame_error(
        layout_frame(&sp_only, &idle_callee(huge), &[], false).unwrap_err(),
        FrameError::Overflow,
        overflow_message,
    );
    let limit = 4_294_967_280;
    assert_frame_error(
        layout_frame(
            &plain_frame(limit),
            &idle_callee(limit),
            &[StackAccess::call_arg(0, 8)],
            false,
        )
        .unwrap_err(),
        FrameError::Overflow,
        overflow_message,
    );
    assert_frame_error(
        layout_frame(
            &plain_frame(0),
            &idle_callee(0),
            &[StackAccess::call_arg(u32::MAX, 8)],
            false,
        )
        .unwrap_err(),
        FrameError::Overflow,
        overflow_message,
    );
    assert_frame_error(
        layout_frame(
            &plain_frame(0),
            &idle_callee(0),
            &[StackAccess::call_arg(limit, 8)],
            false,
        )
        .unwrap_err(),
        FrameError::Overflow,
        overflow_message,
    );

    let mut cross = plain_frame(16);
    cross.fp.frame.frame_size = 16;
    cross.gp.frame.slots.insert(gp(1), spill_at(-8, 8));
    cross.fp.frame.slots.insert(fp(1), spill_at(-8, 8));
    assert_frame_error(
        layout_frame(&cross, &idle_callee(16), &[], false).unwrap_err(),
        FrameError::Alias,
        alias_message,
    );
    let mut locked_spill = plain_frame(16);
    locked_spill.gp.frame.slots.insert(gp(1), spill_at(-16, 8));
    locked_spill.gp.frame.locked.push(pin_at(-16, 16));
    assert_frame_error(
        layout_frame(&locked_spill, &idle_callee(16), &[], false).unwrap_err(),
        FrameError::Alias,
        alias_message,
    );
    let mut locked_pin = plain_frame(16);
    locked_pin.gp.frame.locked.push(pin_at(-16, 16));
    locked_pin.gp.frame.pinned.push(pin_at(-16, 16));
    assert_frame_error(
        layout_frame(&locked_pin, &idle_callee(16), &[], false).unwrap_err(),
        FrameError::Alias,
        alias_message,
    );
    let mut two_locks = plain_frame(16);
    two_locks.gp.frame.locked.push(pin_at(-16, 16));
    two_locks.gp.frame.locked.push(pin_at(-8, 8));
    assert_frame_error(
        layout_frame(&two_locks, &idle_callee(16), &[], false).unwrap_err(),
        FrameError::Alias,
        alias_message,
    );
    let mut partial_pin = plain_frame(16);
    partial_pin.fp.frame.frame_size = 16;
    partial_pin.gp.frame.slots.insert(gp(1), spill_at(-16, 8));
    partial_pin.fp.frame.pinned.push(pin_at(-16, 16));
    assert_frame_error(
        layout_frame(&partial_pin, &idle_callee(16), &[], false).unwrap_err(),
        FrameError::Alias,
        alias_message,
    );

    let mut echo = plain_frame(16);
    echo.fp.frame.frame_size = 16;
    echo.gp.frame.slots.insert(gp(1), spill_at(-8, 8));
    echo.fp.frame.pinned.push(pin_at(-8, 8));
    let echoed = layout_frame(&echo, &idle_callee(16), &[], false).unwrap();
    assert_eq!(echoed.regions.len(), 2);
    assert_eq!(echoed.regions[0].address, echoed.regions[1].address);

    let mut pins = plain_frame(16);
    pins.fp.frame.frame_size = 16;
    let pin = pin_at(-16, 16);
    pins.gp.frame.pinned.push(pin);
    pins.gp.frame.pinned.push(pin_at(-8, 8));
    pins.fp.frame.pinned.push(pin);
    let shared_pins = layout_frame(&pins, &idle_callee(16), &[], false).unwrap();
    assert_eq!(shared_pins.regions.len(), 3);

    let mut shared = plain_frame(16);
    shared.gp.frame.slots.insert(gp(1), spill_at(-8, 8));
    shared.gp.frame.slots.insert(gp(2), spill_at(-8, 8));
    let shared = layout_frame(&shared, &idle_callee(16), &[], false).unwrap();
    assert_eq!(shared.regions.len(), 2);
    assert_eq!(shared.regions[0].address, shared.regions[1].address);

    let mut saved = idle_callee(0);
    saved.saves.push(CalleeSave {
        register: 3,
        offset_from_fp: -8,
        byte_size: 8,
    });
    assert_frame_error(
        layout_frame(&plain_frame(0), &saved, &[], false).unwrap_err(),
        FrameError::Callee,
        callee_message,
    );
    assert_frame_error(
        layout_frame(
            &plain_frame(16),
            &CalleeSavePlan {
                saves: Vec::new(),
                restores: Vec::new(),
                slot_offset_from_fp: -16,
                slot_byte_size: 16,
                slot_alignment: 16,
                frame_size: 16,
            },
            &[],
            false,
        )
        .unwrap_err(),
        FrameError::Callee,
        callee_message,
    );
    assert_frame_error(
        layout_frame(
            &plain_frame(16),
            &CalleeSavePlan {
                saves: vec![CalleeSave {
                    register: 3,
                    offset_from_fp: -16,
                    byte_size: 8,
                }],
                restores: Vec::new(),
                slot_offset_from_fp: -16,
                slot_byte_size: 16,
                slot_alignment: 8,
                frame_size: 16,
            },
            &[],
            false,
        )
        .unwrap_err(),
        FrameError::Callee,
        callee_message,
    );
    assert_frame_error(
        layout_frame(
            &plain_frame(16),
            &CalleeSavePlan {
                saves: vec![
                    CalleeSave {
                        register: 3,
                        offset_from_fp: -16,
                        byte_size: 8,
                    },
                    CalleeSave {
                        register: 3,
                        offset_from_fp: -8,
                        byte_size: 8,
                    },
                ],
                restores: Vec::new(),
                slot_offset_from_fp: -16,
                slot_byte_size: 16,
                slot_alignment: 16,
                frame_size: 16,
            },
            &[],
            false,
        )
        .unwrap_err(),
        FrameError::Callee,
        callee_message,
    );
    assert_frame_error(
        layout_frame(
            &plain_frame(32),
            &CalleeSavePlan {
                saves: vec![CalleeSave {
                    register: 3,
                    offset_from_fp: -24,
                    byte_size: 8,
                }],
                restores: Vec::new(),
                slot_offset_from_fp: -16,
                slot_byte_size: 16,
                slot_alignment: 16,
                frame_size: 32,
            },
            &[],
            false,
        )
        .unwrap_err(),
        FrameError::Callee,
        callee_message,
    );
    assert_frame_error(
        layout_frame(
            &plain_frame(16),
            &CalleeSavePlan {
                saves: vec![CalleeSave {
                    register: 3,
                    offset_from_fp: -8,
                    byte_size: 4,
                }],
                restores: Vec::new(),
                slot_offset_from_fp: -8,
                slot_byte_size: 8,
                slot_alignment: 8,
                frame_size: 16,
            },
            &[],
            false,
        )
        .unwrap_err(),
        FrameError::Callee,
        callee_message,
    );
    let mut overlap = plain_frame(16);
    overlap.gp.frame.slots.insert(gp(1), spill_at(-16, 8));
    assert_frame_error(
        layout_frame(
            &overlap,
            &CalleeSavePlan {
                saves: vec![CalleeSave {
                    register: 3,
                    offset_from_fp: -16,
                    byte_size: 8,
                }],
                restores: Vec::new(),
                slot_offset_from_fp: -16,
                slot_byte_size: 16,
                slot_alignment: 16,
                frame_size: 16,
            },
            &[],
            false,
        )
        .unwrap_err(),
        FrameError::Alias,
        alias_message,
    );

    let mut matched = plain_frame(16);
    matched.gp.frame.locked.push(pin_at(-16, 16));
    let matched_plan = layout_frame(
        &matched,
        &CalleeSavePlan {
            saves: vec![
                CalleeSave {
                    register: 3,
                    offset_from_fp: -16,
                    byte_size: 8,
                },
                CalleeSave {
                    register: 15,
                    offset_from_fp: -8,
                    byte_size: 8,
                },
            ],
            restores: Vec::new(),
            slot_offset_from_fp: -16,
            slot_byte_size: 16,
            slot_alignment: 16,
            frame_size: 16,
        },
        &[StackAccess::call_arg(0, 8)],
        false,
    )
    .unwrap();
    assert_eq!(matched_plan.frame_size, 32);
    assert_eq!(
        placed(&matched_plan, RegionKind::Callee(3)).address,
        frame_address(-16, 32, false)
    );
    assert_eq!(matched_plan.accesses[0], frame_address(-32, 32, false));
    assert_frame_error(
        FrameError::ZeroDef,
        FrameError::ZeroDef,
        "partial zero-def is only defined for a spill",
    );
}

fn assert_ccall(err: CCallError, expected: CCallError, message: &str) {
    assert_eq!(err, expected);
    assert_eq!(err.to_string(), message);
    assert!(std::error::Error::source(&err).is_none());
}

fn sysv(args: &[CValue], result: CReturn) -> CCallPlan {
    place_c_call(CallingConvention::LinuxX64SysV, args, result).unwrap()
}

fn c_values(value: CValue, count: usize) -> Vec<CValue> {
    vec![value; count]
}

fn gp_place(index: u32, width: u32) -> CPlace {
    CPlace::Reg {
        tmp: gp(index),
        width,
    }
}

fn fp_place(index: u32, width: u32) -> CPlace {
    CPlace::Reg {
        tmp: fp(index),
        width,
    }
}

fn stack_place(bank: Bank, offset: u32, slot: u32, width: u32) -> CPlace {
    CPlace::Stack {
        bank,
        offset,
        slot,
        width,
    }
}

fn abi_scratch() -> ShuffleScratch {
    ShuffleScratch {
        gp: vec![gp(CCALL_SCRATCH_GPR), gp(11)],
        fp: vec![fp(8)],
    }
}

fn run_moves(steps: &[ShuffleStep], seed: &[(ShuffleLoc, u32)]) -> BTreeMap<ShuffleLoc, u32> {
    let mut memory: BTreeMap<ShuffleLoc, u32> = seed.iter().copied().collect();
    for step in steps {
        let value = memory[&step.src];
        memory.insert(step.dst, value);
    }
    memory
}

fn assert_parallel_copies(
    steps: &[ShuffleStep],
    copies: &[ParallelCopy],
    seed: &[(ShuffleLoc, u32)],
) {
    let initial: BTreeMap<ShuffleLoc, u32> = seed.iter().copied().collect();
    let after = run_moves(steps, seed);
    for copy in copies {
        assert_eq!(after[&copy.dst], initial[&copy.src]);
    }
}

fn gp_seed(values: &[(u32, u32)], slots: &[(u32, u32)]) -> Vec<(ShuffleLoc, u32)> {
    let mut seed = Vec::new();
    for reg in 0..16u32 {
        seed.push((ShuffleLoc::reg(gp(reg)), 0));
    }
    for &(reg, value) in values {
        seed.push((ShuffleLoc::reg(gp(reg)), value));
    }
    for &(index, value) in slots {
        seed.push((ShuffleLoc::slot(Bank::Gp, index), value));
    }
    seed
}

#[test]
fn sysv_puts_the_first_scalar_arguments_in_registers() {
    let expected_gp = [7u32, 6, 2, 1, 8, 9];
    assert_eq!(GP_ARGUMENT_REGISTERS, expected_gp);
    assert_eq!(FP_ARGUMENT_REGISTERS, [0, 1, 2, 3, 4, 5, 6, 7]);
    assert!(!GP_ARGUMENT_REGISTERS.contains(&CCALL_SCRATCH_GPR));

    let ints = sysv(&c_values(CValue::Int64, 6), CReturn::Value(CValue::Void));
    for (place, reg) in ints.args.iter().zip(expected_gp) {
        assert_eq!(*place, gp_place(reg, 8));
    }
    assert_eq!(ints.stack_bytes, 0);
    assert_eq!(ints.call_arg_area, 0);
    assert!(ints.results.is_empty());
    assert_eq!(ints.convention, CallingConvention::LinuxX64SysV);
    let again = sysv(&c_values(CValue::Int64, 6), CReturn::Value(CValue::Void));
    assert_eq!(ints, again);

    let floats = sysv(&c_values(CValue::Float, 8), CReturn::Value(CValue::Void));
    for (index, place) in floats.args.iter().enumerate() {
        assert_eq!(*place, fp_place(u32::try_from(index).unwrap(), 4));
    }
    assert_eq!(floats.stack_bytes, 0);

    let narrow = sysv(
        &[CValue::Int32, CValue::Float],
        CReturn::Value(CValue::Void),
    );
    assert_eq!(narrow.args[0], gp_place(7, 4));
    assert_eq!(narrow.args[1], fp_place(0, 4));
}

#[test]
fn sysv_spills_overflow_arguments_onto_eight_byte_slots() {
    let seven = sysv(&c_values(CValue::Int64, 7), CReturn::Value(CValue::Void));
    assert_eq!(seven.args[6], stack_place(Bank::Gp, 0, 0, 8));
    assert_eq!(seven.stack_bytes, 8);
    assert_eq!(seven.call_arg_area, 16);

    let eight = sysv(&c_values(CValue::Int32, 8), CReturn::Value(CValue::Void));
    assert_eq!(eight.args[6], stack_place(Bank::Gp, 0, 0, 4));
    assert_eq!(eight.args[7], stack_place(Bank::Gp, 8, 1, 4));
    assert_eq!(eight.stack_bytes, 16);
    assert_eq!(eight.call_arg_area, 16);
    assert_eq!(eight.args[7].width(), 4);

    let ninth = sysv(&c_values(CValue::Double, 9), CReturn::Value(CValue::Void));
    assert_eq!(ninth.args[8], stack_place(Bank::Fp, 0, 0, 8));
    assert_eq!(ninth.call_arg_area, 16);

    let nine_ints = sysv(&c_values(CValue::Int64, 9), CReturn::Value(CValue::Void));
    assert_eq!(nine_ints.args[8], stack_place(Bank::Gp, 16, 2, 8));
    assert_eq!(nine_ints.stack_bytes, 24);
    assert_eq!(nine_ints.call_arg_area, 32);

    let full = sysv(
        &c_values(CValue::Int64, MAX_C_ARGUMENTS),
        CReturn::Value(CValue::Void),
    );
    assert_eq!(full.args.len(), MAX_C_ARGUMENTS);
    assert_eq!(full.stack_bytes, 464);
    assert_eq!(full.call_arg_area, 464);
    assert!(full.call_arg_area.is_multiple_of(16));
    for place in &full.args {
        if let CPlace::Stack { offset, .. } = place {
            assert!(offset.is_multiple_of(8));
        }
    }
}

#[test]
fn sysv_keeps_integer_and_float_registers_independent() {
    let mut args = c_values(CValue::Int64, 6);
    args.push(CValue::Double);
    args.push(CValue::Int64);
    let mixed = sysv(&args, CReturn::Value(CValue::Void));
    assert_eq!(mixed.args[6], fp_place(0, 8));
    assert_eq!(mixed.args[7], stack_place(Bank::Gp, 0, 0, 8));

    let mut doubles = c_values(CValue::Double, 8);
    doubles.push(CValue::Int64);
    let int_after = sysv(&doubles, CReturn::Value(CValue::Void));
    assert_eq!(int_after.args[8], gp_place(7, 8));
    assert_eq!(int_after.stack_bytes, 0);

    let mut both = c_values(CValue::Int64, 6);
    both.extend(c_values(CValue::Double, 8));
    both.push(CValue::Int64);
    both.push(CValue::Double);
    let spilled = sysv(&both, CReturn::Value(CValue::Void));
    assert_eq!(spilled.args[14], stack_place(Bank::Gp, 0, 0, 8));
    assert_eq!(spilled.args[15], stack_place(Bank::Fp, 8, 1, 8));
    assert_eq!(spilled.stack_bytes, 16);
    assert_eq!(spilled.call_arg_area, 16);
}

#[test]
fn sysv_returns_in_rax_xmm0_or_the_pointer_pair() {
    assert!(sysv(&[], CReturn::Value(CValue::Void)).results.is_empty());
    assert_eq!(
        sysv(&[], CReturn::Value(CValue::Int32)).results,
        vec![gp_place(RETURN_GPR, 4)]
    );
    assert_eq!(
        sysv(&[], CReturn::Value(CValue::Int64)).results,
        vec![gp_place(RETURN_GPR, 8)]
    );
    assert_eq!(
        sysv(&[], CReturn::Value(CValue::Float)).results,
        vec![fp_place(RETURN_FPR, 4)]
    );
    assert_eq!(
        sysv(&[], CReturn::Value(CValue::Double)).results,
        vec![fp_place(RETURN_FPR, 8)]
    );
    let pair = CReturn::Pair(CValue::Int64, CValue::Int64);
    assert_eq!(
        sysv(&[], pair).results,
        vec![gp_place(RETURN_GPR, 8), gp_place(RETURN_GPR2, 8)]
    );
    assert_eq!(
        sysv(&[], CReturn::Pair(CValue::Int32, CValue::Int64)).results,
        vec![gp_place(RETURN_GPR, 8), gp_place(RETURN_GPR2, 8)]
    );
    assert_eq!(
        c_call_result(CReturn::Value(CValue::Double), 0).unwrap(),
        fp_place(RETURN_FPR, 8)
    );
    assert_ccall(
        c_call_result(CReturn::Value(CValue::Int64), 1).unwrap_err(),
        CCallError::ResultIndex { index: 1, count: 1 },
        "result 1 is past the 1 c results",
    );
    assert_ccall(
        c_call_result(pair, 2).unwrap_err(),
        CCallError::ResultIndex { index: 2, count: 2 },
        "result 2 is past the 2 c results",
    );
    assert_ccall(
        c_call_result(CReturn::Value(CValue::Void), 0).unwrap_err(),
        CCallError::ResultIndex { index: 0, count: 0 },
        "result 0 is past the 0 c results",
    );
}

#[test]
fn sysv_caller_saves_omit_rax_rdx_and_xmm0() {
    let plan = sysv(&[], CReturn::Value(CValue::Int32));
    let callee = [3u32, 12, 13, 14, 15];
    let stack = [4u32, 5];
    let expected_gp: Vec<u32> = (0..16)
        .filter(|reg| !callee.contains(reg) && !stack.contains(reg))
        .collect();
    assert_eq!(plan.caller_saves_gp, expected_gp);
    assert_eq!(plan.caller_saves_gp, SCALAR_CALLER_SAVES_GP.to_vec());
    assert_eq!(plan.caller_saves_fp, (0..16).collect::<Vec<_>>());
    assert!(plan.caller_saves_fp.contains(&15));
    let expected_clobber_gp: Vec<u32> = expected_gp
        .into_iter()
        .filter(|reg| *reg != RETURN_GPR && *reg != RETURN_GPR2)
        .collect();
    assert_eq!(plan.clobbers_gp, expected_clobber_gp);
    assert_eq!(plan.clobbers_gp, CCALL_CLOBBERS_GP.to_vec());
    assert!(!plan.clobbers_gp.contains(&RETURN_GPR));
    assert!(!plan.clobbers_gp.contains(&RETURN_GPR2));
    assert!(plan.clobbers_gp.contains(&CCALL_SCRATCH_GPR));
    assert!(plan.clobbers_gp.contains(&11));
    assert!(!plan.clobbers_gp.contains(&3));
    assert!(!plan.clobbers_gp.contains(&5));
    assert_eq!(plan.clobbers_fp, (1..16).collect::<Vec<_>>());
    assert_eq!(plan.clobbers_fp, CCALL_CLOBBERS_FP.to_vec());
    assert!(!plan.clobbers_fp.contains(&RETURN_FPR));
    assert!(plan.clobbers_fp.contains(&15));
    assert_eq!(plan.results[0].bank(), Bank::Gp);
}

#[test]
fn sysv_stack_arguments_resolve_below_the_local_frame() {
    let seven = sysv(&c_values(CValue::Int64, 7), CReturn::Value(CValue::Void));
    let accesses = call_arg_accesses(&seven);
    assert_eq!(accesses, vec![StackAccess::call_arg(0, 8)]);
    let frame = layout_frame(&plain_frame(32), &idle_callee(32), &accesses, false).unwrap();
    assert_eq!(frame.local_frame_size, 32);
    assert_eq!(frame.call_arg_area, seven.call_arg_area);
    assert_eq!(frame.call_arg_area, 16);
    assert_eq!(frame.frame_size, 48);
    assert_eq!(frame.accesses[0], frame_address(-48, 48, false));
    assert_eq!(frame.accesses[0].offset_from_sp, 0);
    assert_eq!(frame.accesses[0].base, AddressBase::FramePointer);

    let eight = sysv(&c_values(CValue::Int64, 8), CReturn::Value(CValue::Void));
    let accesses = call_arg_accesses(&eight);
    assert_eq!(
        accesses,
        vec![StackAccess::call_arg(0, 8), StackAccess::call_arg(8, 8)]
    );
    let frame = layout_frame(&plain_frame(32), &idle_callee(32), &accesses, false).unwrap();
    assert_eq!(frame.call_arg_area, 16);
    assert_eq!(frame.frame_size, 48);
    assert_eq!(frame.accesses[0], frame_address(-48, 48, false));
    assert_eq!(frame.accesses[1], frame_address(-40, 48, false));
    assert_eq!(frame.accesses[1].offset_from_sp, 8);

    let narrow = sysv(&c_values(CValue::Int32, 7), CReturn::Value(CValue::Void));
    let accesses = call_arg_accesses(&narrow);
    assert_eq!(accesses, vec![StackAccess::call_arg(0, 4)]);
    let frame = layout_frame(&plain_frame(0), &idle_callee(0), &accesses, false).unwrap();
    assert_eq!(frame.call_arg_area, narrow.call_arg_area);
    assert_eq!(frame.call_arg_area, 16);
    assert_eq!(frame.accesses[0], frame_address(-16, 16, false));

    let none = sysv(&[], CReturn::Value(CValue::Void));
    assert!(call_arg_accesses(&none).is_empty());
    let empty = layout_frame(&plain_frame(0), &idle_callee(0), &[], false).unwrap();
    assert_eq!(empty.call_arg_area, 0);
    assert_eq!(none.call_arg_area, 0);
}

#[test]
fn sysv_shuffles_aliasing_sources_into_argument_and_result_places() {
    let two = sysv(
        &[CValue::Int64, CValue::Int64],
        CReturn::Value(CValue::Void),
    );
    let swapped = marshal_c_call(
        &two,
        &[ShuffleLoc::reg(gp(6)), ShuffleLoc::reg(gp(7))],
        &[],
        &abi_scratch(),
    )
    .unwrap();
    let memory = run_moves(
        &swapped.arguments.steps,
        &[
            (ShuffleLoc::reg(gp(7)), 1),
            (ShuffleLoc::reg(gp(6)), 2),
            (ShuffleLoc::reg(gp(CCALL_SCRATCH_GPR)), 0),
            (ShuffleLoc::reg(gp(11)), 0),
        ],
    );
    assert_eq!(memory[&ShuffleLoc::reg(gp(7))], 2);
    assert_eq!(memory[&ShuffleLoc::reg(gp(6))], 1);
    assert!(swapped.results.steps.is_empty());
    let again = marshal_c_call(
        &two,
        &[ShuffleLoc::reg(gp(6)), ShuffleLoc::reg(gp(7))],
        &[],
        &abi_scratch(),
    )
    .unwrap();
    assert_eq!(swapped, again);

    let identity = marshal_c_call(
        &two,
        &[ShuffleLoc::reg(gp(7)), ShuffleLoc::reg(gp(6))],
        &[],
        &abi_scratch(),
    )
    .unwrap();
    assert!(identity.arguments.steps.is_empty());

    let eight = sysv(&c_values(CValue::Int64, 8), CReturn::Value(CValue::Void));
    let mut sources: Vec<ShuffleLoc> = eight.args.iter().map(|place| place.shuffle_loc()).collect();
    sources.swap(6, 7);
    let cycled = marshal_c_call(&eight, &sources, &[], &abi_scratch()).unwrap();
    let memory = run_moves(
        &cycled.arguments.steps,
        &[
            (ShuffleLoc::slot(Bank::Gp, 0), 10),
            (ShuffleLoc::slot(Bank::Gp, 1), 20),
            (ShuffleLoc::reg(gp(CCALL_SCRATCH_GPR)), 0),
            (ShuffleLoc::reg(gp(11)), 0),
        ],
    );
    assert_eq!(memory[&ShuffleLoc::slot(Bank::Gp, 0)], 20);
    assert_eq!(memory[&ShuffleLoc::slot(Bank::Gp, 1)], 10);
    assert_ccall(
        marshal_c_call(&eight, &sources, &[], &ShuffleScratch::default()).unwrap_err(),
        CCallError::Move(ShuffleError::NeedScratch { bank: Bank::Gp }),
        "c-call move failed: a Gp shuffle needs a scratch register",
    );

    let one = sysv(&[CValue::Int64], CReturn::Value(CValue::Void));
    assert_ccall(
        marshal_c_call(&one, &[ShuffleLoc::reg(fp(0))], &[], &abi_scratch()).unwrap_err(),
        CCallError::Bank {
            src: ShuffleLoc::reg(fp(0)),
            dst: ShuffleLoc::reg(gp(7)),
        },
        "move fp0 to gp7 crosses register banks",
    );
    assert_ccall(
        marshal_c_call(&one, &[], &[], &abi_scratch()).unwrap_err(),
        CCallError::Count {
            role: "argument",
            expected: 1,
            got: 0,
        },
        "argument count 0 does not match the 1 places",
    );

    let float_call = sysv(&[CValue::Float], CReturn::Value(CValue::Void));
    let moved =
        marshal_c_call(&float_call, &[ShuffleLoc::reg(fp(3))], &[], &abi_scratch()).unwrap();
    assert_eq!(moved.arguments.steps.len(), 1);
    assert_eq!(moved.arguments.steps[0].width, 4);
    assert_eq!(moved.arguments.steps[0].dst, ShuffleLoc::reg(fp(0)));

    let pair = sysv(&[], CReturn::Pair(CValue::Int64, CValue::Int64));
    let exchanged = marshal_c_call(
        &pair,
        &[],
        &[ShuffleLoc::reg(gp(2)), ShuffleLoc::reg(gp(0))],
        &abi_scratch(),
    )
    .unwrap();
    let memory = run_moves(
        &exchanged.results.steps,
        &[
            (ShuffleLoc::reg(gp(0)), 11),
            (ShuffleLoc::reg(gp(2)), 22),
            (ShuffleLoc::reg(gp(CCALL_SCRATCH_GPR)), 0),
        ],
    );
    assert_eq!(memory[&ShuffleLoc::reg(gp(0))], 22);
    assert_eq!(memory[&ShuffleLoc::reg(gp(2))], 11);
    assert!(exchanged.arguments.steps.is_empty());
    assert_ccall(
        marshal_c_call(
            &pair,
            &[],
            &[ShuffleLoc::reg(gp(1)), ShuffleLoc::reg(gp(1))],
            &abi_scratch(),
        )
        .unwrap_err(),
        CCallError::Move(ShuffleError::DuplicateDestination {
            loc: ShuffleLoc::reg(gp(1)),
        }),
        "c-call move failed: gp1 is the destination of more than one copy",
    );
    let skipped = marshal_c_call(&pair, &[], &[], &abi_scratch()).unwrap();
    assert!(skipped.results.steps.is_empty());

    let void_call = sysv(&[], CReturn::Value(CValue::Void));
    assert_ccall(
        marshal_c_call(&void_call, &[], &[ShuffleLoc::reg(gp(0))], &abi_scratch()).unwrap_err(),
        CCallError::Count {
            role: "result",
            expected: 0,
            got: 1,
        },
        "result count 1 does not match the 0 places",
    );
}

#[test]
fn sysv_rejects_unsupported_arguments_results_and_conventions() {
    let shape = "only an integer and a pointer, in rax and rdx, can be returned as a pair";
    assert_ccall(
        place_c_call(
            CallingConvention::Arm64Darwin,
            &[CValue::Int64],
            CReturn::Value(CValue::Void),
        )
        .unwrap_err(),
        CCallError::Convention {
            convention: CallingConvention::Arm64Darwin,
        },
        "ARM64 Darwin packs c arguments to their natural alignment, which this phase does not place",
    );
    assert_ccall(
        place_c_call(
            CallingConvention::WindowsX64,
            &[],
            CReturn::Value(CValue::Int64),
        )
        .unwrap_err(),
        CCallError::Convention {
            convention: CallingConvention::WindowsX64,
        },
        "Windows x64 is not the Linux x86-64 system v convention",
    );
    let mut too_many = c_values(CValue::Int64, MAX_C_ARGUMENTS);
    assert!(
        place_c_call(
            CallingConvention::LinuxX64SysV,
            &too_many,
            CReturn::Value(CValue::Void),
        )
        .is_ok()
    );
    too_many.push(CValue::Int64);
    assert_ccall(
        place_c_call(
            CallingConvention::LinuxX64SysV,
            &too_many,
            CReturn::Value(CValue::Void),
        )
        .unwrap_err(),
        CCallError::ArgLimit { count: 65 },
        "65 c arguments exceeds the limit of 64",
    );
    assert_ccall(
        place_c_call(
            CallingConvention::LinuxX64SysV,
            &[CValue::Int64, CValue::Void],
            CReturn::Value(CValue::Void),
        )
        .unwrap_err(),
        CCallError::VoidArgument { index: 1 },
        "argument 1 is void",
    );
    assert_ccall(
        place_c_call(
            CallingConvention::LinuxX64SysV,
            &[CValue::Tuple],
            CReturn::Value(CValue::Void),
        )
        .unwrap_err(),
        CCallError::TupleArgument { index: 0 },
        "argument 0 is a tuple",
    );
    assert_ccall(
        place_c_call(
            CallingConvention::LinuxX64SysV,
            &[CValue::Int32, CValue::Double, CValue::V128],
            CReturn::Value(CValue::Void),
        )
        .unwrap_err(),
        CCallError::VectorArgument { index: 2 },
        "argument 2 is a v128",
    );
    assert_ccall(
        place_c_call(
            CallingConvention::LinuxX64SysV,
            &[],
            CReturn::Value(CValue::V128),
        )
        .unwrap_err(),
        CCallError::VectorReturn,
        "a v128 result is not a scalar c return",
    );
    for result in [
        CReturn::Value(CValue::Tuple),
        CReturn::Pair(CValue::Float, CValue::Double),
        CReturn::Pair(CValue::Int64, CValue::Int32),
        CReturn::Pair(CValue::Int64, CValue::Double),
        CReturn::Pair(CValue::Void, CValue::Int64),
        CReturn::Pair(CValue::V128, CValue::Int64),
    ] {
        assert_ccall(
            place_c_call(CallingConvention::LinuxX64SysV, &[], result).unwrap_err(),
            CCallError::TupleShape,
            shape,
        );
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OraclePlace {
    Reg { bank: Bank, index: u32, width: u32 },
    Stack { bank: Bank, offset: u32, width: u32 },
}

fn oracle_classification(args: &[CValue]) -> (Vec<OraclePlace>, u32, u32) {
    const GP: [u32; 6] = [7, 6, 2, 1, 8, 9];
    let mut gp_count = 0usize;
    let mut fp_count = 0u32;
    let mut stack = 0u32;
    let mut places = Vec::new();
    for value in args {
        let (fp_bank, width) = match value {
            CValue::Int32 => (false, 4u32),
            CValue::Int64 => (false, 8),
            CValue::Float => (true, 4),
            CValue::Double => (true, 8),
            CValue::Void | CValue::V128 | CValue::Tuple => {
                unreachable!("the formula only classifies scalars")
            }
        };
        if fp_bank && fp_count < 8 {
            places.push(OraclePlace::Reg {
                bank: Bank::Fp,
                index: fp_count,
                width,
            });
            fp_count += 1;
            continue;
        }
        if !fp_bank && gp_count < GP.len() {
            places.push(OraclePlace::Reg {
                bank: Bank::Gp,
                index: GP[gp_count],
                width,
            });
            gp_count += 1;
            continue;
        }
        places.push(OraclePlace::Stack {
            bank: if fp_bank { Bank::Fp } else { Bank::Gp },
            offset: stack,
            width,
        });
        stack += 8;
    }
    let area = if stack == 0 { 0 } else { (stack + 15) & !15 };
    (places, stack, area)
}

#[test]
fn sysv_placement_matches_an_independent_classification() {
    let mut state = 0xA5A5_5A5Au32;
    for _ in 0..8 {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        let len = usize::try_from((state & 0b1111) % 13).unwrap();
        let mut args = Vec::with_capacity(len);
        for index in 0..len {
            let shift = u32::try_from((index * 2) % 16).unwrap();
            let kind = (state >> shift) & 0b11;
            args.push(match kind {
                0 => CValue::Int32,
                1 => CValue::Int64,
                2 => CValue::Float,
                _ => CValue::Double,
            });
        }
        let plan = sysv(&args, CReturn::Value(CValue::Void));
        let again = sysv(&args, CReturn::Value(CValue::Void));
        assert_eq!(plan, again);
        let (expected, stack_bytes, area) = oracle_classification(&args);
        assert_eq!(plan.stack_bytes, stack_bytes);
        assert_eq!(plan.call_arg_area, area);
        assert_eq!(plan.args.len(), expected.len());
        for (place, oracle) in plan.args.iter().zip(expected) {
            match (*place, oracle) {
                (
                    CPlace::Reg { tmp, width },
                    OraclePlace::Reg {
                        bank,
                        index,
                        width: oracle_width,
                    },
                ) => {
                    assert_eq!(tmp.bank, bank);
                    assert_eq!(tmp.index, index);
                    assert_eq!(width, oracle_width);
                    assert_ne!(tmp, gp(CCALL_SCRATCH_GPR));
                }
                (
                    CPlace::Stack {
                        offset,
                        width,
                        bank,
                        ..
                    },
                    OraclePlace::Stack {
                        bank: oracle_bank,
                        offset: oracle_offset,
                        width: oracle_width,
                    },
                ) => {
                    assert_eq!(bank, oracle_bank);
                    assert_eq!(offset, oracle_offset);
                    assert_eq!(width, oracle_width);
                    assert!(offset.is_multiple_of(8));
                }
                (place, oracle) => panic!("place {place:?} does not match {oracle:?}"),
            }
        }
        let accesses = call_arg_accesses(&plan);
        let frame = layout_frame(&plain_frame(0), &idle_callee(0), &accesses, false).unwrap();
        assert_eq!(frame.call_arg_area, area);
        assert_eq!(frame.local_frame_size, 0);
        assert!(frame.frame_size.is_multiple_of(16));
    }
}

fn ccall(args: &[CValue], result: CReturn, callee: Tmp) -> CCallInst {
    let plan = sysv(args, result);
    let first = build_c_call(&plan, CCallee::tmp(callee)).unwrap();
    let again = build_c_call(&plan, CCallee::tmp(callee)).unwrap();
    assert_eq!(first, again);
    first
}

fn reg_use(tmp: Tmp) -> CCallOperand {
    CCallOperand::Reg(CRegOperand {
        tmp,
        role: Role::Use,
        width: CCALL_ROLE_WIDTH,
    })
}

fn reg_def(tmp: Tmp) -> CCallOperand {
    CCallOperand::Reg(CRegOperand {
        tmp,
        role: Role::Def,
        width: CCALL_ROLE_WIDTH,
    })
}

fn mention(tmp: Tmp, role: Role) -> Mention {
    Mention::new(tmp, role)
}

#[test]
fn ccall_lists_the_callee_results_and_register_arguments_in_order() {
    let callee = gp(12);
    let void = ccall(&[], CReturn::Value(CValue::Void), callee);
    assert_eq!(void.operands[0], CCallOperand::Special);
    assert_eq!(
        &void.operands[1..],
        &[
            CCallOperand::Callee(CCallee::tmp(callee)),
            reg_def(gp(RETURN_GPR)),
            reg_def(gp(RETURN_GPR2)),
            reg_def(fp(RETURN_FPR)),
        ]
    );
    let void_plan = sysv(&[], CReturn::Value(CValue::Void));
    assert!(void_plan.results.is_empty());
    let void_inst = void.inst().unwrap();
    assert_eq!(
        void_inst.mentions,
        vec![
            mention(callee, Role::Use),
            mention(gp(0), Role::Def),
            mention(gp(2), Role::Def),
            mention(fp(0), Role::Def),
        ]
    );
    assert!(void_inst.early_clobbers.is_empty());
    assert!(!void_inst.coalescable_move);

    let float = ccall(&[], CReturn::Value(CValue::Float), callee);
    assert_eq!(float.operands.len(), 5);
    assert_eq!(
        sysv(&[], CReturn::Value(CValue::Float)).results[0].width(),
        4
    );
    assert!(matches!(
        float.operands[4],
        CCallOperand::Reg(CRegOperand {
            width: CCALL_ROLE_WIDTH,
            ..
        })
    ));

    let six = ccall(
        &c_values(CValue::Int64, 6),
        CReturn::Value(CValue::Int64),
        callee,
    );
    let arg_regs = [7u32, 6, 2, 1, 8, 9];
    assert_eq!(&six.operands[5..], &arg_regs.map(gp).map(reg_use)[..]);
    let six_inst = six.inst().unwrap();
    let rdx: Vec<_> = six_inst
        .mentions
        .iter()
        .filter(|mention| mention.tmp == gp(RETURN_GPR2))
        .collect();
    assert_eq!(rdx.len(), 2);
    assert_eq!(rdx[0].role, Role::Def);
    assert_eq!(rdx[1].role, Role::Use);
    assert_eq!(six_inst.mentions[0].role, Role::Use);
    assert_eq!(six_inst.mentions[1].role, Role::Def);

    let narrow = ccall(&[CValue::Int32], CReturn::Value(CValue::Int32), callee);
    assert_eq!(
        sysv(&[CValue::Int32], CReturn::Value(CValue::Int32)).args[0].width(),
        4
    );
    assert_eq!(narrow.operands[5], reg_use(gp(7)));
}

#[test]
fn ccall_keeps_source_order_and_omits_stack_arguments() {
    let mixed = ccall(
        &[CValue::Int64, CValue::Double, CValue::Int64],
        CReturn::Value(CValue::Double),
        gp(3),
    );
    assert_eq!(
        &mixed.operands[5..],
        &[reg_use(gp(7)), reg_use(fp(0)), reg_use(gp(6))]
    );
    let inst = mixed.inst().unwrap();
    let xmm0: Vec<_> = inst
        .mentions
        .iter()
        .filter(|mention| mention.tmp == fp(0))
        .map(|mention| mention.role)
        .collect();
    assert_eq!(xmm0, vec![Role::Def, Role::Use]);

    let mut args = c_values(CValue::Int64, 6);
    args.extend(c_values(CValue::Double, 8));
    args.push(CValue::Int64);
    args.push(CValue::Double);
    let plan = sysv(&args, CReturn::Value(CValue::Void));
    assert_eq!(plan.stack_bytes, 16);
    assert_eq!(plan.call_arg_area, 16);
    assert!(matches!(plan.args[14], CPlace::Stack { offset: 0, .. }));
    assert!(matches!(plan.args[15], CPlace::Stack { offset: 8, .. }));
    let call = build_c_call(&plan, CCallee::tmp(gp(12))).unwrap();
    let mut expected = Vec::new();
    for reg in [7u32, 6, 2, 1, 8, 9] {
        expected.push(reg_use(gp(reg)));
    }
    for reg in 0..8u32 {
        expected.push(reg_use(fp(reg)));
    }
    assert_eq!(&call.operands[5..], expected.as_slice());
    assert!(
        call.operands
            .iter()
            .all(|operand| !matches!(operand, CCallOperand::Stack { .. }))
    );
    assert_eq!(call.inst().unwrap().mentions.len(), 4 + expected.len());
}

#[test]
fn ccall_clobbers_are_scalar_caller_saves_without_the_result_regs() {
    let call = ccall(&[CValue::Int64], CReturn::Value(CValue::Void), gp(12));
    assert!(call.early_clobbers.is_empty());
    let mut expected = Vec::new();
    for reg in CCALL_CLOBBERS_GP {
        expected.push(gp(reg));
    }
    for reg in CCALL_CLOBBERS_FP {
        expected.push(fp(reg));
    }
    assert_eq!(call.late_clobbers, expected);
    for reg in [RETURN_GPR, RETURN_GPR2, 3, 4, 5, 12, 13, 14, 15] {
        assert!(!call.late_clobbers.contains(&gp(reg)));
    }
    assert!(!call.late_clobbers.contains(&fp(RETURN_FPR)));
    for reg in [CCALL_SCRATCH_GPR, 11] {
        assert!(call.late_clobbers.contains(&gp(reg)));
    }
    assert!(call.late_clobbers.contains(&fp(15)));
}

#[test]
fn ccall_rejects_a_bad_callee_order_or_clobber() {
    let plan = sysv(&[CValue::Int64], CReturn::Value(CValue::Void));
    let callee_message =
        "the c-call callee must be a gp temporary; an immediate or an address is rejected";
    assert_ccall(
        build_c_call(&plan, CCallee::tmp(fp(1))).unwrap_err(),
        CCallError::Callee,
        callee_message,
    );
    assert_ccall(
        build_c_call(&plan, CCallee::Imm).unwrap_err(),
        CCallError::Callee,
        callee_message,
    );
    assert_ccall(
        build_c_call(&plan, CCallee::Address).unwrap_err(),
        CCallError::Callee,
        callee_message,
    );
    assert_ccall(
        build_c_call(
            &plan,
            CCallee::Tmp {
                tmp: gp(12),
                width: 4,
            },
        )
        .unwrap_err(),
        CCallError::Width { width: 4 },
        "c-call operand width 4 is not the 8-byte scalar width",
    );

    let mut windows = plan.clone();
    windows.convention = CallingConvention::WindowsX64;
    assert_ccall(
        build_c_call(&windows, CCallee::tmp(gp(12))).unwrap_err(),
        CCallError::Convention {
            convention: CallingConvention::WindowsX64,
        },
        "Windows x64 is not the Linux x86-64 system v convention",
    );
    let mut arm = plan.clone();
    arm.convention = CallingConvention::Arm64Darwin;
    assert_ccall(
        build_c_call(&arm, CCallee::tmp(gp(12))).unwrap_err(),
        CCallError::Convention {
            convention: CallingConvention::Arm64Darwin,
        },
        "ARM64 Darwin packs c arguments to their natural alignment, which this phase does not place",
    );

    let mut scratch = plan.clone();
    scratch.args[0] = CPlace::Reg {
        tmp: gp(CCALL_SCRATCH_GPR),
        width: 8,
    };
    assert_ccall(
        build_c_call(&scratch, CCallee::tmp(gp(CCALL_SCRATCH_GPR))).unwrap_err(),
        CCallError::ScratchArgument,
        "r10 is the c-call scratch and cannot pass an argument",
    );

    let mut corrupted = plan.clone();
    corrupted.clobbers_gp.push(RETURN_GPR);
    assert_ccall(
        build_c_call(&corrupted, CCallee::tmp(gp(12))).unwrap_err(),
        CCallError::Clobbers,
        "c-call late clobbers are the scalar caller-saves except rax, rdx, and xmm0, and there is no early clobber",
    );

    let call = build_c_call(&plan, CCallee::tmp(gp(12))).unwrap();
    let scratch_callee = build_c_call(&plan, CCallee::tmp(gp(CCALL_SCRATCH_GPR))).unwrap();
    assert_eq!(
        scratch_callee.operands[1],
        CCallOperand::Callee(CCallee::tmp(gp(CCALL_SCRATCH_GPR)))
    );
    let virtual_callee = build_c_call(&plan, CCallee::tmp(gp(20))).unwrap();
    assert_eq!(virtual_callee.inst().unwrap().mentions[0].tmp, gp(20));
    let operand_message =
        "c-call operands are the special, the callee, rax, rdx, xmm0, then register arguments";
    let clobber_message = "c-call late clobbers are the scalar caller-saves except rax, rdx, and xmm0, and there is no early clobber";

    let mut swapped = call.clone();
    swapped.operands.swap(2, 3);
    assert_ccall(
        check_c_call(&swapped).unwrap_err(),
        CCallError::Operands,
        operand_message,
    );

    let mut virtual_arg = plan.clone();
    virtual_arg.args[0] = CPlace::Reg {
        tmp: gp(20),
        width: 8,
    };
    assert_ccall(
        build_c_call(&virtual_arg, CCallee::tmp(gp(12))).unwrap_err(),
        CCallError::Operands,
        operand_message,
    );

    let mut stacked = call.clone();
    stacked.operands.push(CCallOperand::Stack { offset: 0 });
    assert_ccall(
        check_c_call(&stacked).unwrap_err(),
        CCallError::Operands,
        operand_message,
    );

    let mut missing = call.clone();
    missing.operands.remove(1);
    assert_ccall(
        check_c_call(&missing).unwrap_err(),
        CCallError::Callee,
        callee_message,
    );

    let mut late_use = call.clone();
    late_use.operands[5] = CCallOperand::Reg(CRegOperand {
        tmp: gp(7),
        role: Role::LateUse,
        width: CCALL_ROLE_WIDTH,
    });
    assert_ccall(
        check_c_call(&late_use).unwrap_err(),
        CCallError::Operands,
        operand_message,
    );

    let mut wide = call.clone();
    wide.operands[4] = CCallOperand::Reg(CRegOperand {
        tmp: fp(0),
        role: Role::Def,
        width: 16,
    });
    assert_ccall(
        check_c_call(&wide).unwrap_err(),
        CCallError::Width { width: 16 },
        "c-call operand width 16 is not the 8-byte scalar width",
    );

    let mut early = call.clone();
    early.early_clobbers.push(gp(12));
    assert_ccall(
        check_c_call(&early).unwrap_err(),
        CCallError::Clobbers,
        clobber_message,
    );

    let mut with_rax = call.clone();
    with_rax.late_clobbers.insert(0, gp(RETURN_GPR));
    assert_ccall(
        check_c_call(&with_rax).unwrap_err(),
        CCallError::Clobbers,
        clobber_message,
    );

    let mut dropped_scratch = call.clone();
    dropped_scratch
        .late_clobbers
        .retain(|tmp| *tmp != gp(CCALL_SCRATCH_GPR));
    assert_ccall(
        check_c_call(&dropped_scratch).unwrap_err(),
        CCallError::Clobbers,
        clobber_message,
    );
}

#[test]
fn ccall_liveness_kills_caller_saves_and_keeps_a_callee_saved_value() {
    let callee = gp(12);
    let preserved = gp(3);
    let argument = gp(7);
    let result = gp(RETURN_GPR);
    let call = ccall(&[CValue::Int64], CReturn::Value(CValue::Void), callee);
    let inst = call.inst().unwrap();
    let procedure = code([block(
        [
            Inst::mentions([mention(preserved, Role::Def)]),
            inst,
            Inst::mentions([mention(preserved, Role::Use)]),
            Inst::mentions([mention(result, Role::Use)]),
        ],
        [],
    )]);
    let live = analyze(&procedure, Options::default()).unwrap();
    let again = analyze(&procedure, Options::default()).unwrap();
    assert_eq!(live.blocks[0].boundaries, again.blocks[0].boundaries);
    let facts = &live.blocks[0];
    assert_eq!(facts.live_in, set(&[argument, callee]));
    assert!(facts.boundaries[1].uses.contains(&argument));
    assert!(facts.boundaries[1].uses.contains(&callee));
    assert!(facts.boundaries[1].live.contains(&preserved));
    assert!(facts.boundaries[1].live.contains(&argument));
    assert!(!facts.boundaries[1].live.contains(&result));
    let after = &facts.boundaries[2];
    assert!(after.defs.contains(&result));
    assert!(after.defs.contains(&gp(RETURN_GPR2)));
    assert!(after.defs.contains(&fp(RETURN_FPR)));
    assert!(after.defs.contains(&argument));
    assert!(after.defs.contains(&gp(CCALL_SCRATCH_GPR)));
    assert!(after.defs.contains(&gp(11)));
    assert!(after.defs.contains(&fp(15)));
    assert!(!after.defs.contains(&preserved));
    assert!(!after.defs.contains(&callee));
    assert!(!after.defs.contains(&gp(4)));
    assert!(!after.defs.contains(&gp(5)));
    assert!(after.live.contains(&preserved));
    assert!(after.live.contains(&result));
    assert!(!after.live.contains(&argument));
    assert!(!after.live.contains(&callee));
    assert_eq!(after.uses, set(&[preserved]));

    let graph = build_interference(&procedure, Options::default()).unwrap();
    assert!(graph.gp.contains(preserved, result));
    assert!(graph.gp.contains(preserved, gp(CCALL_SCRATCH_GPR)));
    assert!(graph.gp.contains(preserved, gp(11)));
    assert!(graph.gp.contains(preserved, argument));
    assert!(!graph.gp.contains(preserved, preserved));
    assert!(graph.fp.vertices().contains(&fp(RETURN_FPR)));
    assert!(graph.fp.vertices().contains(&fp(15)));
    assert_eq!(graph.fp.edge_count(), 0);
}

fn lower_sysv(
    callee: CCallee,
    args: &[CCallArg],
    result: CReturn,
    destinations: &[ShuffleLoc],
) -> Result<CCallLowering, CCallError> {
    lower_c_call(
        CallingConvention::LinuxX64SysV,
        callee,
        args,
        result,
        destinations,
        &abi_scratch(),
    )
}

fn int_args(start: u32, count: u32) -> Vec<CCallArg> {
    (0..count)
        .map(|offset| CCallArg::loc(CValue::Int64, ShuffleLoc::reg(gp(start + offset))))
        .collect()
}

fn seven_int_lowering() -> CCallLowering {
    let args = int_args(20, 7);
    let destinations = [ShuffleLoc::reg(gp(40))];
    let first = lower_sysv(
        CCallee::tmp(gp(30)),
        &args,
        CReturn::Value(CValue::Int64),
        &destinations,
    )
    .unwrap();
    let again = lower_sysv(
        CCallee::tmp(gp(30)),
        &args,
        CReturn::Value(CValue::Int64),
        &destinations,
    )
    .unwrap();
    assert_eq!(first, again);
    assert_eq!(
        first.plan,
        sysv(&c_values(CValue::Int64, 7), CReturn::Value(CValue::Int64))
    );
    first
}

fn expect_copy(mov: &CCallMove, src: ShuffleLoc, dst: ShuffleLoc, width: u32) {
    let Some(step) = mov.as_copy() else {
        panic!("expected a copy");
    };
    expect_move(&step, src, dst, width);
}

fn expect_move(step: &ShuffleStep, src: ShuffleLoc, dst: ShuffleLoc, width: u32) {
    assert_eq!(
        *step,
        ShuffleStep {
            kind: StepKind::Move,
            src,
            dst,
            width,
        }
    );
    let alone = plan_shuffle(&[ParallelCopy { src, dst, width }], &abi_scratch()).unwrap();
    assert_eq!(alone.steps, vec![*step]);
}

#[test]
fn ccall_lowering_stores_stack_arguments_before_registers() {
    let lowered = seven_int_lowering();
    let CCallArguments::Split { stack, registers } = &lowered.arguments else {
        panic!("virtual sources stay in stack then register order");
    };
    assert_eq!(stack.len(), 1);
    assert_eq!(registers.len(), 6);
    expect_copy(
        &stack[0],
        ShuffleLoc::reg(gp(26)),
        ShuffleLoc::slot(Bank::Gp, 0),
        8,
    );
    let arg_regs = [7u32, 6, 2, 1, 8, 9];
    for (step, (src, reg)) in registers.iter().zip((20u32..).zip(arg_regs)) {
        expect_copy(step, ShuffleLoc::reg(gp(src)), ShuffleLoc::reg(gp(reg)), 8);
    }
    let CCallResults::Sequential(results) = &lowered.results else {
        panic!("a virtual result stays sequential");
    };
    assert_eq!(results.len(), 1);
    expect_move(
        &results[0],
        ShuffleLoc::reg(gp(RETURN_GPR)),
        ShuffleLoc::reg(gp(40)),
        8,
    );

    let insts = lowered.insts().unwrap();
    assert_eq!(insts.len(), 9);
    assert_eq!(insts[0], Inst::mentions([mention(gp(26), Role::Use)]));
    for (offset, (src, reg)) in (20u32..26).zip(arg_regs).enumerate() {
        assert_eq!(insts[offset + 1], Inst::coalescable_move(gp(src), gp(reg)));
    }
    assert!(!insts[7].coalescable_move);
    assert_eq!(insts[7].mentions[0], mention(gp(30), Role::Use));
    assert_eq!(insts[8], Inst::coalescable_move(gp(RETURN_GPR), gp(40)));
    assert_eq!(insts[7], lowered.call.inst().unwrap());
}

#[test]
fn ccall_lowering_keeps_narrow_move_widths_and_result_order() {
    let narrow = lower_sysv(
        CCallee::tmp(gp(12)),
        &[CCallArg::loc(CValue::Int32, ShuffleLoc::reg(gp(21)))],
        CReturn::Value(CValue::Int32),
        &[ShuffleLoc::reg(gp(40))],
    )
    .unwrap();
    assert_eq!(narrow.plan.args[0].width(), 4);
    assert_eq!(narrow.plan.results[0].width(), 4);
    assert_eq!(narrow.call.operands[5], reg_use(gp(7)));
    let CCallArguments::Split { stack, registers } = &narrow.arguments else {
        panic!("a virtual int32 source stays ordered");
    };
    assert!(stack.is_empty());
    expect_copy(
        &registers[0],
        ShuffleLoc::reg(gp(21)),
        ShuffleLoc::reg(gp(7)),
        4,
    );
    let insts = narrow.insts().unwrap();
    assert_eq!(insts[0], Inst::coalescable_zmove(gp(21), gp(7)));
    assert_eq!(insts[2], Inst::coalescable_zmove(gp(RETURN_GPR), gp(40)));
    assert_eq!(insts[2].mentions[1].role, Role::ZDef);

    let float_call = lower_sysv(
        CCallee::tmp(gp(12)),
        &[CCallArg::loc(CValue::Float, ShuffleLoc::reg(fp(21)))],
        CReturn::Value(CValue::Float),
        &[ShuffleLoc::reg(fp(40))],
    )
    .unwrap();
    let float_insts = float_call.insts().unwrap();
    assert_eq!(float_insts[0], Inst::coalescable_move(fp(21), fp(0)));
    assert_eq!(float_insts[0].mentions[1].role, Role::Def);
    assert_eq!(float_insts[2], Inst::coalescable_move(fp(0), fp(40)));
    assert_eq!(float_insts[2].mentions[1].role, Role::Def);
    let CCallResults::Sequential(float_results) = &float_call.results else {
        panic!("a virtual float result stays sequential");
    };
    assert_eq!(float_results[0].width, 4);

    let double_call = lower_sysv(
        CCallee::tmp(gp(12)),
        &[],
        CReturn::Value(CValue::Double),
        &[ShuffleLoc::reg(fp(40))],
    )
    .unwrap();
    let CCallResults::Sequential(double_results) = &double_call.results else {
        panic!("a virtual double result stays sequential");
    };
    expect_move(
        &double_results[0],
        ShuffleLoc::reg(fp(0)),
        ShuffleLoc::reg(fp(40)),
        8,
    );
    assert_eq!(
        double_call.insts().unwrap()[1],
        Inst::coalescable_move(fp(0), fp(40))
    );

    let spilled = lower_sysv(
        CCallee::tmp(gp(12)),
        &int_args(20, 6)
            .into_iter()
            .chain([CCallArg::loc(CValue::Int32, ShuffleLoc::reg(gp(26)))])
            .collect::<Vec<_>>(),
        CReturn::Value(CValue::Void),
        &[],
    )
    .unwrap();
    let CCallArguments::Split {
        stack: spilled_stack,
        registers: spilled_regs,
    } = &spilled.arguments
    else {
        panic!("virtual sources stay ordered");
    };
    assert_eq!(spilled_regs[0].as_copy().expect("register copy").width, 8);
    expect_copy(
        &spilled_stack[0],
        ShuffleLoc::reg(gp(26)),
        ShuffleLoc::slot(Bank::Gp, 0),
        4,
    );
    assert_eq!(
        spilled.insts().unwrap()[0],
        Inst::mentions([mention(gp(26), Role::Use)])
    );
    let CCallResults::Sequential(no_results) = &spilled.results else {
        panic!("a void result has no result moves");
    };
    assert!(no_results.is_empty());

    let pair = lower_sysv(
        CCallee::tmp(gp(12)),
        &[],
        CReturn::Pair(CValue::Int64, CValue::Int64),
        &[ShuffleLoc::reg(gp(40)), ShuffleLoc::reg(gp(41))],
    )
    .unwrap();
    let CCallResults::Sequential(pair_steps) = &pair.results else {
        panic!("virtual pair destinations stay sequential");
    };
    expect_move(
        &pair_steps[0],
        ShuffleLoc::reg(gp(RETURN_GPR)),
        ShuffleLoc::reg(gp(40)),
        8,
    );
    expect_move(
        &pair_steps[1],
        ShuffleLoc::reg(gp(RETURN_GPR2)),
        ShuffleLoc::reg(gp(41)),
        8,
    );
    let pair_insts = pair.insts().unwrap();
    assert_eq!(pair_insts.len(), 3);
    assert_eq!(
        pair_insts[1],
        Inst::coalescable_move(gp(RETURN_GPR), gp(40))
    );
    assert_eq!(
        pair_insts[2],
        Inst::coalescable_move(gp(RETURN_GPR2), gp(41))
    );
}

#[test]
fn ccall_lowering_shuffles_aliasing_sources_and_result_registers() {
    let swapped = lower_sysv(
        CCallee::tmp(gp(12)),
        &[
            CCallArg::loc(CValue::Int64, ShuffleLoc::reg(gp(6))),
            CCallArg::loc(CValue::Int64, ShuffleLoc::reg(gp(7))),
        ],
        CReturn::Value(CValue::Void),
        &[],
    )
    .unwrap();
    let CCallArguments::Simultaneous {
        copies: swapped_plan,
        immediates,
    } = &swapped.arguments
    else {
        panic!("hardware sources are one shuffle");
    };
    assert!(immediates.is_empty());
    let marshalled = marshal_c_call(
        &swapped.plan,
        &[ShuffleLoc::reg(gp(6)), ShuffleLoc::reg(gp(7))],
        &[],
        &abi_scratch(),
    )
    .unwrap();
    assert_eq!(*swapped_plan, marshalled.arguments);
    let memory = run_moves(
        &swapped_plan.steps,
        &[
            (ShuffleLoc::reg(gp(7)), 1),
            (ShuffleLoc::reg(gp(6)), 2),
            (ShuffleLoc::reg(gp(CCALL_SCRATCH_GPR)), 0),
            (ShuffleLoc::reg(gp(11)), 0),
        ],
    );
    assert_eq!(memory[&ShuffleLoc::reg(gp(7))], 2);
    assert_eq!(memory[&ShuffleLoc::reg(gp(6))], 1);
    assert!(swapped.insts().is_ok());

    let from_slot = lower_sysv(
        CCallee::tmp(gp(12)),
        &[CCallArg::loc(CValue::Int64, ShuffleLoc::slot(Bank::Gp, 3))],
        CReturn::Value(CValue::Void),
        &[],
    )
    .unwrap();
    let CCallArguments::Simultaneous {
        copies: slot_plan,
        immediates: slot_immediates,
    } = &from_slot.arguments
    else {
        panic!("a stack source is one shuffle");
    };
    assert!(slot_immediates.is_empty());
    let slot_marshal = marshal_c_call(
        &from_slot.plan,
        &[ShuffleLoc::slot(Bank::Gp, 3)],
        &[],
        &abi_scratch(),
    )
    .unwrap();
    assert_eq!(*slot_plan, slot_marshal.arguments);
    assert_eq!(
        from_slot.insts().unwrap()[0],
        Inst::mentions([mention(gp(7), Role::Def)])
    );

    let mut stacked = int_args(20, 6);
    stacked.push(CCallArg::loc(CValue::Int64, ShuffleLoc::slot(Bank::Gp, 1)));
    stacked.push(CCallArg::loc(CValue::Int64, ShuffleLoc::slot(Bank::Gp, 0)));
    let aliased = lower_sysv(
        CCallee::tmp(gp(12)),
        &stacked,
        CReturn::Value(CValue::Void),
        &[],
    )
    .unwrap();
    let CCallArguments::Simultaneous {
        copies: aliased_plan,
        immediates: aliased_immediates,
    } = &aliased.arguments
    else {
        panic!("slot sources are one shuffle");
    };
    assert!(aliased_immediates.is_empty());
    let sources: Vec<ShuffleLoc> = stacked
        .iter()
        .map(|arg| match arg.source {
            CCallSource::Loc(loc) => loc,
            CCallSource::Imm(value) => panic!("argument immediate {value} is not a shuffle source"),
        })
        .collect();
    let aliased_marshal = marshal_c_call(&aliased.plan, &sources, &[], &abi_scratch()).unwrap();
    assert_eq!(*aliased_plan, aliased_marshal.arguments);
    let mut seed = vec![
        (ShuffleLoc::slot(Bank::Gp, 0), 10),
        (ShuffleLoc::slot(Bank::Gp, 1), 20),
        (ShuffleLoc::reg(gp(CCALL_SCRATCH_GPR)), 0),
        (ShuffleLoc::reg(gp(11)), 0),
    ];
    for offset in 0..6u32 {
        seed.push((ShuffleLoc::reg(gp(20 + offset)), 30 + offset));
    }
    let stacked_memory = run_moves(&aliased_plan.steps, &seed);
    assert_eq!(stacked_memory[&ShuffleLoc::slot(Bank::Gp, 0)], 20);
    assert_eq!(stacked_memory[&ShuffleLoc::slot(Bank::Gp, 1)], 10);
    assert_eq!(stacked_memory[&ShuffleLoc::reg(gp(7))], 30);
    assert!(aliased.insts().is_ok());

    let identity = lower_sysv(
        CCallee::tmp(gp(12)),
        &[CCallArg::loc(CValue::Int64, ShuffleLoc::reg(gp(7)))],
        CReturn::Value(CValue::Int64),
        &[ShuffleLoc::reg(gp(RETURN_GPR))],
    )
    .unwrap();
    let CCallArguments::Simultaneous {
        copies: identity_args,
        immediates: identity_immediates,
    } = &identity.arguments
    else {
        panic!("a hardware source is one shuffle");
    };
    assert!(identity_immediates.is_empty());
    assert!(identity_args.steps.is_empty());
    let CCallResults::Simultaneous(identity_results) = &identity.results else {
        panic!("a hardware result is one shuffle");
    };
    assert!(identity_results.steps.is_empty());

    let into_rdx = lower_sysv(
        CCallee::tmp(gp(12)),
        &[],
        CReturn::Value(CValue::Int64),
        &[ShuffleLoc::reg(gp(RETURN_GPR2))],
    )
    .unwrap();
    let CCallResults::Simultaneous(rdx_plan) = &into_rdx.results else {
        panic!("a hardware result is one shuffle");
    };
    assert_eq!(
        rdx_plan.steps,
        vec![ShuffleStep {
            kind: StepKind::Move,
            src: ShuffleLoc::reg(gp(RETURN_GPR)),
            dst: ShuffleLoc::reg(gp(RETURN_GPR2)),
            width: 8,
        }]
    );

    let crossed = lower_sysv(
        CCallee::tmp(gp(12)),
        &[],
        CReturn::Pair(CValue::Int64, CValue::Int64),
        &[ShuffleLoc::reg(gp(RETURN_GPR2)), ShuffleLoc::reg(gp(40))],
    )
    .unwrap();
    let CCallResults::Simultaneous(crossed_plan) = &crossed.results else {
        panic!("a hardware result destination is one shuffle");
    };
    let crossed_marshal = marshal_c_call(
        &crossed.plan,
        &[],
        &[ShuffleLoc::reg(gp(RETURN_GPR2)), ShuffleLoc::reg(gp(40))],
        &abi_scratch(),
    )
    .unwrap();
    assert_eq!(*crossed_plan, crossed_marshal.results);
    let crossed_memory = run_moves(
        &crossed_plan.steps,
        &[
            (ShuffleLoc::reg(gp(RETURN_GPR)), 11),
            (ShuffleLoc::reg(gp(RETURN_GPR2)), 22),
            (ShuffleLoc::reg(gp(CCALL_SCRATCH_GPR)), 0),
            (ShuffleLoc::reg(gp(11)), 0),
        ],
    );
    assert_eq!(crossed_memory[&ShuffleLoc::reg(gp(40))], 22);
    assert_eq!(crossed_memory[&ShuffleLoc::reg(gp(RETURN_GPR2))], 11);
}

#[test]
fn ccall_lowering_records_bigimm_and_address_callees() {
    let big = lower_sysv(
        CCallee::BigImm { value: -1 },
        &[],
        CReturn::Value(CValue::Void),
        &[],
    )
    .unwrap();
    assert!(big.preserve.is_empty());
    assert_eq!(
        big.call.operands[1],
        CCallOperand::Callee(CCallee::BigImm { value: -1 })
    );
    let big_inst = big.insts().unwrap();
    assert_eq!(big_inst.len(), 1);
    assert!(
        big_inst[0]
            .mentions
            .iter()
            .all(|item| item.role == Role::Def)
    );
    assert_eq!(big_inst[0].mentions[0], mention(gp(RETURN_GPR), Role::Def));

    let addr = lower_sysv(
        CCallee::Addr {
            base: gp(30),
            offset: 24,
        },
        &[],
        CReturn::Value(CValue::Void),
        &[],
    )
    .unwrap();
    assert!(addr.preserve.is_empty());
    assert_eq!(
        addr.call.operands[1],
        CCallOperand::Callee(CCallee::Addr {
            base: gp(30),
            offset: 24,
        })
    );
    assert_eq!(
        addr.insts().unwrap()[0].mentions[0],
        mention(gp(30), Role::Use)
    );

    let based = lower_sysv(
        CCallee::Addr {
            base: gp(7),
            offset: 8,
        },
        &[CCallArg::loc(CValue::Int64, ShuffleLoc::reg(gp(21)))],
        CReturn::Value(CValue::Void),
        &[],
    )
    .unwrap();
    let relay = gp(22);
    assert_eq!(based.preserve.len(), 1);
    expect_copy(
        &based.preserve[0],
        ShuffleLoc::reg(gp(7)),
        ShuffleLoc::reg(relay),
        8,
    );
    assert_eq!(
        based.call.operands[1],
        CCallOperand::Callee(CCallee::Addr {
            base: relay,
            offset: 8,
        })
    );
    let based_inst = based.call.inst().unwrap();
    assert_eq!(based_inst.mentions[0], mention(relay, Role::Use));
    assert!(based_inst.late_clobbers.contains(&gp(7)));
    assert_eq!(
        based_inst
            .mentions
            .iter()
            .filter(|item| item.tmp == gp(7))
            .count(),
        1
    );
    let based_insts = based.insts().unwrap();
    assert_eq!(based_insts[0], Inst::coalescable_move(gp(7), relay));
    assert_eq!(based_insts[1], Inst::coalescable_move(gp(21), gp(7)));
    assert_eq!(based_insts[2].mentions[0], mention(relay, Role::Use));
}

#[test]
fn ccall_lowering_rejects_unsupported_forms() {
    let callee_message =
        "the c-call callee must be a gp temporary; an immediate or an address is rejected";
    let scratch = abi_scratch();
    assert_ccall(
        lower_c_call(
            CallingConvention::WindowsX64,
            CCallee::tmp(gp(12)),
            &[],
            CReturn::Value(CValue::Void),
            &[],
            &scratch,
        )
        .unwrap_err(),
        CCallError::Convention {
            convention: CallingConvention::WindowsX64,
        },
        "Windows x64 is not the Linux x86-64 system v convention",
    );
    assert_ccall(
        lower_c_call(
            CallingConvention::Arm64Darwin,
            CCallee::tmp(gp(12)),
            &[],
            CReturn::Value(CValue::Void),
            &[],
            &scratch,
        )
        .unwrap_err(),
        CCallError::Convention {
            convention: CallingConvention::Arm64Darwin,
        },
        "ARM64 Darwin packs c arguments to their natural alignment, which this phase does not place",
    );
    assert_ccall(
        lower_sysv(
            CCallee::tmp(gp(12)),
            &[CCallArg::loc(CValue::V128, ShuffleLoc::reg(gp(20)))],
            CReturn::Value(CValue::Void),
            &[],
        )
        .unwrap_err(),
        CCallError::VectorArgument { index: 0 },
        "argument 0 is a v128",
    );
    assert_ccall(
        lower_sysv(
            CCallee::tmp(gp(12)),
            &[CCallArg::loc(CValue::Tuple, ShuffleLoc::reg(gp(20)))],
            CReturn::Value(CValue::Void),
            &[],
        )
        .unwrap_err(),
        CCallError::TupleArgument { index: 0 },
        "argument 0 is a tuple",
    );
    assert_ccall(
        lower_sysv(
            CCallee::tmp(gp(12)),
            &[],
            CReturn::Pair(CValue::Float, CValue::Double),
            &[],
        )
        .unwrap_err(),
        CCallError::TupleShape,
        "only an integer and a pointer, in rax and rdx, can be returned as a pair",
    );
    assert_ccall(
        lower_sysv(
            CCallee::tmp(gp(12)),
            &[CCallArg::loc(CValue::Int64, ShuffleLoc::reg(fp(1)))],
            CReturn::Value(CValue::Void),
            &[],
        )
        .unwrap_err(),
        CCallError::Bank {
            src: ShuffleLoc::reg(fp(1)),
            dst: ShuffleLoc::reg(gp(7)),
        },
        "move fp1 to gp7 crosses register banks",
    );
    assert_ccall(
        lower_sysv(
            CCallee::tmp(gp(12)),
            &[],
            CReturn::Value(CValue::Int64),
            &[ShuffleLoc::reg(fp(3))],
        )
        .unwrap_err(),
        CCallError::Bank {
            src: ShuffleLoc::reg(gp(RETURN_GPR)),
            dst: ShuffleLoc::reg(fp(3)),
        },
        "move gp0 to fp3 crosses register banks",
    );
    assert_ccall(
        lower_sysv(
            CCallee::tmp(gp(12)),
            &[],
            CReturn::Value(CValue::Void),
            &[ShuffleLoc::reg(gp(40))],
        )
        .unwrap_err(),
        CCallError::Count {
            role: "result",
            expected: 0,
            got: 1,
        },
        "result count 1 does not match the 0 places",
    );
    assert_ccall(
        lower_sysv(
            CCallee::tmp(gp(12)),
            &[],
            CReturn::Pair(CValue::Int64, CValue::Int64),
            &[ShuffleLoc::reg(gp(40)), ShuffleLoc::reg(gp(40))],
        )
        .unwrap_err(),
        CCallError::Move(ShuffleError::DuplicateDestination {
            loc: ShuffleLoc::reg(gp(40)),
        }),
        "c-call move failed: gp40 is the destination of more than one copy",
    );
    assert_ccall(
        lower_sysv(
            CCallee::tmp(gp(CCALL_SCRATCH_GPR)),
            &[],
            CReturn::Value(CValue::Void),
            &[],
        )
        .unwrap_err(),
        CCallError::Scratch {
            tmp: gp(CCALL_SCRATCH_GPR),
        },
        "c-call scratch gp10 is the callee and is live across the moves",
    );
    assert_ccall(
        lower_sysv(
            CCallee::Addr {
                base: gp(11),
                offset: 16,
            },
            &[],
            CReturn::Value(CValue::Void),
            &[],
        )
        .unwrap_err(),
        CCallError::Scratch { tmp: gp(11) },
        "c-call scratch gp11 is the callee and is live across the moves",
    );
    for callee in [
        CCallee::Imm,
        CCallee::Address,
        CCallee::tmp(fp(1)),
        CCallee::Addr {
            base: fp(8),
            offset: 0,
        },
    ] {
        assert_ccall(
            lower_sysv(callee, &[], CReturn::Value(CValue::Void), &[]).unwrap_err(),
            CCallError::Callee,
            callee_message,
        );
    }
}

#[test]
fn ccall_lowering_keeps_stack_sources_dead_before_argument_registers() {
    let lowered = seven_int_lowering();
    let mut insts = vec![Inst::mentions([mention(gp(3), Role::Def)])];
    insts.extend(lowered.insts().unwrap());
    insts.push(Inst::mentions([mention(gp(3), Role::Use)]));
    insts.push(Inst::mentions([mention(gp(40), Role::Use)]));
    let procedure = code([block(insts, [])]);
    let facts = &analyze(&procedure, Options::default()).unwrap().blocks[0];
    let call = &facts.boundaries[8];
    assert_eq!(
        call.live,
        set(&[gp(3), gp(30), gp(7), gp(6), gp(2), gp(1), gp(8), gp(9)])
    );
    assert!(!call.live.contains(&gp(26)));
    assert!(!call.live.contains(&gp(20)));
    assert!(!call.live.contains(&gp(40)));
    assert!(!facts.boundaries[2].live.contains(&gp(26)));
    let after = &facts.boundaries[9];
    assert!(after.defs.contains(&gp(7)));
    assert!(after.defs.contains(&gp(CCALL_SCRATCH_GPR)));
    assert!(after.defs.contains(&gp(RETURN_GPR)));
    assert!(!after.live.contains(&gp(7)));

    let graph = build_interference(&procedure, Options::default()).unwrap();
    assert!(!graph.gp.contains(gp(20), gp(6)));
    assert!(!graph.gp.contains(gp(26), gp(7)));
    assert!(!graph.gp.contains(gp(20), gp(7)));
    assert!(graph.gp.contains(gp(21), gp(7)));
    assert!(graph.gp.contains(gp(3), gp(CCALL_SCRATCH_GPR)));
    assert!(graph.gp.contains(gp(3), gp(RETURN_GPR)));
}

fn expect_imm(mov: &CCallMove, value: i64, dst: ShuffleLoc, width: u32, form: ImmForm, bits: u64) {
    match *mov {
        CCallMove::Immediate {
            value: got,
            dst: got_dst,
            width: got_width,
            form: got_form,
        } => {
            assert_eq!(got, value);
            assert_eq!(got_dst, dst);
            assert_eq!(got_width, width);
            assert_eq!(got_form, form);
            assert_eq!(got_form.materialize(got, got_width), Some(bits));
        }
        CCallMove::Copy(_) => panic!("expected an immediate"),
    }
}

fn relay_of(mov: &CCallMove) -> Tmp {
    match *mov {
        CCallMove::Immediate {
            dst: ShuffleLoc::Reg(tmp),
            form: ImmForm::BigImm,
            ..
        } => tmp,
        _ => panic!("expected a big immediate into a register"),
    }
}

#[test]
fn ccall_lowering_moves_integer_immediates_at_their_width() {
    let wide = 1i64 << 32;
    let huge = 1i64 << 40;
    let args = vec![
        CCallArg::loc(CValue::Int64, ShuffleLoc::reg(gp(20))),
        CCallArg::imm(CValue::Int64, 42),
        CCallArg::imm(CValue::Int32, -1),
        CCallArg::imm(CValue::Int64, wide),
        CCallArg::loc(CValue::Int64, ShuffleLoc::reg(gp(21))),
        CCallArg::imm(CValue::Int64, i32::MAX as i64),
        CCallArg::imm(CValue::Int32, 3),
        CCallArg::imm(CValue::Int64, -1),
        CCallArg::imm(CValue::Int64, huge),
        CCallArg::imm(CValue::Int64, i64::MIN),
    ];
    let lowered = lower_sysv(
        CCallee::tmp(gp(12)),
        &args,
        CReturn::Value(CValue::Void),
        &[],
    )
    .unwrap();
    let again = lower_sysv(
        CCallee::tmp(gp(12)),
        &args,
        CReturn::Value(CValue::Void),
        &[],
    )
    .unwrap();
    assert_eq!(lowered, again);
    assert_eq!(lowered.plan.args[0], gp_place(7, 8));
    assert_eq!(lowered.plan.args[1], gp_place(6, 8));
    assert_eq!(lowered.plan.args[2], gp_place(2, 4));
    assert_eq!(lowered.plan.args[3], gp_place(1, 8));
    assert_eq!(lowered.plan.args[4], gp_place(8, 8));
    assert_eq!(lowered.plan.args[5], gp_place(9, 8));
    assert_eq!(lowered.plan.args[6], stack_place(Bank::Gp, 0, 0, 4));
    assert_eq!(lowered.plan.args[7], stack_place(Bank::Gp, 8, 1, 8));
    assert_eq!(lowered.plan.args[8], stack_place(Bank::Gp, 16, 2, 8));
    assert_eq!(lowered.plan.args[9], stack_place(Bank::Gp, 24, 3, 8));
    assert_eq!(lowered.plan.stack_bytes, 32);
    assert_eq!(lowered.plan.call_arg_area, 32);
    let CCallArguments::Split { stack, registers } = &lowered.arguments else {
        panic!("virtual and immediate sources stay ordered");
    };
    let relay = gp(22);
    expect_imm(
        &stack[0],
        3,
        ShuffleLoc::slot(Bank::Gp, 0),
        4,
        ImmForm::Imm,
        3,
    );
    expect_imm(
        &stack[1],
        -1,
        ShuffleLoc::slot(Bank::Gp, 1),
        8,
        ImmForm::Imm,
        u64::MAX,
    );
    expect_imm(
        &stack[2],
        huge,
        ShuffleLoc::reg(relay),
        8,
        ImmForm::BigImm,
        1u64 << 40,
    );
    expect_copy(
        &stack[3],
        ShuffleLoc::reg(relay),
        ShuffleLoc::slot(Bank::Gp, 2),
        8,
    );
    expect_imm(
        &stack[4],
        i64::MIN,
        ShuffleLoc::reg(relay),
        8,
        ImmForm::BigImm,
        i64::MIN as u64,
    );
    expect_copy(
        &stack[5],
        ShuffleLoc::reg(relay),
        ShuffleLoc::slot(Bank::Gp, 3),
        8,
    );
    assert_eq!(stack.len(), 6);
    expect_copy(
        &registers[0],
        ShuffleLoc::reg(gp(20)),
        ShuffleLoc::reg(gp(7)),
        8,
    );
    expect_imm(
        &registers[1],
        42,
        ShuffleLoc::reg(gp(6)),
        8,
        ImmForm::Imm,
        42,
    );
    expect_imm(
        &registers[2],
        -1,
        ShuffleLoc::reg(gp(2)),
        4,
        ImmForm::Imm,
        0xffff_ffff,
    );
    expect_imm(
        &registers[3],
        wide,
        ShuffleLoc::reg(gp(1)),
        8,
        ImmForm::BigImm,
        1u64 << 32,
    );
    expect_copy(
        &registers[4],
        ShuffleLoc::reg(gp(21)),
        ShuffleLoc::reg(gp(8)),
        8,
    );
    expect_imm(
        &registers[5],
        i32::MAX as i64,
        ShuffleLoc::reg(gp(9)),
        8,
        ImmForm::Imm,
        i32::MAX as u64,
    );
    assert_eq!(registers.len(), 6);

    let insts = lowered.insts().unwrap();
    assert_eq!(insts.len(), 13);
    assert_eq!(insts[0], Inst::pad());
    assert_eq!(insts[1], Inst::pad());
    assert_eq!(insts[2], Inst::mentions([mention(relay, Role::Def)]));
    assert!(!insts[2].coalescable_move);
    assert_eq!(insts[3], Inst::mentions([mention(relay, Role::Use)]));
    assert_eq!(insts[4], Inst::mentions([mention(relay, Role::Def)]));
    assert_eq!(insts[5], Inst::mentions([mention(relay, Role::Use)]));
    assert_eq!(insts[6], Inst::coalescable_move(gp(20), gp(7)));
    assert_eq!(insts[7], Inst::mentions([mention(gp(6), Role::Def)]));
    assert!(!insts[7].coalescable_move);
    assert_eq!(insts[8], Inst::mentions([mention(gp(2), Role::ZDef)]));
    assert!(!insts[8].coalescable_move);
    assert_eq!(insts[9], Inst::mentions([mention(gp(1), Role::Def)]));
    assert!(!insts[9].coalescable_move);
    assert_eq!(insts[10], Inst::coalescable_move(gp(21), gp(8)));
    assert_eq!(insts[11], Inst::mentions([mention(gp(9), Role::Def)]));
    assert!(!insts[11].coalescable_move);
    assert_eq!(insts[12], lowered.call.inst().unwrap());
    assert!(!insts[12].coalescable_move);
    assert_eq!(
        &lowered.call.operands[5..],
        &[
            reg_use(gp(7)),
            reg_use(gp(6)),
            reg_use(gp(2)),
            reg_use(gp(1)),
            reg_use(gp(8)),
            reg_use(gp(9)),
        ]
    );

    assert_eq!(
        ImmForm::Imm.materialize(i32::MIN as i64, 4),
        Some(0x8000_0000)
    );
    assert_eq!(
        ImmForm::Imm.materialize(i32::MIN as i64, 8),
        Some(0xffff_ffff_8000_0000)
    );
    let narrow_min = lower_sysv(
        CCallee::tmp(gp(12)),
        &[CCallArg::imm(CValue::Int32, i32::MIN as i64)],
        CReturn::Value(CValue::Void),
        &[],
    )
    .unwrap();
    let CCallArguments::Split {
        stack: min_stack,
        registers: min_regs,
    } = &narrow_min.arguments
    else {
        panic!("an in-range int32 immediate stays ordered");
    };
    assert!(min_stack.is_empty());
    expect_imm(
        &min_regs[0],
        i32::MIN as i64,
        ShuffleLoc::reg(gp(7)),
        4,
        ImmForm::Imm,
        0x8000_0000,
    );
}

#[test]
fn ccall_lowering_picks_a_relay_above_the_live_temporaries() {
    let mut direct = Vec::new();
    for _ in 0..6 {
        direct.push(CCallArg::imm(CValue::Int64, 1));
    }
    direct.push(CCallArg::imm(CValue::Int64, -1));
    let stored = lower_sysv(
        CCallee::tmp(gp(12)),
        &direct,
        CReturn::Value(CValue::Void),
        &[],
    )
    .unwrap();
    let CCallArguments::Split {
        stack: direct_stack,
        ..
    } = &stored.arguments
    else {
        panic!("immediates with no hardware source stay ordered");
    };
    assert_eq!(direct_stack.len(), 1);
    expect_imm(
        &direct_stack[0],
        -1,
        ShuffleLoc::slot(Bank::Gp, 0),
        8,
        ImmForm::Imm,
        u64::MAX,
    );
    assert_eq!(stored.insts().unwrap()[0], Inst::pad());
    assert_eq!(stored.plan.call_arg_area, 16);

    let mut args = direct;
    args[6] = CCallArg::imm(CValue::Int64, 1i64 << 40);
    let fresh = lower_sysv(
        CCallee::tmp(gp(12)),
        &args,
        CReturn::Value(CValue::Void),
        &[],
    )
    .unwrap();
    let CCallArguments::Split { stack, .. } = &fresh.arguments else {
        panic!("a stack big immediate stays in the stack group");
    };
    assert_eq!(relay_of(&stack[0]), gp(16));
    let callee_blocks = lower_sysv(
        CCallee::tmp(gp(20)),
        &args,
        CReturn::Value(CValue::Void),
        &[],
    )
    .unwrap();
    let CCallArguments::Split {
        stack: blocked_stack,
        ..
    } = &callee_blocks.arguments
    else {
        panic!("a stack big immediate stays in the stack group");
    };
    assert_eq!(relay_of(&blocked_stack[0]), gp(21));
    let result_blocks = lower_sysv(
        CCallee::tmp(gp(12)),
        &args,
        CReturn::Value(CValue::Int64),
        &[ShuffleLoc::reg(gp(30))],
    )
    .unwrap();
    let CCallArguments::Split {
        stack: result_stack,
        ..
    } = &result_blocks.arguments
    else {
        panic!("a stack big immediate stays in the stack group");
    };
    assert_eq!(relay_of(&result_stack[0]), gp(31));
}

#[test]
fn ccall_lowering_shuffles_immediates_with_aliasing_sources() {
    let wide = 1i64 << 32;
    let args = vec![
        CCallArg::loc(CValue::Int64, ShuffleLoc::reg(gp(6))),
        CCallArg::imm(CValue::Int64, 5),
        CCallArg::loc(CValue::Int64, ShuffleLoc::slot(Bank::Gp, 0)),
        CCallArg::loc(CValue::Int64, ShuffleLoc::reg(gp(20))),
        CCallArg::imm(CValue::Int64, wide),
        CCallArg::loc(CValue::Int64, ShuffleLoc::reg(gp(21))),
        CCallArg::imm(CValue::Int64, 9),
    ];
    let lowered = lower_sysv(
        CCallee::tmp(gp(12)),
        &args,
        CReturn::Value(CValue::Void),
        &[],
    )
    .unwrap();
    assert_eq!(lowered.plan.call_arg_area, 16);
    assert_eq!(lowered.plan.args[6], stack_place(Bank::Gp, 0, 0, 8));
    let CCallArguments::Simultaneous { copies, immediates } = &lowered.arguments else {
        panic!("a hardware or slot source is one shuffle");
    };
    assert_eq!(immediates.len(), 3);
    expect_imm(
        &immediates[0],
        5,
        ShuffleLoc::reg(gp(22)),
        8,
        ImmForm::Imm,
        5,
    );
    expect_imm(
        &immediates[1],
        wide,
        ShuffleLoc::reg(gp(23)),
        8,
        ImmForm::BigImm,
        1u64 << 32,
    );
    expect_imm(
        &immediates[2],
        9,
        ShuffleLoc::reg(gp(24)),
        8,
        ImmForm::Imm,
        9,
    );
    let sources = [
        ShuffleLoc::reg(gp(6)),
        ShuffleLoc::reg(gp(22)),
        ShuffleLoc::slot(Bank::Gp, 0),
        ShuffleLoc::reg(gp(20)),
        ShuffleLoc::reg(gp(23)),
        ShuffleLoc::reg(gp(21)),
        ShuffleLoc::reg(gp(24)),
    ];
    let marshalled = marshal_c_call(&lowered.plan, &sources, &[], &abi_scratch()).unwrap();
    assert_eq!(*copies, marshalled.arguments);
    let mut seed = Vec::new();
    for reg in 0..16u32 {
        seed.push((ShuffleLoc::reg(gp(reg)), 0));
    }
    seed.extend([
        (ShuffleLoc::reg(gp(6)), 2),
        (ShuffleLoc::reg(gp(7)), 1),
        (ShuffleLoc::slot(Bank::Gp, 0), 10),
        (ShuffleLoc::reg(gp(20)), 30),
        (ShuffleLoc::reg(gp(21)), 40),
        (ShuffleLoc::reg(gp(22)), 5),
        (ShuffleLoc::reg(gp(23)), 99),
        (ShuffleLoc::reg(gp(24)), 9),
    ]);
    let right = run_moves(&copies.steps, &seed);
    assert_eq!(right[&ShuffleLoc::reg(gp(7))], 2);
    assert_eq!(right[&ShuffleLoc::reg(gp(6))], 5);
    assert_eq!(right[&ShuffleLoc::reg(gp(2))], 10);
    assert_eq!(right[&ShuffleLoc::reg(gp(1))], 30);
    assert_eq!(right[&ShuffleLoc::reg(gp(8))], 99);
    assert_eq!(right[&ShuffleLoc::reg(gp(9))], 40);
    assert_eq!(right[&ShuffleLoc::slot(Bank::Gp, 0)], 9);

    let locations = [
        ParallelCopy {
            src: ShuffleLoc::reg(gp(6)),
            dst: ShuffleLoc::reg(gp(7)),
            width: 8,
        },
        ParallelCopy {
            src: ShuffleLoc::slot(Bank::Gp, 0),
            dst: ShuffleLoc::reg(gp(2)),
            width: 8,
        },
        ParallelCopy {
            src: ShuffleLoc::reg(gp(20)),
            dst: ShuffleLoc::reg(gp(1)),
            width: 8,
        },
        ParallelCopy {
            src: ShuffleLoc::reg(gp(21)),
            dst: ShuffleLoc::reg(gp(9)),
            width: 8,
        },
    ];
    let location_plan = plan_shuffle(&locations, &abi_scratch()).unwrap();
    let mut early = seed.clone();
    early
        .retain(|(loc, _)| *loc != ShuffleLoc::reg(gp(6)) && *loc != ShuffleLoc::slot(Bank::Gp, 0));
    early.push((ShuffleLoc::reg(gp(6)), 5));
    early.push((ShuffleLoc::slot(Bank::Gp, 0), 9));
    let wrong = run_moves(&location_plan.steps, &early);
    assert_eq!(wrong[&ShuffleLoc::reg(gp(7))], 5);
    assert_eq!(wrong[&ShuffleLoc::reg(gp(2))], 9);
    assert_ne!(
        wrong[&ShuffleLoc::reg(gp(7))],
        right[&ShuffleLoc::reg(gp(7))]
    );
    assert_ne!(
        wrong[&ShuffleLoc::reg(gp(2))],
        right[&ShuffleLoc::reg(gp(2))]
    );
    assert!(lowered.insts().is_ok());
}

#[test]
fn ccall_lowering_refuses_a_bad_immediate_before_mutation() {
    let callee_message =
        "the c-call callee must be a gp temporary; an immediate or an address is rejected";
    let wide = 1i64 << 32;
    let below = i32::MIN as i64 - 1;
    let wide_message =
        format!("argument 0 immediate {wide} does not fit in a signed 32-bit immediate");
    let below_message =
        format!("argument 0 immediate {below} does not fit in a signed 32-bit immediate");
    assert_ccall(
        lower_sysv(
            CCallee::tmp(gp(12)),
            &[CCallArg::imm(CValue::Float, 1)],
            CReturn::Value(CValue::Void),
            &[],
        )
        .unwrap_err(),
        CCallError::ImmediateKind { index: 0, value: 1 },
        "argument 0 immediate 1 is not a gp integer",
    );
    assert_ccall(
        lower_sysv(
            CCallee::tmp(gp(12)),
            &[CCallArg::imm(CValue::Double, 1)],
            CReturn::Value(CValue::Void),
            &[],
        )
        .unwrap_err(),
        CCallError::ImmediateKind { index: 0, value: 1 },
        "argument 0 immediate 1 is not a gp integer",
    );
    assert_ccall(
        lower_sysv(
            CCallee::tmp(gp(12)),
            &[CCallArg::imm(CValue::Int32, wide)],
            CReturn::Value(CValue::Void),
            &[],
        )
        .unwrap_err(),
        CCallError::ImmediateRange {
            index: 0,
            value: wide,
        },
        &wide_message,
    );
    assert_ccall(
        lower_sysv(
            CCallee::tmp(gp(12)),
            &[CCallArg::imm(CValue::Int32, below)],
            CReturn::Value(CValue::Void),
            &[],
        )
        .unwrap_err(),
        CCallError::ImmediateRange {
            index: 0,
            value: below,
        },
        &below_message,
    );

    let trailing = vec![
        CCallArg::loc(CValue::Int64, ShuffleLoc::reg(gp(20))),
        CCallArg::imm(CValue::Int32, wide),
    ];
    let before = trailing.clone();
    let trailing_message =
        format!("argument 1 immediate {wide} does not fit in a signed 32-bit immediate");
    assert_ccall(
        lower_sysv(
            CCallee::tmp(gp(12)),
            &trailing,
            CReturn::Value(CValue::Void),
            &[],
        )
        .unwrap_err(),
        CCallError::ImmediateRange {
            index: 1,
            value: wide,
        },
        &trailing_message,
    );
    assert_eq!(trailing, before);

    assert_ccall(
        lower_sysv(
            CCallee::tmp(gp(CCALL_SCRATCH_GPR)),
            &[CCallArg::imm(CValue::Int32, wide)],
            CReturn::Value(CValue::Void),
            &[],
        )
        .unwrap_err(),
        CCallError::ImmediateRange {
            index: 0,
            value: wide,
        },
        &wide_message,
    );
    assert_ccall(
        lower_sysv(
            CCallee::tmp(gp(CCALL_SCRATCH_GPR)),
            &[CCallArg::imm(CValue::Int64, 1)],
            CReturn::Value(CValue::Void),
            &[],
        )
        .unwrap_err(),
        CCallError::Scratch {
            tmp: gp(CCALL_SCRATCH_GPR),
        },
        "c-call scratch gp10 is the callee and is live across the moves",
    );
    assert_ccall(
        lower_sysv(
            CCallee::Imm,
            &[CCallArg::imm(CValue::Int64, 1)],
            CReturn::Value(CValue::Void),
            &[],
        )
        .unwrap_err(),
        CCallError::Callee,
        callee_message,
    );
    let scratch = abi_scratch();
    assert_ccall(
        lower_c_call(
            CallingConvention::WindowsX64,
            CCallee::tmp(gp(12)),
            &[CCallArg::imm(CValue::Int32, wide)],
            CReturn::Value(CValue::Void),
            &[],
            &scratch,
        )
        .unwrap_err(),
        CCallError::Convention {
            convention: CallingConvention::WindowsX64,
        },
        "Windows x64 is not the Linux x86-64 system v convention",
    );
    assert_ccall(
        lower_sysv(
            CCallee::tmp(gp(12)),
            &[CCallArg::imm(CValue::V128, 1)],
            CReturn::Value(CValue::Void),
            &[],
        )
        .unwrap_err(),
        CCallError::VectorArgument { index: 0 },
        "argument 0 is a v128",
    );
    assert_ccall(
        lower_sysv(
            CCallee::tmp(gp(12)),
            &[CCallArg::imm(CValue::Void, 1)],
            CReturn::Value(CValue::Void),
            &[],
        )
        .unwrap_err(),
        CCallError::VoidArgument { index: 0 },
        "argument 0 is void",
    );
}

#[test]
fn ccall_immediate_def_dies_before_later_argument_registers() {
    let preserved = gp(3);
    let rdi = gp(7);
    let lowered = lower_sysv(
        CCallee::tmp(gp(12)),
        &[CCallArg::imm(CValue::Int64, 1)],
        CReturn::Value(CValue::Void),
        &[],
    )
    .unwrap();
    let insts = lowered.insts().unwrap();
    assert_eq!(insts.len(), 2);
    assert!(!insts[0].coalescable_move);
    assert_eq!(insts[0].mentions, vec![mention(rdi, Role::Def)]);
    let procedure = code([block(
        [
            Inst::mentions([mention(preserved, Role::Def)]),
            insts[0].clone(),
            insts[1].clone(),
            Inst::mentions([mention(preserved, Role::Use)]),
        ],
        [],
    )]);
    let facts = &analyze(&procedure, Options::default()).unwrap().blocks[0];
    assert!(!facts.live_in.contains(&rdi));
    let graph = build_interference(&procedure, Options::default()).unwrap();
    assert!(graph.gp.contains(preserved, rdi));
    assert!(graph.gp.contains(preserved, gp(CCALL_SCRATCH_GPR)));

    let mut args = Vec::new();
    for _ in 0..6 {
        args.push(CCallArg::imm(CValue::Int64, 1));
    }
    args.push(CCallArg::imm(CValue::Int64, 1i64 << 32));
    let stacked = lower_sysv(
        CCallee::tmp(gp(12)),
        &args,
        CReturn::Value(CValue::Void),
        &[],
    )
    .unwrap();
    let relay = gp(16);
    let lowered_insts = stacked.insts().unwrap();
    let def_at = lowered_insts
        .iter()
        .position(|inst| {
            inst.mentions
                .iter()
                .any(|item| item.tmp == relay && item.role == Role::Def)
        })
        .expect("big immediate defines the relay");
    let use_at = lowered_insts
        .iter()
        .position(|inst| {
            inst.mentions
                .iter()
                .any(|item| item.tmp == relay && item.role == Role::Use)
        })
        .expect("the width move uses the relay");
    assert!(def_at < use_at);
    assert!(
        lowered_insts[use_at + 1]
            .mentions
            .iter()
            .any(|item| { item.tmp == rdi && item.role == Role::Def })
    );
    assert!(
        lowered_insts[use_at + 1]
            .mentions
            .iter()
            .all(|item| item.tmp != relay)
    );
    let mut body = vec![Inst::mentions([mention(preserved, Role::Def)])];
    body.extend(lowered_insts);
    body.push(Inst::mentions([mention(preserved, Role::Use)]));
    let procedure = code([block(body, [])]);
    let facts = &analyze(&procedure, Options::default()).unwrap().blocks[0];
    let use_boundary = use_at + 1;
    assert!(facts.boundaries[use_boundary].uses.contains(&relay));
    assert!(!facts.boundaries[use_boundary + 1].live.contains(&relay));
    let graph = build_interference(&procedure, Options::default()).unwrap();
    assert!(!graph.gp.contains(relay, rdi));
    assert!(graph.gp.contains(preserved, rdi));
    assert!(graph.gp.contains(preserved, gp(CCALL_SCRATCH_GPR)));
}

#[test]
fn ccall_lowering_shuffles_overlapping_registers_through_stack_destinations() {
    let rdi = gp(7);
    let rsi = gp(6);
    let rdx = gp(2);
    let mut args = vec![
        CCallArg::loc(CValue::Int64, ShuffleLoc::reg(rdx)),
        CCallArg::loc(CValue::Int64, ShuffleLoc::reg(rdi)),
        CCallArg::loc(CValue::Int64, ShuffleLoc::reg(rsi)),
    ];
    args.extend(int_args(20, 3));
    args.push(CCallArg::loc(CValue::Int64, ShuffleLoc::reg(rdi)));
    let cycled = lower_sysv(
        CCallee::tmp(gp(12)),
        &args,
        CReturn::Value(CValue::Void),
        &[],
    )
    .unwrap();
    assert_eq!(cycled.plan.call_arg_area, 16);
    assert_eq!(cycled.plan.args[6], stack_place(Bank::Gp, 0, 0, 8));
    let CCallArguments::Simultaneous {
        copies: cycle_plan,
        immediates,
    } = &cycled.arguments
    else {
        panic!("overlapping hardware sources are one shuffle");
    };
    assert!(immediates.is_empty());
    let sources: Vec<ShuffleLoc> = args
        .iter()
        .map(|arg| match arg.source {
            CCallSource::Loc(loc) => loc,
            CCallSource::Imm(value) => panic!("argument immediate {value} is not a shuffle source"),
        })
        .collect();
    let marshalled = marshal_c_call(&cycled.plan, &sources, &[], &abi_scratch()).unwrap();
    assert_eq!(*cycle_plan, marshalled.arguments);
    let copies: Vec<ParallelCopy> = sources
        .iter()
        .zip(&cycled.plan.args)
        .map(|(&src, place)| ParallelCopy {
            src,
            dst: place.shuffle_loc(),
            width: place.width(),
        })
        .collect();
    let seed = gp_seed(
        &[(7, 1), (6, 2), (2, 3), (20, 30), (21, 31), (22, 32)],
        &[(0, 9)],
    );
    assert_parallel_copies(&cycle_plan.steps, &copies, &seed);
    let memory = run_moves(&cycle_plan.steps, &seed);
    assert_eq!(memory[&ShuffleLoc::reg(rdi)], 3);
    assert_eq!(memory[&ShuffleLoc::reg(rsi)], 1);
    assert_eq!(memory[&ShuffleLoc::reg(rdx)], 2);
    assert_eq!(memory[&ShuffleLoc::slot(Bank::Gp, 0)], 1);
    assert_eq!(memory[&ShuffleLoc::reg(gp(1))], 30);
    assert!(cycled.insts().is_ok());

    let mut exchanged = int_args(20, 6);
    exchanged[0] = CCallArg::loc(CValue::Int64, ShuffleLoc::slot(Bank::Gp, 0));
    exchanged.push(CCallArg::loc(CValue::Int64, ShuffleLoc::reg(rdi)));
    let stacked = lower_sysv(
        CCallee::tmp(gp(12)),
        &exchanged,
        CReturn::Value(CValue::Void),
        &[],
    )
    .unwrap();
    let CCallArguments::Simultaneous {
        copies: stack_plan,
        immediates: stack_immediates,
    } = &stacked.arguments
    else {
        panic!("a stack destination that aliases a register is one shuffle");
    };
    assert!(stack_immediates.is_empty());
    let stack_sources: Vec<ShuffleLoc> = exchanged
        .iter()
        .map(|arg| match arg.source {
            CCallSource::Loc(loc) => loc,
            CCallSource::Imm(value) => panic!("argument immediate {value} is not a shuffle source"),
        })
        .collect();
    let stack_marshal = marshal_c_call(&stacked.plan, &stack_sources, &[], &abi_scratch()).unwrap();
    assert_eq!(*stack_plan, stack_marshal.arguments);
    let stack_copies: Vec<ParallelCopy> = stack_sources
        .iter()
        .zip(&stacked.plan.args)
        .map(|(&src, place)| ParallelCopy {
            src,
            dst: place.shuffle_loc(),
            width: place.width(),
        })
        .collect();
    let stack_seed = gp_seed(
        &[(7, 20), (21, 31), (22, 32), (23, 33), (24, 34), (25, 35)],
        &[(0, 10)],
    );
    assert_parallel_copies(&stack_plan.steps, &stack_copies, &stack_seed);
    let stack_memory = run_moves(&stack_plan.steps, &stack_seed);
    assert_eq!(stack_memory[&ShuffleLoc::reg(rdi)], 10);
    assert_eq!(stack_memory[&ShuffleLoc::slot(Bank::Gp, 0)], 20);

    let narrowed = lower_sysv(
        CCallee::tmp(gp(12)),
        &[
            CCallArg::loc(CValue::Int32, ShuffleLoc::reg(rsi)),
            CCallArg::loc(CValue::Int32, ShuffleLoc::reg(rdi)),
        ],
        CReturn::Value(CValue::Void),
        &[],
    )
    .unwrap();
    let CCallArguments::Simultaneous {
        copies: narrow_plan,
        ..
    } = &narrowed.arguments
    else {
        panic!("a 32-bit register cycle is one shuffle");
    };
    assert!(narrow_plan.steps.iter().all(|step| step.width == 4));
    let narrow_insts = narrowed.insts().unwrap();
    assert_eq!(narrow_insts.len(), narrow_plan.steps.len() + 1);
    assert!(narrow_insts[..narrow_insts.len() - 1].iter().all(|inst| {
        inst.coalescable_move && inst.mentions.iter().any(|item| item.role == Role::ZDef)
    }));
    assert!(matches!(
        narrowed.call.operands[5],
        CCallOperand::Reg(reg) if reg.tmp == rdi && reg.width == CCALL_ROLE_WIDTH && reg.role == Role::Use
    ));
    let narrow_seed = gp_seed(&[(7, 4), (6, 5)], &[]);
    let narrow_copies = [
        slots(ShuffleLoc::reg(rsi), ShuffleLoc::reg(rdi), 4),
        slots(ShuffleLoc::reg(rdi), ShuffleLoc::reg(rsi), 4),
    ];
    assert_parallel_copies(&narrow_plan.steps, &narrow_copies, &narrow_seed);

    let floats = lower_sysv(
        CCallee::tmp(gp(12)),
        &[
            CCallArg::loc(CValue::Double, ShuffleLoc::reg(fp(1))),
            CCallArg::loc(CValue::Double, ShuffleLoc::reg(fp(0))),
        ],
        CReturn::Value(CValue::Void),
        &[],
    )
    .unwrap();
    let CCallArguments::Simultaneous {
        copies: float_plan, ..
    } = &floats.arguments
    else {
        panic!("overlapping fp registers are one shuffle");
    };
    let float_sources = [ShuffleLoc::reg(fp(1)), ShuffleLoc::reg(fp(0))];
    let float_marshal = marshal_c_call(&floats.plan, &float_sources, &[], &abi_scratch()).unwrap();
    assert_eq!(*float_plan, float_marshal.arguments);
    let mut float_seed = vec![
        (ShuffleLoc::reg(fp(0)), 4),
        (ShuffleLoc::reg(fp(1)), 5),
        (ShuffleLoc::reg(fp(8)), 0),
    ];
    for reg in 0..16u32 {
        float_seed.push((ShuffleLoc::reg(gp(reg)), 0));
    }
    let float_copies = [
        slots(ShuffleLoc::reg(fp(1)), ShuffleLoc::reg(fp(0)), 8),
        slots(ShuffleLoc::reg(fp(0)), ShuffleLoc::reg(fp(1)), 8),
    ];
    assert_parallel_copies(&float_plan.steps, &float_copies, &float_seed);
    assert_eq!(float_plan.steps[0].width, 8);

    let mut spilled = vec![CCallArg::loc(CValue::Double, ShuffleLoc::slot(Bank::Fp, 0))];
    for offset in 0..7u32 {
        spilled.push(CCallArg::loc(
            CValue::Double,
            ShuffleLoc::reg(fp(20 + offset)),
        ));
    }
    spilled.push(CCallArg::loc(CValue::Double, ShuffleLoc::reg(fp(0))));
    let fp_stack = lower_sysv(
        CCallee::tmp(gp(12)),
        &spilled,
        CReturn::Value(CValue::Void),
        &[],
    )
    .unwrap();
    assert_eq!(fp_stack.plan.call_arg_area, 16);
    let CCallArguments::Simultaneous {
        copies: fp_stack_plan,
        ..
    } = &fp_stack.arguments
    else {
        panic!("an fp stack destination is one shuffle");
    };
    let mut fp_seed = vec![
        (ShuffleLoc::reg(fp(0)), 9),
        (ShuffleLoc::reg(fp(8)), 0),
        (ShuffleLoc::slot(Bank::Fp, 0), 8),
    ];
    for offset in 0..7u32 {
        fp_seed.push((ShuffleLoc::reg(fp(20 + offset)), 40 + offset));
    }
    for reg in 0..16u32 {
        fp_seed.push((ShuffleLoc::reg(gp(reg)), 0));
    }
    let fp_copies: Vec<ParallelCopy> = spilled
        .iter()
        .zip(&fp_stack.plan.args)
        .map(|(arg, place)| {
            let CCallSource::Loc(src) = arg.source else {
                panic!("a double argument is a location");
            };
            ParallelCopy {
                src,
                dst: place.shuffle_loc(),
                width: place.width(),
            }
        })
        .collect();
    assert_parallel_copies(&fp_stack_plan.steps, &fp_copies, &fp_seed);
    let fp_memory = run_moves(&fp_stack_plan.steps, &fp_seed);
    assert_eq!(fp_memory[&ShuffleLoc::reg(fp(0))], 8);
    assert_eq!(fp_memory[&ShuffleLoc::slot(Bank::Fp, 0)], 9);
    assert!(fp_stack.insts().is_ok());

    let swapped_results = lower_sysv(
        CCallee::tmp(gp(12)),
        &[],
        CReturn::Pair(CValue::Int64, CValue::Int64),
        &[
            ShuffleLoc::reg(gp(RETURN_GPR2)),
            ShuffleLoc::reg(gp(RETURN_GPR)),
        ],
    )
    .unwrap();
    let CCallResults::Simultaneous(result_cycle) = &swapped_results.results else {
        panic!("overlapping result registers are one shuffle");
    };
    let result_seed = gp_seed(&[(0, 11), (2, 22)], &[]);
    let result_copies = [
        slots(
            ShuffleLoc::reg(gp(RETURN_GPR)),
            ShuffleLoc::reg(gp(RETURN_GPR2)),
            8,
        ),
        slots(
            ShuffleLoc::reg(gp(RETURN_GPR2)),
            ShuffleLoc::reg(gp(RETURN_GPR)),
            8,
        ),
    ];
    assert_parallel_copies(&result_cycle.steps, &result_copies, &result_seed);
    let result_memory = run_moves(&result_cycle.steps, &result_seed);
    assert_eq!(result_memory[&ShuffleLoc::reg(gp(RETURN_GPR))], 22);
    assert_eq!(result_memory[&ShuffleLoc::reg(gp(RETURN_GPR2))], 11);

    let to_stack = lower_sysv(
        CCallee::tmp(gp(12)),
        &[],
        CReturn::Pair(CValue::Int64, CValue::Int64),
        &[
            ShuffleLoc::slot(Bank::Gp, 4),
            ShuffleLoc::reg(gp(RETURN_GPR)),
        ],
    )
    .unwrap();
    let CCallResults::Simultaneous(result_shift) = &to_stack.results else {
        panic!("a stack result and a return register are one shuffle");
    };
    let shift_seed = gp_seed(&[(0, 11), (2, 22)], &[(4, 0)]);
    let shift_copies = [
        slots(
            ShuffleLoc::reg(gp(RETURN_GPR)),
            ShuffleLoc::slot(Bank::Gp, 4),
            8,
        ),
        slots(
            ShuffleLoc::reg(gp(RETURN_GPR2)),
            ShuffleLoc::reg(gp(RETURN_GPR)),
            8,
        ),
    ];
    assert_parallel_copies(&result_shift.steps, &shift_copies, &shift_seed);
    let shift_memory = run_moves(&result_shift.steps, &shift_seed);
    assert_eq!(shift_memory[&ShuffleLoc::slot(Bank::Gp, 4)], 11);
    assert_eq!(shift_memory[&ShuffleLoc::reg(gp(RETURN_GPR))], 22);

    let result_scratch = ShuffleScratch {
        gp: vec![gp(RETURN_GPR2), gp(CCALL_SCRATCH_GPR), gp(11)],
        fp: vec![fp(8)],
    };
    let stacked_results = lower_c_call(
        CallingConvention::LinuxX64SysV,
        CCallee::tmp(gp(12)),
        &[],
        CReturn::Pair(CValue::Int64, CValue::Int64),
        &[ShuffleLoc::slot(Bank::Gp, 0), ShuffleLoc::slot(Bank::Gp, 1)],
        &result_scratch,
    )
    .unwrap();
    let CCallResults::Sequential(sequential) = &stacked_results.results else {
        panic!("two stack result destinations stay sequential");
    };
    let sequential_seed = gp_seed(&[(0, 11), (2, 22)], &[(0, 0), (1, 0)]);
    assert_parallel_copies(
        sequential,
        &[
            slots(
                ShuffleLoc::reg(gp(RETURN_GPR)),
                ShuffleLoc::slot(Bank::Gp, 0),
                8,
            ),
            slots(
                ShuffleLoc::reg(gp(RETURN_GPR2)),
                ShuffleLoc::slot(Bank::Gp, 1),
                8,
            ),
        ],
        &sequential_seed,
    );
    assert!(
        sequential
            .iter()
            .all(|step| step.dst != ShuffleLoc::reg(rdx))
    );
}

#[test]
fn ccall_lowering_keeps_live_sources_out_of_the_scratch_set() {
    let rdi = gp(7);
    let mut inplace = Vec::new();
    for reg in [7u32, 6, 2, 1, 8, 9] {
        inplace.push(CCallArg::loc(CValue::Int64, ShuffleLoc::reg(gp(reg))));
    }
    inplace.push(CCallArg::loc(CValue::Int64, ShuffleLoc::slot(Bank::Gp, 1)));
    inplace.push(CCallArg::loc(CValue::Int64, ShuffleLoc::slot(Bank::Gp, 0)));
    let scratch = ShuffleScratch {
        gp: vec![rdi, gp(CCALL_SCRATCH_GPR), gp(11)],
        fp: vec![fp(8)],
    };
    let lowered = lower_c_call(
        CallingConvention::LinuxX64SysV,
        CCallee::tmp(gp(12)),
        &inplace,
        CReturn::Value(CValue::Void),
        &[],
        &scratch,
    )
    .unwrap();
    let CCallArguments::Simultaneous { copies, immediates } = &lowered.arguments else {
        panic!("a stack cycle is one shuffle");
    };
    assert!(immediates.is_empty());
    assert!(
        copies
            .steps
            .iter()
            .all(|step| { step.src != ShuffleLoc::reg(rdi) && step.dst != ShuffleLoc::reg(rdi) })
    );
    let copies_in = [
        parallel(rdi, rdi, 8),
        parallel(gp(6), gp(6), 8),
        parallel(gp(2), gp(2), 8),
        parallel(gp(1), gp(1), 8),
        parallel(gp(8), gp(8), 8),
        parallel(gp(9), gp(9), 8),
        slots(
            ShuffleLoc::slot(Bank::Gp, 1),
            ShuffleLoc::slot(Bank::Gp, 0),
            8,
        ),
        slots(
            ShuffleLoc::slot(Bank::Gp, 0),
            ShuffleLoc::slot(Bank::Gp, 1),
            8,
        ),
    ];
    let seed = gp_seed(
        &[(7, 42), (6, 43), (2, 44), (1, 45), (8, 46), (9, 47)],
        &[(0, 10), (1, 20)],
    );
    assert_parallel_copies(&copies.steps, &copies_in, &seed);
    let memory = run_moves(&copies.steps, &seed);
    assert_eq!(memory[&ShuffleLoc::reg(rdi)], 42);
    assert_eq!(memory[&ShuffleLoc::slot(Bank::Gp, 0)], 20);
    assert_eq!(memory[&ShuffleLoc::slot(Bank::Gp, 1)], 10);
    let unfiltered = plan_shuffle(&copies_in, &scratch).unwrap();
    let clobbered = run_moves(&unfiltered.steps, &seed);
    assert_ne!(clobbered[&ShuffleLoc::reg(rdi)], 42);

    let only_live = ShuffleScratch {
        gp: vec![rdi],
        fp: vec![],
    };
    assert_ccall(
        lower_c_call(
            CallingConvention::LinuxX64SysV,
            CCallee::tmp(gp(12)),
            &inplace,
            CReturn::Value(CValue::Void),
            &[],
            &only_live,
        )
        .unwrap_err(),
        CCallError::Move(ShuffleError::NeedScratch { bank: Bank::Gp }),
        "c-call move failed: a Gp shuffle needs a scratch register",
    );

    let mut from_scratch = vec![CCallArg::loc(
        CValue::Int64,
        ShuffleLoc::reg(gp(CCALL_SCRATCH_GPR)),
    )];
    from_scratch.extend(int_args(20, 5));
    from_scratch.push(CCallArg::loc(CValue::Int64, ShuffleLoc::slot(Bank::Gp, 1)));
    from_scratch.push(CCallArg::loc(CValue::Int64, ShuffleLoc::slot(Bank::Gp, 0)));
    let extra = ShuffleScratch {
        gp: vec![gp(CCALL_SCRATCH_GPR), gp(11), gp(RETURN_GPR)],
        fp: vec![fp(8)],
    };
    let carried = lower_c_call(
        CallingConvention::LinuxX64SysV,
        CCallee::tmp(gp(12)),
        &from_scratch,
        CReturn::Value(CValue::Void),
        &[],
        &extra,
    )
    .unwrap();
    let CCallArguments::Simultaneous {
        copies: carried_plan,
        ..
    } = &carried.arguments
    else {
        panic!("a live scratch source is one shuffle");
    };
    assert!(
        carried_plan
            .steps
            .iter()
            .all(|step| step.dst != ShuffleLoc::reg(gp(CCALL_SCRATCH_GPR)))
    );
    let carried_sources: Vec<ShuffleLoc> = from_scratch
        .iter()
        .map(|arg| match arg.source {
            CCallSource::Loc(loc) => loc,
            CCallSource::Imm(value) => panic!("argument immediate {value} is not a shuffle source"),
        })
        .collect();
    let carried_copies: Vec<ParallelCopy> = carried_sources
        .iter()
        .zip(&carried.plan.args)
        .map(|(&src, place)| ParallelCopy {
            src,
            dst: place.shuffle_loc(),
            width: place.width(),
        })
        .collect();
    let carried_seed = gp_seed(
        &[(10, 7), (20, 30), (21, 31), (22, 32), (23, 33), (24, 34)],
        &[(0, 10), (1, 20)],
    );
    assert_parallel_copies(&carried_plan.steps, &carried_copies, &carried_seed);
    let carried_memory = run_moves(&carried_plan.steps, &carried_seed);
    assert_eq!(carried_memory[&ShuffleLoc::reg(rdi)], 7);
    assert_eq!(carried_memory[&ShuffleLoc::slot(Bank::Gp, 0)], 20);
    assert_eq!(carried_memory[&ShuffleLoc::slot(Bank::Gp, 1)], 10);
    let filtered = ShuffleScratch {
        gp: vec![gp(11), gp(RETURN_GPR)],
        fp: vec![fp(8)],
    };
    assert_eq!(
        *carried_plan,
        plan_shuffle(&carried_copies, &filtered).unwrap()
    );

    let only_source = ShuffleScratch {
        gp: vec![gp(CCALL_SCRATCH_GPR)],
        fp: vec![],
    };
    let donated = lower_c_call(
        CallingConvention::LinuxX64SysV,
        CCallee::tmp(gp(12)),
        &from_scratch,
        CReturn::Value(CValue::Void),
        &[],
        &only_source,
    )
    .unwrap();
    let CCallArguments::Simultaneous {
        copies: donated_plan,
        ..
    } = &donated.arguments
    else {
        panic!("later argument registers can scratch a stack cycle");
    };
    assert!(
        donated_plan
            .steps
            .iter()
            .all(|step| step.dst != ShuffleLoc::reg(gp(CCALL_SCRATCH_GPR)))
    );
    assert_parallel_copies(&donated_plan.steps, &carried_copies, &carried_seed);
    assert_eq!(
        *donated_plan,
        plan_shuffle(&carried_copies, &ShuffleScratch::default()).unwrap()
    );
}

#[test]
fn ccall_lowering_checks_abi_boundaries_of_overlapping_sources() {
    let callee_message =
        "the c-call callee must be a gp temporary; an immediate or an address is rejected";
    let crossed = vec![
        CCallArg::loc(CValue::Int64, ShuffleLoc::reg(fp(0))),
        CCallArg::loc(CValue::Int64, ShuffleLoc::reg(gp(7))),
    ];
    let before = crossed.clone();
    assert_ccall(
        lower_sysv(
            CCallee::tmp(gp(12)),
            &crossed,
            CReturn::Value(CValue::Void),
            &[],
        )
        .unwrap_err(),
        CCallError::Bank {
            src: ShuffleLoc::reg(fp(0)),
            dst: ShuffleLoc::reg(gp(7)),
        },
        "move fp0 to gp7 crosses register banks",
    );
    assert_eq!(crossed, before);

    let wide = 1i64 << 32;
    let cyclic = vec![
        CCallArg::loc(CValue::Int64, ShuffleLoc::reg(gp(6))),
        CCallArg::loc(CValue::Int64, ShuffleLoc::reg(gp(7))),
        CCallArg::imm(CValue::Int32, wide),
    ];
    let cyclic_before = cyclic.clone();
    let wide_message =
        format!("argument 2 immediate {wide} does not fit in a signed 32-bit immediate");
    assert_ccall(
        lower_sysv(
            CCallee::tmp(gp(12)),
            &cyclic,
            CReturn::Value(CValue::Void),
            &[],
        )
        .unwrap_err(),
        CCallError::ImmediateRange {
            index: 2,
            value: wide,
        },
        &wide_message,
    );
    assert_eq!(cyclic, cyclic_before);

    assert_ccall(
        lower_sysv(
            CCallee::tmp(gp(CCALL_SCRATCH_GPR)),
            &[
                CCallArg::loc(CValue::Int64, ShuffleLoc::reg(gp(6))),
                CCallArg::loc(CValue::Int64, ShuffleLoc::reg(gp(7))),
            ],
            CReturn::Value(CValue::Void),
            &[],
        )
        .unwrap_err(),
        CCallError::Scratch {
            tmp: gp(CCALL_SCRATCH_GPR),
        },
        "c-call scratch gp10 is the callee and is live across the moves",
    );
    assert_ccall(
        lower_sysv(
            CCallee::Imm,
            &[
                CCallArg::loc(CValue::Int64, ShuffleLoc::reg(gp(6))),
                CCallArg::loc(CValue::Int64, ShuffleLoc::reg(gp(7))),
            ],
            CReturn::Value(CValue::Void),
            &[],
        )
        .unwrap_err(),
        CCallError::Callee,
        callee_message,
    );
    assert_ccall(
        lower_sysv(
            CCallee::tmp(gp(12)),
            &[],
            CReturn::Pair(CValue::Int64, CValue::Int64),
            &[ShuffleLoc::slot(Bank::Gp, 0), ShuffleLoc::slot(Bank::Gp, 0)],
        )
        .unwrap_err(),
        CCallError::Move(ShuffleError::DuplicateDestination {
            loc: ShuffleLoc::slot(Bank::Gp, 0),
        }),
        "c-call move failed: gp-slot0 is the destination of more than one copy",
    );
    let scratch = abi_scratch();
    assert_ccall(
        lower_c_call(
            CallingConvention::WindowsX64,
            CCallee::tmp(gp(12)),
            &[
                CCallArg::loc(CValue::Int64, ShuffleLoc::reg(gp(6))),
                CCallArg::loc(CValue::Int64, ShuffleLoc::reg(gp(7))),
            ],
            CReturn::Value(CValue::Void),
            &[],
            &scratch,
        )
        .unwrap_err(),
        CCallError::Convention {
            convention: CallingConvention::WindowsX64,
        },
        "Windows x64 is not the Linux x86-64 system v convention",
    );
    assert_ccall(
        lower_sysv(
            CCallee::tmp(gp(12)),
            &c_values_as_locs(65),
            CReturn::Value(CValue::Void),
            &[],
        )
        .unwrap_err(),
        CCallError::ArgLimit { count: 65 },
        "65 c arguments exceeds the limit of 64",
    );
}

#[test]
fn ccall_lowering_preserves_callee_across_immediate_materialization() {
    let rdi = gp(7);
    let none = ShuffleScratch::default();
    let direct = lower_c_call(
        CallingConvention::LinuxX64SysV,
        CCallee::tmp(rdi),
        &[CCallArg::imm(CValue::Int64, 1)],
        CReturn::Value(CValue::Void),
        &[],
        &none,
    )
    .unwrap();
    let relay = gp(16);
    assert_eq!(direct.preserve.len(), 1);
    expect_copy(
        &direct.preserve[0],
        ShuffleLoc::reg(rdi),
        ShuffleLoc::reg(relay),
        8,
    );
    let CCallArguments::Split { stack, registers } = &direct.arguments else {
        panic!("an immediate with no hardware source stays ordered");
    };
    assert!(stack.is_empty());
    expect_imm(&registers[0], 1, ShuffleLoc::reg(rdi), 8, ImmForm::Imm, 1);
    assert_eq!(
        direct.call.operands[1],
        CCallOperand::Callee(CCallee::tmp(relay))
    );
    let insts = direct.insts().unwrap();
    assert_eq!(insts.len(), 3);
    assert_eq!(insts[0], Inst::coalescable_move(rdi, relay));
    assert_eq!(insts[1].mentions, vec![mention(rdi, Role::Def)]);
    assert!(!insts[1].coalescable_move);
    assert_eq!(insts[2].mentions[0], mention(relay, Role::Use));
    let mut memory: BTreeMap<ShuffleLoc, u32> = gp_seed(&[(7, 42)], &[]).into_iter().collect();
    let saved = direct.preserve[0].as_copy().unwrap();
    memory.insert(saved.dst, memory[&saved.src]);
    assert_eq!(memory[&ShuffleLoc::reg(relay)], 42);

    let narrow = lower_c_call(
        CallingConvention::LinuxX64SysV,
        CCallee::tmp(rdi),
        &[CCallArg::imm(CValue::Int32, -1)],
        CReturn::Value(CValue::Void),
        &[],
        &none,
    )
    .unwrap();
    expect_copy(
        &narrow.preserve[0],
        ShuffleLoc::reg(rdi),
        ShuffleLoc::reg(relay),
        8,
    );
    let CCallArguments::Split {
        registers: narrow_regs,
        ..
    } = &narrow.arguments
    else {
        panic!("an in-range int32 immediate stays ordered");
    };
    expect_imm(
        &narrow_regs[0],
        -1,
        ShuffleLoc::reg(rdi),
        4,
        ImmForm::Imm,
        0xffff_ffff,
    );
    let narrow_insts = narrow.insts().unwrap();
    assert_eq!(narrow_insts[0], Inst::coalescable_move(rdi, relay));
    assert_eq!(narrow_insts[1].mentions, vec![mention(rdi, Role::ZDef)]);

    let mut wide_args = Vec::new();
    for _ in 0..6 {
        wide_args.push(CCallArg::imm(CValue::Int64, 1));
    }
    wide_args[0] = CCallArg::imm(CValue::Int64, 1i64 << 32);
    wide_args.push(CCallArg::imm(CValue::Int64, 1i64 << 40));
    let widened = lower_c_call(
        CallingConvention::LinuxX64SysV,
        CCallee::tmp(rdi),
        &wide_args,
        CReturn::Value(CValue::Void),
        &[],
        &none,
    )
    .unwrap();
    let stack_relay = gp(17);
    expect_copy(
        &widened.preserve[0],
        ShuffleLoc::reg(rdi),
        ShuffleLoc::reg(relay),
        8,
    );
    let CCallArguments::Split {
        stack: wide_stack,
        registers: wide_regs,
    } = &widened.arguments
    else {
        panic!("immediates with no hardware source stay ordered");
    };
    assert_eq!(relay_of(&wide_stack[0]), stack_relay);
    expect_imm(
        &wide_regs[0],
        1i64 << 32,
        ShuffleLoc::reg(rdi),
        8,
        ImmForm::BigImm,
        1u64 << 32,
    );
    let wide_insts = widened.insts().unwrap();
    assert_eq!(wide_insts[0], Inst::coalescable_move(rdi, relay));
    assert_eq!(
        wide_insts[1].mentions,
        vec![mention(stack_relay, Role::Def)]
    );
    assert!(wide_insts.iter().any(|inst| {
        inst.mentions
            .iter()
            .any(|item| item.tmp == rdi && item.role == Role::Def)
    }));

    let addressed = lower_c_call(
        CallingConvention::LinuxX64SysV,
        CCallee::Addr {
            base: rdi,
            offset: 8,
        },
        &[CCallArg::imm(CValue::Int64, 1)],
        CReturn::Value(CValue::Void),
        &[],
        &none,
    )
    .unwrap();
    assert_eq!(
        addressed.call.operands[1],
        CCallOperand::Callee(CCallee::Addr {
            base: relay,
            offset: 8,
        })
    );
    assert_eq!(
        addressed.insts().unwrap()[0],
        Inst::coalescable_move(rdi, relay)
    );

    let blocked = lower_c_call(
        CallingConvention::LinuxX64SysV,
        CCallee::tmp(rdi),
        &[CCallArg::imm(CValue::Int64, 1)],
        CReturn::Value(CValue::Int64),
        &[ShuffleLoc::reg(gp(16))],
        &none,
    )
    .unwrap();
    expect_copy(
        &blocked.preserve[0],
        ShuffleLoc::reg(rdi),
        ShuffleLoc::reg(gp(17)),
        8,
    );
    let CCallResults::Sequential(results) = &blocked.results else {
        panic!("a virtual result stays sequential");
    };
    expect_move(
        &results[0],
        ShuffleLoc::reg(gp(RETURN_GPR)),
        ShuffleLoc::reg(gp(16)),
        8,
    );

    let wide = 1i64 << 32;
    let bad = [CCallArg::imm(CValue::Int32, wide)];
    let before = bad;
    let message = format!("argument 0 immediate {wide} does not fit in a signed 32-bit immediate");
    assert_ccall(
        lower_c_call(
            CallingConvention::LinuxX64SysV,
            CCallee::tmp(rdi),
            &bad,
            CReturn::Value(CValue::Void),
            &[],
            &none,
        )
        .unwrap_err(),
        CCallError::ImmediateRange {
            index: 0,
            value: wide,
        },
        &message,
    );
    assert_eq!(bad, before);
    assert_ccall(
        lower_c_call(
            CallingConvention::LinuxX64SysV,
            CCallee::tmp(rdi),
            &[CCallArg::imm(CValue::Int64, 1)],
            CReturn::Value(CValue::Void),
            &[],
            &ShuffleScratch {
                gp: vec![rdi],
                fp: vec![],
            },
        )
        .unwrap_err(),
        CCallError::Scratch { tmp: rdi },
        "c-call scratch gp7 is the callee and is live across the moves",
    );
}

#[test]
fn ccall_lowering_preserves_callee_with_no_spare_register() {
    let rdi = gp(7);
    let rsi = gp(6);
    let none = ShuffleScratch::default();
    let args = donated_stack_args(CCallArg::loc(CValue::Int64, ShuffleLoc::reg(gp(21))));
    let lowered = lower_c_call(
        CallingConvention::LinuxX64SysV,
        CCallee::tmp(rdi),
        &args,
        CReturn::Value(CValue::Void),
        &[],
        &none,
    )
    .unwrap();
    let relay = gp(22);
    assert_eq!(lowered.plan.call_arg_area, 16);
    expect_copy(
        &lowered.preserve[0],
        ShuffleLoc::reg(rdi),
        ShuffleLoc::reg(relay),
        8,
    );
    let CCallArguments::Simultaneous { copies, immediates } = &lowered.arguments else {
        panic!("a stack source is one shuffle");
    };
    assert!(immediates.is_empty());
    assert!(
        copies
            .steps
            .iter()
            .any(|step| { step.kind == StepKind::Save && step.dst == ShuffleLoc::reg(rdi) })
    );
    assert!(
        copies.steps.iter().all(|step| {
            step.src != ShuffleLoc::reg(relay) && step.dst != ShuffleLoc::reg(relay)
        })
    );
    let copies_in = argument_copies(&args, &lowered.plan);
    assert_eq!(
        *copies,
        plan_shuffle(&copies_in, &ShuffleScratch::default()).unwrap()
    );
    let seed = gp_seed(&[(7, 42), (6, 11), (21, 7)], &[(0, 9)]);
    assert_parallel_copies(&copies.steps, &copies_in, &seed);
    let mut steps = vec![lowered.preserve[0].as_copy().unwrap()];
    steps.extend(copies.steps.iter().copied());
    let memory = run_moves(&steps, &seed);
    assert_eq!(memory[&ShuffleLoc::reg(relay)], 42);
    assert_eq!(memory[&ShuffleLoc::reg(rdi)], 7);
    assert_eq!(memory[&ShuffleLoc::reg(rsi)], 9);
    assert_eq!(memory[&ShuffleLoc::slot(Bank::Gp, 0)], 11);
    assert_eq!(
        lowered.call.operands[1],
        CCallOperand::Callee(CCallee::tmp(relay))
    );
    assert_eq!(
        lowered.insts().unwrap()[0],
        Inst::coalescable_move(rdi, relay)
    );

    let immediate_args = donated_stack_args(CCallArg::imm(CValue::Int64, 5));
    let materialized = lower_c_call(
        CallingConvention::LinuxX64SysV,
        CCallee::tmp(rdi),
        &immediate_args,
        CReturn::Value(CValue::Void),
        &[],
        &none,
    )
    .unwrap();
    expect_copy(
        &materialized.preserve[0],
        ShuffleLoc::reg(rdi),
        ShuffleLoc::reg(gp(16)),
        8,
    );
    let CCallArguments::Simultaneous {
        copies: imm_copies,
        immediates,
    } = &materialized.arguments
    else {
        panic!("a stack source is one shuffle");
    };
    assert_eq!(immediates.len(), 1);
    expect_imm(
        &immediates[0],
        5,
        ShuffleLoc::reg(gp(17)),
        8,
        ImmForm::Imm,
        5,
    );
    assert!(
        imm_copies
            .steps
            .iter()
            .any(|step| { step.kind == StepKind::Save && step.dst == ShuffleLoc::reg(rdi) })
    );
    let mut imm_seed = gp_seed(&[(7, 42), (6, 11)], &[(0, 9)]);
    imm_seed.push((ShuffleLoc::reg(gp(17)), 5));
    let mut imm_steps = vec![materialized.preserve[0].as_copy().unwrap()];
    imm_steps.extend(imm_copies.steps.iter().copied());
    let imm_memory = run_moves(&imm_steps, &imm_seed);
    assert_eq!(imm_memory[&ShuffleLoc::reg(gp(16))], 42);
    assert_eq!(imm_memory[&ShuffleLoc::reg(rdi)], 5);
    assert_eq!(imm_memory[&ShuffleLoc::reg(rsi)], 9);
    assert_eq!(imm_memory[&ShuffleLoc::slot(Bank::Gp, 0)], 11);
    let imm_insts = materialized.insts().unwrap();
    assert_eq!(imm_insts[0], Inst::coalescable_move(rdi, gp(16)));
    assert_eq!(imm_insts[1].mentions, vec![mention(gp(17), Role::Def)]);
    assert_eq!(
        imm_insts.last().unwrap().mentions[0],
        mention(gp(16), Role::Use)
    );

    let addressed = lower_c_call(
        CallingConvention::LinuxX64SysV,
        CCallee::Addr {
            base: rdi,
            offset: 8,
        },
        &args,
        CReturn::Value(CValue::Void),
        &[],
        &none,
    )
    .unwrap();
    assert_eq!(
        addressed.call.operands[1],
        CCallOperand::Callee(CCallee::Addr {
            base: relay,
            offset: 8,
        })
    );
    assert_eq!(
        addressed.insts().unwrap()[0],
        Inst::coalescable_move(rdi, relay)
    );
}

#[test]
fn ccall_lowering_preserves_callee_through_a_register_cycle() {
    let rdi = gp(7);
    let rsi = gp(6);
    let args = [
        CCallArg::loc(CValue::Int64, ShuffleLoc::reg(rsi)),
        CCallArg::loc(CValue::Int64, ShuffleLoc::reg(rdi)),
    ];
    let lowered = lower_sysv(CCallee::tmp(rdi), &args, CReturn::Value(CValue::Void), &[]).unwrap();
    let relay = gp(16);
    expect_copy(
        &lowered.preserve[0],
        ShuffleLoc::reg(rdi),
        ShuffleLoc::reg(relay),
        8,
    );
    let CCallArguments::Simultaneous { copies, immediates } = &lowered.arguments else {
        panic!("a hardware cycle is one shuffle");
    };
    assert!(immediates.is_empty());
    let copies_in = argument_copies(&args, &lowered.plan);
    let seed = gp_seed(&[(7, 42), (6, 7)], &[]);
    assert_parallel_copies(&copies.steps, &copies_in, &seed);
    let mut steps = vec![lowered.preserve[0].as_copy().unwrap()];
    steps.extend(copies.steps.iter().copied());
    let memory = run_moves(&steps, &seed);
    assert_eq!(memory[&ShuffleLoc::reg(relay)], 42);
    assert_eq!(memory[&ShuffleLoc::reg(rdi)], 7);
    assert_eq!(memory[&ShuffleLoc::reg(rsi)], 42);
    assert_eq!(
        lowered.call.operands[1],
        CCallOperand::Callee(CCallee::tmp(relay))
    );
    assert_eq!(
        lowered.insts().unwrap()[0],
        Inst::coalescable_move(rdi, relay)
    );
    assert_ccall(
        lower_c_call(
            CallingConvention::LinuxX64SysV,
            CCallee::tmp(rdi),
            &args,
            CReturn::Value(CValue::Void),
            &[],
            &ShuffleScratch::default(),
        )
        .unwrap_err(),
        CCallError::Move(ShuffleError::NeedScratch { bank: Bank::Gp }),
        "c-call move failed: a Gp shuffle needs a scratch register",
    );
}

#[test]
fn ccall_lowering_keeps_saved_callee_live_across_argument_def() {
    let preserved = gp(3);
    let rdi = gp(7);
    let relay = gp(16);
    let lowered = lower_c_call(
        CallingConvention::LinuxX64SysV,
        CCallee::tmp(rdi),
        &[CCallArg::imm(CValue::Int64, 1)],
        CReturn::Value(CValue::Void),
        &[],
        &ShuffleScratch::default(),
    )
    .unwrap();
    let insts = lowered.insts().unwrap();
    assert_eq!(insts.len(), 3);
    assert_eq!(insts[0], Inst::coalescable_move(rdi, relay));
    assert_eq!(insts[1].mentions, vec![mention(rdi, Role::Def)]);
    assert_eq!(insts[2].mentions[0], mention(relay, Role::Use));
    let procedure = code([block(
        [
            Inst::mentions([mention(preserved, Role::Def)]),
            insts[0].clone(),
            insts[1].clone(),
            insts[2].clone(),
            Inst::mentions([mention(preserved, Role::Use)]),
        ],
        [],
    )]);
    let facts = &analyze(&procedure, Options::default()).unwrap().blocks[0];
    assert!(!facts.live_in.contains(&relay));
    assert!(facts.boundaries[2].live.contains(&relay));
    assert!(facts.boundaries[3].live.contains(&relay));
    assert!(facts.boundaries[3].uses.contains(&relay));
    assert!(!facts.boundaries[4].live.contains(&relay));
    assert!(!facts.live_out.contains(&relay));
    let graph = build_interference(&procedure, Options::default()).unwrap();
    assert!(graph.gp.contains(relay, rdi));
    assert!(!graph.gp.contains(relay, gp(CCALL_SCRATCH_GPR)));
    assert!(graph.gp.contains(preserved, rdi));
    assert!(graph.gp.contains(preserved, gp(CCALL_SCRATCH_GPR)));
}

#[test]
fn ccall_lowering_leaves_unreplaced_callee_in_place() {
    let rdi = gp(7);
    let rsi = gp(6);
    let identity = lower_sysv(
        CCallee::tmp(rdi),
        &[
            CCallArg::loc(CValue::Int64, ShuffleLoc::reg(rdi)),
            CCallArg::loc(CValue::Int64, ShuffleLoc::reg(gp(21))),
        ],
        CReturn::Value(CValue::Void),
        &[],
    )
    .unwrap();
    assert!(identity.preserve.is_empty());
    assert_eq!(
        identity.call.operands[1],
        CCallOperand::Callee(CCallee::tmp(rdi))
    );
    assert_eq!(
        identity.insts().unwrap()[0],
        Inst::coalescable_move(gp(21), rsi)
    );

    let read = lower_sysv(
        CCallee::tmp(rsi),
        &[
            CCallArg::loc(CValue::Int64, ShuffleLoc::reg(rsi)),
            CCallArg::loc(CValue::Int64, ShuffleLoc::reg(rsi)),
        ],
        CReturn::Value(CValue::Void),
        &[],
    )
    .unwrap();
    assert!(read.preserve.is_empty());
    assert_eq!(
        read.call.operands[1],
        CCallOperand::Callee(CCallee::tmp(rsi))
    );
    let CCallArguments::Simultaneous {
        copies: read_copies,
        ..
    } = &read.arguments
    else {
        panic!("a hardware source is one shuffle");
    };
    let read_seed = gp_seed(&[(6, 42)], &[]);
    let read_memory = run_moves(&read_copies.steps, &read_seed);
    assert_eq!(read_memory[&ShuffleLoc::reg(rdi)], 42);
    assert_eq!(read_memory[&ShuffleLoc::reg(rsi)], 42);

    let result = lower_sysv(
        CCallee::tmp(gp(RETURN_GPR)),
        &[CCallArg::loc(CValue::Int64, ShuffleLoc::reg(gp(21)))],
        CReturn::Value(CValue::Int64),
        &[ShuffleLoc::reg(gp(40))],
    )
    .unwrap();
    assert!(result.preserve.is_empty());
    assert_eq!(
        result.call.operands[1],
        CCallOperand::Callee(CCallee::tmp(gp(RETURN_GPR)))
    );

    let virtual_callee = lower_sysv(
        CCallee::tmp(gp(20)),
        &[CCallArg::loc(CValue::Int64, ShuffleLoc::reg(gp(21)))],
        CReturn::Value(CValue::Void),
        &[],
    )
    .unwrap();
    assert!(virtual_callee.preserve.is_empty());
    assert_eq!(
        virtual_callee.call.operands[1],
        CCallOperand::Callee(CCallee::tmp(gp(20)))
    );

    let mut inplace = Vec::new();
    for reg in [7u32, 6, 2, 1, 8, 9] {
        inplace.push(CCallArg::loc(CValue::Int64, ShuffleLoc::reg(gp(reg))));
    }
    inplace.push(CCallArg::loc(CValue::Int64, ShuffleLoc::slot(Bank::Gp, 1)));
    inplace.push(CCallArg::loc(CValue::Int64, ShuffleLoc::slot(Bank::Gp, 0)));
    let stacked = lower_sysv(
        CCallee::tmp(rdi),
        &inplace,
        CReturn::Value(CValue::Void),
        &[],
    )
    .unwrap();
    assert!(stacked.preserve.is_empty());
    assert_eq!(
        stacked.call.operands[1],
        CCallOperand::Callee(CCallee::tmp(rdi))
    );
    let CCallArguments::Simultaneous {
        copies: stacked_copies,
        ..
    } = &stacked.arguments
    else {
        panic!("a stack cycle is one shuffle");
    };
    let stacked_seed = gp_seed(
        &[(7, 42), (6, 43), (2, 44), (1, 45), (8, 46), (9, 47)],
        &[(0, 10), (1, 20)],
    );
    let stacked_memory = run_moves(&stacked_copies.steps, &stacked_seed);
    assert_eq!(stacked_memory[&ShuffleLoc::reg(rdi)], 42);
    assert_eq!(stacked_memory[&ShuffleLoc::slot(Bank::Gp, 0)], 20);
    assert_eq!(stacked_memory[&ShuffleLoc::slot(Bank::Gp, 1)], 10);

    assert_ccall(
        lower_c_call(
            CallingConvention::LinuxX64SysV,
            CCallee::tmp(rdi),
            &inplace,
            CReturn::Value(CValue::Void),
            &[],
            &ShuffleScratch::default(),
        )
        .unwrap_err(),
        CCallError::Move(ShuffleError::NeedScratch { bank: Bank::Gp }),
        "c-call move failed: a Gp shuffle needs a scratch register",
    );
}

fn indexed(base: Tmp, index: Tmp, scale: u8, offset: i64) -> CCallee {
    CCallee::Index {
        base,
        index,
        scale,
        offset,
    }
}

#[test]
fn ccall_lowering_records_a_base_index_callee() {
    for scale in [1u8, 2, 4, 8] {
        let form = indexed(gp(30), gp(31), scale, 0);
        let lowered = lower_sysv(form, &[], CReturn::Value(CValue::Void), &[]).unwrap();
        assert!(lowered.preserve.is_empty());
        assert_eq!(lowered.call.operands[1], CCallOperand::Callee(form));
        let mentions = &lowered.insts().unwrap()[0].mentions;
        assert_eq!(mentions[0], mention(gp(30), Role::Use));
        assert_eq!(mentions[1], mention(gp(31), Role::Use));
        assert_eq!(mentions[2], mention(gp(RETURN_GPR), Role::Def));
    }

    let rsp = gp(4);
    let r12 = gp(12);
    let wide = indexed(rsp, r12, 8, i32::MIN as i64);
    let accepted = lower_sysv(wide, &[], CReturn::Value(CValue::Void), &[]).unwrap();
    assert!(accepted.preserve.is_empty());
    assert_eq!(accepted.call.operands[1], CCallOperand::Callee(wide));
    let accepted_mentions = &accepted.insts().unwrap()[0].mentions;
    assert_eq!(accepted_mentions[0], mention(rsp, Role::Use));
    assert_eq!(accepted_mentions[1], mention(r12, Role::Use));

    let frame = indexed(gp(1), gp(5), 1, i32::MAX as i64);
    let frame_index = lower_sysv(frame, &[], CReturn::Value(CValue::Void), &[]).unwrap();
    assert!(frame_index.preserve.is_empty());
    assert_eq!(frame_index.call.operands[1], CCallOperand::Callee(frame));

    let doubled = indexed(gp(RETURN_GPR), gp(RETURN_GPR), 2, -4);
    let same = lower_sysv(doubled, &[], CReturn::Value(CValue::Void), &[]).unwrap();
    assert!(same.preserve.is_empty());
    let same_inst = &same.insts().unwrap()[0];
    assert_eq!(
        same_inst
            .mentions
            .iter()
            .filter(|item| item.tmp == gp(RETURN_GPR) && item.role == Role::Use)
            .count(),
        2
    );
    assert_eq!(same_inst.mentions[2], mention(gp(RETURN_GPR), Role::Def));
    analyze(&code([block([same_inst.clone()], [])]), Options::default()).unwrap();

    let result = lower_sysv(
        indexed(gp(30), gp(RETURN_GPR), 1, 0),
        &[CCallArg::loc(CValue::Int64, ShuffleLoc::reg(gp(21)))],
        CReturn::Value(CValue::Int64),
        &[ShuffleLoc::reg(gp(40))],
    )
    .unwrap();
    assert!(result.preserve.is_empty());
    assert_eq!(
        result.call.operands[1],
        CCallOperand::Callee(indexed(gp(30), gp(RETURN_GPR), 1, 0))
    );

    let both = lower_sysv(
        indexed(gp(7), gp(6), 4, 8),
        &[],
        CReturn::Value(CValue::Void),
        &[],
    )
    .unwrap();
    let both_inst = &both.insts().unwrap()[0];
    assert_eq!(both_inst.mentions[0], mention(gp(7), Role::Use));
    assert_eq!(both_inst.mentions[1], mention(gp(6), Role::Use));
    assert!(both_inst.late_clobbers.contains(&gp(7)));
    assert!(both_inst.late_clobbers.contains(&gp(6)));
}

#[test]
fn ccall_lowering_preserves_both_base_index_registers() {
    let rdi = gp(7);
    let rsi = gp(6);
    let none = ShuffleScratch::default();
    let mixed = lower_c_call(
        CallingConvention::LinuxX64SysV,
        indexed(rdi, rsi, 2, 4),
        &[
            CCallArg::imm(CValue::Int64, 1),
            CCallArg::loc(CValue::Int64, ShuffleLoc::reg(gp(21))),
        ],
        CReturn::Value(CValue::Void),
        &[],
        &none,
    )
    .unwrap();
    let base_relay = gp(22);
    let index_relay = gp(23);
    assert_eq!(mixed.preserve.len(), 2);
    expect_copy(
        &mixed.preserve[0],
        ShuffleLoc::reg(rdi),
        ShuffleLoc::reg(base_relay),
        8,
    );
    expect_copy(
        &mixed.preserve[1],
        ShuffleLoc::reg(rsi),
        ShuffleLoc::reg(index_relay),
        8,
    );
    assert_eq!(
        mixed.call.operands[1],
        CCallOperand::Callee(indexed(base_relay, index_relay, 2, 4))
    );
    let mixed_insts = mixed.insts().unwrap();
    assert_eq!(mixed_insts[0], Inst::coalescable_move(rdi, base_relay));
    assert_eq!(mixed_insts[1], Inst::coalescable_move(rsi, index_relay));
    assert_eq!(mixed_insts[2].mentions, vec![mention(rdi, Role::Def)]);
    assert_eq!(mixed_insts[3], Inst::coalescable_move(gp(21), rsi));
    assert_eq!(mixed_insts[4].mentions[0], mention(base_relay, Role::Use));
    assert_eq!(mixed_insts[4].mentions[1], mention(index_relay, Role::Use));

    let blocked = lower_c_call(
        CallingConvention::LinuxX64SysV,
        indexed(rdi, rsi, 1, 0),
        &[
            CCallArg::imm(CValue::Int64, 1),
            CCallArg::imm(CValue::Int64, 2),
        ],
        CReturn::Value(CValue::Int64),
        &[ShuffleLoc::reg(gp(16))],
        &none,
    )
    .unwrap();
    expect_copy(
        &blocked.preserve[0],
        ShuffleLoc::reg(rdi),
        ShuffleLoc::reg(gp(17)),
        8,
    );
    expect_copy(
        &blocked.preserve[1],
        ShuffleLoc::reg(rsi),
        ShuffleLoc::reg(gp(18)),
        8,
    );
    let CCallResults::Sequential(results) = &blocked.results else {
        panic!("a virtual result stays sequential");
    };
    expect_move(
        &results[0],
        ShuffleLoc::reg(gp(RETURN_GPR)),
        ShuffleLoc::reg(gp(16)),
        8,
    );

    let wide = 1i64 << 32;
    let materialized = lower_c_call(
        CallingConvention::LinuxX64SysV,
        indexed(rdi, rsi, 4, 8),
        &[
            CCallArg::imm(CValue::Int64, wide),
            CCallArg::loc(CValue::Int64, ShuffleLoc::slot(Bank::Gp, 0)),
        ],
        CReturn::Value(CValue::Void),
        &[],
        &none,
    )
    .unwrap();
    expect_copy(
        &materialized.preserve[0],
        ShuffleLoc::reg(rdi),
        ShuffleLoc::reg(gp(16)),
        8,
    );
    expect_copy(
        &materialized.preserve[1],
        ShuffleLoc::reg(rsi),
        ShuffleLoc::reg(gp(17)),
        8,
    );
    let CCallArguments::Simultaneous { immediates, .. } = &materialized.arguments else {
        panic!("a stack source is one shuffle");
    };
    expect_imm(
        &immediates[0],
        wide,
        ShuffleLoc::reg(gp(18)),
        8,
        ImmForm::BigImm,
        1u64 << 32,
    );
    let wide_insts = materialized.insts().unwrap();
    assert_eq!(wide_insts[0], Inst::coalescable_move(rdi, gp(16)));
    assert_eq!(wide_insts[1], Inst::coalescable_move(rsi, gp(17)));
    assert_eq!(wide_insts[2].mentions, vec![mention(gp(18), Role::Def)]);
    assert_eq!(
        wide_insts.last().unwrap().mentions[0],
        mention(gp(16), Role::Use)
    );
    assert_eq!(
        wide_insts.last().unwrap().mentions[1],
        mention(gp(17), Role::Use)
    );

    let index_only = lower_c_call(
        CallingConvention::LinuxX64SysV,
        indexed(gp(3), rdi, 1, 24),
        &[CCallArg::imm(CValue::Int64, 1)],
        CReturn::Value(CValue::Void),
        &[],
        &none,
    )
    .unwrap();
    assert_eq!(index_only.preserve.len(), 1);
    expect_copy(
        &index_only.preserve[0],
        ShuffleLoc::reg(rdi),
        ShuffleLoc::reg(gp(16)),
        8,
    );
    assert_eq!(
        index_only.call.operands[1],
        CCallOperand::Callee(indexed(gp(3), gp(16), 1, 24))
    );

    let identity = lower_c_call(
        CallingConvention::LinuxX64SysV,
        indexed(rdi, rsi, 8, 12),
        &[
            CCallArg::loc(CValue::Int64, ShuffleLoc::reg(rdi)),
            CCallArg::loc(CValue::Int64, ShuffleLoc::reg(gp(21))),
        ],
        CReturn::Value(CValue::Void),
        &[],
        &abi_scratch(),
    )
    .unwrap();
    assert_eq!(identity.preserve.len(), 1);
    expect_copy(
        &identity.preserve[0],
        ShuffleLoc::reg(rsi),
        ShuffleLoc::reg(gp(22)),
        8,
    );
    assert_eq!(
        identity.call.operands[1],
        CCallOperand::Callee(indexed(rdi, gp(22), 8, 12))
    );

    let read = lower_sysv(
        indexed(rsi, gp(12), 1, 0),
        &[
            CCallArg::loc(CValue::Int64, ShuffleLoc::reg(rsi)),
            CCallArg::loc(CValue::Int64, ShuffleLoc::reg(rsi)),
        ],
        CReturn::Value(CValue::Void),
        &[],
    )
    .unwrap();
    assert!(read.preserve.is_empty());
    assert_eq!(
        read.call.operands[1],
        CCallOperand::Callee(indexed(rsi, gp(12), 1, 0))
    );

    let shared = lower_c_call(
        CallingConvention::LinuxX64SysV,
        indexed(rdi, rdi, 2, -4),
        &[CCallArg::imm(CValue::Int64, 1)],
        CReturn::Value(CValue::Void),
        &[],
        &none,
    )
    .unwrap();
    assert_eq!(shared.preserve.len(), 1);
    assert_eq!(
        shared.call.operands[1],
        CCallOperand::Callee(indexed(gp(16), gp(16), 2, -4))
    );
    let shared_call = shared.insts().unwrap().last().unwrap().clone();
    assert_eq!(
        shared_call
            .mentions
            .iter()
            .filter(|item| item.tmp == gp(16) && item.role == Role::Use)
            .count(),
        2
    );

    let cycle = [
        CCallArg::loc(CValue::Int64, ShuffleLoc::reg(rsi)),
        CCallArg::loc(CValue::Int64, ShuffleLoc::reg(rdi)),
    ];
    let swapped = lower_sysv(
        indexed(rdi, rsi, 1, 0),
        &cycle,
        CReturn::Value(CValue::Void),
        &[],
    )
    .unwrap();
    expect_copy(
        &swapped.preserve[0],
        ShuffleLoc::reg(rdi),
        ShuffleLoc::reg(gp(16)),
        8,
    );
    expect_copy(
        &swapped.preserve[1],
        ShuffleLoc::reg(rsi),
        ShuffleLoc::reg(gp(17)),
        8,
    );
    let CCallArguments::Simultaneous { copies, .. } = &swapped.arguments else {
        panic!("a hardware cycle is one shuffle");
    };
    let seed = gp_seed(&[(7, 42), (6, 7)], &[]);
    assert_parallel_copies(
        &copies.steps,
        &argument_copies(&cycle, &swapped.plan),
        &seed,
    );
    let mut steps = vec![
        swapped.preserve[0].as_copy().unwrap(),
        swapped.preserve[1].as_copy().unwrap(),
    ];
    steps.extend(copies.steps.iter().copied());
    let memory = run_moves(&steps, &seed);
    assert_eq!(memory[&ShuffleLoc::reg(gp(16))], 42);
    assert_eq!(memory[&ShuffleLoc::reg(gp(17))], 7);
    assert_eq!(memory[&ShuffleLoc::reg(rdi)], 7);
    assert_eq!(memory[&ShuffleLoc::reg(rsi)], 42);
    assert_ccall(
        lower_c_call(
            CallingConvention::LinuxX64SysV,
            indexed(rdi, rsi, 1, 0),
            &cycle,
            CReturn::Value(CValue::Void),
            &[],
            &none,
        )
        .unwrap_err(),
        CCallError::Move(ShuffleError::NeedScratch { bank: Bank::Gp }),
        "c-call move failed: a Gp shuffle needs a scratch register",
    );
}

#[test]
fn ccall_lowering_preserves_base_index_with_no_spare_register() {
    let rdi = gp(7);
    let rsi = gp(6);
    let none = ShuffleScratch::default();
    let form = indexed(rdi, rsi, 4, 8);
    let args = donated_stack_args(CCallArg::loc(CValue::Int64, ShuffleLoc::reg(gp(21))));
    let lowered = lower_c_call(
        CallingConvention::LinuxX64SysV,
        form,
        &args,
        CReturn::Value(CValue::Void),
        &[],
        &none,
    )
    .unwrap();
    let base_relay = gp(22);
    let index_relay = gp(23);
    assert_eq!(lowered.plan.call_arg_area, 16);
    expect_copy(
        &lowered.preserve[0],
        ShuffleLoc::reg(rdi),
        ShuffleLoc::reg(base_relay),
        8,
    );
    expect_copy(
        &lowered.preserve[1],
        ShuffleLoc::reg(rsi),
        ShuffleLoc::reg(index_relay),
        8,
    );
    let CCallArguments::Simultaneous { copies, immediates } = &lowered.arguments else {
        panic!("a stack source is one shuffle");
    };
    assert!(immediates.is_empty());
    assert!(
        copies
            .steps
            .iter()
            .any(|step| { step.kind == StepKind::Save && step.dst == ShuffleLoc::reg(rdi) })
    );
    assert!(copies.steps.iter().all(|step| {
        step.src != ShuffleLoc::reg(base_relay)
            && step.dst != ShuffleLoc::reg(base_relay)
            && step.src != ShuffleLoc::reg(index_relay)
            && step.dst != ShuffleLoc::reg(index_relay)
    }));
    assert_eq!(
        *copies,
        plan_shuffle(&argument_copies(&args, &lowered.plan), &none).unwrap()
    );
    let seed = gp_seed(&[(7, 42), (6, 11), (21, 7)], &[(0, 9)]);
    assert_parallel_copies(&copies.steps, &argument_copies(&args, &lowered.plan), &seed);
    let mut steps = vec![
        lowered.preserve[0].as_copy().unwrap(),
        lowered.preserve[1].as_copy().unwrap(),
    ];
    steps.extend(copies.steps.iter().copied());
    let memory = run_moves(&steps, &seed);
    assert_eq!(memory[&ShuffleLoc::reg(base_relay)], 42);
    assert_eq!(memory[&ShuffleLoc::reg(index_relay)], 11);
    assert_eq!(memory[&ShuffleLoc::reg(rdi)], 7);
    assert_eq!(memory[&ShuffleLoc::reg(rsi)], 9);
    assert_eq!(memory[&ShuffleLoc::slot(Bank::Gp, 0)], 11);
    assert_eq!(
        lowered.call.operands[1],
        CCallOperand::Callee(indexed(base_relay, index_relay, 4, 8))
    );

    let immediate_args = donated_stack_args(CCallArg::imm(CValue::Int64, 5));
    let immediate = lower_c_call(
        CallingConvention::LinuxX64SysV,
        form,
        &immediate_args,
        CReturn::Value(CValue::Void),
        &[],
        &none,
    )
    .unwrap();
    expect_copy(
        &immediate.preserve[0],
        ShuffleLoc::reg(rdi),
        ShuffleLoc::reg(gp(16)),
        8,
    );
    expect_copy(
        &immediate.preserve[1],
        ShuffleLoc::reg(rsi),
        ShuffleLoc::reg(gp(17)),
        8,
    );
    let CCallArguments::Simultaneous {
        copies: imm_copies,
        immediates,
    } = &immediate.arguments
    else {
        panic!("a stack source is one shuffle");
    };
    expect_imm(
        &immediates[0],
        5,
        ShuffleLoc::reg(gp(18)),
        8,
        ImmForm::Imm,
        5,
    );
    assert!(
        imm_copies
            .steps
            .iter()
            .any(|step| { step.kind == StepKind::Save && step.dst == ShuffleLoc::reg(rdi) })
    );
    let mut imm_seed = gp_seed(&[(7, 42), (6, 11)], &[(0, 9)]);
    imm_seed.push((ShuffleLoc::reg(gp(18)), 5));
    let mut imm_steps = vec![
        immediate.preserve[0].as_copy().unwrap(),
        immediate.preserve[1].as_copy().unwrap(),
    ];
    imm_steps.extend(imm_copies.steps.iter().copied());
    let imm_memory = run_moves(&imm_steps, &imm_seed);
    assert_eq!(imm_memory[&ShuffleLoc::reg(gp(16))], 42);
    assert_eq!(imm_memory[&ShuffleLoc::reg(gp(17))], 11);
    assert_eq!(imm_memory[&ShuffleLoc::reg(rdi)], 5);
    assert_eq!(imm_memory[&ShuffleLoc::reg(rsi)], 9);
    assert_eq!(imm_memory[&ShuffleLoc::slot(Bank::Gp, 0)], 11);

    let mut inplace = Vec::new();
    for reg in [7u32, 6, 2, 1, 8, 9] {
        inplace.push(CCallArg::loc(CValue::Int64, ShuffleLoc::reg(gp(reg))));
    }
    inplace.push(CCallArg::loc(CValue::Int64, ShuffleLoc::slot(Bank::Gp, 1)));
    inplace.push(CCallArg::loc(CValue::Int64, ShuffleLoc::slot(Bank::Gp, 0)));
    let stacked = lower_sysv(form, &inplace, CReturn::Value(CValue::Void), &[]).unwrap();
    assert!(stacked.preserve.is_empty());
    assert_eq!(stacked.call.operands[1], CCallOperand::Callee(form));
    let CCallArguments::Simultaneous {
        copies: stacked_copies,
        ..
    } = &stacked.arguments
    else {
        panic!("a stack cycle is one shuffle");
    };
    let stacked_seed = gp_seed(
        &[(7, 42), (6, 43), (2, 44), (1, 45), (8, 46), (9, 47)],
        &[(0, 10), (1, 20)],
    );
    let stacked_memory = run_moves(&stacked_copies.steps, &stacked_seed);
    assert_eq!(stacked_memory[&ShuffleLoc::reg(rdi)], 42);
    assert_eq!(stacked_memory[&ShuffleLoc::slot(Bank::Gp, 0)], 20);
    assert_eq!(stacked_memory[&ShuffleLoc::slot(Bank::Gp, 1)], 10);
    assert_ccall(
        lower_c_call(
            CallingConvention::LinuxX64SysV,
            form,
            &inplace,
            CReturn::Value(CValue::Void),
            &[],
            &none,
        )
        .unwrap_err(),
        CCallError::Move(ShuffleError::NeedScratch { bank: Bank::Gp }),
        "c-call move failed: a Gp shuffle needs a scratch register",
    );
}

#[test]
fn ccall_lowering_keeps_saved_base_index_registers_live() {
    let preserved = gp(3);
    let rdi = gp(7);
    let rsi = gp(6);
    let lowered = lower_c_call(
        CallingConvention::LinuxX64SysV,
        indexed(rdi, rsi, 4, 8),
        &[
            CCallArg::imm(CValue::Int64, 1),
            CCallArg::imm(CValue::Int64, 2),
        ],
        CReturn::Value(CValue::Void),
        &[],
        &ShuffleScratch::default(),
    )
    .unwrap();
    let base_relay = gp(16);
    let index_relay = gp(17);
    let insts = lowered.insts().unwrap();
    assert_eq!(insts[0], Inst::coalescable_move(rdi, base_relay));
    assert_eq!(insts[1], Inst::coalescable_move(rsi, index_relay));
    assert_eq!(insts[2].mentions, vec![mention(rdi, Role::Def)]);
    assert_eq!(insts[3].mentions, vec![mention(rsi, Role::Def)]);
    assert_eq!(insts[4].mentions[0], mention(base_relay, Role::Use));
    assert_eq!(insts[4].mentions[1], mention(index_relay, Role::Use));
    let procedure = code([block(
        [
            Inst::mentions([mention(preserved, Role::Def)]),
            insts[0].clone(),
            insts[1].clone(),
            insts[2].clone(),
            insts[3].clone(),
            insts[4].clone(),
            Inst::mentions([mention(preserved, Role::Use)]),
        ],
        [],
    )]);
    let facts = &analyze(&procedure, Options::default()).unwrap().blocks[0];
    for relay in [base_relay, index_relay] {
        assert!(!facts.live_in.contains(&relay));
        assert!(facts.boundaries[3].live.contains(&relay));
        assert!(facts.boundaries[4].live.contains(&relay));
        assert!(facts.boundaries[5].live.contains(&relay));
        assert!(facts.boundaries[5].uses.contains(&relay));
        assert!(!facts.boundaries[6].live.contains(&relay));
        assert!(!facts.live_out.contains(&relay));
    }
    let graph = build_interference(&procedure, Options::default()).unwrap();
    assert!(graph.gp.contains(base_relay, rdi));
    assert!(graph.gp.contains(base_relay, rsi));
    assert!(graph.gp.contains(index_relay, rdi));
    assert!(graph.gp.contains(index_relay, rsi));
    assert!(!graph.gp.contains(base_relay, gp(CCALL_SCRATCH_GPR)));
    assert!(!graph.gp.contains(index_relay, gp(CCALL_SCRATCH_GPR)));
    assert!(graph.gp.contains(preserved, rdi));
    assert!(graph.gp.contains(preserved, gp(CCALL_SCRATCH_GPR)));

    let index = gp(30);
    let held = lower_c_call(
        CallingConvention::LinuxX64SysV,
        indexed(rdi, index, 1, 0),
        &[CCallArg::imm(CValue::Int64, 1)],
        CReturn::Value(CValue::Void),
        &[],
        &ShuffleScratch::default(),
    )
    .unwrap();
    let relay = gp(31);
    assert_eq!(held.preserve.len(), 1);
    let held_insts = held.insts().unwrap();
    assert_eq!(held_insts[0], Inst::coalescable_move(rdi, relay));
    assert_eq!(held_insts[2].mentions[0], mention(relay, Role::Use));
    assert_eq!(held_insts[2].mentions[1], mention(index, Role::Use));
    let held_code = code([block(
        [
            Inst::mentions([mention(preserved, Role::Def)]),
            held_insts[0].clone(),
            held_insts[1].clone(),
            held_insts[2].clone(),
            Inst::mentions([mention(preserved, Role::Use)]),
        ],
        [],
    )]);
    let held_facts = &analyze(&held_code, Options::default()).unwrap().blocks[0];
    assert!(held_facts.live_in.contains(&index));
    assert!(!held_facts.live_in.contains(&relay));
    assert!(held_facts.boundaries[3].uses.contains(&index));
    assert!(held_facts.boundaries[3].uses.contains(&relay));
    assert!(!held_facts.boundaries[4].live.contains(&index));
    assert!(!held_facts.boundaries[4].live.contains(&relay));
    let held_graph = build_interference(&held_code, Options::default()).unwrap();
    assert!(held_graph.gp.contains(relay, rdi));
    assert!(held_graph.gp.contains(index, rdi));
    assert!(!held_graph.gp.contains(relay, gp(CCALL_SCRATCH_GPR)));
    assert!(!held_graph.gp.contains(index, gp(CCALL_SCRATCH_GPR)));
}

#[test]
fn ccall_lowering_rejects_illegal_base_index_addressing() {
    let none = ShuffleScratch::default();
    let virtual_arg = [CCallArg::loc(CValue::Int64, ShuffleLoc::reg(gp(21)))];
    let before_virtual = virtual_arg;
    for scale in [0u8, 3, 16] {
        let message = format!("c-call base-index scale {scale} is not 1, 2, 4, or 8");
        assert_ccall(
            lower_c_call(
                CallingConvention::LinuxX64SysV,
                indexed(gp(30), gp(31), scale, 0),
                &virtual_arg,
                CReturn::Value(CValue::Void),
                &[],
                &none,
            )
            .unwrap_err(),
            CCallError::IndexForm(IndexFormError::Scale { scale }),
            &message,
        );
    }
    assert_eq!(virtual_arg, before_virtual);

    let huge = 1i64 << 31;
    assert_ccall(
        lower_c_call(
            CallingConvention::LinuxX64SysV,
            indexed(gp(30), gp(31), 3, huge),
            &virtual_arg,
            CReturn::Value(CValue::Void),
            &[],
            &none,
        )
        .unwrap_err(),
        CCallError::IndexForm(IndexFormError::Scale { scale: 3 }),
        "c-call base-index scale 3 is not 1, 2, 4, or 8",
    );
    let below = (i32::MIN as i64) - 1;
    let below_message =
        format!("c-call base-index displacement {below} does not fit in a signed 32-bit offset");
    assert_ccall(
        lower_c_call(
            CallingConvention::LinuxX64SysV,
            indexed(gp(30), gp(31), 1, below),
            &virtual_arg,
            CReturn::Value(CValue::Void),
            &[],
            &none,
        )
        .unwrap_err(),
        CCallError::IndexForm(IndexFormError::Displacement { offset: below }),
        &below_message,
    );
    let above_message =
        format!("c-call base-index displacement {huge} does not fit in a signed 32-bit offset");
    assert_ccall(
        lower_c_call(
            CallingConvention::LinuxX64SysV,
            indexed(gp(30), gp(31), 8, huge),
            &virtual_arg,
            CReturn::Value(CValue::Void),
            &[],
            &none,
        )
        .unwrap_err(),
        CCallError::IndexForm(IndexFormError::Displacement { offset: huge }),
        &above_message,
    );
    assert_eq!(virtual_arg, before_virtual);

    assert_ccall(
        lower_c_call(
            CallingConvention::LinuxX64SysV,
            indexed(gp(0), gp(4), 0, 0),
            &virtual_arg,
            CReturn::Value(CValue::Void),
            &[],
            &none,
        )
        .unwrap_err(),
        CCallError::IndexForm(IndexFormError::StackIndex { tmp: gp(4) }),
        "c-call base-index index gp4 is the stack pointer",
    );
    assert_ccall(
        lower_c_call(
            CallingConvention::LinuxX64SysV,
            indexed(fp(0), gp(1), 0, huge),
            &virtual_arg,
            CReturn::Value(CValue::Void),
            &[],
            &none,
        )
        .unwrap_err(),
        CCallError::IndexForm(IndexFormError::Register { tmp: fp(0) }),
        "c-call base-index register fp0 is not a gp temporary in range",
    );
    assert_ccall(
        lower_c_call(
            CallingConvention::LinuxX64SysV,
            indexed(gp(1), fp(2), 1, 0),
            &virtual_arg,
            CReturn::Value(CValue::Void),
            &[],
            &none,
        )
        .unwrap_err(),
        CCallError::IndexForm(IndexFormError::Register { tmp: fp(2) }),
        "c-call base-index register fp2 is not a gp temporary in range",
    );
    let past = MAX_TMP_INDEX + 1;
    assert_ccall(
        lower_c_call(
            CallingConvention::LinuxX64SysV,
            indexed(gp(past), gp(past), 0, 0),
            &virtual_arg,
            CReturn::Value(CValue::Void),
            &[],
            &none,
        )
        .unwrap_err(),
        CCallError::IndexForm(IndexFormError::Register { tmp: gp(past) }),
        &format!("c-call base-index register gp{past} is not a gp temporary in range"),
    );
    assert_ccall(
        lower_c_call(
            CallingConvention::LinuxX64SysV,
            indexed(gp(1), gp(past), 1, 0),
            &virtual_arg,
            CReturn::Value(CValue::Void),
            &[],
            &none,
        )
        .unwrap_err(),
        CCallError::IndexForm(IndexFormError::Register { tmp: gp(past) }),
        &format!("c-call base-index register gp{past} is not a gp temporary in range"),
    );

    let wide = 1i64 << 32;
    let cycle = vec![
        CCallArg::loc(CValue::Int64, ShuffleLoc::reg(gp(6))),
        CCallArg::loc(CValue::Int64, ShuffleLoc::reg(gp(7))),
        CCallArg::imm(CValue::Int32, wide),
    ];
    let before_cycle = cycle.clone();
    let range_message =
        format!("argument 2 immediate {wide} does not fit in a signed 32-bit immediate");
    assert_ccall(
        lower_c_call(
            CallingConvention::LinuxX64SysV,
            indexed(gp(7), gp(6), 3, huge),
            &cycle,
            CReturn::Value(CValue::Void),
            &[],
            &none,
        )
        .unwrap_err(),
        CCallError::ImmediateRange {
            index: 2,
            value: wide,
        },
        &range_message,
    );
    assert_eq!(cycle, before_cycle);

    let bank_args = [CCallArg::loc(CValue::Int64, ShuffleLoc::reg(fp(0)))];
    let before_bank = bank_args;
    assert_ccall(
        lower_c_call(
            CallingConvention::LinuxX64SysV,
            indexed(gp(30), gp(31), 0, 0),
            &bank_args,
            CReturn::Value(CValue::Void),
            &[],
            &none,
        )
        .unwrap_err(),
        CCallError::Bank {
            src: ShuffleLoc::reg(fp(0)),
            dst: ShuffleLoc::reg(gp(7)),
        },
        "move fp0 to gp7 crosses register banks",
    );
    assert_eq!(bank_args, before_bank);

    let valid = [CCallArg::imm(CValue::Int64, 1)];
    assert_ccall(
        lower_c_call(
            CallingConvention::LinuxX64SysV,
            indexed(gp(7), gp(6), 1, 0),
            &valid,
            CReturn::Value(CValue::Void),
            &[],
            &ShuffleScratch {
                gp: vec![gp(7), gp(6)],
                fp: vec![],
            },
        )
        .unwrap_err(),
        CCallError::Scratch { tmp: gp(7) },
        "c-call scratch gp7 is the callee and is live across the moves",
    );
    assert_ccall(
        lower_c_call(
            CallingConvention::LinuxX64SysV,
            indexed(gp(30), gp(6), 1, 0),
            &valid,
            CReturn::Value(CValue::Void),
            &[],
            &ShuffleScratch {
                gp: vec![gp(6)],
                fp: vec![],
            },
        )
        .unwrap_err(),
        CCallError::Scratch { tmp: gp(6) },
        "c-call scratch gp6 is the callee and is live across the moves",
    );
    assert_ccall(
        lower_c_call(
            CallingConvention::LinuxX64SysV,
            indexed(gp(30), gp(CCALL_SCRATCH_GPR), 1, 0),
            &valid,
            CReturn::Value(CValue::Void),
            &[],
            &abi_scratch(),
        )
        .unwrap_err(),
        CCallError::Scratch {
            tmp: gp(CCALL_SCRATCH_GPR),
        },
        "c-call scratch gp10 is the callee and is live across the moves",
    );
    let bad_imm = [CCallArg::imm(CValue::Int32, wide)];
    let before_imm = bad_imm;
    assert_ccall(
        lower_c_call(
            CallingConvention::LinuxX64SysV,
            indexed(gp(30), gp(CCALL_SCRATCH_GPR), 1, 0),
            &bad_imm,
            CReturn::Value(CValue::Void),
            &[],
            &abi_scratch(),
        )
        .unwrap_err(),
        CCallError::ImmediateRange {
            index: 0,
            value: wide,
        },
        &format!("argument 0 immediate {wide} does not fit in a signed 32-bit immediate"),
    );
    assert_eq!(bad_imm, before_imm);

    assert_ccall(
        lower_c_call(
            CallingConvention::WindowsX64,
            indexed(gp(30), gp(31), 1, 0),
            &[],
            CReturn::Value(CValue::Void),
            &[],
            &none,
        )
        .unwrap_err(),
        CCallError::Convention {
            convention: CallingConvention::WindowsX64,
        },
        "Windows x64 is not the Linux x86-64 system v convention",
    );
    assert_ccall(
        lower_c_call(
            CallingConvention::LinuxX64SysV,
            indexed(gp(30), gp(31), 1, 0),
            &c_values_as_locs(65),
            CReturn::Value(CValue::Void),
            &[],
            &none,
        )
        .unwrap_err(),
        CCallError::ArgLimit { count: 65 },
        "65 c arguments exceeds the limit of 64",
    );
}

fn encoding_cases() -> Vec<(CCallee, &'static [u8])> {
    vec![
        (CCallee::tmp(gp(0)), &[0xFF, 0xD0]),
        (CCallee::tmp(gp(7)), &[0xFF, 0xD7]),
        (CCallee::tmp(gp(8)), &[0x41, 0xFF, 0xD0]),
        (CCallee::tmp(gp(15)), &[0x41, 0xFF, 0xD7]),
        (CCallee::tmp(gp(10)), &[0x41, 0xFF, 0xD2]),
        (
            CCallee::Addr {
                base: gp(0),
                offset: 0,
            },
            &[0xFF, 0x10],
        ),
        (
            CCallee::Addr {
                base: gp(4),
                offset: 0,
            },
            &[0xFF, 0x14, 0x24],
        ),
        (
            CCallee::Addr {
                base: gp(5),
                offset: 0,
            },
            &[0xFF, 0x55, 0x00],
        ),
        (
            CCallee::Addr {
                base: gp(0),
                offset: 8,
            },
            &[0xFF, 0x50, 0x08],
        ),
        (
            CCallee::Addr {
                base: gp(0),
                offset: -1,
            },
            &[0xFF, 0x50, 0xFF],
        ),
        (
            CCallee::Addr {
                base: gp(0),
                offset: 128,
            },
            &[0xFF, 0x90, 0x80, 0x00, 0x00, 0x00],
        ),
        (
            CCallee::Addr {
                base: gp(8),
                offset: 0,
            },
            &[0x41, 0xFF, 0x10],
        ),
        (
            CCallee::Addr {
                base: gp(12),
                offset: 0,
            },
            &[0x41, 0xFF, 0x14, 0x24],
        ),
        (
            CCallee::Addr {
                base: gp(13),
                offset: 0,
            },
            &[0x41, 0xFF, 0x55, 0x00],
        ),
        (
            CCallee::Addr {
                base: gp(7),
                offset: 8,
            },
            &[0xFF, 0x57, 0x08],
        ),
        (
            CCallee::Addr {
                base: gp(0),
                offset: i32::MIN as i64,
            },
            &[0xFF, 0x90, 0x00, 0x00, 0x00, 0x80],
        ),
        (
            CCallee::Addr {
                base: gp(0),
                offset: i32::MAX as i64,
            },
            &[0xFF, 0x90, 0xFF, 0xFF, 0xFF, 0x7F],
        ),
        (
            CCallee::Addr {
                base: gp(0),
                offset: 127,
            },
            &[0xFF, 0x50, 0x7F],
        ),
        (
            CCallee::Addr {
                base: gp(0),
                offset: -128,
            },
            &[0xFF, 0x50, 0x80],
        ),
        (
            CCallee::Addr {
                base: gp(0),
                offset: -129,
            },
            &[0xFF, 0x90, 0x7F, 0xFF, 0xFF, 0xFF],
        ),
        (
            CCallee::Addr {
                base: gp(4),
                offset: 8,
            },
            &[0xFF, 0x54, 0x24, 0x08],
        ),
        (indexed(gp(0), gp(1), 1, 0), &[0xFF, 0x14, 0x08]),
        (indexed(gp(0), gp(1), 2, 0), &[0xFF, 0x14, 0x48]),
        (indexed(gp(0), gp(1), 4, 0), &[0xFF, 0x14, 0x88]),
        (indexed(gp(0), gp(1), 8, 0), &[0xFF, 0x14, 0xC8]),
        (indexed(gp(4), gp(0), 2, 0), &[0xFF, 0x14, 0x44]),
        (indexed(gp(5), gp(0), 1, 0), &[0xFF, 0x54, 0x05, 0x00]),
        (indexed(gp(12), gp(13), 4, 0), &[0x43, 0xFF, 0x14, 0xAC]),
        (indexed(gp(0), gp(12), 1, 0), &[0x42, 0xFF, 0x14, 0x20]),
        (indexed(gp(0), gp(0), 2, 0), &[0xFF, 0x14, 0x40]),
        (indexed(gp(0), gp(1), 4, 8), &[0xFF, 0x54, 0x88, 0x08]),
        (
            indexed(gp(13), gp(0), 1, 0),
            &[0x41, 0xFF, 0x54, 0x05, 0x00],
        ),
        (indexed(gp(7), gp(6), 4, 8), &[0xFF, 0x54, 0xB7, 0x08]),
        (
            indexed(gp(4), gp(12), 8, i32::MIN as i64),
            &[0x42, 0xFF, 0x94, 0xE4, 0x00, 0x00, 0x00, 0x80],
        ),
        (
            indexed(gp(1), gp(5), 1, i32::MAX as i64),
            &[0xFF, 0x94, 0x29, 0xFF, 0xFF, 0xFF, 0x7F],
        ),
        (indexed(gp(0), gp(0), 2, -4), &[0xFF, 0x54, 0x40, 0xFC]),
    ]
}

fn att_gp(index: u32) -> &'static str {
    match index {
        0 => "%rax",
        1 => "%rcx",
        2 => "%rdx",
        3 => "%rbx",
        4 => "%rsp",
        5 => "%rbp",
        6 => "%rsi",
        7 => "%rdi",
        8 => "%r8",
        9 => "%r9",
        10 => "%r10",
        11 => "%r11",
        12 => "%r12",
        13 => "%r13",
        14 => "%r14",
        15 => "%r15",
        _ => panic!("the assembler oracle only names a hardware gp"),
    }
}

fn att_disp(offset: i64) -> String {
    if offset == 0 {
        String::new()
    } else {
        offset.to_string()
    }
}

fn att_call(callee: CCallee) -> String {
    match callee {
        CCallee::Tmp { tmp, .. } => format!("call *{}", att_gp(tmp.index)),
        CCallee::Addr { base, offset } => {
            format!("call *{}({})", att_disp(offset), att_gp(base.index))
        }
        CCallee::Index {
            base,
            index,
            scale,
            offset,
        } => format!(
            "call *{}({},{},{})",
            att_disp(offset),
            att_gp(base.index),
            att_gp(index.index),
            scale
        ),
        CCallee::BigImm { .. } | CCallee::Imm | CCallee::Address => {
            panic!("the assembler oracle covers register and memory callees")
        }
    }
}

struct AssembleDir {
    path: std::path::PathBuf,
}

impl AssembleDir {
    /// `create_dir` on a new path. A name that already exists is retried.
    /// The parent from [`std::env::temp_dir`] is not created or removed.
    fn create() -> Self {
        let parent = std::env::temp_dir();
        for attempt in 0..8u32 {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or(0);
            let path = parent.join(format!(
                "jsc-rs-ccall-encode-{}-{nanos}-{attempt}",
                std::process::id()
            ));
            match std::fs::create_dir(&path) {
                Ok(()) => return Self { path },
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(err) => panic!("a temporary directory is required: {err}"),
            }
        }
        panic!("a fresh temporary directory was not created");
    }

    fn join(&self, name: &str) -> std::path::PathBuf {
        self.path.join(name)
    }
}

impl Drop for AssembleDir {
    fn drop(&mut self) {
        let mut file_error: Option<(&str, std::io::Error)> = None;
        for name in ["call.s", "call.o", "call.bin"] {
            let path = self.path.join(name);
            if let Err(err) = std::fs::remove_file(&path)
                && err.kind() != std::io::ErrorKind::NotFound
            {
                file_error = Some((name, err));
            }
        }
        let dir_error = match std::fs::remove_dir(&self.path) {
            Ok(()) => None,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
            Err(err) => Some(err),
        };
        if std::thread::panicking() {
            return;
        }
        if let Some((name, err)) = file_error {
            panic!("could not remove test file {name}: {err}");
        }
        if let Some(err) = dir_error {
            panic!("could not remove the test directory: {err}");
        }
    }
}

fn assemble_att_calls(lines: &[String]) -> Vec<u8> {
    let dir = AssembleDir::create();
    let source = dir.join("call.s");
    let object = dir.join("call.o");
    let binary = dir.join("call.bin");
    let mut text = String::from(".text\n");
    for line in lines {
        text.push_str(line);
        text.push('\n');
    }
    std::fs::write(&source, text).expect("the call listing must be written");
    let assembled = std::process::Command::new("as")
        .arg("--64")
        .arg("-o")
        .arg(&object)
        .arg(&source)
        .output()
        .expect("as --64 is required to check c-call encodings");
    if !assembled.status.success() {
        let detail = String::from_utf8_lossy(&assembled.stderr);
        panic!(
            "as --64 failed: {}",
            detail.chars().take(400).collect::<String>()
        );
    }
    let copied = std::process::Command::new("objcopy")
        .args(["-O", "binary", "-j", ".text"])
        .arg(&object)
        .arg(&binary)
        .output()
        .expect("objcopy is required to check c-call encodings");
    if !copied.status.success() {
        let detail = String::from_utf8_lossy(&copied.stderr);
        panic!(
            "objcopy failed: {}",
            detail.chars().take(400).collect::<String>()
        );
    }
    std::fs::read(&binary).expect("objcopy output must be readable")
}

fn hex_prefix(bytes: &[u8]) -> String {
    bytes
        .iter()
        .take(64)
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn ccall_encoding_matches_group5_call_and_the_local_assembler() {
    let cases = encoding_cases();
    assert!(cases.len() <= 40);
    let mut expected = Vec::new();
    let mut lines = Vec::new();
    for (callee, bytes) in &cases {
        let inst = build_c_call(&sysv(&[], CReturn::Value(CValue::Void)), *callee).unwrap();
        let encoded = encode_c_call(&inst).unwrap();
        assert_eq!(&encoded, bytes, "{}", att_call(*callee));
        assert_ne!(encoded[0], 0xE8, "{}", att_call(*callee));
        let opcode = if encoded[0] == 0xFF { 0 } else { 1 };
        assert_eq!(encoded[opcode], 0xFF, "{}", att_call(*callee));
        if opcode == 1 {
            assert_eq!(encoded[0] & 0xF8, 0x40, "{}", att_call(*callee));
        }
        expected.extend_from_slice(bytes);
        lines.push(att_call(*callee));
    }
    let assembled = assemble_att_calls(&lines);
    assert_eq!(
        assembled,
        expected,
        "assembler {}\nencoded {}",
        hex_prefix(&assembled),
        hex_prefix(&expected)
    );

    let moved = lower_sysv(
        CCallee::tmp(gp(0)),
        &int_args(20, 1),
        CReturn::Value(CValue::Void),
        &[],
    )
    .unwrap();
    assert!(moved.insts().unwrap().len() > 1);
    assert_eq!(encode_c_call(&moved.call).unwrap(), vec![0xFF, 0xD0]);

    let rdi = gp(7);
    let identity = lower_sysv(
        CCallee::tmp(rdi),
        &[CCallArg::loc(CValue::Int64, ShuffleLoc::reg(rdi))],
        CReturn::Value(CValue::Void),
        &[],
    )
    .unwrap();
    assert!(identity.preserve.is_empty());
    assert_eq!(encode_c_call(&identity.call).unwrap(), vec![0xFF, 0xD7]);
}

#[test]
fn ccall_encoding_rejects_an_unsupported_callee() {
    let plan = sysv(&[], CReturn::Value(CValue::Void));
    let big = build_c_call(&plan, CCallee::BigImm { value: 1 }).unwrap();
    assert_ccall(
        encode_c_call(&big).unwrap_err(),
        CCallError::Encoding(EncodeFault::Form),
        "a c-call big immediate is not encoded as a call",
    );

    let mut bare = build_c_call(&plan, CCallee::tmp(gp(0))).unwrap();
    bare.operands[1] = CCallOperand::Callee(CCallee::Imm);
    assert_ccall(
        encode_c_call(&bare).unwrap_err(),
        CCallError::Callee,
        "the c-call callee must be a gp temporary; an immediate or an address is rejected",
    );
    bare.operands[1] = CCallOperand::Callee(CCallee::Address);
    assert_ccall(
        encode_c_call(&bare).unwrap_err(),
        CCallError::Callee,
        "the c-call callee must be a gp temporary; an immediate or an address is rejected",
    );
    bare.operands[1] = CCallOperand::Callee(CCallee::tmp(fp(0)));
    assert_ccall(
        encode_c_call(&bare).unwrap_err(),
        CCallError::Callee,
        "the c-call callee must be a gp temporary; an immediate or an address is rejected",
    );
    bare.operands[1] = CCallOperand::Callee(CCallee::Addr {
        base: fp(0),
        offset: 0,
    });
    assert_ccall(
        encode_c_call(&bare).unwrap_err(),
        CCallError::Callee,
        "the c-call callee must be a gp temporary; an immediate or an address is rejected",
    );
    bare.operands[1] = CCallOperand::Callee(CCallee::Tmp {
        tmp: gp(0),
        width: 4,
    });
    assert_ccall(
        encode_c_call(&bare).unwrap_err(),
        CCallError::Width { width: 4 },
        "c-call operand width 4 is not the 8-byte scalar width",
    );

    let virtual_reg = build_c_call(&plan, CCallee::tmp(gp(20))).unwrap();
    assert_ccall(
        encode_c_call(&virtual_reg).unwrap_err(),
        CCallError::Encoding(EncodeFault::Register { tmp: gp(20) }),
        "c-call encoding register gp20 is not a hardware gp",
    );
    let virtual_base = build_c_call(
        &plan,
        CCallee::Addr {
            base: gp(20),
            offset: 0,
        },
    )
    .unwrap();
    assert_ccall(
        encode_c_call(&virtual_base).unwrap_err(),
        CCallError::Encoding(EncodeFault::Register { tmp: gp(20) }),
        "c-call encoding register gp20 is not a hardware gp",
    );
    let huge = 1i64 << 31;
    let wide_addr = build_c_call(
        &plan,
        CCallee::Addr {
            base: gp(0),
            offset: huge,
        },
    )
    .unwrap();
    assert_ccall(
        encode_c_call(&wide_addr).unwrap_err(),
        CCallError::Encoding(EncodeFault::Displacement { offset: huge }),
        &format!("c-call encoding displacement {huge} does not fit in a signed 32-bit offset"),
    );

    bare.operands[1] = CCallOperand::Callee(indexed(gp(20), gp(21), 1, 0));
    assert_ccall(
        encode_c_call(&bare).unwrap_err(),
        CCallError::Encoding(EncodeFault::Register { tmp: gp(20) }),
        "c-call encoding register gp20 is not a hardware gp",
    );
    bare.operands[1] = CCallOperand::Callee(indexed(gp(0), gp(20), 1, 0));
    assert_ccall(
        encode_c_call(&bare).unwrap_err(),
        CCallError::Encoding(EncodeFault::Register { tmp: gp(20) }),
        "c-call encoding register gp20 is not a hardware gp",
    );
    bare.operands[1] = CCallOperand::Callee(indexed(fp(0), gp(1), 1, 0));
    assert_ccall(
        encode_c_call(&bare).unwrap_err(),
        CCallError::IndexForm(IndexFormError::Register { tmp: fp(0) }),
        "c-call base-index register fp0 is not a gp temporary in range",
    );
    bare.operands[1] = CCallOperand::Callee(indexed(gp(0), gp(4), 1, 0));
    assert_ccall(
        encode_c_call(&bare).unwrap_err(),
        CCallError::IndexForm(IndexFormError::StackIndex { tmp: gp(4) }),
        "c-call base-index index gp4 is the stack pointer",
    );
    bare.operands[1] = CCallOperand::Callee(indexed(gp(0), gp(1), 16, 0));
    assert_ccall(
        encode_c_call(&bare).unwrap_err(),
        CCallError::IndexForm(IndexFormError::Scale { scale: 16 }),
        "c-call base-index scale 16 is not 1, 2, 4, or 8",
    );
    let below = (i32::MIN as i64) - 1;
    bare.operands[1] = CCallOperand::Callee(indexed(gp(0), gp(1), 1, below));
    assert_ccall(
        encode_c_call(&bare).unwrap_err(),
        CCallError::IndexForm(IndexFormError::Displacement { offset: below }),
        &format!("c-call base-index displacement {below} does not fit in a signed 32-bit offset"),
    );

    let rdi = gp(7);
    let preserved = lower_c_call(
        CallingConvention::LinuxX64SysV,
        CCallee::tmp(rdi),
        &[CCallArg::imm(CValue::Int64, 1)],
        CReturn::Value(CValue::Void),
        &[],
        &ShuffleScratch::default(),
    )
    .unwrap();
    assert_eq!(
        preserved.call.operands[1],
        CCallOperand::Callee(CCallee::tmp(gp(16)))
    );
    assert_ccall(
        encode_c_call(&preserved.call).unwrap_err(),
        CCallError::Encoding(EncodeFault::Register { tmp: gp(16) }),
        "c-call encoding register gp16 is not a hardware gp",
    );

    let rsi = gp(6);
    let both = lower_c_call(
        CallingConvention::LinuxX64SysV,
        indexed(rdi, rsi, 4, 8),
        &[
            CCallArg::imm(CValue::Int64, 1),
            CCallArg::imm(CValue::Int64, 2),
        ],
        CReturn::Value(CValue::Void),
        &[],
        &ShuffleScratch::default(),
    )
    .unwrap();
    assert_eq!(
        both.call.operands[1],
        CCallOperand::Callee(indexed(gp(16), gp(17), 4, 8))
    );
    assert_ccall(
        encode_c_call(&both.call).unwrap_err(),
        CCallError::Encoding(EncodeFault::Register { tmp: gp(16) }),
        "c-call encoding register gp16 is not a hardware gp",
    );
}

fn donated_stack_args(first: CCallArg) -> Vec<CCallArg> {
    let mut args = vec![
        first,
        CCallArg::loc(CValue::Int64, ShuffleLoc::slot(Bank::Gp, 0)),
    ];
    for reg in [2u32, 1, 8, 9] {
        args.push(CCallArg::loc(CValue::Int64, ShuffleLoc::reg(gp(reg))));
    }
    args.push(CCallArg::loc(CValue::Int64, ShuffleLoc::reg(gp(6))));
    args
}

fn argument_copies(args: &[CCallArg], plan: &CCallPlan) -> Vec<ParallelCopy> {
    args.iter()
        .zip(&plan.args)
        .map(|(arg, place)| {
            let CCallSource::Loc(src) = arg.source else {
                panic!("argument immediate is not a shuffle source");
            };
            ParallelCopy {
                src,
                dst: place.shuffle_loc(),
                width: place.width(),
            }
        })
        .collect()
}

fn c_values_as_locs(count: usize) -> Vec<CCallArg> {
    (0..count)
        .map(|index| {
            CCallArg::loc(
                CValue::Int64,
                ShuffleLoc::reg(gp(u32::try_from(index).expect("argument index fits"))),
            )
        })
        .collect()
}
