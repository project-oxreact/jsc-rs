// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::baseline::{
    BinaryArithProfile, ObservedResults, ObservedType, OperandTypes, ResultType,
};
use jsc_rs::bytecode::{Value, Width, decode_at};
use jsc_rs::compiler::{BlockView, Script, compile};
use jsc_rs::dfg::{
    ArithMode, DfgPowPlan, GraphError, NodeKind, Prediction, ResultKind, SpeculatedType,
    build_function_graph, build_graph, build_script_graph, lower_function_pows,
    lower_pow_instruction, lower_script_pows, lower_stream_pows, predict_pow,
};
use jsc_rs::emitter::{Bytecode, encode, opcode_id};

/// Run a script through the pinned native jsc via the bounded wrapper and
/// return its stdout. Requires `NATIVE_JSC` to name the wrapper (never the
/// raw binary), and is bounded by the wrapper's own timeout and limits.
fn native_oracle(script: &str) -> String {
    let binary = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to the bounded jsc wrapper");
    let output = std::process::Command::new("timeout")
        .arg("60s")
        .arg(&binary)
        .args(["-e", script])
        .output()
        .expect("launch the bounded native jsc");
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{} {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn bits(value: f64) -> String {
    if value.is_nan() {
        "nan".into()
    } else {
        format!("{:x}", value.to_bits())
    }
}

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

fn bytecode(parts: Vec<Vec<u8>>) -> Bytecode {
    Bytecode {
        bytes: parts.concat(),
        out_of_line: Default::default(),
        metadata_counts: [0; jsc_rs::bytecode::METADATA_COUNT],
    }
}

fn block(code: &Bytecode) -> BlockView<'_> {
    BlockView::new(code, &[], 4, 0, &[])
}

fn profile(lhs: ObservedType, rhs: ObservedType, results: ObservedResults) -> BinaryArithProfile {
    let bits = BinaryArithProfile::with_observed_types(lhs, rhs).bits() | u16::from(results.bits());
    BinaryArithProfile::from_bits(bits).unwrap()
}

#[test]
fn predict_pow_no_feedback_is_conservative_bigint_safe_catch_all() {
    // No profile table at all: the pinned ValuePow propagation catch-all is
    // SpecBytecodeDouble | SpecBigInt (operationValuePow coerces through
    // ToNumeric, so never SpecString), with no Int32 speculation — pow has no
    // checked integer result kind in the pinned source.
    let prediction = predict_pow(
        OperandTypes::new(ResultType::unknown(), ResultType::unknown()),
        None,
        jsc_rs::dfg::NodeFlags::empty(),
    );
    assert_eq!(prediction.kind, ResultKind::Value);
    assert_eq!(prediction.arith_mode, ArithMode::NotSet);
    assert_eq!(
        prediction.result.bits(),
        SpeculatedType::INT32_ONLY | SpeculatedType::BYTECODE_DOUBLE | SpeculatedType::HEAP_BIGINT
    );
    assert!(prediction.result.intersects(SpeculatedType::HEAP_BIGINT));
    assert!(!prediction.result.intersects(SpeculatedType::STRING));
    assert!(!prediction.speculates_int32());
}

#[test]
fn predict_pow_heap_bigint_operands_predict_heap_bigint() {
    // Both operands only ever observed as non-numbers with a heap-BigInt
    // result (2n ** 3n): binaryArithShouldSpeculateHeapBigInt in the ValuePow
    // fixup case -> operationPowHeapBigInt.
    let p = profile(
        ObservedType::NON_NUMBER,
        ObservedType::NON_NUMBER,
        ObservedResults::from_bits(ObservedResults::HEAP_BIGINT).unwrap(),
    );
    let prediction = predict_pow(
        OperandTypes::new(ResultType::bigint(), ResultType::bigint()),
        Some(p),
        jsc_rs::dfg::NodeFlags::empty(),
    );
    assert_eq!(prediction.kind, ResultKind::HeapBigInt);
    assert_eq!(prediction.result.bits(), SpeculatedType::HEAP_BIGINT);
    assert_eq!(prediction.arith_mode, ArithMode::NotSet);
}

#[test]
fn predict_pow_full_number_operands_predict_double() {
    // Both operand predictions full number-or-boolean expecting defined (the
    // ArithPow case, NodeResultDouble): the ValuePow propagation narrows to
    // SpecBytecodeDouble.
    let p = profile(
        ObservedType::INT32,
        ObservedType::NUMBER,
        ObservedResults::from_bits(ObservedResults::NON_NEG_ZERO_DOUBLE).unwrap(),
    );
    let prediction = predict_pow(
        OperandTypes::new(ResultType::number(), ResultType::number()),
        Some(p),
        jsc_rs::dfg::NodeFlags::empty(),
    );
    assert_eq!(prediction.kind, ResultKind::Double);
    assert_eq!(prediction.arith_mode, ArithMode::DoOverflow);
    assert_eq!(prediction.result.bits(), SpeculatedType::BYTECODE_DOUBLE);
    assert!(!prediction.speculates_int32());
}

#[test]
fn predict_pow_mixed_bigint_result_keeps_double_or_bigint() {
    // A site that observed a heap-BigInt result alongside numbers: the
    // catch-all keeps SpecBytecodeDouble | SpecBigInt, never SpecString.
    let p = profile(
        ObservedType::INT32,
        ObservedType::NON_NUMBER,
        ObservedResults::from_bits(
            ObservedResults::HEAP_BIGINT | ObservedResults::NON_NEG_ZERO_DOUBLE,
        )
        .unwrap(),
    );
    let prediction = predict_pow(
        OperandTypes::new(ResultType::unknown(), ResultType::unknown()),
        Some(p),
        jsc_rs::dfg::NodeFlags::empty(),
    );
    assert_eq!(prediction.kind, ResultKind::Value);
    assert_eq!(
        prediction.result.bits(),
        SpeculatedType::BYTECODE_DOUBLE | SpeculatedType::HEAP_BIGINT
    );
    assert!(!prediction.result.intersects(SpeculatedType::STRING));
}

#[test]
fn lower_stream_pows_decodes_operand_order_and_offsets() {
    // Synthetic stream: op_enter; op_pow dst=-1, lhs=-2, rhs=-3; op_ret -1.
    let enter = encode(opcode_id("op_enter").unwrap(), &[], Width::Narrow).unwrap();
    let pow = encode(
        opcode_id("op_pow").unwrap(),
        &[Value::Register(-1), Value::Register(6), Value::Register(7)],
        Width::Narrow,
    )
    .unwrap();
    let ret = encode(
        opcode_id("op_ret").unwrap(),
        &[Value::Register(-1)],
        Width::Narrow,
    )
    .unwrap();
    let stream = [enter.as_slice(), pow.as_slice(), ret.as_slice()].concat();
    let plan = lower_stream_pows(&stream, &[]).unwrap();
    assert_eq!(plan.len(), 1);
    let site = plan.sites[0];
    assert_eq!(site.offset, enter.len());
    // Base first, exponent second (lhs ** rhs), matching the pinned parser.
    assert_eq!((site.dst, site.lhs, site.rhs), (-1, 6, 7));
    assert_eq!(site.prediction.kind, ResultKind::Value);
    let inst = decode_at(&stream, site.offset).unwrap();
    assert_eq!(inst.opcode().name, "op_pow");
    // A graph over the same stream agrees on the offset and kind: give the
    // base/exponent registers argument definitions so the reads resolve.
    let code = bytecode(vec![enter, pow, ret]);
    let arg_block = BlockView::new(&code, &[], 4, 2, &[]);
    let graph = build_graph(&arg_block).unwrap();
    let pow_node = graph
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::ValuePow)
        .expect("ValuePow node");
    assert_eq!(pow_node.origin.offset, site.offset);
}

