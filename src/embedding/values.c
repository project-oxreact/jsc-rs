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
    dump_string(JSValueCreateJSONString(ctx, v, 4, &ex));
    assert(!ex);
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
    JSStringRef container = JSStringCreateWithUTF8CString("[1]");
    assert(!JSValueMakeFromJSONString(ctx, container));
    JSStringRelease(container);
}
#endif

void compare_values(JSGlobalContextRef ctx)
{
    ownership();
#ifdef RUST_SUBSET
    invalid_handles(ctx);
#endif
    JSValueRef values[80];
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
