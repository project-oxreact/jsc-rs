// Calling an iterator method that is not there throws like any other call.
function t(f) { try { print(String(f())) } catch (e) { print(e.constructor.name) } }
for (var name of ['keys', 'values', 'entries']) {
  var original = Array.prototype[name];
  delete Array.prototype[name];
  t(() => [1][name]);
  Array.prototype[name] = undefined;
  t(() => { var a = [1]; return name === 'keys' ? a.keys() : name === 'values' ? a.values() : a.entries() });
  delete Array.prototype[name];
  t(() => { var a = [1]; return name === 'keys' ? a.keys() : name === 'values' ? a.values() : a.entries() });
  t(() => { var a = [1]; return name === 'keys' ? a.keys?.() : name === 'values' ? a.values?.() : a.entries?.() });
  t(() => { var a = [1]; return name === 'keys' ? a.keys(...[]) : name === 'values' ? a.values(...[]) : a.entries(...[]) });
  Object.defineProperty(Array.prototype, name, { value: original, writable: true, configurable: true });
  t(() => String(Object.prototype.toString.call(name === 'keys' ? [1].keys() : name === 'values' ? [1].values() : [1].entries())));
}
t(() => "x".keys());
t(() => "x".values());
t(() => "x".entries());
t(() => ({}).keys());
t(() => new String('x').entries());
