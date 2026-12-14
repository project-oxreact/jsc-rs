// SPDX-License-Identifier: BSD-3-Clause
// Link this client separately against JSC and jsc-rs. Run with a timeout.
#include <JavaScriptCore/JavaScript.h>
#include <assert.h>
#include <stdio.h>

static JSValueRef eval(JSContextRef ctx, const char *text, JSValueRef *exception)
{
    JSStringRef script = JSStringCreateWithUTF8CString(text);
    JSValueRef result = JSEvaluateScript(ctx, script, NULL, NULL, 1, exception);
    JSStringRelease(script);
    return result;
}

static JSValueRef run(JSContextRef ctx, const char *text)
{
    JSValueRef ex = NULL;
    JSValueRef result = eval(ctx, text, &ex);
    assert(result && !ex);
    return result;
}

static double read_n(JSContextRef ctx, JSObjectRef object)
{
    JSStringRef key = JSStringCreateWithUTF8CString("n");
    JSValueRef ex = NULL;
    JSValueRef value = JSObjectGetProperty(ctx, object, key, &ex);
    JSStringRelease(key);
    assert(!ex && JSValueIsNumber(ctx, value));
    return JSValueToNumber(ctx, value, NULL);
}

static JSValueRef host(JSContextRef ctx, JSObjectRef function, JSObjectRef receiver,
    size_t count, const JSValueRef args[], JSValueRef *exception)
{
    assert(JSObjectIsFunction(ctx, function) && count == 1);
    assert(JSValueIsStrictEqual(ctx, receiver, args[0]));
    JSObjectRef object = JSValueToObject(ctx, args[0], NULL);
    JSGarbageCollect(ctx);
    assert(read_n(ctx, object) == 2);
    JSStringRef n = JSStringCreateWithUTF8CString("n");
    JSObjectSetProperty(ctx, object, n, JSValueMakeNumber(ctx, 40), 0, exception);
    JSStringRelease(n);
    assert(!*exception);
    assert(JSValueToNumber(ctx, run(ctx, "obj.n += 2"), NULL) == 42);
    return object;
}

static JSValueRef raise_object(JSContextRef ctx, JSObjectRef function, JSObjectRef receiver,
    size_t count, const JSValueRef args[], JSValueRef *exception)
{
    (void)function;
    (void)receiver;
    assert(count == 1);
    assert(!eval(ctx, "throw obj", exception));
    assert(*exception && JSValueIsStrictEqual(ctx, *exception, args[0]));
    return JSValueMakeNumber(ctx, 0); // The throw takes precedence.
}

static void install(JSContextRef ctx, const char *name, JSObjectCallAsFunctionCallback callback)
{
    JSStringRef key = JSStringCreateWithUTF8CString(name);
    JSValueRef ex = NULL;
    JSObjectRef fn = JSObjectMakeFunctionWithCallback(ctx, key, callback);
    JSObjectSetProperty(ctx, JSContextGetGlobalObject(ctx), key, fn, 0, &ex);
    JSStringRelease(key);
    assert(!ex);
}

static void exercise(JSContextRef ctx)
{
    install(ctx, "host", host);
    install(ctx, "raiseObject", raise_object);
    JSValueRef obj = run(ctx, "var obj = {n:2}; obj");
    JSValueProtect(ctx, obj);
    assert(JSValueToBoolean(ctx, run(ctx, "host.call(obj, obj) === obj && obj.n === 42")));
    JSGarbageCollect(ctx);
    JSObjectRef object = JSValueToObject(ctx, obj, NULL);
    JSStringRef script = JSStringCreateWithUTF8CString("var savedReceiver = () => this; this.n + 1");
    JSValueRef explicitResult = JSEvaluateScript(ctx, script, object, NULL, 1, NULL);
    JSStringRelease(script);
    assert(explicitResult && JSValueToNumber(ctx, explicitResult, NULL) == 43);
    assert(JSValueToBoolean(ctx, run(ctx, "savedReceiver() === obj && this === globalThis")));
    assert(read_n(ctx, object) == 42);
    assert(JSValueToBoolean(ctx, run(ctx, "var caught = false; try { raiseObject(obj) } catch (e) { caught = e === obj } caught")));
    JSObjectRef plus = JSValueToObject(ctx, run(ctx, "(function(x){ return this.n + x })"), NULL);
    assert(plus && JSObjectIsFunction(ctx, plus));
    JSValueRef arg = JSValueMakeNumber(ctx, 1);
    JSValueRef ex = NULL;
    JSValueRef answer = JSObjectCallAsFunction(ctx, plus, object, 1, &arg, &ex);
    assert(!ex && answer && JSValueToNumber(ctx, answer, NULL) == 43);
    JSObjectRef fail = JSValueToObject(ctx, run(ctx, "(function(){ throw obj })"), NULL);
    assert(!JSObjectCallAsFunction(ctx, fail, NULL, 0, NULL, &ex));
    assert(ex && JSValueIsStrictEqual(ctx, ex, obj));
    JSValueUnprotect(ctx, obj);
    puts("reentry: 42, call: 43, throws: identical");
}

int main(void)
{
    JSContextGroupRef group = JSContextGroupCreate();
    JSGlobalContextRef a = JSGlobalContextCreateInGroup(group, NULL);
    JSGlobalContextRef b = JSGlobalContextCreateInGroup(group, NULL);
    exercise(a);
    assert(JSValueIsUndefined(b, run(b, "typeof obj === 'undefined' ? undefined : obj")));
    exercise(b);
    JSGlobalContextRelease(a);
    JSGlobalContextRelease(b);
    JSContextGroupRelease(group);
}
