// SPDX-License-Identifier: BSD-3-Clause
#![cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]

use jsc_rs::baseline::{
    BaselineTier,
    capacity::{Limits, Usage},
};
use jsc_rs::compiler::{Script, compile};
use jsc_rs::interpreter::RuntimeValue;

const NESTED: &str = r#"
    function parent(f,n){var x=f(n);return x+1}
    function child(n){return n+1}
    function gc(n){edenGC();fullGC();return n+1}
    for (var i=0;i<40;i++)parent(child,i);
    print(parent(gc,40),parent(child,1));
"#;
const SWAP: &str = r#"
    function plus(n){return n+1}
    function minus(n){return n-1}
    for(var i=0;i<40;i++)plus(i);
    for(var j=0;j<40;j++)minus(j);
    print(plus(41));
"#;
fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

fn line(out: &mut String, args: &[RuntimeValue]) {
    out.push_str(
        &args
            .iter()
            .map(|v| v.try_display(80).unwrap())
            .collect::<Vec<_>>()
            .join(" "),
    );
    out.push('\n');
}

fn run(tier: &mut BaselineTier<'_>) -> String {
    let mut out = String::new();
    tier.execute_value_with_output(100_000, |args| line(&mut out, args))
        .unwrap();
    assert_eq!(tier.capacity_stats().resident.pins, 0);
    out
}

#[test]
fn pressure_protects_dormant_native_caller_through_gc() {
    for entries in [1, 2] {
        let script = script(NESTED);
        let mut tier = BaselineTier::with_limits(
            &script,
            Limits {
                entries,
                ..Default::default()
            },
        );
        assert_eq!(run(&mut tier), "42 3\n");
        let capacity = tier.capacity_stats();
        assert_eq!(capacity.peak.entries, entries, "{capacity:?}");
        assert_eq!(capacity.peak.pins, entries, "{capacity:?}");
        assert!(tier.stats().native_call_resumes > 0, "{:?}", tier.stats());
        assert!(tier.compiled_block(Some(0)).is_some());
        if entries == 1 {
            assert!(capacity.refusals > 0);
            assert!(tier.compiled_block(Some(1)).is_none());
        }
    }
}

#[test]
fn tight_cache_recycles_cold_mappings_and_charges_page_padding() {
    let script = script(SWAP);
    let mut tier = BaselineTier::with_limits(
        &script,
        Limits {
            entries: 1,
            ..Default::default()
        },
    );
    assert_eq!(run(&mut tier), "42\n");
    let stats = tier.capacity_stats();
    assert!(stats.evictions >= 2, "{stats:?}");
    let code = tier.compiled_block(Some(0)).unwrap();
    let (start, end) = code.mapping_range();
    assert_eq!(stats.resident.executable_bytes, end - start);
    assert!(stats.resident.metadata_bytes >= code.code_bytes().len());
    assert!(tier.compiled_block(Some(1)).is_none());
    assert_eq!(stats.peak.entries, 1);
}

#[test]
fn impossible_budgets_keep_execution_interpreted() {
    for limits in [
        Limits {
            entries: 0,
            ..Default::default()
        },
        Limits {
            executable_bytes: 1,
            ..Default::default()
        },
        Limits {
            metadata_bytes: 1,
            ..Default::default()
        },
    ] {
        let script = script(SWAP);
        let mut tier = BaselineTier::with_limits(&script, limits);
        assert_eq!(run(&mut tier), "42\n");
        assert_eq!(tier.stats().native_entries, 0);
        assert_eq!(tier.capacity_stats().resident, Usage::default());
        assert!(tier.capacity_stats().refusals > 0);
    }
}

const REENTER: &str = r#"
    function outer(f,n){var x=f(n);return x+1}
    function id(n){return n}
    function trigger(n){print("nested");fullGC();return n}
    for (var i=0;i<40;i++)outer(id,i);
    print(outer(trigger,41));
"#;

fn single(script: &Script) -> BaselineTier<'_> {
    BaselineTier::with_limits(
        script,
        Limits {
            entries: 1,
            ..Default::default()
        },
    )
}

