// SPDX-License-Identifier: BSD-3-Clause
#![cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]

// Run twice in the same opt-in tier. Report the second run only, with
// warm code but a new realm. The counters describe ABI vectors and root
// maps, not allocator traffic in parsing, printing or the rest of the VM.
use jsc_rs::{baseline::BaselineTier, compiler::compile};

const WORK: [(&str, &str, &str); 4] = [
    (
        "short",
        r#"
        function inc(n){return n+1}
        for(var i=0;i<48;i++)inc(i);
        print(inc(41));
    "#,
        "42",
    ),
    (
        "guard",
        r#"
        function add(n){return n+1}
        for(var i=0;i<48;i++)add(i%4===0?"x":i);
        print(add("x"));
    "#,
        "x1",
    ),
    (
        "suspend",
        r#"
        function call(f,x){var y=f(x);return y.n+x.n}
        function id(x){return x}
        var o={n:21};
        for(var i=0;i<48;i++)call(id,o);
        print(call(id,o));
    "#,
        "42",
    ),
    (
        "collect",
        r#"
        function call(f,x){var y=f(x);return y.n+x.n}
        function id(x){return x}
        function collect(x){edenGC();fullGC();return x}
        var o={n:21};
        for(var i=0;i<48;i++)call(i%24===23?collect:id,o);
        print(call(id,o));
    "#,
        "42",
    ),
];

#[test]
fn steady_state_root_work() {
    for (case, source, expected) in WORK {
        let code = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
        let mut tier = BaselineTier::new(&code);
        for pass in 0..2 {
            let before = *tier.root_stats();
            let initial = tier.stats().clone();
            let mut out = String::new();
            tier.execute_value_with_output(100_000, |args| {
                out.push_str(&args[0].try_display(40).unwrap())
            })
            .unwrap();
            assert_eq!(out, expected);
            assert_eq!(tier.capacity_stats().resident.pins, 0);
            if pass == 0 {
                continue;
            }
            let stats = tier.stats();
            let entries = stats.native_entries - initial.native_entries;
            let s = tier.root_stats();
            let scans = s.scanned_slots - before.scanned_slots;
            let full = s.mapped_slots - before.mapped_slots;
            assert!(scans <= full);
            if case != "short" {
                assert!(scans * 2 < full, "{case}: {scans}/{full}");
            }
            let growths = s.bridge_growths - before.bridge_growths;
            let borrowed = s.borrowed_inputs - before.borrowed_inputs;
            let outputs = s.output_clones - before.output_clones;
            assert_eq!(growths, 0, "{case}");
            assert!(s.scratch_bytes <= 128 * 1024);
            if case == "suspend" {
                assert!(borrowed > outputs);
            }
            assert!(entries >= 48, "{case} {stats:?}");
            if case == "guard" {
                assert!(s.mapped_guard_exits > before.mapped_guard_exits);
            }
            if matches!(case, "suspend" | "collect") {
                assert!(
                    s.mapped_handoffs > before.mapped_handoffs
                        && s.mapped_resumes > before.mapped_resumes
                );
                assert!(s.live_cell_slots > before.live_cell_slots);
            }
            assert_eq!(s.conservative_frames, before.conservative_frames);
            println!(
                "{case} entries={entries} growths={growths} scratch={} borrowed={borrowed} outputs={outputs} scans={scans}/{full} map_allocs={} maps={}",
                s.scratch_bytes, s.plan_allocations, s.plan_bytes
            );
        }
    }
}

const WEAK: &str = r#"
    function keep(holder,step){var k=holder.k;step();return k}
    function noop(){}
    var holder={k:{}},table=new WeakMap;
    for(var i=0;i<40;i++)keep(holder,noop);
    function collect(){
        holder.k=null;
        print("nested");
        edenGC();fullGC();
    }
    holder.k={};
    table.set(holder.k,{n:42});
    var k=keep(holder,collect);
    fullGC();
    print(table.get(k).n);
"#;

fn script(source: &str) -> jsc_rs::compiler::Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

#[test]
fn last_key_in_caller_survives_revocation_nested_execution_and_budget_abort() {
    use jsc_rs::{
        baseline::capacity::{Limits, Usage},
        interpreter::Error,
    };
    let code = script(WEAK);
    let mut tier = BaselineTier::with_limits(
        &code,
        Limits {
            entries: 1,
            ..Default::default()
        },
    );
    let reference = script(WEAK);
    let mut expected = String::new();
    reference
        .execute_value_with_output(50_000, |args| {
            expected.push_str(&args[0].try_display(40).unwrap())
        })
        .unwrap();
    assert_eq!(expected, "nested42");
    let nested = script(WORK[3].1);
    for abort in [true, false] {
        tier.execute_value(50_000).unwrap();
        let old = tier.code_watchpoint(Some(0)).unwrap();
        let mut out = String::new();
        let result = tier.execute_value_with_output_result(50_000, |args| {
            if out.is_empty() {
                assert!(old.invalidate());
                BaselineTier::new(&nested).execute_value(50_000)?;
                assert!(old.version().is_some());
                if abort {
                    return Err(Error::BudgetExceeded(123));
                }
            }
            out.push_str(&args[0].try_display(40).unwrap());
            Ok(())
        });
        if abort {
            assert_eq!(result, Err(Error::BudgetExceeded(123)));
        } else {
            result.unwrap();
            assert_eq!(out, expected);
        }
        assert!(old.version().is_none());
        assert_eq!(tier.capacity_stats().resident, Usage::default());
    }
    assert!(tier.root_stats().revoked_entries > 0);
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_sparse_reference_transcripts() {
    let shell = std::env::var_os("NATIVE_JSC").expect("set bounded NATIVE_JSC");
    for source in WORK.iter().map(|(_, s, _)| *s).chain([WEAK]) {
        let result = std::process::Command::new(&shell)
            .args(["-e", source])
            .output()
            .unwrap();
        assert!(
            result.status.success() && result.stderr.is_empty(),
            "{result:?}"
        );
        let code = script(source);
        let mut tier = BaselineTier::new(&code);
        tier.execute_value(50_000).unwrap();
        let mut out = String::new();
        tier.execute_value_with_output(50_000, |args| {
            out.push_str(&args[0].try_display(40).unwrap());
            out.push('\n');
        })
        .unwrap();
        assert_eq!(out.as_bytes(), result.stdout);
    }
}