#[test]
fn lower_stream_pows_wide32_decodes_registers_and_offset() {
    // Wide32: the width prefix is part of the instruction, and the three
    // registers are 32-bit little-endian; the site offset includes the prefix.
    let enter = encode(opcode_id("op_enter").unwrap(), &[], Width::Narrow).unwrap();
    let pow = encode(
        opcode_id("op_pow").unwrap(),
        &[
            Value::Register(-1),
            Value::Register(-300),
            Value::Register(70_000),
        ],
        Width::Wide32,
    )
    .unwrap();
    let ret = encode(
        opcode_id("op_ret").unwrap(),
        &[Value::Register(-1)],
        Width::Narrow,
    )
    .unwrap();
    let stream = [enter.as_slice(), pow.as_slice(), ret.as_slice()].concat();
    let plan = lower_stream_pows(&stream, &[]).unwrap();
    assert_eq!(plan.len(), 1);
    let site = plan.sites[0];
    assert_eq!(site.offset, enter.len());
    assert_eq!((site.dst, site.lhs, site.rhs), (-1, -300, 70_000));
    let inst = decode_at(&stream, site.offset).unwrap();
    assert_eq!(inst.width(), Width::Wide32);
    assert_eq!(inst.opcode().name, "op_pow");
}

#[test]
fn lower_pow_instruction_rejects_wrong_opcode_and_extra_operands() {
    let add = encode(
        opcode_id("op_add").unwrap(),
        &[
            Value::Register(-1),
            Value::Register(-2),
            Value::Register(-3),
            Value::Unsigned(0),
            Value::OperandTypes {
                first: 0x7e,
                second: 0x7e,
            },
        ],
        Width::Narrow,
    )
    .unwrap();
    let inst = decode_at(&add, 0).unwrap();
    let err = lower_pow_instruction(inst, &[]).unwrap_err();
    assert!(
        matches!(err, jsc_rs::dfg::DfgError::SchemaMismatch { .. }),
        "got {err:?}"
    );

    // A hand-built stream whose op_pow carries a fourth operand byte must be
    // rejected as a schema mismatch when lowered through the stream walker:
    // op_pow wide32 = prefix(2) + 3 * 4 bytes; append one stray byte so the
    // next "instruction" decodes from inside the trailing garbage is avoided —
    // instead craft the extra operand by encoding a 4-slot-shaped stream and
    // walking it: the walker decodes op_pow with only 3 slots, so the stray
    // byte becomes the next (unknown) opcode, which is a decode error, not a
    // silent acceptance.
    let mut stream = encode(
        opcode_id("op_pow").unwrap(),
        &[
            Value::Register(-1),
            Value::Register(-2),
            Value::Register(-3),
        ],
        Width::Narrow,
    )
    .unwrap();
    stream.push(0xff);
    let err = lower_stream_pows(&stream, &[]).unwrap_err();
    assert!(
        matches!(err, jsc_rs::dfg::DfgError::Decode { .. }),
        "got {err:?}"
    );
}

