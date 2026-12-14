// SPDX-License-Identifier: BSD-3-Clause
#include "probe.h"

// The order static members are listed in, their use from C and through other
// receivers, and static functions of a global object's class. A DontEnum
// function is read before it is overwritten: written unread, its place in the
// enumeration order is a recorded difference.

static JSValueRef method(JSContextRef c, JSObjectRef f, JSObjectRef self, size_t n,
    const JSValueRef a[], JSValueRef *e) {
    return JSValueMakeNumber(c, 42);
}
static JSValueRef value(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef *e) {
    return string(c, utf8(n));
}

#define F(n, a) {n, method, a}
#define V(n, a) {n, value, 0, a}

static bool claims(JSContextRef c, JSObjectRef o, JSStringRef n) { return is(n, "k"); }
static JSValueRef claimed(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef *e) {
    return is(n, "k") ? JSValueMakeNumber(c, 43) : NULL;
}

static void names(const char *label, JSObjectRef object) {
    JSPropertyNameArrayRef all = JSObjectCopyPropertyNames(G, object);
    printf("%s:", label);
    for (size_t i = 0; i < JSPropertyNameArrayGetCount(all); i++)
        printf(" %s", utf8(JSPropertyNameArrayGetNameAtIndex(all, i)));
    printf("\n");
    JSPropertyNameArrayRelease(all);
}

static void cprop(const char *what, JSObjectRef object, const char *name) {
    JSStringRef key = str(name);
    JSValueRef e = NULL;
    JSValueRef got = JSObjectGetProperty(G, object, key, &e);
    printf("%s %s: has=%d get=%s\n", what, name, JSObjectHasProperty(G, object, key), text(got));
    JSStringRelease(key);
}

