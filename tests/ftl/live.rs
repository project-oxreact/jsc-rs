// SPDX-License-Identifier: BSD-3-Clause
use super::*;

const RUN: &str = "
function sum(n,step){let i=0;let s=0;while(i<n){s=s+step;i=i+1}return s}
function pick(flag,a){if(flag)return a+1;return a-1}
function div(a,b){return a/b}
function mul(a,b){return a*b}
for(var k=0;k<48;k++){
 sum(3,2);pick(k<30,k);div(12,3);mul(k,3);
}
print(sum(5,7));
print(pick(true,9));
print(sum(3,2147483647));
print(div(3,2));
print(1/mul(-1,0));
let hits=0;
let o={valueOf(){hits=hits+1;return 10}};
print(mul(o,2));
print(hits);
0;
";

fn compare_vm() -> Vec<f64> {
    let mut expected = Vec::new();
    script(RUN)
        .execute_value_with_output(30000, |args| expected.push(args[0].to_number()))
        .unwrap();
    let code = script(RUN);
    let mut tier = ftl::FtlTier::new(&code);
    let mut result = Vec::new();
    tier.execute_with_output(30000, |args| result.push(args[0].to_number()))
        .unwrap();
    assert_eq!(expected, result);
    let stats = tier.stats();
    // The overflowing sum can reenter the loop with a double accumulator.
    assert_eq!((stats.compiled, stats.loop_versions), (5, 1));
    assert!(stats.native_returns >= 4 && stats.backedges > 0);
    assert_eq!(stats.guards, 1);
    assert_eq!(stats.exits, 3);
    assert_eq!(stats.errors, 0);
    result
}
#[test]
fn vm_output_and_native_counters() {
    assert_eq!(
        compare_vm(),
        [35.0, 10.0, 6442450941.0, 1.5, f64::NEG_INFINITY, 20.0, 1.0]
    );
}
#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn bounded_jsc() {
    let output = std::process::Command::new("timeout")
        .arg("15s")
        .arg(std::env::var_os("NATIVE_JSC").unwrap())
        .args(["-e", RUN])
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output.status);
    let js = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| line.parse::<f64>().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(compare_vm(), js);
}
#[test]
fn exact_vm_fuel_across_retry() {
    use jsc_rs::interpreter::Error;
    let src = "function f(n,b){let i=0;let s=0;while(i<n){s=s+b;i=i+1}return s}f(3,2147483647)";
    let s = script(src);
    for _ in 0..36 {
        s.execute_value(500).unwrap();
    }
    let mut tier = ftl::FtlTier::new(&s);
    let reference = script(src);
    for fuel in [1, 5, 9, 12, 15, 21, 27, 30, 34, 41, 47, 52, 65, 80, 96, 150] {
        let actual = tier.execute_value(fuel);
        let expected = reference.execute_interpreted_value(fuel);
        match (actual, expected) {
            (Ok(x), Ok(y)) => assert_eq!(x, y),
            (Err(Error::BudgetExceeded(x)), Err(Error::BudgetExceeded(y))) => {
                assert_eq!(x, y, "budget {fuel}")
            }
            other => panic!("budget {fuel} {other:?}"),
        }
    }
    assert_eq!(
        (
            tier.stats().compiled,
            tier.stats().retired,
            tier.stats().widened,
            tier.stats().loop_versions
        ),
        (3, 1, 1, 1)
    );
    assert!(tier.stats().budget_exits > 0 && tier.stats().exits > 0);
}
