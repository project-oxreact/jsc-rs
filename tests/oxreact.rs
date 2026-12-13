// SPDX-License-Identifier: BSD-3-Clause
//! Headless production React and OxReact DOM regression. OXREACT_SOURCE
//! points to an OxReact checkout with its locked JS dependencies installed.
//! No browser, app source edits or prebuilt bundle are needed.

use std::process::Command;

const BUILD: &str = r#"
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
if (events.join("|") !== "mounted 0|updated 1|unmounted 0") throw Error(events.join("|"));
process.stdout.write(code);
"#;

const APP: &str = r#"
import { installDOM } from "./packages/@oxreact/dom/src/index.ts";
const doc = installDOM(globalThis);
const root = doc.createElement("div");
doc.body.appendChild(root);
const {createRoot} = require("react-dom/client");
const {flushSync} = require("react-dom");
const {createElement} = require("react");
const {App} = require("./apps/counter/src/App.tsx");
const ui = createRoot(root);
flushSync(() => ui.render(createElement(App)));
const card = root.firstChild.firstChild;
const readout = card.childNodes[1];
const increment = card.childNodes[2].childNodes[1];
if (increment.getAttribute("data-testid") !== "inc") throw Error("unexpected counter markup");
print("mounted", readout.textContent);
flushSync(() => increment.dispatchEvent(new MouseEvent("click", {bubbles:true})));
print("updated", readout.textContent);
ui.unmount();
print("unmounted", root.childNodes.length);
"#;

#[test]
#[ignore = "requires OXREACT_SOURCE, Node and installed OxReact dependencies"]
fn counter_mount_update_unmount() {
    let output = Command::new("timeout")
        .args(["20s", "node", "--max-old-space-size=192", "-e", BUILD, APP])
        .current_dir(std::env::var_os("OXREACT_SOURCE").expect("set OXREACT_SOURCE"))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let source: Vec<_> = String::from_utf8(output.stdout)
        .unwrap()
        .encode_utf16()
        .collect();
    let script = jsc_rs::compiler::compile(&source).unwrap();
    let mut log = Vec::new();
    script
        .execute_value_with_output(2_200_000, |args| {
            log.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        })
        .unwrap();
    assert_eq!(log, ["mounted 0", "updated 1", "unmounted 0"]);
}
