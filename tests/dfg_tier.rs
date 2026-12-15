// SPDX-License-Identifier: BSD-3-Clause

//! End-to-end optimizing-tier execution over real compiled scripts.
//!
//! These tests use the interpreter's own warm-up counters and arithmetic
//! profiles. They compare the DFG tier with the bytecode interpreter, the
//! opt-in Baseline JIT when that feature is enabled, and the pinned native
//! shell through `NATIVE_JSC`.

use jsc_rs::compiler::{Script, compile};
use jsc_rs::dfg::{
    CompiledDfgPlan, DfgBackend, DfgCompiledCode, DfgRefusal, DfgStats, DfgTier, ReferenceBackend,
};
use std::cell::Cell;
use std::rc::Rc;

const BUDGET: usize = 20_000_000;

fn compile_script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).expect("compile test script")
}

fn interpreter_value(source: &str) -> jsc_rs::compiler::RuntimeValue {
    compile_script(source)
        .execute_interpreted_value(BUDGET)
        .expect("interpreter execution")
}

fn tier_value(source: &str) -> (jsc_rs::compiler::RuntimeValue, DfgStats) {
    let script = compile_script(source);
    let mut tier = DfgTier::new(&script);
    let value = tier.execute_value(BUDGET).expect("dfg tier execution");
    (value, tier.stats().clone())
}

#[test]
fn selected_function_entries_execute_arithmetic_loops() {
    let source = "function sum(n){let s=0;let i=0;while(i<n){s=s+i;i++;}return s;} \
                  let r=0; for(let k=0;k<1500;k++) r=sum(3); r=sum(200); r;";
    let expected = interpreter_value(source);
    let (actual, stats) = tier_value(source);
    assert_eq!(actual, expected);
    assert!(
        stats.compiled_blocks > 0,
        "the optimizing tier should select a function block: {stats:?}"
    );
    assert!(
        stats.graph_entries > 0,
        "the selected function should execute at entry: {stats:?}"
    );
    assert_eq!(
        stats.graph_returns,
        stats.graph_entries + stats.graph_osr_entries,
        "every selected entry must return or exit: {stats:?}"
    );
}

struct CountingBackend {
    inner: ReferenceBackend,
    compiles: Rc<Cell<usize>>,
}

impl DfgBackend for CountingBackend {
    fn compile(&mut self, plan: &CompiledDfgPlan) -> Result<Box<dyn DfgCompiledCode>, DfgRefusal> {
        self.compiles.set(self.compiles.get() + 1);
        self.inner.compile(plan)
    }
}

#[test]
fn a_backend_can_be_replaced_at_the_compilation_seam() {
    let source = "function sum(n){let s=0;let i=0;while(i<n){s=s+i;i++;}return s;} \
                  let r=0; for(let k=0;k<1500;k++) r=sum(3); r=sum(200); r;";
    let script = compile_script(source);
    let compiles = Rc::new(Cell::new(0));
    let mut tier = DfgTier::new(&script).with_backend(Box::new(CountingBackend {
        inner: ReferenceBackend,
        compiles: compiles.clone(),
    }));
    let value = tier.execute_value(BUDGET).expect("backend execution");
    assert_eq!(value, interpreter_value(source));
    assert!(
        compiles.get() > 0,
        "the tier should compile through the supplied backend"
    );
}

#[test]
fn loop_osr_executes_from_a_seeded_loop_header() {
    let source = "function sum(n){let s=0;let i=0;while(i<n){s=s+i;i++;}return s;} sum(3000);";
    let expected = interpreter_value(source);
    let (actual, stats) = tier_value(source);
    assert_eq!(actual, expected);
    assert!(
        stats.graph_osr_entries > 0,
        "a single hot loop should use loop OSR: {stats:?}"
    );
    assert!(stats.graph_returns > 0, "{stats:?}");
}

#[test]
fn overflow_exit_recompiles_and_matches_the_interpreter() {
    let source = "function add(a,b){return a+b;} \
                  let r=0; for(let k=0;k<1500;k++) r=add(1,2); \
                  r=add(2147483647,1); r=add(2,3); r;";
    let expected = interpreter_value(source);
    let (actual, stats) = tier_value(source);
    assert_eq!(actual, expected);
    assert!(
        stats.osr_exits > 0,
        "the overflow call should leave the speculative graph: {stats:?}"
    );
    assert!(
        stats.recompiles > 0,
        "the exited graph should be recompiled: {stats:?}"
    );
    assert!(
        stats.invalidations > 0,
        "the exited graph should be invalidated: {stats:?}"
    );
}

#[test]
fn an_unrepresentable_frame_is_accounted_as_a_fallback() {
    // The unused object argument cannot enter the reference evaluator. The
    // tier must charge a fallback and leave the interpreter frame untouched.
    let source = "function add(a,b,junk){return a+b;} \
                  let r=0; for(let k=0;k<1500;k++) r=add(1,2,{}); r;";
    let expected = interpreter_value(source);
    let (actual, stats) = tier_value(source);
    assert_eq!(actual, expected);
    assert!(
        stats.fallback_entries > 0,
        "the declined graph should be counted as a fallback: {stats:?}"
    );
    assert_eq!(stats.graph_entries, 0, "{stats:?}");
}