#[test]
fn watchpoint_fired_in_nested_host_call_bypasses_native_resume() {
    let outer = script(REENTER);
    let nested = script(NESTED);
    let mut tier = single(&outer);
    let expected = "nested\n42\n";
    assert_eq!(run(&mut tier), expected);
    let old = tier.code_watchpoint(Some(0)).unwrap();
    let version = old.version().unwrap();
    let before = tier.stats().clone();
    let mut actual = String::new();
    tier.execute_value_with_output(100_000, |args| {
        if actual.is_empty() {
            assert!(old.invalidate());
            assert_eq!(run(&mut single(&nested)), "42 3\n");
            assert_eq!(old.version(), Some(version));
            assert!(!old.is_valid());
        }
        line(&mut actual, args);
    })
    .unwrap();
    assert_eq!(actual, expected);
    assert_eq!(tier.root_stats().invalidated_blocks, 1);
    assert_eq!(tier.root_stats().revoked_entries, 1);
    let after = tier.stats();
    assert_eq!(
        after.native_call_handoffs - before.native_call_handoffs,
        after.native_call_resumes - before.native_call_resumes + 1
    );
    assert_eq!(tier.capacity_stats().resident, Usage::default());
    assert!(old.version().is_none());
    assert_eq!(run(&mut tier), expected);
    let current = tier.code_watchpoint(Some(0)).unwrap();
    assert!(current.version().unwrap() > version);
    assert!(!old.invalidate());
    assert!(current.is_valid());
    drop(tier);
    assert!(current.version().is_none());
}

#[test]
fn abort_in_suspended_call_drops_pin_and_retires_only_invalidated_code() {
    use jsc_rs::interpreter::Error;
    let outer = script(REENTER);
    let mut tier = single(&outer);
    assert_eq!(run(&mut tier), "nested\n42\n");
    for revoke in [false, true] {
        let target = tier.code_watchpoint(Some(0)).unwrap();
        let baseline = tier.capacity_stats().resident;
        let before = tier.stats().native_call_handoffs;
        let result = tier.execute_value_with_output_result(100_000, |_| {
            if revoke {
                assert!(target.invalidate());
            }
            Err(Error::BudgetExceeded(123))
        });
        assert_eq!(result, Err(Error::BudgetExceeded(123)));
        assert!(tier.stats().native_call_handoffs > before);
        assert_eq!(
            tier.capacity_stats().resident,
            if revoke { Usage::default() } else { baseline }
        );
        assert_eq!(target.is_valid(), !revoke);
        assert_eq!(run(&mut tier), "nested\n42\n");
    }
}

const UNWIND: &str = r#"
    function read(o){return o.x+1}
    function other(n){return n-1}
    var obj = {x:1};
    for(var i=0;i<40;++i)read(obj);
    var bad = {get x(){edenGC();fullGC();throw 42}};
    try {read(bad)} catch(e){print(e)}
    for(var j=0;j<40;++j)other(j);
    print(other(43));
"#;

#[test]
fn throwing_property_getter_releases_caller_for_eviction() {
    let code = script(UNWIND);
    let mut tier = single(&code);
    assert_eq!(run(&mut tier), "42\n42\n");
    let stats = tier.stats();
    assert!(stats.native_property_handoffs > 0, "{stats:?}");
    assert_eq!(
        stats.native_property_handoffs - stats.native_property_resumes,
        1
    );
    assert!(tier.capacity_stats().evictions > 0);
    assert!(tier.compiled_block(Some(0)).is_none());
    assert!(tier.compiled_block(Some(1)).is_some());
}

const PROPERTY: &str = r#"
    function read(o){return o.x}
    var p={x:42},a=Object.create(p);
    for (var i=0;i<40;++i)read(a);
    edenGC();fullGC();print(read(a));
"#;

