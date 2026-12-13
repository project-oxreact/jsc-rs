// SPDX-License-Identifier: BSD-3-Clause
//! `ArrayBuffer` and the numeric typed arrays in compiled scripts: constructors, lengths and
//! indexed reads and writes on traced heap objects with shared, bounded storage. The live tests
//! compare the real shell with the pinned native one.
//!
//! ```text
//! NATIVE_JSC=<path to jsc> WEBKIT_RELEASE=<release dir> \
//!     cargo test --test typed_vm -- --include-ignored
//! ```

use jsc_rs::compiler::{Error as CompileError, Script, compile};
use jsc_rs::interpreter::Error;
use std::process::Command;

/// The programs both shells run, one independent statement per line, and what the pinned native
/// shell printed for them.
const CORPUS: &str = include_str!("typed_vm/corpus.js");
const GOLDEN: &str = include_str!("typed_vm/corpus.golden");

const SHARED_BYTES: &str = r"let b = new ArrayBuffer(8);
          let x = new Uint8Array(b), y = new Uint16Array(b), z = new Float32Array(b, 4);
          let w = new Uint8Array(b, 2, 3);
          y[0] = 0x0102; z[0] = 1; w[0] = 255;
          print(x, y, z, w, w.byteOffset, w.length, z.byteOffset, z.byteLength);
          print(x.buffer === b, y.buffer === b, w.buffer === z.buffer, x.buffer === x.buffer);
          let c = new Uint8Array(x); c[0] = 9;
          print(x[0], c[0], c.buffer === b);";

const CONVERSIONS: &str = r"let i8 = new Int8Array(3), u8 = new Uint8Array(3), c = new Uint8ClampedArray(7);
          i8[0] = 128; i8[1] = -129; i8[2] = 255.9;
          u8[0] = -1; u8[1] = 256.5; u8[2] = '7';
          c[0] = 0.5; c[1] = 1.5; c[2] = 2.5; c[3] = 254.5; c[4] = 255.5; c[5] = NaN; c[6] = -Infinity;
          let f = new Float32Array(2); f[0] = 16777217; f[1] = 0.1;
          let h = new Float16Array(2); h[0] = 65520; h[1] = 0.1;
          let d = new Float64Array(2); d[0] = -0; d[1] = NaN;
          print(i8, u8, c); print(f, h); print(1 / d[0], d[1]);";

const INDEXED_ACCESS: &str = r"let a = new Uint8Array([1, 2, 3, 4]);
          print(a[0], a[4], a[-1], a[1.5], a['1'], a['01'], a['-0'], a[NaN], a['Infinity']);
          a[4] = 9; a[-1] = 9; a[1.5] = 9; a['02'] = 7; a.x = 5;
          print(a, a.x, a['02'], a.length);
          print(1 in a, 4 in a, '01' in a, 'length' in a, 'x' in a, 'push' in a, 'fill' in a);
          print(delete a[1], delete a[9], delete a.x, a[1], 'x' in a);";

const STRICT_CODE: &str = r"function strictly() {
              'use strict';
              let a = new Uint8Array(3), b = new ArrayBuffer(3);
              a[10] = 1; a[-1] = 2; print(a, delete a[10]);
              try { delete a[1] } catch (e) { print(e.name + ': ' + e.message) }
              try { a.length = 9 } catch (e) { print(e.name + ': ' + e.message) }
              try { a.buffer = b } catch (e) { print(e.name + ': ' + e.message) }
              try { b.byteLength = 9 } catch (e) { print(e.name + ': ' + e.message) }
          }
          strictly();
          let s = new Uint8Array(3); s.length = 9; s.byteOffset = 1; s[0] = 4;
          print(s.length, s.byteOffset, s);";

const ASSIGN: &str = r"function show(name, f) {
              try { print(name, f()); }
              catch (e) { print(name, e.name + ': ' + e.message); }
          }
          show('basic', function () {
              var a = new Uint8Array([1, 2, 3]);
              var r = Object.assign(a, {0: 9, 1: 300, 2: -1});
              return [r === a, a[0], a[1], a[2], a.length, a[3]].join(' ');
          });
          show('named-symbol', function () {
              var a = new Uint8Array(2), k = Symbol('k'), src = {x: 1};
              src[k] = 2;
              var r = Object.assign(a, src);
              var dx = Object.getOwnPropertyDescriptor(a, 'x');
              var dk = Object.getOwnPropertyDescriptor(a, k);
              return [r === a, a.x, a[k], 'x' in a, k in a, dx.writable, dx.enumerable, dx.configurable,
                  dk.value === 2, dk.writable, dk.enumerable, dk.configurable].join(' ');
          });
          show('out-of-bounds', function () {
              var a = new Uint8Array([1, 2]);
              var r = Object.assign(a, {2: 9, 3: 'x'});
              return [r === a, a[1], a[2], a[3], '2' in a, '3' in a,
                  Object.getOwnPropertyDescriptor(a, '2') === undefined].join(' ');
          });
          show('canonical', function () {
              var a = new Uint8Array([1, 2]);
              Object.assign(a, {'1.5': 5, '-0': 6, 'NaN': 7, '01': 8, '-1': 9});
              return [a['1.5'], a['-0'], a['NaN'], a['01'], a['-1'],
                  '1.5' in a, '-0' in a, 'NaN' in a, '01' in a, '-1' in a].join(' ');
          });
          show('readonly-length', function () {
              var a = new Uint8Array(2);
              try { Object.assign(a, {length: 5}); return 'no'; }
              catch (e) { return [e.name, e.message, a.length].join(' '); }
          });
          show('typed-source', function () {
              var a = new Uint8Array(3);
              var r = Object.assign(a, new Uint8Array([4, 5]));
              return [r === a, a[0], a[1], a[2]].join(' ');
          });
          show('typed-source-oob', function () {
              var a = new Uint8Array(2);
              Object.assign(a, new Uint8Array([4, 5, 6]));
              return [a[0], a[1], a[2], '2' in a].join(' ');
          });
          show('u8-bigint', function () {
              var a = new Uint8Array(2);
              try { Object.assign(a, {0: 5n}); return 'no'; }
              catch (e) { return [e.name, e.message, a[0]].join(' '); }
          });
          show('u8-bigint-oob', function () {
              var a = new Uint8Array(1);
              try { Object.assign(a, {1: 5n}); return 'no'; }
              catch (e) { return [e.name, e.message, a[0]].join(' '); }
          });
          show('bigint-basic', function () {
              var a = new BigInt64Array([1n, 2n]);
              var r = Object.assign(a, {0: 5n, 1: -1n});
              return [r === a, a[0], a[1]].join(' ');
          });
          show('biguint-basic', function () {
              var a = new BigUint64Array([1n, 2n]);
              Object.assign(a, {0: -1n, 1: 5n});
              return [a[0], a[1]].join(' ');
          });
          show('bigint-number', function () {
              var a = new BigInt64Array(2);
              try { Object.assign(a, {0: 5}); return 'no'; }
              catch (e) { return [e.name, e.message, a[0]].join(' '); }
          });
          show('bigint-oob-number', function () {
              var a = new BigInt64Array([1n]);
              try { Object.assign(a, {1: 5}); return 'no'; }
              catch (e) { return [e.name, e.message, a[0]].join(' '); }
          });
          show('bigint-oob-bigint', function () {
              var a = new BigInt64Array([1n]);
              var r = Object.assign(a, {1: 5n});
              return [r === a, a[0], a[1], '1' in a].join(' ');
          });
          show('bigint-named-symbol', function () {
              var a = new BigInt64Array([1n]), k = Symbol('k'), src = {x: 2};
              src[k] = 3n;
              Object.assign(a, src);
              return [a[0], a.x, a[k], 'x' in a, k in a,
                  Object.getOwnPropertyDescriptor(a, k).value === 3n].join(' ');
          });
          show('resized-shrink', function () {
              var b = new ArrayBuffer(4, {maxByteLength: 8});
              var a = new Uint8Array(b, 0, 4);
              b.resize(2);
              var r = Object.assign(a, {0: 9, 4: 8});
              return [r === a, a[0], a.length, '0' in a, '4' in a].join(' ');
          });
          show('detached', function () {
              var b = new ArrayBuffer(4), a = new Uint8Array(b);
              b.transfer();
              var r = Object.assign(a, {0: 9, x: 1});
              return [r === a, a[0], a.length, '0' in a, a.x, 'x' in a].join(' ');
          });
          show('detached-bigint', function () {
              var b = new ArrayBuffer(8), a = new BigInt64Array(b);
              b.transfer();
              try { Object.assign(a, {0: 5}); return 'no'; }
              catch (e) { return [e.name, e.message, a[0]].join(' '); }
          });";

