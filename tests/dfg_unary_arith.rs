// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::baseline::{BinaryArithProfile, ObservedResults, ObservedType, ResultType};
use jsc_rs::bytecode::{FIRST_CONSTANT_REGISTER, Value, Width, decode_at};
use jsc_rs::compiler::{BlockView, Script, compile};
use jsc_rs::dfg::{
    ArithMode, DfgError, GraphError, NodeFlags, NodeKind, Prediction, ProfileSupport,
    RareCaseProfilingSource, ResultKind, SpeculatedType, bitnot_backward_flags,
    build_function_graph, build_graph, lower_bitnot_instruction, lower_function_bitnots,
    lower_function_negates, lower_negate_instruction, lower_script_bitnots, lower_script_negates,
    lower_stream_bitnots, lower_stream_bitnots_with_budget, lower_stream_negates,
    lower_stream_negates_with_budget, negate_backward_flags, predict_bitnot, predict_negate,
};
use jsc_rs::emitter::{Bytecode, encode, opcode_id};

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
    BlockView::new(code, &[], 4, 1, &[])
}

fn unary_profile(arg: ObservedType, results: ObservedResults) -> BinaryArithProfile {
    let bits = BinaryArithProfile::with_observed_types(arg, ObservedType::EMPTY).bits()
        | u16::from(results.bits());
    BinaryArithProfile::from_bits(bits).unwrap()
}