int main(void) {
    static JSStaticFunction many[] = {
        F("alpha", 0), F("beta", 0), F("gamma", 0), F("delta", 0), F("epsilon", 0),
        F("zeta", 0), F("eta", 0), F("theta", 0), F("iota", 0), F("kappa", 0),
        F("lambda", 0), F("mu", 0), F("nu", 0), F("xi", 0), F("omicron", 0), F("pi", 0),
        F("a", 0), F("ab", 0), F("abc", 0), F("abcd", 0), F("abcdefg", 0), F("abcdefgh", 0),
        F("abcdefghijklmnop", 0), F("abcdefghijklmnopq", 0),
        F("abcdefghijklmnopqrstuvwxyzabcdefg", 0),
        F("abcdefghijklmnopqrstuvwxyzabcdefghijklmnopqrstuvwxyz0123456789", 0),
        F("abcdefghijklmnopqrstuvwxyzabcdefghijklmnopqrstuvwxyzabcdefghijklmnopqrstuvwxyzabcdefghijklmnopqrstuv", 0),
        F("\xc3\xa9t\xc3\xa9", 0), F("\xce\xb1\xce\xb2\xce\xb3", 0), F("alpha", kJSPropertyAttributeReadOnly),
        {0, 0, 0}};
    static JSStaticValue values[] = {
        V("v1", 0), V("v2", 0), V("v3", 0), V("v4", 0), V("v5", 0), V("v6", 0), V("v7", 0),
        V("v8", kJSPropertyAttributeDontEnum), V("v9", 0), {0, 0, 0, 0}};
    static JSStaticFunction own[] = {F("own1", 0), F("own2", kJSPropertyAttributeDontEnum),
        F("own3", kJSPropertyAttributeReadOnly), {0, 0, 0}};
    static JSStaticFunction base[] = {F("base1", 0), F("base2", 0), F("own1", 0), {0, 0, 0}};
    static JSStaticValue basev[] = {V("bv", 0), V("v1", 0), {0, 0, 0, 0}};

    JSClassDefinition d = kJSClassDefinitionEmpty;
    d.staticFunctions = many;
    d.staticValues = values;
    JSClassRef big = JSClassCreate(&d);
    G = JSGlobalContextCreate(NULL);
    JSObjectRef o = JSObjectMake(G, big, NULL);
    define("o", o);
    ev("Object.keys(Object.getPrototypeOf(o)).join()");
    ev("Object.getOwnPropertyNames(Object.getPrototypeOf(o)).join()");
    ev("Object.keys(o).join()");
    ev("Object.getOwnPropertyNames(o).join()");
    ev("var r = []; for (var n in o) r.push(n); r.join()");
    names("copy", o);
    JSGlobalContextRelease(G);

    JSClassDefinition b = kJSClassDefinitionEmpty;
    b.staticFunctions = base;
    b.staticValues = basev;
    b.attributes = kJSClassAttributeNoAutomaticPrototype;
    JSClassRef parent = JSClassCreate(&b);
    d = kJSClassDefinitionEmpty;
    d.parentClass = parent;
    d.staticFunctions = own;
    d.staticValues = values;
    d.attributes = kJSClassAttributeNoAutomaticPrototype;
    JSClassRef child = JSClassCreate(&d);
    G = JSGlobalContextCreate(NULL);
    o = JSObjectMake(G, child, NULL);
    define("o", o);
    ev("o.zz = 1; Object.keys(o).join()");
    ev("Object.getOwnPropertyNames(o).join()");
    ev("var r = []; for (var n in o) r.push(n); r.join()");
    ev("Object.keys(Object.assign({}, o)).join()");
    ev("Object.entries(o).length + ' ' + Object.values(o).length");
    ev("JSON.stringify(Object.keys({...o}))");
    ev("void o.own2; o.own2 = 5; o.own1 = 6; Object.keys(o).join()");
    names("copy", o);
    ev("Object.freeze(o); [Object.isFrozen(o), Object.isSealed(o), Object.keys(o).join()].join('|')");
    ev("[Reflect.set(o, 'own1', 1), Reflect.set(o, 'base1', 1), Reflect.set(o, 'v1', 1), Reflect.set(o, 'zz', 2), String(o.own1).slice(0, 8)].join()");
    JSGlobalContextRelease(G);

    /* One class with a static value and functions of each attribute */
    static JSStaticValue one[] = {V("answer", 0), {0, 0, 0, 0}};
    static JSStaticFunction three[] = {F("ro", kJSPropertyAttributeReadOnly),
        F("hidden", kJSPropertyAttributeDontEnum), F("other", 0), {0, 0, 0}};
    d = kJSClassDefinitionEmpty;
    d.className = "M";
    d.staticValues = one;
    d.staticFunctions = three;
    JSClassRef mixed = JSClassCreate(&d);
    G = JSGlobalContextCreate(NULL);
    define("o", JSObjectMake(G, mixed, NULL));
    define("p", JSObjectMake(G, mixed, NULL));
    define("q", JSObjectMake(G, mixed, NULL));
    ev("(function () { 'use strict'; var proto = Object.getPrototypeOf(o); proto.ro = 1; return typeof proto.ro; })()");
    ev("var fp = Object.getPrototypeOf(p); Object.freeze(fp); Object.isFrozen(fp)");
    ev("String(Object.getPrototypeOf(q).__lookupGetter__('other'))");
    ev("o.hidden = 2; Object.keys(Object.getPrototypeOf(o)).join()");
    JSObjectRef heir = JSObjectMake(G, NULL, NULL);
    JSObjectSetPrototype(G, heir, JSValueToObject(G, run("o", NULL), NULL));
    JSStringRef answer = str("answer");
    JSValueRef thrown = NULL;
    JSObjectSetProperty(G, heir, answer, number(G, 5), kJSPropertyAttributeDontEnum, &thrown);
    JSStringRelease(answer);
    define("child", heir);
    ev("child.answer + ' ' + Object.keys(child).join() + ' ' + child.hasOwnProperty('answer')");
    JSGlobalContextRelease(G);
    G = JSGlobalContextCreate(mixed);
    ev("var answer = 7; answer");
    ev("var other = 3; typeof other");
    ev("JSON.stringify(Object.getOwnPropertyDescriptor(this, 'answer'))");
    JSGlobalContextRelease(G);

    /* C operations on a sealed and an unread prototype */
    d = kJSClassDefinitionEmpty;
    d.staticFunctions = own;
    JSClassRef plain = JSClassCreate(&d);
    for (int mode = 0; mode < 4; mode++) {
        static const char *preps[] = {"0", "Object.seal(p)", "Object.freeze(p)", "Object.preventExtensions(p)"};
        G = JSGlobalContextCreate(NULL);
        define("o", JSObjectMake(G, plain, NULL));
        run("var p = Object.getPrototypeOf(o)", NULL);
        run(preps[mode], NULL);
        JSObjectRef p = JSValueToObject(G, run("p", NULL), NULL);
        printf("-- %s\n", preps[mode]);
        for (int i = 0; i < 3; i++) {
            const char *name = own[i].name;
            JSStringRef key = str(name);
            JSValueRef e = NULL;
            if (i == 1)
                cprop("read", p, name);
            JSObjectSetProperty(G, p, key, number(G, 9), 0, &e);
            show("set", number(G, 0), e);
            cprop("after set", p, name);
            e = NULL;
            flag("delete", JSObjectDeleteProperty(G, p, key, &e));
            cprop("after delete", p, name);
            JSStringRelease(key);
        }
        names("copy p", p);
        names("copy o", JSValueToObject(G, run("o", NULL), NULL));
        JSGlobalContextRelease(G);
    }

    /* Other receivers */
    static const char *receivers[] = {
        "var x = new Proxy(p, {}); [Reflect.set(x, 'own1', 1), typeof p.own1]",
        "var x = new Proxy(p, {}); [Reflect.set(x, 'own3', 1), typeof p.own3]",
        "[Reflect.set({}, 'own1', 1, p), typeof p.own1]",
        "[Reflect.set({}, 'own3', 1, p), typeof p.own3]",
        "[Reflect.set(p, 'own1', 1, o), typeof p.own1, o.own1]",
        "[Reflect.set(p, 'own3', 1, o), typeof p.own3, typeof o.own3]",
        "var h = Object.create(p); h.own1 = 2; h.own2 = 3; h.own3 = 4; [Object.keys(h).join(), h.own1, h.own2, h.own3]",
        "var h = Object.create(p); void p.own3; h.own3 = 4; [Object.keys(h).join(), typeof h.own3]",
        "var x = new Proxy(p, {}); [Object.isFrozen(Object.freeze(x)), Object.isSealed(p), Reflect.set(p, 'own1', 1), Reflect.set(p, 'own2', 1)]",
        "var x = new Proxy(p, {}); [Object.keys(x).join(), Object.keys(Object.assign({}, x)).join()]",
        "var d = Object.getOwnPropertyDescriptors(p); [Object.keys(d).join(), d.own1.writable, d.own1.configurable]",
        "void p.own1; void p.own3; [Reflect.set({}, 'own1', 1, p), typeof p.own1, Reflect.set({}, 'own3', 1, p), typeof p.own3]",
        "void p.own1; var x = new Proxy(p, {}); [Reflect.set(x, 'own1', 1), typeof p.own1]",
        "Object.freeze(p); [Reflect.set({}, 'own1', 1, p), typeof p.own1, Reflect.set({}, 'own3', 1, p), typeof p.own3]",
        "var x = new Proxy(p, {}); x.own1 = 1; var s; try { (function () { 'use strict'; x.own3 = 1 })() } catch (e) { s = e.constructor.name } [typeof p.own1, s]",
        "var x = new Proxy(new Proxy(p, {}), {}); [Reflect.set(x, 'own1', 1), typeof p.own1]",
        "Object.defineProperties(p, {own1: {value: 3}, own3: {writable: true}}); [p.own1, Reflect.set(p, 'own1', 4), Reflect.set(p, 'own3', 4), p.own3]",
    };
    for (unsigned i = 0; i < sizeof receivers / sizeof *receivers; i++) {
        G = JSGlobalContextCreate(NULL);
        define("o", JSObjectMake(G, plain, NULL));
        run("var p = Object.getPrototypeOf(o)", NULL);
        ev(receivers[i]);
        JSGlobalContextRelease(G);
    }

    /* A script proxy around an instance. A for-in through one over DontEnum
     * names is a recorded difference, so these classes have none. */
    static JSStaticValue seen[] = {V("name", 0), {0, 0, 0, 0}};
    static JSStaticFunction shown[] = {F("name", 0), {0, 0, 0}};
    for (int kind = 0; kind < 3; kind++) {
        d = kJSClassDefinitionEmpty;
        if (kind == 0)
            d.staticValues = seen;
        if (kind == 1) {
            d.staticFunctions = shown;
            d.attributes = kJSClassAttributeNoAutomaticPrototype;
        }
        if (kind == 2) {
            d.hasProperty = claims;
            d.getProperty = claimed;
        }
        JSClassRef wrapped = JSClassCreate(&d);
        static const char *sources[] = {
            "[Reflect.set(x, key, 1), typeof o[key], Reflect.set(x, 'z', 2), o.z]",
            "x.w = 3; (function () { 'use strict'; x.q = 4 })(); [o.w, o.q]",
            "var h = Object.create(x); h.r = 5; [Object.keys(h).join(), o.r]",
            "var a = Object.keys(x).join(), f = []; for (var n in x) f.push(n); [a, f.join(), JSON.stringify(x), Object.keys(Object.assign({}, x)).join()]",
            "var y = new Proxy(x, {}); [Object.keys(y).join(), Reflect.set(y, 'z', 9), o.z]",
            "var n = 0, y = new Proxy(o, {set(t, k, v, r) { n++; return Reflect.set(t, k, v, r) }}); y.z = 6; [n, o.z]",
            "Object.seal(x); [Object.isSealed(x), Object.isFrozen(x), Object.isExtensible(o), Reflect.set(x, key, 7), typeof o[key]]",
            "Object.freeze(x); [Object.isSealed(o), Object.isFrozen(o), Reflect.set(x, key, 7), Reflect.set(o, key, 8), typeof o[key]]",
            "Object.preventExtensions(x); [Reflect.set(x, key, 7), typeof o[key], Reflect.set(x, 'z', 1), o.z]",
        };
        for (unsigned i = 0; i < sizeof sources / sizeof *sources; i++) {
            G = JSGlobalContextCreate(NULL);
            define("o", JSObjectMake(G, wrapped, NULL));
            run(kind == 2 ? "var key = 'k', x = new Proxy(o, {})" : "var key = 'name', x = new Proxy(o, {})", NULL);
            ev(sources[i]);
            JSGlobalContextRelease(G);
        }
        JSClassRelease(wrapped);
    }

    /* A global object whose class holds static functions itself and on its prototype */
    for (int automatic = 0; automatic < 2; automatic++) {
        d = kJSClassDefinitionEmpty;
        d.staticFunctions = own;
        if (!automatic)
            d.attributes = kJSClassAttributeNoAutomaticPrototype;
        JSClassRef global = JSClassCreate(&d);
        static const char *sources[] = {
            "var p = this.own1 && Object.getOwnPropertyDescriptor(this, 'own1') ? this : Object.getPrototypeOf(this); Object.seal(p); [Object.isSealed(p), Reflect.set(p, 'own1', 1), Reflect.set(p, 'own2', 1), Reflect.set(p, 'own3', 1)]",
            "[own1 = 1, own1, own2 = 2, own2, typeof own3]",
            "own3 = 4; typeof own3",
            "'use strict'; own3 = 4; typeof own3",
            "var keys = []; for (var n in this) if (n.indexOf('own') === 0) keys.push(n); keys.join()",
        };
        for (unsigned i = 0; i < sizeof sources / sizeof *sources; i++) {
            G = JSGlobalContextCreate(global);
            ev(sources[i]);
            JSGlobalContextRelease(G);
        }
        JSClassRelease(global);
    }
    return 0;
}