const ASSIGN_SOURCES: &str = r"function show(name, f) {
              try { print(name, f()); }
              catch (e) { print(name, e.name + ': ' + e.message); }
          }
          show('basic', function () {
              var a = new Uint8Array([7, 8]), k = Symbol('k');
              a.x = 9;
              a[k] = 10;
              var t = Object.assign({}, a);
              return [t[0], t[1], t.x, t[k], Object.getOwnPropertySymbols(t)[0] === k].join(' ');
          });
          show('bigint', function () {
              var a = new BigInt64Array([1n, -2n]), k = Symbol('k');
              a.x = 3n;
              a[k] = 4n;
              var t = Object.assign({}, a);
              return [t[0], t[1], t.x, t[k], typeof t[0], Object.getOwnPropertySymbols(t)[0] === k].join(' ');
          });
          show('order', function () {
              var a = new Uint8Array([1, 2]), k = Symbol('k'), log = [];
              a.x = 3;
              a[k] = 4;
              var t = {};
              Object.defineProperty(t, '0', {set: function (v) { log.push('0=' + v); }, configurable: true});
              Object.defineProperty(t, '1', {set: function (v) { log.push('1=' + v); }, configurable: true});
              Object.defineProperty(t, 'x', {set: function (v) { log.push('x=' + v); }, configurable: true});
              Object.defineProperty(t, k, {set: function (v) { log.push('sym=' + v); }, configurable: true});
              Object.assign(t, a);
              return log.join(',');
          });
          show('named-order', function () {
              var a = new Uint8Array([1]), k = Symbol('k'), log = [];
              a.x = 3; a['01'] = 4; a[k] = 5;
              var t = {};
              Object.defineProperty(t, '0', {set: function (v) { log.push('0=' + v); }, configurable: true});
              Object.defineProperty(t, 'x', {set: function (v) { log.push('x=' + v); }, configurable: true});
              Object.defineProperty(t, '01', {set: function (v) { log.push('01=' + v); }, configurable: true});
              Object.defineProperty(t, k, {set: function (v) { log.push('sym=' + v); }, configurable: true});
              Object.assign(t, a);
              return log.join(',');
          });
          show('symbol-first-order', function () {
              var a = new Uint8Array([1]), k = Symbol('k'), log = [];
              a[k] = 2; a.x = 3;
              var t = {};
              Object.defineProperty(t, '0', {set: function (v) { log.push('0=' + v); }, configurable: true});
              Object.defineProperty(t, 'x', {set: function (v) { log.push('x=' + v); }, configurable: true});
              Object.defineProperty(t, k, {set: function (v) { log.push('sym=' + v); }, configurable: true});
              Object.assign(t, a);
              return log.join(',');
          });
          show('shrink-during', function () {
              var b = new ArrayBuffer(4, {maxByteLength: 8}), a = new Uint8Array(b);
              a[0] = 1; a[1] = 2; a[2] = 3; a[3] = 4; a.x = 5;
              var k = Symbol('k'); a[k] = 6;
              var log = [], t = {};
              Object.defineProperty(t, '0', {set: function (v) { log.push('0=' + v); b.resize(2); }, configurable: true});
              Object.defineProperty(t, '1', {set: function (v) { log.push('1=' + v); }, configurable: true});
              Object.defineProperty(t, '2', {set: function (v) { log.push('2=' + v); }, configurable: true});
              Object.defineProperty(t, '3', {set: function (v) { log.push('3=' + v); }, configurable: true});
              Object.defineProperty(t, 'x', {set: function (v) { log.push('x=' + v); }, configurable: true});
              Object.defineProperty(t, k, {set: function (v) { log.push('sym=' + v); }, configurable: true});
              Object.assign(t, a);
              return [log.join(','), a.length, a.x, a[k]].join(' | ');
          });
          show('oob-shrink-during', function () {
              var b = new ArrayBuffer(4, {maxByteLength: 8}), a = new Uint8Array(b, 0, 4);
              a[0] = 1; a[1] = 2; a[2] = 3; a[3] = 4;
              var log = [], t = {};
              Object.defineProperty(t, '0', {set: function (v) { log.push('0=' + v); b.resize(2); }, configurable: true});
              Object.defineProperty(t, '1', {set: function (v) { log.push('1=' + v); }, configurable: true});
              Object.defineProperty(t, '2', {set: function (v) { log.push('2=' + v); }, configurable: true});
              Object.defineProperty(t, '3', {set: function (v) { log.push('3=' + v); }, configurable: true});
              Object.assign(t, a);
              return [log.join(','), a.length, '0' in a].join(' | ');
          });
          show('grow-during', function () {
              var b = new ArrayBuffer(2, {maxByteLength: 8}), a = new Uint8Array(b);
              a[0] = 1; a[1] = 2;
              var log = [], t = {};
              Object.defineProperty(t, '0', {set: function (v) { log.push('0=' + v); b.resize(4); a[2] = 3; a[3] = 4; }, configurable: true});
              Object.defineProperty(t, '1', {set: function (v) { log.push('1=' + v); }, configurable: true});
              Object.defineProperty(t, '2', {set: function (v) { log.push('2=' + v); }, configurable: true});
              Object.defineProperty(t, '3', {set: function (v) { log.push('3=' + v); }, configurable: true});
              Object.assign(t, a);
              return [log.join(','), a.length].join(' | ');
          });
          show('detach-during', function () {
              var b = new ArrayBuffer(4), a = new Uint8Array(b), k = Symbol('k');
              a[0] = 1; a[1] = 2; a.x = 3; a[k] = 4;
              var log = [], t = {};
              Object.defineProperty(t, '0', {set: function (v) { log.push('0=' + v); b.transfer(); }, configurable: true});
              Object.defineProperty(t, '1', {set: function (v) { log.push('1=' + v); }, configurable: true});
              Object.defineProperty(t, 'x', {set: function (v) { log.push('x=' + v); }, configurable: true});
              Object.defineProperty(t, k, {set: function (v) { log.push('sym=' + v); }, configurable: true});
              Object.assign(t, a);
              return [log.join(','), a.length, a.x, a[k]].join(' | ');
          });
          show('bigint-detach-during', function () {
              var b = new ArrayBuffer(16), a = new BigInt64Array(b), k = Symbol('k');
              a[0] = 1n; a[1] = 2n; a.x = 3n; a[k] = 4n;
              var log = [], t = {};
              Object.defineProperty(t, '0', {set: function (v) { log.push('0=' + v); b.transfer(); }, configurable: true});
              Object.defineProperty(t, '1', {set: function (v) { log.push('1=' + v); }, configurable: true});
              Object.defineProperty(t, 'x', {set: function (v) { log.push('x=' + v); }, configurable: true});
              Object.defineProperty(t, k, {set: function (v) { log.push('sym=' + v); }, configurable: true});
              Object.assign(t, a);
              return log.join(',');
          });
          show('detach-start', function () {
              var b = new ArrayBuffer(4), a = new Uint8Array(b), k = Symbol('k');
              a[0] = 1; a.x = 2; a[k] = 3;
              b.transfer();
              var t = Object.assign({}, a);
              return [t[0], t.x, t[k], Object.getOwnPropertySymbols(t)[0] === k].join(' ');
          });
          show('shrink-start', function () {
              var b = new ArrayBuffer(4, {maxByteLength: 8}), a = new Uint8Array(b);
              a[0] = 1; a[1] = 2; a[2] = 3; a[3] = 4;
              b.resize(2);
              var t = Object.assign({}, a);
              return [t[0], t[1], t[2], t[3]].join(' ');
          });
          show('delete-named-during', function () {
              var a = new Uint8Array([1]), k = Symbol('k'), log = [];
              a.x = 2; a[k] = 3;
              var t = {};
              Object.defineProperty(t, '0', {set: function (v) { log.push('0=' + v); delete a.x; }, configurable: true});
              Object.defineProperty(t, 'x', {set: function (v) { log.push('x=' + v); }, configurable: true});
              Object.defineProperty(t, k, {set: function (v) { log.push('sym=' + v); }, configurable: true});
              Object.assign(t, a);
              return log.join(',');
          });
          show('bigint-shrink-during', function () {
              var b = new ArrayBuffer(32, {maxByteLength: 64}), a = new BigInt64Array(b);
              a[0] = 1n; a[1] = 2n; a[2] = 3n; a[3] = 4n;
              var log = [], t = {};
              Object.defineProperty(t, '0', {set: function (v) { log.push('0=' + v); b.resize(16); }, configurable: true});
              Object.defineProperty(t, '1', {set: function (v) { log.push('1=' + v); }, configurable: true});
              Object.defineProperty(t, '2', {set: function (v) { log.push('2=' + v); }, configurable: true});
              Object.defineProperty(t, '3', {set: function (v) { log.push('3=' + v); }, configurable: true});
              Object.assign(t, a);
              return [log.join(','), a.length].join(' | ');
          });";

