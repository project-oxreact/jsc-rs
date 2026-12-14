var names = 'anchor big blink bold fixed fontcolor fontsize italics link small strike sub sup'.split(' ');
var log;
function text(tag, value) { return { toString() { log.push(tag); return value } } }
function thrown(f) { try { f(); return 'no throw' } catch (e) { return e.constructor.name + ': ' + e.message.split(' (evaluating')[0] } }
names.forEach(n => {
    var f = String.prototype[n], d = Object.getOwnPropertyDescriptor(String.prototype, n);
    print(n, f.name, f.length, d.writable, d.enumerable, d.configurable, 'prototype' in f);
    print(f.call('a"b<>&', 'x"y"<>&\''), 's'[n](), f.call(12, null));
    log = [];
    print(f.call(text('this', 'S'), text('value', 'V')), log.join());
    print(thrown(() => f.call(null, text('value', 'V'))));
    print(thrown(() => f.call(undefined)));
});
log = [];
var bad = { toString() { log.push('this'); throw 'from this' } };
try { String.prototype.link.call(bad, text('value', 'V')) } catch (e) { print(e, log.join()) }
try { 'a'.link({ toString() { throw 'from value' } }) } catch (e) { print(e) }
print(thrown(() => String.prototype.big.call(Symbol('s'))));
print(thrown(() => 'a'.anchor(Symbol('s'))));
print('a'.big({ toString() { throw 'never read' } }));
print('\ud800"'.fontsize('\udc00"').length, '"""'.fontcolor('"""'));
