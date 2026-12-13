// SPDX-License-Identifier: BSD-3-Clause
//! Differential tests of imported numeric globals and imported memory
//! against the native `jsc` shell.
//!
//! See [`differential`](super::differential) for how the shell is found and
//! limited; like those, these tests are `#[ignore]`d and fail, never skip,
//! when `NATIVE_JSC` is not set.
//!
//! Each case is a module, the objects the host hands it (`WebAssembly.Global`
//! and `WebAssembly.Memory` objects in the script, [`Global`] and [`Memory`]
//! handles here, plain numbers and `BigInt`s for immutable globals, and one
//! host function that changes the shared memory and global while a call is
//! running), and a list of steps: calls of exports, and changes the host
//! makes itself between calls (set a global, write or grow a memory). After
//! the instantiation and after every step both sides print the state of every
//! host object (`S:`), so aliasing is compared in both directions, including
//! after an instantiation that failed half way. Link failures compare the
//! engine's error class and message. The exports are compared at the end, with
//! which host object each one is (`=n`) or `=-1` if it is none.
//!
//! The JavaScript API coerces plain values (a string, `1.5` for an `i32`)
//! and this crate does not, so the plain values these tests hand over are of
//! the declared type, or of the wrong class (number for `i64`, `BigInt` for
//! the others) which the engine refuses with its own message.

use std::path::Path;
use std::sync::atomic::Ordering;

use super::builder::{Code, F32, F64, I32, I64, Module, op};
use super::differential::{
    RUN, Random, SCRIPT, describe, describe_results, run_shell, shell, trap_text,
};
use super::*;

/// What the module declares for one import.
#[derive(Clone, Debug)]
enum Want {
    Memory { min: u32, max: Option<u32> },
    Global { ty: u8, mutable: bool },
    Poke,
}

/// What the host provides for it.
#[derive(Clone, Debug)]
enum Supply {
    /// A plain number or `BigInt`.
    Plain(Value),
    /// A global object.
    Global { value: Value, mutable: bool },
    /// A memory object.
    Memory { initial: u32, maximum: Option<u32> },
    /// A host function that adds one to the byte at `at` of the memory object
    /// number `memory` and, if given, to the (i32) global object number
    /// `global`, and returns the byte it found.
    Poke {
        memory: Option<usize>,
        global: Option<usize>,
    },
}

#[derive(Clone, Debug)]
struct Import {
    module: &'static str,
    name: String,
    want: Want,
    /// `None`: the module exists but has nothing under the name.
    supply: Option<Supply>,
}

#[derive(Clone, Debug)]
enum Step {
    Call(String, Vec<Value>),
    SetGlobal(usize, Value),
    Write(usize, u32, Vec<u8>),
    Grow(usize, u32),
}

#[derive(Clone, Debug)]
struct Linked {
    name: String,
    bytes: Vec<u8>,
    /// The modules the imports object has.
    modules: Vec<&'static str>,
    imports: Vec<Import>,
    steps: Vec<Step>,
}

fn text(out: &mut Vec<u8>, value: &str) {
    out.extend((value.len() as u32).to_le_bytes());
    out.extend(value.as_bytes());
}

fn put_value(out: &mut Vec<u8>, value: Value) {
    let (tag, bytes): (u8, [u8; 8]) = match value {
        Value::I32(v) => (0, i64::from(v).to_le_bytes()),
        Value::I64(v) => (1, v.to_le_bytes()),
        Value::F32(v) => (2, u64::from(v.to_bits()).to_le_bytes()),
        Value::F64(v) => (3, v.to_bits().to_le_bytes()),
        other => panic!("not a numeric value: {other:?}"),
    };
    out.push(tag);
    out.extend(bytes);
}

fn type_byte(value: Value) -> u8 {
    match value {
        Value::I32(_) => I32,
        Value::I64(_) => I64,
        Value::F32(_) => F32,
        _ => F64,
    }
}

const NO_OBJECT: u32 = u32::MAX;

