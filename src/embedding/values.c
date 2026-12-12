// SPDX-License-Identifier: BSD-3-Clause
// Shared by the two separately linked C clients.
#include <JavaScriptCore/JavaScript.h>
#include <assert.h>
#include <inttypes.h>
#include <math.h>
#include <stdio.h>
#include <string.h>

static void dump_string(JSStringRef s)
{
    if (!s) {
        printf("-");
        return;
    }
    size_t n = JSStringGetLength(s);
    const JSChar *p = JSStringGetCharactersPtr(s);
    printf("%zu:", n);
    for (size_t i = 0; i < n; ++i)
        printf("%04x", (unsigned)p[i]);
    JSStringRelease(s);
}

static void conversions(JSContextRef ctx, JSValueRef v)
{
    JSValueRef sentinel = JSValueMakeBoolean(ctx, true);
    JSValueRef ex = sentinel;
    printf("type=%u %d%d%d%d%d%d%d%d bool=%d ", (unsigned)JSValueGetType(ctx, v),
        JSValueIsUndefined(ctx, v), JSValueIsNull(ctx, v), JSValueIsBoolean(ctx, v),
        JSValueIsNumber(ctx, v), JSValueIsString(ctx, v), JSValueIsSymbol(ctx, v),
        JSValueIsBigInt(ctx, v), JSValueIsObject(ctx, v), JSValueToBoolean(ctx, v));
    double n = JSValueToNumber(ctx, v, &ex);
    if (isnan(n))
        printf("nan");
    else {
        uint64_t bits;
        memcpy(&bits, &n, sizeof bits);
        printf("%016" PRIx64, bits);
    }
    printf(":%d", ex != sentinel);
    ex = sentinel;
    int32_t i32 = JSValueToInt32(ctx, v, &ex);
    printf(" %" PRId32 ":%d", i32, ex != sentinel);
    ex = sentinel;
    uint32_t u32 = JSValueToUInt32(ctx, v, &ex);
    printf(" %" PRIu32 ":%d", u32, ex != sentinel);
    ex = sentinel;
    int64_t i64 = JSValueToInt64(ctx, v, &ex);
    printf(" %" PRId64 ":%d", i64, ex != sentinel);
    ex = sentinel;
    uint64_t u64 = JSValueToUInt64(ctx, v, &ex);
    printf(" %" PRIu64 ":%d ", u64, ex != sentinel);

    ex = sentinel;
    JSStringRef text = JSValueToStringCopy(ctx, v, &ex);
    if (JSValueIsSymbol(ctx, v))
        assert(!text && ex && ex != sentinel && JSValueIsObject(ctx, ex));
    else
        assert(text && ex == sentinel);
    dump_string(text);
    printf(" json=");
    ex = sentinel;
    JSStringRef json = JSValueCreateJSONString(ctx, v, 4, &ex);
    if (JSValueIsBigInt(ctx, v))
        assert(!json && ex && ex != sentinel && JSValueIsObject(ctx, ex));
    else
        assert(!ex);
    dump_string(json);
    putchar('\n');
}

static JSValueRef string_value(JSContextRef ctx, JSStringRef s)
{
    JSValueRef value = JSValueMakeString(ctx, s);
    JSStringRelease(s);
    return value;
}

static void ownership(void)
{
    JSGlobalContextRef ctx = JSGlobalContextCreate(NULL);
    const JSChar units[] = { 'A', 0, 0xd83d, 0xde00, 0xd800, 'z' };
    JSValueRef value = string_value(ctx, JSStringCreateWithCharacters(units, 6));
    JSValueProtect(ctx, value);
    JSValueProtect(ctx, value);
    JSValueUnprotect(ctx, value);
    JSGlobalContextRef held = JSGlobalContextRetain(ctx);
    JSGlobalContextRelease(ctx);
    assert(JSValueIsString(held, value));
    JSStringRef copy = JSValueToStringCopy(held, value, NULL);
    JSValueUnprotect(held, value);
    JSGlobalContextRelease(held);
    assert(JSStringGetLength(copy) == 6);
    assert(!memcmp(JSStringGetCharactersPtr(copy), units, sizeof units));
    JSStringRelease(copy);
}

