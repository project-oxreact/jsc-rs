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

    JSObjectRef type = object(ctx, JSObjectGetPrototype(ctx, obj));
    JSObjectRef base = object(ctx, JSObjectGetPrototype(ctx, type));
    JSValueRef graph = evaluate(ctx,
        "{let cause={}, e=new TypeError('bad',{cause:cause});"
        "[e,e,cause,TypeError.prototype,Error.prototype,Object.prototype,new RangeError()]}", false);
    JSValueProtect(ctx, graph);
    JSObjectRef items = object(ctx, graph);
    JSObjectRef other = object(ctx, at(ctx, items, 0, true));
    assert(other == at(ctx, items, 1, true));
    assert(get(ctx, other, "cause", true) == at(ctx, items, 2, true));
    assert(JSObjectGetPrototype(ctx, other) == type && type == at(ctx, items, 3, true));
    assert(base == at(ctx, items, 4, true));
    assert(JSObjectGetPrototype(ctx, base) == at(ctx, items, 5, true));
    JSObjectRef range = object(ctx, at(ctx, items, 6, true));
    JSObjectRef rangeProto = object(ctx, JSObjectGetPrototype(ctx, range));
    assert(rangeProto != type && JSObjectGetPrototype(ctx, rangeProto) == base);
    assert(JSValueIsStrictEqual(ctx, get(ctx, range, "message", true), get(ctx, base, "message", true)));
    JSPropertyNameArrayRef keys = JSObjectCopyPropertyNames(ctx, other);
    assert(keys && JSPropertyNameArrayGetCount(keys) == 0);
    JSPropertyNameArrayRelease(keys);
    JSValueUnprotect(ctx, graph);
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

static void set(JSContextRef ctx, JSObjectRef obj, const char *key, JSValueRef value, unsigned flags)
{
    JSStringRef name = JSStringCreateWithUTF8CString(key);
    JSValueRef ex = obj;
    JSObjectSetProperty(ctx, obj, name, value, flags, &ex);
    JSStringRelease(name);
    assert(ex == obj);
}

static bool erase(JSContextRef ctx, JSObjectRef obj, const char *key)
{
    JSStringRef name = JSStringCreateWithUTF8CString(key);
    JSValueRef ex = obj;
    bool removed = JSObjectDeleteProperty(ctx, obj, name, &ex);
    JSStringRelease(name);
    assert(ex == obj);
    return removed;
}

static JSObjectRef make_error(JSContextRef ctx, size_t count, const JSValueRef args[])
{
    JSValueRef sentinel = JSValueMakeNull(ctx);
    JSValueRef ex = sentinel;
    JSObjectRef error = JSObjectMakeError(ctx, count, args, &ex);
    assert(error && ex == sentinel && !JSValueIsArray(ctx, error) && !JSValueIsDate(ctx, error));
    return error;
}

static void check_text(JSContextRef ctx, JSObjectRef obj, const char *key, const char *expected)
{
    JSValueRef value = get(ctx, obj, key, true);
    assert(JSValueIsString(ctx, value));
    JSStringRef text = JSValueToStringCopy(ctx, value, NULL);
    assert(text && JSStringIsEqualToUTF8CString(text, expected));
    JSStringRelease(text);
}

