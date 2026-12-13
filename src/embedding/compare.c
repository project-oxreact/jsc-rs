// SPDX-License-Identifier: BSD-3-Clause
// Run the same comparisons in separate processes against both libraries.
#include <JavaScriptCore/JavaScript.h>
#include <JavaScriptCore/JSTypedArray.h>
#include <assert.h>
#include <float.h>
#include <math.h>
#include <stdint.h>
#include <stdio.h>

_Static_assert(sizeof(JSRelationCondition) == 4, "Linux comparison ABI");
_Static_assert(kJSRelationConditionUndefined == 0 && kJSRelationConditionEqual == 1
    && kJSRelationConditionGreaterThan == 2 && kJSRelationConditionLessThan == 3,
    "JSValueRef.h relation codes");

static JSValueRef string(JSContextRef ctx, const char *s)
{
    JSStringRef input = JSStringCreateWithUTF8CString(s);
    JSValueRef result = JSValueMakeString(ctx, input);
    JSStringRelease(input);
    assert(result);
    return result;
}

static JSValueRef raw(JSContextRef ctx, const JSChar *units, size_t length)
{
    JSStringRef input = JSStringCreateWithCharacters(units, length);
    JSValueRef result = JSValueMakeString(ctx, input);
    JSStringRelease(input);
    assert(result);
    return result;
}

static JSValueRef integer(JSContextRef ctx, const char *s)
{
    JSStringRef input = JSStringCreateWithUTF8CString(s);
    JSValueRef result = JSBigIntCreateWithString(ctx, input, NULL);
    JSStringRelease(input);
    assert(result);
    return result;
}

static void pair(JSContextRef ctx, const char *label, JSValueRef a, JSValueRef b, bool throws)
{
    JSValueRef sentinel = JSValueMakeBoolean(ctx, true);
    JSValueRef x = sentinel, y = NULL;
    JSRelationCondition ab = JSValueCompare(ctx, a, b, &x);
    JSRelationCondition ba = JSValueCompare(ctx, b, a, &y);
    if (throws) {
        assert(ab == kJSRelationConditionUndefined && ba == kJSRelationConditionUndefined);
        assert(x && y && JSValueIsObject(ctx, x) && JSValueIsObject(ctx, y));
    } else
        assert(x == sentinel && !y);
    assert(JSValueCompare(ctx, a, b, NULL) == ab);
    printf("compare pair %s %d %d %d\n", label, ab, ba, x != sentinel);
}

static void numeric(JSContextRef ctx, const char *label, JSValueRef value,
    int64_t i, uint64_t u, double d, bool throws)
{
    JSValueRef sentinel = JSValueMakeNull(ctx);
    JSValueRef x = sentinel, y = sentinel, z = sentinel;
    JSRelationCondition a = JSValueCompareInt64(ctx, value, i, &x);
    JSRelationCondition b = JSValueCompareUInt64(ctx, value, u, &y);
    JSRelationCondition c = JSValueCompareDouble(ctx, value, d, &z);
    if (throws) {
        assert(a == kJSRelationConditionUndefined && b == a && c == a);
        assert(x && y && z && JSValueIsObject(ctx, x) && JSValueIsObject(ctx, y) && JSValueIsObject(ctx, z));
    } else
        assert(x == sentinel && y == sentinel && z == sentinel);
    assert(JSValueCompareInt64(ctx, value, i, NULL) == a);
    assert(JSValueCompareUInt64(ctx, value, u, NULL) == b);
    assert(JSValueCompareDouble(ctx, value, d, NULL) == c);
    printf("compare numeric %s %d %d %d %d\n", label, a, b, c, x != sentinel);
}

