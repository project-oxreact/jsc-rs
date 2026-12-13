// SPDX-License-Identifier: BSD-3-Clause
// Link separately against each library. No handles cross processes.
#include <JavaScriptCore/JavaScript.h>
#include <JavaScriptCore/JSObjectRefPrivate.h>
#include <assert.h>
#include <math.h>
#include <stdio.h>

static JSValueRef get(JSContextRef ctx, JSObjectRef obj, const char *key)
{
    JSStringRef name = JSStringCreateWithUTF8CString(key);
    JSValueRef ex = NULL;
    JSValueRef result = JSObjectGetProperty(ctx, obj, name, &ex);
    JSStringRelease(name);
    assert(result && !ex);
    return result;
}

static void owner(const char *kind, JSGlobalContextRef expected, JSObjectRef obj)
{
    assert(obj);
    JSGlobalContextRef actual = JSObjectGetGlobalContext(obj);
    printf("%s %d\n", kind, actual == expected);
    assert(actual == expected);
}

static void check_objects(JSGlobalContextRef ctx, JSGlobalContextRef peer)
{
    JSValueRef n = JSValueMakeNumber(peer, 42);
    owner("box", ctx, JSValueToObject(ctx, n, NULL));
    owner("date", ctx, JSObjectMakeDate(ctx, 1, &n, NULL));
    owner("regexp", ctx, JSObjectMakeRegExp(ctx, 0, NULL, NULL));
    owner("error", ctx, JSObjectMakeError(ctx, 1, &n, NULL));
    JSClassRef cls = JSClassCreate(&kJSClassDefinitionEmpty);
    JSObjectRef instance = JSObjectMake(ctx, cls, NULL);
    JSValueProtect(ctx, instance);
    JSClassRelease(cls);
    owner("instance", ctx, instance);
    owner("class prototype", ctx, JSValueToObject(peer, JSObjectGetPrototype(peer, instance), NULL));
    JSValueUnprotect(ctx, instance);

    JSObjectRef view = JSObjectMakeTypedArray(ctx, kJSTypedArrayTypeUint8Array, 4, NULL);
    JSValueProtect(ctx, view);
    JSObjectRef buffer = JSObjectGetTypedArrayBuffer(peer, view, NULL);
    JSValueProtect(peer, buffer);
    JSObjectRef alias = JSObjectMakeTypedArrayWithArrayBuffer(peer, kJSTypedArrayTypeUint8Array, buffer, NULL);
    owner("view", ctx, view);
    owner("alias", peer, alias);
    owner("buffer", ctx, JSObjectGetTypedArrayBuffer(peer, alias, NULL));
    JSValueUnprotect(peer, buffer);
    JSValueUnprotect(ctx, view);

    JSStringRef source = JSStringCreateWithUTF8CString("({child: [1]})");
    JSValueRef root = JSEvaluateScript(ctx, source, NULL, NULL, 1, NULL);
    JSStringRelease(source);
    assert(root && JSValueIsObject(peer, root));
    JSValueProtect(peer, root);
    JSObjectRef snapshot = JSValueToObject(peer, root, NULL);
    owner("script", ctx, snapshot);
    owner("nested", ctx, JSValueToObject(peer, get(peer, snapshot, "child"), NULL));
    JSValueUnprotect(peer, root);
    source = JSStringCreateWithUTF8CString("[{}]");
    JSValueRef parsed = JSValueMakeFromJSONString(ctx, source);
    JSStringRelease(source);
    JSObjectRef array = JSValueToObject(peer, parsed, NULL);
    owner("json", ctx, JSValueToObject(peer, JSObjectGetPropertyAtIndex(peer, array, 0, NULL), NULL));

    source = JSStringCreateWithUTF8CString("throw {x:1}");
    JSValueRef ex = NULL;
    assert(!JSEvaluateScript(ctx, source, NULL, NULL, 1, &ex) && ex);
    JSStringRelease(source);
    owner("throw", ctx, JSValueToObject(peer, ex, NULL));
}

