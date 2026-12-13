// SPDX-License-Identifier: BSD-3-Clause
//! Differential tests of host function imports against the native `jsc` shell.
//!
//! See [`differential`](super::differential) for how the shell is found and
//! limited; like those, these tests are `#[ignore]`d and fail, never skip,
//! when `NATIVE_JSC` is not set.
//!
//! The host functions are described by data, so both sides run the same
//! behaviour: each call is logged as `name#n(args)`, the call that is listed
//! as failing throws an `Error` with a fixed message, and otherwise the
//! results are computed from the call's number and its integer arguments.
//! The script puts JavaScript functions in the imports object, this crate
//! registers closures, and the observations must be identical text:
//! `I:` for instantiation, `L:` for the host calls the step made (in order),
//! `C:` for each call and `G:` and `M:` for exports, as in the other
//! differentials.
//!
//! The JavaScript API coerces what a host function returns and this crate
//! does not, and JavaScript functions have no signature to mismatch; these
//! tests therefore only compare hosts that return exactly the declared types,
//! and the signature and result checks are covered by the unit tests.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::Ordering;

use super::builder::{Code, F32, F64, I32, I64, Module, VOID, op};
use super::differential::{
    Case, RUN, Random, SCRIPT, describe, describe_results, encode_case, run_shell, shell, trap_text,
};
use super::*;

/// One host function.
#[derive(Clone)]
struct Host {
    module: &'static str,
    name: &'static str,
    params: Vec<u8>,
    results: Vec<u8>,
    /// The number of the call that fails; 0 for never.
    fail_on: u32,
}

/// How the imports object is built: which modules exist, and which functions.
#[derive(Clone)]
struct Linking {
    modules: Vec<&'static str>,
    hosts: Vec<Host>,
}

struct Linked {
    case: Case,
    linking: Linking,
}

fn value_type(byte: u8) -> ValueType {
    match byte {
        I32 => ValueType::I32,
        I64 => ValueType::I64,
        F32 => ValueType::F32,
        _ => ValueType::F64,
    }
}

fn text(out: &mut Vec<u8>, value: &str) {
    out.extend((value.len() as u32).to_le_bytes());
    out.extend(value.as_bytes());
}

fn bytes(out: &mut Vec<u8>, value: &[u8]) {
    out.extend((value.len() as u32).to_le_bytes());
    out.extend(value);
}

fn encode(cases: &[Linked]) -> Vec<u8> {
    let mut input = (cases.len() as u32).to_le_bytes().to_vec();
    for linked in cases {
        encode_case(&mut input, &linked.case);
        input.extend((linked.linking.modules.len() as u32).to_le_bytes());
        for module in &linked.linking.modules {
            text(&mut input, module);
        }
        input.extend((linked.linking.hosts.len() as u32).to_le_bytes());
        for host in &linked.linking.hosts {
            text(&mut input, host.module);
            text(&mut input, host.name);
            input.extend(host.fail_on.to_le_bytes());
            bytes(&mut input, &host.params);
            bytes(&mut input, &host.results);
        }
    }
    input
}

