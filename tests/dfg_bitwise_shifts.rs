// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::baseline::{
    BinaryArithProfile, ObservedResults, ObservedType, OperandTypes, ResultType,
};
use jsc_rs::bytecode::{FIRST_CONSTANT_REGISTER, Value, Width, decode_at};
use jsc_rs::compiler::{BlockView, Script, compile};
use jsc_rs::dfg::{
    ArithMode, BitOp, ConstantValue, DfgError, GraphError, NodeFlags, NodeKind, Prediction,
    ProfileSupport, ResultKind, ShiftOp, SpeculatedType, bitwise_backward_flags,
    build_function_graph, build_graph, build_script_graph, lower_bitwise_instruction,
    lower_function_bitwises, lower_function_shifts, lower_function_unsigneds,
    lower_script_bitwises, lower_script_shifts, lower_script_unsigneds, lower_shift_instruction,
    lower_stream_bitwises, lower_stream_bitwises_with_budget, lower_stream_shifts,
    lower_stream_shifts_with_budget, lower_stream_unsigneds, lower_stream_unsigneds_with_budget,
    lower_unsigned_instruction, predict_bitwise, predict_shift, predict_uint32_to_number,
    shift_backward_flags, uint32_to_number_backward_flags,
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
    BlockView::new(code, &[], 4, 2, &[])
}

