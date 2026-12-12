// SPDX-License-Identifier: BSD-3-Clause
// Run in separate processes against the pinned headers and each library.
#include <JavaScriptCore/JavaScript.h>
#include <JavaScriptCore/JSTypedArray.h>
#include <assert.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

static JSValueRef get(JSContextRef c, JSObjectRef o, const char *key)
{
    JSStringRef name = JSStringCreateWithUTF8CString(key);
    assert(JSObjectHasProperty(c, o, name));
    JSValueRef ex = NULL;
    JSValueRef v = JSObjectGetProperty(c, o, name, &ex);
    JSStringRelease(name);
    assert(v && !ex);
    return v;
}

static JSValueRef at(JSContextRef c, JSObjectRef o, unsigned i)
{
    JSValueRef ex = NULL;
    JSValueRef result = JSObjectGetPropertyAtIndex(c, o, i, &ex);
    assert(result && !ex);
    return result;
}

static void put(JSContextRef c, JSObjectRef o, unsigned i, JSValueRef value)
{
    JSValueRef ex = NULL;
    JSObjectSetPropertyAtIndex(c, o, i, value, &ex);
    assert(!ex);
}

static void dump(JSStringRef text)
{
    char output[512];
    size_t written = JSStringGetUTF8CString(text, output, sizeof output);
    assert(written && written < sizeof output);
    printf(" %s", output);
    JSStringRelease(text);
}

static void inspect(JSContextRef c, JSObjectRef v)
{
    JSValueRef ex = JSValueMakeNull(c);
    JSValueRef sentinel = ex;
    JSTypedArrayType kind = JSValueGetTypedArrayType(c, v, &ex);
    size_t count = JSObjectGetTypedArrayLength(c, v, &ex);
    size_t size = JSObjectGetTypedArrayByteLength(c, v, &ex);
    size_t offset = JSObjectGetTypedArrayByteOffset(c, v, &ex);
    JSObjectRef b = JSObjectGetTypedArrayBuffer(c, v, &ex);
    assert(b && b == get(c, v, "buffer") && b == JSObjectGetTypedArrayBuffer(c, v, NULL));
    assert(JSValueGetTypedArrayType(c, b, &ex) == kJSTypedArrayTypeArrayBuffer);
    size_t total = JSObjectGetArrayBufferByteLength(c, b, &ex);
    assert(!JSValueIsArray(c, v) && !JSValueIsArray(c, b) && ex == sentinel);
    assert(JSValueToUInt64(c, get(c, v, "length"), NULL) == count);
    assert(JSValueToUInt64(c, get(c, v, "byteLength"), NULL) == size);
    assert(JSValueToUInt64(c, get(c, v, "byteOffset"), NULL) == offset);
    assert(JSValueToUInt64(c, get(c, b, "byteLength"), NULL) == total);
    assert(JSValueToUInt64(c, get(c, v, "BYTES_PER_ELEMENT"), NULL) * count == size);
    printf("typed %d %zu %zu %zu %zu ", (int)kind, count, size, offset, total);
    const unsigned char *base = JSObjectGetTypedArrayBytesPtr(c, v, &ex);
    assert(base && ex == sentinel && !((uintptr_t)base % 8));
    for (size_t i = 0; i < total; ++i)
        printf("%02x", base[i]);
    dump(JSValueToStringCopy(c, v, &ex));
    assert(ex == sentinel);
    JSStringRef json = JSValueCreateJSONString(c, v, 0, &ex);
    if (count && (kind == kJSTypedArrayTypeBigInt64Array || kind == kJSTypedArrayTypeBigUint64Array))
        assert(!json && ex && JSValueIsObject(c, ex));
    else {
        assert(json && !ex);
        dump(json);
    }
    putchar('\n');
}

