// SPDX-License-Identifier: BSD-3-Clause
//! Differential tests against the native `jsc` shell.
//!
//! These tests are `#[ignore]`d because they need an external engine build.
//! Set `NATIVE_JSC` to a `jsc` executable of the pinned WebKit revision and
//! run `cargo test -- --include-ignored`. Without `NATIVE_JSC`, or when it
//! does not name a file, the tests fail; nothing is skipped silently.
//! `WEBKIT_RELEASE`, when set, names the engine's build directory, whose `lib`
//! directory is put on the shell's library path. Every run of the shell has a
//! time limit.
//!
//! Each case is a module and a list of calls. The shell instantiates the
//! module with `WebAssembly.instantiate`, makes the calls in order on the one
//! instance, and then reads every exported memory (length and a checksum) and
//! global. This crate does the same, and the two descriptions of what was
//! observed must be identical text:
//!
//! * `I:ok` or `I:<class>:<message>` for the instantiation;
//! * `C:<results>` or `C:!<class>:<message>` for each call;
//! * `M:<name>:<length>:<checksum>` and `G:<name>:<value>` for the exports,
//!   in name order.
//!
//! Values are described as the JavaScript API shows them: a number as the
//! bits of its `f64` (`nan` for any NaN, whose payload JavaScript does not
//! preserve) or a `BigInt` in decimal.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use super::builder::{Code, F32, F64, I32, I64, Module, VOID};
use super::programs;
use super::*;

pub(super) const TIME_LIMIT: Duration = Duration::from_secs(120);

/// A module and the calls to make on it.
pub(super) struct Case {
    pub name: String,
    pub bytes: Vec<u8>,
    pub calls: Vec<(String, Vec<Value>)>,
}

pub(super) fn shell() -> PathBuf {
    let Some(path) = std::env::var_os("NATIVE_JSC") else {
        panic!("NATIVE_JSC must name a native jsc executable to run the differential tests");
    };
    let path = PathBuf::from(path);
    assert!(
        path.is_file(),
        "NATIVE_JSC does not name a file: {}",
        path.display()
    );
    path
}

pub(super) const SCRIPT: &str = r#"
var data = read(arguments[0], "binary");
var view = new DataView(data.buffer, data.byteOffset, data.byteLength);
var position = 0;
function u32() { var v = view.getUint32(position, true); position += 4; return v; }
function u8() { return view.getUint8(position++); }
function text(length) {
    var s = "";
    for (var i = 0; i < length; ++i) s += String.fromCharCode(view.getUint8(position++));
    return s;
}
var scratch = new DataView(new ArrayBuffer(8));
function describe(v) {
    if (v === undefined) return "u";
    if (typeof v === "bigint") return "b" + v.toString();
    if (typeof v === "number") {
        if (Number.isNaN(v)) return "nan";
        scratch.setFloat64(0, v);
        return "n" + scratch.getUint32(0).toString(16).padStart(8, "0")
            + scratch.getUint32(4).toString(16).padStart(8, "0");
    }
    if (v === null) return "null";
    if (typeof v === "function") return "f" + v.name;
    if (Array.isArray(v)) return "[" + v.map(describe).join(",") + "]";
    return "?" + typeof v;
}
function failure(e) {
    return e.constructor.name + ":" + String(e.message).replace(/ \(evaluating.*$/, "").replace(/\n/g, " ");
}
function FunctionReference(index) { this.index = index; }
// The exported function that is function `index`, or null for -1.
function resolve(instance, value) {
    if (!(value instanceof FunctionReference)) return value;
    if (value.index < 0) return null;
    for (var name of Object.keys(instance.exports)) {
        var f = instance.exports[name];
        if (typeof f === "function" && f.name === String(value.index)) return f;
    }
    throw new Error("no export is function " + value.index);
}
function readValue() {
    var tag = u8();
    var at = position;
    position += 8;
    switch (tag) {
    case 0: return view.getInt32(at, true);
    case 1: return view.getBigInt64(at, true);
    case 2: return view.getFloat32(at, true);
    case 4: return new FunctionReference(Number(view.getBigInt64(at, true)));
    case 5: {
        var handle = Number(view.getBigInt64(at, true));
        return handle < 0 ? null : handle;
    }
    default: return view.getFloat64(at, true);
    }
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
    var instance;
    try {
        instance = (await WebAssembly.instantiate(bytes)).instance;
    } catch (e) {
        return "I:" + failure(e);
    }
    var out = ["I:ok"];
    for (var [name, args] of calls) {
        try {
            out.push("C:" + describe(instance.exports[name](...args.map(a => resolve(instance, a)))));
        } catch (e) {
            out.push("C:!" + failure(e));
        }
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
        } else if (v instanceof WebAssembly.Table) {
            var entries = [];
            for (var k = 0; k < v.length; ++k) entries.push(describe(v.get(k)));
            out.push("T:" + name + ":" + v.length + ":" + entries.join(","));
        }
    }
    return out.join("|");
}
async function main() {
    var count = u32();
    for (var i = 0; i < count; ++i) print(await runCase());
}
main().catch(function (e) { print("FATAL " + e); });
"#;