fn native_oracle(js: &str) -> String {
    let binary = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to the bounded jsc wrapper");
    let output = std::process::Command::new("timeout")
        .arg("60s")
        .arg(&binary)
        .args(["-e", js])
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

#[test]
fn negate_never_predicts_string_and_double_mode_is_not_set() {
    // No feedback: conservative Value with BYTECODE_NUMBER, never STRING.
    let cold = predict_negate(ResultType::unknown(), None, NodeFlags::empty());
    assert_eq!(cold.kind, ResultKind::Value);
    assert_eq!(cold.arith_mode, ArithMode::NotSet);
    assert!(!cold.result.intersects(SpeculatedType::STRING));

    // Non-numeric observation (e.g. threw or coerced): still never STRING.
    let non_num = unary_profile(
        ObservedType::NON_NUMBER,
        ObservedResults::from_bits(ObservedResults::NON_NUMERIC).unwrap(),
    );
    let p = predict_negate(ResultType::unknown(), Some(non_num), NodeFlags::empty());
    assert_eq!(p.kind, ResultKind::Value);
    assert!(!p.result.intersects(SpeculatedType::STRING));

    // Double arg observation sets MAY_HAVE_DOUBLE_RESULT via unary makeSafe and
    // yields Double with ArithMode::NotSet (not DoOverflow).
    let dbl_arg = unary_profile(ObservedType::NUMBER, ObservedResults::from_bits(0).unwrap());
    let d = predict_negate(ResultType::unknown(), Some(dbl_arg), NodeFlags::empty());
    assert!(d.flags.may_have_double_result());
    assert_eq!(d.kind, ResultKind::Double);
    assert_eq!(d.arith_mode, ArithMode::NotSet);
    assert_eq!(d.result.bits(), SpeculatedType::BYTECODE_DOUBLE);
}

#[test]
fn negate_negative_zero_overflow_and_mixed_rules() {
    // Int32-only: CheckOverflowAndNegativeZero.
    let int32 = unary_profile(ObservedType::INT32, ObservedResults::from_bits(0).unwrap());
    let p = predict_negate(
        ResultType::number_is_int32(),
        Some(int32),
        NodeFlags::from_bits(NodeFlags::BYTECODE_USES_AS_VALUE),
    );
    assert_eq!(p.kind, ResultKind::Int32Checked);
    assert_eq!(p.arith_mode, ArithMode::CheckOverflowAndNegativeZero);
    assert!(p.checks_overflow());
    assert!(jsc_rs::dfg::should_check_negative_zero(p.arith_mode));

    // NegZero double observed: blocks Int32 when consumer needs -0 (Return).
    let neg_zero = unary_profile(
        ObservedType::INT32,
        ObservedResults::from_bits(ObservedResults::NEG_ZERO_DOUBLE).unwrap(),
    );
    let needs_nz = predict_negate(
        ResultType::unknown(),
        Some(neg_zero),
        NodeFlags::from_bits(NodeFlags::BYTECODE_NEEDS_NEG_ZERO),
    );
    assert!(
        needs_nz
            .flags
            .node_may_neg_zero(RareCaseProfilingSource::BaselineRareCase)
    );
    assert_eq!(needs_nz.kind, ResultKind::Double);
    assert_eq!(needs_nz.arith_mode, ArithMode::NotSet);

    // Same -0 observation in a truncated int context (`(-x) | 0`): -0 is ignored,
    // so Int32 speculation remains sound with CheckOverflow.
    let ignores_nz = predict_negate(
        ResultType::unknown(),
        Some(neg_zero),
        NodeFlags::from_bits(NodeFlags::BYTECODE_USES_AS_INT),
    );
    assert_eq!(ignores_nz.kind, ResultKind::Int32Checked);
    assert_eq!(ignores_nz.arith_mode, ArithMode::CheckOverflow);

    // Mixed Int32 + BigInt: stays conservative Value with INT32_ONLY | HEAP_BIGINT.
    let mixed = unary_profile(
        ObservedType::INT32.with_non_number(),
        ObservedResults::from_bits(ObservedResults::HEAP_BIGINT).unwrap(),
    );
    let m = predict_negate(ResultType::unknown(), Some(mixed), NodeFlags::empty());
    assert_eq!(m.kind, ResultKind::Value);
    assert!(m.result.intersects(SpeculatedType::INT32_ONLY));
    assert!(m.result.intersects(SpeculatedType::HEAP_BIGINT));
    assert!(!m.result.intersects(SpeculatedType::STRING));

    // Backward flags clear USES_AS_OTHER while keeping USES_AS_NUMBER and NEEDS_NEG_ZERO.
    let back = negate_backward_flags(NodeFlags::from_bits(NodeFlags::BYTECODE_USES_AS_VALUE));
    assert!(back.bytecode_uses_as_number());
    assert!(!back.bytecode_can_ignore_negative_zero());
    assert!(!back.bytecode_can_ignore_nan_and_infinity());
    assert_eq!(back.bits() & NodeFlags::BYTECODE_USES_AS_OTHER, 0);
}

#[test]
fn bitnot_never_predicts_double_or_string_and_handles_mixed() {
    // Cold: Value with SpecInt32Only, never BYTECODE_DOUBLE or STRING.
    let cold = predict_bitnot(ResultType::unknown(), None, NodeFlags::empty());
    assert_eq!(cold.kind, ResultKind::Value);
    assert_eq!(cold.result.bits(), SpeculatedType::INT32_ONLY);
    assert!(!cold.result.intersects(SpeculatedType::BYTECODE_DOUBLE));
    assert!(!cold.result.intersects(SpeculatedType::STRING));

    // Double operand observed: `~0.5` truncates to Int32, Unchecked!
    let dbl = unary_profile(ObservedType::NUMBER, ObservedResults::from_bits(0).unwrap());
    let d = predict_bitnot(ResultType::unknown(), Some(dbl), NodeFlags::empty());
    assert_eq!(d.kind, ResultKind::Int32Checked);
    assert_eq!(d.arith_mode, ArithMode::Unchecked);
    assert_eq!(d.result.bits(), SpeculatedType::INT32_ONLY);

    // Pure BigInt operand: HeapBigInt.
    let bi = unary_profile(
        ObservedType::NON_NUMBER,
        ObservedResults::from_bits(ObservedResults::HEAP_BIGINT).unwrap(),
    );
    let b = predict_bitnot(ResultType::unknown(), Some(bi), NodeFlags::empty());
    assert_eq!(b.kind, ResultKind::HeapBigInt);
    assert_eq!(b.result.bits(), SpeculatedType::HEAP_BIGINT);

    // Mixed Int32 + BigInt: conservative Value with INT32_ONLY | HEAP_BIGINT, never double.
    let mixed = unary_profile(
        ObservedType::INT32.with_non_number(),
        ObservedResults::from_bits(ObservedResults::HEAP_BIGINT).unwrap(),
    );
    let m = predict_bitnot(ResultType::unknown(), Some(mixed), NodeFlags::empty());
    assert_eq!(m.kind, ResultKind::Value);
    assert_eq!(
        m.result.bits(),
        SpeculatedType::INT32_ONLY | SpeculatedType::HEAP_BIGINT
    );
    assert!(!m.result.intersects(SpeculatedType::BYTECODE_DOUBLE));

    // Backward flags set USES_AS_INT and clear number/neg-zero/nan/other/array-index.
    let back = bitnot_backward_flags(NodeFlags::from_bits(
        NodeFlags::BYTECODE_USES_AS_VALUE | NodeFlags::BYTECODE_PREFERS_ARRAY_INDEX,
    ));
    assert_eq!(back.bits(), NodeFlags::BYTECODE_USES_AS_INT);
    assert!(back.bytecode_can_truncate_integer());
    assert!(back.bytecode_can_ignore_negative_zero());
    assert!(back.bytecode_can_ignore_nan_and_infinity());
}

#[test]
fn negate_and_bitnot_narrow_wide16_wide32_lowering_and_graph() {
    for width in [Width::Narrow, Width::Wide16, Width::Wide32] {
        let dst = match width {
            Width::Narrow => -1,
            Width::Wide16 => -300,
            Width::Wide32 => -70_000,
        };
        let dst2 = dst - 1;
        let enter = encode(opcode_id("op_enter").unwrap(), &[], Width::Narrow).unwrap();
        let neg = encode(
            opcode_id("op_negate").unwrap(),
            &[
                Value::Register(dst),
                Value::Register(6),
                Value::Unsigned(0),
                Value::Unsigned(u32::from(ResultType::unknown().bits())),
            ],
            width,
        )
        .unwrap();
        let bn = encode(
            opcode_id("op_bitnot").unwrap(),
            &[
                Value::Register(dst2),
                Value::Register(dst),
                Value::Unsigned(0),
            ],
            width,
        )
        .unwrap();
        let ret = encode(
            opcode_id("op_ret").unwrap(),
            &[Value::Register(dst2)],
            width,
        )
        .unwrap();

        let code = bytecode(vec![enter.clone(), neg.clone(), bn.clone(), ret]);
        let graph = build_graph(&block(&code)).unwrap();
        let neg_idx = graph
            .nodes
            .iter()
            .position(|n| n.kind == NodeKind::ValueNegate)
            .expect("ValueNegate");
        let bn_idx = graph
            .nodes
            .iter()
            .position(|n| n.kind == NodeKind::ValueBitNot)
            .expect("ValueBitNot");
        assert_eq!(graph.nodes[neg_idx].origin.offset, enter.len());
        assert_eq!(graph.nodes[bn_idx].origin.offset, enter.len() + neg.len());
        assert_eq!(graph.nodes[bn_idx].children, vec![neg_idx]);
        assert_eq!(graph.nodes[graph.return_node].children, vec![bn_idx]);

        let neg_plan = lower_stream_negates(&code.bytes, &[]).unwrap();
        assert_eq!(neg_plan.len(), 1);
        assert_eq!(neg_plan.sites[0].dst, dst);
        assert_eq!(neg_plan.sites[0].operand, 6);
        assert_eq!(
            neg_plan.sites[0].profile_support,
            ProfileSupport::UnsupportedUnaryProfile { profile_index: 0 }
        );
        assert_eq!(
            decode_at(&code.bytes, neg_plan.sites[0].offset)
                .unwrap()
                .width(),
            width
        );

        let bn_plan = lower_stream_bitnots(&code.bytes, &[]).unwrap();
        assert_eq!(bn_plan.len(), 1);
        assert_eq!(bn_plan.sites[0].dst, dst2);
        assert_eq!(bn_plan.sites[0].operand, dst);
        assert_eq!(
            bn_plan.sites[0].profile_support,
            ProfileSupport::UnsupportedUnaryProfile { profile_index: 0 }
        );
        assert_eq!(
            decode_at(&code.bytes, bn_plan.sites[0].offset)
                .unwrap()
                .width(),
            width
        );
    }
}

#[test]
fn negate_rejects_malformed_result_type_and_constant_dst() {
    // Invalid 7-bit ResultType values (0x00 empty, 0x01 INT32 without MAYBE_NUMBER,
    // 0x80 bit 7 set) and Wide16/Wide32 upper-byte garbage (0x017e).
    for (width, bad_rt) in [
        (Width::Narrow, 0x00u32),
        (Width::Narrow, 0x01u32),
        (Width::Narrow, 0x80u32),
        (Width::Wide16, 0x00u32),
        (Width::Wide16, 0x01u32),
        (Width::Wide16, 0x80u32),
        (Width::Wide32, 0x00u32),
        (Width::Wide32, 0x01u32),
        (Width::Wide32, 0x80u32),
        (Width::Wide16, 0x017eu32),
        (Width::Wide32, 0x0001_007eu32),
    ] {
        let enter = encode(opcode_id("op_enter").unwrap(), &[], Width::Narrow).unwrap();
        let mut neg = encode(
            opcode_id("op_negate").unwrap(),
            &[
                Value::Register(-1),
                Value::Register(6),
                Value::Unsigned(0),
                Value::Unsigned(0x7e),
            ],
            width,
        )
        .unwrap();
        // The emitter rejects values wider than a byte even for wide instructions.
        // Corrupt the final resultType slot after encoding to exercise both DFG readers.
        let start = neg.len() - width as usize;
        neg[start..].copy_from_slice(&bad_rt.to_le_bytes()[..width as usize]);
        let ret = encode(
            opcode_id("op_ret").unwrap(),
            &[Value::Register(-1)],
            Width::Narrow,
        )
        .unwrap();
        let inst = decode_at(&neg, 0).unwrap();
        let err = lower_negate_instruction(inst, &[]).unwrap_err();
        assert!(
            matches!(err, DfgError::InvalidOperandTypes { raw, .. } if raw == bad_rt),
            "width={width:?} bad_rt={bad_rt:#x}: {err:?}"
        );

        let code = bytecode(vec![enter, neg, ret]);
        let gerr = build_graph(&block(&code)).unwrap_err();
        assert!(
            matches!(gerr, GraphError::SchemaMismatch { .. }),
            "width={width:?} bad_rt={bad_rt:#x}: {gerr:?}"
        );
    }

    // Constant destination register is malformed for both op_negate and op_bitnot.
    let enter = encode(opcode_id("op_enter").unwrap(), &[], Width::Narrow).unwrap();
    let bad_neg = encode(
        opcode_id("op_negate").unwrap(),
        &[
            Value::Register(FIRST_CONSTANT_REGISTER),
            Value::Register(6),
            Value::Unsigned(0),
            Value::Unsigned(0x7e),
        ],
        Width::Wide32,
    )
    .unwrap();
    let ret = encode(
        opcode_id("op_ret").unwrap(),
        &[Value::Register(6)],
        Width::Narrow,
    )
    .unwrap();
    assert!(matches!(
        lower_negate_instruction(decode_at(&bad_neg, 0).unwrap(), &[]),
        Err(DfgError::SchemaMismatch { .. })
    ));
    let code = bytecode(vec![enter.clone(), bad_neg, ret.clone()]);
    assert!(matches!(
        build_graph(&block(&code)),
        Err(GraphError::SchemaMismatch { .. })
    ));

    let bad_bn = encode(
        opcode_id("op_bitnot").unwrap(),
        &[
            Value::Register(FIRST_CONSTANT_REGISTER),
            Value::Register(6),
            Value::Unsigned(0),
        ],
        Width::Wide32,
    )
    .unwrap();
    assert!(matches!(
        lower_bitnot_instruction(decode_at(&bad_bn, 0).unwrap(), &[]),
        Err(DfgError::SchemaMismatch { .. })
    ));
    let code = bytecode(vec![enter, bad_bn, ret]);
    assert!(matches!(
        build_graph(&block(&code)),
        Err(GraphError::SchemaMismatch { .. })
    ));
}

#[test]
fn negate_and_bitnot_never_alias_binary_profile_in_mixed_block() {
    // `a + b` allocates binary profile slot 0 and warms it with HeapBigInt.
    // `-c` and `~c` carry placeholder profileIndex 0 and must NOT steal slot 0!
    let program = script("function f(a, b) { let s = a + b; let c = 5; return ~(-c) } f(1n, 2n)");
    program.execute_value(1_000).unwrap();
    let graph = build_function_graph(&program, 0).unwrap();

    let neg = graph
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::ValueNegate)
        .expect("ValueNegate");
    let Prediction::Negate(npred) = neg.prediction.unwrap() else {
        panic!("negate prediction");
    };
    assert_eq!(npred.kind, ResultKind::Value);
    assert!(!npred.result.intersects(SpeculatedType::HEAP_BIGINT));

    let bn = graph
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::ValueBitNot)
        .expect("ValueBitNot");
    let Prediction::BitNot(bpred) = bn.prediction.unwrap() else {
        panic!("bitnot prediction");
    };
    assert_eq!(bpred.kind, ResultKind::Value);
    assert!(!bpred.result.intersects(SpeculatedType::HEAP_BIGINT));

    let (code, profiles) = program.function_arithmetic_profiles().next().unwrap();
    assert!(!profiles.is_empty(), "op_add owns binary slot 0");
    let nplan = lower_function_negates(code, profiles).unwrap();
    assert_eq!(nplan.len(), 1);
    assert_eq!(
        nplan.sites[0].profile_support,
        ProfileSupport::UnsupportedUnaryProfile { profile_index: 0 }
    );
    assert_eq!(nplan.sites[0].prediction.kind, ResultKind::Value);

    let bplan = lower_function_bitnots(code, profiles).unwrap();
    assert_eq!(bplan.len(), 1);
    assert_eq!(
        bplan.sites[0].profile_support,
        ProfileSupport::UnsupportedUnaryProfile { profile_index: 0 }
    );
    assert_eq!(bplan.sites[0].prediction.kind, ResultKind::Value);

    // Script-level lowering also finds sites without aliasing binary profiles.
    let s = script("let x = 1n + 2n; let y = 7; ~(-y)");
    s.execute_value(1_000).unwrap();
    assert_eq!(lower_script_negates(&s).unwrap().len(), 1);
    assert_eq!(lower_script_bitnots(&s).unwrap().len(), 1);
}

