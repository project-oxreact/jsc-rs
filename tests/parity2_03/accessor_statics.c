// SPDX-License-Identifier: BSD-3-Clause
// A script accessor in place of a static function, before and after the
// function is first read, and an ordinary accessor as the control.
#include "probe.h"

static JSValueRef method(JSContextRef c, JSObjectRef f, JSObjectRef self, size_t n,
    const JSValueRef a[], JSValueRef *e) { return number(c, 42); }

static const char *prelude =
    "var log = [], token = {name: 'token'}, o2;"
    "function who(t) { return t === p ? 'p' : t === o ? 'o' : t === h ? 'h' : t === other ? 'other' : typeof t }"
    "var other = {name: 'other'};"
    "function get() { log.push('g:' + who(this)); return this === p ? 91 : 11 }"
    "function set(v) { log.push('s:' + who(this) + ':' + v) }"
    "function bad() { log.push('bad'); throw token }"
    "function badset() { log.push('badset'); throw token }"
    "var h = Object.create(p);"
    "function t(f) { log = []; var r; try { r = String(f()) } catch (x) { r = x === token ? 'token' : x.constructor.name } return r + ' [' + log.join() + ']' }";

static const char *installs[] = {
    "Object.defineProperty(p, 'answer', {get: get, set: set, configurable: true})",
    "Object.defineProperty(p, 'answer', {get: bad, set: badset, configurable: true})",
    "Object.defineProperty(p, 'answer', {get: get, set: set, enumerable: true, configurable: true})",
    "p.__defineGetter__('answer', get)",
    "Object.defineProperty(p, 'answer', {get: undefined, set: set, configurable: true})",
    "1",
    "p.answer = 5",
    "Object.defineProperty(p, 'answer', {value: 5})",
    "Object.freeze(p)",
    "Object.defineProperty(p, 'answer', {get: function () { log.push('native-self'); return 3 }.bind(null)})",
    "Object.defineProperty(p, 'answer', {get: Object.prototype.toString, configurable: true})",
    "Object.defineProperty(p, 'answer', {get: String.prototype.trim, set: Function.prototype, configurable: true})",
};

// Built-ins as the getter and setter of a plain object, the control with no
// class at all.
static const char *builtins[] = {
    "Object.prototype.toString", "Object.prototype.valueOf", "Function.prototype", "Date.now",
    "Array.prototype.join", "Array.prototype.push", "String.prototype.trim", "Math.random",
    "Array.isArray", "Function.prototype.call", "Number", "Object", "Reflect.ownKeys",
};

static const char *operations[] = {
    "p.answer", "h.answer", "o.answer", "Reflect.get(p, 'answer', other)", "Reflect.get(h, 'answer', other)",
    "p['answer']", "p?.answer", "var k = 'ans' + 'wer'; p[k]", "var {answer} = p; answer", "var {answer} = h; answer",
    "new Proxy(p, {}).answer", "new Proxy(h, {}).answer", "Reflect.get(new Proxy(p, {}), 'answer', other)",
    "with (p) answer", "p.answer + h.answer", "function f(x) { return x.answer } [f(p), f(h), f(p), f({answer: 1})]",
    "var d = Object.getOwnPropertyDescriptor(p, 'answer'); d && [d.value, d.writable, d.enumerable, d.configurable, typeof d.get, typeof d.set]",
    "var d = Reflect.getOwnPropertyDescriptor(p, 'answer'); d && [d.value, typeof d.get]",
    "var d = Object.getOwnPropertyDescriptor(h, 'answer'); String(d)",
    "var d = Object.getOwnPropertyDescriptors(p); Object.keys(d) + ':' + (d.answer && d.answer.value)",
    "var d = Object.getOwnPropertyDescriptor(new Proxy(p, {}), 'answer'); d && [d.value, typeof d.get]",
    "Object.prototype.hasOwnProperty.call(p, 'answer')", "Object.hasOwn(p, 'answer')", "'answer' in p", "'answer' in h",
    "Reflect.has(p, 'answer')", "p.propertyIsEnumerable('answer')", "Object.keys(p)", "Object.getOwnPropertyNames(p)",
    "Reflect.ownKeys(p).filter(k => typeof k === 'string')", "var r = []; for (var n in p) r.push(n); r", "var r = []; for (var n in h) r.push(n); r",
    "Object.values(p)", "Object.entries(p)", "Object.keys(Object.assign({}, p))", "Object.keys({...p})", "JSON.stringify(p)",
    "p.answer = 5", "h.answer = 6", "o.answer = 7", "Reflect.set(p, 'answer', 8)", "Reflect.set(p, 'answer', 8, other)",
    "Reflect.set(h, 'answer', 8, other)", "'use strict'; p.answer = 9", "'use strict'; h.answer = 9",
    "p.__lookupGetter__('answer') === get", "typeof p.__lookupGetter__('answer')", "typeof p.__lookupSetter__('answer')",
    "Reflect.deleteProperty(p, 'answer') + ':' + p.answer",
    "Object.defineProperty(p, 'answer', {}); 1", "Object.defineProperty(p, 'answer', {configurable: true}); 1",
    "Object.defineProperty(p, 'answer', {enumerable: false}); p.answer",
    "Object.defineProperty(p, 'answer', {value: 7}); p.answer", "Object.defineProperty(p, 'answer', {get: get}); p.answer",
    "Reflect.defineProperty(p, 'answer', {value: 91})", "Reflect.defineProperty(p, 'answer', {writable: true}) + ':' + p.answer",
    "Object.defineProperties(p, {answer: {value: 3}}); p.answer",
    "Object.freeze(p); [Object.isFrozen(p), Object.isSealed(p), p.answer]", "Object.seal(p); p.answer",
    "Object.preventExtensions(p); p.answer", "Object.isFrozen(p)", "Object.isSealed(p)",
    "Object.preventExtensions(p); [Object.isFrozen(p), Object.isSealed(p)]",
    "p.__defineSetter__('answer', set); p.answer", "p.toString === Object.prototype.toString",
    "delete p.answer", "delete h.answer", "delete o.answer", "delete p.answer; Object.getOwnPropertyNames(p)",
    "p.__defineGetter__('answer', get); p.answer", "Object.create(p, {}).answer", "class C extends Object { m() { return super.answer } } Object.setPrototypeOf(C.prototype, p); new C().m()",
    "var r; for (var n in p) r = p[n]; r", "Object.getOwnPropertyDescriptor(p, 'answer')?.value === p.answer",
    "new Proxy(p, {getOwnPropertyDescriptor(t, k) { log.push('trap'); return Reflect.getOwnPropertyDescriptor(t, k) }}).answer",
    "var d = Object.getOwnPropertyDescriptor(new Proxy(p, {getOwnPropertyDescriptor(t, k) { log.push('trap'); return Reflect.getOwnPropertyDescriptor(t, k) }}), 'answer'); d && d.value",
    "Object.defineProperty(new Proxy(p, {}), 'answer', {configurable: true}); 1",
    "Object.defineProperty(p, 'answer', {value: 91}); p.answer", "Object.defineProperty(p, 'answer', {value: 91, writable: false, enumerable: false, configurable: true}); p.answer",
    "Object.defineProperty(p, 'answer', {value: 91, configurable: false}); p.answer", "Object.defineProperty(p, 'answer', {get writable() { log.push('field'); return true }}); p.answer",
    "p.answer++", "p.answer += 1", "p.answer ?\?= 4", "typeof p.answer", "delete p.answer; typeof p.answer",
};

