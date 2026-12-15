// SPDX-License-Identifier: BSD-3-Clause
//! The executable controls of the WebAssembly feature table
//! (`parity2_09_simd/STAGES.md`): one program per feature, against the pinned
//! native shell's output.

use std::path::Path;
use std::process::{Command, Output};

const FEATURES: &str = include_str!("parity2_09_features/features.js");
const GOLDEN: &str = include_str!("parity2_09_features/features.golden");

/// The reference's options, each with the program that shows it switched off.
const OPTIONS: &str = include_str!("parity2_09_features/disabled.js");
const OPTIONS_GOLDEN: &str = include_str!("parity2_09_features/disabled.golden");

/// The text above the first marker, and each feature's name and program.
fn features() -> (&'static str, Vec<(&'static str, &'static str)>) {
    let mut chunks = FEATURES.split("//== ");
    let prelude = chunks.next().expect("a prelude");
    let features = chunks
        .map(|chunk| chunk.split_once('\n').expect("a name line"))
        .collect();
    (prelude, features)
}

/// What the golden records for `name`.
fn recorded(name: &str) -> String {
    let header = format!("== {name}\n");
    let start = GOLDEN.find(&header).expect("a recorded feature") + header.len();
    let rest = &GOLDEN[start..];
    rest[..rest.find("\n== ").map_or(rest.len(), |end| end + 1)].to_owned()
}

/// Runs each feature's program with `shell`, and gives the output to `check`.
fn run_each(shell: &Path, arguments: &[&str], check: impl Fn(&str, &Output)) {
    let (prelude, features) = features();
    for (index, (name, program)) in features.into_iter().enumerate() {
        let file = std::env::temp_dir().join(format!(
            "jsc_rs_wasm_features_{}_{index}_{}.js",
            std::process::id(),
            arguments.len()
        ));
        std::fs::write(&file, format!("{prelude}{program}")).expect("write the program");
        let output = Command::new(shell)
            .args(arguments)
            .arg(&file)
            .output()
            .expect("run the shell");
        std::fs::remove_file(&file).expect("remove the program");
        check(name, &output);
    }
}

#[test]
fn each_feature_prints_what_native_printed() {
    run_each(
        env!("CARGO_BIN_EXE_jsc").as_ref(),
        &["--max-instructions", "100000000"],
        |name, output| {
            let printed = String::from_utf8_lossy(&output.stdout);
            let errors = String::from_utf8_lossy(&output.stderr);
            assert!(output.status.success(), "{name}: {errors}");
            assert_eq!(printed, recorded(name), "{name}");
        },
    );
}

/// Runs the program of each option with that option off, under `shell`.
fn run_switched_off(shell: &Path, arguments: &[&str]) {
    let (prelude, _) = features();
    let mut chunks = OPTIONS.split("//== ");
    let helpers = chunks.next().expect("the helpers");
    let mut printed = String::new();
    for chunk in chunks {
        let (option, program) = chunk.split_once('\n').expect("an option line");
        let file = std::env::temp_dir().join(format!(
            "jsc_rs_wasm_option_{}_{option}_{}.js",
            std::process::id(),
            arguments.len()
        ));
        std::fs::write(&file, format!("{prelude}{helpers}{program}")).expect("write the program");
        let output = Command::new(shell)
            .args(arguments)
            .arg(format!("--{option}=false"))
            .arg(&file)
            .output()
            .expect("run the shell");
        std::fs::remove_file(&file).expect("remove the program");
        assert!(output.status.success(), "{option}: {output:?}");
        printed += &format!("== {option}\n{}", String::from_utf8_lossy(&output.stdout));
    }
    assert_eq!(printed, OPTIONS_GOLDEN);
}

#[test]
fn a_switched_off_feature_is_refused_as_the_native_shell_refuses_it() {
    run_switched_off(
        env!("CARGO_BIN_EXE_jsc").as_ref(),
        &["--max-instructions", "100000000"],
    );
}

#[test]
#[ignore = "requires NATIVE_JSC"]
fn native_switched_off_features() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    run_switched_off(native.as_ref(), &[]);
}

