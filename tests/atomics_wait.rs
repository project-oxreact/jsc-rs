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
