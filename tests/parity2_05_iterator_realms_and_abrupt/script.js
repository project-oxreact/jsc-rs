const out = [];
function log(...a) { out.push(a.map(String).join(' ')); }
function attempt(label, fn) {
  try {
    log(label, 'OK', String(fn()));
  } catch (e) {
    const kind = e && e.constructor ? e.constructor.name : typeof e;
    if (e && e.message !== undefined) log(label, 'ERR', kind);
    else log(label, 'ERR', kind, String(e));
  }
}

function makeTracker(name, values, opts = {}) {
  let i = 0;
  const it = {
    [Symbol.iterator]() { return this; },
    next() {
      const n = i++;
      log(name, 'next', n);
      if (opts.throwAt === n) throw new RangeError(name + ' next');
      const done = n >= values.length;
      return {
        get done() { return done; },
        get value() {
          log(name, 'value', n);
          if (opts.valueThrowAt === n) throw new RangeError(name + ' value');
          return values[n];
        },
      };
    },
    return() {
      log(name, 'return');
      if (opts.returnThrows) throw new URIError(name + ' return');
      return { done: true };
    },
  };
  return Object.setPrototypeOf(it, Iterator.prototype);
}

// 1. Cross-realm Iterator constructor (proto-from-ctor-realm controls)
{
  const other = $.createRealm().global;
  const cases = [
    ['undef', undefined],
    ['null', null],
    ['bool', true],
    ['str', ''],
    ['sym', Symbol()],
    ['num', 0],
  ];
  for (const [tag, protoVal] of cases) {
    const nt = new other.Function();
    nt.prototype = protoVal;
    const obj = Reflect.construct(Iterator, [1], nt);
    log('ctor-realm', tag, Object.getPrototypeOf(obj) === other.Iterator.prototype, Object.getPrototypeOf(obj) === Iterator.prototype);
  }
  const custom = { marker: 42 };
  const ntCustom = new other.Function();
  ntCustom.prototype = custom;
  log('ctor-realm custom', Object.getPrototypeOf(Reflect.construct(Iterator, [], ntCustom)) === custom);

  // Bound function and Proxy wrapping cross-realm function
  const boundOther = (new other.Function()).bind(null);
  log('ctor-realm bound', Object.getPrototypeOf(Reflect.construct(Iterator, [], boundOther)) === other.Iterator.prototype);
  const proxyTarget = new other.Function();
  proxyTarget.prototype = null;
  const proxyOther = new Proxy(proxyTarget, {});
  log('ctor-realm proxy', Object.getPrototypeOf(Reflect.construct(Iterator, [], proxyOther)) === other.Iterator.prototype);

  // Negative controls: throwing getter on prototype, revoked proxy, direct construct/call
  const throwingNt = (new other.Function()).bind(null);
  Object.defineProperty(throwingNt, 'prototype', { get() { throw new RangeError('proto getter'); } });
  attempt('ctor-realm proto getter throws', () => Reflect.construct(Iterator, [], throwingNt));
  const rev = Proxy.revocable(new other.Function(), {});
  rev.revoke();
  attempt('ctor-realm revoked proxy', () => Reflect.construct(Iterator, [], rev.proxy));
  attempt('ctor direct new', () => new Iterator());
  attempt('ctor direct call', () => Iterator());
}

// 2. Cross-realm helpers for all 7 methods (zip, zipKeyed, concat, chunks, windows, includes, join)
{
  const other = $.createRealm().global;
  const helperProto = Object.getPrototypeOf(other.Iterator.concat());
  const z = other.Iterator.zip([[1], [2]]);
  const zStep = z.next();
  log('realm zip', Object.getPrototypeOf(z) === helperProto, z instanceof other.Iterator, z instanceof Iterator, zStep instanceof other.Object, zStep.value instanceof other.Array, zStep.value.join(','));

  const zk = other.Iterator.zipKeyed({ a: [1], b: [2] });
  const zkStep = zk.next();
  log('realm zipKeyed', Object.getPrototypeOf(zk) === helperProto, zkStep instanceof other.Object, Object.getPrototypeOf(zkStep.value) === null, zkStep.value.a, zkStep.value.b);

  const cc = other.Iterator.concat([10], [20]);
  const ccStep = cc.next();
  log('realm concat', Object.getPrototypeOf(cc) === helperProto, ccStep instanceof other.Object, ccStep.value);

  const ch = other.Iterator.prototype.chunks.call([1, 2, 3].values(), 2);
  const chStep = ch.next();
  log('realm chunks', Object.getPrototypeOf(ch) === helperProto, chStep instanceof other.Object, chStep.value instanceof other.Array, chStep.value.join(','));

  const wi = other.Iterator.prototype.windows.call([1, 2, 3].values(), 2);
  const wiStep = wi.next();
  log('realm windows', Object.getPrototypeOf(wi) === helperProto, wiStep instanceof other.Object, wiStep.value instanceof other.Array, wiStep.value.join(','));

  log('realm includes', other.Iterator.prototype.includes.call([1, NaN, 3].values(), NaN));
  log('realm join', other.Iterator.prototype.join.call([1, undefined, null, 4].values(), '-'));

  // Cross-realm errors
  for (const [label, fn] of [
    ['zip bad arg', () => other.Iterator.zip(1)],
    ['zipKeyed bad arg', () => other.Iterator.zipKeyed(1)],
    ['concat bad arg', () => other.Iterator.concat(1)],
    ['chunks range', () => other.Iterator.prototype.chunks.call([].values(), 0)],
    ['chunks type', () => other.Iterator.prototype.chunks.call([].values(), '2')],
    ['windows range', () => other.Iterator.prototype.windows.call([].values(), 0)],
    ['windows type', () => other.Iterator.prototype.windows.call([].values(), 2, 'bad')],
    ['includes range', () => other.Iterator.prototype.includes.call([].values(), 1, -1)],
    ['includes type', () => other.Iterator.prototype.includes.call([].values(), 1, '1')],
    ['join this', () => other.Iterator.prototype.join.call(null)],
  ]) {
    try {
      fn();
      log('realm err', label, 'NO_THROW');
    } catch (e) {
      log('realm err', label, e instanceof other.TypeError ? 'other.TypeError' : e instanceof other.RangeError ? 'other.RangeError' : 'other:' + e.name);
    }
  }
}

