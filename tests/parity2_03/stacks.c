// SPDX-License-Identifier: BSD-3-Clause
// Stacks of errors which a script run by a callback throws, by the way the
// callback was reached.
#include "probe.h"

static void inner(JSContextRef c, JSValueRef *e) {
    JSStringRef s = JSStringCreateWithUTF8CString("throw new Error('x')");
    JSStringRef url = JSStringCreateWithUTF8CString("callback.js");
    JSEvaluateScript(c, s, NULL, url, 300, e);
    JSStringRelease(url); JSStringRelease(s);
}
static bool set(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef v, JSValueRef *e) { if (!is(n, "t")) return false; inner(c, e); return true; }
static JSValueRef get(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef *e) { if (!is(n, "g")) return NULL; inner(c, e); return NULL; }
static bool del(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef *e) { if (!is(n, "d")) return false; inner(c, e); return true; }
static JSValueRef call(JSContextRef c, JSObjectRef f, JSObjectRef self, size_t n, const JSValueRef a[], JSValueRef *e) { inner(c, e); return NULL; }
static JSObjectRef construct(JSContextRef c, JSObjectRef f, size_t n, const JSValueRef a[], JSValueRef *e) { inner(c, e); return NULL; }
static bool has_instance(JSContextRef c, JSObjectRef f, JSValueRef v, JSValueRef *e) { inner(c, e); return false; }
static JSValueRef convert(JSContextRef c, JSObjectRef o, JSType t, JSValueRef *e) { inner(c, e); return NULL; }
static JSValueRef sv(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef *e) { inner(c, e); return NULL; }
static bool svs(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef v, JSValueRef *e) { inner(c, e); return true; }
static const JSStaticValue values[] = {{"s", sv, svs, 0}, {0, 0, 0, 0}};
int main(void) {
    JSClassDefinition d = kJSClassDefinitionEmpty;
    d.setProperty = set; d.getProperty = get; d.deleteProperty = del; d.callAsFunction = call; d.callAsConstructor = construct;
    d.hasInstance = has_instance; d.convertToType = convert; d.staticValues = values;
    JSClassRef cls = JSClassCreate(&d);
    G = JSGlobalContextCreate(NULL);
    define("o", JSObjectMake(G, cls, NULL));
    JSStringRef n = JSStringCreateWithUTF8CString("f");
    define("f", JSObjectMakeFunctionWithCallback(G, n, call));
    static const char *const sources[] = {"o.t = 1", "o.g", "delete o.d", "o()", "new o()", "1 instanceof o", "+o", "o.s", "o.s = 1",
        "f()", "new Proxy(f, {})()", "[1].map(f)", "function w() { o.t = 1 } w()", "function x() { return o.g } x()", "function y() { f() } y()",
        "o['t'] = 1", "with (o) { t = 1 }", "f.call(null)", "f.apply()"};
    for (size_t i = 0; i < sizeof sources / sizeof *sources; i++) {
        JSValueRef e = NULL;
        run(sources[i], &e);
        JSValueRef stack = e && JSValueIsObject(G, e) ? get_in(G, (JSObjectRef)e, "stack", NULL) : NULL;
        printf("%s => %s\n", sources[i], stack ? text(stack) : "-");
    }
    return 0;
}
