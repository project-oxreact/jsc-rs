// SPDX-License-Identifier: BSD-3-Clause
// Classes, object construction, prototypes, every property function, private
// data, private properties, name arrays, and realms.
#include "api.h"
#include <JavaScriptCore/JSContextRefPrivate.h>
#include <JavaScriptCore/JSObjectRefPrivate.h>

static int initialized, finalized;
static void on_initialize(JSContextRef ctx, JSObjectRef o) { initialized++; }
static void on_finalize(JSObjectRef o) { finalized++; }
static void add_names(JSContextRef ctx, JSObjectRef o, JSPropertyNameAccumulatorRef names) {
    const char *added[] = {"zeta", "alpha", "", "7", "alpha", "toString"};
    for (int i = 0; i < 6; i++) {
        JSStringRef s = str(added[i]);
        JSPropertyNameAccumulatorAddName(names, s);
        JSStringRelease(s);
    }
}

static const char *keys[] = {"a", "b", "0", "5", "", "length", "__proto__", "constructor", "toString"};
static const char *key_values[] = {"'a'", "1", "5.5", "-1", "true", "null", "undefined",
    "Symbol.iterator", "1n", "({toString() { return 'a' }})", "[1]",
    "({toString() { throw 'K' }})", "({[Symbol.toPrimitive]() { return {} }})", "4294967295",
    "4294967296"};
static const char *targets[] = {
    "({a: 1, 5: 2})", "[1, 2, 3]", "(function f(x) {})", "new String('hi')",
    "Object.freeze({a: 1})", "Object.preventExtensions({})", "new Uint8Array([9, 8])",
    "new Proxy({a: 1}, {})", "new Proxy({}, {has() { throw 'h' }, get() { throw 'g' },"
    " set() { throw 's' }, deleteProperty() { throw 'd' }, defineProperty() { throw 'f' },"
    " ownKeys() { throw 'o' }, getPrototypeOf() { throw 'p' }, setPrototypeOf() { throw 'q' }})",
    "({get a() { throw 'G' }, set a(v) { throw 'S' }})",
    "Object.create({a: 'inherited', set b(v) { this.seen = v }})",
    "(function () { 'use strict'; return arguments })(1)", "new Proxy([1], {set() { return false }})",
};

static void report(const char *label) {
    global("t", eval("t"));
    printf("%s: %s\n", label,
        text(eval("(() => { try { return Object.getOwnPropertyNames(t).concat(Object.getOwnPropertySymbols(t).map(String))"
                  ".map(k => { const d = Object.getOwnPropertyDescriptor(t, k) || {};"
                  " return String(k) + ':' + (typeof d.value === 'function' ? 'fn' : String(d.value)) + ':' +"
                  " [d.writable, d.enumerable, d.configurable, typeof d.get].join('') }).join(';') } catch (e) { return 'threw ' + e } })()")));
}

