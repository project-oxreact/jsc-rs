// SPDX-License-Identifier: BSD-3-Clause
//! Opt-in differential check of the OxReact store apps. OXREACT_SOURCE names
//! an OxReact checkout with its locked dependencies. The same bundled app runs
//! in Node for the expected event log and in this engine for the comparison.

use std::process::Command;

const BUILD: &str = r#"
const result = require("esbuild").buildSync({
  stdin: { contents: process.argv[1], resolveDir: process.cwd() },
  bundle: true, write: false, format: "iife", target: "es2022", jsx: "automatic",
  define: { "process.env.NODE_ENV": '"production"' }
});
let code = result.outputFiles[0].text;
const events = [];
require("node:vm").runInNewContext(code, {
  print: (...args) => events.push(args.join(" ")), setTimeout, clearTimeout, queueMicrotask,
  console
}, {timeout: 10000});
if (events.length === 0) throw Error("no events");
process.stdout.write(events.map(e => Buffer.from(e, "utf8").toString("hex")).join("\n") + "\n--\n" + code, () => process.exit(0));
"#;

const ZUSTAND: &str = include_str!("oxreact/zustand.js");

const REDUX: &str = include_str!("oxreact/redux.js");

const JOTAI: &str = include_str!("oxreact/jotai.js");

fn run_node(app: &str) -> String {
    let output = Command::new("timeout")
        .args(["40s", "node", "--max-old-space-size=512", "-e", BUILD, app])
        .current_dir(std::env::var_os("OXREACT_SOURCE").expect("set OXREACT_SOURCE"))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "node: {}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn run_engine(node_output: &str) -> Vec<String> {
    let (events, code) = node_output.split_once("\n--\n").unwrap();
    let source: Vec<_> = code.encode_utf16().collect();
    let script = jsc_rs::compiler::compile(&source).unwrap();
    let mut log = Vec::new();
    let executed = script.execute_value_with_output(4_500_000, |args| {
        log.push(
            args.iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(" "),
        );
    });
    if let Err(error) = executed {
        match error {
            jsc_rs::interpreter::Error::Thrown { value, .. } => {
                panic!("engine threw: {value}\nlog={log:?}")
            }
            other => panic!("engine error: {other:?}\nlog={log:?}"),
        }
    }
    let expected: Vec<String> = events
        .lines()
        .map(|line| {
            let bytes: Vec<u8> = (0..line.len())
                .step_by(2)
                .map(|index| u8::from_str_radix(&line[index..index + 2], 16).unwrap())
                .collect();
            String::from_utf8(bytes).unwrap()
        })
        .collect();
    assert_eq!(expected, log);
    assert_eq!(log.last().map(String::as_str), Some("unmounted 0"));
    log
}

#[test]
#[ignore = "requires OXREACT_SOURCE, Node and installed OxReact dependencies"]
fn zustand_mount_and_cart_updates() {
    let node = run_node(ZUSTAND);
    run_engine(&node);
}

#[test]
#[ignore = "requires OXREACT_SOURCE, Node and installed OxReact dependencies"]
fn redux_mount_and_filter_updates() {
    let node = run_node(REDUX);
    run_engine(&node);
}

#[test]
#[ignore = "requires OXREACT_SOURCE, Node and installed OxReact dependencies"]
fn jotai_mount_and_team_update() {
    let node = run_node(JOTAI);
    run_engine(&node);
}