pub(super) static RUN: AtomicU32 = AtomicU32::new(0);

pub(super) fn run_shell(shell: &Path, script: &Path, input: &Path) -> String {
    let mut command = Command::new(shell);
    command
        .arg(script)
        .arg("--")
        .arg(input)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(release) = std::env::var_os("WEBKIT_RELEASE") {
        let mut paths = vec![PathBuf::from(release).join("lib")];
        if let Some(existing) = std::env::var_os("LD_LIBRARY_PATH") {
            paths.extend(std::env::split_paths(&existing));
        }
        command.env("LD_LIBRARY_PATH", std::env::join_paths(paths).unwrap());
    }
    let mut child = command.spawn().expect("failed to start the native shell");
    let mut stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let out = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout.read_to_end(&mut bytes).ok();
        String::from_utf8_lossy(&bytes).into_owned()
    });
    let err = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stderr.read_to_end(&mut bytes).ok();
        String::from_utf8_lossy(&bytes).into_owned()
    });
    let deadline = Instant::now() + TIME_LIMIT;
    let status = loop {
        match child
            .try_wait()
            .expect("failed to wait for the native shell")
        {
            Some(status) => break status,
            None if Instant::now() >= deadline => {
                child.kill().ok();
                child.wait().ok();
                panic!("the native shell did not finish within {TIME_LIMIT:?}");
            }
            None => std::thread::sleep(Duration::from_millis(5)),
        }
    };
    let stdout = out.join().unwrap();
    let stderr = err.join().unwrap();
    assert!(
        status.success(),
        "native shell failed ({status})\nstderr: {stderr}"
    );
    stdout
}

fn encode(cases: &[Case]) -> Vec<u8> {
    let mut input = (cases.len() as u32).to_le_bytes().to_vec();
    for case in cases {
        encode_case(&mut input, case);
    }
    input
}

/// Appends one case: its module bytes and then its calls.
pub(super) fn encode_case(input: &mut Vec<u8>, case: &Case) {
    {
        input.extend((case.bytes.len() as u32).to_le_bytes());
        input.extend(&case.bytes);
        input.extend((case.calls.len() as u32).to_le_bytes());
        for (name, args) in &case.calls {
            input.extend((name.len() as u32).to_le_bytes());
            input.extend(name.as_bytes());
            input.extend((args.len() as u32).to_le_bytes());
            for arg in args {
                let (tag, bytes): (u8, [u8; 8]) = match *arg {
                    Value::I32(v) => (0, i64::from(v).to_le_bytes()),
                    Value::I64(v) => (1, v.to_le_bytes()),
                    Value::F32(v) => (2, u64::from(v.to_bits()).to_le_bytes()),
                    Value::F64(v) => (3, v.to_bits().to_le_bytes()),
                    // A function reference travels as its index, or -1.
                    Value::FuncRef(index) => (4, index.map_or(-1i64, i64::from).to_le_bytes()),
                    // An externref travels as a number, or -1 for null.
                    Value::ExternRef(handle) => (5, handle.map_or(-1i64, i64::from).to_le_bytes()),
                };
                input.push(tag);
                input.extend(bytes);
            }
        }
    }
}

