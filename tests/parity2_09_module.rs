// SPDX-License-Identifier: BSD-3-Clause
//! WebAssembly modules in a module graph, a module sent to an agent and a
//! drain from a module body, against what the pinned native shell prints.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A mutable global `value`, starting at 5, and `bump`, which adds one.
const COUNTER: &[u8] = b"\0asm\x01\0\0\0\
\x01\x04\x01\x60\0\0\
\x03\x02\x01\0\
\x06\x06\x01\x7f\x01\x41\x05\x0b\
\x07\x10\x02\x05value\x03\0\x04bump\0\0\
\x0a\x0b\x01\x09\0\x23\0\x41\x01\x6a\x24\0\x0b";

/// Exports `g`, which calls the `f` of `./dep.mjs`.
const USES: &[u8] = b"\0asm\x01\0\0\0\
\x01\x05\x01\x60\0\x01\x7f\
\x02\x0f\x01\x09./dep.mjs\x01f\0\0\
\x03\x02\x01\0\
\x07\x05\x01\x01g\0\x01\
\x0a\x06\x01\x04\0\x10\0\x0b";

/// A section cut off after its identifier.
const BAD: &[u8] = b"\0asm\x01\0\0\0\xff";

const DEP: &str = "export function f() { return 7; }\n";

const MAIN: &str = r#"
import * as counter from "./counter.wasm";
import { g, g as again } from "./uses.wasm";
print(counter.value, Object.keys(counter).join());
counter.bump();
print(counter.value, g(), g === again);

for (const name of ["./bad.wasm", "./bad.wasm"]) {
    try { await import(name); print("loaded"); }
    catch (error) { print(error.constructor.name, error.message); }
}

const log = [];
Promise.resolve().then(() => { log.push("first"); Promise.resolve().then(() => log.push("second")); });
drainMicrotasks();
log.push("drained");
print(log.join());
"#;

const AGENT: &str = r#"
const bytes = new Uint8Array([0,97,115,109,1,0,0,0,1,5,1,96,0,1,127,3,2,1,0,7,5,1,1,102,0,0,10,6,1,4,0,65,42,11]);
$.agent.start(`
$.agent.receiveBroadcast(function (module) {
    $.agent.report(String(module instanceof WebAssembly.Module) + " " + new WebAssembly.Instance(module).exports.f());
    $.agent.leaving();
});
`);
$.agent.broadcast(new WebAssembly.Module(bytes));
let report;
while ((report = $.agent.getReport()) === null) $.agent.sleep(1);
print(report);
"#;

const MODULE_OUTPUT: &str = "5 bump,value\n6 7 true\n\
CompileError WebAssembly.Module doesn't parse at byte 8: can't get section byte\n\
CompileError WebAssembly.Module doesn't parse at byte 8: can't get section byte\n\
first,second,drained\n";

const AGENT_OUTPUT: &str = "true 42\n";

const FILES: [(&str, &[u8]); 4] = [
    ("counter.wasm", COUNTER),
    ("uses.wasm", USES),
    ("bad.wasm", BAD),
    ("dep.mjs", DEP.as_bytes()),
];

fn directory(label: &str) -> PathBuf {
    let directory =
        std::env::temp_dir().join(format!("jsc_rs_wasm_esm_{}_{label}", std::process::id()));
    std::fs::create_dir_all(&directory).expect("make a directory");
    for (name, bytes) in FILES {
        std::fs::write(directory.join(name), bytes).expect("write a module");
    }
    std::fs::write(directory.join("main.mjs"), MAIN).expect("write the entry");
    std::fs::write(directory.join("agent.js"), AGENT).expect("write the script");
    directory
}

fn remove(directory: &Path) {
    for name in FILES
        .iter()
        .map(|(name, _)| *name)
        .chain(["main.mjs", "agent.js"])
    {
        std::fs::remove_file(directory.join(name)).expect("remove a file");
    }
    std::fs::remove_dir(directory).expect("remove the directory");
}

fn printed(output: &Output) -> String {
    assert!(output.status.success(), "{output:?}");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn modules_link_and_run_as_in_the_native_shell() {
    let directory = directory("port");
    let mut command = Command::new(env!("CARGO_BIN_EXE_jsc"));
    command.current_dir(&directory);
    for (name, _) in FILES {
        command.arg("--module-source").arg(format!("{name}={name}"));
    }
    let output = command
        .args(["-m", "main.mjs"])
        .output()
        .expect("run the shell");
    assert_eq!(printed(&output), MODULE_OUTPUT);
    let output = Command::new(env!("CARGO_BIN_EXE_jsc"))
        .arg(directory.join("agent.js"))
        .output()
        .expect("run the shell");
    assert_eq!(printed(&output), AGENT_OUTPUT);
    remove(&directory);
}

#[test]
#[ignore = "requires NATIVE_JSC"]
fn native_modules() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    let directory = directory("native");
    for (arguments, expected) in [
        (&["-m", "main.mjs"][..], MODULE_OUTPUT),
        (&["agent.js"][..], AGENT_OUTPUT),
    ] {
        let output = Command::new(&native)
            .current_dir(&directory)
            .args(arguments)
            .output()
            .expect("run the shell");
        assert_eq!(printed(&output), expected);
    }
    remove(&directory);
}

#[test]
fn wasm_bare_import_reports_a_type_error() {
    let dir = directory("bare");
    let module = dir.join("uses.wasm");
    std::fs::write(
        &module,
        b"\0asm\x01\0\0\0\x02\x0c\x01\x05thing\x01x\x03\x7f\x00",
    )
    .unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_jsc"))
        .args([
            "--module-source",
            &format!("uses.wasm={}", module.display()),
            "-e",
            "import('./uses.wasm').catch(e => print(e.name,e.message))",
        ])
        .output()
        .unwrap();
    remove(&dir);
    assert!(result.status.success(), "{result:?}");
    assert_eq!(
        String::from_utf8(result.stdout).unwrap(),
        "TypeError Module specifier, 'thing' is not absolute and does not start with \"./\" or \"../\". Referenced from: uses.wasm\n"
    );
}