static void boundaries(JSContextRef ctx, JSValueRef odd)
{
    const int64_t beyond = INT64_C(9007199254740993);
    numeric(ctx, "rounded", JSValueMakeNumber(ctx, 0x1p53), beyond, beyond, 0x1p53, false);
    numeric(ctx, "exact", odd, beyond, beyond, 0x1p53, false);
    numeric(ctx, "boxed", JSValueToObject(ctx, odd, NULL), beyond - 1, beyond + 1, 0x1p53 + 2, false);
    numeric(ctx, "string", string(ctx, "9007199254740993"), beyond, beyond, 0x1p53, false);
    numeric(ctx, "min", JSBigIntCreateWithInt64(ctx, INT64_MIN, NULL), INT64_MIN, 0, -0x1p63, false);
    numeric(ctx, "below-min", integer(ctx, "-9223372036854775809"), INT64_MIN, UINT64_MAX, -0x1p63, false);
    numeric(ctx, "max", JSBigIntCreateWithInt64(ctx, INT64_MAX, NULL), INT64_MAX, UINT64_MAX, 0x1p63, false);
    numeric(ctx, "signed-limit", JSValueMakeNumber(ctx, 0x1p63), INT64_MAX, UINT64_C(1) << 63, 0x1p63, false);
    numeric(ctx, "unsigned-max", JSBigIntCreateWithUInt64(ctx, UINT64_MAX, NULL),
        INT64_MAX, UINT64_MAX, 0x1p64, false);
    numeric(ctx, "unsigned-limit", JSValueMakeNumber(ctx, 0x1p64), INT64_MAX, UINT64_MAX, 0x1p64, false);
    numeric(ctx, "wide", integer(ctx, "340282366920938463463374607431768211457"),
        INT64_MAX, UINT64_MAX, 0x1p128, false);
    numeric(ctx, "max-double", JSBigIntCreateWithDouble(ctx, DBL_MAX, NULL),
        INT64_MAX, UINT64_MAX, DBL_MAX, false);
    numeric(ctx, "negative", JSValueMakeNumber(ctx, -1.25), -1, 0, -1.5, false);
    numeric(ctx, "fraction", JSBigIntCreateWithInt64(ctx, -1, NULL), -1, 0, -1.25, false);
    numeric(ctx, "subnormal", JSValueMakeNumber(ctx, DBL_TRUE_MIN), 0, 0, -0., false);
    numeric(ctx, "zero", JSBigIntCreateWithUInt64(ctx, 0, NULL), 0, 0, -DBL_TRUE_MIN, false);
    numeric(ctx, "negative-zero", JSValueMakeNumber(ctx, -0.), 0, 0, 0., false);
    numeric(ctx, "infinity", JSValueMakeNumber(ctx, INFINITY), INT64_MAX, UINT64_MAX, INFINITY, false);
    numeric(ctx, "negative-infinity", odd, INT64_MIN, 0, -INFINITY, false);
    numeric(ctx, "nan", JSValueMakeNumber(ctx, NAN), 0, 0, 1., false);
    numeric(ctx, "right-nan", odd, 0, 0, NAN, false);
    numeric(ctx, "undefined", JSValueMakeUndefined(ctx), 0, 0, 0., false);
    numeric(ctx, "null", NULL, 0, 0, 0., false);
    numeric(ctx, "boolean", JSValueMakeBoolean(ctx, true), 1, 0, 2., false);
}

