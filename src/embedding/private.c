// SPDX-License-Identifier: BSD-3-Clause
// Link this client separately against each implementation.
#include <JavaScriptCore/JavaScript.h>
#include <JavaScriptCore/JSObjectRefPrivate.h>
#include <JavaScriptCore/JSStringRefPrivate.h>
#include <assert.h>
#include <stddef.h>
#include <stdio.h>

_Static_assert(sizeof(JSClassDefinition) == 128 && _Alignof(JSClassDefinition) == 8
    && offsetof(JSClassDefinition, className) == 8
    && offsetof(JSClassDefinition, convertToType) == 120, "pinned Linux class ABI");

static void visible(JSContextRef ctx, JSObjectRef obj, JSStringRef key, const char *expected)
{
    JSPropertyNameArrayRef keys = JSObjectCopyPropertyNames(ctx, obj);
    assert(keys && JSPropertyNameArrayGetCount(keys) == (key ? 1u : 0u));
    if (key)
        assert(JSStringIsEqual(key, JSPropertyNameArrayGetNameAtIndex(keys, 0)));
    JSPropertyNameArrayRelease(keys);
    JSValueRef ex = NULL;
    JSStringRef json = JSValueCreateJSONString(ctx, obj, 0, &ex);
    assert(json && !ex && JSStringIsEqualToUTF8CString(json, expected));
    char buffer[32];
    assert(JSStringGetUTF8CString(json, buffer, sizeof buffer));
    printf("public %s\n", buffer);
    JSStringRelease(json);
}

static void rejected(JSContextRef ctx, JSObjectRef obj, JSStringRef key)
{
    assert(obj);
    JSValueProtect(ctx, obj);
    bool set = JSObjectSetPrivateProperty(ctx, obj, key, obj);
    bool found = JSObjectGetPrivateProperty(ctx, obj, key) != NULL;
    bool deleted = JSObjectDeletePrivateProperty(ctx, obj, key);
    printf("default %d %d %d\n", set, found, deleted);
    assert(!set && !found && !deleted);
    assert(!JSObjectHasProperty(ctx, obj, key));
    JSValueUnprotect(ctx, obj);
}

static void check_receivers(JSContextRef ctx, JSStringRef key)
{
    int ignored = 11;
    rejected(ctx, JSObjectMake(ctx, NULL, &ignored), key);
    assert(ignored == 11);
    rejected(ctx, JSObjectMakeArray(ctx, 0, NULL, NULL), key);
    rejected(ctx, JSValueToObject(ctx, JSValueMakeNumber(ctx, 5), NULL), key);
    JSValueRef zero = JSValueMakeNumber(ctx, 0);
    rejected(ctx, JSObjectMakeDate(ctx, 1, &zero, NULL), key);
    JSStringRef source = JSStringCreateWithUTF8CString("({a:1})");
    JSValueRef obj = JSEvaluateScript(ctx, source, NULL, NULL, 1, NULL);
    assert(obj && JSValueIsObject(ctx, obj));
    rejected(ctx, JSValueToObject(ctx, obj, NULL), key);
    JSStringRelease(source);
}

static void check_public(JSContextRef ctx, JSObjectRef obj, JSStringRef key)
{
    assert(!JSObjectGetPrivateProperty(ctx, obj, key));
    assert(JSObjectDeletePrivateProperty(ctx, obj, key));
    assert(JSObjectSetPrivateProperty(ctx, obj, key, obj));
    assert(JSObjectGetPrivateProperty(ctx, obj, key) == obj);
    assert(!JSObjectHasProperty(ctx, obj, key));
    assert(JSValueIsUndefined(ctx, JSObjectGetProperty(ctx, obj, key, NULL)));
    visible(ctx, obj, NULL, "{}");

    JSValueRef ex = NULL;
    JSValueRef number = JSValueMakeNumber(ctx, 7);
    JSObjectSetProperty(ctx, obj, key, number, kJSPropertyAttributeReadOnly, &ex);
    assert(!ex && JSObjectGetPrivateProperty(ctx, obj, key) == obj);
    visible(ctx, obj, key, "{\"slot\":7}");
    JSValueRef null_value = JSValueMakeNull(ctx);
    JSValueRef undef = JSValueMakeUndefined(ctx);
    assert(JSObjectSetPrivateProperty(ctx, obj, key, null_value));
    assert(JSObjectGetPrivateProperty(ctx, obj, key) == null_value);
    printf("null %d\n", JSValueIsNull(ctx, JSObjectGetPrivateProperty(ctx, obj, key)));
    assert(JSObjectSetPrivateProperty(ctx, obj, key, undef));
    assert(JSObjectGetPrivateProperty(ctx, obj, key) == undef);
    printf("undefined %d\n", JSValueIsUndefined(ctx, JSObjectGetPrivateProperty(ctx, obj, key)));
    assert(JSObjectSetPrivateProperty(ctx, obj, key, NULL));
    assert(!JSObjectGetPrivateProperty(ctx, obj, key));
    assert(JSObjectGetProperty(ctx, obj, key, &ex) == number && !ex);
    assert(JSObjectSetPrivateProperty(ctx, obj, key, obj));
    assert(JSObjectDeletePrivateProperty(ctx, obj, key));
    assert(JSObjectGetProperty(ctx, obj, key, &ex) == number && !ex);
    assert(JSObjectSetPrivateProperty(ctx, obj, key, obj));
    assert(JSObjectDeleteProperty(ctx, obj, key, &ex) && !ex);
    assert(JSObjectGetPrivateProperty(ctx, obj, key) == obj);
    visible(ctx, obj, NULL, "{}");
    assert(JSObjectDeletePrivateProperty(ctx, obj, key));
}

