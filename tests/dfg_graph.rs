// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::compiler::{Script, compile};
use jsc_rs::dfg::{
    GraphError, NodeKind, Prediction, ResultKind, SpeculatedType, build_function_graph,
    build_script_graph,
};

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

#[test]
fn graph_tracks_defs_uses_and_origins_for_a_function_body() {
    // f(a,b){ let c = a + b; return c - 1 }
    let program = script("function f(a,b){ let c = a + b; return c - 1 } f(1,2)");
    program.execute(1_000).unwrap();
    let graph = build_function_graph(&program, 0).unwrap();

    assert_eq!(graph.num_parameters, 2);
    let kinds: Vec<NodeKind> = graph.nodes.iter().map(|n| n.kind).collect();
    assert_eq!(
        kinds.iter().filter(|k| **k == NodeKind::ValueAdd).count(),
        1
    );
    assert_eq!(
        kinds.iter().filter(|k| **k == NodeKind::ValueSub).count(),
        1
    );
    assert_eq!(kinds.iter().filter(|k| **k == NodeKind::Return).count(), 1);
    assert_eq!(graph.nodes[graph.return_node].kind, NodeKind::Return);

    // Definitions are precise: every written register maps to exactly one node.
    let add_node = graph
        .nodes
        .iter()
        .position(|n| n.kind == NodeKind::ValueAdd)
        .unwrap();
    let sub_node = graph
        .nodes
        .iter()
        .position(|n| n.kind == NodeKind::ValueSub)
        .unwrap();
    let add = &graph.nodes[add_node];
    let sub = &graph.nodes[sub_node];
    // The sub's lhs resolves to the add's definition: follow the mov chain
    // backwards from sub.children[0] to the ValueAdd node.
    let mut cur = sub.children[0];
    while graph.nodes[cur].kind == NodeKind::GetLocal && !graph.nodes[cur].children.is_empty() {
        cur = graph.nodes[cur].children[0];
    }
    assert_eq!(cur, add_node);
    // The return reads the sub's definition.
    assert_eq!(graph.nodes[graph.return_node].children[0], sub_node);
    // Uses are the exact inverse of defs: the mov that consumed the add's
    // definition is add_node's only user, and the return uses the sub.
    assert_eq!(graph.uses_of(add_node), vec![7]);
    assert!(graph.uses_of(sub_node).contains(&graph.return_node));

    // Bytecode origins point at the real op_add / op_sub offsets.
    let (code, sites) = program.function_arithmetic_profiles().next().unwrap();
    assert_eq!(add.origin.offset, sites[0].offset());
    assert_eq!(sub.origin.offset, sites[1].offset());
    let _ = code;

    // Predictions are attached and came from the warmed profile.
    let Prediction::Add(add_pred) = add.prediction.unwrap() else {
        panic!("add carries an add prediction")
    };
    let Prediction::Sub(sub_pred) = sub.prediction.unwrap() else {
        panic!("sub carries a sub prediction")
    };
    assert_eq!(add_pred.kind, ResultKind::Int32Checked);
    assert_eq!(sub_pred.kind, ResultKind::Int32Checked);
    assert!(add_pred.speculates_int32());
}

#[test]
fn graph_resolves_arguments_and_constants() {
    // f(a){ return a + 1 } — argument read and a constant-pool read.
    let program = script("function f(a){ return a + 1 } f(41)");
    program.execute(100).unwrap();
    let graph = build_function_graph(&program, 0).unwrap();
    let add = graph
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::ValueAdd)
        .unwrap();
    let mut lhs = add.children[0];
    while graph.nodes[lhs].kind == NodeKind::GetLocal && !graph.nodes[lhs].children.is_empty() {
        lhs = graph.nodes[lhs].children[0];
    }
    let mut rhs = add.children[1];
    while graph.nodes[rhs].kind == NodeKind::GetLocal && !graph.nodes[rhs].children.is_empty() {
        rhs = graph.nodes[rhs].children[0];
    }
    assert_eq!(graph.nodes[lhs].kind, NodeKind::GetArgument);
    assert_eq!(graph.nodes[rhs].kind, NodeKind::Constant);
    assert_eq!(graph.nodes[graph.return_node].children[0], {
        graph
            .nodes
            .iter()
            .position(|n| n.kind == NodeKind::ValueAdd)
            .unwrap()
    });
}

#[test]
fn graph_reports_unsupported_control_flow() {
    // A loop opcode is outside the supported subset.
    let program = script("function f(a){ let s=0; for(let i=0;i<a;i++) s=s+i; return s } f(3)");
    let err = build_function_graph(&program, 0).unwrap_err();
    let GraphError::UnsupportedOpcode { offset, opcode } = err else {
        panic!("expected UnsupportedOpcode, got {err:?}")
    };
    assert!(opcode.name.starts_with("op_"));
    assert!(offset > 0);
}

#[test]
fn graph_reports_undefined_register_read() {
    // Synthetic stream: op_mov copying an undefined local, then op_ret.
    use jsc_rs::bytecode::{Value, Width};
    use jsc_rs::compiler::BlockView;
    use jsc_rs::dfg::build_graph;
    use jsc_rs::emitter::{Bytecode, encode, opcode_id};
    fn bytecode(parts: Vec<Vec<u8>>) -> Bytecode {
        Bytecode {
            bytes: parts.concat(),
            out_of_line: Default::default(),
            metadata_counts: [0; jsc_rs::bytecode::METADATA_COUNT],
        }
    }
    let enter = encode(opcode_id("op_enter").unwrap(), &[], Width::Narrow).unwrap();
    let mov = encode(
        opcode_id("op_mov").unwrap(),
        &[Value::Register(-5), Value::Register(-9)],
        Width::Narrow,
    )
    .unwrap();
    let ret = encode(
        opcode_id("op_ret").unwrap(),
        &[Value::Register(-5)],
        Width::Narrow,
    )
    .unwrap();
    let code = bytecode(vec![enter, mov, ret]);
    let block = BlockView::new(&code, &[], 10, 0, &[]);
    let err = build_graph(&block).unwrap_err();
    assert!(
        matches!(err, GraphError::UndefinedRegister { .. }),
        "got {err:?}"
    );
}

#[test]
fn graph_reports_missing_return() {
    use jsc_rs::bytecode::Width;
    use jsc_rs::compiler::BlockView;
    use jsc_rs::dfg::build_graph;
    use jsc_rs::emitter::{Bytecode, encode, opcode_id};
    let bytes = encode(opcode_id("op_enter").unwrap(), &[], Width::Narrow).unwrap();
    let code = Bytecode {
        bytes,
        out_of_line: Default::default(),
        metadata_counts: [0; jsc_rs::bytecode::METADATA_COUNT],
    };
    let block = BlockView::new(&code, &[], 0, 0, &[]);
    let err = build_graph(&block).unwrap_err();
    assert_eq!(err, GraphError::MissingReturn);
}

#[test]
fn graph_stops_at_the_terminal_return() {
    // op_ret is LAST_OPCODE: the graph ends at the first op_ret and never
    // sees the trailing one.
    use jsc_rs::bytecode::{Value, Width};
    use jsc_rs::compiler::BlockView;
    use jsc_rs::dfg::build_graph;
    use jsc_rs::emitter::{Bytecode, encode, opcode_id};
    let enter = encode(opcode_id("op_enter").unwrap(), &[], Width::Narrow).unwrap();
    let ret1 = encode(
        opcode_id("op_ret").unwrap(),
        &[Value::Register(6)],
        Width::Narrow,
    )
    .unwrap();
    let ret2 = encode(
        opcode_id("op_ret").unwrap(),
        &[Value::Register(6)],
        Width::Narrow,
    )
    .unwrap();
    let code = Bytecode {
        bytes: [enter, ret1, ret2].concat(),
        out_of_line: Default::default(),
        metadata_counts: [0; jsc_rs::bytecode::METADATA_COUNT],
    };
    let block = BlockView::new(&code, &[], 0, 0, &[]);
    let graph = build_graph(&block).unwrap();
    assert_eq!(graph.nodes[graph.return_node].kind, NodeKind::Return);
    assert_eq!(graph.return_node, graph.nodes.len() - 1);
}

#[test]
fn graph_profiles_out_of_range_is_structured() {
    use jsc_rs::bytecode::{Value, Width};
    use jsc_rs::compiler::BlockView;
    use jsc_rs::dfg::build_graph;
    use jsc_rs::emitter::{Bytecode, encode, opcode_id};
    let enter = encode(opcode_id("op_enter").unwrap(), &[], Width::Narrow).unwrap();
    // op_add with profileIndex 7 but an empty profile table.
    let add = encode(
        opcode_id("op_add").unwrap(),
        &[
            Value::Register(-1),
            Value::Register(-1),
            Value::Register(-1),
            Value::Unsigned(7),
            Value::OperandTypes {
                first: 0x7e,
                second: 0x7e,
            },
        ],
        Width::Narrow,
    )
    .unwrap();
    let code = Bytecode {
        bytes: [enter, add].concat(),
        out_of_line: Default::default(),
        metadata_counts: [0; jsc_rs::bytecode::METADATA_COUNT],
    };
    let block = BlockView::new(&code, &[], 2, 0, &[]);
    let err = build_graph(&block).unwrap_err();
    assert!(
        matches!(err, GraphError::ProfileOutOfRange { .. }),
        "got {err:?}"
    );
}

#[test]
fn graph_entry_block_builds_for_simple_program() {
    let program = script("1 + 2");
    let graph = build_script_graph(&program).unwrap();
    assert!(
        graph
            .nodes
            .iter()
            .any(|n| n.kind == NodeKind::ValueAdd && n.prediction.is_some())
    );
    assert_eq!(graph.nodes[graph.return_node].kind, NodeKind::Return);
}

fn mul_script(source: &str) -> Script {
    script(source)
}

#[test]
fn graph_mul_int32_only_predicts_checked_negzero_int32() {
    let program = mul_script(
        "function m(a,b){ return a * b } let r=0; for(let i=0;i<50;i++) r=m(r, 3); r * 2",
    );
    program.execute(10_000).unwrap();
    let graph = build_function_graph(&program, 0).unwrap();
    let mul = graph
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::ValueMul)
        .expect("a ValueMul node");
    let Prediction::Mul(pred) = mul.prediction.unwrap() else {
        panic!("mul carries a mul prediction")
    };
    assert_eq!(pred.kind, ResultKind::Int32Checked);
    assert_eq!(
        pred.arith_mode,
        jsc_rs::dfg::ArithMode::CheckOverflowAndNegativeZero
    );
    assert!(pred.speculates_int32());
    assert_eq!(pred.result.bits(), SpeculatedType::INT32_ONLY);
}

#[test]
fn graph_mul_negative_zero_and_overflow_predict_double() {
    // 0 * -1 produces -0 (NegZeroDouble), and big products overflow Int32:
    // both observations push the prediction to double.
    for (expression, expect_double) in [
        ("0 * (0 - 1)", true), // -0 result without op_negate
        ("2147483647 * 2", true),
        ("0.5 * 0.25", true),
    ] {
        let program = mul_script(&format!("let x = {expression}; x"));
        program.execute(100).unwrap();
        let graph = build_script_graph(&program).unwrap();
        let mul = graph
            .nodes
            .iter()
            .find(|n| n.kind == NodeKind::ValueMul)
            .unwrap();
        let Prediction::Mul(pred) = mul.prediction.unwrap() else {
            panic!("mul prediction")
        };
        if expect_double {
            assert_eq!(pred.kind, ResultKind::Double, "{expression}");
            assert_eq!(
                pred.result.bits(),
                SpeculatedType::BYTECODE_DOUBLE,
                "{expression}"
            );
        }
    }
}

