// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::compiler;
use std::process::Command;

const CASES: &[(&str, &str)] = &[
    (
        r#"const a=$262.agent;
a.start(`
const a=$262.agent;
a.receiveBroadcast(x=>{
    x.shared[0]=41;
    a.report([x.self===x,x.v.buffer===x.bytes,x.v[1],x.list[0]===x.v,x.map.get(x),x.set.has(x),x.day.getTime(),x.re.test("OK"),x.err.message,String(x.big)].join());
});`);
let x={bytes:new ArrayBuffer(8),shared:new Uint8Array(new SharedArrayBuffer(8)),day:new Date(1234),re:/ok/i,err:new Error('boom'),big:42n};
x.self=x;x.v=new Uint8Array(x.bytes);x.v[1]=32;x.list=[x.v];x.map=new Map([[x,7]]);x.set=new Set([x]);a.broadcast(x);x.v[1]=99;
let r=null;for(let i=0;i<500&&r===null;i++){r=a.getReport();if(r===null)a.sleep(1)}
print(r,x.shared[0],x.v[1]);
"#,
        "true,true,32,true,7,true,1234,true,boom,42 41 99",
    ),
    // A worker polling a lock must survive the producer's sleep without
    // changing the worker budget or delaying the successful exchange.
    (
        r#"
const a = $262.agent;
const b = new SharedArrayBuffer(4);
const v = new Int32Array(b);
Atomics.store(v, 0, 1);
a.start(`
    $262.agent.receiveBroadcast(function (b) {
        const lock = new Int32Array(b);
        $262.agent.report("ready");
        const end = $262.agent.monotonicNow() + 2000;
        for (let i = 0; ; ++i) {
            if ((i & 4095) === 0 && $262.agent.monotonicNow() > end) break;
            if (Atomics.compareExchange(lock, 0, 0, 2) === 0) {
                $262.agent.report("acquired");
                break;
            }
        }
        $262.agent.leaving();
    });
`);
a.broadcast(b);
function report() {
    for (let i = 0; i < 1000; ++i) {
        const r = a.getReport();
        if (r !== null) return r;
        a.sleep(1);
    }
    throw new Error("agent report timed out");
}
print(report());
a.sleep(200);
Atomics.store(v, 0, 0);
print(report(), Atomics.load(v, 0));
"#,
        "ready\nacquired 2",
    ),
    (
        "let a=$.agent;print($===$262,a===$262.agent,typeof a.start,a.start.name,a.start.length,a.sleep.length,a.getReport.length,a.leaving.length);print(a.getReport()===null,a.report(13),a.report(\"x\"));let s=a.getReport();print(typeof s,s,a.getReport(),a.getReport());let t=a.monotonicNow();print(a.sleep(1),a.monotonicNow()>=t,a.leaving())",
        "true true function start 1 1 0 0\ntrue undefined undefined\nstring 13 x null\nundefined true undefined",
    ),
    (
        "let log=\"\";let a=$262.agent;let report=a.report;report({toString(){log+=\"r\";return \"ok\"}});a.sleep({valueOf(){log+=\"s\";return 0}});print(log,a.getReport());try{report(Symbol())}catch(e){print(e.name)}try{a.start({toString(){throw 23}})}catch(e){print(e)}",
        "rs ok\nTypeError\n23",
    ),
    (
        "let secret=42;Array.prototype.secret=7;let a=$.agent;let src=\"let a=$262.agent;gc();a.report([typeof secret,typeof [].secret,$===$262].join());a.report(2);a.leaving()\";a.start(src);for(let k=0;k<2;k++){let r=null;for(let i=0;i<250&&r===null;i++){r=a.getReport();if(r===null)a.sleep(1)}print(r)}print(secret,[].secret)",
        "undefined,undefined,true\n2\n42 7",
    ),
    (
        "let a=$.agent;let order=\"\";a.start({toString(){order+=\"s\";return \"$.agent.report('ready')\"}},{toString(){order+=\"p\";return \"virtual\"}});let r=null;for(let i=0;i<250&&r===null;i++){r=a.getReport();if(r===null)a.sleep(1)}print(order,r)",
        "sp ready",
    ),
    (
        "let a=$262.agent;print(a.receiveBroadcast.name,a.receiveBroadcast.length,a.broadcast.length);try{a.receiveBroadcast(3)}catch(e){print(e.name,e.message)}try{a.broadcast(1,{valueOf(){throw 9}})}catch(e){print(e)}",
        "receiveBroadcast 1 1\nError Expected callback\n9",
    ),
    (
        "let a=$.agent;a.start(`let a=$262.agent;let v=a.receiveBroadcast(function(b,i){\"use strict\";gc();return [this===null,b instanceof SharedArrayBuffer,b.tag,i,new Uint8Array(b)[0]].join()});let s=a.receiveBroadcast((v,i)=>v+i);a.report(v+\":\"+s);a.leaving()`);let b=new SharedArrayBuffer(4);b.tag=7;new Uint8Array(b)[0]=42;a.broadcast(b,{valueOf(){return 4294967294}});b=null;gc();a.broadcast('ok');let r=null;for(let i=0;i<250&&r===null;i++){r=a.getReport();if(r===null)a.sleep(1)}print(r)",
        "true,true,,-2,42:ok0",
    ),
    (
        "let a=$.agent;let buf=new SharedArrayBuffer(8,{maxByteLength:16}),v=new Int32Array(buf);a.start(`let a=$.agent;a.receiveBroadcast((b,i)=>{b.grow(16);new Int32Array(b)[3]=i;gc();a.broadcast(b,33);a.report('sent')})`);a.broadcast(buf,21);let status=null;for(let i=0;i<250&&status===null;i++){status=a.getReport();if(status===null)a.sleep(1)}if(status!=='sent')throw 1;gc();let r=a.receiveBroadcast(function(b,i){'use strict';print(this===null,b!==buf,b.byteLength,i);new Int32Array(b)[0]=17;return i+1});print(v.length,v[0],v[3],r)",
        "true true 16 33\n4 17 21 34",
    ),
    (
        "let a=$.agent;a.start(`let a=$.agent;try{a.receiveBroadcast(()=>{throw 6})}catch(e){a.report(e+a.receiveBroadcast(x=>x))}`);a.broadcast(null);a.broadcast(3);let r=null;for(let i=0;i<250&&r===null;i++){r=a.getReport();if(r===null)a.sleep(1)}print(r)",
        "9",
    ),
    (
        "let a=$.agent;let b=new SharedArrayBuffer(8);let v=new BigInt64Array(b);for(let i=0;i<3;i++)a.start(`$.agent.receiveBroadcast(b=>{let x=new BigInt64Array(b);for(let j=0;j<12;j++)Atomics.add(x,0,1n);$.agent.report(0)})`);a.broadcast(b);gc();let n=0;for(let i=0;i<250&&n<3;i++){if(a.getReport()!==null)n++;else a.sleep(1)}print(n,v[0])",
        "3 36",
    ),
];

