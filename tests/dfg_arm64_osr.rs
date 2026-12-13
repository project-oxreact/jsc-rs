// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/dfg/{DFGOSRExit.cpp,DFGSpeculativeJIT.cpp}
//   Source/JavaScriptCore/jit/AssemblyHelpers.cpp
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.
//! Direct OSR entry at the real loop header: imported live values move through
//! parallel shuffles and frame spill slots before resuming loop code.

use std::collections::BTreeMap;

use jsc_rs::compiler::{Script, compile};
use jsc_rs::dfg::arm64_numeric::adapter::{ExitValue, Location};
use jsc_rs::dfg::arm64_numeric::exit::{Op, ValueId};
use jsc_rs::dfg::arm64_numeric::kernel::{LoopKernelError, LoopKernelPlan};
use jsc_rs::dfg::arm64_numeric::{Fpr, Gpr, Instruction};

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

fn loop_script() -> Script {
    script("function f(n){ var s=0; for(var i=0;i<n;i++) s+=i; return s } f(5)")
}

struct LoopShape {
    kernel: LoopKernelPlan,
    induction: ValueId,
    accumulator: ValueId,
}

impl LoopShape {
    fn new(program: &Script) -> Self {
        let kernel = LoopKernelPlan::from_script(program).unwrap();
        let header = kernel
            .plan
            .program
            .blocks
            .iter()
            .find(|block| block.id == kernel.header)
            .unwrap();
        let induction = header
            .instructions
            .iter()
            .find_map(|op| match op {
                Op::Cmp32 { lhs, .. } => Some(*lhs),
                _ => None,
            })
            .unwrap();
        let accumulator = *kernel
            .entry_values
            .keys()
            .find(|value| **value != induction)
            .unwrap();
        Self {
            kernel,
            induction,
            accumulator,
        }
    }

    /// Imported header values: both loop phis plus every non-phi live-in.
    fn imports(
        &self,
        n: i32,
        start: i32,
        accumulator: i32,
        frame_source: Option<u32>,
    ) -> BTreeMap<ValueId, (Location, ExitValue)> {
        let mut imports = BTreeMap::new();
        imports.insert(
            self.induction,
            (Location::Gpr(Gpr(10)), ExitValue::Int32(start)),
        );
        imports.insert(
            self.accumulator,
            (Location::Gpr(Gpr(11)), ExitValue::Int32(accumulator)),
        );
        let live = self.kernel.plan.liveness.live_in[self.kernel.header as usize].clone();
        for value in live {
            if value == self.input_value() {
                imports.insert(value, (Location::Gpr(Gpr(12)), ExitValue::Int32(n)));
                continue;
            }
            let constant = self
                .kernel
                .plan
                .program
                .blocks
                .iter()
                .flat_map(|block| &block.instructions)
                .find_map(|op| match op {
                    Op::Const32 {
                        dst,
                        value: constant,
                    } if *dst == value => Some(*constant as i32),
                    _ => None,
                })
                .expect("live-in constant");
            imports.insert(value, (Location::Gpr(Gpr(13)), ExitValue::Int32(constant)));
        }
        if let Some(slot) = frame_source {
            let (location, value) = imports.get_mut(&self.input_value()).unwrap();
            *location = Location::Frame(slot);
            *value = ExitValue::Int32(n);
        }
        imports
    }

    fn input_value(&self) -> ValueId {
        self.kernel.input_value
    }
}

fn sum_to(n: i32) -> i32 {
    (0..n).sum()
}

#[test]
fn osr_entry_targets_the_real_header_with_parallel_moves() {
    let program = loop_script();
    let shape = LoopShape::new(&program);
    let imports = shape.imports(5, 0, 0, None);
    let entry = shape.kernel.osr_entry(&imports).unwrap();
    assert_eq!(entry.header, shape.kernel.header);
    assert!(matches!(
        entry.code.get(entry.entry_pc),
        Some(Instruction::Label(id)) if *id == shape.kernel.header
    ));
    assert!(
        entry
            .moves
            .iter()
            .any(|instruction| matches!(instruction, Instruction::Mov32 { .. }))
    );
    let run = entry.run().unwrap();
    assert_eq!(
        run.values.get(&shape.accumulator),
        Some(&ExitValue::Int32(sum_to(5)))
    );
    assert_eq!(
        program
            .execute_value(10_000)
            .unwrap()
            .as_scalar()
            .unwrap()
            .as_i32(),
        Some(sum_to(5))
    );
}

#[test]
fn osr_resumes_from_mid_loop_at_several_limits() {
    let program = loop_script();
    let shape = LoopShape::new(&program);
    for (start, limit) in [(0, 0), (0, 5), (2, 5), (3, 7), (5, 5)] {
        let imports = shape.imports(limit, start, sum_to(start), None);
        let run = shape.kernel.osr_entry(&imports).unwrap().run().unwrap();
        assert_eq!(
            run.values.get(&shape.accumulator),
            Some(&ExitValue::Int32(sum_to(limit))),
            "start {start} limit {limit}"
        );
    }
}

#[test]
fn osr_entry_accepts_frame_imports_and_spills() {
    let shape = LoopShape::new(&loop_script());
    let imports = shape.imports(6, 1, sum_to(1), Some(0));
    let entry = shape.kernel.osr_entry(&imports).unwrap();
    assert!(
        entry
            .moves
            .iter()
            .any(|instruction| matches!(instruction, Instruction::LoadFrame32 { .. }))
    );
    let run = entry.run().unwrap();
    assert_eq!(
        run.values.get(&shape.accumulator),
        Some(&ExitValue::Int32(sum_to(6)))
    );
}

#[test]
fn osr_entry_refuses_unknown_values_and_mixed_homes() {
    let shape = LoopShape::new(&loop_script());
    let mut imports = shape.imports(5, 0, 0, None);
    imports.insert(99, (Location::Gpr(Gpr(9)), ExitValue::Int32(0)));
    assert!(matches!(
        shape.kernel.osr_entry(&imports),
        Err(LoopKernelError::MissingLocation(99))
    ));

    let mut imports = shape.imports(5, 0, 0, None);
    imports.insert(
        shape.input_value(),
        (Location::Fpr(Fpr(0)), ExitValue::Int32(5)),
    );
    assert!(matches!(
        shape.kernel.osr_entry(&imports),
        Err(LoopKernelError::UnsupportedHome)
    ));
}

#[test]
fn osr_entry_reports_limit_bailouts() {
    let shape = LoopShape::new(&loop_script());
    // Force an Int32 overflow in the accumulator by resuming near the limit.
    let imports = shape.imports(4, 0, i32::MAX - 1, None);
    let error = shape.kernel.osr_entry(&imports).unwrap().run().unwrap_err();
    assert!(matches!(error, LoopKernelError::Bailed(_)));
}

#[test]
fn osr_resume_budget_is_typed() {
    let shape = LoopShape::new(&loop_script());
    let imports = shape.imports(5, 0, 0, None);
    let entry = shape.kernel.osr_entry(&imports).unwrap();
    match entry.run_budget(1) {
        Err(LoopKernelError::Machine(jsc_rs::dfg::arm64_numeric::MachineError::StepLimit {
            ..
        })) => {}
        other => panic!("expected a typed step limit, got {other:?}"),
    }
}