/// Closures that stay reachable keep their memory, so the realm's buffer
/// budget still refuses them: reclaiming only takes what nothing reaches.
#[test]
fn reachable_closures_keep_their_memory_until_the_budget_refuses() {
    let (prelude, _) = features();
    // Each instance reserves 16 MiB of the 128 MiB budget.
    let program = r#"
var module = new WebAssembly.Module(build([0x41,1], { memory: [1,0,0x80,2] }));
var kept = [];
function make() { const f = new WebAssembly.Instance(module).exports.f; return () => f(); }
for (var i = 0; i < 40; ++i) { kept.push(make()); print(kept.length, kept[0]()); }
"#;
    let file = std::env::temp_dir().join(format!("jsc_rs_wasm_kept_{}.js", std::process::id()));
    std::fs::write(&file, format!("{prelude}{program}")).expect("write the program");
    let output = Command::new(env!("CARGO_BIN_EXE_jsc"))
        .args(["--max-instructions", "100000000"])
        .arg(&file)
        .output()
        .expect("run the shell");
    std::fs::remove_file(&file).expect("remove the program");
    assert!(!output.status.success(), "{output:?}");
    let printed = String::from_utf8_lossy(&output.stdout);
    let lines = printed.lines().count();
    assert!((6..=8).contains(&lines), "{printed}");
    assert_eq!(printed.lines().last(), Some(format!("{lines} 1").as_str()));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("RangeError: Out of memory"),
        "{output:?}"
    );
}

#[test]
#[ignore = "requires NATIVE_JSC"]
fn native_features() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    run_each(native.as_ref(), &[], |name, output| {
        assert!(output.status.success(), "{name}: {output:?}");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            recorded(name),
            "{name}"
        );
    });
}

#[test]
fn reflection_is_opt_in_and_preserves_the_declared_limits() {
    let shell = env!("CARGO_BIN_EXE_jsc");
    let off = Command::new(shell)
        .args(["-e", "print(typeof WebAssembly.Memory.prototype.type)"])
        .output()
        .unwrap();
    assert!(off.status.success());
    assert_eq!(off.stdout, b"undefined\n");
    let js = r#"
    let memory = new WebAssembly.Memory({address:'i64',minimum:1n,maximum:1n<<48n});
    let d = memory.type();
    memory.grow(1n);
    print(d.minimum, memory.type().minimum, d.maximum, d.shared, d.address);
    let table = new WebAssembly.Table({address:'i64',element:'externref',minimum:0n,maximum:(1n<<64n)-1n});
    print(table.type().maximum, table.type().element);
    let tag = new WebAssembly.Tag({parameters:['i64','externref']});
    print(tag.type().parameters.join(), tag.type() === tag.type());
    print(JSON.stringify(new WebAssembly.Global({value:'i32'}).type()));
    let mod = new WebAssembly.Module(build([0x41,1]));
    print(JSON.stringify(WebAssembly.Module.exports(mod)[0].type));
    "#;
    let output = Command::new(shell)
        .args([
            "--useWasmJSTypes=true",
            "-e",
            &format!("{}\n{js}", features().0),
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "1 2 281474976710656 false i64\n18446744073709551615 externref\ni64,externref false\n{\"mutable\":false,\"value\":\"i32\"}\n{\"parameters\":[],\"results\":[\"i32\"]}\n"
    );
}

#[test]
#[cfg(all(
    feature = "wasm-b3",
    feature = "baseline-jit",
    target_os = "linux",
    target_arch = "x86_64"
))]
fn hot_address_operations_reach_native_blocks() {
    let program = format!(
        "{}\n{}",
        features().0,
        include_str!("parity2_09_features/addresses.js")
    );
    let output = Command::new(env!("CARGO_BIN_EXE_jsc"))
        .args(["--wasm-tier-report", "-e", &program])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"0\n1\n1\n0\n0\n7\n");
    let report = String::from_utf8(output.stderr).unwrap();
    let rows: Vec<_> = report
        .lines()
        .filter(|line| line.starts_with("wasm-tier "))
        .collect();
    assert_eq!(rows.len(), 6, "{report}");
    for row in rows {
        assert!(
            row.contains("status=compiled")
                && row.contains("native-runs=")
                && !row.contains("native-runs=0 "),
            "{row}"
        );
    }
}
