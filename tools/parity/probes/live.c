// SPDX-License-Identifier: BSD-3-Clause
// Same-context persistence probe used by tools/parity/capture.sh.
//
// Compile once against the pinned native JavaScriptCore and once against the
// candidate jsc_rs library, run each in its own process, and diff the output.
// The sequence mirrors the review kit's live.c so the recorded native baseline
// stays comparable: script bindings persist in one context, C-side writes to
// the global object must become visible to JavaScript, the same object must
// compare strict-equal, and C-installed functions and returned script
// functions must be callable.
#include <JavaScriptCore/JavaScript.h>
#include <stdio.h>

static JSValueRef evaluate(JSGlobalContextRef context, const char *source, JSObjectRef receiver)
{
    JSStringRef script = JSStringCreateWithUTF8CString(source);
    JSValueRef exception = NULL;
    JSValueRef value = JSEvaluateScript(context, script, receiver, NULL, 1, &exception);
    JSStringRelease(script);

    printf("%s -> ", source);
    if (exception)
        puts("exception");
    else if (!value)
        puts("no value");
    else if (JSValueIsNumber(context, value))
        printf("%g\n", JSValueToNumber(context, value, NULL));
    else if (JSValueIsUndefined(context, value))
        puts("undefined");
    else if (JSValueIsObject(context, value))
        puts("object");
    else
        puts("other");
    return value;
}

static JSValueRef answer(JSContextRef context, JSObjectRef function, JSObjectRef self,
                         size_t count, const JSValueRef arguments[], JSValueRef *exception)
{
    (void)context;
    (void)function;
    (void)self;
    (void)count;
    (void)arguments;
    (void)exception;
    return JSValueMakeNumber(context, 42);
}

static void install(JSContextRef context, JSObjectRef object, const char *key, JSValueRef value)
{
    JSStringRef name = JSStringCreateWithUTF8CString(key);
    JSValueRef exception = NULL;
    JSObjectSetProperty(context, object, name, value, kJSPropertyAttributeNone, &exception);
    printf("set %s -> %s\n", key, exception ? "exception" : "ok");
    JSStringRelease(name);
}

int main(void)
{
    JSGlobalContextRef context = JSGlobalContextCreate(NULL);
    JSObjectRef global = JSContextGetGlobalObject(context);

    evaluate(context, "var x=40; x", NULL);
    evaluate(context, "x+2", NULL);
    install(context, global, "viaC", JSValueMakeNumber(context, 33));
    evaluate(context, "globalThis.viaC", NULL);
    evaluate(context, "this.viaC", global);

    JSValueRef object = evaluate(context, "var obj={n:1}; obj", NULL);
    if (object) {
        JSValueProtect(context, object);
        JSValueRef again = evaluate(context, "obj", NULL);
        printf("same object -> %d\n", again && JSValueIsStrictEqual(context, object, again));
        install(context, JSValueToObject(context, object, NULL), "n", JSValueMakeNumber(context, 77));
        evaluate(context, "obj.n", NULL);
        JSValueUnprotect(context, object);
    }

    install(context, global, "host", JSObjectMakeFunctionWithCallback(context, NULL, answer));
    evaluate(context, "host()", NULL);
    evaluate(context, "(function two(){return 2})", NULL);

    JSGlobalContextRelease(context);
    return 0;
}
