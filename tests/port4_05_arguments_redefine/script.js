function run(label, f) { var out; try { out = String(f()); } catch (e) { out = 'THROW ' + e.constructor.name + ': ' + e.message; } print(label, '=>', out); }
var seven = function () { return 7; };
function desc(a, i) { var d = Object.getOwnPropertyDescriptor(a, i); return d ? [typeof d.get, d.value, d.writable, d.enumerable, d.configurable].join() : 'none'; }
run('accessor', () => (function (a) { Object.defineProperty(arguments, '0', {get: seven}); return [a, arguments[0], desc(arguments, 0)]; })(1));
run('accessor then write formal', () => (function (a) { Object.defineProperty(arguments, '0', {get: seven, configurable: true}); a = 9; return [a, arguments[0]]; })(1));
run('accessor then data', () => (function (a) { Object.defineProperty(arguments, '0', {get: seven, configurable: true}); Object.defineProperty(arguments, '0', {value: 3, writable: true}); a = 9; var first = [a, arguments[0]]; arguments[0] = 4; return first.concat([a, arguments[0]]); })(1));
run('setter', () => (function (a) { var seen; Object.defineProperty(arguments, '0', {set: v => seen = v, configurable: true}); arguments[0] = 5; return [a, seen, arguments[0]]; })(1));
run('readonly', () => (function (a) { Object.defineProperty(arguments, '0', {writable: false}); a = 9; return [a, arguments[0], desc(arguments, 0)]; })(1));
run('readonly with value', () => (function (a) { Object.defineProperty(arguments, '0', {value: 3, writable: false}); var b = a; a = 9; return [b, a, arguments[0]]; })(1));
run('readonly configurable redefine', () => (function (a) { Object.defineProperty(arguments, '0', {value: 3, writable: false}); Object.defineProperty(arguments, '0', {value: 4}); return [a, arguments[0]]; })(1));
run('value keeps alias', () => (function (a) { Object.defineProperty(arguments, '0', {value: 3}); var b = a; a = 9; return [b, arguments[0]]; })(1));
run('refused redefine keeps alias', () => (function (a) { Object.defineProperty(arguments, '0', {configurable: false}); var ok = Reflect.defineProperty(arguments, '0', {get: seven}); a = 9; return [ok, arguments[0]]; })(1));
run('accessor then delete', () => (function (a) { Object.defineProperty(arguments, '0', {get: seven, configurable: true}); var d = delete arguments[0]; arguments[0] = 2; a = 9; return [d, a, arguments[0]]; })(1));
run('defineProperties', () => (function (a, b) { Object.defineProperties(arguments, {0: {get: seven}, 1: {writable: false}}); a = 8; b = 9; return [a, b, arguments[0], arguments[1]]; })(1, 2));
run('over proxy', () => (function (a) { var p = new Proxy(arguments, {}); Object.defineProperty(p, '0', {get: seven}); return [a, arguments[0]]; })(1));
run('unsupplied', () => (function (a, b) { Object.defineProperty(arguments, '1', {get: seven, configurable: true}); b = 3; return [b, arguments[1]]; })(1));
run('escaped closure', () => { var f = (function (a) { Object.defineProperty(arguments, '0', {get: seven}); return () => a; })(5); return f(); });