/// What the native engine observed for each case, one line per case.
fn native_observations(cases: &[Case]) -> Vec<String> {
    let shell = shell();
    let directory = std::env::temp_dir().join(format!(
        "jsc-rs-wasm-exec-{}-{}",
        std::process::id(),
        RUN.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&directory).unwrap();
    let script = directory.join("run.js");
    std::fs::write(&script, SCRIPT).unwrap();
    let input = directory.join("cases.bin");
    std::fs::write(&input, encode(cases)).unwrap();
    let stdout = run_shell(&shell, &script, &input);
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

pub(super) fn describe(value: Value) -> String {
    let number = |x: f64| {
        if x.is_nan() {
            "nan".to_string()
        } else {
            format!("n{:016x}", x.to_bits())
        }
    };
    match value {
        Value::I32(v) => number(f64::from(v)),
        Value::I64(v) => format!("b{v}"),
        Value::F32(v) => number(f64::from(v)),
        Value::F64(v) => number(v),
        Value::FuncRef(None) => "null".to_string(),
        Value::FuncRef(Some(index)) => format!("f{index}"),
        Value::ExternRef(None) => "null".to_string(),
        Value::ExternRef(Some(handle)) => number(f64::from(handle)),
    }
}

pub(super) fn describe_results(values: &[Value]) -> String {
    match values {
        [] => "u".to_string(),
        [one] => describe(*one),
        many => format!(
            "[{}]",
            many.iter()
                .map(|v| describe(*v))
                .collect::<Vec<_>>()
                .join(",")
        ),
    }
}

pub(super) fn trap_text(trap: Trap) -> String {
    let class = if trap.is_range_error() {
        "RangeError"
    } else {
        "RuntimeError"
    };
    format!("{class}:{}", trap.message())
}

/// What this executor observes, in the same words.
fn observe(case: &Case) -> Result<String, InstantiateError> {
    let mut instance = match Instance::new(&case.bytes) {
        Ok(instance) => instance,
        Err(InstantiateError::Segment(message)) => {
            return Ok(format!("I:RuntimeError:{message}"));
        }
        Err(InstantiateError::Start(trap)) => return Ok(format!("I:{}", trap_text(trap))),
        Err(error) => return Err(error),
    };
    let mut parts = vec!["I:ok".to_string()];
    for (name, args) in &case.calls {
        parts.push(match instance.call(name, args) {
            Ok(results) => format!("C:{}", describe_results(&results)),
            Err(CallError::Trap(trap)) => format!("C:!{}", trap_text(trap)),
            Err(other) => format!("C:?{other}"),
        });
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
            ExternalKind::Table => {
                let size = instance.table_size(&name).unwrap_or(0);
                let shown: Vec<String> = (0..size)
                    .filter_map(|index| instance.table_get(&name, index))
                    .map(describe)
                    .collect();
                parts.push(format!("T:{name}:{size}:{}", shown.join(",")));
            }
            _ => {}
        }
    }
    Ok(parts.join("|"))
}

/// Compares every case with the engine and fails with the first differences.
/// Returns the number of calls compared.
pub(super) fn compare(label: &str, cases: &[Case]) -> usize {
    let native = native_observations(cases);
    let mut problems = Vec::new();
    let mut calls = 0;
    for (case, native) in cases.iter().zip(&native) {
        calls += case.calls.len();
        match observe(case) {
            Ok(rust) if rust == *native => {}
            Ok(rust) => {
                let rust: Vec<&str> = rust.split('|').collect();
                let theirs: Vec<&str> = native.split('|').collect();
                let first = rust
                    .iter()
                    .zip(&theirs)
                    .position(|(a, b)| a != b)
                    .unwrap_or(rust.len().min(theirs.len()));
                let call = first.checked_sub(1).and_then(|i| case.calls.get(i));
                problems.push(format!(
                    "{}: rust {:?} but native {:?} (after {:?})",
                    case.name,
                    rust.get(first),
                    theirs.get(first),
                    call
                ));
            }
            Err(error) => problems.push(format!("{}: rust refused it: {error}", case.name)),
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
            .take(12)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
    calls
}

#[test]
#[ignore = "needs NATIVE_JSC"]
fn programs_match_the_native_engine() {
    let cases: Vec<Case> = programs::all()
        .into_iter()
        .map(|program| Case {
            name: program.name.to_string(),
            bytes: program.bytes,
            calls: program
                .calls
                .into_iter()
                .map(|call| (call.name.to_string(), call.args))
                .collect(),
        })
        .collect();
    let calls = compare("programs", &cases);
    assert!(calls > 200);
}

// ----- numeric operators -----

/// The parameter types and the result type of a numeric opcode.
fn signature(op: u8) -> Option<(Vec<u8>, u8)> {
    let (params, result): (&[u8], u8) = match op {
        0x45 | 0x67..=0x69 | 0xc0 | 0xc1 => (&[I32], I32),
        0x46..=0x4f | 0x6a..=0x78 => (&[I32, I32], I32),
        0x50 | 0xa7 => (&[I64], I32),
        0x51..=0x5a => (&[I64, I64], I32),
        0x5b..=0x60 => (&[F32, F32], I32),
        0x61..=0x66 => (&[F64, F64], I32),
        0x79..=0x7b | 0xc2..=0xc4 => (&[I64], I64),
        0x7c..=0x8a => (&[I64, I64], I64),
        0x8b..=0x91 => (&[F32], F32),
        0xbe => (&[I32], F32),
        0x92..=0x98 => (&[F32, F32], F32),
        0x99..=0x9f => (&[F64], F64),
        0xbf => (&[I64], F64),
        0xa0..=0xa6 => (&[F64, F64], F64),
        0xa8 | 0xa9 | 0xbc => (&[F32], I32),
        0xaa | 0xab => (&[F64], I32),
        0xac | 0xad => (&[I32], I64),
        0xae | 0xaf => (&[F32], I64),
        0xb0 | 0xb1 | 0xbd => (&[F64], I64),
        0xb2 | 0xb3 => (&[I32], F32),
        0xb4 | 0xb5 => (&[I64], F32),
        0xb6 => (&[F64], F32),
        0xb7 | 0xb8 => (&[I32], F64),
        0xb9 | 0xba => (&[I64], F64),
        0xbb => (&[F32], F64),
        _ => return None,
    };
    Some((params.to_vec(), result))
}

fn i32_grid() -> Vec<Value> {
    [
        0,
        1,
        -1,
        2,
        3,
        7,
        31,
        32,
        33,
        -2,
        0x7f,
        0x80,
        0xffff,
        0x1234_5678,
        i32::MAX,
        i32::MIN,
        i32::MIN + 1,
        -100,
    ]
    .iter()
    .map(|&v| Value::I32(v))
    .collect()
}

fn i64_grid() -> Vec<Value> {
    [
        0,
        1,
        -1,
        2,
        63,
        64,
        65,
        -2,
        0x7f,
        0xff,
        0xffff_ffff,
        0x1_0000_0000,
        i64::from(i32::MIN),
        0x1234_5678_9abc_def0,
        i64::MAX,
        i64::MIN,
        i64::MIN + 1,
    ]
    .iter()
    .map(|&v| Value::I64(v))
    .collect()
}

fn f32_grid() -> Vec<Value> {
    [
        0.0,
        -0.0,
        1.0,
        -1.0,
        0.5,
        -0.5,
        1.5,
        2.5,
        -2.5,
        3.5,
        0.1,
        1e10,
        -1e10,
        2_147_483_648.0,
        -2_147_483_648.0,
        2_147_483_520.0,
        4_294_967_296.0,
        9.223_372e18,
        1.844_674_4e19,
        f32::MAX,
        f32::MIN_POSITIVE,
        1e-45,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NAN,
    ]
    .iter()
    .map(|&v| Value::F32(v))
    .collect()
}

fn f64_grid() -> Vec<Value> {
    [
        0.0,
        -0.0,
        1.0,
        -1.0,
        0.5,
        -0.5,
        1.5,
        2.5,
        -2.5,
        0.1,
        1e300,
        -1e300,
        2_147_483_647.5,
        2_147_483_648.0,
        -2_147_483_648.0,
        -2_147_483_649.0,
        4_294_967_295.9,
        4_294_967_296.0,
        9_223_372_036_854_775_808.0,
        -9_223_372_036_854_775_808.0,
        18_446_744_073_709_551_616.0,
        f64::MAX,
        5e-324,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NAN,
    ]
    .iter()
    .map(|&v| Value::F64(v))
    .collect()
}

fn grid(ty: u8) -> Vec<Value> {
    match ty {
        I32 => i32_grid(),
        I64 => i64_grid(),
        F32 => f32_grid(),
        _ => f64_grid(),
    }
}

/// One module per numeric instruction, called on a grid of interesting
/// arguments.
fn numeric_cases() -> Vec<Case> {
    let mut ops: Vec<(String, Vec<u8>, u8, Code)> = Vec::new();
    for op in 0x45..=0xc4u8 {
        if let Some((params, result)) = signature(op) {
            let mut code = Code::new();
            for index in 0..params.len() {
                code = code.get(index as u32);
            }
            ops.push((format!("op {op:#04x}"), params, result, code.op(op)));
        }
    }
    for which in 0..8u8 {
        let (param, result) = match which {
            0 | 1 => (F32, I32),
            2 | 3 => (F64, I32),
            4 | 5 => (F32, I64),
            _ => (F64, I64),
        };
        ops.push((
            format!("trunc_sat {which}"),
            vec![param],
            result,
            Code::new().get(0).trunc_sat(which),
        ));
    }
    ops.into_iter()
        .map(|(name, params, result, code)| {
            let mut m = Module::new();
            m.export_func("f", &params, &[result], &[], code);
            let mut calls = Vec::new();
            match params.as_slice() {
                [only] => {
                    for a in grid(*only) {
                        calls.push(("f".to_string(), vec![a]));
                    }
                }
                [left, right] => {
                    for a in grid(*left) {
                        for b in grid(*right) {
                            calls.push(("f".to_string(), vec![a, b]));
                        }
                    }
                }
                _ => {}
            }
            Case {
                name,
                bytes: m.build(),
                calls,
            }
        })
        .collect()
}

#[test]
#[ignore = "needs NATIVE_JSC"]
fn numeric_operators_match_the_native_engine() {
    let cases = numeric_cases();
    assert!(cases.len() > 130);
    let calls = compare("numeric operators", &cases);
    assert!(calls > 20_000);
}

// ----- random expressions -----

pub(super) struct Random(pub u64);

impl Random {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    pub fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound as u64) as usize
    }
}

struct Generator {
    random: Random,
    params: Vec<u8>,
    /// One local of each type, after the parameters, in the order i32, i64,
    /// f32, f64.
    ops: Vec<(u8, Vec<u8>, u8)>,
}

impl Generator {
    fn local_of(&self, ty: u8) -> u32 {
        let slot = [I32, I64, F32, F64]
            .iter()
            .position(|&t| t == ty)
            .unwrap_or(0);
        (self.params.len() + slot) as u32
    }

    fn constant(&mut self, ty: u8) -> Code {
        let grid = grid(ty);
        let value = grid[self.random.below(grid.len())];
        match value {
            Value::I32(v) => Code::new().i32(v),
            Value::I64(v) => Code::new().i64(v),
            Value::F32(v) => Code::new().f32(v),
            Value::F64(v) => Code::new().f64(v),
            Value::FuncRef(_) | Value::ExternRef(_) => Code::new(),
        }
    }

    fn expression(&mut self, ty: u8, depth: u32) -> Code {
        let choice = if depth == 0 {
            self.random.below(3)
        } else {
            3 + self.random.below(12)
        };
        match choice {
            0 => self.constant(ty),
            1 => {
                let matching: Vec<u32> = self
                    .params
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| **p == ty)
                    .map(|(i, _)| i as u32)
                    .collect();
                match matching.get(self.random.below(matching.len().max(1))) {
                    Some(&index) => Code::new().get(index),
                    None => self.constant(ty),
                }
            }
            2 => Code::new().get(self.local_of(ty)),
            3 => {
                // select
                let a = self.expression(ty, depth - 1);
                let b = self.expression(ty, depth - 1);
                let c = self.expression(I32, depth - 1);
                a.then(b).then(c).op(0x1b)
            }
            4 => {
                let cond = self.expression(I32, depth - 1);
                let a = self.expression(ty, depth - 1);
                let b = self.expression(ty, depth - 1);
                cond.if_(&[ty], a, Some(b))
            }
            5 => {
                // A block that may leave early with its first value.
                let a = self.expression(ty, depth - 1);
                let cond = self.expression(I32, depth - 1);
                let b = self.expression(ty, depth - 1);
                Code::new().block(&[ty], a.then(cond).br_if(0).op(0x1a).then(b))
            }
            6 => {
                let value = self.expression(ty, depth - 1);
                let local = self.local_of(ty);
                value.tee(local).op(0x1a).get(local)
            }
            _ => {
                let candidates: Vec<usize> = self
                    .ops
                    .iter()
                    .enumerate()
                    .filter(|(_, (_, _, result))| *result == ty)
                    .map(|(i, _)| i)
                    .collect();
                let (op, params, _) =
                    self.ops[candidates[self.random.below(candidates.len())]].clone();
                let mut code = Code::new();
                for param in params {
                    code = code.then(self.expression(param, depth - 1));
                }
                code.op(op)
            }
        }
    }
}

