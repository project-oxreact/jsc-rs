// SPDX-License-Identifier: BSD-3-Clause
// Compile separately against the pinned library and the Rust C ABI.
#include <JavaScriptCore/JavaScript.h>
#include <JavaScriptCore/JSObjectRefPrivate.h>
#include <assert.h>
#include <stdio.h>

static JSGlobalContextRef a, b, retained;
static JSObjectRef ga, gb, outer, inner, throwing, expected_this;
static JSValueRef original[4];
static unsigned calls, inner_calls, throws;

static JSValueRef get(JSContextRef c, JSObjectRef object, const char *key)
{
    JSStringRef name = JSStringCreateWithUTF8CString(key);
    JSValueRef ex = NULL;
    JSValueRef value = JSObjectGetProperty(c, object, name, &ex);
    JSStringRelease(name);
    assert(value && !ex);
    return value;
}

static void check_string(JSContextRef c, JSValueRef value, const char *expected)
{
    JSValueRef ex = NULL;
    JSStringRef s = JSValueToStringCopy(c, value, &ex);
    assert(s && !ex && JSStringIsEqualToUTF8CString(s, expected));
    JSStringRelease(s);
}

static JSValueRef echo(JSContextRef ctx, JSObjectRef fn, JSObjectRef self,
                       size_t count, const JSValueRef args[], JSValueRef *ex)
{
    assert(ctx == b && fn == inner && self == ga);
    assert(count == 1 && args[0] && ex && !*ex);
    ++inner_calls;
    return args[0];
}

static JSValueRef fail(JSContextRef ctx, JSObjectRef fn, JSObjectRef self,
                       size_t count, const JSValueRef args[], JSValueRef *ex)
{
    assert(ctx == b && fn == throwing && self && count == 1);
    assert(ex && !*ex);
    ++throws;
    *ex = args[0];
    return fn; // A simultaneous non-null return must lose to the throw.
}

static JSValueRef invoke(JSContextRef ctx, JSObjectRef fn, JSObjectRef self,
                         size_t count, const JSValueRef args[], JSValueRef *ex)
{
    assert(ctx == a && fn == outer && self == expected_this);
    assert(ex && !*ex && JSObjectIsFunction(ctx, fn));
    assert(JSContextGetGlobalObject(ctx) == ga && JSObjectGetGlobalContext(fn) == ctx);
    ++calls;
    if (!count) {
        if (calls > 1)
            retained = JSGlobalContextRetain(JSContextGetGlobalContext(ctx));
        return NULL;
    }
    if (count == 1) {
        JSValueRef result = JSObjectCallAsFunction(ctx, throwing, self, 1, args, ex);
        assert(!result && *ex == args[0]);
        return self;
    }
    assert(count == 4 && args != original);
    assert(args[0] == original[0] && args[1] == args[0]);
    assert(args[2] && JSValueIsNull(ctx, args[2]));
    assert(JSValueIsUndefined(ctx, args[3]));
    original[0] = NULL; // Only the caller's array changes.
    assert(args[0] == args[1]);
    JSValueProtect(ctx, args[0]);
    JSStringRef key = JSStringCreateWithUTF8CString("seen");
    JSObjectSetProperty(ctx, fn, key, self, 0, ex);
    JSStringRelease(key);
    assert(!*ex && get(ctx, fn, "seen") == self);
    JSValueRef result = JSObjectCallAsFunction(ctx, inner, NULL, 1, args, ex);
    assert(!*ex && result == args[1]);
    JSValueUnprotect(ctx, args[0]);
    return result;
}

static JSValueRef create_or_echo(JSContextRef c, JSObjectRef fn, JSObjectRef self,
                                 size_t count, const JSValueRef args[], JSValueRef *ex)
{
    assert(c == b && self == fn && ex && !*ex);
    if (count)
        return args[0];
    return JSObjectMake(c, NULL, NULL);
}

