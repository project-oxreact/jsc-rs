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

const APP: &str = r##"
import { installDOM, installNetworking } from "./packages/@oxreact/dom/src/index.ts";
const doc = installDOM(globalThis);
const win = globalThis.window;
// The supplied document bootstrap installs events and nodes, but not navigation
// or the host-backed storage surface. Supply both for this app.
win.location = { hash: "#/" };
const store = new Map();
const host = {
  parseURL() { return undefined; },
  utf8Encode() { throw Error("utf8Encode is unused"); },
  utf8Decode() { throw Error("utf8Decode is unused"); },
  fetchStart() { throw Error("fetchStart is unused"); },
  fetchCredit() {},
  fetchCancel() {},
  socketOpen() { throw Error("socketOpen is unused"); },
  socketSend() {},
  socketClose() {},
  storageEntries(session) { return session ? [] : Array.from(store.entries()); },
  storageCommit(key, value) {
    if (key === null) store.clear();
    else if (value === null) store.delete(String(key));
    else store.set(String(key), String(value));
    return true;
  },
  storageFlush() { return true; },
  postTask(callback) { queueMicrotask(callback); },
  runFrameModule() { return Promise.resolve(); },
  runClassicScript() { throw Error("runClassicScript is unused"); },
  navigationWarning() {},
  cloneMessage(value) { return value; },
  windowPost() {},
  windowOpen() { return undefined; },
  windowAction() { return undefined; },
  windowInfo() { return undefined; }
};
installNetworking(globalThis, doc, host);
win.localStorage.setItem("oxreact-todomvc-v1", JSON.stringify([
  { id: 7, title: "seed", completed: true }
]));
const root = doc.createElement("div");
doc.body.appendChild(root);
const { createRoot } = require("react-dom/client");
const { flushSync } = require("react-dom");
const { createElement } = require("react");
const { App } = require("./apps/todomvc/src/App.tsx");
const ui = createRoot(root);
flushSync(() => ui.render(createElement(App)));
function walk(node, out = []) {
  out.push(node);
  for (let i = 0; i < node.childNodes.length; i = i + 1) walk(node.childNodes[i], out);
  return out;
}
function all(testid) {
  return walk(root).filter(n => n.getAttribute && n.getAttribute("data-testid") === testid);
}
function q(testid) { return all(testid)[0] ?? null; }
function qIn(testid, base) {
  return walk(base).filter(n => n.getAttribute && n.getAttribute("data-testid") === testid)[0] ?? null;
}
const count = () => q("todo-count")?.textContent ?? "none";
const items = () => all("todo-item").map(x =>
  x.getAttribute("data-id") + ":" + qIn("todo-label", x)?.textContent + ":" + x.className);
function act(fn) { flushSync(fn); }
function type(input, value) {
  act(() => {
    const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set;
    set.call(input, value);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
}
print("mount", count(), items().join(","));
const newTodo = q("new-todo");
type(newTodo, "one");
act(() => newTodo.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })));
print("add1", count(), items().join(","));
type(newTodo, "two");
act(() => newTodo.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })));
print("add2", count(), items().join(","));
const toggleAll = q("toggle-all");
act(() => toggleAll.dispatchEvent(new MouseEvent("click", { bubbles: true })));
print("toggleall", count(), items().join(","));
act(() => toggleAll.dispatchEvent(new MouseEvent("click", { bubbles: true })));
print("untoggleall", count(), items().join(","));
const toggle = q("todo-toggle");
act(() => toggle.dispatchEvent(new MouseEvent("click", { bubbles: true })));
print("toggle1", count(), items().join(","));
type(newTodo, "three");
act(() => newTodo.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })));
print("add3", count(), items().join(","));
const lastItem = all("todo-item")[all("todo-item").length - 1];
const destroy = qIn("todo-destroy", lastItem);
act(() => destroy.dispatchEvent(new MouseEvent("click", { bubbles: true })));
print("remove3", count(), items().join(","));
const active = q("filter-active");
act(() => active.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true })));
print("active", count(), items().join(","));
const completed = q("filter-completed");
act(() => completed.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true })));
print("completed", count(), items().join(","));
const allFilter = q("filter-all");
act(() => allFilter.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true })));
print("all", count(), items().join(","));
const firstItem = all("todo-item")[0];
const label = qIn("todo-label", firstItem);
act(() => label.dispatchEvent(new MouseEvent("dblclick", { bubbles: true })));
const edit = q("todo-edit");
print("edit", count(), edit?.value ?? "none");
type(edit, "one-edited");
act(() => edit.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })));
print("edited", count(), items().join(","));
const clear = q("clear-completed");
act(() => clear.dispatchEvent(new MouseEvent("click", { bubbles: true })));
print("clear", count(), items().join(","));
win.location.hash = "#/active";
act(() => win.dispatchEvent(new Event("hashchange")));
print("hashactive", count(), items().join(","));
win.location.hash = "#/completed";
act(() => win.dispatchEvent(new Event("hashchange")));
print("hashcompleted", count(), items().join(","));
win.location.hash = "#/";
act(() => win.dispatchEvent(new Event("hashchange")));
print("hashall", count(), items().join(","));
act(() => {});
const stored = JSON.parse(win.localStorage.getItem("oxreact-todomvc-v1"));
print("stored", stored.length);
ui.unmount();
print("unmount", root.childNodes.length);
"##;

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
