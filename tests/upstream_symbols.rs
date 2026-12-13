// SPDX-License-Identifier: BSD-3-Clause
//! Original `JSTests/stress` scripts about symbols, run unmodified in both
//! shells. The table records, for each script, whether this engine runs it
//! and, when it does not, the reason. A script that changes state, or that
//! fails for any other reason, fails the test, so the table cannot go stale.
//!
//! Scripts about weak collections, finalization registries, regular expression
//! symbol methods and Intl are other features and are not listed.
//!
//! ```text
//! WEBKIT_SOURCE=/path/to/WebKit NATIVE_JSC=/path/to/jsc WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test upstream_symbols -- --ignored
//! ```

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// How a script fares here.
enum Outcome {
    /// Exits successfully with no output, as it does natively.
    Passes,
    /// Fails with a message containing the text, for a reason that is not
    /// about symbols.
    Fails(&'static str),
}
use Outcome::{Fails, Passes};

const UPSTREAM: &[(&str, Outcome)] = &[
    // Run unmodified, with no output, as natively.
    ("array-indexof-symbol.js", Passes),
    ("array-prototype-includes-symboluse.js", Passes),
    ("array-prototype-lastIndexOf-symboluse.js", Passes),
    (
        "big-int-type-of-proven-type-non-constant-including-symbol.js",
        Passes,
    ),
    ("dfg-to-primitive-pass-symbol.js", Passes),
    ("fold-compare-greater-eq-symbols.js", Passes),
    ("fold-compare-greater-symbols.js", Passes),
    ("fold-compare-less-eq-symbols.js", Passes),
    ("fold-compare-less-symbols.js", Passes),
    ("get-by-val-with-symbol-exit.js", Passes),
    ("get-by-val-with-symbol.js", Passes),
    ("inline-new-symbol-dfg-undefined-first-arg.js", Passes),
    ("object-assign-symbols.js", Passes),
    (
        "object-get-own-property-symbols-perform-to-object.js",
        Passes,
    ),
    ("object-iterate-symbols.js", Passes),
    ("prop-type-symbol-then-object.js", Passes),
    ("prop-type-symbol-then-string.js", Passes),
    ("put-by-val-with-symbol-break.js", Passes),
    ("put-by-val-with-symbol-generic.js", Passes),
    ("symbol-description-identity.js", Passes),
    ("symbol-equality.js", Passes),
    ("symbol-identity.js", Passes),
    ("symbol-should-not-break-for-in.js", Passes),
    ("symbol-with-json.js", Passes),
    ("typeof-symbol.js", Passes),
    // `Symbol` as a value: well-known symbols such as `Symbol.iterator`, `Symbol.prototype` and `Object(symbol)`.
    (
        "array-from-map-iterator-symbol-iterator-override.js",
        Fails("Invalid or unsupported binding Symbol"),
    ),
    (
        "array-from-set-iterator-symbol-iterator-override.js",
        Fails("Invalid or unsupported binding Symbol"),
    ),
    (
        "array-iterator-fast-iterator-proto-symbol-iterator-overridden.js",
        Fails("Invalid or unsupported binding Symbol"),
    ),
    (
        "array-iterator-fast-own-symbol-iterator-on-instance.js",
        Fails("Invalid or unsupported binding Symbol"),
    ),
    (
        "array-iterator-fast-watchpoint-invalidate-symbol-iterator.js",
        Fails("Invalid or unsupported binding Symbol"),
    ),
    (
        "map-iterator-fast-iterator-proto-symbol-iterator-overridden.js",
        Fails("Invalid or unsupported binding Symbol"),
    ),
    (
        "object-constructor-symbol-edge.js",
        Fails("Invalid or unsupported binding Symbol"),
    ),
    (
        "set-iterator-fast-iterator-proto-symbol-iterator-overridden.js",
        Fails("Invalid or unsupported binding Symbol"),
    ),
    (
        "string-symbol-customization.js",
        Fails("Unsupported symbol property key"),
    ),
    (
        "symbol-and-string-constructor.js",
        Fails("Invalid or unsupported binding Symbol"),
    ),
    (
        "symbol-array-from.js",
        Fails("Invalid or unsupported binding Symbol"),
    ),
    (
        "symbol-define-property.js",
        Fails("Invalid or unsupported binding Symbol"),
    ),
    (
        "symbol-description.js",
        Fails("Invalid or unsupported binding Symbol"),
    ),
    (
        "symbol-get-own-property.js",
        Fails("Invalid or unsupported binding Symbol"),
    ),
    (
        "symbol-hasinstance-error.js",
        Fails("Invalid or unsupported binding Symbol"),
    ),
    (
        "symbol-object-ordinary-toprimitive.js",
        Fails("Invalid or unsupported binding Symbol"),
    ),
    (
        "symbol-registry.js",
        Fails("Invalid or unsupported binding Symbol"),
    ),
    (
        "symbol-seal-and-freeze.js",
        Fails("Unsupported symbol property key"),
    ),
    (
        "symbol-species.js",
        Fails("Invalid or unsupported binding Symbol"),
    ),
    (
        "symbol-toprimitive.js",
        Fails("Invalid or unsupported binding Symbol"),
    ),
    (
        "to-this-symbol.js",
        Fails("Invalid or unsupported binding Symbol"),
    ),
    // Class declarations.
    (
        "array-symbol-species-lazy-watchpoints.js",
        Fails("Unsupported class declaration"),
    ),
    (
        "get-private-name-with-different-symbol.js",
        Fails("Unsupported class declaration"),
    ),
    (
        "private-method-invalidate-compiled-with-constant-symbol.js",
        Fails("Unsupported class declaration"),
    ),
    (
        "put-private-name-invalidate-compiled-with-constant-symbol.js",
        Fails("Unsupported class declaration"),
    ),
    (
        "put-private-name-polymorphic-with-constant-symbol.js",
        Fails("Unsupported class declaration"),
    ),
    (
        "put-private-name-with-constant-symbol.js",
        Fails("Unsupported class declaration"),
    ),
    // Well-known symbols and constructor values.
    (
        "big-int-prototype-symbol-to-string-tag.js",
        Fails("Invalid or unsupported binding Symbol"),
    ),
    (
        "date-symbol-toprimitive.js",
        Fails("Invalid or unsupported binding Date"),
    ),
    (
        "map-iterator-fast-watchpoint-invalidate-symbol-iterator.js",
        Fails("Invalid or unsupported binding Symbol"),
    ),
    (
        "megamorphic-get-private-field-different-symbols.js",
        Fails("Invalid or unsupported binding TypeError"),
    ),
    (
        "set-iterator-fast-watchpoint-invalidate-symbol-iterator.js",
        Fails("Invalid or unsupported binding Symbol"),
    ),
    (
        "validate-assert-uid-is-not-index-or-it-is-symbol.js",
        Fails("Invalid or unsupported binding ReferenceError"),
    ),
    // Accessors, private names and user-defined coercion.
    (
        "by-val-symbol-key-collected-in-slow-path.js",
        Fails("Unsupported object property"),
    ),
    (
        "dfg-put-by-val-string-or-symbol-should-check-direct.js",
        Fails("Execution error: Unsupported { offset: 57, opcode: \"op_call\" }"),
    ),
    (
        "get-by-val-with-symbol-getter.js",
        Fails("Unsupported object property"),
    ),
    (
        "get-private-name-with-constant-symbol.js",
        Fails("Unsupported class declaration"),
    ),
    (
        "proxy-get-symbol.js",
        Fails("Invalid or unsupported binding Symbol"),
    ),
    (
        "symbol-with-description-throw-error.js",
        Fails("opcode: \"op_call\""),
    ),
    // Missing helpers, intrinsic methods and global bindings.
    (
        "check-symbol-description-oom.js",
        Fails("toLocaleString is not a function"),
    ),
    (
        "dfg-object-get-own-property-symbols-cross-realm.js",
        Fails("Unsupported call target"),
    ),
    (
        "has-own-property-name-cache-symbol-keys.js",
        Fails("Unsupported call target"),
    ),
    (
        "object-get-own-property-symbols.js",
        Fails("Unsupported call target"),
    ),
    (
        "symbol-equality-over-gc.js",
        Fails("Unsupported call target"),
    ),
    (
        "symbol-error-messages.js",
        Fails("Invalid or unsupported binding Symbol"),
    ),
    (
        "symbol-tostringtag.js",
        Fails("Invalid or unsupported binding foo"),
    ),
    // Constructors and prototype lookups in scripts with symbol keys.
    (
        "get-by-val-with-symbol-constructor.js",
        Fails("Execution error: Unsupported { offset: 41, opcode: \"op_call\" }"),
    ),
    (
        "out-of-memory-while-describing-symbol-for-error.js",
        Fails("StringLimit"),
    ),
    (
        "proxy-with-private-symbols.js",
        Fails("Unsupported constructor"),
    ),
    (
        "ropes-symbol-toprimitive.js",
        Fails("Unsupported constructor"),
    ),
    (
        "spread-set-cross-realm-symbol-iterator-side-effects.js",
        Fails("Unsupported call target"),
    ),
    (
        "symbol-enumeration-order.js",
        Fails("Unsupported constructor"),
    ),
    (
        "symbol-hasInstance.js",
        Fails("Invalid or unsupported binding foo"),
    ),
    (
        "symbol-tostringtag-watchpoints.js",
        Fails("Invalid or unsupported binding Symbol"),
    ),
    // Generator functions.
    (
        "dfg-get-by-val-constant-symbol-key.js",
        Fails("expected an identifier"),
    ),
    (
        "spread-set-own-symbol-iterator-side-effects.js",
        Fails("expected an identifier"),
    ),
    // Generator methods.
    (
        "megamorphic-ic-symbol.js",
        Fails("generator methods are unsupported"),
    ),
    // `instanceof`.
    (
        "instanceof-custom-hasinstancesymbol.js",
        Fails("Invalid or unsupported binding x"),
    ),
    (
        "private-method-polymorphic-with-constant-symbol.js",
        Fails("Unsupported class declaration"),
    ),
    (
        "symbol-instanceof.js",
        Fails("Invalid or unsupported binding Symbol"),
    ),
    (
        "symbol-prototype-to-string-intrinsic.js",
        Fails("Invalid or unsupported binding Symbol"),
    ),
    (
        "symbol-toprimitive-errors.js",
        Fails("Unsupported symbol property key"),
    ),
    // Spread in method calls.
    (
        "has-own-property-name-cache-symbols-and-strings.js",
        Fails("Unsupported spread in constructor or method call"),
    ),
    // Ten million iterations that each make an object and a symbol, which exhausts the default instruction budget.
    (
        "symbol-is-destructed-before-refing-underlying-symbol-impl.js",
        Fails("BudgetExceeded"),
    ),
    // Calling a symbol: the message does not name the value.
    (
        "error-description-on-symbols-should-not-crash.js",
        Fails("Value is not a function"),
    ),
];

struct Run {
    success: bool,
    output: String,
}

/// Runs a shell on the script from the script's own directory and kills it
/// after `seconds`.
fn run(
    shell: &Path,
    release: Option<&Path>,
    dir: &Path,
    (file, args): (&str, &[&str]),
    seconds: u64,
) -> Run {
    let mut command = Command::new(shell);
    command
        .args(args)
        .arg(file)
        .current_dir(dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(release) = release {
        command.env("LD_LIBRARY_PATH", release.join("lib"));
    }
    let mut child = command.spawn().expect("the shell starts");
    let deadline = Instant::now() + Duration::from_secs(seconds);
    loop {
        if child.try_wait().unwrap().is_some() {
            break;
        }
        if Instant::now() >= deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("{} timed out on {file}", shell.display());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let out = child.wait_with_output().unwrap();
    Run {
        success: out.status.success(),
        output: String::from_utf8_lossy(&out.stdout).into_owned()
            + &String::from_utf8_lossy(&out.stderr),
    }
}

#[test]
#[ignore = "requires WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn upstream_symbol_scripts_in_both_shells() {
    let source = PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"));
    let dir = source.join("JSTests/stress");
    let native = PathBuf::from(std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC"));
    assert!(native.is_file(), "NATIVE_JSC is not a file");
    let release = PathBuf::from(std::env::var_os("WEBKIT_RELEASE").expect("set WEBKIT_RELEASE"));
    let ours = PathBuf::from(env!("CARGO_BIN_EXE_jsc"));

    for (file, outcome) in UPSTREAM {
        assert!(dir.join(file).is_file(), "missing {file}");
        let reference = run(&native, Some(&release), &dir, (file, &[]), 60);
        assert!(
            reference.success && reference.output.is_empty(),
            "{file} natively: {}",
            reference.output
        );
        let result = run(&ours, None, &dir, (file, &[]), 180);
        match outcome {
            Passes => assert!(
                result.success && result.output.is_empty(),
                "{file}: {}",
                result.output
            ),
            Fails(reason) => assert!(
                !result.success && result.output.contains(reason),
                "{file} should fail with {reason:?}: {}",
                result.output
            ),
        }
    }
}
