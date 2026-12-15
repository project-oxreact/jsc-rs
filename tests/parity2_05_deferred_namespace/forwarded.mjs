import * as self from "./forwarded.mjs";
const p = new Proxy(self, {});
for (const f of [() => p.x, () => "x" in p, () => Reflect.getOwnPropertyDescriptor(p, "x"), () => Object.keys(p), () => Object.values(p), () => { p.x = 2 }, () => Reflect.set(p, "x", 2), () => Object.create(self).x, () => "x" in Object.create(self), () => Object.create(self).hasOwnProperty, () => JSON.stringify(p), () => ({ ...p }), () => Object.assign({}, p), () => Reflect.get(self, "x"), () => self.x, () => Object.getOwnPropertyDescriptor(self, "x")]) {
  try { print(String(f())) } catch (e) { print(e.constructor.name) }
}
export let x = 1; print("end");
