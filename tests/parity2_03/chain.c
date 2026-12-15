// SPDX-License-Identifier: BSD-3-Clause
// C operations on objects which inherit from a class instance, where the
// class trap runs somewhere along the prototype chain.
#include "probe.h"

static JSValueRef get(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef *e) { if (is(n, "boom")) *e = string(c, "boom threw"); return is(n, "x") ? string(c, "class x") : NULL; }
static bool set(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef v, JSValueRef *e) { if (is(n, "y")) printf("class set y\n"); return is(n, "y"); }
static bool has(JSContextRef c, JSObjectRef o, JSStringRef n) { return is(n, "x") || is(n, "claimed"); }
static JSValueRef sv(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef *e) { return string(c, "static v"); }
static JSValueRef m(JSContextRef c, JSObjectRef f, JSObjectRef self, size_t n, const JSValueRef a[], JSValueRef *e) { return string(c, "called"); }
static const JSStaticValue values[] = {{"v", sv, NULL, 0}, {0, 0, 0, 0}};
static const JSStaticFunction functions[] = {{"m", m, 0}, {0, 0, 0}};
static void ops(const char *label, JSObjectRef o) {
    printf("== %s\n", label);
    static const char *const names[] = {"x", "v", "claimed", "absent", "boom", "m"};
    for (size_t i = 0; i < sizeof names / sizeof *names; i++) {
        JSStringRef n = str(names[i]);
        JSValueRef e = NULL;
        JSValueRef value = JSObjectGetProperty(G, o, n, &e);
        printf("%s get=%s%s has=%d\n", names[i], e ? "threw " : "", text(e ? e : value), JSObjectHasProperty(G, o, n));
        e = NULL;
        value = JSObjectGetPropertyForKey(G, o, string(G, names[i]), &e);
        printf("%s forKey=%s%s hasForKey=%d\n", names[i], e ? "threw " : "", text(e ? e : value), JSObjectHasPropertyForKey(G, o, string(G, names[i]), NULL));
        JSStringRelease(n);
    }
    JSStringRef n = str("y");
    JSValueRef e = NULL;
    JSObjectSetProperty(G, o, n, number(G, 1), 0, &e);
    show("after set y", JSObjectGetProperty(G, o, n, NULL), e);
    n = str("z");
    JSObjectSetProperty(G, o, n, number(G, 2), 0, &e);
    show("after set z", JSObjectGetProperty(G, o, n, NULL), e);
    flag("delete z", JSObjectDeleteProperty(G, o, n, &e));
    n = str("x");
    flag("delete inherited x", JSObjectDeleteProperty(G, o, n, &e));
    flag("instanceof Object", JSValueIsInstanceOfConstructor(G, o, (JSObjectRef)run("Object", &e), &e));
    show("ToString", o, NULL);
}
// Attributes apply to a write only when the object neither has nor inherits
// the name. The classes answer that question.
static void attributed_writes(JSClassRef cls) {
    printf("== writes with attributes\n");
    static const char *const names[] = {"x", "v", "m", "claimed", "y", "fresh"};
    static const char *const receivers[] = {"instance", "heir"};
    for (size_t r = 0; r < 2; r++) {
        for (size_t i = 0; i < sizeof names / sizeof *names; i++) {
            for (int keyed = 0; keyed < 2; keyed++) {
                JSObjectRef object = JSObjectMake(G, cls, NULL);
                if (r) {
                    object = JSObjectMake(G, NULL, NULL);
                    JSObjectSetPrototype(G, object, JSObjectMake(G, cls, NULL));
                }
                define("w", object);
                printf("-- %s %s %s\n", receivers[r], names[i], keyed ? "forKey" : "byName");
                JSStringRef n = str(names[i]);
                JSValueRef e = NULL;
                if (keyed)
                    JSObjectSetPropertyForKey(G, object, string(G, names[i]), number(G, 5),
                                              kJSPropertyAttributeDontEnum, &e);
                else
                    JSObjectSetProperty(G, object, n, number(G, 5), kJSPropertyAttributeDontEnum, &e);
                JSStringRelease(n);
                if (e)
                    show("threw", NULL, e);
                ev("var own = Object.getOwnPropertyDescriptor(w, Object.getOwnPropertyNames(w).filter(k => k !== 'v')[0] || 'none'); "
                   "Object.keys(w).join() + ' | ' + Object.getOwnPropertyNames(w).join() + ' | ' + JSON.stringify(own)");
            }
        }
    }
}
int main(void) {
    JSClassDefinition d = kJSClassDefinitionEmpty;
    d.className = "P"; d.getProperty = get; d.setProperty = set; d.hasProperty = has; d.staticValues = values; d.staticFunctions = functions;
    JSClassRef cls = JSClassCreate(&d);
    G = JSGlobalContextCreate(NULL);
    JSObjectRef p = JSObjectMake(G, cls, NULL), o = JSObjectMake(G, NULL, NULL);
    define("p", p); define("o", o);
    JSObjectSetPrototype(G, o, p);
    ev("o.x + ' ' + ('x' in o) + ' ' + (Object.getPrototypeOf(o) === p) + ' ' + Reflect.get(o, 'x')");
    flag("C prototype is p", JSObjectGetPrototype(G, o) == p);
    ops("set prototype", o);
    JSValueRef e = NULL;
    JSObjectRef unseen = JSObjectMake(G, NULL, NULL);
    JSObjectSetPrototype(G, unseen, p);
    ops("heir which no script has seen", unseen);
    JSObjectRef second = JSObjectMake(G, cls, NULL);
    JSObjectSetPrototype(G, second, p);
    ops("instance of a class", second);
    ops("Object.create", (JSObjectRef)run("Object.create(p)", &e));
    ops("two deep", (JSObjectRef)run("Object.create(Object.create(p))", &e));
    ops("array", (JSObjectRef)run("Object.setPrototypeOf([], Object.create(p))", &e));
    ops("function", (JSObjectRef)run("Object.setPrototypeOf(function () {}, Object.create(p))", &e));
    attributed_writes(cls);
    return 0;
}
