// SPDX-License-Identifier: BSD-3-Clause
// Link separately to each library with the pinned public C headers.
#include <JavaScriptCore/JavaScript.h>
#include <JavaScriptCore/JSTypedArray.h>
#include <assert.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

struct Record {
    void *expected;
    unsigned calls;
    bool allocated;
};

static void dispose(void *bytes, void *context)
{
    struct Record *record = context;
    assert(record && !record->calls && bytes == record->expected);
    ++record->calls;
    if (record->allocated)
        free(bytes);
}

static unsigned null_context_calls;
static unsigned char empty;

static void dispose_empty(void *bytes, void *context)
{
    assert(!context && bytes == &empty);
    ++null_context_calls;
#ifdef RUST_SUBSET
    // Final group release must unlock both registries before calling out.
    JSGlobalContextRef nested = JSGlobalContextCreate(NULL);
    assert(nested && JSObjectMake(nested, NULL, NULL));
    JSGlobalContextRelease(nested);
#endif
}

static JSValueRef get(JSContextRef ctx, JSValueRef value, const char *key)
{
    JSValueRef ex = NULL;
    JSObjectRef obj = JSValueToObject(ctx, value, &ex);
    assert(obj && !ex);
    JSStringRef name = JSStringCreateWithUTF8CString(key);
    JSValueRef result = JSObjectGetProperty(ctx, obj, name, &ex);
    JSStringRelease(name);
    assert(result && !ex);
    return result;
}

static void detached_error(JSContextRef ctx, JSValueRef ex)
{
    assert(ex && JSValueIsObject(ctx, ex));
    JSValueProtect(ctx, ex);
    JSStringRef name = JSValueToStringCopy(ctx, get(ctx, ex, "name"), NULL);
    assert(name && JSStringIsEqualToUTF8CString(name, "TypeError"));
    JSStringRelease(name);
    JSStringRef message = JSValueToStringCopy(ctx, get(ctx, ex, "message"), NULL);
    char text[128];
    size_t count = JSStringGetUTF8CString(message, text, sizeof text);
    assert(count && count < sizeof text);
    printf("detached %s\n", text);
    JSStringRelease(message);
    JSValueUnprotect(ctx, ex);
}

static void failures(JSGlobalContextRef ctx, struct Record *detached, struct Record *ignored)
{
    JSValueRef sentinel = JSValueMakeNull(ctx);
    JSValueRef ex = sentinel;
    assert(!JSObjectMakeTypedArrayWithBytesNoCopy(ctx, kJSTypedArrayTypeNone, &empty, 1, dispose, ignored, &ex));
    assert(!JSObjectMakeTypedArrayWithBytesNoCopy(ctx, kJSTypedArrayTypeArrayBuffer, &empty, 1, dispose, ignored, &ex));
    assert(ex == sentinel && !ignored->calls);
#ifdef RUST_SUBSET
    // These cases would violate native context, enum or span requirements.
    assert(!JSObjectMakeArrayBufferWithBytesNoCopy(NULL, &empty, 1, dispose, ignored, &ex));
    assert(!JSObjectMakeTypedArrayWithBytesNoCopy(NULL, kJSTypedArrayTypeUint8Array, &empty, 1, dispose, ignored, &ex));
    assert(ex == sentinel && !ignored->calls);
    struct Record bad_base = {0}, bad_view = {0}, unknown = { &empty, 0, false };
    assert(!JSObjectMakeArrayBufferWithBytesNoCopy(ctx, NULL, 1, dispose, &bad_base, &ex));
    assert(bad_base.calls == 1 && ex != sentinel && JSValueIsObject(ctx, ex));
    assert(!JSObjectMakeTypedArrayWithBytesNoCopy(ctx, kJSTypedArrayTypeUint16Array, NULL, 2, dispose, &bad_view, NULL));
    assert(bad_view.calls == 1);
    ex = sentinel;
    assert(!JSObjectMakeTypedArrayWithBytesNoCopy(ctx, (JSTypedArrayType)99, &empty, 1, dispose, &unknown, &ex));
    assert(unknown.calls == 1 && ex != sentinel && JSValueIsObject(ctx, ex));
    ex = sentinel;
#endif

    struct Record failed = {0};
    assert(!JSObjectMakeTypedArrayWithBytesNoCopy(ctx, kJSTypedArrayTypeUint8Array, NULL, 0, dispose, &failed, &ex));
    assert(failed.calls == 1 && ex != sentinel);
    detached_error(ctx, ex);
    struct Record silent = {0};
    assert(!JSObjectMakeTypedArrayWithBytesNoCopy(ctx, kJSTypedArrayTypeFloat64Array, NULL, 0, dispose, &silent, NULL));
    assert(silent.calls == 1);

    ex = sentinel;
    JSObjectRef b = JSObjectMakeArrayBufferWithBytesNoCopy(ctx, NULL, 0, dispose, detached, &ex);
    assert(b && ex == sentinel && !detached->calls);
    JSValueProtect(ctx, b);
    assert(!JSObjectGetArrayBufferBytesPtr(ctx, b, &ex) && !JSObjectGetArrayBufferByteLength(ctx, b, &ex));
    assert(JSValueToBoolean(ctx, get(ctx, b, "detached")) && ex == sentinel);
    assert(!JSObjectMakeTypedArrayWithArrayBuffer(ctx, kJSTypedArrayTypeInt8Array, b, &ex));
    detached_error(ctx, ex);
    ex = NULL;
    assert(!JSObjectMakeTypedArrayWithArrayBufferAndOffset(ctx, kJSTypedArrayTypeInt8Array, b, 0, 0, &ex));
    detached_error(ctx, ex);
    assert(!detached->calls);
    printf("failure calls %u %u %u\n", ignored->calls, failed.calls, silent.calls);
}