fn script(source: &str) -> compiler::Script {
    compiler::compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"))
}

fn output(source: &str) -> String {
    let mut lines = vec![];
    script(source)
        .execute_value_with_output(2_000_000, |args| {
            assert!(lines.len() < 32);
            lines.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        })
        .unwrap_or_else(|e| panic!("{source}\n{lines:?} {e:?}"));
    lines.join("\n")
}

#[test]
fn shell_agents() {
    for &(source, expected) in CASES {
        assert_eq!(output(source), expected, "{source}");
    }
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and timeout"]
fn native_shell_agents() {
    for &(source, expected) in CASES {
        compare(source, expected);
    }
}

fn compare(source: &str, expected: &str) {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    let result = Command::new("timeout")
        .arg("20s")
        .arg(&native)
        .args(["-e", source])
        .output()
        .unwrap();
    assert!(
        result.status.success() && result.stderr.is_empty(),
        "{source}\n{result:?}"
    );
    assert_eq!(output(source), expected, "{source}");
    assert_eq!(
        expected,
        String::from_utf8(result.stdout)
            .unwrap()
            .trim_end_matches('\n'),
        "{source}"
    );
}

#[test]
fn worker_capabilities_and_session_isolation() {
    let source = r#"let a=$.agent;a.start("$.agent.report([typeof load,typeof readFile,typeof fetch].join())");
        let r=null;for(let i=0;i<250&&r===null;i++){r=a.getReport();if(r===null)a.sleep(1)}print(r)"#;
    assert_eq!(output(source), "undefined,undefined,undefined");

    struct ParentOnly;
    impl compiler::ScriptLoader for ParentOnly {
        fn load(&self, _: &str, _: &str, _: bool, _: usize) -> Option<(String, String)> {
            panic!("worker reached parent loader")
        }
    }
    let with_loader = format!("print(typeof load);{source}");
    let code = compiler::compile_with_loader(
        &with_loader.encode_utf16().collect::<Vec<_>>(),
        std::rc::Rc::new(ParentOnly),
    )
    .unwrap();
    let mut log = vec![];
    code.execute_value_with_output(200_000, |args| log.push(args[0].to_string()))
        .unwrap();
    assert_eq!(log, ["function", "undefined,undefined,undefined"]);
    let code = script("let a=$.agent;let first=a.getReport();a.report('stale');first");
    for _ in 0..2 {
        assert!(
            code.execute_value(10000)
                .unwrap()
                .as_scalar()
                .unwrap()
                .is_null()
        );
    }
}

#[test]
fn bounded_failures() {
    use jsc_rs::interpreter::Error;
    assert!(
        matches!(script("$.agent.start('throw 7')").execute_value(100_000),
        Err(Error::AgentException(message)) if message == "7")
    );
    assert!(matches!(
        script("$.agent.start('let x =')").execute_value(100_000),
        Err(Error::Unsupported {
            opcode: "agent compilation failed",
            ..
        })
    ));
    // What agents are bounded by is an error the script can catch.
    for source in [
        "for(let i=0;i<65;i++)$.agent.report(i)",
        "$.agent.report('x'.repeat(1025))",
        "$.agent.start(' '.repeat(16385))",
    ] {
        assert!(
            matches!(
                script(source).execute_value(100_000),
                Err(Error::Thrown { .. })
            ),
            "{source}"
        );
        let caught =
            format!("try {{ {source} }} catch (e) {{ globalThis.caught = e.name }} caught");
        let value = script(&caught).execute_value(100_000).unwrap();
        assert!(value.as_scalar().is_none(), "{source}: {value:?}");
    }
    assert!(matches!(
        script("$.agent.start('$.agent.sleep(1000)');for(let i=0;i<50;i++)$.agent.sleep(0)")
            .execute_value(400),
        Err(Error::BudgetExceeded(_))
    ));
}

#[test]
fn cancelled_workers_and_queue_limits() {
    use jsc_rs::interpreter::Error;
    for source in [
        "$.agent.broadcast({})",
        "$.agent.broadcast(new ArrayBuffer(4))",
    ] {
        script(source).execute_value(100_000).unwrap();
    }
    assert!(matches!(
        script("$.agent.broadcast({x: Symbol()})").execute_value(100_000),
        Err(Error::Thrown { .. })
    ));
    assert!(matches!(
        script("$.agent.start('$.agent.receiveBroadcast(()=>{})');$.agent.start('throw 3')").execute_value(100_000),
        Err(Error::AgentException(message)) if message == "3"));
    // The bounds on workers and on what is shared are errors a script can catch.
    for source in [
        "for(let i=0;i<5;i++)$.agent.start('$.agent.receiveBroadcast(()=>{})')",
        "let a=$.agent;a.start('a => a');let b=new SharedArrayBuffer(1,{maxByteLength:16777216});for(let i=0;i<3;i++)a.broadcast(b)",
    ] {
        let result = script(source).execute_value(100_000);
        assert!(
            matches!(result, Err(Error::Thrown { .. })),
            "{source}: {result:?}"
        );
    }
    assert!(matches!(
        script("$.agent.start('$.agent.receiveBroadcast(()=>{})');throw 12").execute_value(100_000),
        Err(Error::Thrown { .. })
    ));
}

// Bound every polling loop in the source itself before invoking either VM.
// Check each edit so a changed fixture cannot silently restore a stress load.
fn small_stress(name: &str, edits: &[(&str, &str)]) -> String {
    let root =
        std::path::PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"));
    let mut source =
        std::fs::read_to_string(root.join("JSTests/stress").join(format!("{name}.js"))).unwrap();
    for &(old, new) in edits {
        assert_eq!(source.matches(old).count(), 1, "{name}: {old}");
        source = source.replace(old, new);
    }
    assert!(!source.contains("while (") && !source.contains("for (;;)"));
    source
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_SOURCE"]
fn native_bounded_stress() {
    let increments = small_stress(
        "atomic-increment-bigint64",
        &[
            ("count = 1e5", "count = 8"),
            ("while (true)", "for (let wait=0; wait<250; ++wait)"),
            ("shouldBe(array[0]", "shouldBe(done,num);shouldBe(array[0]"),
        ],
    );
    compare(&increments, "");

    let grow = small_stress("growable-sharedarraybuffer-parallel-grow-during-prototype-methods", &[
        ("ROUNDS = 10", "ROUNDS = 2"),
        ("ITERATIONS_PER_ROUND = 5000", "ITERATIONS_PER_ROUND = 2"),
        ("i < 50000", "i < 2"),
        ("$.agent.sleep(50);\n    $.agent.getReport();",
         "let r=null;for(let i=0;i<250&&r===null;++i){r=$.agent.getReport();if(r===null)$.agent.sleep(1)}
          if(r!=='done'||ta.length!==N+32)throw new Error('growth not observed');"),
    ]);
    compare(&grow, "");

    let search = small_stress("typedarray-indexOf-shared-while-different-thread-is-modifying", &[
        ("length = 1024", "length = 32"),
        ("firstIndex = 512", "firstIndex = 16"),
        ("indexCount = 64", "indexCount = 3"),
        ("Math.min(testLoopCount, 1000)", "3"),
        ("for (;;) {", "for (let turn=0; turn<250; ++turn) { $.agent.sleep(1);"),
        ("i < 1000", "i < 8"),
        ("while (Atomics.load(control, acknowledged) !== index) { }",
         "for(let wait=0;wait<250&&Atomics.load(control,acknowledged)!==index;++wait)$.agent.sleep(1);
          if(Atomics.load(control,acknowledged)!==index)throw new Error('no acknowledgement');"),
        ("while ($262.agent.getReport() === null)\n    $262.agent.sleep(1);",
         "let r=null;for(let i=0;i<250&&r===null;++i){r=$262.agent.getReport();if(r===null)$262.agent.sleep(1)}
          if(r!=='done')throw new Error('worker did not report');"),
    ]);
    compare(&search, "");
}
