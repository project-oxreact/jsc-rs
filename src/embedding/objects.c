// SPDX-License-Identifier: BSD-3-Clause
// Run against both libraries using the public WebKit headers.
#include <JavaScriptCore/JavaScript.h>
#include <assert.h>
#include <math.h>
#include <stdint.h>
#include <stdio.h>

static JSValueRef evaluate(JSContextRef ctx, const char *source, bool throws)
{
    JSStringRef script = JSStringCreateWithUTF8CString(source);
    JSValueRef ex = NULL;
    JSValueRef value = JSEvaluateScript(ctx, script, NULL, NULL, 1, &ex);
    JSStringRelease(script);
    assert(throws ? !value && ex : value && !ex);
    return throws ? ex : value;
}

static JSObjectRef object(JSContextRef ctx, JSValueRef value)
{
    JSValueRef sentinel = JSValueMakeNull(ctx);
    JSValueRef ex = sentinel;
    JSObjectRef obj = JSValueToObject(ctx, value, &ex);
    assert(obj && obj == value && ex == sentinel);
    assert(JSValueIsObject(ctx, value) && JSValueToBoolean(ctx, value));
    return obj;
}

static JSValueRef get(JSContextRef ctx, JSObjectRef obj, const char *key, bool present)
{
    JSStringRef name = JSStringCreateWithUTF8CString(key);
    JSValueRef ex = obj;
    assert(JSObjectHasProperty(ctx, obj, name) == present);
    JSValueRef value = JSObjectGetProperty(ctx, obj, name, &ex);
    JSStringRelease(name);
    assert(value && ex == obj);
    if (!present)
        assert(JSValueIsUndefined(ctx, value));
    return value;
}

static JSValueRef at(JSContextRef ctx, JSObjectRef obj, unsigned index, bool present)
{
    JSValueRef ex = obj;
    JSValueRef value = JSObjectGetPropertyAtIndex(ctx, obj, index, &ex);
    assert(value && ex == obj);
    char key[16];
    snprintf(key, sizeof key, "%u", index);
    assert(JSValueIsStrictEqual(ctx, value, get(ctx, obj, key, present)));
    return value;
}

static void graph(JSGlobalContextRef ctx, bool throws)
{
    const char *script = throws
        ? "{let a={x:42}, b=[a,,undefined,null,a]; a.b=b; a.self=a; b[7]=b; throw b;}"
        : "{let a={x:42}, b=[a,,undefined,null,a]; a.b=b; a.self=a; b[7]=b; b;}";
    JSValueRef root = evaluate(ctx, script, throws);
    JSValueProtect(ctx, root);
    JSObjectRef array = object(ctx, root);
    assert(JSValueIsArray(ctx, array));
    JSObjectRef a = object(ctx, at(ctx, array, 0, true));
    assert(!JSValueIsArray(ctx, a));
    assert(JSValueIsUndefined(ctx, at(ctx, array, 1, false)));
    assert(JSValueIsUndefined(ctx, at(ctx, array, 2, true)));
    assert(JSValueIsNull(ctx, at(ctx, array, 3, true)));
    assert(JSValueIsStrictEqual(ctx, a, at(ctx, array, 4, true)));
    assert(JSValueIsEqual(ctx, a, get(ctx, a, "self", true), NULL));
    assert(at(ctx, array, 7, true) == root && get(ctx, a, "b", true) == root);
    assert(JSValueIsUndefined(ctx, at(ctx, array, 8, false)));
    assert(!JSValueIsStrictEqual(ctx, a, array));
    JSValueRef other = evaluate(ctx, "({x:42})", false);
    assert(!JSValueIsEqual(ctx, a, other, NULL));
    assert(!JSValueIsStrictEqual(ctx, a, other));
    printf("objects graph %d %.0f %.0f\n", throws,
        JSValueToNumber(ctx, get(ctx, array, "length", true), NULL),
        JSValueToNumber(ctx, get(ctx, a, "x", true), NULL));
    JSValueUnprotect(ctx, root);
}

