// SPDX-License-Identifier: BSD-3-Clause
// Build this client separately against each JavaScriptCore implementation.
#include <JavaScriptCore/JavaScript.h>
#include <JavaScriptCore/JSTypedArray.h>
#include <assert.h>
#include <stdio.h>
#include <stdatomic.h>

static JSValueRef evaluate(JSContextRef c, const char *source, JSValueRef *exception)
{
    JSStringRef text = JSStringCreateWithUTF8CString(source);
    JSValueRef result = JSEvaluateScript(c, text, NULL, NULL, 1, exception);
    JSStringRelease(text);
    return result;
}

static JSValueRef run(JSContextRef c, const char *source)
{
    JSValueRef ex = NULL;
    JSValueRef v = evaluate(c, source, &ex);
    assert(v && !ex);
    return v;
}

static void install(JSContextRef c, const char *name, JSValueRef v)
{
    JSStringRef key = JSStringCreateWithUTF8CString(name);
    JSValueRef ex = NULL;
    JSObjectSetProperty(c, JSContextGetGlobalObject(c), key, v, 0, &ex);
    JSStringRelease(key);
    assert(!ex);
}

static JSValueRef host(JSContextRef c, JSObjectRef f, JSObjectRef receiver,
    size_t count, const JSValueRef args[], JSValueRef *exception)
{
    (void)f;
    (void)receiver;
    assert(count == 2);
    JSObjectRef a = JSValueToObject(c, args[0], NULL);
    JSObjectRef b = JSValueToObject(c, args[1], NULL);
    JSGarbageCollect(c);
    assert(JSObjectGetTypedArrayBuffer(c, a, NULL) == JSObjectGetTypedArrayBuffer(c, b, NULL));
    assert(JSObjectGetTypedArrayByteOffset(c, b, NULL) == 2);
    JSObjectSetPropertyAtIndex(c, b, 0, JSValueMakeNumber(c, 77), exception);
    assert(!*exception);
    double x = JSValueToNumber(c, run(c, "a[2]"), NULL);
    run(c, "a[3]=88");
    double y = JSValueToNumber(c, JSObjectGetPropertyAtIndex(c, b, 1, NULL), NULL);
    unsigned char *bytes = JSObjectGetTypedArrayBytesPtr(c, b, NULL);
    assert(bytes && bytes[0] == 1 && bytes[3] == 88);
    bytes[2] = 99;
    assert(!evaluate(c, "throw b", exception));
    assert(*exception == b);
    JSGarbageCollect(c);
    printf("nested %.0f %.0f %.0f\n", x, y, JSValueToNumber(c, run(c, "a[2]"), NULL));
    return a;
}

static unsigned char external[] = { 6, 7, 8, 9 };
static atomic_uint releases;

static void release(void *bytes, void *context)
{
    assert(context == &releases && bytes == external);
    atomic_fetch_add(&releases, 1);
}

static void print_range(JSContextRef c, JSObjectRef view)
{
    JSObjectRef parent = JSObjectGetTypedArrayBuffer(c, view, NULL);
    assert(parent);
    printf("range %u %zu %zu %zu %zu\n", (unsigned)JSValueGetTypedArrayType(c, view, NULL),
        JSObjectGetTypedArrayLength(c, view, NULL), JSObjectGetTypedArrayByteLength(c, view, NULL),
        JSObjectGetTypedArrayByteOffset(c, view, NULL), JSObjectGetArrayBufferByteLength(c, parent, NULL));
}

static void ranges(JSContextRef c)
{
    JSObjectRef buf = JSValueToObject(c, run(c, "var buf=new ArrayBuffer(8,{maxByteLength:16}); buf"), NULL);
    JSObjectRef fixed = JSValueToObject(c, run(c, "var fixed=new Uint16Array(buf,2,2); fixed"), NULL);
    JSObjectRef tracking = JSValueToObject(c, run(c, "var tracking=new Uint8Array(buf,2); tracking"), NULL);
    JSObjectRef whole = JSObjectMakeTypedArrayWithArrayBufferAndOffset(c, kJSTypedArrayTypeUint8Array, buf, 0, 8, NULL);
    assert(whole);
    JSValueProtect(c, whole);
    const char *steps[] = { "0", "buf.resize(3)", "buf.resize(12)", "var moved=buf.transfer(); moved" };
    for (size_t i = 0; i < sizeof steps / sizeof *steps; i++) {
        run(c, steps[i]);
        print_range(c, fixed);
        print_range(c, tracking);
        print_range(c, whole);
    }
    JSValueUnprotect(c, whole);
    JSObjectRef pinned = JSValueToObject(c, run(c, "var pinned=new Uint8Array(5); pinned"), NULL);
    assert(JSObjectGetTypedArrayBytesPtr(c, pinned, NULL));
    run(c, "pinned.buffer.transfer(); 1");
    print_range(c, pinned);
    print_range(c, JSValueToObject(c, run(c, "new DataView(moved,2,4)"), NULL));
}

int main(void)
{
    JSGlobalContextRef a = JSGlobalContextCreate(NULL);
    JSGlobalContextRef b = JSGlobalContextCreateInGroup(JSContextGetGroup(a), NULL);
    ranges(a);
    install(a, "host", JSObjectMakeFunctionWithCallback(a, NULL, host));
    JSObjectRef root = JSValueToObject(a, run(a, "var a=new Uint8Array([1,2,3,4]); var b=a.subarray(2); a"), NULL);
    JSValueProtect(a, root);
    JSValueRef caught = run(a, "var ok=false; try{host(a,b)} catch(e){ok=e===b} ok");
    assert(JSValueToBoolean(a, caught));
    install(b, "shared", root);
    assert(run(b, "shared") == root);
    run(b, "shared[0]=17");
    printf("peer %.0f\n", JSValueToNumber(a, run(a, "a[0]"), NULL));
    JSObjectRef view = JSObjectMakeTypedArrayWithBytesNoCopy(a, kJSTypedArrayTypeUint8Array,
        external, sizeof external, release, &releases, NULL);
    assert(view);
    install(a, "ext", view);
    run(a, "ext[2]=34; var alias=ext.subarray(1); ext=null");
    JSGarbageCollect(a);
    assert(!atomic_load(&releases));
    external[1] = 22;
    printf("external %u %.0f\n", (unsigned)external[2], JSValueToNumber(a, run(a, "alias[0]"), NULL));
    JSValueUnprotect(a, root);
    JSGlobalContextRelease(a);
    JSGarbageCollect(b);
    assert(JSValueToNumber(b, run(b, "shared[2]"), NULL) == 99);
    JSGlobalContextRelease(b);
    printf("released %u\n", atomic_load(&releases));
    assert(atomic_load(&releases) == 1);
}
