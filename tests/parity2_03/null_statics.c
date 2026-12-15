// SPDX-License-Identifier: BSD-3-Clause
// Static functions which their class declares without a callback.
#include "probe.h"

static JSValueRef method(JSContextRef c, JSObjectRef f, JSObjectRef self, size_t n,
    const JSValueRef a[], JSValueRef *e) { return number(c, 42); }

static const char *prelude =
    "var h = Object.create(p), log = [];"
    "function t(f) { var r; try { r = f(); r = typeof r === 'function' ? 'fn' : typeof r === 'object' && r ? JSON.stringify(r) : String(r) }"
    " catch (x) { r = x.constructor.name + ': ' + x.message } return r }";

static const char *operations[] = {
    "p.answer", "h.answer", "o.answer", "typeof p.answer", "p['ans' + 'wer']", "Reflect.get(p, 'answer', {})",
    "new Proxy(p, {}).answer", "var {answer} = p; answer", "'answer' in p", "'answer' in h",
    "Object.prototype.hasOwnProperty.call(p, 'answer')", "Object.hasOwn(p, 'answer')",
    "Object.getOwnPropertyDescriptor(p, 'answer')", "Reflect.getOwnPropertyDescriptor(p, 'answer')",
    "Object.getOwnPropertyDescriptor(h, 'answer')", "Object.getOwnPropertyDescriptors(p)",
    "p.propertyIsEnumerable('answer')", "Object.keys(p)", "Object.getOwnPropertyNames(p)",
    "Reflect.ownKeys(p).filter(k => typeof k === 'string')", "var r = []; for (var n in p) r.push(n); r",
    "Object.values(p)", "Object.entries(p)", "Object.assign({}, p)", "({...p})", "JSON.stringify(p)",
    "p.answer = 5; p.answer", "h.answer = 6; [h.answer, Object.hasOwn(h, 'answer')]",
    "Reflect.set(p, 'answer', 8)", "'use strict'; p.answer = 9; p.answer", "'use strict'; h.answer = 9; h.answer",
    "p.__lookupGetter__('answer')", "p.__lookupSetter__('answer')",
    "Reflect.deleteProperty(p, 'answer') + ':' + ('answer' in p)", "Reflect.deleteProperty(p, 'answer'); p.answer",
    "Object.defineProperty(p, 'answer', {}); p.answer", "Object.defineProperty(p, 'answer', {value: 7}); p.answer",
    "Object.defineProperty(p, 'answer', {get: function () { return 3 }}); p.answer",
    "Object.defineProperty(p, 'answer', {configurable: true}); p.answer",
    "Reflect.defineProperty(p, 'answer', {value: 7, writable: true})",
    "p.__defineGetter__('answer', function () { return 3 }); p.answer",
    "Object.freeze(p); 'frozen'", "Object.seal(p); 'sealed'", "Object.preventExtensions(p); p.answer",
    "Object.isFrozen(p)", "Object.preventExtensions(p); Object.isFrozen(p)",
    "Object.preventExtensions(p); Object.isSealed(p)",
    "new Proxy(p, {get() { return 1 }}).answer", "Object.keys(new Proxy(p, {}))",
    "Object.getOwnPropertyDescriptor(new Proxy(p, {}), 'answer')",
    "p.answer === p.answer", "Object.defineProperty(p, 'answer', {get: function () { return 3 }, configurable: true}); Object.getOwnPropertyDescriptor(p, 'answer')",
};

int main(void) {
    static const unsigned attributes[] = {0, kJSPropertyAttributeReadOnly, kJSPropertyAttributeDontEnum,
        kJSPropertyAttributeDontDelete};
    for (int kind = 0; kind < 2; kind++)
        for (int shape = 0; shape < 4; shape++)
            for (unsigned a = 0; a < 4; a++) {
                if (shape && a) continue;
                JSStaticFunction null_one[] = {{"answer", NULL, attributes[a]}, {0, 0, 0}};
                JSStaticFunction full[] = {{"answer", method, 0}, {0, 0, 0}};
                JSClassDefinition parent = kJSClassDefinitionEmpty, child = kJSClassDefinitionEmpty;
                parent.staticFunctions = shape == 1 ? full : null_one;
                child.staticFunctions = shape == 2 ? full : null_one;
                if (kind) parent.attributes = child.attributes = kJSClassAttributeNoAutomaticPrototype;
                JSClassRef base = JSClassCreate(&parent);
                child.parentClass = shape ? base : NULL;
                JSClassRef cls = JSClassCreate(&child);
                for (unsigned j = 0; j < sizeof operations / sizeof *operations; j++) {
                    G = JSGlobalContextCreate(NULL);
                    define("o", JSObjectMake(G, cls, NULL));
                    run(kind ? "var p = o" : "var p = Object.getPrototypeOf(o)", NULL);
                    run(prelude, NULL);
                    define("source", string(G, operations[j]));
                    printf("k%d w%d i%u op%u: %s\n", kind, shape, a, j,
                        text(run("t(function () { return eval(source) })", NULL)));
                    JSGlobalContextRelease(G);
                }
                JSClassRelease(cls);
                JSClassRelease(base);
            }
    // Reading from C, before a script has touched the object.
    for (int kind = 0; kind < 2; kind++) {
        JSStaticFunction null_one[] = {{"answer", NULL, 0}, {0, 0, 0}};
        JSClassDefinition d = kJSClassDefinitionEmpty;
        d.staticFunctions = null_one;
        if (kind) d.attributes = kJSClassAttributeNoAutomaticPrototype;
        JSClassRef cls = JSClassCreate(&d);
        G = JSGlobalContextCreate(NULL);
        JSObjectRef o = JSObjectMake(G, cls, NULL);
        JSStringRef name = JSStringCreateWithUTF8CString("answer");
        JSValueRef e = NULL;
        JSValueRef v = JSObjectGetProperty(G, o, name, &e);
        printf("k%d w9 i0 op0: %s has=%d", kind, e ? text(e) : text(v), JSObjectHasProperty(G, o, name));
        e = NULL;
        printf(" delete=%d\n", JSObjectDeleteProperty(G, o, name, &e));
        // The automatic prototype, which no script has touched either.
        o = JSObjectMake(G, cls, NULL);
        JSObjectRef prototype = JSValueToObject(G, JSObjectGetPrototype(G, o), NULL);
        e = NULL;
        v = JSObjectGetProperty(G, kind ? o : prototype, name, &e);
        printf("k%d again: %s\n", kind, e ? text(e) : text(v));
        JSStringRelease(name);
        JSGlobalContextRelease(G);
        JSClassRelease(cls);
    }
    return 0;
}