const ASSIGN_VIEWS: &str = r"function show(name, f) {
              try { print(name, f()); }
              catch (e) { print(name, e.name + ': ' + e.message); }
          }
          function desc(o, k) {
              var x = Object.getOwnPropertyDescriptor(o, k);
              return x ? [typeof x.value === 'undefined' ? 'undef' : x.value,
                  x.writable, x.enumerable, x.configurable].join(',') : 'none';
          }
          show('ab-target', function () {
              var b = new ArrayBuffer(4);
              var r = Object.assign(b, {x: 1, 0: 7, '01': 8});
              return [r === b, b.x, b[0], b['01'], desc(b, 'x'), desc(b, '0')].join('|');
          });
          show('ab-symbol', function () {
              var b = new ArrayBuffer(4), k = Symbol('k'), s = {x: 1};
              s[k] = 2;
              var r = Object.assign(b, s);
              return [r === b, b.x, b[k], k in b, desc(b, k).value === 2].join('|');
          });
          show('ab-byteLength', function () {
              var b = new ArrayBuffer(4);
              try { Object.assign(b, {byteLength: 2}); return 'no'; }
              catch (e) { return [e.name, e.message, b.byteLength].join('|'); }
          });
          show('ab-resizable-readonly', function () {
              var b = new ArrayBuffer(4, {maxByteLength: 8});
              try { Object.assign(b, {resizable: true, maxByteLength: 2, detached: true}); return 'no'; }
              catch (e) { return [e.name, e.message, b.resizable, b.maxByteLength, b.detached].join('|'); }
          });
          show('dv-target', function () {
              var d = new DataView(new ArrayBuffer(4));
              var r = Object.assign(d, {x: 1, 0: 7, '01': 8});
              return [r === d, d.x, d[0], d['01'], desc(d, 'x'), desc(d, '0')].join('|');
          });
          show('dv-symbol', function () {
              var d = new DataView(new ArrayBuffer(4)), k = Symbol('k'), s = {x: 1};
              s[k] = 2;
              var r = Object.assign(d, s);
              return [r === d, d.x, d[k], k in d, desc(d, k).value === 2].join('|');
          });
          show('dv-byteLength', function () {
              var d = new DataView(new ArrayBuffer(4));
              try { Object.assign(d, {byteLength: 2}); return 'no'; }
              catch (e) { return [e.name, e.message, d.byteLength].join('|'); }
          });
          show('dv-byteOffset-buffer', function () {
              var d = new DataView(new ArrayBuffer(4));
              try { Object.assign(d, {byteOffset: 2, buffer: null}); return 'no'; }
              catch (e) { return [e.name, e.message, d.byteOffset, d.buffer.byteLength].join('|'); }
          });
          show('ab-source', function () {
              var b = new ArrayBuffer(4), k = Symbol('k');
              b.x = 1; b[0] = 2; b['01'] = 3; b[k] = 4;
              var t = Object.assign({}, b);
              return [t.x, t[0], t['01'], t[k], t.byteLength,
                  Object.getOwnPropertySymbols(t)[0] === k].join('|');
          });
          show('dv-source', function () {
              var d = new DataView(new ArrayBuffer(4)), k = Symbol('k');
              d.x = 1; d[0] = 2; d['01'] = 3; d[k] = 4;
              var t = Object.assign({}, d);
              return [t.x, t[0], t['01'], t[k], t.byteLength,
                  Object.getOwnPropertySymbols(t)[0] === k].join('|');
          });
          show('ab-source-detached', function () {
              var b = new ArrayBuffer(4), k = Symbol('k');
              b.x = 1; b[k] = 2;
              b.transfer();
              var t = Object.assign({}, b);
              return [t.x, t[k], t.byteLength, Object.getOwnPropertySymbols(t)[0] === k].join('|');
          });
          show('dv-source-detached', function () {
              var b = new ArrayBuffer(4), d = new DataView(b), k = Symbol('k');
              d.x = 1; d[k] = 2;
              b.transfer();
              var t = Object.assign({}, d);
              return [t.x, t[k], t.byteLength, Object.getOwnPropertySymbols(t)[0] === k].join('|');
          });
          show('ab-target-detached', function () {
              var b = new ArrayBuffer(4);
              b.transfer();
              var r = Object.assign(b, {x: 1});
              return [r === b, b.x, b.byteLength].join('|');
          });
          show('dv-target-detached', function () {
              var b = new ArrayBuffer(4), d = new DataView(b);
              b.transfer();
              try { Object.assign(d, {x: 1, byteLength: 2}); return 'no'; }
              catch (e) { return [e.name, e.message, d.x].join('|'); }
          });
          show('ab-target-setter', function () {
              var log = [];
              Object.defineProperty(Object.prototype, 'abx', {set: function (v) { log.push('x' + v); this.y = v; }, configurable: true});
              try {
                  var b = new ArrayBuffer(4);
                  var r = Object.assign(b, {abx: 1, a: 2});
                  return [r === b, log.join('+'), b.y, b.a].join('|');
              } finally { delete Object.prototype.abx; }
          });
          show('dv-target-setter', function () {
              var log = [];
              Object.defineProperty(Object.prototype, 'dvx', {set: function (v) { log.push('x' + v); this.y = v; }, configurable: true});
              try {
                  var d = new DataView(new ArrayBuffer(4));
                  var r = Object.assign(d, {dvx: 1, a: 2});
                  return [r === d, log.join('+'), d.y, d.a].join('|');
              } finally { delete Object.prototype.dvx; }
          });
          show('ab-throwing-setter', function () {
              var log = [];
              Object.defineProperty(Object.prototype, 'abbad', {set: function (v) { log.push('bad' + v); throw new RangeError('set'); }, configurable: true});
              try {
                  var b = new ArrayBuffer(4);
                  try { Object.assign(b, {a: 1, abbad: 2}); return 'no'; }
                  catch (e) { return [e.name, e.message, log.join('+'), b.a].join('|'); }
              } finally { delete Object.prototype.abbad; }
          });
          show('dv-throwing-symbol-setter', function () {
              var k = Symbol('k'), log = [];
              Object.defineProperty(Object.prototype, k, {set: function (v) { log.push('k'); throw new Error('sym'); }, configurable: true});
              try {
                  var d = new DataView(new ArrayBuffer(4)), s = {};
                  s[k] = 2;
                  Object.assign(d, s);
                  return 'no';
              } finally { delete Object.prototype[k]; }
          });
          show('ab-source-detach-during', function () {
              var b = new ArrayBuffer(4), k = Symbol('k'), log = [];
              b.x = 1; b[k] = 2;
              var t = {};
              Object.defineProperty(t, 'x', {set: function (v) { log.push('x=' + v); b.transfer(); }, configurable: true});
              Object.defineProperty(t, k, {set: function (v) { log.push('sym=' + v); }, configurable: true});
              Object.assign(t, b);
              return [log.join(','), b.byteLength].join(' | ');
          });
          show('dv-source-detach-during', function () {
              var b = new ArrayBuffer(4), d = new DataView(b), k = Symbol('k'), log = [];
              d.x = 1; d[k] = 2;
              var t = {};
              Object.defineProperty(t, 'x', {set: function (v) { log.push('x=' + v); b.transfer(); }, configurable: true});
              Object.defineProperty(t, k, {set: function (v) { log.push('sym=' + v); }, configurable: true});
              Object.assign(t, d);
              return [log.join(','), b.byteLength].join(' | ');
          });
          show('ab-own-setter', function () {
              var b = new ArrayBuffer(4), log = [];
              Reflect.defineProperty(b, 'x', {set: function (v) { log.push('x' + v); this.y = v; }, configurable: true});
              var r = Object.assign(b, {x: 1, a: 2});
              return [r === b, log.join('+'), b.y, b.a,
                  Object.getOwnPropertyDescriptor(b, 'x').set !== undefined].join('|');
          });
          show('dv-own-symbol-setter', function () {
              var d = new DataView(new ArrayBuffer(4)), k = Symbol('k'), log = [];
              Reflect.defineProperty(d, k, {set: function (v) { log.push('k' + v); this.y = v; }, configurable: true});
              var s = {}; s[k] = 3;
              var r = Object.assign(d, s);
              return [r === d, log.join('+'), d.y, Object.getOwnPropertyDescriptor(d, k).value].join('|');
          });
          show('ab-own-throwing-setter', function () {
              var b = new ArrayBuffer(4), log = [];
              Reflect.defineProperty(b, 'bad', {set: function (v) { log.push('bad' + v); throw new RangeError('set'); }, configurable: true});
              try { Object.assign(b, {a: 1, bad: 2}); return 'no'; }
              catch (e) { return [e.name, e.message, log.join('+'), b.a].join('|'); }
          });
          show('dv-own-getter-only', function () {
              var d = new DataView(new ArrayBuffer(4));
              Reflect.defineProperty(d, 'ro', {get: function () { return 1; }, configurable: true});
              try { Object.assign(d, {ro: 2}); return 'no'; }
              catch (e) { return [e.name, e.message].join('|'); }
          });
          show('order', function () {
              var b = new ArrayBuffer(2), k = Symbol('k'), log = [];
              b[0] = 1; b.x = 2; b['01'] = 3; b[k] = 4;
              var t = {};
              Object.defineProperty(t, '0', {set: function (v) { log.push('0=' + v); }, configurable: true});
              Object.defineProperty(t, 'x', {set: function (v) { log.push('x=' + v); }, configurable: true});
              Object.defineProperty(t, '01', {set: function (v) { log.push('01=' + v); }, configurable: true});
              Object.defineProperty(t, k, {set: function (v) { log.push('sym=' + v); }, configurable: true});
              Object.assign(t, b);
              return log.join(',');
          });";