static void error_constructor(JSGlobalContextRef ctx)
{
    JSObjectRef proto = object(ctx, evaluate(ctx, "Error.prototype", false));
    JSObjectRef missing = make_error(ctx, 0, NULL);
    JSValueRef undef = JSValueMakeUndefined(ctx);
    JSObjectRef omitted = make_error(ctx, 1, &undef);
    assert(missing != omitted && JSObjectGetPrototype(ctx, missing) == proto);
    assert(JSObjectGetPrototype(ctx, omitted) == proto);
    assert(JSObjectGetPrototype(ctx, object(ctx, evaluate(ctx, "new Error()", false))) == proto);
    check_text(ctx, missing, "name", "Error");
    check_text(ctx, missing, "message", "");
    get(ctx, missing, "cause", false);

    JSValueRef number = JSValueMakeNumber(ctx, -4.25);
    JSValueRef symbol = JSValueMakeSymbol(ctx, NULL);
    JSValueRef invalid = JSValueMakeNumber(ctx, NAN);
    JSValueRef inputs[] = {
        NULL, JSValueMakeNull(ctx), JSValueMakeBoolean(ctx, true), number,
        JSValueToObject(ctx, number, NULL), JSBigIntCreateWithInt64(ctx, -42, NULL),
        JSObjectMakeDate(ctx, 1, &invalid, NULL), evaluate(ctx, "/abc/gi", false),
        JSObjectMakeTypedArray(ctx, kJSTypedArrayTypeUint8Array, 2, NULL)
    };
    const char *expected[] = { "null", "null", "true", "-4.25", "-4.25", "-42", "Invalid Date", "/abc/gi", "0,0" };
    for (size_t i = 0; i < sizeof inputs / sizeof *inputs; ++i) {
        JSValueRef args[] = { inputs[i], symbol, symbol };
        check_text(ctx, make_error(ctx, 3, args), "message", expected[i]);
    }

    JSChar units[] = { 'a', 0, 0xd800 };
    JSStringRef text = JSStringCreateWithCharacters(units, 3);
    JSValueRef message = JSValueMakeString(ctx, text);
    JSStringRelease(text);
    JSObjectRef parent = JSObjectMake(ctx, NULL, NULL);
    JSObjectRef options = JSObjectMake(ctx, NULL, NULL);
    JSObjectSetPrototype(ctx, options, parent);
    set(ctx, parent, "cause", options, 0);
    JSValueRef args[] = { message, options };
    JSObjectRef error = make_error(ctx, 2, args);
    assert(JSValueIsStrictEqual(ctx, get(ctx, error, "message", true), message));
    assert(get(ctx, error, "cause", true) == options);
    set(ctx, options, "cause", undef, 0);
    JSValueRef noMessage[] = { undef, options };
    JSObjectRef explicitUndefined = make_error(ctx, 2, noMessage);
    assert(JSValueIsUndefined(ctx, get(ctx, explicitUndefined, "cause", true)));
    assert(get(ctx, error, "cause", true) == options);

    // Only the absent message should follow a change to the prototype.
    JSValueRef old = get(ctx, proto, "message", true);
    JSObjectRef empty = make_error(ctx, 1, &old);
    set(ctx, proto, "message", number, 0);
    assert(get(ctx, missing, "message", true) == number && get(ctx, omitted, "message", true) == number);
    assert(get(ctx, explicitUndefined, "message", true) == number);
    check_text(ctx, empty, "message", "");
    set(ctx, error, "message", number, 0);
    set(ctx, error, "cause", symbol, 0);
    assert(get(ctx, error, "message", true) == number && get(ctx, error, "cause", true) == symbol);
    JSPropertyNameArrayRef names = JSObjectCopyPropertyNames(ctx, error);
    assert(names && !JSPropertyNameArrayGetCount(names));
    JSPropertyNameArrayRelease(names);
    set(ctx, proto, "message", old, 0);
    assert(erase(ctx, error, "message") && erase(ctx, error, "cause"));
    check_text(ctx, error, "message", "");
    get(ctx, error, "cause", false);

    JSValueRef symbols[] = { symbol, JSValueToObject(ctx, symbol, NULL) };
    for (size_t i = 0; i < 2; ++i) {
        JSValueRef ex = NULL;
        JSValueRef bad[] = { symbols[i], options };
        assert(!JSObjectMakeError(ctx, 2, bad, &ex) && ex);
        JSObjectRef thrown = object(ctx, ex);
        check_text(ctx, thrown, "name", "TypeError");
        check_text(ctx, thrown, "message", "Cannot convert a symbol to a string");
        assert(JSObjectGetPrototype(ctx, thrown) == evaluate(ctx, "TypeError.prototype", false));
        get(ctx, thrown, "cause", false);
        assert(!JSObjectMakeError(ctx, 2, bad, NULL));
    }
    JSGlobalContextRef peer = JSGlobalContextCreateInGroup(JSContextGetGroup(ctx), NULL);
    set(ctx, options, "cause", error, 0);
    JSObjectRef shared = make_error(peer, 2, args);
    JSValueProtect(peer, shared);
    JSValueRef peerProto = JSObjectGetPrototype(peer, shared);
    assert(peerProto != proto && peerProto == evaluate(peer, "Error.prototype", false));
    JSGlobalContextRelease(peer);
    assert(JSObjectGetPrototype(ctx, shared) == peerProto);
    assert(get(ctx, shared, "cause", true) == error);
    assert(JSValueIsStrictEqual(ctx, get(ctx, shared, "message", true), message));
    JSValueUnprotect(ctx, shared);

    JSObjectRef numeric = make_error(ctx, 1, &number);
    printf("objects makeError %.2f %d %d\n", JSValueToNumber(ctx, get(ctx, numeric, "message", true), NULL),
        JSObjectGetPrototype(ctx, error) == proto, JSObjectGetPrototype(ctx, empty) == proto);
#ifdef RUST_SUBSET
    JSValueRef ex = NULL;
    assert(!JSObjectMakeError(ctx, 1, NULL, &ex) && ex);
    assert(!JSObjectMakeError(ctx, SIZE_MAX, NULL, NULL));
    assert(!JSObjectMakeError(NULL, 0, NULL, NULL));
    JSGlobalContextRef foreign = JSGlobalContextCreate(NULL);
    ex = NULL;
    assert(!JSObjectMakeError(foreign, 2, args, &ex) && ex);
    JSGlobalContextRelease(foreign);
#endif
}

static void dump_graph(JSContextRef ctx, JSObjectRef obj)
{
    JSValueRef ex = obj;
    JSStringRef text = JSValueCreateJSONString(ctx, obj, 0, &ex);
    assert(text && !ex);
    const JSChar *units = JSStringGetCharactersPtr(text);
    printf("write ");
    for (size_t i = 0; i < JSStringGetLength(text); ++i)
        printf("%04x", (unsigned)units[i]);
    putchar('\n');
    JSStringRelease(text);
}

static void attributes(JSContextRef ctx)
{
    JSValueRef one = JSValueMakeNumber(ctx, 1);
    JSValueRef two = JSValueMakeNumber(ctx, 2);
    for (unsigned flags = 0; flags <= 14; flags += 2) {
        JSObjectRef obj = JSObjectMake(ctx, NULL, NULL);
        JSObjectRef arr = JSObjectMakeArray(ctx, 0, NULL, NULL);
        assert(obj && arr && !JSValueIsArray(ctx, obj) && JSValueIsArray(ctx, arr));
        set(ctx, obj, "x", one, flags);
        set(ctx, obj, "x", two, flags ^ 14);
        set(ctx, arr, "2", one, flags);
        JSValueRef ex = arr;
        JSObjectSetPropertyAtIndex(ctx, arr, 2, two, &ex);
        assert(ex == arr);
        JSValueRef expected = (flags & kJSPropertyAttributeReadOnly) ? one : two;
        assert(JSValueIsStrictEqual(ctx, get(ctx, obj, "x", true), expected));
        assert(JSValueIsStrictEqual(ctx, at(ctx, arr, 2, true), expected));
        dump_graph(ctx, obj);
        dump_graph(ctx, arr);
        bool deletable = !(flags & kJSPropertyAttributeDontDelete);
        assert(erase(ctx, obj, "x") == deletable);
        assert(erase(ctx, arr, "2") == deletable);
        get(ctx, obj, "x", !deletable);
        at(ctx, arr, 2, !deletable);
        assert(JSValueToNumber(ctx, get(ctx, arr, "length", true), NULL) == 3);
    }
}