static void check_prototypes(JSContextRef ctx, JSContextRef peer, JSClassRef cls,
    JSObjectRef owner, JSStringRef key)
{
    JSValueRef proto = JSObjectGetPrototype(ctx, owner);
    assert(proto && JSValueIsObject(ctx, proto));
    JSObjectRef parent = JSValueToObject(ctx, proto, NULL);
    JSObjectRef sibling = JSObjectMake(ctx, cls, NULL);
    assert(sibling && JSObjectGetPrototype(ctx, sibling) == proto);
    JSValueProtect(ctx, sibling);
    JSObjectRef another = JSObjectMake(peer, cls, NULL);
    assert(another && JSObjectGetPrototype(peer, another) != proto);
    assert(JSObjectSetPrivateProperty(ctx, parent, key, owner));
    assert(!JSObjectGetPrivateProperty(ctx, owner, key));
    assert(!JSObjectGetPrivateProperty(ctx, sibling, key));
    JSValueUnprotect(ctx, sibling);
    assert(JSObjectDeletePrivateProperty(ctx, owner, key));
    assert(JSObjectGetPrivateProperty(ctx, parent, key) == owner);
    assert(JSObjectDeletePrivateProperty(ctx, parent, key));

    JSStringRef magic = JSStringCreateWithUTF8CString("__proto__");
    assert(JSObjectSetPrivateProperty(ctx, owner, magic, owner));
    assert(JSObjectGetPrototype(ctx, owner) == proto);
    assert(JSObjectGetPrivateProperty(ctx, owner, magic) == owner);
    assert(JSObjectDeletePrivateProperty(ctx, owner, magic));
    JSStringRelease(magic);

    JSClassDefinition def = kJSClassDefinitionEmpty;
    def.attributes = kJSClassAttributeNoAutomaticPrototype;
    JSClassRef manual = JSClassCreate(&def);
    assert(manual);
    JSObjectRef instance = JSObjectMake(ctx, manual, NULL);
    assert(instance);
    JSClassRelease(manual);
    assert(JSObjectGetPrototype(ctx, instance) == JSObjectGetPrototype(ctx, parent));
    assert(JSObjectSetPrivateProperty(ctx, instance, key, instance));
    assert(JSObjectGetPrivateProperty(ctx, instance, key) == instance);
    printf("manual %d\n", JSObjectGetPrivateProperty(ctx, instance, key) == instance);
}

#ifdef RUST_SUBSET
static void unsupported(JSObjectRef object)
{
    (void)object;
}

