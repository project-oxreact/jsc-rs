for (var n of ['input','$_','lastMatch','$&','lastParen','$+','leftContext','$`','rightContext',"$'",'$1','$9','multiline','$*']) {
  var d = Object.getOwnPropertyDescriptor(RegExp, n); if (!d) { print(n, 'absent'); continue }
  print(n, d.get && d.get.name, String(d.get).replace(/\n\s*/g,' '), d.set && d.set.name, d.set && String(d.set).replace(/\n\s*/g,' '));
}
var s = Object.getOwnPropertyDescriptor(RegExp, Symbol.species).get; print(s.name, String(s).replace(/\n\s*/g,' '));
for (var [o,k] of [[Map.prototype,'size'],[Object.prototype,'__proto__'],[RegExp.prototype,'flags'],[ArrayBuffer.prototype,'byteLength']]) { var g = Object.getOwnPropertyDescriptor(o,k).get; print(k, g.name, String(g).replace(/\n\s*/g,' ')) }
// The table's order, and `$*` as the other name of `multiline`.
print(Object.getOwnPropertyNames(RegExp).filter(n => !['length', 'name', 'prototype'].includes(n)).join(' '));
RegExp.multiline = 1; print(RegExp.multiline, RegExp['$*']);
RegExp['$*'] = 0; print(RegExp.multiline, RegExp['$*']);
for (var key of ['$*', 'multiline']) { try { Object.getOwnPropertyDescriptor(RegExp, key).get.call({}) } catch (e) { print(e.constructor.name, e.message) } }