fn random_cases(count: usize, seed: u64) -> Vec<Case> {
    let mut ops = Vec::new();
    for op in 0x45..=0xc4u8 {
        if let Some((params, result)) = signature(op) {
            ops.push((op, params, result));
        }
    }
    let mut generator = Generator {
        random: Random(seed),
        params: Vec::new(),
        ops,
    };
    let types = [I32, I64, F32, F64];
    (0..count)
        .map(|index| {
            let params: Vec<u8> = (0..1 + generator.random.below(3))
                .map(|_| types[generator.random.below(4)])
                .collect();
            let result = types[generator.random.below(4)];
            generator.params = params.clone();
            let body = generator.expression(result, 4);
            let mut m = Module::new();
            m.export_func(
                "f",
                &params,
                &[result],
                &[(1, I32), (1, I64), (1, F32), (1, F64)],
                body,
            );
            let calls = (0..6)
                .map(|_| {
                    let args = params
                        .iter()
                        .map(|&ty| {
                            let grid = grid(ty);
                            grid[generator.random.below(grid.len())]
                        })
                        .collect();
                    ("f".to_string(), args)
                })
                .collect();
            Case {
                name: format!("random {index}"),
                bytes: m.build(),
                calls,
            }
        })
        .collect()
}

#[test]
#[ignore = "needs NATIVE_JSC"]
fn random_expressions_match_the_native_engine() {
    let cases = random_cases(1500, 0x9e37_79b9_7f4a_7c15);
    compare("random expressions", &cases);
}