#[test]
fn negate_and_bitnot_enforce_budgets_and_synthetic_profile_bounds() {
    let neg = encode(
        opcode_id("op_negate").unwrap(),
        &[
            Value::Register(-1),
            Value::Register(6),
            Value::Unsigned(0),
            Value::Unsigned(0x7e),
        ],
        Width::Narrow,
    )
    .unwrap();
    let stream = [neg.as_slice(), neg.as_slice(), neg.as_slice()].concat();
    assert_eq!(
        lower_stream_negates_with_budget(&stream, &[], 2, 10).unwrap_err(),
        DfgError::BudgetExceeded { limit: 2 }
    );
    assert_eq!(
        lower_stream_negates_with_budget(&stream, &[], 10, 2).unwrap_err(),
        DfgError::BudgetExceeded { limit: 2 }
    );

    let bn = encode(
        opcode_id("op_bitnot").unwrap(),
        &[Value::Register(-1), Value::Register(6), Value::Unsigned(2)],
        Width::Narrow,
    )
    .unwrap();
    let bn_stream = [bn.as_slice(), bn.as_slice(), bn.as_slice()].concat();
    assert_eq!(
        lower_stream_bitnots_with_budget(&bn_stream, &[], 2, 10).unwrap_err(),
        DfgError::BudgetExceeded { limit: 2 }
    );
    assert_eq!(
        lower_stream_bitnots_with_budget(&bn_stream, &[], 10, 2).unwrap_err(),
        DfgError::BudgetExceeded { limit: 2 }
    );

    let p = unary_profile(ObservedType::INT32, ObservedResults::from_bits(0).unwrap());
    let err = lower_bitnot_instruction(decode_at(&bn, 0).unwrap(), &[p]).unwrap_err();
    assert!(matches!(
        err,
        DfgError::ProfileOutOfRange {
            profile_index: 2,
            len: 1,
            ..
        }
    ));
}