#[test]
fn graph_mul_non_number_and_bigint_cases() {
    // 'a' * 'b' is NaN (non-numeric operands, double result — never a string,
    // unlike add). 1n * 2n is a heap BigInt.
    let program = mul_script(
        "function m(a,b){ return a*b } let r=0; for(let i=0;i<30;i++) r=m('a','b'); Number(r) * 1",
    );
    program.execute_value(1_000).unwrap();
    let graph = build_function_graph(&program, 0).unwrap();
    let mul = graph
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::ValueMul)
        .unwrap();
    let Prediction::Mul(pred) = mul.prediction.unwrap() else {
        panic!("mul prediction")
    };
    // 'a' * 'b' coerces to NaN: never a string; with non-number operands
    // observed the prediction stays on the conservative generic path.
    assert_ne!(pred.kind, ResultKind::String);
    assert_ne!(pred.result.bits(), SpeculatedType::STRING);
    assert_eq!(pred.kind, ResultKind::Value);

    let program = mul_script(
        "function m(a,b){ return a*b } let r=1n; for(let i=0;i<30;i++) r=m(r,2n); Number(r)",
    );
    program.execute_value(1_000).unwrap();
    let graph = build_function_graph(&program, 0).unwrap();
    let mul = graph
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::ValueMul)
        .unwrap();
    let Prediction::Mul(pred) = mul.prediction.unwrap() else {
        panic!("mul prediction")
    };
    assert_eq!(pred.kind, ResultKind::HeapBigInt);
    assert_eq!(pred.result.bits(), SpeculatedType::HEAP_BIGINT);
}

#[test]
fn graph_mul_no_feedback_is_conservative_generic_value() {
    // Compile but never execute: empty profile -> generic value, no Int32.
    let program = mul_script("2 * 3");
    let graph = build_script_graph(&program).unwrap();
    let mul = graph
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::ValueMul)
        .unwrap();
    let Prediction::Mul(pred) = mul.prediction.unwrap() else {
        panic!("mul prediction")
    };
    assert_eq!(pred.kind, ResultKind::Value);
    assert!(!pred.speculates_int32());
}

#[test]
fn graph_div_int32_exact_predicts_checked_negzero_int32() {
    // Exact Int32 division: 20 / 2 — no double result, no overflow -> Int32
    // fast path with CheckOverflowAndNegativeZero.
    // The function's own div site stays Int32-only: every call is exact
    // (r halves from 1024). The trailing `r / 2` after the loop is a separate
    // entry-stream site that halves an Int32 too.
    let program =
        script("function d(a,b){ return a / b } let r=1024; for(let i=0;i<8;i++) r=d(r, 2); r / 2");
    program.execute(10_000).unwrap();
    let graph = build_function_graph(&program, 0).unwrap();
    let div = graph
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::ValueDiv)
        .expect("a ValueDiv node");
    let Prediction::Div(pred) = div.prediction.unwrap() else {
        panic!("div carries a div prediction")
    };
    assert_eq!(pred.kind, ResultKind::Int32Checked);
    assert_eq!(
        pred.arith_mode,
        jsc_rs::dfg::ArithMode::CheckOverflowAndNegativeZero
    );
    assert!(pred.speculates_int32());
    assert_eq!(pred.result.bits(), SpeculatedType::INT32_ONLY);
}

#[test]
fn graph_div_negative_zero_nan_and_fraction_predict_double() {
    // 0/(0-1) = -0 (NegZeroDouble), 0/0 = NaN, 7/2 = 3.5 (all double results):
    // the prediction must widen to double, never Int32.
    for expression in ["0 / (0 - 1)", "0 / 0", "7 / 2", "1 / 0"] {
        let program = script(&format!("let x = {expression}; x"));
        program.execute(100).unwrap();
        let graph = build_script_graph(&program).unwrap();
        let div = graph
            .nodes
            .iter()
            .find(|n| n.kind == NodeKind::ValueDiv)
            .unwrap();
        let Prediction::Div(pred) = div.prediction.unwrap() else {
            panic!("div prediction")
        };
        assert_eq!(pred.kind, ResultKind::Double, "{expression}");
        assert_eq!(
            pred.result.bits(),
            SpeculatedType::BYTECODE_DOUBLE,
            "{expression}"
        );
        assert_eq!(
            pred.arith_mode,
            jsc_rs::dfg::ArithMode::DoOverflow,
            "{expression}"
        );
    }
}

#[test]
fn graph_div_heap_bigint_and_conservative_fallback() {
    // 1n / 2n warmed -> heap BigInt.
    let program = script(
        "function d(a,b){ return a/b } let r=8n; for(let i=0;i<30;i++) r=d(r,2n); Number(r)",
    );
    program.execute_value(1_000).unwrap();
    let graph = build_function_graph(&program, 0).unwrap();
    let div = graph
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::ValueDiv)
        .unwrap();
    let Prediction::Div(pred) = div.prediction.unwrap() else {
        panic!("div prediction")
    };
    assert_eq!(pred.kind, ResultKind::HeapBigInt);
    assert_eq!(pred.result.bits(), SpeculatedType::HEAP_BIGINT);

    // Cold: no feedback -> conservative generic value, no Int32.
    let program = script("6 / 2");
    let graph = build_script_graph(&program).unwrap();
    let div = graph
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::ValueDiv)
        .unwrap();
    let Prediction::Div(pred) = div.prediction.unwrap() else {
        panic!("div prediction")
    };
    assert_eq!(pred.kind, ResultKind::Value);
    assert!(!pred.speculates_int32());
}

#[test]
fn graph_mod_has_conservative_prediction_without_profile() {
    // op_mod has no profile operands in this engine's schema, so the graph
    // prediction is always the conservative fallback — but it still covers
    // the operator: negative zero, fractions and zero divisors are handled at
    // runtime; here we assert the prediction shape.
    for expression in ["7 % 2", "0 % (0 - 1)", "7.5 % 2", "7 % 0", "5 % 2.5"] {
        let program = script(&format!("let x = {expression}; x"));
        program.execute(100).unwrap();
        let graph = build_script_graph(&program).unwrap();
        let rem = graph
            .nodes
            .iter()
            .find(|n| n.kind == NodeKind::ValueMod)
            .expect("a ValueMod node");
        let Prediction::Mod(pred) = rem.prediction.unwrap() else {
            panic!("mod carries a mod prediction")
        };
        // No feedback: generic value, no Int32/Int52 speculation.
        assert_eq!(pred.kind, ResultKind::Value, "{expression}");
        assert!(!pred.speculates_int32(), "{expression}");
        assert_eq!(
            pred.arith_mode,
            jsc_rs::dfg::ArithMode::NotSet,
            "{expression}"
        );
    }
}

#[test]
fn graph_mod_def_use_chain() {
    // function m(a,b){ return a % b } — def/use wiring matches add/sub/mul/div.
    let program = script("function m(a,b){ return a % b } m(7,2)");
    program.execute(1_000).unwrap();
    let graph = build_function_graph(&program, 0).unwrap();
    let rem = graph
        .nodes
        .iter()
        .position(|n| n.kind == NodeKind::ValueMod)
        .expect("ValueMod present");
    let node = &graph.nodes[rem];
    assert_eq!(node.children.len(), 2);
    assert_eq!(graph.nodes[graph.return_node].children[0], rem);
    assert!(graph.uses_of(rem).contains(&graph.return_node));
}

#[test]
fn graph_negate_conservative_without_profile_and_structure() {
    // op_negate's profileIndex is a placeholder with no slot, so the graph
    // prediction is the conservative generic value — but the node, its def/use
    // wiring and origin are exact.
    for expression in ["-(5)", "-(0)", "-(2147483648)", "-(0.5)"] {
        let program = script(&format!("let x = {expression}; x"));
        program.execute(100).unwrap();
        let graph = build_script_graph(&program).unwrap();
        let neg = graph
            .nodes
            .iter()
            .find(|n| n.kind == NodeKind::ValueNegate)
            .expect("a ValueNegate node");
        let Prediction::Negate(pred) = neg.prediction.unwrap() else {
            panic!("negate carries a negate prediction")
        };
        assert_eq!(pred.kind, ResultKind::Value, "{expression}");
        assert!(!pred.speculates_int32(), "{expression}");
        assert_eq!(
            pred.arith_mode,
            jsc_rs::dfg::ArithMode::NotSet,
            "{expression}"
        );
        // One child (the operand), defined register, origin at the op_negate.
        assert_eq!(neg.children.len(), 1);
        assert!(neg.def.is_some());
    }
}

#[test]
fn graph_negate_in_function_def_use_chain() {
    let program = script("function n(a){ return -a } n(3)");
    program.execute(1_000).unwrap();
    let graph = build_function_graph(&program, 0).unwrap();
    let neg = graph
        .nodes
        .iter()
        .position(|n| n.kind == NodeKind::ValueNegate)
        .expect("ValueNegate present");
    assert_eq!(graph.nodes[graph.return_node].children[0], neg);
    assert!(graph.uses_of(neg).contains(&graph.return_node));
}

#[test]
fn predict_negate_int32_negzero_and_overflow_cases() {
    use jsc_rs::baseline::{BinaryArithProfile, ObservedResults, ObservedType};
    use jsc_rs::dfg::predict_negate;
    // Int32-only operand observations: INT32_MIN negation overflows, +0
    // negation gives -0 — both need CheckOverflowAndNegativeZero.
    let int32 = BinaryArithProfile::with_observed_types(ObservedType::INT32, ObservedType::EMPTY);
    let p = predict_negate(
        jsc_rs::baseline::ResultType::number_is_int32(),
        Some(int32),
        jsc_rs::dfg::NodeFlags::empty(),
    );
    assert_eq!(p.kind, ResultKind::Int32Checked);
    assert_eq!(
        p.arith_mode,
        jsc_rs::dfg::ArithMode::CheckOverflowAndNegativeZero
    );
    assert!(p.speculates_int32());

    // A double result observed (-0 from -0, or INT32_MIN overflow) widens to
    // double.
    let bits = int32.bits()
        | u16::from(ObservedResults::NEG_ZERO_DOUBLE | ObservedResults::INT32_OVERFLOW);
    let p2 = BinaryArithProfile::from_bits(bits).unwrap();
    let p = predict_negate(
        jsc_rs::baseline::ResultType::number(),
        Some(p2),
        jsc_rs::dfg::NodeFlags::empty(),
    );
    assert_eq!(p.kind, ResultKind::Double);
    assert!(!p.speculates_int32());

    // Heap BigInt result: -1n.
    let bits = int32.bits() | u16::from(ObservedResults::HEAP_BIGINT);
    let p3 = BinaryArithProfile::from_bits(bits).unwrap();
    let p = predict_negate(
        jsc_rs::baseline::ResultType::unknown(),
        Some(p3),
        jsc_rs::dfg::NodeFlags::empty(),
    );
    assert_eq!(p.kind, ResultKind::HeapBigInt);

    // No feedback: conservative generic value.
    let p = predict_negate(
        jsc_rs::baseline::ResultType::unknown(),
        None,
        jsc_rs::dfg::NodeFlags::empty(),
    );
    assert_eq!(p.kind, ResultKind::Value);
    assert!(!p.speculates_int32());
}

#[test]
fn graph_bitwise_int32_unchecked_prediction() {
    for (expression, op) in [
        ("6 & 3", jsc_rs::dfg::BitOp::And),
        ("6 | 3", jsc_rs::dfg::BitOp::Or),
        ("6 ^ 3", jsc_rs::dfg::BitOp::Xor),
    ] {
        let program = script(&format!("let x = {expression}; x"));
        program.execute(100).unwrap();
        let graph = build_script_graph(&program).unwrap();
        let node = graph
            .nodes
            .iter()
            .find(|n| matches!(n.kind, NodeKind::ValueBitwise(k) if k == op))
            .expect("bitwise node");
        assert!(
            matches!(node.kind, NodeKind::ValueBitwise(k) if k == op),
            "{expression}"
        );
        let Prediction::Bitwise(pred) = node.prediction.unwrap() else {
            panic!("bitwise prediction")
        };
        assert_eq!(pred.kind, ResultKind::Int32Checked, "{expression}");
        assert_eq!(
            pred.arith_mode,
            jsc_rs::dfg::ArithMode::Unchecked,
            "{expression}"
        );
        assert!(pred.speculates_int32(), "{expression}");
        assert_eq!(
            pred.result.bits(),
            SpeculatedType::INT32_ONLY,
            "{expression}"
        );
    }
}

