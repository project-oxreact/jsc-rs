// SPDX-License-Identifier: BSD-3-Clause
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
