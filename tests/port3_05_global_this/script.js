// A sloppy `this` can be the global object, so global names must stay dynamic.
function Harness(message) { this.message = message || ""; }
function write(name, value) { this[name] = value; }
function remove(name) { return delete this[name]; }
var kept = 'var', total = 0;
write('kept', 'through this'); print(kept);
write('implicit', 1); print(implicit);
Harness('plain call'); print(message);
print(remove('implicit'), typeof implicit);
print(remove('kept'), kept);
for (var i = 0; i < 100; i++) { write('total', total + 1); total += 1; }
print(total, new Harness('x').message, message);
(function () { Object.defineProperty(this, 'late', { get: function () { return 'accessor'; }, configurable: true }); })();
print(late);