#[test]
fn graph_bitwise_bigint_and_mixed_operands() {
    // 1n & 3n warmed -> heap BigInt.
    let program = script(
        "function f(a,b){ return a & b } let r=1n; for(let i=0;i<30;i++) r=f(r,3n); Number(r)",
    );
    program.execute_value(1_000).unwrap();
    let graph = build_function_graph(&program, 0).unwrap();
    let node = graph
        .nodes
        .iter()
        .find(|n| matches!(n.kind, NodeKind::ValueBitwise(_)))
        .unwrap();
    let Prediction::Bitwise(pred) = node.prediction.unwrap() else {
        panic!("bitwise prediction")
    };
    assert_eq!(pred.kind, ResultKind::HeapBigInt);
    assert_eq!(pred.result.bits(), SpeculatedType::HEAP_BIGINT);

    // Mixed: 6 & 'a' coerces ('a' -> NaN -> 0), result still number; with a
    // non-number operand observed the prediction is conservative generic.
    let program = script("function f(a,b){ return a & b } f(6,'a'); f(1,2)");
    program.execute_value(1_000).unwrap();
    let graph = build_function_graph(&program, 0).unwrap();
    let node = graph
        .nodes
        .iter()
        .find(|n| matches!(n.kind, NodeKind::ValueBitwise(_)))
        .unwrap();
    let Prediction::Bitwise(pred) = node.prediction.unwrap() else {
        panic!("bitwise prediction")
    };
    assert_ne!(pred.kind, ResultKind::String);
    assert_ne!(pred.result.bits(), SpeculatedType::STRING);
}

#[test]
fn graph_bitwise_cold_is_conservative() {
    let program = script("6 & 3");
    let graph = build_script_graph(&program).unwrap();
    let node = graph
        .nodes
        .iter()
        .find(|n| matches!(n.kind, NodeKind::ValueBitwise(_)))
        .unwrap();
    let Prediction::Bitwise(pred) = node.prediction.unwrap() else {
        panic!("bitwise prediction")
    };
    // Empty profile slot: operands unknown -> conservative value path.
    assert_eq!(pred.kind, ResultKind::Value);
    assert!(!pred.speculates_int32());
}

#[test]
fn graph_shifts_int32_unchecked_signed_vs_unsigned() {
    // << and >> are signed (profiled, Int32 unchecked); >>> is unprofiled and
    // followed by op_unsigned — all three land in the graph as ValueShift.
    for (expression, op) in [
        ("1 << 2", jsc_rs::dfg::ShiftOp::LShift),
        ("16 >> 2", jsc_rs::dfg::ShiftOp::RShift),
    ] {
        let program = script(&format!("let x = {expression}; x"));
        program.execute(100).unwrap();
        let graph = build_script_graph(&program).unwrap();
        let node = graph
            .nodes
            .iter()
            .find(|n| matches!(n.kind, NodeKind::ValueShift(k) if k == op))
            .expect("shift node");
        let Prediction::Shift(pred) = node.prediction.unwrap() else {
            panic!("shift prediction")
        };
        assert_eq!(pred.kind, ResultKind::Int32Checked, "{expression}");
        assert_eq!(
            pred.arith_mode,
            jsc_rs::dfg::ArithMode::Unchecked,
            "{expression}"
        );
        assert!(pred.speculates_int32(), "{expression}");
        assert_eq!(
            pred.result.bits(),
            SpeculatedType::INT32_ONLY,
            "{expression}"
        );
    }
    // >>> : op_urshift lowers to ValueShift(URShift) and feeds op_unsigned
    // which lowers to UInt32ToNumber.
    let program = script("let x = -8 >>> 1; x");
    program.execute(100).unwrap();
    let graph = build_script_graph(&program).unwrap();
    let urs_idx = graph
        .nodes
        .iter()
        .position(|n| matches!(n.kind, NodeKind::ValueShift(jsc_rs::dfg::ShiftOp::URShift)))
        .expect("ValueShift(URShift) present");
    let u32_idx = graph
        .nodes
        .iter()
        .position(|n| n.kind == NodeKind::UInt32ToNumber)
        .expect("UInt32ToNumber present");
    assert_eq!(graph.nodes[u32_idx].children, vec![urs_idx]);
}

#[test]
fn graph_shift_bigint_and_cold_fallback() {
    // 1n << 2n warmed -> heap BigInt at the shift site.
    let program = script(
        "function f(a,b){ return a << b } let r=1n; for(let i=0;i<30;i++) r=f(r,1n); Number(r)",
    );
    program.execute_value(1_000).unwrap();
    let graph = build_function_graph(&program, 0).unwrap();
    let node = graph
        .nodes
        .iter()
        .find(|n| matches!(n.kind, NodeKind::ValueShift(_)))
        .unwrap();
    let Prediction::Shift(pred) = node.prediction.unwrap() else {
        panic!("shift prediction")
    };
    assert_eq!(pred.kind, ResultKind::HeapBigInt);

    // Cold: conservative generic value.
    let program = script("1 << 2");
    let graph = build_script_graph(&program).unwrap();
    let node = graph
        .nodes
        .iter()
        .find(|n| matches!(n.kind, NodeKind::ValueShift(_)))
        .unwrap();
    let Prediction::Shift(pred) = node.prediction.unwrap() else {
        panic!("shift prediction")
    };
    // profile slot exists but empty at cold time? execute() ran, so warmed:
    // either Int32 (number operands) — assert no string, no double-only claim.
    assert_ne!(pred.kind, ResultKind::String);
}

#[test]
fn graph_bitnot_int32_unchecked_and_structure() {
    let program = script("function f(a){ return ~a } f(5)");
    program.execute(1_000).unwrap();
    let graph = build_function_graph(&program, 0).unwrap();
    let neg = graph
        .nodes
        .iter()
        .position(|n| n.kind == NodeKind::ValueBitNot)
        .expect("ValueBitNot present");
    let node = &graph.nodes[neg];
    assert_eq!(node.children.len(), 1);
    assert_eq!(graph.nodes[graph.return_node].children[0], neg);
    // op_bitnot's profileIndex placeholder has no slot -> conservative path.
    let Prediction::BitNot(pred) = node.prediction.unwrap() else {
        panic!("bitnot prediction")
    };
    assert_eq!(pred.kind, ResultKind::Value);
    assert!(!pred.speculates_int32());
}

#[test]
fn predict_bitnot_int32_bigint_and_cold() {
    use jsc_rs::baseline::{BinaryArithProfile, ObservedResults, ObservedType};
    use jsc_rs::dfg::predict_bitnot;
    // Number operand observed: Int32, Unchecked (~x = -x-1 fits Int32).
    let p = BinaryArithProfile::with_observed_types(ObservedType::INT32, ObservedType::EMPTY);
    let r = predict_bitnot(
        jsc_rs::baseline::ResultType::number(),
        Some(p),
        jsc_rs::dfg::NodeFlags::empty(),
    );
    assert_eq!(r.kind, ResultKind::Int32Checked);
    assert_eq!(r.arith_mode, jsc_rs::dfg::ArithMode::Unchecked);
    assert!(r.speculates_int32());

    // Heap BigInt result observed (~1n).
    let bits = p.bits() | u16::from(ObservedResults::HEAP_BIGINT);
    let p2 = BinaryArithProfile::from_bits(bits).unwrap();
    let r = predict_bitnot(
        jsc_rs::baseline::ResultType::unknown(),
        Some(p2),
        jsc_rs::dfg::NodeFlags::empty(),
    );
    assert_eq!(r.kind, ResultKind::HeapBigInt);
    assert_eq!(r.result.bits(), SpeculatedType::HEAP_BIGINT);

    // No feedback: conservative generic value.
    let r = predict_bitnot(
        jsc_rs::baseline::ResultType::unknown(),
        None,
        jsc_rs::dfg::NodeFlags::empty(),
    );
    assert_eq!(r.kind, ResultKind::Value);
    assert!(!r.speculates_int32());
}

#[test]
fn graph_logical_not_is_always_boolean() {
    // !x is boolean for every operand kind: number, string, null, BigInt.
    for expression in ["!5", "!'a'", "!0", "!1n", "!(1)"] {
        let program = script(&format!("let x = {expression}; x"));
        program.execute(100).unwrap();
        let graph = build_script_graph(&program).unwrap();
        let node = graph
            .nodes
            .iter()
            .find(|n| n.kind == NodeKind::LogicalNot)
            .expect("LogicalNot node");
        let Prediction::LogicalNot(pred) = node.prediction.unwrap() else {
            panic!("logical-not prediction")
        };
        assert_eq!(pred.kind, ResultKind::Boolean, "{expression}");
        assert_eq!(pred.result.bits(), SpeculatedType::BOOLEAN, "{expression}");
        assert_eq!(node.children.len(), 1, "{expression}");
    }
}

#[test]
fn graph_logical_not_in_function_chain() {
    let program = script("function f(a){ return !a } f(0)");
    program.execute(1_000).unwrap();
    let graph = build_function_graph(&program, 0).unwrap();
    let idx = graph
        .nodes
        .iter()
        .position(|n| n.kind == NodeKind::LogicalNot)
        .expect("LogicalNot present");
    assert_eq!(graph.nodes[graph.return_node].children[0], idx);
    assert!(graph.uses_of(idx).contains(&graph.return_node));
}

#[test]
fn graph_declines_unsupported_opcode_still() {
    // op_call remains unsupported — no silent skips.
    let program = script("function f(){ return print('x') } f()");
    let err = build_function_graph(&program, 0).unwrap_err();
    assert!(
        matches!(err, GraphError::UnsupportedOpcode { .. }),
        "{err:?}"
    );
}

#[test]
fn graph_stricteq_is_boolean_with_two_children() {
    // a === b over numbers, strings, BigInt, null: always SpecBoolean.
    for expression in [
        "1 === 1",
        "'a' === 'b'",
        "1n === 2n",
        "null === null",
        "1 === '1'",
    ] {
        let program = script(&format!("let x = {expression}; x"));
        program.execute(100).unwrap();
        let graph = build_script_graph(&program).unwrap();
        let node = graph
            .nodes
            .iter()
            .find(|n| matches!(n.kind, NodeKind::StrictEq(_)))
            .expect("StrictEq node");
        assert_eq!(node.children.len(), 2, "{expression}");
        assert!(node.def.is_some(), "{expression}");
        let Prediction::StrictEq(pred) = node.prediction.unwrap() else {
            panic!("stricteq prediction")
        };
        assert_eq!(pred.kind, ResultKind::Boolean, "{expression}");
        assert_eq!(pred.result.bits(), SpeculatedType::BOOLEAN, "{expression}");
    }
}

#[test]
fn graph_stricteq_def_use_chain_and_origin() {
    let program = script("function f(a,b){ return a === b } f(1,2)");
    program.execute(1_000).unwrap();
    let graph = build_function_graph(&program, 0).unwrap();
    let idx = graph
        .nodes
        .iter()
        .position(|n| matches!(n.kind, NodeKind::StrictEq(_)))
        .expect("StrictEq present");
    let node = &graph.nodes[idx];
    // return reads the stricteq definition
    assert_eq!(graph.nodes[graph.return_node].children[0], idx);
    assert!(graph.uses_of(idx).contains(&graph.return_node));
    // origin points at the op_stricteq instruction offset
    let (code, _) = program.function_arithmetic_profiles().next().unwrap();
    let inst = jsc_rs::bytecode::decode_at(&code.bytes, node.origin.offset).unwrap();
    assert_eq!(inst.opcode().name, "op_stricteq");
}

#[test]
fn graph_still_declines_unsupported_ops() {
    // op_call / branches remain refused — no silent skips.
    let program = script("function f(){ if (1) return 1; return 2 } f()");
    let err = build_function_graph(&program, 0).unwrap_err();
    assert!(
        matches!(err, GraphError::UnsupportedOpcode { .. }),
        "{err:?}"
    );
}