static void kinds(JSContextRef c)
{
    const JSTypedArrayType types[] = {
        kJSTypedArrayTypeInt8Array, kJSTypedArrayTypeInt16Array, kJSTypedArrayTypeInt32Array,
        kJSTypedArrayTypeUint8Array, kJSTypedArrayTypeUint8ClampedArray, kJSTypedArrayTypeUint16Array,
        kJSTypedArrayTypeUint32Array, kJSTypedArrayTypeFloat32Array, kJSTypedArrayTypeFloat64Array,
        kJSTypedArrayTypeBigInt64Array, kJSTypedArrayTypeBigUint64Array
    };
    for (size_t i = 0; i < sizeof types / sizeof *types; ++i) {
        JSValueRef ex = NULL;
        JSObjectRef v = JSObjectMakeTypedArray(c, types[i], 4, &ex);
        assert(v && !ex && JSValueGetTypedArrayType(c, v, NULL) == types[i]);
        JSValueProtect(c, v);
        size_t bytes = JSObjectGetTypedArrayByteLength(c, v, NULL);
        const unsigned char *data = JSObjectGetTypedArrayBytesPtr(c, v, NULL);
        for (size_t j = 0; j < bytes; ++j)
            assert(!data[j]);
        bool big = types[i] == kJSTypedArrayTypeBigInt64Array || types[i] == kJSTypedArrayTypeBigUint64Array;
        const double numbers[] = { -1.5, 2.5, 3.5, 4294967297. };
        const uint64_t integers[] = { UINT64_MAX, 1ULL << 63, 9007199254740993ULL, 3 };
        for (unsigned j = 0; j < 4; ++j) {
            put(c, v, j, big ? JSBigIntCreateWithUInt64(c, integers[j], NULL) : JSValueMakeNumber(c, numbers[j]));
            if (big)
                assert(JSValueToUInt64(c, at(c, v, j), NULL) == integers[j]);
        }
        JSObjectSetPropertyAtIndex(c, v, 1, big ? JSValueMakeNumber(c, 0) : JSBigIntCreateWithInt64(c, 0, NULL), &ex);
        assert(ex && JSValueIsObject(c, ex));
        assert(JSValueIsUndefined(c, at(c, v, 4)));
        JSPropertyNameArrayRef names = JSObjectCopyPropertyNames(c, v);
        assert(JSPropertyNameArrayGetCount(names) == 4);
        JSPropertyNameArrayRelease(names);
        JSStringRef index = JSStringCreateWithUTF8CString("1");
        assert(!JSObjectDeleteProperty(c, v, index, NULL));
        JSStringRelease(index);
        inspect(c, v);
        JSValueUnprotect(c, v);
    }
}

static void buffers(JSContextRef c)
{
    JSObjectRef bytes = JSObjectMakeTypedArray(c, kJSTypedArrayTypeUint8Array, 15, NULL);
    JSObjectRef b = JSObjectGetTypedArrayBuffer(c, bytes, NULL);
    JSObjectRef words = JSObjectMakeTypedArrayWithArrayBuffer(c, kJSTypedArrayTypeUint32Array, b, NULL);
    JSObjectRef part = JSObjectMakeTypedArrayWithArrayBufferAndOffset(c, kJSTypedArrayTypeUint16Array, b, 4, 3, NULL);
    assert(words && part && JSObjectGetTypedArrayLength(c, words, NULL) == 3);
    assert(JSObjectGetTypedArrayBuffer(c, part, NULL) == b);
    unsigned char *raw = JSObjectGetArrayBufferBytesPtr(c, b, NULL);
    for (unsigned i = 0; i < 15; ++i)
        raw[i] = (unsigned char)i;
    // A fresh pointer is required after each API call, even for aliases.
    raw = JSObjectGetTypedArrayBytesPtr(c, part, NULL);
    assert(raw[0] == 0 && raw[4] == 4 && raw[14] == 14);
    raw[5] = 0x23;
    assert(JSValueToUInt32(c, at(c, part, 0), NULL) == 0x2304);
    put(c, words, 2, JSValueMakeNumber(c, 0xabcdef01));
    assert(JSValueToUInt32(c, at(c, part, 2), NULL) == 0xef01);
    inspect(c, part);
    inspect(c, words);
    inspect(c, JSObjectMakeTypedArray(c, kJSTypedArrayTypeFloat64Array, 0, NULL));
    inspect(c, JSObjectMakeTypedArrayWithArrayBufferAndOffset(c, kJSTypedArrayTypeUint8Array, b, 15, 0, NULL));

    JSValueRef ex = JSValueMakeNull(c);
    JSValueRef sentinel = ex;
    assert(!JSObjectMakeTypedArray(c, kJSTypedArrayTypeNone, 1, &ex));
    assert(!JSObjectMakeTypedArray(c, kJSTypedArrayTypeArrayBuffer, 1, &ex));
    assert(!JSObjectGetTypedArrayBytesPtr(c, b, &ex) && !JSObjectGetArrayBufferBytesPtr(c, part, &ex));
    assert(!JSObjectGetTypedArrayLength(c, b, &ex) && !JSObjectGetArrayBufferByteLength(c, part, &ex));
    assert(!JSObjectGetTypedArrayBuffer(c, b, &ex) && ex == sentinel);
    assert(JSValueGetTypedArrayType(c, sentinel, &ex) == kJSTypedArrayTypeNone);
    assert(!JSObjectMakeTypedArrayWithArrayBuffer(c, kJSTypedArrayTypeInt8Array, part, &ex));
    assert(ex && ex != sentinel);
    const size_t ranges[][2] = { { 1, 1 }, { 14, 1 }, { 16, 0 }, { 0, 8 } };
    for (size_t i = 0; i < sizeof ranges / sizeof *ranges; ++i) {
        ex = NULL;
        assert(!JSObjectMakeTypedArrayWithArrayBufferAndOffset(c, kJSTypedArrayTypeInt16Array, b, ranges[i][0], ranges[i][1], &ex));
        assert(ex && JSValueIsObject(c, ex));
    }
}

