// SPDX-License-Identifier: BSD-3-Clause
use std::process::{Command, Output};

fn run(source: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_jsc"))
        .args(["-e", source])
        .output()
        .unwrap()
}

fn run_file(path: &std::path::Path, module: bool) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_jsc"));
    if module {
        command.arg("-m");
    }
    command.arg(path).output().unwrap()
}

const STACK: &str = "function inner(){jscStack()} inner()";

#[test]
fn jsc_stack_describes_bounded_frames() {
    let out = run(STACK);
    assert!(
        out.status.success() && out.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "--> Stack trace:\n    0   jscStack@[native code]\n    1   inner@[Command Line]:1:26\n    2   global code@[Command Line]:1:35\n"
    );
}

#[test]
fn jsc_stack_caps_deep_recursion() {
    let out = run("function f(n){if(n===0)jscStack();else f(n-1)} f(150)");
    assert!(
        out.status.success() && out.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8(out.stdout).unwrap();
    let lines = text.lines().count();
    assert!(text.starts_with("--> Stack trace:\n"), "{text}");
    assert!(lines <= 102, "{lines} lines");
    assert!(text.contains("jscStack@[native code]"));
}

#[test]
fn shell_metadata_counters_are_deterministic() {
    let out = run(
        "print(version(), is32BitPlatform(), reoptimizationRetryCount(),
               reoptimizationRetryCount(function(){}), totalCompileTime());
         print(platformSupportsSamplingProfiler());
         function target(){ return 1 }
         print(noOSRExitFuzzing(target), optimizeNextInvocation(target), target());",
    );
    assert!(
        out.status.success() && out.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    // The pinned shell reports true for its sampler. This engine exposes no
    // OS sampler, so the capability counter is deliberately false.
    assert_eq!(
        out.stdout,
        b"undefined false undefined 0 0\nfalse\nundefined undefined 1\n"
    );
}

#[test]
fn custom_properties_ignore_namespace_storage() {
    let out = run("print(hasCustomProperties(Math), hasCustomProperties(JSON),
               hasCustomProperties(Reflect), hasCustomProperties(WebAssembly),
               hasCustomProperties(globalThis));
         Math.extra = 1;
         print(hasCustomProperties(Math));
         JSON.extra = 1;
         print(hasCustomProperties(JSON));
         globalThis.extra = 1;
         print(hasCustomProperties(globalThis));");
    assert!(
        out.status.success() && out.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        out.stdout,
        b"false false false false false\ntrue\ntrue\nfalse\n"
    );
}

#[test]
fn caller_source_origin_uses_file_urls_for_file_eval_and_module() {
    let directory = std::env::temp_dir();
    let tag = std::process::id();
    let script = directory.join(format!("jsc_origin_{tag}.js"));
    let module = directory.join(format!("jsc_origin_{tag}.mjs"));
    std::fs::write(
        &script,
        "print(callerSourceOrigin());\n\
         print(eval('callerSourceOrigin()'));\n\
         print((new Function('return callerSourceOrigin()'))());\n",
    )
    .unwrap();
    std::fs::write(&module, "print(callerSourceOrigin());\n").unwrap();

    let file = run_file(&script, false);
    let module_out = run_file(&module, true);
    let _ = std::fs::remove_file(&script);
    let _ = std::fs::remove_file(&module);

    assert!(
        file.status.success() && file.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&file.stderr)
    );
    let url = format!("file://{}", script.display());
    assert_eq!(
        String::from_utf8_lossy(&file.stdout),
        format!("{url}\n{url}\n{url}\n")
    );
    assert!(
        module_out.status.success() && module_out.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&module_out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&module_out.stdout),
        format!("file://{}\n", module.display())
    );
}

fn native_shell() -> std::path::PathBuf {
    std::env::var_os("NATIVE_JSC")
        .expect("set NATIVE_JSC to the bounded shell")
        .into()
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn jsc_stack_text_matches_native() {
    let native = Command::new(native_shell())
        .args(["-e", STACK])
        .output()
        .unwrap();
    assert!(
        native.status.success() && native.stdout.is_empty(),
        "{native:?}"
    );
    let ours = run(STACK);
    assert!(ours.status.success() && ours.stderr.is_empty(), "{ours:?}");
    // The pinned shell writes the trace to stderr; this library has one host
    // print sink, so the same bytes go to the CLI's stdout.
    assert_eq!(ours.stdout, native.stderr);
}

const OBSERVABLE: &str = r#"
print(hasCustomProperties(Math), hasCustomProperties(JSON),
      hasCustomProperties(Reflect), hasCustomProperties(WebAssembly),
      hasCustomProperties(globalThis));
Math.extra = 1;
print(hasCustomProperties(Math));
print(version(), is32BitPlatform(), reoptimizationRetryCount(),
      reoptimizationRetryCount(function(){}), totalCompileTime());
function target(){ return 1 }
print(noOSRExitFuzzing(target), optimizeNextInvocation(target), target());
"#;

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn metadata_and_namespaces_match_native() {
    let native = Command::new(native_shell())
        .args(["-e", OBSERVABLE])
        .output()
        .unwrap();
    assert!(
        native.status.success() && native.stderr.is_empty(),
        "{native:?}"
    );
    let ours = run(OBSERVABLE);
    assert!(
        ours.status.success() && ours.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&ours.stderr)
    );
    assert_eq!(ours.stdout, native.stdout);
}
