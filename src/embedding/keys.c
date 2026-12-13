// SPDX-License-Identifier: BSD-3-Clause
// Compile the same client against the pinned headers for both libraries.
#include <JavaScriptCore/JavaScript.h>
#include <JavaScriptCore/JSTypedArray.h>
#include <assert.h>
#include <math.h>
#include <stdint.h>
#include <stdio.h>

static JSValueRef text(JSContextRef ctx, const char *s)
{
    JSStringRef name = JSStringCreateWithUTF8CString(s);
    JSValueRef key = JSValueMakeString(ctx, name);
    JSStringRelease(name);
    return key;
}

static JSValueRef read_key(JSContextRef ctx, JSObjectRef object, JSValueRef key, bool present)
{
    JSValueRef ex = object;
    assert(JSObjectHasPropertyForKey(ctx, object, key, &ex) == present && ex == object);
    JSValueRef v = JSObjectGetPropertyForKey(ctx, object, key, &ex);
    assert(v && ex == object);
    assert(present || JSValueIsUndefined(ctx, v));
    return v;
}

static void alias(JSContextRef ctx, JSObjectRef object, JSValueRef key, JSStringRef name)
{
    JSValueRef ex = object;
    JSValueRef n = JSValueMakeNumber(ctx, 37);
    read_key(ctx, object, key, false);
    JSObjectSetPropertyForKey(ctx, object, key, n, 0, &ex);
    assert(ex == object && JSObjectHasProperty(ctx, object, name));
    JSValueRef v = JSObjectGetProperty(ctx, object, name, &ex);
    assert(ex == object && JSValueIsStrictEqual(ctx, v, n));
    JSObjectSetProperty(ctx, object, name, JSValueMakeUndefined(ctx), 0, &ex);
    assert(ex == object && JSValueIsUndefined(ctx, read_key(ctx, object, key, true)));
    bool removed = JSObjectDeletePropertyForKey(ctx, object, key, &ex);
    assert(removed && ex == object && !JSObjectHasProperty(ctx, object, name));
    assert(JSObjectDeletePropertyForKey(ctx, object, key, NULL));
    printf("key alias %zu %.0f %d\n", JSStringGetLength(name), JSValueToNumber(ctx, v, NULL), removed);
}

static void aliases(JSContextRef ctx, JSObjectRef object)
{
    JSValueRef nan = JSValueMakeNumber(ctx, NAN);
    JSValueRef big = JSBigIntCreateWithUInt64(ctx, UINT64_MAX, NULL);
    JSValueRef source = text(ctx, "q");
    JSObjectRef bytes = JSObjectMakeTypedArray(ctx, kJSTypedArrayTypeUint8Array, 2, NULL);
    JSValueRef ms = JSValueMakeNumber(ctx, 42);
    JSObjectRef date = JSObjectMakeDate(ctx, 1, &ms, NULL);
    JSObjectSetPropertyForKey(ctx, date, text(ctx, "toString"), ms, 0, NULL);
    struct { JSValueRef key; const char *name; } cases[] = {
        { NULL, "null" }, { JSValueMakeNull(ctx), "null" },
        { JSValueMakeUndefined(ctx), "undefined" }, { JSValueMakeBoolean(ctx, false), "false" },
        { JSValueMakeBoolean(ctx, true), "true" }, { JSValueMakeNumber(ctx, -0.0), "0" },
        { nan, "NaN" }, { JSValueMakeNumber(ctx, -INFINITY), "-Infinity" },
        { JSValueMakeNumber(ctx, 1e-7), "1e-7" }, { JSValueMakeNumber(ctx, 1e21), "1e+21" },
        { JSValueMakeNumber(ctx, -1.25), "-1.25" }, { big, "18446744073709551615" },
        { text(ctx, "01"), "01" }, { text(ctx, ""), "" },
        { JSValueToObject(ctx, big, NULL), "18446744073709551615" },
        { JSValueToObject(ctx, source, NULL), "q" },
        { JSValueToObject(ctx, JSValueMakeNumber(ctx, 4), NULL), "4" },
        { JSObjectMakeDate(ctx, 1, &nan, NULL), "Invalid Date" },
        { date, "42" }, // Non-callable toString falls back to valueOf.
        { JSObjectMakeRegExp(ctx, 1, &source, NULL), "/q/" },
        { bytes, "0,0" },
        { JSObjectGetTypedArrayBuffer(ctx, bytes, NULL), "[object ArrayBuffer]" },
    };
    for (size_t i = 0; i < sizeof cases / sizeof *cases; ++i) {
        assert(!i || cases[i].key);
        JSStringRef name = JSStringCreateWithUTF8CString(cases[i].name);
        alias(ctx, object, cases[i].key, name);
        JSStringRelease(name);
    }
    const JSChar units[] = { 'q', 0, 0xd800, 'x', 0xdfff };
    JSStringRef raw = JSStringCreateWithCharacters(units, sizeof units / sizeof *units);
    alias(ctx, object, JSValueMakeString(ctx, raw), raw);
    JSStringRelease(raw);
}

