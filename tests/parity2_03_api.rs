// SPDX-License-Identifier: BSD-3-Clause
//! Behavioral C clients for every exported signature. Each client is built
//! once against the pinned native library and once against this one, and must
//! print the same lines, apart from the differences listed in `KNOWN`. The
//! dynamic linker's record of what the clients called must cover every export.
//!
//! Needs `WEBKIT_RELEASE`, a C compiler, `nm`, `readelf` and `timeout`. Dates built from
//! components need local time, so the clients run with `system-icu`:
//! `cargo test --features system-icu --test parity2_03_api -- --include-ignored`.
// The signature table mirrors C argument lists.
#![allow(clippy::type_complexity, non_snake_case)]

use jsc_rs::api_string::*;
use jsc_rs::embedding::*;
use std::collections::BTreeSet;
use std::ffi::{c_char, c_int};
use std::path::{Path, PathBuf};
use std::process::Command;

macro_rules! signatures {
    ($($name:ident: fn($($argument:ty),*) $(-> $result:ty)?;)*) => {
        const PRIVATE: &[&str] = &[$(stringify!($name)),*];
        $(const _: unsafe extern "C" fn($($argument),*) $(-> $result)? = $name;)*
    };
}

// The exports which only the pinned private headers declare. The public ones
// are checked against their signatures by finish_03_linkage.
signatures! {
    JSGlobalContextGetRemoteInspectionEnabled: fn(JSGlobalContextRef) -> bool;
    JSGlobalContextSetRemoteInspectionEnabled: fn(JSGlobalContextRef, bool);
    JSObjectSetPrivateProperty: fn(JSContextRef, JSObjectRef, JSStringRef, JSValueRef) -> bool;
    JSObjectGetPrivateProperty: fn(JSContextRef, JSObjectRef, JSStringRef) -> JSValueRef;
    JSObjectDeletePrivateProperty: fn(JSContextRef, JSObjectRef, JSStringRef) -> bool;
    JSObjectGetGlobalContext: fn(JSObjectRef) -> JSGlobalContextRef;
    JSScriptCreateReferencingImmortalASCIIText: fn(JSContextGroupRef, JSStringRef, c_int, *const c_char, usize, *mut JSStringRef, *mut c_int) -> JSScriptRef;
    JSScriptCreateFromString: fn(JSContextGroupRef, JSStringRef, c_int, JSStringRef, *mut JSStringRef, *mut c_int) -> JSScriptRef;
    JSScriptRetain: fn(JSScriptRef);
    JSScriptRelease: fn(JSScriptRef);
    JSScriptEvaluate: fn(JSContextRef, JSScriptRef, JSValueRef, *mut JSValueRef) -> JSValueRef;
    JSStringCreateWithCharactersNoCopy: fn(*const u16, usize) -> JSStringRef;
}

/// Each client and the fewest lines it may print.
const CLIENTS: &[(&str, usize)] = &[
    ("contexts", 409),
    ("functions", 406),
    ("nullctx", 76),
    ("objects", 1447),
    ("strings", 174),
    ("typed", 333),
    ("values", 725),
];

/// Open differences: the client, how many lines differ, and the fragments
/// which tell the two sides apart. A line may differ only if, with each
/// fragment replaced, it reads as the reference's. Every one must still occur.
struct Known {
    client: &'static str,
    lines: usize,
    native: &'static str,
    ours: &'static str,
}

const KNOWN: &[Known] = &[
    // Parser message text (owner: the parser).
    Known {
        client: "contexts",
        lines: 4,
        native: "new.target is only valid inside functions or static blocks.",
        ours: "invalid new.target",
    },
    Known {
        client: "contexts",
        lines: 4,
        native: "Attempted to redefine __proto__ property.",
        ours: "duplicate prototype setter",
    },
    Known {
        client: "functions",
        lines: 1,
        native: "identifier 'body'. Expected an opening '(' before a function's parameter list.",
        ours: "identifier 'body'",
    },
    Known {
        client: "functions",
        lines: 1,
        native: "Cannot use the keyword 'class' as a function name.",
        ours: "Function statements must have a name.",
    },
    // One realm cannot hold another's object (owner: the context layer).
    Known {
        client: "contexts",
        lines: 1,
        native: "across: a,false,undefined",
        ours: "across: [null]",
    },
];

/// The key order of an `arguments` object which gained properties (owner: the
/// interpreter): the reference materializes `callee` last.
const CALLEE: &str = ";callee:undefined:falsefalsefunction";
const CALLEE_LINES: usize = 9;

fn native() -> PathBuf {
    PathBuf::from(std::env::var_os("WEBKIT_RELEASE").expect("set WEBKIT_RELEASE"))
}

/// Cargo builds the cdylib next to the test, under deps or one level up.
fn rust_library() -> PathBuf {
    let test = std::env::current_exe().unwrap();
    let deps = test.parent().unwrap();
    [Some(deps), deps.parent()]
        .into_iter()
        .flatten()
        .find(|directory| directory.join("libjsc_rs.so").is_file())
        .expect("build the cdylib first")
        .to_owned()
}

