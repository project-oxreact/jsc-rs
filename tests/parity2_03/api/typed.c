// SPDX-License-Identifier: BSD-3-Clause
// Every typed array and array buffer function, for every element type.
#include "api.h"

static int deallocated;
static void release(void *bytes, void *context) {
    deallocated++;
    if (context)
        ++*(int *)context;
}

static const char *values[] = {"new Int8Array(3)", "new Uint8Array(3)", "new Uint8ClampedArray(3)",
    "new Int16Array(3)", "new Uint16Array(3)", "new Int32Array(3)", "new Uint32Array(3)",
    "new Float32Array(3)", "new Float64Array(3)", "new BigInt64Array(3)", "new BigUint64Array(3)",
    "new Float16Array(3)", "new ArrayBuffer(8)", "typeof SharedArrayBuffer",
    "new DataView(new ArrayBuffer(8), 2, 4)", "new Int32Array(new ArrayBuffer(16), 4, 2)",
    "new Uint8Array(new ArrayBuffer(8, {maxByteLength: 32}))",
    "new Uint16Array(new ArrayBuffer(8, {maxByteLength: 32}), 2)",
    "(() => { const a = new Uint8Array(4); a.buffer.transfer(); return a })()",
    "(() => { const b = new ArrayBuffer(4); b.transfer(); return b })()",
    "new ArrayBuffer(4, {maxByteLength: 8})", "new Proxy(new Uint8Array(2), {})", "[1]", "({})",
    "new (class extends Uint8Array {})(2)", "Uint8Array.prototype"};

static void inspect(JSObjectRef o) {
    printf("type=%d", (int)JSValueGetTypedArrayType(G, o, &X));
    printf(" %s", slot());
    printf(" length=%zu", JSObjectGetTypedArrayLength(G, o, &X));
    printf(" %s", slot());
    printf(" bytes=%zu", JSObjectGetTypedArrayByteLength(G, o, &X));
    printf(" %s", slot());
    printf(" offset=%zu", JSObjectGetTypedArrayByteOffset(G, o, &X));
    printf(" %s", slot());
    printf(" buffer-bytes=%zu", JSObjectGetArrayBufferByteLength(G, o, &X));
    printf(" %s\n", slot());
}

