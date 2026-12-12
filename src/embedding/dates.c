// SPDX-License-Identifier: BSD-3-Clause
// Linked separately against the two implementations using WebKit's public headers.
#include <JavaScriptCore/JavaScript.h>
#include <assert.h>
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <time.h>

static JSValueRef script(JSContextRef ctx, const char *source, bool throws)
{
    JSStringRef code = JSStringCreateWithUTF8CString(source);
    JSValueRef exception = NULL;
    JSValueRef result = JSEvaluateScript(ctx, code, NULL, NULL, 1, &exception);
    JSStringRelease(code);
    assert(throws ? !result && exception : result && !exception);
    return throws ? exception : result;
}

static JSObjectRef make(JSContextRef ctx, size_t count, const JSValueRef args[])
{
    JSValueRef sentinel = JSValueMakeBoolean(ctx, true);
    JSValueRef ex = sentinel;
    JSObjectRef date = JSObjectMakeDate(ctx, count, args, &ex);
    assert(date && ex == sentinel && JSValueIsDate(ctx, date));
    return date;
}

static void dump(JSStringRef text)
{
    assert(text);
    const JSChar *p = JSStringGetCharactersPtr(text);
    for (size_t i = 0; i < JSStringGetLength(text); ++i)
        printf("%04x", (unsigned)p[i]);
    JSStringRelease(text);
}

static void check(JSContextRef ctx, JSValueRef value)
{
    assert(JSValueIsDate(ctx, value) && JSValueIsObject(ctx, value));
    assert(!JSValueIsArray(ctx, value) && JSValueToBoolean(ctx, value));
    JSValueRef ex = NULL;
    JSObjectRef obj = JSValueToObject(ctx, value, &ex);
    assert(obj == value && !ex);
    double ms = JSValueToNumber(ctx, value, &ex);
    assert(!ex && (isnan(ms) || (fabs(ms) <= 8.64e15 && (int64_t)ms == ms)));
    JSStringRef text = JSValueToStringCopy(ctx, value, &ex);
    assert(text && !ex);
    assert(JSValueIsEqual(ctx, value, JSValueMakeString(ctx, text), &ex) && !ex);
    assert(!JSValueIsEqual(ctx, JSValueMakeNumber(ctx, ms), value, &ex) && !ex);
    JSObjectRef copy = make(ctx, 1, &value);
    assert(copy != value && !JSValueIsStrictEqual(ctx, value, copy));
    JSObjectRef local = JSValueToObject(ctx, script(ctx, "new Date(0)", false), NULL);
    assert(JSObjectGetPrototype(ctx, copy) == JSObjectGetPrototype(ctx, local));
    assert(!JSValueIsDate(ctx, JSObjectGetPrototype(ctx, obj)));
    double copied = JSValueToNumber(ctx, copy, &ex);
    assert(!ex && (isnan(ms) ? isnan(copied) : ms == copied));
    printf("date %a ", isnan(ms) ? NAN : ms);
    dump(text);
    putchar(' ');
    ex = obj;
    dump(JSValueCreateJSONString(ctx, obj, 0, &ex));
    assert(!ex);
    putchar('\n');
}