const RUN_CASE: &str = r##"
function makeHost(spec, log) {
    var n = 0;
    return function (...args) {
        n++;
        log.push(spec.name + "#" + n + "(" + args.map(describe).join(";") + ")");
        if (spec.failOn === n) throw new Error("host " + spec.name + " failed at " + n);
        var si32 = 0, si64 = 0n;
        for (var i = 0; i < spec.params.length; ++i) {
            if (spec.params[i] === 0x7f) si32 = (si32 + args[i]) | 0;
            else if (spec.params[i] === 0x7e) si64 = BigInt.asIntN(64, si64 + args[i]);
        }
        var out = [];
        for (var k = 0; k < spec.results.length; ++k) {
            var x = n * 31 + k;
            switch (spec.results[k]) {
            case 0x7f: out.push((x + si32) | 0); break;
            case 0x7e: out.push(BigInt.asIntN(64, BigInt(x) * 1000003n + si64)); break;
            case 0x7d: out.push(Math.fround(x + 0.5)); break;
            default: out.push(x + 0.25);
            }
        }
        if (out.length === 0) return undefined;
        return out.length === 1 ? out[0] : out;
    };
}
async function runCase() {
    var bytes = new Uint8Array(data.buffer, data.byteOffset + position + 4, view.getUint32(position, true));
    position += 4 + bytes.length;
    var calls = [];
    var count = u32();
    for (var i = 0; i < count; ++i) {
        var name = text(u32());
        var args = [];
        var n = u32();
        for (var j = 0; j < n; ++j) args.push(readValue());
        calls.push([name, args]);
    }
    var imports = {};
    var modules = u32();
    for (var i = 0; i < modules; ++i) imports[text(u32())] = {};
    var log = [];
    var hosts = u32();
    for (var i = 0; i < hosts; ++i) {
        var spec = {};
        var module = text(u32());
        spec.name = text(u32());
        spec.failOn = u32();
        spec.params = [];
        for (var n = u32(); n > 0; --n) spec.params.push(u8());
        spec.results = [];
        for (var n = u32(); n > 0; --n) spec.results.push(u8());
        if (!(module in imports)) imports[module] = {};
        imports[module][spec.name] = makeHost(spec, log);
    }
    function flush() { return "L:" + log.splice(0).join(","); }
    var instance;
    try {
        instance = (await WebAssembly.instantiate(bytes, imports)).instance;
    } catch (e) {
        return "I:" + failure(e) + "|" + flush();
    }
    var out = ["I:ok", flush()];
    for (var [name, args] of calls) {
        try {
            out.push("C:" + describe(instance.exports[name](...args.map(a => resolve(instance, a)))));
        } catch (e) {
            out.push("C:!" + failure(e));
        }
        out.push(flush());
    }
    for (var name of Object.keys(instance.exports).sort()) {
        var v = instance.exports[name];
        if (v instanceof WebAssembly.Memory) {
            var a = new Uint8Array(v.buffer);
            var h = 0x811c9dc5;
            for (var k = 0; k < a.length; ++k) h = Math.imul(h ^ a[k], 16777619);
            out.push("M:" + name + ":" + a.length + ":" + (h >>> 0).toString(16));
        } else if (v instanceof WebAssembly.Global) {
            out.push("G:" + name + ":" + describe(v.value));
        }
    }
    return out.join("|");
}
async function main() {
    var count = u32();
    for (var i = 0; i < count; ++i) print(await runCase());
}
main().catch(function (e) { print("FATAL " + e); });
"##;

fn script() -> String {
    let head = SCRIPT
        .split("async function runCase")
        .next()
        .expect("the shared script has a head");
    format!("{head}{RUN_CASE}")
}

