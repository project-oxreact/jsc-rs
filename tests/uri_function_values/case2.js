var log = [];
var hook = function (name, text) { return { toString() { log.push(name); return text } } };
print(encodeURI(hook('a', 'a b')), escape(hook('b', 'c d')), log.join());
print(decodeURIComponent({ valueOf() { return '%41' }, toString: null }), encodeURI({ [Symbol.toPrimitive](h) { return h + ' h' } }));
try { encodeURI({ toString() { throw new RangeError('boom') } }) } catch (err) { print(err.name, err.message) }
try { escape(Symbol('s')) } catch (err) { print(err.name, err.message) }
print(escape([1, [2, 3]]), encodeURI([{ toString() { return 'n n' } }]));
var a = [1, 2]; a.join = function () { return 'j j' }; print(encodeURI(a));
