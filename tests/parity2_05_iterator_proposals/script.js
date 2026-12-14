const out = [];
function log(...a) { out.push(a.map(String).join(' ')); }
function show(v) {
  if (Array.isArray(v)) return '[' + v.map(show).join(',') + ']';
  if (v === null) return 'null';
  if (typeof v === 'object') return '{' + Reflect.ownKeys(v).map(k => String(k) + ':' + show(v[k])).join(',') + '}' + (Object.getPrototypeOf(v) === null ? '^null' : '');
  if (typeof v === 'string') return JSON.stringify(v);
  if (typeof v === 'symbol') return v.toString();
  return Object.is(v, -0) ? '-0' : String(v);
}
function attempt(label, f) {
  try { log(label, show(f())); }
  catch (e) { log(label, 'throws', e && e.constructor && e.constructor.name, e && e.message !== undefined ? e.message : e); }
}
// An iterator that records every observable protocol step.
function track(name, values, opts = {}) {
  let i = 0;
  const it = {
    get next() {
      log(name, 'get next');
      if (opts.nextNotCallable) return 1;
      return function () {
        const n = i++;
        log(name, 'next', n);
        if (opts.throwAt === n) throw new Error(name + ' next');
        if (opts.primitiveAt === n) return 1;
        const done = n >= values.length;
        return {
          get done() { log(name, 'done', n); return done; },
          get value() {
            log(name, 'value', n);
            if (opts.valueThrowAt === n) throw new Error(name + ' value');
            return values[n];
          },
        };
      };
    },
    get return() {
      log(name, 'get return');
      if (opts.noReturn) return undefined;
      return function () {
        log(name, 'return');
        if (opts.returnThrows) throw new Error(name + ' return');
        if (opts.returnPrimitive) return 3;
        return { done: true };
      };
    },
  };
  return opts.raw ? it : Object.setPrototypeOf(it, Iterator.prototype);
}

// Shape of the new functions.
for (const [o, n] of [[Iterator, 'concat'], [Iterator, 'zipKeyed'], [Iterator.prototype, 'chunks'], [Iterator.prototype, 'includes'], [Iterator.prototype, 'join']]) {
  const d = Object.getOwnPropertyDescriptor(o, n);
  log('shape', n, d.value.length, d.value.name, d.writable, d.enumerable, d.configurable, d.value.toString().replace(/\s+/g, ' '), 'prototype' in d.value);
  attempt('new ' + n, () => new d.value());
}
log('keys', Reflect.ownKeys(Iterator).map(String).join());
log('keys', Reflect.ownKeys(Iterator.prototype).map(String).join());

// concat
attempt('concat empty', () => Iterator.concat().toArray());
attempt('concat arrays', () => Iterator.concat([1, 2], [], new Set([3]), 'ab' && [4]).toArray());
attempt('concat string object', () => Iterator.concat(new String('hi')).toArray());
attempt('concat primitive', () => Iterator.concat([1], 'ab'));
attempt('concat number', () => Iterator.concat(5));
attempt('concat nullish iterator', () => Iterator.concat({}));
attempt('concat bad iterator', () => Iterator.concat({ [Symbol.iterator]: 3 }));
attempt('concat bad result', () => Iterator.concat({ [Symbol.iterator]() { return 3; } }).next());
{
  const open = (name, values, opts) => ({
    get [Symbol.iterator]() { log(name, 'get @@iterator'); return function () { log(name, 'open', this[Symbol.toStringTag] === undefined, arguments.length); return track(name, values, opts); }; },
  });
  const c = Iterator.concat(open('a', [1]), open('b', [2, 3]));
  log('created');
  for (const v of c) log('got', v);
  attempt('after', () => c.next());
  const r = Iterator.concat(open('c', [1, 2]), open('d', [3]));
  attempt('return before start', () => r.return());
  attempt('next after return', () => r.next());
  const s = Iterator.concat(open('e', [1, 2]), open('f', [3]));
  attempt('first', () => s.next());
  attempt('return suspended', () => s.return(9));
  attempt('return again', () => s.return());
  attempt('next after', () => s.next());
  const t = Iterator.concat(open('g', [1, 2], { returnThrows: true }));
  t.next(); attempt('return throws', () => t.return()); attempt('next after', () => t.next());
  const u = Iterator.concat(open('h', [1, 2], { returnPrimitive: true }));
  u.next(); attempt('return primitive', () => u.return());
  const v = Iterator.concat(open('i', [1], { throwAt: 0 }), open('j', [2]));
  attempt('next throws', () => v.next()); attempt('next after throw', () => v.next());
  const w = Iterator.concat(open('k', [1], { valueThrowAt: 0 }));
  attempt('value throws', () => w.next()); attempt('after', () => w.next());
  const x = Iterator.concat(open('l', [1], { primitiveAt: 0 }));
  attempt('primitive result', () => x.next());
  const y = Iterator.concat(open('m', [1], { nextNotCallable: true }));
  attempt('next not callable', () => y.next());
  let z; z = Iterator.concat({ [Symbol.iterator]() { return { next() { z.next(); } }; } });
  attempt('reentrant next', () => z.next());
  let zr; zr = Iterator.concat({ [Symbol.iterator]() { return { next() { zr.return(); } }; } });
  attempt('reentrant return', () => zr.next());
}
log('concat tag', Object.prototype.toString.call(Iterator.concat()));