void compare_typed(void)
{
    JSGlobalContextRef ctx = JSGlobalContextCreate(NULL);
    kinds(ctx);
    buffers(ctx);
    JSStringRef script = JSStringCreateWithUTF8CString(
        "{let b=new ArrayBuffer(16); let a=new Uint8Array(b); let v=new Uint16Array(b, 2, 3);"
        " a[2]=42; v.tag=7; [b,a,v,a];}");
    JSValueRef ex = NULL;
    JSValueRef result = JSEvaluateScript(ctx, script, NULL, NULL, 1, &ex);
    JSStringRelease(script);
    assert(result && !ex);
    JSValueProtect(ctx, result);
    JSGlobalContextRef peer = JSGlobalContextCreateInGroup(JSContextGetGroup(ctx), NULL);
    JSGlobalContextRelease(ctx);
    JSObjectRef root = JSValueToObject(peer, result, NULL);
    JSObjectRef b = JSValueToObject(peer, at(peer, root, 0), NULL);
    JSObjectRef a = JSValueToObject(peer, at(peer, root, 1), NULL);
    JSObjectRef v = JSValueToObject(peer, at(peer, root, 2), NULL);
    assert(a == at(peer, root, 3) && JSObjectGetTypedArrayBuffer(peer, a, NULL) == b);
    assert(JSObjectGetTypedArrayBuffer(peer, v, NULL) == b);
    assert(JSValueToUInt32(peer, at(peer, v, 0), NULL) == 42);
    JSObjectRef alias = JSObjectMakeTypedArrayWithArrayBuffer(peer, kJSTypedArrayTypeUint8Array, b, NULL);
    assert(alias && alias != a);
    put(peer, alias, 3, JSValueMakeNumber(peer, 1));
    assert(JSValueToUInt32(peer, at(peer, v, 0), NULL) == 298);
    inspect(peer, v);
#ifdef RUST_SUBSET
    JSGlobalContextRef foreign = JSGlobalContextCreate(NULL);
    assert(!JSObjectGetArrayBufferBytesPtr(foreign, b, NULL));
    assert(!JSObjectGetTypedArrayBytesPtr(foreign, a, NULL));
    assert(!JSObjectMakeTypedArrayWithArrayBuffer(foreign, kJSTypedArrayTypeInt8Array, b, &ex) && ex);
    ex = NULL;
    assert(!JSObjectMakeTypedArray(peer, kJSTypedArrayTypeFloat64Array, SIZE_MAX, &ex) && ex);
    JSGlobalContextRelease(foreign);
#endif
    JSValueUnprotect(peer, result);
    JSGlobalContextRelease(peer);
}