// ----- instantiation failures -----

#[test]
#[ignore = "needs NATIVE_JSC"]
fn instantiation_failures_match_the_native_engine() {
    let mut cases = Vec::new();
    let mut add = |name: &str, m: Module| {
        cases.push(Case {
            name: name.to_string(),
            bytes: m.build(),
            calls: vec![("f".to_string(), vec![])],
        })
    };
    let nullary = |m: &mut Module| {
        m.export_func("f", &[], &[I32], &[], Code::new().i32(1));
    };

    let mut m = Module::new();
    nullary(&mut m);
    m.memory(1, None);
    m.data(65535, &[1, 2]);
    add("data segment past the end", m);

    let mut m = Module::new();
    nullary(&mut m);
    m.memory(1, None);
    m.data(65535, &[1]);
    add("data segment at the end", m);

    let mut m = Module::new();
    nullary(&mut m);
    m.memory(0, None);
    m.data(0, &[1]);
    add("data segment in an empty memory", m);

    let mut m = Module::new();
    nullary(&mut m);
    m.memory(1, None);
    m.data(0, &vec![1; 65537]);
    add("data segment larger than the memory", m);

    let mut m = Module::new();
    nullary(&mut m);
    m.memory(1, None);
    m.data(-1, &[]);
    add("empty data segment far out", m);

    let mut m = Module::new();
    nullary(&mut m);
    m.table(2, None);
    m.elements(0, 1, &[0, 0]);
    add("element segment past the end", m);

    let mut m = Module::new();
    nullary(&mut m);
    m.table(2, None);
    m.elements(0, 2, &[]);
    add("empty element segment at the end", m);

    let mut m = Module::new();
    nullary(&mut m);
    let ty = m.ty(&[], &[]);
    let start = m.func(ty, &[], Code::new().op(0x00));
    m.start(start);
    add("start function traps", m);

    let mut m = Module::new();
    nullary(&mut m);
    let ty = m.ty(&[], &[]);
    let start = m.func(ty, &[], Code::new().i32(1).i32(0).op(0x6d).op(0x1a));
    m.start(start);
    add("start function divides by zero", m);

    let mut m = Module::new();
    nullary(&mut m);
    let a = m.global(I32, false, Code::new().i32(40));
    let b = m.global(I64, true, Code::new().i64(-3));
    let c = m.global(I32, false, Code::new().global_get(a));
    m.export("a", 3, a);
    m.export("b", 3, b);
    m.export("c", 3, c);
    add("global initialiser reads an earlier global", m);

    compare("instantiation failures", &cases);
}

