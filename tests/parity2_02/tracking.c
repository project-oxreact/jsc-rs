// SPDX-License-Identifier: BSD-3-Clause
// Standalone control. Run in its own process. The pinned C++ library
// aborts in createTypedArray on the empty std::optional length.
#include <JavaScriptCore/JavaScript.h>
#include <JavaScriptCore/JSTypedArray.h>
#include <assert.h>
#include <stdio.h>

static JSValueRef run(JSContextRef c, const char *source)
{
    JSStringRef code = JSStringCreateWithUTF8CString(source);
    JSValueRef ex = NULL;
    JSValueRef value = JSEvaluateScript(c, code, NULL, NULL, 1, &ex);
    JSStringRelease(code);
    assert(value && !ex);
    return value;
}

int main(void)
{
    JSGlobalContextRef c = JSGlobalContextCreate(NULL);
    JSObjectRef b = JSValueToObject(c, run(c, "var b=new ArrayBuffer(8,{maxByteLength:16}); b"), NULL);
    JSValueRef ex = NULL;
    JSObjectRef v = JSObjectMakeTypedArrayWithArrayBuffer(c, kJSTypedArrayTypeUint8Array, b, &ex);
    assert(v && !ex);
    JSValueProtect(c, v);
    assert(JSObjectGetTypedArrayLength(c, v, NULL) == 8);
    run(c, "b.resize(3)");
    assert(JSObjectGetTypedArrayLength(c, v, NULL) == 3);
    run(c, "b.resize(12)");
    assert(JSObjectGetTypedArrayLength(c, v, NULL) == 12);
    run(c, "b.transfer()");
    assert(JSObjectGetTypedArrayLength(c, v, NULL) == 0);
    puts("tracking 8 3 12 0");
    JSValueUnprotect(c, v);
    JSGlobalContextRelease(c);
}