#[test]
#[ignore = "requires NATIVE_JSC (bounded wrapper) and timeout"]
fn unary_negate_and_bitnot_differential_matches_native_jsc() {
    let exprs: [&str; 20] = [
        "-(0)",
        "-(-0)",
        "-(5)",
        "-(-2147483648)",
        "-(2147483647)",
        "-(0.5)",
        "-(NaN)",
        "-(Infinity)",
        "-(1n)",
        "-(0n)",
        "-('5')",
        "~0",
        "~(-1)",
        "~2147483647",
        "~(-2147483648)",
        "~0.9",
        "~NaN",
        "~Infinity",
        "~1n",
        "~(-1n)",
    ];
    let js = format!(
        r#"
        const f = new Float64Array(1), b = new BigUint64Array(f.buffer);
        function dbl(x) {{
            f[0] = x;
            const bits = b[0];
            if ((bits >> 52n & 0x7ffn) === 0x7ffn && (bits & 0xfffffffffffffn) !== 0n) return "nan";
            return bits.toString(16);
        }}
        const exprs = [{}];
        for (const e of exprs) {{
            try {{
                const r = eval(e);
                print(typeof r === "number" ? dbl(r) : "bigint:" + r.toString());
            }} catch (err) {{ print("throw:" + err.name); }}
        }}
        "#,
        exprs
            .iter()
            .map(|e| format!("{e:?}"))
            .collect::<Vec<_>>()
            .join(",")
    );
    let actual = native_oracle(&js);
    let lines: Vec<&str> = actual.lines().collect();
    assert_eq!(lines.len(), exprs.len());

    for (expr, line) in exprs.iter().zip(lines.iter()) {
        let program = script(expr);
        match program.execute_value(10_000) {
            Ok(value) => {
                let rendered = match &value {
                    jsc_rs::interpreter::RuntimeValue::Scalar(word) if word.is_number() => {
                        bits(word.as_number().unwrap())
                    }
                    jsc_rs::interpreter::RuntimeValue::BigInt(v) => format!("bigint:{v}"),
                    other => unreachable!("unexpected unary result {other:?}"),
                };
                assert_eq!(&rendered, line, "{expr}");
            }
            Err(_) => assert!(line.starts_with("throw:"), "{expr} -> {line}"),
        }
    }
}