void compare_relations(void)
{
    JSGlobalContextRef source = JSGlobalContextCreate(NULL);
    JSGlobalContextRef ctx = JSGlobalContextCreateInGroup(JSContextGetGroup(source), NULL);
    JSValueRef odd = integer(source, "9007199254740993");
    JSValueRef digits = string(source, "9007199254740993");
    JSValueProtect(source, odd);
    JSValueProtect(source, digits);
    JSGlobalContextRelease(source);
    boundaries(ctx, odd);

    JSValueRef zero = JSValueMakeNumber(ctx, 0);
    JSValueRef ten = string(ctx, "10");
    JSValueRef two = string(ctx, "2");
    JSValueRef symbol = JSValueMakeSymbol(ctx, NULL);
    JSValueRef boxed = JSValueToObject(ctx, symbol, NULL);
    JSObjectRef bad = JSObjectMake(ctx, NULL, NULL);
    JSObjectSetPrototype(ctx, bad, JSValueMakeNull(ctx));
    JSObjectRef date = JSObjectMakeDate(ctx, 1, &zero, NULL);
    JSObjectRef view = JSObjectMakeTypedArray(ctx, kJSTypedArrayTypeUint8Array, 1, NULL);
    JSObjectRef regexp = JSObjectMakeRegExp(ctx, 1, &ten, NULL);
    assert(boxed && date && view && regexp);
    pair(ctx, "nullish", NULL, JSValueMakeUndefined(ctx), false);
    pair(ctx, "numeric-tie", JSValueMakeNull(ctx), zero, false);
    pair(ctx, "loose", JSValueMakeBoolean(ctx, false), string(ctx, ""), false);
    pair(ctx, "nan", JSValueMakeNumber(ctx, NAN), zero, false);
    pair(ctx, "strings", ten, two, false);
    pair(ctx, "number-string", JSValueMakeNumber(ctx, 10), two, false);
    pair(ctx, "prefix", raw(ctx, (JSChar[]){'a', 0, 'z'}, 3), string(ctx, "a"), false);
    pair(ctx, "surrogates", raw(ctx, (JSChar[]){0xd800, 0xdc00}, 2), raw(ctx, (JSChar[]){0xe000}, 1), false);
    pair(ctx, "lone", raw(ctx, (JSChar[]){0xdfff}, 1), raw(ctx, (JSChar[]){0xd800}, 1), false);
    pair(ctx, "bigint-digits", odd, digits, false);
    pair(ctx, "bigint-hex", odd, string(ctx, "0x20000000000002"), false);
    pair(ctx, "bigint-invalid", odd, string(ctx, "1.5"), false);
    pair(ctx, "bigint-rounded", odd, JSValueMakeNumber(ctx, 0x1p53), false);
    pair(ctx, "bigints", odd, integer(ctx, "9007199254740994"), false);
    pair(ctx, "boxed-strings", JSValueToObject(ctx, ten, NULL), JSValueToObject(ctx, two, NULL), false);
    pair(ctx, "distinct-boxes", JSValueToObject(ctx, ten, NULL), JSValueToObject(ctx, ten, NULL), false);
    pair(ctx, "date-tie", date, zero, false);
    pair(ctx, "view", view, zero, false);
    pair(ctx, "regexp", regexp, string(ctx, "/10/"), false);
    pair(ctx, "identity", bad, bad, false);
    pair(ctx, "symbol", symbol, symbol, false);
    pair(ctx, "boxed-symbol", symbol, boxed, false);
    pair(ctx, "distinct-symbols", symbol, JSValueMakeSymbol(ctx, NULL), true);
    pair(ctx, "failed-coercion", bad, zero, true);
    numeric(ctx, "date", date, 0, 0, 0., false);
    numeric(ctx, "view", view, 0, 0, 0., false);
    numeric(ctx, "regexp", regexp, 0, 0, 0., false);
    numeric(ctx, "symbol", symbol, 0, 0, NAN, true);
    numeric(ctx, "boxed-symbol", boxed, 0, 0, 0., true);
    numeric(ctx, "failed-coercion", bad, 0, 0, NAN, true);

    assert(JSValueCompare(ctx, odd, digits, NULL) == kJSRelationConditionEqual);
#ifdef RUST_SUBSET
    // The Rust registry rejects cells from other groups, even on identity
    // comparisons. Never pass foreign or retired tokens to native JSC.
    JSGlobalContextRef other = JSGlobalContextCreate(NULL);
    JSValueRef ex = NULL;
    assert(JSValueCompare(other, odd, odd, &ex) == kJSRelationConditionUndefined);
    assert(ex && JSValueIsObject(other, ex) && !JSValueIsObject(ctx, ex));
    ex = NULL;
    assert(JSValueCompareInt64(other, digits, 0, &ex) == kJSRelationConditionUndefined && ex);
    ex = NULL;
    assert(JSValueCompareUInt64(other, odd, 0, &ex) == kJSRelationConditionUndefined && ex);
    ex = NULL;
    assert(JSValueCompareDouble(other, odd, NAN, &ex) == kJSRelationConditionUndefined && ex);
    JSGlobalContextRelease(other);
    ex = zero;
    assert(JSValueCompare(source, odd, digits, &ex) == kJSRelationConditionUndefined && ex == zero);
    assert(JSValueCompareDouble(NULL, odd, 0, &ex) == kJSRelationConditionUndefined && ex == zero);
#endif
    JSValueUnprotect(ctx, digits);
    JSValueUnprotect(ctx, odd);
    JSGlobalContextRelease(ctx);
}