fn encode(cases: &[Linked]) -> Vec<u8> {
    let mut input = (cases.len() as u32).to_le_bytes().to_vec();
    for case in cases {
        input.extend((case.bytes.len() as u32).to_le_bytes());
        input.extend(&case.bytes);
        input.extend((case.modules.len() as u32).to_le_bytes());
        for module in &case.modules {
            text(&mut input, module);
        }
        let entries: Vec<&Import> = case
            .imports
            .iter()
            .filter(|import| import.supply.is_some())
            .collect();
        input.extend((entries.len() as u32).to_le_bytes());
        for import in entries {
            match import.supply.as_ref() {
                Some(Supply::Plain(_)) => input.push(1),
                Some(Supply::Global { .. }) => input.push(2),
                Some(Supply::Memory { .. }) => input.push(3),
                _ => input.push(4),
            }
            text(&mut input, import.module);
            text(&mut input, &import.name);
            match import.supply.as_ref() {
                Some(Supply::Plain(value)) => put_value(&mut input, *value),
                Some(Supply::Global { value, mutable }) => {
                    input.push(type_byte(*value));
                    input.push(u8::from(*mutable));
                    put_value(&mut input, *value);
                }
                Some(Supply::Memory { initial, maximum }) => {
                    input.extend(initial.to_le_bytes());
                    input.extend(maximum.unwrap_or(u32::MAX).to_le_bytes());
                }
                Some(Supply::Poke { memory, global }) => {
                    input.extend(memory.map_or(NO_OBJECT, |m| m as u32).to_le_bytes());
                    input.extend(global.map_or(NO_OBJECT, |g| g as u32).to_le_bytes());
                }
                None => {}
            }
        }
        input.extend((case.steps.len() as u32).to_le_bytes());
        for step in &case.steps {
            match step {
                Step::Call(name, args) => {
                    input.push(0);
                    text(&mut input, name);
                    input.extend((args.len() as u32).to_le_bytes());
                    for arg in args {
                        put_value(&mut input, *arg);
                    }
                }
                Step::SetGlobal(object, value) => {
                    input.push(1);
                    input.extend((*object as u32).to_le_bytes());
                    put_value(&mut input, *value);
                }
                Step::Write(object, offset, bytes) => {
                    input.push(2);
                    input.extend((*object as u32).to_le_bytes());
                    input.extend(offset.to_le_bytes());
                    input.extend((bytes.len() as u32).to_le_bytes());
                    input.extend(bytes);
                }
                Step::Grow(object, delta) => {
                    input.push(3);
                    input.extend((*object as u32).to_le_bytes());
                    input.extend(delta.to_le_bytes());
                }
            }
        }
    }
    input
}

