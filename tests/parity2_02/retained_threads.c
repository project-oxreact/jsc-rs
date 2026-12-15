// SPDX-License-Identifier: BSD-3-Clause
#include <JavaScriptCore/JavaScript.h>
#include <assert.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdio.h>

static JSGlobalContextRef realm;
static JSObjectRef f;
static _Atomic unsigned effects;
static JSValueRef run(JSContextRef c, const char* text)
{
    JSStringRef str = JSStringCreateWithUTF8CString(text);
    JSValueRef ex = NULL;
    JSValueRef v = JSEvaluateScript(c, str, NULL, NULL, 1, &ex);
    JSStringRelease(str);
    assert(v && !ex);
    return v;
}
static JSValueRef event(JSContextRef c, JSObjectRef fn, JSObjectRef self,
    size_t n, const JSValueRef args[], JSValueRef* ex)
{
    (void)fn;
    (void)self;
    assert(n == 1);
    atomic_fetch_add(&effects, 1);
    int i = (int)JSValueToNumber(c, args[0], NULL);
    if (i % 23 == 0) {
        JSGarbageCollect(c);
        assert(JSValueToNumber(c, run(c, "40+2"), NULL) == 42);
    }
    if (i % 13 == 0)
        *ex = JSValueMakeNumber(c, i + 3000);
    return JSValueMakeNumber(c, i + 1);
}
static void* worker(void* token)
{
    (void)token;
    for (int i = 0; i < 400; i++) {
        JSValueRef arg = JSValueMakeNumber(realm, i);
        JSValueRef ex = NULL;
        JSValueRef result = JSObjectCallAsFunction(realm, f, NULL, 1, &arg, &ex);
        if (i % 13 == 0)
            assert(ex && JSValueToNumber(realm, ex, NULL) == i + 3000);
        else
            assert(!ex && result && JSValueToNumber(realm, result, NULL) == i + 1);
    }
    return NULL;
}
int main(void)
{
    realm = JSGlobalContextCreate(NULL);
    JSStringRef key = JSStringCreateWithUTF8CString("event");
    JSObjectSetProperty(realm, JSContextGetGlobalObject(realm), key, JSObjectMakeFunctionWithCallback(realm, key, event), 0, NULL);
    JSStringRelease(key);
    f = JSValueToObject(realm, run(realm, "(function(x){return event(x)})"), NULL);
    JSValueProtect(realm, f);
    worker(NULL);
    pthread_t threads[6];
    for (int i = 0; i < 6; i++)
        assert(!pthread_create(&threads[i], NULL, worker, NULL));
    for (int i = 0; i < 6; i++)
        assert(!pthread_join(threads[i], NULL));
    assert(effects == 2800);
    printf("callbacks=%u\n", effects);
    JSValueUnprotect(realm, f);
    JSGlobalContextRelease(realm);
}
