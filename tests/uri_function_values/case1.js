var e = encodeURI, c = encodeURIComponent, d = decodeURI, u = unescape, s = escape, x = decodeURIComponent;
print(typeof e, e.name, e.length, c.name, c.length, d.length, x.name, s.length, u.name);
var o = Object.getOwnPropertyDescriptor(e, 'name');
print(o.writable, o.enumerable, o.configurable, e.hasOwnProperty('prototype'), Object.getPrototypeOf(e) === Function.prototype);
print(e('a b/?é'), c('a b/?é'), d('%41%2F%20'), x('%41%2F%20'), s('a b éሴ'), u('%u1234%E9%zz'));
print(e.call(null, 'q r'), s.apply(null, ['s t']), Reflect.apply(c, null, ['u v']), ['w x'].map(c)[0]);
try { new e('x') } catch (err) { print(err.name, err.message) }
try { Reflect.construct(s, []) } catch (err) { print(err.name, err.message) }