static void direct(void)
{
    JSStringRef empty = JSStringCreateWithUTF8CString("");
    JSObjectRef f = JSObjectMakeFunctionWithCallback(b, empty, create_or_echo);
    JSStringRelease(empty);
    JSValueProtect(b, f);
    check_string(b, get(b, f, "name"), "");
    JSValueRef ex = NULL;
    JSValueRef obj = JSObjectCallAsFunction(b, f, f, 0, NULL, &ex);
    assert(obj && !ex && JSValueIsObject(b, obj));
    JSValueProtect(b, obj);
    assert(JSObjectGetGlobalContext(JSValueToObject(b, obj, NULL)) == b);
    JSValueRef n = JSValueMakeNumber(b, 12.5);
    assert(JSObjectCallAsFunction(b, f, f, 1, &n, &ex) == n && !ex);
    JSValueRef null_arg = NULL;
    JSValueRef result = JSObjectCallAsFunction(b, f, f, 1, &null_arg, &ex);
    assert(!null_arg && result && JSValueIsNull(b, result) && !ex);
    printf("direct %d %d\n", JSValueIsObject(b, obj), JSValueIsNull(b, result));
    JSValueUnprotect(b, obj);
    JSValueUnprotect(b, f);
}

static void source_text(JSObjectRef proto)
{
    JSValueRef ex = NULL;
    JSObjectRef method = JSValueToObject(a, get(a, proto, "toString"), &ex);
    assert(!ex && method && JSObjectIsFunction(a, method));
    assert(JSObjectGetGlobalContext(method) == b);
    assert(get(a, inner, "toString") == method && get(b, outer, "toString") != method);
    JSValueProtect(a, method);
    check_string(a, get(a, method, "name"), "toString");
    assert(JSValueToNumber(a, get(a, method, "length"), &ex) == 0 && !ex);
    check_string(a, JSObjectCallAsFunction(a, method, outer, 0, NULL, &ex),
                 "function caf\xc3\xa9() {\n    [native code]\n}");
    check_string(a, JSObjectCallAsFunction(a, method, method, 0, NULL, &ex),
                 "function toString() {\n    [native code]\n}");
    assert(!ex && !calls);
    assert(!JSObjectCallAsFunction(a, method, ga, 0, NULL, &ex) && ex);
    JSObjectRef error = JSValueToObject(a, ex, NULL);
    JSValueProtect(a, error);
    check_string(a, get(a, error, "name"), "TypeError");
    check_string(a, get(a, error, "message"), "Type error");
    JSValueUnprotect(a, error);
    ex = NULL;
    JSStringRef key = JSStringCreateWithUTF8CString("toString");
    JSObjectSetProperty(a, outer, key, JSValueMakeNull(a), kJSPropertyAttributeNone, &ex);
    assert(!ex && JSValueIsNull(a, get(a, outer, "toString")));
    check_string(a, JSObjectCallAsFunction(a, method, outer, 0, NULL, &ex),
                 "function caf\xc3\xa9() {\n    [native code]\n}");
    assert(!ex && JSObjectDeleteProperty(a, outer, key, &ex) && !ex);
    JSStringRelease(key);
    JSStringRef src = JSStringCreateWithUTF8CString("Function.prototype.toString");
    assert(JSEvaluateScript(b, src, NULL, NULL, 1, &ex) == method && !ex);
    JSStringRelease(src);
    src = JSStringCreateWithUTF8CString("let f = (x => /*\xc3\xa9*/ x); Function.prototype.toString.call(f)");
    JSValueRef result = JSEvaluateScript(b, src, NULL, NULL, 1, &ex);
    JSStringRelease(src);
    assert(result && !ex);
    check_string(a, result, "x => /*\xc3\xa9*/ x");
    src = JSStringCreateWithUTF8CString("Proxy.toString()");
    result = JSEvaluateScript(b, src, NULL, NULL, 1, &ex);
    JSStringRelease(src);
    assert(result && !ex);
    check_string(a, result, "function Proxy() {\n    [native code]\n}");
    JSValueUnprotect(a, method);
}