// 3. Abrupt-close ordering controls
{
  // zipKeyed: get throws on 3rd key -> closes 2nd then 1st in reverse, keeps original error over returnThrows
  attempt('abrupt zk get', () => Iterator.zipKeyed({
    a: makeTracker('zk-a', [1]),
    b: makeTracker('zk-b', [1], { returnThrows: true }),
    get c() { throw new EvalError('get c'); },
  }));

  // zipKeyed: shortest early finish -> closes remaining in reverse, propagates first return error after closing all
  attempt('abrupt zk shortest close', () => {
    const it = Iterator.zipKeyed({
      a: makeTracker('zks-a', [1, 2]),
      b: makeTracker('zks-b', []),
      c: makeTracker('zks-c', [1, 2], { returnThrows: true }),
    }, { mode: 'shortest' });
    return it.next();
  });

  // zipKeyed: next throws on middle iterator -> retires middle without closing, closes remaining in reverse
  attempt('abrupt zk next throws', () => {
    const it = Iterator.zipKeyed({
      a: makeTracker('zkn-a', [1]),
      b: makeTracker('zkn-b', [1], { throwAt: 0 }),
      c: makeTracker('zkn-c', [1]),
    });
    return it.next();
  });

  // zipKeyed: strict mismatch at index > 0 -> closes remaining open in reverse, throws TypeError
  attempt('abrupt zk strict', () => {
    const it = Iterator.zipKeyed({
      a: makeTracker('zkst-a', [1, 2]),
      b: makeTracker('zkst-b', []),
      c: makeTracker('zkst-c', [1, 2]),
    }, { mode: 'strict' });
    return it.next();
  });

  // zip: padding Symbol.iterator throws -> closes already opened iterables in reverse
  attempt('abrupt zip padding', () => Iterator.zip(
    [makeTracker('zp-a', [1]), makeTracker('zp-b', [1])],
    { mode: 'longest', padding: { [Symbol.iterator]() { throw new EvalError('pad iter'); } } }
  ));

  // concat: 2nd arg throws in @@iterator -> 1st arg never opened
  attempt('abrupt concat open', () => Iterator.concat(
    { [Symbol.iterator]() { log('concat-1 opened'); return makeTracker('cc1', [1]); } },
    { get [Symbol.iterator]() { throw new EvalError('cc2'); } }
  ));

  // concat: return before start does not open; return while active closes active only
  {
    const c1 = Iterator.concat({ [Symbol.iterator]() { log('cc-never'); return makeTracker('ccn', [1]); } });
    log('concat ret before start', c1.return().done);
    const c2 = Iterator.concat(
      { [Symbol.iterator]() { return makeTracker('cc-active', [1, 2]); } },
      { [Symbol.iterator]() { log('cc-second-opened'); return makeTracker('cc-2', [3]); } }
    );
    log('concat first', c2.next().value);
    log('concat ret active', c2.return().done);
    log('concat after ret', c2.next().done);
  }

  // chunks & windows: invalid arg closes receiver and suppresses returnThrows; non-object receiver does not close
  attempt('abrupt chunks bad size', () => makeTracker('ch-bad', [1], { returnThrows: true }).chunks(0));
  attempt('abrupt windows bad mode', () => makeTracker('wi-bad', [1], { returnThrows: true }).windows(2, 'nope'));
  attempt('abrupt chunks next throws', () => makeTracker('ch-nxt', [1], { throwAt: 0 }).chunks(2).next());
  attempt('abrupt windows next throws', () => makeTracker('wi-nxt', [1], { throwAt: 0 }).windows(2).next());

  // includes: invalid skip closes receiver and suppresses returnThrows; match propagates returnThrows; skip never reads value
  attempt('abrupt includes bad skip', () => makeTracker('inc-bad', [1], { returnThrows: true }).includes(1, -1));
  attempt('abrupt includes match return throws', () => makeTracker('inc-ret', [7, 8], { returnThrows: true }).includes(7));
  log('includes skip unread value', makeTracker('inc-skip', [10, 20, 30], { valueThrowAt: 0 }).includes(30, 1));
  log('includes SameValueZero', [NaN].values().includes(NaN), [-0].values().includes(+0), [+0].values().includes(-0));
  log('includes exhausted no return', makeTracker('inc-exh', [1, 2]).includes(99));

  // join: separator ToString throws closes receiver (suppressing returnThrows); item ToString throws closes receiver; nullish skips ToString
  attempt('abrupt join sep throws', () => makeTracker('jn-sep', [1], { returnThrows: true }).join({ toString() { throw new EvalError('sep'); } }));
  attempt('abrupt join item throws', () => makeTracker('jn-item', [1, { toString() { throw new EvalError('item'); } }], { returnThrows: true }).join(','));
  log('join nullish', makeTracker('jn-null', [undefined, 'a', null, 'b']).join('|'));
  attempt('abrupt join next throws', () => makeTracker('jn-nxt', [1], { throwAt: 0 }).join(','));
}

print(out.join('\n'));
