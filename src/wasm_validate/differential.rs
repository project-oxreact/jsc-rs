// SPDX-License-Identifier: BSD-3-Clause
//! Differential tests against the native `jsc` shell.
//!
//! These tests are `#[ignore]`d because they need an external engine build.
//! Set `NATIVE_JSC` to a `jsc` executable of the pinned WebKit revision and
//! run `cargo test -- --include-ignored` (or `-- --ignored`). Without
//! `NATIVE_JSC`, or when it does not name a file, the tests fail; nothing is
//! skipped silently. `WEBKIT_RELEASE`, when set, names the engine's build
//! directory, whose `lib` directory is put on the shell's library path.
//! Every run of the shell has a time limit.
//!
//! For each module, [`validate_bodies`] is compared with
//! `WebAssembly.validate` and the text of the `CompileError` the engine
//! throws:
//!
//! * accepted here means valid there;
//! * a parse failure here is the same parse failure there: same offset, same
//!   message, same function;
//! * a validation failure here is the same validation failure there;
//! * [`ErrorKind::Unsupported`] makes no claim and is only counted.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use super::tests::{Case, Expect, T_VOID, corpus, fixture};
use super::*;
use crate::wasm_module::parse;

const BATCH: usize = 4000;

/// How long the shell may take for one batch.
const TIME_LIMIT: Duration = Duration::from_secs(120);

/// What the engine said about one module.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Native {
    Valid,
    Parse {
        offset: usize,
        message: String,
        function: usize,
    },
    Validate {
        message: String,
        function: usize,
    },
    /// Anything else, such as a structural failure.
    Other(String),
}

