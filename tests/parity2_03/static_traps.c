// SPDX-License-Identifier: BSD-3-Clause
// Proxy traps over a static function which a script accessor has replaced.
#include "probe.h"
static JSValueRef method(JSContextRef c, JSObjectRef f, JSObjectRef self, size_t n,
    const JSValueRef a[], JSValueRef *e) { return number(c, 42); }
int main(void) {
    static JSStaticFunction functions[] = {{"answer", method, 0}, {0, 0, 0}};
    JSClassDefinition d = kJSClassDefinitionEmpty;
    d.staticFunctions = functions;
    JSClassRef cls = JSClassCreate(&d);
    static const char *ops[] = {
        "new Proxy(p, {get(t, k, r) { log.push('T'); return Reflect.get(t, k, r) }}).answer",
        "new Proxy(p, {get(t, k, r) { log.push('T'); return 1 }}).answer",
        "'answer' in new Proxy(p, {has() { log.push('T'); return false }})",
        "Reflect.set(new Proxy(p, {set() { log.push('T'); return true }}), 'answer', 1)",
        "Reflect.defineProperty(new Proxy(p, {defineProperty() { log.push('T'); return true }}), 'answer', {value: 1})",
        "Reflect.deleteProperty(new Proxy(p, {deleteProperty() { log.push('T'); return true }}), 'answer')",
        "Object.keys(new Proxy(p, {ownKeys(t) { log.push('T'); return ['answer'] }}))",
        "Object.keys(new Proxy(p, {}))",
        "Object.getOwnPropertyDescriptor(new Proxy(p, {getOwnPropertyDescriptor() { log.push('T'); return {value: 2, configurable: true} }}), 'answer').value",
        "Object.getOwnPropertyDescriptor(new Proxy(p, {getOwnPropertyDescriptor() { log.push('T') }}), 'answer')",
        "Object.freeze(new Proxy(p, {})); p.answer",
        "Object.seal(new Proxy(p, {})); p.answer",
        "Object.isFrozen(new Proxy(p, {}))",
        "Object.preventExtensions(p); Object.isFrozen(new Proxy(p, {}))",
        "Object.entries(new Proxy(p, {})).length",
        "new Proxy(p, {}).propertyIsEnumerable('answer')",
        "Object.prototype.hasOwnProperty.call(new Proxy(p, {}), 'answer')",
        "new Proxy(p, {}).__lookupGetter__('answer')",
        "Reflect.ownKeys(new Proxy(p, {preventExtensions(t) { return Reflect.preventExtensions(t) }}))",
        "var q = {m() { return super.answer }}; Object.setPrototypeOf(q, new Proxy(p, {})); q.m()",
        "var q = {m() { return super.answer }}; Object.setPrototypeOf(q, new Proxy(p, {get(t, k, r) { log.push('T'); return Reflect.get(t, k, r) }})); q.m()",
    };
    for (int i = 0; i < 2; i++)
        for (unsigned j = 0; j < sizeof ops / sizeof *ops; j++) {
            G = JSGlobalContextCreate(NULL);
            define("o", JSObjectMake(G, cls, NULL));
            run("var p = Object.getPrototypeOf(o), log = [], token = {};", NULL);
            run(i ? "Object.defineProperty(p, 'answer', {get: function () { log.push('bad'); throw token }, configurable: true})"
                  : "Object.defineProperty(p, 'answer', {get: function () { log.push('g'); return 91 }, configurable: true})", NULL);
            define("source", string(G, ops[j]));
            printf("i%d op%u: %s\n", i, j, text(run("(function () { var r; try { r = String(eval(source)) } catch (x) { r = x === token ? 'token' : x.constructor.name } return r + ' [' + log.join() + ']' })()", NULL)));
            JSGlobalContextRelease(G);
        }
    return 0;
}