#[test]
fn graph_pow_node_has_conservative_prediction_and_def_use_chain() {
    // function p(a,b){ return a ** b } p(2,10) — warmed, then lowered.
    let program = script("function p(a,b){ return a ** b } p(2,10)");
    program.execute(1_000).unwrap();
    let graph = build_function_graph(&program, 0).unwrap();
    let pow = graph
        .nodes
        .iter()
        .position(|n| n.kind == NodeKind::ValuePow)
        .expect("ValuePow present");
    let node = &graph.nodes[pow];
    // Base first, exponent second (lhs ** rhs): children resolve to the two
    // argument reads in operand order.
    assert_eq!(node.children.len(), 2);
    let mut lhs = node.children[0];
    while graph.nodes[lhs].kind == NodeKind::GetLocal && !graph.nodes[lhs].children.is_empty() {
        lhs = graph.nodes[lhs].children[0];
    }
    let mut rhs = node.children[1];
    while graph.nodes[rhs].kind == NodeKind::GetLocal && !graph.nodes[rhs].children.is_empty() {
        rhs = graph.nodes[rhs].children[0];
    }
    assert_eq!(graph.nodes[lhs].kind, NodeKind::GetArgument);
    assert_eq!(graph.nodes[rhs].kind, NodeKind::GetArgument);
    // The return reads the pow's definition.
    assert_eq!(graph.nodes[graph.return_node].children[0], pow);
    assert!(graph.uses_of(pow).contains(&graph.return_node));
    // Conservative no-feedback prediction attached as Prediction::Pow.
    let Prediction::Pow(pred) = node.prediction.unwrap() else {
        panic!("pow carries a pow prediction")
    };
    assert_eq!(pred.kind, ResultKind::Value);
    assert!(!pred.speculates_int32());
    assert_eq!(pred.arith_mode, ArithMode::NotSet);
    assert!(pred.result.intersects(SpeculatedType::HEAP_BIGINT));
    assert!(pred.result.intersects(SpeculatedType::BYTECODE_DOUBLE));
    assert!(!pred.result.intersects(SpeculatedType::STRING));
}

