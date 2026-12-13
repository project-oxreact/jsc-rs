// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::baseline::{BinaryArithProfile, ObservedResults, ObservedType, ResultType};
use jsc_rs::bytecode::{FIRST_CONSTANT_REGISTER, Value, Width, decode_at};
use jsc_rs::compiler::{BlockView, Script, compile};
use jsc_rs::dfg::{
    ArithMode, DfgError, GraphError, IncDec, NodeFlags, NodeKind, Prediction, ProfileSupport,
    ResultKind, SpeculatedType, build_function_graph, build_graph, inc_dec_backward_flags,
    lower_function_incdecs, lower_incdec_instruction, lower_script_incdecs, lower_stream_incdecs,
    lower_stream_incdecs_with_budget, predict_inc_dec,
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
    BlockView::new(code, &[], 4, 0, &[])
}

/// `n` empty pinned profile slots for the lowering functions (which take the
/// pinned `baseline::BinaryArithProfile` layout, not the live one).
fn pinned(n: usize) -> Vec<BinaryArithProfile> {
    (0..n).map(|_| BinaryArithProfile::new()).collect()
}

fn profile(lhs: ObservedType, results: ObservedResults) -> BinaryArithProfile {
    let bits = BinaryArithProfile::with_observed_types(lhs, ObservedType::EMPTY).bits()
        | u16::from(results.bits());
    BinaryArithProfile::from_bits(bits).unwrap()
}

/// Run a script through the pinned native jsc via the bounded wrapper.
/// Requires `NATIVE_JSC` to name the wrapper (never the raw binary).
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
fn predict_inc_dec_no_feedback_is_conservative_catch_all() {
    // No profile: the pinned Inc/Dec propagation catch-all is SpecInt32Only,
    // plus double/BigInt only when observed — with no feedback just Int32.
    for op in [IncDec::Inc, IncDec::Dec] {
        let prediction = predict_inc_dec(
            op,
            ResultType::unknown(),
            None,
            jsc_rs::dfg::NodeFlags::empty(),
        );
        assert_eq!(prediction.kind, ResultKind::Value, "{op:?}");
        assert_eq!(prediction.arith_mode, ArithMode::NotSet, "{op:?}");
        assert_eq!(
            prediction.result.bits(),
            SpeculatedType::INT32_ONLY,
            "{op:?}"
        );
        assert!(!prediction.speculates_int32(), "{op:?}");
    }
}

#[test]
fn predict_inc_int32_only_operand_predicts_checked_int32() {
    // Int32-only operand, no overflow/double observed: fixup takes the
    // ArithAdd/ArithSub path with Arith::CheckOverflow and an Int32 result —
    // the checked overflow behavior is CheckOverflow, not Unchecked.
    let p = profile(ObservedType::INT32, ObservedResults::from_bits(0).unwrap());
    for op in [IncDec::Inc, IncDec::Dec] {
        let prediction = predict_inc_dec(
            op,
            ResultType::number_is_int32(),
            Some(p),
            jsc_rs::dfg::NodeFlags::empty(),
        );
        assert_eq!(prediction.kind, ResultKind::Int32Checked, "{op:?}");
        assert_eq!(prediction.arith_mode, ArithMode::CheckOverflow, "{op:?}");
        assert!(prediction.checks_overflow(), "{op:?}");
        assert!(prediction.speculates_int32(), "{op:?}");
        assert_eq!(
            prediction.result.bits(),
            SpeculatedType::INT32_ONLY,
            "{op:?}"
        );
    }
}

#[test]
fn predict_inc_int32_overflow_widens_and_blocks_int32() {
    // INT32_MAX++ overflows: the profile's Int32Overflow bit (with the
    // backward-propagated uses-as-number) makes canSpeculateInt32 false, so
    // the prediction drops the Int32 path; with a double result observed the
    // catch-all keeps Int32|double and the result is a value, never a
    // checked Int32.
    let results = ObservedResults::from_bits(
        ObservedResults::INT32_OVERFLOW | ObservedResults::NON_NEG_ZERO_DOUBLE,
    )
    .unwrap();
    let p = profile(ObservedType::INT32, results);
    let prediction = predict_inc_dec(
        IncDec::Inc,
        ResultType::number(),
        Some(p),
        jsc_rs::dfg::NodeFlags::empty(),
    );
    assert!(!prediction.speculates_int32());
    assert_ne!(prediction.kind, ResultKind::Int32Checked);
    assert!(
        prediction
            .result
            .intersects(SpeculatedType::BYTECODE_DOUBLE)
    );
}

