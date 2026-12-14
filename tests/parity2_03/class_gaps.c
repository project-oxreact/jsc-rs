// SPDX-License-Identifier: BSD-3-Clause
// Reproducers for class behavior that still differs from the reference. Build
// against each library and compare. This is not a passing test.
//
//  1. String(instance) of a class with property callbacks throws: the engine
//     has no Object.prototype.toString property for a proxy to inherit.
//  2. String(cFunction) throws in scripts.
//  3. Object.keys omits a static value whose getter returns NULL, and a name
//     from getPropertyNames that hasProperty denies.
//  4. An assignment over an unread ReadOnly static function of an automatic
//     prototype is ignored. The reference creates an own property.
//  5. A callable instance without a proxy still answers a `call` expression.
//  6. typeof a JSObjectMakeConstructor object is "function", not "object".
//  7. JSGlobalContextCreate with a class is not implemented.
#include <JavaScriptCore/JavaScript.h>
#include <stdio.h>

static JSGlobalContextRef G;

static void ev(const char *src) {
    JSStringRef s = JSStringCreateWithUTF8CString(src);
    JSValueRef e = NULL, v = JSEvaluateScript(G, s, NULL, NULL, 1, &e);
    JSStringRelease(s);
    char out[256] = "[nostr]";
    JSStringRef r = v || e ? JSValueToStringCopy(G, e ? e : v, NULL) : NULL;
    if (r) {
        JSStringGetUTF8CString(r, out, sizeof out);
        JSStringRelease(r);
    }
    printf("%s => %s%s\n", src, e ? "threw " : "", out);
}
static void global(const char *name, JSValueRef v) {
    JSStringRef k = JSStringCreateWithUTF8CString(name);
    JSObjectSetProperty(G, JSContextGetGlobalObject(G), k, v, 0, NULL);
    JSStringRelease(k);
}
static JSValueRef nothing(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef *e) {
    return NULL;
}
static JSValueRef method(JSContextRef c, JSObjectRef f, JSObjectRef self, size_t argc,
                         const JSValueRef argv[], JSValueRef *e) {
    return JSValueMakeNumber(c, (double)argc);
}
static bool has_none(JSContextRef c, JSObjectRef o, JSStringRef n) { return false; }
static void names(JSContextRef c, JSObjectRef o, JSPropertyNameAccumulatorRef list) {
    JSStringRef k = JSStringCreateWithUTF8CString("listed");
    JSPropertyNameAccumulatorAddName(list, k);
    JSStringRelease(k);
}
static const JSStaticValue values[] = {{"silent", nothing, NULL, 0}, {0, 0, 0, 0}};
static const JSStaticFunction functions[] = {
    {"sealed", method, kJSPropertyAttributeReadOnly}, {0, 0, 0}};

int main(void) {
    G = JSGlobalContextCreate(NULL);
    JSClassDefinition d = kJSClassDefinitionEmpty;
    d.className = "Gap";
    d.staticValues = values;
    d.staticFunctions = functions;
    d.hasProperty = has_none;
    d.getPropertyNames = names;
    d.callAsFunction = method;
    JSClassRef cls = JSClassCreate(&d);
    global("o", JSObjectMake(G, cls, NULL));
    global("Point", JSObjectMakeConstructor(G, cls, NULL));
    ev("String(o)");
    JSStringRef f = JSStringCreateWithUTF8CString("f");
    global("f", JSObjectMakeFunctionWithCallback(G, f, method));
    ev("String(f)");
    ev("Object.keys(o).sort().join()");
    ev("o.sealed = 1; typeof o.sealed");
    JSClassDefinition plain = kJSClassDefinitionEmpty;
    plain.callAsFunction = method;
    JSClassRef callable = JSClassCreate(&plain);
    global("p", JSObjectMake(G, callable, NULL));
    JSClassRelease(callable);
    ev("typeof p.call");
    ev("p.call(null, 1)");
    ev("typeof Point");
    JSGlobalContextRelease(G);

    G = JSGlobalContextCreate(cls);
    printf("global class context %d\n", G != NULL);
    if (G) {
        ev("typeof sealed");
        JSGlobalContextRelease(G);
    }
    JSClassRelease(cls);
    return 0;
}