static void mutate_graph(JSContextRef ctx)
{
    int ignored = 0;
    JSObjectRef root = JSObjectMake(ctx, NULL, &ignored);
    assert(root && JSValueIsObject(ctx, root));
    JSValueProtect(ctx, root);
    JSObjectRef child = object(ctx, evaluate(ctx, "({z:3,a:4})", false));
    JSValueRef args[] = { child, child, root, NULL };
    JSValueRef ex = root;
    JSObjectRef arr = JSObjectMakeArray(ctx, 4, args, &ex);
    assert(arr && ex == root && JSValueIsArray(ctx, arr));
    assert(at(ctx, arr, 0, true) == child && at(ctx, arr, 1, true) == child);
    assert(JSValueIsNull(ctx, at(ctx, arr, 3, true)));
    set(ctx, root, "arr", arr, 0);
    assert(at(ctx, arr, 2, true) == root);
    assert(!JSValueCreateJSONString(ctx, root, 0, &ex) && ex && ex != root);
    assert(erase(ctx, arr, "2") && erase(ctx, arr, "2"));
    set(ctx, root, "hidden", root, kJSPropertyAttributeDontEnum);
    assert(get(ctx, root, "hidden", true) == root);
    assert(erase(ctx, child, "z"));
    set(ctx, child, "z", JSValueMakeNumber(ctx, 5), 0);
    set(ctx, child, "01", JSValueMakeBoolean(ctx, true), 0);
    JSObjectSetPropertyAtIndex(ctx, child, 8, NULL, NULL);
    JSObjectSetPropertyAtIndex(ctx, child, 1, JSValueMakeNumber(ctx, 10), NULL);
    const JSChar units[] = { 0xd800, 0, 'x' };
    JSStringRef name = JSStringCreateWithCharacters(units, 3);
    JSObjectSetProperty(ctx, child, name, JSValueMakeString(ctx, name), 0, NULL);
    assert(JSObjectHasProperty(ctx, child, name));
    JSStringRelease(name);
    dump_graph(ctx, root);

    JSStringRef input = JSStringCreateWithUTF8CString("{\"a\":[1,2],\"b\":true}");
    JSObjectRef parsed = object(ctx, JSValueMakeFromJSONString(ctx, input));
    JSStringRelease(input);
    JSObjectRef items = object(ctx, get(ctx, parsed, "a", true));
    JSObjectSetPropertyAtIndex(ctx, items, 4, child, NULL);
    assert(erase(ctx, parsed, "b"));
    set(ctx, parsed, "a", items, kJSPropertyAttributeDontEnum);
    dump_graph(ctx, parsed);
    JSValueUnprotect(ctx, root);
}

static void array_length(JSContextRef ctx)
{
    JSValueRef value = JSValueMakeNumber(ctx, 7);
    JSObjectRef arr = JSObjectMakeArray(ctx, 1, &value, NULL);
    assert(arr && JSValueToNumber(ctx, get(ctx, arr, "length", true), NULL) == 1);
    assert(JSValueIsStrictEqual(ctx, at(ctx, arr, 0, true), value));
    assert(!erase(ctx, arr, "length"));
    set(ctx, arr, "length", JSValueMakeNumber(ctx, 4), kJSPropertyAttributeReadOnly);
    set(ctx, arr, "2", value, kJSPropertyAttributeDontDelete);
    set(ctx, arr, "01", value, 0);
    JSObjectSetPropertyAtIndex(ctx, arr, 6, value, NULL);
    dump_graph(ctx, arr);
    set(ctx, arr, "length", JSValueMakeNumber(ctx, 1), 0);
    assert(JSValueToNumber(ctx, get(ctx, arr, "length", true), NULL) == 3);
    at(ctx, arr, 6, false);
    at(ctx, arr, 2, true);
    get(ctx, arr, "01", true);
    dump_graph(ctx, arr);

    JSStringRef length = JSStringCreateWithUTF8CString("length");
    const double bad[] = { -1, 1.5, NAN, INFINITY, 4294967296. };
    for (size_t i = 0; i < sizeof bad / sizeof *bad; ++i) {
        JSValueRef ex = NULL;
        JSObjectSetProperty(ctx, arr, length, JSValueMakeNumber(ctx, bad[i]), 0, &ex);
        assert(ex && JSValueIsObject(ctx, ex));
        assert(JSValueToNumber(ctx, get(ctx, arr, "length", true), NULL) == 3);
    }
    JSStringRelease(length);

    arr = object(ctx, evaluate(ctx, "[1,2,3]", false));
    JSObjectSetPropertyAtIndex(ctx, arr, UINT32_MAX, value, NULL);
    assert(JSValueToNumber(ctx, get(ctx, arr, "length", true), NULL) == 3);
    JSObjectSetPropertyAtIndex(ctx, arr, UINT32_MAX - 1, value, NULL);
    assert(JSValueToNumber(ctx, get(ctx, arr, "length", true), NULL) == UINT32_MAX);
    set(ctx, arr, "length", evaluate(ctx, "'2'", false), 0);
    at(ctx, arr, UINT32_MAX - 1, false);
    at(ctx, arr, UINT32_MAX, true);
    dump_graph(ctx, arr);
}