#[test]
fn predict_dec_heap_bigint_result_predicts_bigint() {
    // 1n-- is a heap BigInt result: unaryArithShouldSpeculateHeapBigInt in
    // the Dec fixup case rewrites to ValueSub with the constant BigInt one.
    let results = ObservedResults::from_bits(ObservedResults::HEAP_BIGINT).unwrap();
    let p = profile(ObservedType::NON_NUMBER, results);
    let prediction = predict_inc_dec(
        IncDec::Dec,
        ResultType::bigint(),
        Some(p),
        jsc_rs::dfg::NodeFlags::empty(),
    );
    assert_eq!(prediction.kind, ResultKind::HeapBigInt);
    assert_eq!(prediction.result.bits(), SpeculatedType::HEAP_BIGINT);
}

#[test]
fn predict_inc_dec_never_predicts_string() {
    // ++/-- coerce through ToNumeric; even a non-numeric (throwing) site must
    // never predict SpecString.
    let results = ObservedResults::from_bits(ObservedResults::NON_NUMERIC).unwrap();
    let p = profile(ObservedType::NON_NUMBER, results);
    for op in [IncDec::Inc, IncDec::Dec] {
        let prediction = predict_inc_dec(
            op,
            ResultType::unknown(),
            Some(p),
            jsc_rs::dfg::NodeFlags::empty(),
        );
        assert_ne!(prediction.kind, ResultKind::String, "{op:?}");
        assert!(
            !prediction.result.intersects(SpeculatedType::STRING),
            "{op:?}"
        );
    }
}

#[test]
fn lower_stream_incdecs_narrow_decodes_offsets_and_operands() {
    // Synthetic narrow stream: op_enter; op_inc on arg0 (6); op_dec on -1;
    // op_ret -1.
    let enter = encode(opcode_id("op_enter").unwrap(), &[], Width::Narrow).unwrap();
    let inc = encode(
        opcode_id("op_inc").unwrap(),
        &[Value::Register(6), Value::Unsigned(0)],
        Width::Narrow,
    )
    .unwrap();
    let dec = encode(
        opcode_id("op_dec").unwrap(),
        &[Value::Register(-1), Value::Unsigned(0)],
        Width::Narrow,
    )
    .unwrap();
    let ret = encode(
        opcode_id("op_ret").unwrap(),
        &[Value::Register(-1)],
        Width::Narrow,
    )
    .unwrap();
    let stream = [
        enter.as_slice(),
        inc.as_slice(),
        dec.as_slice(),
        ret.as_slice(),
    ]
    .concat();
    let plan = lower_stream_incdecs(&stream, &pinned(1)).unwrap();
    assert_eq!(plan.len(), 2);
    assert_eq!(plan.sites[0].op, IncDec::Inc);
    assert_eq!(plan.sites[0].offset, enter.len());
    assert_eq!(plan.sites[0].src_dst, 6);
    assert_eq!(plan.sites[0].profile_index, 0);
    assert_eq!(plan.sites[1].op, IncDec::Dec);
    assert_eq!(plan.sites[1].offset, enter.len() + inc.len());
    assert_eq!(plan.sites[1].src_dst, -1);
    let inst = decode_at(&stream, plan.sites[0].offset).unwrap();
    assert_eq!(inst.opcode().name, "op_inc");
    let inst = decode_at(&stream, plan.sites[1].offset).unwrap();
    assert_eq!(inst.opcode().name, "op_dec");
}