#[test]
fn osr_guard_exits_recover_loop_registers_and_recompile() {
    let source =
        "function grow(n){let s=0;let i=0;while(i<n){s=s+1000000;i++;}return s;} grow(3000);";
    let expected = interpreter_value(source);
    let (actual, stats) = tier_value(source);
    assert_eq!(actual, expected);
    assert!(
        stats.graph_osr_entries > 0,
        "the loop should enter through OSR: {stats:?}"
    );
    assert!(
        stats.osr_exits > 0,
        "the guard should exit and recover: {stats:?}"
    );
    assert!(
        stats.invalidations > 0 && stats.recompiles > 0,
        "an exit should invalidate and recompile: {stats:?}"
    );
    assert!(stats.last_exit.is_some(), "{stats:?}");
}

#[test]
fn multiple_loop_osr_points_and_reexecution_budgets() {
    // First loop overflows after OSR entry and exits back to the interpreter;
    // the second loop at a distinct op_loop_hint offset must still be able to
    // enter the recompiled graph in the same activation.
    let source = "function twoLoops(n) { \
                  let a = 0; let i = 0; while (i < n) { a = a + 1000000; i++; } \
                  let b = 0; let j = 0; while (j < n) { b = b + j; j++; } \
                  return a + b; } twoLoops(2500);";
    let expected = interpreter_value(source);
    let (actual, stats) = tier_value(source);
    assert_eq!(actual, expected);
    assert!(
        stats.graph_osr_entries >= 2,
        "distinct loop headers in one activation should both attempt DFG OSR: {stats:?}"
    );
    assert!(
        stats.osr_exits >= 1 && stats.recompiles >= 1,
        "first-loop overflow should exit and recompile before second loop OSR: {stats:?}"
    );

    // Tight instruction budget must terminate with BudgetExceeded inside DFG graph evaluation.
    let tight = compile_script(
        "function spin(n) { let s = 0; let i = 0; while (i < n) { s = s + 1; i++; } return s; } spin(50000);",
    );
    let mut tier = DfgTier::new(&tight);
    let err = tier
        .execute_value(25_000)
        .expect_err("tight budget must stop DFG loop execution");
    assert!(
        matches!(err, jsc_rs::interpreter::Error::BudgetExceeded(_)),
        "expected BudgetExceeded, got {err:?}"
    );
    assert!(
        tier.stats().budget_exits > 0,
        "budget exhaustion during DFG evaluation must be accounted: {:?}",
        tier.stats()
    );
}

