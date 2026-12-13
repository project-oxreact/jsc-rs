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

const DRIFT: &str = r#"
    function add(x,y){return (x+y)%65521}
    function run(f,g,x,saved){
        for(var i=0;i<64;i++){
            var fn=i===53?g:f;
            x=fn(x,i);
        }
        return saved;
    }
    function different(x,y){
        edenGC();print("callback");fullGC();
        if (fail) throw y;
        return x+y;
    }
    var fail=false,hits=0,marker={n:42};
    for(var k=0;k<4;k++)run(add,add,1,null);
    function check(){
        var keep={n:40};
        print(run(add,different,1,keep)===keep);
        fail=true;
        try{run(add,different,2,marker)}
        catch(e){print(e)}
        finally{hits++}
    }
    check();print(hits);
"#;

const COERCE: &str = r#"
    function add(x,y){return (x+y)%65521}
    function loop(x,v){
        for(var i=0;i<64;i++)x=add(x,i===55?v:i);
        return x;
    }
    var hits=0;
    for(var k=0;k<4;k++)loop(1,55);
    print(loop(1,{valueOf(){hits++;fullGC();return 55}}));
    print(hits);
"#;
const DEPTH: &str = r#"
    function down(n){if(n<=0)return 0;return down(n-1)+n}
    var total=0;
    for(var i=0;i<6;i++)total+=down(12);
    print(total);print(down(52));
"#;

fn output(tier: &mut BaselineTier<'_>) -> String {
    let mut text = String::new();
    tier.execute_value_with_output(60_000, |args| {
        text.push_str(&args[0].try_display(48).unwrap());
        text.push('\n');
    })
    .unwrap();
    assert_eq!(tier.capacity_stats().resident.pins, 0);
    text
}

#[test]
fn drift_preserves_owners_order_and_early_abort() {
    let code = script(DRIFT);
    for abort in [false, true] {
        let mut tier = BaselineTier::new(&code);
        for id in [0, 1] {
            tier.compile_requested(Some(id)).unwrap().unwrap();
        }
        let guards = [0, 1].map(|i| tier.code_watchpoint(Some(i)).unwrap());
        let mut out = Vec::new();
        let result = tier.execute_value_with_output_result(60_000, |args| {
            let text = args[0].try_display(48).unwrap();
            out.push(text);
            if out.len() == 1 {
                assert_eq!(out[0], "callback");
                for w in &guards {
                    assert!(w.invalidate());
                }
                if abort {
                    return Err(Error::BudgetExceeded(91));
                }
            }
            Ok(())
        });
        if abort {
            assert_eq!(result, Err(Error::BudgetExceeded(91)));
            assert_eq!(out, ["callback"]);
        } else {
            result.unwrap();
            assert_eq!(out, ["callback", "true", "callback", "53", "1"]);
        }
        assert!(tier.stats().active_returns > 0);
        assert_eq!(tier.capacity_stats().resident.pins, 0);
        assert_eq!(output(&mut tier), "callback\ntrue\ncallback\n53\n1\n");
    }
}

#[test]
fn quota_and_eviction_recheck_each_publication() {
    let code = script(
        "function add(x,i){return (x+i)%65521} function via(x){for(var i=0;i<280;i++)x=add(x,i);return x} function idle(x){return x+1} via(1);",
    );
    let expected = code.execute_value(60_000).unwrap();
    let mut tier = BaselineTier::with_limits(
        &code,
        Limits {
            entries: 2,
            ..Default::default()
        },
    );
    for _ in 0..2 {
        assert_eq!(tier.execute_value(60_000).unwrap(), expected);
    }
    let before = tier.stats().clone();
    assert_eq!(tier.execute_value(60_000).unwrap(), expected);
    assert_eq!(tier.stats().active_returns - before.active_returns, 279);
    assert_eq!(tier.stats().active_windows - before.active_windows, 2);
    let old = [0, 1].map(|i| tier.code_watchpoint(Some(i)).unwrap());
    tier.compile_requested(Some(2)).unwrap().unwrap();
    assert!(old.iter().any(|w| w.version().is_none()));
    for _ in 0..2 {
        assert_eq!(tier.execute_value(60_000).unwrap(), expected);
    }
    let stats = tier.capacity_stats();
    assert!(stats.evictions > 0);
    assert!(stats.peak.entries <= 2);
    assert_eq!(stats.resident.pins, 0);
}

#[test]
fn slow_conversion_and_recursive_unwind_are_single_shot() {
    for (source, expected) in [(COERCE, "2017\n1\n"), (DEPTH, "468\n1378\n")] {
        let code = script(source);
        let mut tier = BaselineTier::new(&code);
        for _ in 0..2 {
            assert_eq!(output(&mut tier), expected);
        }
        assert!(tier.stats().active_returns > 0);
        if source == DEPTH {
            assert!(tier.stats().active_side_exits > 0);
        }
    }
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_active_transcripts() {
    let shell = std::env::var_os("NATIVE_JSC").expect("set bounded NATIVE_JSC");
    for source in [COERCE, DEPTH, DRIFT] {
        let result = std::process::Command::new(&shell)
            .args(["-e", source])
            .output()
            .unwrap();
        assert!(result.status.success() && result.stderr.is_empty());
        let code = script(source);
        let mut tier = BaselineTier::new(&code);
        for _ in 0..2 {
            assert_eq!(output(&mut tier).as_bytes(), result.stdout);
        }
    }
}

#[test]
fn recursive_budget_interrupt_drops_saved_frames_before_reentry() {
    let source = "function sum(n){if(n===0)return 0;return sum(n-1)+n} sum(45);";
    let code = script(source);
    let mut tier = BaselineTier::new(&code);
    for _ in 0..2 {
        assert_eq!(tier.execute_value(5000).unwrap().to_number(), 1035.);
    }
    let before = tier.stats().active_side_exits;
    for budget in (107..115).chain([220, 260, 300, 340, 380, 420, 460, 500]) {
        assert_eq!(
            tier.execute_value(budget),
            code.execute_value(budget),
            "budget {budget}"
        );
        assert_eq!(tier.capacity_stats().resident.pins, 0);
    }
    assert!(tier.stats().active_side_exits > before);
    let growths = tier.stats().active_stack_growths;
    assert!(growths > 0);
    assert_eq!(tier.execute_value(5000).unwrap().to_number(), 1035.);
    assert_eq!(tier.stats().active_stack_growths, growths);
    assert_eq!(tier.capacity_stats().resident.pins, 0);
}