#[test]
fn lower_stream_incdecs_wide32_decodes_32bit_register() {
    // Wide32: prefix byte pair plus one 32-bit register slot and one 32-bit
    // unsigned slot; the site offset includes the prefix.
    let enter = encode(opcode_id("op_enter").unwrap(), &[], Width::Narrow).unwrap();
    let inc = encode(
        opcode_id("op_inc").unwrap(),
        &[Value::Register(-70_000), Value::Unsigned(3)],
        Width::Wide32,
    )
    .unwrap();
    let ret = encode(
        opcode_id("op_ret").unwrap(),
        &[Value::Register(-70_000)],
        Width::Narrow,
    )
    .unwrap();
    let stream = [enter.as_slice(), inc.as_slice(), ret.as_slice()].concat();
    // profileIndex 3 with a 4-slot table.
    let profiles = pinned(4);
    let plan = lower_stream_incdecs(&stream, &profiles).unwrap();
    assert_eq!(plan.len(), 1);
    let site = plan.sites[0];
    assert_eq!(site.offset, enter.len());
    assert_eq!(site.op, IncDec::Inc);
    assert_eq!(site.src_dst, -70_000);
    assert_eq!(site.profile_index, 3);
    let inst = decode_at(&stream, site.offset).unwrap();
    assert_eq!(inst.width(), Width::Wide32);
    assert_eq!(inst.opcode().name, "op_inc");
}

#[test]
fn lower_incdec_rejects_wrong_opcode_and_extra_operands() {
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
    let err = lower_incdec_instruction(inst, &[]).unwrap_err();
    assert!(
        matches!(err, DfgError::SchemaMismatch { .. }),
        "got {err:?}"
    );

    // An op_inc missing its profileIndex slot is a schema mismatch.
    let mut inc = encode(
        opcode_id("op_inc").unwrap(),
        &[Value::Register(-1), Value::Unsigned(0)],
        Width::Narrow,
    )
    .unwrap();
    inc.truncate(inc.len() - 1); // drop the profileIndex byte
    let err = lower_stream_incdecs(&inc, &[]).unwrap_err();
    assert!(matches!(err, DfgError::Decode { .. }), "got {err:?}");

    // A present-but-unknown profileIndex is accepted as no feedback (the
    // engine keeps no per-site slot), matching the graph path.
    let inc = encode(
        opcode_id("op_inc").unwrap(),
        &[Value::Register(-1), Value::Unsigned(7)],
        Width::Narrow,
    )
    .unwrap();
    let inst = decode_at(&inc, 0).unwrap();
    let site = lower_incdec_instruction(inst, &[]).unwrap();
    assert_eq!(site.profile_index, 7);
    assert_eq!(site.prediction.kind, ResultKind::Value);
}

#[test]
fn graph_inc_dec_share_srcdst_def_use_narrow() {
    // op_enter; op_mov -1 <- arg0; op_inc -1; op_dec -1; op_ret -1 — inc and
    // dec both read and redefine the same register, so each node's only use
    // is the next node (or the return).
    let enter = encode(opcode_id("op_enter").unwrap(), &[], Width::Narrow).unwrap();
    let mov = encode(
        opcode_id("op_mov").unwrap(),
        &[Value::Register(-1), Value::Register(6)],
        Width::Narrow,
    )
    .unwrap();
    let inc = encode(
        opcode_id("op_inc").unwrap(),
        &[Value::Register(-1), Value::Unsigned(0)],
        Width::Narrow,
    )
    .unwrap();
    let dec = encode(
        opcode_id("op_dec").unwrap(),
        &[Value::Register(-1), Value::Unsigned(0)],
        Width::Narrow,
    )
    .unwrap();
    let ret = encode(
        opcode_id("op_ret").unwrap(),
        &[Value::Register(-1)],
        Width::Narrow,
    )
    .unwrap();
    let inc_len = inc.len();
    let code = bytecode(vec![enter.clone(), mov.clone(), inc, dec, ret]);
    let cold = cold_script_profiles("0");
    let arg_block = BlockView::new(&code, &[], 4, 1, cold.arithmetic_profiles());
    let graph = build_graph(&arg_block).unwrap();
    let inc_idx = graph
        .nodes
        .iter()
        .position(|n| n.kind == NodeKind::Inc)
        .expect("Inc node");
    let dec_idx = graph
        .nodes
        .iter()
        .position(|n| n.kind == NodeKind::Dec)
        .expect("Dec node");
    let inc_node = &graph.nodes[inc_idx];
    let dec_node = &graph.nodes[dec_idx];
    // Both define the same register (srcDst read-modify-write).
    assert_eq!(inc_node.def, dec_node.def);
    // The dec reads the inc's definition (the value chain through srcDst).
    assert_eq!(dec_node.children, vec![inc_idx]);
    // The return reads the dec.
    assert_eq!(graph.nodes[graph.return_node].children[0], dec_idx);
    assert_eq!(graph.uses_of(inc_idx), vec![dec_idx]);
    assert!(graph.uses_of(dec_idx).contains(&graph.return_node));
    // Origins point at the real instruction offsets.
    assert_eq!(inc_node.origin.offset, enter.len() + mov.len());
    assert_eq!(dec_node.origin.offset, enter.len() + mov.len() + inc_len);
    // Predictions attached.
    let Prediction::Inc(p) = inc_node.prediction.unwrap() else {
        panic!("inc prediction")
    };
    let Prediction::Dec(p2) = dec_node.prediction.unwrap() else {
        panic!("dec prediction")
    };
    assert_eq!(p.kind, p2.kind);
}

