// SPDX-License-Identifier: BSD-3-Clause
// Reproducers for class behavior which still differs from the reference. Build
// against each library and compare. This is not a passing test.
//
//  1. A write over a static function of an automatic prototype which no script
//     has read makes an own property in the reference, even when ReadOnly.
//  2. hasOwnProperty and Object.hasOwn of a class with hasProperty also call
//     getProperty.
//  3. A descriptor of a property which hasProperty claims and no getProperty
//     supplies holds undefined; the reference throws a ReferenceError.
//  4. After Object.freeze, the engine's proxy cannot report class properties,
//     so isFrozen is true and reading them breaks no rule. The reference says
//     false and still describes them.
//  5. A call of a C function through a script Proxy has one frame less in its
//     stack.
//  6. A setter which throws during a top level assignment leaves the caller in
//     the stack.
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
static int gets;
static JSValueRef get(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef *e) {
    if (!JSStringIsEqualToUTF8CString(n, "seen")) return NULL;
    gets++;
    return JSValueMakeNumber(c, 1);
}
static bool has(JSContextRef c, JSObjectRef o, JSStringRef n) {
    return JSStringIsEqualToUTF8CString(n, "seen") || JSStringIsEqualToUTF8CString(n, "claimed");
}
static bool set(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef v, JSValueRef *e) {
    if (!JSStringIsEqualToUTF8CString(n, "thrower")) return false;
    JSStringRef s = JSStringCreateWithUTF8CString("throw new Error('set')");
    JSStringRef url = JSStringCreateWithUTF8CString("callback.js");
    JSEvaluateScript(c, s, NULL, url, 300, e);
    JSStringRelease(url);
    JSStringRelease(s);
    return true;
}
static JSValueRef method(JSContextRef c, JSObjectRef f, JSObjectRef self, size_t argc,
                         const JSValueRef argv[], JSValueRef *e) {
    return JSValueMakeNumber(c, (double)argc);
}
static JSValueRef boom(JSContextRef c, JSObjectRef f, JSObjectRef self, size_t argc,
                       const JSValueRef argv[], JSValueRef *e) {
    *e = JSObjectMakeError(c, 0, NULL, NULL);
    return NULL;
}
static JSValueRef value(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef *e) {
    return JSValueMakeNumber(c, 2);
}
static const JSStaticValue values[] = {{"v", value, NULL, 0}, {0, 0, 0, 0}};
static const JSStaticFunction functions[] = {
    {"sealed", method, kJSPropertyAttributeReadOnly}, {0, 0, 0}};

int main(void) {
    G = JSGlobalContextCreate(NULL);
    JSClassDefinition d = kJSClassDefinitionEmpty;
    d.className = "Methods";
    d.staticFunctions = functions;
    global("m", JSObjectMake(G, JSClassCreate(&d), NULL));
    ev("m.sealed = 1; typeof m.sealed");

    d = kJSClassDefinitionEmpty;
    d.hasProperty = has;
    d.getProperty = get;
    d.setProperty = set;
    JSClassRef cls = JSClassCreate(&d);
    global("o", JSObjectMake(G, cls, NULL));
    ev("o.hasOwnProperty('seen') + ' ' + Object.hasOwn(o, 'seen')");
    printf("getProperty calls %d\n", gets);
    ev("JSON.stringify(Object.getOwnPropertyDescriptor(o, 'claimed'))");
    d = kJSClassDefinitionEmpty;
    d.staticValues = values;
    global("s", JSObjectMake(G, JSClassCreate(&d), NULL));
    ev("Object.freeze(s); Object.isFrozen(s) + ' ' + s.hasOwnProperty('v')");

    JSStringRef name = JSStringCreateWithUTF8CString("named");
    global("named", JSObjectMakeFunctionWithCallback(G, name, boom));
    JSStringRelease(name);
    const char *sources[] = {"o.thrower = 1", "new Proxy(named, {})()"};
    for (int i = 0; i < 2; i++) {
        JSStringRef s = JSStringCreateWithUTF8CString(sources[i]);
        JSStringRef url = JSStringCreateWithUTF8CString("top.js");
        JSValueRef e = NULL;
        JSEvaluateScript(G, s, NULL, url, 1, &e);
        JSStringRelease(url);
        JSStringRelease(s);
        if (!e) continue;
        JSStringRef key = JSStringCreateWithUTF8CString("stack");
        JSValueRef stack = JSObjectGetProperty(G, JSValueToObject(G, e, NULL), key, NULL);
        JSStringRelease(key);
        char out[256] = "[nostr]";
        JSStringRef r = JSValueToStringCopy(G, stack, NULL);
        if (r) {
            JSStringGetUTF8CString(r, out, sizeof out);
            JSStringRelease(r);
        }
        for (char *c = out; *c; c++)
            if (*c == '\n') *c = '|';
        printf("%s => stack %s\n", sources[i], out);
    }
    JSGlobalContextRelease(G);

    G = JSGlobalContextCreate(cls);
    printf("global class context %d\n", G != NULL);
    if (G) JSGlobalContextRelease(G);
    JSClassRelease(cls);
    return 0;
}
