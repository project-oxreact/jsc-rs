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

#[test]
fn public_callback_simulation_and_vector_round_trip() {
    use jsc_rs::air::{
        CReturn, CValue, CallArgument, CallSource, CallbackRecord, CallingConvention, VecArithOp,
        VecLogicalOp, VecOperand, plan_call, simulate_call,
    };

    let arguments = [CallArgument {
        value: CValue::Int64,
        source: CallSource::Gp(Gpr::R10),
    }];
    let sequence = plan_call(
        CallingConvention::LinuxX64SysV,
        CallTarget::Reg(Gpr::Rax),
        &arguments,
        CReturn::Value(CValue::Int64),
        &[-8],
        &[],
        &[],
        Gpr::R11,
        Xmm::Xmm15,
    )
    .unwrap();
    let mut machine = Machine::default();
    machine.set_gp(Gpr::R10, 7);
    let record = CallbackRecord {
        gp_args: vec![7],
        gp_return: vec![9],
        ..CallbackRecord::default()
    };
    let observation = simulate_call(&sequence, &mut machine, &record).unwrap();
    assert_eq!(observation.gp_args, vec![7]);
    assert_eq!(machine.register(Gpr::Rax), 9);

    let vector = [
        GprInst::VecMove {
            dst: Xmm::Xmm0,
            src: VecOperand::Reg(Xmm::Xmm1),
            aligned: false,
        },
        GprInst::VecLogical {
            op: VecLogicalOp::Xor,
            dst: Xmm::Xmm0,
            src: Xmm::Xmm2,
        },
        GprInst::VecArith {
            op: VecArithOp::AddQ,
            dst: Xmm::Xmm0,
            src: Xmm::Xmm3,
        },
        GprInst::LoadExtend {
            from: GprWidth::W8,
            to: GprWidth::W64,
            sign: true,
            dst: Gpr::Rax,
            base: Gpr::Rcx,
            disp: 0,
        },
        GprInst::Ret,
    ];
    let encoded = encode_gpr(&vector).unwrap();
    let decoded = decode_program(&encoded.bytes).unwrap();
    let seed = |machine: &mut Machine| {
        machine.vregs[Xmm::Xmm1.code() as usize] = u128::from(1_u64);
        machine.vregs[Xmm::Xmm2.code() as usize] = u128::MAX;
        machine.vregs[Xmm::Xmm3.code() as usize] = u128::from(2_u64);
        machine.set_gp(Gpr::Rcx, 0);
        machine.memory.insert(0, 0x80);
    };
    let mut expected = Machine::default();
    seed(&mut expected);
    expected.execute(&vector).unwrap();
    let mut actual = Machine::default();
    seed(&mut actual);
    actual.execute(&decoded).unwrap();
    assert_eq!(expected.vregs, actual.vregs);
    assert_eq!(expected.regs, actual.regs);
}

#[test]
fn public_lane_shift_shuffle_and_compare_surface_round_trips() {
    use jsc_rs::air::{
        CmpsdPredicate, LaneOp, LaneWidth, VecCompareKind, VecLogicalOp, VecShiftCount,
        VecShiftKind, decode_program,
    };

    let program = [
        GprInst::VecLaneArith {
            op: LaneOp::Add,
            width: LaneWidth::L32,
            dst: Xmm::Xmm0,
            src: Xmm::Xmm1,
        },
        GprInst::VecShift {
            width: LaneWidth::L32,
            kind: VecShiftKind::RightLogical,
            count: VecShiftCount::Imm(1),
            dst: Xmm::Xmm0,
        },
        GprInst::VecShuffle {
            selector: 0x1b,
            dst: Xmm::Xmm2,
            src: Xmm::Xmm0,
        },
        GprInst::VecCompare {
            width: LaneWidth::L32,
            kind: VecCompareKind::Eq,
            dst: Xmm::Xmm3,
            src: Xmm::Xmm4,
        },
        GprInst::Cmpsd {
            predicate: CmpsdPredicate::Unordered,
            dst: Xmm::Xmm5,
            src: FpOperand::Reg(Xmm::Xmm6),
        },
        GprInst::VecLogical {
            op: VecLogicalOp::Xor,
            dst: Xmm::Xmm0,
            src: Xmm::Xmm7,
        },
        GprInst::Ret,
    ];
    let encoded = encode_gpr(&program).unwrap();
    let decoded = decode_program(&encoded.bytes).unwrap();
    let seed = |machine: &mut Machine| {
        machine.vregs[Xmm::Xmm0.code() as usize] = 0xffff_ffff_0000_0001;
        machine.vregs[Xmm::Xmm1.code() as usize] = 1;
        machine.vregs[Xmm::Xmm4.code() as usize] = 0x8000_0000;
        machine.vregs[Xmm::Xmm6.code() as usize] = f64::NAN.to_bits() as u128;
        machine.vregs[Xmm::Xmm7.code() as usize] = 0x5555_5555;
    };
    let mut expected = Machine::default();
    seed(&mut expected);
    expected.execute(&program).unwrap();
    let mut actual = Machine::default();
    seed(&mut actual);
    actual.execute(&decoded).unwrap();
    assert_eq!(expected.vregs, actual.vregs);
    assert_eq!(expected.fregs, actual.fregs);
}
