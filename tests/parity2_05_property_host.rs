// SPDX-License-Identifier: BSD-3-Clause
//! Property access through a retained application: requests share one realm,
//! so whatever a request learned about a shape must stay right for the next.

use jsc_rs::application::{Context, Primitive};

fn units(source: &str) -> Vec<u16> {
    source.encode_utf16().collect()
}

/// Timing and allocation probe for task 05-3. `PARITY_CASE` selects the
/// workload and `PARITY_N` its size.
#[test]
#[ignore = "measurement; run in release with PARITY_CASE and PARITY_N"]
fn measure() {
    let case = std::env::var("PARITY_CASE").expect("PARITY_CASE");
    let n: u32 = std::env::var("PARITY_N")
        .expect("PARITY_N")
        .parse()
        .expect("a count");
    let mut app = Context::new(&[], &[], |_, _| unreachable!()).unwrap();
    let (setup, calls) = match case.as_str() {
        // One property-reading callback per request.
        "call_get" => (
            "var o={a:1,b:2,c:3,d:4}; (function(){return o.a+o.b+o.c+o.d})",
            true,
        ),
        "call_put" => ("var o={a:0}; (function(){o.a=o.a+1;return o.a})", true),
        // Object-valued reads root a value each time.
        "call_chain" => ("var o={a:{b:{c:7}}}; (function(){return o.a.b.c})", true),
        // One request that loops over retained properties.
        "loop_get" => (
            "var o={a:1,b:2,c:3,d:4}; (function(n){var s=0;for(var i=0;i<n;i++)s=(s+o.a+o.b+o.c+o.d)|0;return s})",
            false,
        ),
        "json_event" => (
            "(function(){return JSON.stringify(JSON.parse('{\"a\":1,\"b\":[1,2]}'))})",
            true,
        ),
        other => panic!("unknown case {other}"),
    };
    let function = app.evaluate(&units(setup), 100_000).unwrap();
    let start = std::time::Instant::now();
    let mut last = String::new();
    if calls {
        for _ in 0..n {
            let value = app.call(&function, &[], 100_000).unwrap();
            last = value.value().to_string();
        }
    } else {
        let value = app
            .call(&function, &[Primitive::Number(f64::from(n))], 10_000_000)
            .unwrap();
        last = value.value().to_string();
    }
    let elapsed = start.elapsed().as_nanos();
    println!("MEASURE {case} {n} {elapsed} {last}");
}

/// A callback keeps its access sites between requests, while later requests
/// change what each access must answer.
#[test]
fn retained_sites_follow_later_requests() {
    let mut app = Context::new(&[], &[], |_, _| unreachable!()).unwrap();
    let mut run = |source: &str| app.evaluate(&units(source), 100_000).unwrap();
    let reader = run("var o={x:1}; var list=[1,2]; (function(){return o.x+' '+list[1]})");
    let writer = run("(function(){o.x=10; list[1]=20; return o.x+' '+list[1]})");
    let mut call = |app: &mut Context<_>, function| {
        app.call(function, &[], 100_000)
            .unwrap()
            .value()
            .to_string()
    };
    for _ in 0..3 {
        assert_eq!(call(&mut app, &reader), "1 2");
    }
    for _ in 0..3 {
        assert_eq!(call(&mut app, &writer), "10 20");
    }
    let steps = [
        ("delete o.x; list.pop()", "undefined undefined", "10 20"),
        (
            "Object.defineProperty(o,'x',{get:function(){return 5},configurable:true}); \
             Object.defineProperty(Array.prototype,1,{value:'p',writable:false,configurable:true}); \
             list.length=1",
            "5 p",
            "5 p",
        ),
        (
            "delete Array.prototype[1]; o=Object.freeze({y:0,x:6}); list=Object.freeze([7,8])",
            "6 8",
            "6 8",
        ),
        (
            "o=new Proxy({x:1},{get:function(){return 'trap'},set:function(){return true}}); list=[0,9]",
            "trap 9",
            "trap 20",
        ),
    ];
    for (change, read, written) in steps {
        app.evaluate(&units(change), 100_000).unwrap();
        app.collect().unwrap();
        assert_eq!(call(&mut app, &reader), read, "{change}");
        assert_eq!(call(&mut app, &writer), written, "{change}");
    }
    // Later scripts reuse the same top-level offsets with other names.
    for name in ["a", "b", "c", "d", "e", "f", "g"] {
        let value = app
            .evaluate(
                &units(&format!("var t={{{name}:'{name}'}}; t.{name}")),
                100_000,
            )
            .unwrap();
        assert_eq!(value.value().to_string(), name);
    }
}

/// Interpreter property-cache counters for one script, for the 05-3 record.
#[test]
#[ignore = "measurement; set PARITY_JS to a script"]
fn counters() {
    let path = std::env::var("PARITY_JS").expect("PARITY_JS");
    let source = units(&std::fs::read_to_string(path).unwrap());
    let script = jsc_rs::compiler::compile(&source).unwrap();
    let run = script.execute_value_with_property_cache(10_000_000, true, false);
    let completed = run.result.is_ok();
    println!("COUNTERS completed={completed} {:?}", run.stats);
}