// chunks
attempt('chunks exact', () => [1, 2, 3, 4].values().chunks(2).toArray());
attempt('chunks rest', () => [1, 2, 3].values().chunks(2).toArray());
attempt('chunks big', () => [1, 2].values().chunks(4294967295).toArray());
attempt('chunks empty', () => [].values().chunks(1).toArray());
for (const size of [0, -1, 1.5, NaN, Infinity, -Infinity, 4294967296, '2', undefined, 2n, {}, null, -0]) {
  attempt('chunks size ' + String(size), () => track('cs', [1]).chunks(size));
}
attempt('chunks size close throws', () => track('ct', [1], { returnThrows: true }).chunks(0));
attempt('chunks this', () => Iterator.prototype.chunks.call(1, 1));
attempt('chunks this string', () => Iterator.prototype.chunks.call('ab', 1));
attempt('chunks no next', () => Iterator.prototype.chunks.call({}, 1).next());
{
  const c = track('ca', [1, 2, 3]).chunks(2);
  log('created');
  attempt('n', () => c.next()); attempt('n', () => c.next()); attempt('n', () => c.next()); attempt('n', () => c.next());
  const d = track('cb', [1, 2, 3]).chunks(2);
  attempt('return before start', () => d.return()); attempt('n', () => d.next());
  const e = track('cc', [1, 2, 3]).chunks(2);
  e.next(); attempt('return suspended', () => e.return()); attempt('n', () => e.next());
  const f = track('cd', [1, 2, 3]).chunks(2);
  f.next(); f.next(); attempt('return after short', () => f.return()); attempt('n', () => f.next());
  const g = track('ce', [1, 2, 3], { throwAt: 1 }).chunks(2);
  attempt('n throws', () => g.next()); attempt('n', () => g.next());
  const h = track('cf', [1, 2], { valueThrowAt: 1 }).chunks(2);
  attempt('value throws', () => h.next());
  const i = track('cg', [1, 2], { primitiveAt: 0 }).chunks(2);
  attempt('primitive', () => i.next());
  const j = track('ch', [1, 2], { returnThrows: true }).chunks(1);
  j.next(); attempt('return throws', () => j.return()); attempt('n', () => j.next());
  const k = [1, 2, 3, 4].values().chunks(2);
  const first = k.next().value, second = k.next().value;
  first.push('x'); log('distinct', show(first), show(second), first !== second);
}

// includes
attempt('includes hit', () => [1, 2, 3].values().includes(2));
attempt('includes miss', () => [1, 2, 3].values().includes(4));
attempt('includes nan', () => [NaN].values().includes(NaN));
attempt('includes zero', () => [-0].values().includes(0));
attempt('includes string', () => ['a' + 'b'].values().includes('ab'));
attempt('includes bigint', () => [1n].values().includes(1n));
attempt('includes no coercion', () => [1].values().includes('1'));
attempt('includes undefined', () => [undefined].values().includes());
attempt('includes skip', () => [1, 2, 3].values().includes(1, 1));
attempt('includes skip inf', () => [1, 2, 3].values().includes(1, Infinity));
attempt('includes skip max', () => [1, 2, 3].values().includes(1, 9007199254740991));
attempt('includes order hit', () => track('ia', [1, 2, 3]).includes(2));
attempt('includes order skip', () => track('ib', [1, 2, 3]).includes(3, 2));
attempt('includes order miss', () => track('ic', [1]).includes(9, 5));
for (const skip of [-1, -0, 1.5, -1.5, NaN, -Infinity, 9007199254740992, 1e300, -1e300, '1', null, 1n, {}, true]) {
  attempt('includes skip ' + String(skip), () => track('is', [1, 2]).includes(1, skip));
}
attempt('includes bad skip close throws', () => track('it', [1], { returnThrows: true }).includes(1, -1));
attempt('includes hit close throws', () => track('iu', [1], { returnThrows: true }).includes(1));
attempt('includes hit close primitive', () => track('iv', [1], { returnPrimitive: true }).includes(1));
attempt('includes next throws', () => track('iw', [1], { throwAt: 0 }).includes(1));
attempt('includes value throws', () => track('ix', [1], { valueThrowAt: 0 }).includes(1));
attempt('includes primitive', () => track('iy', [1], { primitiveAt: 0 }).includes(1));
attempt('includes next not callable', () => track('iz', [1], { nextNotCallable: true }).includes(1));
attempt('includes this', () => Iterator.prototype.includes.call(null, 1));
attempt('includes this string', () => Iterator.prototype.includes.call('a', 1));
attempt('includes empty this', () => Iterator.prototype.includes.call({}, 1));