const RUN_CASE: &str = r##"
var TYPES = {0x7f: "i32", 0x7e: "i64", 0x7d: "f32", 0x7c: "f64"};
function hashRange(a, from, to, h) {
    for (var k = from; k < to; ++k) h = Math.imul(h ^ a[k], 16777619);
    return h;
}
// The size in pages and a hash of the whole memory, or of the first and last
// bytes of each page.
function memoryState(m, full) {
    var a = new Uint8Array(m.buffer);
    var pages = a.length / 65536;
    var h = 0x811c9dc5;
    if (full) h = hashRange(a, 0, a.length, h);
    else for (var p = 0; p < pages; ++p) {
        h = hashRange(a, p * 65536, p * 65536 + 512, h);
        h = hashRange(a, p * 65536 + 65024, p * 65536 + 65536, h);
    }
    return pages + ":" + (h >>> 0).toString(16);
}
function makePoke(objects, mi, gi) {
    return function (at) {
        var a = new Uint8Array(objects[mi].buffer);
        if (a.length === 0) return -1;
        var i = (at >>> 0) % a.length;
        var old = a[i];
        a[i] = (old + 1) & 255;
        if (gi !== 0xffffffff) objects[gi].value = (objects[gi].value + 1) | 0;
        return old;
    };
}
async function runCase() {
    var bytes = new Uint8Array(data.buffer, data.byteOffset + position + 4, view.getUint32(position, true));
    position += 4 + bytes.length;
    var imports = {};
    for (var n = u32(); n > 0; --n) imports[text(u32())] = {};
    var objects = [];
    for (var n = u32(); n > 0; --n) {
        var kind = u8();
        var target = imports[text(u32())];
        var name = text(u32());
        if (kind === 1) {
            target[name] = readValue();
        } else if (kind === 2) {
            var ty = TYPES[u8()];
            var mutable = u8() !== 0;
            var g = new WebAssembly.Global({value: ty, mutable: mutable}, readValue());
            objects.push(g);
            target[name] = g;
        } else if (kind === 3) {
            var initial = u32(), maximum = u32();
            var descriptor = {initial: initial};
            if (maximum !== 0xffffffff) descriptor.maximum = maximum;
            var m = new WebAssembly.Memory(descriptor);
            objects.push(m);
            target[name] = m;
        } else {
            var mi = u32(), gi = u32();
            target[name] = makePoke(objects, mi, gi);
        }
    }
    var steps = [];
    for (var n = u32(); n > 0; --n) {
        var kind = u8();
        if (kind === 0) {
            var name = text(u32());
            var args = [];
            for (var k = u32(); k > 0; --k) args.push(readValue());
            steps.push({kind: 0, name: name, args: args});
        } else if (kind === 1) {
            steps.push({kind: 1, object: u32(), value: readValue()});
        } else if (kind === 2) {
            var object = u32(), offset = u32(), length = u32();
            var b = new Uint8Array(length);
            for (var k = 0; k < length; ++k) b[k] = u8();
            steps.push({kind: 2, object: object, offset: offset, bytes: b});
        } else {
            steps.push({kind: 3, object: u32(), delta: u32()});
        }
    }
    function snapshot() {
        return "S:" + objects.map(o => o instanceof WebAssembly.Memory ? memoryState(o, false) : describe(o.value)).join(",");
    }
    var instance;
    try {
        instance = (await WebAssembly.instantiate(bytes, imports)).instance;
    } catch (e) {
        return "I:" + failure(e) + "|" + snapshot();
    }
    var out = ["I:ok", snapshot()];
    for (var step of steps) {
        try {
            if (step.kind === 0) {
                out.push("C:" + describe(instance.exports[step.name](...step.args)));
            } else if (step.kind === 1) {
                objects[step.object].value = step.value;
                out.push("H:ok");
            } else if (step.kind === 2) {
                new Uint8Array(objects[step.object].buffer).set(step.bytes, step.offset);
                out.push("H:ok");
            } else {
                out.push("H:" + objects[step.object].grow(step.delta));
            }
        } catch (e) {
            out.push((step.kind === 0 ? "C:!" + failure(e) : "H:!" + e.constructor.name));
        }
        out.push(snapshot());
    }
    for (var name of Object.keys(instance.exports).sort()) {
        var v = instance.exports[name];
        if (v instanceof WebAssembly.Memory) {
            out.push("M:" + name + ":" + memoryState(v, true) + ":=" + objects.indexOf(v));
        } else if (v instanceof WebAssembly.Global) {
            out.push("G:" + name + ":" + describe(v.value) + ":=" + objects.indexOf(v));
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
        "jsc-rs-wasm-data-{}-{}",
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

/// What this crate holds for a host object.
enum Object {
    Global(Global),
    Memory(Memory),
}

/// The size in pages and a hash of the memory, as the script computes them.
fn memory_state(memory: &Memory, full: bool) -> String {
    let Some(bytes) = memory.bytes() else {
        return "unreadable".to_string();
    };
    let step = |hash: u32, byte: u8| (hash ^ u32::from(byte)).wrapping_mul(16_777_619);
    let mut hash = 0x811c_9dc5u32;
    if full {
        hash = bytes.iter().fold(hash, |hash, &byte| step(hash, byte));
    } else {
        for page in bytes.chunks(65536) {
            for &byte in page.iter().take(512).chain(page.iter().skip(65024)) {
                hash = step(hash, byte);
            }
        }
    }
    format!("{}:{hash:x}", bytes.len() / 65536)
}

fn snapshot(objects: &[Object]) -> String {
    let states: Vec<String> = objects
        .iter()
        .map(|object| match object {
            Object::Global(global) => describe(global.get()),
            Object::Memory(memory) => memory_state(memory, false),
        })
        .collect();
    format!("S:{}", states.join(","))
}

fn poke(memory: Option<Memory>, global: Option<Global>) -> HostFunction {
    HostFunction::new(&[ValueType::I32], &[ValueType::I32], move |caller, args| {
        let Value::I32(at) = args[0] else {
            return Err(HostError::new("types"));
        };
        let shared = caller.memory();
        if let Some(handle) = &memory {
            assert!(
                shared.same(handle),
                "the instance's memory is not the host's"
            );
        }
        let length = shared.len();
        if length == 0 {
            return Ok(vec![Value::I32(-1)]);
        }
        let index = (at as u32 as usize) % length;
        let old = shared
            .read(index, 1)
            .and_then(|bytes| bytes.first().copied())
            .ok_or_else(|| HostError::new("unreadable"))?;
        if !shared.write(index, &[old.wrapping_add(1)]) {
            return Err(HostError::new("unwritable"));
        }
        if let Some(global) = &global
            && let Value::I32(v) = global.get()
        {
            global
                .set(Value::I32(v.wrapping_add(1)))
                .map_err(|error| HostError::new(error.to_string()))?;
        }
        Ok(vec![Value::I32(i32::from(old))])
    })
}

/// What this crate observes, in the same words.
fn observe(linked: &Linked) -> Result<String, String> {
    let mut objects: Vec<Object> = Vec::new();
    let mut imports = Imports::new();
    for module in &linked.modules {
        imports.module(module);
    }
    for import in &linked.imports {
        match &import.supply {
            Some(Supply::Plain(value)) => {
                imports.global_value(import.module, &import.name, *value);
            }
            Some(Supply::Global { value, mutable }) => {
                let global = Global::new(*value, *mutable);
                imports.global(import.module, &import.name, &global);
                objects.push(Object::Global(global));
            }
            Some(Supply::Memory { initial, maximum }) => {
                let memory = Memory::new(*initial, *maximum).map_err(|e| e.to_string())?;
                imports.memory(import.module, &import.name, &memory);
                objects.push(Object::Memory(memory));
            }
            _ => {}
        }
    }
    for import in &linked.imports {
        if let Some(Supply::Poke { memory, global }) = &import.supply {
            let memory = memory.and_then(|index| match objects.get(index) {
                Some(Object::Memory(memory)) => Some(memory.clone()),
                _ => None,
            });
            let global = global.and_then(|index| match objects.get(index) {
                Some(Object::Global(global)) => Some(global.clone()),
                _ => None,
            });
            imports.function(import.module, &import.name, poke(memory, global));
        }
    }
    let mut instance = match Instance::with_imports(&linked.bytes, imports) {
        Ok(instance) => instance,
        Err(InstantiateError::Segment(message)) => {
            return Ok(format!("I:RuntimeError:{message}|{}", snapshot(&objects)));
        }
        Err(InstantiateError::Start(trap)) => {
            return Ok(format!("I:{}|{}", trap_text(trap), snapshot(&objects)));
        }
        Err(InstantiateError::Link(error)) => {
            let class = match error.kind {
                LinkErrorKind::MissingModule => "TypeError",
                LinkErrorKind::MissingFunction
                | LinkErrorKind::Global
                | LinkErrorKind::Memory
                | LinkErrorKind::Table => "LinkError",
                LinkErrorKind::Signature => return Err(error.to_string()),
            };
            return Ok(format!(
                "I:{class}:{}|{}",
                error.message,
                snapshot(&objects)
            ));
        }
        Err(error) => return Err(error.to_string()),
    };
    let mut parts = vec!["I:ok".to_string(), snapshot(&objects)];
    for step in &linked.steps {
        parts.push(match step {
            Step::Call(name, args) => match instance.call(name, args) {
                Ok(results) => format!("C:{}", describe_results(&results)),
                Err(CallError::Trap(trap)) => format!("C:!{}", trap_text(trap)),
                Err(other) => return Err(other.to_string()),
            },
            Step::SetGlobal(index, value) => match objects.get(*index) {
                Some(Object::Global(global)) => match global.set(*value) {
                    Ok(()) => "H:ok".to_string(),
                    Err(_) => "H:!TypeError".to_string(),
                },
                _ => return Err("a step names a global that is not one".to_string()),
            },
            Step::Write(index, offset, bytes) => match objects.get(*index) {
                Some(Object::Memory(memory)) => {
                    if memory.write(*offset as usize, bytes) {
                        "H:ok".to_string()
                    } else {
                        "H:!RangeError".to_string()
                    }
                }
                _ => return Err("a step names a memory that is not one".to_string()),
            },
            Step::Grow(index, delta) => match objects.get(*index) {
                Some(Object::Memory(memory)) => match memory.grow(*delta) {
                    Some(old) => format!("H:{old}"),
                    None => "H:!RangeError".to_string(),
                },
                _ => return Err("a step names a memory that is not one".to_string()),
            },
        });
        parts.push(snapshot(&objects));
    }
    let mut names: Vec<(String, ExternalKind)> = instance
        .exports()
        .map(|(name, kind)| (name.to_string(), kind))
        .collect();
    names.sort_by(|a, b| a.0.cmp(&b.0));
    for (name, kind) in names {
        match kind {
            ExternalKind::Memory => {
                if let Some(memory) = instance.exported_memory(&name) {
                    let which = objects.iter().position(
                        |object| matches!(object, Object::Memory(other) if other.same(&memory)),
                    );
                    parts.push(format!(
                        "M:{name}:{}:={}",
                        memory_state(&memory, true),
                        which.map_or(-1, |index| index as i64)
                    ));
                }
            }
            ExternalKind::Global => {
                if let Some(global) = instance.exported_global(&name) {
                    let which = objects.iter().position(
                        |object| matches!(object, Object::Global(other) if other.same(&global)),
                    );
                    parts.push(format!(
                        "G:{name}:{}:={}",
                        describe(global.get()),
                        which.map_or(-1, |index| index as i64)
                    ));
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
    let mut steps = 0;
    let mut link_failures = 0;
    for (linked, native) in cases.iter().zip(&native) {
        steps += linked.steps.len();
        if native.contains("LinkError:") || native.starts_with("I:TypeError:") {
            link_failures += 1;
        }
        match observe(linked) {
            Ok(rust) if rust == *native => {}
            Ok(rust) => problems.push(format!(
                "{}: rust {rust:?} but native {native:?}",
                linked.name
            )),
            Err(error) => problems.push(format!("{}: rust refused it: {error}", linked.name)),
        }
    }
    eprintln!(
        "{label}: {} cases ({link_failures} failed to link), {steps} steps compared",
        cases.len()
    );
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
    steps
}

// ----- the sweeps -----

fn sample(ty: u8) -> Value {
    match ty {
        I32 => Value::I32(-5),
        I64 => Value::I64(i64::MIN + 3),
        F32 => Value::F32(-2.25),
        _ => Value::F64(1.0e300),
    }
}

fn other_sample(ty: u8) -> Value {
    match ty {
        I32 => Value::I32(7),
        I64 => Value::I64(-1),
        F32 => Value::F32(0.5),
        _ => Value::F64(-0.0),
    }
}

const TYPES: [u8; 4] = [I32, I64, F32, F64];

fn only_import(module: &Module, import: Import, steps: Vec<Step>, name: String) -> Linked {
    Linked {
        name,
        bytes: module.build(),
        modules: vec!["env"],
        imports: vec![import],
        steps,
    }
}

/// Every declared global type and mutability against every kind of thing the
/// host can hand over.
fn global_matrix() -> Vec<Linked> {
    let mut cases = Vec::new();
    for ty in TYPES {
        for mutable in [false, true] {
            let mut m = Module::new();
            let g = m.import_global("env", "g", ty, mutable);
            m.export_func("get", &[], &[ty], &[], Code::new().global_get(g));
            m.export("g", 3, g);
            let mut supplies: Vec<(String, Option<Supply>)> = Vec::new();
            for ty2 in TYPES {
                for mutable2 in [false, true] {
                    supplies.push((
                        format!("object {ty2:#x} mutable={mutable2}"),
                        Some(Supply::Global {
                            value: sample(ty2),
                            mutable: mutable2,
                        }),
                    ));
                }
            }
            supplies.push(("plain, same type".into(), Some(Supply::Plain(sample(ty)))));
            let wrong_class = if ty == I64 { sample(I32) } else { sample(I64) };
            supplies.push((
                "plain, wrong class".into(),
                Some(Supply::Plain(wrong_class)),
            ));
            supplies.push(("nothing under the name".into(), None));
            for (label, supply) in supplies {
                let object_is_mutable_global =
                    matches!(supply, Some(Supply::Global { mutable: true, .. }));
                let mut steps = vec![Step::Call("get".into(), vec![])];
                if object_is_mutable_global {
                    steps.push(Step::SetGlobal(0, other_sample(ty)));
                    steps.push(Step::Call("get".into(), vec![]));
                }
                cases.push(only_import(
                    &m,
                    Import {
                        module: "env",
                        name: "g".into(),
                        want: Want::Global { ty, mutable },
                        supply,
                    },
                    steps,
                    format!("global {ty:#x} mutable={mutable} <- {label}"),
                ));
            }
            // The module is missing altogether.
            let mut missing = only_import(
                &m,
                Import {
                    module: "env",
                    name: "g".into(),
                    want: Want::Global { ty, mutable },
                    supply: None,
                },
                vec![],
                format!("global {ty:#x} mutable={mutable} <- no module"),
            );
            missing.modules.clear();
            cases.push(missing);
        }
    }
    cases
}

/// Every declared memory limit against every limit the host's memory has.
fn memory_matrix() -> Vec<Linked> {
    let mut cases = Vec::new();
    for min in 0..=2u32 {
        let declared: Vec<Option<u32>> = std::iter::once(None)
            .chain((min..=min + 2).map(Some))
            .collect();
        for max in declared {
            let mut m = Module::new();
            m.import_memory_limits("env", "m", min, max);
            m.export_func("size", &[], &[I32], &[], Code::new().memory_size());
            m.export_func(
                "grow",
                &[I32],
                &[I32],
                &[],
                Code::new().get(0).memory_grow(),
            );
            m.export("m", 2, 0);
            for initial in 0..=3u32 {
                let provided: Vec<Option<u32>> = std::iter::once(None)
                    .chain((initial..=initial + 3).map(Some))
                    .collect();
                for maximum in provided {
                    cases.push(only_import(
                        &m,
                        Import {
                            module: "env",
                            name: "m".into(),
                            want: Want::Memory { min, max },
                            supply: Some(Supply::Memory { initial, maximum }),
                        },
                        vec![
                            Step::Call("size".into(), vec![]),
                            Step::Call("grow".into(), vec![Value::I32(1)]),
                            Step::Grow(0, 1),
                            Step::Call("size".into(), vec![]),
                            Step::Call("grow".into(), vec![Value::I32(3)]),
                        ],
                        format!("memory {min}..{max:?} <- {initial}..{maximum:?}"),
                    ));
                }
            }
            // Something else under the name, and nothing.
            for (label, supply) in [
                ("a number", Some(Supply::Plain(Value::I32(1)))),
                (
                    "a global",
                    Some(Supply::Global {
                        value: Value::I32(1),
                        mutable: false,
                    }),
                ),
                ("nothing", None),
            ] {
                cases.push(only_import(
                    &m,
                    Import {
                        module: "env",
                        name: "m".into(),
                        want: Want::Memory { min, max },
                        supply,
                    },
                    vec![],
                    format!("memory {min}..{max:?} <- {label}"),
                ));
            }
        }
    }
    cases
}

// ----- random modules -----

fn shuffle<T>(random: &mut Random, items: &mut [T]) {
    for i in (1..items.len()).rev() {
        let j = random.below(i + 1);
        items.swap(i, j);
    }
}

fn pick_value(random: &mut Random, ty: u8) -> Value {
    match ty {
        I32 => {
            let pool = [0, 1, -1, i32::MAX, i32::MIN, 100, 65535, 65536];
            if random.below(4) == 0 {
                Value::I32(random.next() as i32)
            } else {
                Value::I32(pool[random.below(pool.len())])
            }
        }
        I64 => {
            let pool = [0, 1, -1, i64::MAX, i64::MIN, 1 << 40];
            if random.below(4) == 0 {
                Value::I64(random.next() as i64)
            } else {
                Value::I64(pool[random.below(pool.len())])
            }
        }
        F32 => {
            let pool = [0.0, -0.0, 1.5, -2.25, f32::INFINITY, 3.0e38];
            Value::F32(pool[random.below(pool.len())])
        }
        _ => {
            let pool = [0.0, -0.0, 1.5, -1e300, f64::INFINITY, 0.1];
            Value::F64(pool[random.below(pool.len())])
        }
    }
}

fn pick_address(random: &mut Random) -> i32 {
    let pool = [
        0, 1, 4, 100, 65528, 65532, 65533, 65535, 65536, 131_068, -1, 70_000,
    ];
    if random.below(3) == 0 {
        random.below(300) as i32
    } else {
        pool[random.below(pool.len())]
    }
}

/// The exports a case offers to call, with their parameter types.
type Callable = (String, Vec<u8>);

struct Built {
    bytes: Vec<u8>,
    imports: Vec<Import>,
    callable: Vec<Callable>,
}

fn build(random: &mut Random) -> Built {
    // What the module imports, in a random order.
    let mut wants: Vec<Want> = Vec::new();
    if random.below(10) < 7 {
        let min = random.below(3) as u32;
        let max = (random.below(2) == 0).then(|| min + random.below(3) as u32);
        wants.push(Want::Memory { min, max });
    }
    for _ in 0..random.below(4) {
        wants.push(Want::Global {
            ty: TYPES[random.below(4)],
            mutable: random.below(2) == 0,
        });
    }
    let has_memory = wants.iter().any(|want| matches!(want, Want::Memory { .. }));
    if has_memory && random.below(10) < 3 {
        wants.push(Want::Poke);
    }
    shuffle(random, &mut wants);

    let mut m = Module::new();
    let poke_type = m.ty(&[I32], &[I32]);
    let mut imports = Vec::new();
    let mut globals: Vec<(u32, u8, bool)> = Vec::new();
    let mut poke_index = None;
    for want in &wants {
        let module = if random.below(4) == 0 { "ext" } else { "env" };
        let name = format!("n{}", imports.len());
        match want {
            Want::Memory { min, max } => m.import_memory_limits(module, &name, *min, *max),
            Want::Global { ty, mutable } => {
                let index = m.import_global(module, &name, *ty, *mutable);
                globals.push((index, *ty, *mutable));
            }
            Want::Poke => poke_index = Some(m.import_func(module, &name, poke_type)),
        }
        imports.push(Import {
            module,
            name,
            want: want.clone(),
            supply: None,
        });
    }

    let mut callable: Vec<Callable> = Vec::new();
    for (i, &(index, ty, mutable)) in globals.iter().enumerate() {
        let get = format!("get{i}");
        m.export_func(&get, &[], &[ty], &[], Code::new().global_get(index));
        callable.push((get, vec![]));
        m.export(&format!("g{i}"), 3, index);
        if mutable {
            let set = format!("set{i}");
            m.export_func(&set, &[ty], &[], &[], Code::new().get(0).global_set(index));
            callable.push((set, vec![ty]));
            if ty == I32 {
                let add = format!("add{i}");
                m.export_func(
                    &add,
                    &[I32],
                    &[I32],
                    &[],
                    Code::new()
                        .global_get(index)
                        .get(0)
                        .op(op::I32_ADD)
                        .global_set(index)
                        .global_get(index),
                );
                callable.push((add, vec![I32]));
            }
        }
    }
    if has_memory {
        let mut export = |m: &mut Module, name: &str, params: &[u8], results: &[u8], code: Code| {
            m.export_func(name, params, results, &[], code);
            callable.push((name.to_string(), params.to_vec()));
        };
        export(
            &mut m,
            "ld",
            &[I32],
            &[I32],
            Code::new().get(0).mem(op::I32_LOAD, 0, 0),
        );
        export(
            &mut m,
            "ld8",
            &[I32],
            &[I32],
            Code::new().get(0).mem(op::I32_LOAD8_U, 0, 0),
        );
        export(
            &mut m,
            "st",
            &[I32, I32],
            &[],
            Code::new().get(0).get(1).mem(op::I32_STORE, 0, 0),
        );
        export(
            &mut m,
            "st8",
            &[I32, I32],
            &[],
            Code::new().get(0).get(1).mem(op::I32_STORE8, 0, 0),
        );
        export(&mut m, "size", &[], &[I32], Code::new().memory_size());
        export(
            &mut m,
            "grow",
            &[I32],
            &[I32],
            Code::new().get(0).memory_grow(),
        );
        export(
            &mut m,
            "fill",
            &[I32, I32, I32],
            &[],
            Code::new().get(0).get(1).get(2).memory_fill(),
        );
        if let Some(poke) = poke_index {
            export(
                &mut m,
                "run",
                &[I32],
                &[I32],
                Code::new()
                    .get(0)
                    .call(poke)
                    .get(0)
                    .mem(op::I32_LOAD8_U, 0, 0)
                    .op(op::I32_ADD),
            );
        }
        m.export("mem", 2, 0);
    }

    // An own global initialised from an imported one.
    if let Some(&(index, ty, _)) = globals.iter().find(|(_, _, mutable)| !mutable)
        && random.below(10) < 4
    {
        let own = m.global(ty, random.below(2) == 0, Code::new().global_get(index));
        m.export("own", 3, own);
        m.export_func("own_get", &[], &[ty], &[], Code::new().global_get(own));
        callable.push(("own_get".to_string(), vec![]));
    }

    // Active data segments, at constant offsets or at an imported global.
    if has_memory {
        let offset_global = globals
            .iter()
            .find(|(_, ty, mutable)| *ty == I32 && !mutable)
            .map(|&(index, _, _)| index);
        for _ in 0..random.below(3) {
            let length = 1 + random.below(8);
            let contents: Vec<u8> = (0..length).map(|_| random.next() as u8).collect();
            match offset_global {
                Some(index) if random.below(2) == 0 => m.data_at_global(index, &contents),
                _ => {
                    let pool = [0, 7, 100, 65528, 65530, 65534, 65535, 65536, 70_000];
                    let offset = if random.below(3) == 0 {
                        random.below(300) as i32
                    } else {
                        pool[random.below(pool.len())]
                    };
                    m.data(offset, &contents);
                }
            }
        }
    }

    // A start function that may write and may trap.
    if random.below(4) == 0 {
        let mut code = Code::new();
        if has_memory {
            code = code.i32(8).i32(0x5a).mem(op::I32_STORE8, 0, 0);
        }
        if let Some(&(index, _, _)) = globals
            .iter()
            .find(|(_, ty, mutable)| *ty == I32 && *mutable)
        {
            code = code
                .global_get(index)
                .i32(1000)
                .op(op::I32_ADD)
                .global_set(index);
        }
        if random.below(2) == 0 {
            code = code.op(op::UNREACHABLE);
        }
        let ty = m.ty(&[], &[]);
        let start = m.func(ty, &[], code);
        m.start(start);
    }

    Built {
        bytes: m.build(),
        imports,
        callable,
    }
}

/// Decides what the host hands over for each import, mostly correct and
/// sometimes not in one way or another, and returns the host objects.
fn supply(random: &mut Random, imports: &mut [Import]) {
    let mutate = |random: &mut Random| random.below(100) < 12;
    let mut memory_object = None;
    let mut global_object = None;
    let mut objects = 0usize;
    for import in imports.iter_mut() {
        match import.want.clone() {
            Want::Global { ty, mutable } => {
                let value = pick_value(random, ty);
                import.supply = if !mutate(random) {
                    if mutable || random.below(2) == 0 {
                        Some(Supply::Global { value, mutable })
                    } else {
                        Some(Supply::Plain(value))
                    }
                } else {
                    match random.below(5) {
                        0 => {
                            let other = TYPES[(TYPES.iter().position(|&t| t == ty).unwrap_or(0)
                                + 1
                                + random.below(3))
                                % 4];
                            Some(Supply::Global {
                                value: pick_value(random, other),
                                mutable,
                            })
                        }
                        1 => Some(Supply::Global {
                            value,
                            mutable: !mutable,
                        }),
                        2 => Some(Supply::Plain(if ty == I64 {
                            Value::I32(1)
                        } else {
                            Value::I64(1)
                        })),
                        3 => Some(Supply::Plain(value)),
                        _ => None,
                    }
                };
                if matches!(import.supply, Some(Supply::Global { .. })) {
                    if mutable && ty == I32 && global_object.is_none() {
                        global_object = Some(objects);
                    }
                    objects += 1;
                }
            }
            Want::Memory { min, max } => {
                let mut initial = min + random.below(2) as u32;
                let mut maximum = match max {
                    Some(max) => {
                        initial = initial.min(max);
                        Some(initial + random.below((max - initial) as usize + 1) as u32)
                    }
                    None => (random.below(2) == 0).then(|| initial + random.below(3) as u32),
                };
                if mutate(random) {
                    match random.below(4) {
                        0 if min > 0 => initial = min - 1,
                        1 if max.is_some() => maximum = None,
                        2 if max.is_some() => {
                            maximum = max.map(|max| max + 1 + random.below(2) as u32)
                        }
                        3 => {
                            import.supply = None;
                            continue;
                        }
                        _ => {}
                    }
                    if maximum.is_some_and(|maximum| maximum < initial) {
                        maximum = Some(initial);
                    }
                }
                import.supply = Some(Supply::Memory { initial, maximum });
                if memory_object.is_none() {
                    memory_object = Some(objects);
                }
                objects += 1;
            }
            Want::Poke => {}
        }
    }
    for import in imports.iter_mut() {
        if matches!(import.want, Want::Poke) && random.below(10) != 0 {
            import.supply = Some(Supply::Poke {
                memory: memory_object,
                global: global_object,
            });
        }
    }
}

fn plan_steps(random: &mut Random, imports: &[Import], callable: &[Callable]) -> Vec<Step> {
    let mut globals = Vec::new();
    let mut memories = Vec::new();
    let mut object = 0usize;
    for import in imports {
        match (&import.want, &import.supply) {
            (_, Some(Supply::Global { value, mutable })) => {
                if *mutable {
                    globals.push((object, type_byte(*value)));
                }
                object += 1;
            }
            (_, Some(Supply::Memory { .. })) => {
                memories.push(object);
                object += 1;
            }
            _ => {}
        }
    }
    let mut steps = Vec::new();
    for _ in 0..3 + random.below(8) {
        let class = random.below(100);
        if class < 62 && !callable.is_empty() {
            let (name, params) = &callable[random.below(callable.len())];
            let args = params
                .iter()
                .map(|&ty| match ty {
                    I32 if name.starts_with("grow") => Value::I32([0, 1, 1, 2, 5][random.below(5)]),
                    I32 if name == "fill" || name.starts_with("st") || name.starts_with("add") => {
                        pick_value(random, I32)
                    }
                    I32 => Value::I32(pick_address(random)),
                    other => pick_value(random, other),
                })
                .collect();
            steps.push(Step::Call(name.clone(), fix_arguments(random, name, args)));
        } else if class < 74 && !globals.is_empty() {
            let (index, ty) = globals[random.below(globals.len())];
            steps.push(Step::SetGlobal(index, pick_value(random, ty)));
        } else if class < 90 && !memories.is_empty() {
            let index = memories[random.below(memories.len())];
            let length = 1 + random.below(4);
            let bytes: Vec<u8> = (0..length).map(|_| random.next() as u8).collect();
            steps.push(Step::Write(
                index,
                pick_address(random).max(0) as u32,
                bytes,
            ));
        } else if !memories.is_empty() {
            let index = memories[random.below(memories.len())];
            steps.push(Step::Grow(index, [0, 1, 1, 2, 5, 70_000][random.below(6)]));
        }
    }
    steps
}

/// `fill(at, value, length)`: keep the value a byte-sized one and the length
/// small, so most fills succeed.
fn fix_arguments(random: &mut Random, name: &str, mut args: Vec<Value>) -> Vec<Value> {
    if name == "fill" && args.len() == 3 {
        args[1] = Value::I32(random.below(256) as i32);
        args[2] = Value::I32(random.below(40) as i32);
    }
    args
}

fn random_cases(count: usize, seed: u64) -> Vec<Linked> {
    let mut random = Random(seed);
    let mut cases = Vec::new();
    for id in 0..count {
        let mut built = build(&mut random);
        supply(&mut random, &mut built.imports);
        let steps = plan_steps(&mut random, &built.imports, &built.callable);
        let modules = if random.below(20) == 0 {
            vec!["env"]
        } else {
            vec!["env", "ext"]
        };
        // With no "ext" in the imports object, what is meant for it is not
        // there either.
        if !modules.contains(&"ext") {
            for import in &mut built.imports {
                if import.module == "ext" {
                    import.supply = None;
                }
            }
        }
        cases.push(Linked {
            name: format!("random #{id}"),
            bytes: built.bytes,
            modules,
            imports: built.imports,
            steps,
        });
    }
    cases
}

#[test]
#[ignore = "needs NATIVE_JSC"]
fn imported_global_link_matrix_matches_the_native_engine() {
    let cases = global_matrix();
    assert_eq!(cases.len(), 96);
    compare("global matrix", &cases);
}

#[test]
#[ignore = "needs NATIVE_JSC"]
fn imported_memory_link_matrix_matches_the_native_engine() {
    let cases = memory_matrix();
    assert!(cases.len() >= 270);
    compare("memory matrix", &cases);
}

#[test]
#[ignore = "needs NATIVE_JSC"]
fn random_imported_globals_and_memories_match_the_native_engine() {
    let cases = random_cases(500, 0x9e37_79b9_7f4a_7c15);
    compare("random data imports", &cases);
}

/// The generator must reach the interesting outcomes, or the comparison
/// above proves less than it seems to.
#[test]
fn random_cases_cover_the_outcomes_that_matter() {
    let cases = random_cases(500, 0x9e37_79b9_7f4a_7c15);
    let mut linked = 0;
    let mut link_failures = 0;
    let mut segment_failures = 0;
    let mut start_traps = 0;
    let mut pokes = 0;
    let mut aliased_exports = 0;
    for case in &cases {
        let rust = observe(case).expect("rust refused a generated case");
        if rust.starts_with("I:ok") {
            linked += 1;
        }
        if rust.starts_with("I:LinkError") || rust.starts_with("I:TypeError") {
            link_failures += 1;
        }
        if rust.starts_with("I:RuntimeError:Invalid data segment") {
            segment_failures += 1;
        }
        if rust.starts_with("I:RuntimeError:") && !rust.contains("Invalid data segment") {
            start_traps += 1;
        }
        if rust.contains("C:n")
            && case
                .imports
                .iter()
                .any(|i| matches!(i.supply, Some(Supply::Poke { .. })))
        {
            pokes += 1;
        }
        if rust.contains(":=0") || rust.contains(":=1") {
            aliased_exports += 1;
        }
    }
    assert!(linked > 150, "linked {linked}");
    assert!(link_failures > 20, "link failures {link_failures}");
    assert!(segment_failures > 5, "segment failures {segment_failures}");
    assert!(start_traps > 3, "start traps {start_traps}");
    assert!(pokes > 5, "pokes {pokes}");
    assert!(aliased_exports > 50, "aliased exports {aliased_exports}");
}