int main(void)
{
    JSContextGroupRef group = JSContextGroupCreate();
    JSGlobalContextRef a = JSGlobalContextCreateInGroup(group, NULL);
    JSGlobalContextRef b = JSGlobalContextCreateInGroup(group, NULL);
    assert(group && a && b);
    JSObjectRef ga = JSContextGetGlobalObject(a);
    JSObjectRef gb = JSContextGetGlobalObject(b);
    assert(ga && gb && ga != gb && (void *)ga != (void *)a);
    assert(JSContextGetGlobalObject(a) == ga && JSContextGetGlobalObject(b) == gb);
    assert(JSValueIsObject(b, ga) && !JSValueIsArray(b, ga));
    assert(get(b, ga, "globalThis") == ga && get(a, gb, "globalThis") == gb);
    assert(JSValueIsUndefined(b, get(b, ga, "undefined")));
    assert(isnan(JSValueToNumber(a, get(a, ga, "NaN"), NULL)));
    assert(JSValueToNumber(a, get(b, ga, "Infinity"), NULL) == INFINITY);
    assert(!JSObjectGetGlobalContext(NULL));
    assert(!JSObjectGetPrivate(ga) && !JSObjectSetPrivate(ga, &ga));
    owner("global", a, ga);
    owner("peer", b, gb);

    JSObjectRef child = JSObjectMake(a, NULL, NULL);
    JSValueProtect(a, child);
    JSValueRef proto = JSObjectGetPrototype(b, ga);
    assert(proto == JSObjectGetPrototype(b, child) && proto != JSObjectGetPrototype(a, gb));
    owner("prototype", a, JSValueToObject(b, proto, NULL));
    JSObjectSetPrototype(b, ga, child);
    assert(JSObjectGetPrototype(a, ga) == proto);
    JSStringRef key = JSStringCreateWithUTF8CString("ownMarker");
    JSValueRef ex = NULL;
    JSObjectSetProperty(b, ga, key, child, 0, &ex);
    assert(!ex && !JSObjectHasProperty(b, gb, key));
    JSPropertyNameArrayRef names = JSObjectCopyPropertyNames(a, ga);
    assert(names && JSPropertyNameArrayGetCount(names) == 1);
    assert(JSStringIsEqual(JSPropertyNameArrayGetNameAtIndex(names, 0), key));
    JSPropertyNameArrayRelease(names);
    owner("own", a, JSValueToObject(b, get(b, ga, "ownMarker"), NULL));
    JSObjectSetProperty(a, gb, key, ga, 0, &ex);
    assert(!ex && JSObjectGetProperty(b, gb, key, &ex) == ga);
    owner("peer edge", a, JSValueToObject(b, get(b, gb, "ownMarker"), NULL));
    assert(JSObjectDeleteProperty(b, ga, key, &ex) && !ex && !JSObjectHasProperty(a, ga, key));
    JSStringRelease(key);
    key = JSStringCreateWithUTF8CString("globalThis");
    assert(JSObjectDeleteProperty(b, ga, key, &ex) && !ex);
    assert(!JSObjectHasProperty(a, ga, key) && JSContextGetGlobalObject(a) == ga);
    JSStringRelease(key);
    check_objects(a, b);

#ifdef RUST_SUBSET
    // Never pass foreign cells, wrong-kind tokens or invalid contexts to JSC.
    JSGlobalContextRef foreign = JSGlobalContextCreate(NULL);
    assert(foreign && !JSValueIsObject(foreign, ga));
    assert(!JSContextGetGlobalObject(NULL));
    assert(!JSContextGetGlobalObject((JSContextRef)ga));
    assert(!JSObjectGetGlobalContext((JSObjectRef)a));
    assert(!JSObjectGetGlobalContext((JSObjectRef)JSValueMakeNumber(a, 7)));
    assert(!JSObjectGetPrototype(foreign, gb));
    JSGlobalContextRelease(foreign);
#endif

    // Only protected objects and the group must survive this interval.
    JSValueProtect(b, ga);
    JSStringRef name = JSStringCreateWithUTF8CString("origin");
    JSGlobalContextSetName(a, name);
    JSGlobalContextRelease(a);
    assert(JSObjectGetGlobalContext(child) == JSObjectGetGlobalContext(ga));
    JSGlobalContextRelease(b);
    JSGlobalContextRef origin = JSObjectGetGlobalContext(child);
    assert(origin && JSContextGetGroup(origin) == group && JSContextGetGlobalObject(origin) == ga);
    JSStringRef copy = JSGlobalContextCopyName(origin);
    assert(copy && JSStringIsEqual(copy, name));
    JSStringRelease(copy);
    JSStringRelease(name);
    JSGlobalContextRef kept = JSGlobalContextRetain(origin);
    assert(kept == origin);
    JSContextGroupRelease(group);
    owner("retained", kept, child);
    JSValueUnprotect(kept, child);
    JSValueUnprotect(kept, ga);
    assert(JSContextGetGlobalObject(kept) == ga);
    JSGlobalContextRelease(kept);
    return ferror(stdout) ? 1 : 0;
}