static void failed_key(JSContextRef ctx, JSObjectRef object, JSValueRef key)
{
    JSValueRef ex = NULL;
    assert(!JSObjectHasPropertyForKey(ctx, object, key, &ex) && ex && JSValueIsObject(ctx, ex));
    ex = JSValueMakeNull(ctx);
    assert(!JSObjectGetPropertyForKey(ctx, object, key, &ex) && ex && JSValueIsObject(ctx, ex));
    ex = NULL;
    JSObjectSetPropertyForKey(ctx, object, key, object, 0, &ex);
    assert(ex && JSValueIsObject(ctx, ex));
    ex = NULL;
    assert(!JSObjectDeletePropertyForKey(ctx, object, key, &ex) && ex && JSValueIsObject(ctx, ex));
    assert(!JSObjectHasPropertyForKey(ctx, object, key, NULL));
    assert(!JSObjectGetPropertyForKey(ctx, object, key, NULL));
    JSObjectSetPropertyForKey(ctx, object, key, object, 0, NULL);
    assert(!JSObjectDeletePropertyForKey(ctx, object, key, NULL));
}

static void indices(JSContextRef ctx)
{
    JSObjectRef a = JSObjectMakeArray(ctx, 0, NULL, NULL);
    JSValueRef two = JSValueMakeNumber(ctx, 2);
    JSValueRef length = text(ctx, "length");
    JSValueRef ex = a;
    JSObjectSetPropertyForKey(ctx, a, two, a, 0, &ex);
    assert(ex == a && JSObjectGetPropertyAtIndex(ctx, a, 2, NULL) == a);
    assert(read_key(ctx, a, JSBigIntCreateWithInt64(ctx, 2, NULL), true) == a);
    JSObjectSetPropertyForKey(ctx, a, length, JSValueMakeNumber(ctx, 0.5), 0, &ex);
    assert(ex && ex != a && JSValueIsObject(ctx, ex));
    double size = JSValueToNumber(ctx, read_key(ctx, a, length, true), NULL);
    assert(size == 3 && !JSObjectDeletePropertyForKey(ctx, a, length, NULL));
    JSObjectSetPropertyForKey(ctx, a, length, two, 0, NULL);
    read_key(ctx, a, two, false);

    JSObjectRef bytes = JSObjectMakeTypedArray(ctx, kJSTypedArrayTypeUint8Array, 1, NULL);
    JSValueRef zero = JSValueMakeNumber(ctx, -0.0);
    JSObjectSetPropertyForKey(ctx, bytes, zero, two, 0, NULL);
    read_key(ctx, bytes, text(ctx, "-0"), false);
    ex = a;
    assert(!JSObjectDeletePropertyForKey(ctx, bytes, zero, &ex) && ex == a);
    JSObjectSetPropertyForKey(ctx, bytes, zero, JSValueMakeSymbol(ctx, NULL), 0, &ex);
    assert(ex && ex != a && JSValueIsObject(ctx, ex));
    double byte = JSValueToNumber(ctx, read_key(ctx, bytes, zero, true), NULL);
    assert(byte == 2);
    printf("key indices %.0f %.0f\n", size, byte);
}

