// SPDX-License-Identifier: BSD-3-Clause
//! `v128.const`, `drop` and `select` of vectors: validation, the interpreter, the JavaScript
//! interface and the compiled tiers. Every place a `v128` could leave a function body stays
//! refused.
//!
//! ```text
//! NATIVE_JSC=<path to jsc> WEBKIT_RELEASE=<release dir> \
//!     cargo test --test finish_09_simd_const -- --include-ignored
//! ```

use jsc_rs::compiler::{Script, compile};
use jsc_rs::interpreter::Error;
use jsc_rs::wasm_exec::{CallError, Instance, Trap, Value};
use jsc_rs::wasm_validate::{ErrorKind, ValidateError, validate};

/// The program and what the pinned native shell printed for it.
const CORPUS: &str = include_str!("finish_09_simd_const/corpus.js");
const GOLDEN: &str = include_str!("finish_09_simd_const/corpus.golden");

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

#[test]
fn the_javascript_interface_prints_what_the_native_shell_printed() {
    let mut out = Vec::new();
    script(CORPUS)
        .execute_value_with_output(100_000_000, |args| {
            let words: Vec<_> = args.iter().map(ToString::to_string).collect();
            out.push(words.join(" "));
        })
        .unwrap();
    assert_eq!(out, GOLDEN.lines().collect::<Vec<_>>());
}

#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_corpus() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    let release = std::env::var_os("WEBKIT_RELEASE").expect("set WEBKIT_RELEASE");
    let corpus = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/finish_09_simd_const/corpus.js"
    );
    let output = std::process::Command::new(native)
        .arg(corpus)
        .env(
            "LD_LIBRARY_PATH",
            std::path::Path::new(&release).join("lib"),
        )
        .output()
        .expect("run the native shell");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8_lossy(&output.stdout), GOLDEN);
}

fn leb(mut n: usize, out: &mut Vec<u8>) {
    loop {
        let byte = (n & 0x7f) as u8;
        n >>= 7;
        out.push(if n == 0 { byte } else { byte | 0x80 });
        if n == 0 {
            break;
        }
    }
}

fn section(id: u8, entries: &[Vec<u8>], out: &mut Vec<u8>) {
    let mut payload = Vec::new();
    leb(entries.len(), &mut payload);
    payload.extend(entries.concat());
    out.push(id);
    leb(payload.len(), out);
    out.extend(payload);
}

/// Functions of type `(i32) -> i32` with one `i32` local, each exported under its letter.
fn module(functions: &[(u8, Vec<u8>)]) -> Vec<u8> {
    let mut out = b"\0asm\x01\0\0\0".to_vec();
    section(1, &[vec![0x60, 1, 0x7f, 1, 0x7f]], &mut out);
    section(3, &vec![vec![0]; functions.len()], &mut out);
    let exports: Vec<_> = functions
        .iter()
        .enumerate()
        .map(|(index, (name, _))| vec![1, *name, 0, index as u8])
        .collect();
    section(7, &exports, &mut out);
    let bodies: Vec<_> = functions
        .iter()
        .map(|(_, code)| {
            let mut body = vec![1, 1, 0x7f];
            body.extend(code);
            let mut entry = Vec::new();
            leb(body.len(), &mut entry);
            entry.extend(body);
            entry
        })
        .collect();
    section(10, &bodies, &mut out);
    out
}

fn constant(byte: u8) -> Vec<u8> {
    let mut code = vec![0xfd, 0x0c];
    code.extend([byte; 16]);
    code
}

/// `local1 = callee(local1)` until it reaches the parameter.
fn call_loop(callee: u8) -> Vec<u8> {
    vec![
        0x03, 0x40, 0x20, 1, 0x10, callee, 0x22, 1, 0x20, 0, 0x48, 0x0d, 0, 0x0b, 0x20, 1, 0x0b,
    ]
}

/// Count `local1` up to the parameter.
const COUNT: [u8; 16] = [
    0x03, 0x40, 0x20, 1, 0x41, 1, 0x6a, 0x22, 1, 0x20, 0, 0x48, 0x0d, 0, 0x0b, 0x01,
];