static void kinds(JSGlobalContextRef ctx, struct Record *records)
{
    static const struct {
        JSTypedArrayType tag;
        size_t size;
    } types[] = {
        { kJSTypedArrayTypeInt8Array, 1 }, { kJSTypedArrayTypeUint8Array, 1 },
        { kJSTypedArrayTypeUint8ClampedArray, 1 }, { kJSTypedArrayTypeInt16Array, 2 },
        { kJSTypedArrayTypeUint16Array, 2 }, { kJSTypedArrayTypeInt32Array, 4 },
        { kJSTypedArrayTypeUint32Array, 4 }, { kJSTypedArrayTypeFloat32Array, 4 },
        { kJSTypedArrayTypeFloat64Array, 8 }, { kJSTypedArrayTypeBigInt64Array, 8 },
        { kJSTypedArrayTypeBigUint64Array, 8 }
    };
    for (size_t i = 0; i < sizeof types / sizeof *types; ++i) {
        unsigned char *p = calloc(15, 1);
        assert(p);
        records[i] = (struct Record){ p, 0, true };
        JSValueRef sentinel = JSValueMakeNull(ctx);
        JSValueRef ex = sentinel;
        JSTypedArrayType kind = types[i].tag;
        JSObjectRef v = JSObjectMakeTypedArrayWithBytesNoCopy(ctx, kind, p, 15, dispose, &records[i], &ex);
        assert(v && ex == sentinel && !records[i].calls);
        JSValueProtect(ctx, v);
        JSObjectRef b = JSObjectGetTypedArrayBuffer(ctx, v, &ex);
        assert(b && b == get(ctx, v, "buffer"));
        assert(JSObjectGetArrayBufferBytesPtr(ctx, b, &ex) == p && JSObjectGetTypedArrayBytesPtr(ctx, v, &ex) == p);
        assert(JSValueGetTypedArrayType(ctx, v, &ex) == kind);
        size_t length = JSObjectGetTypedArrayLength(ctx, v, &ex);
        size_t used = JSObjectGetTypedArrayByteLength(ctx, v, &ex);
        size_t total = JSObjectGetArrayBufferByteLength(ctx, b, &ex);
        assert(total == 15 && length == total / types[i].size && used == length * types[i].size);
        assert(!JSObjectGetTypedArrayByteOffset(ctx, v, &ex) && ex == sentinel);
        bool big = kind == kJSTypedArrayTypeBigInt64Array || kind == kJSTypedArrayTypeBigUint64Array;
        JSValueRef n = big ? JSBigIntCreateWithUInt64(ctx, 42, NULL) : JSValueMakeNumber(ctx, 42);
        ex = NULL;
        p[14] = 71;
        JSObjectSetPropertyAtIndex(ctx, v, (unsigned)length - 1, n, &ex);
        JSValueRef last = JSObjectGetPropertyAtIndex(ctx, v, (unsigned)length - 1, &ex);
        assert(!ex && JSValueToUInt64(ctx, last, NULL) == 42);
        assert(p[14] == (used == total ? 42 : 71));
        JSObjectRef bytes = JSObjectMakeTypedArrayWithArrayBuffer(ctx, kJSTypedArrayTypeUint8Array, b, &ex);
        assert(bytes && !ex && JSObjectGetTypedArrayLength(ctx, bytes, NULL) == total);
        assert(JSValueToUInt32(ctx, JSObjectGetPropertyAtIndex(ctx, bytes, 14, NULL), NULL) == p[14]);
        printf("kind %d %zu %zu %zu %u\n", (int)kind, length, used, total, (unsigned)p[14]);
    }
}