int main(void) {
    open_context();
    for (size_t i = 0; i < sizeof values / sizeof *values; i++) {
        JSObjectRef o = object(values[i]);
        printf("%s: ", values[i]);
        inspect(o);
        char *ptr = JSObjectGetTypedArrayBytesPtr(G, o, &X);
        printf(" view-ptr=%d", ptr != NULL);
        printf(" %s", slot());
        char *data = JSObjectGetArrayBufferBytesPtr(G, o, &X);
        printf(" buffer-ptr=%d", data != NULL);
        printf(" %s", slot());
        JSObjectRef buffer = JSObjectGetTypedArrayBuffer(G, o, &X);
        printf(" buffer=%d", buffer != NULL);
        printf(" %s", slot());
        if (buffer) {
            global("b", buffer);
            global("v", o);
            printf(" same=%d %s", buffer == JSObjectGetTypedArrayBuffer(G, o, NULL),
                text(eval("[b === v.buffer, b.byteLength, b.resizable, b.detached,"
                          " Object.prototype.toString.call(b)].join()")));
            /* The pointer is to the start of the buffer, not of the view. */
            char *start = JSObjectGetArrayBufferBytesPtr(G, buffer, NULL);
            printf(" from-start=%d", ptr == start);
            /* A buffer whose bytes were handed out cannot be detached. */
            ev("(() => { try { b.transfer(); return 'moved ' + b.detached } catch (e) { return String(e) } })()");
        }
        printf("\n");
    }
    for (int type = 0; type <= 11; type++) {
        size_t lengths[] = {0, 3};
        for (int k = 0; k < 2; k++) {
            if (type == 10)
                break;
            JSObjectRef o = JSObjectMakeTypedArray(G, (JSTypedArrayType)type, lengths[k], &X);
            printf("make %d %zu: %d %s ", type, lengths[k], o != NULL, slot());
            if (o) {
                global("t", o);
                printf("%s ", text(eval("[Object.prototype.toString.call(t), t.length, t.join(), t.buffer.byteLength].join(';')")));
                inspect(o);
            }
            printf("\n");
        }
    }
    printf("huge: %d", JSObjectMakeTypedArray(G, kJSTypedArrayTypeFloat64Array, (size_t)1 << 40, &X) != NULL);
    printf(" %s\n", slot());
    printf("huge null-slot: %d\n",
        JSObjectMakeTypedArray(G, kJSTypedArrayTypeInt8Array, (size_t)1 << 40, NULL) != NULL);

    static _Alignas(16) unsigned char storage[16][16];
    int contexts = 0;
    for (int type = 0; type <= 12; type++) {
        if (type == 10)
            continue;
        for (int i = 0; i < 16; i++)
            storage[type][i] = (unsigned char)(i + 1);
        JSObjectRef o = JSObjectMakeTypedArrayWithBytesNoCopy(G, (JSTypedArrayType)type, storage[type],
            16, release, &contexts, &X);
        printf("no-copy %d: %d %s ", type, o != NULL, slot());
        if (o) {
            global("t", o);
            storage[type][0] = 99;
            printf("%s ptr=%d ", text(eval("[t.length, t[0], t.buffer.byteLength].join(';')")),
                JSObjectGetTypedArrayBytesPtr(G, o, NULL) == (void *)storage[type]);
            inspect(o);
        }
        printf("\n");
    }
    static unsigned char odd[7] = {1, 2, 3, 4, 5, 6, 7};
    JSObjectRef uneven = JSObjectMakeTypedArrayWithBytesNoCopy(G, kJSTypedArrayTypeInt32Array, odd, 7,
        NULL, NULL, &X);
    printf("uneven: %d %s ", uneven != NULL, slot());
    if (uneven) {
        inspect(uneven);
        global("t", uneven);
        ev("[t.length, t.byteLength, t.buffer.byteLength].join()");
    }
    printf("\n");
    static unsigned char raw[8] = {1, 2, 3, 4, 5, 6, 7, 8};
    JSObjectRef wrapped = JSObjectMakeArrayBufferWithBytesNoCopy(G, raw, 8, release, &contexts, &X);
    printf("buffer no-copy: %d %s ptr=%d ", wrapped != NULL, slot(),
        JSObjectGetArrayBufferBytesPtr(G, wrapped, NULL) == (void *)raw);
    inspect(wrapped);
    global("w", wrapped);
    raw[1] = 55;
    ev("[new Uint8Array(w).join(), Object.prototype.toString.call(w)].join()");
    ev("new Uint8Array(w)[2] = 77");
    printf("written back: %d\n", raw[2]);
    printf("buffer no deallocator: %d\n",
        JSObjectMakeArrayBufferWithBytesNoCopy(G, raw, 4, NULL, NULL, NULL) != NULL);
    printf("empty no-copy: %d\n",
        JSObjectMakeArrayBufferWithBytesNoCopy(G, raw, 0, NULL, NULL, NULL) != NULL);

    static const char *buffers[] = {"new ArrayBuffer(16)", "new ArrayBuffer(0)", "new ArrayBuffer(7)",
        "new ArrayBuffer(16, {maxByteLength: 64})",
        "(() => { const b = new ArrayBuffer(4); b.transfer(); return b })()", "new Uint8Array(16)",
        "({})", "[1]", "new Proxy(new ArrayBuffer(8), {})"};
    for (size_t i = 0; i < sizeof buffers / sizeof *buffers; i++) {
        /* The pinned reference aborts when it wraps a resizable buffer. */
        if (strstr(buffers[i], "maxByteLength"))
            continue;
        for (int type = 0; type <= 11; type++) {
            if (type == 10)
                continue;
            JSObjectRef b = object(buffers[i]);
            JSObjectRef o = JSObjectMakeTypedArrayWithArrayBuffer(G, (JSTypedArrayType)type, b, &X);
            printf("wrap %zu %d: %d %s", i, type, o != NULL, slot());
            if (o) {
                global("t", o);
                global("b", b);
                printf(" %s", text(eval("[t.buffer === b, t.length, t.byteOffset].join()")));
            }
            printf("\n");
        }
        static const size_t ranges[][2] = {{0, 2}, {4, 2}, {2, 1}, {0, 100}, {100, 0}, {16, 0},
            {0, 0}, {1, 1}, {(size_t)-4, 1}, {0, (size_t)-1}};
        for (int k = 0; k < 10; k++) {
            JSObjectRef b = object(buffers[i]);
            JSObjectRef o = JSObjectMakeTypedArrayWithArrayBufferAndOffset(G, kJSTypedArrayTypeInt32Array,
                b, ranges[k][0], ranges[k][1], &X);
            printf("range %zu %d: %d %s", i, k, o != NULL, slot());
            if (o) {
                global("t", o);
                global("b", b);
                printf(" %s", text(eval("[t.buffer === b, t.length, t.byteOffset].join()")));
            }
            printf("\n");
        }
        JSObjectRef b = object(buffers[i]);
        printf("wrap kinds %zu: %d %d %d %d\n", i,
            JSObjectMakeTypedArrayWithArrayBuffer(G, kJSTypedArrayTypeArrayBuffer, b, &X) != NULL,
            JSObjectMakeTypedArrayWithArrayBuffer(G, kJSTypedArrayTypeNone, b, &X) != NULL,
            JSObjectMakeTypedArrayWithArrayBufferAndOffset(G, kJSTypedArrayTypeNone, b, 0, 0, &X) != NULL,
            JSObjectMakeTypedArrayWithArrayBufferAndOffset(G, kJSTypedArrayTypeArrayBuffer, b, 0, 0, NULL) != NULL);
        printf(" %s\n", slot());
    }
    JSValueRef scalar = number(G, 3);
    printf("type of primitives: %d %d %d\n", (int)JSValueGetTypedArrayType(G, scalar, NULL),
        (int)JSValueGetTypedArrayType(G, NULL, NULL),
        (int)JSValueGetTypedArrayType(G, string(G, "x"), NULL));
    printf("NULL object: %zu %zu %zu %d %d %d\n", JSObjectGetTypedArrayLength(G, NULL, NULL),
        JSObjectGetTypedArrayByteLength(G, NULL, NULL), JSObjectGetTypedArrayByteOffset(G, NULL, NULL),
        JSObjectGetTypedArrayBytesPtr(G, NULL, NULL) != NULL,
        JSObjectGetTypedArrayBuffer(G, NULL, NULL) != NULL,
        JSObjectGetArrayBufferBytesPtr(G, NULL, NULL) != NULL);
    close_context();
    /* Releasing the last context group runs every deallocator. */
    printf("deallocated=%d with-context=%d\n", deallocated, contexts);
    return 0;
}
