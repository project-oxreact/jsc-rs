// SPDX-License-Identifier: BSD-3-Clause
//! Differential tests against the native `jsc` shell.
//!
//! These tests are `#[ignore]`d because they need an external engine build.
//! Point the `NATIVE_JSC` environment variable at a `jsc` executable of the
//! pinned WebKit revision and run
//! `cargo test -- --include-ignored` (or `-- --ignored`). Running them without
//! `NATIVE_JSC` set, or with it pointing at something that is not a file, fails
//! the test; nothing is skipped silently.
//!
//! What is compared, for every module:
//!
//! * `WebAssembly.validate` against [`parse`]: a module reported malformed here
//!   must be invalid natively, and a module accepted here must be valid or fail
//!   only in a function body (which this parser never decodes). A module the
//!   engine rejects structurally but this parser accepts is a bug.
//! * For malformed modules, the offset and message of the engine's
//!   `CompileError` against [`Error::offset`] and [`Error::message`].
//!
//! Modules reported [`ErrorKind::Unsupported`] carry no claim and are only
//! counted.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

use super::tests::{Case, Expect, corpus, kitchen_sink, leb};
use super::*;

const BATCH: usize = 4000;

/// What the engine said about one module.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Native {
    Valid,
    /// A structural `CompileError`: `WebAssembly.Module doesn't parse at byte N: ...`.
    Structural {
        offset: usize,
        message: String,
    },
    /// A failure inside a function body, which this parser does not look at.
    Body(String),
    /// Anything else.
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
    var valid = WebAssembly.validate(bytes);
    if (valid) {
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
    if message.contains(", in function at index") {
        return Native::Body(message.to_string());
    }
    const PREFIX: &str = "WebAssembly.Module doesn't parse at byte ";
    if let Some(rest) = message.strip_prefix(PREFIX)
        && let Some((offset, text)) = rest.split_once(": ")
        && let Ok(offset) = offset.parse()
    {
        return Native::Structural {
            offset,
            message: text.to_string(),
        };
    }
    Native::Other(message.to_string())
}

static RUN: AtomicU32 = AtomicU32::new(0);

fn native_results(shell: &Path, modules: &[Vec<u8>]) -> Vec<Native> {
    let directory = std::env::temp_dir().join(format!(
        "jsc-rs-wasm-module-{}-{}",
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
        let output = Command::new(shell)
            .arg(&script)
            .arg("--")
            .arg(&input_path)
            .output()
            .expect("failed to run the native shell");
        let stdout = String::from_utf8_lossy(&output.stdout);
        let lines: Vec<&str> = stdout.lines().collect();
        assert!(
            output.status.success() && lines.len() == batch.len(),
            "native shell failed ({}), {} of {} results\nstderr: {}",
            output.status,
            lines.len(),
            batch.len(),
            String::from_utf8_lossy(&output.stderr)
        );
        results.extend(lines.into_iter().map(classify));
    }
    std::fs::remove_dir_all(&directory).ok();
    results
}

// --- The corpus ---------------------------------------------------------------

#[test]
#[ignore = "needs NATIVE_JSC"]
fn corpus_matches_the_native_engine() {
    let shell = shell();
    let cases = corpus();
    let modules: Vec<Vec<u8>> = cases.iter().map(|case| case.bytes.clone()).collect();
    let natives = native_results(&shell, &modules);
    let mut failures = Vec::new();
    for (case, native) in cases.iter().zip(&natives) {
        if let Some(failure) = check_corpus_case(case, native) {
            failures.push(format!("{}: {failure}", case.name));
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} corpus cases disagree with the engine:\n{}",
        failures.len(),
        cases.len(),
        failures.join("\n")
    );
}

fn check_corpus_case(case: &Case, native: &Native) -> Option<String> {
    let rust = parse(&case.bytes);
    match (&case.expect, &rust, native) {
        (Expect::Ok, Ok(_), Native::Valid) => None,
        (Expect::Unsupported, Err(error), Native::Valid)
            if error.kind == ErrorKind::Unsupported =>
        {
            None
        }
        (Expect::Malformed(_), Err(error), Native::Structural { offset, message })
            if error.kind == ErrorKind::Malformed
                && error.offset == *offset
                && same_message(&error.message, message) =>
        {
            None
        }
        _ => Some(format!(
            "expected {:?}; rust {:?}; native {native:?}",
            case.expect,
            rust.map(|_| "a module")
        )),
    }
}

#[test]
#[ignore = "needs NATIVE_JSC"]
fn kitchen_sink_is_valid_natively() {
    let shell = shell();
    let bytes = kitchen_sink();
    assert_eq!(
        native_results(&shell, std::slice::from_ref(&bytes)),
        [Native::Valid]
    );
    assert!(parse(&bytes).is_ok());
}

// --- Mutation testing ------------------------------------------------------------

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }

    fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound as u64) as usize
    }

    fn byte(&mut self) -> u8 {
        const INTERESTING: [u8; 14] = [
            0x00, 0x01, 0x02, 0x0b, 0x40, 0x60, 0x6f, 0x70, 0x7f, 0x80, 0x81, 0xfe, 0xff, 0x41,
        ];
        if self.below(3) == 0 {
            self.next() as u8
        } else {
            INTERESTING[self.below(INTERESTING.len())]
        }
    }
}