int main(void)
{
    JSContextGroupRef group = JSContextGroupCreate();
    JSGlobalContextRef a = JSGlobalContextCreateInGroup(group, NULL);
    JSGlobalContextRef b = JSGlobalContextCreateInGroup(group, NULL);
    assert(group && a && b);
    struct Record detached = {0}, ignored = { &empty, 0, false }, records[11];
    failures(a, &detached, &ignored);
    kinds(a, records);
    JSValueRef ex = NULL;
    JSObjectRef zero = JSObjectMakeTypedArrayWithBytesNoCopy(a, kJSTypedArrayTypeUint32Array, &empty, 0, dispose_empty, NULL, &ex);
    assert(zero && !ex && !JSObjectGetTypedArrayLength(a, zero, NULL));
    JSValueProtect(a, zero);
    assert(JSObjectGetTypedArrayBytesPtr(a, zero, NULL) == &empty);
    JSObjectRef short_view = JSObjectMakeTypedArrayWithBytesNoCopy(a, kJSTypedArrayTypeUint32Array, &empty, 1, NULL, NULL, &ex);
    assert(short_view && !ex && !JSObjectGetTypedArrayLength(a, short_view, NULL));
    JSObjectRef short_buffer = JSObjectGetTypedArrayBuffer(a, short_view, &ex);
    assert(short_buffer && JSObjectGetArrayBufferByteLength(a, short_buffer, NULL) == 1);
    assert(JSObjectGetArrayBufferBytesPtr(a, short_buffer, NULL) == &empty);
    JSObjectRef z = JSObjectMakeArrayBufferWithBytesNoCopy(a, &empty, 0, NULL, NULL, &ex);
    assert(z && !ex && JSObjectGetArrayBufferBytesPtr(a, z, NULL) == &empty);
    assert(!JSValueToBoolean(a, get(a, z, "detached")));
    assert(JSObjectMakeTypedArrayWithArrayBuffer(a, kJSTypedArrayTypeFloat64Array, z, &ex) && !ex);

    _Alignas(8) unsigned char data[9] = {0};
    struct Record record = { data, 0, false };
    JSObjectRef buffer = JSObjectMakeArrayBufferWithBytesNoCopy(a, data, sizeof data, dispose, &record, &ex);
    assert(buffer && !ex && !record.calls);
    JSValueProtect(a, buffer);
    assert(JSObjectGetArrayBufferBytesPtr(b, buffer, &ex) == data);
    JSObjectRef part = JSObjectMakeTypedArrayWithArrayBufferAndOffset(b, kJSTypedArrayTypeUint16Array, buffer, 4, 2, &ex);
    assert(part && !ex && JSObjectGetTypedArrayBuffer(b, part, NULL) == buffer);
    JSValueProtect(b, part);
    assert(JSObjectGetTypedArrayByteOffset(b, part, NULL) == 4);
    assert(JSObjectGetTypedArrayBytesPtr(b, part, NULL) == data);
#ifdef RUST_SUBSET
    JSGlobalContextRef foreign = JSGlobalContextCreate(NULL);
    assert(foreign && !JSObjectGetArrayBufferBytesPtr(foreign, buffer, NULL));
    assert(!JSObjectGetTypedArrayBytesPtr(foreign, part, NULL));
    assert(!JSObjectMakeTypedArrayWithArrayBuffer(foreign, kJSTypedArrayTypeUint8Array, buffer, &ex));
    assert(ex && JSValueIsObject(foreign, ex));
    ex = NULL;
    JSGlobalContextRelease(foreign);
    assert(!record.calls);
#endif
    JSObjectRef alias = JSObjectMakeTypedArrayWithBytesNoCopy(a, kJSTypedArrayTypeUint8Array, data, sizeof data, NULL, NULL, NULL);
    assert(alias && JSObjectGetTypedArrayBuffer(a, alias, NULL) != buffer);
    JSValueProtect(b, alias);
    assert(!JSObjectMakeTypedArrayWithArrayBufferAndOffset(a, kJSTypedArrayTypeUint16Array, buffer, 4, 3, &ex) && ex);
    assert(!record.calls);
    JSValueUnprotect(a, buffer);
    JSGlobalContextRelease(a);
    assert(!record.calls && !detached.calls && !null_context_calls);
    data[4] = 0x34;
    data[5] = 0x12;
    ex = NULL;
    assert(JSValueToUInt32(b, JSObjectGetPropertyAtIndex(b, part, 0, &ex), NULL) == 0x1234);
    JSObjectSetPropertyAtIndex(b, part, 1, JSValueMakeNumber(b, 0xabcd), &ex);
    assert(!ex && data[6] == 0xcd && data[7] == 0xab);
    assert(JSValueToUInt32(b, JSObjectGetPropertyAtIndex(b, alias, 7, &ex), NULL) == 0xab);
    unsigned char *raw = JSObjectGetTypedArrayBytesPtr(b, part, &ex);
    assert(raw == data && !ex);
    raw[8] = 99;
    assert(JSValueToUInt32(b, JSObjectGetPropertyAtIndex(b, alias, 8, &ex), NULL) == 99);
    printf("shared %u %u %u\n", (unsigned)data[6], (unsigned)data[7], (unsigned)data[8]);

    // Keep protected cells until group destruction to exclude GC timing.
    JSGlobalContextRelease(b);
    assert(!record.calls && !detached.calls && !null_context_calls);
    for (unsigned i = 0; i < 11; ++i)
        assert(!records[i].calls);
    JSContextGroupRelease(group);
    assert(record.calls == 1 && detached.calls == 1 && null_context_calls == 1 && !ignored.calls);
    for (unsigned i = 0; i < 11; ++i)
        assert(records[i].calls == 1);
    printf("released %u %u %u %u\n", record.calls, detached.calls, null_context_calls, ignored.calls);
    return ferror(stdout) ? 1 : 0;
}