const RESIZABLE: &str = r"let r = new ArrayBuffer(4, {maxByteLength: 16});
          let t = new Uint8Array(r), f = new Uint8Array(r, 0, 4), o = new Uint8Array(r, 2);
          let w = new Uint16Array(r);
          print(r.resizable, r.maxByteLength, t.length, f.length, o.length, w.length);
          r.resize(8); print(t.length, f.length, o.length, w.length, r.byteLength);
          r.resize(2); print(t.length, f.length, o.length, w.length, f.byteLength, f.byteOffset);
          r.resize(3); print(t.length, f.length, o.length, w.length, o.byteOffset);
          f[0] = 9; print(f[0], 0 in f);
          r.resize(16); print(t.length, f.length, o.length, w.length);
          try { r.resize(17) } catch (e) { print(e.name + ': ' + e.message) }
          try { new ArrayBuffer(1).resize(1) } catch (e) { print(e.name + ': ' + e.message) }";

const CONSTRUCTOR_ERRORS: &str = r"function attempt(x) { return x }
          try { new Uint8Array(-1) } catch (e) { print(e.name + ': ' + e.message) }
          try { new Uint8Array(Infinity) } catch (e) { print(e.name + ': ' + e.message) }
          try { new ArrayBuffer(-1) } catch (e) { print(e.name + ': ' + e.message) }
          try { Uint8Array(1) } catch (e) { print(e.name + ': ' + e.message) }
          try { ArrayBuffer(1) } catch (e) { print(e.name + ': ' + e.message) }
          try { new Int16Array(new ArrayBuffer(8), 1) } catch (e) { print(e.name + ': ' + e.message) }
          try { new Int16Array(new ArrayBuffer(7)) } catch (e) { print(e.name + ': ' + e.message) }
          try { new Int16Array(new ArrayBuffer(8), 2, 5) } catch (e) { print(e.name + ': ' + e.message) }
          try { new Int16Array(new ArrayBuffer(8), 10) } catch (e) { print(e.name + ': ' + e.message) }
          try { new ArrayBuffer(8, {maxByteLength: 4}) } catch (e) { print(e.name + ': ' + e.message) }
          try { new ArrayBuffer(2 ** 35) } catch (e) { print(e.name + ': ' + e.message) }
          try { new Uint8Array(2 ** 34 + 1) } catch (e) { print(e.name + ': ' + e.message) }";