static void metadata(void)
{
    assert(JSValueIsObject(b, outer) && JSObjectIsFunction(b, outer));
    assert(JSObjectGetGlobalContext(outer) == a && JSObjectGetGlobalContext(inner) == b);
    check_string(b, get(b, outer, "name"), "caf\xc3\xa9");
    check_string(b, outer, "function caf\xc3\xa9() {\n    [native code]\n}");
    check_string(a, get(a, inner, "name"), "anonymous");
    assert(JSValueToNumber(b, get(b, outer, "length"), NULL) == 0);
    assert(JSValueIsUndefined(b, get(b, outer, "prototype")));
    JSPropertyNameArrayRef names = JSObjectCopyPropertyNames(a, outer);
    assert(names && !JSPropertyNameArrayGetCount(names));
    JSPropertyNameArrayRelease(names);
    JSObjectRef proto = JSValueToObject(a, JSObjectGetPrototype(b, inner), NULL);
    assert(proto && proto == JSObjectGetPrototype(b, throwing) && proto != JSObjectGetPrototype(b, outer));
    assert(JSObjectIsFunction(a, proto) && JSObjectGetGlobalContext(proto) == b);
    JSValueRef ex = NULL;
    JSValueRef r = JSObjectCallAsFunction(a, proto, NULL, 0, NULL, &ex);
    assert(r && JSValueIsUndefined(a, r) && !ex);
    JSStringRef key = JSStringCreateWithUTF8CString("name");
    JSObjectSetProperty(b, outer, key, inner, 0, &ex);
    assert(!ex);
    check_string(a, get(a, outer, "name"), "caf\xc3\xa9");
    assert(JSObjectDeleteProperty(b, outer, key, &ex) && !ex);
    JSStringRelease(key);
    check_string(a, get(a, outer, "name"), "");
    check_string(a, outer, "function caf\xc3\xa9() {\n    [native code]\n}");
    source_text(proto);
    assert(!JSValueCreateJSONString(a, outer, 0, &ex) && !ex);
    JSObjectRef array = JSObjectMakeArray(a, 1, (JSValueRef[]){ outer }, &ex);
    JSStringRef json = JSValueCreateJSONString(b, array, 0, &ex);
    assert(json && !ex && JSStringIsEqualToUTF8CString(json, "[null]"));
    JSStringRelease(json);
    printf("metadata %d %d\n", JSObjectIsFunction(b, outer), JSObjectIsFunction(a, proto));
}

#ifdef RUST_SUBSET
static JSValueRef foreign_value;
static JSValueRef invalid_result(JSContextRef c, JSObjectRef f, JSObjectRef self,
                                 size_t count, const JSValueRef args[], JSValueRef *ex)
{
    (void)c;
    (void)f;
    (void)self;
    (void)args;
    if (count)
        *ex = foreign_value;
    return foreign_value;
}

// Native dispatch assumes valid pointers, groups, and callback outputs.
static void invalid(JSObjectRef missing)
{
    JSGlobalContextRef other = JSGlobalContextCreate(NULL);
    foreign_value = JSObjectMake(other, NULL, NULL);
    JSValueRef sentinel = JSValueMakeNull(b), ex = sentinel;
    assert(!JSObjectMakeFunctionWithCallback(NULL, NULL, invoke));
    assert(!JSObjectIsFunction(other, outer) && !JSObjectIsFunction(NULL, outer));
    assert(!JSObjectCallAsFunction(other, outer, NULL, 0, NULL, &ex) && ex == sentinel);
    assert(!JSObjectCallAsFunction(b, (JSObjectRef)sentinel, NULL, 0, NULL, &ex) && ex == sentinel);
    assert(!JSObjectCallAsFunction(b, missing, NULL, 0, NULL, &ex) && JSValueIsObject(b, ex));
    assert(!JSObjectCallAsFunction(b, outer, (JSObjectRef)foreign_value, 0, NULL, NULL));
    assert(!JSObjectCallAsFunction(b, outer, (JSObjectRef)sentinel, 0, NULL, NULL));
    assert(!JSObjectCallAsFunction(b, outer, NULL, 1, &foreign_value, NULL));
    assert(!JSObjectCallAsFunction(b, outer, NULL, 1, NULL, NULL));
    assert(!JSObjectCallAsFunction(b, outer, NULL, (size_t)-1, NULL, NULL));
    JSObjectRef bad = JSObjectMakeFunctionWithCallback(a, NULL, invalid_result);
    for (size_t n = 0; n <= 1; ++n) {
        ex = sentinel;
        assert(!JSObjectCallAsFunction(b, bad, NULL, n, &sentinel, &ex));
        assert(ex != foreign_value && JSValueIsObject(b, ex));
    }
    JSGlobalContextRelease(other);
    assert(!calls);
}
#endif

