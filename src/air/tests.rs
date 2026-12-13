// SPDX-License-Identifier: BSD-3-Clause

use super::liveness::{DENSE_MATRIX_BIT_BUDGET, prefers_sparse};
use super::*;
use std::collections::BTreeSet;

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