const TEXT_CONVERSIONS: &str = r"let a = new Uint8Array([1, 2]), one = new Uint8Array([5]), none = new Uint8Array(0);
          print(String(a), a + '', `${a}`, [a, one].join('|'), a == '1,2', one * 2, +none, +a);
          print(new ArrayBuffer(1) + '', String(new ArrayBuffer(2)), a.toString(), one.valueOf() === one);";

const COLLECTIONS: &str = r"let keep = new Uint8Array(8); keep[3] = 77; let kb = keep.buffer;
          let held = {}; held.v = new Int16Array(4); held.v[2] = -3;
          let list = [new Uint8Array(2), new Float32Array(2)]; list[1][1] = 1.5;
          let stale = 0;
          for (let i = 0; i < 400; ++i) {
              let t = new Float64Array(1 << 12); t[i] = i;
              let b = new ArrayBuffer(1 << 16);
              let o = {n: i};
              if (o.length !== undefined || o.byteLength !== undefined || o[0] !== undefined) ++stale;
              if (!isNaN(o - 0)) ++stale;
          }
          print(keep[3], keep.buffer === kb, new Uint8Array(kb)[3], held.v[2], held.v.buffer.byteLength,
                list[1][1], list[0].length, stale);";

const IS_VIEW: &str =
    "print(ArrayBuffer.isView(new Uint8Array(1)), ArrayBuffer.isView(new ArrayBuffer(1)),
                ArrayBuffer.isView([]), ArrayBuffer.isView({}), ArrayBuffer.isView(),
                typeof new Uint8Array(1), typeof new ArrayBuffer(1), typeof Uint8Array,
                Array.isArray(new Uint8Array(1)))";

