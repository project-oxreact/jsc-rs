// SPDX-License-Identifier: BSD-3-Clause
#include "probe.h"

// What scripts may do to a name a C class answers: a static function on the
// automatic prototype or on the object itself, a static value and a name the
// property callbacks claim. Each preparation, unread and read, is observed on
// a fresh object. The last kind is an ordinary object, as a control.

static JSValueRef method(JSContextRef c, JSObjectRef f, JSObjectRef self, size_t n,
    const JSValueRef a[], JSValueRef *e) {
    return JSValueMakeNumber(c, 42);
}
static JSValueRef value(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef *e) {
    return JSValueMakeNumber(c, 41);
}
static bool setter(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef v, JSValueRef *e) {
    return false;
}
static bool has(JSContextRef c, JSObjectRef o, JSStringRef n) { return is(n, "k"); }
static JSValueRef get(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef *e) {
    return is(n, "k") ? JSValueMakeNumber(c, 43) : NULL;
}

static int observe(int first, int last) {
    static const char *preps[] = {
        "", "void p.k;", "Object.seal(p);", "Object.freeze(p);", "Object.preventExtensions(p);",
        "void p.k; Object.seal(p);", "void p.k; Object.freeze(p);", "void p.k; Object.preventExtensions(p);",
        "Object.defineProperty(p,'k',{});", "Object.defineProperty(p,'k',{configurable:false});",
        "Object.defineProperty(p,'k',{writable:false});", "Object.defineProperty(p,'k',{writable:true});",
        "Object.defineProperty(p,'k',{enumerable:true});", "Object.defineProperty(p,'k',{enumerable:false});",
        "Object.defineProperty(p,'k',{value:7});", "Object.defineProperty(p,'k',{value:7,writable:true});",
        "Object.defineProperty(p,'k',{get(){return 9},configurable:true});",
        "p.k = 5;", "p.k = 5; Object.freeze(p);", "Reflect.deleteProperty(p,'k');",
        "p.z = 1; Object.freeze(p);",
    };
    static const char *probes[] = {
        "r = [Reflect.set(p,'k',1), typeof p.k, String(p.k).slice(0,12)]",
        "var h = Object.create(p); r = [Reflect.set(h,'k',2), Object.prototype.hasOwnProperty.call(h,'k'), typeof h.k]",
        "r = (function(){'use strict'; try { p.k = 3; return ['wrote', typeof p.k] } catch (x) { return [x.constructor.name] } })()",
        "r = [Reflect.deleteProperty(p,'k'), 'k' in p, typeof p.k]",
        "var d = Object.getOwnPropertyDescriptor(p,'k'); r = [d && [typeof d.value,d.writable,d.enumerable,d.configurable,typeof d.get], p.propertyIsEnumerable('k'), Object.prototype.hasOwnProperty.call(p,'k')]",
        "var f = []; for (var n in p) f.push(n); r = [Object.keys(p)+'', Object.getOwnPropertyNames(p)+'', f+'', Object.keys(Object.assign({},p))+'', Object.keys({...p})+'', JSON.stringify(p), Object.entries(p).map(e=>e[0])+'']",
        "r = [Object.isExtensible(p), Object.isSealed(p), Object.isFrozen(p)]",
        "r = [Reflect.defineProperty(p,'k',{value:8}), typeof p.k, String(p.k).slice(0,12)]",
    };
    static const char *kinds[] = {"proto-function", "own-function", "value", "claimed", "ordinary"};
    static const unsigned attributes[] = {0, kJSPropertyAttributeReadOnly, kJSPropertyAttributeDontEnum,
        kJSPropertyAttributeDontDelete,
        kJSPropertyAttributeReadOnly | kJSPropertyAttributeDontEnum | kJSPropertyAttributeDontDelete};
    for (int kind = first; kind <= last; kind++) {
        for (int a = 0; a < 5; a++) {
            if (kind >= 3 && a) continue;
            JSStaticFunction functions[] = {{"k", method, attributes[a]}, {0, 0, 0}};
            JSStaticValue values[] = {{"k", value, setter, attributes[a]}, {0, 0, 0, 0}};
            JSClassDefinition d = kJSClassDefinitionEmpty;
            if (kind < 2) d.staticFunctions = functions;
            if (kind == 1) d.attributes = kJSClassAttributeNoAutomaticPrototype;
            if (kind == 2) d.staticValues = values;
            if (kind == 3) { d.hasProperty = has; d.getProperty = get; }
            JSClassRef cls = kind == 4 ? NULL : JSClassCreate(&d);
            for (unsigned i = 0; i < sizeof preps / sizeof *preps; i++) {
                for (unsigned j = 0; j < sizeof probes / sizeof *probes; j++) {
                    G = JSGlobalContextCreate(NULL);
                    define("o", JSObjectMake(G, cls, NULL));
                    run(kind ? "var p = o, r" : "var p = Object.getPrototypeOf(o), r", NULL);
                    if (kind == 4)
                        run("p.k = function () { return 42 }", NULL);
                    // Reading the descriptor of a script accessor which replaced
                    // a static function of a prototype is a recorded difference.
                    if (kind == 0 && i == 16 && j == 4) {
                        JSGlobalContextRelease(G);
                        continue;
                    }
                    JSValueRef e = NULL;
                    run(preps[i], &e);
                    printf("%s a%u prep%u%s probe%u: ", kinds[kind], attributes[a], i, e ? " (threw)" : "", j);
                    e = NULL;
                    run(probes[j], &e);
                    if (e)
                        printf("threw %s\n", text(e));
                    else
                        printf("%s\n", text(run("JSON.stringify(r)", NULL)));
                    JSGlobalContextRelease(G);
                }
            }
            if (cls)
                JSClassRelease(cls);
        }
    }
    return 0;
}