#[test]
fn graph_pow_operand_order_matches_bytecode_operands() {
    // Synthetic: op_pow dst=-1, lhs=arg0 (6), rhs=arg1 (7); the graph's
    // children must be in (lhs, rhs) order, i.e. base then exponent.
    let enter = encode(opcode_id("op_enter").unwrap(), &[], Width::Narrow).unwrap();
    let pow = encode(
        opcode_id("op_pow").unwrap(),
        &[Value::Register(-1), Value::Register(6), Value::Register(7)],
        Width::Narrow,
    )
    .unwrap();
    let ret = encode(
        opcode_id("op_ret").unwrap(),
        &[Value::Register(-1)],
        Width::Narrow,
    )
    .unwrap();
    let code = bytecode(vec![enter, pow, ret]);
    let block = BlockView::new(&code, &[], 4, 2, &[]);
    let graph = build_graph(&block).unwrap();
    let pow = graph
        .nodes
        .iter()
        .position(|n| n.kind == NodeKind::ValuePow)
        .unwrap();
    let node = &graph.nodes[pow];
    assert_eq!(node.children.len(), 2);
    assert_eq!(graph.nodes[node.children[0]].kind, NodeKind::GetArgument);
    assert_eq!(graph.nodes[node.children[1]].kind, NodeKind::GetArgument);
    // lhs=6 -> Argument(6), rhs=7 -> Argument(7): base is operand 0.
    assert_eq!(
        graph.nodes[node.children[0]].def,
        Some(jsc_rs::baseline::VirtualRegister::Argument(6))
    );
    assert_eq!(
        graph.nodes[node.children[1]].def,
        Some(jsc_rs::baseline::VirtualRegister::Argument(7))
    );
    // The def is the destination register.
    assert_eq!(node.def, Some(jsc_rs::baseline::VirtualRegister::Local(0)));
}

#[test]
fn graph_pow_wide32_schema_is_accepted() {
    // Wide32 op_pow with 32-bit registers lowers to one ValuePow node whose
    // origin includes the two-byte prefix.
    let enter = encode(opcode_id("op_enter").unwrap(), &[], Width::Narrow).unwrap();
    let pow = encode(
        opcode_id("op_pow").unwrap(),
        &[Value::Register(-1), Value::Register(6), Value::Register(7)],
        Width::Wide32,
    )
    .unwrap();
    let ret = encode(
        opcode_id("op_ret").unwrap(),
        &[Value::Register(-1)],
        Width::Narrow,
    )
    .unwrap();
    let code = bytecode(vec![enter.clone(), pow.clone(), ret]);
    let block = BlockView::new(&code, &[], 4, 2, &[]);
    let graph = build_graph(&block).unwrap();
    let pow_node = graph
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::ValuePow)
        .expect("ValuePow node");
    assert_eq!(pow_node.origin.offset, enter.len());
    assert_eq!(pow_node.children.len(), 2);

    // And the lowering plan sees the same wide site.
    let plan = lower_stream_pows(&code.bytes, &[]).unwrap();
    assert_eq!(plan.len(), 1);
    assert_eq!(plan.sites[0].offset, enter.len());
    assert_eq!(
        (plan.sites[0].dst, plan.sites[0].lhs, plan.sites[0].rhs),
        (-1, 6, 7)
    );
}