/// A live (interpreter) profile table with `n` empty slots, borrowed from a
/// real compiled script (the live type has a crate-private constructor and
/// is not `Clone`, so the graph tests borrow the script's table directly).
fn cold_script_profiles(src: &str) -> Script {
    script(src)
}

#[test]
fn graph_inc_wide32_schema_is_accepted() {
    // Wide32 op_inc on arg0 (6), then a narrow mov of the result into -1,
    // then a wide32 op_dec on -1 — the dec's operand is defined.
    let enter = encode(opcode_id("op_enter").unwrap(), &[], Width::Narrow).unwrap();
    let inc = encode(
        opcode_id("op_inc").unwrap(),
        &[Value::Register(6), Value::Unsigned(0)],
        Width::Wide32,
    )
    .unwrap();
    let mov = encode(
        opcode_id("op_mov").unwrap(),
        &[Value::Register(-1), Value::Register(6)],
        Width::Narrow,
    )
    .unwrap();
    let dec = encode(
        opcode_id("op_dec").unwrap(),
        &[Value::Register(-1), Value::Unsigned(0)],
        Width::Wide32,
    )
    .unwrap();
    let ret = encode(
        opcode_id("op_ret").unwrap(),
        &[Value::Register(-1)],
        Width::Narrow,
    )
    .unwrap();
    let code = bytecode(vec![enter.clone(), inc, mov, dec, ret]);
    let cold = cold_script_profiles("0");
    let block = BlockView::new(&code, &[], 4, 1, cold.arithmetic_profiles());
    let graph = build_graph(&block).unwrap();
    let inc_node = graph
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Inc)
        .expect("Inc node");
    assert_eq!(inc_node.origin.offset, enter.len());
    assert_eq!(inc_node.children.len(), 1);
    assert_eq!(
        graph.nodes[inc_node.children[0]].kind,
        NodeKind::GetArgument
    );
    // The wide dec redefines local -1 and the return reads it.
    let dec_idx = graph
        .nodes
        .iter()
        .position(|n| n.kind == NodeKind::Dec)
        .expect("Dec node");
    assert_eq!(
        graph.nodes[dec_idx].def,
        Some(jsc_rs::baseline::VirtualRegister::Local(0))
    );
    assert_eq!(graph.nodes[graph.return_node].children[0], dec_idx);

    // The lowering plan sees the same two wide sites.
    let plan = lower_stream_incdecs(&code.bytes, &pinned(1)).unwrap();
    assert_eq!(plan.len(), 2);
    assert_eq!(plan.sites[0].offset, enter.len());
    assert_eq!(plan.sites[0].op, IncDec::Inc);
    assert_eq!(plan.sites[0].src_dst, 6);
    assert_eq!(plan.sites[1].op, IncDec::Dec);
    assert_eq!(plan.sites[1].src_dst, -1);
}