static void properties(const char *source) {
    printf("target %s\n", source);
    /* JSObjectHasProperty and JSObjectCopyPropertyNames of the reference do not
       catch, so a throwing trap would stay pending; they are skipped there. */
    int throws = strstr(source, "has() { throw") != NULL;
    for (size_t k = 0; k < sizeof keys / sizeof *keys; k++) {
        JSObjectRef t = object(source);
        global("t", t);
        JSStringRef key = str(keys[k]);
        printf("%s has=%d", keys[k], throws ? -1 : JSObjectHasProperty(G, t, key));
        printf(" get=%s", describe(JSObjectGetProperty(G, t, key, &X)));
        printf(" %s", slot());
        JSObjectSetProperty(G, t, key, number(G, 40), 0, &X);
        printf(" set %s", slot());
        printf(" then=%s", describe(JSObjectGetProperty(G, t, key, &X)));
        printf(" %s", slot());
        printf(" delete=%d", JSObjectDeleteProperty(G, t, key, &X));
        printf(" %s", slot());
        printf(" has=%d\n", throws ? -1 : JSObjectHasProperty(G, t, key));
        printf(" null-slot %d", JSObjectGetProperty(G, t, key, NULL) != NULL);
        JSObjectSetProperty(G, t, key, number(G, 41), 0, NULL);
        printf(" %d\n", JSObjectDeleteProperty(G, t, key, NULL));
        JSStringRelease(key);
    }
    for (int attributes = 0; attributes < 16; attributes += 2) {
        JSObjectRef t = object(source);
        global("t", t);
        JSStringRef fresh = str("fresh"), a = str("a");
        JSObjectSetProperty(G, t, fresh, number(G, 1), attributes, &X);
        printf("attributes %d fresh %s", attributes, slot());
        JSObjectSetProperty(G, t, a, number(G, 2), attributes, &X);
        printf(" existing %s\n", slot());
        report("own");
        JSStringRelease(fresh);
        JSStringRelease(a);
    }
    for (size_t k = 0; k < sizeof key_values / sizeof *key_values; k++) {
        JSObjectRef t = object(source);
        global("t", t);
        JSValueRef key = eval(key_values[k]);
        printf("key %s has=%d", key_values[k], JSObjectHasPropertyForKey(G, t, key, &X));
        printf(" %s", slot());
        printf(" get=%s", describe(JSObjectGetPropertyForKey(G, t, key, &X)));
        printf(" %s", slot());
        JSObjectSetPropertyForKey(G, t, key, number(G, 50), 0, &X);
        printf(" set %s", slot());
        JSObjectSetPropertyForKey(G, t, key, number(G, 51), kJSPropertyAttributeDontEnum, &X);
        printf(" set-attr %s", slot());
        printf(" then=%s", describe(JSObjectGetPropertyForKey(G, t, key, &X)));
        printf(" %s", slot());
        printf(" delete=%d", JSObjectDeletePropertyForKey(G, t, key, &X));
        printf(" %s\n", slot());
        printf(" null-slot %d %d", JSObjectHasPropertyForKey(G, t, key, NULL),
            JSObjectGetPropertyForKey(G, t, key, NULL) != NULL);
        JSObjectSetPropertyForKey(G, t, key, number(G, 52), kJSPropertyAttributeReadOnly, NULL);
        printf(" %d\n", JSObjectDeletePropertyForKey(G, t, key, NULL));
        report("after");
    }
    unsigned indexes[] = {0, 1, 3, 100, 4294967294u, 4294967295u};
    for (int i = 0; i < 6; i++) {
        JSObjectRef t = object(source);
        global("t", t);
        printf("index %u get=%s", indexes[i], describe(JSObjectGetPropertyAtIndex(G, t, indexes[i], &X)));
        printf(" %s", slot());
        JSObjectSetPropertyAtIndex(G, t, indexes[i], number(G, 60), &X);
        printf(" set %s", slot());
        printf(" then=%s", describe(JSObjectGetPropertyAtIndex(G, t, indexes[i], &X)));
        printf(" %s\n", slot());
        printf(" null-slot %d", JSObjectGetPropertyAtIndex(G, t, indexes[i], NULL) != NULL);
        JSObjectSetPropertyAtIndex(G, t, indexes[i], number(G, 61), NULL);
        printf("\n");
        report("after");
    }
    JSObjectRef t = object(source);
    global("t", t);
    printf("prototype %s\n", describe(JSObjectGetPrototype(G, t)));
    const char *protos[] = {"({inherited: 1})", "null", "1", "'s'", "undefined", "t", "[]"};
    for (int i = 0; i < 7; i++) {
        t = object(source);
        global("t", t);
        JSObjectSetPrototype(G, t, eval(protos[i]));
        JSValueRef now = JSObjectGetPrototype(G, t);
        global("now", now);
        printf("set prototype %s: %s\n", protos[i],
            text(eval("[now === null, now === t, Array.isArray(now), now && now.inherited].join()")));
    }
    t = object(source);
    global("t", t);
    if (throws)
        return;
    JSPropertyNameArrayRef names = JSObjectCopyPropertyNames(G, t);
    printf("names %zu:", JSPropertyNameArrayGetCount(names));
    for (size_t i = 0; i < JSPropertyNameArrayGetCount(names); i++)
        printf(" %s", utf8(JSPropertyNameArrayGetNameAtIndex(names, i)));
    printf("\n");
    JSPropertyNameArrayRelease(names);
}

