// SPDX-License-Identifier: BSD-3-Clause
#![cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]

use jsc_rs::{
    baseline::BaselineTier,
    compiler::{Script, compile},
};
use std::time::Instant;

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

const MIXED: &str = r#"
function select(n,b,v,w,x,t){ if(b)return (n+t)%65521;return (n-t)%65521 }
function loop(f,n){for(var i=0;i<64;i++)n=f(n,i<30,null,undefined,false,i,42);return n}
var n=1;for(var j=0;j<4;j++)n=loop(select,n);n;
"#;
const PAIR: &str = r#"
function left(n,x){if(n<=0)return x;return right(x,n-1,true,7)+1}
function right(x,n,b,k){if(n<=0)return x+k;return left(n-1,x+k)+2}
var x=0;for(var j=0;j<12;j++)x+=left(18,j);x;
"#;
const CAPTURE: &str = r#"
function make(b){const bias=b;return function(x,i){return (x+i+bias)%65521}}
function loop(f,n){for(var i=0;i<64;i++)n=f(n,i);return n}
var f=make(7),n=1;for(var j=0;j<4;j++)n=loop(f,n);n;
"#;
fn measure(name: &str, source: &str, minimum: usize) {
    let code = script(source);
    let expected = code.execute_value(60000).unwrap();
    let t = Instant::now();
    let actual = code.execute_value(60000).unwrap();
    let vm = t.elapsed();
    assert_eq!(actual, expected);
    for enabled in [false, true] {
        let mut tier = BaselineTier::new(&code);
        tier.set_active_calls(enabled);
        assert_eq!(tier.execute_value(60000).unwrap(), expected);
        let before = tier.stats().clone();
        let t = Instant::now();
        let value = tier.execute_value(60000).unwrap();
        let native = t.elapsed();
        assert_eq!(value, expected);
        let after = tier.stats();
        let fast = after.active_returns - before.active_returns;
        let calls = after.direct_call_chain_entries - before.direct_call_chain_entries;
        let deopts = after.direct_call_chain_deopts - before.direct_call_chain_deopts;
        let copies = after.chain_copy_words - before.chain_copy_words;
        let reused = after.chain_reused_words - before.chain_reused_words;
        let saved = after.chain_avoided_words - before.chain_avoided_words;
        let scope = after.active_scope_reads - before.active_scope_reads;
        let exits = after.active_side_exits - before.active_side_exits;
        eprintln!(
            "{name} active={enabled} vm={vm:?} tier={native:?} chained={calls} fast={fast} copied={copies} reused={reused} avoided={saved} deopts={deopts} scope={scope} exits={exits}"
        );
        assert_eq!(tier.capacity_stats().resident.pins, 0);
        assert_eq!(after.inlined_call_hits, before.inlined_call_hits);
        if name == "pair" {
            assert_eq!(copies + reused, 648);
        }
        if name == "mixed" {
            assert_eq!(copies + reused, 1792);
            if enabled {
                assert!(reused >= 1000);
            }
        }
        if enabled {
            if matches!(name, "closure" | "shared") {
                assert!(scope >= minimum);
            }
            if matches!(name, "pair" | "shared") {
                assert!(saved > 0);
                assert!(deopts < 4);
            }
            assert!(fast >= minimum)
        } else {
            assert_eq!(fast, 0)
        }
    }
}
#[test]
fn mixed_banks() {
    measure("mixed", MIXED, 256)
}
#[test]
fn alternating_calls() {
    measure("pair", PAIR, 216)
}
#[test]
fn factory_closure() {
    measure("closure", CAPTURE, 240)
}
const SHARED: &str = r#"
const bias=7;
function ping(n,x){if(n<=0)return x+bias;return pong(x+bias,n-1)+1}
function pong(x,n){if(n<=0)return x+bias;return ping(n-1,x+bias)+2}
var x=0;for(var j=0;j<12;j++)x+=ping(18,j);x;
"#;
#[test]
fn shared_inputs() {
    measure("shared", SHARED, 200)
}

#[test]
fn alternate_layouts_preserve_trailing_and_missing_arguments() {
    let source = r#"
        function f(a,b,c,d,last){if(c)return (a+b+last)%65521;return a-last}
        function g(a,b,c,d,last,missing){
            if(missing!==undefined)throw b;
            var extra=c?last:b;
            return (a+extra)%65521
        }
        function via(f,g,n){
            for(var i=0;i<72;i++){
                var use=(i&1)?f:g;
                n=use(n,i,i<36,null,i+3);
            }
            return n;
        }
        var n=1;for(var j=0;j<4;j++)n=via(f,g,n);n;
    "#;
    let code = script(source);
    let expected = code.execute_value(60000).unwrap();
    let mut tier = BaselineTier::new(&code);
    for _ in 0..2 {
        assert_eq!(tier.execute_value(60000).unwrap(), expected);
    }
    assert!(tier.stats().active_returns >= 288);
    assert!(tier.stats().call_ic_polymorphic_hits >= 288);
    assert_eq!(tier.capacity_stats().resident.pins, 0);
}
