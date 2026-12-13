// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::compiler;
use std::process::Command;

const CASES: &[(&str, &str)] = &[
    (
        r##"let a=new Int32Array(new SharedArrayBuffer(8));let w=Atomics.wait;
print(w.length,Atomics.notify.length,waiterListSize.length);
print(w(a,0,1,1),w(a,1,0,-1),w(a,0,4294967296,0),w(a,0,0,1));
print(waiterListSize(a,0),Atomics.notify(a,0),Atomics.notify(new Int32Array(1),0))"##,
        "4 3 2\nnot-equal timed-out timed-out timed-out\n0 0 0",
    ),
    (
        r##"let a=new BigInt64Array(new SharedArrayBuffer(8));a[0]=-1n;
print(Atomics.wait(a,0,'18446744073709551615',0),Atomics.wait(a,0,0n,0));
for(let x of [1,1.5,undefined,Symbol()])try{Atomics.wait(a,0,x,0)}catch(e){print(e.name)}"##,
        "timed-out not-equal\nTypeError\nTypeError\nTypeError\nTypeError",
    ),
    (
        r##"let g=createGlobalObject(),a=new g.Int32Array(new SharedArrayBuffer(4)),log='';
let i={valueOf(){log+='i';return 0}},x={valueOf(){log+='x';gc();return 0}},t={[Symbol.toPrimitive](h){log+=h;a[0]=2;return 0}};
print(Reflect.apply(g.Atomics.wait,null,[a,i,x,t]),log);
for(let o of [null,new Uint32Array(1),new Int32Array(1)])try{g.Atomics.wait(o,i,x,t)}catch(e){print(e instanceof g.TypeError,e.message)}
print(log);try{Atomics.wait(a,2,x,t)}catch(e){print(e.name,log)}"##,
        "not-equal ixnumber\ntrue Argument needs to be a typed array.\ntrue Typed array argument must be an Int32Array or BigInt64Array.\ntrue Typed array for wait/waitAsync/notify must wrap a SharedArrayBuffer.\nixnumber\nRangeError ixnumber",
    ),
    (
        r##"let b=new SharedArrayBuffer(4,{maxByteLength:8}),a=new Int32Array(b),log='';
try{Atomics.wait(a,{valueOf(){b.grow(8);return 1}},0,0)}catch(e){print(e.name)}
for(let fn of [()=>Atomics.wait(a,0,1n,{valueOf(){log+='t';return 0}}),()=>Atomics.wait(a,0,1,Symbol()),()=>Atomics.notify(new Int32Array(1),0,1n),()=>waiterListSize(new Int32Array(1),0)])try{fn()}catch(e){print(e.name)}
print(log.length,Atomics.wait(a,1,0,0))"##,
        "RangeError\nTypeError\nTypeError\nTypeError\nTypeError\n0 timed-out",
    ),
    (
        r##"let b=new SharedArrayBuffer(16,{maxByteLength:32}),v=new Int32Array(b),a=$.agent;
a.start("let a=$262.agent;a.receiveBroadcast(b=>{let x=new BigInt64Array(b,8,1);a.report(Atomics.wait(x,0,0n,700))})");a.broadcast(b);
for(let i=0;i<250&&!waiterListSize(v,2);i++)a.sleep(1);
b.grow(32);gc();print(waiterListSize(v,2),Atomics.notify(v,0),Atomics.notify(v,2,-1),Atomics.notify(v,2,{valueOf(){return undefined}}));
print(Atomics.notify(new Int32Array(new SharedArrayBuffer(16)),2),Atomics.notify(v,2),waiterListSize(v,2));
let r=null;for(let i=0;i<250&&r===null;i++){r=a.getReport();if(r===null)a.sleep(1)}print(r)"##,
        "1 0 0 0\n0 1 0\nok",
    ),
    (
        r##"let b=new SharedArrayBuffer(4),a=new Int32Array(b),host=$.agent;
host.start("$.agent.receiveBroadcast(b=>{let v=new Int32Array(b);for(let i=0;i<250&&!waiterListSize(v,0);i++)$.agent.sleep(1);Atomics.store(v,0,5);Atomics.notify(v,0,1)})");
host.broadcast(b);print(Atomics.wait(a,0,0,700),a[0],waiterListSize(a,0))"##,
        "ok 5 0",
    ),
    (
        r##"let b=new SharedArrayBuffer(4),v=new Int32Array(b),a=$.agent;
for(let k=0;k<2;k++){a.start("let a=$.agent;a.receiveBroadcast(b=>a.report('"+k+"'+Atomics.wait(new Int32Array(b),0,0,800)))");a.broadcast(b);
for(let i=0;i<200&&waiterListSize(v,0)!==k+1;i++)a.sleep(1)}
for(let k=0;k<2;k++){print(Atomics.notify(v,0,1.9));let r=null;for(let i=0;i<200&&r===null;i++){r=a.getReport();if(r===null)a.sleep(1)}print(r)}"##,
        "1\n0ok\n1\n1ok",
    ),
    (
        r##"let g=createGlobalObject(),a=new Int32Array(new SharedArrayBuffer(4)),w=g.Atomics.waitAsync;
for(let [x,t] of [[1,4],[0,-1],[0,500]]){
let p=w(a,0,x,t);print(Object.keys(p).join(),Object.getPrototypeOf(p)===g.Object.prototype,p.async,p.async?p.value instanceof g.Promise:p.value);
if(p.async)p.value.then(v=>print(v))}
print(Atomics.notify(a,0));Promise.resolve().then(()=>print('micro'));drainMicrotasks();print('drained');setTimeout(()=>print('timer'),0)"##,
        "async,value true false not-equal\nasync,value true false timed-out\nasync,value true true true\n1\nmicro\ndrained\nok\ntimer",
    ),
    (
        r##"let b=new SharedArrayBuffer(16),x=new BigInt64Array(b),y=new Int32Array(b,8);
for(let i of [1,0,1]){let r=Atomics.waitAsync(x,i,{valueOf(){return '0'}},500);
r.value.then(s=>{print(i,s);Promise.resolve().then(()=>print('then',i))})}
print(waiterListSize(y,0),Atomics.notify(x,0),Atomics.notify(y,0,1),waiterListSize(y,0),Atomics.notify(x,1));gc()"##,
        "2 1 1 1 1\n0 ok\nthen 0\n1 ok\nthen 1\n1 ok\nthen 1",
    ),
    (
        r##"let a=new Int32Array(new SharedArrayBuffer(4));
let p=Atomics.waitAsync(a,0,0,2);p.value.then(v=>print(v,waiterListSize(a,0),Atomics.notify(a,0)));
setTimeout(()=>print("timer"),15);Promise.resolve().then(()=>print("micro"))"##,
        "micro\ntimed-out 0 0\ntimer",
    ),
    (
        r##"(()=>{let a=new Int32Array(new SharedArrayBuffer(4)),x=13;Atomics.waitAsync(a,0,0,2).value.then(r=>print(r,x))})();gc()"##,
        "timed-out 13",
    ),
    (
        r##"let b=new SharedArrayBuffer(8),v=new Int32Array(b),a=$.agent;
a.start("let a=$.agent;a.receiveBroadcast(async b=>{let x=new BigInt64Array(b);let p=Atomics.waitAsync(x,0,0n,700);gc();let r=await p.value;a.report(r+':'+x[0])})");a.broadcast(b);
for(let i=0;i<250&&!waiterListSize(v,0);i++)a.sleep(1);
Atomics.store(new BigInt64Array(b),0,12n);print(Atomics.notify(v,0,1));
let r=null;for(let i=0;i<250&&r===null;i++){r=a.getReport();if(r===null)a.sleep(1)}print(r)"##,
        "1\nok:12",
    ),
    (
        r##"let b=new SharedArrayBuffer(4),v=new Int32Array(b),a=$.agent;
let p=Atomics.waitAsync(v,0,0,700).value;
a.start("$.agent.receiveBroadcast(b=>{let v=new Int32Array(b);$.agent.sleep(5);Atomics.store(v,0,9);Atomics.notify(v,0)})");
a.broadcast(b);p.then(r=>print(r,v[0]));gc()"##,
        "ok 9",
    ),
    (
        r##"let b=new SharedArrayBuffer(8),v=new BigInt64Array(b),l='';
try{Atomics.waitAsync(v,0,{valueOf(){l+='x';return 0}},{valueOf(){l+='t'}})}catch(e){print(e.name,l)}
try{Atomics.waitAsync(v,0,1n,{valueOf(){throw 7}})}catch(e){print(e)}
print(waiterListSize(v,0),Atomics.waitAsync.length);let q=Atomics.waitAsync(v,0,0n,NaN);
print(q.async,Atomics.notify(v,0,Infinity));q.value.then(x=>print(x))"##,
        "TypeError x\n7\n0 4\ntrue 1\nok",
    ),
    (
        r##"let a=new Int32Array(new SharedArrayBuffer(4));
Atomics.waitAsync(a,0,0,2).value.then(r=>print(1,r,waiterListSize(a,0),Atomics.notify(a,0)));
Atomics.waitAsync(a,0,0,2).value.then(r=>print(2,r));$.agent.sleep(10)"##,
        "1 timed-out 0 0\n2 timed-out",
    ),
    (
        r##"let a=new Int32Array(new SharedArrayBuffer(4));
let p=Atomics.waitAsync(a,0,0,600);setTimeout(()=>print("wake",Atomics.notify(a,0)),3);
p.value.then(x=>print(x));Promise.resolve().then(()=>print("micro"))"##,
        "micro\nwake 1\nok",
    ),
    (
        r##"let b=new SharedArrayBuffer(4),v=new Int32Array(b),a=$.agent;
let p=Atomics.waitAsync(v,0,0,800).value;
a.start("let a=$.agent;a.receiveBroadcast(b=>a.report('sync '+Atomics.wait(new Int32Array(b),0,0,800)))");a.broadcast(b);
for(let i=0;i<250&&waiterListSize(v,0)!==2;i++)a.sleep(1);
let q=Atomics.waitAsync(v,0,0,800).value;
print(waiterListSize(v,0),Atomics.notify(v,0,2),waiterListSize(v,0));
let r=null;for(let i=0;i<250&&r===null;i++){r=a.getReport();if(r===null)a.sleep(1)}print(r);
p.then(r=>print("first",r,Atomics.notify(v,0)));q.then(r=>print("last",r))"##,
        "3 2 1\nsync ok\nfirst ok 1\nlast ok",
    ),
    (
        r##"let m=new WebAssembly.Memory({initial:1,maximum:2,shared:true}),v=new BigInt64Array(m.buffer,8,1);
let p=Atomics.waitAsync(v,0,0n,500).value;m.grow(1);
let a=new Int32Array(m.buffer);print(waiterListSize(a,2),Atomics.notify(a,2,1));p.then(r=>print(r))"##,
        "1 1\nok",
    ),
    (
        r##"let a=new Int32Array(new SharedArrayBuffer(4)),b=new Int32Array(new SharedArrayBuffer(4));
for(let [k,v] of [['a',a],['b',b]])Atomics.waitAsync(v,0,0,500).value.then(r=>print(k,r));
print(Atomics.notify(b,0),Atomics.notify(a,0));print(Atomics.notify(b,0))"##,
        "1 1\n0\nb ok\na ok",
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
fn atomics_wait() {
    for &(source, expected) in CASES {
        assert_eq!(output(source), expected, "{source}");
    }
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and timeout"]
fn native_atomics_wait() {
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
fn blocking_limits_and_worker_failure() {
    use jsc_rs::interpreter::Error;
    // A standalone wait with no timeout must never pin an embedding thread.
    let source = "Atomics.wait(new Int32Array(new SharedArrayBuffer(4)),0,0)";
    assert!(matches!(
        script(source).execute_value(100_000),
        Err(Error::Unsupported {
            opcode: "Atomics wait limit",
            ..
        })
    ));

    let source = r#"let b=new SharedArrayBuffer(4),a=new Int32Array(b);
        $.agent.start("$.agent.receiveBroadcast(b=>{let a=new Int32Array(b);for(let i=0;i<200&&!waiterListSize(a,0);i++)$.agent.sleep(1);throw 42})");
        $.agent.broadcast(b);Atomics.wait(a,0,0,Infinity)"#;
    assert!(matches!(
        script(source).execute_value(100_000),
        Err(Error::Unsupported {
            opcode: "uncaught agent exception",
            ..
        })
    ));
}

#[test]
fn pending_wait_limits_and_abrupt_completion() {
    use jsc_rs::interpreter::Error;
    let source = "let a=new Int32Array(new SharedArrayBuffer(4));for(let i=0;i<257;i++)Atomics.waitAsync(a,0,0,500)";
    assert!(matches!(
        script(source).execute_value(200_000),
        Err(Error::Unsupported {
            opcode: "Atomics async waiter limit",
            ..
        })
    ));
    let source =
        "let a=new Int32Array(new SharedArrayBuffer(4));Atomics.waitAsync(a,0,0,Infinity);throw 42";
    assert!(matches!(
        script(source).execute_value(100_000),
        Err(Error::Thrown { .. })
    ));
    let source = "let a=new Int32Array(new SharedArrayBuffer(4));Atomics.waitAsync(a,0,0,1e300)";
    assert!(matches!(
        script(source).execute_value(100_000),
        Err(Error::Unsupported {
            opcode: "Atomics async wait limit",
            ..
        })
    ));
    let source = "let a=new Int32Array(new SharedArrayBuffer(4));Atomics.waitAsync(a,0,0,500).value.then(()=>{for(let i=0;i<5000;i++){}});Atomics.notify(a,0)";
    assert!(matches!(
        script(source).execute_value(10_000),
        Err(Error::BudgetExceeded(_))
    ));
}

#[test]
fn agent_failure_cancels_async_parking() {
    use jsc_rs::interpreter::Error;
    let source = r#"let b=new SharedArrayBuffer(4),a=new Int32Array(b);
        $.agent.start("$.agent.receiveBroadcast(b=>{let a=new Int32Array(b);for(let i=0;i<200&&!waiterListSize(a,0);i++)$.agent.sleep(1);throw 42})");
        $.agent.broadcast(b);Atomics.waitAsync(a,0,0,Infinity)"#;
    assert!(matches!(
        script(source).execute_value(100_000),
        Err(Error::Unsupported {
            opcode: "uncaught agent exception",
            ..
        })
    ));
}

// Keep the pinned chain of blocking handoffs and FIFO async registrations.
// Bound every wait, report poll and worker count in both shells.
#[test]
#[ignore = "requires pinned WEBKIT_SOURCE and bounded NATIVE_JSC"]
fn pinned_waitasync_waiter_list_order() {
    let root =
        std::path::PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"));
    let mut source =
        std::fs::read_to_string(root.join("JSTests/stress/waitasync-waiter-list-order.js"))
            .unwrap();
    for (from, to) in [
        ("TOTAL_WAITER_COUNT = 10;", "TOTAL_WAITER_COUNT = 3;"),
        (
            "Atomics.wait(i32a, ${i}, 0);",
            "Atomics.wait(i32a, ${i}, 0, 800);",
        ),
        (
            "Atomics.waitAsync(i32a, ${WAIT_INDEX}, 0).value",
            "Atomics.waitAsync(i32a, ${WAIT_INDEX}, 0, 800).value",
        ),
        (
            "while (waiterListSize(i32a, WAIT_INDEX) != TOTAL_WAITER_COUNT);",
            r#"for (let i = 0; i < 300 && waiterListSize(i32a, WAIT_INDEX) != TOTAL_WAITER_COUNT; i++) $.agent.sleep(1);
         if (waiterListSize(i32a, WAIT_INDEX) !== TOTAL_WAITER_COUNT) throw Error("registration timeout");
         function waitForReport() {
             for (let i = 0; i < 250; i++) {
                 let result = $.agent.getReport();
                 if (result !== null) return result;
                 $.agent.sleep(1);
             }
             throw Error("report timeout");
         }"#,
        ),
    ] {
        assert_eq!(source.matches(from).count(), 1, "{from}");
        source = source.replace(from, to);
    }
    assert!(!source.contains("while"));
    source.push_str("\nprint(reports.join(','))");
    compare(
        &source,
        "AsyncWaiter 0 done,AsyncWaiter 1 done,AsyncWaiter 2 done",
    );
}
