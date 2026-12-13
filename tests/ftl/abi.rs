// SPDX-License-Identifier: BSD-3-Clause
use super::*;
use jsc_rs::{
    b3::{CheckedFold, Folded},
    baseline::VirtualRegister as Vr,
    interpreter::RuntimeValue,
    values::ValueBits,
};

fn int(x: i32) -> RuntimeValue {
    RuntimeValue::Scalar(ValueBits::from_i32(x))
}
#[test]
fn entry_never_coerces_rejected_arguments() {
    let code = flow("return a+b");
    let stop = AtomicBool::new(false);
    let mut budget = ftl::Budget::new(100, &stop);
    for bad in [
        RuntimeValue::Scalar(ValueBits::from_bool(true)),
        RuntimeValue::Scalar(ValueBits::from_number(-0.0).unwrap()),
        RuntimeValue::String(vec![49].into()),
    ] {
        assert_eq!(
            code.enter(&[int(3), bad], &mut budget),
            Err(Fault::ArgumentType(1))
        );
    }
    assert_eq!(budget.remaining(), 94);
    assert_eq!(
        code.enter(&[int(3), int(5)], &mut budget),
        Ok(Execution::Return(Scalar::Int32(8)))
    );
    let code = flow("return a<b");
    let Execution::Return(value) = code.enter(&[int(-2), int(1)], &mut budget).unwrap() else {
        unreachable!()
    };
    assert_eq!(value.boxed().as_bool(), Some(true));
}

#[test]
fn reconstruct_boxed_registers_at_the_exact_bytecode() {
    let script = graph("function f(a,b){let x=a<b;let y=a+1;return y*b}");
    let view = script.function_block(0).unwrap();
    let code = ftl::lower_block(view).unwrap();
    let stop = AtomicBool::new(false);
    let Execution::Exit(exit) = code
        .enter(&[int(1), int(i32::MAX)], &mut ftl::Budget::new(100, &stop))
        .unwrap()
    else {
        unreachable!()
    };
    let op =
        jsc_rs::bytecode::decode_at(&view.bytecode().bytes, exit.site().origin.offset).unwrap();
    assert_eq!(op.opcode().name, "op_mul");
    let regs: Vec<_> = op
        .operands()
        .filter_map(|o| match o.value {
            jsc_rs::bytecode::Value::Register(r) => Vr::from_offset(r),
            _ => None,
        })
        .collect();
    assert_eq!(exit.register(regs[1]).unwrap().as_i32(), Some(2));
    assert_eq!(exit.register(regs[2]).unwrap().as_i32(), Some(i32::MAX));
    assert!((0..view.locals()).any(|i| {
        exit.register(Vr::Local(i as u32))
            .and_then(ValueBits::as_bool)
            == Some(true)
    }));
    assert!(exit.register(Vr::Argument(5)).is_none());
    assert!(exit.register(Vr::Local(u32::MAX)).is_none());
    assert!(exit.register(Vr::Constant(0)).is_none());
}

#[test]
fn frozen_arithmetic_agrees_with_b3_procedure_folds() {
    // Reuse a compiled frame's profile table for a two-constant op_add.
    use jsc_rs::{
        bytecode::{FIRST_CONSTANT_REGISTER as BASE, Value::*},
        compiler::BlockView,
        emitter::Emitter,
    };
    let script = graph("function f(a,b){return a+b}");
    let profiles = script.function_block(0).unwrap().arithmetic_profiles();
    let mut e = Emitter::new();
    e.emit(
        161,
        &[
            Register(-1),
            Register(BASE),
            Register(BASE + 1),
            Unsigned(0),
            OperandTypes {
                first: 0x7e,
                second: 0x7e,
            },
        ],
    )
    .unwrap();
    e.emit(107, &[Register(-1)]).unwrap();
    let bytecode = e.finish().unwrap();
    for x in [1, i32::MAX] {
        let constants = [int(x), int(1)];
        let view = BlockView::new(&bytecode, &constants, 1, 0, profiles);
        let g = dfg::build_graph(&view).unwrap();
        let code = ftl::lower(&g, &constants).unwrap();
        let fold = code
            .procedure()
            .fold_checked(code.exits()[0].value)
            .unwrap();
        match check(&code, &[]) {
            Outcome::Return(Scalar::Int32(n)) => {
                assert_eq!(fold, CheckedFold::Value(Folded::I32(n)))
            }
            Outcome::Exit {
                reason: Reason::Overflow,
                ..
            } => assert_eq!(fold, CheckedFold::Overflow),
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn boolean_signatures_survive_control_flow_and_recovery() {
    let script = graph("function f(a,b){if(a)return b+1;return b}");
    let view = script.function_block(0).unwrap();
    let stop = AtomicBool::new(false);
    let code = ftl::prepare_typed_block(view, &[Rep::Boolean, Rep::Int32], &stop)
        .unwrap()
        .emit(&stop)
        .unwrap();
    assert_eq!(check(&code, &[0, 9]), Outcome::Return(Scalar::Int32(9)));
    assert_eq!(code.eval_dfg(&[2, 9], 100), Err(Fault::ArgumentType(0)));
    assert_eq!(code.eval_b3(&[2, 9], 100), Err(Fault::ArgumentType(0)));
    let mut budget = ftl::Budget::new(200, &stop);
    assert_eq!(
        code.enter(&[int(1), int(5)], &mut budget),
        Err(Fault::ArgumentType(0))
    );
    let Execution::Exit(exit) = code
        .enter(
            &[
                RuntimeValue::Scalar(ValueBits::from_bool(true)),
                int(i32::MAX),
            ],
            &mut budget,
        )
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(
        exit.register(Vr::Argument(6)),
        Some(ValueBits::from_bool(true))
    );
    assert_eq!(exit.argument(1), Some(Scalar::Int32(i32::MAX)));
    assert!(matches!(
        ftl::prepare_typed_block(view, &[Rep::Boolean, Rep::Boolean], &stop),
        Err(Error::Representation(_))
    ));
    assert!(matches!(
        ftl::prepare_typed_block(view, &[Rep::Void, Rep::Int32], &stop),
        Err(Error::Signature)
    ));
}