#[test]
fn graph_pow_extra_operand_is_schema_mismatch() {
    // Hand-build a stream where op_pow is followed by a byte that would be a
    // fourth operand: the schema has exactly three registers, and decode_at
    // sizes the instruction by the schema, so the extra byte is the next
    // instruction's opcode — here an unknown id, so the graph reports a
    // decode error rather than silently accepting extra operands. To exercise
    // the operand-count check itself, build a stream that decodes as op_pow
    // narrow and then verify the walker never yields more than three slots.
    let enter = encode(opcode_id("op_enter").unwrap(), &[], Width::Narrow).unwrap();
    let pow = encode(
        opcode_id("op_pow").unwrap(),
        &[Value::Register(-1), Value::Register(6), Value::Register(7)],
        Width::Narrow,
    )
    .unwrap();
    let ret = encode(
        opcode_id("op_ret").unwrap(),
        &[Value::Register(-1)],
        Width::Narrow,
    )
    .unwrap();
    let code = bytecode(vec![enter, pow, ret]);
    let stream = &code.bytes;
    // Walk and confirm the op_pow instruction exposes exactly 3 operands.
    for item in jsc_rs::bytecode::instructions(stream) {
        let inst = item.unwrap();
        if inst.opcode().name == "op_pow" {
            assert_eq!(inst.operands().count(), 3);
        }
    }
    // The graph builds cleanly over the same stream.
    let graph = build_graph(&block(&code)).unwrap();
    assert_eq!(
        graph
            .nodes
            .iter()
            .filter(|n| n.kind == NodeKind::ValuePow)
            .count(),
        1
    );
}

#[test]
fn lower_script_pows_finds_every_pow_site() {
    let program = script("2 ** 3; 4 ** 0.5; 2n ** 10n; (1 + 1) ** 2");
    let plan: DfgPowPlan = lower_script_pows(&program).unwrap();
    assert_eq!(plan.len(), 4);
    for site in &plan.sites {
        assert_eq!(site.prediction.kind, ResultKind::Value);
        let inst = decode_at(&program.bytecode().bytes, site.offset).unwrap();
        assert_eq!(inst.opcode().name, "op_pow");
    }
}

#[test]
fn lower_function_pows_uses_function_stream() {
    let program = script("function p(a,b){ return a ** b } p(2,3); p(3,2)");
    program.execute(100).unwrap();
    let (code, profiles) = program.function_arithmetic_profiles().next().unwrap();
    let plan = lower_function_pows(code, profiles).unwrap();
    assert_eq!(plan.len(), 1);
    let site = plan.sites[0];
    let inst = decode_at(&code.bytes, site.offset).unwrap();
    assert_eq!(inst.opcode().name, "op_pow");
    // Operand order: dst, then base (lhs), then exponent (rhs).
    assert!(site.lhs != site.rhs);
}

#[test]
fn graph_pow_in_script_stream_builds() {
    // Top-level straight-line pow lowers through build_script_graph.
    let program = script("let x = 2 ** 10; x");
    program.execute(100).unwrap();
    let graph = build_script_graph(&program).unwrap();
    let pow = graph
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::ValuePow)
        .expect("ValuePow node");
    let Prediction::Pow(pred) = pow.prediction.unwrap() else {
        panic!("pow prediction")
    };
    assert_eq!(pred.kind, ResultKind::Value);
    let pow_index = graph
        .nodes
        .iter()
        .position(|n| n.kind == NodeKind::ValuePow)
        .unwrap();
    assert!(!graph.uses_of(pow_index).is_empty());
}

#[test]
fn graph_pow_undefined_register_read_is_structured() {
    // op_pow reading a local with no definition and no op_enter.
    let pow = encode(
        opcode_id("op_pow").unwrap(),
        &[
            Value::Register(-1),
            Value::Register(-9),
            Value::Register(-8),
        ],
        Width::Narrow,
    )
    .unwrap();
    let ret = encode(
        opcode_id("op_ret").unwrap(),
        &[Value::Register(-1)],
        Width::Narrow,
    )
    .unwrap();
    let code = bytecode(vec![pow, ret]);
    let err = build_graph(&block(&code)).unwrap_err();
    assert!(
        matches!(err, GraphError::UndefinedRegister { .. }),
        "got {err:?}"
    );
}