#ifdef RUST_SUBSET
static void invalid_handles(JSGlobalContextRef ctx)
{
    JSGlobalContextRef other = JSGlobalContextCreate(NULL);
    JSValueRef foreign = string_value(other, JSStringCreateWithUTF8CString("foreign"));
    JSValueRef ex = NULL;
    assert(!JSValueIsString(ctx, foreign));
    assert(!JSValueIsStrictEqual(ctx, foreign, foreign));
    assert(!JSValueIsEqual(ctx, foreign, foreign, &ex) && ex);
    assert(!JSValueIsUndefined(ctx, foreign));
    assert(!JSValueIsNumber(ctx, (JSValueRef)(uintptr_t)0xc123456789abcdefULL));
    assert(!JSValueIsNull(ctx, (JSValueRef)(uintptr_t)0x1000));
    assert(!JSValueIsBoolean(ctx, (JSValueRef)ctx));
    assert(!JSValueMakeNumber((JSContextRef)foreign, 1));
    JSValueProtect(ctx, foreign);
    JSValueUnprotect(ctx, foreign);
    JSGlobalContextRelease(other);
    assert(!JSValueMakeUndefined(other));
    assert(!JSValueIsString(other, foreign));
    ex = NULL;
    assert(!JSValueToStringCopy(ctx, foreign, &ex) && ex);
    ex = NULL;
    assert(isnan(JSValueToNumber(ctx, foreign, &ex)) && ex);
    ex = NULL;
    assert(!JSValueCreateJSONString(ctx, foreign, 0, &ex) && ex);
}
#endif

static JSValueRef script_value(JSContextRef, const char *);

static void invalid_bigint(JSContextRef ctx, JSStringRef input)
{
    JSValueRef ex = NULL;
    assert(!JSBigIntCreateWithString(ctx, input, &ex) && ex && JSValueIsObject(ctx, ex));
    assert(!JSBigIntCreateWithString(ctx, input, NULL));
    JSStringRelease(input);
}

static void bigint_errors(JSContextRef ctx)
{
    const char *bad[] = { "+", "-", "0x", "-0x1", "+0B10", "0o8", "0b2", "1n", "1.0", "1e2", "1_0", "1 2", "NaN", "Infinity" };
    for (size_t i = 0; i < sizeof bad / sizeof *bad; ++i)
        invalid_bigint(ctx, JSStringCreateWithUTF8CString(bad[i]));
    const JSChar nul[] = { '1', 0, '2' };
    const JSChar surrogate[] = { '1', 0xd800 };
    invalid_bigint(ctx, JSStringCreateWithCharacters(nul, 3));
    invalid_bigint(ctx, JSStringCreateWithCharacters(surrogate, 2));

    const double fractional[] = { 0.5, -1.25, 0x1p-1074, 0x1.fffffffffffffp51, NAN, INFINITY, -INFINITY };
    for (size_t i = 0; i < sizeof fractional / sizeof *fractional; ++i) {
        JSValueRef ex = NULL;
        assert(!JSBigIntCreateWithDouble(ctx, fractional[i], &ex) && ex && JSValueIsObject(ctx, ex));
        assert(!JSBigIntCreateWithDouble(ctx, fractional[i], NULL));
    }
}