#[test]
fn exact_limits_include_guards_and_reject_one_byte_less() {
    let code = script(PROPERTY);
    let mut tier = single(&code);
    assert_eq!(run(&mut tier), "42\n");
    let usage = tier.capacity_stats().resident;
    assert_eq!(usage.entries, 1);
    assert!(tier.stats().property_cache_hits > 0);
    assert!(usage.executable_bytes > 0 && usage.metadata_bytes > 0);
    let limits = Limits {
        entries: 1,
        executable_bytes: usage.executable_bytes,
        metadata_bytes: usage.metadata_bytes,
    };
    for (limits, expected) in [
        (limits, usage),
        (
            Limits {
                executable_bytes: usage.executable_bytes - 1,
                ..limits
            },
            Usage::default(),
        ),
        (
            Limits {
                metadata_bytes: usage.metadata_bytes - 1,
                ..limits
            },
            Usage::default(),
        ),
    ] {
        let mut tier = BaselineTier::with_limits(&code, limits);
        for _ in 0..2 {
            assert_eq!(run(&mut tier), "42\n");
            assert_eq!(tier.capacity_stats().resident, expected);
            assert_eq!(
                tier.capacity_stats().peak.metadata_bytes,
                expected.metadata_bytes
            );
            assert_eq!(
                tier.capacity_stats().peak.executable_bytes,
                expected.executable_bytes
            );
            assert_eq!(tier.stats().native_entries > 0, expected.entries != 0);
        }
    }
}

#[test]
fn exhausted_instruction_budget_in_callee_releases_exact_caller() {
    use jsc_rs::interpreter::Error;
    let reference = script(REENTER);
    let outer = script(REENTER);
    let mut tier = single(&outer);
    assert_eq!(run(&mut tier), "nested\n42\n");
    let target = tier.code_watchpoint(Some(0)).unwrap();
    // Find the last budget before the nested host call. Keep the search
    // independent of bytecode layout and bound every interpreter execution.
    let (mut low, mut high) = (0, 100_000);
    for _ in 0..17 {
        if high - low <= 1 {
            break;
        }
        let mid = (high + low) / 2;
        let mut reached = false;
        let result = reference.execute_interpreted_with_output_result(mid, |_| {
            reached = true;
            Ok(())
        });
        assert!(matches!(result, Ok(_) | Err(Error::BudgetExceeded(_))));
        if reached { high = mid } else { low = mid }
    }
    assert_eq!(high - low, 1);
    for budget in [low, high] {
        let before = tier.stats().clone();
        let expected = reference.execute_interpreted_value(budget);
        assert!(matches!(expected, Err(Error::BudgetExceeded(_))));
        assert_eq!(tier.execute_value(budget), expected);
        let now = tier.stats();
        assert_eq!(
            now.native_call_handoffs - before.native_call_handoffs,
            now.native_call_resumes - before.native_call_resumes + 1
        );
        assert_eq!(tier.capacity_stats().resident.pins, 0);
        assert!(target.is_valid());
    }
    assert_eq!(run(&mut tier), "nested\n42\n");
}

// All recursive callers share a single mapping. Fire one event at the
// bottom and require each pending resume to check that event separately.
const CHAIN: &str = r#"
    function descend(self,n,f) {
        if (n) return self(self,n-1,f)+1;
        return f();
    }
    function leaf(){return 38}
    function collect(){print("bottom");edenGC();fullGC();return 38}
    for(var i=0;i<40;++i)descend(descend,0,leaf);
    print(descend(descend,4,collect));
"#;