// join
attempt('join', () => [1, 2, 3].values().join());
attempt('join sep', () => [1, 2, 3].values().join(' - '));
attempt('join undefined', () => [1, 2].values().join(undefined));
attempt('join null sep', () => [1, 2].values().join(null));
attempt('join nullish', () => [null, undefined, 1, null].values().join('|'));
attempt('join empty', () => [].values().join('x'));
attempt('join one', () => [''].values().join('x'));
attempt('join objects', () => [[1, 2], { toString() { return 'o'; } }, 1n, true].values().join(';'));
attempt('join symbol value', () => track('ja', [Symbol('v')]).join());
attempt('join symbol sep', () => track('jb', [1]).join(Symbol('s')));
attempt('join sep throws', () => track('jc', [1]).join({ toString() { log('sep'); throw new Error('sep'); } }));
attempt('join sep and close throws', () => track('jd', [1], { returnThrows: true }).join({ toString() { throw new Error('sep'); } }));
attempt('join order', () => track('je', [{ toString() { log('v0'); return 'a'; } }, 2]).join({ toString() { log('sep'); return '+'; } }));
attempt('join value toString throws', () => track('jf', [1, { toString() { throw new Error('ts'); } }]).join());
attempt('join next throws', () => track('jg', [1], { throwAt: 0 }).join());
attempt('join value throws', () => track('jh', [1], { valueThrowAt: 0 }).join());
attempt('join primitive', () => track('ji', [1], { primitiveAt: 0 }).join());
attempt('join next not callable', () => track('jj', [1], { nextNotCallable: true }).join());
attempt('join this', () => Iterator.prototype.join.call(1));
attempt('join this symbol sep', () => Iterator.prototype.join.call({}, { toString() { log('never'); return ''; } }));
attempt('join too long', () => { let n = 0; const s = 'x'.repeat(1 << 28); return { __proto__: Iterator.prototype, next() { return { done: n++ > 9, value: s }; }, return() { log('closed'); return {}; } }.join().length; });

// zipKeyed
attempt('zk basic', () => Iterator.zipKeyed({ a: [1, 2], b: [3, 4, 5] }).toArray());
attempt('zk longest', () => Iterator.zipKeyed({ a: [1], b: [3, 4] }, { mode: 'longest' }).toArray());
attempt('zk padding', () => Iterator.zipKeyed({ a: [1], b: [3, 4], c: [] }, { mode: 'longest', padding: { a: 'A', c: 'C' } }).toArray());
attempt('zk strict', () => Iterator.zipKeyed({ a: [1], b: [3] }, { mode: 'strict' }).toArray());
attempt('zk strict uneven', () => Iterator.zipKeyed({ a: [1], b: [3, 4] }, { mode: 'strict' }).toArray());
attempt('zk empty', () => Iterator.zipKeyed({}).toArray());
attempt('zk symbols', () => { const s = Symbol('s'); const r = Iterator.zipKeyed({ 2: [1], x: [2], 1: [3], [s]: [4], u: undefined }).next().value; return r; });
attempt('zk proto key', () => Iterator.zipKeyed(Object.defineProperty({}, '__proto__', { value: [1], enumerable: true })).next().value);
attempt('zk array input', () => Iterator.zipKeyed([[1], [2]]).toArray());
for (const bad of [1, 'ab', undefined, null]) attempt('zk input ' + String(bad), () => Iterator.zipKeyed(bad));
for (const value of [1, 'ab', null, true]) attempt('zk value ' + String(value), () => Iterator.zipKeyed({ a: track('za', [1]), b: value }));
for (const options of [1, null, { mode: 'x' }, { mode: 1 }, { mode: 'longest', padding: 1 }, { mode: 'longest', padding: null }, { mode: 'shortest', padding: 1 }]) {
  attempt('zk options ' + show(options), () => Iterator.zipKeyed({ a: [1] }, options).toArray());
}
{
  const traced = (o, name) => new Proxy(o, {
    get(t, k) { log(name, 'get', String(k)); return Reflect.get(t, k); },
    ownKeys(t) { log(name, 'ownKeys'); return Reflect.ownKeys(t); },
    getOwnPropertyDescriptor(t, k) { log(name, 'gopd', String(k)); return Reflect.getOwnPropertyDescriptor(t, k); },
  });
  const input = () => {
    const o = { a: track('a', [1, 2], { raw: true }), skip: 0, b: track('b', [3]) };
    Object.defineProperty(o, 'skip', { enumerable: false });
    return o;
  };
  attempt('zk order', () => {
    const z = Iterator.zipKeyed(traced(input(), 'in'), traced({ mode: 'longest', padding: traced({ b: 'B' }, 'pad') }, 'opt'));
    log('created');
    const all = [z.next(), z.next(), z.next()];
    return all;
  });
  attempt('zk ownKeys throws', () => Iterator.zipKeyed(new Proxy({}, { ownKeys() { throw new Error('ok'); } })));
  attempt('zk gopd throws', () => Iterator.zipKeyed(new Proxy({ a: track('p', [1]), b: 1 }, { getOwnPropertyDescriptor(t, k) { if (k === 'b') throw new Error('gopd'); return Reflect.getOwnPropertyDescriptor(t, k); } })));
  attempt('zk get throws', () => Iterator.zipKeyed({ a: track('q', [1]), b: track('r', [1], { returnThrows: true }), get c() { throw new Error('get c'); } }));
  attempt('zk flatten throws', () => Iterator.zipKeyed({ a: track('s', [1]), b: { get next() { throw new Error('nxt'); } } }));
  attempt('zk padding throws', () => Iterator.zipKeyed({ a: track('t', [1]), b: track('u', [1]) }, { mode: 'longest', padding: { a: 1, get b() { throw new Error('pad b'); } } }));
  attempt('zk next throws', () => Iterator.zipKeyed({ a: track('v', [1]), b: track('w', [1], { throwAt: 0 }), c: track('x', [1]) }).next());
  const z = Iterator.zipKeyed({ a: track('y', [1]), b: track('z', [1]) });
  attempt('zk return before start', () => z.return()); attempt('n', () => z.next());
  const y = Iterator.zipKeyed({ a: track('y2', [1, 2]), b: track('z2', [1, 2], { returnThrows: true }) });
  y.next(); attempt('zk return suspended', () => y.return()); attempt('n', () => y.next());
  log('zk tag', Object.prototype.toString.call(y));
}