fn temporary(name: &str) -> PathBuf {
    Path::new(env!("CARGO_TARGET_TMPDIR")).join(name)
}

fn build(client: &str, directory: &Path, library: &str, tag: &str) -> PathBuf {
    // Tests run side by side, so no two may write the same file.
    let binary = temporary(&format!("api-{tag}-{client}-{library}"));
    let include = native().join("JavaScriptCore");
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/parity2_03/api")
        .join(format!("{client}.c"));
    let compiled = Command::new("timeout")
        .args(["60s", "cc", "-std=c11", "-Wall", "-Wextra", "-Werror"])
        .args(["-Wno-unused-parameter", "-I"])
        .arg(include.join("Headers"))
        .arg("-I")
        .arg(include.join("PrivateHeaders"))
        .arg(source)
        .arg("-L")
        .arg(directory)
        .arg(format!("-l{library}"))
        // Bind each function when first called, so that the linker records
        // calls rather than references.
        .args(["-lm", "-Wl,-z,lazy", "-o"])
        .arg(&binary)
        .status()
        .unwrap();
    assert!(compiled.success(), "{client}: {compiled}");
    binary
}

fn run(binary: &Path, directory: &Path, bindings: Option<&Path>) -> String {
    let mut command = Command::new("timeout");
    command
        .arg("300s")
        .arg("env")
        .arg(format!("LD_LIBRARY_PATH={}", directory.display()))
        .arg("TZ=UTC");
    if let Some(prefix) = bindings {
        command
            .arg("LD_DEBUG=bindings")
            .arg(format!("LD_DEBUG_OUTPUT={}", prefix.display()));
    }
    let output = command.arg(binary).output().unwrap();
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{}: {} {}",
        binary.display(),
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

/// The names the linker bound between `binary` and this library.
fn bound(binary: &Path, prefix: &Path) -> BTreeSet<String> {
    let directory = prefix.parent().unwrap();
    let stem = format!("{}.", prefix.file_name().unwrap().to_string_lossy());
    let binary = binary.to_string_lossy().into_owned();
    let mut names = BTreeSet::new();
    for entry in std::fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        if !path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with(&stem)
        {
            continue;
        }
        for line in String::from_utf8_lossy(&std::fs::read(&path).unwrap()).lines() {
            if line.contains(&binary)
                && line.contains("libjsc_rs.so")
                && let Some((_, symbol)) = line.split_once("symbol `")
                && let Some((name, _)) = symbol.split_once('\'')
            {
                names.insert(name.to_owned());
            }
        }
        std::fs::remove_file(path).unwrap();
    }
    names
}

fn exports(directory: &Path) -> BTreeSet<String> {
    let output = Command::new("timeout")
        .args(["30s", "nm", "-D", "--defined-only"])
        .arg(directory.join("libjsc_rs.so"))
        .output()
        .unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .filter_map(|line| line.split_whitespace().nth(2))
        .map(str::to_owned)
        .collect()
}

/// The library claims no other library's name and loads no other engine.
fn identity(directory: &Path) {
    let output = Command::new("timeout")
        .args(["30s", "readelf", "-d"])
        .arg(directory.join("libjsc_rs.so"))
        .env("LC_ALL", "C")
        .output()
        .unwrap();
    assert!(output.status.success());
    let dynamic = String::from_utf8(output.stdout).unwrap();
    for line in dynamic.lines() {
        if line.contains("(SONAME)") {
            assert!(line.contains("[libjsc_rs.so]"), "{line}");
        }
        assert!(!line.contains("JavaScriptCore"), "{line}");
    }
    assert!(dynamic.contains("(NEEDED)"), "{dynamic}");
}

/// A client built against the reference runs unchanged on this library under
/// the reference's file name: its dynamic section asks for nothing else.
fn substitute(client: &str, reference: &Path, ours: &Path, expected: &str) {
    let directory = temporary("api-substitute");
    std::fs::create_dir_all(&directory).unwrap();
    // Overwrite our own named copy: nothing else lives in this directory.
    std::fs::copy(
        ours.join("libjsc_rs.so"),
        directory.join("libJavaScriptCore.so.1"),
    )
    .unwrap();
    let actual = run(reference, &directory, None);
    assert_eq!(
        actual, expected,
        "{client}: reference client on our library"
    );
}

