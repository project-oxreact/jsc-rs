var long = 'x'.repeat(40);
function run(name, f) { try { print(name, f()); } catch (e) { print(name, e.constructor.name, e.message); } }
// The same result object each time, so only the engine allocates.
run('proxy descriptor result', () => {
  var d = new Proxy({ value: 1, writable: true, enumerable: true, configurable: true }, {});
  var p = new Proxy({ a: 1 }, { getOwnPropertyDescriptor: () => d });
  var sum = 0; for (var i = 0; i < 5000; i++) sum += Object.getOwnPropertyDescriptor(p, 'a').value; return sum;
});
run('getter descriptor result', () => {
  var d = { get value() { return 2; }, configurable: true };
  var p = new Proxy({}, { getOwnPropertyDescriptor: () => d });
  var sum = 0; for (var i = 0; i < 5000; i++) sum += Object.getOwnPropertyDescriptor(p, 'a').value; return sum;
});
run('string entries', () => {
  var seen = 0; for (var i = 0; i < 20000; i++) { var e = [long + i].entries().next().value; seen += e[1] === long + i; } return seen;
});
run('proxied string entries', () => {
  var seen = 0; for (var i = 0; i < 3000; i++) { var e = Array.prototype.entries.call(new Proxy([long + i], {})).next().value; seen += e[1] === long + i; } return seen;
});
run('define string through proxies', () => {
  var seen = 0; for (var i = 0; i < 5000; i++) { var o = {}; var p = new Proxy(new Proxy(o, {}), {}); Object.defineProperty(p, 'k', { value: long + i }); seen += o.k === long + i; } return seen;
});
run('rejected define through proxies', () => {
  var p = new Proxy(new Proxy(new String('str'), {}), {});
  var seen = 0; for (var i = 0; i < 5000; i++) { try { Object.defineProperty(p, '0', { value: long + i }); } catch (e) { seen += e instanceof TypeError; } } return seen;
});