// A second realm owns its helpers, results and errors.
{
  const other = $.createRealm().global;
  const c = other.Iterator.concat([1]);
  const k = other.Iterator.zipKeyed({ a: [1] }).next();
  const j = other.Iterator.prototype.chunks.call([1, 2].values(), 2);
  log('realm', c instanceof other.Iterator, c instanceof Iterator, k instanceof other.Object, k.value.a, j instanceof other.Iterator, j.next().value instanceof other.Array);
  for (const f of [() => other.Iterator.concat(1), () => other.Iterator.zipKeyed(1), () => other.Iterator.prototype.join.call(1), () => other.Iterator.prototype.includes.call(1), () => other.Iterator.prototype.chunks.call([].values(), 0)]) {
    try { f(); } catch (e) { log('realm error', e instanceof other.TypeError, e instanceof TypeError, e instanceof other.RangeError); }
  }
  const mine = Iterator.concat([7]);
  log('borrowed', show(other.Iterator.concat().next.call(mine)));
}

// Forced collection between every step.
{
  const symbol = Symbol('kept');
  const make = tag => {
    let i = 0;
    return { [Symbol.iterator]() { return this; }, next() { gc(); return i < 3 ? { done: false, value: { id: tag + i++ } } : (gc(), { done: true }); }, return() { gc(); log(tag, 'closed'); return {}; } };
  };
  const c = Iterator.concat(make('a'), make('b')); gc();
  for (const v of c) { gc(); log(v.id); }
  const d = Iterator.concat(make('c'), make('d')); d.next(); gc(); d.return();
  const k = Iterator.zipKeyed({ ['lo' + 'ng']: make('e'), [symbol]: make('f') }, { mode: 'longest', padding: { long: { id: 'p' } } }); gc();
  for (const v of k) { gc(); log(show(v)); }
  const h = Iterator.prototype.chunks.call(make('g'), 2); gc();
  for (const v of h) { gc(); log(show(v)); }
  const n = Iterator.prototype.chunks.call(make('h'), 2); n.next(); gc(); n.return();
  log(Iterator.prototype.includes.call(make('i'), 'x'));
  log(Iterator.prototype.join.call({ __proto__: Iterator.prototype, n: 0, next() { gc(); const i = this.n++; return { done: i > 3, value: 'v' + i }; } }, 'sep' + 'arator'));
}

// Missing members are ordinary misses now.
delete Iterator.prototype.join;
attempt('deleted join', () => [1].values().join);
attempt('deleted join call', () => [1].values().join());
delete Iterator.concat;
attempt('deleted concat', () => Iterator.concat);
log('join' in [1].values(), 'concat' in Iterator);
print(out.join('\n'));