int main(void) {
    open_context();
    for (size_t i = 0; i < sizeof targets / sizeof *targets; i++)
        properties(targets[i]);

    // A name array and its names outlive the object.
    JSObjectRef subject = object("({one: 1, two: 2})");
    JSPropertyNameArrayRef names = JSObjectCopyPropertyNames(G, subject);
    printf("retain same=%d\n", JSPropertyNameArrayRetain(names) == names);
    JSPropertyNameArrayRelease(names);
    eval("for (var i = 0; i < 1000; i++) ({pad: i}); 1");
    JSGarbageCollect(G);
    JSStringRef kept = JSStringRetain(JSPropertyNameArrayGetNameAtIndex(names, 1));
    printf("after release: %zu %s\n", JSPropertyNameArrayGetCount(names), utf8(kept));
    JSPropertyNameArrayRelease(names);
    printf("name after array: %s\n", utf8(kept));
    JSStringRelease(kept);

    // Private data: only objects of a class hold it.
    JSClassDefinition plain = kJSClassDefinitionEmpty;
    printf("empty definition: %d %d %d %d %d\n", plain.version, plain.attributes,
        plain.className == NULL, plain.parentClass == NULL, plain.callAsFunction == NULL);
    plain.className = "Held";
    plain.initialize = on_initialize;
    plain.finalize = on_finalize;
    plain.getPropertyNames = add_names;
    JSClassRef Held = JSClassCreate(&plain);
    printf("retain same=%d\n", JSClassRetain(Held) == Held);
    JSClassRelease(Held);
    int token = 7, other = 8;
    JSObjectRef held = JSObjectMake(G, Held, &token);
    printf("initialized=%d private=%d\n", initialized, JSObjectGetPrivate(held) == &token);
    printf("set=%d now=%d\n", JSObjectSetPrivate(held, &other), JSObjectGetPrivate(held) == &other);
    printf("set NULL=%d now=%d\n", JSObjectSetPrivate(held, NULL), JSObjectGetPrivate(held) == NULL);
    global("held", held);
    const char *without[] = {"({})", "[1]", "(function () {})", "globalThis", "Object.create(held)",
        "new Proxy(held, {})", "Object.getPrototypeOf(held)", "Math.max"};
    for (int i = 0; i < 8; i++) {
        JSObjectRef o = object(without[i]);
        printf("%s: set=%d get=%d\n", without[i], JSObjectSetPrivate(o, &token),
            JSObjectGetPrivate(o) == NULL);
    }
    JSObjectRef classless = JSObjectMake(G, NULL, &token);
    printf("classless: get=%d set=%d\n", JSObjectGetPrivate(classless) == NULL,
        JSObjectSetPrivate(classless, &token));
    global("classless", classless);
    ev("[Object.getPrototypeOf(classless) === Object.prototype, String(classless), String(held)].join()");
    ev("Object.keys(held).join()");
    names = JSObjectCopyPropertyNames(G, held);
    printf("class names %zu:", JSPropertyNameArrayGetCount(names));
    for (size_t i = 0; i < JSPropertyNameArrayGetCount(names); i++)
        printf(" [%s]", utf8(JSPropertyNameArrayGetNameAtIndex(names, i)));
    printf("\n");
    JSPropertyNameArrayRelease(names);

    // Private properties are invisible to script and live on class instances.
    JSStringRef key = str("secret"), missing = str("missing"), empty = str("");
    held = JSObjectMake(G, Held, NULL);
    global("held", held);
    printf("private absent: %s\n", describe(JSObjectGetPrivateProperty(G, held, key)));
    printf("private set: %d\n", JSObjectSetPrivateProperty(G, held, key, object("({n: 3})")));
    printf("private get: %s\n", text(get_in(G, (JSObjectRef)JSObjectGetPrivateProperty(G, held, key), "n", NULL)));
    ev("[held.secret, Object.getOwnPropertyNames(held).length, 'secret' in held].join()");
    printf("private empty name: %d %s\n", JSObjectSetPrivateProperty(G, held, empty, number(G, 1)),
        describe(JSObjectGetPrivateProperty(G, held, empty)));
    printf("private overwrite: %d %s\n", JSObjectSetPrivateProperty(G, held, key, number(G, 4)),
        describe(JSObjectGetPrivateProperty(G, held, key)));
    printf("private set NULL: %d %s\n", JSObjectSetPrivateProperty(G, held, key, NULL),
        describe(JSObjectGetPrivateProperty(G, held, key)));
    JSObjectSetPrivateProperty(G, held, key, string(G, "again"));
    printf("private delete: %d %s\n", JSObjectDeletePrivateProperty(G, held, key),
        describe(JSObjectGetPrivateProperty(G, held, key)));
    printf("private delete missing: %d\n", JSObjectDeletePrivateProperty(G, held, missing));
    JSObjectRef others[] = {object("({})"), object("globalThis"), object("Object.create(held)"),
        object("new Proxy(held, {})"), classless};
    for (int i = 0; i < 5; i++) {
        printf("private elsewhere %d: set=%d", i, JSObjectSetPrivateProperty(G, others[i], key, number(G, 1)));
        printf(" get=%s delete=%d\n", describe(JSObjectGetPrivateProperty(G, others[i], key)),
            JSObjectDeletePrivateProperty(G, others[i], key));
    }

    // Class global objects hold private data and properties through the proxy.
    JSGlobalContextRef classed = JSGlobalContextCreate(Held);
    JSObjectRef global_object = JSContextGetGlobalObject(classed);
    printf("global private: %d %d\n", JSObjectSetPrivate(global_object, &token),
        JSObjectGetPrivate(global_object) == &token);
    printf("global property: %d %s\n",
        JSObjectSetPrivateProperty(classed, global_object, key, number(classed, 9)),
        text_in(classed, JSObjectGetPrivateProperty(classed, global_object, key)));
    printf("global delete: %d\n", JSObjectDeletePrivateProperty(classed, global_object, key));

    // The realm which made an object, also when it came from another context.
    JSGlobalContextRef second = JSGlobalContextCreateInGroup(JSContextGetGroup(G), NULL);
    const char *made[] = {"({})", "[]", "(function () {})", "new Error()", "globalThis",
        "Math.max", "(function () {}).bind(null)", "new Proxy({}, {})", "Object.create(null)",
        "new Uint8Array(1)", "new Date(0)", "/r/", "Promise.resolve()", "new Map()", "new String('')"};
    for (size_t i = 0; i < sizeof made / sizeof *made; i++) {
        JSStringRef source = str(made[i]);
        JSObjectRef o = (JSObjectRef)JSEvaluateScript(second, source, NULL, NULL, 1, NULL);
        JSStringRelease(source);
        JSGlobalContextRef realm = JSObjectGetGlobalContext(o);
        printf("realm %s: second=%d first=%d\n", made[i], realm == second, realm == G);
    }
    printf("realm class object: %d\n", JSObjectGetGlobalContext(held) == G);
    printf("realm NULL: %d\n", JSObjectGetGlobalContext(NULL) != NULL);
    JSGlobalContextRelease(second);

    // NULL object.
    printf("NULL object: %d\n", JSObjectGetProperty(G, NULL, key, &X) != NULL);
    printf(" %s\n", slot());

    JSStringRelease(key);
    JSStringRelease(missing);
    JSStringRelease(empty);
    JSGlobalContextRelease(classed);
    JSClassRelease(Held);
    close_context();
    printf("finalized=%d of %d\n", finalized, initialized);
    return 0;
}