/// Check the outputs line for line, allowing only the listed differences.
fn compare(client: &str, reference: &str, actual: &str) {
    let mut used = vec![0; KNOWN.len()];
    let mut reordered = 0;
    for (index, (native, ours)) in reference.lines().zip(actual.lines()).enumerate() {
        if native == ours {
            continue;
        }
        let listed = KNOWN.iter().position(|known| {
            known.client == client
                && native.contains(known.native)
                && ours.replacen(known.ours, known.native, 1) == native
        });
        if let Some(at) = listed {
            used[at] += 1;
        } else if client == "objects"
            && native.contains(CALLEE)
            && native.replacen(CALLEE, "", 1) == ours.replacen(CALLEE, "", 1)
        {
            reordered += 1;
        } else {
            panic!(
                "{client} line {}:\nnative: {native}\n  ours: {ours}",
                index + 1
            );
        }
    }
    assert_eq!(
        reference.lines().count(),
        actual.lines().count(),
        "{client}: line count"
    );
    for (known, used) in KNOWN.iter().zip(used) {
        if known.client == client {
            assert_eq!(used, known.lines, "{client}: {}", known.ours);
        }
    }
    let expected = if client == "objects" { CALLEE_LINES } else { 0 };
    assert_eq!(reordered, expected, "{client}: callee order");
}

#[test]
#[cfg_attr(
    not(feature = "system-icu"),
    ignore = "dates built from components need the system-icu feature"
)]
fn every_export_behaves_as_the_reference() {
    let ours = rust_library();
    identity(&ours);
    let reference_library = native().join("lib");
    let mut called = BTreeSet::new();
    for &(client, minimum) in CLIENTS {
        let reference_client = build(client, &reference_library, "JavaScriptCore", "main");
        let reference = run(&reference_client, &reference_library, None);
        // Positive control: the reference agrees with itself, so a client's
        // output is a fact about the library and not about the run.
        assert_eq!(
            reference,
            run(&reference_client, &reference_library, None),
            "{client}: the reference is not deterministic"
        );
        assert!(
            reference.lines().count() >= minimum,
            "{client}: {reference}"
        );
        let binary = build(client, &ours, "jsc_rs", "main");
        let prefix = temporary(&format!("api-{client}.bindings"));
        let actual = run(&binary, &ours, Some(&prefix));
        compare(client, &reference, &actual);
        substitute(client, &reference_client, &ours, &actual);
        called.extend(bound(&binary, &prefix));
    }
    let exported = exports(&ours);
    let unused: Vec<_> = exported.difference(&called).collect();
    assert!(unused.is_empty(), "exports no client used: {unused:?}");
    for name in PRIVATE {
        assert!(exported.contains(*name), "{name} is not exported");
    }
    assert!(
        exported
            .iter()
            .all(|name| name.starts_with("JS") || name.starts_with("kJS")),
        "unexpected export"
    );
    println!(
        "{} exports used by behavioral clients, {} of them private",
        exported.len(),
        PRIVATE.len()
    );
}

/// Negative controls: the comparison must refuse what it was not told about.
#[test]
fn an_unlisted_difference_is_refused() {
    let reference = "a: 1\nb: new.target is only valid inside functions or static blocks.\n";
    let listed = "a: 1\nb: invalid new.target\n";
    // Known differences are counted: one line where the list says four.
    let counted = std::panic::catch_unwind(|| compare("contexts", reference, listed));
    assert!(counted.is_err());
    for changed in [
        "a: 2\nb: invalid new.target\n",
        "a: 1\nb: invalid new.target\nc\n",
    ] {
        let refused = std::panic::catch_unwind(|| compare("contexts", reference, changed));
        assert!(refused.is_err(), "{changed}");
    }
    // The same text under another client's name is not listed.
    let other = std::panic::catch_unwind(|| compare("values", reference, listed));
    assert!(other.is_err());
    compare("values", reference, reference);
}

/// The library before this work must fail the same clients. Set
/// `PARITY_BASE_LIBRARY` to a directory holding its `libjsc_rs.so`. The name
/// must not start with `JSC_`: the reference reads such variables as options.
#[test]
#[ignore = "needs PARITY_BASE_LIBRARY, a build of the revision before"]
fn the_previous_library_fails_the_clients() {
    let base = PathBuf::from(std::env::var_os("PARITY_BASE_LIBRARY").expect("set it"));
    let reference_library = native().join("lib");
    let mut failing = Vec::new();
    for &(client, _) in CLIENTS {
        let reference = run(
            &build(client, &reference_library, "JavaScriptCore", "previous"),
            &reference_library,
            None,
        );
        let binary = build(client, &base, "jsc_rs", "previous");
        // The old library may abort or print less, and may differ anywhere.
        let output = Command::new("timeout")
            .arg("300s")
            .arg("env")
            .arg(format!("LD_LIBRARY_PATH={}", base.display()))
            .arg("TZ=UTC")
            .arg(&binary)
            .output()
            .unwrap();
        let actual = String::from_utf8_lossy(&output.stdout).into_owned();
        let compared = std::panic::catch_unwind(|| compare(client, &reference, &actual));
        println!(
            "{client}: previous library {}",
            if compared.is_err() { "fails" } else { "passes" }
        );
        if compared.is_err() {
            failing.push(client);
        }
    }
    // The string and null-context functions already matched the reference.
    assert_eq!(
        failing,
        ["contexts", "functions", "objects", "typed", "values"]
    );
}