void compare_mutation(void)
{
    JSGlobalContextRef ctx = JSGlobalContextCreate(NULL);
    attributes(ctx);
    mutate_graph(ctx);
    array_length(ctx);
    error_constructor(ctx);
#ifdef RUST_SUBSET
    JSGlobalContextRef other = JSGlobalContextCreate(NULL);
    JSObjectRef obj = JSObjectMake(ctx, NULL, NULL);
    JSObjectRef foreign = JSObjectMake(other, NULL, NULL);
    JSValueRef ex = NULL;
    JSValueRef args[] = { obj, foreign };
    assert(!JSObjectMakeArray(ctx, 2, args, &ex) && ex);
    assert(!JSObjectMakeArray(ctx, SIZE_MAX, NULL, NULL));
    assert(!JSObjectMakeArray(ctx, 1, NULL, NULL));
    JSStringRef name = JSStringCreateWithUTF8CString("bad");
    ex = NULL;
    JSObjectSetProperty(ctx, obj, name, foreign, 0, &ex);
    assert(ex && !JSObjectHasProperty(ctx, obj, name));
    ex = NULL;
    JSObjectSetPropertyAtIndex(ctx, foreign, 1, obj, &ex);
    assert(ex && JSValueIsUndefined(other, at(other, foreign, 1, false)));
    ex = NULL;
    assert(!JSObjectDeleteProperty(ctx, foreign, name, &ex) && ex);
    JSGlobalContextRelease(other);
    assert(!JSObjectMake(other, NULL, NULL));
    JSStringRelease(name);
#endif
    JSGlobalContextRelease(ctx);
}

static void dump_names(JSPropertyNameArrayRef names)
{
    assert(names);
    size_t count = JSPropertyNameArrayGetCount(names);
    printf("names %zu", count);
    for (size_t i = 0; i < count; ++i) {
        JSStringRef name = JSPropertyNameArrayGetNameAtIndex(names, i);
        assert(name && JSPropertyNameArrayGetNameAtIndex(names, i) == name);
        const JSChar *p = JSStringGetCharactersPtr(name);
        printf(" %zu:", JSStringGetLength(name));
        for (size_t j = 0; j < JSStringGetLength(name); ++j)
            printf("%04x", (unsigned)p[j]);
    }
    putchar('\n');
#ifdef RUST_SUBSET
    // Native lookup requires an in-range index.
    assert(!JSPropertyNameArrayGetNameAtIndex(names, count));
    assert(!JSPropertyNameArrayGetNameAtIndex(names, SIZE_MAX));
#endif
}

static void compare_keys(JSContextRef ctx, JSObjectRef obj)
{
    JSPropertyNameArrayRef names = JSObjectCopyPropertyNames(ctx, obj);
    dump_names(names);
    JSPropertyNameArrayRelease(names);
}

void compare_names(void)
{
    JSGlobalContextRef ctx = JSGlobalContextCreate(NULL);
    // Native JSPropertyNameArrayRelease locks the VM through a borrowed
    // pointer. Keep the group alive after releasing its context.
    JSContextGroupRef group = JSContextGroupRetain(JSContextGetGroup(ctx));
    JSObjectRef obj = JSObjectMake(ctx, NULL, NULL);
    JSValueProtect(ctx, obj);
    compare_keys(ctx, obj);
    JSValueRef value = JSValueMakeUndefined(ctx);
    set(ctx, obj, "length", value, 0);
    set(ctx, obj, "y", obj, kJSPropertyAttributeDontDelete);
    set(ctx, obj, "z", value, kJSPropertyAttributeReadOnly);
    set(ctx, obj, "hidden", value, kJSPropertyAttributeDontEnum);
    set(ctx, obj, "hidden", obj, 0);
    set(ctx, obj, "01", value, 0);
    set(ctx, obj, "12", value, 0);
    set(ctx, obj, "3", value, kJSPropertyAttributeDontEnum);
    set(ctx, obj, "2", value, 0);
    set(ctx, obj, "", value, 0);
    const JSChar raw[] = { 0xd800, 0, 'x', 0xdc00 };
    JSStringRef key = JSStringCreateWithCharacters(raw, 4);
    JSObjectSetProperty(ctx, obj, key, value, 0, NULL);
    JSPropertyNameArrayRef original = JSObjectCopyPropertyNames(ctx, obj);
    assert(original && JSPropertyNameArrayGetCount(original) == 8);
    JSPropertyNameArrayRef retained = JSPropertyNameArrayRetain(original);
    assert(retained == original);
    JSPropertyNameArrayRelease(original);
    JSStringRef borrowed = JSPropertyNameArrayGetNameAtIndex(retained, 7);
    assert(borrowed && JSStringIsEqual(borrowed, key));
    dump_names(retained);

    assert(JSObjectDeleteProperty(ctx, obj, key, NULL));
    JSStringRelease(key);
    assert(erase(ctx, obj, "length") && !erase(ctx, obj, "y"));
    set(ctx, obj, "length", value, 0);
    set(ctx, obj, "z", obj, kJSPropertyAttributeDontEnum);
    set(ctx, obj, "1", obj, 0);
    compare_keys(ctx, obj);
    JSPropertyNameArrayRef late = JSObjectCopyPropertyNames(ctx, obj);
    assert(erase(ctx, obj, "1"));

    JSObjectRef arr = JSObjectMakeArray(ctx, 0, NULL, NULL);
    set(ctx, arr, "other", value, 0);
    set(ctx, arr, "2", value, kJSPropertyAttributeDontEnum);
    JSObjectSetPropertyAtIndex(ctx, arr, UINT32_MAX, value, NULL);
    JSObjectSetPropertyAtIndex(ctx, arr, UINT32_MAX - 1, value, NULL);
    JSObjectSetPropertyAtIndex(ctx, arr, 1, value, NULL);
    compare_keys(ctx, arr);
    set(ctx, arr, "length", JSValueMakeNumber(ctx, 2), 0);
    compare_keys(ctx, arr);
    JSValueRef text = evaluate(ctx, "'\\ud83d\\ude00\\0\\udfff'", false);
    compare_keys(ctx, JSValueToObject(ctx, text, NULL));
    compare_keys(ctx, object(ctx, evaluate(ctx, "{let a=[,undefined,,1]; a.x=0; a;}", false)));
    JSStringRef json = JSStringCreateWithUTF8CString("{\"b\":1,\"4\":1,\"a\":2,\"b\":3}");
    compare_keys(ctx, object(ctx, JSValueMakeFromJSONString(ctx, json)));
    JSStringRelease(json);
#ifdef RUST_SUBSET
    JSGlobalContextRef other = JSGlobalContextCreate(NULL);
    assert(!JSObjectCopyPropertyNames(other, obj));
    assert(!JSObjectCopyPropertyNames(ctx, (JSObjectRef)value));
    assert(!JSPropertyNameArrayRetain((JSPropertyNameArrayRef)obj));
    assert(!JSPropertyNameArrayGetNameAtIndex((JSPropertyNameArrayRef)ctx, 0));
    JSGlobalContextRelease(other);
#endif
    JSValueUnprotect(ctx, obj);
    JSGlobalContextRelease(ctx);

    dump_names(retained);
    dump_names(late);
    assert(JSPropertyNameArrayGetNameAtIndex(retained, 7) == borrowed);
    JSStringRef saved = JSStringRetain(borrowed);
    JSPropertyNameArrayRelease(retained);
    JSPropertyNameArrayRelease(late);
    JSContextGroupRelease(group);
#ifdef RUST_SUBSET
    assert(!JSPropertyNameArrayRetain(retained));
    assert(!JSPropertyNameArrayGetCount(retained));
    assert(!JSPropertyNameArrayGetNameAtIndex(retained, 0));
#endif
    assert(JSStringGetLength(saved) == 4);
    for (size_t i = 0; i < 4; ++i)
        assert(JSStringGetCharactersPtr(saved)[i] == raw[i]);
    JSStringRelease(saved);
}