fn minimal_interpreter_budget(source: &str) -> (usize, jsc_rs::compiler::RuntimeValue) {
    let expected = interpreter_value(source);
    let mut lo = 0usize;
    let mut hi = BUDGET;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if compile_script(source)
            .execute_interpreted_value(mid)
            .is_ok()
        {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    (lo, expected)
}

#[test]
fn exact_vm_fuel_matches_interpreter_across_entry_osr_and_guard_exits() {
    let cases = [
        // 1. Hot function entry with strength reduction & folded `if (i < 0)` branch.
        "function spec(n){let s=0;let i=0;while(i<n){if(i<0){s=s+999;}s=s+(i*1)+(i*2)+(i|0);i++;}return s;} \
         let r=0; for(let k=0;k<1200;k++) r=spec(3); r=spec(60); r;",
        // 2. Single hot loop entering via Loop OSR (<= 2048 iterations).
        "function sum(n){let s=0;let i=0;while(i<n){s=s+i;i++;}return s;} sum(1500);",
        // 3. Hot loop OSR entry -> mid-loop overflow OSR exit -> interpreter resume & recompile.
        "function grow(n){let s=0;let i=0;while(i<n){s=s+1500000;i++;}return s;} grow(1600);",
    ];
    for source in cases {
        let (min_budget, expected) = minimal_interpreter_budget(source);

        // At exact minimal budget, DFG tier must succeed with the identical value.
        let script_ok = compile_script(source);
        let mut tier_ok = DfgTier::new(&script_ok);
        let actual = tier_ok
            .execute_value(min_budget)
            .expect("dfg tier must succeed at exact minimal interpreter budget");
        assert_eq!(actual, expected);
        assert!(
            tier_ok.stats().graph_entries + tier_ok.stats().graph_osr_entries > 0,
            "dfg tier should execute compiled graph for `{source}`: {:?}",
            tier_ok.stats()
        );

        // Below minimal budget, DFG tier must fail with the exact same BudgetExceeded(pc)
        // as the bytecode interpreter across multiple tight probes.
        for delta in [1usize, 2, 5, 17, 64] {
            if min_budget < delta {
                continue;
            }
            let budget = min_budget - delta;
            let interp_err = compile_script(source)
                .execute_interpreted_value(budget)
                .expect_err("interpreter must exceed budget");
            let script_tight = compile_script(source);
            let mut tier_tight = DfgTier::new(&script_tight);
            let dfg_err = tier_tight
                .execute_value(budget)
                .expect_err("dfg tier must exceed budget");
            assert_eq!(
                dfg_err, interp_err,
                "exact BudgetExceeded(pc) mismatch for delta={delta} (budget={budget}) on `{source}`"
            );
        }
    }
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn dfg_tier_matches_the_baseline_tier_and_interpreter() {
    use jsc_rs::baseline::BaselineTier;

    let source = "function add(a,b){return a+b;} \
                  let r=0; for(let k=0;k<1500;k++) r=add(1,2); \
                  r=add(2147483647,1); r=add(2,3); r;";
    let expected = interpreter_value(source);
    let baseline_script = compile_script(source);
    let mut baseline = BaselineTier::new(&baseline_script);
    let baseline_value = baseline
        .execute_value(BUDGET)
        .expect("baseline tier execution");
    assert_eq!(baseline_value, expected);
    let (dfg_value, stats) = tier_value(source);
    assert_eq!(dfg_value, expected);
    assert!(stats.graph_entries > 0, "{stats:?}");
}

#[test]
#[ignore = "requires NATIVE_JSC pointing at bounded/jsc"]
fn dfg_tier_matches_the_pinned_native_shell() {
    use std::process::Command;

    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to bounded/jsc");
    let cases = [
        "function sum(n){let s=0;let i=0;while(i<n){s=s+i;i++;}return s;} print(sum(1500));",
        "function add(a,b){return a+b;} let r=0; for(let k=0;k<1200;k++) r=add(1,2); r=add(2147483647,1); print(add(2,3));",
        "function spec(n){let s=0;let i=0;while(i<n){if(i<0){s=s+999;}s=s+(i*1)+(i*2)+(i|0);i++;}return s;} let r=0; for(let k=0;k<400;k++) r=spec(3); print(spec(120));",
    ];
    for source in cases {
        let output = Command::new(&native)
            .args(["-e", source])
            .output()
            .expect("launch pinned native shell");
        assert!(
            output.status.success() && output.stderr.is_empty(),
            "native shell failed: {output:?}"
        );
        let native_out = String::from_utf8(output.stdout).expect("utf-8 native output");
        let script = compile_script(source);
        let mut tier = DfgTier::new(&script);
        let mut tier_out = String::new();
        tier.execute_value_with_output(BUDGET, |args| {
            for (index, value) in args.iter().enumerate() {
                if index != 0 {
                    tier_out.push(' ');
                }
                tier_out.push_str(
                    &value
                        .try_display(jsc_rs::interpreter::HOST_STRING_LIMIT)
                        .expect("display dfg output"),
                );
            }
            tier_out.push('\n');
        })
        .expect("dfg tier execution");
        assert_eq!(tier_out, native_out);
    }
}

#[test]
fn osr_backend_throw_reaches_the_callers_handler() {
    use jsc_rs::dfg::{DfgEntry, DfgExecution, DfgFrame};
    use jsc_rs::interpreter::RuntimeValue;
    use jsc_rs::values::ValueBits;

    struct ThrowAtLoop;
    impl DfgBackend for ThrowAtLoop {
        fn compile(&mut self, _: &CompiledDfgPlan) -> Result<Box<dyn DfgCompiledCode>, DfgRefusal> {
            Ok(Box::new(Self))
        }
    }
    impl DfgCompiledCode for ThrowAtLoop {
        fn execute(
            &mut self,
            entry: DfgEntry,
            _: &CompiledDfgPlan,
            _: &mut DfgFrame<'_>,
            budget: usize,
        ) -> DfgExecution {
            let DfgEntry::OsrLoop { bytecode_offset } = entry else {
                return DfgExecution::Unsupported;
            };
            DfgExecution::Threw {
                pc: bytecode_offset,
                value: RuntimeValue::Scalar(ValueBits::from_i32(41)),
                remaining_budget: budget.checked_sub(1).unwrap(),
            }
        }
    }

    let script = compile_script(
        "function f(n){let i=0;while(i<n)i++;return i}
        let x=0; try { x=f(3000) } catch(e) { x=e } finally { x++ } x;",
    );
    let mut tier = DfgTier::new(&script).with_backend(Box::new(ThrowAtLoop));
    assert_eq!(
        tier.execute_value(90_000).unwrap(),
        RuntimeValue::Scalar(ValueBits::from_i32(42))
    );
    assert_eq!(tier.stats().graph_osr_entries, 1);
}

#[test]
#[ignore = "requires bounded RUST_SHELL"]
fn shell_rejects_competing_tiers_before_effects() {
    for option in [
        "--baseline-jit",
        "--baseline-report",
        "--baseline-profile",
        "--ftl-jit",
        "--ftl-jit-stats",
    ] {
        let out = std::process::Command::new(
            std::env::var_os("RUST_SHELL").expect("set bounded Rust wrapper"),
        )
        .arg(env!("CARGO_BIN_EXE_jsc"))
        .args(["--dfg-tier", option, "-e", "print(123)"])
        .output()
        .unwrap();
        assert!(!out.status.success() && out.stdout.is_empty(), "{out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("cannot be combined"),
            "{out:?}"
        );
    }
}