const CHURN: &str = r"for (let i = 0; i < 300; ++i) { let b = new ArrayBuffer(1 << 20); b[0] = i; }
          let kept = [];
          for (let i = 0; i < 7; ++i) kept.push(new ArrayBuffer(1 << 24));
          print(kept.length, kept[6].byteLength);";

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

/// The lines `print` produced, with the arguments joined by spaces.
fn lines(source: &str) -> Vec<String> {
    let mut out = Vec::new();
    script(source)
        .execute_value_with_output(100_000_000, |args| {
            out.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        })
        .unwrap();
    out
}

fn compile_error(source: &str) -> CompileError {
    compile(&source.encode_utf16().collect::<Vec<_>>())
        .err()
        .unwrap_or_else(|| panic!("{source} compiled"))
}

#[test]
fn the_corpus_prints_what_the_native_shell_printed() {
    let out = lines(CORPUS);
    let expected: Vec<&str> = GOLDEN.lines().collect();
    assert_eq!(out.len(), expected.len());
    for (index, (got, want)) in out.iter().zip(&expected).enumerate() {
        assert_eq!(got, want, "output line {}", index + 1);
    }
    assert!(expected.len() > 300, "{} lines", expected.len());
}

#[test]
fn views_over_one_buffer_share_its_bytes() {
    let out = lines(SHARED_BYTES);
    assert_eq!(
        out,
        [
            "2,1,255,0,0,0,128,63 258,255,0,16256 1 255,0,0 2 3 4 4",
            "true true true true",
            "2 9 false",
        ]
    );
}

#[test]
fn elements_convert_as_their_type_requires() {
    let out = lines(CONVERSIONS);
    assert_eq!(
        out,
        [
            "-128,127,-1 255,0,7 0,2,2,254,255,0,0",
            "16777216,0.10000000149011612 Infinity,0.0999755859375",
            "-Infinity NaN",
        ]
    );
}

#[test]
fn integer_indexed_access_follows_the_exotic_rules() {
    let out = lines(INDEXED_ACCESS);
    assert_eq!(
        out,
        [
            "1 undefined undefined undefined 2 undefined undefined undefined undefined",
            "1,2,3,4 5 7 4",
            "true false false true true false true",
            "false true true 2 false",
        ]
    );
}

#[test]
fn strict_code_throws_where_the_native_shell_throws() {
    let out = lines(STRICT_CODE);
    assert_eq!(
        out,
        [
            "0,0,0 true",
            "TypeError: Unable to delete property.",
            "TypeError: Attempted to assign to readonly property.",
            "TypeError: Attempted to assign to readonly property.",
            "TypeError: Attempted to assign to readonly property.",
            "3 0 4,0,0",
        ]
    );
}

#[test]
fn object_assign_writes_typed_array_targets() {
    let out = lines(ASSIGN);
    assert_eq!(
        out,
        [
            "basic true 9 44 255 3 ",
            "named-symbol true 1 2 true true true true true true true true true",
            "out-of-bounds true 2   false false true",
            "canonical    8  false false false true false",
            "readonly-length TypeError Attempted to assign to readonly property. 2",
            "typed-source true 4 5 0",
            "typed-source-oob 4 5  false",
            "u8-bigint TypeError Conversion from 'BigInt' to 'number' is not allowed. 0",
            "u8-bigint-oob TypeError Conversion from 'BigInt' to 'number' is not allowed. 0",
            "bigint-basic true 5 -1",
            "biguint-basic 18446744073709551615 5",
            "bigint-number TypeError Invalid argument type in ToBigInt operation 0",
            "bigint-oob-number TypeError Invalid argument type in ToBigInt operation 1",
            "bigint-oob-bigint true 1  false",
            "bigint-named-symbol 1 2 3 true true true",
            "resized-shrink true  0 false false",
            "detached true  0 false 1 true",
            "detached-bigint TypeError Invalid argument type in ToBigInt operation ",
        ]
    );
}

/// The pinned shell prints the same assigned elements, named properties, symbol
/// keys, conversions and out-of-bounds results.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn object_assign_matches_native() {
    let expected = compare_with_native("assign", ASSIGN);
    assert_eq!(expected.lines().count(), 18);
}

#[test]
fn object_assign_reads_typed_array_sources() {
    let out = lines(ASSIGN_SOURCES);
    assert_eq!(
        out,
        [
            "basic 7 8 9 10 true",
            "bigint 1 -2 3 4 bigint true",
            "order 0=1,1=2,x=3,sym=4",
            "named-order 0=1,x=3,01=4,sym=5",
            "symbol-first-order 0=1,x=3,sym=2",
            "shrink-during 0=1,1=2,x=5,sym=6 | 2 | 5 | 6",
            "oob-shrink-during 0=1 | 0 | false",
            "grow-during 0=1,1=2 | 4",
            "detach-during 0=1,x=3,sym=4 | 0 | 3 | 4",
            "bigint-detach-during 0=1,x=3,sym=4",
            "detach-start  2 3 true",
            "shrink-start 1 2  ",
            "delete-named-during 0=1,sym=3",
            "bigint-shrink-during 0=1,1=2 | 2",
        ]
    );
}

/// The pinned shell resolves the same index snapshot against the current view
/// length after a target setter detaches or resizes the source buffer.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn object_assign_sources_match_native() {
    let expected = compare_with_native("assign-sources", ASSIGN_SOURCES);
    assert_eq!(expected.lines().count(), 14);
}

