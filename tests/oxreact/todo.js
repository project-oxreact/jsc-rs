// SPDX-License-Identifier: BSD-3-Clause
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