#[test]
fn nested_leases_share_one_mapping_and_all_check_their_version() {
    let code = script(CHAIN);
    let mut tier = single(&code);
    assert_eq!(run(&mut tier), "bottom\n42\n");
    let stats = tier.capacity_stats();
    assert_eq!(stats.peak.entries, 1);
    assert_eq!(stats.peak.pins, 5, "{stats:?}");
    let target = tier.code_watchpoint(Some(0)).unwrap();
    let mut result = String::new();
    tier.execute_value_with_output(100_000, |args| {
        if result.is_empty() {
            assert!(target.invalidate());
        }
        line(&mut result, args);
    })
    .unwrap();
    assert_eq!(result, "bottom\n42\n");
    assert_eq!(tier.root_stats().revoked_entries, 5);
    assert_eq!(tier.root_stats().invalidated_blocks, 1);
    assert_eq!(tier.capacity_stats().resident, Usage::default());
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_capacity_transcripts() {
    let shell = std::env::var_os("NATIVE_JSC").expect("set bounded NATIVE_JSC");
    for source in [
        NESTED, SWAP, REENTER, UNWIND, PROPERTY, CHAIN, JETTISON, SLOW, CATCH, LINK,
    ] {
        let result = std::process::Command::new(&shell)
            .args(["-e", source])
            .output()
            .unwrap();
        assert!(
            result.status.success() && result.stderr.is_empty(),
            "{result:?}"
        );
        for entries in [0, 1, 2] {
            let code = script(source);
            let mut tier = BaselineTier::with_limits(
                &code,
                Limits {
                    entries,
                    ..Default::default()
                },
            );
            assert_eq!(run(&mut tier).as_bytes(), result.stdout);
            assert!(tier.capacity_stats().peak.entries <= entries);
        }
    }
}

#[test]
fn negative_entries_use_only_spare_capacity() {
    use jsc_rs::baseline::{CompileError, RefusalReason};
    let code = script(
        r#"
        function hot(n){return n+1}
        function guarded(n){return eval("n+1")}
        for(var i=0;i<40;i++)hot(i);
        for(var j=0;j<40;j++)guarded(j);
        print(hot(41));
    "#,
    );
    for entries in [1, 2] {
        let mut tier = BaselineTier::with_limits(
            &code,
            Limits {
                entries,
                ..Default::default()
            },
        );
        assert_eq!(run(&mut tier), "42\n");
        assert_eq!(tier.capacity_stats().evictions, 0);
        assert!(tier.compiled_block(Some(0)).is_some());
        assert_eq!(
            tier.refusal(Some(1)).cloned(),
            (entries == 2).then_some(CompileError::Refused(RefusalReason::HasEvalSites))
        );
        assert!(tier.code_watchpoint(Some(1)).is_none());
    }
}

const JETTISON: &str = r#"
    function f(outer,fn,x){if(outer){var y=fn(x);return y+1}return x+1}
    function drive(){
        for(var i=0;i<32;++i)f(false,null,"s");
        print("during");fullGC();
        for(var j=0;j<12;++j)f(false,null,j);
        return 41;
    }
    print(f(true,drive,0));
"#;

#[test]
fn jettison_during_call_cannot_resume_the_replacement() {
    use jsc_rs::baseline::JettisonReason;
    for entries in [1, 2] {
        let code = script(JETTISON);
        let mut tier = BaselineTier::with_limits(
            &code,
            Limits {
                entries,
                ..Default::default()
            },
        );
        assert_eq!(tier.compile_requested(Some(0)), Some(Ok(())));
        let old = tier.code_watchpoint(Some(0)).unwrap();
        let version = old.version();
        let mut output = String::new();
        tier.execute_value_with_output(100_000, |args| {
            if output.is_empty() {
                assert!(!old.is_valid());
                assert_eq!(old.version(), version);
            }
            line(&mut output, args);
        })
        .unwrap();
        assert_eq!(output, "during\n42\n");
        assert!(old.version().is_none());
        assert_eq!(tier.capacity_stats().resident.pins, 0);
        let counters = tier.block_stats(Some(0)).unwrap();
        assert_eq!(
            counters.last_jettison,
            Some(JettisonReason::ExcessiveSlowExits)
        );
        assert_eq!(counters.call_handoffs, 1);
        assert_eq!(counters.call_resumes, 0);
        assert_eq!(counters.recompilations, entries - 1);
        if entries == 1 {
            assert!(tier.is_jettisoned(Some(0)));
            assert_eq!(tier.capacity_stats().resident, Usage::default());
            assert_eq!(tier.recompile_block(Some(0)), Ok(true));
        } else {
            assert_eq!(tier.capacity_stats().peak.entries, 2);
        }
        assert!(!old.invalidate());
        assert!(tier.code_watchpoint(Some(0)).unwrap().is_valid());
    }
}

#[test]
fn cold_eviction_does_not_reset_permanent_retirement() {
    use jsc_rs::baseline::JettisonReason;
    let code = script(SWAP);
    let mut tier = single(&code);
    for round in 0..=2 {
        assert_eq!(tier.compile_requested(Some(0)), Some(Ok(())));
        let old = tier.code_watchpoint(Some(0)).unwrap();
        assert!(tier.invalidate_block(Some(0), JettisonReason::Explicit));
        assert!(old.version().is_none());
        if round < 2 {
            assert_eq!(tier.recompile_block(Some(0)), Ok(true));
        }
        assert_eq!(tier.compile_requested(Some(1)), Some(Ok(())));
    }
    assert!(tier.is_retired(Some(0)));
    assert_eq!(tier.compile_requested(Some(0)), None);
    assert_eq!(tier.stats().recompilations, 2);
    assert_eq!(tier.stats().jettisons, 3);
    assert_eq!(tier.capacity_stats().peak.entries, 1);
    assert_eq!(run(&mut tier), "42\n");
    assert!(tier.is_retired(Some(0)));
}

const SLOW: &str = r#"
    function add(x){var n=x+1;return n+1}
    print(add({valueOf(){print("convert");fullGC();return 40}}));
"#;
const CATCH: &str = r#"
    function read(obj,f){var keep=obj.x;try{return f()}catch(e){return keep.n}}
    function fail(){fullGC();throw 1}
    print(read({x:{n:42}},fail));
"#;

#[test]
fn conversion_watchpoint_skips_slow_resume_and_never_replays() {
    let code = script(SLOW);
    let mut tier = single(&code);
    assert_eq!(tier.compile_requested(Some(0)), Some(Ok(())));
    let old = tier.code_watchpoint(Some(0)).unwrap();
    let mut out = String::new();
    tier.execute_value_with_output(100_000, |args| {
        if out.is_empty() {
            assert!(old.invalidate());
        }
        line(&mut out, args);
    })
    .unwrap();
    assert_eq!(out, "convert\n42\n");
    assert_eq!(tier.stats().native_slow_resumes, 0);
    assert_eq!(tier.root_stats().revoked_entries, 1);
    assert_eq!(tier.capacity_stats().resident, Usage::default());
}

#[test]
fn exception_only_operand_survives_collecting_call_in_compiled_try() {
    let code = script(CATCH);
    let mut tier = single(&code);
    assert_eq!(tier.compile_requested(Some(0)), Some(Ok(())));
    assert!(
        tier.compiled_block(Some(0))
            .unwrap()
            .has_exception_handlers()
    );
    assert_eq!(run(&mut tier), "42\n");
    assert!(tier.root_stats().conservative_frames > 0);
    assert!(tier.stats().native_call_handoffs > 0);
    assert!(tier.stats().abrupt_completions > 0);
}

const LINK: &str = r#"
    function parent(flag,fn,n){if(flag){return fn(n)}return n}
    function child(n){return n+1}
    function spare(x){return x-1}
    for(var i=0;i<40;++i)parent(true,child,i);
    print(parent(false,child,42));
"#;

#[test]
fn eviction_unlinks_incoming_calls_without_jettisoning_the_caller() {
    use jsc_rs::baseline::CallSiteState;
    let code = script(LINK);
    let mut tier = BaselineTier::with_limits(
        &code,
        Limits {
            entries: 2,
            ..Default::default()
        },
    );
    assert_eq!(run(&mut tier), "42\n");
    let caller = tier.code_watchpoint(Some(0)).unwrap();
    let callee = tier.code_watchpoint(Some(1)).unwrap();
    let (&(_, pc), site) = tier
        .all_call_site_feedback()
        .iter()
        .find(|((id, _), site)| *id == Some(0) && site.targets.contains(&1))
        .unwrap();
    let before = site.invalidations;
    assert_eq!(tier.compile_requested(Some(2)), Some(Ok(())));
    assert_eq!(tier.capacity_stats().evictions, 1);
    assert!(caller.is_valid());
    assert!(callee.version().is_none());
    let site = tier.call_site_feedback(Some(0), pc).unwrap();
    assert_eq!(site.state, CallSiteState::Unlinked);
    assert_eq!(site.invalidations, before + 1);
    assert!(site.targets.is_empty());
    assert_eq!(tier.stats().jettisons, 0);
}