/// The native shell named by `NATIVE_JSC`. Panics, so that the calling test
/// fails, when the variable is unset or does not name a file.
fn shell() -> PathBuf {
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

const SCRIPT: &str = r#"
var data = read(arguments[0], "binary");
var view = new DataView(data.buffer, data.byteOffset, data.byteLength);
var offset = 0;
var count = view.getUint32(offset, true);
offset += 4;
for (var i = 0; i < count; ++i) {
    var length = view.getUint32(offset, true);
    offset += 4;
    var bytes = new Uint8Array(data.buffer, data.byteOffset + offset, length);
    offset += length;
    if (WebAssembly.validate(bytes)) {
        print("V");
        continue;
    }
    var message = "no error";
    try {
        new WebAssembly.Module(bytes);
    } catch (e) {
        message = e.message.replace(/ \(evaluating.*$/, "").replace(/\n/g, " ");
    }
    print("E" + message);
}
"#;

fn classify(line: &str) -> Native {
    if line == "V" {
        return Native::Valid;
    }
    let message = line.strip_prefix('E').unwrap_or(line);
    const SUFFIX: &str = ", in function at index ";
    if let Some((text, function)) = message.rsplit_once(SUFFIX)
        && let Ok(function) = function.parse()
    {
        if let Some(rest) = text.strip_prefix("WebAssembly.Module doesn't parse at byte ")
            && let Some((offset, text)) = rest.split_once(": ")
            && let Ok(offset) = offset.parse()
        {
            return Native::Parse {
                offset,
                message: text.to_string(),
                function,
            };
        }
        if let Some(text) = text.strip_prefix("WebAssembly.Module doesn't validate: ") {
            return Native::Validate {
                message: text.to_string(),
                function,
            };
        }
    }
    Native::Other(message.to_string())
}

static RUN: AtomicU32 = AtomicU32::new(0);

/// Runs the shell on `input` with the time limit and returns its standard
/// output, panicking on failure or when the limit passes.
fn run_shell(shell: &Path, script: &Path, input: &Path) -> String {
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
        let mut text = String::new();
        let mut bytes = Vec::new();
        stdout.read_to_end(&mut bytes).ok();
        text.push_str(&String::from_utf8_lossy(&bytes));
        text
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

fn native_results(shell: &Path, modules: &[Vec<u8>]) -> Vec<Native> {
    let directory = std::env::temp_dir().join(format!(
        "jsc-rs-wasm-validate-{}-{}",
        std::process::id(),
        RUN.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&directory).unwrap();
    let script = directory.join("run.js");
    std::fs::write(&script, SCRIPT).unwrap();
    let mut results = Vec::with_capacity(modules.len());
    for batch in modules.chunks(BATCH) {
        let mut input = (batch.len() as u32).to_le_bytes().to_vec();
        for module in batch {
            input.extend((module.len() as u32).to_le_bytes());
            input.extend(module);
        }
        let input_path = directory.join("modules.bin");
        std::fs::write(&input_path, &input).unwrap();
        let stdout = run_shell(shell, &script, &input_path);
        let lines: Vec<&str> = stdout.lines().collect();
        assert_eq!(
            lines.len(),
            batch.len(),
            "the shell printed a wrong number of results"
        );
        results.extend(lines.into_iter().map(classify));
    }
    std::fs::remove_dir_all(&directory).ok();
    results
}

/// What this crate says about a module.
fn rust_result(bytes: &[u8]) -> Result<(), Error> {
    let module = parse(bytes).expect("the fixture's structure must parse");
    validate_bodies(&module, bytes)
}

#[derive(Debug, Default)]
struct Tally {
    total: usize,
    both_valid: usize,
    same_parse_failure: usize,
    same_validation_failure: usize,
    unsupported: usize,
    unsupported_native_valid: usize,
    native_out_of_memory: usize,
}

/// The bounded native wrapper caps data at 2 GiB, so the engine can fail to
/// reserve a huge `br_table` before it reads a target. Unbounded, it reports the
/// target error this crate does. Counted apart, never as agreement.
fn reservation_failed(native: &str, ours: &str) -> bool {
    native.starts_with("can't allocate memory for ")
        && native.ends_with(" br_table targets")
        && ours.contains("br_table")
}

/// Whether this crate's message is the engine's.
///
/// One difference is known and accepted. The engine types an element segment
/// written as a list of function indices as a non-null function reference and
/// prints `(ref func)` for it in `table.init`'s type mismatch message; the
/// parsed module does not record how a segment was written, so this crate
/// prints the nullable `(ref null func)`. The verdict is the same.
fn same_message(rust: &str, native: &str) -> bool {
    rust == native
        || (rust.contains("and element's type \"(ref null func)\"")
            && rust.replace(
                "element's type \"(ref null func)\"",
                "element's type \"(ref func)\"",
            ) == native)
}

/// Compares one module. Returns a description when the two disagree.
fn compare(rust: &Result<(), Error>, native: &Native, tally: &mut Tally) -> Option<String> {
    tally.total += 1;
    match (rust, native) {
        (Ok(()), Native::Valid) => tally.both_valid += 1,
        (Err(error), _) if error.kind == ErrorKind::Unsupported => {
            tally.unsupported += 1;
            if *native == Native::Valid {
                tally.unsupported_native_valid += 1;
            }
        }
        (
            Err(error),
            Native::Parse {
                offset,
                message,
                function,
            },
        ) if error.kind == ErrorKind::Parse
            && error.offset == *offset
            && same_message(&error.message, message)
            && error.function == *function =>
        {
            tally.same_parse_failure += 1;
        }
        (Err(error), Native::Validate { message, function })
            if error.kind == ErrorKind::Validation
                && same_message(&error.message, message)
                && error.function == *function =>
        {
            tally.same_validation_failure += 1;
        }
        (
            Err(error),
            Native::Parse {
                message, function, ..
            },
        ) if error.kind == ErrorKind::Parse
            && error.function == *function
            && reservation_failed(message, &error.message) =>
        {
            tally.native_out_of_memory += 1;
        }
        _ => return Some(format!("rust {rust:?}; native {native:?}")),
    }
    None
}

fn hex(bytes: &[u8]) -> String {
    let shown: Vec<String> = bytes.iter().take(40).map(|b| format!("{b:02x}")).collect();
    let more = if bytes.len() > 40 { " .." } else { "" };
    format!("{}{more}", shown.join(" "))
}

/// Compares many modules, each given by the bytes of its function under test
/// (locals and code), and panics with the first few disagreements.
fn check_bodies(label: &str, ty_and_bodies: &[(u8, Vec<u8>)]) -> Tally {
    let shell = shell();
    let modules: Vec<Vec<u8>> = ty_and_bodies
        .iter()
        .map(|(ty, body)| fixture(*ty, body, &[]))
        .collect();
    let native = native_results(&shell, &modules);
    let mut tally = Tally::default();
    let mut problems = Vec::new();
    for (index, module) in modules.iter().enumerate() {
        let rust = rust_result(module);
        if let Some(problem) = compare(&rust, &native[index], &mut tally) {
            problems.push(format!(
                "{problem}\n  body: {}",
                hex(&ty_and_bodies[index].1)
            ));
        }
    }
    eprintln!("{label}: {tally:?}");
    assert!(
        problems.is_empty(),
        "{} problems out of {} modules; one of each kind:\n{}",
        problems.len(),
        modules.len(),
        distinct(&problems)
    );
    tally
}

/// One problem of each shape, where the shape is the text with its numbers
/// removed, so that a thousand copies of one failure take one line.
fn distinct(problems: &[String]) -> String {
    let mut seen = std::collections::HashSet::new();
    let mut shown = Vec::new();
    for problem in problems {
        let shape: String = problem
            .lines()
            .next()
            .unwrap_or("")
            .chars()
            .filter(|c| !c.is_ascii_digit())
            .collect();
        if seen.insert(shape) && shown.len() < 25 {
            shown.push(problem.as_str());
        }
    }
    shown.join("\n")
}

fn case_body(case: &Case) -> Vec<u8> {
    [case.locals.clone(), case.code.clone()].concat()
}

#[test]
#[ignore = "needs NATIVE_JSC"]
fn corpus_matches_the_native_engine() {
    let shell = shell();
    let cases = corpus();
    let modules: Vec<Vec<u8>> = cases.iter().map(Case::module).collect();
    let native = native_results(&shell, &modules);
    let mut tally = Tally::default();
    let mut problems = Vec::new();
    for (index, case) in cases.iter().enumerate() {
        let rust = rust_result(&modules[index]);
        if let Some(problem) = compare(&rust, &native[index], &mut tally) {
            problems.push(format!("{}: {problem}", case.name));
        }
        // The pinned expectation must also agree with the engine.
        let pinned = match (&case.expect, &native[index]) {
            (Expect::Ok, Native::Valid) | (Expect::Unsupported, _) => true,
            (
                Expect::Parse(offset, message),
                Native::Parse {
                    offset: native_offset,
                    message: native_message,
                    ..
                },
            ) => {
                offset == native_offset && message == native_message
                    || reservation_failed(native_message, message)
            }
            (
                Expect::Invalid(message),
                Native::Validate {
                    message: native, ..
                },
            ) => message == native,
            _ => false,
        };
        if !pinned {
            problems.push(format!(
                "{}: expectation {:?} differs from native {:?}",
                case.name, case.expect, native[index]
            ));
        }
    }
    eprintln!("corpus: {tally:?}");
    assert!(
        problems.is_empty(),
        "{} problems out of {} cases:\n{}",
        problems.len(),
        cases.len(),
        problems.join("\n")
    );
}

#[test]
#[ignore = "needs NATIVE_JSC"]
fn single_byte_substitutions_match_the_native_engine() {
    let mut modules = Vec::new();
    for case in corpus() {
        let body = case_body(&case);
        for position in 0..body.len() {
            for replacement in [0x00, 0x01, 0x0b, 0x20, 0x41, 0x7f, 0xd2, 0xfc] {
                let mut mutated = body.clone();
                mutated[position] = replacement;
                modules.push((case.ty, mutated));
            }
        }
    }
    let tally = check_bodies("substitutions", &modules);
    assert!(tally.same_parse_failure > 1000 && tally.same_validation_failure > 1000);
}

/// A deterministic generator, so that a failure can be reproduced.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound as u64) as usize
    }
}

#[test]
#[ignore = "needs NATIVE_JSC"]
fn random_mutations_match_the_native_engine() {
    let cases = corpus();
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    let mut modules = Vec::new();
    for _ in 0..30_000 {
        let case = &cases[random.below(cases.len())];
        let mut body = case_body(case);
        for _ in 0..1 + random.below(3) {
            let at = random.below(body.len() + 1);
            match random.below(4) {
                0 if at < body.len() => body[at] = random.next() as u8,
                1 => body.insert(at, random.next() as u8),
                2 if at < body.len() => {
                    body.remove(at);
                }
                _ if !body.is_empty() => {
                    // Splice in a few bytes of another case.
                    let other = case_body(&cases[random.below(cases.len())]);
                    let from = random.below(other.len().max(1));
                    let to = (from + 1 + random.below(4)).min(other.len());
                    let chunk = other[from..to].to_vec();
                    let at = at.min(body.len());
                    body.splice(at..at, chunk);
                }
                _ => {}
            }
        }
        modules.push((case.ty, body));
    }
    let tally = check_bodies("random mutations", &modules);
    assert!(tally.both_valid > 1000);
}

#[test]
#[ignore = "needs NATIVE_JSC"]
fn the_first_failing_function_is_the_one_the_engine_reports() {
    let shell = shell();
    let mut modules = Vec::new();
    for helper in 1..=4 {
        for replacement in [0x01u8, 0x06, 0x6a] {
            let mut bytes = fixture(T_VOID, &[0], &[0x6a, 0x0b]);
            let module = parse(&bytes).unwrap();
            let range = module.function_bodies[helper].clone();
            bytes[range.end - 1] = replacement;
            modules.push(bytes);
        }
    }
    let native = native_results(&shell, &modules);
    for (bytes, native) in modules.iter().zip(&native) {
        let rust = rust_result(bytes);
        let mut tally = Tally::default();
        if let Some(problem) = compare(&rust, native, &mut tally) {
            panic!("{problem}");
        }
    }
}
