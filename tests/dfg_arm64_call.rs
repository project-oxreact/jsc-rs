// SPDX-License-Identifier: BSD-3-Clause
//! Real bytecode `op_call` lowering to registered numeric callees: identity
//! checks, argument/receiver mapping and bounded nested execution.

use std::collections::BTreeMap;

use jsc_rs::bytecode::{Value, instructions};
use jsc_rs::compiler::{Script, compile};
use jsc_rs::dfg::arm64_numeric::adapter::ExitValue;
use jsc_rs::dfg::arm64_numeric::bytecode_loop::{loop_header, lower_bytecode_loop_with_calls};
use jsc_rs::dfg::arm64_numeric::call_frame::{ArgKind, CallFramePlan};
use jsc_rs::dfg::arm64_numeric::call_registry::CallRegistry;
use jsc_rs::dfg::arm64_numeric::call_registry::CalleeSpec;
use jsc_rs::dfg::arm64_numeric::call_sim::{CallBody, CallNode, CallValue, ResultOp};
use jsc_rs::dfg::arm64_numeric::exit::{Op, Position, ValueLocator};
use jsc_rs::dfg::arm64_numeric::interval::LoweredIntervalPlan;
use jsc_rs::dfg::arm64_numeric::kernel::{GuardExit, OsrEntry};
use jsc_rs::dfg::arm64_numeric::transfer::{LoopTransferPlan, TransferError};
use jsc_rs::dfg::arm64_numeric::{BailoutKind, Fpr, MachineError, RunOutcome};

const CALL_SITE: usize = 36;
const IDENTITY: u32 = 6;

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

fn program() -> Script {
    script(
        "function g(x){return x+1} function f(g,n){var s=0; for(var i=0;i<n;i++) s+=g(i); return s} f(g,5)",
    )
}

fn leaf(value: i32) -> CallNode {
    CallNode {
        plan: CallFramePlan::new(vec![ArgKind::Int32], Some(ArgKind::Int32), Vec::new(), 0)
            .unwrap(),
        args: vec![CallValue::Int32(value)],
        body: CallBody::Leaf(CallValue::Int32(value)),
    }
}

/// `g(x) = x + 1` over the registered ABI: the leaf returns 1 and the call
/// body adds it to the first argument.
fn callee() -> CallNode {
    CallNode {
        plan: CallFramePlan::new(vec![ArgKind::Int32], Some(ArgKind::Int32), Vec::new(), 0)
            .unwrap(),
        args: vec![CallValue::Int32(0)],
        body: CallBody::Call {
            callee: Box::new(leaf(1)),
            op: ResultOp::AddInt32,
        },
    }
}

fn registry() -> CallRegistry {
    let mut registry = CallRegistry::new();
    let spec = CalleeSpec::new(IDENTITY, callee()).with_callee_local(-10);
    registry.register(CALL_SITE, spec).unwrap();
    registry
}

#[test]
fn op_call_lowers_identity_arguments_and_abi() {
    let program = program();
    let block = program.function_block(1).unwrap();
    let lowered = lower_bytecode_loop_with_calls(&block, &registry()).unwrap();
    let ops: Vec<&Op> = lowered
        .program
        .blocks
        .iter()
        .flat_map(|block| block.instructions.iter())
        .collect();
    let check = ops
        .iter()
        .find(|op| matches!(op, Op::CheckCallIdentity { .. }))
        .expect("identity guard");
    match check {
        Op::CheckCallIdentity { identity, .. } => assert_eq!(*identity, IDENTITY),
        _ => unreachable!(),
    }
    let call = ops
        .iter()
        .find(|op| matches!(op, Op::CallKnown { .. }))
        .expect("known call");
    match call {
        Op::CallKnown {
            args,
            arg_kinds,
            result,
            arg_locations,
            receiver,
            ..
        } => {
            assert_eq!(args.len(), 1);
            assert_eq!(
                arg_kinds,
                &[jsc_rs::dfg::arm64_numeric::adapter::NumericKind::Int32]
            );
            assert_eq!(
                *result,
                Some(jsc_rs::dfg::arm64_numeric::adapter::NumericKind::Int32)
            );
            assert_eq!(arg_locations.len(), 1);
            assert_eq!(*receiver, None);
        }
        _ => unreachable!(),
    }
}

