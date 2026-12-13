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

const ZUSTAND: &str = r#"
import { installDOM } from "./packages/@oxreact/dom/src/index.ts";
function run() {
const doc = installDOM(globalThis);
const storageData = new Map();
globalThis.localStorage = {
  getItem: key => storageData.has(key) ? storageData.get(key) : null,
  setItem: (key, value) => { storageData.set(key, String(value)); },
  removeItem: key => { storageData.delete(key); },
  clear: () => storageData.clear(),
  key: index => Array.from(storageData.keys())[index] ?? null,
  get length() { return storageData.size; }
};
globalThis.console = { log: print, error: print, warn: print };
function find(node, name, value) {
  if (node.nodeType === 1 && node.getAttribute && node.getAttribute(name) === value) return node;
  for (let child = node.firstChild; child; child = child.nextSibling) {
    const found = find(child, name, value);
    if (found) return found;
  }
  return null;
}
const root = doc.createElement("div");
doc.body.appendChild(root);
const {createRoot} = require("react-dom/client");
const {flushSync} = require("react-dom");
const {createElement} = require("react");
const {App} = require("./apps/lib-zustand/src/App.tsx");
const {catalogStore} = require("./apps/lib-zustand/src/stores.ts");
catalogStore.setState({status:"ready", products:[
  {id:"p1", name:"Notebook", price:450},
  {id:"p2", name:"Fountain pen", price:1800}
], loads:0});
const ui = createRoot(root);
flushSync(() => ui.render(createElement(App)));
const title = find(doc.body, "data-testid", "title");
print("mounted", title.textContent, typeof localStorage, typeof fetch);
const add = find(doc.body, "data-testid", "add");
flushSync(() => add.dispatchEvent(new MouseEvent("click", {bubbles:true})));
let cart = find(doc.body, "data-testid", "cart-status");
print("cart", cart.textContent, cart.getAttribute("data-count"), doc.title);
const more = find(doc.body, "data-testid", "more");
flushSync(() => more.dispatchEvent(new MouseEvent("click", {bubbles:true})));
cart = find(doc.body, "data-testid", "cart-status");
print("more", cart.textContent, cart.getAttribute("data-count"), doc.title);
const less = find(doc.body, "data-testid", "less");
flushSync(() => less.dispatchEvent(new MouseEvent("click", {bubbles:true})));
cart = find(doc.body, "data-testid", "cart-status");
print("less", cart.textContent, cart.getAttribute("data-count"), doc.title);
ui.unmount();
print("unmounted", root.childNodes.length);
}
run();
"#;

