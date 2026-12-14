// SPDX-License-Identifier: BSD-3-Clause
// The bridge.c rows for line, sourceURL and namedClass, then initialize and
// finalize of a class chain. Run against each library; outputs must be equal.
#include <JavaScriptCore/JavaScript.h>
#include <stdio.h>

static JSValueRef eval(JSGlobalContextRef c, const char *src) {
    JSStringRef s = JSStringCreateWithUTF8CString(src), u = JSStringCreateWithUTF8CString("case.js");
    JSValueRef e = NULL, v = JSEvaluateScript(c, s, NULL, u, 41, &e);
    JSStringRelease(s);
    JSStringRelease(u);
    if (e) printf("threw ");
    return e ? e : v;
}
static void field(JSContextRef c, JSObjectRef obj, const char *key) {
    char out[256] = {0};
    JSStringRef k = JSStringCreateWithUTF8CString(key);
    JSValueRef v = JSObjectGetProperty(c, obj, k, NULL);
    JSStringRef str = v ? JSValueToStringCopy(c, v, NULL) : NULL;
    if (str) {
        JSStringGetUTF8CString(str, out, sizeof out);
        JSStringRelease(str);
    }
    printf("%s=%s\n", key, str ? out : "[null]");
    JSStringRelease(k);
}
static void base_init(JSContextRef c, JSObjectRef o) {
    printf("base initialize %s\n", (char *)JSObjectGetPrivate(o));
}
static void middle_init(JSContextRef c, JSObjectRef o) { printf("middle initialize\n"); }
static void derived_init(JSContextRef c, JSObjectRef o) {
    printf("derived initialize %d\n", JSValueIsObject(c, o));
}
static void base_finalize(JSObjectRef o) {
    const char *d = JSObjectGetPrivate(o);
    if (d) printf("base finalize %s\n", d);
}
static void derived_finalize(JSObjectRef o) {
    const char *d = JSObjectGetPrivate(o);
    if (d) printf("derived finalize %s\n", d);
}

int main(void) {
    setvbuf(stdout, NULL, _IOLBF, 0);
    JSGlobalContextRef c = JSGlobalContextCreate(NULL);
    JSValueRef err = eval(c, "throw new Error('test')");
    if (err && JSValueIsObject(c, err)) {
        JSValueProtect(c, err);
        JSObjectRef o = JSValueToObject(c, err, NULL);
        field(c, o, "line");
        field(c, o, "sourceURL");
        JSValueUnprotect(c, err);
    }
    JSClassDefinition named = kJSClassDefinitionEmpty;
    named.className = "Named";
    JSClassRef cls = JSClassCreate(&named);
    printf("namedClass=%d\n", !!cls);
    if (cls) JSClassRelease(cls);

    JSClassDefinition b = kJSClassDefinitionEmpty;
    b.className = "Base";
    b.initialize = base_init;
    b.finalize = base_finalize;
    JSClassRef base = JSClassCreate(&b);
    JSClassDefinition m = kJSClassDefinitionEmpty;
    m.parentClass = base;
    m.attributes = kJSClassAttributeNoAutomaticPrototype;
    m.initialize = middle_init;
    JSClassRef middle = JSClassCreate(&m);
    JSClassDefinition d = kJSClassDefinitionEmpty;
    d.className = "Derived\xc3\xa9";
    d.parentClass = middle;
    d.initialize = derived_init;
    d.finalize = derived_finalize;
    JSClassRef derived = JSClassCreate(&d);
    JSObjectRef one = JSObjectMake(c, derived, "one");
    JSValueProtect(c, one);
    JSClassRelease(derived);
    JSClassRelease(middle);
    JSClassRelease(base);
    printf("made %d\n", !!one);
    JSValueUnprotect(c, one);
    printf("release\n");
    JSGlobalContextRelease(c);
    printf("done\n");
    return 0;
}
