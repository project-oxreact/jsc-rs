// `RegExp(pattern, flags)` and `new RegExp(pattern, flags)` for object
// arguments: IsRegExp, the same-constructor return, and the order of every hook.
var log = [];
function show(v) {
    if (v instanceof RegExp) return '/' + v.source + '/' + v.flags + '@' + v.lastIndex;
    return String(v);
}
function t(label, f) {
    log = [];
    var out;
    try { out = show(f()); } catch (e) { out = 'throws ' + e.constructor.name + (e.message === 'boom' ? ' boom' : ''); }
    print(label + ': ' + out + (log.length ? ' [' + log.join(' ') + ']' : ''));
}
function boom() { throw new Error('boom'); }
function hook(object, key, name, value) {
    Object.defineProperty(object, key, { configurable: true, get: function () { log.push(name); return typeof value === 'function' ? value() : value; } });
    return object;
}
function text(name, value) { return { toString: function () { log.push(name); return value; } }; }
function regex(match) { var re = /ab/g; re.lastIndex = 1; if (arguments.length) Object.defineProperty(re, Symbol.match, { value: match }); return re; }
function like(match) {
    var o = { toString: function () { log.push('toString'); return 'str'; } };
    hook(o, Symbol.match, 'match', match);
    hook(o, 'source', 'source', 'xy');
    hook(o, 'flags', 'flags', 'i');
    hook(o, 'constructor', 'constructor', Object);
    return o;
}
function target(value) {
    var f = function () {}.bind(null);
    return hook(f, 'prototype', 'prototype', value === undefined ? RegExp.prototype : value);
}

[undefined, false, 0, -0, '', null, NaN, true, 1, 'x', {}].forEach(function (match, i) {
    t('brand match=' + i, function () { var re = i ? regex(match) : regex(); var r = RegExp(re); return (r === re ? 'same ' : 'copy ') + show(r); });
});
t('brand new', function () { var re = regex(); var r = new RegExp(re); return (r === re ? 'same ' : 'copy ') + show(r); });
t('brand flags', function () { var re = regex(); hook(re, 'constructor', 'constructor', RegExp); var r = RegExp(re, 'i'); return (r === re ? 'same ' : 'copy ') + show(r); });
t('brand other constructor', function () { var re = regex(); re.constructor = null; return RegExp(re) === re; });
t('brand own hooks call', function () { var re = regex(); hook(re, Symbol.match, 'match', false); hook(re, 'constructor', 'constructor', RegExp); hook(re, 'source', 'source', 'no'); hook(re, 'flags', 'flags', 'm'); return RegExp(re); });
t('brand own hooks new', function () { var re = regex(); hook(re, Symbol.match, 'match', true); hook(re, 'constructor', 'constructor', RegExp); hook(re, 'source', 'source', 'no'); return new RegExp(re); });
[false, true].forEach(function (construct) {
    var make = function (p, f) { return construct ? new RegExp(p, f) : RegExp(p, f); };
    var kind = construct ? 'new ' : 'call ';
    t(kind + 'match throws', function () { return make(hook(regex(), Symbol.match, 'match', boom)); });
    t(kind + 'match throws before flags', function () { return make(hook({}, Symbol.match, 'match', boom), text('flags', 'g')); });
    t(kind + 'constructor throws', function () { return make(hook(regex(), 'constructor', 'constructor', boom)); });
    t(kind + 'constructor throws with flags', function () { return make(hook(regex(), 'constructor', 'constructor', boom), 'i'); });
    [true, false, undefined, 0, 'y'].forEach(function (match, i) {
        t(kind + 'like ' + i, function () { return make(like(match)); });
        t(kind + 'like flags ' + i, function () { return make(like(match), text('flagsArg', 'm')); });
    });
    t(kind + 'source throws', function () { return make(hook(like(true), 'source', 'source', boom)); });
    t(kind + 'flags getter throws', function () { return make(hook(like(true), 'flags', 'flags', boom)); });
    t(kind + 'source then flags text', function () { return make(hook(hook(like(true), 'source', 'source', text('sourceText', 'q')), 'flags', 'flags', text('flagsText', 'g'))); });
    t(kind + 'plain both', function () { return make(text('pattern', 'p'), text('flags', 'g')); });
    t(kind + 'pattern throws', function () { return make({ toString: boom }, text('flags', 'g')); });
    t(kind + 'bad flags', function () { return make(text('pattern', 'p'), text('flags', 'gg')); });
    t(kind + 'bad pattern', function () { return make(text('pattern', '('), text('flags', 'g')); });
    t(kind + 'flags only object', function () { return make('z', text('flags', 'y')); });
    t(kind + 'symbol pattern', function () { return make(Symbol('p'), text('flags', 'g')); });
    t(kind + 'symbol flags', function () { return make(text('pattern', 'p'), Symbol('f')); });
    t(kind + 'symbol flags on brand', function () { return make(regex(), Symbol('f')); });
    t(kind + 'compile in flags', function () { var re = regex(); return make(re, { toString: function () { re.compile('later'); return 'i'; } }); });
});
t('compile in constructor getter', function () { var re = regex(); hook(re, 'constructor', 'constructor', function () { re.compile('later'); return null; }); return RegExp(re); });
t('compile in match getter', function () { var re = regex(); hook(re, Symbol.match, 'match', function () { re.compile('later'); return false; }); return RegExp(re); });
t('same like', function () { var o = like(true); hook(o, 'constructor', 'constructor', RegExp); return RegExp(o) === o; });
t('same like, flags given', function () { var o = like(true); hook(o, 'constructor', 'constructor', RegExp); return RegExp(o, 'g'); });
t('falsy like with constructor', function () { var o = like(false); hook(o, 'constructor', 'constructor', RegExp); return RegExp(o); });