fn native_observations(cases: &[Linked]) -> Vec<String> {
    let shell = shell();
    let directory = std::env::temp_dir().join(format!(
        "jsc-rs-wasm-host-{}-{}",
        std::process::id(),
        RUN.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&directory).unwrap();
    let script_path = directory.join("run.js");
    std::fs::write(&script_path, script()).unwrap();
    let input = directory.join("cases.bin");
    std::fs::write(&input, encode(cases)).unwrap();
    let stdout = run_shell(&shell, Path::new(&script_path), &input);
    std::fs::remove_dir_all(&directory).ok();
    let lines: Vec<String> = stdout.lines().map(str::to_string).collect();
    assert!(
        !lines.iter().any(|line| line.starts_with("FATAL")),
        "the script failed: {:?}",
        lines.iter().find(|line| line.starts_with("FATAL"))
    );
    assert_eq!(lines.len(), cases.len(), "wrong number of results");
    lines
}

/// The host function this crate registers for `host`, logging into `log`.
fn rust_host(host: &Host, log: &Rc<RefCell<Vec<String>>>) -> HostFunction {
    let params: Vec<ValueType> = host.params.iter().map(|&b| value_type(b)).collect();
    let results: Vec<ValueType> = host.results.iter().map(|&b| value_type(b)).collect();
    let name = host.name;
    let fail_on = host.fail_on;
    let log = Rc::clone(log);
    let result_types = results.clone();
    let mut calls = 0u32;
    HostFunction::new(&params, &results, move |_, args| {
        calls += 1;
        let shown: Vec<String> = args.iter().map(|&a| describe(a)).collect();
        log.borrow_mut()
            .push(format!("{name}#{calls}({})", shown.join(";")));
        if fail_on == calls {
            return Err(HostError::new(format!("host {name} failed at {calls}")));
        }
        let mut si32 = 0i32;
        let mut si64 = 0i64;
        for arg in args {
            match *arg {
                Value::I32(v) => si32 = si32.wrapping_add(v),
                Value::I64(v) => si64 = si64.wrapping_add(v),
                _ => {}
            }
        }
        Ok(result_types
            .iter()
            .enumerate()
            .map(|(k, ty)| {
                let x = calls as i32 * 31 + k as i32;
                match ty {
                    ValueType::I32 => Value::I32(x.wrapping_add(si32)),
                    ValueType::I64 => {
                        Value::I64(i64::from(x).wrapping_mul(1_000_003).wrapping_add(si64))
                    }
                    ValueType::F32 => Value::F32(x as f32 + 0.5),
                    _ => Value::F64(f64::from(x) + 0.25),
                }
            })
            .collect())
    })
}

fn flush(log: &Rc<RefCell<Vec<String>>>) -> String {
    format!(
        "L:{}",
        log.borrow_mut().drain(..).collect::<Vec<_>>().join(",")
    )
}

/// What this crate observes, in the same words.
fn observe(linked: &Linked) -> Result<String, InstantiateError> {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut imports = Imports::new();
    for module in &linked.linking.modules {
        imports.module(module);
    }
    for host in &linked.linking.hosts {
        imports.function(host.module, host.name, rust_host(host, &log));
    }
    let mut instance = match Instance::with_imports(&linked.case.bytes, imports) {
        Ok(instance) => instance,
        Err(InstantiateError::Segment(message)) => {
            return Ok(format!("I:RuntimeError:{message}|{}", flush(&log)));
        }
        Err(InstantiateError::Start(trap)) => {
            return Ok(format!("I:{}|{}", trap_text(trap), flush(&log)));
        }
        Err(InstantiateError::Host(error)) => {
            return Ok(format!("I:Error:{}|{}", error.message(), flush(&log)));
        }
        Err(InstantiateError::Link(error)) => {
            let class = match error.kind {
                LinkErrorKind::MissingModule => "TypeError",
                LinkErrorKind::MissingFunction
                | LinkErrorKind::Global
                | LinkErrorKind::Memory
                | LinkErrorKind::Table => "LinkError",
                LinkErrorKind::Signature => return Err(InstantiateError::Link(error)),
            };
            return Ok(format!("I:{class}:{}|{}", error.message, flush(&log)));
        }
        Err(error) => return Err(error),
    };
    let mut parts = vec!["I:ok".to_string(), flush(&log)];
    for (name, args) in &linked.case.calls {
        parts.push(match instance.call(name, args) {
            Ok(results) => format!("C:{}", describe_results(&results)),
            Err(CallError::Trap(trap)) => format!("C:!{}", trap_text(trap)),
            Err(CallError::Host(error)) if error.kind() == HostErrorKind::Failed => {
                format!("C:!Error:{}", error.message())
            }
            Err(other) => format!("C:?{other}"),
        });
        parts.push(flush(&log));
    }
    let mut names: Vec<(String, ExternalKind)> = instance
        .exports()
        .map(|(name, kind)| (name.to_string(), kind))
        .collect();
    names.sort_by(|a, b| a.0.cmp(&b.0));
    for (name, kind) in names {
        match kind {
            ExternalKind::Memory => {
                if let Some(memory) = instance.memory(&name) {
                    let mut hash = 0x811c_9dc5u32;
                    for &byte in memory.iter() {
                        hash = (hash ^ u32::from(byte)).wrapping_mul(16_777_619);
                    }
                    parts.push(format!("M:{name}:{}:{hash:x}", memory.len()));
                }
            }
            ExternalKind::Global => {
                if let Some(value) = instance.global(&name) {
                    parts.push(format!("G:{name}:{}", describe(value)));
                }
            }
            _ => {}
        }
    }
    Ok(parts.join("|"))
}

fn compare(label: &str, cases: &[Linked]) -> usize {
    let native = native_observations(cases);
    let mut problems = Vec::new();
    let mut calls = 0;
    for (linked, native) in cases.iter().zip(&native) {
        calls += linked.case.calls.len();
        match observe(linked) {
            Ok(rust) if rust == *native => {}
            Ok(rust) => problems.push(format!(
                "{}: rust {rust:?} but native {native:?}",
                linked.case.name
            )),
            Err(error) => problems.push(format!("{}: rust refused it: {error}", linked.case.name)),
        }
    }
    eprintln!("{label}: {} cases, {calls} calls compared", cases.len());
    assert!(
        problems.is_empty(),
        "{} of {} cases differ; first ones:\n{}",
        problems.len(),
        cases.len(),
        problems
            .iter()
            .take(8)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
    calls
}

fn host(name: &'static str, params: &[u8], results: &[u8], fail_on: u32) -> Host {
    Host {
        module: "env",
        name,
        params: params.to_vec(),
        results: results.to_vec(),
        fail_on,
    }
}

fn linking(hosts: Vec<Host>) -> Linking {
    Linking {
        modules: vec!["env"],
        hosts,
    }
}

fn call(name: &str, args: &[Value]) -> (String, Vec<Value>) {
    (name.to_string(), args.to_vec())
}

fn case(name: &str, bytes: Vec<u8>, calls: Vec<(String, Vec<Value>)>, linking: Linking) -> Linked {
    Linked {
        case: Case {
            name: name.to_string(),
            bytes,
            calls,
        },
        linking,
    }
}

/// `run(n)` calls `env.log(100)`, `env.log(i)` for `i < n`, `env.log(200)`.
fn logging_module() -> Vec<u8> {
    let mut m = Module::new();
    let t = m.ty(&[I32], &[I32]);
    let log = m.import_func("env", "log", t);
    m.global(I32, true, Code::new().i32(0));
    m.export("acc", 3, 0);
    m.export_func(
        "run",
        &[I32],
        &[I32],
        &[(1, I32)],
        Code::new()
            .i32(100)
            .call(log)
            .global_set(0)
            .block(
                VOID,
                Code::new().loop_(
                    VOID,
                    Code::new()
                        .get(1)
                        .get(0)
                        .op(op::I32_EQ)
                        .br_if(1)
                        .global_get(0)
                        .get(1)
                        .call(log)
                        .op(op::I32_ADD)
                        .global_set(0)
                        .get(1)
                        .i32(1)
                        .op(op::I32_ADD)
                        .set(1)
                        .br(0),
                ),
            )
            .i32(200)
            .call(log)
            .global_get(0)
            .op(op::I32_ADD),
    );
    m.build()
}

/// A module whose every export calls into one host of each result shape.
fn shapes_module() -> Vec<u8> {
    let mut m = Module::new();
    let none = m.ty(&[], &[]);
    let all_params = m.ty(&[I32, I64, F32, F64], &[]);
    let one = m.ty(&[I64], &[I64]);
    let many = m.ty(&[I32, I32], &[I32, F32, I64, F64]);
    let sink = m.import_func("env", "sink", all_params);
    let wide = m.import_func("env", "wide", many);
    let step = m.import_func("env", "step", one);
    let ping = m.import_func("env", "ping", none);
    m.export("step", 0, step);
    m.export_func(
        "pass",
        &[I32, I64, F32, F64],
        &[],
        &[],
        Code::new()
            .call(ping)
            .get(0)
            .get(1)
            .get(2)
            .get(3)
            .call(sink),
    );
    m.export_func(
        "wide",
        &[I32, I32],
        &[I32, F32, I64, F64],
        &[],
        Code::new().get(0).get(1).call(wide),
    );
    m.export_func(
        "chain",
        &[I64],
        &[I64],
        &[],
        Code::new()
            .get(0)
            .call(step)
            .call(step)
            .call(step)
            .i64(7)
            .op(op::I64_ADD),
    );
    m.build()
}

fn shapes_linking(fail: u32) -> Linking {
    linking(vec![
        host("sink", &[I32, I64, F32, F64], &[], 0),
        host("wide", &[I32, I32], &[I32, F32, I64, F64], fail),
        host("step", &[I64], &[I64], 0),
        host("ping", &[], &[], 0),
    ])
}

fn fixed_cases() -> Vec<Linked> {
    let mut cases = Vec::new();

    // Order of calls and failures at every position.
    for n in [0, 1, 3, 6] {
        for fail_on in 0..=5 {
            cases.push(case(
                &format!("log n={n} fail={fail_on}"),
                logging_module(),
                vec![
                    call("run", &[Value::I32(n)]),
                    call("run", &[Value::I32(2)]),
                    call("run", &[Value::I32(n)]),
                ],
                linking(vec![host("log", &[I32], &[I32], fail_on)]),
            ));
        }
    }

    // Typed arguments and every result shape.
    let nan32 = f32::from_bits(0x7fc0_0001);
    for fail in [0, 1, 2] {
        cases.push(case(
            &format!("shapes fail={fail}"),
            shapes_module(),
            vec![
                call(
                    "pass",
                    &[
                        Value::I32(-5),
                        Value::I64(i64::MIN),
                        Value::F32(1.5),
                        Value::F64(-0.0),
                    ],
                ),
                call(
                    "pass",
                    &[
                        Value::I32(i32::MAX),
                        Value::I64(-1),
                        Value::F32(nan32),
                        Value::F64(f64::INFINITY),
                    ],
                ),
                call("wide", &[Value::I32(3), Value::I32(4)]),
                call("wide", &[Value::I32(i32::MAX), Value::I32(i32::MAX)]),
                call("wide", &[Value::I32(0), Value::I32(-9)]),
                call("chain", &[Value::I64(1)]),
                call("chain", &[Value::I64(i64::MAX)]),
                call("step", &[Value::I64(11)]),
            ],
            shapes_linking(fail),
        ));
    }

    // Link failures: no module, no function, the right one among wrong ones.
    let bytes = logging_module();
    cases.push(case(
        "missing module",
        bytes.clone(),
        vec![call("run", &[Value::I32(1)])],
        Linking {
            modules: vec![],
            hosts: vec![],
        },
    ));
    cases.push(case(
        "other module only",
        bytes.clone(),
        vec![call("run", &[Value::I32(1)])],
        Linking {
            modules: vec!["other"],
            hosts: vec![],
        },
    ));
    cases.push(case(
        "missing function",
        bytes.clone(),
        vec![call("run", &[Value::I32(1)])],
        linking(vec![]),
    ));
    cases.push(case(
        "function under another name",
        bytes.clone(),
        vec![call("run", &[Value::I32(1)])],
        linking(vec![host("other", &[I32], &[I32], 0)]),
    ));
    cases.push(case(
        "unused extra functions",
        bytes,
        vec![call("run", &[Value::I32(2)])],
        linking(vec![
            host("log", &[I32], &[I32], 0),
            host("extra", &[], &[], 0),
        ]),
    ));

    // Link errors are reported for the first import in order.
    let mut m = Module::new();
    let t = m.ty(&[], &[]);
    m.import_func("a", "one", t);
    m.import_func("b", "two", t);
    m.import_func("c", "three", t);
    m.export_func("g", &[], &[], &[], Code::new());
    let bytes = m.build();
    for (name, modules, names) in [
        ("order: only a.one", vec!["a"], vec![("a", "one")]),
        (
            "order: a.one, c.three",
            vec!["a", "c"],
            vec![("a", "one"), ("c", "three")],
        ),
        (
            "order: b declared",
            vec!["a", "b", "c"],
            vec![("a", "one"), ("c", "three")],
        ),
        (
            "order: all",
            vec!["a", "b", "c"],
            vec![("a", "one"), ("b", "two"), ("c", "three")],
        ),
    ] {
        let hosts = names
            .into_iter()
            .map(|(module, name)| Host {
                module,
                name,
                params: vec![],
                results: vec![],
                fail_on: 0,
            })
            .collect();
        cases.push(case(
            name,
            bytes.clone(),
            vec![call("g", &[])],
            Linking { modules, hosts },
        ));
    }

    // Start functions: calls in order, host failure, trap after a host call.
    for (fail_on, trap) in [(0, false), (1, false), (2, false), (0, true)] {
        let mut m = Module::new();
        let unit = m.ty(&[], &[]);
        let ping = m.import_func("env", "ping", unit);
        let counter = m.global(I32, true, Code::new().i32(0));
        m.export("counter", 3, counter);
        let bump = Code::new()
            .global_get(counter)
            .i32(1)
            .op(op::I32_ADD)
            .global_set(counter);
        let mut body = bump
            .clone()
            .call(ping)
            .then(bump.clone())
            .call(ping)
            .then(bump);
        if trap {
            body = body.op(op::UNREACHABLE);
        }
        let start = m.func(unit, &[], body);
        m.start(start);
        m.export_func("g", &[], &[], &[], Code::new().call(ping));
        cases.push(case(
            &format!("start fail={fail_on} trap={trap}"),
            m.build(),
            vec![call("g", &[]), call("g", &[])],
            linking(vec![host("ping", &[], &[], fail_on)]),
        ));
    }

    // An import as the start function, as an export, and through a table.
    let mut m = Module::new();
    let unit = m.ty(&[], &[]);
    let unary = m.ty(&[I32], &[I32]);
    let nullary = m.ty(&[], &[I32]);
    let ping = m.import_func("env", "ping", unit);
    let inc = m.import_func("env", "inc", unary);
    m.start(ping);
    m.export("ping", 0, ping);
    m.export("inc", 0, inc);
    let own = m.func(unary, &[], Code::new().get(0).i32(10).op(op::I32_ADD));
    let other = m.func(nullary, &[], Code::new().i32(5));
    m.table(5, None);
    m.elements(0, 0, &[inc, own, other, ping]);
    m.export_func(
        "dispatch",
        &[I32, I32],
        &[I32],
        &[],
        Code::new().get(1).get(0).call_indirect(unary, 0),
    );
    let bytes = m.build();
    let calls: Vec<(String, Vec<Value>)> = (0..7)
        .map(|slot| call("dispatch", &[Value::I32(slot), Value::I32(4)]))
        .chain([call("ping", &[]), call("inc", &[Value::I32(8)])])
        .collect();
    for fail_on in [0, 2, 3] {
        cases.push(case(
            &format!("table fail={fail_on}"),
            bytes.clone(),
            calls.clone(),
            linking(vec![
                host("ping", &[], &[], if fail_on == 3 { 1 } else { 0 }),
                host("inc", &[I32], &[I32], if fail_on == 2 { 2 } else { 0 }),
            ]),
        ));
    }

    // The same import twice shares one host function.
    let mut m = Module::new();
    let t = m.ty(&[], &[I32]);
    let a = m.import_func("env", "next", t);
    let b = m.import_func("env", "next", t);
    m.export_func("both", &[], &[I32, I32], &[], Code::new().call(a).call(b));
    cases.push(case(
        "shared import",
        m.build(),
        vec![call("both", &[]), call("both", &[])],
        linking(vec![host("next", &[], &[I32], 0)]),
    ));

    // A trap after a host call keeps the host's effects.
    let mut m = Module::new();
    let unit = m.ty(&[], &[]);
    let ping = m.import_func("env", "ping", unit);
    m.export_func(
        "trap",
        &[],
        &[],
        &[],
        Code::new().call(ping).op(op::UNREACHABLE),
    );
    cases.push(case(
        "trap after host",
        m.build(),
        vec![call("trap", &[]), call("trap", &[])],
        linking(vec![host("ping", &[], &[], 0)]),
    ));
    cases
}

#[test]
#[ignore = "needs NATIVE_JSC"]
fn host_imports_match_the_native_engine() {
    let cases = fixed_cases();
    assert!(cases.len() > 40);
    let calls = compare("host imports", &cases);
    assert!(calls > 140);
}

// ----- random scripts -----

/// A module of a few hosts of random signatures and exports that call them
/// in random order with random constant arguments, accumulating the integer
/// results into a global and trapping or returning at random.
fn random_cases(count: usize, seed: u64) -> Vec<Linked> {
    let mut random = Random(seed);
    let types = [I32, I64, F32, F64];
    let mut cases = Vec::new();
    for index in 0..count {
        let names = ["h0", "h1", "h2", "h3"];
        let mut hosts = Vec::new();
        for name in names.iter().take(2 + random.below(3)) {
            let params: Vec<u8> = (0..random.below(4))
                .map(|_| types[random.below(4)])
                .collect();
            let results: Vec<u8> = (0..random.below(3))
                .map(|_| types[random.below(4)])
                .collect();
            let fail_on = if random.below(4) == 0 {
                1 + random.below(4) as u32
            } else {
                0
            };
            hosts.push(host(name, &params, &results, fail_on));
        }
        let mut m = Module::new();
        let mut indices = Vec::new();
        for h in &hosts {
            let t = m.ty(&h.params, &h.results);
            indices.push(m.import_func(h.module, h.name, t));
        }
        let total = m.global(I64, true, Code::new().i64(0));
        m.export("total", 3, total);
        let mut body = Code::new();
        for _ in 0..(2 + random.below(6)) {
            let which = random.below(hosts.len());
            let h = &hosts[which];
            for &param in &h.params {
                body = match param {
                    I32 => body.i32([0, 1, -1, 77, i32::MIN][random.below(5)]),
                    I64 => body.i64([0, 5, -5, i64::MAX][random.below(4)]),
                    F32 => body.f32([0.0, 1.5, -2.25][random.below(3)]),
                    _ => body.f64([0.0, 0.1, -3.5e10][random.below(3)]),
                };
            }
            body = body.call(indices[which]);
            for &result in h.results.iter().rev() {
                body = match result {
                    I32 => body
                        .op(0xac)
                        .global_get(total)
                        .op(op::I64_ADD)
                        .global_set(total),
                    I64 => body.global_get(total).op(op::I64_ADD).global_set(total),
                    _ => body.op(0x1a),
                };
            }
        }
        m.export_func("run", &[], &[I64], &[], body.global_get(total));
        cases.push(case(
            &format!("random host {index}"),
            m.build(),
            vec![call("run", &[]), call("run", &[]), call("run", &[])],
            linking(hosts),
        ));
    }
    cases
}

#[test]
#[ignore = "needs NATIVE_JSC"]
fn random_host_scripts_match_the_native_engine() {
    let cases = random_cases(400, 0x2545_f491_4f6c_dd1d);
    let calls = compare("random host scripts", &cases);
    assert!(calls >= 1200);
}