void compare_prototypes(void)
{
    JSGlobalContextRef ctx = JSGlobalContextCreate(NULL);
    JSObjectRef base = JSObjectMake(ctx, NULL, NULL);
    JSObjectRef root = object(ctx, JSObjectGetPrototype(ctx, base));
    JSObjectRef array = JSObjectMakeArray(ctx, 0, NULL, NULL);
    JSObjectRef arrayRoot = object(ctx, JSObjectGetPrototype(ctx, array));
    assert(JSValueIsArray(ctx, arrayRoot));
    assert(JSObjectGetPrototype(ctx, arrayRoot) == root);
    JSValueRef nil = JSValueMakeNull(ctx);
    assert(nil && JSObjectGetPrototype(ctx, root) == nil);
    assert(evaluate(ctx, "Object.getPrototypeOf({})", false) == root);
    assert(evaluate(ctx, "Object.getPrototypeOf([])", false) == arrayRoot);
    JSStringRef json = JSStringCreateWithUTF8CString("{\"list\":[]}");
    JSObjectRef parsed = object(ctx, JSValueMakeFromJSONString(ctx, json));
    JSStringRelease(json);
    assert(JSObjectGetPrototype(ctx, parsed) == root);
    assert(JSObjectGetPrototype(ctx, object(ctx, get(ctx, parsed, "list", true))) == arrayRoot);

    JSObjectRef child = object(ctx, evaluate(ctx,
        "{let p={v:1,2:7}; let c={['__proto__']:6,alias:p}; Object.setPrototypeOf(c,p); c;}", false));
    JSObjectRef parent = object(ctx, get(ctx, child, "alias", true));
    assert(JSObjectGetPrototype(ctx, child) == parent);
    assert(JSObjectGetPrototype(ctx, parent) == root);
    assert(JSValueToNumber(ctx, get(ctx, child, "__proto__", true), NULL) == 6);
    assert(JSValueToNumber(ctx, at(ctx, child, 2, true), NULL) == 7);
    JSValueRef one = JSValueMakeNumber(ctx, 1);
    JSValueRef two = JSValueMakeNumber(ctx, 2);
    set(ctx, parent, "v", two, 0);
    assert(get(ctx, child, "v", true) == two);
    set(ctx, child, "v", one, kJSPropertyAttributeReadOnly | kJSPropertyAttributeDontEnum);
    assert(get(ctx, parent, "v", true) == two);
    compare_keys(ctx, child);
    set(ctx, child, "v", two, 0);
    assert(get(ctx, child, "v", true) == two);
    assert(erase(ctx, child, "v") && erase(ctx, child, "v"));
    set(ctx, parent, "v", one, 0);
    assert(get(ctx, child, "v", true) == one);

    set(ctx, base, "locked", one, kJSPropertyAttributeReadOnly);
    set(ctx, base, "0", two, kJSPropertyAttributeReadOnly);
    set(ctx, base, "hidden", one, 0);
    set(ctx, base, "2", one, 0);
    set(ctx, base, "missing", JSValueMakeUndefined(ctx), 0);
    set(ctx, parent, "hidden", two, kJSPropertyAttributeDontEnum);
    JSObjectSetPrototype(ctx, parent, base);
    JSObjectSetPrototype(ctx, base, child);
    JSObjectSetPrototype(ctx, base, base);
    assert(JSObjectGetPrototype(ctx, base) == root);
    assert(JSObjectGetPrototype(ctx, parent) == base);
    set(ctx, child, "locked", two, kJSPropertyAttributeDontDelete);
    assert(get(ctx, child, "locked", true) == one);
    assert(JSValueIsUndefined(ctx, get(ctx, child, "missing", true)));
    assert(get(ctx, child, "hidden", true) == two);
    compare_keys(ctx, child);
    dump_graph(ctx, child);

    JSObjectSetPrototype(ctx, array, base);
    JSObjectSetPropertyAtIndex(ctx, array, 0, one, NULL);
    assert(JSValueToNumber(ctx, get(ctx, array, "length", true), NULL) == 0);
    assert(at(ctx, array, 0, true) == two);
    JSObjectSetPropertyAtIndex(ctx, array, 2, two, NULL);
    assert(at(ctx, array, 2, true) == two && at(ctx, base, 2, true) == one);
    compare_keys(ctx, array);
    dump_graph(ctx, array);
    JSObjectSetPrototype(ctx, array, one);
    assert(JSObjectGetPrototype(ctx, array) == nil && JSValueIsArray(ctx, array));
    at(ctx, array, 0, false);
    dump_graph(ctx, array);

    JSObjectRef frozen = object(ctx, evaluate(ctx,
        "throw Object.create(Object.freeze({locked:1}))", true));
    set(ctx, frozen, "locked", two, 0);
    assert(get(ctx, frozen, "locked", true) == one);
    JSObjectSetPrototype(ctx, frozen, nil);
    get(ctx, frozen, "locked", false);
    JSObjectRef bare = object(ctx, evaluate(ctx, "Object.create(null)", false));
    assert(JSObjectGetPrototype(ctx, bare) == nil);
    JSObjectSetPrototype(ctx, bare, child);
    JSPropertyNameArrayRef snapshot = JSObjectCopyPropertyNames(ctx, bare);
    JSObjectSetPrototype(ctx, bare, NULL);
    assert(JSObjectGetPrototype(ctx, bare) == nil);
    get(ctx, bare, "v", false);
    assert(get(ctx, base, "__proto__", true) == root);
    assert(get(ctx, root, "__proto__", true) == nil);
    get(ctx, bare, "__proto__", false);
    set(ctx, bare, "__proto__", one, 0);
    JSObjectSetPrototype(ctx, bare, base);
    assert(get(ctx, bare, "__proto__", true) == one);
    assert(erase(ctx, bare, "__proto__"));
    assert(get(ctx, bare, "__proto__", true) == base);
    set(ctx, bare, "__proto__", two, 0);
    assert(JSObjectGetPrototype(ctx, bare) == base);
    set(ctx, bare, "__proto__", child, 0);
    assert(JSObjectGetPrototype(ctx, bare) == child);
    set(ctx, root, "shared", two, 0);
    assert(get(ctx, parsed, "shared", true) == two);
    JSObjectSetPrototype(ctx, root, array);
    assert(JSObjectGetPrototype(ctx, root) == nil);
    assert(erase(ctx, root, "__proto__"));
    get(ctx, base, "__proto__", false);
    dump_names(snapshot);
    JSPropertyNameArrayRelease(snapshot);
#ifdef RUST_SUBSET
    JSGlobalContextRef other = JSGlobalContextCreate(NULL);
    JSObjectRef foreign = JSObjectMake(other, NULL, NULL);
    assert(!JSObjectGetPrototype(other, child));
    assert(!JSObjectGetPrototype(ctx, NULL));
    JSObjectSetPrototype(ctx, child, foreign);
    JSObjectSetPrototype(ctx, foreign, child);
    assert(JSObjectGetPrototype(ctx, child) == parent);
    JSObjectRef boxed = JSValueToObject(ctx, one, NULL);
    JSObjectSetPrototype(ctx, child, boxed);
    // A wrapper belongs to the realm, as in the reference: it has Number.prototype and may be one.
    assert(JSObjectGetPrototype(ctx, boxed) && JSObjectGetPrototype(ctx, child) == boxed);
    JSGlobalContextRelease(other);
#endif
    JSGlobalContextRelease(ctx);
}