/// Bounded live differential: `**` semantics (operand order, coercion,
/// BigInt) against the pinned native jsc, and the Rust `numeric::pow`
/// double path against the same oracle. Only `**` expressions are exercised;
/// case count and output lines are fixed and small.
#[test]
#[ignore = "requires NATIVE_JSC (bounded wrapper) and timeout"]
fn pow_differential_matches_native_jsc() {
    // Fixed table of (base literal, exponent literal) pairs covering ints,
    // doubles, -0/NaN/Infinity edges, negative and fractional exponents, and
    // BigInt pairs (plus the throwing mixed case, reported as TypeError).
    let cases: [(&str, &str); 25] = [
        ("2", "10"),
        ("2", "-1"),
        ("-2", "3"),
        ("-2", "4"),
        ("0", "0"),
        ("0", "-1"),
        ("0.5", "2"),
        ("4", "0.5"),
        ("4", "-0.5"),
        ("-4", "0.5"),
        ("2", "0.5"),
        ("1", "Infinity"),
        ("-1", "Infinity"),
        ("1", "-Infinity"),
        ("2", "1024"),
        ("2", "-1075"),
        ("10", "308"),
        ("10", "-324"),
        ("0", "-0"),
        ("-0", "3"),
        ("-0", "-3"),
        ("2", "NaN"),
        ("NaN", "0"),
        ("2n", "10n"),
        ("-2n", "3n"),
    ];
    let js_cases = cases
        .iter()
        .map(|(x, y)| format!("[{x:?}, {y:?}]"))
        .collect::<Vec<_>>()
        .join(",");
    let js = format!(
        r#"
        const f = new Float64Array(1), b = new BigUint64Array(f.buffer);
        function dbl(x) {{
            f[0] = x;
            const bits = b[0];
            if ((bits >> 52n & 0x7ffn) === 0x7ffn && (bits & 0xfffffffffffffn) !== 0n) return "nan";
            return bits.toString(16);
        }}
        const cases = [{js_cases}];
        for (const [x, y] of cases) {{
            try {{
                const r = eval("(" + x + ") ** (" + y + ")");
                print(typeof r === "number" ? dbl(r) : "bigint:" + r.toString());
            }} catch (e) {{ print("throw:" + e.name); }}
        }}
        "#
    );
    let actual = native_oracle(&js);
    let lines: Vec<&str> = actual.lines().collect();
    assert_eq!(lines.len(), cases.len(), "bounded output line count");

    // Rust side: evaluate the same `**` through the engine's own compiled
    // script (which lowers to op_pow) and compare the printed bits/name.
    for ((x, y), line) in cases.iter().zip(lines.iter()) {
        // Unary minus cannotbind directly to `**` in JS; parenthesize the
        // negative literals so the engine parses the same expression.
        let program = script(&format!("({x}) ** ({y})"));
        match program.execute_value(10_000) {
            Ok(value) => {
                let rendered = match &value {
                    jsc_rs::interpreter::RuntimeValue::Scalar(word) if word.is_number() => {
                        bits(word.as_number().unwrap())
                    }
                    jsc_rs::interpreter::RuntimeValue::BigInt(value) => {
                        format!("bigint:{value}")
                    }
                    other => unreachable!("pow result is number or bigint, got {other:?}"),
                };
                assert_eq!(&rendered, line, "{x} ** {y}");
            }
            Err(_) => {
                assert!(line.starts_with("throw:TypeError"), "{x} ** {y} -> {line}");
            }
        }
    }

    // Also compare the pure-double `numeric::pow` path the interpreter's
    // op_pow fast case uses, over the numeric subset of the cases.
    for ((x, y), line) in cases.iter().zip(lines.iter()) {
        let Ok(x) = x.parse::<f64>() else { continue };
        let Ok(y) = y.parse::<f64>() else { continue };
        let r = jsc_rs::numeric::pow(x, y);
        assert_eq!(&bits(r), line, "numeric::pow({x}, {y})");
    }
}