#[test]
fn object_assign_reads_and_writes_view_objects() {
    let out = lines(ASSIGN_VIEWS);
    assert_eq!(
        out,
        [
            "ab-target true|1|7|8|1,true,true,true|7,true,true,true",
            "ab-symbol true|1|2|true|false",
            "ab-byteLength TypeError|Attempted to assign to readonly property.|4",
            "ab-resizable-readonly TypeError|Attempted to assign to readonly property.|true|8|false",
            "dv-target true|1|7|8|1,true,true,true|7,true,true,true",
            "dv-symbol true|1|2|true|false",
            "dv-byteLength TypeError|Attempted to assign to readonly property.|4",
            "dv-byteOffset-buffer TypeError|Attempted to assign to readonly property.|0|4",
            "ab-source 1|2|3|4||true",
            "dv-source 1|2|3|4||true",
            "ab-source-detached 1|2||true",
            "dv-source-detached 1|2||true",
            "ab-target-detached true|1|0",
            "dv-target-detached TypeError|Attempted to assign to readonly property.|1",
            "ab-target-setter true|x1|1|2",
            "dv-target-setter true|x1|1|2",
            "ab-throwing-setter RangeError|set|bad2|1",
            "dv-throwing-symbol-setter Error: sym",
            "ab-source-detach-during x=1,sym=2 | 0",
            "dv-source-detach-during x=1,sym=2 | 0",
            "ab-own-setter true|x1|1|2|true",
            "dv-own-symbol-setter true|k3|3|",
            "ab-own-throwing-setter RangeError|set|bad2|1",
            "dv-own-getter-only TypeError|Attempted to assign to readonly property.",
            "order 0=1,x=2,01=3,sym=4",
        ]
    );
}

/// The pinned shell treats `DataView` and `ArrayBuffer` as ordinary expando
/// targets and sources while keeping their layout accessors read-only.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn object_assign_views_match_native() {
    let expected = compare_with_native("assign-views", ASSIGN_VIEWS);
    assert_eq!(expected.lines().count(), 25);
}

#[test]
fn views_follow_a_resizable_buffer() {
    let out = lines(RESIZABLE);
    assert_eq!(
        out,
        [
            "true 16 4 4 2 2",
            "8 4 6 4 8",
            "2 0 0 1 0 0",
            "3 0 1 1 2",
            "undefined false",
            "16 4 14 8",
            "RangeError: ArrayBuffer resize failed with new byte length 17",
            "TypeError: ArrayBuffer is not resizable",
        ]
    );
}

#[test]
fn constructor_errors_are_the_native_ones() {
    let out = lines(CONSTRUCTOR_ERRORS);
    assert_eq!(
        out,
        [
            "RangeError: length cannot be negative",
            "RangeError: length larger than (2 ** 53) - 1",
            "RangeError: length cannot be negative",
            "TypeError: calling Uint8Array constructor without new is invalid",
            "TypeError: calling ArrayBuffer constructor without new is invalid",
            "RangeError: byteOffset modulo TypedArray.BYTES_PER_ELEMENT must be 0",
            "RangeError: ArrayBuffer length minus the byteOffset is not a multiple of the element size",
            "RangeError: Length out of range of buffer",
            "RangeError: Length out of range of buffer",
            "RangeError: ArrayBuffer length exceeds maxByteLength option",
            "RangeError: Out of memory",
            "RangeError: Out of memory",
        ]
    );
}

#[test]
fn text_and_number_conversions_join_the_elements() {
    let out = lines(TEXT_CONVERSIONS);
    assert_eq!(
        out,
        [
            "1,2 1,2 1,2 1,2|5 true 10 0 NaN",
            "[object ArrayBuffer] [object ArrayBuffer] 1,2 true",
        ]
    );
}

#[test]
fn is_view_tells_views_from_buffers() {
    let out = lines(IS_VIEW);
    assert_eq!(
        out,
        ["true false false false false object object function false"]
    );
}

/// Objects must stay valid while only a view's hidden edge keeps their buffer alive, and a
/// dead typed array must not leave its storage or slot behind for a later object.
#[test]
fn buffers_and_views_survive_collections() {
    let out = lines(COLLECTIONS);
    assert_eq!(out, ["77 true 77 -3 8 1.5 2 0"]);
}

/// One buffer reserves at most 16 MiB and the live buffers of a realm at most 128 MiB. Dropped
/// buffers give their reservation back, so churning through far more than the limit works.
#[test]
fn storage_is_bounded_and_reclaimed() {
    let out = lines(CHURN);
    assert_eq!(out, ["7 16777216"]);
    for source in [
        // More than one buffer may hold.
        "new ArrayBuffer((1 << 24) + 1)",
        "new Uint8Array((1 << 24) + 1)",
        "new Float64Array(1 << 22)",
        "new ArrayBuffer(8, {maxByteLength: 1 << 30})",
        "new Uint8Array({length: 1 << 30})",
        // More than the realm may hold at once.
        "let kept = []; for (let i = 0; i < 9; ++i) kept.push(new ArrayBuffer(1 << 24)); kept.length",
    ] {
        let result = script(source).execute_value(1_000_000);
        assert!(
            matches!(result, Err(Error::Unsupported { .. })),
            "{source}: {result:?}"
        );
    }
}

/// Every one of these must fail loudly, never read as `undefined` or act on a stand-in.
#[test]
fn unsupported_paths_fail_explicitly() {
    for source in [
        "new SharedArrayBuffer(1)",
        "Uint8Array.BYTES_PER_ELEMENT",
        "new Uint8Array(...[1, 2])",
        "ArrayBuffer.unknown(1)",
    ] {
        match compile_error(source) {
            CompileError::Unsupported { .. } | CompileError::Binding { .. } => {}
            other => panic!("{source}: {other:?}"),
        }
    }
    for source in [
        // The typed array prototypes have functions this engine cannot hold.
        "new Uint8Array(2).fill",
        "new Uint8Array(2).map",
        "new Uint8Array(2).subarray",
        "new Uint8Array(2).set",
        "new Uint8Array(2).constructor",
        "new Uint8Array(2).hasOwnProperty",
        "new Uint8Array(2).__proto__",
        "new ArrayBuffer(2).slice",
        "new ArrayBuffer(2).constructor",
        // Enumeration would skip the virtual elements.
        "let r = 0; for (let k in new Uint8Array(2)) r += 1; r",
        "Object.keys(new Uint8Array(2))",
        "Object.getPrototypeOf(new Uint8Array(2))",
        "Object.freeze(new Uint8Array(2))",
        // Converting an object needs user code.
        "new Uint8Array(2).indexOf(0, {valueOf: 1})",
        "new Uint8Array(1)[0] = {valueOf: 1}",
        // The value converts before the index is checked, so an invalid index does not excuse it.
        "new Uint8Array(1)[5] = {valueOf: 1}",
        "new Uint8Array([{toString: 1}])",
        "new ArrayBuffer({valueOf: 1})",
        "new ArrayBuffer(1, {maxByteLength: {valueOf: 1}})",
    ] {
        let result = script(source).execute_value(10_000);
        assert!(
            matches!(result, Err(Error::Unsupported { .. })),
            "{source}: {result:?}"
        );
    }
    // A string longer than a join may build is a limit, not a string.
    let result = script("String(new Uint8Array(1 << 17))").execute_value(10_000);
    assert!(matches!(result, Err(Error::StringLimit)), "{result:?}");
    let result = script("[new Uint8Array(1 << 17)].join()").execute_value(10_000);
    assert!(matches!(result, Err(Error::StringLimit)), "{result:?}");
    let result = script("new Uint8Array(1 << 17) + ''").execute_value(10_000);
    assert!(matches!(
        result,
        Err(Error::Unsupported { .. } | Error::StringLimit)
    ));
}