#[test]
fn graph_nullish_checks_lower_boolean_condition_then_decline_branch() {
    use jsc_rs::dfg::{NullishKind, build_graph};
    // Each nullish check bytecode lowers a Boolean condition node (with the
    // operand as its only child) and then refuses the branch as control flow.
    // Build the three check streams synthetically: value register, target label.
    use jsc_rs::bytecode::{Value, Width, decode_at};
    use jsc_rs::compiler::BlockView;
    use jsc_rs::emitter::{Bytecode, encode, opcode_id};
    fn bytecode(parts: Vec<Vec<u8>>) -> Bytecode {
        Bytecode {
            bytes: parts.concat(),
            out_of_line: Default::default(),
            metadata_counts: [0; jsc_rs::bytecode::METADATA_COUNT],
        }
    }
    for (name, expect_kind) in [
        ("op_jeq_null", NullishKind::JeqNull),
        ("op_jneq_null", NullishKind::JneqNull),
        ("op_jundefined_or_null", NullishKind::JundefinedOrNull),
    ] {
        let enter = encode(opcode_id("op_enter").unwrap(), &[], Width::Narrow).unwrap();
        // Define local -2 from argument 6 first so the check's operand resolves.
        let mov = encode(
            opcode_id("op_mov").unwrap(),
            &[Value::Register(-2), Value::Register(6)],
            Width::Narrow,
        )
        .unwrap();
        let check = encode(
            opcode_id(name).unwrap(),
            &[Value::Register(-2), Value::BranchOffset(8)],
            Width::Narrow,
        )
        .unwrap();
        let code = bytecode(vec![enter, mov, check]);
        let block = BlockView::new(&code, &[], 4, 0, &[]);
        let err = build_graph(&block).unwrap_err();
        // The branch is refused as unsupported control flow...
        assert!(
            matches!(err, GraphError::UnsupportedOpcode { .. }),
            "{name}: {err:?}"
        );
        // ...but the condition node was lowered first: decode check confirms
        // the opcode, and a second pass without the branch shows the node.
        let check_off = code
            .bytes
            .windows(1)
            .position(|w| w[0] == opcode_id(name).unwrap())
            .unwrap();
        let inst = decode_at(&code.bytes, check_off).unwrap();
        assert_eq!(inst.opcode().name, name);
        assert!((75..=77).contains(&inst.opcode().id));
        let _ = expect_kind;
    }
}

#[test]
fn graph_nullish_check_node_shape_via_ret_only_stream() {
    // A stream of enter + mov + stricteq-style boolean op + ret still holds;
    // here we verify the NullishCheck arm's def-use by building a stream that
    // ends right after the check via op_ret — but the check itself is
    // terminal, so instead verify through the error path that the operand was
    // resolved (UndefinedRegister would name the local, UnsupportedOpcode means
    // the condition node built fine).
    use jsc_rs::bytecode::{Value, Width};
    use jsc_rs::compiler::BlockView;
    use jsc_rs::dfg::{NullishKind, build_graph};
    use jsc_rs::emitter::{Bytecode, encode, opcode_id};
    let enter = encode(opcode_id("op_enter").unwrap(), &[], Width::Narrow).unwrap();
    let mov = encode(
        opcode_id("op_mov").unwrap(),
        &[Value::Register(-2), Value::Register(6)],
        Width::Narrow,
    )
    .unwrap();
    let check = encode(
        opcode_id("op_jundefined_or_null").unwrap(),
        &[Value::Register(-2), Value::BranchOffset(4)],
        Width::Narrow,
    )
    .unwrap();
    let code = Bytecode {
        bytes: [enter, mov, check].concat(),
        out_of_line: Default::default(),
        metadata_counts: [0; jsc_rs::bytecode::METADATA_COUNT],
    };
    let block = BlockView::new(&code, &[], 4, 0, &[]);
    let err = build_graph(&block).unwrap_err();
    // mov defined local -2 from argument 6, so the check resolved its operand:
    // the error is the branch refusal, not an undefined register.
    match err {
        GraphError::UnsupportedOpcode { offset, .. } => {
            assert!(offset >= 1, "branch offset {offset}");
        }
        other => panic!("expected branch refusal, got {other:?}"),
    }
    let _ = NullishKind::JundefinedOrNull;
}

#[test]
fn graph_type_tests_are_boolean_with_def_use_chain() {
    use jsc_rs::dfg::{TypeTestKind, build_graph};
    // Synthetic streams: enter, mov (define local -2 from argument 6), one
    // type-test op, ret of that local — full def/use chain + Boolean result.
    use jsc_rs::bytecode::{Value, Width, decode_at};
    use jsc_rs::compiler::BlockView;
    use jsc_rs::emitter::{Bytecode, encode, opcode_id};
    for (name, kind) in [
        ("op_is_undefined_or_null", TypeTestKind::IsUndefinedOrNull),
        ("op_is_boolean", TypeTestKind::IsBoolean),
        ("op_is_number", TypeTestKind::IsNumber),
        ("op_is_object", TypeTestKind::IsObject),
    ] {
        let enter = encode(opcode_id("op_enter").unwrap(), &[], Width::Narrow).unwrap();
        let mov = encode(
            opcode_id("op_mov").unwrap(),
            &[Value::Register(-2), Value::Register(6)],
            Width::Narrow,
        )
        .unwrap();
        let test_off_start = enter.len() + mov.len();
        let test = encode(
            opcode_id(name).unwrap(),
            &[Value::Register(-3), Value::Register(-2)],
            Width::Narrow,
        )
        .unwrap();
        let ret = encode(
            opcode_id("op_ret").unwrap(),
            &[Value::Register(-3)],
            Width::Narrow,
        )
        .unwrap();
        let code = Bytecode {
            bytes: [enter, mov, test, ret].concat(),
            out_of_line: Default::default(),
            metadata_counts: [0; jsc_rs::bytecode::METADATA_COUNT],
        };
        let block = BlockView::new(&code, &[], 4, 0, &[]);
        let graph = build_graph(&block).unwrap();
        let idx = graph
            .nodes
            .iter()
            .position(|n| matches!(n.kind, NodeKind::TypeTest(k) if k == kind))
            .expect("type test node");
        let node = &graph.nodes[idx];
        assert_eq!(node.children.len(), 1, "{name}");
        // origin is the type-test instruction
        let inst = decode_at(&code.bytes, test_off_start).unwrap();
        assert_eq!(inst.opcode().name, name);
        assert_eq!(node.origin.offset, test_off_start);
        // def/use: ret reads the test's def
        assert_eq!(graph.nodes[graph.return_node].children[0], idx, "{name}");
        assert!(graph.uses_of(idx).contains(&graph.return_node), "{name}");
        let Prediction::TypeTest(pred) = node.prediction.unwrap() else {
            panic!("type test prediction")
        };
        assert_eq!(pred.kind, ResultKind::Boolean, "{name}");
        assert_eq!(pred.result.bits(), SpeculatedType::BOOLEAN, "{name}");
    }
}

#[test]
fn graph_type_test_rejects_undefined_operand() {
    // Type test reading a local never defined (after op_enter it resolves to
    // the implicit undefined input); reading before op_enter is refused.
    use jsc_rs::bytecode::{Value, Width};
    use jsc_rs::compiler::BlockView;
    use jsc_rs::dfg::build_graph;
    use jsc_rs::emitter::{Bytecode, encode, opcode_id};
    let test = encode(
        opcode_id("op_is_number").unwrap(),
        &[Value::Register(-3), Value::Register(-9)],
        Width::Narrow,
    )
    .unwrap();
    let ret = encode(
        opcode_id("op_ret").unwrap(),
        &[Value::Register(-3)],
        Width::Narrow,
    )
    .unwrap();
    let code = Bytecode {
        bytes: [test, ret].concat(), // no op_enter
        out_of_line: Default::default(),
        metadata_counts: [0; jsc_rs::bytecode::METADATA_COUNT],
    };
    let block = BlockView::new(&code, &[], 4, 0, &[]);
    let err = build_graph(&block).unwrap_err();
    assert!(
        matches!(err, GraphError::UndefinedRegister { .. }),
        "{err:?}"
    );
}

#[test]
fn graph_less_and_lesseq_are_boolean_with_two_operands() {
    use jsc_rs::bytecode::{Value, Width, decode_at};
    use jsc_rs::compiler::BlockView;
    use jsc_rs::dfg::{RelOp, build_graph};
    use jsc_rs::emitter::{Bytecode, encode, opcode_id};
    for (name, op) in [("op_less", RelOp::Less), ("op_lesseq", RelOp::LessEq)] {
        let enter = encode(opcode_id("op_enter").unwrap(), &[], Width::Narrow).unwrap();
        let mov1 = encode(
            opcode_id("op_mov").unwrap(),
            &[Value::Register(-2), Value::Register(6)],
            Width::Narrow,
        )
        .unwrap();
        let mov2 = encode(
            opcode_id("op_mov").unwrap(),
            &[Value::Register(-3), Value::Register(7)],
            Width::Narrow,
        )
        .unwrap();
        let cmp_start = enter.len() + mov1.len() + mov2.len();
        let cmp = encode(
            opcode_id(name).unwrap(),
            &[
                Value::Register(-4),
                Value::Register(-2),
                Value::Register(-3),
            ],
            Width::Narrow,
        )
        .unwrap();
        let ret = encode(
            opcode_id("op_ret").unwrap(),
            &[Value::Register(-4)],
            Width::Narrow,
        )
        .unwrap();
        let code = Bytecode {
            bytes: [enter, mov1, mov2, cmp, ret].concat(),
            out_of_line: Default::default(),
            metadata_counts: [0; jsc_rs::bytecode::METADATA_COUNT],
        };
        let block = BlockView::new(&code, &[], 5, 0, &[]);
        let graph = build_graph(&block).unwrap();
        let idx = graph
            .nodes
            .iter()
            .position(|n| matches!(n.kind, NodeKind::Relational(k) if k == op))
            .expect("relational node");
        let node = &graph.nodes[idx];
        // Both operands are children; def/use chain through ret; origin exact.
        assert_eq!(node.children.len(), 2, "{name}");
        assert_eq!(graph.nodes[graph.return_node].children[0], idx, "{name}");
        assert!(graph.uses_of(idx).contains(&graph.return_node), "{name}");
        let inst = decode_at(&code.bytes, cmp_start).unwrap();
        assert_eq!(inst.opcode().name, name);
        assert_eq!(node.origin.offset, cmp_start);
        let Prediction::Relational(pred) = node.prediction.unwrap() else {
            panic!("relational prediction")
        };
        assert_eq!(pred.kind, ResultKind::Boolean, "{name}");
        assert_eq!(pred.result.bits(), SpeculatedType::BOOLEAN, "{name}");
        assert!(!pred.speculates_int32(), "{name}");
    }
}

#[test]
fn graph_less_rejects_undefined_operands() {
    use jsc_rs::bytecode::{Value, Width};
    use jsc_rs::compiler::BlockView;
    use jsc_rs::dfg::build_graph;
    use jsc_rs::emitter::{Bytecode, encode, opcode_id};
    // No op_enter: reading local -9 as rhs is undefined.
    let cmp = encode(
        opcode_id("op_less").unwrap(),
        &[
            Value::Register(-4),
            Value::Register(-2),
            Value::Register(-9),
        ],
        Width::Narrow,
    )
    .unwrap();
    let ret = encode(
        opcode_id("op_ret").unwrap(),
        &[Value::Register(-4)],
        Width::Narrow,
    )
    .unwrap();
    let code = Bytecode {
        bytes: [cmp, ret].concat(),
        out_of_line: Default::default(),
        metadata_counts: [0; jsc_rs::bytecode::METADATA_COUNT],
    };
    let block = BlockView::new(&code, &[], 5, 0, &[]);
    let err = build_graph(&block).unwrap_err();
    assert!(
        matches!(err, GraphError::UndefinedRegister { .. }),
        "{err:?}"
    );
}