void compare_groups(void)
{
    JSContextGroupRef group = JSContextGroupCreate();
    assert(group && JSContextGroupRetain(group) == group);
    JSGlobalContextRef a = JSGlobalContextCreateInGroup(group, NULL);
    JSContextGroupRelease(group);
    assert(a && JSContextGetGroup(a) == group && JSContextGetGlobalContext(a) == a);
    JSContextGroupRelease(group);

    // The only remaining owner is a context. Both getters return borrowed handles.
    JSGlobalContextRef b = JSGlobalContextCreateInGroup(JSContextGetGroup(a), NULL);
    assert(b && b != a && JSContextGetGroup(b) == group);
    assert(JSGlobalContextRetain(JSContextGetGlobalContext(b)) == b);
    JSGlobalContextRelease(b);
    JSGlobalContextRef separate = JSGlobalContextCreateInGroup(NULL, NULL);
    JSGlobalContextRef another = JSGlobalContextCreate(NULL);
    assert(JSContextGetGroup(separate) && JSContextGetGroup(another));
    assert(JSContextGetGroup(separate) != JSContextGetGroup(another));
    assert(JSContextGetGroup(separate) != group && JSContextGetGroup(another) != group);

    JSObjectRef shared = object(a, evaluate(a, "let groupLocal={x:1, child:[7]}; groupLocal", false));
    assert(JSValueToBoolean(b, evaluate(b, "typeof groupLocal === 'undefined'", false)));
    // A context keeps its global lexical bindings across evaluations.
    assert(JSValueToBoolean(a, evaluate(a, "typeof groupLocal === 'object'", false)));
    JSObjectRef rootA = object(b, JSObjectGetPrototype(b, shared));
    JSObjectRef rootB = object(b, evaluate(b, "Object.getPrototypeOf({})", false));
    assert(rootA != rootB && JSObjectGetPrototype(a, shared) == rootA);
    JSValueRef symbol = JSValueMakeSymbol(a, NULL);
    JSValueRef text = evaluate(a, "throw 'a\\0\\ud800'", true);
    JSValueRef args[] = { shared, symbol, text };
    JSObjectRef array = JSObjectMakeArray(b, 3, args, NULL);
    assert(array && JSValueIsArray(a, array));
    JSValueProtect(a, array);
    assert(at(a, array, 0, true) == shared);
    assert(JSValueIsSymbol(b, symbol) && JSValueIsStrictEqual(b, at(b, array, 1, true), symbol));
    assert(JSValueIsString(b, text));
    JSValueRef n = JSValueMakeNumber(b, 37);
    set(b, shared, "x", n, 0);
    assert(get(a, shared, "x", true) == n);
    set(b, rootA, "inherited", n, 0);
    assert(get(a, shared, "inherited", true) == n);
    get(a, rootB, "inherited", false);
#ifdef RUST_SUBSET
    // Exchanging cells between unrelated native groups is undefined.
    assert(!JSValueIsObject(separate, shared) && !JSValueIsString(another, text));
    assert(!JSObjectMakeArray(separate, 3, args, NULL));
    assert(!JSGlobalContextCreateInGroup(group, (JSClassRef)shared));
    assert(!JSGlobalContextCreateInGroup((JSContextGroupRef)b, NULL));
    assert(!JSContextGetGroup((JSContextRef)group));
    assert(!JSContextGetGlobalContext((JSContextRef)shared));
#endif
    JSGlobalContextRelease(separate);
    JSGlobalContextRelease(another);
    JSGlobalContextRelease(a);
    assert(JSObjectGetPrototype(b, shared) == rootA);
    JSObjectSetPrototype(b, rootA, rootB);
    assert(JSValueIsNull(b, JSObjectGetPrototype(b, rootA)));
    assert(get(b, shared, "inherited", true) == n);

    // Retain a borrowed group across a period with no live global contexts.
    JSContextGroupRef keep = JSContextGroupRetain(JSContextGetGroup(b));
    assert(keep == group);
    JSGlobalContextRelease(b);
    JSGlobalContextRef c = JSGlobalContextCreateInGroup(keep, NULL);
    JSContextGroupRelease(keep);
    assert(c && JSContextGetGroup(c) == group && JSContextGetGlobalContext(c) == c);
    assert(JSObjectGetPrototype(c, shared) == rootA);
    assert(at(c, array, 0, true) == shared && JSValueIsArray(c, get(c, shared, "child", true)));
    assert(JSValueIsStrictEqual(c, symbol, at(c, array, 1, true)));
    JSStringRef copy = JSValueToStringCopy(c, at(c, array, 2, true), NULL);
    assert(copy && JSStringGetLength(copy) == 3);
    const JSChar *units = JSStringGetCharactersPtr(copy);
    printf("group %.0f %.0f %04x %04x %04x\n", JSValueToNumber(c, get(c, shared, "x", true), NULL),
        JSValueToNumber(c, get(c, shared, "inherited", true), NULL), units[0], units[1], units[2]);
    JSStringRelease(copy);
    JSValueUnprotect(c, array);
    JSGlobalContextRelease(c);
#ifdef RUST_SUBSET
    assert(!JSContextGroupRetain(group));
    assert(!JSGlobalContextCreateInGroup(group, NULL));
    assert(!JSContextGetGroup(c) && !JSContextGetGlobalContext(c));
#endif
}