#[test]
fn graph_inc_dec_in_function_stream() {
    // function f(a){ a++; return a-- } f(1) — warmed, then lowered through the
    // function graph and the stream plan.
    let program = script("function f(a){ a++; return a-- } f(1); f(2)");
    program.execute(1_000).unwrap();
    let graph = build_function_graph(&program, 0).unwrap();
    let kinds: Vec<NodeKind> = graph.nodes.iter().map(|n| n.kind).collect();
    assert_eq!(kinds.iter().filter(|k| **k == NodeKind::Inc).count(), 1);
    assert_eq!(kinds.iter().filter(|k| **k == NodeKind::Dec).count(), 1);
    let inc_idx = graph
        .nodes
        .iter()
        .position(|n| n.kind == NodeKind::Inc)
        .unwrap();
    let dec_idx = graph
        .nodes
        .iter()
        .position(|n| n.kind == NodeKind::Dec)
        .unwrap();
    // Inc's operand resolves (through the mov chain) to the argument read.
    let mut cur = graph.nodes[inc_idx].children[0];
    while graph.nodes[cur].kind == NodeKind::GetLocal && !graph.nodes[cur].children.is_empty() {
        cur = graph.nodes[cur].children[0];
    }
    assert_eq!(graph.nodes[cur].kind, NodeKind::GetArgument);
    // Return reads the postfix snapshot (ToNumeric of the post-inc value)
    // while Dec mutates its target scratch register in place; both Inc and
    // Dec chain through the updated parameter binding.
    let ret_child = graph.nodes[graph.return_node].children[0];
    assert_eq!(graph.nodes[ret_child].kind, NodeKind::ToNumeric);
    assert_ne!(ret_child, dec_idx);
    assert_eq!(graph.nodes[dec_idx].children.len(), 1);
    let mut dec_src = graph.nodes[dec_idx].children[0];
    while graph.nodes[dec_src].kind == NodeKind::GetLocal
        && !graph.nodes[dec_src].children.is_empty()
    {
        dec_src = graph.nodes[dec_src].children[0];
    }
    assert_eq!(dec_src, inc_idx);

    // Prefix `++a; return --a` returns Dec's definition directly (via mov/binding).
    let prefix = script("function g(a){ ++a; return --a } g(1); g(2)");
    prefix.execute(1_000).unwrap();
    let pgraph = build_function_graph(&prefix, 0).unwrap();
    let pdec_idx = pgraph
        .nodes
        .iter()
        .position(|n| n.kind == NodeKind::Dec)
        .unwrap();
    let mut pret = pgraph.nodes[pgraph.return_node].children[0];
    while pgraph.nodes[pret].kind == NodeKind::GetLocal && !pgraph.nodes[pret].children.is_empty() {
        pret = pgraph.nodes[pret].children[0];
    }
    assert_eq!(pret, pdec_idx);

    let (code, profiles) = program.function_arithmetic_profiles().next().unwrap();
    let plan = lower_function_incdecs(code, profiles).unwrap();
    assert_eq!(plan.len(), 2);
    let ops: Vec<IncDec> = plan.sites.iter().map(|s| s.op).collect();
    assert_eq!(ops, vec![IncDec::Inc, IncDec::Dec]);
    for site in &plan.sites {
        assert_eq!(
            site.profile_support,
            ProfileSupport::UnsupportedUnaryProfile {
                profile_index: site.profile_index
            }
        );
        let inst = decode_at(&code.bytes, site.offset).unwrap();
        assert!(inst.opcode().name == "op_inc" || inst.opcode().name == "op_dec");
    }
}

#[test]
fn lower_stream_incdecs_wide16_decodes_16bit_register() {
    let enter = encode(opcode_id("op_enter").unwrap(), &[], Width::Narrow).unwrap();
    let dec = encode(
        opcode_id("op_dec").unwrap(),
        &[Value::Register(-300), Value::Unsigned(2)],
        Width::Wide16,
    )
    .unwrap();
    let ret = encode(
        opcode_id("op_ret").unwrap(),
        &[Value::Register(-300)],
        Width::Wide16,
    )
    .unwrap();
    let stream = [enter.as_slice(), dec.as_slice(), ret.as_slice()].concat();
    let plan = lower_stream_incdecs(&stream, &[]).unwrap();
    assert_eq!(plan.len(), 1);
    let site = plan.sites[0];
    assert_eq!(site.offset, enter.len());
    assert_eq!(site.op, IncDec::Dec);
    assert_eq!(site.src_dst, -300);
    assert_eq!(site.profile_index, 2);
    assert_eq!(
        site.profile_support,
        ProfileSupport::UnsupportedUnaryProfile { profile_index: 2 }
    );
    let inst = decode_at(&stream, site.offset).unwrap();
    assert_eq!(inst.width(), Width::Wide16);
}