static void bigint_snapshot(void)
{
    JSGlobalContextRef ctx = JSGlobalContextCreate(NULL);
    JSGlobalContextRef peer = JSGlobalContextCreateInGroup(JSContextGetGroup(ctx), NULL);
    JSObjectRef root = JSValueToObject(ctx, script_value(ctx,
        "{let n = (1n << 128n) + 9007199254740993n; [n, {x: n}, -n];}"), NULL);
    assert(root);
    JSValueProtect(ctx, root);
    JSValueRef big = JSObjectGetPropertyAtIndex(ctx, root, 0, NULL);
    assert(big && JSValueIsBigInt(ctx, big));
    JSValueProtect(ctx, big);
    JSGlobalContextRelease(ctx);
    JSObjectRef child = JSValueToObject(peer, JSObjectGetPropertyAtIndex(peer, root, 1, NULL), NULL);
    JSStringRef key = JSStringCreateWithUTF8CString("x");
    assert(JSValueIsStrictEqual(peer, big, JSObjectGetProperty(peer, child, key, NULL)));
    JSStringRelease(key);
    JSValueRef negative = JSObjectGetPropertyAtIndex(peer, root, 2, NULL);
    assert(JSValueToInt64(peer, negative, NULL) == -INT64_C(9007199254740993));
    assert(JSValueToUInt32(peer, negative, NULL) == UINT32_MAX);
    JSObjectRef boxed = JSValueToObject(peer, big, NULL);
    assert(boxed && JSValueIsObject(peer, boxed) && !JSValueIsBigInt(peer, boxed));
    assert(JSValueIsEqual(peer, boxed, big, NULL) && !JSValueIsStrictEqual(peer, boxed, big));
    assert(JSValueToUInt64(peer, boxed, NULL) == UINT64_C(9007199254740993));
    assert(JSValueToNumber(peer, boxed, NULL) == 0x1p128);
    const JSValueRef rejects[] = { root, child, boxed, big };
    for (size_t i = 0; i < sizeof rejects / sizeof *rejects; ++i) {
        JSValueRef ex = NULL;
        assert(!JSValueCreateJSONString(peer, rejects[i], 0, &ex) && ex && JSValueIsObject(peer, ex));
        assert(!JSValueCreateJSONString(peer, rejects[i], 0, NULL));
    }
    JSValueRef one = JSBigIntCreateWithInt64(peer, 1, NULL);
    JSValueRef ex = NULL;
    assert(!JSObjectMakeDate(peer, 1, &one, &ex) && ex);
    key = JSStringCreateWithUTF8CString("length");
    ex = NULL;
    JSObjectSetProperty(peer, root, key, one, 0, &ex);
    assert(ex && JSValueToUInt32(peer, JSObjectGetProperty(peer, root, key, NULL), NULL) == 3);
    JSStringRelease(key);
#ifdef RUST_SUBSET
    JSGlobalContextRef foreign = JSGlobalContextCreate(NULL);
    ex = NULL;
    assert(!JSValueIsBigInt(foreign, big) && !JSValueToUInt64(foreign, big, &ex) && ex);
    ex = NULL;
    assert(!JSBigIntCreateWithString(foreign, NULL, &ex) && ex);
    JSGlobalContextRelease(foreign);
#endif
    JSValueUnprotect(peer, root);
    JSStringRef text = JSValueToStringCopy(peer, big, NULL);
    JSValueUnprotect(peer, big);
    JSGlobalContextRelease(peer);
    assert(text && JSStringIsEqualToUTF8CString(text, "340282366920938463463383614631022952449"));
    JSStringRelease(text);
}