// ----- random memory access -----

/// Addresses and sizes around the end of a one page memory.
const EDGES: [i32; 12] = [
    0, 1, 3, 8, 65_520, 65_528, 65_532, 65_533, 65_535, 65_536, 65_537, -1,
];
const OFFSETS: [u32; 8] = [0, 1, 2, 3, 7, 65_535, 65_536, 0xffff_ffff];

fn address(random: &mut Random) -> Code {
    match random.below(4) {
        0 => Code::new().get(0),
        1 => Code::new().get(1),
        2 => Code::new().get(0).i32(random.below(9) as i32).op(0x6a),
        _ => Code::new().i32(EDGES[random.below(EDGES.len())]),
    }
}

/// A statement that leaves the operand stack as it found it.
fn memory_statement(random: &mut Random) -> Code {
    const LOADS: [(u8, u8); 14] = [
        (0x28, 0),
        (0x2c, 0),
        (0x2d, 0),
        (0x2e, 0),
        (0x2f, 0),
        (0x29, 1),
        (0x30, 1),
        (0x31, 1),
        (0x32, 1),
        (0x33, 1),
        (0x34, 1),
        (0x35, 1),
        (0x2a, 2),
        (0x2b, 3),
    ];
    const STORES: [(u8, u8); 9] = [
        (0x36, I32),
        (0x3a, I32),
        (0x3b, I32),
        (0x37, I64),
        (0x3c, I64),
        (0x3d, I64),
        (0x3e, I64),
        (0x38, F32),
        (0x39, F64),
    ];
    let offset = OFFSETS[random.below(OFFSETS.len())];
    match random.below(8) {
        0..=2 => {
            let (opcode, kind) = LOADS[random.below(LOADS.len())];
            let mut load = address(random).mem(opcode, 0, offset);
            load = match kind {
                1 => load.op(0xa7),
                2 => load.op(0xbc),
                3 => load.op(0xbd).op(0xa7),
                _ => load,
            };
            // acc = acc * 31 + loaded
            Code::new()
                .get(2)
                .i32(31)
                .op(0x6c)
                .then(load)
                .op(0x6a)
                .set(2)
        }
        3..=5 => {
            let (opcode, ty) = STORES[random.below(STORES.len())];
            let grid = grid(ty);
            let value = match grid[random.below(grid.len())] {
                Value::I32(v) => Code::new().i32(v),
                Value::I64(v) => Code::new().i64(v),
                Value::F32(v) => Code::new().f32(v),
                Value::F64(v) => Code::new().f64(v),
                Value::FuncRef(_) | Value::ExternRef(_) => Code::new(),
            };
            address(random).then(value).mem(opcode, 0, offset)
        }
        6 => {
            let count = Code::new().i32(EDGES[random.below(EDGES.len())]);
            let value = Code::new().i32(random.below(256) as i32);
            if random.below(2) == 0 {
                address(random).then(value).then(count).memory_fill()
            } else {
                address(random)
                    .then(address(random))
                    .then(count)
                    .memory_copy()
            }
        }
        _ => Code::new()
            .i32(random.below(2) as i32)
            .memory_grow()
            .op(0x1a),
    }
}