#[test]
fn lower_and_graph_incdec_reject_constant_and_header_srcdst() {
    for bad_reg in [0, 3, FIRST_CONSTANT_REGISTER] {
        let enter = encode(opcode_id("op_enter").unwrap(), &[], Width::Narrow).unwrap();
        let width = if bad_reg == FIRST_CONSTANT_REGISTER {
            Width::Wide32
        } else {
            Width::Narrow
        };
        let inc = encode(
            opcode_id("op_inc").unwrap(),
            &[Value::Register(bad_reg), Value::Unsigned(0)],
            width,
        )
        .unwrap();
        let ret = encode(
            opcode_id("op_ret").unwrap(),
            &[Value::Register(6)],
            Width::Narrow,
        )
        .unwrap();
        let inst = decode_at(&inc, 0).unwrap();
        let err = lower_incdec_instruction(inst, &[]).unwrap_err();
        assert!(
            matches!(err, DfgError::SchemaMismatch { .. }),
            "bad_reg={bad_reg}: {err:?}"
        );

        let code = bytecode(vec![enter, inc, ret]);
        let err = build_graph(&block(&code)).unwrap_err();
        assert!(
            matches!(err, GraphError::SchemaMismatch { .. }),
            "bad_reg={bad_reg}: {err:?}"
        );
    }
}

#[test]
fn lower_incdec_synthetic_profile_and_out_of_range() {
    let inc = encode(
        opcode_id("op_inc").unwrap(),
        &[Value::Register(-1), Value::Unsigned(0)],
        Width::Narrow,
    )
    .unwrap();
    let inst = decode_at(&inc, 0).unwrap();
    let int32_p = profile(ObservedType::INT32, ObservedResults::from_bits(0).unwrap());
    let site = lower_incdec_instruction(inst, &[int32_p]).unwrap();
    assert_eq!(
        site.profile_support,
        ProfileSupport::SyntheticUnaryProfile { profile_index: 0 }
    );
    assert_eq!(site.prediction.kind, ResultKind::Int32Checked);
    assert_eq!(site.prediction.arith_mode, ArithMode::CheckOverflow);

    let oob = encode(
        opcode_id("op_dec").unwrap(),
        &[Value::Register(-1), Value::Unsigned(2)],
        Width::Narrow,
    )
    .unwrap();
    let inst = decode_at(&oob, 0).unwrap();
    let err = lower_incdec_instruction(inst, &[int32_p]).unwrap_err();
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
fn inc_dec_never_aliases_binary_profile_in_mixed_block() {
    // `a + b` owns BinaryArithProfile slot 0 (warmed with HeapBigInt).
    // `c++` emits placeholder profileIndex 0 and must NOT steal slot 0.
    let program = script("function f(a, b) { let s = a + b; let c = 1; c++; return c } f(1n, 2n)");
    program.execute_value(1_000).unwrap();
    let graph = build_function_graph(&program, 0).unwrap();
    let inc_node = graph
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Inc)
        .expect("Inc node");
    let Prediction::Inc(pred) = inc_node.prediction.unwrap() else {
        panic!("inc prediction");
    };
    assert_eq!(pred.kind, ResultKind::Value);
    assert_ne!(pred.kind, ResultKind::HeapBigInt);
    assert!(!pred.result.intersects(SpeculatedType::HEAP_BIGINT));

    let (code, profiles) = program.function_arithmetic_profiles().next().unwrap();
    assert!(
        !profiles.is_empty(),
        "op_add allocated binary profile slot 0"
    );
    let plan = lower_function_incdecs(code, profiles).unwrap();
    assert_eq!(plan.len(), 1);
    assert_eq!(
        plan.sites[0].profile_support,
        ProfileSupport::UnsupportedUnaryProfile { profile_index: 0 }
    );
    assert_eq!(plan.sites[0].prediction.kind, ResultKind::Value);
}