const REDUX: &str = r#"
import { installDOM } from "./packages/@oxreact/dom/src/index.ts";
function run() {
const doc = installDOM(globalThis);
const storageData = new Map();
globalThis.localStorage = {
  getItem: key => storageData.has(key) ? storageData.get(key) : null,
  setItem: (key, value) => { storageData.set(key, String(value)); },
  removeItem: key => { storageData.delete(key); },
  clear: () => storageData.clear(),
  key: index => Array.from(storageData.keys())[index] ?? null,
  get length() { return storageData.size; }
};
globalThis.console = { log: print, error: print, warn: print };
let timerId = 0;
globalThis.clearTimeout = () => {};
globalThis.setTimeout = fn => { const id = ++timerId; Promise.resolve().then(() => fn()); return id; };
class SimpleHeaders {
  constructor(init) { this.values = new Map(); if (init && typeof init.forEach === "function") init.forEach((value, key) => this.values.set(String(key).toLowerCase(), String(value))); }
  get(name) { return this.values.get(String(name).toLowerCase()) ?? null; }
  set(name, value) { this.values.set(String(name).toLowerCase(), String(value)); }
  has(name) { return this.values.has(String(name).toLowerCase()); }
  forEach(fn) { for (const [key, value] of this.values) fn(value, key); }
}
globalThis.Headers = SimpleHeaders;
const projects = [{id:1,name:"Apollo",open:2},{id:2,name:"Gemini",open:0}];
globalThis.fetch = async input => ({
  ok: true, status: 200, url: String(input), headers: new SimpleHeaders(),
  json: async () => projects, text: async () => JSON.stringify(projects)
});
class SimpleRequest {
  constructor(input, init = {}) {
    this.url = String(input && input.url !== undefined ? input.url : input);
    this.method = String(init.method ?? "GET").toUpperCase();
    this.headers = new SimpleHeaders(init.headers);
  }
}
globalThis.Request = SimpleRequest;
function find(node, name, value) {
  if (node.nodeType === 1 && node.getAttribute && node.getAttribute(name) === value) return node;
  for (let child = node.firstChild; child; child = child.nextSibling) {
    const found = find(child, name, value);
    if (found) return found;
  }
  return null;
}
function collect(node, name, value, out) {
  if (node.nodeType === 1 && node.getAttribute && node.getAttribute(name) === value) out.push(node);
  for (let child = node.firstChild; child; child = child.nextSibling) collect(child, name, value, out);
  return out;
}
const root = doc.createElement("div");
doc.body.appendChild(root);
const {createRoot} = require("react-dom/client");
const {flushSync} = require("react-dom");
const {createElement} = require("react");
const {App} = require("./apps/lib-redux/src/App.tsx");
const {store, added} = require("./apps/lib-redux/src/store.ts");
store.dispatch(added("Alpha"));
store.dispatch(added("Beta"));
const ui = createRoot(root);
flushSync(() => ui.render(createElement(App)));
let counts = find(doc.body, "data-testid", "counts");
print("mounted", counts.getAttribute("data-open"), counts.getAttribute("data-done"), collect(doc.body, "data-testid", "task", []).length);
const done = find(doc.body, "data-testid", "filter-done");
flushSync(() => done.dispatchEvent(new MouseEvent("click", {bubbles:true})));
counts = find(doc.body, "data-testid", "counts");
print("done-filter", done.getAttribute("aria-pressed"), counts.getAttribute("data-open"), counts.getAttribute("data-done"), collect(doc.body, "data-testid", "task", []).length);
const all = find(doc.body, "data-testid", "filter-all");
flushSync(() => all.dispatchEvent(new MouseEvent("click", {bubbles:true})));
const first = collect(doc.body, "data-testid", "task", [])[0];
const toggle = find(first, "data-testid", "toggle");
flushSync(() => toggle.dispatchEvent(new MouseEvent("click", {bubbles:true})));
counts = find(doc.body, "data-testid", "counts");
print("toggled", counts.getAttribute("data-open"), counts.getAttribute("data-done"), toggle.getAttribute("aria-pressed"));
const remove = find(first, "data-testid", "remove");
flushSync(() => remove.dispatchEvent(new MouseEvent("click", {bubbles:true})));
counts = find(doc.body, "data-testid", "counts");
print("removed", counts.getAttribute("data-open"), counts.getAttribute("data-done"), collect(doc.body, "data-testid", "task", []).length);
ui.unmount();
print("unmounted", root.childNodes.length);
}
run();
"#;

const JOTAI: &str = r#"
import { installDOM } from "./packages/@oxreact/dom/src/index.ts";
function run() {
const doc = installDOM(globalThis);
const storageData = new Map();
globalThis.localStorage = {
  getItem: key => storageData.has(key) ? storageData.get(key) : null,
  setItem: (key, value) => { storageData.set(key, String(value)); },
  removeItem: key => { storageData.delete(key); },
  clear: () => storageData.clear(),
  key: index => Array.from(storageData.keys())[index] ?? null,
  get length() { return storageData.size; }
};
globalThis.console = { log: print, error: print, warn: print };
function find(node, name, value) {
  if (node.nodeType === 1 && node.getAttribute && node.getAttribute(name) === value) return node;
  for (let child = node.firstChild; child; child = child.nextSibling) {
    const found = find(child, name, value);
    if (found) return found;
  }
  return null;
}
function collect(node, name, value, out) {
  if (node.nodeType === 1 && node.getAttribute && node.getAttribute(name) === value) out.push(node);
  for (let child = node.firstChild; child; child = child.nextSibling) collect(child, name, value, out);
  return out;
}
const root = doc.createElement("div");
doc.body.appendChild(root);
const {createRoot} = require("react-dom/client");
const {flushSync} = require("react-dom");
const {createElement} = require("react");
const {getDefaultStore} = require("jotai");
const {App} = require("./apps/lib-jotai/src/App.tsx");
const {favoritesAtom} = require("./apps/lib-jotai/src/atoms.ts");
const atoms = getDefaultStore();
atoms.set(favoritesAtom, [1, 3]);
const ui = createRoot(root);
flushSync(() => ui.render(createElement(App)));
const favorite = find(doc.body, "data-testid", "favorite-count");
print("mounted", favorite.textContent, favorite.getAttribute("data-count"), collect(doc.body, "data-testid", "team-All", []).length);
const engineering = find(doc.body, "data-testid", "team-Engineering");
flushSync(() => engineering.dispatchEvent(new MouseEvent("click", {bubbles:true})));
print("team", engineering.getAttribute("aria-pressed"), find(doc.body, "data-testid", "team-All").getAttribute("aria-pressed"));
ui.unmount();
print("unmounted", root.childNodes.length);
}
run();
"#;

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