#[test]
fn registered_call_matches_the_interpreter() {
    let program = program();
    let expected = program
        .execute_value(10_000)
        .unwrap()
        .as_scalar()
        .unwrap()
        .as_i32()
        .unwrap();
    assert_eq!(expected, 15);

    let block = program.function_block(1).unwrap();
    let lowered = lower_bytecode_loop_with_calls(&block, &registry()).unwrap();
    let plan = LoweredIntervalPlan::compile(lowered.program).unwrap();
    let mut inputs = BTreeMap::new();
    inputs.insert(
        lowered.argument_values[&0],
        ExitValue::Int32(IDENTITY as i32),
    );
    inputs.insert(lowered.argument_values[&1], ExitValue::Int32(5));
    let mut graph = BTreeMap::new();
    graph.insert(CallRegistry::builtin(IDENTITY), callee());
    let run = plan.run_with_inputs_calls(&inputs, graph, 8).unwrap();
    for (i, ins) in plan.code.iter().enumerate() {
        eprintln!("pc {i}: {ins:?}");
    }
    for (i, b) in lowered.cfg.blocks.iter().enumerate() {
        eprintln!(
            "cfg {i}: preds={:?} succ={:?} live_in={:?} bytes={:?}",
            b.predecessors, b.successors, b.live_in, b.bytes
        );
    }
    for (i, b) in plan.program.blocks.iter().enumerate() {
        eprintln!(
            "block {i} phis={:?} ops={:?} term={:?}",
            b.phis, b.instructions, b.terminator
        );
    }
    assert_eq!(run.outcome, RunOutcome::Completed);
    assert_eq!(
        run.values.get(&plan.program.result_values[0]),
        Some(&ExitValue::Int32(expected))
    );
}

#[test]
fn unknown_call_site_and_abi_are_refused() {
    let program = program();
    let block = program.function_block(1).unwrap();
    assert!(matches!(
        lower_bytecode_loop_with_calls(&block, &CallRegistry::new()),
        Err(jsc_rs::dfg::arm64_numeric::bytecode_loop::BytecodeLoopError::UnknownCall { .. })
    ));

    let mut bad = CallRegistry::new();
    let mut node = callee();
    node.plan = CallFramePlan::new(
        vec![ArgKind::Int32, ArgKind::Int32],
        Some(ArgKind::Int32),
        Vec::new(),
        0,
    )
    .unwrap();
    node.args = vec![CallValue::Int32(0), CallValue::Int32(0)];
    bad.register(
        CALL_SITE,
        CalleeSpec::new(IDENTITY, node).with_callee_local(-10),
    )
    .unwrap();
    assert!(matches!(
        lower_bytecode_loop_with_calls(&block, &bad),
        Err(jsc_rs::dfg::arm64_numeric::bytecode_loop::BytecodeLoopError::CallAbi { .. })
    ));
}

#[test]
fn missing_graph_and_bad_identity_are_typed() {
    let program = program();
    let block = program.function_block(1).unwrap();
    let lowered = lower_bytecode_loop_with_calls(&block, &registry()).unwrap();
    let plan = LoweredIntervalPlan::compile(lowered.program.clone()).unwrap();
    let mut inputs = BTreeMap::new();
    inputs.insert(
        lowered.argument_values[&0],
        ExitValue::Int32(IDENTITY as i32),
    );
    inputs.insert(lowered.argument_values[&1], ExitValue::Int32(3));
    let error = plan.run_with_inputs(&inputs).unwrap_err();
    assert!(matches!(
        error,
        jsc_rs::dfg::arm64_numeric::interval::IntervalError::Machine(MachineError::UnknownCallee(
            _
        ))
    ));

    inputs.insert(lowered.argument_values[&0], ExitValue::Int32(99));
    let mut graph = BTreeMap::new();
    graph.insert(CallRegistry::builtin(IDENTITY), callee());
    let run = plan.run_with_inputs_calls(&inputs, graph, 8).unwrap();
    assert_eq!(run.outcome, RunOutcome::Bailed(BailoutKind::BadType));
}

