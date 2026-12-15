// SPDX-License-Identifier: BSD-3-Clause
// Warm a retained wrapper, intercept one read, then restore normal lookup.
#include "probe.h"
#include <assert.h>

static int intercept;
static JSObjectRef replacement;
static JSValueRef first(JSContextRef c, JSObjectRef f, JSObjectRef t, size_t n,
                        const JSValueRef a[], JSValueRef *e) {
    return JSValueMakeNumber(c, 1);
}
static JSValueRef second(JSContextRef c, JSObjectRef f, JSObjectRef t, size_t n,
                         const JSValueRef a[], JSValueRef *e) {
    return JSValueMakeNumber(c, 2);
}
static JSValueRef lookup(JSContextRef c, JSObjectRef o, JSStringRef k, JSValueRef *e) {
    if (intercept && JSStringIsEqualToUTF8CString(k, "forwarded"))
        return replacement;
    return NULL;
}

int main(void) {
    JSClassDefinition def = kJSClassDefinitionEmpty;
    def.getProperty = lookup;
    JSClassRef cls = JSClassCreate(&def);
    G = JSGlobalContextCreate(cls);
    JSClassRelease(cls);
    JSStringRef k = str("forwarded");
    replacement = JSObjectMakeFunctionWithCallback(G, k, second);
    JSValueProtect(G, replacement);
    JSValueRef e = NULL;
    JSObjectSetProperty(G, JSContextGetGlobalObject(G), k,
                        JSObjectMakeFunctionWithCallback(G, k, first), kJSPropertyAttributeNone, &e);
    JSStringRelease(k);
    assert(!e);
    JSObjectRef wrapper = JSValueToObject(G, run("(function(){return forwarded()})", &e), &e);
    assert(wrapper && !e);
    JSValueProtect(G, wrapper);
    for (int j = 0; j < 515; j++) {
        intercept = j == 513;
        JSValueRef value = JSObjectCallAsFunction(G, wrapper, NULL, 0, NULL, &e);
        assert(value && !e);
        if (j >= 512)
            printf("class override %d -> %.0f\n", intercept, JSValueToNumber(G, value, &e));
    }
    JSValueUnprotect(G, wrapper);
    JSValueUnprotect(G, replacement);
    JSGlobalContextRelease(G);
    return 0;
}