int main(void)
{
    JSContextGroupRef group = JSContextGroupCreate();
    a = JSGlobalContextCreateInGroup(group, NULL);
    b = JSGlobalContextCreateInGroup(group, NULL);
    JSContextGroupRelease(group);
    ga = JSContextGetGlobalObject(a);
    gb = JSContextGetGlobalObject(b);
    JSStringRef name = JSStringCreateWithUTF8CString("caf\xc3\xa9");
    outer = JSObjectMakeFunctionWithCallback(a, name, invoke);
    JSStringRelease(name);
    JSValueProtect(b, outer);
    inner = JSObjectMakeFunctionWithCallback(b, NULL, echo);
    JSValueProtect(b, inner);
    throwing = JSObjectMakeFunctionWithCallback(b, NULL, fail);
    JSValueProtect(a, throwing);
    metadata();
    direct();
    JSObjectRef plain = JSObjectMake(b, NULL, NULL);
    JSValueProtect(b, plain);
    JSObjectSetPrototype(b, plain, outer);
    JSValueRef sentinel = JSValueMakeNull(b), ex = sentinel;
    assert(!JSObjectIsFunction(b, plain) && !JSObjectIsFunction(b, NULL));
    assert(!JSObjectCallAsFunction(b, plain, NULL, 0, NULL, &ex) && ex == sentinel);
    assert(!JSObjectCallAsFunction(b, NULL, NULL, 0, NULL, &ex) && ex == sentinel);
    JSObjectRef missing = JSObjectMakeFunctionWithCallback(a, NULL, NULL);
    assert(missing && JSObjectIsFunction(b, missing));
#ifdef RUST_SUBSET
    invalid(missing);
#endif
    printf("noncallable %d %u\n", ex == sentinel, calls);

    expected_this = gb;
    JSValueRef result = JSObjectCallAsFunction(b, outer, NULL, 0, NULL, &ex);
    assert(result && JSValueIsUndefined(b, result) && ex == sentinel);
    printf("default %u %d\n", calls, result == JSValueMakeUndefined(b));
    expected_this = plain;
    original[0] = original[1] = JSObjectMake(b, NULL, NULL);
    original[2] = NULL;
    original[3] = JSValueMakeUndefined(a);
    JSValueProtect(b, original[1]);
    result = JSObjectCallAsFunction(b, outer, plain, 4, original, &ex);
    assert(ex == sentinel && result == original[1] && get(b, outer, "seen") == plain);
    printf("nested %u %u %d\n", calls, inner_calls, result == original[1]);
    assert(!JSObjectCallAsFunction(b, outer, plain, 1, &result, &ex) && ex == result);
    assert(!JSObjectCallAsFunction(b, outer, plain, 1, &result, NULL));
    printf("nested throws %u %u\n", calls, throws);
    JSValueUnprotect(b, original[1]);
    JSValueRef number = JSValueMakeNumber(b, 31);
    assert(!JSObjectCallAsFunction(a, throwing, NULL, 1, &number, &ex) && ex == number);
    assert(!JSObjectCallAsFunction(a, throwing, NULL, 1, &sentinel, &ex) && ex == sentinel);
    printf("primitive throws %u\n", throws);

    JSGlobalContextRelease(a);
    expected_this = gb;
    result = JSObjectCallAsFunction(b, outer, NULL, 0, NULL, &ex);
    assert(result && JSValueIsUndefined(b, result) && ex == sentinel);
    assert(retained && retained == JSObjectGetGlobalContext(outer));
    JSValueUnprotect(b, plain);
    JSValueUnprotect(b, inner);
    JSValueUnprotect(b, throwing);
    JSGlobalContextRelease(b);
    assert(JSObjectIsFunction(retained, outer));
    printf("retained %u %d\n", calls, JSContextGetGlobalObject(retained) == ga);
    JSValueUnprotect(retained, outer);
    JSGlobalContextRelease(retained);
    return ferror(stdout) ? 1 : 0;
}