#[test]
fn local_analysis_matches_shared_for_call_free_loops() {
    let program = script("function f(n){ var s=0; for(var i=0;i<n;i++) s+=i; return s } f(5)");
    let block = program.function_block(0).unwrap();
    let shared = jsc_rs::dfg::arm64_numeric::bytecode_loop::lower_bytecode_loop(&block).unwrap();
    let mut registry = CallRegistry::new();
    registry
        .register(0, CalleeSpec::new(IDENTITY, callee()))
        .unwrap();
    let local = lower_bytecode_loop_with_calls(&block, &registry).unwrap();
    assert_eq!(shared.program, local.program);
    assert_eq!(shared.block_map, local.block_map);
    assert_eq!(shared.phi_values, local.phi_values);
    assert_eq!(shared.argument_values, local.argument_values);
}

#[test]
fn call_plan_encodes_decodes_and_disassembles() {
    let program = program();
    let block = program.function_block(1).unwrap();
    let lowered = lower_bytecode_loop_with_calls(&block, &registry()).unwrap();
    let plan = LoweredIntervalPlan::compile(lowered.program).unwrap();
    assert_eq!(
        plan.code
            .iter()
            .filter(|instruction| matches!(
                instruction,
                jsc_rs::dfg::arm64_numeric::Instruction::Call { .. }
            ))
            .count(),
        1
    );
    let encoded = plan.encode().unwrap();
    let decoded = jsc_rs::dfg::arm64_numeric::encode::decode(&encoded.words).unwrap();
    assert_eq!(decoded.len(), encoded.words.len());
    let asm = jsc_rs::dfg::arm64_numeric::apple_assembly(&plan.code);
    assert!(asm.iter().any(|line| line.contains("bl ")));
    assert!(asm.iter().any(|line| line.contains("cmp ")));
}

fn two_call_loops() -> Script {
    script(
        "function g(x){return x+1} \
         function f(g,n){var s=0; \
         for(var i=0;i<n;i++) s+=g(i); \
         for(var j=0;j<n;j++) s+=g(j); \
         return s} f(g,3)",
    )
}

fn registry_for(block: jsc_rs::compiler::BlockView<'_>, node: CallNode) -> CallRegistry {
    let mut registry = CallRegistry::new();
    for item in instructions(&block.bytecode().bytes) {
        let inst = item.unwrap();
        if inst.opcode().name != "op_call" {
            continue;
        }
        let raw = match inst.operands().nth(1).unwrap().value {
            Value::Register(raw) => raw,
            _ => panic!("callee register"),
        };
        registry
            .register(
                inst.offset(),
                CalleeSpec::new(IDENTITY, node.clone()).with_callee_local(raw),
            )
            .unwrap();
    }
    registry
}

