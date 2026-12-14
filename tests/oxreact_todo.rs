// SPDX-License-Identifier: BSD-3-Clause
//! Opt-in differential for the supplied OxReact TodoMVC app. The same
//! production bundle is mounted and updated in Node first, then run through
//! the Rust VM. Both sides must emit the same bounded event log.
//!
//! Set OXREACT_SOURCE to an OxReact checkout with its locked JS dependencies
//! installed. No browser, app source edits or prebuilt bundle are needed.

use std::process::Command;

const BUILD: &str = r##"
const result = require("esbuild").buildSync({
  stdin: { contents: process.argv[1], resolveDir: process.cwd() },
  bundle: true, write: false, format: "iife", target: "es2022", jsx: "automatic",
  define: { "process.env.NODE_ENV": '"production"' }
});
const code = result.outputFiles[0].text;
if (code.length > 2000000) throw Error("unexpected bundle size");
const events = [];
require("node:vm").runInNewContext(code, {
  print: (...args) => events.push(args.join(" ")), setTimeout, clearTimeout, queueMicrotask
}, {timeout: 5000});
process.stdout.write("OXREACT_REF\n");
for (const event of events) process.stdout.write("OXREACT_EVENT " + event + "\n");
process.stdout.write("OXREACT_BUNDLE\n" + code);
"##;

const APP: &str = include_str!("oxreact/todo.js");

#[test]
#[ignore = "requires OXREACT_SOURCE, Node and installed OxReact dependencies"]
fn todomvc_mount_and_updates_match_node() {
    let source_dir = std::env::var_os("OXREACT_SOURCE").expect("set OXREACT_SOURCE");
    let output = Command::new("timeout")
        .args(["20s", "node", "--max-old-space-size=192", "-e", BUILD, APP])
        .current_dir(source_dir)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let mut lines = stdout.lines();
    assert_eq!(lines.next(), Some("OXREACT_REF"));
    let mut expected = Vec::new();
    loop {
        let line = lines.next().expect("bundle marker");
        if line == "OXREACT_BUNDLE" {
            break;
        }
        expected.push(
            line.strip_prefix("OXREACT_EVENT ")
                .expect("reference event")
                .to_owned(),
        );
    }
    let bundle = lines.collect::<Vec<_>>().join("\n");
    assert!(!bundle.is_empty(), "empty bundle");
    assert!(bundle.len() < 2_000_000, "unexpected bundle size");
    assert!(expected.len() >= 16, "{expected:?}");
    assert!(
        expected[0].contains("7:seed:todo-item completed"),
        "{expected:?}"
    );
    assert!(
        expected.iter().any(|event| event.starts_with("toggleall ")),
        "{expected:?}"
    );
    assert!(
        expected.iter().any(|event| event == "stored 2"),
        "{expected:?}"
    );
    assert!(
        expected
            .iter()
            .any(|event| event.starts_with("hashcompleted ")),
        "{expected:?}"
    );

    let source: Vec<_> = bundle.encode_utf16().collect();
    let script = jsc_rs::compiler::compile(&source).unwrap();
    let mut log = Vec::new();
    let result = script.execute_value_with_output(7_000_000, |args| {
        log.push(
            args.iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(" "),
        );
    });
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(log, expected);
}
