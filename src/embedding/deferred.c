// SPDX-License-Identifier: BSD-3-Clause
// Compare the public deferred-promise API with the pinned JavaScriptCore.
#include <JavaScriptCore/JavaScript.h>
#include <assert.h>
#include <stdio.h>

static JSValueRef run(JSContextRef ctx, const char *source)
{
    JSStringRef s = JSStringCreateWithUTF8CString(source);
    JSValueRef ex = NULL;
    JSValueRef value = JSEvaluateScript(ctx, s, NULL, NULL, 1, &ex);
    JSStringRelease(s);
    assert(value && !ex);
    return value;
}

static void invoke(JSContextRef ctx, JSObjectRef function, JSValueRef value)
{
    JSValueRef ex = NULL;
    JSValueRef result = JSObjectCallAsFunction(ctx, function, NULL, 1, &value, &ex);
    assert(result && !ex && JSValueIsUndefined(ctx, result));
}

static void exercise(JSContextRef ctx, bool rejectFirst)
{
    JSValueRef sentinel = JSValueMakeBoolean(ctx, true);
    JSValueRef ex = sentinel;
    JSObjectRef resolve = NULL, reject = NULL;
    JSObjectRef promise = JSObjectMakeDeferredPromise(ctx, &resolve, &reject, &ex);
    assert(promise && ex == sentinel);
    assert(JSObjectIsFunction(ctx, resolve) && JSObjectIsFunction(ctx, reject));
    JSValueProtect(ctx, resolve);
    JSValueProtect(ctx, reject);
    JSStringRef name = JSStringCreateWithUTF8CString("pending");
    JSObjectSetProperty(ctx, JSContextGetGlobalObject(ctx), name, promise, 0, &ex);
    JSStringRelease(name);
    assert(ex == sentinel);
    assert(JSValueToBoolean(ctx, run(ctx, "pending instanceof Promise")));
    run(ctx, "var state=0; pending.then(x=>state=x, x=>state=-x); void 0");
    JSGarbageCollect(ctx);
    invoke(ctx, rejectFirst ? reject : resolve, JSValueMakeNumber(ctx, 42));
    invoke(ctx, rejectFirst ? resolve : reject, JSValueMakeNumber(ctx, 123));
    double n = JSValueToNumber(ctx, run(ctx, "state"), NULL);
    assert(n == (rejectFirst ? -42 : 42));
    printf("settled %.0f\n", n);
    JSValueUnprotect(ctx, reject);
    JSValueUnprotect(ctx, resolve);
}

int main(void)
{
    JSGlobalContextRef ctx = JSGlobalContextCreate(NULL);
    exercise(ctx, false);
    exercise(ctx, true);
    JSObjectRef only = NULL;
    assert(JSObjectMakeDeferredPromise(ctx, NULL, &only, NULL));
    assert(JSObjectIsFunction(ctx, only));
    assert(JSObjectMakeDeferredPromise(ctx, NULL, NULL, NULL));
    JSGlobalContextRelease(ctx);
}