void compare_values(JSGlobalContextRef ctx)
{
    ownership();
    bigint_errors(ctx);
    bigint_snapshot();
#ifdef RUST_SUBSET
    invalid_handles(ctx);
#endif
    JSValueRef values[128];
    size_t count = 0;
#define ADD(value) do { \
    assert(count < sizeof values / sizeof *values); \
    JSValueRef v = (value); \
    assert(v); \
    JSValueProtect(ctx, v); \
    values[count++] = v; \
} while (0)
    ADD(JSValueMakeUndefined(ctx));
    ADD(JSValueMakeNull(ctx));
    ADD(JSValueMakeBoolean(ctx, false));
    ADD(JSValueMakeBoolean(ctx, true));
    const double numbers[] = {
        0, -0.0, 1, -1, NAN, INFINITY, -INFINITY, 0.1, 1e-7, 1e-6, 1e20, 1e21,
        -123.75, 2147483648., 4294967297., 9007199254740992., 0x1p63, 0x1p64,
        0x1.fffffffffffffp1023, 0x1p-1074
    };
    for (size_t i = 0; i < sizeof numbers / sizeof *numbers; ++i)
        ADD(JSValueMakeNumber(ctx, numbers[i]));
    ADD(JSValueMakeString(ctx, NULL));
    const char *strings[] = {
        "", " ", "0", "-0", "1", "01", "1.0", "0x1", "0b11", "-123.75", "1e21",
        "true", "null", "undefined", "NaN", "Infinity", "a", "a", "A", "x\n\"",
        "\xef\xbb\xbf" "1", "\xf0\x9f\x98\x80", "\xc3\xa9", "e\xcc\x81", "\xff"
    };
    for (size_t i = 0; i < sizeof strings / sizeof *strings; ++i)
        ADD(string_value(ctx, JSStringCreateWithUTF8CString(strings[i])));
    const JSChar embedded[] = { '1', 0, '2', 0xd800, 'x', 0xdfff };
    ADD(string_value(ctx, JSStringCreateWithCharacters(embedded, 6)));
    ADD(string_value(ctx, JSStringCreateWithCharacters(embedded, 6)));
    JSStringRef description = JSStringCreateWithUTF8CString("same");
    ADD(JSValueMakeSymbol(ctx, description));
    ADD(JSValueMakeSymbol(ctx, description));
    JSStringRelease(description);
    ADD(JSValueMakeSymbol(ctx, NULL));

    const char *json[] = { "null", "true", "false", "-0", "1.25", "\"a\"", "\"\\ud800\"", "1x", "NaN", "" };
    for (size_t i = 0; i < sizeof json / sizeof *json; ++i) {
        JSStringRef text = JSStringCreateWithUTF8CString(json[i]);
        JSValueRef parsed = JSValueMakeFromJSONString(ctx, text);
        JSStringRelease(text);
        if (parsed)
            ADD(parsed);
        else
            printf("invalid json %zu\n", i);
    }
    JSValueRef sentinel = values[0];
    JSValueRef ex = sentinel;
    size_t start = count;
    const int64_t signed_ints[] = { 0, -1, 1, INT32_MIN, INT32_MAX, INT64_MIN, INT64_MAX };
    for (size_t i = 0; i < sizeof signed_ints / sizeof *signed_ints; ++i)
        ADD(JSBigIntCreateWithInt64(ctx, signed_ints[i], &ex));
    const uint64_t unsigned_ints[] = { UINT32_MAX, UINT64_C(4294967296), UINT64_C(9007199254740993), UINT64_C(1) << 63, UINT64_MAX };
    for (size_t i = 0; i < sizeof unsigned_ints / sizeof *unsigned_ints; ++i)
        ADD(JSBigIntCreateWithUInt64(ctx, unsigned_ints[i], &ex));
    const double integral[] = { -0., 1., -1., 0x1p52, 0x1p53, 0x1.0000000000001p64, -0x1p100, 0x1.fffffffffffffp1023 };
    for (size_t i = 0; i < sizeof integral / sizeof *integral; ++i)
        ADD(JSBigIntCreateWithDouble(ctx, integral[i], &ex));
    const char *integers[] = {
        "", " \t", "\xef\xbb\xbf+001\xe2\x80\xa8", "-0", "0b11", "0O77", "0xFF",
        "-9223372036854775809", "18446744073709551615", "18446744073709551617",
        "9007199254740993", "9007199254740995", "-9007199254740995", "0x10000000080000000"
    };
    for (size_t i = 0; i < sizeof integers / sizeof *integers; ++i) {
        JSStringRef text = JSStringCreateWithUTF8CString(integers[i]);
        ADD(JSBigIntCreateWithString(ctx, text, &ex));
        JSStringRelease(text);
    }
    ADD(script_value(ctx, "9007199254740993n"));
    ADD(script_value(ctx, "-((1n << 200n) + 3n)"));
    ADD(script_value(ctx, "1n << 1024n"));
    assert(ex == sentinel);
    for (size_t i = start; i < count; ++i)
        assert(JSValueIsBigInt(ctx, values[i]) && JSValueGetType(ctx, values[i]) == kJSTypeBigInt);