fn bin_profile(
    lhs: ObservedType,
    rhs: ObservedType,
    results: ObservedResults,
) -> BinaryArithProfile {
    let bits = BinaryArithProfile::with_observed_types(lhs, rhs).bits() | u16::from(results.bits());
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
fn bitwise_never_predicts_double_or_string_and_keeps_mixed_generic() {
    let unknown = OperandTypes::new(ResultType::unknown(), ResultType::unknown());
    for op in [BitOp::And, BitOp::Or, BitOp::Xor] {
        // Cold: Value with SpecInt32Only, never double or string.
        let cold = predict_bitwise(op, unknown, None, NodeFlags::empty());
        assert_eq!(cold.kind, ResultKind::Value, "{op:?}");
        assert_eq!(cold.result.bits(), SpeculatedType::INT32_ONLY, "{op:?}");
        assert!(!cold.result.intersects(SpeculatedType::BYTECODE_DOUBLE));
        assert!(!cold.result.intersects(SpeculatedType::STRING));

        // Clean Int32 + double: Int32Checked with Unchecked (ToInt32 truncates).
        let nums = bin_profile(
            ObservedType::INT32,
            ObservedType::NUMBER,
            ObservedResults::from_bits(0).unwrap(),
        );
        let p = predict_bitwise(op, unknown, Some(nums), NodeFlags::empty());
        assert_eq!(p.kind, ResultKind::Int32Checked);
        assert_eq!(p.arith_mode, ArithMode::Unchecked);
        assert_eq!(p.result.bits(), SpeculatedType::INT32_ONLY);

        // Mixed Int32 + NonNumber on rhs (e.g. `f(6, 'a'); f(1, 2)`): must stay Value!
        let mixed = bin_profile(
            ObservedType::INT32,
            ObservedType::INT32.with_non_number(),
            ObservedResults::from_bits(0).unwrap(),
        );
        let m = predict_bitwise(op, unknown, Some(mixed), NodeFlags::empty());
        assert_eq!(m.kind, ResultKind::Value);
        assert!(!m.speculates_int32());
        assert_eq!(m.result.bits(), SpeculatedType::INT32_ONLY);

        // Mixed BigInt + Int32: stays Value with INT32_ONLY | HEAP_BIGINT, never double.
        let mixed_bi = bin_profile(
            ObservedType::INT32.with_non_number(),
            ObservedType::INT32.with_non_number(),
            ObservedResults::from_bits(ObservedResults::HEAP_BIGINT).unwrap(),
        );
        let mb = predict_bitwise(op, unknown, Some(mixed_bi), NodeFlags::empty());
        assert_eq!(mb.kind, ResultKind::Value);
        assert_eq!(
            mb.result.bits(),
            SpeculatedType::INT32_ONLY | SpeculatedType::HEAP_BIGINT
        );
        assert!(!mb.result.intersects(SpeculatedType::BYTECODE_DOUBLE));
    }

    let back = bitwise_backward_flags(NodeFlags::from_bits(
        NodeFlags::BYTECODE_USES_AS_VALUE | NodeFlags::BYTECODE_PREFERS_ARRAY_INDEX,
    ));
    assert_eq!(back.bits(), NodeFlags::BYTECODE_USES_AS_INT);
}

#[test]
fn urshift_rejects_bigint_speculation_and_uint32_to_number_models_overflow_vs_truncation() {
    let unknown = OperandTypes::new(ResultType::unknown(), ResultType::unknown());

    // Even if a synthetic profile has HEAP_BIGINT set, URShift NEVER predicts
    // HeapBigInt and ALWAYS predicts SpecInt32Only (>>> throws on BigInt).
    let bi = bin_profile(
        ObservedType::NON_NUMBER,
        ObservedType::NON_NUMBER,
        ObservedResults::from_bits(ObservedResults::HEAP_BIGINT).unwrap(),
    );
    let urs = predict_shift(ShiftOp::URShift, unknown, Some(bi), NodeFlags::empty());
    assert_eq!(urs.kind, ResultKind::Value);
    assert_eq!(urs.result.bits(), SpeculatedType::INT32_ONLY);
    assert!(!urs.result.intersects(SpeculatedType::HEAP_BIGINT));
    assert!(!urs.result.intersects(SpeculatedType::BYTECODE_DOUBLE));

    // LShift / RShift never return double; mixed BigInt+Int32 stays Value.
    for op in [ShiftOp::LShift, ShiftOp::RShift] {
        let cold = predict_shift(op, unknown, None, NodeFlags::empty());
        assert_eq!(cold.kind, ResultKind::Value);
        assert_eq!(cold.result.bits(), SpeculatedType::INT32_ONLY);
        assert!(!cold.result.intersects(SpeculatedType::BYTECODE_DOUBLE));

        let mixed = bin_profile(
            ObservedType::INT32.with_non_number(),
            ObservedType::INT32,
            ObservedResults::from_bits(ObservedResults::HEAP_BIGINT).unwrap(),
        );
        let m = predict_shift(op, unknown, Some(mixed), NodeFlags::empty());
        assert_eq!(m.kind, ResultKind::Value);
        assert_eq!(
            m.result.bits(),
            SpeculatedType::INT32_ONLY | SpeculatedType::HEAP_BIGINT
        );
    }

    // UInt32ToNumber (op_unsigned):
    // 1. No overflow observed -> Int32Checked with CheckOverflow.
    let no_ovf = predict_uint32_to_number(
        None,
        NodeFlags::from_bits(NodeFlags::BYTECODE_USES_AS_VALUE),
    );
    assert_eq!(no_ovf.kind, ResultKind::Int32Checked);
    assert_eq!(no_ovf.arith_mode, ArithMode::CheckOverflow);
    assert_eq!(no_ovf.result.bits(), SpeculatedType::INT32_ONLY);

    // 2. Int32 overflow observed (e.g. `(-1) >>> 0 === 4294967295`) and used as
    // number -> Int52Checked with DoOverflow and SpecInt52Any!
    let ovf_prof = bin_profile(
        ObservedType::INT32,
        ObservedType::EMPTY,
        ObservedResults::from_bits(ObservedResults::INT32_OVERFLOW).unwrap(),
    );
    let as_num = predict_uint32_to_number(
        Some(ovf_prof),
        NodeFlags::from_bits(NodeFlags::BYTECODE_USES_AS_NUMBER),
    );
    assert_eq!(as_num.kind, ResultKind::Int52Checked);
    assert_eq!(as_num.arith_mode, ArithMode::DoOverflow);
    assert_eq!(as_num.result.bits(), SpeculatedType::INT52_ANY);

    // 3. Same overflow observation in a truncated int context (`(-1 >>> 0) | 0`):
    // bytecodeCanTruncateInteger is true -> Int32Checked with CheckOverflow!
    let truncated = predict_uint32_to_number(
        Some(ovf_prof),
        NodeFlags::from_bits(NodeFlags::BYTECODE_USES_AS_INT),
    );
    assert_eq!(truncated.kind, ResultKind::Int32Checked);
    assert_eq!(truncated.arith_mode, ArithMode::CheckOverflow);
    assert_eq!(truncated.result.bits(), SpeculatedType::INT32_ONLY);

    // Backward flags: shifts truncate inputs; UInt32ToNumber forwards flags.
    assert_eq!(
        shift_backward_flags(NodeFlags::from_bits(NodeFlags::BYTECODE_USES_AS_VALUE)).bits(),
        NodeFlags::BYTECODE_USES_AS_INT
    );
    assert_eq!(
        uint32_to_number_backward_flags(NodeFlags::from_bits(NodeFlags::BYTECODE_USES_AS_VALUE))
            .bits(),
        NodeFlags::BYTECODE_USES_AS_VALUE
    );
}

#[test]
fn bitwise_shifts_and_unsigned_narrow_wide16_wide32_and_malformed() {
    let int32_bin = bin_profile(
        ObservedType::INT32,
        ObservedType::INT32,
        ObservedResults::from_bits(0).unwrap(),
    );
    for width in [Width::Narrow, Width::Wide16, Width::Wide32] {
        let dst1 = match width {
            Width::Narrow => -1,
            Width::Wide16 => -300,
            Width::Wide32 => -70_000,
        };
        let dst2 = dst1 - 1;
        let dst3 = dst1 - 2;
        let dst4 = dst1 - 3;
        let enter = encode(opcode_id("op_enter").unwrap(), &[], Width::Narrow).unwrap();
        let bitand = encode(
            opcode_id("op_bitand").unwrap(),
            &[
                Value::Register(dst1),
                Value::Register(6),
                Value::Register(7),
                Value::Unsigned(0),
                Value::OperandTypes {
                    first: 0x7e,
                    second: 0x7e,
                },
            ],
            width,
        )
        .unwrap();
        let lshift = encode(
            opcode_id("op_lshift").unwrap(),
            &[
                Value::Register(dst2),
                Value::Register(dst1),
                Value::Register(7),
                Value::Unsigned(1),
            ],
            width,
        )
        .unwrap();
        let urshift = encode(
            opcode_id("op_urshift").unwrap(),
            &[
                Value::Register(dst3),
                Value::Register(dst2),
                Value::Register(7),
            ],
            width,
        )
        .unwrap();
        let unsigned = encode(
            opcode_id("op_unsigned").unwrap(),
            &[
                Value::Register(dst4),
                Value::Register(dst3),
                Value::Unsigned(0),
            ],
            width,
        )
        .unwrap();
        let ret = encode(
            opcode_id("op_ret").unwrap(),
            &[Value::Register(dst4)],
            width,
        )
        .unwrap();
        let stream = [
            enter.as_slice(),
            bitand.as_slice(),
            lshift.as_slice(),
            urshift.as_slice(),
            unsigned.as_slice(),
            ret.as_slice(),
        ]
        .concat();

        let bplan = lower_stream_bitwises(&stream, &[int32_bin, int32_bin]).unwrap();
        assert_eq!(bplan.len(), 1);
        assert_eq!(bplan.sites[0].op, BitOp::And);
        assert_eq!(bplan.sites[0].dst, dst1);
        assert_eq!(
            bplan.sites[0].profile_support,
            ProfileSupport::BinaryProfile { index: 0 }
        );
        assert_eq!(bplan.sites[0].prediction.kind, ResultKind::Int32Checked);
        assert_eq!(
            decode_at(&stream, bplan.sites[0].offset).unwrap().width(),
            width
        );

        let splan = lower_stream_shifts(&stream, &[int32_bin, int32_bin]).unwrap();
        assert_eq!(splan.len(), 2);
        assert_eq!(splan.sites[0].op, ShiftOp::LShift);
        assert_eq!(
            splan.sites[0].profile_support,
            ProfileSupport::BinaryProfile { index: 1 }
        );
        assert_eq!(splan.sites[1].op, ShiftOp::URShift);
        assert_eq!(splan.sites[1].profile_support, ProfileSupport::Unprofiled);
        assert_eq!(splan.sites[1].profile_index, None);

        let uplan = lower_stream_unsigneds(&stream, &[]).unwrap();
        assert_eq!(uplan.len(), 1);
        assert_eq!(uplan.sites[0].dst, dst4);
        assert_eq!(uplan.sites[0].operand, dst3);
        assert_eq!(
            uplan.sites[0].profile_support,
            ProfileSupport::UnsupportedUnaryProfile { profile_index: 0 }
        );
        assert_eq!(
            uplan.sites[0].prediction.arith_mode,
            ArithMode::CheckOverflow
        );
    }

    // Out-of-range profileIndex on profiled bitwise/shift is rejected.
    let bitand = encode(
        opcode_id("op_bitand").unwrap(),
        &[
            Value::Register(-1),
            Value::Register(6),
            Value::Register(7),
            Value::Unsigned(3),
            Value::OperandTypes {
                first: 0x7e,
                second: 0x7e,
            },
        ],
        Width::Narrow,
    )
    .unwrap();
    assert!(matches!(
        lower_bitwise_instruction(decode_at(&bitand, 0).unwrap(), &[int32_bin]),
        Err(DfgError::ProfileOutOfRange {
            profile_index: 3,
            len: 1,
            ..
        })
    ));

    let lshift = encode(
        opcode_id("op_lshift").unwrap(),
        &[
            Value::Register(-1),
            Value::Register(6),
            Value::Register(7),
            Value::Unsigned(2),
        ],
        Width::Narrow,
    )
    .unwrap();
    assert!(matches!(
        lower_shift_instruction(decode_at(&lshift, 0).unwrap(), &[int32_bin]),
        Err(DfgError::ProfileOutOfRange {
            profile_index: 2,
            len: 1,
            ..
        })
    ));

    // Constant destination register rejected for bitwise, shift, and unsigned.
    let bad_u = encode(
        opcode_id("op_unsigned").unwrap(),
        &[
            Value::Register(FIRST_CONSTANT_REGISTER),
            Value::Register(6),
            Value::Unsigned(0),
        ],
        Width::Wide32,
    )
    .unwrap();
    assert!(matches!(
        lower_unsigned_instruction(decode_at(&bad_u, 0).unwrap(), &[]),
        Err(DfgError::SchemaMismatch { .. })
    ));
    let enter = encode(opcode_id("op_enter").unwrap(), &[], Width::Narrow).unwrap();
    let ret = encode(
        opcode_id("op_ret").unwrap(),
        &[Value::Register(6)],
        Width::Narrow,
    )
    .unwrap();
    let code = bytecode(vec![enter, bad_u, ret]);
    assert!(matches!(
        build_graph(&block(&code)),
        Err(GraphError::SchemaMismatch { .. })
    ));
}

#[test]
fn real_compiler_unsigned_never_aliases_binary_profile_and_captures_constants() {
    // `a + b` owns BinaryArithProfile slot 0 (warmed with Int32Overflow).
    // `c >>> 0` emits op_urshift + op_unsigned(profileIndex=0); op_unsigned must
    // NOT alias op_add's slot 0.
    let program =
        script("function f(a, b, c) { let s = a + b; return (c >>> 0) & 255 } f(2147483647, 1, 7)");
    program.execute_value(1_000).unwrap();
    let graph = build_function_graph(&program, 0).unwrap();

    let urs_idx = graph
        .nodes
        .iter()
        .position(|n| matches!(n.kind, NodeKind::ValueShift(ShiftOp::URShift)))
        .expect("ValueShift(URShift)");
    let u32_idx = graph
        .nodes
        .iter()
        .position(|n| n.kind == NodeKind::UInt32ToNumber)
        .expect("UInt32ToNumber");
    let and_idx = graph
        .nodes
        .iter()
        .position(|n| matches!(n.kind, NodeKind::ValueBitwise(BitOp::And)))
        .expect("ValueBitwise(And)");
    assert_eq!(graph.nodes[u32_idx].children, vec![urs_idx]);
    assert!(graph.nodes[and_idx].children.contains(&u32_idx));

    // UInt32ToNumber did NOT steal op_add's Int32Overflow bit from slot 0.
    let Prediction::UInt32ToNumber(upred) = graph.nodes[u32_idx].prediction.unwrap() else {
        panic!("UInt32ToNumber prediction");
    };
    assert_eq!(upred.kind, ResultKind::Int32Checked);
    assert_eq!(upred.arith_mode, ArithMode::CheckOverflow);
    assert!(
        !upred
            .flags
            .node_may_overflow_int32(jsc_rs::dfg::RareCaseProfilingSource::AllRareCases)
    );

    // Constant metadata captured on DfgGraph for constants `0` and `255`.
    let const_vals: Vec<ConstantValue> = graph.constants.iter().map(|(_, v)| *v).collect();
    assert!(const_vals.contains(&ConstantValue::Int32(0)));
    assert!(const_vals.contains(&ConstantValue::Int32(255)));

    let (code, profiles) = program.function_arithmetic_profiles().next().unwrap();
    assert_eq!(lower_function_bitwises(code, profiles).unwrap().len(), 1);
    assert_eq!(lower_function_shifts(code, profiles).unwrap().len(), 1);
    let uplan = lower_function_unsigneds(code, profiles).unwrap();
    assert_eq!(uplan.len(), 1);
    assert_eq!(
        uplan.sites[0].profile_support,
        ProfileSupport::UnsupportedUnaryProfile { profile_index: 0 }
    );

    // Script-level constant classification (Int32, Double, -0.0, NaN, BigInt).
    let s = script("let x = (1 << 2) | (8 >>> 1); x");
    s.execute_value(1_000).unwrap();
    let sgraph = build_script_graph(&s).unwrap();
    assert!(!sgraph.constants.is_empty());
    assert_eq!(lower_script_bitwises(&s).unwrap().len(), 1);
    assert_eq!(lower_script_shifts(&s).unwrap().len(), 2);
    assert_eq!(lower_script_unsigneds(&s).unwrap().len(), 1);

    // ConstantValue::speculated_type preserves -0.0 vs +0.0 vs NaN vs Int32.
    assert_eq!(
        ConstantValue::Int32(7).speculated_type().bits(),
        SpeculatedType::INT32_ONLY
    );
    assert!(ConstantValue::from_f64(-0.0).is_neg_zero());
    assert_eq!(
        ConstantValue::from_f64(-0.0).speculated_type().bits(),
        SpeculatedType::NON_INT_AS_DOUBLE
    );
    assert_eq!(
        ConstantValue::from_f64(f64::NAN).speculated_type().bits(),
        SpeculatedType::DOUBLE_PURE_NAN
    );
    assert_eq!(
        ConstantValue::BigInt(Some(1)).speculated_type().bits(),
        SpeculatedType::HEAP_BIGINT
    );
}

#[test]
fn bitwise_shifts_and_unsigned_enforce_budgets() {
    let int32_bin = bin_profile(
        ObservedType::INT32,
        ObservedType::INT32,
        ObservedResults::from_bits(0).unwrap(),
    );
    let bitand = encode(
        opcode_id("op_bitand").unwrap(),
        &[
            Value::Register(-1),
            Value::Register(6),
            Value::Register(7),
            Value::Unsigned(0),
            Value::OperandTypes {
                first: 0x7e,
                second: 0x7e,
            },
        ],
        Width::Narrow,
    )
    .unwrap();
    let bstream = [bitand.as_slice(), bitand.as_slice(), bitand.as_slice()].concat();
    assert_eq!(
        lower_stream_bitwises_with_budget(&bstream, &[int32_bin], 2, 10).unwrap_err(),
        DfgError::BudgetExceeded { limit: 2 }
    );
    assert_eq!(
        lower_stream_bitwises_with_budget(&bstream, &[int32_bin], 10, 2).unwrap_err(),
        DfgError::BudgetExceeded { limit: 2 }
    );

    let urs = encode(
        opcode_id("op_urshift").unwrap(),
        &[Value::Register(-1), Value::Register(6), Value::Register(7)],
        Width::Narrow,
    )
    .unwrap();
    let sstream = [urs.as_slice(), urs.as_slice(), urs.as_slice()].concat();
    assert_eq!(
        lower_stream_shifts_with_budget(&sstream, &[], 2, 10).unwrap_err(),
        DfgError::BudgetExceeded { limit: 2 }
    );
    assert_eq!(
        lower_stream_shifts_with_budget(&sstream, &[], 10, 2).unwrap_err(),
        DfgError::BudgetExceeded { limit: 2 }
    );

    let u = encode(
        opcode_id("op_unsigned").unwrap(),
        &[Value::Register(-1), Value::Register(6), Value::Unsigned(0)],
        Width::Narrow,
    )
    .unwrap();
    let ustream = [u.as_slice(), u.as_slice(), u.as_slice()].concat();
    assert_eq!(
        lower_stream_unsigneds_with_budget(&ustream, &[], 2, 10).unwrap_err(),
        DfgError::BudgetExceeded { limit: 2 }
    );
    assert_eq!(
        lower_stream_unsigneds_with_budget(&ustream, &[], 10, 2).unwrap_err(),
        DfgError::BudgetExceeded { limit: 2 }
    );
}

#[test]
#[ignore = "requires NATIVE_JSC (bounded wrapper) and timeout"]
fn bitwise_and_shift_differential_matches_native_jsc() {
    let exprs: [&str; 20] = [
        "1 << 31",
        "1 << 32",
        "(-1) >> 1",
        "(-1) >>> 0",
        "(-8) >>> 1",
        "0x80000000 >>> 0",
        "((-1) >>> 0) | 0",
        "1n << 2n",
        "8n >> 1n",
        "1n >>> 1n",
        "6 & 3",
        "6 | 3",
        "6 ^ 3",
        "1n & 3n",
        "1n | 2n",
        "3n ^ 1n",
        "0.9 | 0",
        "(-0) | 0",
        "NaN | 0",
        "Infinity << 1",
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
                    other => unreachable!("unexpected bitwise/shift result {other:?}"),
                };
                assert_eq!(&rendered, line, "{expr}");
            }
            Err(_) => assert!(line.starts_with("throw:"), "{expr} -> {line}"),
        }
    }
}
