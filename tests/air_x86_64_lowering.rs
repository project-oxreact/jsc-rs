// SPDX-License-Identifier: BSD-3-Clause
//! The Air x86-64 lowering surface is reachable from outside the crate: a
//! checked instruction program encodes, the bounded model agrees with the
//! intended result, and an allocated procedure resolves a spill through its
//! frame. No executable memory is mapped and no encoded byte is run.

use jsc_rs::air::{
    AllocateOptions, AllocatedInst, BankBudget, Block, CCallee, CallTarget, Code, Condition,
    FpOperand, FramePlan, Gpr, GprError, GprInst, GprOperand, GprWidth, Inst, Label, Machine,
    Mention, Place, Role, Tmp, Xmm, allocate, call_inst, decode_program, encode_gpr,
    lower_procedure, resolve_tmp,
};

#[test]
fn public_gpr_program_encodes_and_the_model_agrees() {
    let program = [
        GprInst::Move {
            width: GprWidth::W64,
            dst: Gpr::Rax,
            src: GprOperand::Imm(0),
        },
        GprInst::Move {
            width: GprWidth::W64,
            dst: Gpr::Rcx,
            src: GprOperand::Imm(1),
        },
        GprInst::Label(jsc_rs::air::Label(0)),
        GprInst::Add {
            width: GprWidth::W64,
            dst: Gpr::Rax,
            src: GprOperand::Reg(Gpr::Rcx),
        },
        GprInst::Add {
            width: GprWidth::W64,
            dst: Gpr::Rcx,
            src: GprOperand::Imm(1),
        },
        GprInst::Cmp {
            width: GprWidth::W64,
            left: Gpr::Rcx,
            right: GprOperand::Imm(4),
        },
        GprInst::Branch {
            condition: Condition::NotEqual,
            target: jsc_rs::air::Label(0),
        },
        GprInst::Ret,
    ];
    let encoded = encode_gpr(&program).unwrap();
    assert!(encoded.slow_exits.is_empty());
    assert_eq!(encoded.branch_sites.len(), 1);

    let mut machine = Machine::default();
    machine.execute(&program).unwrap();
    assert_eq!(machine.register(Gpr::Rax), 6);
    assert_eq!(machine.register(Gpr::Rcx), 4);

    assert_eq!(
        call_inst(CCallee::Tmp {
            tmp: Tmp::gp(11),
            width: 8,
        }),
        Ok(GprInst::Call(jsc_rs::air::CallTarget::Reg(Gpr::R11)))
    );
    assert!(GprError::MissingLabel(3).to_string().contains('3'));
}

#[test]
fn public_allocation_bridge_resolves_a_spilled_temporary() {
    let a = Tmp::gp(10);
    let b = Tmp::gp(11);
    let code = Code::new([Block::new(
        [
            Inst::mentions([Mention::new(a, Role::Def)]),
            Inst::mentions([Mention::new(b, Role::Def)]),
            Inst::mentions([Mention::new(a, Role::Use)]),
            Inst::mentions([Mention::new(b, Role::Use)]),
        ],
        [],
    )]);
    let options = AllocateOptions {
        gp: BankBudget {
            palette: vec![0],
            widths: [(a, 8), (b, 8)].into(),
            ..BankBudget::default()
        },
        ..AllocateOptions::default()
    };
    let allocation = allocate(&code, &options).unwrap();
    let a_place = resolve_tmp(a, &allocation).unwrap();
    let b_place = resolve_tmp(b, &allocation).unwrap();
    let (reg_place, stack_place) = match (a_place, b_place) {
        (reg @ Place::Reg(_), stack @ Place::Stack { .. })
        | (stack @ Place::Stack { .. }, reg @ Place::Reg(_)) => (reg, stack),
        _ => panic!("one interfering temporary must spill"),
    };
    let Place::Reg(register) = reg_place else {
        unreachable!()
    };
    let frame = FramePlan {
        local_frame_size: 16,
        call_arg_area: 0,
        frame_size: 16,
        uses_simd: false,
        regions: Vec::new(),
        accesses: Vec::new(),
    };
    let lowered = lower_procedure(
        &[
            AllocatedInst::Move {
                width: GprWidth::W64,
                dst: reg_place,
                src: Place::Imm(9),
            },
            AllocatedInst::Move {
                width: GprWidth::W64,
                dst: stack_place,
                src: reg_place,
            },
            AllocatedInst::Move {
                width: GprWidth::W64,
                dst: reg_place,
                src: stack_place,
            },
            AllocatedInst::Return,
        ],
        Some(&frame),
    )
    .unwrap();
    let mut machine = Machine::default();
    machine.execute(&lowered).unwrap();
    assert_eq!(machine.register(register), 9);
    assert!(!encode_gpr(&lowered).unwrap().bytes.is_empty());
}

#[test]
fn public_decoder_round_trips_scalar_double_and_calls() {
    let program = [
        GprInst::FpAdd {
            dst: Xmm::Xmm0,
            src: Xmm::Xmm1,
        },
        GprInst::FpCompare {
            left: Xmm::Xmm0,
            right: FpOperand::Reg(Xmm::Xmm1),
        },
        GprInst::Branch {
            condition: Condition::Equal,
            target: Label(0),
        },
        GprInst::Ret,
        GprInst::Label(Label(0)),
        GprInst::FpSub {
            dst: Xmm::Xmm0,
            src: Xmm::Xmm1,
        },
        GprInst::Ret,
    ];
    let encoded = encode_gpr(&program).unwrap();
    let decoded = decode_program(&encoded.bytes).unwrap();
    let seed = |machine: &mut Machine| {
        machine.fregs[Xmm::Xmm0.code() as usize] = 1.0f64.to_bits();
        machine.fregs[Xmm::Xmm1.code() as usize] = 2.0f64.to_bits();
    };
    let mut expected = Machine::default();
    seed(&mut expected);
    expected.execute(&program).unwrap();
    let mut actual = Machine::default();
    seed(&mut actual);
    actual.execute(&decoded).unwrap();
    assert_eq!(expected.fregs, actual.fregs);

    let call = encode_gpr(&[GprInst::Call(CallTarget::Reg(Gpr::R11)), GprInst::Ret]).unwrap();
    let decoded = decode_program(&call.bytes).unwrap();
    assert_eq!(
        decoded,
        vec![
            GprInst::Label(Label(0)),
            GprInst::Call(CallTarget::Reg(Gpr::R11)),
            GprInst::Label(Label(1)),
            GprInst::Ret,
        ]
    );
}