#undef ADD

    for (size_t i = 0; i < count; ++i) {
        conversions(ctx, values[i]);
        for (size_t j = 0; j < count; ++j) {
            JSValueRef ex = values[0];
            bool loose = JSValueIsEqual(ctx, values[i], values[j], &ex);
            assert(ex == values[0]);
            bool strict = JSValueIsStrictEqual(ctx, values[i], values[j]);
            putchar('0' + loose + 2 * strict);
        }
        putchar('\n');
    }
    for (size_t i = 0; i < count; ++i)
        JSValueUnprotect(ctx, values[i]);
}

static JSValueRef parse_json(JSContextRef ctx, const char *text)
{
    JSStringRef input = JSStringCreateWithUTF8CString(text);
    JSValueRef value = JSValueMakeFromJSONString(ctx, input);
    JSStringRelease(input);
    return value;
}

static JSValueRef script_value(JSContextRef ctx, const char *text)
{
    JSStringRef input = JSStringCreateWithUTF8CString(text);
    JSValueRef ex = NULL;
    JSValueRef value = JSEvaluateScript(ctx, input, NULL, NULL, 1, &ex);
    JSStringRelease(input);
    assert(value && !ex);
    return value;
}

static void check_json(JSContextRef ctx, JSValueRef value)
{
    assert(value && JSValueIsObject(ctx, value));
    JSValueProtect(ctx, value);
    const unsigned indent[] = { 0, 2, 10, UINT32_MAX };
    for (size_t i = 0; i < sizeof indent / sizeof *indent; ++i) {
        JSValueRef ex = value;
        JSStringRef text = JSValueCreateJSONString(ctx, value, indent[i], &ex);
        assert(text && !ex);
        JSValueRef again = JSValueMakeFromJSONString(ctx, text);
        assert(again && JSValueIsArray(ctx, again) == JSValueIsArray(ctx, value));
        JSStringRef copy = JSValueCreateJSONString(ctx, again, indent[i], NULL);
        assert(copy && JSStringIsEqual(text, copy));
        JSStringRelease(copy);
        printf("json %u %d ", indent[i], JSValueIsArray(ctx, value));
        dump_string(text);
        putchar('\n');
    }
    JSValueUnprotect(ctx, value);
}

static void check_cycle(JSContextRef ctx, const char *script)
{
    JSValueRef value = script_value(ctx, script);
    JSValueRef ex = value;
    assert(!JSValueCreateJSONString(ctx, value, 2, &ex));
    assert(ex && ex != value && JSValueIsObject(ctx, ex));
    assert(!JSValueCreateJSONString(ctx, value, 0, NULL));
}

