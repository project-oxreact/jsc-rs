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