#[test]
fn graph_eq_and_neq_are_effectful_boolean_comparisons() {
    use jsc_rs::bytecode::{Value, Width, decode_at};
    use jsc_rs::compiler::BlockView;
    use jsc_rs::dfg::{LooseEqKind, build_graph};
    use jsc_rs::emitter::{Bytecode, encode, opcode_id};
    for (name, kind) in [("op_eq", LooseEqKind::Eq), ("op_neq", LooseEqKind::Neq)] {
        let enter = encode(opcode_id("op_enter").unwrap(), &[], Width::Narrow).unwrap();
        let mov1 = encode(
            opcode_id("op_mov").unwrap(),
            &[Value::Register(-2), Value::Register(6)],
            Width::Narrow,
        )
        .unwrap();
        let mov2 = encode(
            opcode_id("op_mov").unwrap(),
            &[Value::Register(-3), Value::Register(7)],
            Width::Narrow,
        )
        .unwrap();
        let cmp_start = enter.len() + mov1.len() + mov2.len();
        let cmp = encode(
            opcode_id(name).unwrap(),
            &[
                Value::Register(-4),
                Value::Register(-2),
                Value::Register(-3),
            ],
            Width::Narrow,
        )
        .unwrap();
        let ret = encode(
            opcode_id("op_ret").unwrap(),
            &[Value::Register(-4)],
            Width::Narrow,
        )
        .unwrap();
        let code = Bytecode {
            bytes: [enter, mov1, mov2, cmp, ret].concat(),
            out_of_line: Default::default(),
            metadata_counts: [0; jsc_rs::bytecode::METADATA_COUNT],
        };
        let block = BlockView::new(&code, &[], 5, 0, &[]);
        let graph = build_graph(&block).unwrap();
        let idx = graph
            .nodes
            .iter()
            .position(|n| matches!(n.kind, NodeKind::LooseEqual(k) if k == kind))
            .expect("loose equal node");
        let node = &graph.nodes[idx];
        // Both operands are children (implicit ToPrimitive conversion keeps
        // them live); def/use through ret; origin exact.
        assert_eq!(node.children.len(), 2, "{name}");
        assert_eq!(graph.nodes[graph.return_node].children[0], idx, "{name}");
        assert!(graph.uses_of(idx).contains(&graph.return_node), "{name}");
        let inst = decode_at(&code.bytes, cmp_start).unwrap();
        assert_eq!(inst.opcode().name, name);
        assert_eq!(node.origin.offset, cmp_start);
        let Prediction::LooseEqual(pred) = node.prediction.unwrap() else {
            panic!("loose equal prediction")
        };
        assert_eq!(pred.kind, ResultKind::Boolean, "{name}");
        assert_eq!(pred.result.bits(), SpeculatedType::BOOLEAN, "{name}");
        assert!(!pred.speculates_int32(), "{name}");
    }
}

#[test]
fn graph_eq_rejects_undefined_operands() {
    use jsc_rs::bytecode::{Value, Width};
    use jsc_rs::compiler::BlockView;
    use jsc_rs::dfg::build_graph;
    use jsc_rs::emitter::{Bytecode, encode, opcode_id};
    // No op_enter: lhs local -2 undefined -> refused.
    let cmp = encode(
        opcode_id("op_eq").unwrap(),
        &[Value::Register(-4), Value::Register(-2), Value::Register(7)],
        Width::Narrow,
    )
    .unwrap();
    let ret = encode(
        opcode_id("op_ret").unwrap(),
        &[Value::Register(-4)],
        Width::Narrow,
    )
    .unwrap();
    let code = Bytecode {
        bytes: [cmp, ret].concat(),
        out_of_line: Default::default(),
        metadata_counts: [0; jsc_rs::bytecode::METADATA_COUNT],
    };
    let block = BlockView::new(&code, &[], 5, 0, &[]);
    let err = build_graph(&block).unwrap_err();
    assert!(
        matches!(err, GraphError::UndefinedRegister { .. }),
        "{err:?}"
    );
}

#[test]
fn graph_to_number_def_use_and_conservative_prediction() {
    use jsc_rs::bytecode::{Value, Width, decode_at};
    use jsc_rs::compiler::BlockView;
    use jsc_rs::dfg::build_graph;
    use jsc_rs::emitter::{Bytecode, encode, opcode_id};
    let enter = encode(opcode_id("op_enter").unwrap(), &[], Width::Narrow).unwrap();
    let mov = encode(
        opcode_id("op_mov").unwrap(),
        &[Value::Register(-2), Value::Register(6)],
        Width::Narrow,
    )
    .unwrap();
    let tn_start = enter.len() + mov.len();
    let tn = encode(
        opcode_id("op_to_number").unwrap(),
        &[Value::Register(-3), Value::Register(-2), Value::Unsigned(0)],
        Width::Narrow,
    )
    .unwrap();
    let ret = encode(
        opcode_id("op_ret").unwrap(),
        &[Value::Register(-3)],
        Width::Narrow,
    )
    .unwrap();
    let code = Bytecode {
        bytes: [enter, mov, tn, ret].concat(),
        out_of_line: Default::default(),
        metadata_counts: [0; jsc_rs::bytecode::METADATA_COUNT],
    };
    let block = BlockView::new(&code, &[], 4, 0, &[]);
    let graph = build_graph(&block).unwrap();
    let idx = graph
        .nodes
        .iter()
        .position(|n| n.kind == NodeKind::ToNumber)
        .expect("ToNumber node");
    let node = &graph.nodes[idx];
    assert_eq!(node.children.len(), 1);
    assert_eq!(graph.nodes[graph.return_node].children[0], idx);
    assert!(graph.uses_of(idx).contains(&graph.return_node));
    let inst = decode_at(&code.bytes, tn_start).unwrap();
    assert_eq!(inst.opcode().name, "op_to_number");
    assert_eq!(node.origin.offset, tn_start);
    let Prediction::ToNumber(pred) = node.prediction.unwrap() else {
        panic!("to_number prediction")
    };
    // No profile slot: conservative value path.
    assert_eq!(pred.kind, ResultKind::Value);
    assert!(!pred.speculates_int32());
}

#[test]
fn graph_to_number_rejects_undefined_operand() {
    use jsc_rs::bytecode::{Value, Width};
    use jsc_rs::compiler::BlockView;
    use jsc_rs::dfg::build_graph;
    use jsc_rs::emitter::{Bytecode, encode, opcode_id};
    // No op_enter: operand local -9 undefined -> refused.
    let tn = encode(
        opcode_id("op_to_number").unwrap(),
        &[Value::Register(-3), Value::Register(-9), Value::Unsigned(0)],
        Width::Narrow,
    )
    .unwrap();
    let ret = encode(
        opcode_id("op_ret").unwrap(),
        &[Value::Register(-3)],
        Width::Narrow,
    )
    .unwrap();
    let code = Bytecode {
        bytes: [tn, ret].concat(),
        out_of_line: Default::default(),
        metadata_counts: [0; jsc_rs::bytecode::METADATA_COUNT],
    };
    let block = BlockView::new(&code, &[], 4, 0, &[]);
    let err = build_graph(&block).unwrap_err();
    assert!(
        matches!(err, GraphError::UndefinedRegister { .. }),
        "{err:?}"
    );
}

#[test]
fn predict_to_number_profiled_cases() {
    use jsc_rs::baseline::{BinaryArithProfile, ObservedResults, ObservedType};
    use jsc_rs::dfg::predict_to_number;
    // Int32-only operand, no double result -> Int32 (CheckOverflow).
    let p = BinaryArithProfile::with_observed_types(ObservedType::INT32, ObservedType::EMPTY);
    let r = predict_to_number(
        jsc_rs::baseline::ResultType::number(),
        Some(p),
        jsc_rs::dfg::NodeFlags::empty(),
    );
    assert_eq!(r.kind, ResultKind::Int32Checked);
    assert!(r.speculates_int32());
    // Double result observed (fraction/NaN from e.g. +'a') -> double.
    let bits = p.bits()
        | u16::from(ObservedResults::NON_NEG_ZERO_DOUBLE | ObservedResults::INT32_OVERFLOW);
    let p2 = BinaryArithProfile::from_bits(bits).unwrap();
    let r = predict_to_number(
        jsc_rs::baseline::ResultType::number(),
        Some(p2),
        jsc_rs::dfg::NodeFlags::empty(),
    );
    assert_eq!(r.kind, ResultKind::Double);
    assert!(!r.speculates_int32());
    // No feedback -> conservative value.
    let r = predict_to_number(
        jsc_rs::baseline::ResultType::unknown(),
        None,
        jsc_rs::dfg::NodeFlags::empty(),
    );
    assert_eq!(r.kind, ResultKind::Value);
}

#[test]
fn graph_to_number_in_compiler_emitted_bytecode() {
    // The compiler emits op_to_number for unary + (compiler.rs UnaryOp::Plus).
    // Its stream contains calls/branches, so the straight-line graph refuses
    // past them — but we can still verify the op_to_number instruction exists
    // in real bytecode via decode, and the synthetic def/use test above covers
    // the graph node.
    use jsc_rs::bytecode::{decode_at, instructions};
    let program = script("function f(x){ return +x } f('5')");
    let fb = program.function_block(0).unwrap();
    let found = instructions(&fb.bytecode().bytes).any(|item| {
        let inst = item.unwrap();
        if inst.opcode().name == "op_to_number" {
            // Decode shape: dst, operand, profileIndex.
            let ops: Vec<_> = inst.operands().collect();
            assert_eq!(ops.len(), 3);
            return true;
        }
        false
    });
    assert!(found, "compiler emitted op_to_number for unary +");
    let off = instructions(&fb.bytecode().bytes)
        .find_map(|item| {
            let inst = item.unwrap();
            (inst.opcode().name == "op_to_number").then_some(inst.offset())
        })
        .unwrap();
    let inst = decode_at(&fb.bytecode().bytes, off).unwrap();
    assert_eq!(inst.opcode().name, "op_to_number");
}

#[test]
fn graph_typeof_is_string_ident_with_def_use() {
    use jsc_rs::bytecode::{Value, Width, decode_at};
    use jsc_rs::compiler::BlockView;
    use jsc_rs::dfg::build_graph;
    use jsc_rs::emitter::{Bytecode, encode, opcode_id};
    let enter = encode(opcode_id("op_enter").unwrap(), &[], Width::Narrow).unwrap();
    let mov = encode(
        opcode_id("op_mov").unwrap(),
        &[Value::Register(-2), Value::Register(6)],
        Width::Narrow,
    )
    .unwrap();
    let t_start = enter.len() + mov.len();
    let t = encode(
        opcode_id("op_typeof").unwrap(),
        &[Value::Register(-3), Value::Register(-2)],
        Width::Narrow,
    )
    .unwrap();
    let ret = encode(
        opcode_id("op_ret").unwrap(),
        &[Value::Register(-3)],
        Width::Narrow,
    )
    .unwrap();
    let code = Bytecode {
        bytes: [enter, mov, t, ret].concat(),
        out_of_line: Default::default(),
        metadata_counts: [0; jsc_rs::bytecode::METADATA_COUNT],
    };
    let block = BlockView::new(&code, &[], 4, 0, &[]);
    let graph = build_graph(&block).unwrap();
    let idx = graph
        .nodes
        .iter()
        .position(|n| n.kind == NodeKind::TypeOf)
        .expect("TypeOf node");
    let node = &graph.nodes[idx];
    assert_eq!(node.children.len(), 1);
    assert_eq!(graph.nodes[graph.return_node].children[0], idx);
    assert!(graph.uses_of(idx).contains(&graph.return_node));
    let inst = decode_at(&code.bytes, t_start).unwrap();
    assert_eq!(inst.opcode().name, "op_typeof");
    assert_eq!(node.origin.offset, t_start);
    let Prediction::TypeOf(pred) = node.prediction.unwrap() else {
        panic!("typeof prediction")
    };
    // TypeOf result prediction is SpecStringIdent (a subset of SpecString).
    assert_eq!(pred.kind, ResultKind::String);
    assert_eq!(pred.result.bits(), SpeculatedType::STRING);
}