#[test]
fn predict_inc_dec_usage_negzero_mixed_and_backward_flags() {
    // Arg observed as double -> makeSafe sets MAY_HAVE_DOUBLE_RESULT -> Double Unchecked.
    let dbl_arg = profile(ObservedType::NUMBER, ObservedResults::from_bits(0).unwrap());
    let pred = predict_inc_dec(
        IncDec::Inc,
        ResultType::unknown(),
        Some(dbl_arg),
        NodeFlags::empty(),
    );
    assert!(pred.flags.may_have_double_result());
    assert_eq!(pred.kind, ResultKind::Double);
    assert_eq!(pred.arith_mode, ArithMode::Unchecked);

    // Int32 overflow without double bit: blocked when consumer uses as number,
    // allowed when consumer truncates to int32 (e.g. `| 0`).
    let ovf_only = profile(
        ObservedType::INT32,
        ObservedResults::from_bits(ObservedResults::INT32_OVERFLOW).unwrap(),
    );
    let as_number = predict_inc_dec(
        IncDec::Inc,
        ResultType::number_is_int32(),
        Some(ovf_only),
        NodeFlags::from_bits(NodeFlags::BYTECODE_USES_AS_NUMBER),
    );
    assert_eq!(as_number.kind, ResultKind::Double);
    assert!(!as_number.speculates_int32());

    let truncated = predict_inc_dec(
        IncDec::Inc,
        ResultType::number_is_int32(),
        Some(ovf_only),
        NodeFlags::from_bits(NodeFlags::BYTECODE_USES_AS_INT),
    );
    assert_eq!(truncated.kind, ResultKind::Int32Checked);
    assert_eq!(truncated.arith_mode, ArithMode::CheckOverflow);

    // Negative zero observation sets MAY_NEG_ZERO_IN_BASELINE.
    let neg_zero = profile(
        ObservedType::INT32,
        ObservedResults::from_bits(ObservedResults::NEG_ZERO_DOUBLE).unwrap(),
    );
    let nz = predict_inc_dec(
        IncDec::Dec,
        ResultType::unknown(),
        Some(neg_zero),
        NodeFlags::from_bits(NodeFlags::BYTECODE_NEEDS_NEG_ZERO),
    );
    assert!(
        nz.flags
            .node_may_neg_zero(jsc_rs::dfg::RareCaseProfilingSource::BaselineRareCase)
    );
    assert_eq!(nz.kind, ResultKind::Double);

    // Mixed Int32 + BigInt operand must stay generic Value (neither Int32 nor HeapBigInt).
    let mixed = profile(
        ObservedType::INT32.with_non_number(),
        ObservedResults::from_bits(ObservedResults::HEAP_BIGINT).unwrap(),
    );
    let m = predict_inc_dec(
        IncDec::Inc,
        ResultType::unknown(),
        Some(mixed),
        NodeFlags::empty(),
    );
    assert_eq!(m.kind, ResultKind::Value);
    assert!(m.result.intersects(SpeculatedType::INT32_ONLY));
    assert!(m.result.intersects(SpeculatedType::HEAP_BIGINT));
    assert!(!m.result.intersects(SpeculatedType::STRING));

    // Backward propagation flags match DFGBackwardsPropagationPhase.cpp:426-438.
    let consumer = NodeFlags::from_bits(NodeFlags::BYTECODE_USES_AS_VALUE);
    let child_general = inc_dec_backward_flags(consumer, false, true);
    assert!(child_general.bytecode_uses_as_number());
    assert!(child_general.bytecode_can_ignore_negative_zero());
    assert!(!child_general.bytecode_can_ignore_nan_and_infinity());
    assert_eq!(child_general.bits() & NodeFlags::BYTECODE_USES_AS_OTHER, 0);

    let trunc_consumer = NodeFlags::from_bits(NodeFlags::BYTECODE_USES_AS_INT);
    let child_pow2 = inc_dec_backward_flags(trunc_consumer, true, true);
    assert!(!child_pow2.bytecode_uses_as_number());
    let child_no_nested = inc_dec_backward_flags(trunc_consumer, true, false);
    assert!(child_no_nested.bytecode_uses_as_number());
}

