// SPDX-License-Identifier: BSD-3-Clause
#![cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]

use jsc_rs::{
    baseline::{BaselineTier, capacity::Limits},
    compiler::{Script, compile},
    interpreter::Error,
};

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

const NESTED: &str = r#"
    function leaf(o){return o.n}
    function middle(o,x){var y=leaf(o);return y+x.k}
    function outer(o,x){var y=middle(o,x);return y+x.k}
    var box={n:1}, other={k:1};
    for(var i=0;i<40;i++)outer(box,other);
    var reads=0;
    function run(){return outer({get n(){reads++;edenGC();print("pause");fullGC();return 40}},{k:1})}
    print(run()+":"+reads);
"#;
const TYPED: &str = r#"
    function update(a,i){a[i]=a[i]+1;return a[i]}
    function invoke(fn,a,i){return fn(a,i)+1}
    var a=new Int32Array(2);
    for(var i=0;i<48;i++)invoke(update,a,0);
    print(invoke(update,a,0)+":"+a[0]);
"#;
const THROW: &str = r#"
    function leaf(o){return o.n}
    function middle(o){return leaf(o)+1}
    function outer(o){var v=41;try{return middle(o)}catch(e){return v+e.x}finally{done++}}
    var done=0,hits=0;
    for(var i=0;i<40;i++)outer({n:i});
    print(outer({get n(){hits++;fullGC();throw {x:1}}})+":"+hits+":"+done);
"#;

fn run(tier: &mut BaselineTier<'_>) -> String {
    let mut output = String::new();
    tier.execute_value_with_output(50_000, |args| {
        output.push_str(&args[0].try_display(64).unwrap());
        output.push('\n');
    })
    .unwrap();
    assert_eq!(tier.capacity_stats().resident.pins, 0);
    output
}

#[test]
fn transferred_leases_survive_collection_revocation_and_abort() {
    let code = script(NESTED);
    for abort in [false, true] {
        let mut tier = BaselineTier::new(&code);
        assert_eq!(run(&mut tier), "pause\n42:1\n");
        let before = tier.stats().clone();
        let guards = [0, 1, 2].map(|i| tier.code_watchpoint(Some(i)).unwrap());
        let mut out = Vec::new();
        let result = tier.execute_value_with_output_result(50_000, |args| {
            let text = args[0].try_display(64).unwrap();
            if text == "pause" {
                for w in &guards {
                    assert!(w.invalidate());
                }
                let nested = script("edenGC();fullGC();42");
                assert_eq!(
                    BaselineTier::new(&nested).execute_value(1000)?.to_number(),
                    42.
                );
                assert!(guards.iter().all(|w| w.version().is_some()));
                if abort {
                    return Err(Error::BudgetExceeded(77));
                }
            }
            out.push(text);
            Ok(())
        });
        if abort {
            assert_eq!(result, Err(Error::BudgetExceeded(77)));
        } else {
            result.unwrap();
            assert_eq!(out, ["pause", "42:1"]);
        }
        assert!(tier.capacity_stats().peak.pins >= 3);
        assert_eq!(tier.capacity_stats().resident.pins, 0);
        assert!(tier.stats().direct_call_chain_deopts > before.direct_call_chain_deopts);
        assert!(guards.iter().all(|w| w.version().is_none()));
        assert_eq!(run(&mut tier), "pause\n42:1\n");
        assert!(guards.iter().all(|w| !w.invalidate()));
    }
}

#[test]
fn typed_stores_and_exceptional_calls_commit_once() {
    for (source, out) in [(TYPED, "50:49\n"), (THROW, "42:1:41\n")] {
        let code = script(source);
        let mut tier = BaselineTier::new(&code);
        run(&mut tier);
        let before = tier.stats().clone();
        assert_eq!(run(&mut tier), out);
        let stats = tier.stats();
        assert!(stats.direct_call_chain_entries > before.direct_call_chain_entries);
        if source == TYPED {
            assert!(stats.typed_native.stores > before.typed_native.stores);
            assert_eq!(stats.typed_native.write_failures, 0);
        } else {
            assert!(stats.direct_call_chain_deopts > before.direct_call_chain_deopts);
        }
        assert_eq!(
            tier.all_block_stats()
                .values()
                .map(|s| s.direct_call_chain_entries)
                .sum::<usize>(),
            stats.direct_call_chain_entries
        );
        assert_eq!(
            tier.all_block_stats()
                .values()
                .map(|s| s.direct_call_chain_returns)
                .sum::<usize>(),
            stats.direct_call_chain_returns
        );
        assert_eq!(
            tier.all_block_stats()
                .values()
                .map(|s| s.direct_call_chain_deopts)
                .sum::<usize>(),
            stats.direct_call_chain_deopts
        );
    }
}