// ---------------------------------------------------------------------------------------
// Live comparison with the pinned native shell.
// ---------------------------------------------------------------------------------------

fn required(name: &str, value: Option<std::ffi::OsString>) -> std::ffi::OsString {
    value.unwrap_or_else(|| panic!("set {name} to run the live comparison"))
}

/// Run a program and return its output. The native shell needs its own libraries.
fn run_program(
    shell: &std::ffi::OsStr,
    library: Option<&std::path::Path>,
    file: &std::path::Path,
) -> String {
    let mut command = Command::new("timeout");
    command.arg("120s").arg(shell).arg(file);
    if let Some(library) = library {
        command.env("LD_LIBRARY_PATH", library);
    }
    let output = command.output().expect("run the shell");
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{}: {}",
        shell.to_string_lossy(),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("UTF-8 output")
}

/// Run `program` in both shells and return the output they agree on.
fn compare_with_native(name: &str, program: &str) -> String {
    let native = required("NATIVE_JSC", std::env::var_os("NATIVE_JSC"));
    let release = required("WEBKIT_RELEASE", std::env::var_os("WEBKIT_RELEASE"));
    let library = std::path::Path::new(&release).join("lib");
    let file =
        std::env::temp_dir().join(format!("jsc_rs_typed_vm_{}_{name}.js", std::process::id()));
    std::fs::write(&file, program).expect("write the program");
    let expected = run_program(&native, Some(&library), &file);
    let actual = run_program(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &file);
    std::fs::remove_file(&file).expect("remove the program");
    assert_eq!(
        expected.lines().count(),
        actual.lines().count(),
        "{name}: line counts"
    );
    for (index, (want, got)) in expected.lines().zip(actual.lines()).enumerate() {
        assert_eq!(got, want, "{name}: output line {}", index + 1);
    }
    expected
}

/// The recorded output is what the pinned shell prints today, so it cannot rot, and the real
/// shell prints the same.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_corpus() {
    let expected = compare_with_native("corpus", CORPUS);
    assert_eq!(expected, GOLDEN, "the recorded output is stale");
}

/// The programs whose output the other tests spell out, so those expectations are the native ones.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_programs() {
    for (name, program) in [
        ("shared_bytes", SHARED_BYTES),
        ("conversions", CONVERSIONS),
        ("indexed_access", INDEXED_ACCESS),
        ("strict_code", STRICT_CODE),
        ("resizable", RESIZABLE),
        ("constructor_errors", CONSTRUCTOR_ERRORS),
        ("text_conversions", TEXT_CONVERSIONS),
        ("is_view", IS_VIEW),
        ("collections", COLLECTIONS),
        ("churn", CHURN),
    ] {
        assert!(!compare_with_native(name, program).is_empty(), "{name}");
    }
}

/// Sizes that are the native shell's to refuse, and the ones it accepts that this engine bounds.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_limits() {
    let program = r"try { new ArrayBuffer(2 ** 34 + 1) } catch (e) { print(e) }
        try { new ArrayBuffer(2 ** 35) } catch (e) { print(e) }
        try { new ArrayBuffer(8, {maxByteLength: 2 ** 34 + 1}) } catch (e) { print(e) }
        try { new Uint8Array(2 ** 34 + 1) } catch (e) { print(e) }
        try { new Float64Array(2 ** 31 + 1) } catch (e) { print(e) }
        try { new Uint8Array({length: 2 ** 34 + 1}) } catch (e) { print(e) }
        print(new ArrayBuffer(1 << 24).byteLength, new Float64Array(1 << 21).length);";
    let expected = compare_with_native("limits", program);
    assert_eq!(expected.lines().count(), 7);
}

/// What this engine refuses is what the native shell runs, so each refusal marks a real gap.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_runs_what_this_engine_refuses() {
    let native = required("NATIVE_JSC", std::env::var_os("NATIVE_JSC"));
    let release = required("WEBKIT_RELEASE", std::env::var_os("WEBKIT_RELEASE"));
    let library = std::path::Path::new(&release).join("lib");
    for (index, source) in [
        "print(typeof new Uint8Array(2).fill)",
        "print(new Uint8Array([1, 2]).at({valueOf: function () { return 1 }}))",
        "print(typeof new Uint8Array(2).map)",
        "print(new Uint8Array(2).constructor === Uint8Array)",
        "let r = 0; for (let k in new Uint8Array(2)) r += 1; print(r)",
        "print(Object.keys(new Uint8Array(2)))",
        "print(new ArrayBuffer(4).slice(1).byteLength)",
    ]
    .into_iter()
    .enumerate()
    {
        let file = std::env::temp_dir().join(format!(
            "jsc_rs_typed_vm_{}_refused{index}.js",
            std::process::id()
        ));
        std::fs::write(&file, source).expect("write the program");
        let output = run_program(&native, Some(&library), &file);
        assert!(!output.is_empty(), "{source}");
        // Either the compiler or the run refuses it, never a wrong answer.
        let refused = match compile(&source.encode_utf16().collect::<Vec<_>>()) {
            Err(CompileError::Unsupported { .. } | CompileError::Binding { .. }) => true,
            Err(other) => panic!("{source}: {other:?}"),
            Ok(script) => matches!(
                script.execute_value(100_000),
                Err(Error::Unsupported { .. })
            ),
        };
        assert!(refused, "{source}");
        std::fs::remove_file(&file).expect("remove the program");
    }
}