int main(void) {
    static JSStaticFunction functions[] = {{"answer", method, 0}, {0, 0, 0}};
    G = JSGlobalContextCreate(NULL);
    ev("var hits = 0, o = {}; function get() { ++hits; return 91 } Object.defineProperty(o, 'answer', {get: get, configurable: true}); var d = Object.getOwnPropertyDescriptor(o, 'answer'); [d.get === get, typeof d.value, hits, o.answer, hits].join()");
    JSGlobalContextRelease(G);
    for (unsigned i = 0; i < sizeof builtins / sizeof *builtins; i++) {
        G = JSGlobalContextCreate(NULL);
        define("source", string(G, builtins[i]));
        ev("var f = eval(source), q = {length: 0}; Object.defineProperty(q, 'a', {get: f, set: f}); function t(g) { try { var v = g(); return typeof v === 'number' ? 'number' : typeof v + ' ' + String(v) } catch (x) { return x.constructor.name } } [t(function () { return q.a }), t(function () { q.a = '1'; return q.length }), t(function () { return Object.assign({}, {get a() { return 2 }}, q).a }), t(function () { return Reflect.get(q, 'a') }), t(function () { return new Proxy(q, {}).a })].join(' | ')");
        ev("1 + 1");
        JSGlobalContextRelease(G);
    }
    for (int kind = 0; kind < 2; kind++) {
        JSClassDefinition d = kJSClassDefinitionEmpty;
        d.staticFunctions = functions;
        if (kind)
            d.attributes = kJSClassAttributeNoAutomaticPrototype;
        JSClassRef cls = JSClassCreate(&d);
        for (int warm = 0; warm < 2; warm++)
            for (unsigned i = 0; i < sizeof installs / sizeof *installs; i++)
                // The read state is crossed with the installs it can change:
                // accessors, none and freeze.
                if (!warm || i == 0 || i == 1 || i == 5 || i == 8)
                for (unsigned j = 0; j < sizeof operations / sizeof *operations; j++) {
                    G = JSGlobalContextCreate(NULL);
                    define("o", JSObjectMake(G, cls, NULL));
                    run(kind ? "var p = o" : "var p = Object.getPrototypeOf(o)", NULL);
                    run(prelude, NULL);
                    if (warm)
                        run("p.answer", NULL);
                    run(installs[i], NULL);
                    define("source", string(G, operations[j]));
                    printf("k%d w%d i%u op%u: %s\n", kind, warm, i, j,
                        text(run("t(function () { return eval(source) })", NULL)));
                    JSGlobalContextRelease(G);
                }
        JSClassRelease(cls);
    }
    return 0;
}