fn random_memory_cases(count: usize, seed: u64) -> Vec<Case> {
    let mut random = Random(seed);
    (0..count)
        .map(|index| {
            let mut body = Code::new();
            for _ in 0..2 + random.below(6) {
                body = body.then(memory_statement(&mut random));
            }
            body = body.get(2);
            let mut m = Module::new();
            m.memory(1, Some(3));
            m.export("mem", 2, 0);
            m.data(60_000, &[9, 8, 7, 6, 5, 4, 3, 2, 1]);
            m.export_func("f", &[I32, I32], &[I32], &[(1, I32)], body);
            let calls = (0..4)
                .map(|_| {
                    let args = (0..2)
                        .map(|_| Value::I32(EDGES[random.below(EDGES.len())]))
                        .collect();
                    ("f".to_string(), args)
                })
                .collect();
            Case {
                name: format!("random memory {index}"),
                bytes: m.build(),
                calls,
            }
        })
        .collect()
}

#[test]
#[ignore = "needs NATIVE_JSC"]
fn random_memory_access_matches_the_native_engine() {
    let cases = random_memory_cases(1500, 0x0123_4567_89ab_cdef);
    compare("random memory access", &cases);
}

// ----- random control flow -----

/// An enclosing label: the type a branch to it carries, and whether branches
/// may target it (a loop is only there to be counted in the depth).
#[derive(Clone, Copy)]
struct Label {
    result: Option<u8>,
    branchable: bool,
}

struct ControlGenerator {
    inner: Generator,
    labels: Vec<Label>,
    loops: u32,
}

fn block_type(result: Option<u8>) -> Vec<u8> {
    match result {
        Some(ty) => vec![ty],
        None => vec![0x40],
    }
}

impl ControlGenerator {
    fn below(&mut self, bound: usize) -> usize {
        self.inner.random.below(bound)
    }

    fn random_result(&mut self) -> Option<u8> {
        [None, Some(I32), Some(I64), Some(F32), Some(F64)][self.below(5)]
    }

    /// Values that a branch leaves behind: nothing, or a few of any type.
    fn junk(&mut self) -> (Code, usize) {
        let count = self.below(3);
        let mut code = Code::new();
        for _ in 0..count {
            let ty = [I32, I64, F32, F64][self.below(4)];
            code = code.then(self.inner.expression(ty, 1));
        }
        (code, count)
    }

    fn carried(&mut self, result: Option<u8>) -> Code {
        match result {
            Some(ty) => self.inner.expression(ty, 1),
            None => Code::new(),
        }
    }

    /// The depth of the branchable label at position `index`.
    fn depth_of(&self, index: usize) -> u32 {
        (self.labels.len() - 1 - index) as u32
    }

    fn pick_label(&mut self) -> Option<usize> {
        let candidates: Vec<usize> = self
            .labels
            .iter()
            .enumerate()
            .filter(|(_, label)| label.branchable)
            .map(|(index, _)| index)
            .collect();
        if candidates.is_empty() {
            None
        } else {
            Some(candidates[self.below(candidates.len())])
        }
    }

    /// Code that leaves exactly `result` on the stack (or nothing when it ends
    /// in an unconditional branch).
    fn body(&mut self, result: Option<u8>, depth: u32) -> Code {
        let mut code = Code::new();
        let mut dead = false;
        for _ in 0..1 + self.below(4) {
            let (statement, ends) = self.statement(depth);
            code = code.then(statement);
            if ends {
                dead = true;
                break;
            }
        }
        if !dead && let Some(ty) = result {
            code = code.then(self.inner.expression(ty, 1));
        }
        code
    }