static JSValueRef regex_text(JSContextRef ctx, const char *text)
{
    JSStringRef string = JSStringCreateWithUTF8CString(text);
    JSValueRef value = JSValueMakeString(ctx, string);
    JSStringRelease(string);
    return value;
}

static JSObjectRef make_regex(JSContextRef ctx, size_t count, const JSValueRef args[])
{
    JSValueRef sentinel = JSValueMakeNull(ctx);
    JSValueRef ex = sentinel;
    JSObjectRef result = JSObjectMakeRegExp(ctx, count, args, &ex);
    assert(result && ex == sentinel && object(ctx, result) == result);
    return result;
}

static void regex_string(JSContextRef ctx, JSValueRef value)
{
    JSStringRef text = JSValueToStringCopy(ctx, value, NULL);
    assert(text);
    printf(" %zu:", JSStringGetLength(text));
    const JSChar *p = JSStringGetCharactersPtr(text);
    for (size_t i = 0; i < JSStringGetLength(text); ++i)
        printf("%04x", (unsigned)p[i]);
    JSStringRelease(text);
}

static void dump_regex(JSContextRef ctx, JSObjectRef re)
{
    assert(!JSValueIsDate(ctx, re) && !JSValueIsArray(ctx, re));
    JSValueRef ex = NULL;
    assert(isnan(JSValueToNumber(ctx, re, &ex)) && !ex);
    JSStringRef text = JSValueToStringCopy(ctx, re, &ex);
    assert(text && !ex && JSValueIsEqual(ctx, re, JSValueMakeString(ctx, text), &ex) && !ex);
    JSStringRelease(text);
    printf("regexp");
    regex_string(ctx, re);
    regex_string(ctx, get(ctx, re, "source", true));
    regex_string(ctx, get(ctx, re, "flags", true));
    regex_string(ctx, get(ctx, re, "lastIndex", true));
    const char *names[] = { "hasIndices", "global", "ignoreCase", "multiline", "dotAll", "unicode", "unicodeSets", "sticky" };
    putchar(' ');
    for (size_t i = 0; i < sizeof names / sizeof *names; ++i) {
        JSValueRef flag = get(ctx, re, names[i], true);
        assert(JSValueIsBoolean(ctx, flag));
        putchar(JSValueToBoolean(ctx, flag) ? '1' : '0');
    }
    putchar('\n');
}