static void check_invalid(JSContextRef ctx, JSObjectRef owner, JSStringRef key, JSClassRef cls)
{
    // Foreign tokens and invalid inputs must never be passed to native JSC.
    JSGlobalContextRef other = JSGlobalContextCreate(NULL);
    assert(other);
    JSObjectRef foreign = JSObjectMake(other, cls, NULL);
    assert(foreign && JSObjectSetPrivateProperty(other, foreign, key, foreign));
    assert(JSObjectSetPrivateProperty(ctx, owner, key, owner));
    assert(!JSObjectSetPrivateProperty(ctx, owner, key, foreign));
    assert(!JSObjectSetPrivateProperty(other, owner, key, NULL));
    assert(!JSObjectGetPrivateProperty(other, owner, key));
    assert(!JSObjectDeletePrivateProperty(other, owner, key));
    assert(!JSObjectSetPrivateProperty(ctx, owner, NULL, owner));
    assert(!JSObjectSetPrivateProperty(NULL, owner, key, NULL));
    assert(!JSObjectGetPrivateProperty(ctx, NULL, key));
    assert(JSObjectGetPrivateProperty(ctx, owner, key) == owner);
    assert(JSObjectGetPrivateProperty(other, foreign, key) == foreign);
    assert(JSObjectDeletePrivateProperty(ctx, owner, key));
    JSGlobalContextRelease(other);
    JSClassDefinition def = kJSClassDefinitionEmpty;
    def.finalize = unsupported;
    assert(!JSClassCreate(&def));
}
#endif

int main(void)
{
    JSGlobalContextRef ctx = JSGlobalContextCreate(NULL);
    assert(ctx);
    JSGlobalContextRef peer = JSGlobalContextCreateInGroup(JSContextGetGroup(ctx), NULL);
    assert(peer);
    JSStringRef slot = JSStringCreateWithUTF8CString("slot");
    check_receivers(ctx, slot);
    JSClassRef cls = JSClassCreate(&kJSClassDefinitionEmpty);
    assert(cls && JSClassRetain(cls) == cls);
    JSClassRelease(cls);
    int payload_marker = 42;
    JSObjectRef owner = JSObjectMake(ctx, cls, &payload_marker);
    assert(owner && JSObjectGetPrivate(owner) == &payload_marker);
    JSValueProtect(ctx, owner);
    check_prototypes(ctx, peer, cls, owner, slot);
#ifdef RUST_SUBSET
    check_invalid(ctx, owner, slot, cls);
#endif
    JSClassRelease(cls);
    check_public(ctx, owner, slot);
    assert(JSObjectGetPrivate(owner) == &payload_marker);
    JSStringRelease(slot);

    // A private edge is the only persistent link to the payload. Keep the
    // receiver protected through the context change. Input stays immutable.
    static const JSChar units[] = { 0x03bb, 0, 0xd800 };
    JSStringRef key = JSStringCreateWithCharactersNoCopy(units, 3);
    JSStringRef prefix = JSStringCreateWithCharacters(units, 1);
    JSStringRef empty = JSStringCreateWithUTF8CString("");
    JSObjectRef payload = JSObjectMake(ctx, NULL, NULL);
    assert(payload && JSObjectSetPrivateProperty(ctx, owner, key, payload));
    assert(!JSObjectGetPrivateProperty(peer, owner, prefix));
    assert(JSObjectSetPrivateProperty(peer, owner, empty, owner));
    JSStringRelease(key);
    JSGlobalContextRelease(ctx);
    key = JSStringCreateWithCharacters(units, 3);
    assert(JSObjectGetPrivateProperty(peer, owner, key) == payload);
    assert(JSObjectGetPrivateProperty(peer, owner, empty) == owner);
    assert(JSObjectSetPrivate(owner, NULL) && !JSObjectGetPrivate(owner));
    assert(JSObjectGetPrivateProperty(peer, owner, key) == payload);
    printf("peer %d %d\n", JSObjectGetPrivateProperty(peer, owner, key) == payload,
        JSObjectGetPrivateProperty(peer, owner, empty) == owner);
    JSObjectRef child = JSValueToObject(peer, JSObjectGetPrivateProperty(peer, owner, key), NULL);
    assert(child);
    JSValueRef ex = NULL;
    JSObjectSetProperty(peer, child, prefix, JSValueMakeBoolean(peer, true), 0, &ex);
    assert(!ex && JSObjectHasProperty(peer, payload, prefix));
    visible(peer, owner, NULL, "{}");
    assert(JSObjectDeletePrivateProperty(peer, owner, key));
    assert(JSObjectDeletePrivateProperty(peer, owner, key));
    assert(!JSObjectGetPrivateProperty(peer, owner, key));
    assert(JSObjectGetPrivateProperty(peer, owner, empty) == owner);
    JSStringRelease(empty);
    JSStringRelease(prefix);
    JSStringRelease(key);
    JSValueUnprotect(peer, owner);
    JSGlobalContextRelease(peer);
    assert(payload_marker == 42);
    return ferror(stdout) ? 1 : 0;
}