#[test]
fn osr_at_a_call_loop_header_uses_the_nested_graph() {
    let program = program();
    let block = program.function_block(1).unwrap();
    let lowered = lower_bytecode_loop_with_calls(&block, &registry()).unwrap();
    let plan = LoweredIntervalPlan::compile(lowered.program.clone()).unwrap();
    let header = loop_header(&lowered).unwrap();
    let entry_pc = plan
        .code
        .iter()
        .position(|instruction| {
            matches!(instruction, jsc_rs::dfg::arm64_numeric::Instruction::Label(id) if *id == header)
        })
        .unwrap();
    let position = Position {
        block: header,
        index: 0,
    };
    let mut imports = BTreeMap::new();
    let mut live: Vec<_> = plan.liveness.live_in[header as usize]
        .iter()
        .copied()
        .collect();
    live.extend(
        plan.program.blocks[header as usize]
            .phis
            .iter()
            .map(|phi| phi.dst),
    );
    for value in live {
        let location = plan
            .allocation
            .location_at(value, position)
            .expect("header home");
        let initial = if value == lowered.argument_values[&0] {
            IDENTITY as i32
        } else if value == lowered.argument_values[&1] {
            5
        } else if let Some(Op::Const32 { value, .. }) = plan
            .program
            .blocks
            .iter()
            .flat_map(|block| &block.instructions)
            .find(|op| op.defs().contains(&value))
        {
            *value as i32
        } else {
            0
        };
        imports.insert(value, (location, ExitValue::Int32(initial)));
    }
    let entry = OsrEntry {
        header,
        entry_pc,
        code: plan.code.clone(),
        moves: Vec::new(),
        imports,
        plan: plan.clone(),
        limit_exit: GuardExit {
            emitted_pc: 0,
            bytecode_pc: 0,
            kind: BailoutKind::BadType,
            expected: ArgKind::Int32,
            actual: None,
            input: None,
            live: Vec::new(),
            note: "test osr",
        },
    };
    let mut graph = BTreeMap::new();
    graph.insert(CallRegistry::builtin(IDENTITY), callee());
    let run = entry.run_budget_with_calls(4096, graph.clone(), 8).unwrap();
    let mut inputs = BTreeMap::new();
    inputs.insert(
        lowered.argument_values[&0],
        ExitValue::Int32(IDENTITY as i32),
    );
    inputs.insert(lowered.argument_values[&1], ExitValue::Int32(5));
    let cold = plan.run_with_inputs_calls(&inputs, graph, 8).unwrap();
    assert_eq!(
        run.values.get(&plan.program.result_values[0]),
        cold.values.get(&plan.program.result_values[0])
    );
}

#[test]
fn transfer_across_call_loops_matches_the_interpreter() {
    let program = two_call_loops();
    let block = program.function_block(1).unwrap();
    let registry = registry_for(block, callee());
    let lowered = lower_bytecode_loop_with_calls(&block, &registry).unwrap();
    let mut args = BTreeMap::new();
    args.insert(lowered.argument_values[&0], IDENTITY as i32);
    args.insert(lowered.argument_values[&1], 3);
    let transfer = LoopTransferPlan::from_script_at(&program, 1, &registry).unwrap();
    assert_eq!(transfer.stages.len(), 2);
    let expected = program
        .execute_value(10_000)
        .unwrap()
        .as_scalar()
        .unwrap()
        .as_i32()
        .unwrap();
    assert_eq!(expected, 12);
    let mut graph = BTreeMap::new();
    graph.insert(CallRegistry::builtin(IDENTITY), callee());
    let run = transfer
        .run_loop_arguments_with_calls(&args, &[512, 512], &graph, 8)
        .unwrap();
    assert_eq!(run.result, ExitValue::Int32(expected));
    let again = transfer
        .run_loop_arguments_with_calls(&args, &[512, 512], &graph, 8)
        .unwrap();
    assert_eq!(run.result, again.result);
    assert_eq!(run.steps, again.steps);
}

#[test]
fn call_loop_exception_and_budget_are_typed_without_replay() {
    let program = two_call_loops();
    let block = program.function_block(1).unwrap();
    let registry = registry_for(block, callee());
    let lowered = lower_bytecode_loop_with_calls(&block, &registry).unwrap();
    let mut args = BTreeMap::new();
    args.insert(lowered.argument_values[&0], IDENTITY as i32);
    args.insert(lowered.argument_values[&1], 3);
    let transfer = LoopTransferPlan::from_script_at(&program, 1, &registry).unwrap();
    let mut throwing = BTreeMap::new();
    let mut node = callee();
    if let CallBody::Call { callee: child, .. } = &mut node.body {
        child.body = CallBody::Throw;
    }
    throwing.insert(CallRegistry::builtin(IDENTITY), node);
    let error = transfer
        .run_loop_arguments_with_calls(&args, &[512, 512], &throwing, 8)
        .unwrap_err();
    match error {
        TransferError::CallException(Some(caller)) => {
            assert_eq!(
                caller.outcome,
                jsc_rs::dfg::arm64_numeric::call_sim::CallOutcome::Exception
            );
            let child = caller.child.as_ref().expect("child reconstruction");
            assert_eq!(
                child.outcome,
                jsc_rs::dfg::arm64_numeric::call_sim::CallOutcome::Exception
            );
        }
        other => panic!("expected caller/child reconstruction, got {other:?}"),
    }
    // A fresh run with an exhausted budget is typed and does not report a
    // partially completed result from the failed run.
    let mut good = BTreeMap::new();
    good.insert(CallRegistry::builtin(IDENTITY), callee());
    let error = transfer
        .run_loop_arguments_with_calls(&args, &[1, 1], &good, 8)
        .unwrap_err();
    assert!(matches!(
        error,
        TransferError::Machine(MachineError::StepLimit { .. })
    ));
}