#[test]
fn pressure_never_evicts_suspended_callers() {
    let code = script(NESTED);
    for entries in 0..=3 {
        let mut tier = BaselineTier::with_limits(
            &code,
            Limits {
                entries,
                ..Default::default()
            },
        );
        for _ in 0..2 {
            assert_eq!(run(&mut tier), "pause\n42:1\n");
        }
        assert!(tier.capacity_stats().peak.entries <= entries);
        if entries < 2 {
            assert_eq!(tier.stats().direct_call_chain_entries, 0);
        }
    }
}

#[test]
fn exact_budget_at_chain_boundaries() {
    let src = "function leaf(x){return x+2}function f(cb,n){return cb(n)+1}for(var i=0;i<36;i++)f(leaf,i);f(leaf,39)";
    let reference = script(src);
    let code = script(src);
    let mut tier = BaselineTier::new(&code);
    let mut high = 4096;
    let mut low = 0;
    for _ in 0..12 {
        let n = (low + high) / 2;
        match reference.execute_interpreted_value(n) {
            Ok(_) => high = n,
            Err(Error::BudgetExceeded(_)) => low = n,
            other => panic!("{other:?}"),
        }
    }
    assert!(high > 18 && high < 4096);
    for budget in high - 18..=high {
        assert_eq!(
            tier.execute_value(budget),
            reference.execute_interpreted_value(budget),
            "budget={budget}"
        );
        assert_eq!(tier.capacity_stats().resident.pins, 0);
    }
    assert!(tier.stats().budget_exits > 0 && tier.stats().direct_call_chain_entries > 0);
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_chain_transcripts() {
    let shell = std::env::var_os("NATIVE_JSC").expect("set bounded NATIVE_JSC");
    for src in [NESTED, THROW, TYPED] {
        let out = std::process::Command::new(&shell)
            .args(["-e", src])
            .output()
            .unwrap();
        assert!(out.status.success() && out.stderr.is_empty());
        assert_eq!(
            run(&mut BaselineTier::new(&script(src))).as_bytes(),
            out.stdout
        );
    }
}

#[test]
fn revoking_leaf_while_parent_is_suspended_blocks_inline_resume() {
    let source = r#"
        function add(x){return x+1}
        function parent(o){var x=o.n;return add(x)}
        for(var i=0;i<40;i++){add(i);parent({n:i})}
        print(parent({get n(){print("pause");fullGC();return 41}}));
    "#;
    let code = script(source);
    let mut tier = BaselineTier::new(&code);
    assert_eq!(run(&mut tier), "pause\n42\n");
    assert!(
        tier.compiled_block(Some(1))
            .unwrap()
            .inlined_callees()
            .contains(&0)
    );
    let leaf = tier.code_watchpoint(Some(0)).unwrap();
    let parent = tier.code_watchpoint(Some(1)).unwrap();
    let before = tier.stats().inlined_call_hits;
    let mut out = Vec::new();
    tier.execute_value_with_output(50_000, |args| {
        let text = args[0].try_display(64).unwrap();
        if text == "pause" {
            assert!(leaf.invalidate());
        }
        out.push(text);
    })
    .unwrap();
    assert_eq!(out, ["pause", "42"]);
    assert_eq!(tier.stats().inlined_call_hits - before, 40);
    assert!(!parent.is_valid());
    assert!(!leaf.is_valid());
    assert_eq!(tier.capacity_stats().resident.pins, 0);
    assert_eq!(run(&mut tier), "pause\n42\n");
    assert!(!leaf.invalidate());
    assert!(!parent.invalidate());
}

#[test]
fn repeated_dynamic_calls_validate_receiver_and_lexical_parent() {
    let source = r#"
        function make(x){return function(y){return this.n+x+y}}
        function apply(o,x){return o.f(x)}
        var a={n:1,f:make(20)},b={n:3,f:make(7)};
        for(var i=0;i<40;i++)apply(a,i);
        print(apply(a,21)+":"+apply(b,1));
    "#;
    let code = script(source);
    let mut tier = BaselineTier::new(&code);
    for _ in 0..2 {
        assert_eq!(run(&mut tier), "42:11\n");
    }
    // These closures share a script index but have distinct captured
    // parents. Only the full VM can reconstruct their scope links.
    assert_eq!(tier.stats().direct_call_chain_entries, 0);
}
