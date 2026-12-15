// SPDX-License-Identifier: BSD-3-Clause
// Every callback which takes an exception slot, throwing. The same value must
// reach a script's catch and a C caller's slot.
#include "probe.h"

static JSValueRef thrown;
static int primitive;
static int also_answer;

static void raise(JSContextRef c, JSValueRef *e, const char *where) {
    if (primitive) {
        thrown = string(c, where);
    } else {
        JSValueRef message = string(c, where);
        thrown = JSObjectMakeError(c, 1, &message, NULL);
    }
    JSValueProtect(c, thrown);
    *e = thrown;
}
static int ours(JSStringRef n) { return is(n, "p") || is(n, "s"); }

static bool has(JSContextRef c, JSObjectRef o, JSStringRef n) { return ours(n); }
static JSValueRef get(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef *e) {
    if (!is(n, "p"))
        return NULL;
    raise(c, e, "get");
    return also_answer ? number(c, 1) : NULL;
}
static bool set(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef v, JSValueRef *e) {
    if (!is(n, "p"))
        return false;
    raise(c, e, "set");
    return also_answer;
}
static bool del(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef *e) {
    if (!is(n, "p"))
        return false;
    raise(c, e, "delete");
    return also_answer;
}
static JSValueRef call(JSContextRef c, JSObjectRef f, JSObjectRef self, size_t argc,
                       const JSValueRef argv[], JSValueRef *e) {
    raise(c, e, "call");
    return also_answer ? number(c, 1) : NULL;
}
static JSObjectRef construct(JSContextRef c, JSObjectRef f, size_t argc, const JSValueRef argv[],
                             JSValueRef *e) {
    raise(c, e, "construct");
    return also_answer ? JSObjectMake(c, NULL, NULL) : NULL;
}
static bool has_instance(JSContextRef c, JSObjectRef f, JSValueRef v, JSValueRef *e) {
    raise(c, e, "hasInstance");
    return also_answer;
}
static JSValueRef convert(JSContextRef c, JSObjectRef o, JSType type, JSValueRef *e) {
    raise(c, e, type == kJSTypeString ? "toString" : "toNumber");
    return also_answer ? number(c, 1) : NULL;
}
static JSValueRef static_get(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef *e) {
    raise(c, e, "static get");
    return also_answer ? number(c, 1) : NULL;
}
static bool static_set(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef v, JSValueRef *e) {
    raise(c, e, "static set");
    return also_answer;
}
static const JSStaticValue values[] = {{"v", static_get, static_set, 0}, {0, 0, 0, 0}};
static const JSStaticFunction functions[] = {{"m", call, 0}, {0, 0, 0}};

// What the C caller sees of an operation which has thrown.
static void report(const char *label, int returned, JSValueRef e) {
    printf("%s: returned=%d thrown=%d same=%d text=%s\n", label, returned, e != NULL,
           e && thrown && JSValueIsStrictEqual(G, e, thrown), e ? text(e) : "-");
}

static void from_script(void) {
    static const char *const operations[] = {
        "o.p", "o.p = 1", "delete o.p", "o.v", "o.v = 1", "o.m()", "o()", "new o()",
        "1 instanceof o", "o + 1", "`${o}`", "Number(o)", "f()", "new F()", "'p' in o", "o['p']",
        "Reflect.get(o, 'p')", "[o.p]", "({ ...o })", "Object.assign({}, o)",
        "JSON.stringify(o)", "for (var k in o) o[k]",
    };
    for (size_t i = 0; i < sizeof operations / sizeof *operations; i++) {
        char source[256];
        snprintf(source, sizeof source,
                 "var caught = null, finished = 0; try { try { %s } finally { finished++ } } "
                 "catch (e) { caught = e } caught === null ? 'returned' : [finished, String(caught)].join()",
                 operations[i]);
        thrown = NULL;
        JSValueRef e = NULL, answer = run(source, &e);
        JSValueRef caught = get_in(G, JSContextGetGlobalObject(G), "caught", NULL);
        printf("script %s => %s same=%d\n", operations[i], text(e ? e : answer),
               thrown && caught && JSValueIsStrictEqual(G, caught, thrown));
    }
}

