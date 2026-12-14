// SPDX-License-Identifier: BSD-3-Clause
// Compile unchanged against either library. No private API or test hooks.
#include <JavaScriptCore/JavaScript.h>
#include <assert.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>

static JSValueRef run(JSContextRef c, const char *source)
{
    JSStringRef text = JSStringCreateWithUTF8CString(source);
    JSValueRef ex = NULL;
    JSValueRef result = JSEvaluateScript(c, text, NULL, NULL, 1, &ex);
    JSStringRelease(text);
    assert(result && !ex);
    return result;
}

static pthread_t caller;
static JSObjectRef outer, receiver;
static unsigned effects;
static JSValueRef host(JSContextRef c, JSObjectRef f, JSObjectRef self,
    size_t n, const JSValueRef args[], JSValueRef *exception)
{
    (void)f;
    (void)self;
    assert(pthread_equal(pthread_self(), caller));
    assert(n == 1 && JSValueToNumber(c, args[0], NULL) == 3);
    ++effects;
    JSGarbageCollect(c);
    JSValueRef value = JSObjectCallAsFunction(c, outer, receiver, 0, NULL, exception);
    assert(!value && *exception == receiver);
    JSGarbageCollect(c);
    return args[0]; // the exception must win
}

static void controls(JSGlobalContextRef c)
{
    caller = pthread_self();
    JSStringRef key = JSStringCreateWithUTF8CString("host");
    JSObjectRef callback = JSObjectMakeFunctionWithCallback(c, key, host);
    JSValueRef ex = NULL;
    JSObjectSetProperty(c, JSContextGetGlobalObject(c), key, callback, 0, &ex);
    JSStringRelease(key);
    assert(!ex);
    receiver = JSValueToObject(c, run(c, "var trace='', obj={v:7}; obj"), NULL);
    JSValueProtect(c, receiver);
    outer = JSValueToObject(c, run(c,
        "(function(a,b,c,d){'use strict';let n=arguments.length;"
        "if(this!==obj) throw 0;trace+=n;"
        "if(n===0) throw this;"
        "if(n===3){try{host(n)}catch(e){if(e!==this)throw e;trace+='x'}}"
        "Promise.resolve().then(()=>{trace+='j'});"
        "return this.v+a+(b||0)+(c||0)+(d||0)})"), NULL);
    JSValueProtect(c, outer);
    JSValueRef args[4];
    for (size_t i = 0; i < 4; ++i)
        args[i] = JSValueMakeNumber(c, i + 1);
    for (size_t n = 1; n <= 4; ++n) {
        JSValueRef answer = JSObjectCallAsFunction(c, outer, receiver, n, args, &ex);
        assert(answer && !ex && JSValueToNumber(c, answer, NULL) == 7 + n * (n + 1) / 2);
    }
    assert(!JSObjectCallAsFunction(c, outer, receiver, 0, NULL, NULL));
    assert(JSValueToBoolean(c, run(c, "trace==='1j2j30xj4j0'")) && effects == 1);
    puts("order 1j2j30xj4j0 caller=1 nested=1");
    JSValueUnprotect(c, outer);
    JSValueUnprotect(c, receiver);
}

// Repeatedly invoke the same three operations. Cache entries must not
// capture a previous constructor, instance, method or exception.
static int stress(JSGlobalContextRef c, unsigned count)
{
    JSObjectRef a = JSValueToObject(c, run(c,
        "var hits=0;function A(x){hits++;this.x=x} function B(x){hits++;this.x=x} A"), NULL);
    JSObjectRef b = JSValueToObject(c, run(c, "B"), NULL);
    for (unsigned i = 0; i < count; ++i) {
        JSObjectRef f = i % 2 ? a : b;
        JSValueRef ex = NULL, arg = JSValueMakeNumber(c, i);
        JSObjectRef obj = JSObjectCallAsConstructor(c, f, 1, &arg, &ex);
        if (ex || !obj) {
            printf("constructor failed at %u\n", i);
            return 2;
        }
        JSValueProtect(c, obj);
        if (!JSValueIsInstanceOfConstructor(c, obj, f, &ex) || ex) {
            printf("instanceof failed at %u\n", i);
            return 3;
        }
        if (JSValueIsInstanceOfConstructor(c, obj, i % 2 ? b : a, &ex) || ex) {
            printf("other instanceof failed at %u exception=%d\n", i, !!ex);
            return 5;
        }
        JSValueUnprotect(c, obj);
        JSStringRef s = JSValueToStringCopy(c, f, &ex);
        if (!s || ex) {
            printf("string failed at %u\n", i);
            return 4;
        }
        assert(JSStringIsEqualToUTF8CString(s, i % 2
            ? "function A(x){hits++;this.x=x}"
            : "function B(x){hits++;this.x=x}"));
        JSStringRelease(s);
        if (!(i % 128))
            JSGarbageCollect(c);
    }
    assert(JSValueToNumber(c, run(c, "hits"), NULL) == count);
    printf("construct=%u instanceof=%u stringify=%u\n", count, count * 2, count);
    return 0;
}

int main(int argc, char **argv)
{
    JSGlobalContextRef c = JSGlobalContextCreate(NULL);
    int rc = 0;
    if (argc == 2)
        rc = stress(c, (unsigned)strtoul(argv[1], NULL, 10));
    else
        controls(c);
    JSGlobalContextRelease(c);
    return rc;
}