void compare_json(void)
{
    JSGlobalContextRef ctx = JSGlobalContextCreate(NULL);
    const char *valid[] = {
        "{}", " [] ",
        "{\"z\":0,\"2\":4,\"1\":1,\"a\":5,\"z\":3,\"01\":7}",
        "{\"__proto__\":{\"x\":true},\"toJSON\":42,\"constructor\":null}",
        "[null,true,false,-0,1e400,5e-324,9007199254740993]",
        "[{\"a\":[{},[],[1,2]]},{}]",
        "{\"\\ud800\\u0000\":\"\\udfff\\t\\n\",\"\":\"\\ud83d\\ude00\"}",
        "{\"4294967295\":1,\"4294967294\":2,\"0\":3,\"-0\":4}"
    };
    for (size_t i = 0; i < sizeof valid / sizeof *valid; ++i)
        check_json(ctx, parse_json(ctx, valid[i]));
    const JSChar raw[] = { '{', '"', 0xd800, '"', ':', '"', 0xdc00, '"', '}' };
    JSStringRef input = JSStringCreateWithCharacters(raw, sizeof raw / sizeof *raw);
    JSValueRef parsed = JSValueMakeFromJSONString(ctx, input);
    JSStringRelease(input);
    check_json(ctx, parsed);

    JSValueRef primitives[] = { JSValueMakeBoolean(ctx, false), JSValueMakeNumber(ctx, -0.0),
        parse_json(ctx, "\"\\ud800\""), JSValueMakeSymbol(ctx, NULL) };
    for (size_t i = 0; i < sizeof primitives / sizeof *primitives; ++i)
        check_json(ctx, JSValueToObject(ctx, primitives[i], NULL));

    const char *malformed[] = { "[1,]", "{\"key\":}", "[", "{\"x\":0}x", "{x:1}", "[01]" };
    for (size_t i = 0; i < sizeof malformed / sizeof *malformed; ++i)
        assert(!parse_json(ctx, malformed[i]));

    const char *scripts[] = {
        "({omit:undefined, a:[,undefined,null,NaN,Infinity,-0], b:undefined})",
        "({a:undefined,b:undefined})",
        "{let a={b:2,a:1}; [a,{ref:a},a];}",
        "{let a=[]; a[7]='s'; a.extra=a; a.length=10; a;}",
        "{let a={z:1,y:2,8:3,0:4}; delete a.z; a.z=5; a;}",
        "({['\\ud800\\0']:'\\udfff', nested:['\\0','\\u{1f600}']})",
        "[,,false,,0,,'',,]",
        "({length:1,'1':true, toJSON:'data'})"
    };
    for (size_t i = 0; i < sizeof scripts / sizeof *scripts; ++i)
        check_json(ctx, script_value(ctx, scripts[i]));
    check_cycle(ctx, "{let a={}; a.self=a; a;}");
    check_cycle(ctx, "{let a=[]; a[0]=a; a;}");
    check_cycle(ctx, "{let a={}; let b=[a]; a.b=b; b;}");
#ifdef RUST_SUBSET
    // Do not request multi-gigabyte strings from the native reference.
    JSValueRef huge = script_value(ctx, "{let a=[]; a[4294967294]=1; a;}");
    JSValueRef failure = NULL;
    assert(!JSValueCreateJSONString(ctx, huge, 0, &failure) && failure);
#endif

    JSValueRef root = parse_json(ctx, "{\"a\":[-0,{\"x\":1}]}");
    assert(root);
    JSValueProtect(ctx, root);
    JSStringRef key = JSStringCreateWithUTF8CString("a");
    JSObjectRef obj = JSValueToObject(ctx, root, NULL);
    assert(obj && JSObjectHasProperty(ctx, obj, key));
    JSValueRef array = JSObjectGetProperty(ctx, obj, key, NULL);
    assert(JSValueIsArray(ctx, array) && JSObjectGetProperty(ctx, obj, key, NULL) == array);
    JSStringRelease(key);
    JSObjectRef items = JSValueToObject(ctx, array, NULL);
    JSValueRef zero = JSObjectGetPropertyAtIndex(ctx, items, 0, NULL);
    assert(JSValueIsNumber(ctx, zero) && signbit(JSValueToNumber(ctx, zero, NULL)));
    JSValueRef child = JSObjectGetPropertyAtIndex(ctx, items, 1, NULL);
    JSStringRef copy = JSValueCreateJSONString(ctx, child, 0, NULL);
    JSValueUnprotect(ctx, root);
    JSGlobalContextRelease(ctx);
    assert(copy && JSStringIsEqualToUTF8CString(copy, "{\"x\":1}"));
    JSStringRelease(copy);
}