fn programs() -> Vec<u8> {
    let increment = [0x20, 0, 0x41, 1, 0x6a, 0x0b];
    // `a`: a callee with a vector. `b`: the same callee without one.
    let vector_leaf = [constant(1), vec![0x1a], increment.to_vec()].concat();
    // `e`: vectors inside the loop body.
    let vector_loop = [
        vec![0x03, 0x40],
        constant(2),
        constant(3),
        vec![
            0x20, 1, 0x1b, 0x1a, 0x20, 1, 0x41, 1, 0x6a, 0x22, 1, 0x20, 0, 0x48, 0x0d, 0,
        ],
        vec![0x0b, 0x20, 1, 0x0b],
    ]
    .concat();
    // `f`: a loop of scalar code above a vector and a scalar that outlive it.
    let under = [
        vec![0x41, 0xe8, 7],
        constant(4),
        COUNT.to_vec(),
        vec![0x1a, 0x20, 1, 0x6a, 0x0b],
    ]
    .concat();
    module(&[
        (b'a', vector_leaf),
        (b'b', increment.to_vec()),
        (b'c', call_loop(0)),
        (b'd', call_loop(1)),
        (b'e', vector_loop),
        (b'f', under),
    ])
}

const CALLS: [(&str, i32, i32); 6] = [
    ("a", 41, 42),
    ("b", 41, 42),
    ("c", 500, 500),
    ("d", 500, 500),
    ("e", 500, 500),
    ("f", 500, 1500),
];

/// The result and fuel of every export, over enough rounds for a hot tier to take over.
fn run(instance: &mut Instance) -> Vec<u64> {
    let mut left = Vec::new();
    for _ in 0..8 {
        for (name, argument, result) in CALLS {
            assert_eq!(
                instance.call(name, &[Value::I32(argument)]),
                Ok(vec![Value::I32(result)]),
                "{name}"
            );
            left.push(instance.fuel_left());
        }
    }
    left
}

fn starved(instance: &mut Instance) {
    instance.set_fuel(20);
    for name in ["c", "e", "f"] {
        assert_eq!(
            instance.call(name, &[Value::I32(500)]),
            Err(CallError::Trap(Trap::OutOfFuel)),
            "{name}"
        );
    }
}

/// The exports that make a vector, by function index: `a`, `e` and `f`.
const VECTOR_FUNCTIONS: [u32; 3] = [0, 4, 5];

#[test]
fn compiled_tiers_decline_vector_functions_and_agree_with_the_interpreter() {
    let bytes = programs();
    let mut interpreter = Instance::new(&bytes).unwrap();
    let expected = run(&mut interpreter);
    starved(&mut interpreter);

    let mut compiled = Instance::new(&bytes).unwrap();
    let report = compiled.enable_b3();
    assert!(report.compiled_functions >= 1, "{report:?}");
    assert!(
        report.interpreted_functions >= VECTOR_FUNCTIONS.len(),
        "{report:?}"
    );
    assert_eq!(run(&mut compiled), expected);
    starved(&mut compiled);

    let mut hot = Instance::new(&bytes).unwrap();
    hot.enable_hot_b3(2);
    assert_eq!(run(&mut hot), expected);
    // The tier did take over the scalar callee, so declining the others is a choice it made.
    let scalar = hot.b3_profile(1).unwrap();
    assert!(scalar.entries > 0 && scalar.rejections == 0, "{scalar:?}");
    for index in VECTOR_FUNCTIONS {
        let profile = hot.b3_profile(index).unwrap();
        assert_eq!(profile.osr_entries, 0, "{index}: {profile:?}");
        assert!(profile.rejections > 0, "{index}: {profile:?}");
    }
    starved(&mut hot);
}

#[cfg(feature = "baseline-jit")]
#[test]
fn native_blocks_agree_with_the_interpreter() {
    let bytes = programs();
    let expected = run(&mut Instance::new(&bytes).unwrap());
    let mut native = Instance::new(&bytes).unwrap();
    native.enable_native_b3();
    assert_eq!(run(&mut native), expected);
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        let report = native.b3_report();
        assert!(report.native_entries > 0, "{report:?}");
    }
    starved(&mut native);
}

/// One function of type `() -> ()`.
fn body(locals: &[u8], code: &[u8]) -> Vec<u8> {
    let mut out = b"\0asm\x01\0\0\0\x01\x04\x01\x60\0\0\x03\x02\x01\0".to_vec();
    let body = [locals, code].concat();
    let mut entry = Vec::new();
    leb(body.len(), &mut entry);
    entry.extend(body);
    section(10, &[entry], &mut out);
    out
}

#[test]
fn what_is_not_implemented_is_refused_without_a_verdict() {
    let cases = [
        ("atomic fence", body(&[0], &[0xfe, 0x03, 0x00, 0x0b])),
        ("ref.i31", body(&[0], &[0x41, 0x00, 0xfb, 0x1c, 0x1a, 0x0b])),
    ];
    for (name, bytes) in cases {
        match validate(&bytes) {
            Err(ValidateError::Function(error)) => {
                assert_eq!(error.kind, ErrorKind::Unsupported, "{name}: {error}")
            }
            other => panic!("{name}: {other:?}"),
        }
        let list = bytes
            .iter()
            .map(u8::to_string)
            .collect::<Vec<_>>()
            .join(",");
        for call in ["WebAssembly.validate(b)", "new WebAssembly.Module(b)"] {
            let source = format!("var b = new Uint8Array([{list}]); {call}");
            let result = script(&source).execute_value(1_000_000);
            assert!(
                matches!(result, Err(Error::Unsupported { .. })),
                "{name}, {call}"
            );
        }
    }
}