    /// A statement that leaves the stack as it found it, and whether control
    /// can continue past it.
    fn statement(&mut self, depth: u32) -> (Code, bool) {
        match self.below(8) {
            0 | 1 => {
                let value = self.inner.expression(I32, 1);
                let local = self.inner.local_of(I32);
                (
                    Code::new()
                        .get(local)
                        .i32(7)
                        .op(0x6c)
                        .then(value)
                        .op(0x6a)
                        .set(local),
                    false,
                )
            }
            2 if depth > 0 => {
                let result = self.random_result();
                self.labels.push(Label {
                    result,
                    branchable: true,
                });
                let inner = self.body(result, depth - 1);
                self.labels.pop();
                let mut code = Code::new().block(&block_type(result), inner);
                if result.is_some() {
                    code = code.op(0x1a);
                }
                (code, false)
            }
            3 if depth > 0 => {
                let result = self.random_result();
                let condition = self.inner.expression(I32, 1);
                self.labels.push(Label {
                    result,
                    branchable: true,
                });
                let then = self.body(result, depth - 1);
                let otherwise = self.body(result, depth - 1);
                self.labels.pop();
                let mut code = condition.if_(&block_type(result), then, Some(otherwise));
                if result.is_some() {
                    code = code.op(0x1a);
                }
                (code, false)
            }
            4 if depth > 0 && self.loops < 2 => {
                // Runs its body three times: the counter is a local that only
                // this loop touches.
                let counter = (self.inner.params.len() + 4) as u32 + self.loops;
                self.loops += 1;
                self.labels.push(Label {
                    result: None,
                    branchable: false,
                });
                let inner = self.body(None, depth - 1);
                self.labels.pop();
                self.loops -= 1;
                let code = Code::new().i32(3).set(counter).loop_(
                    VOID,
                    inner.get(counter).i32(1).op(0x6b).tee(counter).br_if(0),
                );
                (code, false)
            }
            5 => match self.pick_label() {
                Some(index) => {
                    let label = self.labels[index];
                    let (junk, count) = self.junk();
                    let carried = self.carried(label.result);
                    let condition = self.inner.expression(I32, 1);
                    let mut code = junk
                        .then(carried)
                        .then(condition)
                        .br_if(self.depth_of(index));
                    if label.result.is_some() {
                        code = code.op(0x1a);
                    }
                    for _ in 0..count {
                        code = code.op(0x1a);
                    }
                    (code, false)
                }
                None => (Code::new(), false),
            },
            6 => match self.pick_label() {
                Some(index) => {
                    let (junk, _) = self.junk();
                    let carried = self.carried(self.labels[index].result);
                    (junk.then(carried).br(self.depth_of(index)), true)
                }
                None => (Code::new(), false),
            },
            _ => match self.pick_label() {
                Some(index) => {
                    let result = self.labels[index].result;
                    let same: Vec<usize> = (0..self.labels.len())
                        .filter(|&i| self.labels[i].branchable && self.labels[i].result == result)
                        .collect();
                    let mut targets = Vec::new();
                    for _ in 0..1 + self.below(3) {
                        let pick = same[self.below(same.len())];
                        targets.push(self.depth_of(pick));
                    }
                    let (junk, _) = self.junk();
                    let carried = self.carried(result);
                    let selector = self.inner.expression(I32, 1);
                    (
                        junk.then(carried)
                            .then(selector)
                            .br_table(&targets, self.depth_of(index)),
                        true,
                    )
                }
                None => (Code::new(), false),
            },
        }
    }
}

fn random_control_cases(count: usize, seed: u64) -> Vec<Case> {
    let mut ops = Vec::new();
    for op in 0x45..=0xc4u8 {
        if let Some((params, result)) = signature(op) {
            ops.push((op, params, result));
        }
    }
    let mut generator = ControlGenerator {
        inner: Generator {
            random: Random(seed),
            params: vec![I32, I32],
            ops,
        },
        labels: Vec::new(),
        loops: 0,
    };
    (0..count)
        .map(|index| {
            generator.labels = vec![Label {
                result: Some(I32),
                branchable: true,
            }];
            let body = generator.body(Some(I32), 3);
            let acc = generator.inner.local_of(I32);
            let body = body.get(acc).op(0x6a);
            let mut m = Module::new();
            m.export_func(
                "f",
                &[I32, I32],
                &[I32],
                &[(1, I32), (1, I64), (1, F32), (1, F64), (2, I32)],
                body,
            );
            let calls = (0..5)
                .map(|_| {
                    let args = (0..2)
                        .map(|_| {
                            let grid = i32_grid();
                            grid[generator.inner.random.below(grid.len())]
                        })
                        .collect();
                    ("f".to_string(), args)
                })
                .collect();
            Case {
                name: format!("random control {index}"),
                bytes: m.build(),
                calls,
            }
        })
        .collect()
}

#[test]
#[ignore = "needs NATIVE_JSC"]
fn random_control_flow_matches_the_native_engine() {
    let cases = random_control_cases(1500, 0x5851_f42d_4c95_7f2d);
    compare("random control flow", &cases);
}