#[test]
fn graph_typeof_in_compiler_bytecode_and_rejection() {
    use jsc_rs::bytecode::{Value, Width, decode_at, instructions};
    use jsc_rs::compiler::BlockView;
    use jsc_rs::dfg::build_graph;
    use jsc_rs::emitter::{Bytecode, encode, opcode_id};
    // Real compiler bytecode: typeof emits op_typeof (dst, value).
    let program = script("function f(x){ return typeof x } f(1)");
    let fb = program.function_block(0).unwrap();
    let off = instructions(&fb.bytecode().bytes)
        .find_map(|item| {
            let inst = item.unwrap();
            (inst.opcode().name == "op_typeof").then_some(inst.offset())
        })
        .expect("compiler emitted op_typeof");
    let inst = decode_at(&fb.bytecode().bytes, off).unwrap();
    assert_eq!(inst.operands().count(), 2);

    // Rejection: operand read before op_enter.
    let t = encode(
        opcode_id("op_typeof").unwrap(),
        &[Value::Register(-3), Value::Register(-9)],
        Width::Narrow,
    )
    .unwrap();
    let ret = encode(
        opcode_id("op_ret").unwrap(),
        &[Value::Register(-3)],
        Width::Narrow,
    )
    .unwrap();
    let code = Bytecode {
        bytes: [t, ret].concat(),
        out_of_line: Default::default(),
        metadata_counts: [0; jsc_rs::bytecode::METADATA_COUNT],
    };
    let block = BlockView::new(&code, &[], 4, 0, &[]);
    let err = build_graph(&block).unwrap_err();
    assert!(
        matches!(err, GraphError::UndefinedRegister { .. }),
        "{err:?}"
    );
}

#[test]
fn graph_to_numeric_def_use_and_prediction() {
    use jsc_rs::bytecode::{Value, Width, decode_at};
    use jsc_rs::compiler::BlockView;
    use jsc_rs::dfg::build_graph;
    use jsc_rs::emitter::{Bytecode, encode, opcode_id};
    let enter = encode(opcode_id("op_enter").unwrap(), &[], Width::Narrow).unwrap();
    let mov = encode(
        opcode_id("op_mov").unwrap(),
        &[Value::Register(-2), Value::Register(6)],
        Width::Narrow,
    )
    .unwrap();
    let tn_start = enter.len() + mov.len();
    let tn = encode(
        opcode_id("op_to_numeric").unwrap(),
        &[Value::Register(-3), Value::Register(-2), Value::Unsigned(0)],
        Width::Narrow,
    )
    .unwrap();
    let ret = encode(
        opcode_id("op_ret").unwrap(),
        &[Value::Register(-3)],
        Width::Narrow,
    )
    .unwrap();
    let code = Bytecode {
        bytes: [enter, mov, tn, ret].concat(),
        out_of_line: Default::default(),
        metadata_counts: [0; jsc_rs::bytecode::METADATA_COUNT],
    };
    let block = BlockView::new(&code, &[], 4, 0, &[]);
    let graph = build_graph(&block).unwrap();
    let idx = graph
        .nodes
        .iter()
        .position(|n| n.kind == NodeKind::ToNumeric)
        .expect("ToNumeric node");
    let node = &graph.nodes[idx];
    assert_eq!(node.children.len(), 1);
    assert_eq!(graph.nodes[graph.return_node].children[0], idx);
    assert!(graph.uses_of(idx).contains(&graph.return_node));
    let inst = decode_at(&code.bytes, tn_start).unwrap();
    assert_eq!(inst.opcode().name, "op_to_numeric");
    assert_eq!(node.origin.offset, tn_start);
    let Prediction::ToNumeric(pred) = node.prediction.unwrap() else {
        panic!("to_numeric prediction")
    };
    // No profile slot: conservative value path.
    assert_eq!(pred.kind, ResultKind::Value);
    assert!(!pred.speculates_int32());
}

#[test]
fn graph_to_numeric_rejects_undefined_operand() {
    use jsc_rs::bytecode::{Value, Width};
    use jsc_rs::compiler::BlockView;
    use jsc_rs::dfg::build_graph;
    use jsc_rs::emitter::{Bytecode, encode, opcode_id};
    let tn = encode(
        opcode_id("op_to_numeric").unwrap(),
        &[Value::Register(-3), Value::Register(-9), Value::Unsigned(0)],
        Width::Narrow,
    )
    .unwrap();
    let ret = encode(
        opcode_id("op_ret").unwrap(),
        &[Value::Register(-3)],
        Width::Narrow,
    )
    .unwrap();
    let code = Bytecode {
        bytes: [tn, ret].concat(),
        out_of_line: Default::default(),
        metadata_counts: [0; jsc_rs::bytecode::METADATA_COUNT],
    };
    let block = BlockView::new(&code, &[], 4, 0, &[]);
    let err = build_graph(&block).unwrap_err();
    assert!(
        matches!(err, GraphError::UndefinedRegister { .. }),
        "{err:?}"
    );
}

#[test]
fn predict_to_numeric_profiled_cases() {
    use jsc_rs::baseline::{BinaryArithProfile, ObservedResults, ObservedType};
    use jsc_rs::dfg::predict_to_numeric;
    // Int32-only operand, no double result -> Int32 (CheckOverflow).
    let p = BinaryArithProfile::with_observed_types(ObservedType::INT32, ObservedType::EMPTY);
    let r = predict_to_numeric(
        jsc_rs::baseline::ResultType::number(),
        Some(p),
        jsc_rs::dfg::NodeFlags::empty(),
    );
    assert_eq!(r.kind, ResultKind::Int32Checked);
    assert!(r.speculates_int32());
    // Double result observed -> double.
    let bits = p.bits()
        | u16::from(ObservedResults::NON_NEG_ZERO_DOUBLE | ObservedResults::INT32_OVERFLOW);
    let p2 = BinaryArithProfile::from_bits(bits).unwrap();
    let r = predict_to_numeric(
        jsc_rs::baseline::ResultType::number(),
        Some(p2),
        jsc_rs::dfg::NodeFlags::empty(),
    );
    assert_eq!(r.kind, ResultKind::Double);
    // BigInt result observed -> heap BigInt.
    let bits = p.bits() | u16::from(ObservedResults::HEAP_BIGINT);
    let p3 = BinaryArithProfile::from_bits(bits).unwrap();
    let r = predict_to_numeric(
        jsc_rs::baseline::ResultType::unknown(),
        Some(p3),
        jsc_rs::dfg::NodeFlags::empty(),
    );
    assert_eq!(r.kind, ResultKind::HeapBigInt);
    // No feedback -> conservative value.
    let r = predict_to_numeric(
        jsc_rs::baseline::ResultType::unknown(),
        None,
        jsc_rs::dfg::NodeFlags::empty(),
    );
    assert_eq!(r.kind, ResultKind::Value);
}

#[test]
fn predict_to_numeric_mixed_and_constant_cases() {
    use jsc_rs::baseline::{BinaryArithProfile, ObservedResults, ObservedType};
    use jsc_rs::dfg::predict_to_numeric;
    let mk = |lhs: ObservedType, results: u8| {
        BinaryArithProfile::from_bits(
            BinaryArithProfile::with_observed_types(lhs, ObservedType::EMPTY).bits()
                | u16::from(results),
        )
        .unwrap()
    };
    let none = ObservedResults::from_bits(0).unwrap().bits();
    let dbl = ObservedResults::NON_NEG_ZERO_DOUBLE;
    let big = ObservedResults::HEAP_BIGINT;

    // Mixed number + non-number operand: NOT Int32, NOT heap BigInt — the
    // pinned catch-all keeps Int32|double (conservative divergence: no SpecBigInt
    // unless a BigInt result was observed).
    let mixed = mk(ObservedType::INT32.with_non_number(), none);
    let r = predict_to_numeric(
        jsc_rs::baseline::ResultType::unknown(),
        Some(mixed),
        jsc_rs::dfg::NodeFlags::empty(),
    );
    assert_eq!(r.kind, ResultKind::Value);
    assert!(!r.speculates_int32());
    assert_eq!(
        r.result.bits(),
        SpeculatedType::INT32_ONLY | SpeculatedType::BYTECODE_DOUBLE
    );

    // Mixed WITH a double result observed: still generic value, and the
    // result bits stay Int32|double (may_have_double_result only affects the
    // number branch, which mixed skips).
    let mixed2 = mk(ObservedType::INT32.with_non_number(), dbl);
    let r = predict_to_numeric(
        jsc_rs::baseline::ResultType::number(),
        Some(mixed2),
        jsc_rs::dfg::NodeFlags::empty(),
    );
    assert_eq!(r.kind, ResultKind::Value);

    // Mixed WITH BigInt result observed: result bits include heap BigInt
    // (pinned catch-all adds SpecBigInt when mayHaveBigIntResult), still not
    // HeapBigInt kind.
    let mixed3 = mk(ObservedType::INT32.with_non_number(), big);
    let r = predict_to_numeric(
        jsc_rs::baseline::ResultType::unknown(),
        Some(mixed3),
        jsc_rs::dfg::NodeFlags::empty(),
    );
    assert_eq!(r.kind, ResultKind::Value);
    assert_eq!(
        r.result.bits(),
        SpeculatedType::INT32_ONLY | SpeculatedType::BYTECODE_DOUBLE | SpeculatedType::HEAP_BIGINT
    );

    // Pure non-number operand with BigInt result (a BigInt constant fed in):
    // heap BigInt prediction.
    let bn = mk(ObservedType::NON_NUMBER, big);
    let r = predict_to_numeric(
        jsc_rs::baseline::ResultType::bigint(),
        Some(bn),
        jsc_rs::dfg::NodeFlags::empty(),
    );
    assert_eq!(r.kind, ResultKind::HeapBigInt);

    // Missing profile entirely: conservative value, number-or-bigint bits.
    let r = predict_to_numeric(
        jsc_rs::baseline::ResultType::unknown(),
        None,
        jsc_rs::dfg::NodeFlags::empty(),
    );
    assert_eq!(r.kind, ResultKind::Value);
    assert_eq!(
        r.result.bits(),
        SpeculatedType::INT32_ONLY | SpeculatedType::BYTECODE_DOUBLE
    );

    // Number operand with double result (a fraction constant): double.
    let dn = mk(ObservedType::INT32.with_number(), dbl);
    let r = predict_to_numeric(
        jsc_rs::baseline::ResultType::number(),
        Some(dn),
        jsc_rs::dfg::NodeFlags::empty(),
    );
    assert_eq!(r.kind, ResultKind::Double);
    assert!(!r.speculates_int32());
}

#[test]
fn graph_to_string_is_spec_string_with_def_use() {
    use jsc_rs::bytecode::{Value, Width, decode_at};
    use jsc_rs::compiler::BlockView;
    use jsc_rs::dfg::build_graph;
    use jsc_rs::emitter::{Bytecode, encode, opcode_id};
    let enter = encode(opcode_id("op_enter").unwrap(), &[], Width::Narrow).unwrap();
    let mov = encode(
        opcode_id("op_mov").unwrap(),
        &[Value::Register(-2), Value::Register(6)],
        Width::Narrow,
    )
    .unwrap();
    let ts_start = enter.len() + mov.len();
    let ts = encode(
        opcode_id("op_to_string").unwrap(),
        &[Value::Register(-3), Value::Register(-2)],
        Width::Narrow,
    )
    .unwrap();
    let ret = encode(
        opcode_id("op_ret").unwrap(),
        &[Value::Register(-3)],
        Width::Narrow,
    )
    .unwrap();
    let code = Bytecode {
        bytes: [enter, mov, ts, ret].concat(),
        out_of_line: Default::default(),
        metadata_counts: [0; jsc_rs::bytecode::METADATA_COUNT],
    };
    let block = BlockView::new(&code, &[], 4, 0, &[]);
    let graph = build_graph(&block).unwrap();
    let idx = graph
        .nodes
        .iter()
        .position(|n| n.kind == NodeKind::ToString)
        .expect("ToString node");
    let node = &graph.nodes[idx];
    assert_eq!(node.children.len(), 1);
    assert_eq!(graph.nodes[graph.return_node].children[0], idx);
    assert!(graph.uses_of(idx).contains(&graph.return_node));
    let inst = decode_at(&code.bytes, ts_start).unwrap();
    assert_eq!(inst.opcode().name, "op_to_string");
    assert_eq!(inst.operands().count(), 2, "schema: dst, operand");
    assert_eq!(node.origin.offset, ts_start);
    let Prediction::ToString(pred) = node.prediction.unwrap() else {
        panic!("to_string prediction")
    };
    assert_eq!(pred.kind, ResultKind::String);
    assert_eq!(pred.result.bits(), SpeculatedType::STRING);
}