void compare_regexps(void)
{
    JSGlobalContextRef ctx = JSGlobalContextCreate(NULL);
    JSObjectRef empty = make_regex(ctx, 0, NULL);
    dump_regex(ctx, empty);
    JSObjectRef proto = object(ctx, JSObjectGetPrototype(ctx, empty));
    JSStringRef proto_text = JSValueToStringCopy(ctx, proto, NULL);
    assert(proto_text && JSStringIsEqualToUTF8CString(proto_text, "/(?:)/"));
    JSStringRelease(proto_text);
    assert(JSValueIsUndefined(ctx, get(ctx, proto, "global", true)));
    assert(JSValueIsStrictEqual(ctx, get(ctx, proto, "source", true), get(ctx, empty, "source", true)));
    JSValueRef arg = JSValueMakeUndefined(ctx);
    dump_regex(ctx, make_regex(ctx, 1, &arg));
    arg = JSValueMakeNull(ctx);
    dump_regex(ctx, make_regex(ctx, 1, &arg));
    arg = JSValueMakeNumber(ctx, -42);
    dump_regex(ctx, make_regex(ctx, 1, &arg));

    const JSChar raw[] = { '/', '[', '/', ']', '\\', '/', '\n', '\r', 0x2028, '\\', 0x2029, 0xd800, 0, 0xdc00 };
    JSStringRef pattern = JSStringCreateWithCharacters(raw, sizeof raw / sizeof *raw);
    JSValueRef args[] = { JSValueMakeString(ctx, pattern), regex_text(ctx, "ysmidg"), JSValueMakeSymbol(ctx, NULL) };
    JSStringRelease(pattern);
    JSObjectRef re = make_regex(ctx, 3, args);
    assert(JSObjectGetPrototype(ctx, re) == proto);
    dump_regex(ctx, re);
    set(ctx, re, "lastIndex", JSValueMakeNumber(ctx, -2.5), kJSPropertyAttributeReadOnly);
    set(ctx, re, "source", arg, 0);
    set(ctx, re, "global", arg, 0);
    assert(erase(ctx, re, "flags") && !erase(ctx, re, "lastIndex"));
    dump_regex(ctx, re);
    set(ctx, re, "lastIndex", re, 0);
    assert(get(ctx, re, "lastIndex", true) == re);
    compare_keys(ctx, re);
    dump_graph(ctx, re);
    args[0] = re;
    args[1] = JSValueMakeUndefined(ctx);
    JSObjectRef copy = make_regex(ctx, 2, args);
    assert(copy != re && !JSValueIsStrictEqual(ctx, copy, re));
    dump_regex(ctx, copy);
    args[1] = regex_text(ctx, "im");
    dump_regex(ctx, make_regex(ctx, 2, args));

    const char *bad[][2] = { { "(", "" }, { "[a", "g" }, { "a", "gg" }, { "a", "z" }, { "a", "uv" }, { "[z-a]", "" } };
    for (size_t i = 0; i < sizeof bad / sizeof *bad; ++i) {
        JSValueRef invalid[] = { regex_text(ctx, bad[i][0]), regex_text(ctx, bad[i][1]) };
        JSValueRef ex = NULL;
        assert(!JSObjectMakeRegExp(ctx, 2, invalid, &ex) && ex && JSValueIsObject(ctx, ex));
        assert(!JSObjectMakeRegExp(ctx, 2, invalid, NULL));
    }
    JSValueRef ex = NULL;
    assert(!JSObjectMakeRegExp(ctx, 1, &args[2], &ex) && ex);
    JSObjectRef pair = object(ctx, evaluate(ctx,
        "{let r=/(a+)/gi; r.test('BAAa'); r.tag=42; [r,r];}", false));
    JSValueProtect(ctx, pair);
    JSObjectRef snap = object(ctx, at(ctx, pair, 0, true));
    assert(JSObjectGetPrototype(ctx, snap) == proto && at(ctx, pair, 1, true) == snap);
    assert(JSValueToNumber(ctx, get(ctx, snap, "lastIndex", true), NULL) == 4);
    dump_regex(ctx, snap);
    compare_keys(ctx, snap);
    dump_graph(ctx, pair);
    JSObjectRef thrown = object(ctx, evaluate(ctx,
        "{let r=new RegExp('a/b[/]c\\n','iy'); r.lastIndex='later'; throw r;}", true));
    dump_regex(ctx, thrown);

    JSGlobalContextRef peer = JSGlobalContextCreateInGroup(JSContextGetGroup(ctx), NULL);
    JSGlobalContextRelease(ctx);
    set(peer, snap, "lastIndex", JSValueMakeNumber(peer, 9), 0);
    assert(get(peer, object(peer, at(peer, pair, 1, true)), "lastIndex", true) == JSValueMakeNumber(peer, 9));
    dump_regex(peer, snap);
    JSValueRef input = snap;
    JSObjectRef sibling = make_regex(peer, 1, &input);
    assert(JSObjectGetPrototype(peer, sibling) != JSObjectGetPrototype(peer, snap));
    dump_regex(peer, sibling);
#ifdef RUST_SUBSET
    JSGlobalContextRef foreign = JSGlobalContextCreate(NULL);
    ex = NULL;
    assert(!JSObjectMakeRegExp(foreign, 1, &input, &ex) && ex);
    assert(!JSObjectMakeRegExp(peer, 1, NULL, NULL));
    assert(!JSObjectMakeRegExp(peer, SIZE_MAX, NULL, NULL));
    JSGlobalContextRelease(foreign);
#endif
    JSValueUnprotect(peer, pair);
    JSGlobalContextRelease(peer);
}