fn mutate_flat(rng: &mut Lcg, base: &[u8]) -> Vec<u8> {
    let mut bytes = base.to_vec();
    for _ in 0..1 + rng.below(3) {
        if bytes.is_empty() {
            break;
        }
        match rng.below(6) {
            0 | 1 => {
                let at = rng.below(bytes.len());
                bytes[at] = rng.byte();
            }
            2 => {
                let at = rng.below(bytes.len() + 1);
                bytes.insert(at, rng.byte());
            }
            3 => {
                let at = rng.below(bytes.len());
                bytes.remove(at);
            }
            4 => {
                let keep = rng.below(bytes.len() + 1);
                bytes.truncate(keep);
            }
            _ => {
                let from = rng.below(bytes.len());
                let to = (from + 1 + rng.below(8)).min(bytes.len());
                let chunk = bytes[from..to].to_vec();
                let at = rng.below(bytes.len() + 1);
                bytes.splice(at..at, chunk);
            }
        }
    }
    bytes
}

/// Mutates inside one section's payload and rewrites its size, so the damage
/// reaches the section's own checks instead of stopping at the framing.
fn mutate_section(rng: &mut Lcg, base: &[u8]) -> Vec<u8> {
    let Ok(module) = parse(base) else {
        return mutate_flat(rng, base);
    };
    let sections: Vec<&SectionInfo> = module
        .sections
        .iter()
        .filter(|section| section.section != Section::Code)
        .collect();
    if sections.is_empty() {
        return mutate_flat(rng, base);
    }
    let target = sections[rng.below(sections.len())];
    let mut payload = base[target.payload.clone()].to_vec();
    for _ in 0..1 + rng.below(2) {
        match (rng.below(5), payload.is_empty()) {
            (0 | 1, false) => {
                let at = rng.below(payload.len());
                payload[at] = rng.byte();
            }
            (2, _) => {
                let at = rng.below(payload.len() + 1);
                payload.insert(at, rng.byte());
            }
            (3, false) => {
                let at = rng.below(payload.len());
                payload.remove(at);
            }
            (_, false) => {
                let keep = rng.below(payload.len() + 1);
                payload.truncate(keep);
            }
            _ => payload.push(rng.byte()),
        }
    }
    let mut out = base[..target.offset + 1].to_vec();
    out.extend(leb(payload.len() as u32));
    out.extend(payload);
    out.extend_from_slice(&base[target.payload.end..]);
    out
}

#[derive(Default, Debug)]
struct Tally {
    total: usize,
    both_ok: usize,
    body_only: usize,
    malformed_agreeing: usize,
    malformed_message_differs: usize,
    unsupported: usize,
    unsupported_native_valid: usize,
}

/// The harness prints one result per line, so it turns newlines in the
/// engine's message (from names that contain one) into spaces.
fn same_message(rust: &str, native: &str) -> bool {
    rust.replace('\n', " ") == native
}

/// A module's bytes, shortened for a failure message.
fn hex(bytes: &[u8]) -> String {
    let shown: Vec<String> = bytes.iter().take(48).map(|b| format!("{b:02x}")).collect();
    let more = if bytes.len() > 48 { " .." } else { "" };
    format!("[{} bytes] {}{more}", bytes.len(), shown.join(" "))
}