void compare_dates(void)
{
    JSGlobalContextRef ctx = JSGlobalContextCreate(NULL);
    JSGlobalContextRef peer = JSGlobalContextCreateInGroup(JSContextGetGroup(ctx), NULL);
    assert(!JSValueIsDate(ctx, JSObjectMake(ctx, NULL, NULL)));
    assert(!JSValueIsDate(ctx, JSValueMakeNumber(ctx, 0)));
    assert(!JSValueIsDate(ctx, JSValueMakeNull(ctx)));
    time_t before = time(NULL);
    JSObjectRef now = make(ctx, 0, NULL);
    double ms = JSValueToNumber(ctx, now, NULL);
    assert(ms >= before * 1000.0 && ms < (time(NULL) + 1) * 1000.0 && (int64_t)ms == ms);

    const double times[] = { 0, -0., -1.9, 1.9, 8.64e15, -8.64e15, 8.64e15 + 1, INFINITY, -INFINITY, NAN };
    for (size_t i = 0; i < sizeof times / sizeof *times; ++i) {
        JSValueRef arg = JSValueMakeNumber(ctx, times[i]);
        check(peer, make(ctx, 1, &arg));
    }
    const JSValueRef primitives[] = { JSValueMakeBoolean(ctx, true), JSValueMakeNull(ctx),
        JSValueMakeUndefined(ctx), NULL };
    for (size_t i = 0; i < sizeof primitives / sizeof *primitives; ++i)
        check(ctx, make(ctx, 1, &primitives[i]));

    const char *strings[] = { "2000-02-29", "2021-03-14T02:30:00", "2021-11-07T01:30:00",
        "2020-02-29T23:59:59.999+05:45", "Tue, 20 Apr 2021 13:04:05 GMT", "bad", "", "2000" };
    for (size_t i = 0; i < sizeof strings / sizeof *strings; ++i) {
        JSStringRef text = JSStringCreateWithUTF8CString(strings[i]);
        JSValueRef arg = JSValueMakeString(ctx, text);
        JSStringRelease(text);
        check(ctx, make(ctx, 1, &arg));
    }
    JSValueRef box = JSValueToObject(ctx, script(ctx, "'2000-01-01'", false), NULL);
    check(ctx, make(ctx, 1, &box));
    const double parts[][7] = {
        { 99, 0, 1 }, { 2021, 2, 14, 2, 30 }, { 2021, 10, 7, 1, 30 },
        { 2000, -1.8, 32, 25, -1, 2, 345 }, { 2024, 1, NAN }
    };
    JSValueRef args[8];
    JSValueRef symbol = JSValueMakeSymbol(ctx, NULL);
    for (size_t i = 0; i < sizeof parts / sizeof *parts; ++i) {
        for (unsigned j = 0; j < 7; ++j)
            args[j] = JSValueMakeNumber(ctx, parts[i][j]);
        args[7] = symbol; // No coercion beyond argument seven.
        check(ctx, make(ctx, i == 0 ? 2 : 8, args));
    }
    JSValueRef ex = NULL;
    assert(!JSObjectMakeDate(ctx, 1, &symbol, &ex) && ex && JSValueIsObject(ctx, ex));
    assert(!JSObjectMakeDate(ctx, 1, &symbol, NULL));

#ifdef DATE_SYSTEM_ICU
    check(ctx, script(ctx, "new Date(2021,2,14,2,30)", false));
    check(ctx, script(ctx, "new Date('2021-11-07T01:30:00')", false));
#endif
    JSObjectRef shadow = JSValueToObject(ctx, script(ctx,
        "{let d=new Date(123); d.toJSON=null; d.tag=42; d;}", false), NULL);
    check(ctx, shadow);
    JSStringRef iso = JSStringCreateWithUTF8CString("toISOString");
    JSObjectRef broken = make(ctx, 1, primitives);
    JSObjectSetProperty(ctx, broken, iso, JSValueMakeBoolean(ctx, false), 0, NULL);
    JSStringRelease(iso);
    ex = NULL;
    assert(!JSValueCreateJSONString(ctx, broken, 0, &ex) && ex);

    JSValueRef thrown = script(ctx, "throw new Date('2020-02-29T12:00:00Z')", true);
    check(ctx, thrown);
    JSObjectRef graph = JSValueToObject(ctx, script(ctx,
        "{let d=new Date(0); d.setTime(-1234); d.self=d; [d,d,{d},new Date(NaN)];}", false), NULL);
    JSValueProtect(ctx, graph);
    JSValueRef date = JSObjectGetPropertyAtIndex(peer, graph, 0, NULL);
    assert(date == JSObjectGetPropertyAtIndex(ctx, graph, 1, NULL));
    JSStringRef key = JSStringCreateWithUTF8CString("d");
    JSObjectRef nested = JSValueToObject(peer, JSObjectGetPropertyAtIndex(ctx, graph, 2, NULL), NULL);
    assert(JSObjectGetProperty(peer, nested, key, NULL) == date);
    JSStringRelease(key);
    JSValueRef originalPrototype = JSObjectGetPrototype(ctx, (JSObjectRef)date);
    JSGlobalContextRelease(ctx);
    assert(JSObjectGetPrototype(peer, (JSObjectRef)date) == originalPrototype);
    JSObjectRef peerCopy = make(peer, 1, &date);
    assert(JSObjectGetPrototype(peer, peerCopy) != originalPrototype);
    check(peer, date);
    printf("date graph ");
    dump(JSValueCreateJSONString(peer, graph, 0, NULL));
    putchar('\n');
    JSValueUnprotect(peer, graph);
#ifdef RUST_SUBSET
    JSGlobalContextRef foreign = JSGlobalContextCreate(NULL);
    assert(!JSValueIsDate(foreign, date));
    ex = NULL;
    assert(!JSObjectMakeDate(foreign, 1, &date, &ex) && ex);
    assert(!JSObjectMakeDate(peer, SIZE_MAX, NULL, NULL));
    assert(!JSObjectMakeDate(peer, 1, NULL, NULL));
    assert(!JSValueIsDate(NULL, date));
    JSGlobalContextRelease(foreign);
#endif
    JSGlobalContextRelease(peer);
}
