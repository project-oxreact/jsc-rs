// SPDX-License-Identifier: BSD-3-Clause
// Original Rust test suite (see LICENSE).

//! Tests for frontend script-block classification and analysis in
//! `jsc_rs::baseline::aarch64::script`.

use jsc_rs::baseline::aarch64::script::{
    BlockClass, ScriptError, UnsupportedEffect, ValueKind, analyze_block, classify_block,
};
use jsc_rs::bytecode::{METADATA_COUNT, WIDE16, WIDE32};
use jsc_rs::compiler::{BlockView, Script, compile};
use jsc_rs::emitter::Bytecode;
use std::collections::BTreeMap;

fn view(code: &Bytecode) -> BlockView<'_> {
    BlockView::new(code, &[], 0, 0, &[])
}

fn compile_source(source: &str) -> Script {
    let utf16: Vec<u16> = source.encode_utf16().collect();
    compile(&utf16).expect("compile test script")
}

#[test]
fn script_classifies_entry_and_function_blocks() {
    let script = compile_source("let x = 1; let y = 2; x + y;");
    let info = classify_block(script.entry_block(), BlockClass::Entry).unwrap();
    assert_eq!(info.class, BlockClass::Entry);
    assert_eq!(info.parameters, 0);
    assert!(info.locals >= 2);
    assert!(info.constants >= 2);
    assert_eq!(info.widths.narrow, true);
    assert!(!info.widths.wide16 && !info.widths.wide32);
    assert_eq!(info.profiles_used, 1);
    assert_eq!(info.branches, 0);

    let script = compile_source("function f(a,b){ return a+b; } f(1,2);");
    let info = classify_block(script.function_block(0).unwrap(), BlockClass::Function(0)).unwrap();
    assert_eq!(info.class, BlockClass::Function(0));
    assert_eq!(info.parameters, 2);
    assert_eq!(info.profiles_used, 1);
    assert!(info.instructions > 0);
}

#[test]
fn script_classifies_wide_widths() {
    let narrow = Bytecode {
        bytes: vec![135],
        out_of_line: BTreeMap::new(),
        metadata_counts: [0; METADATA_COUNT],
    };
    let wide16 = Bytecode {
        bytes: vec![WIDE16, 135],
        out_of_line: BTreeMap::new(),
        metadata_counts: [0; METADATA_COUNT],
    };
    let wide32 = Bytecode {
        bytes: vec![WIDE32, 135],
        out_of_line: BTreeMap::new(),
        metadata_counts: [0; METADATA_COUNT],
    };
    let mixed = Bytecode {
        bytes: vec![WIDE16, 135, 135],
        out_of_line: BTreeMap::new(),
        metadata_counts: [0; METADATA_COUNT],
    };

    assert!(
        classify_block(view(&narrow), BlockClass::Entry)
            .unwrap()
            .widths
            .narrow
    );
    let info = classify_block(view(&wide16), BlockClass::Entry).unwrap();
    assert!(info.widths.wide16 && !info.widths.narrow);
    let info = classify_block(view(&wide32), BlockClass::Entry).unwrap();
    assert!(info.widths.wide32 && !info.widths.narrow);
    let info = classify_block(view(&mixed), BlockClass::Entry).unwrap();
    assert!(info.widths.is_mixed());
}

#[test]
fn script_infers_scalar_kinds() {
    // Unknown arguments select the guarded int32 path, whose fast result is Int32.
    let script = compile_source("function f(a,b){ return a+b; } f(1,2);");
    let analysis =
        analyze_block(script.function_block(0).unwrap(), BlockClass::Function(0)).unwrap();
    assert_eq!(analysis.kinds.get(&-6), Some(&ValueKind::Int32));
    assert_eq!(analysis.unsupported, Vec::new());

    // Double locals flow through moves into a double add.
    let script = compile_source("function f(){ let x=1.5; let y=2.5; return x+y; } f();");
    let analysis =
        analyze_block(script.function_block(0).unwrap(), BlockClass::Function(0)).unwrap();
    assert_eq!(analysis.kinds.get(&-8), Some(&ValueKind::Double));

    // Loop induction and accumulator stay Int32; the comparison is Boolean.
    let script = compile_source("let s=0; for(let i=0;i<3;i=i+1) s=s+i;");
    let analysis = analyze_block(script.entry_block(), BlockClass::Entry).unwrap();
    assert_eq!(analysis.kinds.get(&-2), Some(&ValueKind::Int32)); // s
    assert_eq!(analysis.kinds.get(&-4), Some(&ValueKind::Int32)); // i
    assert_eq!(analysis.kinds.get(&-7), Some(&ValueKind::Boolean)); // i < 3
    assert!(analysis.arithmetic_feedback.len() >= 2);
    // s and the i copy are live across the loop back edge.
    assert!(
        analysis
            .live_in
            .iter()
            .any(|set| set.contains(&-2) && set.contains(&-6))
    );
}

#[test]
fn script_reports_unsupported_effects() {
    let script = compile_source("let o = {}; o.x = 1;");
    let analysis = analyze_block(script.entry_block(), BlockClass::Entry).unwrap();
    let effects: Vec<_> = analysis.unsupported.iter().map(|op| op.effect).collect();
    assert!(effects.contains(&UnsupportedEffect::Allocation));
    assert!(effects.contains(&UnsupportedEffect::PropertyAccess));

    let script = compile_source("let x = 1; x++;");
    let analysis = analyze_block(script.entry_block(), BlockClass::Entry).unwrap();
    assert!(
        analysis
            .unsupported
            .iter()
            .any(|op| op.effect == UnsupportedEffect::TypeConversion)
    );

    let script = compile_source("throw 1;");
    let analysis = analyze_block(script.entry_block(), BlockClass::Entry).unwrap();
    assert!(
        analysis
            .unsupported
            .iter()
            .any(|op| op.effect == UnsupportedEffect::Exception)
    );

    let script = compile_source("function f(a){ return a+1; } f(1);");
    let analysis = analyze_block(script.entry_block(), BlockClass::Entry).unwrap();
    assert!(
        analysis
            .unsupported
            .iter()
            .any(|op| op.effect == UnsupportedEffect::Call)
    );

    // Non-scalar constants are rejected rather than miscompiled.
    let script = compile_source("let x = 'a'; x + 1;");
    assert!(matches!(
        analyze_block(script.entry_block(), BlockClass::Entry),
        Err(ScriptError::InvalidConstant { .. })
    ));
}