fn check_mutant(bytes: &[u8], native: &Native, tally: &mut Tally, problems: &mut Vec<String>) {
    tally.total += 1;
    let rust = parse(bytes);
    match (&rust, native) {
        (Ok(_), Native::Valid) => tally.both_ok += 1,
        (Ok(_), Native::Body(_)) => tally.body_only += 1,
        (Ok(_), other) => problems.push(format!(
            "accepted a module the engine rejects: {other:?}\n  {}",
            hex(bytes)
        )),
        (Err(error), Native::Valid) if error.kind == ErrorKind::Malformed => {
            problems.push(format!(
                "rejected a valid module: {error}\n  {}",
                hex(bytes)
            ));
        }
        (Err(error), Native::Valid) => {
            debug_assert_eq!(error.kind, ErrorKind::Unsupported);
            tally.unsupported += 1;
            tally.unsupported_native_valid += 1;
        }
        (Err(error), _) if error.kind == ErrorKind::Unsupported => tally.unsupported += 1,
        // A constant expression that does not type-check.
        (Err(error), Native::Other(message))
            if error.kind == ErrorKind::Invalid && error.to_string() == *message =>
        {
            tally.malformed_agreeing += 1;
        }
        (Err(error), Native::Structural { offset, message }) => {
            if error.offset != *offset {
                problems.push(format!(
                    "offset {} vs engine {offset}: {} / {message}\n  {}",
                    hex(bytes),
                    error.offset,
                    error.message
                ));
            } else if same_message(&error.message, message) {
                tally.malformed_agreeing += 1;
            } else {
                tally.malformed_message_differs += 1;
                problems.push(format!(
                    "message differs at {offset}: {:?} vs engine {message:?}\n  {}",
                    hex(bytes),
                    error.message
                ));
            }
        }
        (Err(error), other @ (Native::Body(_) | Native::Other(_))) => problems.push(format!(
            "rejected ({error}) but the engine said {other:?}\n  {}",
            hex(bytes)
        )),
    }
}

fn run_mutants(seed: u64, count: usize) -> (Tally, Vec<String>) {
    let shell = shell();
    let mut bases: Vec<Vec<u8>> = vec![kitchen_sink()];
    bases.extend(
        corpus()
            .into_iter()
            .filter(|case| matches!(case.expect, Expect::Ok))
            .map(|case| case.bytes),
    );
    let mut rng = Lcg(seed);
    let mut mutants = Vec::with_capacity(count);
    for i in 0..count {
        // The kitchen sink exercises the most; give it half the budget.
        let base = if i % 2 == 0 {
            &bases[0]
        } else {
            &bases[rng.below(bases.len())]
        };
        mutants.push(if rng.below(3) == 0 {
            mutate_flat(&mut rng, base)
        } else {
            mutate_section(&mut rng, base)
        });
    }
    let natives = native_results(&shell, &mutants);
    let mut tally = Tally::default();
    let mut problems = Vec::new();
    for (bytes, native) in mutants.iter().zip(&natives) {
        check_mutant(bytes, native, &mut tally, &mut problems);
    }
    (tally, problems)
}

fn report(label: &str, tally: &Tally, problems: &[String]) {
    eprintln!("{label}: {tally:?}");
    assert!(
        problems.is_empty(),
        "{} problems out of {} mutants; first ones:\n{}",
        problems.len(),
        tally.total,
        problems
            .iter()
            .take(12)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

#[test]
#[ignore = "needs NATIVE_JSC"]
fn mutated_modules_match_the_native_engine() {
    let (tally, problems) = run_mutants(0x5eed_0001, 40_000);
    report("mutants", &tally, &problems);
    if tally.total > 0 {
        // Make sure the run exercised accepting and rejecting paths.
        assert!(tally.both_ok > 100, "{tally:?}");
        assert!(tally.malformed_agreeing > 1000, "{tally:?}");
    }
}

#[test]
#[ignore = "needs NATIVE_JSC"]
fn every_single_byte_substitution_matches_the_native_engine() {
    let shell = shell();
    let base = kitchen_sink();
    let mut mutants = Vec::new();
    for at in 0..base.len() {
        for value in [0x00, 0x01, 0x0b, 0x40, 0x6e, 0x7f, 0x80, 0xff] {
            if base[at] != value {
                let mut mutant = base.clone();
                mutant[at] = value;
                mutants.push(mutant);
            }
        }
    }
    for len in 0..base.len() {
        mutants.push(base[..len].to_vec());
    }
    let natives = native_results(&shell, &mutants);
    let mut tally = Tally::default();
    let mut problems = Vec::new();
    for (bytes, native) in mutants.iter().zip(&natives) {
        check_mutant(bytes, native, &mut tally, &mut problems);
    }
    report("single byte", &tally, &problems);
}