#[test]
fn osr_rejects_a_wrong_header_map_before_resuming() {
    let program = program();
    let block = program.function_block(1).unwrap();
    let lowered = lower_bytecode_loop_with_calls(&block, &registry()).unwrap();
    let plan = LoweredIntervalPlan::compile(lowered.program.clone()).unwrap();
    let header = loop_header(&lowered).unwrap();
    let entry_pc = plan
        .code
        .iter()
        .position(|instruction| {
            matches!(instruction, jsc_rs::dfg::arm64_numeric::Instruction::Label(id) if *id == header)
        })
        .unwrap();
    let mut imports = BTreeMap::new();
    imports.insert(
        lowered.argument_values[&0],
        (
            jsc_rs::dfg::arm64_numeric::adapter::Location::Fpr(Fpr(0)),
            ExitValue::Int32(IDENTITY as i32),
        ),
    );
    let entry = OsrEntry {
        header,
        entry_pc,
        code: plan.code.clone(),
        moves: Vec::new(),
        imports,
        plan,
        limit_exit: GuardExit {
            emitted_pc: 0,
            bytecode_pc: 0,
            kind: BailoutKind::BadType,
            expected: ArgKind::Int32,
            actual: None,
            input: None,
            live: Vec::new(),
            note: "bad map",
        },
    };
    assert!(matches!(
        entry.run_budget(64),
        Err(jsc_rs::dfg::arm64_numeric::kernel::LoopKernelError::LocationKind { .. })
    ));
}

#[test]
fn edited_call_abi_is_refused_before_emission() {
    let program = program();
    let block = program.function_block(1).unwrap();
    let mut lowered = lower_bytecode_loop_with_calls(&block, &registry()).unwrap();
    for block in &mut lowered.program.blocks {
        for op in &mut block.instructions {
            if let Op::CallKnown { arg_locations, .. } = op {
                arg_locations[0] = jsc_rs::dfg::arm64_numeric::adapter::Location::Fpr(Fpr(0));
            }
        }
    }
    assert!(LoweredIntervalPlan::compile(lowered.program).is_err());
}

#[test]
#[ignore = "timing only; run with --ignored --nocapture"]
fn repeated_call_loop_timing() {
    use std::hint::black_box;
    use std::time::Instant;

    let program = program();
    let block = program.function_block(1).unwrap();
    let lowered = lower_bytecode_loop_with_calls(&block, &registry()).unwrap();
    let plan = LoweredIntervalPlan::compile(lowered.program).unwrap();
    let mut inputs = BTreeMap::new();
    inputs.insert(
        lowered.argument_values[&0],
        ExitValue::Int32(IDENTITY as i32),
    );
    inputs.insert(lowered.argument_values[&1], ExitValue::Int32(20));
    let mut graph = BTreeMap::new();
    graph.insert(CallRegistry::builtin(IDENTITY), callee());
    const ROUNDS: usize = 2_000;
    let start = Instant::now();
    for _ in 0..ROUNDS {
        black_box(
            plan.run_with_inputs_calls(&inputs, graph.clone(), 8)
                .unwrap(),
        );
    }
    eprintln!(
        "arm64 call loop compile {} instructions, execute {:.1} ns/op",
        plan.code.len(),
        start.elapsed().as_nanos() as f64 / ROUNDS as f64
    );
}