static void from_c(JSObjectRef o, JSObjectRef f, JSObjectRef constructor) {
    JSValueRef e = NULL;
    JSStringRef p = str("p"), v = str("v");
    thrown = NULL;
    JSValueRef r = JSObjectGetProperty(G, o, p, &e);
    report("get", r != NULL, e);
    e = NULL, thrown = NULL;
    JSObjectSetProperty(G, o, p, number(G, 2), 0, &e);
    report("set", 0, e);
    e = NULL, thrown = NULL;
    int deleted = JSObjectDeleteProperty(G, o, p, &e);
    report("delete", deleted, e);
    e = NULL, thrown = NULL;
    r = JSObjectGetProperty(G, o, v, &e);
    report("static get", r != NULL, e);
    e = NULL, thrown = NULL;
    JSObjectSetProperty(G, o, v, number(G, 2), 0, &e);
    report("static set", 0, e);
    e = NULL, thrown = NULL;
    r = JSObjectCallAsFunction(G, o, NULL, 0, NULL, &e);
    report("callAsFunction", r != NULL, e);
    e = NULL, thrown = NULL;
    r = JSObjectCallAsConstructor(G, o, 0, NULL, &e);
    report("callAsConstructor", r != NULL, e);
    e = NULL, thrown = NULL;
    int instance = JSValueIsInstanceOfConstructor(G, number(G, 1), o, &e);
    report("hasInstance", instance, e);
    e = NULL, thrown = NULL;
    double n = JSValueToNumber(G, o, &e);
    report("ToNumber", n == n, e);
    e = NULL, thrown = NULL;
    JSStringRef s = JSValueToStringCopy(G, o, &e);
    report("ToString", s != NULL, e);
    if (s)
        JSStringRelease(s);
    e = NULL, thrown = NULL;
    int equal = JSValueIsEqual(G, o, number(G, 1), &e);
    report("IsEqual", equal, e);
    e = NULL, thrown = NULL;
    r = JSValueMakeBoolean(G, JSValueToBoolean(G, o));
    report("ToBoolean", JSValueToBoolean(G, r), e);
    e = NULL, thrown = NULL;
    JSObjectRef object = JSValueToObject(G, o, &e);
    report("ToObject", object == o, e);
    e = NULL, thrown = NULL;
    r = JSObjectCallAsFunction(G, f, NULL, 0, NULL, &e);
    report("function", r != NULL, e);
    e = NULL, thrown = NULL;
    r = JSObjectCallAsConstructor(G, constructor, 0, NULL, &e);
    report("constructor", r != NULL, e);
    // Without a slot nothing is left behind for the next call.
    JSObjectGetProperty(G, o, p, NULL);
    JSObjectCallAsFunction(G, f, NULL, 0, NULL, NULL);
    e = NULL;
    r = run("1 + 1", &e);
    show("after ignored throws", r, e);
    JSStringRelease(p);
    JSStringRelease(v);
}

int main(void) {
    setvbuf(stdout, NULL, _IOLBF, 0);
    JSClassDefinition d = kJSClassDefinitionEmpty;
    d.className = "Throws";
    d.hasProperty = has;
    d.getProperty = get;
    d.setProperty = set;
    d.deleteProperty = del;
    d.callAsFunction = call;
    d.callAsConstructor = construct;
    d.hasInstance = has_instance;
    d.convertToType = convert;
    d.staticValues = values;
    d.staticFunctions = functions;
    JSClassRef cls = JSClassCreate(&d);
    for (int variant = 0; variant < 4; variant++) {
        primitive = variant & 1;
        also_answer = variant >> 1;
        printf("== primitive=%d also_answer=%d\n", primitive, also_answer);
        G = JSGlobalContextCreate(NULL);
        JSObjectRef o = JSObjectMake(G, cls, NULL);
        JSStringRef name = str("f");
        JSObjectRef f = JSObjectMakeFunctionWithCallback(G, name, call);
        JSStringRelease(name);
        JSObjectRef constructor = JSObjectMakeConstructor(G, NULL, construct);
        define("o", o);
        define("f", f);
        define("F", constructor);
        from_script();
        from_c(o, f, constructor);
        JSGlobalContextRelease(G);
    }
    JSClassRelease(cls);
    return 0;
}