static void symbols(JSGlobalContextRef ctx)
{
    JSGlobalContextRef peer = JSGlobalContextCreateInGroup(JSContextGetGroup(ctx), NULL);
    JSObjectRef parent = JSObjectMake(peer, NULL, NULL);
    JSObjectRef child = JSObjectMake(ctx, NULL, NULL);
    JSObjectSetPrototype(ctx, child, parent);
    JSStringRef label = JSStringCreateWithUTF8CString("x");
    JSValueRef x = JSValueMakeSymbol(peer, label);
    JSValueRef y = JSValueMakeSymbol(ctx, label);
    JSStringRelease(label);
    JSValueProtect(ctx, x);
    JSValueProtect(ctx, child);
    JSValueRef boxed = JSValueToObject(peer, x, NULL);
    JSValueRef ex = child;
    JSObjectSetPropertyForKey(peer, parent, boxed, parent, 0, &ex);
    assert(ex == child && read_key(ctx, child, x, true) == parent);
    read_key(ctx, child, y, false);
    read_key(ctx, child, text(ctx, "x"), false);
    read_key(ctx, child, text(ctx, "Symbol(x)"), false);
    JSObjectSetPropertyForKey(ctx, child, x, child, kJSPropertyAttributeDontDelete, &ex);
    assert(ex == child && read_key(peer, child, boxed, true) == child);
    assert(JSObjectDeletePropertyForKey(peer, child, boxed, &ex) && ex == child);
    JSGlobalContextRelease(peer);
    assert(read_key(ctx, child, x, true) == parent);
    JSObjectSetPropertyForKey(ctx, child, y, child,
        kJSPropertyAttributeReadOnly | kJSPropertyAttributeDontDelete, &ex);
    JSObjectSetPropertyForKey(ctx, child, y, parent, 0, &ex);
    assert(ex == child && read_key(ctx, child, y, true) == child);
    assert(!JSObjectDeletePropertyForKey(ctx, child, y, &ex) && ex == child);
    JSPropertyNameArrayRef names = JSObjectCopyPropertyNames(ctx, child);
    assert(names && !JSPropertyNameArrayGetCount(names));
    JSPropertyNameArrayRelease(names);
    JSStringRef json = JSValueCreateJSONString(ctx, child, 0, NULL);
    assert(json && JSStringIsEqualToUTF8CString(json, "{}"));
    JSStringRelease(json);
    printf("key symbols %d %d\n", read_key(ctx, child, x, true) == parent,
        read_key(ctx, child, y, true) == child);
    JSValueUnprotect(ctx, child);
    JSValueUnprotect(ctx, x);
}

void compare_keys(void)
{
    JSGlobalContextRef ctx = JSGlobalContextCreate(NULL);
    JSObjectRef object = JSObjectMake(ctx, NULL, NULL);
    aliases(ctx, object);
    JSObjectRef bad = JSObjectMake(ctx, NULL, NULL);
    JSObjectSetPrototype(ctx, bad, JSValueMakeNull(ctx));
    failed_key(ctx, object, bad);
    JSPropertyNameArrayRef names = JSObjectCopyPropertyNames(ctx, object);
    assert(names && !JSPropertyNameArrayGetCount(names));
    printf("key failed %zu\n", JSPropertyNameArrayGetCount(names));
    JSPropertyNameArrayRelease(names);
#ifdef RUST_SUBSET
    // General object and array conversion would require running JS methods.
    failed_key(ctx, object, JSObjectMake(ctx, NULL, NULL));
    failed_key(ctx, object, JSObjectMakeArray(ctx, 0, NULL, NULL));
    JSObjectRef view = JSObjectMakeTypedArray(ctx, kJSTypedArrayTypeUint8Array, 1, NULL);
    JSObjectSetPropertyForKey(ctx, view, text(ctx, "join"), object, 0, NULL);
    failed_key(ctx, object, view);
    JSGlobalContextRef other = JSGlobalContextCreate(NULL);
    failed_key(ctx, object, JSValueMakeSymbol(other, NULL));
    failed_key(ctx, object, text(other, "foreign"));
    JSGlobalContextRelease(other);
#endif
    indices(ctx);
    symbols(ctx);
    JSGlobalContextRelease(ctx);
}
