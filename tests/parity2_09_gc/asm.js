// SPDX-License-Identifier: BSD-3-Clause
// A small module assembler for the programs beside it: the test runs one of them after this.
function leb(n) { const o = []; do { let b = n % 128; n = Math.floor(n / 128); o.push(n ? b | 128 : b); } while (n); return o; }
function sleb(n) { const o = []; for (;;) { let b = n & 127; n >>= 7; if ((n === 0 && !(b & 64)) || (n === -1 && (b & 64))) { o.push(b); return o; } o.push(b | 128); } }
const sec = (id, items) => { if (!items || !items.length) return []; const body = [...leb(items.length), ...items.flat()]; return [id, ...leb(body.length), ...body]; };
const I32 = 0x7f, I64 = 0x7e, F32 = 0x7d, F64 = 0x7c, V128 = 0x7b;
const str = s => [s.length, ...[...s].map(c => c.charCodeAt(0))];
const FT = (p, r) => [0x60, p.length, ...p.flat(), r.length, ...r.flat()];
const STRUCT = fields => [0x5f, fields.length, ...fields.flatMap(([t, m]) => [...[t].flat(), m])];
const ARRAY = (t, m) => [0x5e, ...[t].flat(), m];
// m: {types, funcs: [{type, locals, body, name}], memory, tables, globals, elements, data, datacount, tags, imports, exports}
function module(m) {
    const types = m.types.slice();
    const funcs = m.funcs || [];
    const imports = m.imports || [];
    const nimp = imports.filter(i => i.kind === 0).length;
    const out = [0, 97, 115, 109, 1, 0, 0, 0];
    out.push(...sec(1, types));
    out.push(...sec(2, imports.map(i => [...str(i.module || "m"), ...str(i.name), i.kind, ...i.desc])));
    out.push(...sec(3, funcs.map(f => [f.type])));
    out.push(...sec(4, m.tables));
    out.push(...sec(5, m.memory));
    out.push(...sec(13, m.tags));
    out.push(...sec(6, m.globals));
    const exports = (m.exports || []).concat(funcs.map((f, i) => f.name ? [...str(f.name), 0, ...leb(i + nimp)] : null).filter(Boolean));
    out.push(...sec(7, exports));
    out.push(...sec(9, m.elements));
    if (m.datacount !== undefined) { const b = leb(m.datacount); out.push(12, b.length, ...b); }
    out.push(...sec(10, funcs.map(f => { const b = [...leb((f.locals || []).length), ...(f.locals || []).flat(), ...f.body, 0x0b]; return [...leb(b.length), ...b]; })));
    out.push(...sec(11, m.data));
    return new Uint8Array(out);
}
const clean = e => (e && e.constructor ? e.constructor.name : typeof e) + ": " + String(e && e.message || e).replace(/ \(evaluating.*/s, "");
function t(label, f) { try { const r = f(); print(label + " = " + (typeof r === "bigint" ? r + "n" : Object.is(r, -0) ? "-0" : typeof r === "object" && r !== null ? "object" : String(r))); } catch (e) { print(label + " ! " + clean(e)); } }
function inst(m, imports) { const bytes = module(m); return new WebAssembly.Instance(new WebAssembly.Module(bytes), imports || {}).exports; }