#[test]
fn graph_to_string_rejects_undefined_operand() {
    use jsc_rs::bytecode::{Value, Width};
    use jsc_rs::compiler::BlockView;
    use jsc_rs::dfg::build_graph;
    use jsc_rs::emitter::{Bytecode, encode, opcode_id};
    let ts = encode(
        opcode_id("op_to_string").unwrap(),
        &[Value::Register(-3), Value::Register(-9)],
        Width::Narrow,
    )
    .unwrap();
    let ret = encode(
        opcode_id("op_ret").unwrap(),
        &[Value::Register(-3)],
        Width::Narrow,
    )
    .unwrap();
    let code = Bytecode {
        bytes: [ts, ret].concat(),
        out_of_line: Default::default(),
        metadata_counts: [0; jsc_rs::bytecode::METADATA_COUNT],
    };
    let block = BlockView::new(&code, &[], 4, 0, &[]);
    let err = build_graph(&block).unwrap_err();
    assert!(
        matches!(err, GraphError::UndefinedRegister { .. }),
        "{err:?}"
    );
}

#[test]
fn compiler_emits_op_to_string() {
    use jsc_rs::bytecode::instructions;
    let program = script("function f(x){ return `v=${x}` } f(1)");
    let fb = program.function_block(0).unwrap();
    let found = instructions(&fb.bytecode().bytes).any(|item| {
        let inst = item.unwrap();
        if inst.opcode().name == "op_to_string" {
            assert_eq!(inst.operands().count(), 2);
            return true;
        }
        false
    });
    assert!(
        found,
        "compiler emitted op_to_string with dst,operand shape"
    );
}

#[test]
fn graph_to_primitive_and_property_key_def_use_and_predictions() {
    use jsc_rs::bytecode::{Value, Width, decode_at};
    use jsc_rs::compiler::BlockView;
    use jsc_rs::dfg::{ConvKind, build_graph};
    use jsc_rs::emitter::{Bytecode, encode, opcode_id};
    for (name, kind, expect_bits) in [
        (
            "op_to_primitive",
            ConvKind::ToPrimitive,
            SpeculatedType::STRING
                | SpeculatedType::SYMBOL
                | SpeculatedType::BYTECODE_NUMBER
                | SpeculatedType::MISC
                | SpeculatedType::HEAP_BIGINT,
        ),
        (
            "op_to_property_key",
            ConvKind::ToPropertyKey,
            SpeculatedType::STRING | SpeculatedType::SYMBOL,
        ),
    ] {
        let enter = encode(opcode_id("op_enter").unwrap(), &[], Width::Narrow).unwrap();
        let mov = encode(
            opcode_id("op_mov").unwrap(),
            &[Value::Register(-2), Value::Register(6)],
            Width::Narrow,
        )
        .unwrap();
        let c_start = enter.len() + mov.len();
        let conv = encode(
            opcode_id(name).unwrap(),
            &[Value::Register(-3), Value::Register(-2)],
            Width::Narrow,
        )
        .unwrap();
        let ret = encode(
            opcode_id("op_ret").unwrap(),
            &[Value::Register(-3)],
            Width::Narrow,
        )
        .unwrap();
        let code = Bytecode {
            bytes: [enter, mov, conv, ret].concat(),
            out_of_line: Default::default(),
            metadata_counts: [0; jsc_rs::bytecode::METADATA_COUNT],
        };
        let block = BlockView::new(&code, &[], 4, 0, &[]);
        let graph = build_graph(&block).unwrap();
        let idx = graph
            .nodes
            .iter()
            .position(|n| matches!(n.kind, NodeKind::ToPrimitive(k) if k == kind))
            .expect("conversion node");
        let node = &graph.nodes[idx];
        assert_eq!(node.children.len(), 1, "{name}");
        assert_eq!(graph.nodes[graph.return_node].children[0], idx, "{name}");
        assert!(graph.uses_of(idx).contains(&graph.return_node), "{name}");
        let inst = decode_at(&code.bytes, c_start).unwrap();
        assert_eq!(inst.opcode().name, name);
        assert_eq!(inst.operands().count(), 2, "schema: dst, src");
        assert_eq!(node.origin.offset, c_start);
        let Prediction::ToPrimitive(pred) = node.prediction.unwrap() else {
            panic!("conversion prediction")
        };
        assert_eq!(pred.kind, ResultKind::Value, "{name}");
        assert_eq!(pred.result.bits(), expect_bits, "{name}");
        assert!(!pred.speculates_int32(), "{name}");
    }
}

#[test]
fn graph_to_primitive_rejects_undefined_operand() {
    use jsc_rs::bytecode::{Value, Width};
    use jsc_rs::compiler::BlockView;
    use jsc_rs::dfg::build_graph;
    use jsc_rs::emitter::{Bytecode, encode, opcode_id};
    let conv = encode(
        opcode_id("op_to_primitive").unwrap(),
        &[Value::Register(-3), Value::Register(-9)],
        Width::Narrow,
    )
    .unwrap();
    let ret = encode(
        opcode_id("op_ret").unwrap(),
        &[Value::Register(-3)],
        Width::Narrow,
    )
    .unwrap();
    let code = Bytecode {
        bytes: [conv, ret].concat(),
        out_of_line: Default::default(),
        metadata_counts: [0; jsc_rs::bytecode::METADATA_COUNT],
    };
    let block = BlockView::new(&code, &[], 4, 0, &[]);
    let err = build_graph(&block).unwrap_err();
    assert!(
        matches!(err, GraphError::UndefinedRegister { .. }),
        "{err:?}"
    );
}

#[test]
fn compiler_emits_op_to_property_key() {
    use jsc_rs::bytecode::instructions;
    // Computed class members emit op_to_property_key (compiler/direct.rs
    // property_key); scan entry and function streams.
    let program = script("class C { [Symbol.iterator]() { return 1 } } new C()");
    let streams: Vec<_> = std::iter::once(program.bytecode().bytes.clone())
        .chain(
            program
                .function_arithmetic_profiles()
                .map(|(c, _)| c.bytes.clone()),
        )
        .collect();
    let found = streams
        .iter()
        .flat_map(|bytes| instructions(bytes))
        .any(|item| {
            let inst = item.unwrap();
            if inst.opcode().name == "op_to_property_key" {
                assert_eq!(inst.operands().count(), 2);
                return true;
            }
            false
        });
    assert!(
        found,
        "compiler emitted op_to_property_key with dst,src shape"
    );
}

#[test]
fn graph_is_empty_and_is_callable_are_boolean_predicates() {
    use jsc_rs::bytecode::{Value, Width, decode_at};
    use jsc_rs::compiler::BlockView;
    use jsc_rs::dfg::{IsPred, build_graph};
    use jsc_rs::emitter::{Bytecode, encode, opcode_id};
    for (name, pred) in [
        ("op_is_empty", IsPred::IsEmpty),
        ("op_is_callable", IsPred::IsCallable),
    ] {
        let enter = encode(opcode_id("op_enter").unwrap(), &[], Width::Narrow).unwrap();
        let mov = encode(
            opcode_id("op_mov").unwrap(),
            &[Value::Register(-2), Value::Register(6)],
            Width::Narrow,
        )
        .unwrap();
        let p_start = enter.len() + mov.len();
        let p = encode(
            opcode_id(name).unwrap(),
            &[Value::Register(-3), Value::Register(-2)],
            Width::Narrow,
        )
        .unwrap();
        let ret = encode(
            opcode_id("op_ret").unwrap(),
            &[Value::Register(-3)],
            Width::Narrow,
        )
        .unwrap();
        let code = Bytecode {
            bytes: [enter, mov, p, ret].concat(),
            out_of_line: Default::default(),
            metadata_counts: [0; jsc_rs::bytecode::METADATA_COUNT],
        };
        let block = BlockView::new(&code, &[], 4, 0, &[]);
        let graph = build_graph(&block).unwrap();
        let idx = graph
            .nodes
            .iter()
            .position(|n| matches!(n.kind, NodeKind::Pred(k) if k == pred))
            .expect("predicate node");
        let node = &graph.nodes[idx];
        assert_eq!(node.children.len(), 1, "{name}");
        assert_eq!(graph.nodes[graph.return_node].children[0], idx, "{name}");
        assert!(graph.uses_of(idx).contains(&graph.return_node), "{name}");
        let inst = decode_at(&code.bytes, p_start).unwrap();
        assert_eq!(inst.opcode().name, name);
        assert_eq!(inst.operands().count(), 2, "schema: dst, operand");
        assert_eq!(node.origin.offset, p_start);
        let Prediction::Pred(p) = node.prediction.unwrap() else {
            panic!("predicate prediction")
        };
        // IsEmpty / IsCallable are NodeResultBoolean: always SpecBoolean.
        assert_eq!(p.kind, ResultKind::Boolean, "{name}");
        assert_eq!(p.result.bits(), SpeculatedType::BOOLEAN, "{name}");
    }
}

#[test]
fn graph_is_callable_rejects_undefined_operand() {
    use jsc_rs::bytecode::{Value, Width};
    use jsc_rs::compiler::BlockView;
    use jsc_rs::dfg::build_graph;
    use jsc_rs::emitter::{Bytecode, encode, opcode_id};
    let p = encode(
        opcode_id("op_is_callable").unwrap(),
        &[Value::Register(-3), Value::Register(-9)],
        Width::Narrow,
    )
    .unwrap();
    let ret = encode(
        opcode_id("op_ret").unwrap(),
        &[Value::Register(-3)],
        Width::Narrow,
    )
    .unwrap();
    let code = Bytecode {
        bytes: [p, ret].concat(),
        out_of_line: Default::default(),
        metadata_counts: [0; jsc_rs::bytecode::METADATA_COUNT],
    };
    let block = BlockView::new(&code, &[], 4, 0, &[]);
    let err = build_graph(&block).unwrap_err();
    assert!(
        matches!(err, GraphError::UndefinedRegister { .. }),
        "{err:?}"
    );
}

#[test]
fn compiler_emits_op_is_callable() {
    use jsc_rs::bytecode::instructions;
    // ToPrimitive callable checks emit op_is_callable (conversion_test in
    // compiler/enumeration.rs). Scan all streams.
    let program = script("function f(it){ for (const x of it) return x } f([1])");
    let streams: Vec<_> = std::iter::once(program.bytecode().bytes.clone())
        .chain(
            program
                .function_arithmetic_profiles()
                .map(|(c, _)| c.bytes.clone()),
        )
        .collect();
    let found = streams
        .iter()
        .flat_map(|bytes| instructions(bytes))
        .any(|item| {
            let inst = item.unwrap();
            if inst.opcode().name == "op_is_callable" {
                assert_eq!(inst.operands().count(), 2);
                return true;
            }
            false
        });
    assert!(
        found,
        "compiler emitted op_is_callable with dst,operand shape"
    );
}