/// Invalid uses of `v128` locals and block results: the locals, the code, the
/// kind of failure and the native shell's message.
const INVALID: [(&[u8], &[u8], ErrorKind, &str); 5] = [
    // `local.get 0; i32.eqz; drop`
    (
        &[1, 1, 0x7b],
        &[0x20, 0, 0x45, 0x1a, 0x0b],
        ErrorKind::Validation,
        "doesn't validate: I32Eqz value type mismatch",
    ),
    // `i32.const 0; local.set 0`
    (
        &[1, 1, 0x7b],
        &[0x41, 0, 0x21, 0, 0x0b],
        ErrorKind::Validation,
        "doesn't validate: set_local to type I32 expected V128",
    ),
    // `block (result v128) end; drop`
    (
        &[0],
        &[0x02, 0x7b, 0x0b, 0x1a, 0x0b],
        ErrorKind::Validation,
        "doesn't validate:  block with type: () -> [V128] returns: 1 but stack has: 0 values",
    ),
    // `block (result v128) i32.const 0 end; drop`
    (
        &[0],
        &[0x02, 0x7b, 0x41, 0, 0x0b, 0x1a, 0x0b],
        ErrorKind::Validation,
        "doesn't validate: control flow returns with unexpected type. I32 is not a V128",
    ),
    // `block (result v128)` and a `v128.const` cut after three bytes.
    (
        &[0],
        &[0x02, 0x7b, 0xfd, 0x0c, 1, 2, 3],
        ErrorKind::Parse,
        "doesn't parse at byte 5: can't parse 128-bit vector constant",
    ),
];

/// A program printing what script sees of `bytes`.
fn verdict_program(bytes: &[u8]) -> String {
    let list = bytes
        .iter()
        .map(u8::to_string)
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "var b = new Uint8Array([{list}]); print(WebAssembly.validate(b)); \
         try {{ new WebAssembly.Module(b); print('compiled') }} \
         catch (e) {{ print(e.constructor.name + ': ' + e.message.replace(/ \\(evaluating.*/, '')) }}"
    )
}

fn verdict(native: &str) -> [String; 2] {
    [
        "false".to_owned(),
        format!("CompileError: WebAssembly.Module {native}, in function at index 0"),
    ]
}

#[test]
fn invalid_vector_bytes_are_rejected_as_the_native_shell_rejects_them() {
    // The valid forms are accepted, so each rejection below is of its fault.
    let block = [vec![0x02, 0x7b], constant(0), vec![0x0b, 0x1a, 0x0b]].concat();
    for bytes in [body(&[1, 1, 0x7b], &[0x0b]), body(&[0], &block)] {
        assert_eq!(validate(&bytes).err(), None);
    }
    for (locals, code, kind, native) in INVALID {
        let bytes = body(locals, code);
        match validate(&bytes) {
            Err(ValidateError::Function(error)) => {
                assert_eq!(error.kind, kind, "{native}: {error}")
            }
            other => panic!("{native}: {other:?}"),
        }
        let mut out = Vec::new();
        script(&verdict_program(&bytes))
            .execute_value_with_output(1_000_000, |args| out.push(args[0].to_string()))
            .unwrap();
        assert_eq!(out, verdict(native));
    }
}

#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_rejects_the_invalid_vector_bytes_with_these_messages() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    let release = std::env::var_os("WEBKIT_RELEASE").expect("set WEBKIT_RELEASE");
    for (index, (locals, code, _, message)) in INVALID.into_iter().enumerate() {
        let file = std::env::temp_dir().join(format!(
            "jsc_rs_finish_09_simd_const_{}_{index}.js",
            std::process::id()
        ));
        std::fs::write(&file, verdict_program(&body(locals, code))).expect("write the program");
        let output = std::process::Command::new(&native)
            .arg(&file)
            .env(
                "LD_LIBRARY_PATH",
                std::path::Path::new(&release).join("lib"),
            )
            .output()
            .expect("run the native shell");
        std::fs::remove_file(&file).expect("remove the program");
        assert!(output.status.success(), "{output:?}");
        let printed = String::from_utf8_lossy(&output.stdout);
        assert_eq!(printed.lines().collect::<Vec<_>>(), verdict(message));
    }
}
