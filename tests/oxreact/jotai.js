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