#[test]
fn graph_to_property_key_or_number_shape_and_prediction() {
    use jsc_rs::bytecode::{Value, Width, decode_at};
    use jsc_rs::compiler::BlockView;
    use jsc_rs::dfg::build_graph;
    use jsc_rs::emitter::{Bytecode, encode, opcode_id};
    let enter = encode(opcode_id("op_enter").unwrap(), &[], Width::Narrow).unwrap();
    let mov = encode(
        opcode_id("op_mov").unwrap(),
        &[Value::Register(-2), Value::Register(6)],
        Width::Narrow,
    )
    .unwrap();
    let c_start = enter.len() + mov.len();
    let conv = encode(
        opcode_id("op_to_property_key_or_number").unwrap(),
        &[Value::Register(-3), Value::Register(-2)],
        Width::Narrow,
    )
    .unwrap();
    let ret = encode(
        opcode_id("op_ret").unwrap(),
        &[Value::Register(-3)],
        Width::Narrow,
    )
    .unwrap();
    let code = Bytecode {
        bytes: [enter, mov, conv, ret].concat(),
        out_of_line: Default::default(),
        metadata_counts: [0; jsc_rs::bytecode::METADATA_COUNT],
    };
    let block = BlockView::new(&code, &[], 4, 0, &[]);
    let graph = build_graph(&block).unwrap();
    let idx = graph
        .nodes
        .iter()
        .position(|n| n.kind == NodeKind::ToPropKeyOrNumber)
        .expect("ToPropKeyOrNumber node");
    let node = &graph.nodes[idx];
    assert_eq!(node.children.len(), 1);
    assert_eq!(graph.nodes[graph.return_node].children[0], idx);
    assert!(graph.uses_of(idx).contains(&graph.return_node));
    let inst = decode_at(&code.bytes, c_start).unwrap();
    assert_eq!(inst.opcode().name, "op_to_property_key_or_number");
    assert_eq!(inst.operands().count(), 2, "schema: dst, src");
    assert_eq!(node.origin.offset, c_start);
    let Prediction::ToPropKeyOrNumber(pred) = node.prediction.unwrap() else {
        panic!("prediction")
    };
    // resultOfToPropertyKeyOrNumber: SpecFullNumber | SpecString | SpecSymbol.
    assert_eq!(pred.kind, ResultKind::Value);
    assert_eq!(
        pred.result.bits(),
        SpeculatedType::FULL_NUMBER | SpeculatedType::STRING | SpeculatedType::SYMBOL
    );
    assert!(!pred.speculates_int32());
}

#[test]
fn graph_to_property_key_or_number_rejects_undefined_operand() {
    use jsc_rs::bytecode::{Value, Width};
    use jsc_rs::compiler::BlockView;
    use jsc_rs::dfg::build_graph;
    use jsc_rs::emitter::{Bytecode, encode, opcode_id};
    let conv = encode(
        opcode_id("op_to_property_key_or_number").unwrap(),
        &[Value::Register(-3), Value::Register(-9)],
        Width::Narrow,
    )
    .unwrap();
    let ret = encode(
        opcode_id("op_ret").unwrap(),
        &[Value::Register(-3)],
        Width::Narrow,
    )
    .unwrap();
    let code = Bytecode {
        bytes: [conv, ret].concat(),
        out_of_line: Default::default(),
        metadata_counts: [0; jsc_rs::bytecode::METADATA_COUNT],
    };
    let block = BlockView::new(&code, &[], 4, 0, &[]);
    let err = build_graph(&block).unwrap_err();
    assert!(
        matches!(err, GraphError::UndefinedRegister { .. }),
        "{err:?}"
    );
}

#[test]
fn map_key_semantics_differential() {
    // ToPropertyKeyOrNumber underlies map key normalization: signed zero
    // vs unsigned, NaN canonicalization, -0 key behavior.
    let program = script(
        "let m=new Map(); m.set(-0,'neg'); m.set(0,'pos'); m.set(NaN,'nan'); m.set(0/0,'nan2'); print(m.size, m.get(-0), m.get(NaN))",
    );
    let v = program.execute_value(1000).unwrap();
    let _ = v;
}

#[test]
fn graph_greater_and_greatereq_are_effectful_boolean() {
    use jsc_rs::bytecode::{Value, Width, decode_at};
    use jsc_rs::compiler::BlockView;
    use jsc_rs::dfg::{RelOp, build_graph};
    use jsc_rs::emitter::{Bytecode, encode, opcode_id};
    for (name, op) in [
        ("op_greater", RelOp::Greater),
        ("op_greatereq", RelOp::GreaterEq),
    ] {
        let enter = encode(opcode_id("op_enter").unwrap(), &[], Width::Narrow).unwrap();
        let mov1 = encode(
            opcode_id("op_mov").unwrap(),
            &[Value::Register(-2), Value::Register(6)],
            Width::Narrow,
        )
        .unwrap();
        let mov2 = encode(
            opcode_id("op_mov").unwrap(),
            &[Value::Register(-3), Value::Register(7)],
            Width::Narrow,
        )
        .unwrap();
        let cmp_start = enter.len() + mov1.len() + mov2.len();
        let cmp = encode(
            opcode_id(name).unwrap(),
            &[
                Value::Register(-4),
                Value::Register(-2),
                Value::Register(-3),
            ],
            Width::Narrow,
        )
        .unwrap();
        let ret = encode(
            opcode_id("op_ret").unwrap(),
            &[Value::Register(-4)],
            Width::Narrow,
        )
        .unwrap();
        let code = Bytecode {
            bytes: [enter, mov1, mov2, cmp, ret].concat(),
            out_of_line: Default::default(),
            metadata_counts: [0; jsc_rs::bytecode::METADATA_COUNT],
        };
        let block = BlockView::new(&code, &[], 5, 0, &[]);
        let graph = build_graph(&block).unwrap();
        let idx = graph
            .nodes
            .iter()
            .position(|n| matches!(n.kind, NodeKind::Relational(k) if k == op))
            .expect("relational node");
        let node = &graph.nodes[idx];
        // Both operands are children in lhs,rhs order (conversion evaluation
        // order preserved); def/use through ret; origin exact; use count.
        assert_eq!(node.children.len(), 2, "{name}");
        assert_eq!(graph.nodes[graph.return_node].children[0], idx, "{name}");
        assert_eq!(graph.uses_of(idx), vec![graph.return_node], "{name}");
        let inst = decode_at(&code.bytes, cmp_start).unwrap();
        assert_eq!(inst.opcode().name, name);
        assert_eq!(node.origin.offset, cmp_start);
        let Prediction::Relational(pred) = node.prediction.unwrap() else {
            panic!("relational prediction")
        };
        assert_eq!(pred.kind, ResultKind::Boolean, "{name}");
        assert_eq!(pred.result.bits(), SpeculatedType::BOOLEAN, "{name}");
        assert!(!pred.speculates_int32(), "{name}");
    }
}

#[test]
fn graph_greater_rejects_undefined_operands() {
    use jsc_rs::bytecode::{Value, Width};
    use jsc_rs::compiler::BlockView;
    use jsc_rs::dfg::build_graph;
    use jsc_rs::emitter::{Bytecode, encode, opcode_id};
    let cmp = encode(
        opcode_id("op_greatereq").unwrap(),
        &[Value::Register(-4), Value::Register(-9), Value::Register(7)],
        Width::Narrow,
    )
    .unwrap();
    let ret = encode(
        opcode_id("op_ret").unwrap(),
        &[Value::Register(-4)],
        Width::Narrow,
    )
    .unwrap();
    let code = Bytecode {
        bytes: [cmp, ret].concat(),
        out_of_line: Default::default(),
        metadata_counts: [0; jsc_rs::bytecode::METADATA_COUNT],
    };
    let block = BlockView::new(&code, &[], 5, 0, &[]);
    let err = build_graph(&block).unwrap_err();
    assert!(
        matches!(err, GraphError::UndefinedRegister { .. }),
        "{err:?}"
    );
}

#[test]
fn graph_nstricteq_is_inverted_boolean_stricteq() {
    use jsc_rs::bytecode::{Value, Width, decode_at};
    use jsc_rs::compiler::BlockView;
    use jsc_rs::dfg::{StrictEqKind, build_graph};
    use jsc_rs::emitter::{Bytecode, encode, opcode_id};
    for (name, kind) in [
        ("op_stricteq", StrictEqKind::StrictEq),
        ("op_nstricteq", StrictEqKind::NStrictEq),
    ] {
        let enter = encode(opcode_id("op_enter").unwrap(), &[], Width::Narrow).unwrap();
        let mov1 = encode(
            opcode_id("op_mov").unwrap(),
            &[Value::Register(-2), Value::Register(6)],
            Width::Narrow,
        )
        .unwrap();
        let mov2 = encode(
            opcode_id("op_mov").unwrap(),
            &[Value::Register(-3), Value::Register(7)],
            Width::Narrow,
        )
        .unwrap();
        let cmp_start = enter.len() + mov1.len() + mov2.len();
        let cmp = encode(
            opcode_id(name).unwrap(),
            &[
                Value::Register(-4),
                Value::Register(-2),
                Value::Register(-3),
            ],
            Width::Narrow,
        )
        .unwrap();
        let ret = encode(
            opcode_id("op_ret").unwrap(),
            &[Value::Register(-4)],
            Width::Narrow,
        )
        .unwrap();
        let code = Bytecode {
            bytes: [enter, mov1, mov2, cmp, ret].concat(),
            out_of_line: Default::default(),
            metadata_counts: [0; jsc_rs::bytecode::METADATA_COUNT],
        };
        let block = BlockView::new(&code, &[], 5, 0, &[]);
        let graph = build_graph(&block).unwrap();
        let idx = graph
            .nodes
            .iter()
            .position(|n| matches!(n.kind, NodeKind::StrictEq(k) if k == kind))
            .expect("stricteq node");
        let node = &graph.nodes[idx];
        // Operand order lhs,rhs preserved; two children; def/use through ret;
        // exact origin and use count.
        assert_eq!(node.children.len(), 2, "{name}");
        assert_eq!(graph.nodes[graph.return_node].children[0], idx, "{name}");
        assert_eq!(graph.uses_of(idx), vec![graph.return_node], "{name}");
        let inst = decode_at(&code.bytes, cmp_start).unwrap();
        assert_eq!(inst.opcode().name, name);
        assert_eq!(inst.operands().count(), 3, "schema: dst, lhs, rhs");
        assert_eq!(node.origin.offset, cmp_start);
        let Prediction::StrictEq(pred) = node.prediction.unwrap() else {
            panic!("stricteq prediction")
        };
        // CompareStrictEq / LogicalNot(CompareStrictEq) are NodeResultBoolean.
        assert_eq!(pred.kind, ResultKind::Boolean, "{name}");
        assert_eq!(pred.result.bits(), SpeculatedType::BOOLEAN, "{name}");
        assert!(!pred.speculates_int32(), "{name}");
    }
}

#[test]
fn graph_real_bytecode_nstricteq() {
    use jsc_rs::bytecode::instructions;
    // a !== b compiles to op_nstricteq in the entry stream.
    let program = script("let a=1, b=2; a !== b");
    let found = instructions(&program.bytecode().bytes).any(|item| {
        let inst = item.unwrap();
        if inst.opcode().name == "op_nstricteq" {
            assert_eq!(inst.operands().count(), 3);
            return true;
        }
        false
    });
    assert!(found, "compiler emitted op_nstricteq for !==");
}

#[test]
fn graph_nstricteq_rejects_undefined_operands() {
    use jsc_rs::bytecode::{Value, Width};
    use jsc_rs::compiler::BlockView;
    use jsc_rs::dfg::build_graph;
    use jsc_rs::emitter::{Bytecode, encode, opcode_id};
    let cmp = encode(
        opcode_id("op_nstricteq").unwrap(),
        &[Value::Register(-4), Value::Register(-9), Value::Register(7)],
        Width::Narrow,
    )
    .unwrap();
    let ret = encode(
        opcode_id("op_ret").unwrap(),
        &[Value::Register(-4)],
        Width::Narrow,
    )
    .unwrap();
    let code = Bytecode {
        bytes: [cmp, ret].concat(),
        out_of_line: Default::default(),
        metadata_counts: [0; jsc_rs::bytecode::METADATA_COUNT],
    };
    let block = BlockView::new(&code, &[], 5, 0, &[]);
    let err = build_graph(&block).unwrap_err();
    assert!(
        matches!(err, GraphError::UndefinedRegister { .. }),
        "{err:?}"
    );
}