static void keys(JSGlobalContextRef ctx)
{
    JSObjectRef obj = object(ctx, evaluate(ctx,
        "throw {['\\ud800\\0x']:'\\udfff\\0', '':true, '01':false, 1:-0, length:3}", true));
    assert(!JSValueIsArray(ctx, obj));
    assert(JSValueToBoolean(ctx, get(ctx, obj, "", true)));
    assert(!JSValueToBoolean(ctx, get(ctx, obj, "01", true)));
    assert(signbit(JSValueToNumber(ctx, at(ctx, obj, 1, true), NULL)));
    const JSChar units[] = { 0xd800, 0, 'x' };
    JSStringRef key = JSStringCreateWithCharacters(units, 3);
    assert(JSObjectHasProperty(ctx, obj, key));
    JSValueRef value = JSObjectGetProperty(ctx, obj, key, NULL);
    JSStringRelease(key);
    assert(JSValueIsString(ctx, value));
    JSStringRef text = JSValueToStringCopy(ctx, value, NULL);
    assert(text && JSStringGetLength(text) == 2);
    const JSChar *p = JSStringGetCharactersPtr(text);
    printf("objects keys %04x %04x\n", (unsigned)p[0], (unsigned)p[1]);
    JSStringRelease(text);
}

static void sparse(JSGlobalContextRef ctx)
{
    JSObjectRef array = object(ctx, evaluate(ctx,
        "{let a=[]; a[4294967294]=25; a[4294967295]=30; a;}", false));
    assert(JSValueIsArray(ctx, array));
    assert(JSValueIsUndefined(ctx, at(ctx, array, 0, false)));
    printf("objects sparse %.0f %.0f %.0f\n",
        JSValueToNumber(ctx, get(ctx, array, "length", true), NULL),
        JSValueToNumber(ctx, at(ctx, array, UINT32_MAX - 1, true), NULL),
        JSValueToNumber(ctx, at(ctx, array, UINT32_MAX, true), NULL));
}

static void wrappers(JSGlobalContextRef ctx)
{
    JSValueRef nullish[] = { JSValueMakeUndefined(ctx), JSValueMakeNull(ctx) };
    for (unsigned i = 0; i < 2; ++i) {
        JSValueRef ex = NULL;
        assert(!JSValueToObject(ctx, nullish[i], &ex) && ex && JSValueIsObject(ctx, ex));
        assert(!JSValueToObject(ctx, nullish[i], NULL));
    }
    JSValueRef string = evaluate(ctx, "'\\ud800\\0x'", false);
    JSValueRef values[] = { JSValueMakeBoolean(ctx, false), JSValueMakeNumber(ctx, 3.5),
        JSValueMakeSymbol(ctx, NULL), string };
    for (unsigned i = 0; i < 4; ++i) {
        JSValueRef ex = NULL;
        JSValueRef v = values[i];
        JSObjectRef box = JSValueToObject(ctx, v, &ex);
        assert(box && !ex && object(ctx, box) == box);
        assert(!JSValueIsArray(ctx, v) && !JSValueIsArray(ctx, box));
        assert(JSValueIsEqual(ctx, v, box, &ex) && !ex);
        assert(!JSValueIsStrictEqual(ctx, box, v));
        assert(!JSValueIsStrictEqual(ctx, box, JSValueToObject(ctx, v, NULL)));
    }
    JSObjectRef box = JSValueToObject(ctx, string, NULL);
    JSStringRef first = JSValueToStringCopy(ctx, at(ctx, box, 0, true), NULL);
    assert(first && JSStringGetLength(first) == 1);
    assert(JSValueIsUndefined(ctx, at(ctx, box, 3, false)));
    printf("objects wrappers %.0f %04x\n",
        JSValueToNumber(ctx, get(ctx, box, "length", true), NULL),
        (unsigned)JSStringGetCharactersPtr(first)[0]);
    JSStringRelease(first);
}

static void exception_fields(JSGlobalContextRef ctx)
{
    JSValueRef error = evaluate(ctx, "throw new TypeError('bad')", true);
    JSObjectRef obj = object(ctx, error);
    assert(!JSValueIsArray(ctx, obj));
    JSStringRef name = JSValueToStringCopy(ctx, get(ctx, obj, "name", true), NULL);
    JSStringRef message = JSValueToStringCopy(ctx, get(ctx, obj, "message", true), NULL);
    assert(name && message);
    assert(JSStringIsEqualToUTF8CString(name, "TypeError"));
    assert(JSStringIsEqualToUTF8CString(message, "bad"));
    printf("objects error %zu %zu\n", JSStringGetLength(name), JSStringGetLength(message));
    JSStringRelease(name);
    JSStringRelease(message);
}

void compare_objects(void)
{
    JSGlobalContextRef ctx = JSGlobalContextCreate(NULL);
    graph(ctx, false);
    graph(ctx, true);
    keys(ctx);
    sparse(ctx);
    wrappers(ctx);
    exception_fields(ctx);
    JSGlobalContextRelease(ctx);
}