t('derived brand', function () { return Reflect.construct(RegExp, [regex(), text('flags', 'i')], target()); });
t('derived brand falsy', function () { return Reflect.construct(RegExp, [regex(false)], target()); });
t('derived like', function () { return Reflect.construct(RegExp, [like(true)], target()); });
t('derived plain', function () { return Reflect.construct(RegExp, [text('pattern', 'p'), text('flags', 'g')], target()); });
t('derived prototype throws', function () { return Reflect.construct(RegExp, [like(true)], hook(function () {}.bind(null), 'prototype', 'prototype', boom)); });
t('derived brand prototype throws first', function () { return Reflect.construct(RegExp, [regex(), text('flags', 'i')], hook(function () {}.bind(null), 'prototype', 'prototype', boom)); });
t('derived symbol flags', function () { return Reflect.construct(RegExp, ['a', Symbol('f')], target()); });

var protoMatch = Object.getOwnPropertyDescriptor(RegExp.prototype, Symbol.match);
hook(RegExp.prototype, Symbol.match, 'protoMatch', false);
t('prototype match falsy', function () { var re = /q/; return RegExp(re) === re; });
t('prototype match new', function () { return new RegExp(/q/y); });
hook(RegExp.prototype, Symbol.match, 'protoMatch', boom);
t('prototype match throws', function () { return new RegExp(/q/); });
Object.defineProperty(RegExp.prototype, Symbol.match, protoMatch);

t('call', function () { var re = regex(); return RegExp.call(null, re) === re; });
t('apply', function () { var re = regex(); return RegExp.apply(re, [re]) === re; });
t('bound', function () { var re = regex(); return RegExp.bind(null, re)() === re; });
t('proxy call', function () { var re = regex(); return new Proxy(RegExp, {})(re) === re; });
t('proxy constructor value', function () { var re = regex(); var p = new Proxy(RegExp, {}); re.constructor = p; return RegExp(re) === re; });
t('reflect', function () { var re = regex(); return Reflect.construct(RegExp, [re]) === re; });
t('subclass instance', function () { class R extends RegExp {} var re = new R('a'); var r = RegExp(re); return (r === re) + ' ' + (r instanceof R); });
t('subclass of fake', function () { class R extends RegExp {} var r = new R(like(true)); return (r instanceof R) + ' ' + show(r); });
var other = createGlobalObject();
t('other realm function', function () { var re = regex(); var r = other.RegExp(re); return (r === re) + ' ' + (r instanceof other.RegExp) + ' ' + (r instanceof RegExp); });
t('other realm pattern', function () { var re = new other.RegExp('o'); var r = RegExp(re); return (r === re) + ' ' + (r instanceof RegExp); });
t('other realm constructor match', function () { var re = regex(); re.constructor = other.RegExp; return other.RegExp(re) === re; });
