// SPDX-License-Identifier: BSD-3-Clause
// What scripts and C see of every kind of object a JSClassDefinition makes.
#include <JavaScriptCore/JavaScript.h>
#include <stdio.h>

static JSGlobalContextRef G;

static void show(JSContextRef c, JSValueRef v) {
    JSStringRef t = v ? JSValueToStringCopy(c, v, NULL) : NULL;
    char b[800] = "[nostr]";
    if (t) {
        JSStringGetUTF8CString(t, b, sizeof b);
        JSStringRelease(t);
    }
    for (char *p = b; *p; p++)
        if (*p == '\n') *p = '|';
    fputs(b, stdout);
}
static void ev(const char *src) {
    JSStringRef s = JSStringCreateWithUTF8CString(src);
    JSValueRef e = NULL, v = JSEvaluateScript(G, s, NULL, NULL, 1, &e);
    JSStringRelease(s);
    printf("  %s => %s", src, e ? "threw " : "");
    show(G, e ? e : v);
    putchar('\n');
}
static void define(const char *name, JSValueRef v) {
    JSStringRef k = JSStringCreateWithUTF8CString(name);
    JSObjectSetProperty(G, JSContextGetGlobalObject(G), k, v, 0, NULL);
    JSStringRelease(k);
}
static JSValueRef call(JSContextRef c, JSObjectRef f, JSObjectRef t, size_t n, const JSValueRef a[],
                       JSValueRef *e) {
    return JSValueMakeNumber(c, (double)n);
}
static JSObjectRef construct(JSContextRef c, JSObjectRef f, size_t n, const JSValueRef a[],
                             JSValueRef *e) {
    return JSObjectMake(c, NULL, NULL);
}
static JSValueRef get(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef *e) { return NULL; }
static JSValueRef stored(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef *e) {
    return JSValueMakeNumber(c, 5);
}
static const JSStaticValue values[] = {{"stored", stored, NULL, 0}, {0, 0, 0, 0}};
static const JSStaticFunction functions[] = {{"sum", call, 0}, {0, 0, 0}};

static void report(const char *kind, JSObjectRef o) {
    printf("== %s\n", kind);
    define("x", o);
    printf("  C function=%d constructor=%d object=%d private=%d\n", JSObjectIsFunction(G, o),
           JSObjectIsConstructor(G, o), JSValueIsObject(G, o), JSObjectGetPrivate(o) != NULL);
    printf("  C string=");
    show(G, o);
    JSValueRef e = NULL;
    printf(" number=%g\n", JSValueToNumber(G, o, &e));
    const char *cases[] = {
        "typeof x",
        "Object.prototype.toString.call(x)",
        "String(x)",
        "x instanceof Object",
        "x instanceof Function",
        "Object.getPrototypeOf(x) === Function.prototype",
        "Object.getPrototypeOf(x) === Object.prototype",
        "Object.getOwnPropertyNames(x).sort().join()",
        "Object.getOwnPropertySymbols(x).length",
        "Object.keys(x).join()",
        "var seen = []; for (var k in x) seen.push(k); seen.sort().join()",
        "JSON.stringify(x)",
        "typeof x.call",
        "typeof x.apply",
        "typeof x.toString",
        "typeof x.name + ' ' + typeof x.length",
        "typeof x[Symbol.hasInstance]",
        "typeof x[Symbol.toPrimitive]",
        "Object.prototype.hasOwnProperty.call(x, Symbol.toStringTag)",
        "Object.isExtensible(x)",
        "x.added = 1; x.added",
        "delete x.added",
        "x()",
        "x.call(null)",
        "Function.prototype.call.call(x, null)",
        "new x",
        "Reflect.construct(x, [])",
        "({}) instanceof x",
        "1 instanceof x",
        "Function.prototype.toString.call(x)",
        "[1].map(x)",
        "var o = {m: x}; o.m()",
    };
    for (unsigned i = 0; i < sizeof cases / sizeof *cases; i++) ev(cases[i]);
}

int main(void) {
    G = JSGlobalContextCreate(NULL);
    static int data;
    JSClassDefinition d = kJSClassDefinitionEmpty;
    d.className = "Plain";
    JSClassRef plain = JSClassCreate(&d);
    report("plain", JSObjectMake(G, plain, &data));
    report("automatic prototype", (JSObjectRef)JSObjectGetPrototype(G, JSObjectMake(G, plain, NULL)));

    d = kJSClassDefinitionEmpty;
    d.className = "Lazy";
    d.getProperty = get;
    report("properties", JSObjectMake(G, JSClassCreate(&d), &data));

    d = kJSClassDefinitionEmpty;
    d.className = "Statics";
    d.staticValues = values;
    d.staticFunctions = functions;
    JSClassRef statics = JSClassCreate(&d);
    report("statics", JSObjectMake(G, statics, &data));
    d.attributes = kJSClassAttributeNoAutomaticPrototype;
    d.className = "Own";
    report("no automatic prototype", JSObjectMake(G, JSClassCreate(&d), &data));

    d = kJSClassDefinitionEmpty;
    d.className = "Child";
    d.parentClass = statics;
    report("child", JSObjectMake(G, JSClassCreate(&d), &data));

    d = kJSClassDefinitionEmpty;
    d.className = "Callable";
    d.callAsFunction = call;
    JSClassRef callable = JSClassCreate(&d);
    report("callable", JSObjectMake(G, callable, &data));

    d = kJSClassDefinitionEmpty;
    d.className = "Buildable";
    d.callAsConstructor = construct;
    JSClassRef buildable = JSClassCreate(&d);
    report("buildable", JSObjectMake(G, buildable, &data));

    d = kJSClassDefinitionEmpty;
    d.className = "Both";
    d.callAsFunction = call;
    d.callAsConstructor = construct;
    d.getProperty = get;
    report("callable with properties", JSObjectMake(G, JSClassCreate(&d), &data));

    report("constructor", JSObjectMakeConstructor(G, plain, construct));
    report("constructor without callback", JSObjectMakeConstructor(G, statics, NULL));
    report("constructor without class", JSObjectMakeConstructor(G, NULL, NULL));
    JSStringRef n = JSStringCreateWithUTF8CString("named");
    report("function", JSObjectMakeFunctionWithCallback(G, n, call));
    report("anonymous function", JSObjectMakeFunctionWithCallback(G, NULL, call));
    define("y", JSObjectMake(G, statics, NULL));
    printf("== static function\n");
    ev("String(y.sum)");
    ev("typeof y.sum + ' ' + y.sum.name + ' ' + y.sum.length");
    ev("y.sum instanceof Function");
    ev("new y.sum");
    return 0;
}
