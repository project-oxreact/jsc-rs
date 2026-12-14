// SPDX-License-Identifier: BSD-3-Clause
#include <JavaScriptCore/JavaScript.h>
#include <assert.h>
#include <stddef.h>
#include <stdio.h>

_Static_assert(offsetof(JSClassDefinition, getPropertyNames) == 88, "callback offset");
_Static_assert(sizeof(JSClassDefinition) == 128, "class ABI");
static unsigned calls;
static JSObjectRef nested;

static void add(JSPropertyNameAccumulatorRef acc, const char *text)
{
    JSStringRef key = JSStringCreateWithUTF8CString(text);
    JSPropertyNameAccumulatorAddName(acc, key);
    JSStringRelease(key);
}

static void parent(JSContextRef ctx, JSObjectRef object, JSPropertyNameAccumulatorRef acc)
{
    assert(ctx && object);
    ++calls;
    add(acc, "shared");
    add(acc, "parent");
}

static void child(JSContextRef ctx, JSObjectRef object, JSPropertyNameAccumulatorRef acc)
{
    ++calls;
    assert(JSObjectGetPrivate(object) == &calls);
    add(acc, "child");
    JSPropertyNameArrayRef inner = JSObjectCopyPropertyNames(ctx, nested);
    assert(inner && JSPropertyNameArrayGetCount(inner) == 2);
    JSPropertyNameArrayRelease(inner);
    add(acc, "shared");
    add(acc, "child");
    JSStringRef key = JSStringCreateWithUTF8CString("ordinary");
    JSValueRef ex = NULL;
    JSObjectSetProperty(ctx, object, key, JSValueMakeNumber(ctx, 1), 0, &ex);
    JSStringRelease(key);
    assert(!ex);
}

int main(void)
{
    JSGlobalContextRef ctx = JSGlobalContextCreate(NULL);
    JSClassDefinition def = kJSClassDefinitionEmpty;
    def.getPropertyNames = parent;
    JSClassRef base = JSClassCreate(&def);
    def.parentClass = base;
    def.getPropertyNames = child;
    JSClassRef derived = JSClassCreate(&def);
    assert(base && derived);
    nested = JSObjectMake(ctx, base, NULL);
    JSValueProtect(ctx, nested);
    JSObjectRef instance = JSObjectMake(ctx, derived, &calls);
    JSValueProtect(ctx, instance);
    JSClassRelease(derived);
    JSClassRelease(base);
    JSObjectRef plain = JSObjectMake(ctx, NULL, NULL);
    JSObjectSetPrototype(ctx, plain, instance);
    JSPropertyNameArrayRef names = JSObjectCopyPropertyNames(ctx, plain);
    assert(names);
    JSValueUnprotect(ctx, nested);
    JSValueUnprotect(ctx, instance);
    printf("calls %u count %zu\n", calls, JSPropertyNameArrayGetCount(names));
    for (size_t i = 0; i < JSPropertyNameArrayGetCount(names); i++) {
        char buf[64];
        assert(JSStringGetUTF8CString(JSPropertyNameArrayGetNameAtIndex(names, i), buf, sizeof(buf)));
        puts(buf);
    }
    JSPropertyNameArrayRelease(names);
    JSGlobalContextRelease(ctx);
    return 0;
}