#[test]
fn lower_stream_incdecs_enforces_instruction_and_site_budgets() {
    let inc = encode(
        opcode_id("op_inc").unwrap(),
        &[Value::Register(-1), Value::Unsigned(0)],
        Width::Narrow,
    )
    .unwrap();
    let stream = [inc.as_slice(), inc.as_slice(), inc.as_slice()].concat();

    let err = lower_stream_incdecs_with_budget(&stream, &[], 2, 10).unwrap_err();
    assert_eq!(err, DfgError::BudgetExceeded { limit: 2 });

    let err = lower_stream_incdecs_with_budget(&stream, &[], 10, 2).unwrap_err();
    assert_eq!(err, DfgError::BudgetExceeded { limit: 2 });

    let ok = lower_stream_incdecs_with_budget(&stream, &[], 3, 3).unwrap();
    assert_eq!(ok.len(), 3);
}

#[test]
fn lower_script_incdecs_finds_every_site() {
    let program = script("let a = 1; a++; a--; a++; a");
    let plan = lower_script_incdecs(&program).unwrap();
    assert_eq!(plan.len(), 3);
    let ops: Vec<IncDec> = plan.sites.iter().map(|s| s.op).collect();
    assert_eq!(ops, vec![IncDec::Inc, IncDec::Dec, IncDec::Inc]);
}

#[test]
fn graph_inc_dec_undefined_register_is_structured() {
    // op_inc on a local with no definition and before op_enter.
    let inc = encode(
        opcode_id("op_inc").unwrap(),
        &[Value::Register(-9), Value::Unsigned(0)],
        Width::Narrow,
    )
    .unwrap();
    let ret = encode(
        opcode_id("op_ret").unwrap(),
        &[Value::Register(-9)],
        Width::Narrow,
    )
    .unwrap();
    let code = bytecode(vec![inc, ret]);
    let err = build_graph(&block(&code)).unwrap_err();
    assert!(
        matches!(err, GraphError::UndefinedRegister { .. }),
        "got {err:?}"
    );
}

/// Bounded live differential: ++/-- semantics (Int32 overflow, double,
/// BigInt, string coercion, prefix vs postfix) against the pinned native jsc
/// via the bounded wrapper, plus the Rust engine's own execution of the
/// same expressions. Fixed small case count and bounded output.
#[test]
#[ignore = "requires NATIVE_JSC (bounded wrapper) and timeout"]
fn inc_dec_differential_matches_native_jsc() {
    // Each case is a parenthesized expression; postfix/prefix ++/-- included.
    let exprs: [&str; 16] = [
        "let a=2147483647; a++",
        "let a=-2147483648; a--",
        "let a=0; a++",
        "let a=-0; a++",
        "let a=0.5; a++",
        "let a=1e308; a++",
        "let a=2n; a++",
        "let a=2n; --a",
        "let a='5'; a++",
        "let a=1; ++a",
        "let a=10; a--",
        "let a=NaN; a++",
        "let a=Infinity; a--",
        "let a=true; a++",
        "let a=1; a++ + a",
        "let a=3; a * (a--)",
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
    assert_eq!(lines.len(), exprs.len(), "bounded output line count");

    for (expr, line) in exprs.iter().zip(lines.iter()) {
        let program = script(expr);
        match program.execute_value(10_000) {
            Ok(value) => {
                let rendered = match &value {
                    jsc_rs::interpreter::RuntimeValue::Scalar(word) if word.is_number() => {
                        bits(word.as_number().unwrap())
                    }
                    jsc_rs::interpreter::RuntimeValue::BigInt(v) => format!("bigint:{v}"),
                    other => unreachable!("inc/dec result is number or bigint, got {other:?}"),
                };
                assert_eq!(&rendered, line, "{expr}");
            }
            Err(_) => {
                assert!(line.starts_with("throw:"), "{expr} -> {line}");
            }
        }
    }
}
